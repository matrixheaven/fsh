use super::*;

// ========================================================================= basename / dirname / yes

pub fn basename_with_posix(args: &[String], io: &Io, _posixly_correct: bool) -> i32 {
    let (mut multi, mut zero) = (false, false);
    let mut suffix: Option<String> = None;
    let mut ops = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a.len() > 1 {
            if a == "--multiple" { multi = true; }
            else if a == "--zero" { zero = true; }
            else if a == "--suffix" {
                i += 1;
                match args.get(i) {
                    Some(v) => { suffix = Some(v.clone()); multi = true; }
                    None => { io.err("basename: option '--suffix' requires an argument\n"); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--suffix=") {
                suffix = Some(v.to_string());
                multi = true;
            } else if !a.starts_with("--") {
                let mut chars = a[1..].chars();
                while let Some(c) = chars.next() {
                    match c {
                        'a' => multi = true,
                        'z' => zero = true,
                        's' => {
                            multi = true;
                            let rest = chars.as_str();
                            if !rest.is_empty() {
                                suffix = Some(rest.to_string());
                            } else {
                                i += 1;
                                match args.get(i) {
                                    Some(v) => suffix = Some(v.clone()),
                                    None => { io.err("basename: option requires an argument -- 's'\n"); return 1; }
                                }
                            }
                            break;
                        }
                        _ => { crate::applets::err_invalid_opt(io, "basename", c); return 1; }
                    }
                }
            } else {
                crate::applets::err_unrec_opt(io, "basename", a);
                return 1;
            }
        } else {
            // GNU basename uses "+as:z" and stops option parsing at the first operand.
            done = true;
            ops.push(a.to_string());
        }
        i += 1;
    }
    if ops.is_empty() {
        io.err("basename: missing operand\n");
        return 1;
    }
    if !multi && ops.len() > 2 {
        crate::applets::err_extra(io, "basename", &(ops[2]));
        return 1;
    }
    if !multi && ops.len() == 2 {
        suffix = Some(ops.pop().unwrap());
    }
    let sep = if zero { b'\0' } else { b'\n' };
    let mut out = Vec::new();
    let raw_suf = suffix.as_deref().map(crate::shell::decode_raw_bytes);
    for s in ops {
        let norm = path::raw_path_with_slashes(&s);
        let mut raw_b = if norm.is_empty() {
            Vec::new()
        } else {
            let mut end = norm.len();
            while end > 0 && norm[end - 1] == b'/' {
                end -= 1;
            }
            if end == 0 {
                vec![b'/']
            } else {
                let start = norm[..end].iter().rposition(|&b| b == b'/').map_or(0, |k| k + 1);
                norm[start..end].to_vec()
            }
        };
        if let Some(ref suf) = raw_suf {
            if !suf.is_empty() && raw_b.len() > suf.len() && raw_b.ends_with(suf.as_ref()) {
                raw_b.truncate(raw_b.len() - suf.len());
            }
        }
        out.extend_from_slice(&raw_b);
        out.push(sep);
    }
    if io.write(1, &out) { 0 } else { SIGPIPE }
}

pub fn dirname_with_posix(args: &[String], io: &Io, posixly_correct: bool) -> i32 {
    let mut zero = false;
    let mut ops = Vec::new();
    let mut done = false;
    for a in args {
        if !done && a == "--" { done = true; }
        else if !done && a == "--zero" { zero = true; }
        else if !done && a.starts_with('-') && a.len() > 1 && !a.starts_with("--") {
            for c in a[1..].chars() {
                if c == 'z' {
                    zero = true;
                } else {
                    crate::applets::err_invalid_opt(io, "dirname", c);
                    return 1;
                }
            }
        } else if !done && a.starts_with("--") {
            crate::applets::err_unrec_opt(io, "dirname", a);
            return 1;
        } else {
            if posixly_correct { done = true; }
            ops.push(a.clone());
        }
    }
    if ops.is_empty() {
        io.err("dirname: missing operand\n");
        return 1;
    }
    let sep = if zero { b'\0' } else { b'\n' };
    let mut out: Vec<u8> = Vec::new();
    for s in ops {
        let norm = path::raw_path_with_slashes(&s);
        if norm.is_empty() {
            out.push(b'.');
        } else {
            let mut end = norm.len();
            while end > 0 && norm[end - 1] == b'/' {
                end -= 1;
            }
            if end == 0 {
                out.push(b'/');
            } else {
                match norm[..end].iter().rposition(|&b| b == b'/') {
                    None => out.push(b'.'),
                    Some(idx) => {
                        let mut d_end = idx;
                        while d_end > 0 && norm[d_end - 1] == b'/' {
                            d_end -= 1;
                        }
                        if d_end == 0 {
                            out.push(b'/');
                        } else {
                            out.extend_from_slice(&norm[..d_end]);
                        }
                    }
                }
            }
        }
        out.push(sep);
    }
    if io.write(1, &out) { 0 } else { SIGPIPE }
}

pub fn yes(args: &[String], io: &Io) -> i32 {
    let mut start = 0;
    if let Some(first) = args.first() {
        if first == "--" {
            start = 1;
        } else if first.starts_with('-') && first.len() > 1 {
            crate::applets::err_invalid_opt_str(io, "yes", first);
            return 1;
        }
    }
    let rest = &args[start..];
    let line = if rest.is_empty() { "y".to_string() } else { rest.join(" ") };
    let line_bytes = crate::shell::decode_raw_bytes(&line);
    let mut chunk = Vec::with_capacity(16 * 1024);
    while chunk.len() < 8 * 1024 {
        chunk.extend_from_slice(&line_bytes);
        chunk.push(b'\n');
    }
    let mut f = match io.fds[1].as_deref() { Some(f) => f, None => return 1 };
    loop {
        if let Err(e) = f.write_all(&chunk) {
            return if is_broken(&e) { SIGPIPE } else { 1 };
        }
    }
}

// ========================================================================= expand

pub(crate) struct ExpandTabs {
    stops: Vec<u64>,
    extend: Option<u64>,
    increment: Option<u64>,
}

impl ExpandTabs {
    pub(crate) fn for_unexpand(spec: &str) -> Option<Self> {
        let mut tabs = Self { stops: vec![], extend: None, increment: None };
        parse_expand_tabs(spec, &mut tabs.stops, &mut tabs.extend, &mut tabs.increment, &Io::default()).then_some(tabs)
    }

    pub(crate) fn exhausted(&self, col: u64) -> bool {
        self.stops.len() > 1 && self.extend.is_none() && self.increment.is_none()
            && self.stops.last().is_some_and(|&last| col >= last)
    }

    pub(crate) fn spaces_at(&self, col: u64) -> u64 {
        if self.stops.is_empty() {
            if let Some(ext) = self.extend {
                return ext - (col % ext);
            }
            if let Some(inc) = self.increment {
                return inc - (col % inc);
            }
            return 8 - (col % 8);
        }
        if self.stops.len() == 1 && self.extend.is_none() && self.increment.is_none() {
            let n = self.stops[0];
            return n - (col % n);
        }
        for &t in &self.stops {
            if t > col {
                return t - col;
            }
        }
        if let Some(ext) = self.extend {
            return ext - (col % ext);
        }
        if let Some(inc) = self.increment {
            let last = *self.stops.last().unwrap();
            return inc - ((col - last) % inc);
        }
        1
    }
}

fn parse_expand_tabs(
    spec: &str,
    stops: &mut Vec<u64>,
    extend: &mut Option<u64>,
    increment: &mut Option<u64>,
    io: &Io,
) -> bool {
    let mut added = false;
    for tok in spec.split(|c: char| c == ',' || c == ' ' || c == '\t') {
        if tok.is_empty() {
            continue;
        }
        if extend.is_some() || increment.is_some() {
            io.err("expand: '/' or '+' specifier only allowed with the last value\n");
            return false;
        }
        let (kind, num_s) = if let Some(rest) = tok.strip_prefix('/') {
            (1u8, rest)
        } else if let Some(rest) = tok.strip_prefix('+') {
            (2u8, rest)
        } else {
            (0u8, tok)
        };
        if num_s.is_empty() || !num_s.bytes().all(|b| b.is_ascii_digit()) {
            io.errf(format_args!("expand: tab size contains invalid character(s): '{}'\n", tok));
            return false;
        }
        let Ok(val) = num_s.parse::<u64>() else {
            io.errf(format_args!("expand: tab stop is too large '{}'\n", num_s));
            return false;
        };
        if val == 0 {
            io.err("expand: tab size cannot be 0\n");
            return false;
        }
        match kind {
            1 => *extend = Some(val),
            2 => *increment = Some(val),
            _ => {
                if stops.last().is_some_and(|&prev| val <= prev) {
                    io.err("expand: tab sizes must be ascending\n");
                    return false;
                }
                stops.push(val);
            }
        }
        added = true;
    }
    if !added {
        io.err("expand: tab size cannot be 0\n");
        return false;
    }
    true
}

fn push_spaces(obuf: &mut Vec<u8>, mut n: u64) {
    const SPACES: [u8; 64] = [b' '; 64];
    while n > 0 {
        let take = n.min(SPACES.len() as u64) as usize;
        obuf.extend_from_slice(&SPACES[..take]);
        n -= take as u64;
    }
}

#[allow(dead_code)]
#[inline(never)]
fn expand_width(unit: &[u8]) -> u64 {
    std::str::from_utf8(unit).ok().and_then(|s| s.chars().next())
        .map_or(unit.len() as u64, char_display_width)
}

pub fn expand(args: &[String], io: &Io, cwd: &Path) -> i32 {
    expand_with_locale(args, io, cwd, false)
}

#[inline(never)]
pub fn expand_with_locale(args: &[String], io: &Io, cwd: &Path, c_locale: bool) -> i32 {
    let mut initial = false;
    let mut stops: Vec<u64> = Vec::new();
    let mut extend: Option<u64> = None;
    let mut increment: Option<u64> = None;
    let mut files: Vec<&str> = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "--initial" {
                initial = true;
            } else if a == "--tabs" {
                i += 1;
                let Some(v) = args.get(i).map(String::as_str) else {
                    crate::applets::err_opt_arg(io, "expand", "--tabs");
                    return 1;
                };
                if !parse_expand_tabs(v, &mut stops, &mut extend, &mut increment, io) {
                    return 1;
                }
            } else if let Some(v) = a.strip_prefix("--tabs=") {
                if !parse_expand_tabs(v, &mut stops, &mut extend, &mut increment, io) {
                    return 1;
                }
            } else if a.starts_with("--") {
                crate::applets::err_unrec_opt(io, "expand", a);
                return 1;
            } else {
                let mut rest = &a[1..];
                while let Some(c) = rest.chars().next() {
                    match c {
                        'i' => {
                            initial = true;
                            rest = &rest[1..];
                        }
                        't' => {
                            let val = if rest.len() > 1 {
                                &rest[1..]
                            } else {
                                i += 1;
                                let Some(v) = args.get(i).map(String::as_str) else {
                                    io.err("expand: option requires an argument -- 't'\n");
                                    return 1;
                                };
                                v
                            };
                            if !parse_expand_tabs(val, &mut stops, &mut extend, &mut increment, io) {
                                return 1;
                            }
                            break;
                        }
                        '0'..='9' => {
                            if !parse_expand_tabs(rest, &mut stops, &mut extend, &mut increment, io) {
                                return 1;
                            }
                            break;
                        }
                        _ => {
                            crate::applets::err_invalid_opt(io, "expand", c);
                            return 1;
                        }
                    }
                }
            }
        } else {
            files.push(a);
        }
        i += 1;
    }
    if files.is_empty() {
        files.push("-");
    }
    let uniform_w: Option<u64> = if extend.is_none() && increment.is_none() && stops.len() <= 1 {
        Some(stops.first().copied().unwrap_or(8))
    } else {
        None
    };
    let tabs = ExpandTabs { stops, extend, increment };
    let Some(mut out_f) = io.fds[1].as_deref() else { return 1 };
    let mut st = 0;
    let mut col: u64 = 0;
    let mut convert = true;
    let mut rbuf = vec![0u8; 128 * 1024];
    let mut obuf = Vec::with_capacity(256 * 1024);
    const FLUSH_AT: usize = 192 * 1024;
    const SPACES16: [u8; 16] = [b' '; 16];
    let mut wbuf: Vec<u8> = if !initial && uniform_w.is_some_and(|w| w <= 16) {
        vec![0u8; 256 * 1024 + 64]
    } else {
        Vec::new()
    };
    let mut wp: usize = 0;
    for f in files {
        let in_file = match open_in_file(f, io, cwd, "expand") {
            Ok(x) => x,
            Err(()) => { st = 1; continue; }
        };
        let mut fr = in_file.as_file();
        let mut pending = [0u8; 4];
        let mut pending_len = 0usize;
        loop {
            let n = match fr.read(&mut rbuf) {
                Ok(0) => {
                    if pending_len > 0 {
                        if wp > 0 {
                            if let Err(e) = out_f.write_all(&wbuf[..wp]) {
                                return finish_w(Err(e), st);
                            }
                            wp = 0;
                        }
                        obuf.extend_from_slice(&pending[..pending_len]);
                        col = col.saturating_add(pending_len as u64);
                    }
                    break;
                }
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    if wp > 0 {
                        let _ = out_f.write_all(&wbuf[..wp]);
                        wp = 0;
                    }
                    if !obuf.is_empty() {
                        let _ = out_f.write_all(&obuf);
                        obuf.clear();
                    }
                    crate::applets::err_io(io, "expand", f, &e);
                    st = 1;
                    break;
                }
            };
            let chunk = &rbuf[..n];
            let mut pos = 0usize;
            if pending_len > 0 {
                let need = match pending[0] {
                    0xC2..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF4 => 4,
                    _ => 1,
                };
                while pending_len < need && pos < chunk.len() && (chunk[pos] & 0xC0) == 0x80 {
                    pending[pending_len] = chunk[pos];
                    pending_len += 1;
                    pos += 1;
                }
                if pending_len < need && pos == chunk.len() {
                    continue;
                }
                if wp > 0 {
                    if let Err(e) = out_f.write_all(&wbuf[..wp]) {
                        return finish_w(Err(e), st);
                    }
                    wp = 0;
                }
                obuf.extend_from_slice(&pending[..pending_len]);
                if !c_locale && pending_len == need {
                    col = col.saturating_add(expand_width(&pending[..need]));
                } else {
                    col = col.saturating_add(pending_len as u64);
                }
                pending_len = 0;
            }
            if !initial && (c_locale || chunk[pos..].is_ascii()) {
                if let Some(uw) = uniform_w.filter(|&w| w <= 16) {
                    if !obuf.is_empty() {
                        if let Err(e) = out_f.write_all(&obuf) {
                            return finish_w(Err(e), st);
                        }
                        obuf.clear();
                    }
                    let pow2 = uw.is_power_of_two();
                    let mask = uw - 1;
                    while pos < chunk.len() {
                        if wp >= 128 * 1024 {
                            if let Err(e) = out_f.write_all(&wbuf[..wp]) {
                                return finish_w(Err(e), st);
                            }
                            wp = 0;
                        }
                        let sub_end = (pos + 8192).min(chunk.len());
                        let sub = &chunk[pos..sub_end];
                        let dst = &mut wbuf[wp..wp + sub.len() * (uw as usize) + 16];
                        let mut d = 0usize;
                        for &b in sub {
                            if b == b'\t' {
                                let sp = if pow2 {
                                    (uw - (col & mask)) as usize
                                } else {
                                    (uw - (col % uw)) as usize
                                };
                                dst[d..d + 16].copy_from_slice(&SPACES16);
                                d += sp;
                                col = col.saturating_add(sp as u64);
                            } else if b == b'\n' {
                                dst[d] = b'\n';
                                d += 1;
                                col = 0;
                            } else if b == b'\x08' {
                                dst[d] = b'\x08';
                                d += 1;
                                col = col.saturating_sub(1);
                            } else {
                                dst[d] = b;
                                d += 1;
                                col = col.saturating_add(1);
                            }
                        }
                        wp += d;
                        pos = sub_end;
                    }
                } else {
                    if wp > 0 {
                        if let Err(e) = out_f.write_all(&wbuf[..wp]) {
                            return finish_w(Err(e), st);
                        }
                        wp = 0;
                    }
                    let pow2 = uniform_w.is_some_and(u64::is_power_of_two);
                    while pos < chunk.len() {
                        match memchr::memchr3(b'\t', b'\n', b'\x08', &chunk[pos..]) {
                            Some(rel) => {
                                if rel > 0 {
                                    obuf.extend_from_slice(&chunk[pos..pos + rel]);
                                    col = col.saturating_add(rel as u64);
                                    pos += rel;
                                }
                                match chunk[pos] {
                                    b'\t' => {
                                        let sp = match uniform_w {
                                            Some(w) if pow2 => w - (col & (w - 1)),
                                            Some(w) => w - (col % w),
                                            None => tabs.spaces_at(col),
                                        };
                                        push_spaces(&mut obuf, sp);
                                        col = col.saturating_add(sp);
                                    }
                                    b'\n' => {
                                        obuf.push(b'\n');
                                        col = 0;
                                    }
                                    _ => {
                                        obuf.push(b'\x08');
                                        col = col.saturating_sub(1);
                                    }
                                }
                                pos += 1;
                                if obuf.len() >= FLUSH_AT {
                                    if let Err(e) = out_f.write_all(&obuf) {
                                        return finish_w(Err(e), st);
                                    }
                                    obuf.clear();
                                }
                            }
                            None => {
                                obuf.extend_from_slice(&chunk[pos..]);
                                col = col.saturating_add((chunk.len() - pos) as u64);
                                pos = chunk.len();
                            }
                        }
                    }
                }
            } else {
                if wp > 0 {
                    if let Err(e) = out_f.write_all(&wbuf[..wp]) {
                        return finish_w(Err(e), st);
                    }
                    wp = 0;
                }
                let pow2 = uniform_w.is_some_and(u64::is_power_of_two);
                while pos < chunk.len() {
                    if !convert {
                        if let Some(rel) = memchr::memchr(b'\n', &chunk[pos..]) {
                            obuf.extend_from_slice(&chunk[pos..pos + rel + 1]);
                            pos += rel + 1;
                            col = 0;
                            convert = true;
                        } else {
                            obuf.extend_from_slice(&chunk[pos..]);
                            break;
                        }
                        if obuf.len() >= FLUSH_AT {
                            if let Err(e) = out_f.write_all(&obuf) {
                                return finish_w(Err(e), st);
                            }
                            obuf.clear();
                        }
                        continue;
                    }
                    let b = chunk[pos];
                    match b {
                        b'\t' => {
                            let sp = match uniform_w {
                                Some(w) if pow2 => w - (col & (w - 1)),
                                Some(w) => w - (col % w),
                                None => tabs.spaces_at(col),
                            };
                            push_spaces(&mut obuf, sp);
                            col = col.saturating_add(sp);
                            pos += 1;
                        }
                        b'\n' => {
                            obuf.push(b'\n');
                            col = 0;
                            convert = true;
                            pos += 1;
                        }
                        b'\x08' => {
                            obuf.push(b'\x08');
                            col = col.saturating_sub(1);
                            if initial {
                                convert = false;
                            }
                            pos += 1;
                        }
                        b' ' => {
                            let start = pos;
                            while pos < chunk.len() && chunk[pos] == b' ' {
                                pos += 1;
                            }
                            obuf.extend_from_slice(&chunk[start..pos]);
                            col = col.saturating_add((pos - start) as u64);
                        }
                        0..=0x7F => {
                            if initial {
                                convert = false;
                            } else {
                                let start = pos;
                                pos += 1;
                                while pos < chunk.len() {
                                    let c = chunk[pos];
                                    if c >= 0x80 || c == b'\t' || c == b'\n' || c == b'\x08' {
                                        break;
                                    }
                                    pos += 1;
                                }
                                obuf.extend_from_slice(&chunk[start..pos]);
                                col = col.saturating_add((pos - start) as u64);
                            }
                        }
                        _ => {
                            if initial {
                                convert = false;
                            } else if c_locale {
                                obuf.push(b);
                                col = col.saturating_add(1);
                                pos += 1;
                            } else {
                                let need = match b {
                                    0xC2..=0xDF => 2,
                                    0xE0..=0xEF => 3,
                                    0xF0..=0xF4 => 4,
                                    _ => 1,
                                };
                                if need == 1 {
                                    obuf.push(b);
                                    col = col.saturating_add(1);
                                    pos += 1;
                                } else {
                                    let mut end = pos + 1;
                                    while end < chunk.len() && end - pos < need && (chunk[end] & 0xC0) == 0x80 {
                                        end += 1;
                                    }
                                    if end - pos < need && end == chunk.len() {
                                        let plen = end - pos;
                                        pending[..plen].copy_from_slice(&chunk[pos..end]);
                                        pending_len = plen;
                                        break;
                                    }
                                    obuf.extend_from_slice(&chunk[pos..end]);
                                    col = col.saturating_add(expand_width(&chunk[pos..end]));
                                    pos = end;
                                }
                            }
                        }
                    }
                    if obuf.len() >= FLUSH_AT {
                        if let Err(e) = out_f.write_all(&obuf) {
                            return finish_w(Err(e), st);
                        }
                        obuf.clear();
                    }
                }
            }
        }
    }
    if wp > 0 {
        if let Err(e) = out_f.write_all(&wbuf[..wp]) {
            return finish_w(Err(e), st);
        }
    }
    if !obuf.is_empty() {
        if let Err(e) = out_f.write_all(&obuf) {
            return finish_w(Err(e), st);
        }
    }
    st
}
