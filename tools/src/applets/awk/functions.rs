use super::*;

pub(super) fn compile_re(src: &str, icase: bool) -> Result<Regex, String> {
    let conv = awk_ere_to_rust(src);
    regex::RegexBuilder::new(&conv)
        .case_insensitive(icase)
        .build()
        .map_err(|e| format!("invalid regexp /{}/: {}", src, e.to_string().lines().last().unwrap_or("")))
}

#[inline]
pub(super) fn push_awk_repl(out: &mut String, repl: &str, matched: &str) {
    let bs = repl.as_bytes();
    let mut i = 0;
    let mut chunk = 0;
    while i < bs.len() {
        if bs[i] == b'\\' {
            let mut k = 1usize;
            while i + k < bs.len() && bs[i + k] == b'\\' {
                k += 1;
            }
            if bs.get(i + k) == Some(&b'&') {
                out.push_str(&repl[chunk..i]);
                for _ in 0..(k / 2) {
                    out.push('\\');
                }
                if k % 2 == 1 {
                    out.push('&');
                } else {
                    out.push_str(matched);
                }
                i += k + 1;
                chunk = i;
            } else {
                i += k;
            }
        } else if bs[i] == b'&' {
            out.push_str(&repl[chunk..i]);
            out.push_str(matched);
            i += 1;
            chunk = i;
        } else {
            i += 1;
        }
    }
    if chunk < bs.len() {
        out.push_str(&repl[chunk..]);
    }
}

/// gawk `mktime("YYYY MM DD HH MM SS [DST]" [, utc])`: returns Unix epoch seconds or `-1`.
pub(super) fn awk_mktime(spec: &str, utc: bool, tz: Option<&str>) -> f64 {
    let mut parts = spec.split_whitespace();
    let mut nums = [0i64; 6];
    for slot in &mut nums {
        let Some(tok) = parts.next() else { return -1.0; };
        let Ok(v) = tok.parse::<i64>() else { return -1.0; };
        *slot = v;
    }
    let (mut y, mut m, d, h, mi, s) = (nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]);
    // Normalize month into 1..=12 (supporting out-of-range month arithmetic like C mktime).
    let m0 = m - 1;
    let y_adj = m0.div_euclid(12);
    y = y.saturating_add(y_adj);
    m = m0.rem_euclid(12) + 1;
    // Howard Hinnant civil-to-days from 1970-01-01 (day 1 = start of month, then add d - 1).
    let y_eff = if m <= 2 { y - 1 } else { y };
    let era = y_eff.div_euclid(400);
    let yoe = y_eff.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468 + (d - 1);
    let naive = days.saturating_mul(86400)
        .saturating_add(h.saturating_mul(3600))
        .saturating_add(mi.saturating_mul(60))
        .saturating_add(s);
    if utc {
        return naive as f64;
    }
    let (off1, _, _) = crate::applets::sys_ops::resolve_tz_at(tz, false, naive);
    let (off2, _, _) = crate::applets::sys_ops::resolve_tz_at(tz, false, naive - off1);
    (naive - off2) as f64
}

pub(super) fn substitute_simple_into(
    sr: crate::applets::grep::SimpleRe<'_>,
    src: &str,
    repl: &str,
    global: bool,
    icase: bool,
    out: &mut String,
) -> Option<usize> {
    use crate::applets::grep::SimpleRe;
    let lit = match sr {
        SimpleRe::Exact(s) | SimpleRe::Prefix(s) | SimpleRe::Suffix(s) | SimpleRe::Contains(s) => s,
    };
    if lit.is_empty() {
        return None;
    }
    if icase && (!src.is_ascii() || !lit.is_ascii()) {
        return None;
    }
    let plain_repl = !repl.as_bytes().iter().any(|&b| b == b'&' || b == b'\\');
    if !global || !matches!(sr, SimpleRe::Contains(_)) {
        let found = sr.find(src, icase)?;
        let Some((s, e)) = found else {
            return Some(0);
        };
        out.clear();
        out.reserve(src.len() + repl.len());
        out.push_str(&src[..s]);
        if plain_repl {
            out.push_str(repl);
        } else {
            push_awk_repl(out, repl, &src[s..e]);
        }
        out.push_str(&src[e..]);
        return Some(1);
    }
    let mut last = 0usize;
    let mut n = 0usize;
    let sb = src.as_bytes();
    let lb = lit.as_bytes();
    while last + lb.len() <= sb.len() {
        let rel = if icase {
            sb[last..].windows(lb.len()).position(|w| w.eq_ignore_ascii_case(lb))
        } else {
            memchr::memmem::find(&sb[last..], lb)
        };
        let Some(off) = rel else { break };
        if n == 0 {
            out.clear();
            out.reserve(src.len() + repl.len());
        }
        let s = last + off;
        let e = s + lb.len();
        out.push_str(&src[last..s]);
        if plain_repl {
            out.push_str(repl);
        } else {
            push_awk_repl(out, repl, &src[s..e]);
        }
        n += 1;
        last = e;
    }
    if n == 0 {
        return Some(0);
    }
    out.push_str(&src[last..]);
    Some(n)
}

pub(super) fn substitute_simple(
    sr: crate::applets::grep::SimpleRe<'_>,
    src: &str,
    repl: &str,
    global: bool,
    icase: bool,
) -> Option<(String, usize)> {
    let mut out = String::new();
    let n = substitute_simple_into(sr, src, repl, global, icase, &mut out)?;
    Some((out, n))
}

pub(super) fn substitute_into(re: &AwkRegex, src: &str, repl: &str, global: bool, icase: bool, out: &mut String) -> usize {
    let plain_repl = !repl.as_bytes().iter().any(|&b| b == b'&' || b == b'\\');
    if let Some((ref lut, neg)) = re.ascii_class_plus {
        if !neg || !icase || src.is_ascii() {
            let bs = src.as_bytes();
            let mut i = 0usize;
            while i < bs.len() && !lut[bs[i] as usize] {
                i += 1;
            }
            if i >= bs.len() {
                return 0;
            }
            out.clear();
            out.reserve(src.len() + repl.len());
            let mut last = 0usize;
            let mut n = 0usize;
            while i < bs.len() {
                if lut[bs[i] as usize] {
                    let ms = i;
                    i += 1;
                    while i < bs.len() && lut[bs[i] as usize] {
                        i += 1;
                    }
                    out.push_str(&src[last..ms]);
                    if plain_repl {
                        out.push_str(repl);
                    } else {
                        push_awk_repl(out, repl, &src[ms..i]);
                    }
                    n += 1;
                    last = i;
                    if !global {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push_str(&src[last..]);
            return n;
        }
    }
    if let Some(ref pcc) = re.prefix_class_cap {
        let sb = src.as_bytes();
        let Some((m0s, m0e)) = pcc.find_at(sb, 0) else {
            return 0;
        };
        out.clear();
        out.reserve(src.len() + repl.len());
        out.push_str(&src[..m0s]);
        if plain_repl {
            out.push_str(repl);
        } else {
            push_awk_repl(out, repl, &src[m0s..m0e]);
        }
        let mut n = 1usize;
        let mut last = m0e;
        if global {
            while let Some((ms, me)) = pcc.find_at(sb, last) {
                out.push_str(&src[last..ms]);
                if plain_repl {
                    out.push_str(repl);
                } else {
                    push_awk_repl(out, repl, &src[ms..me]);
                }
                n += 1;
                last = me;
            }
        }
        out.push_str(&src[last..]);
        return n;
    }
    let Some((m0s, m0e)) = re.find_posix(src) else {
        return 0;
    };
    out.clear();
    out.reserve(src.len() + repl.len());
    if !global {
        out.push_str(&src[..m0s]);
        if plain_repl {
            out.push_str(repl);
        } else {
            push_awk_repl(out, repl, &src[m0s..m0e]);
        }
        out.push_str(&src[m0e..]);
        return 1;
    }
    let mut last = 0;
    let mut n = 0;
    let mut prev_nonempty = false;
    let mut next_m = Some((m0s, m0e));
    let mut pos;
    while let Some((ms, me)) = next_m {
        // an empty match immediately following a non-empty match is skipped (gawk behaviour)
        if ms == me && prev_nonempty && ms == last {
            let next = next_char_boundary(src, ms);
            if next > src.len() {
                break;
            }
            next_m = re.find_at_posix(src, next);
            continue;
        }
        out.push_str(&src[last..ms]);
        if plain_repl {
            out.push_str(repl);
        } else {
            push_awk_repl(out, repl, &src[ms..me]);
        }
        n += 1;
        prev_nonempty = me > ms;
        last = me;
        if ms == me {
            // empty match: copy one character and move on
            let next = next_char_boundary(src, me);
            if me < src.len() {
                out.push_str(&src[me..next]);
            }
            last = next.min(src.len());
            pos = next;
        } else {
            pos = me;
        }
        next_m = if pos <= src.len() { re.find_at_posix(src, pos) } else { None };
    }
    if last <= src.len() {
        out.push_str(&src[last.min(src.len())..]);
    }
    n
}

pub(super) fn next_char_boundary(s: &str, i: usize) -> usize {
    let mut j = i + 1;
    while j < s.len() && !s.is_char_boundary(j) {
        j += 1;
    }
    j
}

fn push_gensub_repl_spans(out: &mut String, repl: &str, src: &str, caps: &[Option<(usize, usize)>]) {
    let bs = repl.as_bytes();
    let mut i = 0;
    let mut chunk = 0;
    while i < bs.len() {
        if bs[i] == b'&' {
            out.push_str(&repl[chunk..i]);
            if let Some(Some((s, e))) = caps.first() {
                out.push_str(&src[*s..*e]);
            }
            i += 1;
            chunk = i;
        } else if bs[i] == b'\\' && i + 1 < bs.len() {
            out.push_str(&repl[chunk..i]);
            let nx = bs[i + 1];
            match nx {
                b'\\' | b'&' => out.push(nx as char),
                b'0'..=b'9' => {
                    let g = (nx - b'0') as usize;
                    if let Some(Some((s, e))) = caps.get(g) {
                        out.push_str(&src[*s..*e]);
                    }
                }
                _ => out.push(nx as char),
            }
            i += 2;
            chunk = i;
        } else {
            i += 1;
        }
    }
    if chunk < bs.len() {
        out.push_str(&repl[chunk..]);
    }
}

#[inline]
fn gensub_repl_uses_group_gt1(repl: &str) -> bool {
    let bs = repl.as_bytes();
    let mut i = 0;
    while i < bs.len() {
        if bs[i] == b'\\' && i + 1 < bs.len() {
            if matches!(bs[i + 1], b'2'..=b'9') {
                return true;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    false
}

#[inline]
fn push_gensub_repl_fixed1(out: &mut String, repl: &str, src: &str, ms: usize, me: usize, pre: usize, suf: usize) {
    let bs = repl.as_bytes();
    let mut i = 0;
    let mut chunk = 0;
    while i < bs.len() {
        if bs[i] == b'&' {
            out.push_str(&repl[chunk..i]);
            out.push_str(&src[ms..me]);
            i += 1;
            chunk = i;
        } else if bs[i] == b'\\' && i + 1 < bs.len() {
            out.push_str(&repl[chunk..i]);
            let nx = bs[i + 1];
            match nx {
                b'\\' | b'&' => out.push(nx as char),
                b'0' => out.push_str(&src[ms..me]),
                b'1' => out.push_str(&src[ms + pre..me - suf]),
                b'2'..=b'9' => {}
                _ => out.push(nx as char),
            }
            i += 2;
            chunk = i;
        } else {
            i += 1;
        }
    }
    if chunk < bs.len() {
        out.push_str(&repl[chunk..]);
    }
}

#[inline]
fn push_gensub_repl_locs(out: &mut String, repl: &str, src: &str, locs: &regex::CaptureLocations) {
    let bs = repl.as_bytes();
    let mut i = 0;
    let mut chunk = 0;
    while i < bs.len() {
        if bs[i] == b'&' {
            out.push_str(&repl[chunk..i]);
            if let Some((s, e)) = locs.get(0) {
                out.push_str(&src[s..e]);
            }
            i += 1;
            chunk = i;
        } else if bs[i] == b'\\' && i + 1 < bs.len() {
            out.push_str(&repl[chunk..i]);
            let nx = bs[i + 1];
            match nx {
                b'\\' | b'&' => out.push(nx as char),
                b'0'..=b'9' => {
                    let g = (nx - b'0') as usize;
                    if let Some((s, e)) = locs.get(g) {
                        out.push_str(&src[s..e]);
                    }
                }
                _ => out.push(nx as char),
            }
            i += 2;
            chunk = i;
        } else {
            i += 1;
        }
    }
    if chunk < bs.len() {
        out.push_str(&repl[chunk..]);
    }
}

pub(super) fn gensub_exec_into(re: &AwkRegex, src: &str, repl: &str, global: bool, nth: usize, out: &mut String) {
    // Regex-free SIMD fast path for `PREFIX(CLASS+)SUFFIX` (e.g. `ID-([0-9]+)`): uses
    // `memmem::Finder` + 256-byte ASCII class LUT, bypassing the regex DFA completely.
    if let Some(ref pcc) = re.prefix_class_cap {
        if pcc.has_cap && !gensub_repl_uses_group_gt1(repl) {
            let sb = src.as_bytes();
            let pre = pcc.prefix.len();
            let suf = pcc.suffix.len();
            let mut last = 0usize;
            let mut pos = 0usize;
            let mut count = 0usize;
            let mut matched_any = false;
            while let Some((ms, me)) = pcc.find_at(sb, pos) {
                count += 1;
                if global || count == nth {
                    out.push_str(&src[last..ms]);
                    push_gensub_repl_fixed1(out, repl, src, ms, me, pre, suf);
                    matched_any = true;
                    last = me;
                    if !global {
                        break;
                    }
                }
                pos = me;
            }
            if !matched_any {
                out.push_str(src);
            } else if last <= src.len() {
                out.push_str(&src[last..]);
            }
            return;
        }
    }
    // Pure-DFA fast path when pattern has a single fixed-offset capture group `PREFIX(INNER)SUFFIX`.
    if let Some((pre, suf)) = re.fixed_cap1 {
        if !gensub_repl_uses_group_gt1(repl) {
            let mut last = 0usize;
            let mut pos = 0usize;
            let mut count = 0usize;
            let mut prev_nonempty = false;
            let mut matched_any = false;
            while pos <= src.len() {
                let Some(m) = re.re.find_at(src, pos) else {
                    break;
                };
                let (ms, me) = (m.start(), m.end());
                if ms == me && prev_nonempty && ms == last {
                    let next = next_char_boundary(src, ms);
                    if next > src.len() {
                        break;
                    }
                    pos = next;
                    continue;
                }
                count += 1;
                prev_nonempty = me > ms;
                if global || count == nth {
                    out.push_str(&src[last..ms]);
                    push_gensub_repl_fixed1(out, repl, src, ms, me, pre, suf);
                    matched_any = true;
                    last = me;
                    if !global {
                        break;
                    }
                    if ms == me {
                        let next = next_char_boundary(src, me);
                        if me < src.len() {
                            out.push_str(&src[me..next]);
                        }
                        last = next.min(src.len());
                        pos = next;
                    } else {
                        pos = me;
                    }
                } else {
                    pos = if ms == me {
                        let next = next_char_boundary(src, me);
                        if next > src.len() {
                            break;
                        }
                        next
                    } else {
                        me
                    };
                }
            }
            if !matched_any {
                out.push_str(src);
            } else if last <= src.len() {
                out.push_str(&src[last..]);
            }
            return;
        }
    }
    if re.posix_alts.is_none() {
        let mut locs = re.cap_locs.borrow_mut().take().unwrap_or_else(|| re.re.capture_locations());
        let mut last = 0usize;
        let mut pos = 0usize;
        let mut count = 0usize;
        let mut prev_nonempty = false;
        let mut matched_any = false;
        while pos <= src.len() {
            let Some(m) = re.re.captures_read_at(&mut locs, src, pos) else {
                break;
            };
            let (ms, me) = (m.start(), m.end());
            if ms == me && prev_nonempty && ms == last {
                let next = next_char_boundary(src, ms);
                if next > src.len() {
                    break;
                }
                pos = next;
                continue;
            }
            count += 1;
            prev_nonempty = me > ms;
            if global || count == nth {
                out.push_str(&src[last..ms]);
                push_gensub_repl_locs(out, repl, src, &locs);
                matched_any = true;
                last = me;
                if !global {
                    break;
                }
                if ms == me {
                    let next = next_char_boundary(src, me);
                    if me < src.len() {
                        out.push_str(&src[me..next]);
                    }
                    last = next.min(src.len());
                    pos = next;
                } else {
                    pos = me;
                }
            } else {
                pos = if ms == me {
                    let next = next_char_boundary(src, me);
                    if next > src.len() {
                        break;
                    }
                    next
                } else {
                    me
                };
            }
        }
        *re.cap_locs.borrow_mut() = Some(locs);
        if !matched_any {
            out.push_str(src);
        } else if last <= src.len() {
            out.push_str(&src[last..]);
        }
        return;
    }
    let mut last = 0usize;
    let mut pos = 0usize;
    let mut count = 0usize;
    let mut prev_nonempty = false;
    let mut matched_any = false;
    while pos <= src.len() {
        let Some(caps) = re.captures_at_posix_spans(src, pos) else {
            break;
        };
        let (ms, me) = caps[0].unwrap();
        if ms == me && prev_nonempty && ms == last {
            let next = next_char_boundary(src, ms);
            if next > src.len() {
                break;
            }
            pos = next;
            continue;
        }
        count += 1;
        prev_nonempty = me > ms;
        if global || count == nth {
            out.push_str(&src[last..ms]);
            push_gensub_repl_spans(out, repl, src, &caps);
            matched_any = true;
            last = me;
            if !global {
                break;
            }
            if ms == me {
                let next = next_char_boundary(src, me);
                if me < src.len() {
                    out.push_str(&src[me..next]);
                }
                last = next.min(src.len());
                pos = next;
            } else {
                pos = me;
            }
        } else {
            pos = if ms == me {
                let next = next_char_boundary(src, me);
                if next > src.len() {
                    break;
                }
                next
            } else {
                me
            };
        }
    }
    if !matched_any {
        out.push_str(src);
    } else if last <= src.len() {
        out.push_str(&src[last..]);
    }
}

/// gawk `strtonum`: leading `0x`/`0X` hex or `0[0-7]+` octal (only when starting directly at `0`),
/// otherwise standard awk decimal `str_to_num`.
pub(super) fn awk_strtonum(s: &str) -> f64 {
    let b = s.as_bytes();
    if b.first() == Some(&b'0') && b.len() >= 2 {
        if matches!(b[1], b'x' | b'X') && b.get(2).is_some_and(u8::is_ascii_hexdigit) {
            let mut i = 2;
            let mut v = 0.0f64;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                let d = match b[i] {
                    b'0'..=b'9' => (b[i] - b'0') as f64,
                    b'a'..=b'f' => (b[i] - b'a' + 10) as f64,
                    _ => (b[i] - b'A' + 10) as f64,
                };
                v = v * 16.0 + d;
                i += 1;
            }
            return v;
        }
        if b[1].is_ascii_digit() {
            let mut i = 1;
            let mut all_oct = true;
            while i < b.len() && b[i].is_ascii_digit() {
                if b[i] > b'7' {
                    all_oct = false;
                }
                i += 1;
            }
            let has_frac = i < b.len() && matches!(b[i], b'.' | b'e' | b'E');
            if all_oct && !has_frac {
                let mut v = 0.0f64;
                for &ch in &b[1..i] {
                    v = v * 8.0 + (ch - b'0') as f64;
                }
                return v;
            }
        }
    }
    str_to_num(s)
}

#[inline]
fn cmp_val_str_noalloc(a: &Val, b: &Val, cf: &str) -> std::cmp::Ordering {
    match (a, b) {
        (Val::Str(sa) | Val::StrNum(sa, _), Val::Str(sb) | Val::StrNum(sb, _)) => sa.as_str().cmp(sb.as_str()),
        (Val::Uninit, Val::Uninit) => std::cmp::Ordering::Equal,
        (Val::Uninit, Val::Str(sb) | Val::StrNum(sb, _)) => "".cmp(sb.as_str()),
        (Val::Str(sa) | Val::StrNum(sa, _), Val::Uninit) => sa.as_str().cmp(""),
        _ => {
            let mut ta = String::new();
            let mut tb = String::new();
            val_as_str(a, cf, &mut ta).cmp(val_as_str(b, cf, &mut tb))
        }
    }
}

#[inline]
fn cmp_awk_type_val(a: &Val, b: &Val, cf: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a_num = matches!(a, Val::Num(_) | Val::StrNum(..) | Val::Uninit);
    let b_num = matches!(b, Val::Num(_) | Val::StrNum(..) | Val::Uninit);
    match (a_num, b_num) {
        (true, true) => num_of(a).partial_cmp(&num_of(b)).unwrap_or(Ordering::Equal),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => cmp_val_str_noalloc(a, b, cf),
    }
}

#[inline]
pub(super) fn push_num_fast(out: &mut String, n: f64, cf: &str) {
    if n == 0.0 {
        out.push('0');
        return;
    }
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        let mut buf = [0u8; 24];
        let iv = n as i64;
        let s = if iv < 0 {
            fmt_u64_stack(iv.unsigned_abs(), b'd', &mut buf)
        } else {
            fmt_u64_stack(iv as u64, b'u', &mut buf)
        };
        if iv < 0 {
            out.push('-');
        }
        out.push_str(s);
        return;
    }
    out.push_str(&fmt_num(n, cf));
}

pub(super) fn sort_awk_vals(items: &mut [Val], how: &str, cf: &str) {
    use std::cmp::Ordering;
    if how == "@unsorted" {
        return;
    }
    let desc = how.ends_with("_desc");
    // Pure-string fast path for `@val_type_*` / `@val_str_*` (common in `asort(a)` on string tables).
    if matches!(how, "@val_type_asc" | "@val_type_desc" | "@val_str_asc" | "@val_str_desc")
        && items.iter().all(|v| matches!(v, Val::Str(_)))
    {
        items.sort_by(|va, vb| {
            let (Val::Str(sa), Val::Str(sb)) = (va, vb) else { unreachable!() };
            let ord = sa.as_str().cmp(sb.as_str());
            if desc { ord.reverse() } else { ord }
        });
        return;
    }
    match how {
        "@val_num_asc" | "@val_num_desc" => items.sort_by(|va, vb| {
            let ord = num_of(va)
                .partial_cmp(&num_of(vb))
                .unwrap_or(Ordering::Equal)
                .then_with(|| cmp_val_str_noalloc(va, vb, cf));
            if desc { ord.reverse() } else { ord }
        }),
        "@val_str_asc" | "@val_str_desc" => items.sort_by(|va, vb| {
            let ord = cmp_val_str_noalloc(va, vb, cf);
            if desc { ord.reverse() } else { ord }
        }),
        _ => items.sort_by(|va, vb| {
            let ord = cmp_awk_type_val(va, vb, cf);
            if desc { ord.reverse() } else { ord }
        }),
    }
}

pub(super) fn sort_awk_entries_with_idx(items: &mut [(Rc<str>, Val, usize)], how: &str, cf: &str) {
    use std::cmp::Ordering;
    if how == "@unsorted" {
        return;
    }
    let cmp_f64 = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    let desc = how.ends_with("_desc");
    items.sort_by(|(ka, va, _), (kb, vb, _)| {
        let ord = match how {
            "@val_type_asc" | "@val_type_desc" => cmp_awk_type_val(va, vb, cf),
            "@val_num_asc" | "@val_num_desc" => cmp_f64(num_of(va), num_of(vb)).then_with(|| cmp_val_str_noalloc(va, vb, cf)),
            "@val_str_asc" | "@val_str_desc" => cmp_val_str_noalloc(va, vb, cf),
            "@ind_num_asc" | "@ind_num_desc" => cmp_f64(str_to_num(ka), str_to_num(kb)).then_with(|| ka.cmp(kb)),
            "@ind_str_asc" | "@ind_str_desc" => ka.cmp(kb),
            _ => cmp_awk_type_val(va, vb, cf),
        };
        if desc { ord.reverse() } else { ord }
    });
}

pub(super) fn sort_awk_entries(items: &mut [(Rc<str>, Val)], how: &str, cf: &str) {
    use std::cmp::Ordering;
    if how == "@unsorted" {
        return;
    }
    let cmp_f64 = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    let desc = how.ends_with("_desc");
    items.sort_by(|(ka, va), (kb, vb)| {
        let ord = match how {
            "@val_type_asc" | "@val_type_desc" => cmp_awk_type_val(va, vb, cf),
            "@val_num_asc" | "@val_num_desc" => cmp_f64(num_of(va), num_of(vb)).then_with(|| cmp_val_str_noalloc(va, vb, cf)),
            "@val_str_asc" | "@val_str_desc" => cmp_val_str_noalloc(va, vb, cf),
            "@ind_num_asc" | "@ind_num_desc" => cmp_f64(str_to_num(ka), str_to_num(kb)).then_with(|| ka.cmp(kb)),
            "@ind_str_asc" | "@ind_str_desc" => ka.cmp(kb),
            _ => cmp_awk_type_val(va, vb, cf),
        };
        if desc { ord.reverse() } else { ord }
    });
}

pub(super) fn is_builtin_sort_order(s: &str) -> bool {
    matches!(
        s,
        "@unsorted"
            | "@ind_str_asc"
            | "@ind_str_desc"
            | "@ind_num_asc"
            | "@ind_num_desc"
            | "@val_type_asc"
            | "@val_type_desc"
            | "@val_str_asc"
            | "@val_str_desc"
            | "@val_num_asc"
            | "@val_num_desc"
    )
}

pub(super) fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut raw_bytes: Vec<u8> = Vec::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '\\' || i + 1 >= cs.len() {
            if !raw_bytes.is_empty() {
                out.push_str(&bytes_to_awk_str(&raw_bytes));
                raw_bytes.clear();
            }
            out.push(cs[i]);
            i += 1;
            continue;
        }
        i += 1;
        match cs[i] {
            'x' => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 2 && i + 1 < cs.len() {
                    if let Some(d) = cs[i + 1].to_digit(16) {
                        v = (v << 4) | d;
                        i += 1;
                        k += 1;
                    } else {
                        break;
                    }
                }
                if k > 0 {
                    raw_bytes.push((v & 0xff) as u8);
                } else {
                    if !raw_bytes.is_empty() {
                        out.push_str(&bytes_to_awk_str(&raw_bytes));
                        raw_bytes.clear();
                    }
                    out.push('\\');
                    out.push('x');
                }
            }
            '0'..='7' => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 3 && i < cs.len() {
                    if let Some(d) = cs[i].to_digit(8) {
                        v = (v << 3) | d;
                        i += 1;
                        k += 1;
                    } else {
                        break;
                    }
                }
                i -= 1;
                raw_bytes.push((v & 0xff) as u8);
            }
            other => {
                if !raw_bytes.is_empty() {
                    out.push_str(&bytes_to_awk_str(&raw_bytes));
                    raw_bytes.clear();
                }
                match other {
                    'a' => out.push('\x07'),
                    'b' => out.push('\x08'),
                    'f' => out.push('\x0c'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\x0b'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '/' => out.push('/'),
                    o => {
                        out.push('\\');
                        out.push(o);
                    }
                }
            }
        }
        i += 1;
    }
    if !raw_bytes.is_empty() {
        out.push_str(&bytes_to_awk_str(&raw_bytes));
    }
    out
}

pub(super) fn arith(op: &str, x: f64, y: f64) -> Result<f64, Ctl> {
    Ok(match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => {
            if y == 0.0 {
                return Err(Ctl::Err("division by zero attempted".into()));
            }
            x / y
        }
        "%" => {
            if y == 0.0 {
                return Err(Ctl::Err("division by zero attempted in `%'".into()));
            }
            x % y
        }
        "^" => {
            if y == y.trunc() && y.abs() < 1024.0 {
                x.powi(y as i32)
            } else {
                x.powf(y)
            }
        }
        _ => 0.0,
    })
}
