use super::{err_io, err_msg, err_unrec_opt};
use crate::{path, shell::Io};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;

fn transform(
    reader: &mut dyn BufRead,
    name: &str,
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut reversed = String::new();
    let mut first = true;
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "NUL byte in text",
            ));
        }
        let text = std::str::from_utf8(&line)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "expected UTF-8 text"))?;
        let (body, bom) = if first {
            text.strip_prefix('\u{feff}')
                .map_or((text, ""), |s| (s, "\u{feff}"))
        } else {
            (text, "")
        };
        first = false;
        let (body, ending) = if let Some(s) = body.strip_suffix("\r\n") {
            (s, "\r\n")
        } else if let Some(s) = body.strip_suffix('\n') {
            (s, "\n")
        } else {
            (body, "")
        };
        if !bom.is_empty() {
            write(bom.as_bytes())?;
        }
        if name == "rev" {
            reversed.clear();
            reversed.extend(body.graphemes(true).rev().flat_map(str::chars));
            write(reversed.as_bytes())?;
        } else {
            write(body.as_bytes())?;
        }
        if !ending.is_empty() {
            let e = match name {
                "dos2unix" => "\n",
                "unix2dos" => "\r\n",
                _ => ending,
            };
            write(e.as_bytes())?;
        }
    }
}

// Publish only a complete conversion. A hard link creates the requested new
// name atomically and fails if an existing file or link won a race with us.
fn convert_new(name: &str, src: &str, dst: &str, cwd: &Path) -> io::Result<()> {
    let dest = path::resolve_checked(cwd, dst)?;
    if dest.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let source = File::open(path::resolve_checked(cwd, src)?)?;
    if !source.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular input file"));
    }
    let mut tmp = dest.clone();
    for n in 0..64 {
        tmp.set_file_name(format!(".fsh-convert-{}-{n}", std::process::id()));
        let output = match crate::umask::open_create(
            &tmp,
            std::fs::OpenOptions::new().write(true).create_new(true),
        ) {
            Ok(output) => output,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = (|| {
            let mut writer = BufWriter::new(output);
            transform(&mut BufReader::new(source), name, |row| {
                writer.write_all(row)
            })?;
            writer.flush()?;
            drop(writer);
            std::fs::hard_link(&tmp, &dest)
        })();
        let cleanup = std::fs::remove_file(&tmp);
        return result.and(cleanup);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn run(name: &str, args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut stdout = name == "rev";
    let mut new_file = false;
    let mut done = false;
    let mut files = Vec::new();
    for a in args {
        match a.as_str() {
            "--" if !done => done = true,
            "--help" if !done => {
                let msg = if name == "rev" {
                    "Usage: rev [FILE|-]...\nReverse each UTF-8 line by grapheme cluster.\n"
                } else {
                    "Usage: dos2unix|unix2dos [--stdout] [FILE|-]...\nConvert UTF-8 line endings to stdout. Use --stdout or -n INPUT NEW_OUTPUT.\nNeither command modifies files in place.\n"
                };
                return if io.out(msg) { 0 } else { 141 };
            }
            "--stdout" if !done => stdout = true,
            "-n" | "--newfile" if !done && name != "rev" => new_file = true,
            a if !done && a.starts_with('-') && a != "-" => {
                err_unrec_opt(io, name, a);
                return 1;
            }
            a => files.push(a),
        }
    }
    if new_file {
        if stdout || files.len() != 2 || files.contains(&"-") {
            err_msg(io, name, "expected -n INPUT NEW_OUTPUT without --stdout");
            return 1;
        }
        return match convert_new(name, files[0], files[1], cwd) {
            Ok(()) => 0,
            Err(e) => {
                err_io(io, name, &format!("{} -> {}", files[0], files[1]), &e);
                1
            }
        };
    }
    if !stdout && files.iter().any(|&a| a != "-") {
        err_msg(
            io,
            name,
            "in-place conversion is unavailable; use --stdout to stream output",
        );
        return 1;
    }
    if files.is_empty() {
        files.push("-");
    }
    // Reuse the reader for repeated '-' operands so buffered stdin bytes are never skipped.
    let mut input = io.fds[0].as_deref().map(BufReader::new);
    let write = |bytes: &[u8]| {
        if io.write(1, bytes) {
            Ok(())
        } else {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    };
    let mut status = 0;
    for file in files {
        let result = if file == "-" {
            match input.as_mut() {
                Some(reader) => transform(reader, name, write),
                None => Ok(()),
            }
        } else {
            path::resolve_checked(cwd, file)
                .and_then(File::open)
                .and_then(|f| transform(&mut BufReader::new(f), name, write))
        };
        if let Err(e) = result {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return 141;
            }
            err_io(io, name, file, &e);
            status = 1;
        }
    }
    status
}

pub fn hostname(args: &[String], io: &Io) -> i32 {
    match args {
        [a] if a == "--help" => {
            return if io.out("Usage: hostname\nPrint the local host name.\n") {
                0
            } else {
                141
            }
        }
        [] => (),
        _ => {
            err_msg(io, "hostname", "only the read-only form is supported");
            return 1;
        }
    }
    #[cfg(windows)]
    let host = {
        use windows_sys::Win32::System::SystemInformation::{
            ComputerNameDnsHostname, GetComputerNameExW,
        };
        let mut buf = [0u16; 256];
        let mut n = buf.len() as u32;
        (unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut n) } != 0)
            .then(|| String::from_utf16_lossy(&buf[..n as usize]))
    };
    #[cfg(unix)]
    let host = {
        let mut buf = [0u8; 256];
        (unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0).then(|| {
            String::from_utf8_lossy(buf.split(|&b| b == 0).next().unwrap_or_default()).into_owned()
        })
    };
    #[cfg(not(any(windows, unix)))]
    let host: Option<String> = None;
    match host {
        Some(s) => {
            if io.outf(format_args!("{s}\n")) {
                0
            } else {
                141
            }
        }
        None => {
            err_msg(io, "hostname", "could not read the local host name");
            1
        }
    }
}
