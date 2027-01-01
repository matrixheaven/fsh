use crate::shell::Io;
pub fn is_builtin(name: &str) -> bool {
    // asked for every simple command: a `match` (compiled to length + byte compares) instead of
    // walking the builtin list
    #[cfg(windows)]
    if matches!(name, "clear" | "cls") {
        return true;
    }
    matches!(
        name,
        ":" | "true"
            | "false"
            | "echo"
            | "printf"
            | "cd"
            | "pwd"
            | "export"
            | "unset"
            | "local"
            | "declare"
            | "typeset"
            | "readonly"
            | "set"
            | "shift"
            | "exit"
            | "return"
            | "break"
            | "continue"
            | "eval"
            | "source"
            | "."
            | "test"
            | "["
            | "read"
            | "type"
            | "command"
            | "which"
            | "hash"
            | "wait"
            | "trap"
            | "getopts"
            | "let"
            | "shopt"
            | "exec"
            | "pushd"
            | "popd"
            | "dirs"
            | "umask"
            | "alias"
            | "unalias"
            | "mapfile"
            | "readarray"
            | "builtin"
            | "kill"
            | "jobs"
            | "ulimit"
            | "disown"
            | "help"
            | "times"
            | "caller"
            | "enable"
            | "history"
            | "fc"
            | "fg"
            | "bg"
            | "complete"
            | "compgen"
            | "compopt"
            | "bind"
    )
}
pub fn echo_direct(args: &[String], io: &Io) -> i32 {
    let out = echo_bytes(args, false);
    i32::from(!out.is_empty() && !io.write(1, &out))
}
pub fn echo_bytes(args: &[String], init_esc: bool) -> Vec<u8> {
    let mut newline = true;
    let mut esc = init_esc;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a.len() >= 2
            && a.starts_with('-')
            && a[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
        {
            for c in a[1..].chars() {
                match c {
                    'n' => newline = false,
                    'e' => esc = true,
                    _ => esc = false,
                }
            }
            i += 1;
        } else {
            break;
        }
    }
    let cap: usize = args[i..].iter().map(|a| a.len() + 1).sum();
    let mut out: Vec<u8> = Vec::with_capacity(cap);
    let mut stop = false;
    for (k, a) in args[i..].iter().enumerate() {
        if k > 0 {
            out.push(b' ');
        }
        if esc {
            let (bs, st) = interpret_escapes_bytes(a, 1, true);
            out.extend_from_slice(&bs);
            if st {
                stop = true;
                break;
            }
        } else {
            out.extend_from_slice(&crate::shell::decode_raw_bytes(a));
        }
    }
    if newline && !stop {
        out.push(b'\n');
    }
    out
}
#[inline]
fn push_unicode_char(out: &mut Vec<u8>, c: char) {
    let mut tmp = [0u8; 4];
    out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
}

/// Decode one encoded shell character at `cs[*i]` into raw bytes, advancing `*i` past
/// a `RAW_BYTE_ESC + c` pair (emitting literal UTF-8 of `c`), an unescaped raw-byte sentinel
/// (`U+10FF80..=U+10FFFF` -> `0x80..=0xFF`), or any normal Unicode scalar.
#[inline]
fn push_encoded_char_at(cs: &[char], i: &mut usize, out: &mut Vec<u8>) {
    let c = cs[*i];
    if c == crate::shell::RAW_BYTE_ESC {
        if *i + 1 < cs.len() && (0x10FF7F..=0x10FFFF).contains(&(cs[*i + 1] as u32)) {
            push_unicode_char(out, cs[*i + 1]);
            *i += 2;
        } else {
            push_unicode_char(out, c);
            *i += 1;
        }
        return;
    }
    let u = c as u32;
    if (0x10FF80..=0x10FFFF).contains(&u) {
        out.push((u - crate::shell::RAW_BYTE_BASE) as u8);
    } else {
        push_unicode_char(out, c);
    }
    *i += 1;
}

/// Byte-accurate backslash escapes for `echo -e`, `printf %b`, and `${v@E}`.
/// `\xHH` and octal `\NNN` / `\0NNN` emit raw bytes; `\uXXXX` / `\UXXXXXXXX` emit UTF-8.
/// `oct_mode`: 0 = `$'...'`/`@E` (`\ddd`), 1 = `echo -e` (`\0ddd`), 2 = `printf %b` (`\0ddd` or `\ddd`).
pub fn interpret_escapes_bytes(s: &str, oct_mode: u8, allow_stop_c: bool) -> (Vec<u8>, bool) {
    interpret_escapes_bytes_locale(s, oct_mode, allow_stop_c, false)
}

pub fn interpret_escapes_bytes_locale(
    s: &str,
    oct_mode: u8,
    allow_stop_c: bool,
    c_locale: bool,
) -> (Vec<u8>, bool) {
    let cs: Vec<char> = s.chars().collect();
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c != '\\' || i + 1 >= cs.len() {
            push_encoded_char_at(&cs, &mut i, &mut out);
            continue;
        }
        let e = cs[i + 1];
        i += 2;
        match e {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            'a' => out.push(0x07),
            'b' => out.push(0x08),
            'f' => out.push(0x0c),
            'v' => out.push(0x0b),
            'e' | 'E' => out.push(0x1b),
            '\\' => out.push(b'\\'),
            'c' if allow_stop_c => return (out, true),
            '0' if oct_mode >= 1 => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 3 && i < cs.len() && cs[i].is_digit(8) {
                    v = v * 8 + cs[i].to_digit(8).unwrap();
                    i += 1;
                    k += 1;
                }
                out.push((v & 0xff) as u8);
            }
            '0'..='7' if oct_mode != 1 => {
                let mut v = e.to_digit(8).unwrap();
                let mut k = 1;
                while k < 3 && i < cs.len() && cs[i].is_digit(8) {
                    v = v * 8 + cs[i].to_digit(8).unwrap();
                    i += 1;
                    k += 1;
                }
                out.push((v & 0xff) as u8);
            }
            'x' => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 2 && i < cs.len() && cs[i].is_ascii_hexdigit() {
                    v = v * 16 + cs[i].to_digit(16).unwrap();
                    i += 1;
                    k += 1;
                }
                if k == 0 {
                    out.extend_from_slice(b"\\x");
                } else {
                    out.push((v & 0xff) as u8);
                }
            }
            'u' | 'U' => {
                let max = if e == 'u' { 4 } else { 8 };
                let mut v = 0u32;
                let mut k = 0;
                while k < max && i < cs.len() && cs[i].is_ascii_hexdigit() {
                    v = v * 16 + cs[i].to_digit(16).unwrap();
                    i += 1;
                    k += 1;
                }
                if k == 0 {
                    out.push(b'\\');
                    push_unicode_char(&mut out, e);
                } else if c_locale && v >= 0x80 {
                    use std::fmt::Write as _;
                    let mut tmp = String::new();
                    if e == 'u' {
                        let _ = write!(tmp, "\\u{:04X}", v);
                    } else {
                        let _ = write!(tmp, "\\U{:08X}", v);
                    }
                    out.extend_from_slice(tmp.as_bytes());
                } else {
                    push_unicode_char(&mut out, char::from_u32(v).unwrap_or('?'));
                }
            }
            _ => {
                out.push(b'\\');
                i -= 1;
                push_encoded_char_at(&cs, &mut i, &mut out);
            }
        }
    }
    (out, false)
}
/// Parse and apply a POSIX symbolic mode string (`[ugoa]*([+-=][rwxXstugo]*)+`, comma-separated).
/// `empty_who_mask`: mask applied when `who` is omitted (e.g. `sh.umask` for `mkdir`, `0` for `umask`).
pub fn apply_symbolic_mode(
    cur: u32,
    spec: &str,
    empty_who_mask: u32,
    is_dir: bool,
) -> Result<u32, String> {
    if spec.is_empty() {
        return Err(format!("invalid mode: '{}'", spec));
    }
    let mut mode = cur;
    for clause in spec.split(',') {
        if clause.is_empty() {
            return Err(format!("invalid mode: '{}'", spec));
        }
        let bytes = clause.as_bytes();
        let mut i = 0;
        let mut who: u32 = 0;
        let mut who_explicit = false;
        while i < bytes.len() {
            match bytes[i] {
                b'u' => {
                    who |= 0o700;
                    who_explicit = true;
                    i += 1;
                }
                b'g' => {
                    who |= 0o070;
                    who_explicit = true;
                    i += 1;
                }
                b'o' => {
                    who |= 0o007;
                    who_explicit = true;
                    i += 1;
                }
                b'a' => {
                    who |= 0o777;
                    who_explicit = true;
                    i += 1;
                }
                _ => break,
            }
        }
        if !who_explicit {
            who = 0o777 & !empty_who_mask;
        }
        if i >= bytes.len() || !matches!(bytes[i], b'+' | b'-' | b'=') {
            return Err(format!("invalid mode: '{}'", spec));
        }
        while i < bytes.len() {
            let op = bytes[i];
            if !matches!(op, b'+' | b'-' | b'=') {
                return Err(format!("invalid mode: '{}'", spec));
            }
            i += 1;
            let mut perm: u32 = 0;
            let mut special: u32 = 0;
            while i < bytes.len() && !matches!(bytes[i], b'+' | b'-' | b'=') {
                match bytes[i] {
                    b'r' => perm |= 0o444,
                    b'w' => perm |= 0o222,
                    b'x' => perm |= 0o111,
                    b'X' => {
                        if is_dir || (mode & 0o111) != 0 {
                            perm |= 0o111;
                        }
                    }
                    b's' => {
                        if (who & 0o700) != 0 {
                            special |= 0o4000;
                        }
                        if (who & 0o070) != 0 {
                            special |= 0o2000;
                        }
                    }
                    b't' => {
                        if !who_explicit || (who & 0o007) != 0 {
                            special |= 0o1000;
                        }
                    }
                    b'u' => {
                        let bits = (mode >> 6) & 7;
                        perm |= (bits << 6) | (bits << 3) | bits;
                    }
                    b'g' => {
                        let bits = (mode >> 3) & 7;
                        perm |= (bits << 6) | (bits << 3) | bits;
                    }
                    b'o' => {
                        let bits = mode & 7;
                        perm |= (bits << 6) | (bits << 3) | bits;
                    }
                    _ => return Err(format!("invalid mode: '{}'", spec)),
                }
                i += 1;
            }
            let masked = (perm & who) | special;
            match op {
                b'+' => mode |= masked,
                b'-' => mode &= !masked,
                b'=' => {
                    let clear_special = if !who_explicit {
                        0o7000
                    } else {
                        let mut cs = 0;
                        if (who & 0o700) != 0 {
                            cs |= 0o4000;
                        }
                        if (who & 0o070) != 0 {
                            cs |= 0o2000;
                        }
                        if (who & 0o007) != 0 {
                            cs |= 0o1000;
                        }
                        cs
                    };
                    mode = (mode & !(who | clear_special)) | masked;
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(mode)
}
pub fn parse_hex_float_prefix(s: &str) -> Option<(f64, usize)> {
    parse_hex_float_prefix_dec(s, b'.')
}

fn parse_hex_float_prefix_dec(s: &str, dec_byte: u8) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    if i + 2 > b.len() || b[i] != b'0' || !matches!(b[i + 1], b'x' | b'X') {
        return None;
    }
    i += 2;
    let mut sig: u64 = 0;
    let mut bits_used: u32 = 0;
    let mut extra_exp: i64 = 0;
    let mut any_digit = false;
    let mut sticky = false;
    let mut push_nibble = |d: u8, is_frac: bool| {
        if sig == 0 && d == 0 {
            if is_frac {
                extra_exp -= 4;
            }
            return;
        }
        if bits_used <= 56 {
            sig = (sig << 4) | (d as u64);
            bits_used += 4;
            if is_frac {
                extra_exp -= 4;
            }
        } else {
            if d != 0 {
                sticky = true;
            }
            if !is_frac {
                extra_exp += 4;
            }
        }
    };
    while i < b.len() && b[i].is_ascii_hexdigit() {
        any_digit = true;
        let d = (b[i] as char).to_digit(16).unwrap() as u8;
        push_nibble(d, false);
        i += 1;
    }
    if i < b.len() && b[i] == dec_byte {
        i += 1;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            any_digit = true;
            let d = (b[i] as char).to_digit(16).unwrap() as u8;
            push_nibble(d, true);
            i += 1;
        }
    }
    if !any_digit {
        return None;
    }
    let mut p_exp: i64 = 0;
    if i < b.len() && matches!(b[i], b'p' | b'P') {
        let save = i;
        i += 1;
        let mut eneg = false;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            eneg = b[i] == b'-';
            i += 1;
        }
        let estart = i;
        while i < b.len() && b[i].is_ascii_digit() {
            p_exp = p_exp
                .saturating_mul(10)
                .saturating_add((b[i] - b'0') as i64);
            i += 1;
        }
        if i == estart {
            i = save;
            p_exp = 0;
        } else if eneg {
            p_exp = -p_exp;
        }
    }
    let mut val = if sig == 0 {
        0.0f64
    } else {
        let mut v = sig as f64;
        if sticky {
            v += 0.5;
        }
        let mut exp = p_exp.saturating_add(extra_exp);
        if exp > 2048 {
            f64::INFINITY
        } else if exp < -2048 {
            0.0
        } else {
            while exp > 1000 {
                v *= 2.0f64.powi(1000);
                exp -= 1000;
            }
            while exp < -1000 {
                v *= 2.0f64.powi(-1000);
                exp += 1000;
            }
            v * 2.0f64.powi(exp as i32)
        }
    };
    if neg {
        val = -val;
    }
    Some((val, i))
}
pub use fsh_runtime::numbers::{c_exp, c_general, c_hex_float, c_hex_float_f64};

pub(crate) fn is_seekable_file(f: &std::fs::File) -> bool {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(f.as_raw_fd(), &mut st) } != 0 {
            return false;
        }
        st.st_mode & libc::S_IFMT == libc::S_IFREG
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK};
        let h = f.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
        if unsafe { GetFileType(h) } != FILE_TYPE_DISK {
            return false;
        }
        // a directory handle is also FILE_TYPE_DISK; and make sure the handle really seeks
        f.metadata().map(|m| !m.is_dir()).unwrap_or(false)
            && std::io::Seek::stream_position(&mut &*f).is_ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = f;
        false
    }
}
