use super::*;

// ========================================================================= split

#[inline(never)]
pub fn split(args: &[String], io: &Io, cwd: &Path) -> i32 {
    enum ChunkMode {
        Bytes(usize, Option<usize>),
        Lines(usize, Option<usize>),
        RoundRobin(usize, Option<usize>),
    }
    let parse_chunks = |spec: &str| -> Option<ChunkMode> {
        let (kind, rest) = if let Some(r) = spec.strip_prefix("l/") {
            (1u8, r)
        } else if let Some(r) = spec.strip_prefix("r/") {
            (2u8, r)
        } else {
            (0u8, spec)
        };
        let (pick, n) = if let Some((k_s, n_s)) = rest.split_once('/') {
            let k = k_s.parse::<usize>().ok()?;
            let n = n_s.parse::<usize>().ok()?;
            if k == 0 || n == 0 || k > n { return None; }
            (Some(k), n)
        } else {
            let n = rest.parse::<usize>().ok()?;
            if n == 0 { return None; }
            (None, n)
        };
        Some(match kind {
            1 => ChunkMode::Lines(n, pick),
            2 => ChunkMode::RoundRobin(n, pick),
            _ => ChunkMode::Bytes(n, pick),
        })
    };

    let mut lines_per: Option<usize> = Some(1000);
    let mut bytes_per: Option<usize> = None;
    let mut line_bytes: Option<usize> = None;
    let mut chunks_mode: Option<ChunkMode> = None;
    let mut mode_set = false;
    let mut suf_mode: u8 = 0; // 0 = alpha (26), 1 = decimal (10), 2 = hex (16)
    let mut sep: u8 = b'\n';
    let mut suf_len = 2usize;
    let mut explicit_suf_len = false;
    let mut suffix_start: Option<(usize, usize)> = None; // (start_val, raw_digit_len)
    let mut elide_empty = false;
    let mut add_suf = String::new();
    let mut pos_args = Vec::new();
    let mut done = false;
    let mut i = 0;
    let parse_sep = |v: &str| -> Result<u8, ()> {
        if v.is_empty() || v == "\\0" {
            Ok(0u8)
        } else {
            let b = crate::shell::decode_raw_bytes(v);
            if b.len() == 1 { Ok(b[0]) } else { Err(()) }
        }
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "-d" || a == "--numeric-suffixes" { suf_mode = 1; }
            else if let Some(v) = a.strip_prefix("--numeric-suffixes=") {
                match v.parse::<usize>() {
                    Ok(n) => { suf_mode = 1; suffix_start = Some((n, v.len())); }
                    Err(_) => { crate::applets::err_val(io, "split", "invalid start value for numerical suffix:", v); return 1; }
                }
            }
            else if a == "-x" || a == "--hex-suffixes" { suf_mode = 2; }
            else if let Some(v) = a.strip_prefix("--hex-suffixes=") {
                match usize::from_str_radix(v, 16) {
                    Ok(n) => { suf_mode = 2; suffix_start = Some((n, v.len())); }
                    Err(_) => { crate::applets::err_val(io, "split", "invalid start value for hexadecimal suffix:", v); return 1; }
                }
            }
            else if a == "-t" || a == "--separator" {
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("split: option requires an argument -- 't'\n"); return 1; };
                match parse_sep(v) {
                    Ok(b) => sep = b,
                    Err(()) => { crate::applets::err_val(io, "split", "multi-character separator", v); return 1; }
                }
            }
            else if let Some(v) = a.strip_prefix("--separator=").or_else(|| a.strip_prefix("-t")) {
                match parse_sep(v) {
                    Ok(b) => sep = b,
                    Err(()) => { crate::applets::err_val(io, "split", "multi-character separator", v); return 1; }
                }
            }
            else if a == "-e" || a == "--elide-empty-files" { elide_empty = true; }
            else if a == "--additional-suffix" {
                i += 1;
                match args.get(i) {
                    Some(v) => add_suf = v.clone(),
                    None => { io.err("split: option '--additional-suffix' requires an argument\n"); return 1; }
                }
            }
            else if let Some(v) = a.strip_prefix("--additional-suffix=") { add_suf = v.to_string(); }
            else if a == "-l" || a == "--lines" {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("split: option requires an argument -- 'l'\n"); return 1; };
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => { lines_per = Some(n); bytes_per = None; line_bytes = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of lines:", v); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--lines=").or_else(|| a.strip_prefix("-l")) {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => { lines_per = Some(n); bytes_per = None; line_bytes = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of lines:", v); return 1; }
                }
            } else if a == "-b" || a == "--bytes" {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("split: option requires an argument -- 'b'\n"); return 1; };
                match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                    Some(n) if n > 0 => { bytes_per = Some(n); lines_per = None; line_bytes = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--bytes=").or_else(|| a.strip_prefix("-b")) {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                    Some(n) if n > 0 => { bytes_per = Some(n); lines_per = None; line_bytes = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                }
            } else if a == "-C" || a == "--line-bytes" {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("split: option requires an argument -- 'C'\n"); return 1; };
                match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                    Some(n) if n > 0 => { line_bytes = Some(n); lines_per = None; bytes_per = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--line-bytes=").or_else(|| a.strip_prefix("-C")) {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                    Some(n) if n > 0 => { line_bytes = Some(n); lines_per = None; bytes_per = None; chunks_mode = None; mode_set = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                }
            } else if a == "-n" || a == "--number" {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                i += 1;
                let Some(v) = args.get(i).map(|s| s.as_str()) else { io.err("split: option requires an argument -- 'n'\n"); return 1; };
                match parse_chunks(v) {
                    Some(cm) => { chunks_mode = Some(cm); lines_per = None; bytes_per = None; line_bytes = None; mode_set = true; }
                    None => { crate::applets::err_val(io, "split", "invalid number of chunks:", v); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--number=").or_else(|| a.strip_prefix("-n")) {
                if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                match parse_chunks(v) {
                    Some(cm) => { chunks_mode = Some(cm); lines_per = None; bytes_per = None; line_bytes = None; mode_set = true; }
                    None => { crate::applets::err_val(io, "split", "invalid number of chunks:", v); return 1; }
                }
            }
            else if a == "-a" || a == "--suffix-length" {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n > 0 => { suf_len = n; explicit_suf_len = true; }
                    _ => { io.err("split: invalid suffix length\n"); return 1; }
                }
            }
            else if let Some(v) = a.strip_prefix("--suffix-length=").or_else(|| a.strip_prefix("-a")) {
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => { suf_len = n; explicit_suf_len = true; }
                    _ => { crate::applets::err_val(io, "split", "invalid suffix length:", v); return 1; }
                }
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'd' => suf_mode = 1,
                        b'x' => suf_mode = 2,
                        b'e' => elide_empty = true,
                        b't' => {
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("split: option requires an argument -- 't'\n"); return 1; };
                            match parse_sep(v) {
                                Ok(b) => sep = b,
                                Err(()) => { crate::applets::err_val(io, "split", "multi-character separator", v); return 1; }
                            }
                            break;
                        }
                        b'l' => {
                            if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("split: option requires an argument -- 'l'\n"); return 1; };
                            match v.parse::<usize>() {
                                Ok(n) if n > 0 => { lines_per = Some(n); bytes_per = None; chunks_mode = None; mode_set = true; }
                                _ => { crate::applets::err_val(io, "split", "invalid number of lines:", v); return 1; }
                            }
                            break;
                        }
                        b'b' => {
                            if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("split: option requires an argument -- 'b'\n"); return 1; };
                            match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                                Some(n) if n > 0 => { bytes_per = Some(n); lines_per = None; line_bytes = None; chunks_mode = None; mode_set = true; }
                                _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                            }
                            break;
                        }
                        b'C' => {
                            if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("split: option requires an argument -- 'C'\n"); return 1; };
                            match parse_size_u64(v).and_then(|x| usize::try_from(x).ok()) {
                                Some(n) if n > 0 => { line_bytes = Some(n); lines_per = None; bytes_per = None; chunks_mode = None; mode_set = true; }
                                _ => { crate::applets::err_val(io, "split", "invalid number of bytes:", v); return 1; }
                            }
                            break;
                        }
                        b'n' => {
                            if mode_set { io.err("split: cannot split in more than one way\n"); return 1; }
                            let v = if k + 1 < bs.len() { Some(&a[k + 1..]) } else { i += 1; args.get(i).map(|s| s.as_str()) };
                            let Some(v) = v else { io.err("split: option requires an argument -- 'n'\n"); return 1; };
                            match parse_chunks(v) {
                                Some(cm) => { chunks_mode = Some(cm); lines_per = None; bytes_per = None; mode_set = true; }
                                None => { crate::applets::err_val(io, "split", "invalid number of chunks:", v); return 1; }
                            }
                            break;
                        }
                        b'a' => {
                            let v = if k + 1 < bs.len() { &a[k + 1..] } else { i += 1; args.get(i).map(|s| s.as_str()).unwrap_or("") };
                            match v.parse::<usize>() {
                                Ok(n) if n > 0 => { suf_len = n; explicit_suf_len = true; }
                                _ => { crate::applets::err_val(io, "split", "invalid suffix length:", v); return 1; }
                            }
                            break;
                        }
                        _ => { crate::applets::err_invalid_opt_str(io, "split", a); return 1; }
                    }
                    k += 1;
                }
            } else { crate::applets::err_invalid_opt_str(io, "split", a); return 1; }
        } else {
            pos_args.push(a.to_string());
        }
        i += 1;
    }
    let inp = pos_args.first().map(|s| s.as_str()).unwrap_or("-");
    let prefix = pos_args.get(1).map(|s| s.as_str()).unwrap_or("x");
    if let Some(0) = bytes_per {
        io.err("split: invalid byte count\n");
        return 1;
    }
    let (base, alphabet, ch_last): (usize, &[u8], char) = match suf_mode {
        1 => (10, b"0123456789", '9'),
        2 => (16, b"0123456789abcdef", 'f'),
        _ => (26, b"abcdefghijklmnopqrstuvwxyz", 'z'),
    };
    let start_val = suffix_start.map_or(0, |(v, _)| v);
    if !explicit_suf_len {
        if let Some((_, raw_len)) = suffix_start {
            suf_len = suf_len.max(raw_len);
        }
        if let Some(cm) = &chunks_mode {
            let n_chunks = match *cm {
                ChunkMode::Bytes(n, None) | ChunkMode::Lines(n, None) | ChunkMode::RoundRobin(n, None) => n,
                _ => 1,
            };
            let need = start_val.saturating_add(n_chunks);
            while base.checked_pow(suf_len as u32).is_some_and(|cap| cap < need) {
                suf_len += 1;
            }
        }
    }
    let suffix_auto = !explicit_suf_len && suffix_start.is_none() && chunks_mode.is_none();
    let mut auto_prefix = String::new();
    let mut cur_suf_len = suf_len;
    let mut part = start_val;
    let mut next_suf = || -> Result<String, i32> {
        if suffix_auto {
            let threshold = base.checked_pow((cur_suf_len - 1) as u32).and_then(|p| p.checked_mul(base - 1));
            if threshold.is_some_and(|t| part >= t) {
                auto_prefix.push(ch_last);
                cur_suf_len += 1;
                part = 0;
            }
        } else if base.checked_pow(cur_suf_len as u32).is_some_and(|cap| part >= cap) {
            io.err("split: output file suffixes exhausted\n");
            return Err(1);
        }
        let mut n = part;
        part += 1;
        let mut chars = vec![alphabet[0] as char; cur_suf_len];
        for idx in (0..cur_suf_len).rev() {
            let d = n % base;
            n /= base;
            chars[idx] = alphabet[d] as char;
        }
        let mut s = String::with_capacity(auto_prefix.len() + cur_suf_len);
        s.push_str(&auto_prefix);
        for c in chars { s.push(c); }
        Ok(s)
    };
    let mut cur_name = String::new();

    if let Some(cm) = chunks_mode {
        match cm {
            ChunkMode::RoundRobin(n_chunks, pick) => {
                let in_file = match open_in_file(inp, io, cwd, "split") { Ok(f) => f, Err(()) => return 1 };
                let mut rd = BufReader::with_capacity(64 * 1024, in_file.as_file());
                let mut line_buf = Vec::new();
                if let Some(k) = pick {
                    let Some(mut out) = out_writer(io) else { return 1 };
                    let mut idx = 0usize;
                    loop {
                        match read_record_ex(&mut rd, sep, &mut line_buf, false) {
                            Ok(None) => break,
                            Ok(Some(_)) => {
                                if idx % n_chunks + 1 == k {
                                    if let Err(e) = out.write_all(&line_buf) { return finish_w(Err(e), 0); }
                                }
                                idx += 1;
                            }
                            Err(e) => { crate::applets::err_io(io, "split", inp, &e); return 1; }
                        }
                    }
                    return finish_w(out.flush(), 0);
                }
                let mut names = Vec::with_capacity(n_chunks);
                let mut outs: Vec<Option<File>> = Vec::with_capacity(n_chunks);
                for _ in 0..n_chunks {
                    let suf = match next_suf() { Ok(s) => s, Err(c) => return c };
                    let nm = format!("{}{}{}", prefix, suf, add_suf);
                    let f = if elide_empty {
                        None
                    } else {
                        match File::create(path::resolve(cwd, &nm)) {
                            Ok(f) => Some(f),
                            Err(e) => { crate::applets::err_io(io, "split", &nm, &e); return 1; }
                        }
                    };
                    names.push(nm);
                    outs.push(f);
                }
                let mut idx = 0usize;
                loop {
                    match read_record_ex(&mut rd, sep, &mut line_buf, false) {
                        Ok(None) => break,
                        Ok(Some(_)) => {
                            let slot = idx % n_chunks;
                            if outs[slot].is_none() {
                                match File::create(path::resolve(cwd, &names[slot])) {
                                    Ok(f) => outs[slot] = Some(f),
                                    Err(e) => { crate::applets::err_io(io, "split", &names[slot], &e); return 1; }
                                }
                            }
                            if let Err(e) = outs[slot].as_mut().unwrap().write_all(&line_buf) {
                                crate::applets::err_io(io, "split", &names[slot], &e);
                                return 1;
                            }
                            idx += 1;
                        }
                        Err(e) => { crate::applets::err_io(io, "split", inp, &e); return 1; }
                    }
                }
                return 0;
            }
            ChunkMode::Bytes(n_chunks, pick) => {
                let data = match read_all_input(inp, io, cwd, "split") { Ok(d) => d, Err(()) => return 1 };
                let total = data.len();
                let base_sz = if total == 0 { 0 } else { (total / n_chunks).max(1) };
                let range_for = |k: usize| -> (usize, usize) {
                    let s = ((k - 1).saturating_mul(base_sz)).min(total);
                    let e = if k == n_chunks { total } else { (k.saturating_mul(base_sz)).min(total) };
                    (s, e)
                };
                if let Some(k) = pick {
                    let (s, e) = range_for(k);
                    let Some(mut out) = out_writer(io) else { return 1 };
                    if let Err(err) = out.write_all(&data[s..e]) { return finish_w(Err(err), 0); }
                    return finish_w(out.flush(), 0);
                }
                for k in 1..=n_chunks {
                    let (s, e) = range_for(k);
                    if elide_empty && s == e {
                        continue;
                    }
                    let suf = match next_suf() { Ok(s) => s, Err(c) => return c };
                    cur_name = format!("{}{}{}", prefix, suf, add_suf);
                    let mut f = match File::create(path::resolve(cwd, &cur_name)) {
                        Ok(f) => f,
                        Err(e) => { crate::applets::err_io(io, "split", &cur_name, &e); return 1; }
                    };
                    if let Err(err) = f.write_all(&data[s..e]) { crate::applets::err_io(io, "split", &cur_name, &err); return 1; }
                }
                return 0;
            }
            ChunkMode::Lines(n_chunks, pick) => {
                let data = match read_all_input(inp, io, cwd, "split") { Ok(d) => d, Err(()) => return 1 };
                let total = data.len();
                let base_sz = if total == 0 { 0 } else { (total / n_chunks).max(1) };
                let mut pos = 0usize;
                let mut out_stdout = if pick.is_some() { out_writer(io) } else { None };
                if pick.is_some() && out_stdout.is_none() { return 1; }
                for k in 1..=n_chunks {
                    let target_end = if k == n_chunks { total } else { (k.saturating_mul(base_sz)).min(total) };
                    let start = pos;
                    while pos < target_end && pos < total {
                        if let Some(rel) = memchr::memchr(sep, &data[pos..]) {
                            pos += rel + 1;
                        } else {
                            pos = total;
                        }
                    }
                    let slice = &data[start..pos];
                    if let Some(pk) = pick {
                        if k == pk {
                            let out = out_stdout.as_mut().unwrap();
                            if let Err(err) = out.write_all(slice) { return finish_w(Err(err), 0); }
                            return finish_w(out.flush(), 0);
                        }
                    } else if elide_empty && slice.is_empty() {
                        continue;
                    } else {
                        let suf = match next_suf() { Ok(s) => s, Err(c) => return c };
                        cur_name = format!("{}{}{}", prefix, suf, add_suf);
                        let mut f = match File::create(path::resolve(cwd, &cur_name)) {
                            Ok(f) => f,
                            Err(e) => { crate::applets::err_io(io, "split", &cur_name, &e); return 1; }
                        };
                        if let Err(err) = f.write_all(slice) { crate::applets::err_io(io, "split", &cur_name, &err); return 1; }
                    }
                }
                return 0;
            }
        }
    }

    let mut open_part = |cur_name: &mut String| -> Result<File, i32> {
        let suf = next_suf()?;
        *cur_name = format!("{}{}{}", prefix, suf, add_suf);
        let p = path::resolve(cwd, cur_name);
        File::create(&p).map_err(|e| { crate::applets::err_io(io, "split", cur_name, &e); 1 })
    };

    let in_file = match open_in_file(inp, io, cwd, "split") { Ok(f) => f, Err(()) => return 1 };
    let mut rd = BufReader::with_capacity(64 * 1024, in_file.as_file());
    if let Some(bp) = bytes_per {
        let mut cur_out: Option<File> = None;
        let mut rem_in_part = 0usize;
        loop {
            let buf = match rd.fill_buf() {
                Ok(b) if b.is_empty() => break,
                Ok(b) => b,
                Err(e) => { crate::applets::err_io(io, "split", inp, &e); return 1; }
            };
            let n = buf.len();
            let mut pos = 0usize;
            while pos < n {
                if cur_out.is_none() {
                    cur_out = Some(match open_part(&mut cur_name) { Ok(f) => f, Err(c) => return c });
                    rem_in_part = bp;
                }
                let take = (n - pos).min(rem_in_part);
                if let Err(e) = cur_out.as_mut().unwrap().write_all(&buf[pos..pos + take]) {
                    crate::applets::err_io(io, "split", &cur_name, &e);
                    return 1;
                }
                pos += take;
                rem_in_part -= take;
                if rem_in_part == 0 {
                    cur_out = None;
                }
            }
            rd.consume(n);
        }
    } else if let Some(lb) = line_bytes {
        let mut cur_out: Option<File> = None;
        let mut cur_bytes = 0usize;
        let mut line_buf: Vec<u8> = Vec::with_capacity(4096);
        loop {
            match read_record_ex(&mut rd, sep, &mut line_buf, false) {
                Ok(None) => break,
                Ok(Some(_)) => {
                    if line_buf.len() <= lb {
                        if cur_out.is_some() && cur_bytes + line_buf.len() > lb {
                            cur_out = None;
                            cur_bytes = 0;
                        }
                        if cur_out.is_none() {
                            cur_out = Some(match open_part(&mut cur_name) { Ok(f) => f, Err(c) => return c });
                            cur_bytes = 0;
                        }
                        if let Err(e) = cur_out.as_mut().unwrap().write_all(&line_buf) {
                            crate::applets::err_io(io, "split", &cur_name, &e);
                            return 1;
                        }
                        cur_bytes += line_buf.len();
                        if cur_bytes == lb {
                            cur_out = None;
                            cur_bytes = 0;
                        }
                    } else {
                        if cur_out.is_some() {
                            cur_out = None;
                            cur_bytes = 0;
                        }
                        let mut pos = 0usize;
                        while pos < line_buf.len() {
                            let take = (line_buf.len() - pos).min(lb);
                            let mut f = match open_part(&mut cur_name) { Ok(f) => f, Err(c) => return c };
                            if let Err(e) = f.write_all(&line_buf[pos..pos + take]) {
                                crate::applets::err_io(io, "split", &cur_name, &e);
                                return 1;
                            }
                            pos += take;
                            if pos == line_buf.len() && take < lb {
                                cur_out = Some(f);
                                cur_bytes = take;
                            }
                        }
                    }
                }
                Err(e) => { crate::applets::err_io(io, "split", inp, &e); return 1; }
            }
        }
    } else {
        let lp = lines_per.unwrap_or(1000).max(1);
        let mut cur_out: Option<File> = None;
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut rbuf = vec![0u8; 256 * 1024];
        let mut lines_in_part = 0usize;
        let mut raw_in = in_file.as_file();
        loop {
            let n = match raw_in.read(&mut rbuf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => { crate::applets::err_io(io, "split", inp, &e); return 1; }
            };
            let buf = &rbuf[..n];
            let mut pos = 0usize;
            for nl in memchr::memchr_iter(sep, buf) {
                lines_in_part += 1;
                if lines_in_part == lp {
                    if cur_out.is_none() {
                        cur_out = Some(match open_part(&mut cur_name) { Ok(f) => f, Err(c) => return c });
                    }
                    let f = cur_out.as_mut().unwrap();
                    if !out_buf.is_empty() {
                        if let Err(e) = f.write_all(&out_buf) { crate::applets::err_io(io, "split", &cur_name, &e); return 1; }
                        out_buf.clear();
                    }
                    if let Err(e) = f.write_all(&buf[pos..=nl]) { crate::applets::err_io(io, "split", &cur_name, &e); return 1; }
                    cur_out = None;
                    lines_in_part = 0;
                    pos = nl + 1;
                }
            }
            if pos < n {
                if cur_out.is_none() {
                    cur_out = Some(match open_part(&mut cur_name) { Ok(f) => f, Err(c) => return c });
                }
                let tail = &buf[pos..n];
                if out_buf.is_empty() && tail.len() >= 128 * 1024 {
                    if let Err(e) = cur_out.as_mut().unwrap().write_all(tail) {
                        crate::applets::err_io(io, "split", &cur_name, &e);
                        return 1;
                    }
                } else {
                    out_buf.extend_from_slice(tail);
                    if out_buf.len() >= 256 * 1024 {
                        if let Err(e) = cur_out.as_mut().unwrap().write_all(&out_buf) {
                            crate::applets::err_io(io, "split", &cur_name, &e);
                            return 1;
                        }
                        out_buf.clear();
                    }
                }
            }
        }
        if !out_buf.is_empty() {
            if let Some(f) = cur_out.as_mut() {
                if let Err(e) = f.write_all(&out_buf) {
                    crate::applets::err_io(io, "split", &cur_name, &e);
                    return 1;
                }
            }
        }
    }
    0
}

// ========================================================================= shuf

#[inline(never)]
pub fn shuf(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let (mut echo_mode, mut repeat, mut zero) = (false, false, false);
    let mut range: Option<(u64, u64)> = None;
    let mut head_count: Option<usize> = None;
    let mut out_file: Option<String> = None;
    let mut rand_src: Option<String> = None;
    let mut rest = Vec::new();
    let mut done = false;
    let mut i = 0;

    let parse_count = |v: &str, head_count: &mut Option<usize>| -> Result<(), String> {
        let t = v.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if t.starts_with('+') {
            return Err(format!("invalid line count: '{}'", v));
        }
        let n = t.parse::<usize>().map_err(|_| format!("invalid line count: '{}'", v))?;
        *head_count = Some(head_count.map_or(n, |prev| prev.min(n)));
        Ok(())
    };
    let parse_range = |v: &str| -> Result<(u64, u64), String> {
        let (lo_s, hi_s) = v.split_once('-').ok_or_else(|| format!("invalid input range: '{}'", v))?;
        let lo = lo_s.parse::<u64>().map_err(|_| format!("invalid input range: '{}'", v))?;
        let hi = hi_s.parse::<u64>().map_err(|_| format!("invalid input range: '{}'", v))?;
        if hi < lo {
            return Err(format!("invalid input range: '{}'", v));
        }
        Ok((lo, hi))
    };

    const SHUF_LONG: &[&str] = &[
        "--echo", "--repeat", "--zero-terminated", "--head-count", "--input-range", "--output", "--random-source",
    ];
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') && a != "-" {
            if a.starts_with("--") {
                match match_long_opt(a, SHUF_LONG) {
                    Some(("--echo", None)) => echo_mode = true,
                    Some(("--repeat", None)) => repeat = true,
                    Some(("--zero-terminated", None)) => zero = true,
                    Some(("--head-count", inline)) => {
                        let v = match inline {
                            Some(x) => x,
                            None => {
                                if i + 1 >= args.len() { io.err("shuf: option '--head-count' requires an argument\n"); return 1; }
                                i += 1;
                                args[i].as_str()
                            }
                        };
                        if let Err(e) = parse_count(v, &mut head_count) { crate::applets::err_msg(io, "shuf", &(e)); return 1; }
                    }
                    Some(("--input-range", inline)) => {
                        let v = match inline {
                            Some(x) => x,
                            None => {
                                if i + 1 >= args.len() { io.err("shuf: option '--input-range' requires an argument\n"); return 1; }
                                i += 1;
                                args[i].as_str()
                            }
                        };
                        if range.is_some() { io.err("shuf: multiple -i options specified\n"); return 1; }
                        match parse_range(v) {
                            Ok(r) => range = Some(r),
                            Err(e) => { crate::applets::err_msg(io, "shuf", &(e)); return 1; }
                        }
                    }
                    Some(("--output", inline)) => {
                        let v = match inline {
                            Some(x) => x.to_string(),
                            None => {
                                if i + 1 >= args.len() { io.err("shuf: option '--output' requires an argument\n"); return 1; }
                                i += 1;
                                args[i].clone()
                            }
                        };
                        if out_file.is_some() { io.err("shuf: multiple output files specified\n"); return 1; }
                        out_file = Some(v);
                    }
                    Some(("--random-source", inline)) => {
                        let v = match inline {
                            Some(x) => x.to_string(),
                            None => {
                                if i + 1 >= args.len() { io.err("shuf: option '--random-source' requires an argument\n"); return 1; }
                                i += 1;
                                args[i].clone()
                            }
                        };
                        if rand_src.as_ref().is_some_and(|prev| prev != &v) {
                            io.err("shuf: multiple random sources specified\n");
                            return 1;
                        }
                        rand_src = Some(v);
                    }
                    _ => {
                        crate::applets::err_unrec_opt(io, "shuf", a);
                        return 1;
                    }
                }
            } else {
                let bs = a.as_bytes();
                let mut k = 1;
                while k < bs.len() {
                    match bs[k] {
                        b'e' => echo_mode = true,
                        b'r' => repeat = true,
                        b'z' => zero = true,
                        b'n' => {
                            let v = if k + 1 < bs.len() {
                                &a[k + 1..]
                            } else if i + 1 < args.len() {
                                i += 1;
                                args[i].as_str()
                            } else {
                                io.err("shuf: option requires an argument -- 'n'\n");
                                return 1;
                            };
                            if let Err(e) = parse_count(v, &mut head_count) { crate::applets::err_msg(io, "shuf", &(e)); return 1; }
                            break;
                        }
                        b'i' => {
                            let v = if k + 1 < bs.len() {
                                &a[k + 1..]
                            } else if i + 1 < args.len() {
                                i += 1;
                                args[i].as_str()
                            } else {
                                io.err("shuf: option requires an argument -- 'i'\n");
                                return 1;
                            };
                            if range.is_some() { io.err("shuf: multiple -i options specified\n"); return 1; }
                            match parse_range(v) {
                                Ok(r) => range = Some(r),
                                Err(e) => { crate::applets::err_msg(io, "shuf", &(e)); return 1; }
                            }
                            break;
                        }
                        b'o' => {
                            let v = if k + 1 < bs.len() {
                                a[k + 1..].to_string()
                            } else if i + 1 < args.len() {
                                i += 1;
                                args[i].clone()
                            } else {
                                io.err("shuf: option requires an argument -- 'o'\n");
                                return 1;
                            };
                            if out_file.is_some() { io.err("shuf: multiple output files specified\n"); return 1; }
                            out_file = Some(v);
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "shuf", c as char); return 1; }
                    }
                    k += 1;
                }
            }
        } else {
            rest.push(a.to_string());
        }
        i += 1;
    }

    if echo_mode && range.is_some() {
        io.err("shuf: cannot combine -e and -i options\n");
        return 1;
    }
    if range.is_some() && !rest.is_empty() {
        crate::applets::err_extra(io, "shuf", &(rest[0]));
        return 1;
    }
    if !echo_mode && range.is_none() && rest.len() > 1 {
        crate::applets::err_extra(io, "shuf", &(rest[1]));
        return 1;
    }

    let mut rand_bytes: Option<(Vec<u8>, usize)> = if let Some(ref rs) = rand_src {
        match input_file(rs, io, cwd) {
            Ok(mut f) => {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                while buf.len() < 65536 {
                    match f.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => { crate::applets::err_io(io, "shuf", rs, &e); return 1; }
                    }
                }
                Some((buf, 0))
            }
            Err(e) => { crate::applets::err_io(io, "shuf", rs, &e); return 1; }
        }
    } else {
        None
    };

    let sep = if zero { 0u8 } else { b'\n' };

    let mut st: u64 = if let Some((ref buf, _)) = rand_bytes {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in buf {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        if h == 0 { 0x9e3779b97f4a7c15 } else { h }
    } else {
        let s = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
            ^ ((std::process::id() as u64) << 32) ^ 0x9e3779b97f4a7c15;
        if s == 0 { 1 } else { s }
    };
    let mut next_rand = || -> Result<u64, ()> {
        if let Some((ref buf, ref mut pos)) = rand_bytes {
            if *pos >= buf.len() {
                if buf.is_empty() {
                    return Err(());
                }
                // Deterministic xorshift seeded from random-source bytes if exhausted past 64 KiB
                st ^= st << 13;
                st ^= st >> 7;
                st ^= st << 17;
                return Ok(st);
            }
            let take = (buf.len() - *pos).min(8);
            let mut raw = [0u8; 8];
            raw[..take].copy_from_slice(&buf[*pos..*pos + take]);
            *pos += take;
            return Ok(u64::from_le_bytes(raw));
        }
        st ^= st << 13;
        st ^= st >> 7;
        st ^= st << 17;
        Ok(st)
    };

    #[inline]
    fn push_u64_sep(out: &mut Vec<u8>, mut v: u64, sep: u8) {
        let mut tmp = [0u8; 21];
        let mut k = 20usize;
        tmp[k] = sep;
        if v == 0 {
            k -= 1;
            tmp[k] = b'0';
        } else {
            while v > 0 {
                k -= 1;
                tmp[k] = b'0' + (v % 10) as u8;
                v /= 10;
            }
        }
        out.extend_from_slice(&tmp[k..]);
    }

    let mut out_bytes: Vec<u8>;
    if let Some((lo, hi)) = range {
        let span = (hi as u128 - lo as u128) + 1;
        let lim_u128 = match head_count {
            Some(n) => if repeat { n as u128 } else { (n as u128).min(span) },
            None => span,
        };
        let lim = lim_u128.min(usize::MAX as u128) as usize;
        out_bytes = Vec::with_capacity(lim.saturating_mul(12).min(64 * 1024 * 1024));
        if repeat {
            for _ in 0..lim {
                let Ok(rv) = next_rand() else {
                    io.errf(format_args!("shuf: {}: end of file\n", rand_src.as_deref().unwrap_or("")));
                    return 1;
                };
                let v = lo.wrapping_add(((rv as u128) % span) as u64);
                push_u64_sep(&mut out_bytes, v, sep);
            }
        } else if (lim as u128).saturating_mul(4) < span {
            // Sparse partial Fisher-Yates for small -n over a large -i range (O(n) time & memory).
            let mut swaps: rustc_hash::FxHashMap<u64, u64> =
                rustc_hash::FxHashMap::with_capacity_and_hasher(lim.saturating_mul(2), Default::default());
            for idx in 0..lim as u64 {
                let Ok(rv) = next_rand() else {
                    io.errf(format_args!("shuf: {}: end of file\n", rand_src.as_deref().unwrap_or("")));
                    return 1;
                };
                let rem = span - idx as u128;
                let j = idx + ((rv as u128) % rem) as u64;
                let vj = swaps.get(&j).copied().unwrap_or_else(|| lo.wrapping_add(j));
                let vi = swaps.get(&idx).copied().unwrap_or_else(|| lo.wrapping_add(idx));
                if j != idx {
                    swaps.insert(j, vi);
                }
                push_u64_sep(&mut out_bytes, vj, sep);
            }
        } else {
            let n = span as usize;
            let mut nums: Vec<u64> = (lo..=hi).collect();
            for idx in 0..lim {
                let Ok(rv) = next_rand() else {
                    io.errf(format_args!("shuf: {}: end of file\n", rand_src.as_deref().unwrap_or("")));
                    return 1;
                };
                let j = idx + ((rv as usize) % (n - idx));
                nums.swap(idx, j);
                push_u64_sep(&mut out_bytes, nums[idx], sep);
            }
        }
    } else {
        let owned_data: Vec<u8>;
        let mut items: Vec<&[u8]> = if echo_mode {
            owned_data = Vec::new();
            rest.iter().map(|s| s.as_bytes()).collect()
        } else {
            let inp = rest.first().map(|s| s.as_str()).unwrap_or("-");
            owned_data = match read_all_input(inp, io, cwd, "shuf") { Ok(d) => d, Err(()) => return 1 };
            split_records(&owned_data, sep)
        };
        if repeat {
            if items.is_empty() {
                if head_count != Some(0) {
                    io.err("shuf: no lines to repeat\n");
                    return 1;
                }
                out_bytes = Vec::new();
            } else {
                let lim = head_count.unwrap_or(items.len());
                let cap = if !owned_data.is_empty() && lim == items.len() {
                    owned_data.len() + 1
                } else {
                    lim.saturating_mul(24).min(64 * 1024 * 1024)
                };
                out_bytes = Vec::with_capacity(cap);
                for _ in 0..lim {
                    let Ok(rv) = next_rand() else {
                        io.errf(format_args!("shuf: {}: end of file\n", rand_src.as_deref().unwrap_or("")));
                        return 1;
                    };
                    let idx = (rv as usize) % items.len();
                    out_bytes.extend_from_slice(items[idx]);
                    out_bytes.push(sep);
                }
            }
        } else {
            let n = items.len();
            let lim = head_count.map_or(n, |k| k.min(n));
            let cap = if !owned_data.is_empty() && lim == n {
                owned_data.len() + 1
            } else {
                lim.saturating_mul(32).min(64 * 1024 * 1024)
            };
            out_bytes = Vec::with_capacity(cap);
            for idx in 0..lim {
                let Ok(rv) = next_rand() else {
                    io.errf(format_args!("shuf: {}: end of file\n", rand_src.as_deref().unwrap_or("")));
                    return 1;
                };
                let j = idx + ((rv as usize) % (n - idx));
                items.swap(idx, j);
                out_bytes.extend_from_slice(items[idx]);
                out_bytes.push(sep);
            }
        }
    }

    if let Some(of) = out_file {
        if let Some(fd) = dev_out_fd(&of) {
            let Some(fh) = io.fds[fd].as_deref() else { return 1 };
            let mut bw = BufWriter::with_capacity(64 * 1024, fh);
            return finish_w(bw.write_all(&out_bytes).and_then(|_| bw.flush()), 0);
        }
        let p = path::resolve(cwd, &of);
        if let Err(e) = std::fs::write(&p, &out_bytes) {
            crate::applets::err_io(io, "shuf", &of, &e);
            return 1;
        }
        return 0;
    }
    let Some(mut bw) = out_writer(io) else { return 1 };
    finish_w(bw.write_all(&out_bytes).and_then(|_| bw.flush()), 0)
}
