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
    let sh = shell::Shell::new();
    let mut cmd = match sh.build_command(args, &[]) {
        Ok(cmd) => cmd,
        Err((code, msg)) => {
            eprintln!("nohup: {msg}");
            return code;
        }
    };
    let result = (|| -> io::Result<std::process::ExitStatus> {
        let mut streams = shell::Io::from_std();
        if io::stdin().is_terminal() {
            streams.fds[0] = None;
        }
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
            streams.fds[1] = Some(std::sync::Arc::new(file.into()));
        }
        if io::stderr().is_terminal() {
            streams.fds[2] = streams.fds[1].clone();
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            use std::process::Stdio;
            let endpoint = |i: usize| -> io::Result<Stdio> {
                Ok(match &streams.fds[i] {
                    Some(file) => Stdio::from(file.try_clone()?),
                    None => Stdio::null(),
                })
            };
            cmd.stdin(endpoint(0)?)
                .stdout(endpoint(1)?)
                .stderr(endpoint(2)?);
            unsafe {
                if libc::signal(libc::SIGHUP, libc::SIG_IGN) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
            }
            // Replace the wrapper so signals and status belong to the real command.
            Err(cmd.exec())
        }
        #[cfg(windows)]
        {
            // Detach only this wrapper, after replacing console endpoints. Use
            // the standard supervised launch so a killed wrapper or a short-lived
            // root cannot leave unowned descendants on the host.
            unsafe {
                windows_sys::Win32::System::Console::FreeConsole();
            }
            let mut child = shell::spawn_with_io_keep(
                &mut cmd,
                &streams,
                crate::proc::CommandKind::External,
                Some(false),
            )?;
            let result = child.wait();
            crate::proc::unregister(child.id());
            result
        }
    })();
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
