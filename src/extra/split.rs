use super::*;
use regex::bytes::Regex;
use std::fs::OpenOptions;

// Record cancellation on the console thread. The writer drops before Parts,
// so cleanup never unlinks an open file or any pre-existing output.
use std::sync::atomic::{AtomicBool, Ordering};
static CANCELLED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn on_control(event: u32) -> i32 {
    if event > 1 {
        return 0;
    }
    CANCELLED.store(true, Ordering::Release);
    1
}

fn cancelled() -> Result {
    if CANCELLED.load(Ordering::Acquire) {
        return Err(io::Error::from(io::ErrorKind::Interrupted).into());
    }
    Ok(())
}

// ReadConsoleW may continue waiting after Ctrl+C. Keep the only owner
// of the output files on the cancellable side of a bounded channel.
#[cfg(windows)]
struct StdinReader {
    chunks: std::sync::mpsc::Receiver<io::Result<Vec<u8>>>,
}
#[cfg(windows)]
impl Read for StdinReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            if CANCELLED.load(Ordering::Acquire) {
                // BufRead retries Interrupted, so return EOF and check the flag
                // immediately after each blocking read.
                return Ok(0);
            }
            match self
                .chunks
                .recv_timeout(std::time::Duration::from_millis(25))
            {
                Ok(data) => {
                    let data = data?;
                    if data.len() > buf.len() {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    buf[..data.len()].copy_from_slice(&data);
                    return Ok(data.len());
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
    }
}

fn split_input(path: &str) -> Result<Box<dyn BufRead>> {
    #[cfg(windows)]
    if path == "-" {
        const CHUNK: usize = 65536;
        let (send, chunks) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new().spawn(move || {
            let mut stdin = io::stdin().lock();
            loop {
                let mut data = vec![0; CHUNK];
                match stdin.read(&mut data) {
                    Ok(0) => break,
                    Ok(n) => data.truncate(n),
                    Err(e) => {
                        let _ = send.send(Err(e));
                        break;
                    }
                }
                if send.send(Ok(data)).is_err() {
                    break;
                }
            }
        })?;
        return Ok(Box::new(io::BufReader::with_capacity(
            CHUNK,
            StdinReader { chunks },
        )));
    }
    input(path)
}

enum Pattern {
    Line(usize),
    Match(Regex, bool),
}
struct Rule {
    pattern: Pattern,
    times: Option<usize>,
}
fn rules(args: Vec<String>) -> Result<Vec<Rule>> {
    let mut rules: Vec<Rule> = vec![];
    for a in args {
        if let Some(s) = a.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let rule = rules.last_mut().ok_or("repeat without pattern")?;
            rule.times = if s == "*" {
                None
            } else {
                Some(
                    s.parse::<usize>()?
                        .checked_add(1)
                        .ok_or("repeat overflow")?,
                )
            };
            continue;
        }
        let pattern = if a.starts_with(['/', '%']) {
            let s = a[1..]
                .strip_suffix(&a[..1])
                .ok_or("expected /BRE/ or %BRE% (offsets unsupported)")?;
            use crate::applets::grep::{bre_to_ere, ere_to_rust};
            Pattern::Match(
                regex::bytes::RegexBuilder::new(&ere_to_rust(&bre_to_ere(s)))
                    .unicode(false)
                    .build()?,
                a.starts_with('%'),
            )
        } else {
            let n = a.parse()?;
            if n == 0 {
                return Err("expected positive line number".into());
            }
            Pattern::Line(n)
        };
        rules.push(Rule {
            pattern,
            times: Some(1),
        });
    }
    if rules.is_empty() {
        return Err("missing pattern".into());
    }
    Ok(rules)
}

struct Parts {
    prefix: String,
    digits: usize,
    paths: Vec<PathBuf>,
    keep: bool,
    quiet: bool,
}
impl Drop for Parts {
    fn drop(&mut self) {
        if !self.keep {
            for p in &self.paths {
                if let Err(e) = std::fs::remove_file(p) {
                    eprintln!("csplit: {}: {e}", p.display())
                }
            }
        }
    }
}
impl Parts {
    fn open(&mut self) -> Result<io::BufWriter<File>> {
        let p = PathBuf::from(format!(
            "{}{:0width$}",
            self.prefix,
            self.paths.len(),
            width = self.digits
        ));
        let f = File::create_new(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        self.paths.push(p);
        Ok(io::BufWriter::new(f))
    }
    fn finish(&self, mut file: io::BufWriter<File>, out: &mut dyn Write) -> Result {
        file.flush()?;
        if !self.quiet {
            writeln!(out, "{}", file.get_ref().metadata()?.len())?
        }
        Ok(())
    }
}
pub(super) fn csplit(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[OPTION]... FILE PATTERN...", tr(
        "按行号、/基本正则/ 或 %跳过% 切分，{N} 或 {*} 重复。拒绝覆盖。\n  -f --prefix 前缀，-n --digits 编号位数，-k --keep-files 失败保留，-s --quiet 静默",
        "Split before line N or /BRE/, discard via %BRE%, repeat with {N} or {*}. Never overwrite.\n  -f --prefix name, -n --digits width, -k --keep-files on error, -s --quiet suppress sizes"),"log.txt '/^BEGIN/' '{*}'")? {
        return Ok(0);
    }
    let mut parts = Parts {
        prefix: "xx".into(),
        digits: 2,
        paths: vec![],
        keep: false,
        quiet: false,
    };
    let mut it = args.into_iter();
    let mut operands = vec![];
    while let Some(a) = it.next() {
        if a == "--" {
            operands.extend(it);
            break;
        }
        if let Some(v) = option(&a, "-f", "--prefix", &mut it)? {
            parts.prefix = v
        } else if let Some(v) = option(&a, "-n", "--digits", &mut it)? {
            parts.digits = v.parse()?;
            if parts.digits > 255 {
                return Err("digits too large".into());
            }
        } else {
            match a.as_str() {
                "-k" | "--keep-files" => parts.keep = true,
                "-s" | "-q" | "--quiet" | "--silent" => parts.quiet = true,
                s if s.starts_with('-') && s != "-" => {
                    return Err(format!("unsupported option {s}").into())
                }
                _ => operands.push(a),
            }
        }
    }
    if operands.is_empty() {
        return Err("missing file".into());
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        if SetConsoleCtrlHandler(Some(on_control), 1) == 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    let mut r = split_input(&operands.remove(0))?;
    let rules = rules(operands)?;
    let mut line = Vec::new();
    let mut number = 1usize;
    let mut last_match = 0;
    for rule in rules {
        let mut rep = 0;
        while rule.times.is_none_or(|limit| rep < limit) {
            rep += 1;
            let target = match rule.pattern {
                Pattern::Line(n) => Some(n.checked_mul(rep).ok_or("line overflow")?),
                _ => None,
            };
            if target.is_some_and(|n| n < number) {
                return Err("line number out of range".into());
            }
            let mut writer = if matches!(rule.pattern, Pattern::Match(_, true)) {
                None
            } else {
                Some(parts.open()?)
            };
            loop {
                cancelled()?;
                if line.is_empty() && r.read_until(b'\n', &mut line)? == 0 {
                    cancelled()?;
                    if let Some(w) = writer {
                        parts.finish(w, out)?
                    }
                    if rule.times.is_none() {
                        cancelled()?;
                        out.flush()?;
                        parts.keep = true;
                        return Ok(0);
                    }
                    return Err(if target.is_some() {
                        "line number out of range"
                    } else {
                        "match not found"
                    }
                    .into());
                }
                if target == Some(number) {
                    break;
                }
                if let Pattern::Match(ref re, _) = rule.pattern {
                    if number != last_match
                        && re.is_match(line.strip_suffix(b"\n").unwrap_or(&line))
                    {
                        last_match = number;
                        break;
                    }
                }
                if let Some(w) = writer.as_mut() {
                    w.write_all(&line)?
                }
                number += 1;
                line.clear()
            }
            if let Some(w) = writer {
                parts.finish(w, out)?
            }
        }
    }
    let mut last = parts.open()?;
    last.write_all(&line)?;
    loop {
        cancelled()?;
        let bytes = r.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        last.write_all(bytes)?;
        let n = bytes.len();
        r.consume(n);
    }
    cancelled()?;
    parts.finish(last, out)?;
    out.flush()?;
    parts.keep = true;
    Ok(0)
}

fn size(s: &str) -> Result<(u8, u64)> {
    let op = s
        .as_bytes()
        .first()
        .copied()
        .filter(|b| b"+-<>/%".contains(b))
        .unwrap_or(0);
    let s = &s[usize::from(op != 0)..];
    let at = s
        .bytes()
        .position(|c| !c.is_ascii_digit())
        .unwrap_or(s.len());
    let unit = &s[at..];
    let factor = match unit {
        "" | "B" => 1,
        "c" => 1,
        "w" => 2,
        "b" => 512,
        _ => {
            let first = unit.as_bytes()[0].to_ascii_uppercase();
            let p = b"KMGTPE"
                .iter()
                .position(|b| *b == first)
                .ok_or("invalid unit")?
                + 1;
            match &unit[1..] {
                "" | "iB" => 1024u64.pow(p as u32),
                "B" => 1000u64.pow(p as u32),
                _ => return Err("invalid unit".into()),
            }
        }
    };
    let n = s[..at]
        .parse::<u64>()?
        .checked_mul(factor)
        .filter(|n| *n <= i64::MAX as u64)
        .ok_or("size overflow")?;
    if n == 0 && matches!(op, b'/' | b'%') {
        return Err("zero divisor".into());
    }
    Ok((op, n))
}
fn resize(path: &str, create: bool, (op, n): (u8, u64)) -> Result {
    let f = match OpenOptions::new().write(true).create(create).open(path) {
        Err(e) if !create && e.kind() == io::ErrorKind::NotFound => return Ok(()),
        r => r?,
    };
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err("expected a regular file".into());
    }
    let len = meta.len();
    let next = match op {
        b'+' => len.checked_add(n).ok_or("size overflow")?,
        b'-' => len.saturating_sub(n),
        b'<' => len.min(n),
        b'>' => len.max(n),
        b'/' => len / n * n,
        b'%' => len.div_ceil(n).checked_mul(n).ok_or("size overflow")?,
        _ => n,
    };
    if next > i64::MAX as u64 {
        return Err("size overflow".into());
    }
    f.set_len(next)?;
    Ok(())
}
pub fn truncate(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-c] -s SIZE FILE...", tr(
        "更改文件长度，缩短会丢失数据。\n  -c --no-create 不创建文件，-s --size 字节数或 K、MB、GiB 等\n  + 增长，- 缩短，< 上限，> 下限，/ 向下取整，% 向上取整",
        "Resize files. Shrinking discards data.\n  -c --no-create skip missing files, -s --size bytes or K, MB, GiB etc.\n  + grow, - shrink, < cap, > minimum, / round down, % round up"),"-c -s +1K log.bin")? {
        return Ok(0);
    }
    let mut create = true;
    let mut length = None;
    let mut it = args.into_iter();
    let mut names = vec![];
    while let Some(a) = it.next() {
        if a == "--" {
            names.extend(it);
            break;
        }
        if let Some(v) = option(&a, "-s", "--size", &mut it)? {
            length = Some(size(&v)?)
        } else if matches!(a.as_str(), "-c" | "--no-create") {
            create = false
        } else if a.starts_with('-') && a != "-" {
            return Err(format!("unsupported option {a}").into());
        } else {
            names.push(a)
        }
    }
    let length = length.ok_or("missing size")?;
    if names.is_empty() {
        return Err("missing file".into());
    }
    let mut rc = 0;
    for p in names {
        if let Err(e) = resize(&p, create, length) {
            eprintln!("truncate: {p}: {e}");
            rc = 1
        }
    }
    Ok(rc)
}
