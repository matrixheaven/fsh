use super::*;

pub(super) const SIGPIPE: i32 = 141;

pub(super) fn is_dev_stdin(p: &str) -> bool {
    matches!(p, "-" | "/dev/stdin" | "/dev/fd/0")
}

pub(super) fn stream_fd<'a>(name: &str, io: &'a Io) -> Option<&'a Fd> {
    let fd: usize = name.strip_prefix("/dev/fd/")?.parse().ok()?;
    if fd < 1024 { return None; }
    io.get_fd(fd)
}

pub(super) fn dev_out_fd(p: &str) -> Option<usize> {
    match p {
        "/dev/stdout" | "/dev/fd/1" => Some(1),
        "/dev/stderr" | "/dev/fd/2" => Some(2),
        _ => None,
    }
}

pub(super) fn io_err(e: &std::io::Error) -> String {
    crate::shell::io_err_text(e)
}

pub(super) fn is_broken(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::BrokenPipe || e.raw_os_error() == Some(232)
}

pub(super) fn finish_w(r: std::io::Result<()>, ok: i32) -> i32 {
    match r {
        Ok(()) => ok,
        Err(e) if is_broken(&e) || e.kind() == std::io::ErrorKind::WriteZero => SIGPIPE,
        Err(_) => 1,
    }
}

// On Windows an ordinary File::open cannot return a directory handle. Only
// inspect the path on access denied; Unix can open directories successfully.
pub(super) fn input_file(name: &str, io: &Io, cwd: &Path) -> std::io::Result<File> {
    if is_dev_stdin(name) {
        return io.fds[0].as_deref().ok_or(ErrorKind::NotConnected)?.try_clone();
    }
    if let Some(f) = stream_fd(name, io) { return f.try_clone(); }
    let p = path::resolve(cwd, name);
    match File::open(&p) {
        #[cfg(windows)]
        Err(e) if e.kind() == ErrorKind::PermissionDenied && p.is_dir() => Err(ErrorKind::IsADirectory.into()),
        #[cfg(not(windows))]
        Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => Err(ErrorKind::IsADirectory.into()),
        result => result,
    }
}

pub(super) fn open_reader(name: &str, io: &Io, cwd: &Path, cmd: &str) -> Result<File, ErrorKind> {
    input_file(name, io, cwd).map_err(|e| {
        let why = if is_dev_stdin(name) { "Bad file descriptor".into() } else { io_err(&e) };
        crate::applets::err_path_msg(io, cmd, &(name), &(why));
        e.kind()
    })
}

pub(super) fn read_contents(mut f: &File, name: &str, io: &Io, cmd: &str) -> Result<Vec<u8>, ()> {
    let cap = f.metadata().ok().filter(|m| m.is_file())
        .map_or(0, |m| (m.len() as usize).min(256 * 1024 * 1024));
    let mut buf = Vec::with_capacity(cap.saturating_add(1));
    f.read_to_end(&mut buf).map_err(|e| crate::applets::err_io(io, cmd, &(name), &e))?;
    Ok(buf)
}

pub(super) fn read_all_input(name: &str, io: &Io, cwd: &Path, cmd: &str) -> Result<Vec<u8>, ()> {
    if is_dev_stdin(name) {
        let f = io.fds[0].as_deref().ok_or_else(|| io.errf(format_args!("{}: {}: Bad file descriptor\n", cmd, name)))?;
        return read_contents(f, name, io, cmd);
    }
    read_contents(&open_reader(name, io, cwd, cmd).map_err(|_| ())?, name, io, cmd)
}

pub(super) enum InFile<'a> {
    Borrow(&'a File),
    Owned(File),
}

impl<'a> InFile<'a> {
    pub(super) fn as_file(&self) -> &File {
        match self {
            InFile::Borrow(f) => f,
            InFile::Owned(f) => f,
        }
    }
}

pub(super) fn open_in_file<'a>(name: &str, io: &'a Io, cwd: &Path, cmd: &str) -> Result<InFile<'a>, ()> {
    if is_dev_stdin(name) {
        let f = io.fds[0].as_deref().ok_or_else(|| io.errf(format_args!("{}: {}: Bad file descriptor\n", cmd, name)))?;
        return Ok(InFile::Borrow(f));
    }
    open_reader(name, io, cwd, cmd).map(InFile::Owned).map_err(|_| ())
}

pub(super) fn is_regular_disk_file(f: &File) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetFileType(f.as_raw_handle() as _) } != 1 {
            return false;
        }
    }
    f.metadata().is_ok_and(|m| m.is_file())
}

pub(crate) use fsh_runtime::files::file_id_of_file;

pub(super) fn is_seekable_file(f: &File) -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetFileType(f.as_raw_handle() as _) } != 1 {
            return None;
        }
    }
    let m = f.metadata().ok()?;
    if !m.is_file() {
        return None;
    }
    let len = m.len();
    if len == 0 {
        return None;
    }
    let mut fr = f;
    let cur = fr.stream_position().ok()?;
    if cur >= len {
        return None;
    }
    #[cfg(unix)]
    {
        let mut b = [0u8; 1];
        if fr.seek(SeekFrom::Start(len - 1)).is_err() || fr.read(&mut b).ok() != Some(1) {
            let _ = fr.seek(SeekFrom::Start(cur));
            return None;
        }
        if fr.seek(SeekFrom::Start(cur)).is_err() {
            return None;
        }
    }
    Some((cur, len))
}

#[inline(never)]
pub(super) fn read_record_ex(rd: &mut BufReader<&File>, sep: u8, buf: &mut Vec<u8>, strip_sep: bool) -> std::io::Result<Option<bool>> {
    buf.clear();
    let mut got = false;
    loop {
        let avail = match rd.fill_buf() {
            Ok(b) if b.is_empty() => return Ok(got.then_some(false)),
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        got = true;
        if let Some(pos) = memchr::memchr(sep, avail) {
            let take = if strip_sep { pos } else { pos + 1 };
            buf.extend_from_slice(&avail[..take]);
            rd.consume(pos + 1);
            return Ok(Some(true));
        }
        let n = avail.len();
        buf.extend_from_slice(avail);
        rd.consume(n);
    }
}

pub(super) fn read_record(rd: &mut BufReader<&File>, sep: u8, buf: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    read_record_ex(rd, sep, buf, true)
}

#[inline(never)]
pub(super) fn read_rec_err(
    rd: &mut BufReader<&File>, sep: u8, buf: &mut Vec<u8>,
    io: &Io, cmd: &str, name: &str, out: &mut BufWriter<&Stream>,
) -> Result<bool, ()> {
    match read_record_ex(rd, sep, buf, true) {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Ok(false),
        Err(e) => {
            let _ = out.flush();
            crate::applets::err_io(io, cmd, name, &e);
            Err(())
        }
    }
}

#[inline(never)]
pub(super) fn stream_copy_n(mut f: &File, out: &mut BufWriter<&Stream>, mut limit: Option<u64>) -> Result<std::io::Result<()>, std::io::Error> {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let want = match limit {
            Some(0) => return Ok(Ok(())),
            Some(rem) => (buf.len() as u64).min(rem) as usize,
            None => buf.len(),
        };
        match f.read(&mut buf[..want]) {
            Ok(0) => return Ok(Ok(())),
            Ok(n) => {
                if let Err(e) = out.write_all(&buf[..n]) {
                    return Ok(Err(e));
                }
                if let Some(rem) = limit.as_mut() {
                    *rem -= n as u64;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Find start offset of the last `n` `sep`-delimited lines in seekable file `[base..len)`.
#[inline(never)]
pub(super) fn rfind_nth_line_start(mut f: &File, base: u64, len: u64, sep: u8, n: u64) -> std::io::Result<u64> {
    if n == 0 || len <= base {
        return Ok(len);
    }
    let mut pos = len;
    let mut last = [0u8; 1];
    f.seek(SeekFrom::Start(len - 1))?;
    f.read_exact(&mut last)?;
    if last[0] == sep {
        pos -= 1;
    }
    let mut rem = n;
    let mut buf = vec![0u8; 64 * 1024];
    while pos > base {
        let start = pos.saturating_sub(buf.len() as u64).max(base);
        let chunk_len = (pos - start) as usize;
        f.seek(SeekFrom::Start(start))?;
        f.read_exact(&mut buf[..chunk_len])?;
        for hit in memchr::memrchr_iter(sep, &buf[..chunk_len]) {
            rem -= 1;
            if rem == 0 {
                return Ok(start + hit as u64 + 1);
            }
        }
        pos = start;
    }
    Ok(base)
}

#[inline(never)]
pub(super) fn out_writer(io: &Io) -> Option<BufWriter<&Stream>> {
    io.fds[1].as_deref().map(|f| BufWriter::with_capacity(64 * 1024, f))
}

#[inline(never)]
pub(super) fn parse_size_u64_ex(s: &str, clamp: bool) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() { return None; }
    let (num, mult) = if let Some(r) = s.strip_suffix("KB") { (r, 1000u64) }
        else if let Some(r) = s.strip_suffix("MB") { (r, 1_000_000) }
        else if let Some(r) = s.strip_suffix("GB") { (r, 1_000_000_000) }
        else if let Some(r) = s.strip_suffix("KiB").or_else(|| s.strip_suffix('K')).or_else(|| s.strip_suffix('k')) { (r, 1024) }
        else if let Some(r) = s.strip_suffix("MiB").or_else(|| s.strip_suffix('M')).or_else(|| s.strip_suffix('m')) { (r, 1024 * 1024) }
        else if let Some(r) = s.strip_suffix("GiB").or_else(|| s.strip_suffix('G')).or_else(|| s.strip_suffix('g')) { (r, 1024 * 1024 * 1024) }
        else if let Some(r) = s.strip_suffix('b') { (r, 512) }
        else { (s, 1) };
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match num.parse::<u64>() {
        Ok(n) => if clamp { Some(n.saturating_mul(mult)) } else { n.checked_mul(mult) },
        Err(_) if clamp => Some(u64::MAX),
        Err(_) => None,
    }
}

pub(super) fn parse_size_u64(s: &str) -> Option<u64> {
    parse_size_u64_ex(s, false)
}

pub(super) fn parse_obsolete_count(s: &str, is_tail: bool) -> Option<(u64, bool, Option<bool>, bool)> {
    let split = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if split == 0 { return None; }
    let mut n = s[..split].parse::<u64>().unwrap_or(u64::MAX);
    let mut by_bytes = false;
    let mut qv: Option<bool> = None; // Some(true)=quiet, Some(false)=verbose
    let mut follow = false;
    for b in s[split..].bytes() {
        match b {
            b'b' => n = n.saturating_mul(512),
            b'k' => n = n.saturating_mul(1024),
            b'm' => n = n.saturating_mul(1024 * 1024),
            b'c' => by_bytes = true,
            b'l' => by_bytes = false,
            b'f' if is_tail => follow = true,
            b'q' if !is_tail => qv = Some(true),
            b'v' if !is_tail => qv = Some(false),
            _ => return None,
        }
    }
    Some((n, by_bytes, qv, follow))
}

#[inline(never)]
pub(super) fn split_records<'a>(data: &'a [u8], sep: u8) -> Vec<&'a [u8]> {
    if data.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity((data.len() / 32).clamp(16, 1 << 20));
    let mut start = 0;
    for i in memchr::memchr_iter(sep, data) {
        out.push(&data[start..i]);
        start = i + 1;
    }
    if start < data.len() {
        out.push(&data[start..]);
    }
    out
}

// ========================================================================= cat

fn cat_is_self_output(rd: &File, out_isreg: bool, out_id: Option<(u64, u64)>) -> bool {
    if !out_isreg {
        return false;
    }
    let Some(oid) = out_id else {
        return false;
    };
    if file_id_of_file(rd) != Some(oid) {
        return false;
    }
    // Match GNU cat: only reject when the input file has unread bytes that would be
    // re-read endlessly as stdout grows (e.g. `cat log >> log`, `cat a b > b`).
    let pos = (&*rd).stream_position().unwrap_or(0);
    let len = rd.metadata().map_or(0, |m| m.len());
    pos < len
}

#[inline(never)]
fn cat_plain(files: &[&str], io: &Io, cwd: &Path, mut out_fd: &Stream) -> i32 {
    let mut st = 0;
    let out_isreg = is_regular_disk_file(out_fd);
    let out_id = if out_isreg { file_id_of_file(out_fd) } else { None };
    let mut stack_buf = [0u8; 4096];
    let mut heap_buf: Vec<u8> = Vec::new();
    for &f in files {
        let mut rd = match open_reader(f, io, cwd, "cat") { Ok(r) => r, Err(_) => { st = 1; continue; } };
        if cat_is_self_output(&rd, out_isreg, out_id) {
            io.errf(format_args!("cat: {}: input file is output file\n", f));
            st = 1;
            continue;
        }
        loop {
            let slice: &mut [u8] = if heap_buf.is_empty() { &mut stack_buf } else { &mut heap_buf };
            let n = match rd.read(slice) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => { crate::applets::err_io(io, "cat", f, &e); st = 1; break; }
            };
            if let Err(e) = out_fd.write_all(&slice[..n]) {
                return finish_w(Err(e), st);
            }
            if heap_buf.is_empty() && n == stack_buf.len() {
                heap_buf.resize(256 * 1024, 0);
            }
        }
    }
    st
}

#[inline(never)]
pub fn cat(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let (mut number, mut nonblank, mut squeeze, mut show_ends, mut show_tabs, mut show_nonprint) = (false, false, false, false, false, false);
    let mut files = Vec::new();
    let mut done = false;
    for a in args {
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            match a.as_str() {
                "--number" => number = true,
                "--number-nonblank" => nonblank = true,
                "--squeeze-blank" => squeeze = true,
                "--show-ends" => show_ends = true,
                "--show-tabs" => show_tabs = true,
                "--show-nonprinting" => show_nonprint = true,
                "--show-all" => { show_ends = true; show_tabs = true; show_nonprint = true; }
                s if !s.starts_with("--") => {
                    for c in s[1..].chars() {
                        match c {
                            'n' => number = true,
                            'b' => nonblank = true,
                            's' => squeeze = true,
                            'E' => show_ends = true,
                            'T' => show_tabs = true,
                            'v' => show_nonprint = true,
                            'A' => { show_ends = true; show_tabs = true; show_nonprint = true; }
                            'e' => { show_ends = true; show_nonprint = true; }
                            't' => { show_tabs = true; show_nonprint = true; }
                            'u' => {}
                            _ => { crate::applets::err_invalid_opt(io, "cat", c); return 1; }
                        }
                    }
                }
                _ => { crate::applets::err_unrec_opt(io, "cat", a); return 1; }
            }
        } else {
            files.push(a.as_str());
        }
    }
    if files.is_empty() { files.push("-"); }
    let out_fd = match io.fds[1].as_deref() { Some(f) => f, None => return 1 };
    let plain = !(number || nonblank || squeeze || show_ends || show_tabs || show_nonprint);
    if plain {
        return cat_plain(&files, io, cwd, out_fd);
    }
    let mut st = 0;
    let mut out_w = out_fd;
    let mut out_buf: Vec<u8> = Vec::with_capacity(64 * 1024 + 4096);
    let mut line_no = 1u64;
    let mut at_bol = true;
    let mut prev_blank = false;
    let mut pending_cr = false;
    let cr_to_caret = show_ends && !show_nonprint;
    let line_fast = !show_nonprint && !show_tabs;
    let mut buf = vec![0u8; 64 * 1024];

    #[inline]
    fn push_cat_lineno(dst: &mut Vec<u8>, mut n: u64) {
        let mut tmp = [b' '; 20];
        let mut pos = 20usize;
        if n == 0 {
            pos -= 1;
            tmp[pos] = b'0';
        } else {
            while n > 0 {
                pos -= 1;
                tmp[pos] = b'0' + (n % 10) as u8;
                n /= 10;
            }
        }
        let start = pos.min(14);
        dst.extend_from_slice(&tmp[start..20]);
        dst.push(b'\t');
    }

    let out_isreg = is_regular_disk_file(out_fd);
    let out_id = if out_isreg { file_id_of_file(out_fd) } else { None };
    for f in files {
        if !out_buf.is_empty() {
            if let Err(we) = out_w.write_all(&out_buf) {
                return finish_w(Err(we), st);
            }
            out_buf.clear();
        }
        let mut rd = match open_reader(f, io, cwd, "cat") { Ok(r) => r, Err(_) => { st = 1; continue; } };
        if cat_is_self_output(&rd, out_isreg, out_id) {
            io.errf(format_args!("cat: {}: input file is output file\n", f));
            st = 1;
            continue;
        }
        loop {
            let n = match rd.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    if !out_buf.is_empty() {
                        if let Err(we) = out_w.write_all(&out_buf) {
                            return finish_w(Err(we), st);
                        }
                        out_buf.clear();
                    }
                    crate::applets::err_io(io, "cat", f, &e);
                    st = 1;
                    break;
                }
            };
            let chunk = &buf[..n];
            let mut p = 0usize;
            if line_fast {
                // SIMD `memchr(b'\n')` fast path for `-n`/`-b`/`-s`/`-E` (zero per-byte loop, zero core::fmt).
                while p < chunk.len() {
                    if let Some(rel) = memchr::memchr(b'\n', &chunk[p..]) {
                        if rel == 0 {
                            if at_bol {
                                if squeeze && prev_blank {
                                    p += 1;
                                    continue;
                                }
                                prev_blank = true;
                                if number && !nonblank {
                                    push_cat_lineno(&mut out_buf, line_no);
                                    line_no += 1;
                                }
                            } else {
                                prev_blank = false;
                            }
                            if pending_cr {
                                out_buf.extend_from_slice(b"^M");
                                pending_cr = false;
                            }
                            if show_ends {
                                out_buf.push(b'$');
                            }
                            out_buf.push(b'\n');
                            at_bol = true;
                            p += 1;
                        } else {
                            if pending_cr {
                                out_buf.push(b'\r');
                                pending_cr = false;
                            }
                            if at_bol {
                                prev_blank = false;
                                if number || nonblank {
                                    push_cat_lineno(&mut out_buf, line_no);
                                    line_no += 1;
                                }
                            }
                            let seg = &chunk[p..p + rel];
                            if cr_to_caret && seg[seg.len() - 1] == b'\r' {
                                out_buf.extend_from_slice(&seg[..seg.len() - 1]);
                                out_buf.extend_from_slice(b"^M$\n");
                            } else {
                                out_buf.extend_from_slice(seg);
                                if show_ends {
                                    out_buf.push(b'$');
                                }
                                out_buf.push(b'\n');
                            }
                            at_bol = true;
                            p += rel + 1;
                        }
                    } else {
                        if pending_cr {
                            out_buf.push(b'\r');
                            pending_cr = false;
                        }
                        if at_bol {
                            prev_blank = false;
                            if number || nonblank {
                                push_cat_lineno(&mut out_buf, line_no);
                                line_no += 1;
                            }
                            at_bol = false;
                        }
                        let seg = &chunk[p..];
                        if cr_to_caret && seg[seg.len() - 1] == b'\r' {
                            out_buf.extend_from_slice(&seg[..seg.len() - 1]);
                            pending_cr = true;
                        } else {
                            out_buf.extend_from_slice(seg);
                        }
                        p = chunk.len();
                    }
                    if out_buf.len() >= 64 * 1024 {
                        if let Err(e) = out_w.write_all(&out_buf) {
                            return finish_w(Err(e), st);
                        }
                        out_buf.clear();
                    }
                }
            } else {
                // 8-byte SWAR printable-ASCII fast path for `-A`/`-v`/`-e`/`-t`/`-T`.
                while p < chunk.len() {
                    let b = chunk[p];
                    if b == b'\n' {
                        if at_bol {
                            if squeeze && prev_blank {
                                p += 1;
                                continue;
                            }
                            prev_blank = true;
                            if number && !nonblank {
                                push_cat_lineno(&mut out_buf, line_no);
                                line_no += 1;
                            }
                        } else {
                            prev_blank = false;
                        }
                        if pending_cr {
                            out_buf.extend_from_slice(b"^M");
                            pending_cr = false;
                        }
                        if show_ends {
                            out_buf.push(b'$');
                        }
                        out_buf.push(b'\n');
                        at_bol = true;
                        p += 1;
                    } else {
                        if pending_cr {
                            out_buf.push(b'\r');
                            pending_cr = false;
                        }
                        if at_bol {
                            prev_blank = false;
                            if number || nonblank {
                                push_cat_lineno(&mut out_buf, line_no);
                                line_no += 1;
                            }
                            at_bol = false;
                        }
                        let start = p;
                        while p + 8 <= chunk.len() {
                            let w = u64::from_ne_bytes([
                                chunk[p], chunk[p + 1], chunk[p + 2], chunk[p + 3],
                                chunk[p + 4], chunk[p + 5], chunk[p + 6], chunk[p + 7],
                            ]);
                            if (w & 0x8080_8080_8080_8080) == 0
                                && (w.wrapping_sub(0x2020_2020_2020_2020) & 0x8080_8080_8080_8080) == 0
                                && (w.wrapping_add(0x0101_0101_0101_0101) & 0x8080_8080_8080_8080) == 0
                            {
                                p += 8;
                            } else {
                                break;
                            }
                        }
                        while p < chunk.len() {
                            let c = chunk[p];
                            if c == b'\n'
                                || (cr_to_caret && c == b'\r')
                                || (show_tabs && c == b'\t')
                                || (show_nonprint && c != b'\t' && !(0x20..=0x7e).contains(&c))
                            {
                                break;
                            }
                            p += 1;
                        }
                        if p > start {
                            out_buf.extend_from_slice(&chunk[start..p]);
                        } else {
                            if b == b'\r' && cr_to_caret {
                                pending_cr = true;
                            } else if b == b'\t' && show_tabs {
                                out_buf.extend_from_slice(b"^I");
                            } else if show_nonprint && b != b'\t' {
                                let lo = if b >= 128 {
                                    out_buf.extend_from_slice(b"M-");
                                    b - 128
                                } else {
                                    b
                                };
                                if lo < 32 {
                                    out_buf.push(b'^');
                                    out_buf.push(lo + 64);
                                } else if lo == 127 {
                                    out_buf.extend_from_slice(b"^?");
                                } else {
                                    out_buf.push(lo);
                                }
                            } else {
                                out_buf.push(b);
                            }
                            p += 1;
                        }
                    }
                    if out_buf.len() >= 64 * 1024 {
                        if let Err(e) = out_w.write_all(&out_buf) {
                            return finish_w(Err(e), st);
                        }
                        out_buf.clear();
                    }
                }
            }
        }
    }
    if pending_cr {
        out_buf.push(b'\r');
    }
    if !out_buf.is_empty() {
        if let Err(e) = out_w.write_all(&out_buf) {
            return finish_w(Err(e), st);
        }
    }
    finish_w(out_w.flush(), st)
}
