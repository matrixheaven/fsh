use super::*;

// ========================================================================= tee

#[inline(never)]
pub fn tee(args: &[String], io: &Io, cwd: &Path) -> i32 {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum TeeErr { Default, Warn, WarnNopipe, Exit, ExitNopipe }
    let mut append = false;
    let mut ignore_interrupts = false;
    let mut mode = TeeErr::Default;
    let mut files = Vec::new();
    let mut done = false;
    for a in args {
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "-a" || a == "--append" { append = true; }
            else if a == "-i" || a == "--ignore-interrupts" { ignore_interrupts = true; }
            else if a == "-p" || a == "--output-error" || a == "--output-error=warn-nopipe" { mode = TeeErr::WarnNopipe; }
            else if a == "--output-error=warn" { mode = TeeErr::Warn; }
            else if a == "--output-error=exit" { mode = TeeErr::Exit; }
            else if a == "--output-error=exit-nopipe" { mode = TeeErr::ExitNopipe; }
            else if let Some(v) = a.strip_prefix("--output-error=") {
                crate::applets::err_arg_for(io, "tee", &(v), "--output-error");
                return 1;
            } else if !a.starts_with("--") {
                for c in a[1..].chars() {
                    match c {
                        'a' => append = true,
                        'i' => ignore_interrupts = true,
                        'p' => mode = TeeErr::WarnNopipe,
                        _ => { crate::applets::err_invalid_opt(io, "tee", c); return 1; }
                    }
                }
            } else {
                crate::applets::err_unrec_opt(io, "tee", a);
                return 1;
            }
        } else {
            files.push(a.clone());
        }
    }
    #[cfg(windows)]
    static CTRL_C: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    #[cfg(windows)]
    unsafe extern "system" fn interrupt(event: u32) -> i32 {
        if event != 0 { return 0; }
        CTRL_C.store(true, std::sync::atomic::Ordering::Release);
        1
    }
    // Each tee is a standalone process. Never change the parent shell's handler.
    if ignore_interrupts {
        #[cfg(windows)]
        let failed = unsafe {
            use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
            SetConsoleCtrlHandler(None, 0) == 0 || SetConsoleCtrlHandler(Some(interrupt), 1) == 0
        };
        #[cfg(unix)]
        let failed = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) == libc::SIG_ERR };
        if failed {
            crate::applets::err_io(io, "tee", "SIGINT", &std::io::Error::last_os_error());
            return 1;
        }
    }
    // Observe EPIPE in userspace so -p can still finish writing other outputs.
    #[cfg(unix)]
    if mode != TeeErr::Default {
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN); }
    }
    let exit_on_err = matches!(mode, TeeErr::Exit | TeeErr::ExitNopipe);
    let ignore_pipe = matches!(mode, TeeErr::WarnNopipe | TeeErr::ExitNopipe);
    let mut st = 0;
    let mut outs: Vec<(String, Stream, bool)> = Vec::new();
    for f in &files {
        let stream = stream_fd(f, io);
        if stream.is_some() || dev_out_fd(f).is_some() {
            match stream.or_else(|| io.get_fd(dev_out_fd(f)?)).and_then(|fh| fh.try_clone().ok()) {
                Some(fh) => outs.push((f.clone(), fh.into(), true)),
                None => {
                    crate::applets::err_path_msg(io, "tee", f, "Bad file descriptor");
                    if exit_on_err { return 1; }
                    st = 1;
                }
            }
            continue;
        }
        let p = path::resolve(cwd, f);
        let res = crate::umask::open_create(&p, OpenOptions::new().create(true).write(true).append(append).truncate(!append));
        match res {
            Ok(fh) => outs.push((f.clone(), fh.into(), true)),
            Err(e) => {
                crate::applets::err_io(io, "tee", f, &e);
                if exit_on_err { return 1; }
                st = 1;
            }
        }
    }
    let mut inp = match io.fds[0].as_deref() { Some(f) => f, None => return 1 };
    let mut stdout_f = io.fds[1].as_deref();
    let mut stdout_alive = stdout_f.is_some();
    let mut alive_count = (stdout_alive as usize) + outs.len();
    let mut buf = [0u8; 8192];
    let handle_err = |name: &str, e: &std::io::Error, alive: &mut bool, alive_count: &mut usize, st: &mut i32| -> Option<i32> {
        let pipe = is_broken(e);
        if pipe && mode == TeeErr::Default {
            return Some(SIGPIPE);
        }
        *alive = false;
        *alive_count -= 1;
        if pipe && ignore_pipe {
            return None;
        }
        crate::applets::err_io(io, "tee", name, e);
        *st = 1;
        if exit_on_err { Some(1) } else { None }
    };
    // Console ReadFile can return zero on Ctrl+C. The handler runs on another
    // thread, possibly just after the read. Never retry actual pipe EOF.
    #[cfg(windows)]
    let console = ignore_interrupts && std::io::IsTerminal::is_terminal(inp as &File);
    while alive_count > 0 {
        let n = match inp.read(&mut buf) {
            #[cfg(windows)]
            Ok(0) if console => {
                let until = std::time::Instant::now() + Duration::from_millis(100);
                while !CTRL_C.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    if std::time::Instant::now() >= until { return st; }
                    std::thread::sleep(Duration::from_millis(1));
                }
                continue;
            }
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => { crate::applets::err_io(io, "tee", "stdin", &e); st = 1; break; }
        };
        let chunk = &buf[..n];
        if stdout_alive {
            if let Some(ref mut sf) = stdout_f {
                if let Err(e) = sf.write_all(chunk) {
                    if let Some(rc) = handle_err("standard output", &e, &mut stdout_alive, &mut alive_count, &mut st) {
                        return rc;
                    }
                }
            }
        }
        for (name, fh, alive) in &mut outs {
            if !*alive { continue; }
            if let Err(e) = fh.write_all(chunk) {
                if let Some(rc) = handle_err(name, &e, alive, &mut alive_count, &mut st) {
                    return rc;
                }
            }
        }
    }
    st
}

// ========================================================================= tac

fn rfind_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() == 1 {
        return memchr::memrchr(needle[0], hay);
    }
    if needle.len() > hay.len() {
        return None;
    }
    let last = *needle.last()?;
    let mut end = hay.len();
    while end >= needle.len() {
        let p = memchr::memrchr(last, &hay[needle.len() - 1..end])? + (needle.len() - 1);
        let start = p + 1 - needle.len();
        if &hay[start..p + 1] == needle {
            return Some(start);
        }
        end = p;
    }
    None
}

#[inline(never)]
pub fn tac(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut sep = b"\n".to_vec();
    let mut before = false;
    let mut regex_mode = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "-b" || a == "--before" { before = true; }
            else if a == "-r" || a == "--regex" { regex_mode = true; }
            else if a == "-s" || a == "--separator" {
                i += 1;
                match args.get(i) {
                    Some(v) => sep = v.as_bytes().to_vec(),
                    None => { io.err("tac: option requires an argument -- 's'\n"); return 1; }
                }
            }
            else if let Some(v) = a.strip_prefix("--separator=") { sep = v.as_bytes().to_vec(); }
            else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'b' => before = true,
                        b'r' => regex_mode = true,
                        b's' => {
                            if k + 1 < bs.len() {
                                sep = a[k + 1..].as_bytes().to_vec();
                            } else {
                                i += 1;
                                match args.get(i) {
                                    Some(v) => sep = v.as_bytes().to_vec(),
                                    None => { io.err("tac: option requires an argument -- 's'\n"); return 1; }
                                }
                            }
                            break;
                        }
                        _ => { crate::applets::err_invalid_opt_str(io, "tac", a); return 1; }
                    }
                    k += 1;
                }
            }
            else { crate::applets::err_invalid_opt_str(io, "tac", a); return 1; }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    let re_sep = if regex_mode {
        let pat = String::from_utf8_lossy(&sep);
        match regex::bytes::Regex::new(&format!("\\A(?:{})", pat)) {
            Ok(r) => Some(r),
            Err(e) => {
                io.errf(format_args!("tac: invalid regular expression: {}\n", e));
                return 1;
            }
        }
    } else {
        if sep.is_empty() { sep.push(0); }
        None
    };
    if files.is_empty() { files.push("-".into()); }
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut st = 0;
    let slen = sep.len();
    for f in &files {
        let in_file = match open_in_file(f, io, cwd, "tac") { Ok(x) => x, Err(()) => { st = 1; continue; } };
        if let Some(ref re) = re_sep {
            let data = match read_contents(in_file.as_file(), f, io, "tac") { Ok(d) => d, Err(()) => { st = 1; continue; } };
            if data.is_empty() { continue; }
            let mut end = data.len();
            let mut limit = data.len();
            let mut skipped_trail = false;
            while limit > 0 {
                let mut found: Option<(usize, usize)> = None;
                let mut p = limit;
                while p > 0 {
                    p -= 1;
                    if let Some(m) = re.find(&data[p..limit]) {
                        found = Some((p, p + m.len()));
                        break;
                    }
                }
                if let Some((p, m_end)) = found {
                    if before {
                        if let Err(e) = out.write_all(&data[p..end]) { return finish_w(Err(e), st); }
                        end = p;
                        limit = p;
                    } else if !skipped_trail && end == data.len() && m_end == end {
                        skipped_trail = true;
                        limit = p;
                    } else {
                        if let Err(e) = out.write_all(&data[m_end..end]) { return finish_w(Err(e), st); }
                        end = m_end;
                        limit = p;
                    }
                } else {
                    break;
                }
            }
            if end > 0 {
                if let Err(e) = out.write_all(&data[..end]) { return finish_w(Err(e), st); }
            }
            continue;
        }
        if let Some((base, len)) = is_seekable_file(in_file.as_file()) {
            if len <= base { continue; }
            let mut fr = in_file.as_file();
            let mut pos = len;
            let mut buf: Vec<u8> = Vec::new();
            let mut checked_trail = false;
            let mut prev_limit = 0usize;
            let mut read_err = false;
            while pos > base {
                let start = pos.saturating_sub(256 * 1024).max(base);
                let chunk_len = (pos - start) as usize;
                let carry = buf.len();
                buf.resize(chunk_len + carry, 0);
                if carry > 0 {
                    buf.copy_within(..carry, chunk_len);
                }
                if let Err(e) = fr.seek(SeekFrom::Start(start)).and_then(|_| fr.read_exact(&mut buf[..chunk_len])) {
                    crate::applets::err_io(io, "tac", f, &e);
                    st = 1;
                    read_err = true;
                    break;
                }
                pos = start;
                let mut end = buf.len();
                if before {
                    if slen == 1 {
                        for p in memchr::memrchr_iter(sep[0], &buf[..end]) {
                            if let Err(e) = out.write_all(&buf[p..end]) { return finish_w(Err(e), st); }
                            end = p;
                        }
                    } else {
                        while end > 0 {
                            if let Some(p) = rfind_bytes(&buf[..end], &sep) {
                                if let Err(e) = out.write_all(&buf[p..end]) { return finish_w(Err(e), st); }
                                end = p;
                            } else {
                                break;
                            }
                        }
                    }
                    buf.truncate(end);
                } else {
                    let mut limit = if !checked_trail {
                        if end < slen && pos > base {
                            continue;
                        }
                        checked_trail = true;
                        if end >= slen && &buf[end - slen..end] == sep.as_slice() { end - slen } else { end }
                    } else {
                        (chunk_len + prev_limit.min(slen - 1)).min(end)
                    };
                    if slen == 1 {
                        for p in memchr::memrchr_iter(sep[0], &buf[..limit]) {
                            if let Err(e) = out.write_all(&buf[p + 1..end]) { return finish_w(Err(e), st); }
                            end = p + 1;
                            limit = p;
                        }
                    } else {
                        while limit > 0 {
                            if let Some(p) = rfind_bytes(&buf[..limit], &sep) {
                                if let Err(e) = out.write_all(&buf[p + slen..end]) { return finish_w(Err(e), st); }
                                end = p + slen;
                                limit = p;
                            } else {
                                break;
                            }
                        }
                    }
                    prev_limit = limit;
                    buf.truncate(end);
                }
            }
            if !read_err && !buf.is_empty() {
                if let Err(e) = out.write_all(&buf) { return finish_w(Err(e), st); }
            }
            if !read_err && is_dev_stdin(f) {
                let _ = fr.seek(SeekFrom::Start(len));
            }
            continue;
        }
        let data = match read_contents(in_file.as_file(), f, io, "tac") { Ok(d) => d, Err(()) => { st = 1; continue; } };
        if data.is_empty() { continue; }
        if before {
            let mut end = data.len();
            while end > 0 {
                if let Some(p) = rfind_bytes(&data[..end], &sep) {
                    if let Err(e) = out.write_all(&data[p..end]) { return finish_w(Err(e), st); }
                    end = p;
                } else {
                    if let Err(e) = out.write_all(&data[..end]) { return finish_w(Err(e), st); }
                    break;
                }
            }
        } else {
            let mut end = data.len();
            let mut limit = if end >= slen && &data[end - slen..end] == sep.as_slice() { end - slen } else { end };
            loop {
                if let Some(p) = rfind_bytes(&data[..limit], &sep) {
                    if let Err(e) = out.write_all(&data[p + slen..end]) { return finish_w(Err(e), st); }
                    end = p + slen;
                    limit = p;
                } else {
                    if let Err(e) = out.write_all(&data[..end]) { return finish_w(Err(e), st); }
                    break;
                }
            }
        }
    }
    finish_w(out.flush(), st)
}

// ========================================================================= paste

#[inline(never)]
pub fn paste(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut delims: Vec<u8> = vec![b'\t'];
    let mut serial = false;
    let mut zero = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    let parse_delims = |s: Option<&str>, opt: &str| -> Option<Vec<u8>> {
        let Some(s) = s else {
            crate::applets::err_opt_arg(io, "paste", opt);
            return None;
        };
        let mut v = Vec::new();
        let bs = s.as_bytes();
        let mut k = 0;
        while k < bs.len() {
            if bs[k] == b'\\' {
                if k + 1 >= bs.len() {
                    io.errf(format_args!("paste: delimiter list ends with an unescaped backslash: {}\n", s));
                    return None;
                }
                v.push(match bs[k + 1] {
                    b'n' => b'\n', b't' => b'\t', b'r' => b'\r', b'b' => 0x08,
                    b'f' => 0x0c, b'v' => 0x0b, b'\\' => b'\\', b'0' => 0, o => o,
                });
                k += 2;
            } else {
                v.push(bs[k]);
                k += 1;
            }
        }
        if v.is_empty() { v.push(0); }
        Some(v)
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--serial" { serial = true; }
            else if a == "--zero-terminated" { zero = true; }
            else if let Some(v) = a.strip_prefix("--delimiters=") {
                let Some(d) = parse_delims(Some(v), a) else { return 1; };
                delims = d;
            } else if a == "--delimiters" {
                i += 1;
                let Some(d) = parse_delims(args.get(i).map(|s| s.as_str()), a) else { return 1; };
                delims = d;
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b's' => serial = true,
                        b'z' => zero = true,
                        b'd' => {
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(d) = parse_delims(v, "-d") else { return 1; };
                            delims = d;
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "paste", c as char); return 1; }
                    }
                    k += 1;
                }
            } else { crate::applets::err_unrec_opt(io, "paste", a); return 1; }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if files.is_empty() { files.push("-".into()); }
    let sep = if zero { 0u8 } else { b'\n' };
    let Some(mut out_raw) = io.fds[1].as_deref() else { return 1 };

    if serial {
        let mut st = 0;
        let mut rbuf = vec![0u8; 256 * 1024];
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024 + 4096);
        let single_d = if delims.len() == 1 { Some(delims[0]) } else { None };
        for f in &files {
            let mut in_file = match open_reader(f, io, cwd, "paste") {
                Ok(x) => x,
                Err(kind) => {
                    st = 1;
                    if kind == ErrorKind::IsADirectory {
                        out_buf.push(sep);
                    }
                    continue;
                }
            };
            let mut pending_sep = false;
            let mut didx = 0usize;
            loop {
                let n = match in_file.read(&mut rbuf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => {
                        if !out_buf.is_empty() {
                            if let Err(we) = out_raw.write_all(&out_buf) { return finish_w(Err(we), st); }
                            out_buf.clear();
                        }
                        crate::applets::err_io(io, "paste", f, &e);
                        st = 1;
                        break;
                    }
                };
                let chunk = &rbuf[..n];
                let mut pos = 0usize;
                for nl in memchr::memchr_iter(sep, chunk) {
                    if pending_sep {
                        let d = match single_d {
                            Some(b) => b,
                            None => {
                                let b = delims[didx];
                                didx += 1;
                                if didx == delims.len() { didx = 0; }
                                b
                            }
                        };
                        if d != 0 { out_buf.push(d); }
                    }
                    out_buf.extend_from_slice(&chunk[pos..nl]);
                    pending_sep = true;
                    pos = nl + 1;
                }
                if pos < n {
                    if pending_sep {
                        let d = match single_d {
                            Some(b) => b,
                            None => {
                                let b = delims[didx];
                                didx += 1;
                                if didx == delims.len() { didx = 0; }
                                b
                            }
                        };
                        if d != 0 { out_buf.push(d); }
                        pending_sep = false;
                    }
                    out_buf.extend_from_slice(&chunk[pos..n]);
                }
                if out_buf.len() >= 256 * 1024 {
                    if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), st); }
                    out_buf.clear();
                }
            }
            out_buf.push(sep);
            if out_buf.len() >= 256 * 1024 {
                if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), st); }
                out_buf.clear();
            }
        }
        if !out_buf.is_empty() {
            if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), st); }
        }
        return finish_w(Ok(()), st);
    }

    // Parallel mode: open all non-stdin files BEFORE reading stdin so missing files do not drain stdin.
    // Directory operands defer their `Is a directory` error to the row loop so valid columns still paste.
    let mut owned: Vec<Option<File>> = Vec::with_capacity(files.len());
    let mut is_dir_col: Vec<bool> = vec![false; files.len()];
    for (idx, f) in files.iter().enumerate() {
        if is_dev_stdin(f) {
            owned.push(None);
        } else {
            let p = path::resolve(cwd, f);
            if p.is_dir() {
                owned.push(None);
                is_dir_col[idx] = true;
                continue;
            }
            match File::open(&p) {
                Ok(file) => {
                    if file.metadata().is_ok_and(|m| m.is_dir()) {
                        owned.push(None);
                        is_dir_col[idx] = true;
                    } else {
                        owned.push(Some(file));
                    }
                }
                Err(e) => {
                    crate::applets::err_io(io, "paste", f, &e);
                    return 1;
                }
            }
        }
    }

    // Fast path for the common 2-file regular-file parallel paste (`paste -d: f1 f2` / `paste f1 f2`):
    // raw 256 KiB buffers + direct `&File` output with zero `BufReader`/`BufWriter` double-buffering.
    if files.len() == 2 && !is_dir_col[0] && !is_dir_col[1] && owned[0].is_some() && owned[1].is_some() {
        let mut f0 = owned[0].take().unwrap();
        let mut f1 = owned[1].take().unwrap();
        let d0 = delims[0];
        let mut b0 = vec![0u8; 256 * 1024];
        let mut b1 = vec![0u8; 256 * 1024];
        let (mut p0, mut e0, mut eof0) = (0usize, 0usize, false);
        let (mut p1, mut e1, mut eof1) = (0usize, 0usize, false);
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024 + 4096);
        let refill = |f: &mut File, buf: &mut Vec<u8>, p: &mut usize, e: &mut usize, eof: &mut bool| -> std::io::Result<()> {
            if *eof { return Ok(()); }
            let rem = *e - *p;
            if *p > 0 && rem > 0 {
                buf.copy_within(*p..*e, 0);
            }
            *p = 0;
            *e = rem;
            if *e == buf.len() {
                buf.resize(buf.len() * 2, 0);
            }
            loop {
                match f.read(&mut buf[*e..]) {
                    Ok(0) => { *eof = true; return Ok(()); }
                    Ok(n) => { *e += n; return Ok(()); }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            }
        };
        let next_rec = |f: &mut File, buf: &mut Vec<u8>, p: &mut usize, e: &mut usize, eof: &mut bool| -> std::io::Result<Option<(usize, usize)>> {
            loop {
                if *p < *e {
                    if let Some(rel) = memchr::memchr(sep, &buf[*p..*e]) {
                        let s = *p;
                        let end = s + rel;
                        *p = end + 1;
                        return Ok(Some((s, end)));
                    }
                    if *eof {
                        let s = *p;
                        let end = *e;
                        *p = end;
                        return Ok(Some((s, end)));
                    }
                } else if *eof {
                    return Ok(None);
                }
                refill(f, buf, p, e, eof)?;
            }
        };
        loop {
            // Tight inner loop while both buffers have remaining data containing `sep`.
            while p0 < e0 && p1 < e1 {
                let Some(r0) = memchr::memchr(sep, &b0[p0..e0]) else { break };
                let Some(r1) = memchr::memchr(sep, &b1[p1..e1]) else { break };
                out_buf.extend_from_slice(&b0[p0..p0 + r0]);
                if d0 != 0 { out_buf.push(d0); }
                out_buf.extend_from_slice(&b1[p1..p1 + r1]);
                out_buf.push(sep);
                p0 += r0 + 1;
                p1 += r1 + 1;
                if out_buf.len() >= 256 * 1024 {
                    if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), 0); }
                    out_buf.clear();
                }
            }
            let r0 = match next_rec(&mut f0, &mut b0, &mut p0, &mut e0, &mut eof0) {
                Ok(v) => v,
                Err(e) => {
                    if !out_buf.is_empty() { let _ = out_raw.write_all(&out_buf); }
                    crate::applets::err_io(io, "paste", &files[0], &e);
                    return 1;
                }
            };
            let r1 = match next_rec(&mut f1, &mut b1, &mut p1, &mut e1, &mut eof1) {
                Ok(v) => v,
                Err(e) => {
                    if !out_buf.is_empty() { let _ = out_raw.write_all(&out_buf); }
                    crate::applets::err_io(io, "paste", &files[1], &e);
                    return 1;
                }
            };
            if r0.is_none() && r1.is_none() {
                break;
            }
            if let Some((s, end)) = r0 {
                out_buf.extend_from_slice(&b0[s..end]);
            }
            if d0 != 0 { out_buf.push(d0); }
            if let Some((s, end)) = r1 {
                out_buf.extend_from_slice(&b1[s..end]);
            }
            out_buf.push(sep);
            if out_buf.len() >= 256 * 1024 {
                if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), 0); }
                out_buf.clear();
            }
        }
        if !out_buf.is_empty() {
            if let Err(e) = out_raw.write_all(&out_buf) { return finish_w(Err(e), 0); }
        }
        return finish_w(Ok(()), 0);
    }

    let mut stdin_rd = if files.iter().any(|f| is_dev_stdin(f)) {
        let Some(f) = io.fds[0].as_deref() else {
            io.err("paste: -: Bad file descriptor\n");
            return 1;
        };
        Some(BufReader::with_capacity(128 * 1024, f))
    } else {
        None
    };
    let mut readers: Vec<Option<BufReader<&File>>> = owned
        .iter()
        .map(|o| o.as_ref().map(|f| BufReader::with_capacity(128 * 1024, f)))
        .collect();
    let mut eof = vec![false; files.len()];
    let mut stdin_eof = false;
    let mut st = 0;
    let mut row_buf: Vec<u8> = Vec::with_capacity(256 * 1024 + 4096);
    #[inline(always)]
    fn append_record(rd: &mut BufReader<impl Read>, sep: u8, dst: &mut Vec<u8>) -> std::io::Result<bool> {
        let mut got = false;
        loop {
            let avail = match rd.fill_buf() {
                Ok(b) if b.is_empty() => return Ok(got),
                Ok(b) => b,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            got = true;
            if let Some(pos) = memchr::memchr(sep, avail) {
                dst.extend_from_slice(&avail[..pos]);
                rd.consume(pos + 1);
                return Ok(true);
            }
            let n = avail.len();
            dst.extend_from_slice(avail);
            rd.consume(n);
        }
    }
    let flush_prefix = |out: &mut &Stream, row_buf: &mut Vec<u8>, prefix_len: usize| -> std::io::Result<()> {
        if prefix_len > 0 {
            out.write_all(&row_buf[..prefix_len])?;
            row_buf.drain(..prefix_len);
        }
        Ok(())
    };
    loop {
        let mut row_start = row_buf.len();
        let mut any = false;
        for idx in 0..files.len() {
            if idx > 0 {
                let d = delims[(idx - 1) % delims.len()];
                if d != 0 {
                    row_buf.push(d);
                }
            }
            if is_dev_stdin(&files[idx]) {
                if !stdin_eof {
                    match append_record(stdin_rd.as_mut().unwrap(), sep, &mut row_buf) {
                        Ok(true) => any = true,
                        Ok(false) => stdin_eof = true,
                        Err(e) => {
                            let _ = flush_prefix(&mut out_raw, &mut row_buf, row_start);
                            crate::applets::err_io(io, "paste", &files[idx], &e);
                            return 1;
                        }
                    }
                }
            } else if !eof[idx] {
                if is_dir_col[idx] {
                    let _ = flush_prefix(&mut out_raw, &mut row_buf, row_start);
                    row_start = 0;
                    io.errf(format_args!("paste: {}: Is a directory\n", files[idx]));
                    st = 1;
                    eof[idx] = true;
                    continue;
                }
                match append_record(readers[idx].as_mut().unwrap(), sep, &mut row_buf) {
                    Ok(true) => any = true,
                    Ok(false) => eof[idx] = true,
                    Err(e) => {
                        let _ = flush_prefix(&mut out_raw, &mut row_buf, row_start);
                        crate::applets::err_io(io, "paste", &files[idx], &e);
                        return 1;
                    }
                }
            }
        }
        if !any {
            row_buf.truncate(row_start);
            break;
        }
        row_buf.push(sep);
        if row_buf.len() >= 256 * 1024 {
            if let Err(e) = out_raw.write_all(&row_buf) { return finish_w(Err(e), st); }
            row_buf.clear();
        }
    }
    if !row_buf.is_empty() {
        if let Err(e) = out_raw.write_all(&row_buf) { return finish_w(Err(e), st); }
    }
    finish_w(Ok(()), st)
}
