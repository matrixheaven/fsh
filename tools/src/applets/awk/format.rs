use super::*;

// ===================================================================== sprintf

#[inline]
pub(super) fn push_spaces(out: &mut String, mut n: usize) {
    const SPACES: &str = "                                                                ";
    while n > 0 {
        let take = n.min(SPACES.len());
        out.push_str(&SPACES[..take]);
        n -= take;
    }
}

#[inline]
pub(super) fn push_zeros(out: &mut String, mut n: usize) {
    const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    while n > 0 {
        let take = n.min(ZEROS.len());
        out.push_str(&ZEROS[..take]);
        n -= take;
    }
}

#[inline]
pub(super) fn fmt_u64_stack(mut v: u64, conv: u8, buf: &mut [u8; 24]) -> &str {
    let mut pos = buf.len();
    match conv {
        b'o' => loop {
            pos -= 1;
            buf[pos] = b'0' + (v & 7) as u8;
            v >>= 3;
            if v == 0 { break; }
        },
        b'x' | b'X' => {
            let hex = if conv == b'X' { b"0123456789ABCDEF" } else { b"0123456789abcdef" };
            loop {
                pos -= 1;
                buf[pos] = hex[(v & 15) as usize];
                v >>= 4;
                if v == 0 { break; }
            }
        }
        _ => loop {
            pos -= 1;
            buf[pos] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 { break; }
        },
    }
    // SAFETY: `buf[pos..]` contains only ASCII digits / hex letters.
    unsafe { std::str::from_utf8_unchecked(&buf[pos..]) }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn push_int_formatted(
    out: &mut String,
    v: f64,
    conv: u8,
    flags: u8,
    width: Option<usize>,
    prec: Option<usize>,
) {
    const F_MINUS: u8 = 1;
    const F_PLUS: u8 = 2;
    const F_SPACE: u8 = 4;
    const F_HASH: u8 = 8;
    const F_ZERO: u8 = 16;
    let left = (flags & F_MINUS) != 0;
    let zero = (flags & F_ZERO) != 0 && !left;
    let n = if v.is_finite() { v.trunc() } else { 0.0 };
    let is_unsigned = matches!(conv, b'u' | b'x' | b'X' | b'o');
    let neg = !is_unsigned && n < 0.0;
    let a = n.abs();
    let mut stack_buf = [0u8; 24];
    let big_str;
    let is_zero;
    let digits: &str = if is_unsigned && n < 0.0 {
        let u = (n as i64) as u64;
        is_zero = u == 0;
        if prec == Some(0) && is_zero {
            ""
        } else {
            fmt_u64_stack(u, conv, &mut stack_buf)
        }
    } else {
        is_zero = a == 0.0;
        if prec == Some(0) && is_zero {
            ""
        } else if a < 1e18 {
            fmt_u64_stack(a as u64, conv, &mut stack_buf)
        } else {
            big_str = match conv {
                b'o' => format!("{:o}", a as u64),
                b'x' => format!("{:x}", a as u64),
                b'X' => format!("{:X}", a as u64),
                _ => format!("{:.0}", a),
            };
            big_str.as_str()
        }
    };
    let sign = if neg {
        "-"
    } else if (flags & F_PLUS) != 0 && matches!(conv, b'd' | b'i') {
        "+"
    } else if (flags & F_SPACE) != 0 && matches!(conv, b'd' | b'i') {
        " "
    } else {
        ""
    };
    let prefix = if (flags & F_HASH) != 0 && (!is_zero || (conv == b'o' && digits.is_empty())) {
        match conv {
            b'x' => "0x",
            b'X' => "0X",
            b'o' => "0",
            _ => "",
        }
    } else {
        ""
    };
    let prec_zeros = prec.map_or(0, |p| p.saturating_sub(digits.len()));
    let body_len = sign.len() + prefix.len() + prec_zeros + digits.len();
    let w = width.unwrap_or(0);
    let pad = w.saturating_sub(body_len);
    if zero && prec.is_none() {
        out.push_str(sign);
        out.push_str(prefix);
        push_zeros(out, pad);
        out.push_str(digits);
    } else if left {
        out.push_str(sign);
        out.push_str(prefix);
        push_zeros(out, prec_zeros);
        out.push_str(digits);
        push_spaces(out, pad);
    } else {
        push_spaces(out, pad);
        out.push_str(sign);
        out.push_str(prefix);
        push_zeros(out, prec_zeros);
        out.push_str(digits);
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn push_float_fixed_fast(
    out: &mut String,
    v: f64,
    flags: u8,
    width: Option<usize>,
    prec: usize,
) -> bool {
    const F_MINUS: u8 = 1;
    const F_PLUS: u8 = 2;
    const F_SPACE: u8 = 4;
    const F_HASH: u8 = 8;
    const F_ZERO: u8 = 16;
    const POW10: [f64; 10] = [
        1.0, 10.0, 100.0, 1_000.0, 10_000.0, 100_000.0,
        1_000_000.0, 10_000_000.0, 100_000_000.0, 1_000_000_000.0,
    ];
    const POW10_U64: [u64; 10] = [
        1, 10, 100, 1_000, 10_000, 100_000,
        1_000_000, 10_000_000, 100_000_000, 1_000_000_000,
    ];
    if !v.is_finite() || prec > 9 {
        return false;
    }
    let a = v.abs();
    if a >= 1e13 {
        return false;
    }
    let scaled = a * POW10[prec];
    let fl = scaled.floor();
    // Guard against exact half-way rounding edge cases where `a * 10^p` has a 0.5-ULP rounding shift.
    if ((scaled - fl) - 0.5).abs() < 1e-9 {
        return false;
    }
    let rounded = scaled.round_ties_even() as u64;
    let scale = POW10_U64[prec];
    let int_part = rounded / scale;
    let frac_part = rounded % scale;
    let mut ibuf = [0u8; 24];
    let istr = fmt_u64_stack(int_part, b'u', &mut ibuf);
    let mut fbuf = [0u8; 24];
    let fstr = if prec > 0 { fmt_u64_stack(frac_part, b'u', &mut fbuf) } else { "" };
    let need_dot = prec > 0 || (flags & F_HASH) != 0;
    let sign = if v.is_sign_negative() && !v.is_nan() {
        "-"
    } else if (flags & F_PLUS) != 0 {
        "+"
    } else if (flags & F_SPACE) != 0 {
        " "
    } else {
        ""
    };
    let left = (flags & F_MINUS) != 0;
    let zero = (flags & F_ZERO) != 0 && !left;
    let body_len = sign.len() + istr.len() + usize::from(need_dot) + prec;
    let pad = width.unwrap_or(0).saturating_sub(body_len);
    if zero {
        out.push_str(sign);
        push_zeros(out, pad);
        out.push_str(istr);
        if need_dot { out.push('.'); }
        if prec > 0 {
            push_zeros(out, prec - fstr.len());
            out.push_str(fstr);
        }
    } else if left {
        out.push_str(sign);
        out.push_str(istr);
        if need_dot { out.push('.'); }
        if prec > 0 {
            push_zeros(out, prec - fstr.len());
            out.push_str(fstr);
        }
        push_spaces(out, pad);
    } else {
        push_spaces(out, pad);
        out.push_str(sign);
        out.push_str(istr);
        if need_dot { out.push('.'); }
        if prec > 0 {
            push_zeros(out, prec - fstr.len());
            out.push_str(fstr);
        }
    }
    true
}

pub(super) fn sprintf(fmt: &str, args: &[Val]) -> Result<String, String> {
    let mut out = String::with_capacity(fmt.len() + 16);
    sprintf_into(fmt, args, &mut out)?;
    Ok(out)
}

pub(super) fn sprintf_into(fmt: &str, args: &[Val], out: &mut String) -> Result<(), String> {
    let fb = fmt.as_bytes();
    let mut ai = 0usize;
    let mut i = 0usize;
    const F_MINUS: u8 = 1;
    const F_PLUS: u8 = 2;
    const F_SPACE: u8 = 4;
    const F_HASH: u8 = 8;
    const F_ZERO: u8 = 16;
    while i < fb.len() {
        let Some(rel) = memchr::memchr(b'%', &fb[i..]) else {
            out.push_str(&fmt[i..]);
            break;
        };
        if rel > 0 {
            out.push_str(&fmt[i..i + rel]);
            i += rel;
        }
        if fb.get(i + 1) == Some(&b'%') {
            out.push('%');
            i += 2;
            continue;
        }
        let mut j = i + 1;
        // Optional POSIX/gawk positional argument specifier `n$` (1-based)
        let mut pos_arg: Option<usize> = None;
        {
            let mut k = j;
            let mut pval = 0usize;
            while k < fb.len() && fb[k].is_ascii_digit() {
                pval = pval.saturating_mul(10).saturating_add((fb[k] - b'0') as usize);
                k += 1;
            }
            if k > j && k < fb.len() && fb[k] == b'$' && pval > 0 {
                pos_arg = Some(pval - 1);
                j = k + 1;
            }
        }
        let mut flags = 0u8;
        while j < fb.len() {
            match fb[j] {
                b'-' => flags |= F_MINUS,
                b'+' => flags |= F_PLUS,
                b' ' => flags |= F_SPACE,
                b'#' => flags |= F_HASH,
                b'0' => flags |= F_ZERO,
                b'\'' => {}
                _ => break,
            }
            j += 1;
        }
        const MAX_PRINTF_PAD: usize = 1024 * 1024;
        let mut width: Option<usize> = None;
        if j < fb.len() && fb[j] == b'*' {
            j += 1;
            let mut k = j;
            let mut pval = 0usize;
            while k < fb.len() && fb[k].is_ascii_digit() {
                pval = pval.saturating_mul(10).saturating_add((fb[k] - b'0') as usize);
                k += 1;
            }
            let wi = if k > j && k < fb.len() && fb[k] == b'$' && pval > 0 {
                j = k + 1;
                pval - 1
            } else {
                let idx = ai;
                ai += 1;
                idx
            };
            let Some(v) = args.get(wi) else {
                return Err("fatal: not enough arguments to satisfy format string".into());
            };
            let w = num_of(v);
            let w = if w.is_finite() { w as i64 } else { 0 };
            if w < 0 {
                flags |= F_MINUS;
            }
            width = Some((w.unsigned_abs() as usize).min(MAX_PRINTF_PAD));
        } else {
            let s = j;
            let mut val = 0usize;
            while j < fb.len() && fb[j].is_ascii_digit() {
                val = val.saturating_mul(10).saturating_add((fb[j] - b'0') as usize);
                j += 1;
            }
            if j > s {
                width = Some(val.min(MAX_PRINTF_PAD));
            }
        }
        let mut prec: Option<usize> = None;
        if j < fb.len() && fb[j] == b'.' {
            j += 1;
            if j < fb.len() && fb[j] == b'*' {
                j += 1;
                let mut k = j;
                let mut pval = 0usize;
                while k < fb.len() && fb[k].is_ascii_digit() {
                    pval = pval.saturating_mul(10).saturating_add((fb[k] - b'0') as usize);
                    k += 1;
                }
                let pi = if k > j && k < fb.len() && fb[k] == b'$' && pval > 0 {
                    j = k + 1;
                    pval - 1
                } else {
                    let idx = ai;
                    ai += 1;
                    idx
                };
                let Some(v) = args.get(pi) else {
                    return Err("fatal: not enough arguments to satisfy format string".into());
                };
                let p = num_of(v);
                prec = if !p.is_finite() {
                    Some(0)
                } else if p < 0.0 {
                    None
                } else {
                    Some(p.min(MAX_PRINTF_PAD as f64) as usize)
                };
            } else {
                let s = j;
                let mut val = 0usize;
                while j < fb.len() && fb[j].is_ascii_digit() {
                    val = val.saturating_mul(10).saturating_add((fb[j] - b'0') as usize);
                    j += 1;
                }
                prec = Some(if j == s { 0 } else { val.min(MAX_PRINTF_PAD) });
            }
        }
        while j < fb.len() && matches!(fb[j], b'h' | b'l' | b'L' | b'q' | b'j' | b'z' | b't') {
            j += 1;
        }
        if j >= fb.len() {
            out.push_str(&fmt[i..]);
            break;
        }
        let conv = fmt[j..].chars().next().unwrap();
        i = j + conv.len_utf8();
        let left = (flags & F_MINUS) != 0;
        let zero = (flags & F_ZERO) != 0 && !left;
        let next_arg = |pos_arg: Option<usize>, ai: &mut usize| -> Result<&Val, String> {
            let idx = match pos_arg {
                Some(p) => p,
                None => {
                    let cur = *ai;
                    *ai += 1;
                    cur
                }
            };
            args.get(idx).ok_or_else(|| "fatal: not enough arguments to satisfy format string".to_string())
        };
        match conv {
            'd' | 'i' | 'o' | 'x' | 'X' | 'u' => {
                let v = num_of(next_arg(pos_arg, &mut ai)?);
                push_int_formatted(out, v, conv as u8, flags, width, prec);
            }
            's' => {
                let v = next_arg(pos_arg, &mut ai)?;
                let num_tmp;
                let raw: &str = match v {
                    Val::Uninit => "",
                    Val::Str(s) | Val::StrNum(s, _) => s.as_str(),
                    Val::Num(n) => {
                        num_tmp = fmt_num(*n, "%.6g");
                        num_tmp.as_str()
                    }
                };
                let (slice, len) = if raw.is_ascii() {
                    let s = match prec {
                        Some(p) if p < raw.len() => &raw[..p],
                        _ => raw,
                    };
                    (s, s.len())
                } else {
                    match prec {
                        Some(p) => {
                            let mut byte_end = raw.len();
                            let mut cnt = 0usize;
                            for (idx, _) in raw.char_indices() {
                                if cnt == p {
                                    byte_end = idx;
                                    break;
                                }
                                cnt += 1;
                            }
                            (&raw[..byte_end], cnt)
                        }
                        None => (raw, raw.chars().count()),
                    }
                };
                let pad = width.unwrap_or(0).saturating_sub(len);
                if pad == 0 {
                    out.push_str(slice);
                } else if left {
                    out.push_str(slice);
                    push_spaces(out, pad);
                } else {
                    push_spaces(out, pad);
                    out.push_str(slice);
                }
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'a' | 'A' => {
                let v = num_of(next_arg(pos_arg, &mut ai)?);
                let p = prec.unwrap_or(6).min(1024);
                if matches!(conv, 'f' | 'F') && push_float_fixed_fast(out, v, flags, width, p) {
                    continue;
                }
                let upper = matches!(conv, 'F' | 'E' | 'G' | 'A');
                let mut s = if v.is_infinite() {
                    if upper { "INF" } else { "inf" }.to_string()
                } else if v.is_nan() {
                    if upper { "NAN" } else { "nan" }.to_string()
                } else {
                    match conv {
                        'f' | 'F' => format!("{:.*}", p, v.abs()),
                        'e' | 'E' => crate::builtins::c_exp(v.abs(), p, conv == 'E', (flags & F_HASH) != 0),
                        'a' | 'A' => crate::builtins::c_hex_float_f64(v.abs(), prec.map(|x| x.min(1024)), conv == 'A', (flags & F_HASH) != 0),
                        _ => crate::builtins::c_general(v.abs(), p, conv == 'G', (flags & F_HASH) != 0),
                    }
                };
                if (flags & F_HASH) != 0 && p == 0 && matches!(conv, 'f' | 'F') && v.is_finite() {
                    s.push('.');
                }
                let sign = if v.is_sign_negative() && !v.is_nan() {
                    "-"
                } else if (flags & F_PLUS) != 0 {
                    "+"
                } else if (flags & F_SPACE) != 0 {
                    " "
                } else {
                    ""
                };
                let pad = width.unwrap_or(0).saturating_sub(sign.len() + s.len());
                if zero && v.is_finite() {
                    out.push_str(sign);
                    if matches!(conv, 'a' | 'A') && s.len() >= 2 {
                        out.push_str(&s[..2]);
                        push_zeros(out, pad);
                        out.push_str(&s[2..]);
                    } else {
                        push_zeros(out, pad);
                        out.push_str(&s);
                    }
                } else if left {
                    out.push_str(sign);
                    out.push_str(&s);
                    push_spaces(out, pad);
                } else {
                    push_spaces(out, pad);
                    out.push_str(sign);
                    out.push_str(&s);
                }
            }
            'c' => {
                let v = next_arg(pos_arg, &mut ai)?;
                let ch = match v {
                    Val::Num(n) => char::from_u32(*n as u32),
                    Val::StrNum(s, _) | Val::Str(s) => Some(s.chars().next().unwrap_or('\0')),
                    Val::Uninit => Some('\0'),
                };
                let len = usize::from(ch.is_some());
                let pad = width.unwrap_or(0).saturating_sub(len);
                if left {
                    if let Some(c) = ch { out.push(c); }
                    push_spaces(out, pad);
                } else {
                    push_spaces(out, pad);
                    if let Some(c) = ch { out.push(c); }
                }
            }
            '%' => out.push('%'),
            other => {
                out.push('%');
                out.push(other);
            }
        }
    }
    Ok(())
}

pub(super) fn num_of(v: &Val) -> f64 {
    match v {
        Val::Uninit => 0.0,
        Val::Num(n) | Val::StrNum(_, n) => *n,
        Val::Str(s) => str_to_num(s),
    }
}

pub(super) fn str_of(v: &Val, convfmt: &str) -> String {
    match v {
        Val::Uninit => String::new(),
        Val::Num(n) => fmt_num(*n, convfmt),
        Val::Str(s) | Val::StrNum(s, _) => s.to_string(),
    }
}

pub(super) fn cmp_num(op: &str, x: f64, y: f64) -> bool {
    match op {
        "<" => x < y,
        "<=" => x <= y,
        ">" => x > y,
        ">=" => x >= y,
        "==" => x == y,
        _ => x != y,
    }
}

#[inline]
pub(super) fn cmp_str_icase(a: &str, b: &str) -> std::cmp::Ordering {
    if a.is_ascii() && b.is_ascii() {
        for (&x, &y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
            let c = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        return a.len().cmp(&b.len());
    }
    a.to_lowercase().cmp(&b.to_lowercase())
}

pub(super) fn truthy(v: &Val) -> bool {
    match v {
        Val::Uninit => false,
        Val::Num(n) => *n != 0.0,
        Val::StrNum(_, n) => *n != 0.0,
        Val::Str(s) => !s.is_empty(),
    }
}
