use super::*;

// ========================================================================= comm

#[cfg(unix)]
pub(crate) use fsh_runtime::locale::CollateLocale;
#[inline(never)]
pub fn comm_with_locale(args: &[String], io: &Io, cwd: &Path, collate_loc: Option<&str>) -> i32 {
    let (mut s1, mut s2, mut s3, mut icase, mut zero, mut total) = (false, false, false, false, false, false);
    // 0 = default (warn once per file + exit 1 at end), 1 = --check-order (stop immediately), 2 = --nocheck-order
    let mut order_mode: u8 = 0;
    let mut odel_opt: Option<Vec<u8>> = None;
    let mut files = Vec::new();
    let mut done = false;
    let mut ai = 0;
    while ai < args.len() {
        let a = args[ai].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--total" { total = true; }
            else if a == "--zero-terminated" { zero = true; }
            else if a == "--check-order" { order_mode = 1; }
            else if a == "--nocheck-order" { order_mode = 2; }
            else if a == "--output-delimiter" || a.starts_with("--output-delimiter=") {
                let v = if let Some(v) = a.strip_prefix("--output-delimiter=") {
                    v
                } else {
                    ai += 1;
                    match args.get(ai) {
                        Some(v) => v.as_str(),
                        None => { io.err("comm: option '--output-delimiter' requires an argument\n"); return 1; }
                    }
                };
                // Empty `--output-delimiter=` means NUL byte in GNU comm.
                let bytes = if v.is_empty() { vec![0u8] } else { v.as_bytes().to_vec() };
                if let Some(ref prev) = odel_opt {
                    if prev != &bytes {
                        io.err("comm: multiple output delimiters specified\n");
                        return 1;
                    }
                }
                odel_opt = Some(bytes);
            } else if !a.starts_with("--") {
                for c in a[1..].chars() {
                    match c {
                        '1' => s1 = true,
                        '2' => s2 = true,
                        '3' => s3 = true,
                        'i' => icase = true,
                        'z' => zero = true,
                        _ => { crate::applets::err_invalid_opt(io, "comm", c); return 1; }
                    }
                }
            } else {
                crate::applets::err_unrec_opt(io, "comm", a);
                return 1;
            }
        } else {
            files.push(a.to_string());
        }
        ai += 1;
    }
    if files.len() != 2 {
        io.err("comm: requires two file operands\n");
        return 1;
    }
    let odel = odel_opt.unwrap_or_else(|| vec![b'\t']);
    let in1 = match open_in_file(&files[0], io, cwd, "comm") { Ok(f) => f, Err(()) => return 1 };
    let in2 = match open_in_file(&files[1], io, cwd, "comm") { Ok(f) => f, Err(()) => return 1 };
    let sep = if zero { 0u8 } else { b'\n' };
    let sep_b = [sep];
    let p2: &[u8] = if s1 { b"" } else { &odel };
    let mut p3: Vec<u8> = Vec::new();
    if !s1 { p3.extend_from_slice(&odel); }
    if !s2 { p3.extend_from_slice(&odel); }
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut rd1 = BufReader::with_capacity(256 * 1024, in1.as_file());
    let mut rd2 = BufReader::with_capacity(256 * 1024, in2.as_file());
    let mut cur1 = Vec::new();
    let mut prev1 = Vec::new();
    let mut cur2 = Vec::new();
    let mut prev2 = Vec::new();
    let mut has1 = match read_rec_err(&mut rd1, sep, &mut cur1, io, "comm", &files[0], &mut out) { Ok(b) => b, Err(()) => return 1 };
    let mut has2 = if is_dev_stdin(&files[0]) && is_dev_stdin(&files[1]) {
        false
    } else {
        match read_rec_err(&mut rd2, sep, &mut cur2, io, "comm", &files[1], &mut out) { Ok(b) => b, Err(()) => return 1 }
    };
    let (mut has_prev1, mut has_prev2) = (false, false);
    let (mut c1, mut c2, mut c3) = (0u64, 0u64, 0u64);
    #[cfg(unix)]
    let loc_coll = CollateLocale::new(collate_loc);
    #[cfg(not(unix))]
    let _ = collate_loc;
    let cmp_l = |a: &[u8], b: &[u8]| -> Ordering {
        if icase {
            return a.iter().map(|x| x.to_ascii_lowercase()).cmp(b.iter().map(|x| x.to_ascii_lowercase()));
        }
        #[cfg(unix)]
        if let Some(ref lc) = loc_coll {
            return lc.cmp_bytes(a, b);
        }
        a.cmp(b)
    };
    let (mut bad1, mut bad2, mut seen_unpairable) = (false, false, false);
    while has1 || has2 {
        if order_mode == 1 || (order_mode == 0 && seen_unpairable) {
            if !bad1 && has1 && has_prev1 && cmp_l(&cur1, &prev1) == Ordering::Less {
                let _ = out.flush();
                io.err("comm: file 1 is not in sorted order\n");
                bad1 = true;
                if order_mode == 1 {
                    return 1;
                }
            }
            if !bad2 && has2 && has_prev2 && cmp_l(&cur2, &prev2) == Ordering::Less {
                let _ = out.flush();
                io.err("comm: file 2 is not in sorted order\n");
                bad2 = true;
                if order_mode == 1 {
                    return 1;
                }
            }
        }
        let ord = if !has1 { Ordering::Greater }
            else if !has2 { Ordering::Less }
            else { cmp_l(&cur1, &cur2) };
        match ord {
            Ordering::Less => {
                seen_unpairable = true;
                c1 += 1;
                if !s1 {
                    if let Err(e) = out.write_all(&cur1).and_then(|_| out.write_all(&sep_b)) { return finish_w(Err(e), 0); }
                }
                std::mem::swap(&mut prev1, &mut cur1);
                has_prev1 = true;
                has1 = match read_rec_err(&mut rd1, sep, &mut cur1, io, "comm", &files[0], &mut out) { Ok(b) => b, Err(()) => return 1 };
            }
            Ordering::Greater => {
                seen_unpairable = true;
                c2 += 1;
                if !s2 {
                    if let Err(e) = out.write_all(p2).and_then(|_| out.write_all(&cur2)).and_then(|_| out.write_all(&sep_b)) {
                        return finish_w(Err(e), 0);
                    }
                }
                std::mem::swap(&mut prev2, &mut cur2);
                has_prev2 = true;
                has2 = match read_rec_err(&mut rd2, sep, &mut cur2, io, "comm", &files[1], &mut out) { Ok(b) => b, Err(()) => return 1 };
            }
            Ordering::Equal => {
                c3 += 1;
                if !s3 {
                    if let Err(e) = out.write_all(&p3).and_then(|_| out.write_all(&cur1)).and_then(|_| out.write_all(&sep_b)) {
                        return finish_w(Err(e), 0);
                    }
                }
                std::mem::swap(&mut prev1, &mut cur1);
                std::mem::swap(&mut prev2, &mut cur2);
                has_prev1 = true;
                has_prev2 = true;
                has1 = match read_rec_err(&mut rd1, sep, &mut cur1, io, "comm", &files[0], &mut out) { Ok(b) => b, Err(()) => return 1 };
                has2 = match read_rec_err(&mut rd2, sep, &mut cur2, io, "comm", &files[1], &mut out) { Ok(b) => b, Err(()) => return 1 };
            }
        }
    }
    if total {
        let mut tbuf = Vec::new();
        tbuf.extend_from_slice(c1.to_string().as_bytes());
        tbuf.extend_from_slice(&odel);
        tbuf.extend_from_slice(c2.to_string().as_bytes());
        tbuf.extend_from_slice(&odel);
        tbuf.extend_from_slice(c3.to_string().as_bytes());
        tbuf.extend_from_slice(&odel);
        tbuf.extend_from_slice(b"total");
        tbuf.push(sep);
        let _ = out.write_all(&tbuf);
    }
    let st = if bad1 || bad2 {
        let _ = out.flush();
        io.err("comm: input is not in sorted order\n");
        1
    } else {
        0
    };
    finish_w(out.flush(), st)
}

// ========================================================================= nl

enum NlStyle { All, NonEmpty, None, Regex(regex::bytes::Regex) }

/// Replace unescaped `.` outside `[...]` with `[^\x00]` (GNU nl uses RE_DOT_NOT_NULL).
fn nl_dot_not_null(pat: &str) -> String {
    let mut out = String::with_capacity(pat.len() + 8);
    let bs = pat.as_bytes();
    let mut i = 0;
    let mut in_cls = false;
    while i < bs.len() {
        let b = bs[i];
        if !in_cls && b == b'\\' && i + 1 < bs.len() {
            out.push('\\');
            out.push(bs[i + 1] as char);
            i += 2;
            continue;
        }
        if !in_cls && b == b'[' {
            in_cls = true;
            out.push('[');
            i += 1;
            if i < bs.len() && bs[i] == b'^' { out.push('^'); i += 1; }
            if i < bs.len() && bs[i] == b']' { out.push(']'); i += 1; }
            continue;
        }
        if in_cls {
            if b == b'\\' && i + 1 < bs.len() {
                out.push('\\');
                out.push(bs[i + 1] as char);
                i += 2;
                continue;
            }
            if b == b']' { in_cls = false; }
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'.' {
            out.push_str(r"[^\x00]");
            i += 1;
        } else {
            let ch = pat[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[inline(never)]
fn parse_nl_style(s: &str, which: &str, c_locale: bool, io: &Io) -> Option<NlStyle> {
    match s {
        "a" => Some(NlStyle::All),
        "t" => Some(NlStyle::NonEmpty),
        "n" => Some(NlStyle::None),
        _ if s.starts_with('p') => {
            let pat = nl_dot_not_null(&ere_to_rust(&bre_to_ere(&s[1..])));
            match regex::bytes::RegexBuilder::new(&pat).unicode(!c_locale).build() {
                Ok(re) => Some(NlStyle::Regex(re)),
                Err(_) => { io.err("nl: Invalid regular expression\n"); None }
            }
        }
        _ => { io.errf(format_args!("nl: invalid {} numbering style: '{}'\n", which, s)); None }
    }
}

#[inline(never)]
pub fn nl_with_locale(args: &[String], io: &Io, cwd: &Path, c_locale: bool) -> i32 {
    let mut body_s = "t".to_string();
    let mut head_s = "n".to_string();
    let mut foot_s = "n".to_string();
    let mut sec_delim = "\\:".to_string();
    let mut num_fmt = "rn".to_string(); // rn, ln, rz
    let mut width = 6usize;
    let mut sep_s = "\t".to_string();
    let mut start = 1i64;
    let mut incr = 1i64;
    let mut join_blank = 1usize;
    let mut no_renumber = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    const LONG_OPTS: &[(&str, u8)] = &[
        ("--body-numbering", b'b'), ("--header-numbering", b'h'), ("--footer-numbering", b'f'),
        ("--section-delimiter", b'd'), ("--number-format", b'n'), ("--number-width", b'w'),
        ("--join-blank-lines", b'l'), ("--number-separator", b's'),
        ("--starting-line-number", b'v'), ("--line-increment", b'i'),
    ];
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            let mut apply = |key: u8, val: Option<&str>| -> bool {
                let Some(v) = val else {
                    io.errf(format_args!("nl: option '-{}' requires an argument\n", key as char));
                    return false;
                };
                let bad_nl = |what: &str, val: &str| {
                    io.errf(format_args!("nl: invalid {}: '{}'\n", what, val));
                    false
                };
                match key {
                    b'b' => body_s = v.to_string(),
                    b'h' => head_s = v.to_string(),
                    b'f' => foot_s = v.to_string(),
                    b'd' => sec_delim = v.to_string(),
                    b'n' => num_fmt = v.to_string(),
                    b's' => sep_s = v.to_string(),
                    b'w' => match v.parse::<usize>() {
                        Ok(n) if n > 0 => width = n.min(65536),
                        _ => return bad_nl("line number field width", v),
                    },
                    b'l' => match v.parse::<usize>() {
                        Ok(n) if n > 0 => join_blank = n,
                        _ => return bad_nl("line number of blank lines", v),
                    },
                    b'v' => match v.parse::<i64>() {
                        Ok(n) => start = n,
                        Err(_) => return bad_nl("starting line number", v),
                    },
                    b'i' => match v.parse::<i64>() {
                        Ok(n) if n > 0 => incr = n,
                        _ => return bad_nl("line number increment", v),
                    },
                    _ => return false,
                }
                true
            };
            if a == "--no-renumber" { no_renumber = true; }
            else if a.starts_with("--") {
                let (opt, inline) = match a.split_once('=') { Some((o, v)) => (o, Some(v)), None => (a, None) };
                let Some(&(_, key)) = LONG_OPTS.iter().find(|&&(o, _)| o == opt) else {
                    crate::applets::err_unrec_opt(io, "nl", a);
                    return 1;
                };
                let v = inline.or_else(|| { i += 1; args.get(i).map(|s| s.as_str()) });
                if !apply(key, v) { return 1; }
            } else {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    let ch = bs[k];
                    if ch == b'p' {
                        no_renumber = true;
                    } else if matches!(ch, b'b' | b'h' | b'f' | b'd' | b'n' | b'w' | b'l' | b's' | b'v' | b'i') {
                        let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                        if !apply(ch, v) { return 1; }
                        break;
                    } else {
                        crate::applets::err_invalid_opt(io, "nl", ch as char);
                        return 1;
                    }
                    k += 1;
                }
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if !matches!(num_fmt.as_str(), "ln" | "rn" | "rz") {
        crate::applets::err_val(io, "nl", "invalid line numbering format:", &(num_fmt));
        return 1;
    }
    let Some(head_st) = parse_nl_style(&head_s, "header", c_locale, io) else { return 1; };
    let Some(body_st) = parse_nl_style(&body_s, "body", c_locale, io) else { return 1; };
    let Some(foot_st) = parse_nl_style(&foot_s, "footer", c_locale, io) else { return 1; };
    let styles = [head_st, body_st, foot_st];
    if sec_delim.len() == 1 {
        sec_delim.push(':');
    }
    let delim_bytes = sec_delim.into_bytes();
    let m_head = delim_bytes.repeat(3);
    let m_body = delim_bytes.repeat(2);
    let m_foot = delim_bytes;
    if files.is_empty() { files.push("-".into()); }
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut line_no = start;
    let mut line_overflow = false;
    let mut section = 1usize; // 0=header, 1=body, 2=footer
    let mut blank_run = 0usize;
    let mut st = 0;
    let blank_pad = " ".repeat(width + sep_s.len());
    let mut line_buf = Vec::new();
    let fmt_mode: u8 = match num_fmt.as_str() { "ln" => 1, "rz" => 2, _ => 0 };
    let sep_bytes = sep_s.as_bytes();
    let pad_spaces = [b' '; 64];
    let pad_zeros = [b'0'; 64];
    let write_pad = |out: &mut BufWriter<&Stream>, chs: &[u8; 64], mut n: usize| -> std::io::Result<()> {
        while n > 0 {
            let k = n.min(64);
            out.write_all(&chs[..k])?;
            n -= k;
        }
        Ok(())
    };
    for f in &files {
        let in_file = match open_in_file(f, io, cwd, "nl") { Ok(x) => x, Err(()) => { st = 1; continue; } };
        let mut rd = BufReader::with_capacity(64 * 1024, in_file.as_file());
        loop {
            match read_record(&mut rd, b'\n', &mut line_buf) {
                Ok(None) => break,
                Ok(Some(_)) => {}
                Err(e) => { crate::applets::err_io(io, "nl", f, &e); st = 1; break; }
            }
            let l = line_buf.as_slice();
            if !m_foot.is_empty() {
                let next_sec = if l == m_head.as_slice() { Some(0) }
                    else if l == m_body.as_slice() { Some(1) }
                    else if l == m_foot.as_slice() { Some(2) }
                    else { None };
                if let Some(ns) = next_sec {
                    section = ns;
                    blank_run = 0;
                    if !no_renumber { line_no = start; line_overflow = false; }
                    if let Err(e) = out.write_all(b"\n") { return finish_w(Err(e), st); }
                    continue;
                }
            }
            let num_it = match &styles[section] {
                NlStyle::All => {
                    if l.is_empty() {
                        blank_run += 1;
                        if blank_run >= join_blank { blank_run = 0; true } else { false }
                    } else {
                        blank_run = 0;
                        true
                    }
                }
                NlStyle::None => false,
                NlStyle::NonEmpty => !l.is_empty(),
                NlStyle::Regex(re) => re.is_match(l),
            };
            if num_it && line_overflow {
                let _ = out.flush();
                io.err("nl: line number overflow\n");
                return 1;
            }
            let r = (|| -> std::io::Result<()> {
                if num_it {
                    // Fast stack integer formatting (zero std::fmt overhead on millions of lines)
                    let mut num_buf = [0u8; 24];
                    let neg = line_no < 0;
                    let mut u = line_no.unsigned_abs();
                    let mut idx = num_buf.len();
                    if u == 0 {
                        idx -= 1;
                        num_buf[idx] = b'0';
                    } else {
                        while u > 0 {
                            idx -= 1;
                            num_buf[idx] = b'0' + (u % 10) as u8;
                            u /= 10;
                        }
                    }
                    let digits = &num_buf[idx..];
                    let total_len = digits.len() + usize::from(neg);
                    let pad_n = width.saturating_sub(total_len);
                    match fmt_mode {
                        1 => {
                            if neg { out.write_all(b"-")?; }
                            out.write_all(digits)?;
                            write_pad(&mut out, &pad_spaces, pad_n)?;
                        }
                        2 => {
                            if neg { out.write_all(b"-")?; }
                            write_pad(&mut out, &pad_zeros, pad_n)?;
                            out.write_all(digits)?;
                        }
                        _ => {
                            write_pad(&mut out, &pad_spaces, pad_n)?;
                            if neg { out.write_all(b"-")?; }
                            out.write_all(digits)?;
                        }
                    }
                    out.write_all(sep_bytes)?;
                    match line_no.checked_add(incr) {
                        Some(next) => line_no = next,
                        None => line_overflow = true,
                    }
                } else {
                    out.write_all(blank_pad.as_bytes())?;
                }
                out.write_all(l)?;
                out.write_all(b"\n")
            })();
            if let Err(e) = r { return finish_w(Err(e), st); }
        }
    }
    finish_w(out.flush(), st)
}

// ========================================================================= fold

// Preserve graphemes even when a single wide character exceeds the width.
// Invalid bytes pass through individually. Keep a separate column count after
// the last blank so -s can wrap without decoding a long suffix repeatedly.
fn fold_utf8(line: &[u8], width: usize, spaces: bool, out: &mut Vec<u8>) {
    use unicode_segmentation::UnicodeSegmentation;
    let (mut start, mut pos, mut col, mut after) = (0, 0, 0usize, 0usize);
    let mut last_blank = None;
    let mut unit = |raw: &[u8], columns: usize| {
        let advance = |col: usize| match raw {
            b"\t" => col + (8 - col % 8),
            b"\r" => 0,
            b"\x08" => col.saturating_sub(1),
            _ => col + columns,
        };
        if pos != start && advance(col) > width {
            if let Some(split) = last_blank.take() {
                out.extend_from_slice(&line[start..split]);
                out.push(b'\n');
                start = split;
                col = after;
            }
            if pos != start && advance(col) > width {
                out.extend_from_slice(&line[start..pos]);
                out.push(b'\n');
                start = pos;
                col = 0;
            }
        }
        col = advance(col);
        pos += raw.len();
        if spaces && matches!(raw, b" " | b"\t") {
            last_blank = Some(pos);
            after = 0;
        } else if last_blank.is_some() {
            after = advance(after);
        }
    };
    for chunk in line.utf8_chunks() {
        for cluster in chunk.valid().graphemes(true) {
            let columns = cluster.chars().map(char_display_width).sum::<u64>();
            unit(cluster.as_bytes(), columns as usize);
        }
        for byte in chunk.invalid() {
            unit(std::slice::from_ref(byte), 1);
        }
    }
    out.extend_from_slice(&line[start..]);
}

#[inline(never)]
pub fn fold(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut width = 80usize;
    let mut spaces = false;
    let mut by_bytes = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--spaces" { spaces = true; }
            else if a == "--bytes" { by_bytes = true; }
            else if let Some(v) = a.strip_prefix("--width=") {
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => width = n,
                    _ => { crate::applets::err_val(io, "fold", "invalid number of columns:", &(v)); return 1; }
                }
            } else if a == "--width" {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n > 0 => width = n,
                    _ => { io.err("fold: invalid number of columns\n"); return 1; }
                }
            } else if !a.starts_with("--") && a.len() > 1 && a[1..].bytes().all(|b| b.is_ascii_digit()) {
                match a[1..].parse::<usize>() {
                    Ok(n) if n > 0 => width = n,
                    _ => {
                        crate::applets::err_val(io, "fold", "invalid number of columns:", &a[1..]);
                        return 1;
                    }
                }
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b's' => spaces = true,
                        b'b' => by_bytes = true,
                        b'w' => {
                            let v = if k + 1 < bs.len() {
                                Some(&a[k + 1..])
                            } else {
                                i += 1;
                                args.get(i).map(|s| s.as_str())
                            };
                            match v.and_then(|s| s.parse::<usize>().ok()) {
                                Some(n) if n > 0 => width = n,
                                _ => {
                                    crate::applets::err_val(io, "fold", "invalid number of columns:", &(v.unwrap_or("")));
                                    return 1;
                                }
                            }
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "fold", c as char); return 1; }
                    }
                    k += 1;
                }
            } else {
                crate::applets::err_unrec_opt(io, "fold", a);
                return 1;
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if files.is_empty() { files.push("-".into()); }
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut st = 0;
    let utf8 = !by_bytes && !is_c_locale_env();
    let mut chunk_buf = vec![0u8; 256 * 1024];
    let mut scratch = Vec::with_capacity(256 * 1024 + 32 * 1024);
    let fold_bytes = |mut cur: &[u8], dst: &mut Vec<u8>| {
        if !spaces {
            while cur.len() > width {
                dst.extend_from_slice(&cur[..width]);
                dst.push(b'\n');
                cur = &cur[width..];
            }
            dst.extend_from_slice(cur);
        } else if by_bytes {
            while cur.len() > width {
                let split_at = memchr::memrchr2(b' ', b'\t', &cur[..width]).map_or(width, |sp| sp + 1);
                dst.extend_from_slice(&cur[..split_at]);
                dst.push(b'\n');
                cur = &cur[split_at..];
            }
            dst.extend_from_slice(cur);
        } else {
            while cur.len() > width {
                let split_at = memchr::memrchr(b' ', &cur[..width]).map_or(width, |sp| sp + 1);
                dst.extend_from_slice(&cur[..split_at]);
                dst.push(b'\n');
                cur = &cur[split_at..];
            }
            dst.extend_from_slice(cur);
        }
    };
    let fold_tabs = |mut cur: &[u8], dst: &mut Vec<u8>| {
        let pick_split = |cur: &[u8], break_idx: usize, last_tab: usize| -> usize {
            if !spaces {
                return break_idx;
            }
            if break_idx > last_tab {
                if let Some(sp) = memchr::memrchr(b' ', &cur[last_tab..break_idx]) {
                    return last_tab + sp + 1;
                }
            }
            if last_tab > 0 { last_tab } else { break_idx }
        };
        loop {
            let mut pos = 0usize;
            let mut col = 0usize;
            let mut last_tab = 0usize;
            let mut split_at = cur.len();
            while pos < cur.len() {
                if col >= width {
                    split_at = pick_split(cur, pos, last_tab);
                    break;
                }
                let rem = width - col;
                let avail_len = cur.len() - pos;
                let scan_len = rem.min(avail_len);
                match memchr::memchr(b'\t', &cur[pos..pos + scan_len]) {
                    None => {
                        if avail_len <= rem {
                            break;
                        }
                        split_at = pick_split(cur, pos + rem, last_tab);
                        break;
                    }
                    Some(rel) => {
                        col += rel;
                        pos += rel;
                        let adv = 8 - (col & 7);
                        if col + adv > width && pos > 0 {
                            split_at = pick_split(cur, pos, last_tab);
                            break;
                        }
                        col += adv;
                        pos += 1;
                        last_tab = pos;
                    }
                }
            }
            dst.extend_from_slice(&cur[..split_at]);
            if split_at >= cur.len() {
                break;
            }
            dst.push(b'\n');
            cur = &cur[split_at..];
        }
    };
    let fold_ctrl = |mut cur: &[u8], dst: &mut Vec<u8>| {
        if memchr::memchr2(b'\r', 0x08, cur).is_none() {
            fold_tabs(cur, dst);
            return;
        }
        loop {
            if cur.len() <= width && memchr::memchr(b'\t', cur).is_none() {
                dst.extend_from_slice(cur);
                break;
            }
            let mut col = 0usize;
            let mut split_at = cur.len();
            let mut last_sp = None;
            for (idx, &b) in cur.iter().enumerate() {
                let adv = if b == b'\t' { 8 - (col % 8) } else if b == 0x08 || b == b'\r' { 0 } else { 1 };
                if col + adv > width && idx > 0 {
                    split_at = if spaces { last_sp.unwrap_or(idx) } else { idx };
                    break;
                }
                if b == b'\r' { col = 0; }
                else if b == 0x08 { col = col.saturating_sub(1); }
                else { col += adv; }
                if b == b' ' || b == b'\t' { last_sp = Some(idx + 1); }
            }
            dst.extend_from_slice(&cur[..split_at]);
            if split_at >= cur.len() { break; }
            dst.push(b'\n');
            cur = &cur[split_at..];
        }
    };
    for f in &files {
        let in_file = match open_in_file(f, io, cwd, "fold") { Ok(x) => x, Err(()) => { st = 1; continue; } };
        let mut raw_rd = in_file.as_file();
        let mut valid = 0usize;
        let mut eof = false;
        while !eof || valid > 0 {
            while !eof && valid < chunk_buf.len() {
                match raw_rd.read(&mut chunk_buf[valid..]) {
                    Ok(0) => eof = true,
                    Ok(n) => valid += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        crate::applets::err_io(io, "fold", f, &e);
                        st = 1;
                        eof = true;
                        valid = 0;
                        break;
                    }
                }
            }
            if valid == 0 {
                break;
            }
            let cut_at = if eof {
                valid
            } else if let Some(nl) = memchr::memrchr(b'\n', &chunk_buf[..valid]) {
                nl + 1
            } else {
                chunk_buf.resize(chunk_buf.len() * 2, 0);
                continue;
            };
            let chunk = &chunk_buf[..cut_at];
            scratch.clear();
            scratch.reserve(chunk.len());
            let chunk_has_ctrl = !by_bytes && memchr::memchr3(b'\t', b'\r', 0x08, chunk).is_some();
            let chunk_has_cr_bs = chunk_has_ctrl && memchr::memchr2(b'\r', 0x08, chunk).is_some();
            let mut start = 0usize;
            if utf8 && !chunk.is_ascii() {
                for nl in memchr::memchr_iter(b'\n', chunk) {
                    fold_utf8(&chunk[start..nl], width, spaces, &mut scratch);
                    scratch.push(b'\n');
                    start = nl + 1;
                }
                fold_utf8(&chunk[start..], width, spaces, &mut scratch);
            } else if !chunk_has_ctrl {
                for nl in memchr::memchr_iter(b'\n', chunk) {
                    fold_bytes(&chunk[start..nl], &mut scratch);
                    scratch.push(b'\n');
                    start = nl + 1;
                }
                if start < chunk.len() {
                    fold_bytes(&chunk[start..], &mut scratch);
                }
            } else if !chunk_has_cr_bs {
                for nl in memchr::memchr_iter(b'\n', chunk) {
                    fold_tabs(&chunk[start..nl], &mut scratch);
                    scratch.push(b'\n');
                    start = nl + 1;
                }
                if start < chunk.len() {
                    fold_tabs(&chunk[start..], &mut scratch);
                }
            } else {
                for nl in memchr::memchr_iter(b'\n', chunk) {
                    fold_ctrl(&chunk[start..nl], &mut scratch);
                    scratch.push(b'\n');
                    start = nl + 1;
                }
                if start < chunk.len() {
                    fold_ctrl(&chunk[start..], &mut scratch);
                }
            }
            if !scratch.is_empty() {
                if let Err(e) = out.write_all(&scratch) {
                    return finish_w(Err(e), st);
                }
            }
            if cut_at < valid {
                chunk_buf.copy_within(cut_at..valid, 0);
            }
            valid -= cut_at;
        }
    }
    finish_w(out.flush(), st)
}

// ========================================================================= join

#[inline(never)]
pub fn join_with_locale(args: &[String], io: &Io, cwd: &Path, c_locale: bool) -> i32 {
    enum JoinDelim {
        Blank,
        Byte(u8),
        Bytes(Vec<u8>),
    }
    let (mut f1, mut f2) = (1usize, 1usize);
    let mut delim_spec: Option<String> = None;
    let mut empty_delim = false;
    let mut unpair1 = false;
    let mut unpair2 = false;
    let mut only_unpair = false;
    let mut empty_str = String::new();
    let mut icase = false;
    let mut header = false;
    let mut zero = false;
    // 0 = GNU default (warn once per file on disorder after seeing unpairable, continue, exit 1),
    // 1 = --check-order (always check, stop immediately), 2 = --nocheck-order (disabled).
    let mut order_mode: u8 = 0;
    let mut fmt_specs: Vec<String> = Vec::new();
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    let parse_field_num = |v: &str| -> Result<usize, ()> {
        match v.parse::<usize>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(()),
        }
    };
    let bad_field = |v: &str| crate::applets::err_val(io, "join", "invalid field number:", &(v));
    let bad_file = |v: &str| crate::applets::err_val(io, "join", "invalid file number:", &(v));
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--header" { header = true; }
            else if a == "--ignore-case" { icase = true; }
            else if a == "--zero-terminated" { zero = true; }
            else if a == "--check-order" { order_mode = 1; }
            else if a == "--nocheck-order" { order_mode = 2; }
            else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1usize;
                while k < bs.len() {
                    let take = |i: &mut usize, k: usize| -> Option<&str> {
                        if k + 1 < bs.len() {
                            Some(&a[k + 1..])
                        } else {
                            *i += 1;
                            args.get(*i).map(|s| s.as_str())
                        }
                    };
                    match bs[k] {
                        b'i' => icase = true,
                        b'z' => zero = true,
                        b'1' | b'2' | b'j' => {
                            let opt = bs[k];
                            let Some(v) = take(&mut i, k) else {
                                io.errf(format_args!("join: option requires an argument -- '{}'\n", opt as char));
                                return 1;
                            };
                            match parse_field_num(v) {
                                Ok(n) => {
                                    if opt != b'2' { f1 = n; }
                                    if opt != b'1' { f2 = n; }
                                }
                                Err(()) => { bad_field(v); return 1; }
                            }
                            break;
                        }
                        b't' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("join: option requires an argument -- 't'\n");
                                return 1;
                            };
                            if v.is_empty() { empty_delim = true; delim_spec = None; }
                            else { empty_delim = false; delim_spec = Some(v.to_string()); }
                            break;
                        }
                        b'a' | b'v' => {
                            let opt = bs[k];
                            if opt == b'v' { only_unpair = true; }
                            let Some(v) = take(&mut i, k) else {
                                io.errf(format_args!("join: option requires an argument -- '{}'\n", opt as char));
                                return 1;
                            };
                            match v {
                                "1" => unpair1 = true,
                                "2" => unpair2 = true,
                                _ => { bad_file(v); return 1; }
                            }
                            break;
                        }
                        b'e' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("join: option requires an argument -- 'e'\n");
                                return 1;
                            };
                            empty_str = v.to_string();
                            break;
                        }
                        b'o' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("join: option requires an argument -- 'o'\n");
                                return 1;
                            };
                            fmt_specs.push(v.to_string());
                            break;
                        }
                        c => {
                            crate::applets::err_invalid_opt(io, "join", c as char);
                            return 1;
                        }
                    }
                    k += 1;
                }
            } else {
                crate::applets::err_unrec_opt(io, "join", a);
                return 1;
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    let rec_sep = if zero { 0u8 } else { b'\n' };
    let delim = if empty_delim {
        JoinDelim::Byte(rec_sep)
    } else if let Some(ref ds) = delim_spec {
        let too_long = if c_locale { ds.len() != 1 } else { ds.chars().count() != 1 };
        if too_long {
            io.errf(format_args!("join: multi-character tab '{}'\n", ds));
            return 1;
        }
        if ds.len() == 1 {
            JoinDelim::Byte(ds.as_bytes()[0])
        } else {
            JoinDelim::Bytes(ds.as_bytes().to_vec())
        }
    } else {
        JoinDelim::Blank
    };
    if files.len() != 2 { io.err("join: requires two files\n"); return 1; }
    enum JoinFmt {
        Default,
        Auto,
        Cols(Vec<(u8, usize)>), // (0=key, 1=file1, 2=file2; 0-based col idx)
    }
    let parsed_fmt = if fmt_specs.is_empty() {
        JoinFmt::Default
    } else if fmt_specs.len() == 1 && fmt_specs[0] == "auto" {
        JoinFmt::Auto
    } else {
        let mut items = Vec::new();
        for fs in &fmt_specs {
            if fs == "auto" {
                if items.is_empty() && fmt_specs.iter().all(|s| s == "auto") {
                    break;
                }
                crate::applets::err_val(io, "join", "invalid field spec:", fs);
                return 1;
            }
            for item in fs.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|x| !x.is_empty()) {
                if item == "0" {
                    items.push((0u8, 0usize));
                } else if let Some((fno, ci)) = item.split_once('.').and_then(|(f, c)| {
                    let fno = match f { "1" => 1u8, "2" => 2u8, _ => return None };
                    let ci = c.parse::<usize>().ok().filter(|&n| n > 0)?;
                    Some((fno, ci - 1))
                }) {
                    items.push((fno, ci));
                } else {
                    crate::applets::err_val(io, "join", "invalid field spec:", &(item));
                    return 1;
                }
            }
        }
        if items.is_empty() {
            if fmt_specs.iter().all(|s| s == "auto") {
                JoinFmt::Auto
            } else {
                io.err("join: invalid field spec: ''\n");
                return 1;
            }
        } else {
            JoinFmt::Cols(items)
        }
    };
    let in1 = match open_in_file(&files[0], io, cwd, "join") { Ok(f) => f, Err(()) => return 1 };
    let in2 = match open_in_file(&files[1], io, cwd, "join") { Ok(f) => f, Err(()) => return 1 };
    let osep_storage;
    let osep_b: &[u8] = match &delim {
        JoinDelim::Blank => b" ",
        JoinDelim::Byte(b) => { osep_storage = [*b]; &osep_storage }
        JoinDelim::Bytes(bs) => bs.as_slice(),
    };
    let empty_b = empty_str.as_bytes();

    // GNU/POSIX join default field separator is blank (' ' and '\t' only; never \r, \v, \f, or NBSP).
    fn next_ws_tok(line: &[u8], p: &mut usize) -> Option<(usize, usize)> {
        let n = line.len();
        while *p < n && matches!(line[*p], b' ' | b'\t') { *p += 1; }
        let s = *p;
        while *p < n && !matches!(line[*p], b' ' | b'\t') { *p += 1; }
        (*p > s).then_some((s, *p))
    }

    #[inline(never)]
    fn join_split_ranges(line: &[u8], delim: &JoinDelim, out: &mut Vec<(usize, usize)>) {
        out.clear();
        match delim {
            JoinDelim::Byte(d) => {
                let mut s = 0;
                for pos in memchr::memchr_iter(*d, line) {
                    out.push((s, pos));
                    s = pos + 1;
                }
                out.push((s, line.len()));
            }
            JoinDelim::Bytes(ds) => {
                let mut s = 0;
                let dlen = ds.len();
                for pos in memchr::memmem::find_iter(line, ds) {
                    out.push((s, pos));
                    s = pos + dlen;
                }
                out.push((s, line.len()));
            }
            JoinDelim::Blank => {
                let mut p = 0;
                while let Some(r) = next_ws_tok(line, &mut p) { out.push(r); }
            }
        }
    }

    #[inline(always)]
    fn join_key_bounds(line: &[u8], f: usize, delim: &JoinDelim) -> (usize, usize) {
        let target = f.saturating_sub(1);
        match delim {
            JoinDelim::Byte(d) => {
                if target == 0 {
                    return match memchr::memchr(*d, line) {
                        Some(pos) => (0, pos),
                        None => (0, line.len()),
                    };
                }
                let mut s = 0;
                let mut idx = 0;
                for pos in memchr::memchr_iter(*d, line) {
                    if idx == target { return (s, pos); }
                    idx += 1;
                    s = pos + 1;
                }
                if idx == target { (s, line.len()) } else { (0, 0) }
            }
            JoinDelim::Bytes(ds) => {
                let mut s = 0;
                let mut idx = 0;
                let dlen = ds.len();
                for pos in memchr::memmem::find_iter(line, ds) {
                    if idx == target { return (s, pos); }
                    idx += 1;
                    s = pos + dlen;
                }
                if idx == target { (s, line.len()) } else { (0, 0) }
            }
            JoinDelim::Blank => {
                let mut p = 0;
                if target == 0 {
                    return next_ws_tok(line, &mut p).unwrap_or((0, 0));
                }
                let mut idx = 0;
                while let Some((s, e)) = next_ws_tok(line, &mut p) {
                    if idx == target { return (s, e); }
                    idx += 1;
                }
                (0, 0)
            }
        }
    }

    #[inline(always)]
    fn join_key_slice<'a>(line: &'a [u8], f: usize, delim: &JoinDelim) -> &'a [u8] {
        let (s, e) = join_key_bounds(line, f, delim);
        &line[s..e]
    }

    struct JoinReader<'a> {
        file: Option<&'a File>,
        buf: Vec<u8>,
        pos: usize,
        valid: usize,
        eof: bool,
        rec_sep: u8,
        line_no: usize,
        cur: (usize, usize),
        cur_key: (usize, usize),
        has_cur: bool,
    }

    impl<'a> JoinReader<'a> {
        fn new(file: Option<&'a File>, rec_sep: u8) -> Self {
            Self {
                file,
                buf: if file.is_some() { vec![0u8; 256 * 1024] } else { Vec::new() },
                pos: 0,
                valid: 0,
                eof: file.is_none(),
                rec_sep,
                line_no: 0,
                cur: (0, 0),
                cur_key: (0, 0),
                has_cur: false,
            }
        }
        #[inline(always)]
        fn cur_line(&self) -> &[u8] {
            &self.buf[self.cur.0..self.cur.1]
        }
        #[inline(always)]
        fn cur_key(&self) -> &[u8] {
            &self.buf[self.cur_key.0..self.cur_key.1]
        }
        #[inline(always)]
        fn peek_in_buf(&self, f: usize, delim: &JoinDelim) -> Option<((usize, usize), (usize, usize))> {
            let rel = memchr::memchr(self.rec_sep, &self.buf[self.pos..self.valid])?;
            let st = self.pos;
            let en = st + rel;
            let (ks, ke) = join_key_bounds(&self.buf[st..en], f, delim);
            Some(((st, en), (st + ks, st + ke)))
        }
        #[inline(always)]
        fn commit_peek(&mut self, cur: (usize, usize), key: (usize, usize)) {
            self.pos = cur.1 + 1;
            self.line_no += 1;
            self.cur = cur;
            self.cur_key = key;
            self.has_cur = true;
        }
        #[inline]
        fn advance(
            &mut self,
            f: usize,
            delim: &JoinDelim,
            io: &Io,
            name: &str,
            out_batch: &mut Vec<u8>,
            out: &mut BufWriter<&Stream>,
        ) -> Result<bool, ()> {
            if let Some(rel) = memchr::memchr(self.rec_sep, &self.buf[self.pos..self.valid]) {
                let st = self.pos;
                let en = st + rel;
                self.pos = en + 1;
                self.line_no += 1;
                self.cur = (st, en);
                let (ks, ke) = join_key_bounds(&self.buf[st..en], f, delim);
                self.cur_key = (st + ks, st + ke);
                self.has_cur = true;
                return Ok(true);
            }
            self.advance_refill(f, delim, io, name, out_batch, out)
        }
        #[cold]
        fn advance_refill(
            &mut self,
            f: usize,
            delim: &JoinDelim,
            io: &Io,
            name: &str,
            out_batch: &mut Vec<u8>,
            out: &mut BufWriter<&Stream>,
        ) -> Result<bool, ()> {
            if !self.eof {
                let rem = self.valid - self.pos;
                if rem > 0 && self.pos > 0 {
                    self.buf.copy_within(self.pos..self.valid, 0);
                }
                self.pos = 0;
                self.valid = rem;
                let mut file = match self.file {
                    Some(fl) => fl,
                    None => {
                        self.eof = true;
                        self.has_cur = false;
                        return Ok(false);
                    }
                };
                loop {
                    if self.valid == self.buf.len() {
                        let new_len = (self.buf.len() * 2).max(256 * 1024);
                        self.buf.resize(new_len, 0);
                    }
                    let old_valid = self.valid;
                    match file.read(&mut self.buf[old_valid..]) {
                        Ok(0) => {
                            self.eof = true;
                            break;
                        }
                        Ok(n) => {
                            self.valid += n;
                            if memchr::memchr(self.rec_sep, &self.buf[old_valid..self.valid]).is_some() {
                                break;
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => {
                            if !out_batch.is_empty() {
                                let _ = out.write_all(out_batch);
                                out_batch.clear();
                            }
                            let _ = out.flush();
                            crate::applets::err_io(io, "join", name, &e);
                            return Err(());
                        }
                    }
                }
            }
            if let Some(rel) = memchr::memchr(self.rec_sep, &self.buf[self.pos..self.valid]) {
                let st = self.pos;
                let en = st + rel;
                self.pos = en + 1;
                self.line_no += 1;
                self.cur = (st, en);
                let (ks, ke) = join_key_bounds(&self.buf[st..en], f, delim);
                self.cur_key = (st + ks, st + ke);
                self.has_cur = true;
                return Ok(true);
            }
            if self.pos < self.valid {
                let st = self.pos;
                let en = self.valid;
                self.pos = en;
                self.line_no += 1;
                self.cur = (st, en);
                let (ks, ke) = join_key_bounds(&self.buf[st..en], f, delim);
                self.cur_key = (st + ks, st + ke);
                self.has_cur = true;
                return Ok(true);
            }
            self.has_cur = false;
            Ok(false)
        }
    }

    let cmp_k = |a: &[u8], b: &[u8]| -> Ordering {
        if icase {
            a.iter().map(|x| x.to_ascii_lowercase()).cmp(b.iter().map(|x| x.to_ascii_lowercase()))
        } else {
            a.cmp(b)
        }
    };

    let Some(mut out) = out_writer(io) else { return 1 };
    let mut out_batch: Vec<u8> = Vec::with_capacity(128 * 1024 + 512);
    let mut r1 = JoinReader::new(Some(in1.as_file()), rec_sep);
    let mut r2 = JoinReader::new(if is_dev_stdin(&files[0]) && is_dev_stdin(&files[1]) { None } else { Some(in2.as_file()) }, rec_sep);
    if r1.advance(f1, &delim, io, &files[0], &mut out_batch, &mut out).is_err() { return 1; }
    if r2.advance(f2, &delim, io, &files[1], &mut out_batch, &mut out).is_err() { return 1; }
    let mut rng1: Vec<(usize, usize)> = Vec::new();
    let mut rng2: Vec<(usize, usize)> = Vec::new();

    let auto_cols: Option<Vec<(u8, usize)>> = if matches!(parsed_fmt, JoinFmt::Auto) {
        let nf1 = if r1.has_cur { join_split_ranges(r1.cur_line(), &delim, &mut rng1); rng1.len() } else { 0 };
        let nf2 = if r2.has_cur { join_split_ranges(r2.cur_line(), &delim, &mut rng2); rng2.len() } else { 0 };
        let mut cols = vec![(0u8, 0usize)];
        for idx in 0..nf1 {
            if idx + 1 != f1 { cols.push((1, idx)); }
        }
        for idx in 0..nf2 {
            if idx + 1 != f2 { cols.push((2, idx)); }
        }
        Some(cols)
    } else {
        None
    };
    let spec_cols: Option<&[(u8, usize)]> = match &parsed_fmt {
        JoinFmt::Cols(c) => Some(c.as_slice()),
        JoinFmt::Auto => auto_cols.as_deref(),
        JoinFmt::Default => None,
    };

    let mut write_pair = |out: &mut BufWriter<&Stream>, out_batch: &mut Vec<u8>, l1: Option<&[u8]>, l2: Option<&[u8]>, key: &[u8]| -> std::io::Result<()> {
        if let Some(sc) = spec_cols {
            if let Some(a1) = l1 { join_split_ranges(a1, &delim, &mut rng1); } else { rng1.clear(); }
            if let Some(a2) = l2 { join_split_ranges(a2, &delim, &mut rng2); } else { rng2.clear(); }
            for (ci_out, &(fno, ci)) in sc.iter().enumerate() {
                if ci_out > 0 { out_batch.extend_from_slice(osep_b); }
                let val = match fno {
                    0 => if key.is_empty() { empty_b } else { key },
                    1 => match (l1, rng1.get(ci)) {
                        (Some(a1), Some(&(a, b))) if a < b => &a1[a..b],
                        _ => empty_b,
                    },
                    2 => match (l2, rng2.get(ci)) {
                        (Some(a2), Some(&(a, b))) if a < b => &a2[a..b],
                        _ => empty_b,
                    },
                    _ => b"",
                };
                out_batch.extend_from_slice(val);
            }
            out_batch.push(rec_sep);
        } else {
            out_batch.extend_from_slice(if key.is_empty() { empty_b } else { key });
            let emit_fields = |buf: &mut Vec<u8>, line: &[u8], skip_f: usize, rng: &mut Vec<(usize, usize)>| {
                match &delim {
                    JoinDelim::Blank if skip_f == 1 => {
                        let mut p = 0usize;
                        let _ = next_ws_tok(line, &mut p);
                        while let Some((a, b)) = next_ws_tok(line, &mut p) {
                            buf.extend_from_slice(osep_b);
                            buf.extend_from_slice(&line[a..b]);
                        }
                    }
                    JoinDelim::Byte(d) if skip_f == 1 && empty_b.is_empty() => {
                        if let Some(first) = memchr::memchr(*d, line) {
                            let rest = &line[first + 1..];
                            if osep_b == [*d] {
                                buf.push(*d);
                                buf.extend_from_slice(rest);
                            } else {
                                let mut s = 0usize;
                                for pos in memchr::memchr_iter(*d, rest) {
                                    buf.extend_from_slice(osep_b);
                                    buf.extend_from_slice(&rest[s..pos]);
                                    s = pos + 1;
                                }
                                buf.extend_from_slice(osep_b);
                                buf.extend_from_slice(&rest[s..]);
                            }
                        }
                    }
                    _ => {
                        join_split_ranges(line, &delim, rng);
                        for (idx, &(a, b)) in rng.iter().enumerate() {
                            if idx + 1 != skip_f {
                                buf.extend_from_slice(osep_b);
                                buf.extend_from_slice(if a < b { &line[a..b] } else { empty_b });
                            }
                        }
                    }
                }
            };
            if let Some(a1) = l1 { emit_fields(out_batch, a1, f1, &mut rng1); }
            if let Some(a2) = l2 { emit_fields(out_batch, a2, f2, &mut rng2); }
            out_batch.push(rec_sep);
        }
        if out_batch.len() >= 128 * 1024 {
            out.write_all(out_batch)?;
            out_batch.clear();
        }
        Ok(())
    };

    if header && (r1.has_cur || r2.has_cur) {
        let k = if r1.has_cur { r1.cur_key() } else { r2.cur_key() };
        if let Err(e) = write_pair(&mut out, &mut out_batch, r1.has_cur.then(|| r1.cur_line()), r2.has_cur.then(|| r2.cur_line()), k) {
            return finish_w(Err(e), 0);
        }
        if r1.has_cur && r1.advance(f1, &delim, io, &files[0], &mut out_batch, &mut out).is_err() { return 1; }
        if r2.has_cur && r2.advance(f2, &delim, io, &files[1], &mut out_batch, &mut out).is_err() { return 1; }
    }

    let mut prev1 = Vec::new();
    let mut prev2 = Vec::new();
    let mut seen_unpairable = false;
    let (mut warned1, mut warned2) = (false, false);
    let mut key1_buf = Vec::new();
    let mut key2_buf = Vec::new();
    let mut grp1: Vec<Vec<u8>> = Vec::new();
    let mut grp2: Vec<Vec<u8>> = Vec::new();

    // Fast-path flags for 1-to-1 matched pairs with default format & join field 1.
    let fast_byte_emit = spec_cols.is_none()
        && f1 == 1
        && f2 == 1
        && empty_b.is_empty()
        && matches!(&delim, JoinDelim::Byte(d) if osep_b == [*d]);
    let fast_blank_emit = spec_cols.is_none()
        && f1 == 1
        && f2 == 1
        && empty_b.is_empty()
        && matches!(&delim, JoinDelim::Blank);

    // GNU join checks sort order at the moment each new line is read from a file.
    macro_rules! check_disorder {
        ($file:expr, $ln:expr, $line:expr, $key:expr, $prev:expr, $warned:expr) => {
            if (order_mode == 1 || (order_mode == 0 && seen_unpairable))
                && !$warned
                && cmp_k($key, $prev) == Ordering::Less
            {
                if !out_batch.is_empty() {
                    let _ = out.write_all(&out_batch);
                    out_batch.clear();
                }
                let _ = out.flush();
                io.errf(format_args!("join: {}:{}: is not sorted: {}\n", $file, $ln, String::from_utf8_lossy($line)));
                $warned = true;
                if order_mode == 1 {
                    return 1;
                }
            }
        };
    }

    while r1.has_cur && r2.has_cur {
        let ord = cmp_k(r1.cur_key(), r2.cur_key());
        match ord {
            Ordering::Less => {
                if unpair1 {
                    if let Err(e) = write_pair(&mut out, &mut out_batch, Some(r1.cur_line()), None, r1.cur_key()) { return finish_w(Err(e), 0); }
                }
                if order_mode != 2 {
                    prev1.clear();
                    prev1.extend_from_slice(r1.cur_key());
                }
                if r1.advance(f1, &delim, io, &files[0], &mut out_batch, &mut out).is_err() { return 1; }
                if r1.has_cur {
                    check_disorder!(files[0], r1.line_no, r1.cur_line(), r1.cur_key(), &prev1, warned1);
                }
                seen_unpairable = true;
            }
            Ordering::Greater => {
                if unpair2 {
                    if let Err(e) = write_pair(&mut out, &mut out_batch, None, Some(r2.cur_line()), r2.cur_key()) { return finish_w(Err(e), 0); }
                }
                if order_mode != 2 {
                    prev2.clear();
                    prev2.extend_from_slice(r2.cur_key());
                }
                if r2.advance(f2, &delim, io, &files[1], &mut out_batch, &mut out).is_err() { return 1; }
                if r2.has_cur {
                    check_disorder!(files[1], r2.line_no, r2.cur_line(), r2.cur_key(), &prev2, warned2);
                }
                seen_unpairable = true;
            }
            Ordering::Equal => {
                // Zero-copy 1-to-1 fast path: peek next records directly inside both 256 KiB chunk buffers.
                if let (Some((nc1, nk1)), Some((nc2, nk2))) = (r1.peek_in_buf(f1, &delim), r2.peek_in_buf(f2, &delim)) {
                    let k1 = r1.cur_key();
                    let k2 = r2.cur_key();
                    let next_k1 = &r1.buf[nk1.0..nk1.1];
                    let next_k2 = &r2.buf[nk2.0..nk2.1];
                    let c1 = cmp_k(next_k1, k1);
                    let c2 = cmp_k(next_k2, k2);
                    if c1 != Ordering::Equal && c2 != Ordering::Equal {
                        if order_mode == 1 || (order_mode == 0 && seen_unpairable) {
                            if c1 == Ordering::Less && !warned1 {
                                check_disorder!(files[0], r1.line_no + 1, &r1.buf[nc1.0..nc1.1], next_k1, k1, warned1);
                            }
                            if c2 == Ordering::Less && !warned2 {
                                check_disorder!(files[1], r2.line_no + 1, &r2.buf[nc2.0..nc2.1], next_k2, k2, warned2);
                            }
                        }
                        if !only_unpair {
                            let l1 = r1.cur_line();
                            let l2 = r2.cur_line();
                            if fast_byte_emit {
                                let k2_rel_end = r2.cur_key.1 - r2.cur.0;
                                out_batch.extend_from_slice(l1);
                                out_batch.extend_from_slice(&l2[k2_rel_end..]);
                                out_batch.push(rec_sep);
                                if out_batch.len() >= 128 * 1024 {
                                    if let Err(e) = out.write_all(&out_batch) { return finish_w(Err(e), 0); }
                                    out_batch.clear();
                                }
                            } else if fast_blank_emit {
                                out_batch.reserve(l1.len() + l2.len() + 2);
                                out_batch.extend_from_slice(k1);
                                let mut p1 = r1.cur_key.1 - r1.cur.0;
                                let mut p2 = r2.cur_key.1 - r2.cur.0;
                                if osep_b.len() == 1 {
                                    let od = osep_b[0];
                                    while let Some((a, b)) = next_ws_tok(l1, &mut p1) {
                                        out_batch.push(od);
                                        out_batch.extend_from_slice(&l1[a..b]);
                                    }
                                    while let Some((a, b)) = next_ws_tok(l2, &mut p2) {
                                        out_batch.push(od);
                                        out_batch.extend_from_slice(&l2[a..b]);
                                    }
                                } else {
                                    while let Some((a, b)) = next_ws_tok(l1, &mut p1) {
                                        out_batch.extend_from_slice(osep_b);
                                        out_batch.extend_from_slice(&l1[a..b]);
                                    }
                                    while let Some((a, b)) = next_ws_tok(l2, &mut p2) {
                                        out_batch.extend_from_slice(osep_b);
                                        out_batch.extend_from_slice(&l2[a..b]);
                                    }
                                }
                                out_batch.push(rec_sep);
                                if out_batch.len() >= 128 * 1024 {
                                    if let Err(e) = out.write_all(&out_batch) { return finish_w(Err(e), 0); }
                                    out_batch.clear();
                                }
                            } else if let Err(e) = write_pair(&mut out, &mut out_batch, Some(l1), Some(l2), k1) {
                                return finish_w(Err(e), 0);
                            }
                        }
                        r1.commit_peek(nc1, nk1);
                        r2.commit_peek(nc2, nk2);
                        continue;
                    }
                }
                // General group / chunk-boundary / EOF path.
                key1_buf.clear();
                key1_buf.extend_from_slice(r1.cur_key());
                key2_buf.clear();
                key2_buf.extend_from_slice(r2.cur_key());
                let mut g1 = 0usize;
                loop {
                    if g1 == grp1.len() { grp1.push(Vec::new()); }
                    grp1[g1].clear();
                    grp1[g1].extend_from_slice(r1.cur_line());
                    g1 += 1;
                    if r1.advance(f1, &delim, io, &files[0], &mut out_batch, &mut out).is_err() { return 1; }
                    if !r1.has_cur {
                        break;
                    }
                    let na = r1.cur_key();
                    if cmp_k(na, &key1_buf) != Ordering::Equal {
                        check_disorder!(files[0], r1.line_no, r1.cur_line(), na, &key1_buf, warned1);
                        break;
                    }
                }
                let mut g2 = 0usize;
                loop {
                    if g2 == grp2.len() { grp2.push(Vec::new()); }
                    grp2[g2].clear();
                    grp2[g2].extend_from_slice(r2.cur_line());
                    g2 += 1;
                    if r2.advance(f2, &delim, io, &files[1], &mut out_batch, &mut out).is_err() { return 1; }
                    if !r2.has_cur {
                        break;
                    }
                    let nb = r2.cur_key();
                    if cmp_k(nb, &key2_buf) != Ordering::Equal {
                        check_disorder!(files[1], r2.line_no, r2.cur_line(), nb, &key2_buf, warned2);
                        break;
                    }
                }
                if !only_unpair {
                    for x in 0..g1 {
                        let k1 = if x == 0 && !icase { key1_buf.as_slice() } else { join_key_slice(&grp1[x], f1, &delim) };
                        for y in 0..g2 {
                            if let Err(e) = write_pair(&mut out, &mut out_batch, Some(&grp1[x]), Some(&grp2[y]), k1) {
                                return finish_w(Err(e), 0);
                            }
                        }
                    }
                }
                if order_mode != 2 {
                    std::mem::swap(&mut prev1, &mut key1_buf);
                    std::mem::swap(&mut prev2, &mut key2_buf);
                }
            }
        }
    }
    while r1.has_cur {
        if unpair1 {
            if let Err(e) = write_pair(&mut out, &mut out_batch, Some(r1.cur_line()), None, r1.cur_key()) { return finish_w(Err(e), 0); }
        }
        if order_mode != 2 {
            prev1.clear();
            prev1.extend_from_slice(r1.cur_key());
        }
        if r1.advance(f1, &delim, io, &files[0], &mut out_batch, &mut out).is_err() { return 1; }
        if r1.has_cur {
            check_disorder!(files[0], r1.line_no, r1.cur_line(), r1.cur_key(), &prev1, warned1);
        }
    }
    while r2.has_cur {
        if unpair2 {
            if let Err(e) = write_pair(&mut out, &mut out_batch, None, Some(r2.cur_line()), r2.cur_key()) { return finish_w(Err(e), 0); }
        }
        if order_mode != 2 {
            prev2.clear();
            prev2.extend_from_slice(r2.cur_key());
        }
        if r2.advance(f2, &delim, io, &files[1], &mut out_batch, &mut out).is_err() { return 1; }
        if r2.has_cur {
            check_disorder!(files[1], r2.line_no, r2.cur_line(), r2.cur_key(), &prev2, warned2);
        }
    }
    if !out_batch.is_empty() {
        if let Err(e) = out.write_all(&out_batch) {
            return finish_w(Err(e), 0);
        }
        out_batch.clear();
    }
    let st = if warned1 || warned2 {
        let _ = out.flush();
        io.err("join: input is not in sorted order\n");
        1
    } else {
        0
    };
    finish_w(out.flush(), st)
}
