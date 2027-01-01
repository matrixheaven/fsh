use super::*;

// ========================================================================= wc

pub(crate) use fsh_runtime::locale::is_c_locale_val;

pub fn is_c_locale_env() -> bool {
    for k in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Ok(v) = std::env::var(k) {
            if !v.is_empty() {
                return is_c_locale_val(Some(v.as_str()));
            }
        }
    }
    false
}

pub fn uniq_locale_ctx(loc: Option<&str>) -> Option<String> {
    let s = loc?;
    if matches!(s, "C" | "POSIX") {
        return Some("C".to_string());
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("tr_") || low.starts_with("az_") {
        if low.contains("utf") {
            return Some("TR_UTF8".to_string());
        }
        return Some("TR_SB".to_string());
    }
    None
}

pub(crate) use fsh_runtime::locale::is_comma_decimal_locale;

pub fn sort_numeric_ctx(loc: Option<&str>) -> Option<String> {
    let s = loc?;
    if matches!(s, "" | "C" | "POSIX" | "C.UTF-8" | "C.utf8") {
        return None;
    }
    let low = s.to_ascii_lowercase();
    let lang = low.split(['_', '.', '@']).next().unwrap_or("");
    if is_comma_decimal_locale(Some(s)) {
        if matches!(lang, "de" | "nl" | "es" | "it" | "pt" | "da" | "el" | "tr" | "id" | "vi" | "ro" | "hr" | "sl" | "sr" | "ca" | "is") {
            Some(",.".to_string())
        } else {
            Some(",".to_string())
        }
    } else {
        Some(".,".to_string())
    }
}

pub(super) fn parse_sort_num_loc(ctx: Option<&str>) -> (u8, u8) {
    match ctx.map(str::as_bytes) {
        Some([d, t]) => (*d, *t),
        Some([d]) => (*d, 0),
        _ => (b'.', 0),
    }
}

/// Match exact GNU long option `--foo` or unambiguous prefix (returning canonical name & optional `=val`).
pub(super) fn match_long_opt<'a>(arg: &'a str, opts: &[&'static str]) -> Option<(&'static str, Option<&'a str>)> {
    let (name, inline) = match arg.split_once('=') {
        Some((n, v)) => (n, Some(v)),
        None => (arg, None),
    };
    if name.len() <= 2 || !name.starts_with("--") {
        return None;
    }
    if let Some(&exact) = opts.iter().find(|&&o| o == name) {
        return Some((exact, inline));
    }
    let mut hit: Option<&'static str> = None;
    for &o in opts {
        if o.starts_with(name) {
            if hit.is_some() {
                return None;
            }
            hit = Some(o);
        }
    }
    hit.map(|h| (h, inline))
}

/// Display column width for `wc -L` (0 for control/combining, 2 for East Asian Wide/Fullwidth/Emoji, 1 otherwise).
pub(super) fn char_display_width(ch: char) -> u64 {
    let u = ch as u32;
    if u < 0x20 || (0x7f..=0x9f).contains(&u) {
        return 0;
    }
    if matches!(u,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200F
        | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
    ) {
        return 0;
    }
    if matches!(u,
        0x1100..=0x115F | 0x2329..=0x232A | 0x2E80..=0x303E | 0x3040..=0xA4CF
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD
    ) {
        return 2;
    }
    1
}

fn is_wc_utf8_ws(c: char, posix: bool) -> bool {
    if !posix && matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{2060}') {
        return true;
    }
    matches!(
        c,
        ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// Fast SWAR UTF-8 codepoint counter for already-validated UTF-8 slices:
/// counts bytes that are NOT UTF-8 continuation bytes (`(b & 0xC0) != 0x80`).
#[inline]
fn count_utf8_chars_swar(bytes: &[u8]) -> u64 {
    let mut cont = 0u64;
    let mut i = 0usize;
    let len = bytes.len();
    while i + 8 <= len {
        let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
        let m = (w & ((!w) << 1)) & 0x8080_8080_8080_8080;
        cont += m.count_ones() as u64;
        i += 8;
    }
    while i < len {
        cont += ((bytes[i] & 0xC0) == 0x80) as u64;
        i += 1;
    }
    len as u64 - cont
}

/// Single-pass, zero-allocation RFC 3629 UTF-8 codepoint counter for `wc -m` (when `-w` and `-L`
/// are not active). Matches `std::str::from_utf8` validity and error-recovery semantics identically
/// (invalid sequences are skipped without incrementing `m`, incomplete trailing sequences up to
/// 3 bytes are carried across chunk boundaries).
#[inline(never)]
pub(super) fn wc_utf8_chars_only(
    chunk: &[u8],
    carry: &mut [u8; 4],
    carry_len: &mut usize,
    m: &mut u64,
    eof: bool,
) {
    #[inline(always)]
    fn scan_utf8_chars(bytes: &[u8], eof: bool) -> (u64, usize) {
        let mut cnt = 0u64;
        let mut i = 0usize;
        let len = bytes.len();
        while i < len {
            while i + 8 <= len {
                let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
                if (w & 0x8080_8080_8080_8080) != 0 {
                    break;
                }
                cnt += 8;
                i += 8;
            }
            if i >= len {
                break;
            }
            let b0 = bytes[i];
            if b0 < 0x80 {
                cnt += 1;
                i += 1;
            } else if b0 < 0xC2 {
                // Continuation byte or overlong 2-byte lead: invalid 1-byte sequence.
                i += 1;
            } else if b0 < 0xE0 {
                // 2-byte sequence: C2..DF 80..BF
                if i + 2 > len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                if (bytes[i + 1] & 0xC0) == 0x80 {
                    cnt += 1;
                    i += 2;
                } else {
                    i += 1;
                }
            } else if b0 < 0xF0 {
                // 3-byte sequence: E0 A0..BF 80..BF | E1..EC/EE..EF 80..BF 80..BF | ED 80..9F 80..BF
                if i + 1 >= len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                let b1 = bytes[i + 1];
                let b1_ok = match b0 {
                    0xE0 => (0xA0..=0xBF).contains(&b1),
                    0xED => (0x80..=0x9F).contains(&b1),
                    _ => (b1 & 0xC0) == 0x80,
                };
                if !b1_ok {
                    i += 1;
                    continue;
                }
                if i + 2 >= len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                if (bytes[i + 2] & 0xC0) == 0x80 {
                    cnt += 1;
                    i += 3;
                } else {
                    i += 2;
                }
            } else if b0 <= 0xF4 {
                // 4-byte sequence: F0 90..BF | F1..F3 80..BF | F4 80..8F
                if i + 1 >= len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                let b1 = bytes[i + 1];
                let b1_ok = match b0 {
                    0xF0 => (0x90..=0xBF).contains(&b1),
                    0xF4 => (0x80..=0x8F).contains(&b1),
                    _ => (b1 & 0xC0) == 0x80,
                };
                if !b1_ok {
                    i += 1;
                    continue;
                }
                if i + 2 >= len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                if (bytes[i + 2] & 0xC0) != 0x80 {
                    i += 2;
                    continue;
                }
                if i + 3 >= len {
                    if eof {
                        i = len;
                    }
                    break;
                }
                if (bytes[i + 3] & 0xC0) == 0x80 {
                    cnt += 1;
                    i += 4;
                } else {
                    i += 3;
                }
            } else {
                // F5..FF: always invalid.
                i += 1;
            }
        }
        (cnt, i)
    }

    let mut off = 0usize;
    if *carry_len > 0 {
        let mut mini = [0u8; 8];
        let cl = *carry_len;
        mini[..cl].copy_from_slice(&carry[..cl]);
        let take = (4 - cl).min(chunk.len());
        mini[cl..cl + take].copy_from_slice(&chunk[..take]);
        let mlen = cl + take;
        let (cnt, consumed) = scan_utf8_chars(&mini[..mlen], eof && take == chunk.len());
        *m += cnt;
        if consumed < cl {
            // Still incomplete inside carry+mini (e.g. tiny chunk < 3 bytes).
            let rem = mlen - consumed;
            carry[..rem].copy_from_slice(&mini[consumed..mlen]);
            *carry_len = rem;
            return;
        }
        *carry_len = 0;
        off = consumed - cl;
    }
    let rem = &chunk[off..];
    let (cnt, consumed) = scan_utf8_chars(rem, eof);
    *m += cnt;
    if consumed < rem.len() {
        let tail = rem.len() - consumed;
        carry[..tail].copy_from_slice(&rem[consumed..]);
        *carry_len = tail;
    }
}

/// Process a byte slice for `wc -m` (valid UTF-8 chars), `wc -L` (display width), and/or UTF-8 `wc -w`.
/// Maintains up to 3 trailing incomplete UTF-8 bytes in `carry` across chunks.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn wc_utf8_chunk(
    chunk: &[u8],
    carry: &mut [u8; 4],
    carry_len: &mut usize,
    c_locale: bool,
    posix: bool,
    fw: bool,
    fm: bool,
    f_l: bool,
    w: &mut u64,
    in_word: &mut bool,
    m: &mut u64,
    cur_l: &mut u64,
    max_l: &mut u64,
    eof: bool,
) {
    let step_ascii = |b: u8, cur_l: &mut u64, max_l: &mut u64| {
        if matches!(b, b'\n' | b'\r' | 0x0c) {
            if *cur_l > *max_l { *max_l = *cur_l; }
            *cur_l = 0;
        } else if b == b'\t' {
            *cur_l = (*cur_l / 8 + 1) * 8;
        } else if (0x20..0x7f).contains(&b) {
            *cur_l += 1;
        }
    };
    if c_locale {
        if fm { *m += chunk.len() as u64; }
        if f_l {
            for &b in chunk {
                step_ascii(b, cur_l, max_l);
            }
        }
        return;
    }
    let feed_valid = |valid: &str, w: &mut u64, in_word: &mut bool, m: &mut u64, cur_l: &mut u64, max_l: &mut u64| {
        if fm {
            *m += count_utf8_chars_swar(valid.as_bytes());
        }
        if fw || f_l {
            for ch in valid.chars() {
                if fw {
                    if is_wc_utf8_ws(ch, posix) {
                        *in_word = false;
                    } else if !*in_word {
                        *in_word = true;
                        *w += 1;
                    }
                }
                if f_l {
                    if ch.is_ascii() {
                        step_ascii(ch as u8, cur_l, max_l);
                    } else {
                        *cur_l += char_display_width(ch);
                    }
                }
            }
        }
    };
    let mut combined: Vec<u8> = Vec::new();
    let data: &[u8] = if *carry_len > 0 {
        combined.reserve(*carry_len + chunk.len());
        combined.extend_from_slice(&carry[..*carry_len]);
        combined.extend_from_slice(chunk);
        *carry_len = 0;
        &combined
    } else {
        chunk
    };
    let mut pos = 0;
    while pos < data.len() {
        match std::str::from_utf8(&data[pos..]) {
            Ok(valid) => {
                feed_valid(valid, w, in_word, m, cur_l, max_l);
                break;
            }
            Err(e) => {
                let good = e.valid_up_to();
                if good > 0 {
                    let valid = unsafe { std::str::from_utf8_unchecked(&data[pos..pos + good]) };
                    feed_valid(valid, w, in_word, m, cur_l, max_l);
                    pos += good;
                }
                match e.error_len() {
                    Some(bad_len) => {
                        // Invalid UTF-8 sequence: ignored by GNU `wc -m` and `wc -L`,
                        // treated as non-whitespace word bytes by `wc -w`.
                        if fw && !*in_word {
                            *in_word = true;
                            *w += 1;
                        }
                        pos += bad_len;
                    }
                    None => {
                        if eof {
                            if fw && pos < data.len() && !*in_word {
                                *in_word = true;
                                *w += 1;
                            }
                            break;
                        }
                        let rem = data.len() - pos;
                        carry[..rem].copy_from_slice(&data[pos..]);
                        *carry_len = rem;
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WcTotal {
    Auto,
    Always,
    Only,
    Never,
}

const WC_WS_ASCII: [u8; 256] = {
    let mut t = [0u8; 256];
    t[b' ' as usize] = 1;
    t[b'\t' as usize] = 1;
    t[b'\n' as usize] = 1;
    t[b'\r' as usize] = 1;
    t[0x0b] = 1;
    t[0x0c] = 1;
    t
};

const WC_WS_C_NONPOSIX: [u8; 256] = {
    let mut t = WC_WS_ASCII;
    t[0xa0] = 1;
    t
};

#[inline]
fn wc_count_words_lut(chunk: &[u8], lut: &[u8; 256], in_word: &mut bool) -> u64 {
    let mut prev_ws = (!*in_word) as u8;
    let mut w_add = 0usize;
    for &b in chunk {
        let cur_ws = lut[b as usize];
        w_add += (prev_ws & (cur_ws ^ 1)) as usize;
        prev_ws = cur_ws;
    }
    *in_word = prev_ws == 0;
    w_add as u64
}

/// SWAR check: returns `true` iff every byte in `s` is printable ASCII (`0x20..=0x7E`).
#[inline]
fn is_printable_ascii_swar(s: &[u8]) -> bool {
    let mut i = 0usize;
    let len = s.len();
    while i + 8 <= len {
        let w = u64::from_ne_bytes(s[i..i + 8].try_into().unwrap());
        // Catch any byte >= 0x7F: either high bit set in w or in w + 0x0101...
        if ((w.wrapping_add(0x0101_0101_0101_0101) | w) & 0x8080_8080_8080_8080) != 0 {
            return false;
        }
        // Given all bytes <= 0x7E, catch any byte < 0x20: subtraction borrows into high bit.
        if (w.wrapping_sub(0x2020_2020_2020_2020) & 0x8080_8080_8080_8080) != 0 {
            return false;
        }
        i += 8;
    }
    while i < len {
        let b = s[i];
        if b < 0x20 || b >= 0x7F {
            return false;
        }
        i += 1;
    }
    true
}

/// Fast `wc -L` scanner for chunks of printable ASCII lines delimited by `\n`.
/// Advances `cur_l` and `max_l` across every leading printable-ASCII line in `chunk`
/// and returns the byte offset where a non-printable or non-ASCII byte was first encountered
/// (or `chunk.len()` if the whole chunk was handled).
#[inline]
fn wc_max_line_ascii_prefix(chunk: &[u8], cur_l: &mut u64, max_l: &mut u64) -> usize {
    let mut start = 0usize;
    for nl in memchr::memchr_iter(b'\n', chunk) {
        let line = &chunk[start..nl];
        if !is_printable_ascii_swar(line) {
            return start;
        }
        let w = *cur_l + line.len() as u64;
        if w > *max_l {
            *max_l = w;
        }
        *cur_l = 0;
        start = nl + 1;
    }
    let tail = &chunk[start..];
    if is_printable_ascii_swar(tail) {
        *cur_l += tail.len() as u64;
        chunk.len()
    } else {
        start
    }
}

fn wc_count_reader<R: std::io::Read>(
    mut rd: R,
    fl: bool,
    fw: bool,
    fm: bool,
    f_l: bool,
    c_locale: bool,
    posix: bool,
    stack_buf: &mut [u8; 4096],
    heap_buf: &mut Vec<u8>,
) -> Result<(u64, u64, u64, u64, u64), std::io::Error> {
    let (mut l, mut w, mut c, mut m, mut max_l, mut cur_l) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut in_word = false;
    let mut utf8_carry = [0u8; 4];
    let mut utf8_carry_len = 0usize;
    let c_lut = if posix { &WC_WS_ASCII } else { &WC_WS_C_NONPOSIX };
    loop {
        let slice: &mut [u8] = if heap_buf.is_empty() { stack_buf.as_mut_slice() } else { heap_buf.as_mut_slice() };
        let n = match rd.read(slice) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let chunk = &slice[..n];
        c += n as u64;
        if fl {
            l += memchr::memchr_iter(b'\n', chunk).count() as u64;
        }
        if c_locale {
            if fm {
                m += n as u64;
            }
            if f_l {
                let done = if utf8_carry_len == 0 {
                    wc_max_line_ascii_prefix(chunk, &mut cur_l, &mut max_l)
                } else {
                    0
                };
                if done < chunk.len() {
                    wc_utf8_chunk(
                        &chunk[done..],
                        &mut utf8_carry,
                        &mut utf8_carry_len,
                        true,
                        posix,
                        false,
                        false,
                        true,
                        &mut w,
                        &mut in_word,
                        &mut m,
                        &mut cur_l,
                        &mut max_l,
                        false,
                    );
                }
            }
            if fw {
                w += wc_count_words_lut(chunk, c_lut, &mut in_word);
            }
        } else {
            let done_l = if f_l && utf8_carry_len == 0 {
                wc_max_line_ascii_prefix(chunk, &mut cur_l, &mut max_l)
            } else {
                0
            };
            if f_l && done_l == chunk.len() {
                // Entire chunk was printable ASCII + `\n`: 1 byte = 1 char and pure ASCII words.
                if fm {
                    m += n as u64;
                }
                if fw {
                    w += wc_count_words_lut(chunk, &WC_WS_ASCII, &mut in_word);
                }
            } else if f_l {
                if done_l > 0 {
                    if fm {
                        m += done_l as u64;
                    }
                    if fw {
                        w += wc_count_words_lut(&chunk[..done_l], &WC_WS_ASCII, &mut in_word);
                    }
                }
                wc_utf8_chunk(
                    &chunk[done_l..],
                    &mut utf8_carry,
                    &mut utf8_carry_len,
                    false,
                    posix,
                    fw,
                    fm,
                    true,
                    &mut w,
                    &mut in_word,
                    &mut m,
                    &mut cur_l,
                    &mut max_l,
                    false,
                );
            } else {
                let use_utf8 = (fm || fw) && (utf8_carry_len > 0 || !chunk.is_ascii());
                if use_utf8 {
                    if fm && !fw {
                        wc_utf8_chars_only(chunk, &mut utf8_carry, &mut utf8_carry_len, &mut m, false);
                    } else {
                        wc_utf8_chunk(
                            chunk,
                            &mut utf8_carry,
                            &mut utf8_carry_len,
                            false,
                            posix,
                            fw,
                            fm,
                            false,
                            &mut w,
                            &mut in_word,
                            &mut m,
                            &mut cur_l,
                            &mut max_l,
                            false,
                        );
                    }
                } else {
                    if fm {
                        m += n as u64;
                    }
                    if fw {
                        w += wc_count_words_lut(chunk, &WC_WS_ASCII, &mut in_word);
                    }
                }
            }
        }
        if heap_buf.is_empty() && n == stack_buf.len() {
            heap_buf.resize(256 * 1024, 0);
        }
    }
    if utf8_carry_len > 0 {
        wc_utf8_chunk(
            &[],
            &mut utf8_carry,
            &mut utf8_carry_len,
            c_locale,
            posix,
            fw && !c_locale,
            fm,
            f_l,
            &mut w,
            &mut in_word,
            &mut m,
            &mut cur_l,
            &mut max_l,
            true,
        );
    }
    if cur_l > max_l {
        max_l = cur_l;
    }
    Ok((l, w, c, m, max_l))
}

#[inline(never)]
pub fn wc_with_ctx(args: &[String], io: &Io, cwd: &Path, ctx: Option<&str>) -> i32 {
    let c_locale = ctx.is_some_and(|s| s.contains('C'));
    let posix = ctx.is_some_and(|s| s.contains('P'));
    let (mut fl, mut fw, mut fc, mut fm, mut f_l) = (false, false, false, false, false);
    let mut total_mode = WcTotal::Auto;
    let mut files0_from: Option<String> = None;
    let mut pos_files: Vec<String> = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--lines" { fl = true; }
            else if a == "--words" { fw = true; }
            else if a == "--bytes" { fc = true; }
            else if a == "--chars" { fm = true; }
            else if a == "--max-line-length" { f_l = true; }
            else if a == "--total" || a.starts_with("--total=") {
                let v = if let Some(v) = a.strip_prefix("--total=") {
                    v
                } else {
                    i += 1;
                    match args.get(i) {
                        Some(v) => v.as_str(),
                        None => { io.err("wc: option '--total' requires an argument\n"); return 1; }
                    }
                };
                total_mode = match v {
                    "auto" => WcTotal::Auto,
                    "always" => WcTotal::Always,
                    "only" => WcTotal::Only,
                    "never" => WcTotal::Never,
                    _ => { crate::applets::err_arg_for(io, "wc", &(v), "--total"); return 1; }
                };
            } else if a == "--files0-from" || a.starts_with("--files0-from=") {
                let v = if let Some(v) = a.strip_prefix("--files0-from=") {
                    v.to_string()
                } else {
                    i += 1;
                    match args.get(i) {
                        Some(v) => v.clone(),
                        None => { io.err("wc: option '--files0-from' requires an argument\n"); return 1; }
                    }
                };
                files0_from = Some(v);
            } else if !a.starts_with("--") {
                for c in a[1..].chars() {
                    match c {
                        'l' => fl = true,
                        'w' => fw = true,
                        'c' => fc = true,
                        'm' => fm = true,
                        'L' => f_l = true,
                        _ => { crate::applets::err_invalid_opt(io, "wc", c); return 1; }
                    }
                }
            } else {
                crate::applets::err_unrec_opt(io, "wc", a);
                return 1;
            }
        } else {
            pos_files.push(a.to_string());
        }
        i += 1;
    }
    if !(fl || fw || fc || fm || f_l) {
        fl = true; fw = true; fc = true;
    }

    let mut st = 0;
    let mut from_files0 = false;
    let mut files0_entries = 0usize;
    let files: Vec<String> = if let Some(ref src) = files0_from {
        if !pos_files.is_empty() {
            io.errf(format_args!(
                "wc: extra operand '{}'\nfile operands cannot be combined with --files0-from\n",
                pos_files[0]
            ));
            return 1;
        }
        from_files0 = true;
        let mut rd = match open_reader(src, io, cwd, "wc") {
            Ok(r) => r,
            Err(_) => return 1,
        };
        let mut raw = Vec::new();
        if let Err(e) = rd.read_to_end(&mut raw) {
            crate::applets::err_io(io, "wc", src, &e);
            return 1;
        }
        let mut list = Vec::new();
        let trimmed = raw.strip_suffix(&[0]).unwrap_or(&raw);
        if !raw.is_empty() {
            for (idx, part) in trimmed.split(|&b| b == 0).enumerate() {
                files0_entries += 1;
                if part.is_empty() {
                    io.errf(format_args!("wc: {}:{}: invalid zero-length file name\n", src, idx + 1));
                    st = 1;
                } else if is_dev_stdin(src) && part == b"-" {
                    io.err("wc: when reading file names from stdin, no file name of '-' allowed\n");
                    st = 1;
                } else {
                    list.push(crate::shell::encode_raw_bytes(part));
                }
            }
        }
        list
    } else {
        pos_files
    };

    let no_args = !from_files0 && files.is_empty();
    let files_to_read: Vec<&str> = if no_args {
        vec!["-"]
    } else {
        files.iter().map(|s| s.as_str()).collect()
    };
    let total_input_count = if from_files0 { files0_entries } else { files_to_read.len() };
    let num_cols = fl as usize + fw as usize + fc as usize + fm as usize + f_l as usize;

    #[derive(Default)]
    struct Counts<'a> { l: u64, w: u64, c: u64, m: u64, max_l: u64, name: Option<&'a str> }
    let mut rows: Vec<Counts> = Vec::new();
    let mut tot = Counts { name: Some("total"), ..Counts::default() };
    let single = num_cols == 1 && total_input_count == 1 && total_mode == WcTotal::Auto;
    let mut nonregular = false;

    let bytes_only = fc && !(fl || fw || fm || f_l);
    let can_parallel = files_to_read.len() >= 32 && !files_to_read.iter().any(|f| is_dev_stdin(f));
    let par_threads = if can_parallel {
        std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(8)
            .min(files_to_read.len() / 8)
    } else {
        1
    };
    if par_threads >= 2 {
        enum ParWc {
            Ok { l: u64, w: u64, c: u64, m: u64, max_l: u64, seekable: bool },
            OpenErr { kind: ErrorKind, why: String },
            ReadErr { why: String, seekable: bool },
        }
        let n_files = files_to_read.len();
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<std::sync::Mutex<Option<ParWc>>> = (0..n_files).map(|_| std::sync::Mutex::new(None)).collect();
        std::thread::scope(|sc| {
            for _ in 0..par_threads {
                sc.spawn(|| {
                    let mut sbuf = [0u8; 4096];
                    let mut hbuf: Vec<u8> = Vec::new();
                    loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if idx >= n_files {
                            break;
                        }
                        let f = files_to_read[idx];
                        let item = match input_file(f, io, cwd) {
                            Err(e) => ParWc::OpenErr {
                                kind: e.kind(),
                                why: io_err(&e),
                            },
                            Ok(file) => {
                                let seekable = crate::builtins::is_seekable_file(&file);
                                if bytes_only && seekable {
                                    if let Ok(meta) = file.metadata() {
                                        if meta.is_file() {
                                            *results[idx].lock().unwrap() = Some(ParWc::Ok {
                                                l: 0, w: 0, c: meta.len(), m: 0, max_l: 0, seekable,
                                            });
                                            continue;
                                        }
                                    }
                                }
                                match wc_count_reader(&file, fl, fw, fm, f_l, c_locale, posix, &mut sbuf, &mut hbuf) {
                                    Ok((l, w, c, m, max_l)) => ParWc::Ok { l, w, c, m, max_l, seekable },
                                    Err(e) => ParWc::ReadErr {
                                        why: io_err(&e),
                                        seekable,
                                    },
                                }
                            }
                        };
                        *results[idx].lock().unwrap() = Some(item);
                    }
                });
            }
        });
        for (idx, cell) in results.into_iter().enumerate() {
            let f = files_to_read[idx];
            match cell.into_inner().unwrap().unwrap() {
                ParWc::OpenErr { kind, why } => {
                    crate::applets::err_path_msg(io, "wc", f, &why);
                    st = 1;
                    if kind == ErrorKind::IsADirectory {
                        nonregular = true;
                        rows.push(Counts { name: Some(f), ..Counts::default() });
                    }
                }
                ParWc::ReadErr { why, seekable } => {
                    crate::applets::err_path_msg(io, "wc", f, &why);
                    st = 1;
                    if !single && !nonregular { nonregular = !seekable; }
                    rows.push(Counts { name: (!no_args).then_some(f), ..Counts::default() });
                }
                ParWc::Ok { l, w, c, m, max_l, seekable } => {
                    if !single && !nonregular { nonregular = !seekable; }
                    tot.l += l; tot.w += w; tot.c += c; tot.m += m; tot.max_l = tot.max_l.max(max_l);
                    rows.push(Counts { l, w, c, m, max_l, name: (!no_args).then_some(f) });
                }
            }
        }
    } else {
        let mut stack_buf = [0u8; 4096];
        let mut heap_buf: Vec<u8> = Vec::new();
        for &f in &files_to_read {
            let rd = match open_reader(f, io, cwd, "wc") {
                Ok(r) => r,
                Err(e) => {
                    st = 1;
                    // GNU wc prints zero counts for a read error, not for an open failure.
                    if e == ErrorKind::IsADirectory {
                        nonregular = true;
                        rows.push(Counts { name: Some(f), ..Counts::default() });
                    }
                    continue;
                }
            };
            let seekable = crate::builtins::is_seekable_file(&rd);
            if !single && !nonregular { nonregular = !seekable; }
            if bytes_only && !is_dev_stdin(f) && seekable {
                if let Ok(meta) = rd.metadata() {
                    if meta.is_file() {
                        let c = meta.len();
                        tot.c += c;
                        rows.push(Counts { c, name: (!no_args).then_some(f), ..Counts::default() });
                        continue;
                    }
                }
            }
            let (l, w, c, m, max_l) = match wc_count_reader(
                &rd, fl, fw, fm, f_l, c_locale, posix, &mut stack_buf, &mut heap_buf,
            ) {
                Ok(t) => t,
                Err(e) => {
                    crate::applets::err_io(io, "wc", f, &e);
                    st = 1;
                    (0, 0, 0, 0, 0)
                }
            };
            tot.l += l; tot.w += w; tot.c += c; tot.m += m; tot.max_l = tot.max_l.max(max_l);
            rows.push(Counts { l, w, c, m, max_l, name: (!no_args).then_some(f) });
        }
    }
    let tot_c = tot.c;
    match total_mode {
        WcTotal::Auto => {
            if total_input_count > 1 {
                rows.push(tot);
            }
        }
        WcTotal::Always => {
            rows.push(tot);
        }
        WcTotal::Only => {
            tot.name = None;
            rows.clear();
            rows.push(tot);
        }
        WcTotal::Never => {}
    }
    // A stream or directory sets a minimum width of seven, except for a
    // single count on one input, --total=only.
    // A list streamed over stdin has no up-front metadata for column widths.
    let streamed_names = files0_from.as_deref().is_some_and(is_dev_stdin);
    let width = if single || total_mode == WcTotal::Only || streamed_names {
        1usize
    } else {
        let mut max_v = tot_c;
        for r in &rows {
            if fl { max_v = max_v.max(r.l); }
            if fw { max_v = max_v.max(r.w); }
            if fc { max_v = max_v.max(r.c); }
            if fm { max_v = max_v.max(r.m); }
            if f_l { max_v = max_v.max(r.max_l); }
        }
        let mut w = 1usize;
        let mut x = max_v;
        while x >= 10 { x /= 10; w += 1; }
        w.max(if nonregular { 7 } else { 1 })
    };
    let mut out = String::new();
    for r in &rows {
        use std::fmt::Write as _;
        let mut sep = "";
        for (en, val) in [(fl, r.l), (fw, r.w), (fm, r.m), (fc, r.c), (f_l, r.max_l)] {
            if en {
                let _ = write!(out, "{}{:>w$}", sep, val, w = width);
                sep = " ";
            }
        }
        if let Some(ref n) = r.name {
            out.push(' ');
            out.push_str(n);
        }
        out.push('\n');
    }
    if !io.out(&out) { return SIGPIPE; }
    st
}

/// Zero-pipe / zero-thread in-memory `wc` for stdin-only `$(echo/printf ... | wc ...)`.
/// Returns `None` if files, `--files0-from`, non-auto `--total`, or invalid options appear (caller falls back).
pub fn wc_in_mem(args: &[String], input: &[u8], ctx: Option<&str>) -> Option<(Vec<u8>, i32)> {
    let c_locale = ctx.is_some_and(|s| s.contains('C'));
    let posix = ctx.is_some_and(|s| s.contains('P'));
    let (mut fl, mut fw, mut fc, mut fm, mut f_l) = (false, false, false, false, false);
    let mut done = false;
    for a in args {
        let a = a.as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "--lines" { fl = true; }
            else if a == "--words" { fw = true; }
            else if a == "--bytes" { fc = true; }
            else if a == "--chars" { fm = true; }
            else if a == "--max-line-length" { f_l = true; }
            else if !a.starts_with("--") {
                for c in a[1..].chars() {
                    match c {
                        'l' => fl = true,
                        'w' => fw = true,
                        'c' => fc = true,
                        'm' => fm = true,
                        'L' => f_l = true,
                        _ => return None,
                    }
                }
            } else {
                return None;
            }
        } else {
            return None;
        }
    }
    if !(fl || fw || fc || fm || f_l) {
        fl = true; fw = true; fc = true;
    }
    let num_cols = fl as usize + fw as usize + fc as usize + fm as usize + f_l as usize;
    let mut stack_buf = [0u8; 4096];
    let mut heap_buf = Vec::new();
    let (l, w, c, m, max_l) = wc_count_reader(
        input, fl, fw, fm, f_l, c_locale, posix, &mut stack_buf, &mut heap_buf,
    ).ok()?;
    let width = if num_cols == 1 {
        1usize
    } else {
        let mut max_v = c;
        if fl { max_v = max_v.max(l); }
        if fw { max_v = max_v.max(w); }
        if fm { max_v = max_v.max(m); }
        if f_l { max_v = max_v.max(max_l); }
        let mut wd = 1usize;
        let mut x = max_v;
        while x >= 10 { x /= 10; wd += 1; }
        wd.max(7)
    };
    let mut out = String::with_capacity(32);
    use std::fmt::Write as _;
    let mut sep = "";
    for (en, val) in [(fl, l), (fw, w), (fm, m), (fc, c), (f_l, max_l)] {
        if en {
            let _ = write!(out, "{}{:>w$}", sep, val, w = width);
            sep = " ";
        }
    }
    out.push('\n');
    Some((out.into_bytes(), 0))
}
