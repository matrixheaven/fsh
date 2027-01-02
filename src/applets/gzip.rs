//! Stream gzip members independently so CRC errors never publish a partial file.
use super::{
    fs_ops,
    metadata::{commit, is_reparse, StagedFile},
};
use flate2::{bufread::GzDecoder, Compression, GzBuilder};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, IsTerminal, Read, Seek, Write},
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

// Keep the staging file delete-pending while the stream is being written.
// Windows closes the handle even when the applet is terminated by its parent.
#[cfg(windows)]
fn delete_pending(file: &File, pending: bool) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
    };
    let info = FILE_DISPOSITION_INFO {
        DeleteFile: pending,
    };
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn open_stage(p: &Path, synchronous: bool) -> io::Result<File> {
    let mut options = File::options();
    options.create_new(true).read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::DELETE,
        };
        if synchronous {
            options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_WRITE_THROUGH);
        }
        options.access_mode(GENERIC_READ | GENERIC_WRITE | DELETE);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if synchronous {
            options.custom_flags(libc::O_SYNC);
        }
        options.mode(0o600);
    }
    options.open(p)
}

// Defer console cancellation only while an output file is visible without
// delete-pending protection. The regular handler remains active during I/O.
#[cfg(windows)]
mod critical {
    use std::{
        io,
        sync::atomic::{AtomicBool, Ordering},
    };
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    static CANCEL: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn interrupt(event: u32) -> i32 {
        if event > 1 {
            return 0;
        }
        CANCEL.store(true, Ordering::Release);
        1
    }
    pub(super) fn run<T>(op: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        CANCEL.store(false, Ordering::Release);
        if unsafe { SetConsoleCtrlHandler(Some(interrupt), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = op();
        if unsafe { SetConsoleCtrlHandler(Some(interrupt), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if CANCEL.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        result
    }
}
#[cfg(not(windows))]
mod critical {
    pub(super) fn run<T>(op: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
        op()
    }
}

pub(super) fn prepare(
    parent: &Path,
    dst: &Path,
    existed: bool,
    synchronous: bool,
) -> io::Result<(StagedFile, File)> {
    critical::run(|| {
        let (stage, file) = StagedFile::create_with(parent, |p| open_stage(p, synchronous))?;
        #[cfg(windows)]
        {
            if existed {
                super::metadata::stage_with_destination_dacl(&stage.0, dst)?;
            }
            delete_pending(&file, true)?;
        }
        #[cfg(not(windows))]
        let _ = (dst, existed);
        Ok((stage, file))
    })
}

pub(super) fn publish(stage: StagedFile, file: File, dst: &Path, existed: bool) -> io::Result<()> {
    critical::run(move || {
        #[cfg(windows)]
        delete_pending(&file, false)?;
        drop(file);
        commit(&stage.0, dst, existed)
    })
}

struct Count<T>(T, u64);
impl<T: Read> Read for Count<T> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(b)?;
        self.1 += n as u64;
        Ok(n)
    }
}
impl<T: Write> Write for Count<T> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.0.write(b)?;
        self.1 += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
#[derive(Default)]
struct Options {
    decode: bool,
    stdout: bool,
    keep: bool,
    test: bool,
    list: bool,
    verbose: bool,
    quiet: bool,
    force: bool,
    recursive: bool,
    synchronous: bool,
    rsyncable: bool,
    name: Option<bool>,
    suffix: String,
    level: Compression,
    #[cfg(test)]
    fail_write: bool,
}
#[derive(Default)]
struct Report {
    count: u64,
    compressed: u64,
    plain: u64,
    overhead: u64,
    status: i32,
}
impl Report {
    fn warn(&mut self, o: &Options, msg: impl std::fmt::Display) {
        if self.status == 0 {
            self.status = 2
        }
        if !o.quiet {
            eprintln!("gzip: {msg}")
        }
    }
    fn ratio(c: u64, p: u64, h: u64) -> f64 {
        if p == 0 {
            0.
        } else {
            100. * (1. - c.saturating_sub(h) as f64 / p as f64)
        }
    }
    fn row(
        &mut self,
        o: &Options,
        c: u64,
        p: u64,
        h: u64,
        label: &str,
        crc: u32,
        mtime: u32,
    ) -> io::Result<()> {
        let mut out = io::stdout().lock();
        if self.count == 0 && !o.quiet {
            writeln!(
                out,
                "{}         compressed        uncompressed  ratio uncompressed_name",
                if o.verbose {
                    "method  crc     date  time  "
                } else {
                    ""
                }
            )?
        }
        if o.verbose {
            let tz = std::env::var("TZ").ok();
            let (offset, zone, _) =
                super::sys_ops::resolve_tz_at(tz.as_deref(), false, mtime.into());
            let when = super::sys_ops::format_date("%b %e %H:%M", mtime.into(), 0, offset, &zone);
            write!(out, "defla {crc:08x} {when} ")?
        }
        if p == 0 {
            writeln!(out, "{c:19} {p:19}  -Inf% {label}")?;
        } else {
            writeln!(out, "{c:19} {p:19} {:5.1}% {label}", Self::ratio(c, p, h))?;
        }
        self.count += 1;
        self.compressed += c;
        self.plain += p;
        self.overhead += h;
        Ok(())
    }
}
fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}
pub(super) fn safe_base(s: &str) -> bool {
    let stem = s.split('.').next().unwrap().trim_end().to_ascii_uppercase();
    !s.is_empty()
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.ends_with([' ', '.'])
        && !s.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
}
pub(super) fn run(cmd: &str, args: &[String]) -> i32 {
    let mut o = Options {
        decode: cmd == "gunzip",
        suffix: ".gz".into(),
        ..Default::default()
    };
    let mut files = vec![];
    let mut iter = args.iter().map(String::as_str);
    while let Some(a) = iter.next() {
        if a == "--" {
            files.extend(iter);
            break;
        }
        if !a.starts_with('-') || a == "-" {
            files.push(a);
            continue;
        }
        let flags = match a {
            "--rsyncable" => {
                o.rsyncable = true;
                continue;
            }
            "--synchronous" => {
                o.synchronous = true;
                continue;
            }
            "--stdout" | "--to-stdout" => "c",
            "--decompress" | "--uncompress" => "d",
            "--keep" => "k",
            "--test" => "t",
            "--fast" => "1",
            "--best" => "9",
            "--no-name" => "n",
            "--name" => "N",
            "--list" => "l",
            "--verbose" => "v",
            "--quiet" | "--silent" => "q",
            "--version" => "V",
            "--force" => "f",
            "--recursive" => "r",
            "--suffix" => "S",
            _ if a.starts_with("--suffix=") => {
                o.suffix = a[9..].into();
                continue;
            }
            _ if a.starts_with("--") => {
                eprintln!("{cmd}: unsupported option {a}; use external GNU gzip");
                return 1;
            }
            _ => &a[1..],
        };
        let mut chars = flags.chars();
        while let Some(c) = chars.next() {
            match c {
                'c' => o.stdout = true,
                'k' => o.keep = true,
                'd' => o.decode = true,
                't' => o.test = true,
                'l' => o.list = true,
                'v' => {
                    o.verbose = true;
                    o.quiet = false
                }
                'q' => {
                    o.verbose = false;
                    o.quiet = true
                }
                'V' => {
                    println!("{cmd} (fsh) {}", env!("CARGO_PKG_VERSION"));
                    return 0;
                }
                'n' | 'N' => o.name = Some(c == 'N'),
                'r' => o.recursive = true,
                'f' => o.force = true,
                'S' => {
                    o.suffix = if chars.as_str().is_empty() {
                        iter.next().unwrap_or("")
                    } else {
                        chars.as_str()
                    }
                    .into();
                    break;
                }
                '1'..='9' => o.level = Compression::new(c as u32 - '0' as u32),
                _ => {
                    eprintln!("{cmd}: unsupported option -{c}");
                    return 1;
                }
            }
        }
    }
    if o.suffix.is_empty() || o.suffix.contains(['/', '\\', ':']) || o.suffix.ends_with([' ', '.'])
    {
        eprintln!("{cmd}: invalid suffix");
        return 1;
    }
    if o.test || o.list {
        o.decode = true;
        o.stdout = true
    }
    if files.is_empty() {
        files.push("-")
    }
    let mut report = Report::default();
    let Ok(cwd) = std::env::current_dir() else {
        return 1;
    };
    for name in files {
        let src = crate::path::resolve(&cwd, name);
        if let Err(e) = visit(&o, &mut report, &src, name, name == "-") {
            if e.kind() == io::ErrorKind::Interrupted {
                return 130;
            }
            if e.kind() == io::ErrorKind::BrokenPipe {
                eprintln!("{cmd}: {e}");
                return 141;
            }
            eprintln!("{cmd}: {name}: {e}");
            report.status = 1;
        }
    }
    if report.count > 1 && !o.quiet {
        if report
            .row(
                &o,
                report.compressed,
                report.plain,
                report.overhead,
                "(totals)",
                0,
                0,
            )
            .is_err()
        {
            return 141;
        }
    }
    report.status
}

// Use content-dependent deflate sync points so insertions do not shift the
// remainder of the stream. Limit flush frequency on constant input.
fn rsync_copy(input: &mut impl BufRead, encoder: &mut impl Write) -> io::Result<u64> {
    const WINDOW: usize = 4096;
    let mut ring = [0u8; WINDOW];
    let mut sum = 0usize;
    let mut pos = 0;
    let mut total = 0u64;
    let mut next = WINDOW as u64;
    loop {
        let data = match input.fill_buf() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => r?,
        };
        if data.is_empty() {
            return Ok(total);
        }
        let mut start = 0;
        for (i, &byte) in data.iter().enumerate() {
            sum = sum - ring[pos] as usize + byte as usize;
            ring[pos] = byte;
            pos = (pos + 1) % WINDOW;
            total += 1;
            if total >= next && sum % WINDOW == 0 {
                encoder.write_all(&data[start..=i])?;
                encoder.flush()?;
                start = i + 1;
                next = total + 1024;
            }
        }
        encoder.write_all(&data[start..])?;
        let len = data.len();
        input.consume(len);
    }
}

fn visit(o: &Options, r: &mut Report, src: &Path, label: &str, stdin: bool) -> io::Result<()> {
    let replace = !stdin && !o.stdout;
    let mut stamp = None;
    let original = if replace {
        fs_ops::file_id_nlink(src, false)
    } else {
        None
    };
    let mut base = String::new();
    let input: Box<dyn Read> = if stdin {
        Box::new(io::stdin().lock())
    } else {
        let meta = fs::symlink_metadata(src)?;
        if is_reparse(&meta) && (replace || o.recursive) {
            r.warn(o, format!("{label}: link ignored"));
            return Ok(());
        }
        if meta.is_dir() {
            if !o.recursive {
                r.warn(o, format!("{label}: is a directory -- ignored"));
                return Ok(());
            }
            let entries = fs::read_dir(src)?.collect::<io::Result<Vec<_>>>()?;
            for entry in entries {
                let path = entry.path();
                if let Err(e) = visit(o, r, &path, &path.to_string_lossy(), false) {
                    if e.kind() == io::ErrorKind::BrokenPipe {
                        return Err(e);
                    }
                    eprintln!("gzip: {}: {e}", path.display());
                    r.status = 1;
                }
            }
            return Ok(());
        }
        if replace && !meta.is_file() {
            return Err(invalid("expected regular file"));
        }
        if replace && !o.force && fs_ops::file_id_nlink(src, false).is_some_and(|(_, _, n)| n > 1) {
            r.warn(o, format!("{label}: has other links -- unchanged"));
            return Ok(());
        }
        base = src
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("invalid filename"))?
            .into();
        stamp = meta.modified().ok();
        Box::new(File::open(src)?)
    };
    let mut reader = BufReader::new(Count(input, 0));
    let mut target = if o.decode {
        if let Some(s) = base
            .strip_suffix(&o.suffix)
            .or_else(|| base.strip_suffix(".gz"))
        {
            s.to_string()
        } else if let Some(s) = base.strip_suffix(".tgz") {
            format!("{s}.tar")
        } else if replace {
            r.warn(o, format!("{label}: unknown suffix -- ignored"));
            return Ok(());
        } else {
            base.clone()
        }
    } else {
        if replace && (base.ends_with(&o.suffix) || base.ends_with(".tgz")) {
            r.warn(
                o,
                format!("{label}: already has compressed suffix -- unchanged"),
            );
            return Ok(());
        }
        format!("{base}{}", o.suffix)
    };
    let mut first = None;
    if o.decode {
        let decoder = GzDecoder::new(&mut reader);
        let header = decoder
            .header()
            .ok_or_else(|| invalid("not in gzip format"))?;
        if o.name == Some(true) {
            if let Some(bytes) = header.filename() {
                let s =
                    std::str::from_utf8(bytes).map_err(|_| invalid("invalid stored filename"))?;
                if !safe_base(s) {
                    return Err(invalid("unsafe stored filename"));
                }
                target = s.into()
            }
            if header.mtime() != 0 {
                stamp = Some(UNIX_EPOCH + Duration::from_secs(header.mtime() as u64))
            }
        }
        first = Some(decoder);
    }
    let mut staging = None;
    let mut out: Box<dyn Write> = if o.list || o.test {
        Box::new(io::sink())
    } else if !replace {
        if !o.decode && !o.force && io::stdout().is_terminal() {
            return Err(invalid("refusing compressed output to terminal"));
        }
        Box::new(io::stdout().lock())
    } else {
        if !safe_base(&target) {
            return Err(invalid("unsafe destination"));
        }
        let parent = fs::canonicalize(src.parent().ok_or_else(|| invalid("missing parent"))?)?;
        let dst = parent.join(&target);
        let existed = match fs::symlink_metadata(&dst) {
            Ok(m) => {
                if !m.is_file() || is_reparse(&m) || fs_ops::same_file_id(src, &dst, true, false) {
                    return Err(invalid("unsafe or identical destination"));
                }
                if !o.force {
                    let mut answer = String::new();
                    if io::stdin().is_terminal() && io::stderr().is_terminal() {
                        eprint!(
                            "gzip: {} already exists; overwrite (y or n)? ",
                            dst.display()
                        );
                        io::stdin().read_line(&mut answer)?;
                    }
                    if !answer.starts_with(['y', 'Y']) {
                        r.warn(
                            o,
                            format!("{} already exists; not overwritten", dst.display()),
                        );
                        return Ok(());
                    }
                }
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        let (stage, file) = prepare(&parent, &dst, existed, o.synchronous)?;
        staging = Some((stage, dst, existed, file.try_clone()?));
        #[cfg(test)]
        if o.fail_write {
            Box::new(FullDisk(file)) as Box<dyn Write>
        } else {
            Box::new(file) as Box<dyn Write>
        }
        #[cfg(not(test))]
        Box::new(file)
    };
    if let Some(mut decoder) = first {
        let mut size = 0;
        let mut overhead = 0;
        let mut crc;
        let mut mtime;
        loop {
            let header = decoder
                .header()
                .ok_or_else(|| invalid("invalid gzip member"))?;
            mtime = header.mtime();
            overhead += 18
                + header.filename().map_or(0, |v| v.len() + 1) as u64
                + header.comment().map_or(0, |v| v.len() + 1) as u64
                + header.extra().map_or(0, |v| v.len() + 2) as u64;
            let mut checked = flate2::CrcWriter::new(&mut out);
            let payload = if o.list {
                io::copy(&mut decoder, &mut checked)?
            } else {
                io::copy(&mut decoder, checked.get_mut())?
            };
            crc = checked.crc().sum();
            size += payload;
            let rd = decoder.into_inner();
            let next = rd.fill_buf()?;
            if next.is_empty() {
                break;
            }
            if next[0] != 0x1f {
                let mut garbage = false;
                loop {
                    let buf = rd.fill_buf()?;
                    if buf.is_empty() {
                        break;
                    }
                    garbage |= buf.iter().any(|&b| b != 0);
                    let n = buf.len();
                    rd.consume(n)
                }
                if garbage {
                    r.warn(o, format!("{label}: trailing garbage ignored"))
                }
                break;
            }
            decoder = GzDecoder::new(rd);
        }
        if o.list {
            let c = reader.get_ref().1;
            let display = if stdin {
                "stdout".into()
            } else if let Some(i) = label.rfind(['/', '\\']) {
                format!("{}{target}", &label[..=i])
            } else {
                target.clone()
            };
            r.row(o, c, size, overhead, &display, crc, mtime)?;
        }
    } else {
        let mut builder = GzBuilder::new();
        if !stdin && o.name != Some(false) {
            let time = stamp
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .and_then(|d| u32::try_from(d.as_secs()).ok())
                .unwrap_or(0);
            builder = builder.filename(base.as_bytes()).mtime(time)
        }
        let mut encoder = builder.write(Count(&mut out, 0), o.level);
        let n = if o.rsyncable {
            rsync_copy(&mut reader, &mut encoder)?
        } else {
            io::copy(&mut reader, &mut encoder)?
        };
        let c = encoder.finish()?.1;
        if o.verbose {
            let h = 18
                + if !stdin && o.name != Some(false) {
                    base.len() as u64 + 1
                } else {
                    0
                };
            eprint!("{label}: {:5.1}% ", Report::ratio(c, n, h));
        }
    }
    out.flush()?;
    drop(out);
    drop(reader);
    if let Some((stage, dst, existed, mut file)) = staging {
        if let Some(t) = stamp {
            file.set_modified(t)?
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(
                fs::metadata(src)?.permissions().mode() & 0o777,
            ))?;
        }
        file.sync_all()?;
        if !o.decode && existed {
            // Verify the complete staged stream before displacing an existing file.
            file.rewind()?;
            let mut verify = flate2::read::MultiGzDecoder::new(&mut file);
            io::copy(&mut verify, &mut io::sink())?;
        }
        if original.is_none() || original != fs_ops::file_id_nlink(src, false) {
            return Err(invalid("source identity changed during processing"));
        }
        publish(stage, file, &dst, existed)?;
        if !o.keep {
            if original != fs_ops::file_id_nlink(src, false) {
                return Err(invalid("source changed; not removing it"));
            }
            fs::remove_file(src)?
        }
    }
    if o.verbose && !o.list {
        if o.decode {
            eprint!("{label}: ")
        }
        eprintln!("{}", if o.test { "OK" } else { &target })
    }
    Ok(())
}

#[cfg(test)]
struct FullDisk(File);

#[cfg(test)]
impl Write for FullDisk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.metadata()?.len() > 0 {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        self.0.write(&buf[..buf.len().min(4)])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[test]
fn disk_full_does_not_publish_partial_gzip() {
    let dir = std::env::temp_dir().join(crate::shell::random_alnum(16));
    fs::create_dir(&dir).unwrap();
    let src = dir.join("src");
    let dst = dir.join("src.gz");
    fs::write(&src, b"payload").unwrap();
    fs::write(&dst, b"previous").unwrap();
    let opts = Options {
        suffix: ".gz".into(),
        force: true,
        fail_write: true,
        ..Default::default()
    };
    let err = visit(&opts, &mut Report::default(), &src, "src", false).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    assert_eq!(fs::read(&src).unwrap(), b"payload");
    assert_eq!(fs::read(&dst).unwrap(), b"previous");
    fs::remove_file(src).unwrap();
    fs::remove_file(dst).unwrap();
    fs::remove_dir(dir).unwrap();
}
