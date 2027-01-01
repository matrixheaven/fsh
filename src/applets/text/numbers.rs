use super::*;

// ========================================================================= seq

fn dec_places(s: &str) -> usize {
    match s.split_once('.') {
        Some((_, f)) => f.bytes().take_while(|b| b.is_ascii_digit()).count(),
        None => 0,
    }
}

fn seq_looks_like_number(a: &str) -> bool {
    let rest = a.strip_prefix('-').unwrap_or(a);
    let b = rest.as_bytes();
    matches!(b.first(), Some(b'0'..=b'9') | Some(b'.'))
}

/// Exact decimal representation `(mantissa, exp10, print_prec)` where value = `mantissa * 10^exp10`.
fn parse_seq_decimal(s: &str) -> Option<(i128, i32, usize)> {
    let t = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() || t != t.trim_end_matches(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    let (neg, body) = if let Some(b) = t.strip_prefix('-') {
        (true, b)
    } else if let Some(b) = t.strip_prefix('+') {
        (false, b)
    } else {
        (false, t)
    };
    if body.starts_with("0x") || body.starts_with("0X") {
        return None;
    }
    let (mant_part, exp_part) = match body.find(['e', 'E']) {
        Some(pos) => (&body[..pos], Some(&body[pos + 1..])),
        None => (body, None),
    };
    let (int_part, frac_part) = match mant_part.find('.') {
        Some(pos) => (&mant_part[..pos], Some(&mant_part[pos + 1..])),
        None => (mant_part, None),
    };
    if int_part.is_empty() && frac_part.map_or(true, str::is_empty) {
        return None;
    }
    if !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(fp) = frac_part {
        if !fp.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let exp_val: i32 = match exp_part {
        None => 0,
        Some(ep) => {
            if ep.is_empty() { return None; }
            let eb = ep.strip_prefix('+').or_else(|| ep.strip_prefix('-')).unwrap_or(ep);
            if eb.is_empty() || !eb.bytes().all(|b| b.is_ascii_digit()) { return None; }
            ep.parse::<i32>().ok()?
        }
    };
    let frac_len = frac_part.map_or(0, str::len) as i32;
    let mut digits = String::with_capacity(int_part.len() + frac_len as usize);
    digits.push_str(int_part);
    if let Some(fp) = frac_part {
        digits.push_str(fp);
    }
    let trimmed = digits.trim_start_matches('0');
    let mut mag: i128 = 0;
    for b in trimmed.bytes() {
        mag = mag.checked_mul(10)?.checked_add((b - b'0') as i128)?;
    }
    let mant = if neg { mag.checked_neg()? } else { mag };
    let exp10 = exp_val.checked_sub(frac_len)?;
    let print_prec = if exp10 < 0 { (-exp10) as usize } else { 0 };
    Some((mant, exp10, print_prec))
}

fn pow10_i128(n: u32) -> Option<i128> {
    10i128.checked_pow(n)
}

fn fmt_scaled_i128(v: i128, scale_div: i128, prec: usize, width: usize, comma_dec: bool, force_neg: bool) -> String {
    let q = v / scale_div;
    let neg = q < 0 || force_neg;
    let u = q.unsigned_abs();
    let dec = if comma_dec { ',' } else { '.' };
    let body = if prec == 0 {
        u.to_string()
    } else {
        let p10 = 10u128.pow(prec as u32);
        format!("{}{}{:0p$}", u / p10, dec, u % p10, p = prec)
    };
    let total_len = body.len() + usize::from(neg);
    if width > total_len {
        let mut out = String::with_capacity(width);
        if neg { out.push('-'); }
        for _ in 0..(width - total_len) { out.push('0'); }
        out.push_str(&body);
        out
    } else if neg {
        format!("-{}", body)
    } else {
        body
    }
}

fn parse_seq_f64(s: &str) -> Option<(f64, bool)> {
    let t = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() || t != t.trim_end_matches(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    if let Some((v, n)) = crate::builtins::parse_hex_float_prefix(t) {
        if n == t.len() && v.is_finite() {
            return Some((v, true));
        }
        return None;
    }
    let v = t.parse::<f64>().ok()?;
    if !v.is_nan() { Some((v, false)) } else { None }
}

struct SeqFmt {
    prefix: String,
    suffix: String,
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
    spec: char,
}

fn parse_seq_fmt(fmt: &str) -> Result<SeqFmt, String> {
    let cs: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    let mut prefix = String::new();
    let mut suffix = String::new();
    let mut found: Option<(bool, bool, bool, bool, bool, usize, Option<usize>, char)> = None;
    while i < cs.len() {
        if cs[i] != '%' {
            if found.is_none() { prefix.push(cs[i]); } else { suffix.push(cs[i]); }
            i += 1;
            continue;
        }
        if i + 1 < cs.len() && cs[i + 1] == '%' {
            if found.is_none() { prefix.push('%'); } else { suffix.push('%'); }
            i += 2;
            continue;
        }
        if found.is_some() {
            return Err(format!("seq: format '{}' has too many % directives\n", fmt));
        }
        let mut j = i + 1;
        let (mut left, mut plus, mut space, mut alt, mut zero) = (false, false, false, false, false);
        while j < cs.len() {
            match cs[j] {
                '-' => left = true,
                '+' => plus = true,
                ' ' => space = true,
                '#' => alt = true,
                '0' => zero = true,
                '\'' => {}
                _ => break,
            }
            j += 1;
        }
        let ws = j;
        while j < cs.len() && cs[j].is_ascii_digit() { j += 1; }
        let width: usize = if j > ws { cs[ws..j].iter().collect::<String>().parse().unwrap_or(0).min(1024 * 1024) } else { 0 };
        let mut prec: Option<usize> = None;
        if j < cs.len() && cs[j] == '.' {
            j += 1;
            let ps = j;
            while j < cs.len() && cs[j].is_ascii_digit() { j += 1; }
            prec = Some(if j > ps { cs[ps..j].iter().collect::<String>().parse().unwrap_or(0).min(1024) } else { 0 });
        }
        if j < cs.len() && cs[j] == 'L' {
            j += 1;
        }
        if j >= cs.len() {
            return Err(format!("seq: format '{}' ends in %\n", fmt));
        }
        let spec = cs[j];
        if !matches!(spec, 'a' | 'A' | 'e' | 'E' | 'f' | 'F' | 'g' | 'G') {
            return Err(format!("seq: format '{}' has unknown %{} directive\n", fmt, spec));
        }
        found = Some((left, plus, space, alt, zero, width, prec, spec));
        i = j + 1;
    }
    match found {
        Some((left, plus, space, alt, zero, width, prec, spec)) => Ok(SeqFmt {
            prefix, suffix, left, plus, space, alt, zero, width, prec, spec,
        }),
        None => Err(format!("seq: format '{}' has no % directive\n", fmt)),
    }
}

fn format_seq_f_into(sf: &SeqFmt, v: f64, comma_dec: bool, dst: &mut Vec<u8>) {
    let p = sf.prec.unwrap_or(6).min(1024);
    let mut num = match sf.spec {
        'f' | 'F' if p == 0 && sf.alt => format!("{:.0}.", v.abs()),
        'f' | 'F' => format!("{:.*}", p, v.abs()),
        'e' | 'E' => crate::builtins::c_exp(v.abs(), p, sf.spec == 'E', sf.alt),
        'a' | 'A' => crate::builtins::c_hex_float(v.abs(), sf.prec, sf.spec == 'A', sf.alt),
        _ => crate::builtins::c_general(v.abs(), p, sf.spec == 'G', sf.alt),
    };
    if comma_dec && num.contains('.') {
        num = num.replace('.', ",");
    }
    let sign: &[u8] = if v.is_sign_negative() && !v.is_nan() {
        b"-"
    } else if sf.plus {
        b"+"
    } else if sf.space {
        b" "
    } else {
        b""
    };
    let nb = num.as_bytes();
    let body_len = sign.len() + nb.len();
    let zero_pad = sf.zero && !sf.left && v.is_finite();
    dst.extend_from_slice(sf.prefix.as_bytes());
    if body_len < sf.width {
        let pad_len = sf.width - body_len;
        if zero_pad {
            dst.extend_from_slice(sign);
            if matches!(sf.spec, 'a' | 'A') && nb.len() >= 2 {
                dst.extend_from_slice(&nb[..2]);
                dst.resize(dst.len() + pad_len, b'0');
                dst.extend_from_slice(&nb[2..]);
            } else {
                dst.resize(dst.len() + pad_len, b'0');
                dst.extend_from_slice(nb);
            }
        } else if sf.left {
            dst.extend_from_slice(sign);
            dst.extend_from_slice(nb);
            dst.resize(dst.len() + pad_len, b' ');
        } else {
            dst.resize(dst.len() + pad_len, b' ');
            dst.extend_from_slice(sign);
            dst.extend_from_slice(nb);
        }
    } else {
        dst.extend_from_slice(sign);
        dst.extend_from_slice(nb);
    }
    dst.extend_from_slice(sf.suffix.as_bytes());
}

#[inline]
fn push_seq_i64_fmt(sf: &SeqFmt, cur: i64, dst: &mut Vec<u8>) {
    let mut nbuf = [0u8; 24];
    let sign: &[u8] = if cur < 0 {
        b"-"
    } else if sf.plus {
        b"+"
    } else if sf.space {
        b" "
    } else {
        b""
    };
    let mut u = cur.unsigned_abs();
    let mut p = nbuf.len();
    loop {
        p -= 1;
        nbuf[p] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 { break; }
    }
    let digits = &nbuf[p..];
    let body_len = sign.len() + digits.len();
    dst.extend_from_slice(sf.prefix.as_bytes());
    if body_len < sf.width {
        let pad_len = sf.width - body_len;
        if sf.zero && !sf.left {
            dst.extend_from_slice(sign);
            dst.resize(dst.len() + pad_len, b'0');
            dst.extend_from_slice(digits);
        } else if sf.left {
            dst.extend_from_slice(sign);
            dst.extend_from_slice(digits);
            dst.resize(dst.len() + pad_len, b' ');
        } else {
            dst.resize(dst.len() + pad_len, b' ');
            dst.extend_from_slice(sign);
            dst.extend_from_slice(digits);
        }
    } else {
        dst.extend_from_slice(sign);
        dst.extend_from_slice(digits);
    }
    dst.extend_from_slice(sf.suffix.as_bytes());
}

fn seq_raw_width(raw: &str, prec: usize) -> usize {
    let s = raw.trim();
    let s = s.strip_prefix('+').unwrap_or(s);
    if s.contains(['e', 'E', 'x', 'X']) {
        return 0;
    }
    let int_part = s.split(['.', ',']).next().unwrap_or(s);
    int_part.len() + if prec > 0 { 1 + prec } else { 0 }
}

fn push_seq_i128_fmt(sf: &SeqFmt, cur: i128, comma_dec: bool, dst: &mut Vec<u8>) {
    let mut nbuf = [0u8; 44];
    let sign: &[u8] = if cur < 0 {
        b"-"
    } else if sf.plus {
        b"+"
    } else if sf.space {
        b" "
    } else {
        b""
    };
    let mut u = cur.unsigned_abs();
    let mut p = nbuf.len();
    loop {
        p -= 1;
        nbuf[p] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 { break; }
    }
    let digits = &nbuf[p..];
    let prec = sf.prec.unwrap_or(6).min(1024);
    let has_dot = prec > 0 || sf.alt;
    let dec_b = if comma_dec { b',' } else { b'.' };
    let body_len = sign.len() + digits.len() + usize::from(has_dot) + prec;
    dst.extend_from_slice(sf.prefix.as_bytes());
    let write_num = |dst: &mut Vec<u8>| {
        dst.extend_from_slice(digits);
        if has_dot {
            dst.push(dec_b);
            if prec > 0 {
                dst.resize(dst.len() + prec, b'0');
            }
        }
    };
    if body_len < sf.width {
        let pad_len = sf.width - body_len;
        if sf.zero && !sf.left {
            dst.extend_from_slice(sign);
            dst.resize(dst.len() + pad_len, b'0');
            write_num(dst);
        } else if sf.left {
            dst.extend_from_slice(sign);
            write_num(dst);
            dst.resize(dst.len() + pad_len, b' ');
        } else {
            dst.resize(dst.len() + pad_len, b' ');
            dst.extend_from_slice(sign);
            write_num(dst);
        }
    } else {
        dst.extend_from_slice(sign);
        write_num(dst);
    }
    dst.extend_from_slice(sf.suffix.as_bytes());
}

#[inline(never)]
pub fn seq_with_locale(args: &[String], io: &Io, comma_dec: bool) -> i32 {
    let mut sep = "\n".to_string();
    let mut equal_w = false;
    let mut fmt_str: Option<String> = None;
    let mut nums = Vec::new();
    let mut i = 0;
    let mut done = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
            i += 1;
            continue;
        }
        if !done && a.starts_with('-') && a.len() > 1 && !seq_looks_like_number(a) {
            if a == "--equal-width" {
                equal_w = true;
            } else if a == "--separator" {
                i += 1;
                match args.get(i) {
                    Some(v) => sep = v.clone(),
                    None => { io.err("seq: option '--separator' requires an argument\n"); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--separator=") {
                sep = v.to_string();
            } else if a == "--format" {
                i += 1;
                match args.get(i) {
                    Some(v) => fmt_str = Some(v.clone()),
                    None => { io.err("seq: option '--format' requires an argument\n"); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--format=") {
                fmt_str = Some(v.to_string());
            } else if !a.starts_with("--") {
                let mut chars = a[1..].chars();
                while let Some(c) = chars.next() {
                    match c {
                        'w' => equal_w = true,
                        's' => {
                            let rest = chars.as_str();
                            if !rest.is_empty() {
                                sep = rest.to_string();
                            } else {
                                i += 1;
                                match args.get(i) {
                                    Some(v) => sep = v.clone(),
                                    None => { io.err("seq: option requires an argument -- 's'\n"); return 1; }
                                }
                            }
                            break;
                        }
                        'f' => {
                            let rest = chars.as_str();
                            if !rest.is_empty() {
                                fmt_str = Some(rest.to_string());
                            } else {
                                i += 1;
                                match args.get(i) {
                                    Some(v) => fmt_str = Some(v.clone()),
                                    None => { io.err("seq: option requires an argument -- 'f'\n"); return 1; }
                                }
                            }
                            break;
                        }
                        _ => {
                            crate::applets::err_invalid_opt(io, "seq", c);
                            return 1;
                        }
                    }
                }
            } else {
                crate::applets::err_unrec_opt(io, "seq", a);
                return 1;
            }
            i += 1;
            continue;
        }
        // GNU seq stops option parsing at the first operand (`+f:s:w`).
        done = true;
        nums.push(a.to_string());
        i += 1;
    }
    if nums.is_empty() || nums.len() > 3 {
        io.err("seq: invalid number of operands\n");
        return 1;
    }
    if equal_w && fmt_str.is_some() {
        io.err("seq: format string may not be specified when printing equal width strings\n");
        return 1;
    }
    let parsed_fmt = match fmt_str {
        Some(ref f) => match parse_seq_fmt(f) {
            Ok(sf) => Some(sf),
            Err(e) => { io.err(&e); return 1; }
        },
        None => None,
    };
    let (s_first, s_step, s_last) = match nums.len() {
        1 => ("1", "1", nums[0].as_str()),
        2 => (nums[0].as_str(), "1", nums[1].as_str()),
        _ => (nums[0].as_str(), nums[1].as_str(), nums[2].as_str()),
    };

    let Some(mut out) = out_writer(io) else { return 1 };

    // Exact decimal / i128 path (handles integers > i64::MAX, fixed-point > 2^53, scientific notation,
    // and exact decimal endpoint comparisons without floating-point drift).
    if parsed_fmt.is_none() {
        if let (Some((mf, ef, pf)), Some((ms, es, ps)), Some((ml, el, _pl))) =
            (parse_seq_decimal(s_first), parse_seq_decimal(s_step), parse_seq_decimal(s_last))
        {
            let common_exp = ef.min(es).min(el).min(0);
            let scale = (-common_exp) as u32;
            let df = (ef - common_exp) as u32;
            let ds = (es - common_exp) as u32;
            let dl = (el - common_exp) as u32;
            if scale <= 30 {
                if let (Some(p_f), Some(p_s), Some(p_l)) = (pow10_i128(df), pow10_i128(ds), pow10_i128(dl)) {
                    if let (Some(first), Some(step), Some(last)) = (mf.checked_mul(p_f), ms.checked_mul(p_s), ml.checked_mul(p_l)) {
                        if step == 0 {
                            io.err("seq: invalid Zero increment value: '0'\n");
                            return 1;
                        }
                        let prec = pf.max(ps);
                        let scale_div = pow10_i128(scale - prec as u32).unwrap_or(1);
                        let first_neg_zero = first == 0 && s_first.trim_start().starts_with('-');
                        let width = if equal_w {
                            let wf = fmt_scaled_i128(first, scale_div, prec, 0, comma_dec, first_neg_zero).len();
                            let wl = fmt_scaled_i128(last, scale_div, prec, 0, comma_dec, false).len();
                            wf.max(wl).max(seq_raw_width(s_first, prec)).max(seq_raw_width(s_last, prec))
                        } else {
                            0
                        };
                        // Ultra-fast batch i64 path for common integer `seq 1 N`
                        if scale == 0 && !equal_w && !first_neg_zero && sep == "\n" && step > 0 {
                            if let (Ok(f64i), Ok(s64i), Ok(l64i)) = (i64::try_from(first), i64::try_from(step), i64::try_from(last)) {
                                let mut cur = f64i;
                                let mut buf = [0u8; 24];
                                let r = (|| -> std::io::Result<()> {
                                    let mut batch = [0u8; 4096];
                                    let mut bpos = 0usize;
                                    while cur <= l64i {
                                        let s = fmt_i64(&mut buf, cur);
                                        if bpos + s.len() + 1 > batch.len() {
                                            out.write_all(&batch[..bpos])?;
                                            bpos = 0;
                                        }
                                        batch[bpos..bpos + s.len()].copy_from_slice(s);
                                        bpos += s.len();
                                        batch[bpos] = b'\n';
                                        bpos += 1;
                                        cur = match cur.checked_add(s64i) { Some(n) => n, None => break };
                                    }
                                    if bpos > 0 { out.write_all(&batch[..bpos])?; }
                                    out.flush()
                                })();
                                return finish_w(r, 0);
                            }
                        }
                        let mut cur = first;
                        let mut first_out = true;
                        let r = (|| -> std::io::Result<()> {
                            while (step > 0 && cur <= last) || (step < 0 && cur >= last) {
                                if !first_out { out.write_all(sep.as_bytes())?; }
                                let is_first = first_out;
                                first_out = false;
                                let s = fmt_scaled_i128(cur, scale_div, prec, width, comma_dec, is_first && first_neg_zero);
                                out.write_all(s.as_bytes())?;
                                cur = match cur.checked_add(step) { Some(n) => n, None => break };
                            }
                            if !first_out { out.write_all(b"\n")?; }
                            out.flush()
                        })();
                        return finish_w(r, 0);
                    }
                }
            }
        }
    }

    // Fast zero-allocation batch integer path for `seq -f` (e.g. `seq -f 'item_%06g' 1 300000`
    // or `seq -f '%05.0f' 1 300000`) whenever exact integers stay strictly inside `%g`/`%.0f` range.
    if let Some(ref sf) = parsed_fmt {
        if !sf.alt {
            if let (Some((mf, ef, _)), Some((ms, es, _)), Some((ml, el, _))) =
                (parse_seq_decimal(s_first), parse_seq_decimal(s_step), parse_seq_decimal(s_last))
            {
                if ef >= 0 && es >= 0 && el >= 0 && ef <= 15 && es <= 15 && el <= 15 {
                    if let (Some(pf), Some(ps), Some(pl)) =
                        (pow10_i128(ef as u32), pow10_i128(es as u32), pow10_i128(el as u32))
                    {
                        if let (Some(f128), Some(s128), Some(l128)) =
                            (mf.checked_mul(pf), ms.checked_mul(ps), ml.checked_mul(pl))
                        {
                            if let (Ok(fi), Ok(si), Ok(li)) =
                                (i64::try_from(f128), i64::try_from(s128), i64::try_from(l128))
                            {
                                let neg_zero = (fi == 0 && s_first.trim_start().starts_with('-'))
                                    || (si == 0 && s_step.trim_start().starts_with('-'));
                                let int_fmt_ok = if si == 0 || neg_zero {
                                    false
                                } else if matches!(sf.spec, 'f' | 'F') && sf.prec == Some(0) {
                                    true
                                } else if matches!(sf.spec, 'g' | 'G') {
                                    let p = sf.prec.unwrap_or(6).max(1);
                                    if p <= 15 {
                                        let lim = 10u64.pow(p as u32);
                                        fi.unsigned_abs() < lim && li.unsigned_abs() < lim
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };
                                if int_fmt_ok {
                                    let sep_b = sep.as_bytes();
                                    let mut batch: Vec<u8> = Vec::with_capacity(8192 + sf.prefix.len() + sf.suffix.len() + sf.width + 64);
                                    let mut cur = fi;
                                    let mut first_out = true;
                                    let r = (|| -> std::io::Result<()> {
                                        while (si > 0 && cur <= li) || (si < 0 && cur >= li) {
                                            if !first_out {
                                                batch.extend_from_slice(sep_b);
                                            }
                                            first_out = false;
                                            push_seq_i64_fmt(sf, cur, &mut batch);
                                            if batch.len() >= 8192 {
                                                out.write_all(&batch)?;
                                                batch.clear();
                                            }
                                            cur = match cur.checked_add(si) { Some(n) => n, None => break };
                                        }
                                        if !first_out {
                                            batch.push(b'\n');
                                        }
                                        if !batch.is_empty() {
                                            out.write_all(&batch)?;
                                        }
                                        out.flush()
                                    })();
                                    return finish_w(r, 0);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Exact decimal `i128` driver for `seq -f` (eliminates float endpoint drift such as
        // `seq -f %.1f 0 0.1 0.3` and >2^53 precision loss on `seq -f %.0f`).
        if let (Some((mf, ef, _)), Some((ms, es, _)), Some((ml, el, _))) =
            (parse_seq_decimal(s_first), parse_seq_decimal(s_step), parse_seq_decimal(s_last))
        {
            let common_exp = ef.min(es).min(el).min(0);
            let scale = (-common_exp) as u32;
            let df = (ef - common_exp) as u32;
            let ds = (es - common_exp) as u32;
            let dl = (el - common_exp) as u32;
            if scale <= 30 {
                if let (Some(p_f), Some(p_s), Some(p_l)) = (pow10_i128(df), pow10_i128(ds), pow10_i128(dl)) {
                    if let (Some(first), Some(step), Some(last)) = (mf.checked_mul(p_f), ms.checked_mul(p_s), ml.checked_mul(p_l)) {
                        if step == 0 {
                            io.err("seq: invalid Zero increment value: '0'\n");
                            return 1;
                        }
                        let exact_int_f = scale == 0 && matches!(sf.spec, 'f' | 'F');
                        let first_neg_zero = first == 0 && s_first.trim_start().starts_with('-');
                        let scale_div_f64 = 10_f64.powi(scale as i32);
                        let sep_b = sep.as_bytes();
                        let mut batch: Vec<u8> = Vec::with_capacity(8192);
                        let mut cur = first;
                        let mut first_out = true;
                        let r = (|| -> std::io::Result<()> {
                            while (step > 0 && cur <= last) || (step < 0 && cur >= last) {
                                if !first_out {
                                    batch.extend_from_slice(sep_b);
                                }
                                let is_first = first_out;
                                first_out = false;
                                if exact_int_f && !(is_first && first_neg_zero) {
                                    push_seq_i128_fmt(sf, cur, comma_dec, &mut batch);
                                } else {
                                    let v = if is_first && first_neg_zero {
                                        -0.0
                                    } else {
                                        (cur as f64) / scale_div_f64
                                    };
                                    format_seq_f_into(sf, v, comma_dec, &mut batch);
                                }
                                if batch.len() >= 8192 {
                                    out.write_all(&batch)?;
                                    batch.clear();
                                }
                                cur = match cur.checked_add(step) { Some(n) => n, None => break };
                            }
                            if !first_out {
                                batch.push(b'\n');
                            }
                            if !batch.is_empty() {
                                out.write_all(&batch)?;
                            }
                            out.flush()
                        })();
                        return finish_w(r, 0);
                    }
                }
            }
        }
    }

    // Float / -f / hex-float path
    let (first, h1, step, h2, last, h3) = match (parse_seq_f64(s_first), parse_seq_f64(s_step), parse_seq_f64(s_last)) {
        (Some((a, ha)), Some((b, hb)), Some((c, hc))) => (a, ha, b, hb, c, hc),
        _ => {
            let bad = if parse_seq_f64(s_first).is_none() { s_first } else if parse_seq_f64(s_step).is_none() { s_step } else { s_last };
            crate::applets::err_val(io, "seq", "invalid floating point argument:", &(bad));
            return 1;
        }
    };
    if step == 0.0 {
        io.err("seq: invalid Zero increment value\n");
        return 1;
    }
    let any_hex = h1 || h2 || h3;
    let prec = if any_hex {
        0
    } else {
        let p1 = parse_seq_decimal(s_first).map_or_else(|| dec_places(s_first), |x| x.2);
        let p2 = parse_seq_decimal(s_step).map_or_else(|| dec_places(s_step), |x| x.2);
        p1.max(p2)
    };
    let width = if equal_w && !any_hex {
        format!("{:.p$}", first, p = prec)
            .len()
            .max(format!("{:.p$}", last, p = prec).len())
            .max(seq_raw_width(s_first, prec))
            .max(seq_raw_width(s_last, prec))
    } else {
        0
    };
    let mut k = 0i64;
    let mut first_out = true;
    let sep_b = sep.as_bytes();
    let mut batch: Vec<u8> = Vec::with_capacity(8192);
    let r = (|| -> std::io::Result<()> {
        loop {
            let v = if k == 0 { first } else { first + (k as f64) * step };
            if v.is_nan() || (step > 0.0 && v > last) || (step < 0.0 && v < last) {
                break;
            }
            if !first_out { batch.extend_from_slice(sep_b); }
            first_out = false;
            if let Some(ref sf) = parsed_fmt {
                format_seq_f_into(sf, v, comma_dec, &mut batch);
            } else if any_hex {
                let mut s = if v.is_sign_negative() && v != 0.0 {
                    format!("-{}", crate::builtins::c_general(v.abs(), 6, false, false))
                } else {
                    crate::builtins::c_general(v.abs(), 6, false, false)
                };
                if comma_dec { s = s.replace('.', ","); }
                batch.extend_from_slice(s.as_bytes());
            } else if equal_w {
                let mut s = format!("{:0w$.p$}", v, w = width, p = prec);
                if comma_dec { s = s.replace('.', ","); }
                batch.extend_from_slice(s.as_bytes());
            } else {
                let mut s = format!("{:.p$}", v, p = prec);
                if comma_dec { s = s.replace('.', ","); }
                batch.extend_from_slice(s.as_bytes());
            }
            if batch.len() >= 8192 {
                out.write_all(&batch)?;
                batch.clear();
            }
            k += 1;
            if k > 100_000_000 { break; }
            if first + (k as f64) * step == v { break; }
        }
        if !first_out { batch.push(b'\n'); }
        if !batch.is_empty() { out.write_all(&batch)?; }
        out.flush()
    })();
    finish_w(r, 0)
}

pub(super) fn fmt_i64(buf: &mut [u8; 24], v: i64) -> &[u8] {
    let neg = v < 0;
    let mut u = v.unsigned_abs();
    let mut p = buf.len();
    loop {
        p -= 1;
        buf[p] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 { break; }
    }
    if neg { p -= 1; buf[p] = b'-'; }
    &buf[p..]
}
