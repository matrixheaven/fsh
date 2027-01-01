use super::*;

// ===================================================================== stream execution

pub(super) struct LineSource<'a> {
    pub(super) files: Vec<(String, Option<PathBuf>)>, // None = stdin
    pub(super) idx: usize,
    pub(super) cur: Option<Box<dyn BufRead>>,
    pub(super) cur_name: String,
    pub(super) sep: u8,
    pub(super) lookahead: bool,
    pub(super) peeked: Option<(Vec<u8>, bool /* had_sep */, String /* filename */)>,
    pub(super) io: &'a Io,
    pub(super) abort_on_read_err: bool,
    pub(super) had_read_err: bool,
}

impl<'a> LineSource<'a> {
    pub(super) fn from_bytes(input: Vec<u8>, sep: u8, io: &'a Io) -> Result<Self, String> {
        let mut s = LineSource {
            files: Vec::new(),
            idx: 0,
            cur: Some(Box::new(std::io::Cursor::new(input))),
            cur_name: "-".to_string(),
            sep,
            lookahead: true,
            peeked: None,
            io,
            abort_on_read_err: false,
            had_read_err: false,
        };
        s.fill_peek(None)?;
        Ok(s)
    }

    pub(super) fn new(files: Vec<(String, Option<PathBuf>)>, sep: u8, stdin: Option<File>, io: &'a Io, abort_on_read_err: bool) -> Result<Self, String> {
        let mut s = LineSource {
            files,
            idx: 0,
            cur: None,
            cur_name: "-".to_string(),
            sep,
            lookahead: true,
            peeked: None,
            io,
            abort_on_read_err,
            had_read_err: false,
        };
        s.open_next(stdin)?;
        s.fill_peek(None)?;
        Ok(s)
    }

    fn open_next(&mut self, mut stdin: Option<File>) -> Result<bool, String> {
        while self.idx < self.files.len() {
            let (name, entry) = self.files[self.idx].clone();
            self.idx += 1;
            match entry {
                None => {
                    if let Some(f) = stdin.take() {
                        let f = crate::applets::pipe_text::Lines::new(f, self.sep == b'\n');
                        self.cur_name = name;
                        self.cur = Some(Box::new(BufReader::with_capacity(64 * 1024, f)));
                        return Ok(true);
                    }
                }
                Some(p) => {
                    if let Some(fd_num) = sed_dev_fd(&name) {
                        if let Some(fd) = self.io.get_fd(fd_num) {
                            match fd.try_clone() {
                                Ok(f) => {
                                    self.cur_name = name;
                                    self.cur = Some(Box::new(BufReader::with_capacity(64 * 1024, f)));
                                    return Ok(true);
                                }
                                Err(e) => {
                                    let msg = format!("can't read {}: {}", name, crate::shell::io_err_text(&e));
                                    if self.abort_on_read_err {
                                        return Err(msg);
                                    }
                                    self.io.errf(format_args!("sed: {}\n", msg));
                                    self.had_read_err = true;
                                    continue;
                                }
                            }
                        } else if cfg!(windows) || fd_num <= 2 {
                            let msg = format!("can't read {}: Bad file descriptor", name);
                            if self.abort_on_read_err {
                                return Err(msg);
                            }
                            self.io.errf(format_args!("sed: {}\n", msg));
                            self.had_read_err = true;
                            continue;
                        }
                    }
                    match sed_open_file(&p) {
                        Ok(f) => {
                            self.cur_name = name;
                            self.cur = Some(Box::new(BufReader::with_capacity(64 * 1024, f)));
                            return Ok(true);
                        }
                        Err((true, msg)) => return Err(msg),
                        Err((false, msg)) => {
                            if self.abort_on_read_err {
                                return Err(msg);
                            }
                            self.io.errf(format_args!("sed: {}\n", msg));
                            self.had_read_err = true;
                            continue;
                        }
                    }
                }
            }
        }
        self.cur = None;
        Ok(false)
    }

    fn fill_peek(&mut self, stdin: Option<File>) -> Result<(), String> {
        let mut stdin = stdin;
        loop {
            if let Some(ref mut rd) = self.cur {
                let mut buf = Vec::new();
                let n = rd.read_until(self.sep, &mut buf).map_err(|e| crate::shell::io_err_text(&e))?;
                if n > 0 {
                    let had_sep = buf.last() == Some(&self.sep);
                    if had_sep {
                        buf.pop();
                    }
                    self.peeked = Some((buf, had_sep, self.cur_name.clone()));
                    return Ok(());
                }
            }
            if !self.open_next(stdin.take())? {
                self.peeked = None;
                return Ok(());
            }
        }
    }

    pub(super) fn next_line(&mut self) -> Result<Option<(Vec<u8>, bool, bool /* is_last */, String /* filename */)>, String> {
        if !self.lookahead && self.peeked.is_none() { self.fill_peek(None)?; }
        let cur = match self.peeked.take() {
            Some(v) => v,
            None => return Ok(None),
        };
        if self.lookahead { self.fill_peek(None)?; }
        let is_last = self.lookahead && self.peeked.is_none();
        Ok(Some((cur.0, cur.1, is_last, cur.2)))
    }
}

pub(super) enum PendingAppend {
    Line(Vec<u8>),
    Raw(Vec<u8>),
}

pub(super) enum Flow {
    Next,
    DeleteCycle,
    RestartCycle,
    Branch(Option<String>),
    Quit(i32, bool),
}

pub(super) enum StreamExit {
    Complete(i32),
    Quit(i32),
}

impl StreamExit {
    pub(super) fn code(self) -> i32 {
        match self {
            Self::Complete(code) | Self::Quit(code) => code,
        }
    }
}

pub(super) type WriteFiles = Vec<(String, BufWriter<File>)>;

pub(super) struct ExecState<'a> {
    pub(super) pat: Vec<u8>,
    pub(super) had_sep: bool,
    pub(super) unterminated_out: bool,
    pub(super) hold: Vec<u8>,
    pub(super) hold_had_sep: bool,
    pub(super) line_no: usize,
    pub(super) filename: String,
    pub(super) is_last: bool,
    pub(super) subst_made: bool,
    pub(super) quiet: bool,
    pub(super) sep: u8,
    pub(super) last_re: Option<SedRegex>,
    pub(super) appends: Vec<PendingAppend>,
    pub(super) wfiles: &'a mut WriteFiles,
    pub(super) rfiles: Vec<(String, Option<BufReader<File>>)>,
    pub(super) out: &'a mut dyn Write,
    pub(super) src: &'a mut LineSource<'a>,
    pub(super) io: &'a Io,
    pub(super) cwd: PathBuf,
    pub(super) env_override: Option<&'a [(String, String)]>,
}

impl<'a> ExecState<'a> {
    pub(super) fn write_line(&mut self, s: &[u8], add_sep: bool) -> std::io::Result<()> {
        if self.unterminated_out {
            self.out.write_all(&[self.sep])?;
            self.unterminated_out = false;
        }
        self.out.write_all(s)?;
        if add_sep {
            self.out.write_all(&[self.sep])?;
            self.unterminated_out = false;
        } else {
            self.unterminated_out = true;
        }
        Ok(())
    }

    pub(super) fn flush_appends(&mut self) -> std::io::Result<()> {
        if self.appends.is_empty() {
            return Ok(());
        }
        if self.unterminated_out {
            self.out.write_all(&[self.sep])?;
            self.unterminated_out = false;
        }
        for a in self.appends.drain(..) {
            match a {
                PendingAppend::Line(bytes) => {
                    self.out.write_all(&bytes)?;
                    self.out.write_all(&[self.sep])?;
                }
                PendingAppend::Raw(bytes) => {
                    self.out.write_all(&bytes)?;
                }
            }
        }
        Ok(())
    }

    fn ensure_wfile(&mut self, fname: &str) -> Result<usize, String> {
        match self.wfiles.iter().position(|(k, _)| k == fname) {
            Some(i) => Ok(i),
            None => {
                let p = path::resolve_checked(&self.cwd, fname)
                    .map_err(|e| format!("couldn't open file {}: {}", fname, crate::shell::io_err_text(&e)))?;
                let f = crate::umask::open_create(&p, OpenOptions::new().create(true).write(true).truncate(true))
                    .map_err(|e| format!("couldn't open file {}: {}", fname, crate::shell::io_err_text(&e)))?;
                self.wfiles.push((fname.to_string(), BufWriter::new(f)));
                Ok(self.wfiles.len() - 1)
            }
        }
    }

    fn check_wfile(&mut self, fname: &str) -> Result<(), String> {
        if let Some(fd_num) = sed_dev_fd(fname) {
            if self.io.get_fd(fd_num).is_some() {
                return Ok(());
            }
            if cfg!(windows) || fd_num <= 2 {
                return Err(format!("couldn't open file {}: Bad file descriptor", fname));
            }
        }
        let _ = self.ensure_wfile(fname)?;
        Ok(())
    }

    pub(super) fn preopen_wfiles(&mut self, cmds: &[Cmd]) -> Result<(), String> {
        for c in cmds {
            match &c.action {
                Action::Block(inner) => self.preopen_wfiles(inner)?,
                Action::WriteFile(f) | Action::WriteFirst(f) if !f.is_empty() => {
                    self.check_wfile(f)?;
                }
                Action::Subst(sc) => {
                    if let Some(ref wf) = sc.wfile {
                        if !wf.is_empty() {
                            self.check_wfile(wf)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn write_to_file(&mut self, fname: &str, text: &[u8]) -> Result<(), String> {
        let sep = self.sep;
        if let Some(fd_num) = sed_dev_fd(fname) {
            if let Some(fd) = self.io.get_fd(fd_num) {
                if fd_num == 1 || fd_num == 2 {
                    let _ = self.out.flush();
                }
                let mut w = &**fd;
                let _ = w.write_all(text);
                let _ = w.write_all(&[sep]);
                return Ok(());
            } else if cfg!(windows) || fd_num <= 2 {
                return Err(format!("couldn't open file {}: Bad file descriptor", fname));
            }
        }
        let idx = self.ensure_wfile(fname)?;
        let w = &mut self.wfiles[idx].1;
        let _ = w.write_all(text);
        let _ = w.write_all(&[sep]);
        Ok(())
    }

    pub(super) fn exec_block(&mut self, cmds: &mut [Cmd], seek_label: &mut Option<String>) -> Result<Flow, String> {
        let mut idx = 0;
        while idx < cmds.len() {
            if let Some(ref target) = *seek_label {
                match &mut cmds[idx].action {
                    Action::Label(l) if l == target => {
                        *seek_label = None;
                        idx += 1;
                        continue;
                    }
                    Action::Block(inner) => {
                        let f = self.exec_block(inner, seek_label)?;
                        if seek_label.is_some() {
                            idx += 1;
                            continue;
                        }
                        match f {
                            Flow::Next => {}
                            other => return Ok(other),
                        }
                        idx += 1;
                        continue;
                    }
                    _ => {
                        idx += 1;
                        continue;
                    }
                }
            }
            if !check_addr(&mut cmds[idx].addr, self.line_no, self.is_last, &self.pat, &mut self.last_re)? {
                idx += 1;
                continue;
            }
            match &mut cmds[idx].action {
                Action::Nop | Action::Label(_) => {}
                Action::Block(inner) => {
                    match self.exec_block(inner, seek_label)? {
                        Flow::Next => {}
                        Flow::Branch(lbl) => return Ok(Flow::Branch(lbl)),
                        other => return Ok(other),
                    }
                }
                Action::Subst(sc) => {
                    if apply_subst(sc, &mut self.pat, &mut self.last_re)? {
                        self.subst_made = true;
                        if sc.exec {
                            let cmd_str = crate::shell::encode_raw_bytes(&self.pat);
                            let mut out_b = self.run_sed_exec(&cmd_str)?;
                            if out_b.last() == Some(&self.sep) {
                                out_b.pop();
                            }
                            self.pat = out_b;
                        }
                        if sc.print {
                            let p = self.pat.clone();
                            let hs = self.had_sep;
                            self.write_line(&p, hs).map_err(|e| e.to_string())?;
                        }
                        if let Some(ref wf) = sc.wfile {
                            let p = self.pat.clone();
                            self.write_to_file(wf, &p)?;
                        }
                    }
                }
                Action::Delete => return Ok(Flow::DeleteCycle),
                Action::DeleteFirst => {
                    if let Some(nl) = self.pat.iter().position(|&b| b == self.sep) {
                        self.pat.drain(..=nl);
                        return Ok(Flow::RestartCycle);
                    } else {
                        return Ok(Flow::DeleteCycle);
                    }
                }
                Action::Print => {
                    let p = self.pat.clone();
                    let hs = self.had_sep;
                    self.write_line(&p, hs).map_err(|e| e.to_string())?;
                }
                Action::PrintFirst => {
                    let (first, add_sep) = match self.pat.iter().position(|&b| b == self.sep) {
                        Some(end) => (self.pat[..end].to_vec(), true),
                        None => (self.pat.clone(), self.had_sep),
                    };
                    self.write_line(&first, add_sep).map_err(|e| e.to_string())?;
                }
                Action::Append(t) => match t {
                    Some(bytes) => self.appends.push(PendingAppend::Line(bytes.clone())),
                    None => self.appends.push(PendingAppend::Raw(Vec::new())),
                },
                Action::Insert(t) => {
                    if let Some(bytes) = t {
                        let s = bytes.clone();
                        self.write_line(&s, true).map_err(|e| e.to_string())?;
                    }
                }
                Action::Change(t) => {
                    if !cmds[idx].addr.in_range {
                        if let Some(bytes) = t {
                            let s = bytes.clone();
                            self.write_line(&s, true).map_err(|e| e.to_string())?;
                        }
                    }
                    return Ok(Flow::DeleteCycle);
                }
                Action::Quit(code, print_pat) => return Ok(Flow::Quit(*code, *print_pat)),
                Action::LineNum => {
                    let s = format!("{}", self.line_no);
                    self.write_line(s.as_bytes(), true).map_err(|e| e.to_string())?;
                }
                Action::Filename => {
                    let s = self.filename.as_bytes().to_vec();
                    self.write_line(&s, true).map_err(|e| e.to_string())?;
                }
                Action::Trans(map) => {
                    self.pat = translate_bytes(&self.pat, map);
                }
                Action::Next => {
                    if !self.quiet {
                        let p = self.pat.clone();
                        let hs = self.had_sep;
                        self.write_line(&p, hs).map_err(|e| e.to_string())?;
                    }
                    self.flush_appends().map_err(|e| e.to_string())?;
                    match self.src.next_line()? {
                        Some((nl, hs, last, fname)) => {
                            self.pat = nl;
                            self.had_sep = hs;
                            self.is_last = last;
                            self.filename = fname;
                            self.line_no += 1;
                            self.subst_made = false;
                        }
                        None => return Ok(Flow::Quit(0, false)),
                    }
                }
                Action::NextAppend => {
                    match self.src.next_line()? {
                        Some((nl, hs, last, fname)) => {
                            self.flush_appends().map_err(|e| e.to_string())?;
                            const MAX_SED_SPACE: usize = 64 * 1024 * 1024;
                            if self.pat.len().saturating_add(1).saturating_add(nl.len()) > MAX_SED_SPACE {
                                return Err("pattern space size limit exceeded".into());
                            }
                            self.pat.push(self.sep);
                            self.pat.extend_from_slice(&nl);
                            self.had_sep = hs;
                            self.is_last = last;
                            self.filename = fname;
                            self.line_no += 1;
                            self.subst_made = false;
                        }
                        None => {
                            if !self.quiet {
                                let p = self.pat.clone();
                                let hs = self.had_sep;
                                self.write_line(&p, hs).map_err(|e| e.to_string())?;
                            }
                            self.flush_appends().map_err(|e| e.to_string())?;
                            return Ok(Flow::Quit(0, false));
                        }
                    }
                }
                Action::HoldCopy => {
                    self.hold = self.pat.clone();
                    self.hold_had_sep = self.had_sep;
                }
                Action::HoldAppend => {
                    const MAX_SED_SPACE: usize = 64 * 1024 * 1024;
                    if self.hold.len().saturating_add(1).saturating_add(self.pat.len()) > MAX_SED_SPACE {
                        return Err("hold space size limit exceeded".into());
                    }
                    self.hold.push(self.sep);
                    self.hold.extend_from_slice(&self.pat);
                    self.hold_had_sep = self.had_sep;
                }
                Action::GetCopy => {
                    self.pat = self.hold.clone();
                    self.had_sep = self.hold_had_sep;
                }
                Action::GetAppend => {
                    const MAX_SED_SPACE: usize = 64 * 1024 * 1024;
                    if self.pat.len().saturating_add(1).saturating_add(self.hold.len()) > MAX_SED_SPACE {
                        return Err("pattern space size limit exceeded".into());
                    }
                    self.pat.push(self.sep);
                    self.pat.extend_from_slice(&self.hold);
                    self.had_sep = self.hold_had_sep;
                }
                Action::Exchange => {
                    std::mem::swap(&mut self.pat, &mut self.hold);
                    std::mem::swap(&mut self.had_sep, &mut self.hold_had_sep);
                }
                Action::Branch(lbl) => return Ok(Flow::Branch(lbl.clone())),
                Action::BranchIf(lbl, on_subst) => {
                    let cond = if *on_subst { self.subst_made } else { !self.subst_made };
                    self.subst_made = false;
                    if cond {
                        return Ok(Flow::Branch(lbl.clone()));
                    }
                }
                Action::WriteFile(f) => {
                    let p = self.pat.clone();
                    self.write_to_file(f, &p)?;
                }
                Action::WriteFirst(f) => {
                    let first = match memchr::memchr(self.sep, &self.pat) {
                        Some(end) => self.pat[..end].to_vec(),
                        None => self.pat.clone(),
                    };
                    self.write_to_file(f, &first)?;
                }
                Action::ReadFile(f) => {
                    if let Some(fd_num) = sed_dev_fd(f) {
                        if let Some(fd) = self.io.get_fd(fd_num) {
                            let mut bytes = Vec::new();
                            let mut r = &**fd;
                            let _ = r.read_to_end(&mut bytes);
                            if !bytes.is_empty() {
                                self.appends.push(PendingAppend::Raw(bytes));
                            }
                        } else if !cfg!(windows) && fd_num > 2 {
                            let p = path::resolve(&self.cwd, f);
                            if let Ok(bytes) = std::fs::read(&p) {
                                self.appends.push(PendingAppend::Raw(bytes));
                            }
                        }
                    } else {
                        let p = path::resolve(&self.cwd, f);
                        if let Ok(bytes) = std::fs::read(&p) {
                            self.appends.push(PendingAppend::Raw(bytes));
                        }
                    }
                }
                Action::ReadLine(f) => {
                    let ridx = match self.rfiles.iter().position(|(k, _)| k == f) {
                        Some(i) => i,
                        None => {
                            let reader = if let Some(fd_num) = sed_dev_fd(f) {
                                if let Some(fd) = self.io.get_fd(fd_num) {
                                    fd.try_clone().ok().map(BufReader::new)
                                } else if !cfg!(windows) && fd_num > 2 {
                                    File::open(path::resolve(&self.cwd, f)).ok().map(BufReader::new)
                                } else {
                                    None
                                }
                            } else {
                                File::open(path::resolve(&self.cwd, f)).ok().map(BufReader::new)
                            };
                            self.rfiles.push((f.clone(), reader));
                            self.rfiles.len() - 1
                        }
                    };
                    if let Some(ref mut br) = self.rfiles[ridx].1 {
                        let mut line = Vec::new();
                        match br.read_until(b'\n', &mut line) {
                            Ok(0) => {
                                self.rfiles[ridx].1 = None;
                            }
                            Ok(_) => {
                                if line.last() == Some(&b'\n') {
                                    line.pop();
                                }
                                self.appends.push(PendingAppend::Line(line));
                            }
                            Err(_) => {
                                self.rfiles[ridx].1 = None;
                            }
                        }
                    }
                }
                Action::Exec(cmd_opt) => {
                    let cmd_str = match cmd_opt {
                        Some(s) => s.clone(),
                        None => crate::shell::encode_raw_bytes(&self.pat),
                    };
                    let out_b = self.run_sed_exec(&cmd_str)?;
                    if cmd_opt.is_some() {
                        if !out_b.is_empty() {
                            if self.unterminated_out {
                                self.out.write_all(&[self.sep]).map_err(|e| e.to_string())?;
                                self.unterminated_out = false;
                            }
                            self.out.write_all(&out_b).map_err(|e| e.to_string())?;
                        }
                    } else {
                        let mut out_b = out_b;
                        if out_b.last() == Some(&self.sep) {
                            out_b.pop();
                        }
                        self.pat = out_b;
                    }
                }
                Action::List(width_opt) => {
                    let width = width_opt.unwrap_or(70);
                    let mut out_s = String::new();
                    let mut col = 0usize;
                    let mut push_tok = |tok: &str| {
                        if width > 0 && col > 0 && col + tok.len() >= width {
                            out_s.push_str("\\\n");
                            col = 0;
                        }
                        out_s.push_str(tok);
                        col += tok.len();
                    };
                    let mut oct_buf = [0u8; 4];
                    for &b in &self.pat {
                        match b {
                            b'\\' => push_tok("\\\\"),
                            b'\n' => push_tok("\\n"),
                            b'\t' => push_tok("\\t"),
                            b'\r' => push_tok("\\r"),
                            0x07 => push_tok("\\a"),
                            0x08 => push_tok("\\b"),
                            0x0c => push_tok("\\f"),
                            0x0b => push_tok("\\v"),
                            0x20..=0x7e => {
                                let ch = [b];
                                push_tok(std::str::from_utf8(&ch).unwrap());
                            }
                            _ => {
                                oct_buf[0] = b'\\';
                                oct_buf[1] = b'0' + ((b >> 6) & 7);
                                oct_buf[2] = b'0' + ((b >> 3) & 7);
                                oct_buf[3] = b'0' + (b & 7);
                                push_tok(std::str::from_utf8(&oct_buf).unwrap());
                            }
                        }
                    }
                    if width > 0 && col >= width {
                        out_s.push_str("\\\n");
                    }
                    out_s.push('$');
                    self.write_line(out_s.as_bytes(), true).map_err(|e| e.to_string())?;
                }
                Action::Zap => self.pat.clear(),
            }
            idx += 1;
        }
        Ok(Flow::Next)
    }

    fn run_sed_exec(&mut self, cmd_str: &str) -> Result<Vec<u8>, String> {
        let _ = self.out.flush();
        let exe = crate::shell_program().map_err(|e| e.to_string())?;
        let mut c = crate::proc::inherited_command(exe);
        c.arg("-c").arg(cmd_str).current_dir(&self.cwd);
        crate::umask::apply_to_command(&mut c);
        if let Some(ev) = self.env_override {
            c.env_clear();
            for (k, v) in ev {
                c.env(k, v);
            }
        } else if !crate::shell::INHERITED_ENCODED.load(std::sync::atomic::Ordering::Relaxed) {
            c.env_clear();
            for (k, v) in std::env::vars_os() {
                c.env(k, crate::shell::encode_os_str(&v, false));
            }
        }
        c.env_remove("FLASH_SH_APPLET");
        c.env("FLASH_SH_ENCODED", "1");
        let (mut child, mut pipe) =
            crate::shell::spawn_piped(&mut c, self.io, 1).map_err(|e| e.to_string())?;
        let mut output = Vec::new();
        let read = std::io::Read::read_to_end(&mut pipe, &mut output);
        drop(pipe);
        let status = child.wait();
        crate::proc::unregister(child.id());
        read.and(status).map_err(|e| e.to_string())?;
        Ok(output)
    }
}
