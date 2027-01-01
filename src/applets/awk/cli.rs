use super::*;

// ===================================================================== entry points

pub fn main(args: Vec<String>) -> i32 {
    let io = Io::from_std();
    run(args, &io, std::env::current_dir().unwrap_or_default())
}

/// Zero-pipe / zero-thread in-memory `awk` for stdin-only `$(echo/printf ... | awk ...)`:
/// skips `std::env::vars_os()`, 256 KiB `BufReader`, 64 KiB `BufWriter`, OS pipes, and threads.
/// Returns `None` if files, `-f`, `ENVIRON`, `system`, `getline`, `|`, or `ARGV` appear (caller falls back).
pub fn run_in_mem(args: &[String], input: &[u8], io: &Io, cwd: std::path::PathBuf) -> Option<(Vec<u8>, i32)> {
    let mut fs: Option<String> = None;
    let mut assigns: Vec<(String, String)> = vec![];
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            i += 1;
            break;
        }
        if let Some(rest) = a.strip_prefix("-F") {
            if rest.is_empty() {
                i += 1;
                fs = Some(args.get(i)?.clone());
            } else {
                fs = Some(rest.to_string());
            }
        } else if let Some(rest) = a.strip_prefix("-v") {
            let kv = if rest.is_empty() {
                i += 1;
                args.get(i)?.clone()
            } else {
                rest.to_string()
            };
            let (k, v) = kv.split_once('=')?;
            if k == "ENVIRON" {
                return None;
            }
            assigns.push((k.to_string(), unescape(v)));
        } else if a.starts_with('-') && a.len() > 1 {
            if a == "--posix" || a == "--traditional" {
                // accepted
            } else {
                return None;
            }
        } else {
            break;
        }
        i += 1;
    }
    let src = args.get(i)?;
    i += 1;
    if i < args.len() {
        return None;
    }
    if src.contains("ENVIRON")
        || src.contains("system")
        || src.contains("getline")
        || src.contains("ARGV")
        || src.contains('|')
    {
        return None;
    }
    let toks = lex(src).ok()?;
    let mut p = Parser { t: toks, p: 0, regexes: vec![], no_gt: 0, no_in: 0, block_ctx: 0, in_func: false, loop_depth: 0, switch_depth: 0 };
    let prog = p.program().ok()?;
    let mut regs = Vec::with_capacity(prog.regexes.len());
    for r in &prog.regexes {
        regs.push(Rc::new(compile_awk_re(r, false).ok()?));
    }
    let mut it = Interp {
        prog: &prog,
        regs,
        dyn_re: crate::applets::grep::BoundedReCache::new(256),
        globals: Globals::default(),
        sp: Specials::default(),
        frames: vec![],
        frame_pool: Vec::new(),
        fields: vec![String::new()],
        fields_valid: true,
        record_valid: true,
        field_spans: Vec::new(),
        span_cursor: 0,
        span_fs: None,
        span_done: false,
        csv: false,
        field_mode: 0,
        nf: 0,
        out: Some(AwkOut::Mem(Vec::with_capacity(64))),
        mem_stdin: Some(input.to_vec()),
        outs: Vec::new(),
        ins: Vec::new(),
        io,
        cwd,
        env_override: None,
        argv_idx: 1,
        any_file_opened: false,
        stdin_fallback_done: false,
        cur: None,
        file_active: false,
        rec_buf: Vec::new(),
        fmt_buf: String::new(),
        fmt_args: Vec::new(),
        fmt_cache: None,
        sub_buf: String::new(),
        fpat_cache: None,
        fs_cache: None,
        patsplit_cache: None,
        fw_cache: None,
        rs_cache: None,
        forin_hint: None,
        range_on: vec![false; prog.rules.len()],
        rand_seed: 0.0,
        rng: 0x2545F4914F6CDD1D,
        exiting: None,
        open_err: false,
        broken: false,
    };
    let g = &mut it.globals;
    for (k, v) in [("FS", " "), ("FPAT", ""), ("FIELDWIDTHS", ""), ("OFS", " "), ("ORS", "\n"), ("RS", "\n"), ("RT", ""), ("SUBSEP", "\x1c"), ("CONVFMT", "%.6g"), ("OFMT", "%.6g"), ("FILENAME", ""), ("ERRNO", "")] {
        g.insert(k.into(), Cell::Scalar(val_str_ref(v)));
    }
    for k in ["NR", "FNR", "RSTART", "IGNORECASE"] {
        g.insert(k.into(), Cell::Scalar(Val::Num(0.0)));
    }
    g.insert("RLENGTH".into(), Cell::Scalar(Val::Num(-1.0)));
    g.insert("ENVIRON".into(), Cell::Array(Rc::new(RefCell::new(OrdMap::default()))));
    let argv: Arr = Rc::new(RefCell::new(OrdMap::default()));
    argv.borrow_mut().set("0".into(), val_str_ref("awk"));
    g.insert("ARGV".into(), Cell::Array(argv));
    g.insert("ARGC".into(), Cell::Scalar(Val::Num(1.0)));
    g.insert("ARGIND".into(), Cell::Scalar(Val::Num(0.0)));
    g.insert("PROCINFO".into(), Cell::Array(Rc::new(RefCell::new(OrdMap::default()))));
    it.sp = Specials {
        nr: g.slot_of("NR"),
        fnr: g.slot_of("FNR"),
        fs: g.slot_of("FS"),
        fpat: g.slot_of("FPAT"),
        fieldwidths: g.slot_of("FIELDWIDTHS"),
        ignorecase: g.slot_of("IGNORECASE"),
        rs: g.slot_of("RS"),
        rt: g.slot_of("RT"),
        ofs: g.slot_of("OFS"),
        ors: g.slot_of("ORS"),
        convfmt: g.slot_of("CONVFMT"),
        ofmt: g.slot_of("OFMT"),
        subsep: g.slot_of("SUBSEP"),
        rstart: g.slot_of("RSTART"),
        rlength: g.slot_of("RLENGTH"),
        procinfo: g.slot_of("PROCINFO"),
    };
    if let Some(f) = fs {
        let f = if f == "t" { "\t".to_string() } else { unescape(&f) };
        it.globals.insert("FS".into(), Cell::Scalar(val_str(f)));
    }
    for (k, v) in assigns {
        it.set_var(&k, strnum(&v));
    }
    let st = it.run();
    let out_bytes = match it.out.take() {
        Some(AwkOut::Mem(v)) => v,
        _ => Vec::new(),
    };
    Some((out_bytes, st))
}

/// `awk [-F fs] [-v var=val]... [-f progfile | 'prog'] [file|var=val]...`
pub fn run(args: Vec<String>, io: &Io, cwd: std::path::PathBuf) -> i32 {
    run_with_env(args, io, cwd, None)
}

pub fn run_with_env(args: Vec<String>, io: &Io, cwd: std::path::PathBuf, env_override: Option<Vec<(String, String)>>) -> i32 {
    let mut csv = false;
    let mut fs: Option<String> = None;
    let mut assigns: Vec<(String, String)> = vec![];
    let mut progfiles: Vec<String> = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            i += 1;
            break;
        }
        if a == "--version" || a == "-V" {
            io.out(concat!("flash-sh awk (POSIX awk subset + common gawk extensions) ", env!("CARGO_PKG_VERSION"), "\n"));
            return 0;
        }
        if a == "--csv" || a == "-k" {
            csv = true;
        } else if let Some(rest) = a.strip_prefix("-F") {
            if rest.is_empty() {
                i += 1;
                fs = args.get(i).cloned();
            } else {
                fs = Some(rest.to_string());
            }
        } else if let Some(rest) = a.strip_prefix("-v") {
            let kv = if rest.is_empty() {
                i += 1;
                args.get(i).cloned().unwrap_or_default()
            } else {
                rest.to_string()
            };
            match kv.split_once('=') {
                Some((k, v)) => assigns.push((k.to_string(), unescape(v))),
                None => {
                    io.errf(format_args!("awk: `{}' argument to `-v' not in `var=value' form\n", kv));
                    return 2;
                }
            }
        } else if let Some(rest) = a.strip_prefix("-f") {
            if rest.is_empty() {
                i += 1;
                progfiles.push(args.get(i).cloned().unwrap_or_default());
            } else {
                progfiles.push(rest.to_string());
            }
        } else if a.starts_with('-') && a.len() > 1 && a != "-" {
            if a == "--posix" || a == "--traditional" || a == "-e" {
                if a == "-e" {
                    i += 1;
                    if let Some(p) = args.get(i) {
                        progfiles.push(format!("\u{0}{}", p));
                    }
                }
            } else {
                io.errf(format_args!("awk: unknown option {}\n", a));
                return 2;
            }
        } else {
            break;
        }
        i += 1;
    }
    let src = if progfiles.is_empty() {
        match args.get(i) {
            Some(p) => {
                i += 1;
                p.clone()
            }
            None => {
                io.err("usage: awk [-F fs][-v var=value][prog | -f progfile][file ...]\n");
                return 2;
            }
        }
    } else {
        let mut s = String::new();
        for p in &progfiles {
            if let Some(inline) = p.strip_prefix('\u{0}') {
                s.push_str(inline);
            } else if let Some(fd_num) = if p == "-" { Some(0) } else { awk_dev_fd(p) } {
                let mut b = Vec::new();
                let res = if let Some(fd) = io.get_fd(fd_num) {
                    let mut r = &**fd;
                    std::io::Read::read_to_end(&mut r, &mut b)
                } else if cfg!(windows) || fd_num <= 2 {
                    Err(std::io::Error::new(std::io::ErrorKind::NotFound, "Bad file descriptor"))
                } else {
                    std::fs::read(crate::path::resolve(&cwd, p)).map(|v| {
                        let n = v.len();
                        b = v;
                        n
                    })
                };
                match res {
                    Ok(_) => s.push_str(&bytes_to_string(b)),
                    Err(e) => {
                        io.errf(format_args!("awk: fatal: can't open source file `{}' for reading: {}\n", p, crate::shell::io_err_text(&e)));
                        return 2;
                    }
                }
            } else {
                match std::fs::read(crate::path::resolve(&cwd, p)) {
                    Ok(b) => s.push_str(&bytes_to_string(b)),
                    Err(e) => {
                        io.errf(format_args!("awk: fatal: can't open source file `{}' for reading: {}\n", p, crate::shell::io_err_text(&e)));
                        return 2;
                    }
                }
            }
            s.push('\n');
        }
        s
    };
    let files: Vec<String> = args[i.min(args.len())..].to_vec();
    let toks = match lex(&src) {
        Ok(t) => t,
        Err(e) => {
            io.errf(format_args!("awk: {}\n", e));
            return 1;
        }
    };
    let mut p = Parser { t: toks, p: 0, regexes: vec![], no_gt: 0, no_in: 0, block_ctx: 0, in_func: false, loop_depth: 0, switch_depth: 0 };
    let prog = match p.program() {
        Ok(pr) => pr,
        Err(e) => {
            io.errf(format_args!("awk: {}\n", e));
            return 1;
        }
    };
    let mut regs = vec![];
    for r in &prog.regexes {
        match compile_awk_re(r, false) {
            Ok(x) => regs.push(Rc::new(x)),
            Err(e) => {
                io.errf(format_args!("awk: {}\n", e));
                return 2;
            }
        }
    }
    let out = io.fds[1].as_deref().map(|f| AwkOut::File(std::io::BufWriter::with_capacity(64 * 1024, f)));
    let mut it = Interp {
        prog: &prog,
        regs,
        dyn_re: crate::applets::grep::BoundedReCache::new(2048),
        globals: Globals::default(),
        sp: Specials::default(),
        frames: vec![],
        frame_pool: Vec::new(),
        fields: vec![String::new()],
        fields_valid: true,
        record_valid: true,
        field_spans: Vec::new(),
        span_cursor: 0,
        span_fs: None,
        span_done: false,
        csv,
        field_mode: 0,
        nf: 0,
        out,
        mem_stdin: None,
        outs: Vec::new(),
        ins: Vec::new(),
        io,
        cwd,
        env_override,
        argv_idx: 1,
        any_file_opened: false,
        stdin_fallback_done: false,
        cur: None,
        file_active: false,
        rec_buf: Vec::new(),
        fmt_buf: String::new(),
        fmt_args: Vec::new(),
        fmt_cache: None,
        sub_buf: String::new(),
        fpat_cache: None,
        fs_cache: None,
        patsplit_cache: None,
        fw_cache: None,
        rs_cache: None,
        forin_hint: None,
        range_on: vec![false; prog.rules.len()],
        rand_seed: 0.0,
        rng: 0x2545F4914F6CDD1D,
        exiting: None,
        open_err: false,
        broken: false,
    };
    let g = &mut it.globals;
    for (k, v) in [("FS", " "), ("FPAT", ""), ("FIELDWIDTHS", ""), ("OFS", " "), ("ORS", "\n"), ("RS", "\n"), ("RT", ""), ("SUBSEP", "\x1c"), ("CONVFMT", "%.6g"), ("OFMT", "%.6g"), ("FILENAME", ""), ("ERRNO", "")] {
        g.insert(k.into(), Cell::Scalar(val_str_ref(v)));
    }
    for k in ["NR", "FNR", "RSTART", "IGNORECASE"] {
        g.insert(k.into(), Cell::Scalar(Val::Num(0.0)));
    }
    g.insert("RLENGTH".into(), Cell::Scalar(Val::Num(-1.0)));
    let env: Arr = Rc::new(RefCell::new(OrdMap::default()));
    let need_env = src.contains("ENVIRON")
        || assigns.iter().any(|(k, _)| k == "ENVIRON")
        || (it.env_override.is_some() && (src.contains("strftime") || src.contains("mktime")));
    if need_env {
        if let Some(ref ev) = it.env_override {
            for (k, v) in ev {
                env.borrow_mut().set(k.clone(), strnum(v));
            }
        } else {
            let inherited_encoded = crate::shell::INHERITED_ENCODED.load(std::sync::atomic::Ordering::Relaxed);
            for (k, v) in std::env::vars_os() {
                let val = crate::shell::encode_os_str(&v, inherited_encoded);
                env.borrow_mut().set(k.to_string_lossy().into_owned(), strnum(&val));
            }
        }
    }
    g.insert("ENVIRON".into(), Cell::Array(env));
    let argv: Arr = Rc::new(RefCell::new(OrdMap::default()));
    argv.borrow_mut().set("0".into(), val_str_ref("awk"));
    for (k, f) in files.iter().enumerate() {
        argv.borrow_mut().set((k + 1).to_string(), strnum(f));
    }
    g.insert("ARGV".into(), Cell::Array(argv));
    g.insert("ARGC".into(), Cell::Scalar(Val::Num((files.len() + 1) as f64)));
    g.insert("ARGIND".into(), Cell::Scalar(Val::Num(0.0)));
    let procinfo: Arr = Rc::new(RefCell::new(OrdMap::default()));
    if csv { procinfo.borrow_mut().set("CSV".into(), Val::Num(1.0)); }
    g.insert("PROCINFO".into(), Cell::Array(procinfo));
    it.sp = Specials {
        nr: g.slot_of("NR"),
        fnr: g.slot_of("FNR"),
        fs: g.slot_of("FS"),
        fpat: g.slot_of("FPAT"),
        fieldwidths: g.slot_of("FIELDWIDTHS"),
        ignorecase: g.slot_of("IGNORECASE"),
        rs: g.slot_of("RS"),
        rt: g.slot_of("RT"),
        ofs: g.slot_of("OFS"),
        ors: g.slot_of("ORS"),
        convfmt: g.slot_of("CONVFMT"),
        ofmt: g.slot_of("OFMT"),
        subsep: g.slot_of("SUBSEP"),
        rstart: g.slot_of("RSTART"),
        rlength: g.slot_of("RLENGTH"),
        procinfo: g.slot_of("PROCINFO"),
    };
    let g = &mut it.globals;
    if let Some(f) = fs {
        if csv { io.err("awk: warning: assignment to FS has no effect when using --csv\n"); }
        let f = if f == "t" { "\t".to_string() } else { unescape(&f) };
        g.insert("FS".into(), Cell::Scalar(val_str(f)));
    }
    for (k, v) in assigns {
        it.set_var(&k, strnum(&v));
    }
    it.run()
}
