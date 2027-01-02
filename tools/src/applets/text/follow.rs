use super::*;

// ========================================================================= head / tail

// A directory counts as an opened operand: it gets a header and fails on
// read, unlike a missing file. A zero-length head opens but never reads it.
fn range_input(name: &str, io: &Io, cwd: &Path, cmd: &str, out: &mut dyn Write,
               header: &mut Option<bool>, empty: bool) -> Result<Option<File>, i32> {
    let file = match input_file(name, io, cwd) {
        Ok(f) => Some(f),
        Err(e) if e.kind() == ErrorKind::IsADirectory => None,
        Err(e) => {
            if is_dev_stdin(name) { io.errf(format_args!("{}: {}: Bad file descriptor\n", cmd, name)); }
            else { io.errf(format_args!("{}: cannot open '{}' for reading: {}\n", cmd, name, io_err(&e))); }
            return Err(1);
        }
    };
    if let Some(first) = header {
        let label = if name == "-" { "standard input" } else { name };
        if let Err(e) = writeln!(out, "{}==> {} <==", if *first { "" } else { "\n" }, label) {
            return Err(finish_w(Err(e), 1));
        }
        *first = false;
    }
    if empty { return Ok(None); }
    if file.is_none() {
        io.errf(format_args!("{}: error reading '{}': Is a directory\n", cmd, name));
        return Err(1);
    }
    Ok(file)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FollowMode {
    None,
    Descriptor,
    Name,
}

fn parse_sleep_secs(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let (num, mul) = match s.as_bytes().last().copied()? {
        b's' => (&s[..s.len() - 1], 1.0),
        b'm' => (&s[..s.len() - 1], 60.0),
        b'h' => (&s[..s.len() - 1], 3600.0),
        b'd' => (&s[..s.len() - 1], 86400.0),
        _ => (s, 1.0),
    };
    if num.is_empty() || num.starts_with('-') || (num.starts_with('+') && num.len() == 1) {
        return None;
    }
    let v: f64 = num.parse().ok()?;
    let total = v * mul;
    if v < 0.0 || !v.is_finite() || !total.is_finite() {
        return None;
    }
    Some(total)
}

struct RangeOpts<'a> {
    by_bytes: bool,
    count: u64,
    special_sign: bool, // neg for head ('-'), plus for tail ('+')
    quiet: bool,
    verbose: bool,
    zero: bool,
    follow: FollowMode,
    retry: bool,
    sleep_interval: f64,
    files: Vec<&'a str>,
}

fn parse_range_opts<'a>(args: &'a [String], io: &Io, is_tail: bool) -> Option<RangeOpts<'a>> {
    let cmd = if is_tail { "tail" } else { "head" };
    let sign_ch = if is_tail { '+' } else { '-' };
    let other_ch = if is_tail { '-' } else { '+' };
    let mut o = RangeOpts {
        by_bytes: false,
        count: 10,
        special_sign: false,
        quiet: false,
        verbose: false,
        zero: false,
        follow: FollowMode::None,
        retry: false,
        sleep_interval: 0.1,
        files: Vec::new(),
    };
    let mut done = false;
    let mut i = 0;
    let parse_cnt = |s: &str| -> Option<(u64, bool)> {
        if let Some(r) = s.strip_prefix(sign_ch) {
            parse_size_u64_ex(r, true).map(|v| (v, true))
        } else {
            parse_size_u64_ex(s.strip_prefix(other_ch).unwrap_or(s), true).map(|v| (v, false))
        }
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "-q" || a == "--quiet" || a == "--silent" { o.quiet = true; o.verbose = false; }
            else if a == "-v" || a == "--verbose" { o.verbose = true; o.quiet = false; }
            else if a == "-z" || a == "--zero-terminated" { o.zero = true; }
            else if is_tail && (a == "-f" || a == "--follow" || a == "--follow=descriptor") {
                o.follow = FollowMode::Descriptor;
            } else if is_tail && a == "--follow=name" {
                o.follow = FollowMode::Name;
            } else if is_tail && a.starts_with("--follow=") {
                crate::applets::err_arg_for(io, cmd, &a["--follow=".len()..], "--follow");
                return None;
            } else if is_tail && a == "-F" {
                o.follow = FollowMode::Name;
                o.retry = true;
            } else if is_tail && a == "--retry" {
                o.retry = true;
            } else if is_tail && (a == "--sleep-interval" || a.starts_with("--sleep-interval=")) {
                let v = if let Some(v) = a.strip_prefix("--sleep-interval=") {
                    Some(v)
                } else {
                    i += 1;
                    args.get(i).map(|s| s.as_str())
                };
                match v {
                    None => {
                        crate::applets::err_opt_arg(io, cmd, "--sleep-interval");
                        return None;
                    }
                    Some(vs) => match parse_sleep_secs(vs) {
                        Some(secs) => o.sleep_interval = secs,
                        None => {
                            io.errf(format_args!("tail: invalid number of seconds: '{}'\n", vs));
                            return None;
                        }
                    },
                }
            } else if let Some((bb, v)) = if a == "-n" || a == "--lines" {
                i += 1; Some((false, args.get(i).map(|s| s.as_str())))
            } else if let Some(v) = a.strip_prefix("--lines=") {
                Some((false, Some(v)))
            } else if a == "-c" || a == "--bytes" {
                i += 1; Some((true, args.get(i).map(|s| s.as_str())))
            } else if let Some(v) = a.strip_prefix("--bytes=") {
                Some((true, Some(v)))
            } else { None } {
                match v.and_then(parse_cnt) {
                    Some((c, sp)) => { o.by_bytes = bb; o.count = c; o.special_sign = sp; }
                    None => {
                        let what = if bb { "bytes" } else { "lines" };
                        io.errf(format_args!("{}: invalid number of {}: '{}'\n", cmd, what, v.unwrap_or("")));
                        return None;
                    }
                }
            } else if let Some((c, bb, qv, fl)) = parse_obsolete_count(&a[1..], is_tail) {
                o.by_bytes = bb; o.count = c; o.special_sign = false;
                if let Some(q) = qv { o.quiet = q; o.verbose = !q; }
                if fl { o.follow = FollowMode::Descriptor; }
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1usize;
                while k < bs.len() {
                    match bs[k] {
                        b'q' => { o.quiet = true; o.verbose = false; }
                        b'v' => { o.verbose = true; o.quiet = false; }
                        b'z' => o.zero = true,
                        b'f' if is_tail => o.follow = FollowMode::Descriptor,
                        b'F' if is_tail => { o.follow = FollowMode::Name; o.retry = true; }
                        b'n' | b'c' => {
                            let bb = bs[k] == b'c';
                            let v = if k + 1 < bs.len() {
                                Some(&a[k + 1..])
                            } else {
                                i += 1;
                                args.get(i).map(|s| s.as_str())
                            };
                            match v.and_then(parse_cnt) {
                                Some((c, sp)) => { o.by_bytes = bb; o.count = c; o.special_sign = sp; }
                                None => {
                                    let what = if bb { "bytes" } else { "lines" };
                                    io.errf(format_args!("{}: invalid number of {}: '{}'\n", cmd, what, v.unwrap_or("")));
                                    return None;
                                }
                            }
                            break;
                        }
                        b's' if is_tail => {
                            let v = if k + 1 < bs.len() {
                                Some(&a[k + 1..])
                            } else {
                                i += 1;
                                args.get(i).map(|s| s.as_str())
                            };
                            match v {
                                None => {
                                    io.err("tail: option requires an argument -- 's'\n");
                                    return None;
                                }
                                Some(vs) => match parse_sleep_secs(vs) {
                                    Some(secs) => o.sleep_interval = secs,
                                    None => {
                                        io.errf(format_args!("tail: invalid number of seconds: '{}'\n", vs));
                                        return None;
                                    }
                                },
                            }
                            break;
                        }
                        _ => {
                            crate::applets::err_invalid_opt_str(io, cmd, a);
                            return None;
                        }
                    }
                    k += 1;
                }
            } else {
                crate::applets::err_invalid_opt_str(io, cmd, a);
                return None;
            }
        } else if is_tail && !done && a.starts_with('+') && a.len() > 1 {
            if let Some((c, bb, qv, fl)) = parse_obsolete_count(&a[1..], true) {
                o.by_bytes = bb; o.count = c; o.special_sign = true;
                if let Some(q) = qv { o.quiet = q; o.verbose = !q; }
                if fl { o.follow = FollowMode::Descriptor; }
            } else {
                o.files.push(a);
            }
        } else {
            o.files.push(a);
        }
        i += 1;
    }
    if o.files.is_empty() { o.files.push("-"); }
    Some(o)
}

/// Zero-pipe / zero-thread in-memory `head` for stdin-only pipelines (`head`, `head -n N`, `head -N`, `head -c N`).
/// Returns `None` on file operands, negative counts (`-n -K`), `-z`, or invalid options (caller falls back).
pub fn head_in_mem(args: &[String], input: &[u8]) -> Option<(Vec<u8>, i32)> {
    let mut count: usize = 10;
    let mut by_bytes = false;
    let mut done = false;
    let mut i = 0usize;
    let mut seen_stdin = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "-q" || a == "--quiet" || a == "--silent" {
                // no-op for single stdin
            } else if a == "-n" || a == "--lines" {
                i += 1;
                let v = args.get(i)?.as_str();
                if v.starts_with('-') { return None; }
                let v = v.strip_prefix('+').unwrap_or(v);
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) { return None; }
                count = v.parse::<usize>().ok()?;
                by_bytes = false;
            } else if let Some(v) = a.strip_prefix("--lines=").or_else(|| a.strip_prefix("-n")) {
                if v.starts_with('-') { return None; }
                let v = v.strip_prefix('+').unwrap_or(v);
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) { return None; }
                count = v.parse::<usize>().ok()?;
                by_bytes = false;
            } else if a == "-c" || a == "--bytes" {
                i += 1;
                let v = args.get(i)?.as_str();
                if v.starts_with('-') { return None; }
                let v = v.strip_prefix('+').unwrap_or(v);
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) { return None; }
                count = v.parse::<usize>().ok()?;
                by_bytes = true;
            } else if let Some(v) = a.strip_prefix("--bytes=").or_else(|| a.strip_prefix("-c")) {
                if v.starts_with('-') { return None; }
                let v = v.strip_prefix('+').unwrap_or(v);
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) { return None; }
                count = v.parse::<usize>().ok()?;
                by_bytes = true;
            } else if !a.starts_with("--") && a[1..].bytes().all(|b| b.is_ascii_digit()) {
                count = a[1..].parse::<usize>().ok()?;
                by_bytes = false;
            } else {
                return None;
            }
        } else if !done && a.starts_with('+') && a.len() > 1 {
            return None;
        } else if is_dev_stdin(a) && !seen_stdin {
            seen_stdin = true;
        } else {
            return None;
        }
        i += 1;
    }
    if count == 0 || input.is_empty() {
        return Some((Vec::new(), 0));
    }
    if by_bytes {
        let end = count.min(input.len());
        return Some((input[..end].to_vec(), 0));
    }
    let mut lines = 0usize;
    let mut end = input.len();
    for pos in memchr::memchr_iter(b'\n', input) {
        lines += 1;
        if lines == count {
            end = pos + 1;
            break;
        }
    }
    Some((input[..end].to_vec(), 0))
}

#[inline(never)]
pub fn head(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let Some(RangeOpts { by_bytes, count, special_sign: neg, quiet, verbose, zero, files, .. }) = parse_range_opts(args, io, false) else { return 1 };
    let show_hdr = verbose || (!quiet && files.len() > 1);
    let sep = if zero { 0u8 } else { b'\n' };
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut st = 0;
    let mut header = show_hdr.then_some(true);
    let mut hbuf: Vec<u8> = Vec::new();
    let multi_files = files.len() > 1;
    for f in files {
        let file = match range_input(f, io, cwd, "head", &mut out, &mut header, !neg && count == 0) {
            Ok(Some(file)) => file,
            Ok(None) => continue,
            Err(SIGPIPE) => return SIGPIPE,
            Err(_) => { st = 1; continue; }
        };
        let r_res = (|| -> Result<std::io::Result<()>, ()> {
            if neg {
                if let Some((base, len)) = is_seekable_file(&file) {
                    let keep = if by_bytes {
                        (len - base).saturating_sub(count)
                    } else {
                        let end_off = rfind_nth_line_start(&file, base, len, sep, count)
                            .map_err(|e| crate::applets::err_io(io, "head", &(f), &e))?;
                        end_off - base
                    };
                    let mut fr = &file;
                    fr.seek(SeekFrom::Start(base))
                        .map_err(|e| crate::applets::err_io(io, "head", &(f), &e))?;
                    return stream_copy_n(&file, &mut out, Some(keep))
                        .map_err(|e| crate::applets::err_io(io, "head", &(f), &e));
                }
                if count == 0 {
                    return stream_copy_n(&file, &mut out, None)
                        .map_err(|e| crate::applets::err_io(io, "head", &(f), &e));
                }
                if by_bytes {
                    let cap = count as usize;
                    if cap <= 8 * 1024 * 1024 {
                        let mut ring = vec![0u8; cap];
                        let mut filled = 0usize;
                        let mut pos = 0usize;
                        let mut tmp = [0u8; 64 * 1024];
                        let mut fr = &file;
                        loop {
                            let n = match fr.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => n,
                                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                                Err(e) => { crate::applets::err_io(io, "head", &(f), &e); return Err(()); }
                            };
                            let mut src = &tmp[..n];
                            if filled < cap {
                                let take = (cap - filled).min(src.len());
                                ring[filled..filled + take].copy_from_slice(&src[..take]);
                                filled += take;
                                src = &src[take..];
                            }
                            if !src.is_empty() {
                                if src.len() >= cap {
                                    if let Err(e) = out.write_all(&ring[pos..]).and_then(|_| out.write_all(&ring[..pos])) {
                                        return Ok(Err(e));
                                    }
                                    let flush_n = src.len() - cap;
                                    if let Err(e) = out.write_all(&src[..flush_n]) {
                                        return Ok(Err(e));
                                    }
                                    ring.copy_from_slice(&src[flush_n..]);
                                    pos = 0;
                                } else {
                                    let first = (cap - pos).min(src.len());
                                    if let Err(e) = out.write_all(&ring[pos..pos + first]) { return Ok(Err(e)); }
                                    ring[pos..pos + first].copy_from_slice(&src[..first]);
                                    pos = (pos + first) % cap;
                                    let rest = &src[first..];
                                    if !rest.is_empty() {
                                        if let Err(e) = out.write_all(&ring[..rest.len()]) { return Ok(Err(e)); }
                                        ring[..rest.len()].copy_from_slice(rest);
                                        pos = rest.len();
                                    }
                                }
                            }
                        }
                        return Ok(Ok(()));
                    }
                    let data = read_contents(&file, f, io, "head")?;
                    let keep = data.len().saturating_sub(cap);
                    return Ok(out.write_all(&data[..keep]));
                } else {
                    let cap = count as usize;
                    if cap <= 256 * 1024 {
                        let mut rd = BufReader::with_capacity(64 * 1024, &file);
                        let mut ring: Vec<Vec<u8>> = Vec::new();
                        let mut head_i = 0usize;
                        let mut cur = Vec::new();
                        loop {
                            match read_record_ex(&mut rd, sep, &mut cur, false) {
                                Ok(None) => break,
                                Ok(Some(_)) => {}
                                Err(e) => { crate::applets::err_io(io, "head", &(f), &e); return Err(()); }
                            }
                            if ring.len() < cap {
                                ring.push(std::mem::take(&mut cur));
                            } else {
                                if let Err(e) = out.write_all(&ring[head_i]) { return Ok(Err(e)); }
                                std::mem::swap(&mut ring[head_i], &mut cur);
                                head_i = (head_i + 1) % cap;
                            }
                        }
                        return Ok(Ok(()));
                    }
                    let data = read_contents(&file, f, io, "head")?;
                    let mut end = data.len();
                    let mut drop_n = count;
                    if drop_n > 0 && end > 0 && data[end - 1] != sep {
                        end = data[..end].iter().rposition(|&b| b == sep).map_or(0, |p| p + 1);
                        drop_n -= 1;
                    }
                    while drop_n > 0 && end > 0 {
                        let prev = &data[..end - 1];
                        end = prev.iter().rposition(|&b| b == sep).map_or(0, |p| p + 1);
                        drop_n -= 1;
                    }
                    return Ok(out.write_all(&data[..end]));
                }
            }
            // Positive count: for -c read exact byte count without over-reading pipes;
            // for -n stream with BufReader and seek back if stdin is seekable.
            let fref = &file;
            let mut left = count;
            if by_bytes {
                let mut fr = fref;
                let mut buf = [0u8; 8192];
                let wr = (|| -> std::io::Result<()> {
                    while left > 0 {
                        let want = (buf.len() as u64).min(left) as usize;
                        match fr.read(&mut buf[..want]) {
                            Ok(0) => break,
                            Ok(n) => {
                                out.write_all(&buf[..n])?;
                                left -= n as u64;
                            }
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(e) => return Err(e),
                        }
                    }
                    Ok(())
                })();
                return Ok(wr);
            }
            if hbuf.is_empty() {
                hbuf.resize(if multi_files { 8 * 1024 } else { 64 * 1024 }, 0);
            }
            let mut fr = fref;
            let mut seek_back: i64 = 0;
            let wr = (|| -> std::io::Result<()> {
                while left > 0 {
                    let n = match fr.read(&mut hbuf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e),
                    };
                    let chunk = &hbuf[..n];
                    let mut take = n;
                    for pos in memchr::memchr_iter(sep, chunk) {
                        left -= 1;
                        if left == 0 {
                            take = pos + 1;
                            break;
                        }
                    }
                    out.write_all(&chunk[..take])?;
                    if left == 0 && take < n {
                        seek_back = (n - take) as i64;
                        break;
                    }
                }
                Ok(())
            })();
            if is_dev_stdin(f) && seek_back > 0 {
                let _ = fr.seek(SeekFrom::Current(-seek_back));
            }
            Ok(wr)
        })();
        match r_res {
            Err(()) => st = 1,
            Ok(Err(e)) => return finish_w(Err(e), st),
            Ok(Ok(())) => {}
        }
    }
    finish_w(out.flush(), st)
}

/// Zero-pipe / zero-thread in-memory `tail` for stdin-only pipelines (`tail`, `tail -n N`, `tail -n +N`, `tail -N`, `tail -c N`).
/// Returns `None` on file operands, `-z`, or invalid options (caller falls back to `tail`).
pub fn tail_in_mem(args: &[String], input: &[u8]) -> Option<(Vec<u8>, i32)> {
    let mut count: usize = 10;
    let mut from_start = false;
    let mut by_bytes = false;
    let mut done = false;
    let mut i = 0usize;
    let mut seen_stdin = false;
    let parse_spec = |v: &str| -> Option<(usize, bool)> {
        let (fs, digits) = if let Some(r) = v.strip_prefix('+') {
            (true, r)
        } else if let Some(r) = v.strip_prefix('-') {
            (false, r)
        } else {
            (false, v)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((digits.parse::<usize>().ok()?, fs))
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "-q" || a == "--quiet" || a == "--silent" {
                // no-op
            } else if a == "-n" || a == "--lines" {
                i += 1;
                let (c, fs) = parse_spec(args.get(i)?.as_str())?;
                count = c; from_start = fs; by_bytes = false;
            } else if let Some(v) = a.strip_prefix("--lines=").or_else(|| a.strip_prefix("-n")) {
                let (c, fs) = parse_spec(v)?;
                count = c; from_start = fs; by_bytes = false;
            } else if a == "-c" || a == "--bytes" {
                i += 1;
                let (c, fs) = parse_spec(args.get(i)?.as_str())?;
                count = c; from_start = fs; by_bytes = true;
            } else if let Some(v) = a.strip_prefix("--bytes=").or_else(|| a.strip_prefix("-c")) {
                let (c, fs) = parse_spec(v)?;
                count = c; from_start = fs; by_bytes = true;
            } else if !a.starts_with("--") && a[1..].bytes().all(|b| b.is_ascii_digit()) {
                count = a[1..].parse::<usize>().ok()?;
                from_start = false; by_bytes = false;
            } else {
                return None;
            }
        } else if !done && a.starts_with('+') && a.len() > 1 {
            return None;
        } else if is_dev_stdin(a) && !seen_stdin {
            seen_stdin = true;
        } else {
            return None;
        }
        i += 1;
    }
    if input.is_empty() {
        return Some((Vec::new(), 0));
    }
    if by_bytes {
        let start = if from_start {
            count.saturating_sub(1).min(input.len())
        } else {
            input.len().saturating_sub(count)
        };
        return Some((input[start..].to_vec(), 0));
    }
    if from_start {
        if count <= 1 {
            return Some((input.to_vec(), 0));
        }
        let skip = count - 1;
        let mut seen = 0usize;
        for pos in memchr::memchr_iter(b'\n', input) {
            seen += 1;
            if seen == skip {
                return Some((input[pos + 1..].to_vec(), 0));
            }
        }
        return Some((Vec::new(), 0));
    }
    if count == 0 {
        return Some((Vec::new(), 0));
    }
    let scan_end = if input.last() == Some(&b'\n') { input.len() - 1 } else { input.len() };
    let mut lines = 0usize;
    let mut start = 0usize;
    for pos in memchr::memrchr_iter(b'\n', &input[..scan_end]) {
        lines += 1;
        if lines == count {
            start = pos + 1;
            break;
        }
    }
    Some((input[start..].to_vec(), 0))
}

struct FollowEntry<'a> {
    name: &'a str,
    is_stdin: bool,
    is_regular: bool,
    file: Option<File>,
    offset: u64,
    file_id: Option<(u64, u64)>,
}

fn tail_follow_drain(
    entry: &mut FollowEntry<'_>,
    idx: usize,
    show_hdr: bool,
    header_first: &mut bool,
    last_printed: &mut Option<usize>,
    out: &mut BufWriter<&Stream>,
    fbuf: &mut [u8],
    any_new: &mut bool,
) -> Result<(), std::io::Error> {
    let Some(ref mut fh) = entry.file else {
        return Ok(());
    };
    if entry.is_regular {
        let cur_len = match fh.metadata() {
            Ok(m) => m.len(),
            Err(_) => return Ok(()),
        };
        if cur_len < entry.offset {
            if fh.seek(SeekFrom::Start(0)).is_err() {
                return Ok(());
            }
            entry.offset = 0;
        } else if cur_len == entry.offset {
            return Ok(());
        } else if fh.seek(SeekFrom::Start(entry.offset)).is_err() {
            return Ok(());
        }
        loop {
            let n = match fh.read(fbuf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            *any_new = true;
            if show_hdr && *last_printed != Some(idx) {
                let label = if entry.name == "-" { "standard input" } else { entry.name };
                writeln!(out, "{}==> {} <==", if *header_first { "" } else { "\n" }, label)?;
                *header_first = false;
                *last_printed = Some(idx);
            }
            out.write_all(&fbuf[..n])?;
            out.flush()?;
            entry.offset += n as u64;
        }
    } else {
        loop {
            let n = match fh.read(fbuf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            *any_new = true;
            if show_hdr && *last_printed != Some(idx) {
                let label = if entry.name == "-" { "standard input" } else { entry.name };
                writeln!(out, "{}==> {} <==", if *header_first { "" } else { "\n" }, label)?;
                *header_first = false;
                *last_printed = Some(idx);
            }
            out.write_all(&fbuf[..n])?;
            out.flush()?;
        }
    }
    Ok(())
}

#[inline(never)]
pub fn tail(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let Some(RangeOpts { by_bytes, count, special_sign: plus, quiet, verbose, zero, follow, retry, sleep_interval, files }) = parse_range_opts(args, io, true) else { return 1 };
    // GNU tail: `-F` / `--follow=name` cannot follow stdin ('-') even alongside other files.
    if follow == FollowMode::Name && files.iter().any(|&f| is_dev_stdin(f)) {
        io.err("tail: cannot follow '-' by name\n");
        return 1;
    }
    // Do not consume shared stdin or even open named operands for tail -0 (unless following).
    if count == 0 && !plus && follow == FollowMode::None { return 0; }
    let show_hdr = verbose || (!quiet && files.len() > 1);
    let sep = if zero { 0u8 } else { b'\n' };
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut st = 0;
    let mut header = show_hdr.then_some(true);
    let mut last_printed: Option<usize> = None;
    let mut entries: Vec<FollowEntry<'_>> = Vec::new();
    for &f in &files {
        let is_stdin = is_dev_stdin(f);
        // GNU tail: `-F` / `--follow=name` on stdin fails immediately before reading or printing.
        if follow == FollowMode::Name && is_stdin {
            io.err("tail: cannot follow '-' by name\n");
            st = 1;
            continue;
        }
        let file = match range_input(f, io, cwd, "tail", &mut out, &mut header, false) {
            Ok(Some(file)) => file,
            Ok(None) => continue,
            Err(SIGPIPE) => return SIGPIPE,
            Err(_) => {
                if follow != FollowMode::None && retry && !is_stdin {
                    entries.push(FollowEntry {
                        name: f,
                        is_stdin: false,
                        is_regular: false,
                        file: None,
                        offset: 0,
                        file_id: None,
                    });
                } else {
                    st = 1;
                }
                continue;
            }
        };
        let is_regular = is_regular_disk_file(&file);
        if count == 0 && !plus {
            // Follow mode with -n 0 / -c 0: position at current end without emitting existing bytes.
            if is_stdin && !is_regular {
                // Drain non-regular stdin pipe to EOF, then ignore `-f` (a closed pipe gets no more data).
                let mut fr = &file;
                let mut tmp = [0u8; 64 * 1024];
                loop {
                    match fr.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                continue;
            }
            let offset = if is_regular {
                let mut fr = &file;
                fr.seek(SeekFrom::End(0)).unwrap_or_else(|_| file.metadata().map_or(0, |m| m.len()))
            } else {
                0
            };
            let file_id = if is_regular { file_id_of_file(&file) } else { None };
            if show_hdr { last_printed = Some(entries.len()); }
            entries.push(FollowEntry { name: f, is_stdin, is_regular, file: Some(file), offset, file_id });
            continue;
        }
        let r_res = (|| -> Result<std::io::Result<()>, ()> {
            if plus {
                let mut skip = count.saturating_sub(1);
                if by_bytes {
                    if let Some((base, len)) = is_seekable_file(&file) {
                        let target = base.saturating_add(skip).min(len);
                        let mut fr = &file;
                        fr.seek(SeekFrom::Start(target))
                            .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e))?;
                        return stream_copy_n(&file, &mut out, None)
                            .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e));
                    }
                    let mut fr = &file;
                    let mut buf = [0u8; 64 * 1024];
                    while skip > 0 {
                        let want = (buf.len() as u64).min(skip) as usize;
                        match fr.read(&mut buf[..want]) {
                            Ok(0) => return Ok(Ok(())),
                            Ok(n) => skip -= n as u64,
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(e) => { crate::applets::err_io(io, "tail", &(f), &e); return Err(()); }
                        }
                    }
                    return stream_copy_n(&file, &mut out, None)
                        .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e));
                }
                let mut rd = BufReader::with_capacity(64 * 1024, &file);
                while skip > 0 {
                    let buf = match rd.fill_buf() {
                        Ok(b) if b.is_empty() => return Ok(Ok(())),
                        Ok(b) => b,
                        Err(e) => { crate::applets::err_io(io, "tail", &(f), &e); return Err(()); }
                    };
                    let mut consumed = buf.len();
                    for hit in memchr::memchr_iter(sep, buf) {
                        skip -= 1;
                        if skip == 0 {
                            consumed = hit + 1;
                            break;
                        }
                    }
                    rd.consume(consumed);
                }
                loop {
                    let buf = match rd.fill_buf() {
                        Ok(b) if b.is_empty() => return Ok(Ok(())),
                        Ok(b) => b,
                        Err(e) => { crate::applets::err_io(io, "tail", &(f), &e); return Err(()); }
                    };
                    let n = buf.len();
                    if let Err(e) = out.write_all(buf) {
                        return Ok(Err(e));
                    }
                    rd.consume(n);
                }
            }
            // Last `count` bytes or lines
            if let Some((base, len)) = is_seekable_file(&file) {
                let start = if by_bytes {
                    base + (len - base).saturating_sub(count)
                } else {
                    rfind_nth_line_start(&file, base, len, sep, count)
                        .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e))?
                };
                let mut fr = &file;
                fr.seek(SeekFrom::Start(start))
                    .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e))?;
                return stream_copy_n(&file, &mut out, None)
                    .map_err(|e| crate::applets::err_io(io, "tail", &(f), &e));
            }
            // Non-seekable stream (pipe)
            if by_bytes {
                let cap = count.min(usize::MAX as u64) as usize;
                if cap <= 8 * 1024 * 1024 {
                    let mut ring = Vec::new();
                    let mut pos = 0usize;
                    let mut wrapped = false;
                    let mut tmp = [0u8; 64 * 1024];
                    let mut fr = &file;
                    loop {
                        let n = match fr.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => n,
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(e) => { crate::applets::err_io(io, "tail", &(f), &e); return Err(()); }
                        };
                        let mut src = &tmp[..n];
                        if !wrapped && ring.len() < cap {
                            let take = (cap - ring.len()).min(src.len());
                            ring.extend_from_slice(&src[..take]);
                            src = &src[take..];
                            if ring.len() == cap {
                                wrapped = true;
                                pos = 0;
                            }
                        }
                        if !src.is_empty() {
                            if src.len() >= cap {
                                ring.copy_from_slice(&src[src.len() - cap..]);
                                pos = 0;
                            } else {
                                let first = (cap - pos).min(src.len());
                                ring[pos..pos + first].copy_from_slice(&src[..first]);
                                pos = (pos + first) % cap;
                                let rest = &src[first..];
                                if !rest.is_empty() {
                                    ring[..rest.len()].copy_from_slice(rest);
                                    pos = rest.len();
                                }
                            }
                        }
                    }
                    let wr = if wrapped {
                        out.write_all(&ring[pos..]).and_then(|_| out.write_all(&ring[..pos]))
                    } else {
                        out.write_all(&ring)
                    };
                    return Ok(wr);
                }
                let data = read_contents(&file, f, io, "tail")?;
                let start = data.len().saturating_sub(cap);
                return Ok(out.write_all(&data[start..]));
            }
            let cap = count.min(usize::MAX as u64) as usize;
            if cap <= 256 * 1024 {
                let mut rd = BufReader::with_capacity(64 * 1024, &file);
                let mut ring: Vec<Vec<u8>> = Vec::new();
                let mut head_i = 0usize;
                let mut cur = Vec::new();
                loop {
                    match read_record_ex(&mut rd, sep, &mut cur, false) {
                        Ok(None) => break,
                        Ok(Some(_)) => {}
                        Err(e) => { crate::applets::err_io(io, "tail", &(f), &e); return Err(()); }
                    }
                    if ring.len() < cap {
                        ring.push(std::mem::take(&mut cur));
                    } else {
                        std::mem::swap(&mut ring[head_i], &mut cur);
                        head_i = (head_i + 1) % cap;
                    }
                }
                for slot in ring[head_i..].iter().chain(ring[..head_i].iter()) {
                    if let Err(e) = out.write_all(slot) {
                        return Ok(Err(e));
                    }
                }
                return Ok(Ok(()));
            }
            let data = read_contents(&file, f, io, "tail")?;
            let mut end = data.len();
            if end > 0 && data[end - 1] == sep { end -= 1; }
            let mut k = 0u64;
            let mut pos = 0usize;
            let mut cur = end;
            loop {
                match data[..cur].iter().rposition(|&b| b == sep) {
                    Some(j) => {
                        k += 1;
                        if k == count { pos = j + 1; break; }
                        cur = j;
                    }
                    None => break,
                }
            }
            Ok(out.write_all(&data[pos..]))
        })();
        match r_res {
            Err(()) => {
                st = 1;
                last_printed = None;
            }
            Ok(Err(e)) => return finish_w(Err(e), st),
            Ok(Ok(())) => {
                if follow != FollowMode::None {
                    // GNU tail: `-f` on a pipe/FIFO stdin is ignored once initial input hits EOF
                    // (a closed pipe can never receive further data); `-F` on stdin is an error.
                    if is_stdin && !is_regular {
                        if follow == FollowMode::Name {
                            io.err("tail: cannot follow '-' by name\n");
                            st = 1;
                        }
                    } else {
                        let offset = if is_regular {
                            let mut fr = &file;
                            fr.stream_position().unwrap_or_else(|_| file.metadata().map_or(0, |m| m.len()))
                        } else {
                            0
                        };
                        let file_id = if is_regular { file_id_of_file(&file) } else { None };
                        if show_hdr { last_printed = Some(entries.len()); }
                        entries.push(FollowEntry { name: f, is_stdin, is_regular, file: Some(file), offset, file_id });
                    }
                }
            }
        }
    }
    if follow == FollowMode::None || entries.is_empty() {
        return finish_w(out.flush(), st);
    }
    if let Err(e) = out.flush() {
        return finish_w(Err(e), st);
    }
    let mut header_first = header.unwrap_or(true);
    let mut fbuf = vec![0u8; 64 * 1024];
    let poll_dur = Duration::from_secs_f64(sleep_interval.clamp(0.005, 86400.0));
    let slice_dur = Duration::from_millis(50);
    loop {
        if let Some(sig) = crate::proc::peek_unignored_signal() {
            return 128 + sig;
        }
        let mut any_new = false;
        for (idx, entry) in entries.iter_mut().enumerate() {
            if let Some(sig) = crate::proc::peek_unignored_signal() {
                return 128 + sig;
            }
            if follow == FollowMode::Name && !entry.is_stdin {
                let p = path::resolve(cwd, entry.name);
                let opened = match File::open(&p) {
                    #[cfg(windows)]
                    Err(e) if e.kind() == ErrorKind::PermissionDenied && p.is_dir() => Err(ErrorKind::IsADirectory),
                    #[cfg(not(windows))]
                    Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => Err(ErrorKind::IsADirectory),
                    Ok(f) => Ok(f),
                    Err(e) => Err(e.kind()),
                };
                match opened {
                    Ok(new_f) => {
                        let new_id = file_id_of_file(&new_f);
                        let replaced = match (&entry.file, entry.file_id, new_id) {
                            (None, _, _) => true,
                            (Some(_), Some(old_id), Some(nid)) => old_id != nid,
                            _ => false,
                        };
                        if replaced {
                            if entry.file.is_some() {
                                if let Err(e) = tail_follow_drain(
                                    entry, idx, show_hdr, &mut header_first, &mut last_printed, &mut out, &mut fbuf, &mut any_new,
                                ) {
                                    return finish_w(Err(e), st);
                                }
                            }
                            entry.is_regular = is_regular_disk_file(&new_f);
                            entry.file = Some(new_f);
                            entry.file_id = new_id;
                            entry.offset = 0;
                        }
                    }
                    Err(_) => {
                        if entry.file.is_some() {
                            if let Err(e) = tail_follow_drain(
                                entry, idx, show_hdr, &mut header_first, &mut last_printed, &mut out, &mut fbuf, &mut any_new,
                            ) {
                                return finish_w(Err(e), st);
                            }
                            if retry {
                                entry.file = None;
                                entry.file_id = None;
                                entry.offset = 0;
                            }
                        }
                    }
                }
            }
            if let Err(e) = tail_follow_drain(
                entry, idx, show_hdr, &mut header_first, &mut last_printed, &mut out, &mut fbuf, &mut any_new,
            ) {
                return finish_w(Err(e), st);
            }
        }
        if !any_new {
            let mut rem = poll_dur;
            while !rem.is_zero() {
                if let Some(sig) = crate::proc::peek_unignored_signal() {
                    return 128 + sig;
                }
                let step = rem.min(slice_dur);
                std::thread::sleep(step);
                rem = rem.saturating_sub(step);
            }
        }
    }
}
