use super::*;

thread_local! {
    static SED_CMD_CACHE: std::cell::RefCell<Vec<((String, bool, bool), Vec<Cmd>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

enum SedParseErr {
    Syntax(String),
    MissingLabel(String),
}

fn collect_sed_labels<'a>(cmds: &'a [Cmd], labels: &mut std::collections::HashSet<&'a str>) {
    for c in cmds {
        match &c.action {
            Action::Label(l) => {
                labels.insert(l.as_str());
            }
            Action::Block(inner) => collect_sed_labels(inner, labels),
            _ => {}
        }
    }
}

fn check_sed_branch_labels(cmds: &[Cmd], labels: &std::collections::HashSet<&str>) -> Result<(), String> {
    for c in cmds {
        match &c.action {
            Action::Branch(Some(l)) | Action::BranchIf(Some(l), _) => {
                if !labels.contains(l.as_str()) {
                    return Err(l.clone());
                }
            }
            Action::Block(inner) => check_sed_branch_labels(inner, labels)?,
            _ => {}
        }
    }
    Ok(())
}

fn take_cached_sed_cmds(full_script: &str, ere: bool, c_locale: bool) -> Result<Vec<Cmd>, SedParseErr> {
    let hit = SED_CMD_CACHE.with(|c| {
        let mut v = c.borrow_mut();
        if let Some(pos) = v.iter().position(|((s, e, cl), _)| *e == ere && *cl == c_locale && s == full_script) {
            Some(v.swap_remove(pos).1)
        } else {
            None
        }
    });
    if let Some(mut cmds) = hit {
        reset_cmds(&mut cmds);
        return Ok(cmds);
    }
    let chars: Vec<char> = full_script.chars().collect();
    let mut pos = 0;
    let cmds = parse_cmds(&chars, &mut pos, ere, c_locale, false, 0).map_err(SedParseErr::Syntax)?;
    let mut labels = std::collections::HashSet::new();
    collect_sed_labels(&cmds, &mut labels);
    if let Err(missing) = check_sed_branch_labels(&cmds, &labels) {
        return Err(SedParseErr::MissingLabel(missing));
    }
    Ok(cmds)
}

fn return_cached_sed_cmds(full_script: String, ere: bool, c_locale: bool, mut cmds: Vec<Cmd>) {
    if full_script.len() > 4096 {
        return;
    }
    reset_cmds(&mut cmds);
    SED_CMD_CACHE.with(|c| {
        let mut v = c.borrow_mut();
        if v.len() >= 16 {
            v.remove(0);
        }
        v.push(((full_script, ere, c_locale), cmds));
    });
}

fn cmds_has_side_io(cmds: &[Cmd]) -> bool {
    for c in cmds {
        match &c.action {
            Action::WriteFile(_)
            | Action::WriteFirst(_)
            | Action::ReadFile(_)
            | Action::ReadLine(_)
            | Action::Exec(_) => return true,
            Action::Subst(sc) if sc.exec || sc.wfile.is_some() => return true,
            Action::Block(inner) if cmds_has_side_io(inner) => return true,
            _ => {}
        }
    }
    false
}

/// Zero-pipe / zero-thread in-memory `sed` for stdin-only `$(echo/printf ... | sed ...)`,
/// reusing compiled regexes/AST via `SED_CMD_CACHE` and avoiding 256 KiB streaming buffers.
/// Returns `None` on `-i`, `-f`, file operands, script file-I/O (`r`/`w`/`e`), or parse/option errors.
pub fn run_in_mem(args: &[String], input: &[u8], c_locale: bool, io: &Io, cwd: PathBuf) -> Option<(Vec<u8>, i32)> {
    let mut quiet = false;
    let mut ere = false;
    let mut sep = b'\n';
    let mut scripts: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut opts_done = false;
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        if opts_done || !a.starts_with('-') || a == "-" {
            files.push(a.to_string());
            i += 1;
            continue;
        }
        if a == "--" {
            opts_done = true;
            i += 1;
            continue;
        }
        if a == "--quiet" || a == "--silent" {
            quiet = true;
        } else if a == "--regexp-extended" {
            ere = true;
        } else if a == "--null-data" {
            sep = 0;
        } else if a == "--unbuffered" || a == "-u" || a == "--separate" || a == "-s" {
            // single stdin stream: -s is a no-op
        } else if a == "--expression" {
            i += 1;
            scripts.push(args.get(i)?.clone());
        } else if let Some(s) = a.strip_prefix("--expression=") {
            scripts.push(s.to_string());
        } else if !a.starts_with("--") {
            let bytes = a.as_bytes();
            let mut k = 1;
            while k < bytes.len() {
                match bytes[k] {
                    b'n' => quiet = true,
                    b'E' | b'r' => ere = true,
                    b'z' => sep = 0,
                    b's' | b'u' => {}
                    b'e' => {
                        if k + 1 < bytes.len() {
                            scripts.push(a[k + 1..].to_string());
                        } else {
                            i += 1;
                            scripts.push(args.get(i)?.clone());
                        }
                        break;
                    }
                    _ => return None,
                }
                k += 1;
            }
        } else {
            return None;
        }
        i += 1;
    }
    if scripts.is_empty() {
        if files.is_empty() {
            return None;
        }
        scripts.push(files.remove(0));
    }
    if !(files.is_empty() || (files.len() == 1 && files[0] == "-")) {
        return None;
    }
    if scripts.first().is_some_and(|s| s.starts_with("#n")) {
        quiet = true;
    }
    let full_script = if scripts.len() == 1 {
        scripts.pop().unwrap()
    } else {
        scripts.join("\n")
    };
    let mut cmds = take_cached_sed_cmds(&full_script, ere, c_locale).ok()?;
    if cmds_has_side_io(&cmds) {
        return_cached_sed_cmds(full_script, ere, c_locale, cmds);
        return None;
    }
    let mut out_buf = Vec::with_capacity(input.len() + 16);
    let mut unterminated = false;
    let mut src = match LineSource::from_bytes(input.to_vec(), sep, io) {
        Ok(s) => s,
        Err(_) => {
            return_cached_sed_cmds(full_script, ere, c_locale, cmds);
            return None;
        }
    };
    let res = run_stream_src(&mut cmds, quiet, sep, &mut src, &mut out_buf, cwd, io, &mut unterminated, &mut Vec::new(), None);
    return_cached_sed_cmds(full_script, ere, c_locale, cmds);
    match res {
        Ok(exit) => Some((out_buf, exit.code())),
        Err(e) => {
            io.errf(format_args!("sed: {}\n", e));
            Some((out_buf, sed_err_code(&e)))
        }
    }
}

#[inline(never)]
pub fn run_with_locale(args: Vec<String>, io: &Io, cwd: PathBuf, c_locale: bool) -> i32 {
    run_with_env(args, io, cwd, c_locale, None)
}

#[inline(never)]
pub fn run_with_env(
    args: Vec<String>,
    io: &Io,
    cwd: PathBuf,
    c_locale: bool,
    env_override: Option<Vec<(String, String)>>,
) -> i32 {
    let mut sandbox = false;
    let mut unbuffered = false;
    let mut quiet = false;
    let mut ere = false;
    let mut separate = false;
    let mut sep = b'\n';
    let mut in_place: Option<String> = None;
    let mut scripts: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut opts_done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if opts_done || !a.starts_with('-') || a == "-" {
            files.push(a.to_string());
            i += 1;
            continue;
        }
        if a == "--" {
            opts_done = true;
            i += 1;
            continue;
        }
        if a == "--quiet" || a == "--silent" {
            quiet = true;
        } else if a == "--regexp-extended" {
            ere = true;
        } else if a == "--null-data" {
            sep = 0;
        } else if a == "--separate" || a == "-s" {
            separate = true;
        } else if a == "--unbuffered" || a == "-u" {
            unbuffered = true;
        } else if a == "--sandbox" {
            sandbox = true;
        } else if a == "--in-place" {
            in_place = Some(String::new());
        } else if let Some(suf) = a.strip_prefix("--in-place=") {
            in_place = Some(suf.to_string());
        } else if a == "--expression" {
            i += 1;
            match args.get(i) {
                Some(s) => scripts.push(s.clone()),
                None => {
                    io.err("sed: option '--expression' requires an argument\n");
                    return 1;
                }
            }
        } else if let Some(s) = a.strip_prefix("--expression=") {
            scripts.push(s.to_string());
        } else if a == "--file" {
            i += 1;
            match args.get(i) {
                Some(f) => match read_script_file(&cwd, f, io) {
                    Ok(s) => scripts.push(s),
                    Err(e) => {
                        io.errf(format_args!("sed: {}\n", e));
                        return 1;
                    }
                },
                None => {
                    io.err("sed: option '--file' requires an argument\n");
                    return 1;
                }
            }
        } else if let Some(f) = a.strip_prefix("--file=") {
            match read_script_file(&cwd, f, io) {
                Ok(s) => scripts.push(s),
                Err(e) => {
                    io.errf(format_args!("sed: {}\n", e));
                    return 1;
                }
            }
        } else if a == "--version" {
            io.out("sed (flash-sh)\n");
            return 0;
        } else if a == "--help" {
            io.out("Usage: sed [OPTION]... {script} [input-file]...\n");
            return 0;
        } else if !a.starts_with("--") {
            let bytes = a.as_bytes();
            let mut k = 1;
            while k < bytes.len() {
                match bytes[k] {
                    b'n' => quiet = true,
                    b'E' | b'r' => ere = true,
                    b'z' => sep = 0,
                    b's' => separate = true,
                    b'u' => unbuffered = true,
                    b'i' => {
                        in_place = Some(a[k + 1..].to_string());
                        break;
                    }
                    b'e' => {
                        if k + 1 < bytes.len() {
                            scripts.push(a[k + 1..].to_string());
                        } else {
                            i += 1;
                            match args.get(i) {
                                Some(s) => scripts.push(s.clone()),
                                None => {
                                    io.err("sed: option requires an argument -- 'e'\n");
                                    return 1;
                                }
                            }
                        }
                        break;
                    }
                    b'f' => {
                        let f = if k + 1 < bytes.len() {
                            a[k + 1..].to_string()
                        } else {
                            i += 1;
                            match args.get(i) {
                                Some(s) => s.clone(),
                                None => {
                                    io.err("sed: option requires an argument -- 'f'\n");
                                    return 1;
                                }
                            }
                        };
                        match read_script_file(&cwd, &f, io) {
                            Ok(s) => scripts.push(s),
                            Err(e) => {
                                io.errf(format_args!("sed: {}\n", e));
                                return 1;
                            }
                        }
                        break;
                    }
                    c => {
                        crate::applets::err_invalid_opt(io, "sed", c as char);
                        return 1;
                    }
                }
                k += 1;
            }
        } else {
            crate::applets::err_unrec_opt(io, "sed", a);
            return 1;
        }
        i += 1;
    }

    if scripts.is_empty() {
        if files.is_empty() {
            io.err("sed: no input script\n");
            return 1;
        }
        scripts.push(files.remove(0));
    }

    if scripts.first().is_some_and(|s| s.starts_with("#n")) {
        quiet = true;
    }
    let full_script = if scripts.len() == 1 { scripts.pop().unwrap() } else { scripts.join("\n") };
    let mut cmds = match take_cached_sed_cmds(&full_script, ere, c_locale) {
        Ok(c) => c,
        Err(SedParseErr::MissingLabel(lbl)) => {
            io.errf(format_args!("sed: can't find label for jump to `{}'\n", lbl));
            return 4;
        }
        Err(SedParseErr::Syntax(e)) => {
            io.errf(format_args!("sed: -e expression #1: {}\n", e));
            return 1;
        }
    };

    if sandbox && cmds_has_side_io(&cmds) {
        io.err("sed: e/r/w commands disabled in sandbox mode\n");
        return 1;
    }
    let mut wfiles = Vec::new();
    if let Some(ref suf) = in_place {
        if files.is_empty() {
            io.err("sed: -i requires at least one file\n");
            return 1;
        }
        let mut exit_code = 0;
        for fname in &files {
            let p = match path::resolve_checked(&cwd, fname) {
                Ok(p) => p,
                Err(e) => {
                    io.errf(format_args!("sed: {}\n", sed_cant_read(Path::new(fname), &e)));
                    exit_code = 2;
                    continue;
                }
            };
            let orig_perms = std::fs::symlink_metadata(&p).ok().map(|m| m.permissions());
            let mut out_buf: Vec<u8> = Vec::new();
            reset_cmds(&mut cmds);
            let mut unterminated = false;
            let r = match try_fast_subst(&cmds, quiet, sep, &[Some(p.clone())], None, &mut out_buf, io, true)
                .or_else(|| try_fast_trans(&cmds, quiet, sep, &[Some(p.clone())], None, &mut out_buf, io, true))
                // The two-command print fast path can quit. Use the interpreter to distinguish
                // that from EOF before deciding whether to edit another file.
                .or_else(|| {
                    if cmds.len() == 1 {
                        try_fast_range_print(&cmds, quiet, sep, &[Some(p.clone())], None, &mut out_buf, io, true)
                    } else {
                        None
                    }
                })
                .or_else(|| try_fast_range_delete(&cmds, quiet, sep, &[Some(p.clone())], None, &mut out_buf, io, true))
                .or_else(|| try_fast_regex_filter(&cmds, quiet, sep, &[Some(p.clone())], None, &mut out_buf, io, true))
            {
                Some(res) => res.map(StreamExit::Complete),
                None => run_stream(&mut cmds, quiet, sep, vec![(fname.clone(), Some(p.clone()))], None, &mut out_buf, cwd.clone(), io, true, &mut unterminated, &mut wfiles, env_override.as_deref()),
            };
            match r {
                Ok(exit) => {
                    if let Err(e) = write_in_place(&cwd, &p, fname, suf, orig_perms, &out_buf) {
                        io.errf(format_args!("sed: {}\n", e));
                        exit_code = 2;
                        if matches!(exit, StreamExit::Quit(_)) {
                            return exit_code;
                        }
                    }
                    if let StreamExit::Quit(code) = exit {
                        return if code == 0 { exit_code } else { code };
                    }
                }
                Err(e) => {
                    io.errf(format_args!("sed: {}\n", e));
                    exit_code = sed_err_code(&e);
                }
            }
        }
        return exit_code;
    }

    let has_non_stdin_dev_fd = files.iter().any(|f| sed_dev_fd(f).is_some_and(|n| n != 0));
    let inputs: Vec<(String, Option<PathBuf>)> = if files.is_empty() {
        vec![("-".to_string(), None)]
    } else {
        files
            .iter()
            .map(|f| {
                if f == "-" || sed_dev_fd(f) == Some(0) {
                    (f.clone(), None)
                } else {
                    (f.clone(), Some(path::resolve(&cwd, f)))
                }
            })
            .collect()
    };
    let fast_inputs: Vec<Option<PathBuf>> = inputs.iter().map(|(_, p)| p.clone()).collect();
    let stdin_f = if inputs.iter().any(|(_, x)| x.is_none()) {
        io.fds[0].as_deref().and_then(|f| f.try_clone().ok())
    } else {
        None
    };
    let out_fd = match io.fds[1].as_deref() {
        Some(f) => f,
        None => return 1,
    };
    let mut out = BufWriter::with_capacity(if unbuffered { 0 } else { 64 * 1024 }, out_fd);

    // -s / --separate: treat each input file independently (reset line_no, ranges, $ EOF)
    if separate && inputs.len() > 1 {
        let mut stdin_opt = stdin_f;
        let mut exit_code = 0;
        let mut unterminated_out = false;
        for inp in inputs {
            reset_cmds(&mut cmds);
            let this_stdin = if inp.1.is_none() { stdin_opt.take() } else { None };
            let r = run_stream(&mut cmds, quiet, sep, vec![inp], this_stdin, &mut out, cwd.clone(), io, false, &mut unterminated_out, &mut wfiles, env_override.as_deref());
            match r {
                Ok(StreamExit::Quit(code)) => return if code == 0 { exit_code } else { code },
                Ok(StreamExit::Complete(141)) => return 141,
                Ok(StreamExit::Complete(code)) if code != 0 => exit_code = code,
                Ok(_) => {}
                Err(e) => {
                    io.errf(format_args!("sed: {}\n", e));
                    exit_code = sed_err_code(&e);
                }
            }
        }
        let _ = out.flush();
        return exit_code;
    }

    let mut unterminated_out = false;
    let text_pipe = sep == b'\n' && stdin_f.as_ref().is_some_and(crate::applets::pipe_text::active);
    let r = match if unbuffered || has_non_stdin_dev_fd || text_pipe {
        None
    } else {
        try_fast_subst(&cmds, quiet, sep, &fast_inputs, stdin_f.as_ref().and_then(|f| f.try_clone().ok()), &mut out, io, false)
            .or_else(|| try_fast_trans(&cmds, quiet, sep, &fast_inputs, stdin_f.as_ref().and_then(|f| f.try_clone().ok()), &mut out, io, false))
            .or_else(|| try_fast_range_print(&cmds, quiet, sep, &fast_inputs, stdin_f.as_ref().and_then(|f| f.try_clone().ok()), &mut out, io, false))
            .or_else(|| try_fast_range_delete(&cmds, quiet, sep, &fast_inputs, stdin_f.as_ref().and_then(|f| f.try_clone().ok()), &mut out, io, false))
            .or_else(|| try_fast_regex_filter(&cmds, quiet, sep, &fast_inputs, stdin_f.as_ref().and_then(|f| f.try_clone().ok()), &mut out, io, false))
    } {
        Some(res) => res,
        None => run_stream(&mut cmds, quiet, sep, inputs, stdin_f, &mut out, cwd, io, false, &mut unterminated_out, &mut wfiles, env_override.as_deref()).map(StreamExit::code),
    };
    let rc = match r {
        Ok(code) => code,
        Err(e) => {
            let _ = out.flush();
            io.errf(format_args!("sed: {}\n", e));
            sed_err_code(&e)
        }
    };
    return_cached_sed_cmds(full_script, ere, c_locale, cmds);
    rc
}
