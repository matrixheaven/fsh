mod spill;
use super::*;

// ========================================================================= sort

#[derive(Clone, Default)]
struct SortFlags {
    reverse: bool,
    numeric: bool,
    general_num: bool,
    human_num: bool,
    month: bool,
    random: bool,
    version: bool,
    ignore_case: bool,
    ignore_blanks: bool,
    dict_order: bool,
    ignore_nonprinting: bool,
}

#[derive(Clone)]
struct KeySpec {
    start_field: usize, // 1-based
    start_char: usize,  // 1-based (0 = unset)
    end_field: Option<usize>,
    end_char: usize,
    start_b: bool,
    end_b: bool,
    flags: SortFlags,
    has_own_flags: bool,
}

fn parse_key_part(s: &str, is_start: bool) -> Option<(usize, usize, SortFlags, bool)> {
    let mut fl = SortFlags::default();
    let mut has_f = false;
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut f = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        f = f * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    if f == 0 { return None; }
    let mut c = 0usize;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let d0 = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            c = c * 10 + (bytes[i] - b'0') as usize;
            i += 1;
        }
        if i == d0 || (is_start && c == 0) {
            return None;
        }
    }
    while i < bytes.len() {
        has_f = true;
        match bytes[i] {
            b'r' => fl.reverse = true,
            b'n' => fl.numeric = true,
            b'g' => fl.general_num = true,
            b'h' => fl.human_num = true,
            b'M' => fl.month = true,
            b'R' => fl.random = true,
            b'V' => fl.version = true,
            b'f' => fl.ignore_case = true,
            b'b' => fl.ignore_blanks = true,
            b'd' => fl.dict_order = true,
            b'i' => fl.ignore_nonprinting = true,
            _ => return None,
        }
        i += 1;
    }
    Some((f, c, fl, has_f))
}

fn parse_key(s: &str) -> Option<KeySpec> {
    let (a, b) = match s.split_once(',') {
        Some((x, y)) => (x, Some(y)),
        None => (s, None),
    };
    let (sf, sc, mut fl, mut has_f) = parse_key_part(a, true)?;
    let start_b = fl.ignore_blanks;
    let mut end_b = false;
    let (ef, ec) = if let Some(bp) = b {
        let (ef, ec, fl2, hf2) = parse_key_part(bp, false)?;
        end_b = fl2.ignore_blanks;
        if hf2 {
            has_f = true;
            fl.reverse |= fl2.reverse;
            fl.numeric |= fl2.numeric;
            fl.general_num |= fl2.general_num;
            fl.human_num |= fl2.human_num;
            fl.month |= fl2.month;
            fl.random |= fl2.random;
            fl.version |= fl2.version;
            fl.ignore_case |= fl2.ignore_case;
            fl.dict_order |= fl2.dict_order;
            fl.ignore_nonprinting |= fl2.ignore_nonprinting;
        }
        (Some(ef), ec)
    } else {
        (None, 0)
    };
    Some(KeySpec {
        start_field: sf,
        start_char: sc,
        end_field: ef,
        end_char: ec,
        start_b,
        end_b,
        flags: fl,
        has_own_flags: has_f,
    })
}

#[inline]
fn extract_one_delim_field(line: &[u8], delim: u8, fidx: usize) -> &[u8] {
    if fidx == 0 {
        return match memchr::memchr(delim, line) {
            Some(pos) => &line[..pos],
            None => line,
        };
    }
    let mut start = 0usize;
    let mut cur = 0usize;
    for pos in memchr::memchr_iter(delim, line) {
        if cur == fidx {
            return &line[start..pos];
        }
        cur += 1;
        start = pos + 1;
    }
    if cur == fidx { &line[start..] } else { b"" }
}

/// Zero-allocation field-range extractor for `sort -k`.
#[inline]
fn extract_key<'a>(line: &'a [u8], ks: &KeySpec, delim: Option<u8>, ignore_blanks: bool) -> &'a [u8] {
    let sidx = ks.start_field.saturating_sub(1);
    let eidx = ks.end_field.map(|ef| ef.saturating_sub(1));
    let mut start_span: Option<(usize, usize)> = None;
    let mut end_span: Option<(usize, usize)> = None;
    let stop_at = eidx.map_or(sidx, |e| e.max(sidx));

    if let Some(d) = delim {
        let mut field_no = 0usize;
        let mut st = 0usize;
        for i in memchr::memchr_iter(d, line) {
            if field_no == sidx { start_span = Some((st, i)); }
            if eidx == Some(field_no) { end_span = Some((st, i)); }
            if field_no >= stop_at {
                field_no += 1;
                break;
            }
            field_no += 1;
            st = i + 1;
        }
        if start_span.is_none() && field_no == sidx {
            start_span = Some((st, line.len()));
        }
        if eidx == Some(field_no) && end_span.is_none() {
            end_span = Some((st, line.len()));
        }
    } else {
        let mut field_no = 0usize;
        let mut i = 0usize;
        while i < line.len() {
            let st = i;
            while i < line.len() && (line[i] == b' ' || line[i] == b'\t') { i += 1; }
            if i == line.len() { break; }
            while i < line.len() && line[i] != b' ' && line[i] != b'\t' { i += 1; }
            if field_no == sidx { start_span = Some((st, i)); }
            if eidx == Some(field_no) { end_span = Some((st, i)); }
            if field_no >= stop_at { break; }
            field_no += 1;
        }
    }

    let Some((mut start, _)) = start_span else {
        return b"";
    };
    let eff_start_b = if ks.has_own_flags { ks.start_b } else { ignore_blanks };
    let eff_end_b = if ks.has_own_flags { ks.end_b } else { ignore_blanks };
    if eff_start_b {
        while start < line.len() && (line[start] == b' ' || line[start] == b'\t') {
            start += 1;
        }
    }
    if ks.start_char > 1 {
        start = (start + ks.start_char - 1).min(line.len());
    }
    let end = match eidx {
        None => line.len(),
        Some(_) => match end_span {
            None => line.len(),
            Some((mut e0, e1)) => {
                if ks.end_char > 0 {
                    if eff_end_b {
                        while e0 < line.len() && (line[e0] == b' ' || line[e0] == b'\t') { e0 += 1; }
                    }
                    (e0 + ks.end_char).min(line.len())
                } else {
                    e1
                }
            }
        },
    };
    if start >= end { b"" } else { &line[start..end] }
}

#[inline]
fn leading_num_exact(b: &[u8], num_loc: (u8, u8)) -> (f64, bool) {
    let (v, ex, _) = leading_num_exact_end(b, num_loc);
    (v, ex)
}

#[inline]
fn leading_num_exact_end(b: &[u8], num_loc: (u8, u8)) -> (f64, bool, usize) {
    const POW10_F64: [f64; 15] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7,
        1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14,
    ];
    let (dec, thou) = num_loc;
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') { i += 1; }
    let start = i;
    let neg = i < b.len() && b[i] == b'-';
    if neg { i += 1; }
    let mut mant: u64 = 0;
    let mut ndig: usize = 0;
    let mut fdig: usize = 0;
    let mut dot = false;
    let mut saw_thou = false;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() {
            if ndig < 15 {
                mant = mant * 10 + (c - b'0') as u64;
            }
            ndig += 1;
            fdig += dot as usize;
            i += 1;
        } else if c == dec && !dot {
            dot = true;
            i += 1;
        } else if thou != 0 && !dot && ndig > 0 && c == thou {
            saw_thou = true;
            i += 1;
        } else {
            break;
        }
    }
    if ndig == 0 {
        return (0.0, true, i);
    }
    if !dot {
        if ndig <= 15 {
            let v = mant as f64;
            return (if neg { -v } else { v }, true, i);
        }
    } else if !saw_thou && ndig <= 14 {
        let v = (mant as f64) / POW10_F64[fdig];
        return (if neg { -v } else { v }, true, i);
    }
    if dec == b'.' && !saw_thou {
        let n = std::str::from_utf8(&b[start..i]).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        return (n, false, i);
    }
    let mut norm = Vec::with_capacity(i - start);
    let mut past_dec = false;
    for &c in &b[start..i] {
        if thou != 0 && !past_dec && c == thou {
            continue;
        }
        if !past_dec && c == dec {
            past_dec = true;
            norm.push(b'.');
        } else {
            norm.push(c);
        }
    }
    let n = std::str::from_utf8(&norm).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    (n, false, i)
}

#[inline(always)]
fn f64_sort_key(v: f64, rev: bool) -> u64 {
    let v = if v == 0.0 { 0.0 } else { v };
    let b = v.to_bits();
    let k = if (b >> 63) != 0 { !b } else { b ^ (1u64 << 63) };
    if rev { !k } else { k }
}

/// Exact arbitrary-precision numeric string comparator (GNU `strnumcmp` semantics).
/// Used as tie-breaker whenever `f64` sort keys compare equal (>53-bit ints, tiny decimals, ±inf).
#[inline(never)]
fn cmp_num_str(a: &[u8], b: &[u8], num_loc: (u8, u8)) -> Ordering {
    let (dec, thou) = num_loc;
    if thou == 0 {
        #[inline]
        fn parse_parts(s: &[u8], dec: u8) -> (i8, &[u8], &[u8]) {
            let mut i = 0;
            while i < s.len() && (s[i] == b' ' || s[i] == b'\t') { i += 1; }
            let neg = i < s.len() && s[i] == b'-';
            if neg { i += 1; }
            while i < s.len() && s[i] == b'0' { i += 1; }
            let int_start = i;
            while i < s.len() && s[i].is_ascii_digit() { i += 1; }
            let int_part = &s[int_start..i];
            let mut frac_part: &[u8] = b"";
            if i < s.len() && s[i] == dec {
                i += 1;
                let fstart = i;
                while i < s.len() && s[i].is_ascii_digit() { i += 1; }
                let mut fend = i;
                while fend > fstart && s[fend - 1] == b'0' { fend -= 1; }
                frac_part = &s[fstart..fend];
            }
            if int_part.is_empty() && frac_part.is_empty() {
                (0, b"", b"")
            } else if neg {
                (-1, int_part, frac_part)
            } else {
                (1, int_part, frac_part)
            }
        }
        let (sa, ia, fa) = parse_parts(a, dec);
        let (sb, ib, fb) = parse_parts(b, dec);
        if sa != sb {
            return sa.cmp(&sb);
        }
        if sa == 0 {
            return Ordering::Equal;
        }
        let mag = ia.len().cmp(&ib.len()).then_with(|| ia.cmp(&ib)).then_with(|| fa.cmp(fb));
        return if sa < 0 { mag.reverse() } else { mag };
    }
    fn parse_parts_thou(s: &[u8], dec: u8, thou: u8) -> (i8, Vec<u8>, &[u8]) {
        let mut i = 0;
        while i < s.len() && (s[i] == b' ' || s[i] == b'\t') { i += 1; }
        let neg = i < s.len() && s[i] == b'-';
        if neg { i += 1; }
        let mut int_part = Vec::new();
        let mut saw_dig = false;
        while i < s.len() {
            let c = s[i];
            if c.is_ascii_digit() {
                saw_dig = true;
                if c != b'0' || !int_part.is_empty() {
                    int_part.push(c);
                }
                i += 1;
            } else if saw_dig && c == thou {
                i += 1;
            } else {
                break;
            }
        }
        let mut frac_part: &[u8] = b"";
        if i < s.len() && s[i] == dec {
            i += 1;
            let fstart = i;
            while i < s.len() && s[i].is_ascii_digit() { i += 1; }
            let mut fend = i;
            while fend > fstart && s[fend - 1] == b'0' { fend -= 1; }
            frac_part = &s[fstart..fend];
        }
        if int_part.is_empty() && frac_part.is_empty() {
            (0, int_part, b"")
        } else if neg {
            (-1, int_part, frac_part)
        } else {
            (1, int_part, frac_part)
        }
    }
    let (sa, ia, fa) = parse_parts_thou(a, dec, thou);
    let (sb, ib, fb) = parse_parts_thou(b, dec, thou);
    if sa != sb {
        return sa.cmp(&sb);
    }
    if sa == 0 {
        return Ordering::Equal;
    }
    let mag = ia.len().cmp(&ib.len()).then_with(|| ia.cmp(&ib)).then_with(|| fa.cmp(fb));
    if sa < 0 { mag.reverse() } else { mag }
}

#[inline]
fn cmp_num_key(lines: &[&[u8]], ia: u32, ib: u32, key: Option<&KeySpec>, delim: Option<u8>, ignore_blanks: bool, num_loc: (u8, u8)) -> Ordering {
    let (ka, kb) = if let Some(ks) = key {
        (extract_key(lines[ia as usize], ks, delim, ignore_blanks),
         extract_key(lines[ib as usize], ks, delim, ignore_blanks))
    } else {
        (lines[ia as usize], lines[ib as usize])
    };
    cmp_num_str(ka, kb, num_loc)
}

#[inline(always)]
fn cmp_num_rec(
    lines: &[&[u8]], a: (u64, u32), b: (u64, u32),
    key: Option<&KeySpec>, delim: Option<u8>, ignore_blanks: bool,
    key_rev: bool, stable: bool, line_rev: bool, all_exact: bool, num_loc: (u8, u8),
) -> Ordering {
    a.0.cmp(&b.0).then_with(|| {
        let ord = if all_exact {
            Ordering::Equal
        } else {
            let o = cmp_num_key(lines, a.1, b.1, key, delim, ignore_blanks, num_loc);
            if key_rev { o.reverse() } else { o }
        };
        if ord != Ordering::Equal {
            ord
        } else if stable {
            a.1.cmp(&b.1)
        } else if line_rev {
            lines[b.1 as usize].cmp(lines[a.1 as usize])
        } else {
            lines[a.1 as usize].cmp(lines[b.1 as usize])
        }
    })
}

fn par_sort_num(
    lines: &[&[u8]], src: &mut [(u64, u32)], tmp: &mut [(u64, u32)], depth: u8,
    key: Option<&KeySpec>, delim: Option<u8>, ignore_blanks: bool,
    key_rev: bool, stable: bool, line_rev: bool, all_exact: bool, num_loc: (u8, u8),
) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_num_rec(lines, a, b, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_num(lines, sb, tb, depth - 1, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc));
        par_sort_num(lines, sa, ta, depth - 1, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc);
        let _ = h.join();
    });
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < sa.len() && j < sb.len() {
        if cmp_num_rec(lines, sa[i], sb[j], key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc) != Ordering::Greater {
            tmp[k] = sa[i];
            i += 1;
        } else {
            tmp[k] = sb[j];
            j += 1;
        }
        k += 1;
    }
    let ra = sa.len() - i;
    if ra > 0 { tmp[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
    let rb = sb.len() - j;
    if rb > 0 { tmp[k..k + rb].copy_from_slice(&sb[j..]); }
    src.copy_from_slice(tmp);
}

/// GNU `sort -g` general numeric key: returns `(class, value)` where
/// `0` = non-numeric (sorts before NaN), `1` = NaN (sorts before -inf), `2` = finite/±inf.
#[inline]
fn parse_general_num(b: &[u8]) -> (u8, f64) {
    let s = std::str::from_utf8(b).unwrap_or("").trim_start();
    let tok = s.split_whitespace().next().unwrap_or("");
    if tok.is_empty() {
        return (0, 0.0);
    }
    let (neg, rest) = if let Some(r) = tok.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = tok.strip_prefix('+') {
        (false, r)
    } else {
        (false, tok)
    };
    if rest.starts_with("0x") || rest.starts_with("0X") {
        if let Some((v, _)) = crate::builtins::parse_hex_float_prefix(tok) {
            return if v.is_nan() { (1, 0.0) } else { (2, v) };
        }
    }
    if rest.len() >= 3 {
        let lo3 = [rest.as_bytes()[0].to_ascii_lowercase(), rest.as_bytes()[1].to_ascii_lowercase(), rest.as_bytes()[2].to_ascii_lowercase()];
        if &lo3 == b"nan" {
            return (1, 0.0);
        }
        if &lo3 == b"inf" {
            return (2, if neg { f64::NEG_INFINITY } else { f64::INFINITY });
        }
    }
    if let Ok(v) = tok.parse::<f64>() {
        return if v.is_nan() { (1, 0.0) } else { (2, v) };
    }
    let bytes = tok.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut has_dig = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_dig = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_dig = true;
            i += 1;
        }
    }
    if has_dig && i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let save = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            i = save;
        }
    }
    if has_dig {
        match tok[..i].parse::<f64>() {
            Ok(v) if v.is_nan() => (1, 0.0),
            Ok(v) => (2, v),
            Err(_) => (0, 0.0),
        }
    } else {
        (0, 0.0)
    }
}

/// GNU `sort -h` (`human_numcompare`): compares `(sign_rank, signed_unit_rank, magnitude)`.
/// All zeroes compare equal regardless of suffix (`0K == 0`); nonzero values order by SI unit
/// rank (`none < K/k < M < G < T < P < E < Z < Y < R < Q`, inverted for negatives) before value.
#[inline]
fn parse_human_key<'a>(b: &'a [u8], num_loc: (u8, u8)) -> (i8, i8, f64, &'a [u8], bool) {
    let (v, exact, end_i) = leading_num_exact_end(b, num_loc);
    if v == 0.0 {
        return (0, 0, 0.0, b, true);
    }
    let unit: i8 = match b.get(end_i).copied() {
        Some(b'K' | b'k') => 1,
        Some(b'M') => 2,
        Some(b'G') => 3,
        Some(b'T') => 4,
        Some(b'P') => 5,
        Some(b'E') => 6,
        Some(b'Z') => 7,
        Some(b'Y') => 8,
        Some(b'R') => 9,
        Some(b'Q') => 10,
        _ => 0,
    };
    if v < 0.0 {
        (-1, -unit, v, b, exact)
    } else {
        (1, unit, v, b, exact)
    }
}

#[derive(Clone, Copy)]
struct HumRec {
    val_bits: u64,
    idx: u32,
    tag: u8,
}

#[inline]
fn make_hum_rec(kslice: &[u8], idx: u32, rev: bool, num_loc: (u8, u8)) -> (HumRec, bool) {
    let (sr, su, val, _, ex) = parse_human_key(kslice, num_loc);
    let mut tag = ((sr + 1) as u8) * 32 + ((su + 15) as u8);
    if rev {
        tag = 255 - tag;
    }
    let val_bits = f64_sort_key(val, rev);
    (HumRec { val_bits, idx, tag }, ex)
}

#[inline(always)]
fn cmp_hum_rec(
    lines: &[&[u8]], a: HumRec, b: HumRec,
    key: Option<&KeySpec>, delim: Option<u8>, ignore_blanks: bool,
    key_rev: bool, stable: bool, line_rev: bool, all_exact: bool, num_loc: (u8, u8),
) -> Ordering {
    a.tag.cmp(&b.tag).then_with(|| a.val_bits.cmp(&b.val_bits)).then_with(|| {
        let ord = if all_exact {
            Ordering::Equal
        } else {
            let o = cmp_num_key(lines, a.idx, b.idx, key, delim, ignore_blanks, num_loc);
            if key_rev { o.reverse() } else { o }
        };
        if ord != Ordering::Equal {
            ord
        } else if stable {
            a.idx.cmp(&b.idx)
        } else if line_rev {
            lines[b.idx as usize].cmp(lines[a.idx as usize])
        } else {
            lines[a.idx as usize].cmp(lines[b.idx as usize])
        }
    })
}

fn par_sort_hum(
    lines: &[&[u8]], src: &mut [HumRec], tmp: &mut [HumRec], depth: u8,
    key: Option<&KeySpec>, delim: Option<u8>, ignore_blanks: bool,
    key_rev: bool, stable: bool, line_rev: bool, all_exact: bool, num_loc: (u8, u8),
) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_hum_rec(lines, a, b, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_hum(lines, sb, tb, depth - 1, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc));
        par_sort_hum(lines, sa, ta, depth - 1, key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc);
        let _ = h.join();
    });
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < sa.len() && j < sb.len() {
        if cmp_hum_rec(lines, sa[i], sb[j], key, delim, ignore_blanks, key_rev, stable, line_rev, all_exact, num_loc) != Ordering::Greater {
            tmp[k] = sa[i];
            i += 1;
        } else {
            tmp[k] = sb[j];
            j += 1;
        }
        k += 1;
    }
    let ra = sa.len() - i;
    if ra > 0 { tmp[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
    let rb = sb.len() - j;
    if rb > 0 { tmp[k..k + rb].copy_from_slice(&sb[j..]); }
    src.copy_from_slice(tmp);
}

/// GNU `sort -M`: unknown = 0 (before JAN), JAN..DEC = 1..12 (case-insensitive, leading blanks ignored).
#[inline]
fn parse_month(mut b: &[u8]) -> u8 {
    while b.first().is_some_and(|c| *c == b' ' || *c == b'\t') { b = &b[1..]; }
    if b.len() < 3 { return 0; }
    let tri = [b[0].to_ascii_uppercase(), b[1].to_ascii_uppercase(), b[2].to_ascii_uppercase()];
    match &tri {
        b"JAN" => 1, b"FEB" => 2, b"MAR" => 3, b"APR" => 4,
        b"MAY" => 5, b"JUN" => 6, b"JUL" => 7, b"AUG" => 8,
        b"SEP" => 9, b"OCT" => 10, b"NOV" => 11, b"DEC" => 12,
        _ => 0,
    }
}

/// Deterministic-per-invocation hash for GNU `sort -R` (identical keys group together).
#[inline]
fn hash_random_key(b: &[u8], seed: u64) -> u64 {
    let mut h = seed ^ 0xcbf29ce484222325u64;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    h ^ (h >> 31)
}

// File-version order: compare the stem before archive suffixes (.tar.gz),
// then the whole key. Compute the suffix boundary once, not on each comparison.
fn version_stem(s: &[u8]) -> usize {
    // A leading dot belongs to the name. A later dot tentatively starts
    // a suffix: a digit or a second dot immediately after it cancels it.
    let mut end = s.len();
    let mut after_dot = false;
    for (i, &c) in s.iter().enumerate().skip(1) {
        if c == b'.' && !after_dot {
            end = end.min(i);
            after_dot = true;
        } else {
            if !(c.is_ascii_alphabetic() || c == b'~' || (!after_dot && c.is_ascii_digit())) {
                end = s.len();
            }
            after_dot = false;
        }
    }
    end
}

// Cache the first digit run in the stem. Only use unequal values after an
// exact prefix match; saturation and unusually long prefixes fall back to
// the lossless comparator. Keep the offset small so PreKey stays compact.
fn version_number(s: &[u8]) -> (u16, u32) {
    let Some(i) = s.iter().position(u8::is_ascii_digit) else { return (0, 0) };
    let Ok(offset) = u16::try_from(i) else { return (0, 0) };
    let mut n = 0u32;
    for &b in &s[i..] {
        if !b.is_ascii_digit() { break; }
        n = n.saturating_mul(10).saturating_add(u32::from(b - b'0'));
    }
    (offset, n)
}

fn cmp_version(mut a: &[u8], mut b: &[u8]) -> Ordering {
    fn rank(c: Option<&u8>) -> i16 {
        match c.copied() {
            Some(b'~') => -1,
            None | Some(b'0'..=b'9') => 0,
            Some(c) if c.is_ascii_alphabetic() => c as i16,
            Some(c) => 256 + c as i16,
        }
    }
    while !a.is_empty() || !b.is_empty() {
        while a.first().is_some_and(|c| !c.is_ascii_digit()) || b.first().is_some_and(|c| !c.is_ascii_digit()) {
            let ord = rank(a.first()).cmp(&rank(b.first()));
            if ord != Ordering::Equal { return ord; }
            a = &a[1..];
            b = &b[1..];
        }
        // Compare arbitrarily long digit runs without parsing or allocating.
        while a.first() == Some(&b'0') { a = &a[1..]; }
        while b.first() == Some(&b'0') { b = &b[1..]; }
        let mut diff = Ordering::Equal;
        while a.first().is_some_and(u8::is_ascii_digit) && b.first().is_some_and(u8::is_ascii_digit) {
            if diff == Ordering::Equal { diff = a[0].cmp(&b[0]); }
            a = &a[1..];
            b = &b[1..];
        }
        if a.first().is_some_and(u8::is_ascii_digit) { return Ordering::Greater; }
        if b.first().is_some_and(u8::is_ascii_digit) { return Ordering::Less; }
        if diff != Ordering::Equal { return diff; }
    }
    Ordering::Equal
}

fn version_order(a: &[u8], ai: usize, b: &[u8], bi: usize) -> Ordering {
    fn group(s: &[u8]) -> u8 {
        match s { b"" => 0, b"." => 1, b".." => 2, [b'.', ..] => 3, _ => 4 }
    }
    let ord = group(a).cmp(&group(b));
    if ord != Ordering::Equal { return ord; }
    let (x, y) = (&a[..ai], &b[..bi]);
    let ord = if (ai != a.len() || bi != b.len()) && x == y { cmp_version(a, b) } else { cmp_version(x, y) };
    // Git for Windows coreutils 8.32 retains different zero spellings even with -u.
    ord.then_with(|| a.cmp(b))
}

pub fn cmp_file_version(a: &[u8], b: &[u8]) -> Ordering {
    version_order(a, version_stem(a), b, version_stem(b))
}

/// Pre-computed Schwartzian sort key (computed once per line instead of O(N log N) times).
enum PreKey<'a> {
    Raw(&'a [u8]),
    Num(f64, &'a [u8], bool),
    GenNum(u8, f64),
    Human(i8, i8, f64, &'a [u8], bool),
    Month(u8),
    Rand(u64, &'a [u8]),
    Version(&'a [u8], usize, u16, u32),
    Folded(Vec<u8>),
}

impl<'a> PreKey<'a> {
    #[inline]
    pub(super) fn build(mut slice: &'a [u8], fl: &SortFlags, rand_seed: u64, num_loc: (u8, u8)) -> Self {
        if fl.ignore_blanks {
            while slice.first().is_some_and(|c| *c == b' ' || *c == b'\t') { slice = &slice[1..]; }
        }
        if fl.numeric {
            let (v, exact) = leading_num_exact(slice, num_loc);
            PreKey::Num(v, slice, exact)
        } else if fl.general_num {
            let (cls, v) = parse_general_num(slice);
            PreKey::GenNum(cls, v)
        } else if fl.human_num {
            let (sr, ur, v, sb, ex) = parse_human_key(slice, num_loc);
            PreKey::Human(sr, ur, v, sb, ex)
        } else if fl.month {
            PreKey::Month(parse_month(slice))
        } else if fl.random {
            PreKey::Rand(hash_random_key(slice, rand_seed), slice)
        } else if fl.version {
            let end = version_stem(slice);
            let (prefix, number) = version_number(&slice[..end]);
            PreKey::Version(slice, end, prefix, number)
        } else if fl.ignore_case || fl.dict_order || fl.ignore_nonprinting {
            let v: Vec<u8> = slice.iter().copied()
                .filter(|c| (!fl.dict_order || c.is_ascii_alphanumeric() || *c == b' ' || *c == b'\t')
                    && (!fl.ignore_nonprinting || (*c >= 0x20 && *c <= 0x7e)))
                .map(|c| if fl.ignore_case { c.to_ascii_uppercase() } else { c })
                .collect();
            PreKey::Folded(v)
        } else {
            PreKey::Raw(slice)
        }
    }

    #[inline]
    fn cmp_with(&self, other: &Self, reverse: bool, num_loc: (u8, u8)) -> Ordering {
        let ord = match (self, other) {
            (PreKey::Raw(a), PreKey::Raw(b)) => a.cmp(b),
            (PreKey::Num(a, sa, ea), PreKey::Num(b, sb, eb)) => {
                a.partial_cmp(b).unwrap_or(Ordering::Equal).then_with(|| {
                    if *ea && *eb { Ordering::Equal } else { cmp_num_str(sa, sb, num_loc) }
                })
            }
            (PreKey::GenNum(ca, a), PreKey::GenNum(cb, b)) => {
                ca.cmp(cb).then_with(|| if *ca == 2 { a.partial_cmp(b).unwrap_or(Ordering::Equal) } else { Ordering::Equal })
            }
            (PreKey::Human(sra, ura, a, sa, ea), PreKey::Human(srb, urb, b, sb, eb)) => {
                sra.cmp(srb).then_with(|| ura.cmp(urb)).then_with(|| {
                    a.partial_cmp(b).unwrap_or(Ordering::Equal).then_with(|| {
                        if *ea && *eb { Ordering::Equal } else { cmp_num_str(sa, sb, num_loc) }
                    })
                })
            }
            (PreKey::Month(a), PreKey::Month(b)) => a.cmp(b),
            (PreKey::Rand(ha, a), PreKey::Rand(hb, b)) => ha.cmp(hb).then_with(|| a.cmp(b)),
            (PreKey::Version(a, ai, ap, an), PreKey::Version(b, bi, bp, bn)) => {
                if an != bn && *an != 0 && *bn != 0 && ap == bp
                    && (*ap == 0 || a[..*ap as usize] == b[..*bp as usize]) {
                    an.cmp(bn)
                } else { version_order(a, *ai, b, *bi) }
            }
            (PreKey::Folded(a), PreKey::Folded(b)) => a.cmp(b),
            _ => Ordering::Equal,
        };
        if reverse { ord.reverse() } else { ord }
    }
}

#[derive(Clone, Copy)]
struct PlainRec {
    prefix: u64,
    off: u32,
    len: u32,
}

#[inline]
fn make_plain_rec(data: &[u8], off: usize, len: usize) -> PlainRec {
    let s = &data[off..off + len];
    let prefix = if len >= 8 {
        u64::from_be_bytes(s[..8].try_into().unwrap())
    } else {
        let mut b = [0u8; 8];
        b[..len].copy_from_slice(s);
        u64::from_be_bytes(b)
    };
    PlainRec { prefix, off: off as u32, len: len as u32 }
}

#[inline(always)]
fn cmp_plain(data: &[u8], a: PlainRec, b: PlainRec, rev: bool) -> Ordering {
    let ord = a.prefix.cmp(&b.prefix).then_with(|| {
        if a.len <= 8 || b.len <= 8 {
            a.len.cmp(&b.len)
        } else {
            let sa = &data[a.off as usize + 8..a.off as usize + a.len as usize];
            let sb = &data[b.off as usize + 8..b.off as usize + b.len as usize];
            sa.cmp(sb)
        }
    });
    if rev { ord.reverse() } else { ord }
}

fn merge_plain_into(data: &[u8], a: &[PlainRec], b: &[PlainRec], dst: &mut [PlainRec], rev: bool) {
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < a.len() && j < b.len() {
        if cmp_plain(data, a[i], b[j], rev) != Ordering::Greater {
            dst[k] = a[i];
            i += 1;
        } else {
            dst[k] = b[j];
            j += 1;
        }
        k += 1;
    }
    let ra = a.len() - i;
    if ra > 0 { dst[k..k + ra].copy_from_slice(&a[i..]); k += ra; }
    let rb = b.len() - j;
    if rb > 0 { dst[k..k + rb].copy_from_slice(&b[j..]); }
}

fn par_merge_plain(data: &[u8], sa: &[PlainRec], sb: &[PlainRec], dst: &mut [PlainRec], depth: u8, rev: bool) {
    if sa.is_empty() {
        dst.copy_from_slice(sb);
        return;
    }
    if sb.is_empty() {
        dst.copy_from_slice(sa);
        return;
    }
    if depth == 0 || sa.len() + sb.len() < 32_768 {
        merge_plain_into(data, sa, sb, dst, rev);
        return;
    }
    if sa.len() >= sb.len() {
        let mid_a = sa.len() / 2;
        let pivot = sa[mid_a];
        let mid_b = sb.partition_point(|&x| cmp_plain(data, x, pivot, rev) == Ordering::Less);
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_plain(data, &sa[mid_a + 1..], &sb[mid_b..], dr, depth - 1, rev));
            par_merge_plain(data, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, rev);
            let _ = h.join();
        });
    } else {
        let mid_b = sb.len() / 2;
        let pivot = sb[mid_b];
        let mid_a = sa.partition_point(|&x| cmp_plain(data, x, pivot, rev) != Ordering::Greater);
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_plain(data, &sa[mid_a..], &sb[mid_b + 1..], dr, depth - 1, rev));
            par_merge_plain(data, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, rev);
            let _ = h.join();
        });
    }
}

fn par_sort_plain(data: &[u8], src: &mut [PlainRec], tmp: &mut [PlainRec], depth: u8, rev: bool) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_plain(data, a, b, rev));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_plain(data, sb, tb, depth - 1, rev));
        par_sort_plain(data, sa, ta, depth - 1, rev);
        let _ = h.join();
    });
    par_merge_plain(data, sa, sb, tmp, depth, rev);
    src.copy_from_slice(tmp);
}

fn topk_push(data: &[u8], heap: &mut Vec<PlainRec>, k: usize, rec: PlainRec, rev: bool) {
    if heap.len() < k {
        let mut i = heap.len();
        heap.push(rec);
        while i > 0 {
            let p = (i - 1) >> 1;
            if cmp_plain(data, heap[i], heap[p], rev) == Ordering::Greater {
                heap.swap(i, p);
                i = p;
            } else {
                break;
            }
        }
        return;
    }
    if (!rev && rec.prefix > heap[0].prefix) || (rev && rec.prefix < heap[0].prefix) {
        return;
    }
    if cmp_plain(data, rec, heap[0], rev) != Ordering::Less {
        return;
    }
    heap[0] = rec;
    let mut i = 0usize;
    loop {
        let l = (i << 1) + 1;
        if l >= k { break; }
        let r = l + 1;
        let big = if r < k && cmp_plain(data, heap[r], heap[l], rev) == Ordering::Greater { r } else { l };
        if cmp_plain(data, heap[big], heap[i], rev) == Ordering::Greater {
            heap.swap(i, big);
            i = big;
        } else {
            break;
        }
    }
}

fn sort_plain_records(data: &[u8], recs: &mut Vec<PlainRec>, rev: bool, limit: Option<usize>, unique: bool, avail: usize) {
    let depth = if recs.len() >= 262_144 && avail >= 8 {
        3
    } else if recs.len() >= 65_536 && avail >= 4 {
        2
    } else if recs.len() >= 32_768 && avail >= 2 {
        1
    } else {
        0
    };
    if depth == 0 {
        par_sort_plain(data, recs, &mut [], 0, rev);
    } else {
        let mut tmp = vec![PlainRec { prefix: 0, off: 0, len: 0 }; recs.len()];
        par_sort_plain(data, recs, &mut tmp, depth, rev);
    }
    if unique {
        recs.dedup_by(|a, b| cmp_plain(data, *a, *b, rev) == Ordering::Equal);
    }
    if let Some(k) = limit {
        recs.truncate(k);
    }
}

#[derive(Clone, Copy)]
struct KeyRec {
    prefix: u64,
    idx: u32,
    k_off: u16,
    k_len: u16,
}

/// Branchless SWAR ASCII-uppercase fold for 8 bytes packed in native endian `u64`.
/// Exact for all 256 byte values (`'a'..='z'` -> `'A'..='Z'`, every other byte including >=0x80 untouched).
#[inline(always)]
pub(super) fn fold8_ascii_upper(w: u64) -> u64 {
    let high = w & 0x8080_8080_8080_8080;
    let low7 = w & 0x7f7f_7f7f_7f7f_7f7f;
    let mask = ((low7 + 0x1f1f_1f1f_1f1f_1f1f) & !(low7 + 0x0505_0505_0505_0505) & !high)
        & 0x8080_8080_8080_8080;
    w ^ (mask >> 2)
}

/// 24-byte compact record for whole-line `sort -f` (16-byte SWAR-folded prefix + direct buffer offset).
#[derive(Clone, Copy)]
struct FoldRec {
    p0: u64,
    p1: u64,
    off: u32,
    len: u32,
}

#[inline]
fn make_fold_rec(data: &[u8], off: usize, len: usize) -> FoldRec {
    let s = &data[off..off + len];
    let (p0, p1) = if len >= 16 {
        let w0 = fold8_ascii_upper(u64::from_ne_bytes(s[0..8].try_into().unwrap()));
        let w1 = fold8_ascii_upper(u64::from_ne_bytes(s[8..16].try_into().unwrap()));
        (u64::from_be_bytes(w0.to_ne_bytes()), u64::from_be_bytes(w1.to_ne_bytes()))
    } else if len >= 8 {
        let w0 = fold8_ascii_upper(u64::from_ne_bytes(s[0..8].try_into().unwrap()));
        let mut b1 = [0u8; 8];
        for i in 8..len {
            b1[i - 8] = s[i].to_ascii_uppercase();
        }
        (u64::from_be_bytes(w0.to_ne_bytes()), u64::from_be_bytes(b1))
    } else {
        let mut b0 = [0u8; 8];
        for i in 0..len {
            b0[i] = s[i].to_ascii_uppercase();
        }
        (u64::from_be_bytes(b0), 0u64)
    };
    FoldRec { p0, p1, off: off as u32, len: len as u32 }
}

#[inline(always)]
fn cmp_fold_only(data: &[u8], a: FoldRec, b: FoldRec) -> Ordering {
    a.p0.cmp(&b.p0).then_with(|| a.p1.cmp(&b.p1)).then_with(|| {
        if a.len <= 16 || b.len <= 16 {
            a.len.cmp(&b.len)
        } else {
            let sa = &data[a.off as usize + 16..a.off as usize + a.len as usize];
            let sb = &data[b.off as usize + 16..b.off as usize + b.len as usize];
            cmp_fold_bytes(sa, sb)
        }
    })
}

#[inline(always)]
fn cmp_fold_rec(data: &[u8], a: FoldRec, b: FoldRec, rev: bool, stable: bool) -> Ordering {
    let mut ord = cmp_fold_only(data, a, b);
    if rev {
        ord = ord.reverse();
    }
    if ord != Ordering::Equal {
        return ord;
    }
    if stable {
        a.off.cmp(&b.off)
    } else {
        let sa = &data[a.off as usize..a.off as usize + a.len as usize];
        let sb = &data[b.off as usize..b.off as usize + b.len as usize];
        if rev { sb.cmp(sa) } else { sa.cmp(sb) }
    }
}

fn par_merge_fold(data: &[u8], sa: &[FoldRec], sb: &[FoldRec], dst: &mut [FoldRec], depth: u8, rev: bool, stable: bool) {
    if sa.is_empty() {
        dst.copy_from_slice(sb);
        return;
    }
    if sb.is_empty() {
        dst.copy_from_slice(sa);
        return;
    }
    if depth == 0 || sa.len() + sb.len() < 32_768 {
        let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
        while i < sa.len() && j < sb.len() {
            if cmp_fold_rec(data, sa[i], sb[j], rev, stable) != Ordering::Greater {
                dst[k] = sa[i];
                i += 1;
            } else {
                dst[k] = sb[j];
                j += 1;
            }
            k += 1;
        }
        let ra = sa.len() - i;
        if ra > 0 { dst[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
        let rb = sb.len() - j;
        if rb > 0 { dst[k..k + rb].copy_from_slice(&sb[j..]); }
        return;
    }
    if sa.len() >= sb.len() {
        let mid_a = sa.len() / 2;
        let pivot = sa[mid_a];
        let mid_b = sb.partition_point(|&x| cmp_fold_rec(data, x, pivot, rev, stable) == Ordering::Less);
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_fold(data, &sa[mid_a + 1..], &sb[mid_b..], dr, depth - 1, rev, stable));
            par_merge_fold(data, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, rev, stable);
            let _ = h.join();
        });
    } else {
        let mid_b = sb.len() / 2;
        let pivot = sb[mid_b];
        let mid_a = sa.partition_point(|&x| cmp_fold_rec(data, x, pivot, rev, stable) != Ordering::Greater);
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_fold(data, &sa[mid_a..], &sb[mid_b + 1..], dr, depth - 1, rev, stable));
            par_merge_fold(data, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, rev, stable);
            let _ = h.join();
        });
    }
}

fn par_sort_fold(data: &[u8], src: &mut [FoldRec], tmp: &mut [FoldRec], depth: u8, rev: bool, stable: bool) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_fold_rec(data, a, b, rev, stable));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_fold(data, sb, tb, depth - 1, rev, stable));
        par_sort_fold(data, sa, ta, depth - 1, rev, stable);
        let _ = h.join();
    });
    par_merge_fold(data, sa, sb, tmp, depth, rev, stable);
    src.copy_from_slice(tmp);
}

#[inline]
pub(super) fn eq_fold_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let n = a.len();
    let mut i = 0usize;
    while i + 8 <= n {
        let wa = u64::from_ne_bytes(a[i..i + 8].try_into().unwrap());
        let wb = u64::from_ne_bytes(b[i..i + 8].try_into().unwrap());
        if wa != wb && fold8_ascii_upper(wa) != fold8_ascii_upper(wb) {
            return false;
        }
        i += 8;
    }
    while i < n {
        if a[i].to_ascii_uppercase() != b[i].to_ascii_uppercase() {
            return false;
        }
        i += 1;
    }
    true
}

#[inline]
fn make_key_rec(line: &[u8], key: &[u8], idx: u32, fold: bool) -> KeyRec {
    let off = (key.as_ptr() as usize).wrapping_sub(line.as_ptr() as usize);
    let len = key.len();
    let (k_off, k_len) = if off < u16::MAX as usize && len < u16::MAX as usize && off + len <= line.len() {
        (off as u16, len as u16)
    } else {
        (u16::MAX, u16::MAX)
    };
    let prefix = if len >= 8 {
        let w = u64::from_ne_bytes(key[..8].try_into().unwrap());
        let fw = if fold { fold8_ascii_upper(w) } else { w };
        u64::from_be_bytes(fw.to_ne_bytes())
    } else {
        let mut b = [0u8; 8];
        if fold {
            for i in 0..len {
                b[i] = key[i].to_ascii_uppercase();
            }
        } else {
            b[..len].copy_from_slice(key);
        }
        u64::from_be_bytes(b)
    };
    KeyRec { prefix, idx, k_off, k_len }
}

#[inline]
fn cmp_fold_bytes(a: &[u8], b: &[u8]) -> Ordering {
    let n = a.len().min(b.len());
    let mut i = 0usize;
    while i + 8 <= n {
        let wa = u64::from_ne_bytes(a[i..i + 8].try_into().unwrap());
        let wb = u64::from_ne_bytes(b[i..i + 8].try_into().unwrap());
        if wa != wb {
            let fa = fold8_ascii_upper(wa);
            let fb = fold8_ascii_upper(wb);
            if fa != fb {
                return u64::from_be_bytes(fa.to_ne_bytes()).cmp(&u64::from_be_bytes(fb.to_ne_bytes()));
            }
        }
        i += 8;
    }
    while i < n {
        let ca = a[i].to_ascii_uppercase();
        let cb = b[i].to_ascii_uppercase();
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
    }
    a.len().cmp(&b.len())
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn cmp_key_only(
    lines: &[&[u8]],
    a: KeyRec,
    b: KeyRec,
    key: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    fold: bool,
) -> Ordering {
    let mut ord = a.prefix.cmp(&b.prefix);
    if ord != Ordering::Equal {
        return ord;
    }
    if a.k_len != u16::MAX && b.k_len != u16::MAX {
        if a.k_len <= 8 || b.k_len <= 8 {
            return a.k_len.cmp(&b.k_len);
        }
        let la = lines[a.idx as usize];
        let lb = lines[b.idx as usize];
        let sa = &la[a.k_off as usize + 8..a.k_off as usize + a.k_len as usize];
        let sb = &lb[b.k_off as usize + 8..b.k_off as usize + b.k_len as usize];
        ord = if fold { cmp_fold_bytes(sa, sb) } else { sa.cmp(sb) };
    } else {
        let mut ka = match key {
            Some(ks) => extract_key(lines[a.idx as usize], ks, delim, ignore_blanks),
            None => lines[a.idx as usize],
        };
        let mut kb = match key {
            Some(ks) => extract_key(lines[b.idx as usize], ks, delim, ignore_blanks),
            None => lines[b.idx as usize],
        };
        if key.is_none() && ignore_blanks {
            while ka.first().is_some_and(|c| *c == b' ' || *c == b'\t') { ka = &ka[1..]; }
            while kb.first().is_some_and(|c| *c == b' ' || *c == b'\t') { kb = &kb[1..]; }
        }
        ord = if fold { cmp_fold_bytes(ka, kb) } else { ka.cmp(kb) };
    }
    ord
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn cmp_key_rec(
    lines: &[&[u8]],
    a: KeyRec,
    b: KeyRec,
    key: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    fold: bool,
    key_rev: bool,
    stable: bool,
    line_rev: bool,
) -> Ordering {
    let mut ord = cmp_key_only(lines, a, b, key, delim, ignore_blanks, fold);
    if key_rev { ord = ord.reverse(); }
    if ord != Ordering::Equal {
        return ord;
    }
    if stable {
        a.idx.cmp(&b.idx)
    } else if line_rev {
        lines[b.idx as usize].cmp(lines[a.idx as usize])
    } else {
        lines[a.idx as usize].cmp(lines[b.idx as usize])
    }
}

#[allow(clippy::too_many_arguments)]
fn par_merge_key(
    lines: &[&[u8]],
    sa: &[KeyRec],
    sb: &[KeyRec],
    dst: &mut [KeyRec],
    depth: u8,
    key: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    fold: bool,
    key_rev: bool,
    stable: bool,
    line_rev: bool,
) {
    if sa.is_empty() {
        dst.copy_from_slice(sb);
        return;
    }
    if sb.is_empty() {
        dst.copy_from_slice(sa);
        return;
    }
    if depth == 0 || sa.len() + sb.len() < 32_768 {
        let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
        while i < sa.len() && j < sb.len() {
            if cmp_key_rec(lines, sa[i], sb[j], key, delim, ignore_blanks, fold, key_rev, stable, line_rev) != Ordering::Greater {
                dst[k] = sa[i];
                i += 1;
            } else {
                dst[k] = sb[j];
                j += 1;
            }
            k += 1;
        }
        let ra = sa.len() - i;
        if ra > 0 { dst[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
        let rb = sb.len() - j;
        if rb > 0 { dst[k..k + rb].copy_from_slice(&sb[j..]); }
        return;
    }
    if sa.len() >= sb.len() {
        let mid_a = sa.len() / 2;
        let pivot = sa[mid_a];
        let mid_b = sb.partition_point(|&x| {
            cmp_key_rec(lines, x, pivot, key, delim, ignore_blanks, fold, key_rev, stable, line_rev) == Ordering::Less
        });
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_key(lines, &sa[mid_a + 1..], &sb[mid_b..], dr, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev));
            par_merge_key(lines, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev);
            let _ = h.join();
        });
    } else {
        let mid_b = sb.len() / 2;
        let pivot = sb[mid_b];
        let mid_a = sa.partition_point(|&x| {
            cmp_key_rec(lines, x, pivot, key, delim, ignore_blanks, fold, key_rev, stable, line_rev) != Ordering::Greater
        });
        let (dl, dr_all) = dst.split_at_mut(mid_a + mid_b);
        dr_all[0] = pivot;
        let dr = &mut dr_all[1..];
        std::thread::scope(|s| {
            let h = s.spawn(|| par_merge_key(lines, &sa[mid_a..], &sb[mid_b + 1..], dr, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev));
            par_merge_key(lines, &sa[..mid_a], &sb[..mid_b], dl, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev);
            let _ = h.join();
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn par_sort_key(
    lines: &[&[u8]],
    src: &mut [KeyRec],
    tmp: &mut [KeyRec],
    depth: u8,
    key: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    fold: bool,
    key_rev: bool,
    stable: bool,
    line_rev: bool,
) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_key_rec(lines, a, b, key, delim, ignore_blanks, fold, key_rev, stable, line_rev));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_key(lines, sb, tb, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev));
        par_sort_key(lines, sa, ta, depth - 1, key, delim, ignore_blanks, fold, key_rev, stable, line_rev);
        let _ = h.join();
    });
    par_merge_key(lines, sa, sb, tmp, depth, key, delim, ignore_blanks, fold, key_rev, stable, line_rev);
    src.copy_from_slice(tmp);
}

#[derive(Clone, Copy)]
struct Key2Rec {
    k1: u64,
    k2: u64,
    idx: u32,
    off1: u16,
    len1: u16,
    off2: u16,
    len2: u16,
}

#[derive(Clone, Copy)]
struct Key2Cfg<'a> {
    ks1: &'a KeySpec,
    ks2: &'a KeySpec,
    delim: Option<u8>,
    num1: bool,
    num2: bool,
    fold1: bool,
    fold2: bool,
    blanks1: bool,
    blanks2: bool,
    rev1: bool,
    rev2: bool,
    exact1: bool,
    exact2: bool,
    stable: bool,
    line_rev: bool,
    num_loc: (u8, u8),
}

#[inline]
fn pack_text_key(line: &[u8], key: &[u8], fold: bool) -> (u64, u16, u16) {
    let len = key.len();
    let (k_off, k_len) = if len == 0 {
        (0u16, 0u16)
    } else {
        let off = (key.as_ptr() as usize).wrapping_sub(line.as_ptr() as usize);
        if off < u16::MAX as usize && len < u16::MAX as usize && off + len <= line.len() {
            (off as u16, len as u16)
        } else {
            (u16::MAX, u16::MAX)
        }
    };
    let mut b = [0u8; 8];
    let n = len.min(8);
    if fold {
        for i in 0..n {
            b[i] = key[i].to_ascii_uppercase();
        }
    } else {
        b[..n].copy_from_slice(&key[..n]);
    }
    (u64::from_be_bytes(b), k_off, k_len)
}

#[inline]
fn extract_two_delim_fields<'a>(line: &'a [u8], d: u8, f1: usize, f2: usize) -> (&'a [u8], &'a [u8]) {
    let stop = f1.max(f2);
    let mut s1: &'a [u8] = b"";
    let mut s2: &'a [u8] = b"";
    let mut found1 = false;
    let mut found2 = false;
    let mut field_no = 0usize;
    let mut st = 0usize;
    for pos in memchr::memchr_iter(d, line) {
        if field_no == f1 {
            s1 = &line[st..pos];
            found1 = true;
        }
        if field_no == f2 {
            s2 = &line[st..pos];
            found2 = true;
        }
        if field_no >= stop {
            return (s1, s2);
        }
        field_no += 1;
        st = pos + 1;
    }
    if !found1 && field_no == f1 {
        s1 = &line[st..];
    }
    if !found2 && field_no == f2 {
        s2 = &line[st..];
    }
    (s1, s2)
}

#[inline(always)]
fn cmp_key2_slot(
    lines: &[&[u8]],
    ia: u32,
    ib: u32,
    ka: u64,
    kb: u64,
    off_a: u16,
    len_a: u16,
    off_b: u16,
    len_b: u16,
    ks: &KeySpec,
    delim: Option<u8>,
    is_num: bool,
    fold: bool,
    blanks: bool,
    rev: bool,
    all_exact: bool,
    num_loc: (u8, u8),
) -> Ordering {
    if is_num {
        let ord = ka.cmp(&kb);
        if ord != Ordering::Equal || all_exact {
            return ord;
        }
        let c = cmp_num_key(lines, ia, ib, Some(ks), delim, blanks, num_loc);
        return if rev { c.reverse() } else { c };
    }
    let mut ord = ka.cmp(&kb);
    if ord == Ordering::Equal {
        if len_a != u16::MAX && len_b != u16::MAX {
            if len_a <= 8 || len_b <= 8 {
                ord = len_a.cmp(&len_b);
            } else {
                let la = lines[ia as usize];
                let lb = lines[ib as usize];
                let sa = &la[off_a as usize + 8..off_a as usize + len_a as usize];
                let sb = &lb[off_b as usize + 8..off_b as usize + len_b as usize];
                ord = if fold { cmp_fold_bytes(sa, sb) } else { sa.cmp(sb) };
            }
        } else {
            let mut sa = extract_key(lines[ia as usize], ks, delim, blanks);
            let mut sb = extract_key(lines[ib as usize], ks, delim, blanks);
            if blanks {
                while sa.first().is_some_and(|c| *c == b' ' || *c == b'\t') { sa = &sa[1..]; }
                while sb.first().is_some_and(|c| *c == b' ' || *c == b'\t') { sb = &sb[1..]; }
            }
            ord = if fold { cmp_fold_bytes(sa, sb) } else { sa.cmp(sb) };
        }
    }
    if rev { ord.reverse() } else { ord }
}

#[inline(always)]
fn cmp_key2_only(lines: &[&[u8]], a: Key2Rec, b: Key2Rec, cfg: &Key2Cfg<'_>) -> Ordering {
    let o1 = cmp_key2_slot(
        lines, a.idx, b.idx, a.k1, b.k1, a.off1, a.len1, b.off1, b.len1,
        cfg.ks1, cfg.delim, cfg.num1, cfg.fold1, cfg.blanks1, cfg.rev1, cfg.exact1, cfg.num_loc,
    );
    if o1 != Ordering::Equal {
        return o1;
    }
    cmp_key2_slot(
        lines, a.idx, b.idx, a.k2, b.k2, a.off2, a.len2, b.off2, b.len2,
        cfg.ks2, cfg.delim, cfg.num2, cfg.fold2, cfg.blanks2, cfg.rev2, cfg.exact2, cfg.num_loc,
    )
}

#[inline(always)]
fn cmp_key2_rec(lines: &[&[u8]], a: Key2Rec, b: Key2Rec, cfg: &Key2Cfg<'_>) -> Ordering {
    let ord = cmp_key2_only(lines, a, b, cfg);
    if ord != Ordering::Equal {
        return ord;
    }
    if cfg.stable {
        a.idx.cmp(&b.idx)
    } else if cfg.line_rev {
        lines[b.idx as usize].cmp(lines[a.idx as usize])
    } else {
        lines[a.idx as usize].cmp(lines[b.idx as usize])
    }
}

fn par_sort_key2(lines: &[&[u8]], src: &mut [Key2Rec], tmp: &mut [Key2Rec], depth: u8, cfg: &Key2Cfg<'_>) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_key2_rec(lines, a, b, cfg));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_key2(lines, sb, tb, depth - 1, cfg));
        par_sort_key2(lines, sa, ta, depth - 1, cfg);
        let _ = h.join();
    });
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < sa.len() && j < sb.len() {
        if cmp_key2_rec(lines, sa[i], sb[j], cfg) != Ordering::Greater {
            tmp[k] = sa[i];
            i += 1;
        } else {
            tmp[k] = sb[j];
            j += 1;
        }
        k += 1;
    }
    let ra = sa.len() - i;
    if ra > 0 { tmp[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
    let rb = sb.len() - j;
    if rb > 0 { tmp[k..k + rb].copy_from_slice(&sb[j..]); }
    src.copy_from_slice(tmp);
}

/// Compact 16-byte `Copy` record for `sort -V`:
/// - `prefix`: up to 4 bytes of non-digit prefix (big-endian, 0-padded) when `p_len <= 4`
/// - `nums_meta`: `[n1: u16 << 48 | n2: u16 << 32 | n3: u16 << 16 | stem_end_9b << 7 | p_len_3b << 4 | flags_4b]`
///   so comparing `(n1, n2, n3)` for matching prefixes resolves in 16-byte L1 cache lines with zero
///   pointer chases into `lines[]`.
#[derive(Clone, Copy)]
struct VerRec {
    nums_meta: u64,
    prefix: u32,
    idx: u32,
}

#[inline]
fn make_ver_rec(slice: &[u8], idx: u32) -> VerRec {
    let end = version_stem(slice);
    let stem9: u64 = if end < 511 { end as u64 } else { 511 };
    if slice.is_empty() || slice[0] == b'.' {
        return VerRec { nums_meta: stem9 << 7, prefix: 0, idx };
    }
    let stem = &slice[..end];
    let mut i = 0usize;
    while i < stem.len() && !stem[i].is_ascii_digit() {
        i += 1;
    }
    if i > 4 {
        return VerRec { nums_meta: stem9 << 7, prefix: 0, idx };
    }
    let p_len = i as u64;
    let mut pb = [0u8; 4];
    pb[..i].copy_from_slice(&stem[..i]);
    let prefix = u32::from_be_bytes(pb);
    let parse_u16 = |s: &[u8], pos: &mut usize| -> Option<u64> {
        let mut p = *pos;
        if p >= s.len() || !s[p].is_ascii_digit() {
            return None;
        }
        let mut n = 0u64;
        while p < s.len() && s[p].is_ascii_digit() {
            n = n.saturating_mul(10).saturating_add((s[p] - b'0') as u64);
            p += 1;
        }
        *pos = p;
        if n < u16::MAX as u64 { Some(n) } else { None }
    };
    let mut flags = 1u64;
    let (mut n1, mut n2, mut n3) = (0u64, 0u64, 0u64);
    if let Some(v1) = parse_u16(stem, &mut i) {
        n1 = v1;
        flags |= 2;
        if i + 1 < stem.len() && stem[i] == b'.' && stem[i + 1].is_ascii_digit() {
            i += 1;
            if let Some(v2) = parse_u16(stem, &mut i) {
                n2 = v2;
                flags |= 4;
                if i + 1 < stem.len() && stem[i] == b'.' && stem[i + 1].is_ascii_digit() {
                    i += 1;
                    if let Some(v3) = parse_u16(stem, &mut i) {
                        n3 = v3;
                        flags |= 8;
                    }
                }
            }
        }
    }
    let nums_meta = (n1 << 48) | (n2 << 32) | (n3 << 16) | (stem9 << 7) | (p_len << 4) | flags;
    VerRec { nums_meta, prefix, idx }
}

#[inline(always)]
fn cmp_ver_only(
    lines: &[&[u8]],
    a: VerRec,
    b: VerRec,
    ks: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    rev: bool,
) -> Ordering {
    let both = (a.nums_meta & b.nums_meta) & 15;
    // Register-only fast path: zero memory indirection into `lines[]` when <=4B prefix matches.
    if (both & 3) == 3 && a.prefix == b.prefix && ((a.nums_meta ^ b.nums_meta) & (7 << 4)) == 0 {
        let shift = if (both & 8) != 0 {
            16
        } else if (both & 4) != 0 {
            32
        } else {
            48
        };
        let ka = a.nums_meta >> shift;
        let kb = b.nums_meta >> shift;
        if ka != kb {
            let o = ka.cmp(&kb);
            return if rev { o.reverse() } else { o };
        }
    }
    let mut sa = match ks {
        Some(k) => extract_key(lines[a.idx as usize], k, delim, ignore_blanks),
        None => lines[a.idx as usize],
    };
    let mut sb = match ks {
        Some(k) => extract_key(lines[b.idx as usize], k, delim, ignore_blanks),
        None => lines[b.idx as usize],
    };
    if ignore_blanks {
        while sa.first().is_some_and(|c| *c == b' ' || *c == b'\t') { sa = &sa[1..]; }
        while sb.first().is_some_and(|c| *c == b' ' || *c == b'\t') { sb = &sb[1..]; }
    }
    let as9 = ((a.nums_meta >> 7) & 511) as usize;
    let bs9 = ((b.nums_meta >> 7) & 511) as usize;
    let ai = if as9 < 511 { as9 } else { version_stem(sa) };
    let bi = if bs9 < 511 { bs9 } else { version_stem(sb) };
    let ord = version_order(sa, ai, sb, bi);
    if rev { ord.reverse() } else { ord }
}

#[inline(always)]
fn cmp_ver_rec(
    lines: &[&[u8]],
    a: VerRec,
    b: VerRec,
    ks: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    rev: bool,
    stable: bool,
    line_rev: bool,
) -> Ordering {
    let ord = cmp_ver_only(lines, a, b, ks, delim, ignore_blanks, rev);
    if ord != Ordering::Equal {
        return ord;
    }
    if stable {
        a.idx.cmp(&b.idx)
    } else if line_rev {
        lines[b.idx as usize].cmp(lines[a.idx as usize])
    } else {
        lines[a.idx as usize].cmp(lines[b.idx as usize])
    }
}

#[allow(clippy::too_many_arguments)]
fn par_sort_ver(
    lines: &[&[u8]],
    src: &mut [VerRec],
    tmp: &mut [VerRec],
    depth: u8,
    ks: Option<&KeySpec>,
    delim: Option<u8>,
    ignore_blanks: bool,
    rev: bool,
    stable: bool,
    line_rev: bool,
) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_unstable_by(|&a, &b| cmp_ver_rec(lines, a, b, ks, delim, ignore_blanks, rev, stable, line_rev));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_ver(lines, sb, tb, depth - 1, ks, delim, ignore_blanks, rev, stable, line_rev));
        par_sort_ver(lines, sa, ta, depth - 1, ks, delim, ignore_blanks, rev, stable, line_rev);
        let _ = h.join();
    });
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < sa.len() && j < sb.len() {
        if cmp_ver_rec(lines, sa[i], sb[j], ks, delim, ignore_blanks, rev, stable, line_rev) != Ordering::Greater {
            tmp[k] = sa[i];
            i += 1;
        } else {
            tmp[k] = sb[j];
            j += 1;
        }
        k += 1;
    }
    let ra = sa.len() - i;
    if ra > 0 { tmp[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
    let rb = sb.len() - j;
    if rb > 0 { tmp[k..k + rb].copy_from_slice(&sb[j..]); }
    src.copy_from_slice(tmp);
}

fn par_sort_idx(src: &mut [usize], tmp: &mut [usize], depth: u8, cmp: &(dyn Fn(usize, usize) -> Ordering + Sync)) {
    if depth == 0 || src.len() < 32_768 {
        src.sort_by(|&a, &b| cmp(a, b));
        return;
    }
    let mid = src.len() / 2;
    let (sa, sb) = src.split_at_mut(mid);
    let (ta, tb) = tmp.split_at_mut(mid);
    std::thread::scope(|s| {
        let h = s.spawn(|| par_sort_idx(sb, tb, depth - 1, cmp));
        par_sort_idx(sa, ta, depth - 1, cmp);
        let _ = h.join();
    });
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < sa.len() && j < sb.len() {
        if cmp(sa[i], sb[j]) != Ordering::Greater {
            tmp[k] = sa[i];
            i += 1;
        } else {
            tmp[k] = sb[j];
            j += 1;
        }
        k += 1;
    }
    let ra = sa.len() - i;
    if ra > 0 { tmp[k..k + ra].copy_from_slice(&sa[i..]); k += ra; }
    let rb = sb.len() - j;
    if rb > 0 { tmp[k..k + rb].copy_from_slice(&sb[j..]); }
    src.copy_from_slice(tmp);
}

fn write_sort_out(out_file: Option<String>, io: &Io, cwd: &Path, f: &mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>) -> i32 {
    if let Some(of) = out_file {
        if let Some(fd) = dev_out_fd(&of) {
            let out_fd = match io.fds[fd].as_deref() { Some(fh) => fh, None => return 1 };
            let mut bw = BufWriter::with_capacity(256 * 1024, out_fd);
            return finish_w(f(&mut bw), 0);
        }
        let p = path::resolve(cwd, &of);
        match crate::umask::open_create(&p, OpenOptions::new().write(true).create(true).truncate(true)) {
            Ok(fh) => {
                let mut bw = BufWriter::with_capacity(256 * 1024, &fh);
                if let Err(e) = f(&mut bw) {
                    crate::applets::err_io(io, "sort", &of, &e);
                    return 2;
                }
                0
            }
            Err(e) => {
                io.errf(format_args!("sort: open failed: {}: {}\n", of, io_err(&e)));
                2
            }
        }
    } else {
        let out_fd = match io.fds[1].as_deref() { Some(fh) => fh, None => return 1 };
        let mut bw = BufWriter::with_capacity(256 * 1024, out_fd);
        finish_w(f(&mut bw), 0)
    }
}

#[inline(never)]
pub fn sort_with_ctx(args: &[String], io: &Io, cwd: &Path, ctx: Option<&str>) -> i32 {
    sort_limit_with_ctx(args, None, io, cwd, ctx)
}

pub fn sort_limit_with_ctx(args: &[String], limit: Option<usize>, io: &Io, cwd: &Path, ctx: Option<&str>) -> i32 {
    let num_loc = parse_sort_num_loc(ctx);
    let mut gflags = SortFlags::default();
    let mut keys: Vec<KeySpec> = Vec::new();
    let mut delim: Option<u8> = None;
    let mut unique = false;
    let mut stable = false;
    let mut check = false;
    let mut check_quiet = false;
    let mut merge = false;
    let mut workers = usize::MAX;
    let mut buffer = None;
    let mut temp_dir = None;
    let mut zero = false;
    let mut out_file: Option<String> = None;
    let mut files0_from: Option<String> = None;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--reverse" { gflags.reverse = true; }
            else if a == "--numeric-sort" { gflags.numeric = true; }
            else if a == "--general-numeric-sort" { gflags.general_num = true; }
            else if a == "--human-numeric-sort" { gflags.human_num = true; }
            else if a == "--month-sort" { gflags.month = true; }
            else if a == "--random-sort" { gflags.random = true; }
            else if a == "--version-sort" { gflags.version = true; }
            else if a == "--ignore-case" { gflags.ignore_case = true; }
            else if a == "--ignore-leading-blanks" { gflags.ignore_blanks = true; }
            else if a == "--dictionary-order" { gflags.dict_order = true; }
            else if a == "--ignore-nonprinting" { gflags.ignore_nonprinting = true; }
            else if a == "--unique" { unique = true; }
            else if a == "--stable" { stable = true; }
            else if a == "--check" || a == "--check=diagnose-first" { check = true; }
            else if a == "--check=quiet" || a == "--check=silent" { check = true; check_quiet = true; }
            else if let Some(v) = a.strip_prefix("--check=") {
                crate::applets::err_arg_for(io, "sort", &(v), "--check");
                return 2;
            }
            else if a == "--zero-terminated" { zero = true; }
            else if a == "--merge" { merge = true; }
            else if a == "--files0-from" {
                i += 1;
                match args.get(i) {
                    Some(v) => files0_from = Some(v.clone()),
                    None => { io.err("sort: option '--files0-from' requires an argument\n"); return 2; }
                }
            }
            else if let Some(v) = a.strip_prefix("--files0-from=") { files0_from = Some(v.to_string()); }
            else if a == "--output" {
                i += 1;
                match args.get(i) {
                    Some(v) => out_file = Some(v.clone()),
                    None => { io.err("sort: option '--output' requires an argument\n"); return 2; }
                }
            }
            else if let Some(v) = a.strip_prefix("--output=") { out_file = Some(v.to_string()); }
            else if a == "--key" {
                i += 1;
                if let Some(k) = args.get(i).and_then(|v| parse_key(v)) { keys.push(k); }
                else { io.err("sort: invalid key\n"); return 2; }
            } else if let Some(v) = a.strip_prefix("--key=") {
                if let Some(k) = parse_key(v) { keys.push(k); }
                else { crate::applets::err_val(io, "sort", "invalid key", &(v)); return 2; }
            } else if a == "--field-separator" {
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("sort: option '--field-separator' requires an argument\n"); return 2; };
                if v == "\\0" { delim = Some(0); }
                else if v.len() == 1 { delim = Some(v.as_bytes()[0]); }
                else if v.is_empty() { io.err("sort: empty tab\n"); return 2; }
                else { io.errf(format_args!("sort: multi-character tab '{}'\n", v)); return 2; }
            } else if let Some(v) = a.strip_prefix("--field-separator=") {
                if v == "\\0" { delim = Some(0); }
                else if v.len() == 1 { delim = Some(v.as_bytes()[0]); }
                else if v.is_empty() { io.err("sort: empty tab\n"); return 2; }
                else { io.errf(format_args!("sort: multi-character tab '{}'\n", v)); return 2; }
            } else if let Some(long) = a.strip_prefix("--") {
                let (option, inline) = long.split_once('=').map_or((long, None), |(k,v)| (k, Some(v)));
                if !matches!(option, "buffer-size" | "parallel" | "temporary-directory") {
                    crate::applets::err_unrec_opt(io, "sort", a);
                    return 2;
                }
                let value = inline.or_else(|| { i += 1; args.get(i).map(String::as_str) }).unwrap_or("");
                match option {
                    "parallel" => {
                        let Some(n) = value.parse::<usize>().ok().filter(|&n| n > 0) else {
                            crate::applets::err_arg_for(io, "sort", value, "--parallel");
                            return 2;
                        };
                        workers = n;
                    }
                    "buffer-size" => {
                        let Some(size) = spill::size(value) else {
                            crate::applets::err_arg_for(io, "sort", value, "--buffer-size");
                            return 2;
                        };
                        buffer = Some(size);
                    }
                    _ => temp_dir = Some(value),
                }
            } else {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'r' => gflags.reverse = true,
                        b'n' => gflags.numeric = true,
                        b'g' => gflags.general_num = true,
                        b'h' => gflags.human_num = true,
                        b'M' => gflags.month = true,
                        b'R' => gflags.random = true,
                        b'V' => gflags.version = true,
                        b'f' => gflags.ignore_case = true,
                        b'b' => gflags.ignore_blanks = true,
                        b'd' => gflags.dict_order = true,
                        b'u' => unique = true,
                        b's' => stable = true,
                        b'c' => check = true,
                        b'C' => { check = true; check_quiet = true; }
                        b'z' => zero = true,
                        b'm' => merge = true,
                        b'i' => gflags.ignore_nonprinting = true,
                        b'k' => {
                            let v = if k + 1 < bs.len() { &a[k + 1..] } else { i += 1; args.get(i).map(|s| s.as_str()).unwrap_or("") };
                            match parse_key(v) {
                                Some(ks) => keys.push(ks),
                                None => { crate::applets::err_val(io, "sort", "invalid key", &(v)); return 2; }
                            }
                            break;
                        }
                        b't' => {
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("sort: option requires an argument -- 't'\n"); return 2; };
                            if v == "\\0" { delim = Some(0); }
                            else if v.len() == 1 { delim = Some(v.as_bytes()[0]); }
                            else if v.is_empty() { io.err("sort: empty tab\n"); return 2; }
                            else { io.errf(format_args!("sort: multi-character tab '{}'\n", v)); return 2; }
                            break;
                        }
                        b'o' => {
                            let v = if k + 1 < bs.len() {
                                Some(a[k + 1..].to_string())
                            } else {
                                i += 1;
                                args.get(i).cloned()
                            };
                            match v {
                                Some(v) => out_file = Some(v),
                                None => { io.err("sort: option requires an argument -- 'o'\n"); return 2; }
                            }
                            break;
                        }
                        b'S' | b'T' => {
                            let value = if k + 1 < bs.len() { &a[k + 1..] }
                                else { i += 1; args.get(i).map_or("", String::as_str) };
                            if bs[k] == b'S' {
                                let Some(size) = spill::size(value) else {
                                    crate::applets::err_arg_for(io, "sort", value, "-S");
                                    return 2;
                                };
                                buffer = Some(size);
                            } else {
                                temp_dir = Some(value);
                            }
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "sort", c as char); return 2; }
                    }
                    k += 1;
                }
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if let Some(ref f0) = files0_from {
        if !files.is_empty() {
            io.errf(format_args!("sort: extra operand '{}'\nfile operands cannot be combined with --files0-from\n", files[0]));
            return 2;
        }
        let raw = match read_all_input(f0, io, cwd, "sort") {
            Ok(b) => b,
            Err(()) => return 2,
        };
        let slice = raw.strip_suffix(b"\0").unwrap_or(&raw);
        if !slice.is_empty() {
            for (idx, part) in slice.split(|&b| b == 0).enumerate() {
                if part.is_empty() {
                    io.errf(format_args!("sort: {}:{}: invalid zero-length file name\n", f0, idx + 1));
                    return 2;
                }
                files.push(String::from_utf8_lossy(part).into_owned());
            }
        }
    }
    if check && files.len() > 1 {
        io.errf(format_args!("sort: extra operand '{}' not allowed with -c\n", files[1]));
        return 2;
    }
    if files.is_empty() && files0_from.is_none() { files.push("-".into()); }
    let sep = if zero { 0u8 } else { b'\n' };

    stable |= unique;

    let rand_seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
        ^ ((std::process::id() as u64) << 32)
        ^ (&keys as *const Vec<KeySpec> as u64);

    let last_rev = gflags.reverse;
    let cmp_keys = |a: &[u8], b: &[u8]| -> Ordering {
        if keys.is_empty() {
            PreKey::build(a, &gflags, rand_seed, num_loc).cmp_with(&PreKey::build(b, &gflags, rand_seed, num_loc), gflags.reverse, num_loc)
        } else {
            for ks in &keys {
                let fl = if ks.has_own_flags { &ks.flags } else { &gflags };
                let ka = extract_key(a, ks, delim, fl.ignore_blanks);
                let kb = extract_key(b, ks, delim, fl.ignore_blanks);
                let ord = PreKey::build(ka, fl, rand_seed, num_loc).cmp_with(&PreKey::build(kb, fl, rand_seed, num_loc), fl.reverse, num_loc);
                if ord != Ordering::Equal { return ord; }
            }
            Ordering::Equal
        }
    };
    let cmp_full = |a: &[u8], b: &[u8]| -> Ordering {
        let ord = cmp_keys(a, b);
        if ord != Ordering::Equal || stable {
            ord
        } else {
            let lr = a.cmp(b);
            if last_rev { lr.reverse() } else { lr }
        }
    };
    if temp_dir == Some("") {
        io.err("sort: missing temporary directory\n");
        return 2;
    }
    if buffer.is_some() || temp_dir.is_some() {
        let dir = temp_dir.map_or_else(std::env::temp_dir, |p| path::resolve(cwd, p));
        let opts = spill::Settings {
            sep, merge, unique, check, check_quiet,
            dir, target: buffer.unwrap_or(8 * 1024 * 1024),
        };
        return spill::run(&opts, &files, out_file, io, cwd, &cmp_full);
    }
    // Empty --files0-from still needs to create or truncate -o, without
    // falling through into the single-buffer optimization.
    if files.is_empty() {
        if check { return 0; }
        return write_sort_out(out_file, io, cwd, &mut |w| w.flush());
    }
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get()).min(workers);
    let mut bufs: Vec<Vec<u8>> = Vec::with_capacity(files.len());
    for f in &files {
        match read_all_input(f, io, cwd, "sort") {
            Ok(b) => bufs.push(b),
            Err(()) => return 2,
        }
    }
    let plain_bytes = keys.is_empty()
        && !gflags.numeric && !gflags.general_num && !gflags.human_num
        && !gflags.month && !gflags.random && !gflags.version
        && !gflags.ignore_case && !gflags.dict_order && !gflags.ignore_blanks
        && !gflags.ignore_nonprinting;
    let plain_fold = keys.is_empty()
        && gflags.ignore_case
        && !gflags.numeric && !gflags.general_num && !gflags.human_num
        && !gflags.month && !gflags.random && !gflags.version
        && !gflags.dict_order && !gflags.ignore_blanks && !gflags.ignore_nonprinting;
    let eff_limit = if out_file.is_some() || check || zero { None } else { limit };

    // Whole-line `sort -f` fast path: 24-byte FoldRec with 16-byte inline SWAR prefix and
    // direct buffer offsets (skips allocating `lines: Vec<&[u8]>` and double-copy batching).
    if plain_fold && !merge && !check {
        let total: usize = bufs.iter().map(|b| b.len() + 1).sum();
        if total <= u32::MAX as usize {
            if bufs.len() > 1 {
                let mut combined = Vec::with_capacity(total);
                for b in &bufs {
                    if !b.is_empty() {
                        combined.extend_from_slice(b);
                        if b.last() != Some(&sep) {
                            combined.push(sep);
                        }
                    }
                }
                bufs.clear();
                bufs.push(combined);
            }
            let data = &bufs[0];
            let fold_stable = stable | unique;
            let mut recs = if data.is_empty() {
                Vec::new()
            } else {
                let cap = (data.len() / 32).clamp(16, 1 << 20);
                let mut v = Vec::with_capacity(cap);
                let mut start = 0usize;
                for pos in memchr::memchr_iter(sep, data) {
                    v.push(make_fold_rec(data, start, pos - start));
                    start = pos + 1;
                }
                if start < data.len() {
                    v.push(make_fold_rec(data, start, data.len() - start));
                }
                let depth = if v.len() >= 262_144 && avail >= 8 { 3 }
                    else if v.len() >= 65_536 && avail >= 4 { 2 }
                    else if v.len() >= 32_768 && avail >= 2 { 1 }
                    else { 0 };
                if depth == 0 {
                    par_sort_fold(data, &mut v, &mut [], 0, gflags.reverse, fold_stable);
                } else {
                    let mut tmp = vec![FoldRec { p0: 0, p1: 0, off: 0, len: 0 }; v.len()];
                    par_sort_fold(data, &mut v, &mut tmp, depth, gflags.reverse, fold_stable);
                }
                if unique {
                    v.dedup_by(|a, b| cmp_fold_only(data, *a, *b) == Ordering::Equal);
                }
                if let Some(k) = eff_limit {
                    v.truncate(k);
                }
                v
            };
            let _ = &mut recs;
            return write_sort_out(out_file, io, cwd, &mut |w| {
                for r in &recs {
                    let off = r.off as usize;
                    let end = off + r.len as usize;
                    if end < data.len() && data[end] == sep {
                        w.write_all(&data[off..=end])?;
                    } else {
                        w.write_all(&data[off..end])?;
                        w.write_all(&[sep])?;
                    }
                }
                w.flush()
            });
        }
    }

    // Plain-bytes fast path: pack 8-byte prefix + (off, len) into 16 bytes directly from
    // memchr, with streaming top-K heap (for `sort | head`) and parallel sort/merge.
    if plain_bytes && !merge && !check {
        let total: usize = bufs.iter().map(|b| b.len() + 1).sum();
        if total <= u32::MAX as usize {
            if bufs.len() > 1 {
                let mut combined = Vec::with_capacity(total);
                for b in &bufs {
                    if !b.is_empty() {
                        combined.extend_from_slice(b);
                        if b.last() != Some(&sep) {
                            combined.push(sep);
                        }
                    }
                }
                bufs.clear();
                bufs.push(combined);
            }
            let data = &bufs[0];
            let top_k = eff_limit.filter(|&k| !unique && k <= 128);
            let recs = if data.is_empty() || top_k == Some(0) {
                Vec::new()
            } else {
                let cap = top_k.unwrap_or_else(|| (data.len() / 32).clamp(16, 1 << 20));
                let mut v = Vec::with_capacity(cap);
                let mut start = 0usize;
                for pos in memchr::memchr_iter(sep, data) {
                    let r = make_plain_rec(data, start, pos - start);
                    if let Some(k) = top_k { topk_push(data, &mut v, k, r, gflags.reverse); } else { v.push(r); }
                    start = pos + 1;
                }
                if start < data.len() {
                    let r = make_plain_rec(data, start, data.len() - start);
                    if let Some(k) = top_k { topk_push(data, &mut v, k, r, gflags.reverse); } else { v.push(r); }
                }
                if top_k.is_some() {
                    par_sort_plain(data, &mut v, &mut [], 0, gflags.reverse);
                } else {
                    sort_plain_records(data, &mut v, gflags.reverse, eff_limit, unique, avail);
                }
                v
            };
            return write_sort_out(out_file, io, cwd, &mut |w| {
                for r in &recs {
                    let off = r.off as usize;
                    let end = off + r.len as usize;
                    if end < data.len() && data[end] == sep {
                        w.write_all(&data[off..=end])?;
                    } else {
                        w.write_all(&data[off..end])?;
                        w.write_all(&[sep])?;
                    }
                }
                w.flush()
            });
        }
    }

    // Merge builds its own runs. Avoid splitting every file twice.
    let mut lines = Vec::new();
    if !merge || check {
        for b in &bufs {
            if lines.is_empty() { lines = split_records(b, sep); }
            else { lines.extend(split_records(b, sep)); }
        }
    }
    // Check mode (-c / -C) uses the same tie-break as sorting and merging.
    if check {
        if plain_bytes {
            let rev = gflags.reverse;
            for idx in 1..lines.len() {
                let ord = if rev { lines[idx].cmp(lines[idx - 1]) } else { lines[idx - 1].cmp(lines[idx]) };
                let bad = if unique { ord != Ordering::Less } else { ord == Ordering::Greater };
                if bad {
                    if !check_quiet {
                        io.errf(format_args!("sort: disorder at line {}\n", idx + 1));
                    }
                    return 1;
                }
            }
            return 0;
        }
        for idx in 1..lines.len() {
            let ord = cmp_full(lines[idx - 1], lines[idx]);
            let bad = if unique { ord != Ordering::Less } else { ord == Ordering::Greater };
            if bad {
                if !check_quiet {
                    io.errf(format_args!("sort: disorder at line {}\n", idx + 1));
                }
                return 1;
            }
        }
        return 0;
    }

    if merge {
        // GNU sort -m: O(N log k) binary min-heap k-way merge streaming directly to output.
        let runs: Vec<Vec<&[u8]>> = bufs.iter().map(|b| split_records(b, sep)).collect();
        if plain_bytes {
            let rev = gflags.reverse;
            if runs.len() == 2 {
                let ra = &runs[0];
                let rb = &runs[1];
                return write_sort_out(out_file, io, cwd, &mut |w| {
                    let mut batch = Vec::with_capacity(64 * 1024 + 256);
                    let mut emitted = 0usize;
                    let mut prev: Option<&[u8]> = None;
                    let (mut ia, mut ib) = (0usize, 0usize);
                    while ia < ra.len() || ib < rb.len() {
                        if eff_limit.is_some_and(|k| emitted >= k) { break; }
                        let line = if ia < ra.len() && ib < rb.len() {
                            let ord = if rev { rb[ib].cmp(ra[ia]) } else { ra[ia].cmp(rb[ib]) };
                            if ord != Ordering::Greater {
                                let l = ra[ia]; ia += 1; l
                            } else {
                                let l = rb[ib]; ib += 1; l
                            }
                        } else if ia < ra.len() {
                            let l = ra[ia]; ia += 1; l
                        } else {
                            let l = rb[ib]; ib += 1; l
                        };
                        if unique && prev.is_some_and(|p| p == line) {
                            continue;
                        }
                        prev = Some(line);
                        batch.extend_from_slice(line);
                        batch.push(sep);
                        emitted += 1;
                        if batch.len() >= 64 * 1024 {
                            w.write_all(&batch)?;
                            batch.clear();
                        }
                    }
                    if !batch.is_empty() { w.write_all(&batch)?; }
                    w.flush()
                });
            }
            let mut pos = vec![0usize; runs.len()];
            let mut heap: Vec<usize> = (0..runs.len()).filter(|&r| !runs[r].is_empty()).collect();
            let heap_lt = |a: usize, b: usize, pos: &[usize]| -> bool {
                let ord = if rev {
                    runs[b][pos[b]].cmp(runs[a][pos[a]])
                } else {
                    runs[a][pos[a]].cmp(runs[b][pos[b]])
                };
                match ord {
                    Ordering::Less => true,
                    Ordering::Equal => a < b,
                    Ordering::Greater => false,
                }
            };
            let sift_down = |heap: &mut [usize], mut i: usize, pos: &[usize]| {
                let n = heap.len();
                loop {
                    let l = (i << 1) + 1;
                    if l >= n { break; }
                    let r = l + 1;
                    let sm = if r < n && heap_lt(heap[r], heap[l], pos) { r } else { l };
                    if heap_lt(heap[sm], heap[i], pos) {
                        heap.swap(i, sm);
                        i = sm;
                    } else {
                        break;
                    }
                }
            };
            for i in (0..heap.len() / 2).rev() {
                sift_down(&mut heap, i, &pos);
            }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                let mut emitted = 0usize;
                let mut prev: Option<&[u8]> = None;
                while !heap.is_empty() {
                    if eff_limit.is_some_and(|k| emitted >= k) { break; }
                    let r = heap[0];
                    let line = runs[r][pos[r]];
                    pos[r] += 1;
                    if pos[r] < runs[r].len() {
                        sift_down(&mut heap, 0, &pos);
                    } else {
                        let last = heap.pop().unwrap();
                        if !heap.is_empty() {
                            heap[0] = last;
                            sift_down(&mut heap, 0, &pos);
                        }
                    }
                    if unique && prev.is_some_and(|p| p == line) {
                        continue;
                    }
                    prev = Some(line);
                    batch.extend_from_slice(line);
                    batch.push(sep);
                    emitted += 1;
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        }
        let mut pos = vec![0usize; runs.len()];
        let mut heap: Vec<usize> = (0..runs.len()).filter(|&r| !runs[r].is_empty()).collect();
        let heap_lt = |a: usize, b: usize, pos: &[usize]| -> bool {
            match cmp_full(runs[a][pos[a]], runs[b][pos[b]]) {
                Ordering::Less => true,
                Ordering::Equal => a < b,
                Ordering::Greater => false,
            }
        };
        let sift_down = |heap: &mut [usize], mut i: usize, pos: &[usize]| {
            let n = heap.len();
            loop {
                let l = (i << 1) + 1;
                if l >= n { break; }
                let r = l + 1;
                let sm = if r < n && heap_lt(heap[r], heap[l], pos) { r } else { l };
                if heap_lt(heap[sm], heap[i], pos) {
                    heap.swap(i, sm);
                    i = sm;
                } else {
                    break;
                }
            }
        };
        for i in (0..heap.len() / 2).rev() {
            sift_down(&mut heap, i, &pos);
        }
        return write_sort_out(out_file, io, cwd, &mut |w| {
            let mut batch = Vec::with_capacity(64 * 1024 + 256);
            let mut emitted = 0usize;
            let mut prev: Option<&[u8]> = None;
            while !heap.is_empty() {
                if eff_limit.is_some_and(|k| emitted >= k) { break; }
                let r = heap[0];
                let line = runs[r][pos[r]];
                pos[r] += 1;
                if pos[r] < runs[r].len() {
                    sift_down(&mut heap, 0, &pos);
                } else {
                    let last = heap.pop().unwrap();
                    if !heap.is_empty() {
                        heap[0] = last;
                        sift_down(&mut heap, 0, &pos);
                    }
                }
                if unique {
                    if let Some(p) = prev {
                        if cmp_keys(p, line) == Ordering::Equal {
                            continue;
                        }
                    }
                }
                prev = Some(line);
                batch.extend_from_slice(line);
                batch.push(sep);
                emitted += 1;
                if batch.len() >= 64 * 1024 {
                    w.write_all(&batch)?;
                    batch.clear();
                }
            }
            if !batch.is_empty() { w.write_all(&batch)?; }
            w.flush()
        });
    } else {
        let width = keys.len().max(1);
        let single = keys.first().filter(|k| k.has_own_flags).map_or(&gflags, |k| &k.flags);
        let par_depth = |n: usize| -> u8 {
            if n >= 262_144 && avail >= 8 { 3 }
            else if n >= 65_536 && avail >= 4 { 2 }
            else if n >= 32_768 && avail >= 2 { 1 }
            else { 0 }
        };
        if width == 1 && single.numeric && lines.len() <= u32::MAX as usize {
            let depth = par_depth(lines.len());
            let ks_ref = keys.first();
            let simple_delim_f: Option<(u8, usize)> = ks_ref.and_then(|k| {
                delim.filter(|_| {
                    k.start_char <= 1 && k.end_char == 0 && k.end_field == Some(k.start_field)
                }).map(|d| (d, k.start_field.saturating_sub(1)))
            });
            let mut all_exact = true;
            let mut recs: Vec<(u64, u32)> = if depth > 0 && lines.len() >= 65_536 {
                let mut v = vec![(0u64, 0u32); lines.len()];
                let nt = (1usize << depth).min(avail);
                let chunk = lines.len().div_ceil(nt);
                let exact_flag = std::sync::atomic::AtomicBool::new(true);
                let ignore_blanks = single.ignore_blanks;
                let rev = single.reverse;
                std::thread::scope(|s| {
                    for (ci, rec_chunk) in v.chunks_mut(chunk).enumerate() {
                        let base = ci * chunk;
                        let line_chunk = &lines[base..base + rec_chunk.len()];
                        let exact_ref = &exact_flag;
                        s.spawn(move || {
                            let mut local_exact = true;
                            if let Some((d, fidx)) = simple_delim_f {
                                for (j, &line) in line_chunk.iter().enumerate() {
                                    let (val, ex) = leading_num_exact(extract_one_delim_field(line, d, fidx), num_loc);
                                    local_exact &= ex;
                                    rec_chunk[j] = (f64_sort_key(val, rev), (base + j) as u32);
                                }
                            } else if let Some(k) = ks_ref {
                                for (j, &line) in line_chunk.iter().enumerate() {
                                    let (val, ex) = leading_num_exact(extract_key(line, k, delim, ignore_blanks), num_loc);
                                    local_exact &= ex;
                                    rec_chunk[j] = (f64_sort_key(val, rev), (base + j) as u32);
                                }
                            } else {
                                for (j, &line) in line_chunk.iter().enumerate() {
                                    let (val, ex) = leading_num_exact(line, num_loc);
                                    local_exact &= ex;
                                    rec_chunk[j] = (f64_sort_key(val, rev), (base + j) as u32);
                                }
                            }
                            if !local_exact {
                                exact_ref.store(false, std::sync::atomic::Ordering::Relaxed);
                            }
                        });
                    }
                });
                all_exact = exact_flag.load(std::sync::atomic::Ordering::Relaxed);
                v
            } else {
                let mut v = Vec::with_capacity(lines.len());
                if let Some((d, fidx)) = simple_delim_f {
                    for (idx, &line) in lines.iter().enumerate() {
                        let (val, ex) = leading_num_exact(extract_one_delim_field(line, d, fidx), num_loc);
                        all_exact &= ex;
                        v.push((f64_sort_key(val, single.reverse), idx as u32));
                    }
                } else if let Some(k) = ks_ref {
                    for (idx, &line) in lines.iter().enumerate() {
                        let (val, ex) = leading_num_exact(extract_key(line, k, delim, single.ignore_blanks), num_loc);
                        all_exact &= ex;
                        v.push((f64_sort_key(val, single.reverse), idx as u32));
                    }
                } else {
                    for (idx, &line) in lines.iter().enumerate() {
                        let (val, ex) = leading_num_exact(line, num_loc);
                        all_exact &= ex;
                        v.push((f64_sort_key(val, single.reverse), idx as u32));
                    }
                }
                v
            };
            if depth == 0 {
                par_sort_num(&lines, &mut recs, &mut [], 0, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse, all_exact, num_loc);
            } else {
                let mut tmp = vec![(0u64, 0u32); recs.len()];
                par_sort_num(&lines, &mut recs, &mut tmp, depth, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse, all_exact, num_loc);
            }
            if unique {
                if all_exact {
                    recs.dedup_by(|a, b| a.0 == b.0);
                } else {
                    recs.dedup_by(|a, b| a.0 == b.0 && cmp_num_key(&lines, a.1, b.1, ks_ref, delim, single.ignore_blanks, num_loc) == Ordering::Equal);
                }
            }
            if let Some(k) = eff_limit { recs.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for &(_, idx) in &recs {
                    batch.extend_from_slice(lines[idx as usize]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        } else if width == 1
            && !single.numeric
            && !single.general_num
            && !single.human_num
            && !single.month
            && !single.random
            && !single.version
            && !single.dict_order
            && !single.ignore_nonprinting
            && lines.len() <= u32::MAX as usize
        {
            // Zero-alloc compact 16-byte KeyRec parallel sort for `-f`, `-b`, and single `-k` byte/folded keys.
            let fold = single.ignore_case;
            let ks_ref = keys.first();
            let simple_delim_f: Option<(u8, usize)> = ks_ref.and_then(|k| {
                delim.filter(|_| {
                    k.start_char <= 1 && k.end_char == 0 && k.end_field == Some(k.start_field)
                }).map(|d| (d, k.start_field.saturating_sub(1)))
            });
            let depth = par_depth(lines.len());
            let mut recs: Vec<KeyRec> = if depth > 0 && lines.len() >= 65_536 {
                let mut v = vec![KeyRec { prefix: 0, idx: 0, k_off: 0, k_len: 0 }; lines.len()];
                let nt = (1usize << depth).min(avail);
                let chunk = lines.len().div_ceil(nt);
                let ignore_blanks = single.ignore_blanks;
                std::thread::scope(|s| {
                    for (ci, rec_chunk) in v.chunks_mut(chunk).enumerate() {
                        let base = ci * chunk;
                        let line_chunk = &lines[base..base + rec_chunk.len()];
                        s.spawn(move || {
                            for (j, &line) in line_chunk.iter().enumerate() {
                                let kslice = if let Some((d, fidx)) = simple_delim_f {
                                    let mut fs = extract_one_delim_field(line, d, fidx);
                                    if ignore_blanks {
                                        while fs.first().is_some_and(|c| *c == b' ' || *c == b'\t') { fs = &fs[1..]; }
                                    }
                                    fs
                                } else if let Some(k) = ks_ref {
                                    extract_key(line, k, delim, ignore_blanks)
                                } else {
                                    let mut ls = line;
                                    if ignore_blanks {
                                        while ls.first().is_some_and(|c| *c == b' ' || *c == b'\t') { ls = &ls[1..]; }
                                    }
                                    ls
                                };
                                rec_chunk[j] = make_key_rec(line, kslice, (base + j) as u32, fold);
                            }
                        });
                    }
                });
                v
            } else {
                let mut v = Vec::with_capacity(lines.len());
                for (idx, &line) in lines.iter().enumerate() {
                    let kslice = if let Some((d, fidx)) = simple_delim_f {
                        let mut fs = extract_one_delim_field(line, d, fidx);
                        if single.ignore_blanks {
                            while fs.first().is_some_and(|c| *c == b' ' || *c == b'\t') { fs = &fs[1..]; }
                        }
                        fs
                    } else if let Some(k) = ks_ref {
                        extract_key(line, k, delim, single.ignore_blanks)
                    } else {
                        let mut ls = line;
                        if single.ignore_blanks {
                            while ls.first().is_some_and(|c| *c == b' ' || *c == b'\t') { ls = &ls[1..]; }
                        }
                        ls
                    };
                    v.push(make_key_rec(line, kslice, idx as u32, fold));
                }
                v
            };
            if depth == 0 {
                par_sort_key(&lines, &mut recs, &mut [], 0, ks_ref, delim, single.ignore_blanks, fold, single.reverse, stable, gflags.reverse);
            } else {
                let mut tmp = vec![KeyRec { prefix: 0, idx: 0, k_off: 0, k_len: 0 }; recs.len()];
                par_sort_key(&lines, &mut recs, &mut tmp, depth, ks_ref, delim, single.ignore_blanks, fold, single.reverse, stable, gflags.reverse);
            }
            if unique {
                recs.dedup_by(|a, b| cmp_key_only(&lines, *a, *b, ks_ref, delim, single.ignore_blanks, fold) == Ordering::Equal);
            }
            if let Some(k) = eff_limit { recs.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for r in &recs {
                    batch.extend_from_slice(lines[r.idx as usize]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        } else if width == 1 && single.version && lines.len() <= u32::MAX as usize {
            // Compact 16-byte VerRec parallel sort for `-V` (caches <=4B prefix + 3 packed u16 version ints).
            let ks_ref = keys.first();
            let depth = par_depth(lines.len());
            let mut recs: Vec<VerRec> = if depth > 0 && lines.len() >= 131_072 {
                let mut v = vec![VerRec { nums_meta: 0, prefix: 0, idx: 0 }; lines.len()];
                let nt = (1usize << depth).min(avail);
                let chunk = lines.len().div_ceil(nt);
                std::thread::scope(|s| {
                    for (ci, rec_chunk) in v.chunks_mut(chunk).enumerate() {
                        let base = ci * chunk;
                        let line_chunk = &lines[base..base + rec_chunk.len()];
                        let ignore_blanks = single.ignore_blanks;
                        s.spawn(move || {
                            for (j, &line) in line_chunk.iter().enumerate() {
                                let mut kslice = match ks_ref {
                                    Some(k) => extract_key(line, k, delim, ignore_blanks),
                                    None => line,
                                };
                                if ignore_blanks {
                                    while kslice.first().is_some_and(|c| *c == b' ' || *c == b'\t') { kslice = &kslice[1..]; }
                                }
                                rec_chunk[j] = make_ver_rec(kslice, (base + j) as u32);
                            }
                        });
                    }
                });
                v
            } else {
                let mut v = Vec::with_capacity(lines.len());
                for (idx, &line) in lines.iter().enumerate() {
                    let mut kslice = match ks_ref {
                        Some(k) => extract_key(line, k, delim, single.ignore_blanks),
                        None => line,
                    };
                    if single.ignore_blanks {
                        while kslice.first().is_some_and(|c| *c == b' ' || *c == b'\t') { kslice = &kslice[1..]; }
                    }
                    v.push(make_ver_rec(kslice, idx as u32));
                }
                v
            };
            if depth == 0 {
                par_sort_ver(&lines, &mut recs, &mut [], 0, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse);
            } else {
                let mut tmp = vec![VerRec { nums_meta: 0, prefix: 0, idx: 0 }; recs.len()];
                par_sort_ver(&lines, &mut recs, &mut tmp, depth, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse);
            }
            if unique {
                recs.dedup_by(|a, b| cmp_ver_only(&lines, *a, *b, ks_ref, delim, single.ignore_blanks, single.reverse) == Ordering::Equal);
            }
            if let Some(k) = eff_limit { recs.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for r in &recs {
                    batch.extend_from_slice(lines[r.idx as usize]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        } else if width == 1 && single.human_num && lines.len() <= u32::MAX as usize {
            // Compact 16-byte HumRec parallel sort for `-h` (single-pass extraction + zero-gather output).
            let ks_ref = keys.first();
            let simple_delim_f: Option<(u8, usize)> = ks_ref.and_then(|k| {
                delim.filter(|_| {
                    k.start_char <= 1 && k.end_char == 0 && k.end_field == Some(k.start_field)
                }).map(|d| (d, k.start_field.saturating_sub(1)))
            });
            let depth = par_depth(lines.len());
            let mut all_exact = true;
            let mut recs: Vec<HumRec> = if depth > 0 && lines.len() >= 262_144 {
                let mut v = vec![HumRec { val_bits: 0, idx: 0, tag: 0 }; lines.len()];
                let nt = (1usize << depth).min(avail);
                let chunk = lines.len().div_ceil(nt);
                let exact_flag = std::sync::atomic::AtomicBool::new(true);
                let rev = single.reverse;
                let ignore_blanks = single.ignore_blanks;
                std::thread::scope(|s| {
                    for (ci, rec_chunk) in v.chunks_mut(chunk).enumerate() {
                        let base = ci * chunk;
                        let line_chunk = &lines[base..base + rec_chunk.len()];
                        let exact_ref = &exact_flag;
                        s.spawn(move || {
                            let mut local_exact = true;
                            for (j, &line) in line_chunk.iter().enumerate() {
                                let kslice = if let Some((d, fidx)) = simple_delim_f {
                                    extract_one_delim_field(line, d, fidx)
                                } else if let Some(k) = ks_ref {
                                    extract_key(line, k, delim, ignore_blanks)
                                } else {
                                    line
                                };
                                let (rec, ex) = make_hum_rec(kslice, (base + j) as u32, rev, num_loc);
                                local_exact &= ex;
                                rec_chunk[j] = rec;
                            }
                            if !local_exact {
                                exact_ref.store(false, std::sync::atomic::Ordering::Relaxed);
                            }
                        });
                    }
                });
                all_exact = exact_flag.load(std::sync::atomic::Ordering::Relaxed);
                v
            } else {
                let mut v = Vec::with_capacity(lines.len());
                for (idx, &line) in lines.iter().enumerate() {
                    let kslice = if let Some((d, fidx)) = simple_delim_f {
                        extract_one_delim_field(line, d, fidx)
                    } else if let Some(k) = ks_ref {
                        extract_key(line, k, delim, single.ignore_blanks)
                    } else {
                        line
                    };
                    let (rec, ex) = make_hum_rec(kslice, idx as u32, single.reverse, num_loc);
                    all_exact &= ex;
                    v.push(rec);
                }
                v
            };
            if depth == 0 {
                par_sort_hum(&lines, &mut recs, &mut [], 0, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse, all_exact, num_loc);
            } else {
                let mut tmp = vec![HumRec { val_bits: 0, idx: 0, tag: 0 }; recs.len()];
                par_sort_hum(&lines, &mut recs, &mut tmp, depth, ks_ref, delim, single.ignore_blanks, single.reverse, stable, gflags.reverse, all_exact, num_loc);
            }
            if unique {
                if all_exact {
                    recs.dedup_by(|a, b| a.tag == b.tag && a.val_bits == b.val_bits);
                } else {
                    recs.dedup_by(|a, b| {
                        a.tag == b.tag
                            && a.val_bits == b.val_bits
                            && cmp_num_key(&lines, a.idx, b.idx, ks_ref, delim, single.ignore_blanks, num_loc) == Ordering::Equal
                    });
                }
            }
            if let Some(k) = eff_limit { recs.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for r in &recs {
                    batch.extend_from_slice(lines[r.idx as usize]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        } else if keys.len() == 2 && lines.len() <= u32::MAX as usize && {
            let fl1 = if keys[0].has_own_flags { &keys[0].flags } else { &gflags };
            let fl2 = if keys[1].has_own_flags { &keys[1].flags } else { &gflags };
            let ok = |fl: &SortFlags| {
                !fl.general_num && !fl.human_num && !fl.month && !fl.random
                    && !fl.version && !fl.dict_order && !fl.ignore_nonprinting
            };
            ok(fl1) && ok(fl2)
        } {
            // Compact 32-byte inline 2-key parallel sort (eliminates 40B PreKey table & dyn Fn).
            let ks1 = &keys[0];
            let ks2 = &keys[1];
            let fl1 = if ks1.has_own_flags { &ks1.flags } else { &gflags };
            let fl2 = if ks2.has_own_flags { &ks2.flags } else { &gflags };
            let simple_delim_pair = delim.filter(|_| {
                ks1.start_char == 0 && ks1.end_char == 0 && ks1.end_field == Some(ks1.start_field)
                    && ks2.start_char == 0 && ks2.end_char == 0 && ks2.end_field == Some(ks2.start_field)
            });
            let f1 = ks1.start_field.saturating_sub(1);
            let f2 = ks2.start_field.saturating_sub(1);
            let mut recs = vec![Key2Rec { k1: 0, k2: 0, idx: 0, off1: 0, len1: 0, off2: 0, len2: 0 }; lines.len()];
            let depth = par_depth(recs.len());
            let build_key2_item = |line: &[u8], idx: u32, e1: &mut bool, e2: &mut bool| -> Key2Rec {
                let (mut s1, mut s2) = if let Some(d) = simple_delim_pair {
                    extract_two_delim_fields(line, d, f1, f2)
                } else {
                    (
                        extract_key(line, ks1, delim, fl1.ignore_blanks),
                        extract_key(line, ks2, delim, fl2.ignore_blanks),
                    )
                };
                if fl1.ignore_blanks {
                    while s1.first().is_some_and(|c| *c == b' ' || *c == b'\t') { s1 = &s1[1..]; }
                }
                if fl2.ignore_blanks {
                    while s2.first().is_some_and(|c| *c == b' ' || *c == b'\t') { s2 = &s2[1..]; }
                }
                let (k1, off1, len1) = if fl1.numeric {
                    let (v, ex) = leading_num_exact(s1, num_loc);
                    *e1 &= ex;
                    (f64_sort_key(v, fl1.reverse), 0, 0)
                } else {
                    pack_text_key(line, s1, fl1.ignore_case)
                };
                let (k2, off2, len2) = if fl2.numeric {
                    let (v, ex) = leading_num_exact(s2, num_loc);
                    *e2 &= ex;
                    (f64_sort_key(v, fl2.reverse), 0, 0)
                } else {
                    pack_text_key(line, s2, fl2.ignore_case)
                };
                Key2Rec { k1, k2, idx, off1, len1, off2, len2 }
            };
            let (mut exact1, mut exact2) = (true, true);
            if depth > 0 && lines.len() >= 65_536 {
                let nt = (1usize << depth).min(avail);
                let chunk = lines.len().div_ceil(nt);
                let flags: Vec<(bool, bool)> = std::thread::scope(|s| {
                    let mut hs = Vec::with_capacity(nt);
                    for (ci, rec_chunk) in recs.chunks_mut(chunk).enumerate() {
                        let base = ci * chunk;
                        let line_chunk = &lines[base..base + rec_chunk.len()];
                        hs.push(s.spawn(move || {
                            let (mut e1, mut e2) = (true, true);
                            for (j, &line) in line_chunk.iter().enumerate() {
                                rec_chunk[j] = build_key2_item(line, (base + j) as u32, &mut e1, &mut e2);
                            }
                            (e1, e2)
                        }));
                    }
                    hs.into_iter().map(|h| h.join().unwrap_or((false, false))).collect()
                });
                for (e1, e2) in flags {
                    exact1 &= e1;
                    exact2 &= e2;
                }
            } else {
                for (idx, &line) in lines.iter().enumerate() {
                    recs[idx] = build_key2_item(line, idx as u32, &mut exact1, &mut exact2);
                }
            }
            let cfg = Key2Cfg {
                ks1,
                ks2,
                delim,
                num1: fl1.numeric,
                num2: fl2.numeric,
                fold1: fl1.ignore_case,
                fold2: fl2.ignore_case,
                blanks1: fl1.ignore_blanks,
                blanks2: fl2.ignore_blanks,
                rev1: fl1.reverse,
                rev2: fl2.reverse,
                exact1,
                exact2,
                stable,
                line_rev: gflags.reverse,
                num_loc,
            };
            if depth == 0 {
                par_sort_key2(&lines, &mut recs, &mut [], 0, &cfg);
            } else {
                let mut tmp = vec![Key2Rec { k1: 0, k2: 0, idx: 0, off1: 0, len1: 0, off2: 0, len2: 0 }; recs.len()];
                par_sort_key2(&lines, &mut recs, &mut tmp, depth, &cfg);
            }
            if unique {
                recs.dedup_by(|a, b| cmp_key2_only(&lines, *a, *b, &cfg) == Ordering::Equal);
            }
            if let Some(k) = eff_limit { recs.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for r in &recs {
                    batch.extend_from_slice(lines[r.idx as usize]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        } else {
            let mut table = Vec::with_capacity(lines.len() * width);
            for &line in &lines {
                if keys.is_empty() {
                    table.push(PreKey::build(line, &gflags, rand_seed, num_loc));
                } else {
                    for k in &keys {
                        let fl = if k.has_own_flags { &k.flags } else { &gflags };
                        table.push(PreKey::build(extract_key(line, k, delim, fl.ignore_blanks), fl, rand_seed, num_loc));
                    }
                }
            }
            let compare = |i: usize, j: usize| {
                if width == 1 { return table[i].cmp_with(&table[j], single.reverse, num_loc); }
                for (k, spec) in keys.iter().enumerate() {
                    let reverse = if spec.has_own_flags { spec.flags.reverse } else { gflags.reverse };
                    let ord = table[i * width + k].cmp_with(&table[j * width + k], reverse, num_loc);
                    if ord != Ordering::Equal { return ord; }
                }
                Ordering::Equal
            };
            let cmp_all = |i: usize, j: usize| {
                let ord = compare(i, j);
                if ord != Ordering::Equal || stable { ord }
                else if gflags.reverse { lines[j].cmp(lines[i]) }
                else { lines[i].cmp(lines[j]) }
            };
            let mut order: Vec<_> = (0..lines.len()).collect();
            let depth = par_depth(order.len());
            if depth == 0 {
                order.sort_by(|&i, &j| cmp_all(i, j));
            } else {
                let mut tmp = vec![0usize; order.len()];
                par_sort_idx(&mut order, &mut tmp, depth, &cmp_all);
            }
            if unique { order.dedup_by(|a, b| compare(*a, *b) == Ordering::Equal); }
            if let Some(k) = eff_limit { order.truncate(k); }
            return write_sort_out(out_file, io, cwd, &mut |w| {
                let mut batch = Vec::with_capacity(64 * 1024 + 256);
                for &idx in &order {
                    batch.extend_from_slice(lines[idx]);
                    batch.push(sep);
                    if batch.len() >= 64 * 1024 {
                        w.write_all(&batch)?;
                        batch.clear();
                    }
                }
                if !batch.is_empty() { w.write_all(&batch)?; }
                w.flush()
            });
        }
    }
}
