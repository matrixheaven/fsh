use super::*;

// ========================================================================= uniq

#[inline(never)]
fn utf8_char_offset(s: &[u8], mut n: usize) -> usize {
    let mut i = 0;
    while i < s.len() && n > 0 {
        let len = match std::str::from_utf8(&s[i..(i + 4).min(s.len())]) {
            Ok(v) => v.chars().next().map_or(1, char::len_utf8),
            Err(e) if e.valid_up_to() > 0 => {
                std::str::from_utf8(&s[i..i + e.valid_up_to()]).unwrap().chars().next().map_or(1, char::len_utf8)
            }
            Err(_) => 1,
        };
        i += len;
        n -= 1;
    }
    i
}

#[inline(never)]
fn parse_usize_opt(v: Option<&str>, cmd: &str, opt: &str, io: &Io) -> Option<usize> {
    let Some(s) = v else {
        crate::applets::err_opt_arg(io, cmd, opt);
        return None;
    };
    let t = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if t.starts_with('+') {
        io.errf(format_args!("{}: invalid number '{}' for '{}'\n", cmd, s, opt));
        return None;
    }
    match t.parse::<usize>() {
        Ok(n) => Some(n),
        Err(_) => {
            io.errf(format_args!("{}: invalid number '{}' for '{}'\n", cmd, s, opt));
            None
        }
    }
}

#[inline]
fn uniq_eq_icase(a: &[u8], b: &[u8], tr_mode: u8) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if tr_mode == 0 {
        return a.eq_ignore_ascii_case(b);
    }
    // GNU uniq -i compares byte-wise via locale `toupper`:
    // - tr_TR.utf8 (tr_mode == 1): ASCII 'i' has no single-byte uppercase so 'i' != 'I'.
    // - tr_TR ISO-8859-9 (tr_mode == 2): 'i' <-> 0xDD (İ), 'I' <-> 0xFD (ı), Latin-5 0xE0..0xFE <-> 0xC0..0xDE.
    let fold = |x: u8| -> u8 {
        if tr_mode == 1 {
            if x == b'i' { b'i' } else { x.to_ascii_uppercase() }
        } else {
            match x {
                b'i' => 0xdd,
                0xfd => b'I',
                b'a'..=b'z' => x - 32,
                0xe0..=0xf6 | 0xf8..=0xfc | 0xfe => x - 32,
                _ => x,
            }
        }
    };
    a.iter().zip(b.iter()).all(|(&x, &y)| fold(x) == fold(y))
}

#[inline(never)]
pub fn uniq_with_ctx(args: &[String], io: &Io, cwd: &Path, ctx: Option<&str>) -> i32 {
    let c_locale = matches!(ctx, Some("C" | "TR_SB"));
    let tr_mode: u8 = match ctx {
        Some("TR_UTF8") => 1,
        Some("TR_SB") => 2,
        _ => 0,
    };
    let (mut count, mut icase, mut zero) = (false, false, false);
    // GNU uniq 3-boolean model: output_unique, output_first_repeated, output_later_repeated
    let (mut out_unique, mut out_first_rep, mut out_later_rep) = (true, true, false);
    let mut delimit_groups: u8 = 0; // 0=none, 1=prepend, 2=separate
    let mut grouping: u8 = 0;       // 0=off, 1=separate, 2=prepend, 3=append, 4=both
    let mut used_filter_opt = false;
    let (mut skip_fields, mut skip_chars, mut check_chars) = (0usize, 0usize, None::<usize>);
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    const UNIQ_LONG: &[&str] = &[
        "--count", "--repeated", "--all-repeated", "--group", "--unique",
        "--ignore-case", "--zero-terminated", "--skip-fields", "--skip-chars", "--check-chars",
    ];
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a.starts_with("--") {
                match match_long_opt(a, UNIQ_LONG) {
                    Some(("--count", None)) => { count = true; used_filter_opt = true; }
                    Some(("--repeated", None)) => { out_unique = false; used_filter_opt = true; }
                    Some(("--all-repeated", inline)) => {
                        delimit_groups = match inline {
                            None | Some("none") => 0,
                            Some("prepend") => 1,
                            Some("separate") => 2,
                            Some(v) => { crate::applets::err_arg_for(io, "uniq", &(v), "--all-repeated"); return 1; }
                        };
                        out_unique = false; out_later_rep = true; used_filter_opt = true;
                    }
                    Some(("--group", inline)) => {
                        grouping = match inline {
                            None | Some("separate") => 1,
                            Some("prepend") => 2,
                            Some("append") => 3,
                            Some("both") => 4,
                            Some(v) => { crate::applets::err_arg_for(io, "uniq", &(v), "--group"); return 1; }
                        };
                    }
                    Some(("--unique", None)) => { out_first_rep = false; used_filter_opt = true; }
                    Some(("--ignore-case", None)) => icase = true,
                    Some(("--zero-terminated", None)) => zero = true,
                    Some((opt @ ("--skip-fields" | "--skip-chars" | "--check-chars"), inline)) => {
                        let v = inline.or_else(|| { i += 1; args.get(i).map(|s| s.as_str()) });
                        let Some(n) = parse_usize_opt(v, "uniq", opt, io) else { return 1; };
                        match opt {
                            "--skip-fields" => skip_fields = n,
                            "--skip-chars" => skip_chars = n,
                            _ => check_chars = Some(n),
                        }
                    }
                    _ => { crate::applets::err_unrec_opt(io, "uniq", a); return 1; }
                }
            } else if a.len() > 1 && a[1..].bytes().all(|b| b.is_ascii_digit()) {
                skip_fields = a[1..].parse::<usize>().unwrap_or(usize::MAX);
            } else {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'c' => { count = true; used_filter_opt = true; }
                        b'd' => { out_unique = false; used_filter_opt = true; }
                        b'D' => { out_unique = false; out_later_rep = true; delimit_groups = 0; used_filter_opt = true; }
                        b'u' => { out_first_rep = false; used_filter_opt = true; }
                        b'i' => icase = true,
                        b'z' => zero = true,
                        b'f' | b's' | b'w' => {
                            let ch = bs[k];
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(n) = parse_usize_opt(v, "uniq", &a[k..k + 1], io) else { return 1; };
                            match ch { b'f' => skip_fields = n, b's' => skip_chars = n, _ => check_chars = Some(n) }
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "uniq", c as char); return 1; }
                    }
                    k += 1;
                }
            }
        } else if !done && a.starts_with('+') && a.len() > 1 && a[1..].bytes().all(|b| b.is_ascii_digit()) {
            skip_chars = a[1..].parse::<usize>().unwrap_or(usize::MAX);
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if files.len() > 2 {
        crate::applets::err_extra(io, "uniq", &(files[2]));
        return 1;
    }
    if grouping != 0 && used_filter_opt {
        io.err("uniq: --group is mutually exclusive with -c/-d/-D/-u\n");
        return 1;
    }
    if count && out_later_rep {
        io.err("uniq: printing all duplicated lines and repeat counts is meaningless\n");
        return 1;
    }
    let inp = files.first().map(|s| s.as_str()).unwrap_or("-");
    let out_dev_fd = files.get(1).and_then(|s| dev_out_fd(s.as_str()));
    let same_in_out = match files.get(1).map(|s| s.as_str()) {
        Some(of) if of != "-" && out_dev_fd.is_none() && !is_dev_stdin(inp) => {
            crate::applets::fs_ops::same_file_id(&path::resolve(cwd, inp), &path::resolve(cwd, of), true, true)
        }
        _ => false,
    };
    let mem_in: Option<(Vec<u8>, usize)> = if same_in_out {
        match read_all_input(inp, io, cwd, "uniq") { Ok(b) => Some((b, 0)), Err(()) => return 1 }
    } else {
        None
    };
    let in_file = if mem_in.is_none() {
        match open_in_file(inp, io, cwd, "uniq") { Ok(f) => Some(f), Err(()) => return 1 }
    } else {
        None
    };
    let out_owned: Option<Stream> = match files.get(1).map(|s| s.as_str()) {
        Some(of) if of != "-" && out_dev_fd.is_none() => {
            let p = path::resolve(cwd, of);
            match File::create(&p) {
                Ok(f) => Some(f.into()),
                Err(e) => { crate::applets::err_io(io, "uniq", of, &e); return 1; }
            }
        }
        _ => None,
    };
    let out_ref: &Stream = match out_owned.as_ref() {
        Some(f) => f,
        None => match io.fds[out_dev_fd.unwrap_or(1)].as_deref() { Some(f) => f, None => return 1 },
    };
    let sep = if zero { 0u8 } else { b'\n' };

    // Fast path for standard `uniq` / `uniq -c` / `uniq -i` / `uniq -ic` / `uniq -d` / `uniq -u`:
    // direct 256 KiB raw reads, SWAR 8-byte case-folding compare, stack `{:7} ` integer formatting,
    // and direct 64 KiB output buffer writes (no BufWriter/fmt::Write overhead).
    if skip_fields == 0
        && skip_chars == 0
        && check_chars.is_none()
        && grouping == 0
        && delimit_groups == 0
        && tr_mode == 0
        && !out_later_rep
    {
        #[inline(always)]
        fn push_uniq_entry(obuf: &mut Vec<u8>, count: bool, cnt: u64, line: &[u8], sep: u8) {
            if count {
                let mut d = [b' '; 24];
                let mut v = cnt;
                let mut p = 24usize;
                loop {
                    p -= 1;
                    d[p] = b'0' + (v % 10) as u8;
                    v /= 10;
                    if v == 0 { break; }
                }
                let start = p.min(17); // 24 - 7 = 17 => minimum width 7 right-aligned
                obuf.extend_from_slice(&d[start..24]);
                obuf.push(b' ');
            }
            obuf.extend_from_slice(line);
            obuf.push(sep);
        }
        let mut out_f = out_ref;
        let mut obuf: Vec<u8> = Vec::with_capacity(96 * 1024);
        let mut prev: Vec<u8> = Vec::new();
        let mut has_prev = false;
        let mut run_cnt: u64 = 0;
        let mut wr: std::io::Result<()> = Ok(());
        let mut feed_fast = |line: &[u8]| -> std::io::Result<()> {
            if !has_prev {
                prev.extend_from_slice(line);
                has_prev = true;
                run_cnt = 1;
                return Ok(());
            }
            let same = if icase { eq_fold_bytes(&prev, line) } else { prev.as_slice() == line };
            if same {
                run_cnt += 1;
            } else {
                if (run_cnt == 1 && out_unique) || (run_cnt > 1 && out_first_rep) {
                    push_uniq_entry(&mut obuf, count, run_cnt, &prev, sep);
                    if obuf.len() >= 64 * 1024 {
                        out_f.write_all(&obuf)?;
                        obuf.clear();
                    }
                }
                prev.clear();
                prev.extend_from_slice(line);
                run_cnt = 1;
            }
            Ok(())
        };
        if let Some((buf, _)) = mem_in.as_ref() {
            let mut pos = 0usize;
            for end in memchr::memchr_iter(sep, buf) {
                wr = feed_fast(&buf[pos..end]);
                if wr.is_err() { break; }
                pos = end + 1;
            }
            if wr.is_ok() && pos < buf.len() {
                wr = feed_fast(&buf[pos..]);
            }
        } else {
            let mut fr = in_file.as_ref().unwrap().as_file();
            let mut rbuf = vec![0u8; 256 * 1024];
            let mut valid = 0usize;
            let mut eof = false;
            while (!eof || valid > 0) && wr.is_ok() {
                while !eof && valid < rbuf.len() {
                    match fr.read(&mut rbuf[valid..]) {
                        Ok(0) => eof = true,
                        Ok(n) => valid += n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => {
                            drop(feed_fast);
                            if !obuf.is_empty() { let _ = out_f.write_all(&obuf); }
                            crate::applets::err_io(io, "uniq", inp, &e);
                            return 1;
                        }
                    }
                }
                if valid == 0 { break; }
                if let Some(last_sep) = memchr::memrchr(sep, &rbuf[..valid]) {
                    let complete = &rbuf[..=last_sep];
                    let mut start = 0usize;
                    for end in memchr::memchr_iter(sep, complete) {
                        wr = feed_fast(&complete[start..end]);
                        if wr.is_err() { break; }
                        start = end + 1;
                    }
                    let rem = valid - (last_sep + 1);
                    if rem > 0 { rbuf.copy_within(last_sep + 1..valid, 0); }
                    valid = rem;
                } else if eof {
                    wr = feed_fast(&rbuf[..valid]);
                    valid = 0;
                } else {
                    rbuf.resize(rbuf.len() * 2, 0);
                }
            }
        }
        drop(feed_fast);
        if wr.is_ok() && has_prev && ((run_cnt == 1 && out_unique) || (run_cnt > 1 && out_first_rep)) {
            push_uniq_entry(&mut obuf, count, run_cnt, &prev, sep);
        }
        if wr.is_ok() && !obuf.is_empty() {
            wr = out_f.write_all(&obuf);
        }
        return finish_w(wr, 0);
    }

    let mut out = BufWriter::with_capacity(64 * 1024, out_ref);
    let mut rd = in_file.as_ref().map(|f| BufReader::with_capacity(256 * 1024, f.as_file()));
    let sep_b = [sep];

    let mut prev = Vec::new();
    let mut prev_kr: (usize, usize) = (0, 0);
    let mut cur = Vec::new();
    let mut has_prev = false;
    let mut run_cnt: u64 = 0;
    let mut first_group = true;
    let mut emitted_prev = false;

    #[inline]
    fn uniq_key_range(l: &[u8], skip_fields: usize, skip_chars: usize, check_chars: Option<usize>, c_locale: bool) -> (usize, usize) {
        let mut p = 0;
        for _ in 0..skip_fields {
            while p < l.len() && matches!(l[p], b' ' | b'\t' | b'\n') { p += 1; }
            while p < l.len() && !matches!(l[p], b' ' | b'\t' | b'\n') { p += 1; }
        }
        let s = &l[p.min(l.len())..];
        let skip_b = if skip_chars == 0 {
            0
        } else if c_locale || s.get(..skip_chars).map_or_else(|| s.is_ascii(), |pref| pref.is_ascii()) {
            skip_chars.min(s.len())
        } else {
            utf8_char_offset(s, skip_chars)
        };
        let ks = p.min(l.len()) + skip_b;
        let rem = &l[ks..];
        let len_b = match check_chars {
            Some(w) if c_locale || rem.get(..w).map_or_else(|| rem.is_ascii(), |pref| pref.is_ascii()) => w.min(rem.len()),
            Some(w) => utf8_char_offset(rem, w),
            None => rem.len(),
        };
        (ks, ks + len_b)
    }

    let write_counted = |out: &mut BufWriter<&Stream>, cnt: u64, line: &[u8]| -> std::io::Result<()> {
        if count {
            write!(out, "{:7} ", cnt)?;
        }
        out.write_all(line)?;
        out.write_all(&sep_b)
    };

    let mut wr: std::io::Result<()> = Ok(());
    let mut feed_line = |line: &[u8]| -> std::io::Result<()> {
        if !has_prev {
            prev.clear();
            prev.extend_from_slice(line);
            prev_kr = uniq_key_range(&prev, skip_fields, skip_chars, check_chars, c_locale);
            has_prev = true;
            run_cnt = 1;
            emitted_prev = false;
            if grouping != 0 {
                if grouping == 2 || grouping == 4 {
                    out.write_all(&sep_b)?;
                }
                first_group = false;
                out.write_all(&prev)?;
                out.write_all(&sep_b)?;
                emitted_prev = true;
            }
            return Ok(());
        }
        let k1 = &prev[prev_kr.0..prev_kr.1];
        let kr2 = uniq_key_range(line, skip_fields, skip_chars, check_chars, c_locale);
        let k2 = &line[kr2.0..kr2.1];
        let same = if icase { uniq_eq_icase(k1, k2, tr_mode) } else { k1 == k2 };
        if same {
            run_cnt += 1;
            if grouping != 0 {
                out.write_all(line)?;
                out.write_all(&sep_b)?;
            } else if out_later_rep {
                if !emitted_prev {
                    if delimit_groups != 0 {
                        if delimit_groups == 1 || !first_group {
                            out.write_all(&sep_b)?;
                        }
                        first_group = false;
                    }
                    if out_first_rep {
                        out.write_all(&prev)?;
                        out.write_all(&sep_b)?;
                    }
                    emitted_prev = true;
                }
                out.write_all(line)?;
                out.write_all(&sep_b)?;
            }
        } else {
            if grouping == 0 {
                if run_cnt == 1 {
                    if out_unique {
                        write_counted(&mut out, 1, &prev)?;
                    }
                } else if !out_later_rep && out_first_rep {
                    if delimit_groups != 0 {
                        if delimit_groups == 1 || !first_group {
                            out.write_all(&sep_b)?;
                        }
                        first_group = false;
                    }
                    write_counted(&mut out, run_cnt, &prev)?;
                }
            }
            prev.clear();
            prev.extend_from_slice(line);
            prev_kr = kr2;
            run_cnt = 1;
            emitted_prev = false;
            if grouping != 0 {
                if grouping == 2 || grouping == 4 || ((grouping == 1 || grouping == 3) && !first_group) {
                    out.write_all(&sep_b)?;
                }
                first_group = false;
                out.write_all(&prev)?;
                out.write_all(&sep_b)?;
                emitted_prev = true;
            }
        }
        Ok(())
    };

    if let Some((buf, _)) = mem_in.as_ref() {
        let mut pos = 0usize;
        while pos < buf.len() {
            let line = if let Some(rel) = memchr::memchr(sep, &buf[pos..]) {
                let s = &buf[pos..pos + rel];
                pos += rel + 1;
                s
            } else {
                let s = &buf[pos..];
                pos = buf.len();
                s
            };
            wr = feed_line(line);
            if wr.is_err() {
                break;
            }
        }
    } else {
        let r = rd.as_mut().unwrap();
        loop {
            let mut consumed = 0usize;
            let mut hit_eof = false;
            let mut use_fallback = false;
            match r.fill_buf() {
                Ok([]) => {
                    hit_eof = true;
                }
                Ok(avail) => {
                    if let Some(last_sep) = memchr::memrchr(sep, avail) {
                        let complete = &avail[..=last_sep];
                        let mut start = 0usize;
                        for end in memchr::memchr_iter(sep, complete) {
                            wr = feed_line(&complete[start..end]);
                            if wr.is_err() {
                                break;
                            }
                            start = end + 1;
                        }
                        consumed = last_sep + 1;
                    } else {
                        use_fallback = true;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    drop(feed_line);
                    crate::applets::err_io(io, "uniq", inp, &e);
                    let _ = out.flush();
                    return 1;
                }
            }
            if consumed > 0 {
                r.consume(consumed);
            }
            if hit_eof || wr.is_err() {
                break;
            }
            if use_fallback {
                match read_record(r, sep, &mut cur) {
                    Ok(None) => break,
                    Ok(Some(_)) => {
                        wr = feed_line(&cur);
                        if wr.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        drop(feed_line);
                        crate::applets::err_io(io, "uniq", inp, &e);
                        let _ = out.flush();
                        return 1;
                    }
                }
            }
        }
    }
    drop(feed_line);
    if wr.is_ok() && has_prev {
        if grouping != 0 {
            if grouping == 3 || grouping == 4 {
                wr = out.write_all(&sep_b);
            }
        } else if run_cnt == 1 {
            if out_unique {
                wr = write_counted(&mut out, 1, &prev);
            }
        } else if !out_later_rep && out_first_rep {
            if delimit_groups != 0 && (delimit_groups == 1 || !first_group) {
                wr = out.write_all(&sep_b);
            }
            if wr.is_ok() {
                wr = write_counted(&mut out, run_cnt, &prev);
            }
        }
    }
    finish_w(wr.and_then(|_| out.flush()), 0)
}

// ========================================================================= cut

fn parse_cut_num(s: &str) -> Result<usize, ()> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    let n = s.parse::<usize>().map_err(|_| ())?;
    if n == 0 || n == usize::MAX {
        return Err(());
    }
    Ok(n)
}

fn parse_ranges(spec: &str) -> Result<Vec<(usize, Option<usize>)>, String> {
    if spec.is_empty() {
        return Err(spec.to_string());
    }
    let mut out = Vec::new();
    for part in spec.split(|c| c == ',' || c == ' ' || c == '\t') {
        if part.is_empty() {
            return Err(spec.to_string());
        }
        if let Some((a, b)) = part.split_once('-') {
            if a.is_empty() && b.is_empty() {
                return Err(part.to_string());
            }
            let lo = if a.is_empty() { 1 } else { parse_cut_num(a).map_err(|_| part.to_string())? };
            let hi = if b.is_empty() { None } else { Some(parse_cut_num(b).map_err(|_| part.to_string())?) };
            if hi.is_some_and(|h| h < lo) {
                return Err(part.to_string());
            }
            out.push((lo, hi));
        } else {
            let n = parse_cut_num(part).map_err(|_| part.to_string())?;
            out.push((n, Some(n)));
        }
    }
    if out.is_empty() { return Err(spec.to_string()); }
    Ok(out)
}

fn normalize_ranges(mut ranges: Vec<(usize, Option<usize>)>, complement: bool) -> Vec<(usize, Option<usize>)> {
    crate::applets::sort_cold(&mut ranges, |&(a0, a1), &(b0, b1)| {
        (a0, a1.unwrap_or(usize::MAX)).cmp(&(b0, b1.unwrap_or(usize::MAX)))
    });
    let mut merged: Vec<(usize, Option<usize>)> = Vec::with_capacity(ranges.len());
    for (lo, hi) in ranges {
        if let Some(last) = merged.last_mut() {
            let overlap = match last.1 {
                None => true,
                Some(prev_hi) => if complement { lo <= prev_hi.saturating_add(1) } else { lo <= prev_hi },
            };
            if overlap {
                last.1 = match (last.1, hi) {
                    (None, _) | (_, None) => None,
                    (Some(a), Some(b)) => Some(a.max(b)),
                };
                continue;
            }
        }
        merged.push((lo, hi));
    }
    if !complement {
        return merged;
    }
    let mut comp = Vec::new();
    let mut cur = 1usize;
    for (lo, hi) in merged {
        if cur < lo {
            comp.push((cur, Some(lo - 1)));
        }
        match hi {
            Some(h) => cur = h.saturating_add(1),
            None => return comp,
        }
    }
    comp.push((cur, None));
    comp
}

fn in_ranges(idx1: usize, ranges: &[(usize, Option<usize>)]) -> bool {
    ranges.iter().any(|&(lo, hi)| idx1 >= lo && hi.map_or(true, |h| idx1 <= h))
}

#[inline]
fn push_byte_ranges_vec(line: &[u8], ranges: &[(usize, Option<usize>)], odel: &[u8], dst: &mut Vec<u8>) {
    let len = line.len();
    let mut first = true;
    for &(lo, hi_opt) in ranges {
        if lo > len {
            break;
        }
        let s = lo - 1;
        let e = hi_opt.map_or(len, |h| h.min(len));
        if s >= e {
            continue;
        }
        if !first && !odel.is_empty() {
            dst.extend_from_slice(odel);
        }
        dst.extend_from_slice(&line[s..e]);
        first = false;
    }
}

/// Span-based UTF-8 character range cutter: counts UTF-8 lead bytes `(b & 0xC0) != 0x80` directly,
/// stops as soon as the final range ends, and copies each contiguous selected span in one slice.
#[inline]
fn push_utf8_char_ranges_vec(line: &[u8], ranges: &[(usize, Option<usize>)], odel: &[u8], dst: &mut Vec<u8>) {
    if ranges.is_empty() || line.is_empty() {
        return;
    }
    let mut first = true;
    let mut ri = 0usize;
    let mut in_span = false;
    let mut span_start = 0usize;
    let mut char_pos = 0usize;
    for (idx, &b) in line.iter().enumerate() {
        if (b & 0xC0) == 0x80 {
            continue;
        }
        char_pos += 1;
        if in_span {
            if ranges[ri].1.is_some_and(|h| char_pos > h) {
                if !first && !odel.is_empty() {
                    dst.extend_from_slice(odel);
                }
                dst.extend_from_slice(&line[span_start..idx]);
                first = false;
                in_span = false;
                ri += 1;
                if ri >= ranges.len() {
                    return;
                }
            } else {
                continue;
            }
        }
        while ri < ranges.len() && ranges[ri].1.is_some_and(|h| char_pos > h) {
            ri += 1;
        }
        if ri >= ranges.len() {
            return;
        }
        if char_pos >= ranges[ri].0 {
            span_start = idx;
            in_span = true;
        }
    }
    if in_span {
        if !first && !odel.is_empty() {
            dst.extend_from_slice(odel);
        }
        dst.extend_from_slice(&line[span_start..]);
    }
}

#[inline]
fn push_field_ranges_vec(
    line: &[u8],
    delim: u8,
    ranges: &[(usize, Option<usize>)],
    max_field: Option<usize>,
    odel: &[u8],
    only_delim: bool,
    zero: bool,
    had_sep: bool,
    sep: u8,
    dst: &mut Vec<u8>,
) {
    let Some(first_d) = memchr::memchr(delim, line) else {
        if !only_delim {
            dst.extend_from_slice(line);
            dst.push(sep);
        }
        return;
    };
    let mut first = true;
    let mut wrote_any = false;
    let mut fidx = 1usize;
    let mut st = 0usize;
    let mut pos = first_d;
    loop {
        if in_ranges(fidx, ranges) {
            if !first {
                dst.extend_from_slice(odel);
                wrote_any = true;
            }
            if pos > st {
                dst.extend_from_slice(&line[st..pos]);
                wrote_any = true;
            }
            first = false;
        }
        if max_field.is_some_and(|mf| fidx >= mf) {
            break;
        }
        st = pos + 1;
        fidx += 1;
        match memchr::memchr(delim, &line[st..]) {
            Some(rel) => pos = st + rel,
            None => {
                if in_ranges(fidx, ranges) {
                    if !first {
                        dst.extend_from_slice(odel);
                        wrote_any = true;
                    }
                    if line.len() > st {
                        dst.extend_from_slice(&line[st..]);
                        wrote_any = true;
                    }
                }
                break;
            }
        }
    }
    if zero && !had_sep && !only_delim && !wrote_any && line.last() == Some(&delim) {
        return;
    }
    dst.push(sep);
}

#[inline(always)]
fn push_field_mask64_single_odel(
    line: &[u8],
    delim: u8,
    mask: u64,
    mf: usize,
    od: u8,
    only_delim: bool,
    zero: bool,
    had_sep: bool,
    sep: u8,
    dst: &mut Vec<u8>,
) {
    let mut it = memchr::memchr_iter(delim, line);
    let Some(first_d) = it.next() else {
        if !only_delim {
            dst.extend_from_slice(line);
            dst.push(sep);
        }
        return;
    };
    let mut first = true;
    let mut wrote_any = false;
    let mut fidx = 1usize;
    let mut st = 0usize;
    let mut pos = first_d;
    loop {
        if (mask & (1u64 << (fidx - 1))) != 0 {
            if !first {
                dst.push(od);
                wrote_any = true;
            }
            if pos > st {
                dst.extend_from_slice(&line[st..pos]);
                wrote_any = true;
            }
            first = false;
        }
        if fidx >= mf {
            break;
        }
        st = pos + 1;
        fidx += 1;
        match it.next() {
            Some(next_p) => pos = next_p,
            None => {
                if (mask & (1u64 << (fidx - 1))) != 0 {
                    if !first {
                        dst.push(od);
                        wrote_any = true;
                    }
                    if line.len() > st {
                        dst.extend_from_slice(&line[st..]);
                        wrote_any = true;
                    }
                }
                break;
            }
        }
    }
    if zero && !had_sep && !only_delim && !wrote_any && line.last() == Some(&delim) {
        return;
    }
    dst.push(sep);
}

#[inline(always)]
fn push_field_single_fast(
    line: &[u8],
    delim: u8,
    target: usize,
    only_delim: bool,
    zero: bool,
    had_sep: bool,
    sep: u8,
    dst: &mut Vec<u8>,
) {
    let mut it = memchr::memchr_iter(delim, line);
    let Some(first_d) = it.next() else {
        if !only_delim {
            dst.extend_from_slice(line);
            dst.push(sep);
        }
        return;
    };
    if target == 1 {
        if first_d > 0 {
            dst.extend_from_slice(&line[..first_d]);
        } else if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
            return;
        }
        dst.push(sep);
        return;
    }
    let mut prev_d = first_d;
    let mut fidx = 2usize;
    while fidx < target {
        let Some(p) = it.next() else {
            if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
                return;
            }
            dst.push(sep);
            return;
        };
        prev_d = p;
        fidx += 1;
    }
    let st = prev_d + 1;
    let en = it.next().unwrap_or(line.len());
    if en > st {
        dst.extend_from_slice(&line[st..en]);
    } else if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
        return;
    }
    dst.push(sep);
}

#[inline(always)]
fn push_field_from_fast(
    line: &[u8],
    delim: u8,
    start_field: usize,
    only_delim: bool,
    zero: bool,
    had_sep: bool,
    sep: u8,
    dst: &mut Vec<u8>,
) {
    let mut it = memchr::memchr_iter(delim, line);
    let Some(first_d) = it.next() else {
        if !only_delim {
            dst.extend_from_slice(line);
            dst.push(sep);
        }
        return;
    };
    let mut d = first_d;
    for _ in 2..start_field {
        let Some(p) = it.next() else {
            if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
                return;
            }
            dst.push(sep);
            return;
        };
        d = p;
    }
    let st = d + 1;
    if st < line.len() {
        dst.extend_from_slice(&line[st..]);
    } else if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
        return;
    }
    dst.push(sep);
}

#[inline(always)]
fn push_field_drop_mid_fast(
    line: &[u8],
    delim: u8,
    keep_left_end: usize,
    resume_field: usize,
    only_delim: bool,
    zero: bool,
    had_sep: bool,
    sep: u8,
    dst: &mut Vec<u8>,
) {
    let mut it = memchr::memchr_iter(delim, line);
    let Some(first_d) = it.next() else {
        if !only_delim {
            dst.extend_from_slice(line);
            dst.push(sep);
        }
        return;
    };
    let mut da = first_d;
    for _ in 1..keep_left_end {
        let Some(p) = it.next() else {
            // Line has <= keep_left_end fields: keep entire line.
            dst.extend_from_slice(line);
            dst.push(sep);
            return;
        };
        da = p;
    }
    let skip_delims = (resume_field - 1) - keep_left_end;
    let mut db = None;
    for _ in 0..skip_delims {
        match it.next() {
            Some(p) => db = Some(p),
            None => {
                db = None;
                break;
            }
        }
    }
    if let Some(db_pos) = db {
        if da > 0 {
            dst.extend_from_slice(&line[..da]);
        }
        dst.extend_from_slice(&line[db_pos..]);
        dst.push(sep);
    } else {
        if da > 0 {
            dst.extend_from_slice(&line[..da]);
        } else if zero && !had_sep && !only_delim && line.last() == Some(&delim) {
            return;
        }
        dst.push(sep);
    }
}

fn cut_chunk_into(
    chunk: &[u8],
    mode: char,
    delim: u8,
    ranges: &[(usize, Option<usize>)],
    max_field: Option<usize>,
    odel: &[u8],
    only_delim: bool,
    zero: bool,
    sep: u8,
    c_locale: bool,
    scratch: &mut Vec<u8>,
) {
    scratch.reserve(chunk.len());
    match mode {
        'b' => {
            let mut start = 0usize;
            for nl in memchr::memchr_iter(sep, chunk) {
                push_byte_ranges_vec(&chunk[start..nl], ranges, odel, scratch);
                scratch.push(sep);
                start = nl + 1;
            }
            if start < chunk.len() {
                push_byte_ranges_vec(&chunk[start..], ranges, odel, scratch);
                scratch.push(sep);
            }
        }
        'c' => {
            let chunk_ascii = !c_locale && chunk.is_ascii();
            let chunk_utf8 = !c_locale && !chunk_ascii && std::str::from_utf8(chunk).is_ok();
            let mut start = 0usize;
            for nl in memchr::memchr_iter(sep, chunk) {
                let line = &chunk[start..nl];
                if c_locale || chunk_ascii || line.is_ascii() {
                    push_byte_ranges_vec(line, ranges, odel, scratch);
                } else if chunk_utf8 || std::str::from_utf8(line).is_ok() {
                    push_utf8_char_ranges_vec(line, ranges, odel, scratch);
                } else {
                    push_byte_ranges_vec(line, ranges, odel, scratch);
                }
                scratch.push(sep);
                start = nl + 1;
            }
            if start < chunk.len() {
                let line = &chunk[start..];
                if c_locale || chunk_ascii || line.is_ascii() {
                    push_byte_ranges_vec(line, ranges, odel, scratch);
                } else if chunk_utf8 || std::str::from_utf8(line).is_ok() {
                    push_utf8_char_ranges_vec(line, ranges, odel, scratch);
                } else {
                    push_byte_ranges_vec(line, ranges, odel, scratch);
                }
                scratch.push(sep);
            }
        }
        _ => {
            let mask64 = max_field.filter(|&mf| mf > 0 && mf <= 64).map(|mf| {
                let mut m = 0u64;
                for f in 1..=mf {
                    if in_ranges(f, ranges) {
                        m |= 1u64 << (f - 1);
                    }
                }
                (m, mf)
            });
            let mut start = 0usize;
            if let Some((m, mf)) = mask64 {
                if m.count_ones() == 1 {
                    for nl in memchr::memchr_iter(sep, chunk) {
                        push_field_single_fast(&chunk[start..nl], delim, mf, only_delim, zero, true, sep, scratch);
                        start = nl + 1;
                    }
                    if start < chunk.len() {
                        push_field_single_fast(&chunk[start..], delim, mf, only_delim, zero, false, sep, scratch);
                    }
                    return;
                }
                if odel.len() == 1 {
                    let od = odel[0];
                    for nl in memchr::memchr_iter(sep, chunk) {
                        push_field_mask64_single_odel(&chunk[start..nl], delim, m, mf, od, only_delim, zero, true, sep, scratch);
                        start = nl + 1;
                    }
                    if start < chunk.len() {
                        push_field_mask64_single_odel(&chunk[start..], delim, m, mf, od, only_delim, zero, false, sep, scratch);
                    }
                    return;
                }
            } else if odel.len() == 1 && odel[0] == delim {
                if ranges.len() == 1 && ranges[0].0 >= 2 && ranges[0].1.is_none() {
                    let sf = ranges[0].0;
                    for nl in memchr::memchr_iter(sep, chunk) {
                        push_field_from_fast(&chunk[start..nl], delim, sf, only_delim, zero, true, sep, scratch);
                        start = nl + 1;
                    }
                    if start < chunk.len() {
                        push_field_from_fast(&chunk[start..], delim, sf, only_delim, zero, false, sep, scratch);
                    }
                    return;
                }
                if ranges.len() == 2 && ranges[0].0 == 1 {
                    if let (Some(a), (b, None)) = (ranges[0].1, ranges[1]) {
                        if b > a + 1 {
                            for nl in memchr::memchr_iter(sep, chunk) {
                                push_field_drop_mid_fast(&chunk[start..nl], delim, a, b, only_delim, zero, true, sep, scratch);
                                start = nl + 1;
                            }
                            if start < chunk.len() {
                                push_field_drop_mid_fast(&chunk[start..], delim, a, b, only_delim, zero, false, sep, scratch);
                            }
                            return;
                        }
                    }
                }
            }
            for nl in memchr::memchr_iter(sep, chunk) {
                push_field_ranges_vec(&chunk[start..nl], delim, ranges, max_field, odel, only_delim, zero, true, sep, scratch);
                start = nl + 1;
            }
            if start < chunk.len() {
                push_field_ranges_vec(&chunk[start..], delim, ranges, max_field, odel, only_delim, zero, false, sep, scratch);
            }
        }
    }
}

/// Zero-pipe / zero-thread in-memory `cut` for stdin-only `$(echo/printf ... | cut ...)`.
/// Returns `None` on file operands, `delim == sep`, or option errors (caller falls back).
pub fn cut_in_mem(args: &[String], input: &[u8], c_locale: bool) -> Option<(Vec<u8>, i32)> {
    let mut mode: Option<char> = None;
    let mut spec = String::new();
    let mut delim_set = false;
    let mut delim: u8 = b'\t';
    let mut out_delim: Option<Vec<u8>> = None;
    let mut only_delim = false;
    let mut complement = false;
    let mut zero = false;
    let mut done = false;
    let mut i = 0usize;
    let parse_delim = |v: &str| -> Option<u8> {
        let bs = v.as_bytes();
        if bs.is_empty() { Some(0u8) } else if bs.len() == 1 { Some(bs[0]) } else { None }
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "--complement" { complement = true; }
            else if a == "--only-delimited" { only_delim = true; }
            else if a == "--zero-terminated" { zero = true; }
            else if let Some(v) = a.strip_prefix("--output-delimiter=") {
                out_delim = Some(if v.is_empty() { vec![0u8] } else { v.as_bytes().to_vec() });
            } else if a == "--output-delimiter" {
                i += 1;
                let v = args.get(i)?.as_str();
                out_delim = Some(if v.is_empty() { vec![0u8] } else { v.as_bytes().to_vec() });
            } else if let Some(v) = a.strip_prefix("--delimiter=") {
                delim = parse_delim(v)?; delim_set = true;
            } else if a == "--delimiter" {
                i += 1;
                delim = parse_delim(args.get(i)?)?; delim_set = true;
            } else if let Some(v) = a.strip_prefix("--fields=") {
                if mode.is_some() { return None; }
                mode = Some('f'); spec = v.to_string();
            } else if a == "--fields" {
                if mode.is_some() { return None; }
                i += 1;
                mode = Some('f'); spec = args.get(i)?.clone();
            } else if let Some(v) = a.strip_prefix("--bytes=") {
                if mode.is_some() { return None; }
                mode = Some('b'); spec = v.to_string();
            } else if a == "--bytes" {
                if mode.is_some() { return None; }
                i += 1;
                mode = Some('b'); spec = args.get(i)?.clone();
            } else if let Some(v) = a.strip_prefix("--characters=") {
                if mode.is_some() { return None; }
                mode = Some('c'); spec = v.to_string();
            } else if a == "--characters" {
                if mode.is_some() { return None; }
                i += 1;
                mode = Some('c'); spec = args.get(i)?.clone();
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1usize;
                while k < bs.len() {
                    match bs[k] {
                        b'f' | b'b' | b'c' => {
                            if mode.is_some() { return None; }
                            let val = if k + 1 < bs.len() {
                                a[k + 1..].to_string()
                            } else {
                                i += 1;
                                args.get(i)?.clone()
                            };
                            mode = Some(bs[k] as char);
                            spec = val;
                            break;
                        }
                        b'd' => {
                            let val = if k + 1 < bs.len() {
                                &a[k + 1..]
                            } else {
                                i += 1;
                                args.get(i)?.as_str()
                            };
                            delim = parse_delim(val)?;
                            delim_set = true;
                            break;
                        }
                        b's' => only_delim = true,
                        b'z' => zero = true,
                        b'n' => {}
                        _ => return None,
                    }
                    k += 1;
                }
            } else {
                return None;
            }
        } else if is_dev_stdin(a) {
            // explicit stdin
        } else {
            return None;
        }
        i += 1;
    }
    let mode = mode?;
    if mode != 'f' && (delim_set || only_delim) {
        return None;
    }
    let sep = if zero { 0u8 } else { b'\n' };
    if mode == 'f' && delim == sep {
        return None;
    }
    let ranges = normalize_ranges(parse_ranges(&spec).ok()?, complement);
    let default_f_odel = [delim];
    let odel: &[u8] = match out_delim.as_deref() {
        Some(v) => v,
        None if mode == 'f' => &default_f_odel,
        None => &[],
    };
    let max_field = ranges.last().and_then(|r| r.1);
    let input = crate::applets::pipe_text::memory(input, mode == 'f' && !zero);
    let mut out = Vec::with_capacity(input.len());
    cut_chunk_into(&input, mode, delim, &ranges, max_field, odel, only_delim, zero, sep, c_locale, &mut out);
    Some((out, 0))
}

#[inline(never)]
pub fn cut_with_locale(args: &[String], io: &Io, cwd: &Path, c_locale: bool) -> i32 {
    let mut mode: Option<char> = None;
    let mut spec = String::new();
    let mut delim_set = false;
    let mut delim: u8 = b'\t';
    let mut out_delim: Option<Vec<u8>> = None;
    let mut only_delim = false;
    let mut complement = false;
    let mut zero = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;

    let set_mode = |mode: &mut Option<char>, spec: &mut String, m: char, val: String| -> Result<(), &'static str> {
        if mode.is_some() {
            return Err("only one list may be specified");
        }
        *mode = Some(m);
        *spec = val;
        Ok(())
    };
    let parse_delim = |v: &str| -> Result<u8, &'static str> {
        let bs = crate::shell::decode_raw_bytes(v);
        if bs.is_empty() {
            Ok(0u8)
        } else if bs.len() == 1 {
            Ok(bs[0])
        } else {
            Err("the delimiter must be a single character")
        }
    };
    let parse_out_delim = |v: &str| -> Vec<u8> {
        if v.is_empty() { vec![0u8] } else { crate::shell::decode_raw_bytes(v).into_owned() }
    };

    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a == "--complement" {
                complement = true;
            } else if a == "--only-delimited" {
                only_delim = true;
            } else if a == "--zero-terminated" {
                zero = true;
            } else if let Some(v) = a.strip_prefix("--output-delimiter=") {
                out_delim = Some(parse_out_delim(v));
            } else if a == "--output-delimiter" {
                if i + 1 >= args.len() {
                    io.err("cut: option '--output-delimiter' requires an argument\n");
                    return 1;
                }
                i += 1;
                out_delim = Some(parse_out_delim(&args[i]));
            } else if let Some(v) = a.strip_prefix("--delimiter=") {
                match parse_delim(v) {
                    Ok(b) => { delim = b; delim_set = true; }
                    Err(e) => { crate::applets::err_msg(io, "cut", &(e)); return 1; }
                }
            } else if a == "--delimiter" {
                if i + 1 >= args.len() {
                    io.err("cut: option '--delimiter' requires an argument\n");
                    return 1;
                }
                i += 1;
                match parse_delim(&args[i]) {
                    Ok(b) => { delim = b; delim_set = true; }
                    Err(e) => { crate::applets::err_msg(io, "cut", &(e)); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--fields=") {
                if let Err(e) = set_mode(&mut mode, &mut spec, 'f', v.to_string()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if a == "--fields" {
                if i + 1 >= args.len() { io.err("cut: option '--fields' requires an argument\n"); return 1; }
                i += 1;
                if let Err(e) = set_mode(&mut mode, &mut spec, 'f', args[i].clone()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if let Some(v) = a.strip_prefix("--bytes=") {
                if let Err(e) = set_mode(&mut mode, &mut spec, 'b', v.to_string()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if a == "--bytes" {
                if i + 1 >= args.len() { io.err("cut: option '--bytes' requires an argument\n"); return 1; }
                i += 1;
                if let Err(e) = set_mode(&mut mode, &mut spec, 'b', args[i].clone()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if let Some(v) = a.strip_prefix("--characters=") {
                if let Err(e) = set_mode(&mut mode, &mut spec, 'c', v.to_string()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if a == "--characters" {
                if i + 1 >= args.len() { io.err("cut: option '--characters' requires an argument\n"); return 1; }
                i += 1;
                if let Err(e) = set_mode(&mut mode, &mut spec, 'c', args[i].clone()) { crate::applets::err_msg(io, "cut", &(e)); return 1; }
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'b' | b'c' | b'f' => {
                            let m = bs[k] as char;
                            let val = if k + 1 < bs.len() {
                                a[k + 1..].to_string()
                            } else if i + 1 < args.len() {
                                i += 1;
                                args[i].clone()
                            } else {
                                io.errf(format_args!("cut: option requires an argument -- '{}'\n", m));
                                return 1;
                            };
                            if let Err(e) = set_mode(&mut mode, &mut spec, m, val) {
                                crate::applets::err_msg(io, "cut", &(e));
                                return 1;
                            }
                            break;
                        }
                        b'd' => {
                            let val = if k + 1 < bs.len() {
                                a[k + 1..].to_string()
                            } else if i + 1 < args.len() {
                                i += 1;
                                args[i].clone()
                            } else {
                                io.err("cut: option requires an argument -- 'd'\n");
                                return 1;
                            };
                            match parse_delim(&val) {
                                Ok(b) => { delim = b; delim_set = true; }
                                Err(e) => { crate::applets::err_msg(io, "cut", &(e)); return 1; }
                            }
                            break;
                        }
                        b's' => only_delim = true,
                        b'z' => zero = true,
                        b'n' => {}
                        c => { crate::applets::err_invalid_opt(io, "cut", c as char); return 1; }
                    }
                    k += 1;
                }
            } else {
                crate::applets::err_unrec_opt(io, "cut", a);
                return 1;
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    let mode = match mode { Some(m) => m, None => { io.err("cut: you must specify a list of bytes, characters, or fields\n"); return 1; } };
    if mode != 'f' {
        if delim_set {
            io.err("cut: an input delimiter may be specified only when operating on fields\n");
            return 1;
        }
        if only_delim {
            io.err("cut: suppressing non-delimited lines makes sense only when operating on fields\n");
            return 1;
        }
    }
    let ranges = match parse_ranges(&spec) {
        Ok(r) => normalize_ranges(r, complement),
        Err(e) => { crate::applets::err_val(io, "cut", "invalid range", &(e)); return 1; }
    };
    if files.is_empty() { files.push("-".into()); }
    let sep = if zero { 0u8 } else { b'\n' };
    let default_f_odel = [delim];
    let odel: &[u8] = match out_delim.as_deref() {
        Some(v) => v,
        None if mode == 'f' => &default_f_odel,
        None => &[],
    };
    let Some(mut out_f) = io.fds[1].as_deref() else { return 1 };
    let mut st = 0;

    for f in &files {
        let in_file = match open_in_file(f, io, cwd, "cut") { Ok(x) => x, Err(()) => { st = 1; continue; } };
        let input = in_file.as_file();
        let convert = mode == 'f' && !zero && crate::applets::pipe_text::text() && crate::shell::is_pipe(input);
        let mut raw_rd = crate::applets::pipe_text::Lines::wrap(input, convert);
        if mode == 'f' && delim == sep {
            let mut raw = Vec::new();
            if let Err(e) = raw_rd.read_to_end(&mut raw) {
                crate::applets::err_io(io, "cut", f, &e);
                st = 1;
                continue;
            }
            if raw.is_empty() {
                continue;
            }
            let mut ob = Vec::with_capacity(raw.len() + 1);
            let ended_with_delim = raw.last() == Some(&delim);
            let data = if ended_with_delim { &raw[..raw.len() - 1] } else { &raw[..] };
            let has_inner_delim = memchr::memchr(delim, data).is_some();
            if !has_inner_delim {
                if !ended_with_delim {
                    if !only_delim {
                        ob.extend_from_slice(&raw);
                        ob.push(sep);
                    }
                } else if in_ranges(1, &ranges) {
                    ob.extend_from_slice(data);
                    ob.push(sep);
                } else if !only_delim {
                    ob.push(sep);
                }
            } else {
                let mut first = true;
                for (idx, field) in data.split(|&b| b == delim).enumerate() {
                    if in_ranges(idx + 1, &ranges) {
                        if !first { ob.extend_from_slice(odel); }
                        ob.extend_from_slice(field);
                        first = false;
                    }
                }
                ob.push(sep);
            }
            if !ob.is_empty() {
                if let Err(e) = out_f.write_all(&ob) { return finish_w(Err(e), st); }
            }
            continue;
        }
        // 256 KiB chunked streaming path for `-b`, `-c` (ASCII & UTF-8 span slicing), and `-f`.
        let max_field = ranges.last().and_then(|r| r.1);
        let mut chunk_buf = vec![0u8; 256 * 1024];
        let mut scratch = Vec::with_capacity(256 * 1024);
        let mut valid = 0usize;
        let mut eof = false;
        while !eof || valid > 0 {
            while !eof && valid < chunk_buf.len() {
                match raw_rd.read(&mut chunk_buf[valid..]) {
                    Ok(0) => eof = true,
                    Ok(n) => valid += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        crate::applets::err_io(io, "cut", f, &e);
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
            } else if let Some(nl) = memchr::memrchr(sep, &chunk_buf[..valid]) {
                nl + 1
            } else {
                chunk_buf.resize(chunk_buf.len() * 2, 0);
                continue;
            };
            let chunk = &chunk_buf[..cut_at];
            scratch.clear();
            cut_chunk_into(chunk, mode, delim, &ranges, max_field, odel, only_delim, zero, sep, c_locale, &mut scratch);
            if !scratch.is_empty() {
                if let Err(e) = out_f.write_all(&scratch) {
                    return finish_w(Err(e), st);
                }
            }
            if cut_at < valid {
                chunk_buf.copy_within(cut_at..valid, 0);
            }
            valid -= cut_at;
        }
    }
    st
}

// ========================================================================= tr

struct TrSetInfo {
    bytes: Vec<u8>,
    has_any_class: bool,
    ends_with_class: bool,
    /// `(start_offset, is_upper)` for every `[:upper:]` / `[:lower:]` class in this set.
    case_classes: Vec<(usize, bool)>,
}

fn expand_tr_set(s: &str, target_len: Option<usize>, is_set2: bool, translating: bool, io: &Io) -> Result<TrSetInfo, String> {
    let decoded = crate::shell::decode_raw_bytes(s);
    let b: &[u8] = decoded.as_ref();
    let mut out: Vec<u8> = Vec::new();
    let mut has_any_class = false;
    let mut ends_with_class = false;
    let mut case_classes: Vec<(usize, bool)> = Vec::new();
    let mut i = 0;
    let parse_atom = |b: &[u8], i: &mut usize| -> u8 {
        if b[*i] == b'\\' && *i + 1 < b.len() {
            *i += 1;
            let c = b[*i];
            match c {
                b'a' => { *i += 1; 0x07 }
                b'b' => { *i += 1; 0x08 }
                b'f' => { *i += 1; 0x0c }
                b'n' => { *i += 1; b'\n' }
                b'r' => { *i += 1; b'\r' }
                b't' => { *i += 1; b'\t' }
                b'v' => { *i += 1; 0x0b }
                b'\\' => { *i += 1; b'\\' }
                b'0'..=b'7' => {
                    // GNU tr: if 3-digit octal exceeds 0377 (first digit >= '4'), consume only 2 octal digits and warn.
                    let d0 = b[*i];
                    let mut v = (d0 - b'0') as u32;
                    *i += 1;
                    if v >= 4 && *i + 1 < b.len() && (b'0'..=b'7').contains(&b[*i]) && (b'0'..=b'7').contains(&b[*i + 1]) {
                        let d1 = b[*i];
                        let d2 = b[*i + 1];
                        io.errf(format_args!(
                            "tr: warning: the ambiguous octal escape \\{}{}{} is being\n\tinterpreted as the 2-byte sequence \\0{}{}, {}\n",
                            d0 as char, d1 as char, d2 as char, d0 as char, d1 as char, d2 as char
                        ));
                    }
                    let max_extra = if v >= 4 { 1 } else { 2 };
                    for _ in 0..max_extra {
                        if *i < b.len() && (b'0'..=b'7').contains(&b[*i]) {
                            v = v * 8 + (b[*i] - b'0') as u32;
                            *i += 1;
                        } else {
                            break;
                        }
                    }
                    v as u8
                }
                other => { *i += 1; other }
            }
        } else {
            let c = b[*i];
            *i += 1;
            c
        }
    };
    let mut star_pos: Option<(usize, u8)> = None;
    while i < b.len() {
        // [:class:]
        if b[i] == b'[' && i + 2 < b.len() && b[i + 1] == b':' {
            if let Some(rel) = memchr::memmem::find(&b[i + 2..], b":]") {
                let cls = std::str::from_utf8(&b[i + 2..i + 2 + rel]).unwrap_or("");
                if is_set2 && translating && !matches!(cls, "upper" | "lower") {
                    return Err("when translating, the only character classes that may appear in string2 are 'upper' and 'lower'".into());
                }
                let start_off = out.len();
                match cls {
                    "alnum" => { out.extend(b'0'..=b'9'); out.extend(b'A'..=b'Z'); out.extend(b'a'..=b'z'); }
                    "alpha" => { out.extend(b'A'..=b'Z'); out.extend(b'a'..=b'z'); }
                    "blank" => { out.push(b'\t'); out.push(b' '); }
                    "cntrl" => { out.extend(0u8..=31); out.push(127); }
                    "digit" => out.extend(b'0'..=b'9'),
                    "graph" => out.extend(33u8..=126),
                    "lower" => { case_classes.push((start_off, false)); out.extend(b'a'..=b'z'); }
                    "print" => out.extend(32u8..=126),
                    "punct" => {
                        for c in 33u8..=126 {
                            if !c.is_ascii_alphanumeric() { out.push(c); }
                        }
                    }
                    "space" => out.extend([b'\t', b'\n', 0x0b, 0x0c, b'\r', b' ']),
                    "upper" => { case_classes.push((start_off, true)); out.extend(b'A'..=b'Z'); }
                    "xdigit" => { out.extend(b'0'..=b'9'); out.extend(b'A'..=b'F'); out.extend(b'a'..=b'f'); }
                    _ => return Err(format!("invalid character class '{}'", cls)),
                }
                has_any_class = true;
                ends_with_class = true;
                i += 2 + rel + 2;
                continue;
            }
        }
        // [=c=] equivalence class
        if b[i] == b'[' && i + 2 < b.len() && b[i + 1] == b'=' {
            if let Some(rel) = memchr::memmem::find(&b[i + 2..], b"=]") {
                let inner_b = &b[i + 2..i + 2 + rel];
                if inner_b.is_empty() {
                    return Err("missing equivalence class character '[==]'".into());
                }
                let mut j = i + 2;
                let ch = parse_atom(b, &mut j);
                if j != i + 2 + rel {
                    return Err(format!("{}: equivalence class operand must be a single character", String::from_utf8_lossy(inner_b)));
                }
                if is_set2 && translating {
                    return Err("[=c=] expressions may not appear in string2 when translating".into());
                }
                out.push(ch);
                ends_with_class = false;
                i = j + 2;
                continue;
            }
        }
        // [c*n] or [c*]
        if b[i] == b'[' && i + 3 < b.len() {
            let mut j = i + 1;
            let ch = parse_atom(b, &mut j);
            if j < b.len() && b[j] == b'*' {
                if let Some(rel) = b[j + 1..].iter().position(|&x| x == b']') {
                    let raw_num = std::str::from_utf8(&b[j + 1..j + 1 + rel]).unwrap_or("");
                    let num_s = raw_num.trim_start_matches(|c: char| c.is_ascii_whitespace());
                    if num_s.is_empty() || num_s.bytes().all(|c| c == b'0') {
                        if !is_set2 {
                            return Err("the [c*] repeat construct may not appear in string1".into());
                        }
                        if !translating {
                            return Err("the [c*] construct may appear in string2 only when translating".into());
                        }
                        if star_pos.is_some() {
                            return Err("only one [c*] repeat construct may appear in string2".into());
                        }
                        star_pos = Some((out.len(), ch));
                    } else {
                        let parsed = if num_s.starts_with('0') {
                            usize::from_str_radix(num_s, 8)
                        } else {
                            num_s.parse::<usize>()
                        };
                        match parsed {
                            Ok(n) => {
                                for _ in 0..n { out.push(ch); }
                            }
                            Err(_) => return Err(format!("invalid repeat count '{}' in [c*n] construct", raw_num)),
                        }
                    }
                    ends_with_class = false;
                    i = j + 1 + rel + 1;
                    continue;
                }
            }
        }
        ends_with_class = false;
        let c1 = parse_atom(b, &mut i);
        if i + 1 < b.len() && b[i] == b'-' {
            i += 1;
            let c2 = parse_atom(b, &mut i);
            if c1 > c2 {
                return Err(format!("range-endpoints of '{}-{}' are in reverse collating sequence order", c1 as char, c2 as char));
            }
            for c in c1..=c2 { out.push(c); }
        } else {
            out.push(c1);
        }
    }
    if let (Some((pos, ch)), Some(tlen)) = (star_pos, target_len) {
        if tlen > out.len() {
            let pad = tlen - out.len();
            for (off, _) in &mut case_classes {
                if *off >= pos {
                    *off += pad;
                }
            }
            out.splice(pos..pos, std::iter::repeat(ch).take(pad));
        }
    }
    Ok(TrSetInfo { bytes: out, has_any_class, ends_with_class, case_classes })
}

struct TrPlan {
    delete: bool,
    squeeze: bool,
    translating: bool,
    del_tbl: [bool; 256],
    sq_tbl: [bool; 256],
    map: [u8; 256],
    single_del: Option<u8>,
    single_sq: Option<u8>,
}

fn tr_compile(args: &[String], io: &Io) -> Result<TrPlan, i32> {
    let (mut delete, mut squeeze, mut complement, mut truncate) = (false, false, false, false);
    let mut sets = Vec::new();
    let mut done = false;
    const TR_LONG: &[&str] = &["--delete", "--squeeze-repeats", "--complement", "--truncate-set1"];
    for a in args {
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a.len() > 1 {
            if a.starts_with("--") {
                match match_long_opt(a, TR_LONG) {
                    Some(("--delete", None)) => delete = true,
                    Some(("--squeeze-repeats", None)) => squeeze = true,
                    Some(("--complement", None)) => complement = true,
                    Some(("--truncate-set1", None)) => truncate = true,
                    _ => { crate::applets::err_unrec_opt(io, "tr", a); return Err(1); }
                }
            } else {
                for c in a[1..].chars() {
                    match c {
                        'd' => delete = true,
                        's' => squeeze = true,
                        'c' | 'C' => complement = true,
                        't' => truncate = true,
                        _ => { crate::applets::err_invalid_opt(io, "tr", c); return Err(1); }
                    }
                }
            }
        } else {
            sets.push(a.clone());
        }
    }
    if sets.is_empty() {
        io.err("tr: missing operand\n");
        return Err(1);
    }
    let max_ops = if delete && !squeeze { 1 } else { 2 };
    if sets.len() > max_ops {
        crate::applets::err_extra(io, "tr", &(sets[max_ops]));
        return Err(1);
    }
    if ((delete && squeeze) || (!delete && !squeeze)) && sets.len() < 2 {
        crate::applets::err_val(io, "tr", "missing operand after", &(sets[0]));
        return Err(1);
    }
    let translating = !delete && sets.len() >= 2;
    let s1_info = match expand_tr_set(&sets[0], None, false, translating, io) {
        Ok(v) => v,
        Err(e) => { crate::applets::err_msg(io, "tr", &(e)); return Err(1); }
    };
    let s1: Vec<u8> = if complement {
        let mut present = [false; 256];
        for &b in &s1_info.bytes { present[b as usize] = true; }
        (0u8..=255).filter(|&b| !present[b as usize]).collect()
    } else {
        s1_info.bytes
    };
    let s2_info = match sets.get(1) {
        Some(x) => match expand_tr_set(x, Some(s1.len()), true, translating, io) {
            Ok(v) => v,
            Err(e) => { crate::applets::err_msg(io, "tr", &(e)); return Err(1); }
        },
        None => TrSetInfo { bytes: Vec::new(), has_any_class: false, ends_with_class: false, case_classes: Vec::new() },
    };
    let s2 = s2_info.bytes;

    if translating {
        if !s1.is_empty() && s2.is_empty() && !truncate {
            io.err("tr: when not truncating set1, string2 must be non-empty\n");
            return Err(1);
        }
        if !truncate && s1.len() > s2.len() && s2_info.ends_with_class {
            io.err("tr: when translating with string1 longer than string2,\nthe latter string must not end with a character class\n");
            return Err(1);
        }
        if complement && s1_info.has_any_class {
            let maps_to_one = s2_info.case_classes.is_empty()
                && (s2.is_empty() || s2.iter().all(|&b| b == s2[0]));
            if !maps_to_one {
                io.err("tr: when translating with complemented character classes,\nstring2 must map all characters in the domain to one\n");
                return Err(1);
            }
        }
        if !complement {
            for &(off2, _) in &s2_info.case_classes {
                if !s1_info.case_classes.iter().any(|&(off1, _)| off1 == off2) {
                    io.err("tr: misaligned [:upper:] and/or [:lower:] construct\n");
                    return Err(1);
                }
            }
        }
    }

    let mut del_tbl = [false; 256];
    let mut sq_tbl = [false; 256];
    let mut map = [0u8; 256];
    for b in 0..256 { map[b] = b as u8; }

    if delete {
        for &b in &s1 { del_tbl[b as usize] = true; }
        if squeeze {
            for &b in &s2 { sq_tbl[b as usize] = true; }
        }
    } else if translating {
        let len = if truncate { s1.len().min(s2.len()) } else { s1.len() };
        if let Some(&last2) = s2.last() {
            for k in 0..len {
                let to = s2.get(k).copied().unwrap_or(last2);
                map[s1[k] as usize] = to;
            }
        }
        if squeeze {
            for &b in &s2 { sq_tbl[b as usize] = true; }
        }
    } else if squeeze {
        for &b in &s1 { sq_tbl[b as usize] = true; }
    }

    let single_del: Option<u8> = if delete && !squeeze {
        let mut found: Option<u8> = None;
        let mut count = 0usize;
        for (idx, &d) in del_tbl.iter().enumerate() {
            if d { found = Some(idx as u8); count += 1; }
        }
        if count == 1 { found } else { None }
    } else {
        None
    };
    let single_sq: Option<u8> = if !delete && squeeze {
        let mut found: Option<u8> = None;
        let mut count = 0usize;
        for (idx, &sq) in sq_tbl.iter().enumerate() {
            if sq { found = Some(idx as u8); count += 1; }
        }
        if count == 1 { found } else { None }
    } else {
        None
    };
    Ok(TrPlan { delete, squeeze, translating, del_tbl, sq_tbl, map, single_del, single_sq })
}

/// In-memory `tr` execution used to fuse `$(echo/printf ... | tr ...)` and `echo/printf ... | tr ...`
/// without creating OS pipes, spawning threads, or allocating 128 KiB streaming buffers.
pub fn tr_in_mem(args: &[String], input: &[u8], io: &Io) -> Result<Vec<u8>, i32> {
    let plan = tr_compile(args, io)?;
    let mut out = Vec::with_capacity(input.len());
    if !plan.delete && !plan.squeeze {
        for &b in input {
            out.push(plan.map[b as usize]);
        }
    } else if let Some(db) = plan.single_del {
        let mut pos = 0usize;
        while let Some(rel) = memchr::memchr(db, &input[pos..]) {
            if rel > 0 {
                out.extend_from_slice(&input[pos..pos + rel]);
            }
            pos += rel + 1;
        }
        if pos < input.len() {
            out.extend_from_slice(&input[pos..]);
        }
    } else if plan.delete && !plan.squeeze {
        for &b in input {
            if !plan.del_tbl[b as usize] {
                out.push(b);
            }
        }
    } else {
        let mut prev: u16 = 256;
        for &b in input {
            if plan.delete && plan.del_tbl[b as usize] {
                continue;
            }
            let c = if plan.delete { b } else { plan.map[b as usize] };
            if plan.squeeze && plan.sq_tbl[c as usize] && prev == c as u16 {
                continue;
            }
            prev = c as u16;
            out.push(c);
        }
    }
    Ok(out)
}

#[inline(never)]
pub fn tr(args: &[String], io: &Io) -> i32 {
    let plan = match tr_compile(args, io) {
        Ok(p) => p,
        Err(st) => return st,
    };
    let TrPlan { delete, squeeze, translating, del_tbl, sq_tbl, map, single_del, single_sq } = plan;

    let mut inp = match io.fds[0].as_deref() { Some(f) => f, None => return 1 };
    let Some(mut out) = out_writer(io) else { return 1 };
    let mut rbuf = vec![0u8; 128 * 1024];
    let mut wbuf = if !delete && !squeeze { Vec::new() } else { vec![0u8; 128 * 1024 + 1] };
    let sq_finder = single_sq.map(|sb| {
        let pair = [sb, sb];
        memchr::memmem::Finder::new(&pair).into_owned()
    });
    let mut prev: u16 = 256;

    loop {
        let n = match inp.read(&mut rbuf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => { crate::applets::err_msg(io, "tr", &(io_err(&e))); return 1; }
        };
        if !delete && !squeeze {
            for b in &mut rbuf[..n] {
                *b = map[*b as usize];
            }
            if let Err(e) = out.write_all(&rbuf[..n]) {
                return finish_w(Err(e), 0);
            }
        } else if let Some(db) = single_del {
            let src = &rbuf[..n];
            let mut pos = 0usize;
            let mut wlen = 0usize;
            while let Some(rel) = memchr::memchr(db, &src[pos..]) {
                if rel > 0 {
                    wbuf[wlen..wlen + rel].copy_from_slice(&src[pos..pos + rel]);
                    wlen += rel;
                }
                pos += rel + 1;
            }
            if pos < n {
                let tail = n - pos;
                wbuf[wlen..wlen + tail].copy_from_slice(&src[pos..n]);
                wlen += tail;
            }
            if let Err(e) = out.write_all(&wbuf[..wlen]) {
                return finish_w(Err(e), 0);
            }
        } else if delete && !squeeze {
            // Branchless compaction avoids branch mispredictions on dense/random deleted chars (e.g. `tr -d '0-9'`).
            let mut wlen = 0usize;
            let dst = &mut wbuf[..n];
            for &b in &rbuf[..n] {
                dst[wlen] = b;
                wlen += usize::from(!del_tbl[b as usize]);
            }
            if let Err(e) = out.write_all(&wbuf[..wlen]) {
                return finish_w(Err(e), 0);
            }
        } else if let Some(sb) = single_sq {
            if translating {
                for b in &mut rbuf[..n] {
                    *b = map[*b as usize];
                }
            }
            let src = &rbuf[..n];
            let finder = sq_finder.as_ref().unwrap();
            let mut pos = 0usize;
            if prev == sb as u16 {
                while pos < n && src[pos] == sb {
                    pos += 1;
                }
            }
            if pos == n {
                continue;
            }
            if let Some(rel) = finder.find(&src[pos..]) {
                let mut wlen = 0usize;
                let mut cur = pos;
                let mut hit = pos + rel;
                loop {
                    let take = hit + 1 - cur;
                    wbuf[wlen..wlen + take].copy_from_slice(&src[cur..hit + 1]);
                    wlen += take;
                    cur = hit + 2;
                    while cur < n && src[cur] == sb {
                        cur += 1;
                    }
                    if cur >= n {
                        break;
                    }
                    match finder.find(&src[cur..]) {
                        Some(r) => hit = cur + r,
                        None => {
                            let tail = n - cur;
                            wbuf[wlen..wlen + tail].copy_from_slice(&src[cur..n]);
                            wlen += tail;
                            break;
                        }
                    }
                }
                prev = if src[n - 1] == sb { sb as u16 } else { 256 };
                if let Err(e) = out.write_all(&wbuf[..wlen]) {
                    return finish_w(Err(e), 0);
                }
            } else {
                prev = if src[n - 1] == sb { sb as u16 } else { 256 };
                if let Err(e) = out.write_all(&src[pos..]) {
                    return finish_w(Err(e), 0);
                }
            }
        } else if !delete && !translating && squeeze {
            let mut wlen = 0usize;
            for &b in &rbuf[..n] {
                if sq_tbl[b as usize] && prev == b as u16 {
                    continue;
                }
                prev = b as u16;
                wbuf[wlen] = b;
                wlen += 1;
            }
            if let Err(e) = out.write_all(&wbuf[..wlen]) {
                return finish_w(Err(e), 0);
            }
        } else {
            let mut wlen = 0usize;
            for &b in &rbuf[..n] {
                if delete && del_tbl[b as usize] {
                    continue;
                }
                let c = if delete { b } else { map[b as usize] };
                if squeeze && sq_tbl[c as usize] && prev == c as u16 {
                    continue;
                }
                prev = c as u16;
                wbuf[wlen] = c;
                wlen += 1;
            }
            if let Err(e) = out.write_all(&wbuf[..wlen]) {
                return finish_w(Err(e), 0);
            }
        }
    }
    finish_w(out.flush(), 0)
}
