pub fn c_exp(v: f64, prec: usize, upper: bool, alt: bool) -> String {
    if v.is_nan() {
        return if upper { "NAN" } else { "nan" }.into();
    }
    if v.is_infinite() {
        return if upper { "INF" } else { "inf" }.into();
    }
    let prec = prec.min(1024);
    if v == 0.0 {
        let m = format!("{:.*}", prec, 0.0);
        let dot = if alt && prec == 0 { "." } else { "" };
        return format!("{}{}{}+00", m, dot, if upper { 'E' } else { 'e' });
    }
    let s = format!("{:.*e}", prec, v);
    let Some((m, e)) = s.split_once('e') else {
        return s;
    };
    let ev: i32 = e.parse().unwrap_or(0);
    let dot = if alt && prec == 0 && !m.contains('.') {
        "."
    } else {
        ""
    };
    format!(
        "{}{}{}{}{:02}",
        m,
        dot,
        if upper { 'E' } else { 'e' },
        if ev < 0 { '-' } else { '+' },
        ev.unsigned_abs()
    )
}

pub fn c_general(v: f64, prec: usize, upper: bool, alt: bool) -> String {
    if v.is_nan() {
        return if upper { "NAN" } else { "nan" }.into();
    }
    if v.is_infinite() {
        return if upper { "INF" } else { "inf" }.into();
    }
    let p = if prec == 0 { 1 } else { prec.min(1024) };
    if v == 0.0 {
        if alt {
            let mut s = String::with_capacity(p + 1);
            s.push_str("0.");
            for _ in 1..p {
                s.push('0');
            }
            return s;
        }
        return "0".into();
    }
    let exp = v.abs().log10().floor() as i32;
    // use exponent of rounded value
    let es = format!("{:.*e}", p - 1, v);
    let exp = es
        .split_once('e')
        .map(|(_, e)| e.parse::<i32>().unwrap_or(exp))
        .unwrap_or(exp);
    let mut s = if exp < -4 || exp >= p as i32 {
        c_exp(v, p - 1, upper, alt)
    } else {
        let mut f = format!("{:.*}", (p as i32 - 1 - exp).max(0) as usize, v);
        if alt && !f.contains('.') {
            f.push('.');
        }
        f
    };
    if !alt {
        if let Some(epos) = s.find(['e', 'E']) {
            let (m, e) = s.split_at(epos);
            let m = if m.contains('.') {
                m.trim_end_matches('0').trim_end_matches('.')
            } else {
                m
            };
            s = format!("{}{}", m, e);
        } else if s.contains('.') {
            s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        }
    }
    s
}

#[cold]
#[inline(never)]
pub fn c_hex_float(v: f64, prec: Option<usize>, upper: bool, alt: bool) -> String {
    c_hex_float_inner(
        v,
        prec,
        upper,
        alt,
        cfg!(all(target_os = "linux", target_arch = "x86_64")),
    )
}

#[cold]
#[inline(never)]
pub fn c_hex_float_f64(v: f64, prec: Option<usize>, upper: bool, alt: bool) -> String {
    c_hex_float_inner(v, prec, upper, alt, false)
}

#[cold]
#[inline(never)]
fn c_hex_float_inner(v: f64, prec: Option<usize>, upper: bool, alt: bool, x87_ld: bool) -> String {
    let hex_digits = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let px = if upper { "0X" } else { "0x" };
    let pp = if upper { 'P' } else { 'p' };
    if v == 0.0 {
        let mut s = String::from(px);
        s.push('0');
        if let Some(p) = prec {
            if p > 0 || alt {
                s.push('.');
                for _ in 0..p {
                    s.push('0');
                }
            }
        } else if alt {
            s.push('.');
        }
        s.push(pp);
        s.push_str("+0");
        return s;
    }
    let bits = v.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac_bits = bits & ((1u64 << 52) - 1);
    let (mut exp, mut sig) = if exp_bits == 0 {
        let mut s = frac_bits;
        let mut e = -1022i32;
        while (s & (1u64 << 52)) == 0 {
            s <<= 1;
            e -= 1;
        }
        (e, s)
    } else {
        (exp_bits - 1023, (1u64 << 52) | frac_bits)
    };
    // On Linux x86_64, bash's printf uses 80-bit long double where the leading hex digit is 8..f.
    if x87_ld {
        sig <<= 3;
        exp -= 3;
    }
    // sig now has leading hex digit in bits 52..55 and 13 fractional hex nibbles in bits 0..51.
    let mut lead = ((sig >> 52) & 0xf) as u8;
    let mut frac = sig & ((1u64 << 52) - 1);
    let mut nibs = [0u8; 13];
    let mut nib_len = 13usize;
    let mut extra_zeros = 0usize;
    if let Some(p) = prec {
        if p < 13 {
            let rem_bits = (13 - p) * 4;
            let mask = (1u64 << rem_bits) - 1;
            let half = 1u64 << (rem_bits - 1);
            let rem = frac & mask;
            let kept = frac >> rem_bits;
            let round_up =
                rem > half || (rem == half && ((kept & 1) == 1 || (p == 0 && (lead & 1) == 1)));
            if round_up {
                let inc = kept + 1;
                if p == 0 || inc >= (1u64 << (p * 4)) {
                    lead += 1;
                    frac = 0;
                } else {
                    frac = inc << rem_bits;
                }
                if lead >= 16 {
                    lead >>= 4;
                    exp += 4;
                }
            }
            nib_len = p;
        } else {
            extra_zeros = p - 13;
        }
    }
    for (idx, slot) in nibs.iter_mut().enumerate() {
        *slot = ((frac >> ((12 - idx) * 4)) & 0xf) as u8;
    }
    if prec.is_none() {
        while nib_len > 0 && nibs[nib_len - 1] == 0 {
            nib_len -= 1;
        }
    }
    let mut s = String::with_capacity(24 + extra_zeros);
    s.push_str(px);
    s.push(hex_digits[lead as usize] as char);
    if nib_len > 0 || extra_zeros > 0 || alt {
        s.push('.');
        for &n in &nibs[..nib_len] {
            s.push(hex_digits[n as usize] as char);
        }
        for _ in 0..extra_zeros {
            s.push('0');
        }
    }
    s.push(pp);
    s.push(if exp < 0 { '-' } else { '+' });
    s.push_str(&exp.unsigned_abs().to_string());
    s
}
