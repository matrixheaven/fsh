use super::*;

#[inline(always)]
fn find_byte_short(hay: &[u8], needle: u8) -> Option<usize> {
    let lim = hay.len().min(16);
    let mut i = 0usize;
    while i < lim {
        if hay[i] == needle {
            return Some(i);
        }
        i += 1;
    }
    if lim == hay.len() {
        None
    } else {
        memchr::memchr(needle, &hay[16..]).map(|r| 16 + r)
    }
}

#[cold]
#[inline(never)]
fn emit_plain_int_slow(fb: &[u8], is_unsigned: bool, out_buf: &mut Vec<u8>) {
    let v = std::str::from_utf8(fb).map_or(0.0, str_to_num);
    let n = if v.is_finite() { v.trunc() } else { 0.0 };
    if is_unsigned && n < 0.0 {
        let mut nb = [0u8; 24];
        out_buf.extend_from_slice(fmt_u64_stack((n as i64) as u64, b'u', &mut nb).as_bytes());
    } else {
        let neg = !is_unsigned && n < 0.0;
        let a = n.abs();
        if neg {
            out_buf.push(b'-');
        }
        if a < 1e18 {
            let mut nb = [0u8; 24];
            out_buf.extend_from_slice(fmt_u64_stack(a as u64, b'u', &mut nb).as_bytes());
        } else {
            let s = format!("{:.0}", a);
            out_buf.extend_from_slice(s.as_bytes());
        }
    }
}

#[inline(always)]
pub(super) fn emit_fast_plain_int(fb: &[u8], is_unsigned: bool, out_buf: &mut Vec<u8>) {
    if fb.is_empty() {
        out_buf.push(b'0');
        return;
    }
    let b0 = fb[0];
    if (b'1'..=b'9').contains(&b0) {
        let mut i = 1usize;
        while i < fb.len() && fb[i].is_ascii_digit() {
            i += 1;
        }
        if i <= 15 {
            if i == fb.len() {
                out_buf.extend_from_slice(fb);
                return;
            }
            let next = fb[i];
            if !matches!(next, b'.' | b'e' | b'E') {
                out_buf.extend_from_slice(&fb[..i]);
                return;
            }
            if next == b'.' && i <= 11 {
                let mut j = i + 1;
                while j < fb.len() && fb[j].is_ascii_digit() {
                    j += 1;
                }
                if j - (i + 1) <= 3 && (j == fb.len() || !matches!(fb[j], b'e' | b'E')) {
                    out_buf.extend_from_slice(&fb[..i]);
                    return;
                }
            }
        }
    } else if b0 == b'0' {
        if fb.len() == 1 {
            out_buf.push(b'0');
            return;
        }
        let b1 = fb[1];
        if b1 == b'.' {
            let mut j = 2usize;
            while j < fb.len() && fb[j].is_ascii_digit() {
                j += 1;
            }
            if j - 2 <= 3 && (j == fb.len() || !matches!(fb[j], b'e' | b'E')) {
                out_buf.push(b'0');
                return;
            }
        } else if !b1.is_ascii_digit() && !matches!(b1, b'e' | b'E') {
            out_buf.push(b'0');
            return;
        }
    } else if b0 == b'-' && !is_unsigned && fb.len() >= 2 {
        let b1 = fb[1];
        if (b'1'..=b'9').contains(&b1) {
            let mut i = 2usize;
            while i < fb.len() && fb[i].is_ascii_digit() {
                i += 1;
            }
            if i - 1 <= 15 {
                if i == fb.len() {
                    out_buf.extend_from_slice(fb);
                    return;
                }
                let next = fb[i];
                if !matches!(next, b'.' | b'e' | b'E') {
                    out_buf.extend_from_slice(&fb[..i]);
                    return;
                }
                if next == b'.' && i - 1 <= 11 {
                    let mut j = i + 1;
                    while j < fb.len() && fb[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j - (i + 1) <= 3 && (j == fb.len() || !matches!(fb[j], b'e' | b'E')) {
                        out_buf.extend_from_slice(&fb[..i]);
                        return;
                    }
                }
            }
        } else if b1 == b'0' && fb.len() >= 3 && fb[2] == b'.' {
            let mut j = 3usize;
            while j < fb.len() && fb[j].is_ascii_digit() {
                j += 1;
            }
            if j - 3 <= 3 && (j == fb.len() || !matches!(fb[j], b'e' | b'E')) {
                out_buf.push(b'0');
                return;
            }
        }
    } else if !matches!(b0, b' ' | b'\t' | b'\n' | b'\r' | b'+' | b'-' | b'.') {
        out_buf.push(b'0');
        return;
    }
    emit_plain_int_slow(fb, is_unsigned, out_buf);
}

#[inline(always)]
pub(super) fn split_fields_to(
    line: &[u8],
    fs_byte: u8,
    target: usize,
    spans: &mut [(usize, usize); 16],
    count: &mut usize,
    pos: &mut usize,
    eof: &mut bool,
) {
    if *eof || *count >= target {
        return;
    }
    if fs_byte == b' ' {
        while *count < target && *pos < line.len() {
            while *pos < line.len() && matches!(line[*pos], b' ' | b'\t' | b'\n') {
                *pos += 1;
            }
            if *pos >= line.len() {
                *eof = true;
                break;
            }
            let s = *pos;
            match memchr::memchr3(b' ', b'\t', b'\n', &line[s..]) {
                Some(rel) => {
                    spans[*count] = (s, s + rel);
                    *count += 1;
                    *pos = s + rel + 1;
                }
                None => {
                    spans[*count] = (s, line.len());
                    *count += 1;
                    *eof = true;
                    break;
                }
            }
        }
    } else {
        while *count < target {
            match find_byte_short(&line[*pos..], fs_byte) {
                Some(rel) => {
                    spans[*count] = (*pos, *pos + rel);
                    *count += 1;
                    *pos += rel + 1;
                }
                None => {
                    spans[*count] = (*pos, line.len());
                    *count += 1;
                    *eof = true;
                    break;
                }
            }
        }
    }
}

#[inline(always)]
pub(super) fn eval_fast_num_cmp(fb: &[u8], op: &str, y: f64, y_str: &str, swap: bool) -> bool {
    if !fb.is_empty() && fb.len() <= 15 {
        let (neg, digs) = if fb[0] == b'-' { (true, &fb[1..]) } else { (false, fb) };
        if !digs.is_empty() && digs.iter().all(u8::is_ascii_digit) {
            let mut n = 0u64;
            for &b in digs {
                n = n * 10 + (b - b'0') as u64;
            }
            let x = if neg { -(n as f64) } else { n as f64 };
            return if swap { cmp_num(op, y, x) } else { cmp_num(op, x, y) };
        }
    }
    let owned;
    let fs = match std::str::from_utf8(fb) {
        Ok(s) if !crate::shell::has_raw_tunnel(s) => s,
        _ => {
            owned = bytes_to_awk_str(fb);
            owned.as_str()
        }
    };
    if let Some(x) = looks_numeric(fs) {
        if swap { cmp_num(op, y, x) } else { cmp_num(op, x, y) }
    } else {
        let ord = if swap { y_str.cmp(fs) } else { fs.cmp(y_str) };
        match op {
            "<" => ord == std::cmp::Ordering::Less,
            "<=" => ord != std::cmp::Ordering::Greater,
            ">" => ord == std::cmp::Ordering::Greater,
            ">=" => ord != std::cmp::Ordering::Less,
            "==" => ord == std::cmp::Ordering::Equal,
            _ => ord != std::cmp::Ordering::Equal,
        }
    }
}

pub(super) fn field_slice_fast(rec: &str, idx: usize, fs: u8) -> &str {
    let b = rec.as_bytes();
    let target = idx - 1;
    if fs == b' ' {
        let mut i = 0usize;
        let mut cur = 0usize;
        while i < b.len() {
            while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n') {
                i += 1;
            }
            if i >= b.len() {
                return "";
            }
            let s = i;
            while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'\n') {
                i += 1;
            }
            if cur == target {
                return &rec[s..i];
            }
            cur += 1;
        }
        return "";
    }
    if b.is_empty() {
        return "";
    }
    let mut pos = 0usize;
    let mut cur = 0usize;
    while cur < target {
        match memchr::memchr(fs, &b[pos..]) {
            Some(rel) => {
                pos += rel + 1;
                cur += 1;
            }
            None => return "",
        }
    }
    let end = memchr::memchr(fs, &b[pos..]).map_or(b.len(), |r| pos + r);
    &rec[pos..end]
}

pub(super) fn is_assign_operand(f: &str) -> bool {
    match f.split_once('=') {
        Some((k, _)) => !k.is_empty() && k.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_') && k.chars().all(|c| c.is_alphanumeric() || c == '_'),
        None => false,
    }
}

pub(super) fn awk_dev_fd(path: &str) -> Option<usize> {
    match path {
        "/dev/stdin" => Some(0),
        "/dev/stdout" => Some(1),
        "/dev/stderr" => Some(2),
        _ => path.strip_prefix("/dev/fd/")?.parse::<usize>().ok(),
    }
}

/// Losslessly encode arbitrary bytes into an awk String using the shell's reversible
/// raw-byte tunnel codec (escaping literal `U+10FF7F..=U+10FFFF` so they never collide
/// with `0x80..=0xFF` raw-byte sentinels).
#[inline]
pub(super) fn bytes_to_awk_str(bytes: &[u8]) -> String {
    crate::shell::encode_raw_bytes(bytes)
}

/// Write an awk String back to raw bytes, restoring any tunneled invalid UTF-8 bytes verbatim
/// and unescaping literal `U+10FF7F..=U+10FFFF` scalars.
#[inline]
pub(super) fn write_awk_str<W: Write + ?Sized>(w: &mut W, s: &str) -> std::io::Result<()> {
    w.write_all(&crate::shell::decode_raw_bytes(s))
}

/// Valid UTF-8 without raw-tunnel code points becomes the String without a second copy;
/// invalid UTF-8 bytes and literal `U+10FF7F..=U+10FFFF` are encoded reversibly.
#[inline]
pub(super) fn bytes_to_string(buf: Vec<u8>) -> String {
    crate::shell::encode_raw_vec(buf)
}

pub(super) fn read_record_stream(inp: &mut AwkInput, rs: &str, rs_re: Option<&Regex>) -> Option<(String, String)> {
    // Drain any buffered remainder from an earlier regex-RS read first if RS changed mid-stream.
    if inp.pos < inp.pending.len() && rs.len() <= 1 {
        let slice = &inp.pending[inp.pos..];
        if rs.is_empty() {
            let trimmed_off = slice.bytes().take_while(|&b| b == b'\n').count();
            inp.pos += trimmed_off;
            if inp.pos >= inp.pending.len() {
                inp.pending.clear();
                inp.pos = 0;
            } else {
                let s = &inp.pending[inp.pos..];
                if let Some(rel) = memchr::memmem::find(s.as_bytes(), b"\n\n") {
                    let rec = s[..rel].to_string();
                    let mut end = rel + 2;
                    while end < s.len() && s.as_bytes()[end] == b'\n' {
                        end += 1;
                    }
                    let rt = s[rel..end].to_string();
                    inp.pos += end;
                    return Some((rec, rt));
                } else if inp.eof {
                    let mut rec = s.to_string();
                    let mut rt = String::new();
                    while rec.ends_with('\n') {
                        rec.pop();
                        rt.push('\n');
                    }
                    inp.pending.clear();
                    inp.pos = 0;
                    return if rec.is_empty() { None } else { Some((rec, rt)) };
                }
            }
        } else {
            let d = rs.as_bytes()[0];
            if let Some(rel) = memchr::memchr(d, slice.as_bytes()) {
                let rec = slice[..rel].to_string();
                let rt = rs.to_string();
                inp.pos += rel + 1;
                return Some((rec, rt));
            } else if inp.eof {
                let rec = slice.to_string();
                inp.pending.clear();
                inp.pos = 0;
                return Some((rec, String::new()));
            }
        }
    }
    let rd = &mut inp.rd;
    let mut buf = Vec::new();
    if rs == "\n" {
        match rd.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        let rt = if buf.last() == Some(&b'\n') {
            buf.pop();
            "\n".to_string()
        } else {
            String::new()
        };
        return Some((bytes_to_string(buf), rt));
    }
    if rs.is_empty() {
        let mut buf = Vec::new();
        let nls = read_para_into_buf(rd, &mut buf)?;
        return Some((bytes_to_string(buf), "\n".repeat(nls)));
    }
    if rs.len() == 1 {
        let d = rs.as_bytes()[0];
        match rd.read_until(d, &mut buf) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        let rt = if buf.last() == Some(&d) {
            buf.pop();
            rs.to_string()
        } else {
            String::new()
        };
        return Some((bytes_to_string(buf), rt));
    }
    // regex RS (gawk): read remaining stream once into per-stream buffer and advance `pos` cursor in O(1)
    let re = rs_re?;
    if !inp.eof {
        let mut all = Vec::new();
        let _ = std::io::Read::read_to_end(&mut inp.rd, &mut all);
        inp.eof = true;
        if !all.is_empty() {
            if inp.pending.is_empty() {
                inp.pending = bytes_to_string(all);
                inp.pos = 0;
            } else {
                inp.pending.push_str(&bytes_to_string(all));
            }
        }
    }
    if inp.pos >= inp.pending.len() {
        return None;
    }
    let slice = &inp.pending[inp.pos..];
    let mut search_pos = 0usize;
    let mut found = None;
    while search_pos < slice.len() {
        let Some(m) = re.find_at(slice, search_pos) else {
            break;
        };
        if m.end() > m.start() {
            found = Some((m.start(), m.end()));
            break;
        }
        search_pos = next_char_boundary(slice, m.end());
    }
    match found {
        Some((ms, me)) => {
            let first = slice[..ms].to_string();
            let rt = slice[ms..me].to_string();
            inp.pos += me;
            Some((first, rt))
        }
        None => {
            let first = slice.to_string();
            inp.pos = inp.pending.len();
            Some((first, String::new()))
        }
    }
}

#[inline(never)]
pub(super) fn read_para_into_buf(rd: &mut AwkRd, rec_buf: &mut Vec<u8>) -> Option<usize> {
    loop {
        let avail = rd.fill_buf().ok()?;
        if avail.is_empty() {
            return None;
        }
        if avail[0] == b'\n' {
            let skip = avail.iter().position(|&b| b != b'\n').unwrap_or(avail.len());
            rd.consume(skip);
        } else {
            break;
        }
    }
    rec_buf.clear();
    loop {
        let avail = match rd.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(b) => b,
        };
        if rec_buf.last() == Some(&b'\n') && avail[0] == b'\n' {
            rec_buf.pop();
            let mut rt_nls = 1usize;
            let skip = avail.iter().position(|&b| b != b'\n').unwrap_or(avail.len());
            rd.consume(skip);
            rt_nls += skip;
            while let Ok(more) = rd.fill_buf() {
                if more.is_empty() || more[0] != b'\n' {
                    break;
                }
                let s = more.iter().position(|&b| b != b'\n').unwrap_or(more.len());
                rd.consume(s);
                rt_nls += s;
            }
            return Some(rt_nls);
        }
        if let Some(rel) = memchr::memmem::find(avail, b"\n\n") {
            rec_buf.extend_from_slice(&avail[..rel]);
            let mut end = rel + 2;
            while end < avail.len() && avail[end] == b'\n' {
                end += 1;
            }
            let mut rt_nls = end - rel;
            let at_chunk_end = end == avail.len();
            rd.consume(end);
            if at_chunk_end {
                while let Ok(more) = rd.fill_buf() {
                    if more.is_empty() || more[0] != b'\n' {
                        break;
                    }
                    let s = more.iter().position(|&b| b != b'\n').unwrap_or(more.len());
                    rd.consume(s);
                    rt_nls += s;
                }
            }
            return Some(rt_nls);
        }
        rec_buf.extend_from_slice(avail);
        let n = avail.len();
        rd.consume(n);
    }
    if rec_buf.is_empty() {
        return None;
    }
    let mut rt_nls = 0usize;
    while rec_buf.last() == Some(&b'\n') {
        rec_buf.pop();
        rt_nls += 1;
    }
    Some(rt_nls)
}

// Only a quote at the start of a field opens a quoted region.
pub(super) fn csv_record(inp: &mut AwkInput) -> EResult<Option<(String, String)>> {
    let mut data = Vec::new();
    let mut quoted = false;
    loop {
        let start = data.len();
        if inp.rd.read_until(b'\n', &mut data).map_err(|e| Ctl::Err(e.to_string()))? == 0 {
            return Ok((!data.is_empty()).then(|| (bytes_to_string(data), String::new())));
        }
        let newline = data.last() == Some(&b'\n');
        if newline {
            data.pop();
            if data.last() == Some(&b'\r') { data.pop(); }
        }
        let mut field_start = !quoted;
        let mut chars = data[start..].iter().copied().peekable();
        while let Some(c) = chars.next() {
            if quoted && c == b'"' {
                if chars.peek() == Some(&b'"') { chars.next(); } else { quoted = false; }
            } else if field_start && c == b'"' { quoted = true; }
            field_start = !quoted && c == b',';
        }
        if !quoted || !newline {
            return Ok(Some((bytes_to_string(data), if newline { "\n".into() } else { String::new() })));
        }
        data.push(b'\n');
    }
}

pub(super) fn csv_fields(rec: &str) -> Vec<String> {
    let mut parts = Vec::new();
    if rec.is_empty() { return parts; }
    let mut chars = rec.chars().peekable();
    loop {
        let mut field = String::new();
        let mut quoted = chars.next_if_eq(&'"').is_some();
        loop {
            match chars.next() {
                None => { parts.push(field); return parts; }
                Some(',') if !quoted => break,
                Some('"') if quoted => {
                    if chars.next_if_eq(&'"').is_some() { field.push('"'); } else { quoted = false; }
                }
                Some(c) => field.push(c),
            }
        }
        parts.push(field);
    }
}
