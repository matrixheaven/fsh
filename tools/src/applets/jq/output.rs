use super::*;

// ------------------------------------------------------------------ output

const JSON_ESC_LUT: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 0x20 {
        t[i] = 1;
        i += 1;
    }
    t[b'"' as usize] = 1;
    t[b'\\' as usize] = 1;
    t[0x7f] = 1;
    t
};

pub(super) fn put_str(out: &mut String, s: &str) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if JSON_ESC_LUT[b as usize] != 0 {
            if i > start {
                out.push_str(&s[start..i]);
            }
            match b {
                b'"' => out.push_str("\\\""),
                b'\\' => out.push_str("\\\\"),
                b'\n' => out.push_str("\\n"),
                b'\t' => out.push_str("\\t"),
                b'\r' => out.push_str("\\r"),
                0x08 => out.push_str("\\b"),
                0x0c => out.push_str("\\f"),
                _ => {
                    use std::fmt::Write as _;
                    let _ = write!(out, "\\u{:04x}", b);
                }
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < bytes.len() {
        out.push_str(&s[start..]);
    }
    out.push('"');
}

#[inline]
pub(super) fn push_i64_fast(out: &mut String, n: i64) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 24];
    let mut i = buf.len();
    let neg = n < 0;
    let mut u = if neg { n.wrapping_neg() as u64 } else { n as u64 };
    while u > 0 {
        i -= 1;
        buf[i] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    if let Ok(s) = std::str::from_utf8(&buf[i..]) {
        out.push_str(s);
    }
}

pub(super) fn append_json_ascii(dst: &mut String, json: &str) {
    if json.is_ascii() {
        dst.push_str(json);
        return;
    }
    let mut start = 0usize;
    for (idx, ch) in json.char_indices() {
        let cp = ch as u32;
        if cp >= 0x80 {
            if idx > start {
                dst.push_str(&json[start..idx]);
            }
            use std::fmt::Write as _;
            if cp <= 0xFFFF {
                let _ = write!(dst, "\\u{:04x}", cp);
            } else {
                let u = cp - 0x10000;
                let hi = 0xD800 + (u >> 10);
                let lo = 0xDC00 + (u & 0x3FF);
                let _ = write!(dst, "\\u{:04x}\\u{:04x}", hi, lo);
            }
            start = idx + ch.len_utf8();
        }
    }
    if start < json.len() {
        dst.push_str(&json[start..]);
    }
}

pub(super) fn dump(out: &mut String, v: &J, indent: Option<usize>, level: usize, sort_keys: bool) {
    if level > MAX_PRINT_DEPTH {
        out.push_str("<skipped: too deep>");
        return;
    }
    match v {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(x, lit) => match lit {
            Some(l) if !x.is_nan() => out.push_str(l),
            _ if x.is_finite() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 => {
                if *x == 0.0 {
                    out.push_str(if x.is_sign_negative() { "-0" } else { "0" });
                } else {
                    push_i64_fast(out, *x as i64);
                }
            }
            _ => out.push_str(&fmt_num(*x)),
        },
        J::Str(s) => put_str(out, s),
        J::Arr(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, level + 1);
                dump(out, x, indent, level + 1, sort_keys);
            }
            newline(out, indent, level);
            out.push(']');
        }
        J::Obj(o) => dump_obj(out, o, indent, level, sort_keys),
    }
}

pub(super) fn dump_obj(out: &mut String, o: &JObj, indent: Option<usize>, level: usize, sort_keys: bool) {
    if o.is_empty() {
        out.push_str("{}");
        return;
    }
    out.push('{');
    if sort_keys && o.len() > 1 {
        let sl = o.as_slice();
        let mut order: Vec<usize> = (0..sl.len()).collect();
        order.sort_by(|&a, &b| sl[a].0.as_bytes().cmp(sl[b].0.as_bytes()));
        for (i, idx) in order.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            newline(out, indent, level + 1);
            let (k, x) = &sl[idx];
            put_str(out, k);
            out.push(':');
            if indent.is_some() {
                out.push(' ');
            }
            dump(out, x, indent, level + 1, sort_keys);
        }
    } else {
        for (i, (k, x)) in o.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            newline(out, indent, level + 1);
            put_str(out, k);
            out.push(':');
            if indent.is_some() {
                out.push(' ');
            }
            dump(out, x, indent, level + 1, sort_keys);
        }
    }
    newline(out, indent, level);
    out.push('}');
}

pub(super) const INDENT_TAB: usize = usize::MAX;

pub(super) fn newline(out: &mut String, indent: Option<usize>, level: usize) {
    const SPACES: &str = "                                                                ";
    const TABS: &str = "\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t";
    if let Some(n) = indent {
        if n == INDENT_TAB {
            out.push('\n');
            let mut rem = level;
            while rem > 0 {
                let take = rem.min(TABS.len());
                out.push_str(&TABS[..take]);
                rem -= take;
            }
            return;
        }
        if n == 2 && level == 1 {
            out.push_str("\n  ");
            return;
        }
        out.push('\n');
        let mut rem = n * level;
        while rem > 0 {
            let take = rem.min(SPACES.len());
            out.push_str(&SPACES[..take]);
            rem -= take;
        }
    }
}

pub(super) fn put_str_ascii_case(out: &mut String, s: &str, up: bool) {
    out.push('"');
    let bs = s.as_bytes();
    let mut need_esc = false;
    for &b in bs {
        if b < 0x20 || b == b'"' || b == b'\\' {
            need_esc = true;
            break;
        }
    }
    if !need_esc && s.is_ascii() {
        out.reserve(bs.len() + 1);
        for &b in bs {
            let c = if up { b.to_ascii_uppercase() } else { b.to_ascii_lowercase() };
            out.push(c as char);
        }
        out.push('"');
        return;
    }
    let converted = if up { s.to_ascii_uppercase() } else { s.to_ascii_lowercase() };
    // strip opening '"' we already pushed by calling put_str on a clean state:
    out.pop();
    put_str(out, &converted);
}
