use super::*;

// ===================================================================== values

#[derive(Clone, Debug)]
pub(super) enum Val {
    Uninit,
    Num(f64),
    Str(Rc<String>),
    StrNum(Rc<String>, f64),
}

#[inline]
pub(super) fn val_str(s: String) -> Val {
    Val::Str(Rc::new(s))
}

#[inline]
pub(super) fn val_str_ref(s: &str) -> Val {
    Val::Str(Rc::new(s.to_string()))
}

pub(super) fn looks_numeric(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut lo = 0usize;
    let mut hi = b.len();
    while lo < hi && matches!(b[lo], b' ' | b'\t' | b'\n' | b'\r') {
        lo += 1;
    }
    while hi > lo && matches!(b[hi - 1], b' ' | b'\t' | b'\n' | b'\r') {
        hi -= 1;
    }
    if lo == hi {
        return None;
    }
    let b = &b[lo..hi];
    let first = b[0];
    if !matches!(first, b'0'..=b'9' | b'+' | b'-' | b'.') {
        return None;
    }
    let mut i = 0;
    let neg = if first == b'-' {
        i = 1;
        true
    } else if first == b'+' {
        i = 1;
        false
    } else {
        false
    };
    let ds = i;
    let mut acc: u64 = 0;
    while i < b.len() {
        let d = b[i].wrapping_sub(b'0');
        if d > 9 {
            break;
        }
        if i - ds < 15 {
            acc = acc * 10 + d as u64;
        }
        i += 1;
    }
    let int_digits = i - ds;
    if i == b.len() {
        if int_digits == 0 {
            return None;
        }
        if int_digits <= 15 {
            let v = acc as f64;
            return Some(if neg { -v } else { v });
        }
        return s[lo..hi].parse().ok();
    }
    if b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == ds || (i == ds + 1 && b[ds] == b'.') {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let es = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > es {
            i = j;
        }
    }
    if i != b.len() {
        return None;
    }
    s[lo..hi].parse().ok()
}

#[cold]
#[inline(never)]
fn str_to_num_slow(s: &str, start: usize, ds: usize, mut i: usize) -> f64 {
    let b = s.as_bytes();
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == ds || (i == ds + 1 && b[ds] == b'.') {
        return 0.0;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let es = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > es {
            i = j;
        }
    }
    s[start..i].parse().unwrap_or(0.0)
}

/// awk's string-to-number: the longest numeric prefix, 0 if none.
pub(super) fn str_to_num(s: &str) -> f64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    let start = i;
    let neg = if i < b.len() && b[i] == b'-' {
        i += 1;
        true
    } else if i < b.len() && b[i] == b'+' {
        i += 1;
        false
    } else {
        false
    };
    let ds = i;
    let mut acc: u64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        if i - ds < 18 {
            acc = acc * 10 + (b[i] - b'0') as u64;
        }
        i += 1;
    }
    let digits = i - ds;
    if digits > 0 && digits <= 18 && (i >= b.len() || !matches!(b[i], b'.' | b'e' | b'E')) {
        let v = acc as f64;
        return if neg { -v } else { v };
    }
    if i < b.len() && b[i] == b'.' {
        let dot_pos = i;
        i += 1;
        let fs = i;
        let mut f_acc = acc;
        let mut sig = digits;
        while i < b.len() && b[i].is_ascii_digit() {
            if sig < 16 {
                f_acc = f_acc * 10 + (b[i] - b'0') as u64;
                sig += 1;
            }
            i += 1;
        }
        let fdigits = i - fs;
        if digits + fdigits > 0
            && sig <= 15
            && fdigits <= 15
            && (i >= b.len() || !matches!(b[i], b'e' | b'E'))
        {
            const POW10: [f64; 16] = [
                1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7,
                1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
            ];
            let v = (f_acc as f64) / POW10[fdigits];
            return if neg { -v } else { v };
        }
        return str_to_num_slow(s, start, ds, dot_pos);
    }
    str_to_num_slow(s, start, ds, i)
}

pub(super) fn strnum(s: &str) -> Val {
    match looks_numeric(s) {
        Some(n) => Val::StrNum(Rc::new(s.to_string()), n),
        None => Val::Str(Rc::new(s.to_string())),
    }
}

pub(super) fn fmt_num(n: f64, fmt: &str) -> String {
    if n.is_nan() {
        return if n.is_sign_negative() { "-nan".into() } else { "nan".into() };
    }
    if n.is_infinite() {
        return if n < 0.0 { "-inf".into() } else { "inf".into() };
    }
    if n == 0.0 {
        return "0".into();
    }
    if n == n.trunc() {
        if n.abs() < 9e18 {
            return format!("{}", n as i64);
        }
        return format!("{:.0}", n);
    }
    sprintf(fmt, &[Val::Num(n)]).unwrap_or_else(|_| format!("{}", n))
}
