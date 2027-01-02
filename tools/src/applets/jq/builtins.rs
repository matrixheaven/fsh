use super::*;

#[inline(never)]
pub(super) fn jq_index_positions(hay: &J, needle: &J) -> Result<Vec<usize>, JE> {
    match (hay, needle) {
        (J::Str(s), J::Str(pat)) => {
            if pat.is_empty() {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            let pbytes = pat.as_bytes();
            let sbytes = s.as_bytes();
            let mut char_idx = 0usize;
            for (bi, _) in s.char_indices() {
                if bi + pbytes.len() <= sbytes.len() && &sbytes[bi..bi + pbytes.len()] == pbytes {
                    out.push(char_idx);
                }
                char_idx += 1;
            }
            Ok(out)
        }
        (J::Arr(a), J::Arr(sub)) => {
            if sub.is_empty() || sub.len() > a.len() {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            for i in 0..=a.len() - sub.len() {
                if a[i..i + sub.len()].iter().zip(sub.iter()).all(|(x, y)| cmp(x, y).is_eq()) {
                    out.push(i);
                }
            }
            Ok(out)
        }
        (J::Arr(a), item) => {
            let mut out = Vec::new();
            for (i, x) in a.iter().enumerate() {
                if cmp(x, item).is_eq() {
                    out.push(i);
                }
            }
            Ok(out)
        }
        (J::Null, _) => Ok(Vec::new()),
        _ => Err(format!("Cannot index {} with {}", hay.kind(), needle.kind()).into()),
    }
}

pub(super) fn jq_val_to_path_segs(pv: &J) -> Result<Path, JE> {
    let J::Arr(a) = pv else {
        return Err("Path must be specified as an array".to_string().into());
    };
    let mut segs = Vec::with_capacity(a.len());
    for item in a.iter() {
        match item {
            J::Str(_) | J::Num(..) => segs.push(PathSeg::Key(item.clone())),
            other => return Err(format!("Cannot index with {}", other.kind()).into()),
        }
    }
    Ok(segs)
}

pub(super) fn jq_emit_paths(
    v: &J,
    cur: &mut Vec<J>,
    pred: Option<&F>,
    env: &Env,
    out: &mut dyn FnMut(J) -> R,
) -> R {
    if cur.len() > MAX_EVAL_DEPTH as usize {
        return Err(JE::from(format!(
            "filter nested too deeply when evaluated (more than {} levels)",
            MAX_EVAL_DEPTH
        )));
    }
    match v {
        J::Arr(a) => {
            for (i, x) in a.iter().enumerate() {
                cur.push(J::num(i as f64));
                let emit = match pred {
                    None => true,
                    Some(f) => collect(f, x, env)?.iter().any(J::truthy),
                };
                if emit {
                    out(J::Arr(Rc::new(cur.clone())))?;
                }
                jq_emit_paths(x, cur, pred, env, out)?;
                cur.pop();
            }
        }
        J::Obj(o) => {
            for (k, x) in o.iter() {
                cur.push(J::Str(k.clone()));
                let emit = match pred {
                    None => true,
                    Some(f) => collect(f, x, env)?.iter().any(J::truthy),
                };
                if emit {
                    out(J::Arr(Rc::new(cur.clone())))?;
                }
                jq_emit_paths(x, cur, pred, env, out)?;
                cur.pop();
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn jq_walk(v: &J, f: &F, env: &Env, depth: usize, out: &mut dyn FnMut(J) -> R) -> R {
    if depth > MAX_EVAL_DEPTH as usize {
        return Err(JE::from(format!(
            "filter nested too deeply when evaluated (more than {} levels)",
            MAX_EVAL_DEPTH
        )));
    }
    let transformed = match v {
        J::Arr(a) => {
            let mut items = Vec::with_capacity(a.len());
            for x in a.iter() {
                jq_walk(x, f, env, depth + 1, &mut |y| {
                    items.push(y);
                    Ok(())
                })?;
            }
            J::Arr(Rc::new(items))
        }
        J::Obj(o) => {
            let mut obj = JObj::with_capacity(o.len());
            for (k, x) in o.iter() {
                let mut val = None;
                jq_walk(x, f, env, depth + 1, &mut |y| {
                    if val.is_none() {
                        val = Some(y);
                    }
                    Ok(())
                })?;
                if let Some(yv) = val {
                    obj.insert(k.clone(), yv);
                }
            }
            J::Obj(Rc::new(obj))
        }
        other => other.clone(),
    };
    eval(f, &transformed, env, out)
}

pub(super) fn jq_tostream(v: &J, path: &mut Vec<J>, out: &mut dyn FnMut(J) -> R) -> R {
    match v {
        J::Arr(a) if !a.is_empty() => {
            for (idx, item) in a.iter().enumerate() {
                path.push(J::num(idx as f64));
                jq_tostream(item, path, out)?;
                path.pop();
            }
            path.push(J::num((a.len() - 1) as f64));
            let close = J::Arr(Rc::new(vec![J::Arr(Rc::new(path.clone()))]));
            path.pop();
            out(close)
        }
        J::Obj(o) if !o.is_empty() => {
            let mut last_k: Option<Rc<str>> = None;
            for (k, val) in o.iter() {
                last_k = Some(k.clone());
                path.push(J::Str(k.clone()));
                jq_tostream(val, path, out)?;
                path.pop();
            }
            if let Some(lk) = last_k {
                path.push(J::Str(lk));
                let close = J::Arr(Rc::new(vec![J::Arr(Rc::new(path.clone()))]));
                path.pop();
                out(close)?;
            }
            Ok(())
        }
        _ => out(J::Arr(Rc::new(vec![J::Arr(Rc::new(path.clone())), v.clone()]))),
    }
}

pub(super) fn jq_fromstream(stream: &F, v: &J, env: &Env, out: &mut dyn FnMut(J) -> R) -> R {
    let mut acc: Option<J> = None;
    eval(stream, v, env, &mut |ev| {
        let J::Arr(a) = &ev else {
            return Err("fromstream expects stream array items".to_string().into());
        };
        if a.is_empty() || a.len() > 2 {
            return Err("fromstream expects [path, value] or [path]".to_string().into());
        }
        let J::Arr(p_arr) = &a[0] else {
            return Err("fromstream path must be an array".to_string().into());
        };
        if a.len() == 2 {
            if p_arr.is_empty() {
                return out(a[1].clone());
            }
            let segs = jq_val_to_path_segs(&a[0])?;
            let cur = acc.take().unwrap_or(J::Null);
            acc = Some(setpath_owned(cur, &segs, a[1].clone())?);
        } else if p_arr.len() == 1 {
            if let Some(done) = acc.take() {
                out(done)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

pub(super) fn jq_uses_input(f: &F) -> bool {
    match f {
        F::Call("input" | "inputs", a) if a.is_empty() => true,
        F::Call(_, args) => args.iter().any(jq_uses_input),
        F::Pipe(a, b) | F::Bin(_, a, b) | F::And(a, b) | F::Or(a, b) | F::Alt(a, b) | F::Update(_, a, b) => {
            jq_uses_input(a) || jq_uses_input(b)
        }
        F::Index(a, b, _) => jq_uses_input(a) || jq_uses_input(b),
        F::Slice(t, a, b, _) => {
            jq_uses_input(t) || a.as_deref().is_some_and(jq_uses_input) || b.as_deref().is_some_and(jq_uses_input)
        }
        F::Iterate(a, _) | F::Try(a) | F::Neg(a) | F::Label(_, a) => jq_uses_input(a),
        F::TryCatch(a, b) => jq_uses_input(a) || b.as_deref().is_some_and(jq_uses_input),
        F::If(c, t, e) => jq_uses_input(c) || jq_uses_input(t) || jq_uses_input(e),
        F::Bind(bx) => jq_uses_input(&bx.0) || jq_uses_input(&bx.2),
        F::Reduce(bx) => jq_uses_input(&bx.0) || jq_uses_input(&bx.2) || jq_uses_input(&bx.3),
        F::Foreach(bx) => {
            jq_uses_input(&bx.0)
                || jq_uses_input(&bx.2)
                || jq_uses_input(&bx.3)
                || bx.4.as_ref().is_some_and(jq_uses_input)
        }
        F::Collect(opt) => opt.as_deref().is_some_and(jq_uses_input),
        F::Comma(xs) => xs.iter().any(jq_uses_input),
        F::Object(ps) => ps.iter().any(|(k, v)| jq_uses_input(k) || jq_uses_input(v)),
        F::StrInterp(ps) => ps.iter().any(|p| matches!(p, StrPart::Expr(e) if jq_uses_input(e))),
        _ => false,
    }
}

pub(super) fn jq_recurse_fn(
    f: &F,
    cond: Option<&F>,
    v: &J,
    env: &Env,
    depth: usize,
    out: &mut dyn FnMut(J) -> R,
) -> R {
    if depth > 256 {
        return Err("recursion depth limit exceeded".to_string().into());
    }
    out(v.clone())?;
    eval(f, v, env, &mut |next| {
        if let Some(cf) = cond {
            let mut keep = false;
            eval(cf, &next, env, &mut |cv| {
                if cv.truthy() {
                    keep = true;
                }
                Ok(())
            })?;
            if keep {
                jq_recurse_fn(f, cond, &next, env, depth + 1, out)?;
            }
            Ok(())
        } else {
            jq_recurse_fn(f, None, &next, env, depth + 1, out)
        }
    })
}

fn jq_civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

fn jq_days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m64 = m as u64;
    let doy = (153 * (if m64 > 2 { m64 - 3 } else { m64 + 9 }) + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

pub(super) fn jq_epoch_to_tm_arr(secs: f64) -> [i64; 8] {
    let total = secs.floor() as i64;
    let days = total.div_euclid(86400);
    let rem = total.rem_euclid(86400);
    let (y, m, d) = jq_civil_from_days(days);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let wday = (days + 4).rem_euclid(7);
    let yday = days - jq_days_from_civil(y, 1, 1);
    [y, (m - 1) as i64, d as i64, hour, min, sec, wday, yday]
}

pub(super) fn jq_epoch_to_tm_j(secs: f64) -> J {
    let tm = jq_epoch_to_tm_arr(secs);
    J::Arr(Rc::new(tm.iter().map(|&x| J::num(x as f64)).collect()))
}

pub(super) fn jq_jarr_to_tm(a: &[J]) -> Result<[i64; 8], JE> {
    if a.len() < 6 {
        return Err("datetime array must have at least 6 elements".to_string().into());
    }
    let mut tm = [0i64; 8];
    for (i, slot) in tm.iter_mut().enumerate().take(a.len().min(8)) {
        match a[i] {
            J::Num(n, _) if n.is_finite() => *slot = n.trunc() as i64,
            _ => return Err("datetime elements must be numbers".to_string().into()),
        }
    }
    let days = jq_days_from_civil(tm[0], (tm[1] + 1).clamp(1, 12) as u32, tm[2].clamp(1, 31) as u32);
    if a.len() < 7 {
        tm[6] = (days + 4).rem_euclid(7);
    }
    if a.len() < 8 {
        tm[7] = days - jq_days_from_civil(tm[0], 1, 1);
    }
    Ok(tm)
}

pub(super) fn jq_tm_to_epoch(a: &[J]) -> Result<f64, JE> {
    if a.len() < 6 {
        return Err("mktime requires parsed datetime inputs".to_string().into());
    }
    let get = |idx: usize| -> Result<i64, JE> {
        match a.get(idx) {
            Some(J::Num(n, _)) if n.is_finite() => Ok(n.trunc() as i64),
            _ => Err("mktime requires parsed datetime inputs".to_string().into()),
        }
    };
    let y0 = get(0)?;
    let m0 = get(1)?;
    let d0 = get(2)?;
    let h = get(3)?;
    let min = get(4)?;
    let sec = get(5)?;
    let y = y0 + m0.div_euclid(12);
    let m = (m0.rem_euclid(12) + 1) as u32;
    let base_days = jq_days_from_civil(y, m, 1) + (d0 - 1);
    let total = base_days * 86400 + h * 3600 + min * 60 + sec;
    Ok(total as f64)
}

pub(super) fn jq_format_iso8601(secs: f64) -> String {
    let tm = jq_epoch_to_tm_arr(secs);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", tm[0], tm[1] + 1, tm[2], tm[3], tm[4], tm[5])
}

pub(super) fn jq_parse_iso8601(s: &str) -> Result<f64, JE> {
    let b = s.as_bytes();
    let parse_u = |sl: &[u8]| -> Option<i64> {
        if sl.is_empty() || !sl.iter().all(u8::is_ascii_digit) { return None; }
        std::str::from_utf8(sl).ok()?.parse::<i64>().ok()
    };
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b't') || b[13] != b':' || b[16] != b':' {
        return Err(format!("date \"{}\" does not match format \"%Y-%m-%dT%H:%M:%SZ\"", s).into());
    }
    let (Some(y), Some(m), Some(d), Some(h), Some(mi), Some(se)) = (
        parse_u(&b[0..4]), parse_u(&b[5..7]), parse_u(&b[8..10]),
        parse_u(&b[11..13]), parse_u(&b[14..16]), parse_u(&b[17..19]),
    ) else {
        return Err(format!("date \"{}\" does not match format \"%Y-%m-%dT%H:%M:%SZ\"", s).into());
    };
    let mut rest = &b[19..];
    let mut frac = 0.0f64;
    if rest.first() == Some(&b'.') {
        rest = &rest[1..];
        let mut k = 0usize;
        while k < rest.len() && rest[k].is_ascii_digit() { k += 1; }
        if k == 0 {
            return Err(format!("date \"{}\" does not match format \"%Y-%m-%dT%H:%M:%SZ\"", s).into());
        }
        if let Ok(fs) = std::str::from_utf8(&rest[..k]) {
            frac = format!("0.{}", fs).parse::<f64>().unwrap_or(0.0);
        }
        rest = &rest[k..];
    }
    if rest != b"Z" && rest != b"z" {
        return Err(format!("date \"{}\" does not match format \"%Y-%m-%dT%H:%M:%SZ\"", s).into());
    }
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return Err(format!("date \"{}\" out of range", s).into());
    }
    let days = jq_days_from_civil(y, m as u32, d as u32);
    Ok((days * 86400 + h * 3600 + mi * 60 + se) as f64 + frac)
}

pub(super) fn jq_strftime(fmt: &str, tm: &[i64; 8]) -> String {
    const WDAY_S: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const WDAY_L: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MON_S: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const MON_L: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    let mut out = String::with_capacity(fmt.len() + 16);
    let bs = fmt.as_bytes();
    let mut i = 0usize;
    while i < bs.len() {
        if bs[i] == b'%' && i + 1 < bs.len() {
            i += 1;
            match bs[i] {
                b'%' => out.push('%'),
                b'Y' => out.push_str(&format!("{:04}", tm[0])),
                b'm' => out.push_str(&format!("{:02}", tm[1] + 1)),
                b'd' => out.push_str(&format!("{:02}", tm[2])),
                b'e' => out.push_str(&format!("{:2}", tm[2])),
                b'H' => out.push_str(&format!("{:02}", tm[3])),
                b'I' => {
                    let h12 = match tm[3] % 12 { 0 => 12, x => x };
                    out.push_str(&format!("{:02}", h12));
                }
                b'M' => out.push_str(&format!("{:02}", tm[4])),
                b'S' => out.push_str(&format!("{:02}", tm[5])),
                b'F' => out.push_str(&format!("{:04}-{:02}-{:02}", tm[0], tm[1] + 1, tm[2])),
                b'T' => out.push_str(&format!("{:02}:{:02}:{:02}", tm[3], tm[4], tm[5])),
                b'a' => out.push_str(WDAY_S[(tm[6].rem_euclid(7)) as usize]),
                b'A' => out.push_str(WDAY_L[(tm[6].rem_euclid(7)) as usize]),
                b'b' | b'h' => out.push_str(MON_S[(tm[1].rem_euclid(12)) as usize]),
                b'B' => out.push_str(MON_L[(tm[1].rem_euclid(12)) as usize]),
                b'p' => out.push_str(if tm[3] < 12 { "AM" } else { "PM" }),
                b'w' => out.push_str(&format!("{}", tm[6].rem_euclid(7))),
                b'u' => out.push_str(&format!("{}", match tm[6].rem_euclid(7) { 0 => 7, x => x })),
                b'j' => out.push_str(&format!("{:03}", tm[7] + 1)),
                b's' => {
                    let days = jq_days_from_civil(tm[0], (tm[1] + 1).clamp(1, 12) as u32, tm[2].clamp(1, 31) as u32);
                    out.push_str(&format!("{}", days * 86400 + tm[3] * 3600 + tm[4] * 60 + tm[5]));
                }
                b'Z' => out.push_str("UTC"),
                b'z' => out.push_str("+0000"),
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                other => {
                    out.push('%');
                    out.push(other as char);
                }
            }
            i += 1;
        } else {
            let ch = fmt[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(super) fn jq_strptime(s: &str, fmt: &str) -> Result<J, JE> {
    let sb = s.as_bytes();
    let fb = fmt.as_bytes();
    let (mut si, mut fi) = (0usize, 0usize);
    let (mut year, mut mon, mut mday, mut hour, mut min, mut sec) = (1970i64, 1i64, 1i64, 0i64, 0i64, 0i64);
    let take_digits = |sb: &[u8], si: &mut usize, max_n: usize| -> Option<i64> {
        let start = *si;
        while *si < sb.len() && (*si - start) < max_n && sb[*si].is_ascii_digit() {
            *si += 1;
        }
        if *si == start { return None; }
        std::str::from_utf8(&sb[start..*si]).ok()?.parse::<i64>().ok()
    };
    let fail = || JE::from(format!("date \"{}\" does not match format \"{}\"", s, fmt));
    while fi < fb.len() {
        if fb[fi] == b'%' && fi + 1 < fb.len() {
            fi += 1;
            let spec = fb[fi];
            fi += 1;
            match spec {
                b'%' => {
                    if sb.get(si) != Some(&b'%') { return Err(fail()); }
                    si += 1;
                }
                b'Y' => year = take_digits(sb, &mut si, 4).ok_or_else(fail)?,
                b'm' => mon = take_digits(sb, &mut si, 2).ok_or_else(fail)?,
                b'd' => mday = take_digits(sb, &mut si, 2).ok_or_else(fail)?,
                b'H' => hour = take_digits(sb, &mut si, 2).ok_or_else(fail)?,
                b'M' => min = take_digits(sb, &mut si, 2).ok_or_else(fail)?,
                b'S' => sec = take_digits(sb, &mut si, 2).ok_or_else(fail)?,
                b'F' => {
                    year = take_digits(sb, &mut si, 4).ok_or_else(fail)?;
                    if sb.get(si) != Some(&b'-') { return Err(fail()); }
                    si += 1;
                    mon = take_digits(sb, &mut si, 2).ok_or_else(fail)?;
                    if sb.get(si) != Some(&b'-') { return Err(fail()); }
                    si += 1;
                    mday = take_digits(sb, &mut si, 2).ok_or_else(fail)?;
                }
                b'T' => {
                    hour = take_digits(sb, &mut si, 2).ok_or_else(fail)?;
                    if sb.get(si) != Some(&b':') { return Err(fail()); }
                    si += 1;
                    min = take_digits(sb, &mut si, 2).ok_or_else(fail)?;
                    if sb.get(si) != Some(&b':') { return Err(fail()); }
                    si += 1;
                    sec = take_digits(sb, &mut si, 2).ok_or_else(fail)?;
                }
                b'Z' => {
                    if sb[si..].starts_with(b"UTC") || sb[si..].starts_with(b"GMT") {
                        si += 3;
                    } else if sb.get(si) == Some(&b'Z') {
                        si += 1;
                    } else {
                        return Err(fail());
                    }
                }
                _ => return Err(fail()),
            }
        } else {
            if sb.get(si) != Some(&fb[fi]) {
                return Err(fail());
            }
            si += 1;
            fi += 1;
        }
    }
    if !(1..=12).contains(&mon) || !(1..=31).contains(&mday) {
        return Err(fail());
    }
    let days = jq_days_from_civil(year, mon as u32, mday as u32);
    let wday = (days + 4).rem_euclid(7);
    let yday = days - jq_days_from_civil(year, 1, 1);
    Ok(J::Arr(Rc::new(vec![
        J::num(year as f64), J::num((mon - 1) as f64), J::num(mday as f64),
        J::num(hour as f64), J::num(min as f64), J::num(sec as f64),
        J::num(wday as f64), J::num(yday as f64),
    ])))
}

pub(super) fn apply_str_update(cur: &J, op: StrUpdateOp<'_>) -> Result<J, String> {
    match op {
        StrUpdateOp::AsciiUpcase => match cur {
            J::Str(s) => Ok(J::Str(s.to_ascii_uppercase().into())),
            _ => Err(format!("{} ({}) is not a string", cur.kind(), short(cur))),
        },
        StrUpdateOp::AsciiDowncase => match cur {
            J::Str(s) => Ok(J::Str(s.to_ascii_lowercase().into())),
            _ => Err(format!("{} ({}) is not a string", cur.kind(), short(cur))),
        },
        StrUpdateOp::LTrimStr(p) => match cur {
            J::Str(s) => Ok(J::Str(s.strip_prefix(p).unwrap_or(s).into())),
            _ => Ok(cur.clone()),
        },
        StrUpdateOp::RTrimStr(p) => match cur {
            J::Str(s) => Ok(J::Str(s.strip_suffix(p).unwrap_or(s).into())),
            _ => Ok(cur.clone()),
        },
        StrUpdateOp::Trim(mode) => match cur {
            J::Str(s) => {
                let res = match mode {
                    1 => s.trim_start(),
                    2 => s.trim_end(),
                    _ => s.trim(),
                };
                Ok(J::Str(res.into()))
            }
            _ => Err("trim input must be a string".into()),
        },
        StrUpdateOp::SubLit { pat, flags, repl, global, plain_lit } => {
            let J::Str(s) = cur else {
                return Err(format!("{} ({}) cannot be matched, as it is not a string", cur.kind(), short(cur)));
            };
            if plain_lit {
                let sb = s.as_bytes();
                let pb = pat.as_bytes();
                let plen = pb.len();
                if sb.len() < plen {
                    return Ok(cur.clone());
                }
                let b0 = pb[0];
                let find_from = |start: usize| -> Option<usize> {
                    let mut p = start;
                    let lim = sb.len() - plen + 1;
                    while p < lim {
                        let rel = memchr::memchr(b0, &sb[p..lim])?;
                        let hit = p + rel;
                        if plen == 1 || sb[hit..hit + plen] == *pb {
                            return Some(hit);
                        }
                        p = hit + 1;
                    }
                    None
                };
                let Some(first) = find_from(0) else {
                    return Ok(cur.clone());
                };
                if !global {
                    let mut buf = String::with_capacity(s.len() - plen + repl.len());
                    buf.push_str(&s[..first]);
                    buf.push_str(repl);
                    buf.push_str(&s[first + plen..]);
                    return Ok(J::Str(buf.into()));
                }
                let mut buf = String::with_capacity(s.len());
                buf.push_str(&s[..first]);
                buf.push_str(repl);
                let mut last = first + plen;
                while let Some(pos) = find_from(last) {
                    buf.push_str(&s[last..pos]);
                    buf.push_str(repl);
                    last = pos + plen;
                }
                buf.push_str(&s[last..]);
                return Ok(J::Str(buf.into()));
            }
            let (rx, _) = jq_compile_regex(pat, flags).map_err(|e| e.msg)?;
            if global {
                let mut it = rx.find_iter(s);
                let Some(first) = it.next() else {
                    return Ok(cur.clone());
                };
                let mut buf = String::with_capacity(s.len());
                buf.push_str(&s[..first.start()]);
                buf.push_str(repl);
                let mut last = first.end();
                for m in it {
                    buf.push_str(&s[last..m.start()]);
                    buf.push_str(repl);
                    last = m.end();
                }
                buf.push_str(&s[last..]);
                Ok(J::Str(buf.into()))
            } else {
                let Some(m) = rx.find(s) else {
                    return Ok(cur.clone());
                };
                let mut buf = String::with_capacity(s.len() - (m.end() - m.start()) + repl.len());
                buf.push_str(&s[..m.start()]);
                buf.push_str(repl);
                buf.push_str(&s[m.end()..]);
                Ok(J::Str(buf.into()))
            }
        }
    }
}

pub(super) fn jq_compile_regex(pat: &str, flags: &str) -> Result<(Rc<regex::Regex>, bool), JE> {
    thread_local! {
        static CACHE: std::cell::RefCell<rustc_hash::FxHashMap<(String, String), (Rc<regex::Regex>, bool)>> =
            std::cell::RefCell::new(rustc_hash::FxHashMap::default());
    }
    if let Some(hit) = CACHE.with(|c| {
        let m = c.borrow();
        m.iter()
            .find(|((p, f), _)| p == pat && f == flags)
            .map(|(_, (rx, g))| (Rc::clone(rx), *g))
    }) {
        return Ok(hit);
    }
    let mut b = regex::RegexBuilder::new(pat);
    let mut global = false;
    for ch in flags.chars() {
        match ch {
            'g' => global = true,
            'i' => { b.case_insensitive(true); }
            'm' => { b.multi_line(true); }
            's' => { b.dot_matches_new_line(true); }
            'x' => { b.ignore_whitespace(true); }
            'p' => { b.multi_line(true); b.dot_matches_new_line(true); }
            'n' | 'l' => {}
            other => return Err(format!("{} is not a valid regex flag", other).into()),
        }
    }
    let rx = Rc::new(b.build().map_err(|e| JE::from(format!("Regex failure: {}", e)))?);
    CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if m.len() >= 64 {
            m.clear();
        }
        m.insert((pat.to_string(), flags.to_string()), (Rc::clone(&rx), global));
    });
    Ok((rx, global))
}

fn jq_byte_to_char_offset(s: &str, byte_off: usize) -> usize {
    if s.is_ascii() { byte_off } else { s[..byte_off].chars().count() }
}

pub(super) fn jq_match_obj(s: &str, rx: &regex::Regex, caps: &regex::Captures<'_>) -> J {
    let m0 = caps.get(0).unwrap();
    let off0 = jq_byte_to_char_offset(s, m0.start());
    let len0 = if s.is_ascii() { m0.end() - m0.start() } else { m0.as_str().chars().count() };
    let mut cap_arr = Vec::with_capacity(rx.captures_len().saturating_sub(1));
    let names: Vec<Option<&str>> = rx.capture_names().collect();
    for gi in 1..rx.captures_len() {
        let mut co = JObj::with_capacity(4);
        match caps.get(gi) {
            Some(m) => {
                let off = jq_byte_to_char_offset(s, m.start());
                let clen = if s.is_ascii() { m.end() - m.start() } else { m.as_str().chars().count() };
                co.insert(Rc::from("offset"), J::num(off as f64));
                co.insert(Rc::from("length"), J::num(clen as f64));
                co.insert(Rc::from("string"), J::Str(m.as_str().into()));
            }
            None => {
                co.insert(Rc::from("offset"), J::num(-1.0));
                co.insert(Rc::from("length"), J::num(0.0));
                co.insert(Rc::from("string"), J::Null);
            }
        }
        let nm = names.get(gi).copied().flatten().map_or(J::Null, |n| J::Str(n.into()));
        co.insert(Rc::from("name"), nm);
        cap_arr.push(J::Obj(Rc::new(co)));
    }
    let mut obj = JObj::with_capacity(4);
    obj.insert(Rc::from("offset"), J::num(off0 as f64));
    obj.insert(Rc::from("length"), J::num(len0 as f64));
    obj.insert(Rc::from("string"), J::Str(m0.as_str().into()));
    obj.insert(Rc::from("captures"), J::Arr(Rc::new(cap_arr)));
    J::Obj(Rc::new(obj))
}

pub(super) fn jq_capture_obj(rx: &regex::Regex, caps: &regex::Captures<'_>) -> J {
    let mut obj = JObj::with_capacity(0);
    for (gi, name_opt) in rx.capture_names().enumerate().skip(1) {
        if let Some(name) = name_opt {
            let val = match caps.get(gi) {
                Some(m) => J::Str(m.as_str().into()),
                None => J::Null,
            };
            obj.insert(Rc::from(name), val);
        }
    }
    J::Obj(Rc::new(obj))
}

pub(super) fn jq_sub_str(
    s: &str,
    rx: &regex::Regex,
    repl_expr: &F,
    global: bool,
    env: &Env,
    out: &mut dyn FnMut(J) -> R,
) -> R {
    // Fast path: plain string literal replacement (avoid captures engine & per-match JObj alloc).
    if let F::Lit(J::Str(lit)) = repl_expr {
        if global {
            let mut it = rx.find_iter(s);
            let Some(first) = it.next() else {
                return out(J::Str(s.into()));
            };
            let mut buf = String::with_capacity(s.len());
            buf.push_str(&s[..first.start()]);
            buf.push_str(lit);
            let mut last = first.end();
            for m in it {
                buf.push_str(&s[last..m.start()]);
                buf.push_str(lit);
                last = m.end();
            }
            buf.push_str(&s[last..]);
            return out(J::Str(buf.into()));
        } else {
            let Some(m) = rx.find(s) else {
                return out(J::Str(s.into()));
            };
            let mut buf = String::with_capacity(s.len() - (m.end() - m.start()) + lit.len());
            buf.push_str(&s[..m.start()]);
            buf.push_str(lit);
            buf.push_str(&s[m.end()..]);
            return out(J::Str(buf.into()));
        }
    }
    let mut matches: Vec<(usize, usize, J)> = Vec::new();
    if global {
        for caps in rx.captures_iter(s) {
            let m0 = caps.get(0).unwrap();
            matches.push((m0.start(), m0.end(), jq_capture_obj(rx, &caps)));
        }
    } else if let Some(caps) = rx.captures(s) {
        let m0 = caps.get(0).unwrap();
        matches.push((m0.start(), m0.end(), jq_capture_obj(rx, &caps)));
    }
    if matches.is_empty() {
        return out(J::Str(s.into()));
    }
    let mut acc: Vec<String> = vec![String::new()];
    let mut last = 0usize;
    for (ms, me, cap_obj) in matches {
        let prefix = &s[last..ms];
        let reps = collect(repl_expr, &cap_obj, env)?;
        let mut next = Vec::with_capacity(acc.len() * reps.len().max(1));
        for base in &acc {
            for r in &reps {
                let J::Str(rs) = r else {
                    return Err(format!("string and {} ({}) cannot be added", r.kind(), short(r)).into());
                };
                let mut ns = String::with_capacity(base.len() + prefix.len() + rs.len());
                ns.push_str(base);
                ns.push_str(prefix);
                ns.push_str(rs);
                next.push(ns);
            }
        }
        acc = next;
        last = me;
    }
    let tail = &s[last..];
    for mut res in acc {
        res.push_str(tail);
        out(J::Str(res.into()))?;
    }
    Ok(())
}

#[inline(never)]
pub(super) fn eval_recurse(v: &J, depth: usize, out: &mut dyn FnMut(J) -> R) -> R {
    if depth > MAX_EVAL_DEPTH as usize {
        return Err(JE::from(format!(
            "filter nested too deeply when evaluated (more than {} levels)",
            MAX_EVAL_DEPTH
        )));
    }
    out(v.clone())?;
    match v {
        J::Arr(a) => {
            for x in a.iter() {
                eval_recurse(x, depth + 1, out)?;
            }
        }
        J::Obj(o) => {
            for (_, x) in o.iter() {
                eval_recurse(x, depth + 1, out)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[inline(never)]
pub(super) fn eval_format(fmt_name: &str, v: &J, out: &mut dyn FnMut(J) -> R) -> R {
    let to_text = |val: &J| -> String {
        match val {
            J::Str(s) => s.to_string(),
            other => {
                let mut b = String::new();
                dump(&mut b, other, None, 0, false);
                b
            }
        }
    };
    let s = match fmt_name {
        "text" => to_text(v),
        "json" => {
            let mut b = String::new();
            dump(&mut b, v, None, 0, false);
            b
        }
        "csv" => match v {
            J::Arr(a) => {
                let mut b = String::new();
                for (idx, item) in a.iter().enumerate() {
                    if idx > 0 { b.push(','); }
                    match item {
                        J::Null => {}
                        J::Bool(_) | J::Num(..) => dump(&mut b, item, None, 0, false),
                        J::Str(st) => {
                            b.push('"');
                            for ch in st.chars() {
                                if ch == '"' { b.push_str("\"\""); } else { b.push(ch); }
                            }
                            b.push('"');
                        }
                        other => {
                            return Err(format!("{} ({}) is not valid in a csv row", other.kind(), short(other)).into());
                        }
                    }
                }
                b
            }
            other => return Err(format!("{} ({}) cannot be csv-formatted, only array", other.kind(), short(other)).into()),
        },
        "tsv" => match v {
            J::Arr(a) => {
                let mut b = String::new();
                for (idx, item) in a.iter().enumerate() {
                    if idx > 0 { b.push('\t'); }
                    match item {
                        J::Null => {}
                        J::Bool(_) | J::Num(..) => dump(&mut b, item, None, 0, false),
                        J::Str(st) => {
                            for ch in st.chars() {
                                match ch {
                                    '\\' => b.push_str("\\\\"),
                                    '\t' => b.push_str("\\t"),
                                    '\r' => b.push_str("\\r"),
                                    '\n' => b.push_str("\\n"),
                                    _ => b.push(ch),
                                }
                            }
                        }
                        other => {
                            return Err(format!("{} ({}) is not valid in a tsv row", other.kind(), short(other)).into());
                        }
                    }
                }
                b
            }
            other => return Err(format!("{} ({}) cannot be tsv-formatted, only array", other.kind(), short(other)).into()),
        },
        "sh" => {
            let sh_one = |item: &J, b: &mut String| -> Result<(), JE> {
                match item {
                    J::Null => b.push_str("null"),
                    J::Bool(_) | J::Num(..) => dump(b, item, None, 0, false),
                    J::Str(st) => {
                        b.push('\'');
                        for ch in st.chars() {
                            if ch == '\'' { b.push_str("'\\''"); } else { b.push(ch); }
                        }
                        b.push('\'');
                    }
                    other => {
                        return Err(format!("{} ({}) cannot be escaped for shell", other.kind(), short(other)).into());
                    }
                }
                Ok(())
            };
            let mut b = String::new();
            match v {
                J::Arr(a) => {
                    for (idx, item) in a.iter().enumerate() {
                        if idx > 0 { b.push(' '); }
                        sh_one(item, &mut b)?;
                    }
                }
                other => sh_one(other, &mut b)?,
            }
            b
        }
        "uri" => {
            let raw = to_text(v);
            let mut b = String::with_capacity(raw.len());
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            for &byte in raw.as_bytes() {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                    b.push(byte as char);
                } else {
                    b.push('%');
                    b.push(HEX[(byte >> 4) as usize] as char);
                    b.push(HEX[(byte & 0x0f) as usize] as char);
                }
            }
            b
        }
        "urid" => match v {
            J::Str(st) => {
                let hex_val = |c: u8| -> Option<u8> {
                    match c {
                        b'0'..=b'9' => Some(c - b'0'),
                        b'a'..=b'f' => Some(c - b'a' + 10),
                        b'A'..=b'F' => Some(c - b'A' + 10),
                        _ => None,
                    }
                };
                let bytes = st.as_bytes();
                let mut raw_out = Vec::with_capacity(bytes.len());
                let mut idx = 0usize;
                while idx < bytes.len() {
                    if bytes[idx] == b'%' {
                        if idx + 2 >= bytes.len() {
                            return Err(format!("string ({}) is not valid uri encoding", short(v)).into());
                        }
                        let (Some(hi), Some(lo)) = (hex_val(bytes[idx + 1]), hex_val(bytes[idx + 2])) else {
                            return Err(format!("string ({}) is not valid uri encoding", short(v)).into());
                        };
                        raw_out.push((hi << 4) | lo);
                        idx += 3;
                    } else {
                        raw_out.push(bytes[idx]);
                        idx += 1;
                    }
                }
                String::from_utf8(raw_out)
                    .map_err(|_| JE::from(format!("string ({}) is not valid UTF-8", short(v))))?
            }
            _ => return Err(format!("{} ({}) cannot be uri-decoded", v.kind(), short(v)).into()),
        },
        "html" => {
            let raw = to_text(v);
            let mut b = String::with_capacity(raw.len());
            for ch in raw.chars() {
                match ch {
                    '&' => b.push_str("&amp;"),
                    '<' => b.push_str("&lt;"),
                    '>' => b.push_str("&gt;"),
                    '\'' => b.push_str("&apos;"),
                    '"' => b.push_str("&quot;"),
                    _ => b.push(ch),
                }
            }
            b
        }
        "base64" => {
            const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let raw = to_text(v);
            let bytes = raw.as_bytes();
            let mut b = String::with_capacity(bytes.len().div_ceil(3) * 4);
            for chunk in bytes.chunks(3) {
                let b0 = chunk[0] as u32;
                let b1 = *chunk.get(1).unwrap_or(&0) as u32;
                let b2 = *chunk.get(2).unwrap_or(&0) as u32;
                let n = (b0 << 16) | (b1 << 8) | b2;
                b.push(TBL[((n >> 18) & 63) as usize] as char);
                b.push(TBL[((n >> 12) & 63) as usize] as char);
                b.push(if chunk.len() > 1 { TBL[((n >> 6) & 63) as usize] as char } else { '=' });
                b.push(if chunk.len() > 2 { TBL[(n & 63) as usize] as char } else { '=' });
            }
            b
        }
        "base64d" => match v {
            J::Str(st) => {
                let dec_val = |c: u8| -> Option<u8> {
                    match c {
                        b'A'..=b'Z' => Some(c - b'A'),
                        b'a'..=b'z' => Some(c - b'a' + 26),
                        b'0'..=b'9' => Some(c - b'0' + 52),
                        b'+' => Some(62),
                        b'/' => Some(63),
                        _ => None,
                    }
                };
                let bytes = st.as_bytes();
                let mut raw_out = Vec::with_capacity(bytes.len() * 3 / 4);
                let mut quad = [0u8; 4];
                let mut qlen = 0usize;
                let mut pad = 0usize;
                let mut seen_pad = false;
                for &c in bytes {
                    if seen_pad {
                        return Err(format!("string ({}) is not valid base64 data", short(v)).into());
                    }
                    if c == b'=' {
                        if qlen < 2 {
                            return Err(format!("string ({}) is not valid base64 data", short(v)).into());
                        }
                        pad += 1;
                        quad[qlen] = 0;
                        qlen += 1;
                    } else if let Some(val) = dec_val(c) {
                        if pad > 0 {
                            return Err(format!("string ({}) is not valid base64 data", short(v)).into());
                        }
                        quad[qlen] = val;
                        qlen += 1;
                    } else {
                        return Err(format!("string ({}) is not valid base64 data", short(v)).into());
                    }
                    if qlen == 4 {
                        raw_out.push((quad[0] << 2) | (quad[1] >> 4));
                        if pad < 2 { raw_out.push((quad[1] << 4) | (quad[2] >> 2)); }
                        if pad == 0 { raw_out.push((quad[2] << 6) | quad[3]); }
                        if pad > 0 {
                            seen_pad = true;
                        }
                        qlen = 0;
                        pad = 0;
                    }
                }
                if qlen != 0 {
                    return Err(format!("string ({}) is not valid base64 data", short(v)).into());
                }
                String::from_utf8(raw_out)
                    .map_err(|_| JE::from(format!("string ({}) is not valid base64 data", short(v))))?
            }
            other => return Err(format!("{} ({}) cannot be base64-decoded", other.kind(), short(other)).into()),
        },
        _ => return Err(format!("unsupported: @{}", fmt_name).into()),
    };
    out(J::Str(s.into()))
}
