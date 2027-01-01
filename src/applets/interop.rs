//! Streaming migration tools. These run in their own applet process.
use crate::{path, shell};
use std::fs::OpenOptions;
use std::io::{self, BufRead, IsTerminal, Write};

pub fn run(name: &str, args: &[String]) -> i32 {
    if matches!(name, "gzip" | "gunzip") {
        return super::gzip::run(name, args);
    }
    if name == "nohup" {
        return nohup(args);
    }
    match envsubst(args) {
        Ok(()) => 0,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 141,
        Err(e) => {
            eprintln!("{name}: {e}");
            1
        }
    }
}

fn envsubst(args: &[String]) -> io::Result<()> {
    let list = args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "-v" | "--variables"));
    let fmt = if list || args.first().is_some_and(|a| a == "--") {
        &args[1..]
    } else {
        args
    };
    if fmt.len() > 1
        || list && fmt.is_empty()
        || fmt.len() == args.len() && fmt.first().is_some_and(|a| a.starts_with('-'))
    {
        return Err(io::Error::other("expected [-v] [SHELL-FORMAT]"));
    }
    let re =
        regex::bytes::Regex::new(r"\$(?:([a-zA-Z_][a-zA-Z_0-9]*)|\{([a-zA-Z_][a-zA-Z_0-9]*)\})")
            .unwrap();
    fn key<'a>(c: &regex::bytes::Captures<'a>) -> &'a str {
        std::str::from_utf8(c.get(1).or_else(|| c.get(2)).unwrap().as_bytes()).unwrap()
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut allowed = std::collections::HashSet::new();
    if let Some(s) = fmt.first() {
        for c in re.captures_iter(s.as_bytes()) {
            if list {
                writeln!(out, "{}", key(&c))?;
            }
            allowed.insert(key(&c));
        }
    }
    if !list {
        let mut input = io::stdin().lock();
        let mut row = Vec::new();
        loop {
            row.clear();
            if input.read_until(b'\n', &mut row)? == 0 {
                break;
            }
            let mut pos = 0;
            for c in re.captures_iter(&row) {
                let name = key(&c);
                if !fmt.is_empty() && !allowed.contains(name) {
                    continue;
                }
                let m = c.get(0).unwrap();
                out.write_all(&row[pos..m.start()])?;
                if let Some(v) = std::env::var_os(name) {
                    out.write_all(&shell::decode_raw_bytes(&shell::encode_os_str(&v, true)))?;
                }
                pos = m.end();
            }
            out.write_all(&row[pos..])?;
        }
    }
    out.flush()
}

fn nohup(args: &[String]) -> i32 {
    let args = if args.first().is_some_and(|s| s == "--") {
        &args[1..]
    } else {
        args
    };
    if args.is_empty() {
        eprintln!("nohup: missing command");
        return 125;
    }
    let sh = shell::Shell::new("nohup", vec![]);
    let mut cmd = match sh.build_command(args, &[]) {
        Ok(cmd) => cmd,
        Err((code, msg)) => {
            eprintln!("nohup: {msg}");
            return code;
        }
    };
    let start = |cmd: &mut std::process::Command, failed_create: &mut bool| -> io::Result<_> {
        if io::stdin().is_terminal() {
            cmd.stdin(std::process::Stdio::null());
        }
        let mut log = None;
        if io::stdout().is_terminal() {
            let open = |p: &std::path::Path| {
                let mut o = OpenOptions::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    o.mode(0o600);
                }
                o.create(true).append(true).open(p.join("nohup.out"))
            };
            let file = open(&sh.cwd).or_else(|e| match sh.get_str("HOME") {
                Some(h) => open(&path::resolve(&sh.cwd, &h)),
                None => Err(e),
            })?;
            cmd.stdout(file.try_clone()?);
            log = Some(file);
        }
        if io::stderr().is_terminal() {
            if let Some(file) = log {
                cmd.stderr(file);
            } else {
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsHandle;
                    cmd.stderr(io::stdout().as_handle().try_clone_to_owned()?);
                }
                #[cfg(unix)]
                {
                    use std::os::fd::AsFd;
                    cmd.stderr(io::stdout().as_fd().try_clone_to_owned()?);
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                cmd.pre_exec(|| {
                    if libc::signal(libc::SIGHUP, libc::SIG_IGN) == libc::SIG_ERR {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(
                windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP
                    | windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
            );
        }
        // Separate a launch failure from errors waiting for a running script.
        let mut child = cmd.spawn().inspect_err(|_| *failed_create = true)?;
        child.wait()
    };
    #[cfg(windows)]
    let result = if crate::powershell::script(&cmd) {
        crate::powershell::launch(&cmd, start)
    } else {
        start(&mut cmd, &mut false)
    };
    #[cfg(not(windows))]
    let result = start(&mut cmd, &mut false);
    match result {
        Ok(st) => crate::proc::status_code(st),
        Err(e) => {
            eprintln!("nohup: {e}");
            if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}
