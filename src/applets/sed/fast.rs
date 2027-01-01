use super::*;

/// Parse a simple ASCII `[...]+` / `[^...]+` ERE/BRE class (e.g. `[0-9]+`, `[a-zA-Z0-9_]+`, `[^,]+`)
/// into a 256-byte LUT for regex-free chunked `sed` substitution.
pub(super) fn parse_sed_ascii_class_plus(pat: &str, icase: bool) -> Option<Box<[bool; 256]>> {
    let bs = pat.as_bytes();
    if bs.len() < 4 || bs[0] != b'[' || bs[bs.len() - 2] != b']' || bs[bs.len() - 1] != b'+' {
        return None;
    }
    let mut body = &bs[1..bs.len() - 2];
    let neg = if body.first() == Some(&b'^') {
        body = &body[1..];
        true
    } else {
        false
    };
    if body.is_empty() || body.windows(2).any(|w| w == b"[:") || body.iter().any(|&b| b >= 0x80) {
        return None;
    }
    let mut atoms: Vec<(u8, bool)> = Vec::with_capacity(body.len());
    let mut i = 0usize;
    while i < body.len() {
        let b = body[i];
        if b == b']' {
            return None;
        }
        if b == b'\\' {
            i += 1;
            let &esc = body.get(i)?;
            let mapped = match esc {
                b't' => b'\t',
                b'n' => b'\n',
                b'r' => b'\r',
                b'\\' | b'-' | b']' | b'[' | b'^' | b'/' => esc,
                _ => return None,
            };
            atoms.push((mapped, true));
            i += 1;
        } else {
            atoms.push((b, false));
            i += 1;
        }
    }
    let mut lut = Box::new([neg; 256]);
    let fill = !neg;
    let mut k = 0usize;
    while k < atoms.len() {
        if k + 2 < atoms.len() && atoms[k + 1] == (b'-', false) {
            let lo = atoms[k].0;
            let hi = atoms[k + 2].0;
            if lo > hi {
                return None;
            }
            for b in lo..=hi {
                lut[b as usize] = fill;
                if icase && b.is_ascii_alphabetic() {
                    lut[b.to_ascii_lowercase() as usize] = fill;
                    lut[b.to_ascii_uppercase() as usize] = fill;
                }
            }
            k += 3;
        } else {
            let b = atoms[k].0;
            lut[b as usize] = fill;
            if icase && b.is_ascii_alphabetic() {
                lut[b.to_ascii_lowercase() as usize] = fill;
                lut[b.to_ascii_uppercase() as usize] = fill;
            }
            k += 1;
        }
    }
    Some(lut)
}

/// Fast byte-safe streaming path for simple `sed [-E] [-n] 's/.../.../[g][N][p]'` scripts
/// and single regex-addressed `/addr/s/pat/rep/[g]`.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_fast_subst(
    cmds: &[Cmd],
    quiet: bool,
    sep: u8,
    files: &[Option<PathBuf>],
    stdin: Option<File>,
    out: &mut dyn Write,
    io: &Io,
    abort_on_read_err: bool,
) -> Option<Result<i32, String>> {
    if sep != b'\n' || cmds.is_empty() {
        return None;
    }

    // Fast chunked path for single regex-addressed `/addr/s/pat/rep/[g]` (with optional `!`).
    if cmds.len() == 1 && !quiet && cmds[0].addr.end.is_none() {
        if let (
            Some(Addr::Regex(Some(SedRegex::Fast(addr_fast)))),
            Action::Subst(sc),
        ) = (&cmds[0].addr.start, &cmds[0].action)
        {
            if !sc.print && !sc.exec && sc.wfile.is_none() && sc.nth <= 1 {
                if let (Some(SedRegex::Fast(subst_fast)), Some(rep)) = (&sc.re, sc.simple_repl.as_deref()) {
                    if !subst_fast.has_posix_alts() {
                    let addr_lit = if is_plain_lit_pat(addr_fast) {
                        Some(memchr::memmem::Finder::new(addr_fast.raw_pat.as_bytes()))
                    } else {
                        None
                    };
                    let subst_lit = if is_plain_lit_pat(subst_fast) {
                        Some((memchr::memmem::Finder::new(subst_fast.raw_pat.as_bytes()), subst_fast.raw_pat.as_bytes()))
                    } else {
                        None
                    };
                    let negate = cmds[0].addr.negate;
                    let mut stdin = stdin;
                    let mut line_buf = vec![0u8; 256 * 1024];
                    let mut scratch = Vec::with_capacity(256 * 1024);
                    let mut had_read_err = false;
                    let mut unterminated_out = false;
                    let apply_line = |line: &[u8], dst: &mut Vec<u8>| {
                        let hit = if let Some(ref af) = addr_lit {
                            af.find(line).is_some()
                        } else {
                            let is_utf8 = line.is_ascii() || std::str::from_utf8(line).is_ok();
                            let re = if is_utf8 { &addr_fast.utf8 } else { addr_fast.pick(line) };
                            re.is_match(line)
                        };
                        if hit == negate {
                            dst.extend_from_slice(line);
                            return;
                        }
                        if let Some((ref sf, pat_b)) = subst_lit {
                            if sc.global {
                                let mut last = 0usize;
                                for pos in sf.find_iter(line) {
                                    dst.extend_from_slice(&line[last..pos]);
                                    dst.extend_from_slice(rep);
                                    last = pos + pat_b.len();
                                }
                                dst.extend_from_slice(&line[last..]);
                            } else if let Some(pos) = sf.find(line) {
                                dst.extend_from_slice(&line[..pos]);
                                dst.extend_from_slice(rep);
                                dst.extend_from_slice(&line[pos + pat_b.len()..]);
                            } else {
                                dst.extend_from_slice(line);
                            }
                            return;
                        }
                        let is_utf8 = line.is_ascii() || std::str::from_utf8(line).is_ok();
                        let re = if is_utf8 { &subst_fast.utf8 } else { subst_fast.pick(line) };
                        let Some(first_m) = re.find(line) else {
                            dst.extend_from_slice(line);
                            return;
                        };
                        let mut m = first_m;
                        let mut write_pos = 0usize;
                        let mut prev_match_end = 0usize;
                        let mut prev_nonempty = false;
                        loop {
                            let ms = m.start();
                            let me = m.end();
                            let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                            if !skip_empty {
                                dst.extend_from_slice(&line[write_pos..ms]);
                                dst.extend_from_slice(rep);
                                prev_nonempty = me > ms;
                                prev_match_end = me;
                                write_pos = me;
                                if !sc.global {
                                    break;
                                }
                            }
                            let next_pos = if ms == me {
                                match advance_after_empty(line, me, is_utf8) {
                                    Some(np) => np,
                                    None => break,
                                }
                            } else {
                                me
                            };
                            if next_pos > line.len() {
                                break;
                            }
                            match re.find_at(line, next_pos) {
                                Some(nm) => m = nm,
                                None => break,
                            }
                        }
                        dst.extend_from_slice(&line[write_pos..]);
                    };
                    for entry in files {
                        let mut raw_rd: File = match entry {
                            None => match stdin.take() {
                                Some(f) => f,
                                None => continue,
                            },
                            Some(p) => match sed_open_file(p) {
                                Ok(f) => f,
                                Err((true, msg)) => {
                                    let _ = out.flush();
                                    return Some(Err(msg));
                                }
                                Err((false, msg)) => {
                                    if abort_on_read_err {
                                        return Some(Err(msg));
                                    }
                                    io.errf(format_args!("sed: {}\n", msg));
                                    had_read_err = true;
                                    continue;
                                }
                            },
                        };
                        let mut valid = 0usize;
                        let mut eof = false;
                        while !eof || valid > 0 {
                            while !eof && valid < line_buf.len() {
                                match raw_rd.read(&mut line_buf[valid..]) {
                                    Ok(0) => eof = true,
                                    Ok(n) => valid += n,
                                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                    Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                                }
                            }
                            if valid == 0 {
                                break;
                            }
                            let cut = if eof {
                                valid
                            } else if let Some(nl) = memchr::memrchr(b'\n', &line_buf[..valid]) {
                                nl + 1
                            } else {
                                0
                            };
                            if cut == 0 {
                                line_buf.resize(line_buf.len() * 2, 0);
                                continue;
                            }
                            scratch.clear();
                            if unterminated_out {
                                scratch.push(b'\n');
                                unterminated_out = false;
                            }
                            let chunk = &line_buf[..cut];
                            let mut start = 0usize;
                            for nl in memchr::memchr_iter(b'\n', chunk) {
                                apply_line(&chunk[start..nl], &mut scratch);
                                scratch.push(b'\n');
                                start = nl + 1;
                            }
                            if start < chunk.len() {
                                apply_line(&chunk[start..], &mut scratch);
                                unterminated_out = true;
                            }
                            if !scratch.is_empty() {
                                if let Err(e) = out.write_all(&scratch) {
                                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                }
                            }
                            if cut < valid {
                                line_buf.copy_within(cut..valid, 0);
                            }
                            valid -= cut;
                        }
                    }
                    return Some(match out.flush() {
                        Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
                        Err(e) if is_broken_pipe(&e) => Ok(141),
                        Err(e) => Err(e.to_string()),
                    });
                    }
                }
            }
        }
    }

    for c in cmds {
        if c.addr.start.is_some() || c.addr.negate {
            return None;
        }
        match &c.action {
            Action::Subst(sc) if matches!(sc.re, Some(SedRegex::Fast(ref f)) if !f.has_posix_alts()) && sc.wfile.is_none() && !sc.exec => {}
            _ => return None,
        }
    }
    let mut stdin = stdin;
    let mut line_buf = Vec::with_capacity(4096);
    let mut had_read_err = false;

    // Single-pass zero-allocation path for single `s/pat/repl/[g][N][p]` (including \u/\U/\l/\L/\E)
    if cmds.len() == 1 {
        if let Action::Subst(sc) = &cmds[0].action {
            {
                let fast = match sc.re.as_ref().unwrap() {
                    SedRegex::Fast(f) => f,
                    _ => unreachable!(),
                };
                let mut utf8_locs = fast.utf8.capture_locations();
                let mut raw_locs: Option<CaptureLocations> = None;
                let want_nth = if sc.nth > 0 { sc.nth } else { 1 };
                let direct_stream = !sc.print && !quiet && want_nth <= 1;
                // Whole-chunk SIMD `memmem` fast path for unconditional literal `s/pat/rep/g`.
                let lit_subst = if direct_stream && sc.global && is_plain_lit_pat(fast) {
                    sc.simple_repl.as_deref().map(|rep| (memchr::memmem::Finder::new(fast.raw_pat.as_bytes()), fast.raw_pat.as_bytes(), rep))
                } else {
                    None
                };
                let mut scratch: Vec<u8> = if direct_stream { Vec::with_capacity(256 * 1024) } else { Vec::with_capacity(4096) };
                let mut unterminated_out = false;

                struct AnchorDelimSpec {
                    segs: Vec<(u8, bool, bool)>, // (delim_byte, plus_not_star, captured)
                    end_seg: Option<(u8, bool, bool)>, // trailing `([^D]*)$` / `([^D]+)$`
                    tail_kind: u8, // 0=none, 1=.*, 2=.+, 3=$
                }
                fn parse_sed_anchor_delim_cap(fast: &FastRegex, repl: &[SubstRepl]) -> Option<AnchorDelimSpec> {
                    if fast.icase {
                        return None;
                    }
                    let b = fast.raw_pat.as_bytes();
                    if b.first() != Some(&b'^') {
                        return None;
                    }
                    let mut i = 1usize;
                    let mut segs: Vec<(u8, bool, bool)> = Vec::new();
                    let mut end_seg: Option<(u8, bool, bool)> = None;
                    let mut n_groups = 0usize;
                    let parse_class_byte = |b: &[u8], pos: usize| -> Option<(u8, usize)> {
                        let c = *b.get(pos)?;
                        if c == b'\\' {
                            let esc = *b.get(pos + 1)?;
                            if esc < 0x80 && !esc.is_ascii_alphanumeric() && esc != b'\n' {
                                Some((esc, pos + 2))
                            } else {
                                None
                            }
                        } else if c < 0x80 && !matches!(c, b'\n' | b']' | b'^' | b'-') {
                            Some((c, pos + 1))
                        } else {
                            None
                        }
                    };
                    let match_lit_delim = |b: &[u8], pos: usize, d: u8| -> Option<usize> {
                        let c = *b.get(pos)?;
                        if c == b'\\' {
                            let esc = *b.get(pos + 1)?;
                            if esc == d && !esc.is_ascii_alphanumeric() { Some(pos + 2) } else { None }
                        } else if c == d && !matches!(c, b'.' | b'^' | b'$' | b'*' | b'+' | b'?' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'|') {
                            Some(pos + 1)
                        } else {
                            None
                        }
                    };
                    while i < b.len() && segs.len() < 6 {
                        let save = i;
                        let captured = b.get(i) == Some(&b'(');
                        if captured { i += 1; }
                        if b.get(i) != Some(&b'[') || b.get(i + 1) != Some(&b'^') {
                            i = save;
                            break;
                        }
                        let Some((d, next_i)) = parse_class_byte(b, i + 2) else {
                            i = save;
                            break;
                        };
                        if b.get(next_i) != Some(&b']') {
                            i = save;
                            break;
                        }
                        let plus = match b.get(next_i + 1) {
                            Some(&b'*') => false,
                            Some(&b'+') => true,
                            _ => {
                                i = save;
                                break;
                            }
                        };
                        let mut after = next_i + 2;
                        if captured {
                            if b.get(after) != Some(&b')') {
                                i = save;
                                break;
                            }
                            after += 1;
                        }
                        if let Some(after_d) = match_lit_delim(b, after, d) {
                            if captured { n_groups += 1; }
                            segs.push((d, plus, captured));
                            i = after_d;
                        } else if b.get(after) == Some(&b'$') && after + 1 == b.len() {
                            if captured { n_groups += 1; }
                            end_seg = Some((d, plus, captured));
                            i = after + 1;
                            break;
                        } else {
                            i = save;
                            break;
                        }
                    }
                    if segs.is_empty() || n_groups > 6 {
                        return None;
                    }
                    let tail_kind = if end_seg.is_some() {
                        3u8
                    } else {
                        match &b[i..] {
                            b"" => 0u8,
                            b".*" | b".*$" => 1u8,
                            b".+" | b".+$" => 2u8,
                            b"$" => 3u8,
                            _ => return None,
                        }
                    };
                    if !repl.iter().all(|r| match r {
                        SubstRepl::Lit(_) => true,
                        SubstRepl::Group(g) => *g <= n_groups,
                        _ => false,
                    }) {
                        return None;
                    }
                    Some(AnchorDelimSpec { segs, end_seg, tail_kind })
                }

                // Chunked 256 KiB streaming modes for direct_stream single-cmd s///
                enum DirectMode<'a> {
                    AnchorPrefix(&'a [u8]),
                    AnchorSuffix(&'a [u8]),
                    AnchorDelimCap(AnchorDelimSpec),
                    LitFirst(memchr::memmem::Finder<'a>, &'a [u8], &'a [u8]),
                    LitIcase(&'a [u8], u8, u8, &'a [u8]),
                    ChunkAsciiClassPlus(Box<[bool; 256]>, &'a [u8]),
                    ChunkSingleClassCap(Box<[bool; 256]>),
                    ChunkSimpleRegex(&'a [u8]),
                    ChunkPrefixClassCap(memchr::memmem::Finder<'a>, usize, Box<[bool; 256]>, &'a [u8]),
                    ChunkTwoClassDelimCap(Box<[bool; 256]>, u8, Box<[bool; 256]>),
                    ChunkAnchoredTwoClassDelimRest(Box<[bool; 256]>, u8, Box<[bool; 256]>, Option<u8>, bool),
                    ChunkAnchoredThreeClassDelimRest(Box<[bool; 256]>, u8, Box<[bool; 256]>, u8, Box<[bool; 256]>, Option<u8>, bool),
                    ChunkThreeClassDelimCap(Box<[bool; 256]>, u8, Box<[bool; 256]>, u8, Box<[bool; 256]>),
                    ChunkFixedCapRegex(usize, usize),
                    ChunkTwoDelimCapRegex(usize, u8, usize),
                    ChunkCaptureRegex,
                    LineSimpleRegex(&'a [u8]),
                    LineCaptureRegex,
                }
                let direct_mode: Option<DirectMode<'_>> = if direct_stream && lit_subst.is_none() {
                    if let Some(rep) = sc.simple_repl.as_deref() {
                        if !fast.icase && fast.raw_pat == "^" {
                            Some(DirectMode::AnchorPrefix(rep))
                        } else if !fast.icase && fast.raw_pat == "$" {
                            Some(DirectMode::AnchorSuffix(rep))
                        } else if !sc.global && is_plain_lit_pat(fast) {
                            Some(DirectMode::LitFirst(
                                memchr::memmem::Finder::new(fast.raw_pat.as_bytes()),
                                fast.raw_pat.as_bytes(),
                                rep,
                            ))
                        } else if is_plain_ascii_icase_lit_pat(fast) {
                            let pb = fast.raw_pat.as_bytes();
                            Some(DirectMode::LitIcase(
                                pb,
                                pb[0].to_ascii_lowercase(),
                                pb[0].to_ascii_uppercase(),
                                rep,
                            ))
                        } else if is_re_chunk_safe(fast) {
                            if let Some(mut lut) = parse_sed_ascii_class_plus(&fast.raw_pat, fast.icase) {
                                // `sed` matches line-by-line (newline never inside pattern space).
                                lut[b'\n' as usize] = false;
                                Some(DirectMode::ChunkAsciiClassPlus(lut, rep))
                            } else {
                                Some(DirectMode::ChunkSimpleRegex(rep))
                            }
                        } else {
                            Some(DirectMode::LineSimpleRegex(rep))
                        }
                    } else if let Some(lut) = parse_sed_single_class_cap(fast, &sc.repl, sc.nth) {
                        Some(DirectMode::ChunkSingleClassCap(lut))
                    } else if let Some((lut1, mid, lut2)) = parse_sed_two_class_delim_cap(fast, &sc.repl) {
                        Some(DirectMode::ChunkTwoClassDelimCap(lut1, mid, lut2))
                    } else if let Some((lut1, mid, lut2, td, cap_rest)) = parse_sed_anchored_two_class_delim_rest(fast, &sc.repl, sc.nth) {
                        Some(DirectMode::ChunkAnchoredTwoClassDelimRest(lut1, mid, lut2, td, cap_rest))
                    } else if let Some((lut1, d1, lut2, d2, lut3, td, cap_rest)) = parse_sed_anchored_three_class_delim_rest(fast, &sc.repl, sc.nth) {
                        Some(DirectMode::ChunkAnchoredThreeClassDelimRest(lut1, d1, lut2, d2, lut3, td, cap_rest))
                    } else if let Some((lut1, d1, lut2, d2, lut3)) = parse_sed_three_class_delim_cap(fast, &sc.repl) {
                        Some(DirectMode::ChunkThreeClassDelimCap(lut1, d1, lut2, d2, lut3))
                    } else if is_re_chunk_safe(fast) {
                        if let Some((pre, lut, suf)) = parse_sed_prefix_class_cap(fast, &sc.repl) {
                            Some(DirectMode::ChunkPrefixClassCap(
                                memchr::memmem::Finder::new(pre),
                                pre.len(),
                                lut,
                                suf,
                            ))
                        } else if let Some((pre, suf)) = single_fixed_capture_offsets(fast, &sc.repl) {
                            Some(DirectMode::ChunkFixedCapRegex(pre, suf))
                        } else if let Some((pre, mid, suf)) = two_fixed_delim_captures(fast, &sc.repl) {
                            Some(DirectMode::ChunkTwoDelimCapRegex(pre, mid, suf))
                        } else {
                            Some(DirectMode::ChunkCaptureRegex)
                        }
                    } else if let Some(spec) = parse_sed_anchor_delim_cap(fast, &sc.repl) {
                        Some(DirectMode::AnchorDelimCap(spec))
                    } else {
                        Some(DirectMode::LineCaptureRegex)
                    }
                } else {
                    None
                };

                for entry in files {
                    let mut raw_rd: File = match entry {
                        None => match stdin.take() {
                            Some(f) => f,
                            None => continue,
                        },
                        Some(p) => match sed_open_file(p) {
                            Ok(f) => f,
                            Err((true, msg)) => {
                                let _ = out.flush();
                                return Some(Err(msg));
                            }
                            Err((false, msg)) => {
                                if abort_on_read_err {
                                    return Some(Err(msg));
                                }
                                io.errf(format_args!("sed: {}\n", msg));
                                had_read_err = true;
                                continue;
                            }
                        },
                    };
                    if let Some((ref finder, pat, rep)) = lit_subst {
                        if line_buf.len() < 256 * 1024 {
                            line_buf.resize(256 * 1024, 0);
                        }
                        let mut valid = 0usize;
                        let mut eof = false;
                        while !eof || valid > 0 {
                            while !eof && valid < line_buf.len() {
                                match raw_rd.read(&mut line_buf[valid..]) {
                                    Ok(0) => eof = true,
                                    Ok(n) => valid += n,
                                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                    Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                                }
                            }
                            if valid == 0 {
                                break;
                            }
                            let cut = if eof {
                                valid
                            } else if let Some(nl) = memchr::memrchr(b'\n', &line_buf[..valid]) {
                                nl + 1
                            } else {
                                valid.saturating_sub(pat.len().saturating_sub(1))
                            };
                            if cut == 0 {
                                line_buf.resize(line_buf.len() * 2, 0);
                                continue;
                            }
                            if unterminated_out {
                                if let Err(e) = out.write_all(b"\n") {
                                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                }
                                unterminated_out = false;
                            }
                            let chunk = &line_buf[..cut];
                            scratch.clear();
                            let mut last = 0usize;
                            for pos in finder.find_iter(chunk) {
                                scratch.extend_from_slice(&chunk[last..pos]);
                                scratch.extend_from_slice(rep);
                                last = pos + pat.len();
                            }
                            let wr = if last == 0 {
                                out.write_all(chunk)
                            } else {
                                scratch.extend_from_slice(&chunk[last..]);
                                out.write_all(&scratch)
                            };
                            if let Err(e) = wr {
                                return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                            }
                            if eof && cut == valid {
                                unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                            }
                            if cut < valid {
                                line_buf.copy_within(cut..valid, 0);
                            }
                            valid -= cut;
                        }
                        continue;
                    }
                    if let Some(ref mode) = direct_mode {
                        if line_buf.len() < 256 * 1024 {
                            line_buf.resize(256 * 1024, 0);
                        }
                        let mut valid = 0usize;
                        let mut eof = false;
                        let line_simple = |sb: &[u8], rep: &[u8], dst: &mut Vec<u8>| {
                            let is_utf8 = sb.is_ascii() || std::str::from_utf8(sb).is_ok();
                            let re = if is_utf8 { &fast.utf8 } else { fast.pick(sb) };
                            let Some(first_m) = re.find(sb) else {
                                dst.extend_from_slice(sb);
                                return;
                            };
                            let mut m = first_m;
                            let mut write_pos = 0usize;
                            let mut prev_match_end = 0usize;
                            let mut prev_nonempty = false;
                            loop {
                                let ms = m.start();
                                let me = m.end();
                                let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                if !skip_empty {
                                    dst.extend_from_slice(&sb[write_pos..ms]);
                                    dst.extend_from_slice(rep);
                                    prev_nonempty = me > ms;
                                    prev_match_end = me;
                                    write_pos = me;
                                    if !sc.global {
                                        break;
                                    }
                                }
                                let next_pos = if ms == me {
                                    match advance_after_empty(sb, me, is_utf8) {
                                        Some(np) => np,
                                        None => break,
                                    }
                                } else {
                                    me
                                };
                                if next_pos > sb.len() {
                                    break;
                                }
                                match re.find_at(sb, next_pos) {
                                    Some(nm) => m = nm,
                                    None => break,
                                }
                            }
                            dst.extend_from_slice(&sb[write_pos..]);
                        };
                        while !eof || valid > 0 {
                            while !eof && valid < line_buf.len() {
                                match raw_rd.read(&mut line_buf[valid..]) {
                                    Ok(0) => eof = true,
                                    Ok(n) => valid += n,
                                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                    Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                                }
                            }
                            if valid == 0 {
                                break;
                            }
                            let cut = if eof {
                                valid
                            } else if let Some(nl) = memchr::memrchr(b'\n', &line_buf[..valid]) {
                                nl + 1
                            } else {
                                0
                            };
                            if cut == 0 {
                                line_buf.resize(line_buf.len() * 2, 0);
                                continue;
                            }
                            let chunk = &line_buf[..cut];
                            match mode {
                                DirectMode::LitFirst(finder, pat, rep) => {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    let mut search_pos = 0usize;
                                    while search_pos < chunk.len() {
                                        let Some(rel) = finder.find(&chunk[search_pos..]) else { break };
                                        let ms = search_pos + rel;
                                        let me = ms + pat.len();
                                        scratch.extend_from_slice(&chunk[write_pos..ms]);
                                        scratch.extend_from_slice(rep);
                                        write_pos = me;
                                        search_pos = match memchr::memchr(b'\n', &chunk[me..]) {
                                            Some(r) => me + r + 1,
                                            None => break,
                                        };
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::LitIcase(pat, lo0, hi0, rep) if chunk.is_ascii() => {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let plen = pat.len();
                                    let mut write_pos = 0usize;
                                    let mut search_pos = 0usize;
                                    while search_pos + plen <= chunk.len() {
                                        let hit = if lo0 == hi0 {
                                            memchr::memchr(*lo0, &chunk[search_pos..chunk.len() - plen + 1])
                                        } else {
                                            memchr::memchr2(*lo0, *hi0, &chunk[search_pos..chunk.len() - plen + 1])
                                        };
                                        let Some(rel) = hit else { break };
                                        let ms = search_pos + rel;
                                        if plen == 1 || chunk[ms + 1..ms + plen].eq_ignore_ascii_case(&pat[1..]) {
                                            scratch.extend_from_slice(&chunk[write_pos..ms]);
                                            scratch.extend_from_slice(rep);
                                            let me = ms + plen;
                                            write_pos = me;
                                            if sc.global {
                                                search_pos = me;
                                            } else {
                                                search_pos = match memchr::memchr(b'\n', &chunk[me..]) {
                                                    Some(r) => me + r + 1,
                                                    None => break,
                                                };
                                            }
                                        } else {
                                            search_pos = ms + 1;
                                        }
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::LitIcase(_, _, _, rep) => {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut pos = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        line_simple(&chunk[pos..nl], rep, &mut scratch);
                                        scratch.push(b'\n');
                                        pos = nl + 1;
                                    }
                                    if pos < chunk.len() {
                                        line_simple(&chunk[pos..], rep, &mut scratch);
                                        unterminated_out = true;
                                    }
                                    if let Err(e) = out.write_all(&scratch) {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                }
                                DirectMode::ChunkAsciiClassPlus(ref lut, rep)
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    let mut i = 0usize;
                                    let len = chunk.len();
                                    if sc.global {
                                        while i < len {
                                            if lut[chunk[i] as usize] {
                                                let ms = i;
                                                i += 1;
                                                while i < len && lut[chunk[i] as usize] {
                                                    i += 1;
                                                }
                                                scratch.extend_from_slice(&chunk[write_pos..ms]);
                                                scratch.extend_from_slice(rep);
                                                write_pos = i;
                                            } else {
                                                i += 1;
                                            }
                                        }
                                    } else {
                                        while i < len {
                                            if lut[chunk[i] as usize] {
                                                let ms = i;
                                                i += 1;
                                                while i < len && lut[chunk[i] as usize] {
                                                    i += 1;
                                                }
                                                scratch.extend_from_slice(&chunk[write_pos..ms]);
                                                scratch.extend_from_slice(rep);
                                                write_pos = i;
                                                i = match memchr::memchr(b'\n', &chunk[i..]) {
                                                    Some(r) => i + r + 1,
                                                    None => break,
                                                };
                                            } else {
                                                i += 1;
                                            }
                                        }
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkSimpleRegex(rep)
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    if sc.global {
                                        for m in fast.utf8.find_iter(chunk) {
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            scratch.extend_from_slice(rep);
                                            write_pos = m.end();
                                        }
                                    } else {
                                        let mut search_pos = 0usize;
                                        while search_pos < chunk.len() {
                                            let Some(m) = fast.utf8.find_at(chunk, search_pos) else { break };
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            scratch.extend_from_slice(rep);
                                            write_pos = m.end();
                                            search_pos = match memchr::memchr(b'\n', &chunk[m.end()..]) {
                                                Some(r) => m.end() + r + 1,
                                                None => break,
                                            };
                                        }
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkPrefixClassCap(finder, pre_len, lut, suf)
                                    if !lut[0x80] || chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_prefix_class_cap_chunk(
                                        chunk, finder, *pre_len, lut, suf, &sc.repl, sc.global, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkTwoClassDelimCap(lut1, mid, lut2)
                                    if (!lut1[0x80] && !lut2[0x80]) || chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_two_class_delim_cap_chunk(
                                        chunk, lut1, *mid, lut2, &sc.repl, sc.global, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkSingleClassCap(lut)
                                    if !lut[0x80] || chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_single_class_cap_chunk(
                                        chunk, lut, &sc.repl, sc.global, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkAnchoredTwoClassDelimRest(lut1, mid, lut2, td, cap_rest)
                                    if (!lut1[0x80] && !lut2[0x80]) || chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_anchored_two_class_delim_rest_chunk(
                                        chunk, lut1, *mid, lut2, *td, *cap_rest, &sc.repl, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkAnchoredThreeClassDelimRest(lut1, d1, lut2, d2, lut3, td, cap_rest)
                                    if (!lut1[0x80] && !lut2[0x80] && !lut3[0x80])
                                        || chunk.is_ascii()
                                        || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_anchored_three_class_delim_rest_chunk(
                                        chunk, lut1, *d1, lut2, *d2, lut3, *td, *cap_rest, &sc.repl, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkThreeClassDelimCap(lut1, d1, lut2, d2, lut3)
                                    if (!lut1[0x80] && !lut2[0x80] && !lut3[0x80])
                                        || chunk.is_ascii()
                                        || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    let changed = subst_three_class_delim_cap_chunk(
                                        chunk, lut1, *d1, lut2, *d2, lut3, &sc.repl, sc.global, &mut scratch,
                                    );
                                    let wr = if changed { out.write_all(&scratch) } else { out.write_all(chunk) };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkFixedCapRegex(pre, suf)
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    if sc.global {
                                        for m in fast.utf8.find_iter(chunk) {
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            push_repl_fixed_cap(&sc.repl, chunk, m.start(), m.end(), *pre, *suf, &mut scratch);
                                            write_pos = m.end();
                                        }
                                    } else {
                                        let mut search_pos = 0usize;
                                        while search_pos < chunk.len() {
                                            let Some(m) = fast.utf8.find_at(chunk, search_pos) else { break };
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            push_repl_fixed_cap(&sc.repl, chunk, m.start(), m.end(), *pre, *suf, &mut scratch);
                                            write_pos = m.end();
                                            search_pos = match memchr::memchr(b'\n', &chunk[m.end()..]) {
                                                Some(r) => m.end() + r + 1,
                                                None => break,
                                            };
                                        }
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkTwoDelimCapRegex(pre, mid, suf)
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    if sc.global {
                                        for m in fast.utf8.find_iter(chunk) {
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            push_repl_two_delim_cap(&sc.repl, chunk, m.start(), m.end(), *pre, *mid, *suf, &mut scratch);
                                            write_pos = m.end();
                                        }
                                    } else {
                                        let mut search_pos = 0usize;
                                        while search_pos < chunk.len() {
                                            let Some(m) = fast.utf8.find_at(chunk, search_pos) else { break };
                                            scratch.extend_from_slice(&chunk[write_pos..m.start()]);
                                            push_repl_two_delim_cap(&sc.repl, chunk, m.start(), m.end(), *pre, *mid, *suf, &mut scratch);
                                            write_pos = m.end();
                                            search_pos = match memchr::memchr(b'\n', &chunk[m.end()..]) {
                                                Some(r) => m.end() + r + 1,
                                                None => break,
                                            };
                                        }
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::ChunkCaptureRegex
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    if unterminated_out {
                                        if let Err(e) = out.write_all(b"\n") {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                        unterminated_out = false;
                                    }
                                    scratch.clear();
                                    let mut write_pos = 0usize;
                                    let mut search_pos = 0usize;
                                    while search_pos < chunk.len() {
                                        let Some(fm) = fast.utf8.find_at(chunk, search_pos) else {
                                            break;
                                        };
                                        let (ms, me) = (fm.start(), fm.end());
                                        let sub = &chunk[ms..me];
                                        scratch.extend_from_slice(&chunk[write_pos..ms]);
                                        if fast.utf8.captures_read(&mut utf8_locs, sub).is_some_and(|cm| cm.start() == 0 && cm.end() == sub.len()) {
                                            push_repl_locs(&sc.repl, &utf8_locs, sub, &mut scratch);
                                        } else if fast.utf8.captures_read_at(&mut utf8_locs, chunk, ms).is_some() {
                                            push_repl_locs(&sc.repl, &utf8_locs, chunk, &mut scratch);
                                        }
                                        write_pos = me;
                                        search_pos = if sc.global {
                                            me
                                        } else {
                                            match memchr::memchr(b'\n', &chunk[me..]) {
                                                Some(r) => me + r + 1,
                                                None => break,
                                            }
                                        };
                                    }
                                    let wr = if write_pos == 0 {
                                        out.write_all(chunk)
                                    } else {
                                        scratch.extend_from_slice(&chunk[write_pos..]);
                                        out.write_all(&scratch)
                                    };
                                    if let Err(e) = wr {
                                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                    }
                                    if eof && cut == valid {
                                        unterminated_out = chunk.last().copied().is_some_and(|b| b != b'\n');
                                    }
                                }
                                DirectMode::AnchorPrefix(rep) => {
                                    scratch.clear();
                                    if unterminated_out {
                                        scratch.push(b'\n');
                                        unterminated_out = false;
                                    }
                                    let mut start = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        scratch.extend_from_slice(rep);
                                        scratch.extend_from_slice(&chunk[start..=nl]);
                                        start = nl + 1;
                                    }
                                    if start < chunk.len() {
                                        scratch.extend_from_slice(rep);
                                        scratch.extend_from_slice(&chunk[start..]);
                                        unterminated_out = true;
                                    }
                                    if !scratch.is_empty() {
                                        if let Err(e) = out.write_all(&scratch) {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                    }
                                }
                                DirectMode::AnchorSuffix(rep) => {
                                    scratch.clear();
                                    if unterminated_out {
                                        scratch.push(b'\n');
                                        unterminated_out = false;
                                    }
                                    let mut start = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        scratch.extend_from_slice(&chunk[start..nl]);
                                        scratch.extend_from_slice(rep);
                                        scratch.push(b'\n');
                                        start = nl + 1;
                                    }
                                    if start < chunk.len() {
                                        scratch.extend_from_slice(&chunk[start..]);
                                        scratch.extend_from_slice(rep);
                                        unterminated_out = true;
                                    }
                                    if !scratch.is_empty() {
                                        if let Err(e) = out.write_all(&scratch) {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                    }
                                }
                                DirectMode::LineSimpleRegex(rep)
                                | DirectMode::ChunkSimpleRegex(rep)
                                | DirectMode::ChunkAsciiClassPlus(_, rep) => {
                                    scratch.clear();
                                    if unterminated_out {
                                        scratch.push(b'\n');
                                        unterminated_out = false;
                                    }
                                    let mut start = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        line_simple(&chunk[start..nl], rep, &mut scratch);
                                        scratch.push(b'\n');
                                        start = nl + 1;
                                    }
                                    if start < chunk.len() {
                                        line_simple(&chunk[start..], rep, &mut scratch);
                                        unterminated_out = true;
                                    }
                                    if !scratch.is_empty() {
                                        if let Err(e) = out.write_all(&scratch) {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                    }
                                }
                                DirectMode::AnchorDelimCap(spec)
                                    if chunk.is_ascii() || std::str::from_utf8(chunk).is_ok() =>
                                {
                                    scratch.clear();
                                    if unterminated_out {
                                        scratch.push(b'\n');
                                        unterminated_out = false;
                                    }
                                    let emit_line = |line: &[u8], dst: &mut Vec<u8>| {
                                        let mut groups = [(0usize, 0usize); 7];
                                        let mut gi = 1usize;
                                        let mut pos = 0usize;
                                        for &(d, plus, cap) in &spec.segs {
                                            let Some(rel) = memchr::memchr(d, &line[pos..]) else {
                                                dst.extend_from_slice(line);
                                                return;
                                            };
                                            if plus && rel == 0 {
                                                dst.extend_from_slice(line);
                                                return;
                                            }
                                            if cap {
                                                groups[gi] = (pos, pos + rel);
                                                gi += 1;
                                            }
                                            pos += rel + 1;
                                        }
                                        let match_end = if let Some((d, plus, cap)) = spec.end_seg {
                                            let tail = &line[pos..];
                                            if (plus && tail.is_empty()) || memchr::memchr(d, tail).is_some() {
                                                dst.extend_from_slice(line);
                                                return;
                                            }
                                            if cap {
                                                groups[gi] = (pos, line.len());
                                            }
                                            line.len()
                                        } else {
                                            match spec.tail_kind {
                                                0 => pos,
                                                1 => line.len(),
                                                2 => {
                                                    if pos >= line.len() {
                                                        dst.extend_from_slice(line);
                                                        return;
                                                    }
                                                    line.len()
                                                }
                                                _ => {
                                                    if pos != line.len() {
                                                        dst.extend_from_slice(line);
                                                        return;
                                                    }
                                                    pos
                                                }
                                            }
                                        };
                                        groups[0] = (0, match_end);
                                        for r in &sc.repl {
                                            match r {
                                                SubstRepl::Lit(lit) => dst.extend_from_slice(lit),
                                                SubstRepl::Group(g) => {
                                                    let (s, e) = groups[*g];
                                                    dst.extend_from_slice(&line[s..e]);
                                                }
                                                SubstRepl::Case(_) => {}
                                            }
                                        }
                                        if match_end < line.len() {
                                            dst.extend_from_slice(&line[match_end..]);
                                        }
                                    };
                                    let mut start = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        emit_line(&chunk[start..nl], &mut scratch);
                                        scratch.push(b'\n');
                                        start = nl + 1;
                                    }
                                    if start < chunk.len() {
                                        emit_line(&chunk[start..], &mut scratch);
                                        unterminated_out = true;
                                    }
                                    if !scratch.is_empty() {
                                        if let Err(e) = out.write_all(&scratch) {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                    }
                                }
                                DirectMode::LineCaptureRegex
                                | DirectMode::AnchorDelimCap(_)
                                | DirectMode::ChunkCaptureRegex
                                | DirectMode::ChunkPrefixClassCap(_, _, _, _)
                                | DirectMode::ChunkSingleClassCap(_)
                                | DirectMode::ChunkTwoClassDelimCap(_, _, _)
                                | DirectMode::ChunkAnchoredTwoClassDelimRest(_, _, _, _, _)
                                | DirectMode::ChunkAnchoredThreeClassDelimRest(_, _, _, _, _, _, _)
                                | DirectMode::ChunkThreeClassDelimCap(_, _, _, _, _)
                                | DirectMode::ChunkFixedCapRegex(_, _)
                                | DirectMode::ChunkTwoDelimCapRegex(_, _, _) => {
                                    scratch.clear();
                                    if unterminated_out {
                                        scratch.push(b'\n');
                                        unterminated_out = false;
                                    }
                                    let mut line_cap = |sb: &[u8], dst: &mut Vec<u8>| {
                                        let is_utf8 = sb.is_ascii() || std::str::from_utf8(sb).is_ok();
                                        let (re, locs) = if is_utf8 {
                                            (&fast.utf8, &mut utf8_locs)
                                        } else {
                                            let r = fast.pick(sb);
                                            let l = raw_locs.get_or_insert_with(|| r.capture_locations());
                                            (r, l)
                                        };
                                        let Some(first_m) = re.captures_read(locs, sb) else {
                                            dst.extend_from_slice(sb);
                                            return;
                                        };
                                        let mut m = first_m;
                                        let mut write_pos = 0usize;
                                        let mut prev_match_end = 0usize;
                                        let mut prev_nonempty = false;
                                        loop {
                                            let ms = m.start();
                                            let me = m.end();
                                            let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                            if !skip_empty {
                                                dst.extend_from_slice(&sb[write_pos..ms]);
                                                push_repl_locs(&sc.repl, locs, sb, dst);
                                                prev_nonempty = me > ms;
                                                prev_match_end = me;
                                                write_pos = me;
                                                if !sc.global {
                                                    break;
                                                }
                                            }
                                            let next_pos = if ms == me {
                                                match advance_after_empty(sb, me, is_utf8) {
                                                    Some(np) => np,
                                                    None => break,
                                                }
                                            } else {
                                                me
                                            };
                                            if next_pos > sb.len() {
                                                break;
                                            }
                                            match re.captures_read_at(locs, sb, next_pos) {
                                                Some(nm) => m = nm,
                                                None => break,
                                            }
                                        }
                                        dst.extend_from_slice(&sb[write_pos..]);
                                    };
                                    let mut start = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', chunk) {
                                        line_cap(&chunk[start..nl], &mut scratch);
                                        scratch.push(b'\n');
                                        start = nl + 1;
                                    }
                                    if start < chunk.len() {
                                        line_cap(&chunk[start..], &mut scratch);
                                        unterminated_out = true;
                                    }
                                    if !scratch.is_empty() {
                                        if let Err(e) = out.write_all(&scratch) {
                                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                        }
                                    }
                                }
                            }
                            if cut < valid {
                                line_buf.copy_within(cut..valid, 0);
                            }
                            valid -= cut;
                        }
                        continue;
                    }
                    let mut rd = BufReader::with_capacity(64 * 1024, raw_rd);
                    loop {
                        line_buf.clear();
                        match rd.read_until(b'\n', &mut line_buf) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                        }
                        let had_nl = line_buf.last() == Some(&b'\n');
                        if had_nl {
                            line_buf.pop();
                        }
                        let sb = line_buf.as_slice();
                        let is_utf8 = sb.is_ascii() || std::str::from_utf8(sb).is_ok();
                        let (re, locs) = if is_utf8 {
                            (&fast.utf8, &mut utf8_locs)
                        } else {
                            let r = fast.pick(sb);
                            let l = raw_locs.get_or_insert_with(|| r.capture_locations());
                            (r, l)
                        };
                        let Some(first_m) = re.captures_read(locs, sb) else {
                            if !quiet {
                                let res = (|| -> std::io::Result<()> {
                                    if unterminated_out {
                                        out.write_all(b"\n")?;
                                        unterminated_out = false;
                                    }
                                    out.write_all(sb)?;
                                    if had_nl {
                                        out.write_all(b"\n")?;
                                    } else {
                                        unterminated_out = true;
                                    }
                                    Ok(())
                                })();
                                if let Err(e) = res {
                                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                }
                            }
                            continue;
                        };
                        if direct_stream {
                            let res: std::io::Result<()> = (|| {
                                if unterminated_out {
                                    out.write_all(b"\n")?;
                                    unterminated_out = false;
                                }
                                let mut m = first_m;
                                let mut write_pos = 0usize;
                                let mut prev_match_end = 0usize;
                                let mut prev_nonempty = false;
                                loop {
                                    let ms = m.start();
                                    let me = m.end();
                                    let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                    if !skip_empty {
                                        if ms > write_pos {
                                            out.write_all(&sb[write_pos..ms])?;
                                        }
                                        write_repl_locs(&sc.repl, locs, sb, out)?;
                                        prev_nonempty = me > ms;
                                        prev_match_end = me;
                                        write_pos = me;
                                        if !sc.global {
                                            break;
                                        }
                                    }
                                    let next_pos = if ms == me {
                                        match advance_after_empty(sb, me, is_utf8) {
                                            Some(np) => np,
                                            None => break,
                                        }
                                    } else {
                                        me
                                    };
                                    if next_pos > sb.len() {
                                        break;
                                    }
                                    match re.captures_read_at(locs, sb, next_pos) {
                                        Some(nm) => m = nm,
                                        None => break,
                                    }
                                }
                                if write_pos < sb.len() {
                                    out.write_all(&sb[write_pos..])?;
                                }
                                if had_nl {
                                    out.write_all(b"\n")?;
                                } else {
                                    unterminated_out = true;
                                }
                                Ok(())
                            })();
                            if let Err(e) = res {
                                return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                            }
                        } else {
                            scratch.clear();
                            let mut m = first_m;
                            let mut write_pos = 0usize;
                            let mut prev_match_end = 0usize;
                            let mut idx = 0usize;
                            let mut did = false;
                            let mut prev_nonempty = false;
                            loop {
                                let ms = m.start();
                                let me = m.end();
                                let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                if !skip_empty {
                                    idx += 1;
                                    prev_nonempty = me > ms;
                                    prev_match_end = me;
                                    if idx == want_nth || (sc.global && idx >= want_nth) {
                                        did = true;
                                        scratch.extend_from_slice(&sb[write_pos..ms]);
                                        let _ = write_repl_locs(&sc.repl, locs, sb, &mut scratch);
                                        write_pos = me;
                                        if !sc.global {
                                            break;
                                        }
                                    }
                                }
                                let next_pos = if ms == me {
                                    match advance_after_empty(sb, me, is_utf8) {
                                        Some(np) => np,
                                        None => break,
                                    }
                                } else {
                                    me
                                };
                                if next_pos > sb.len() {
                                    break;
                                }
                                match re.captures_read_at(locs, sb, next_pos) {
                                    Some(nm) => m = nm,
                                    None => break,
                                }
                            }
                            let final_bytes = if did {
                                scratch.extend_from_slice(&sb[write_pos..]);
                                scratch.as_slice()
                            } else {
                                sb
                            };
                            if did && sc.print {
                                let res = (|| -> std::io::Result<()> {
                                    if unterminated_out {
                                        out.write_all(b"\n")?;
                                        unterminated_out = false;
                                    }
                                    out.write_all(final_bytes)?;
                                    if had_nl {
                                        out.write_all(b"\n")?;
                                    } else {
                                        unterminated_out = true;
                                    }
                                    Ok(())
                                })();
                                if let Err(e) = res {
                                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                }
                            }
                            if !quiet {
                                let res = (|| -> std::io::Result<()> {
                                    if unterminated_out {
                                        out.write_all(b"\n")?;
                                        unterminated_out = false;
                                    }
                                    out.write_all(final_bytes)?;
                                    if had_nl {
                                        out.write_all(b"\n")?;
                                    } else {
                                        unterminated_out = true;
                                    }
                                    Ok(())
                                })();
                                if let Err(e) = res {
                                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                                }
                            }
                        }
                    }
                }
                return Some(match out.flush() {
                    Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
                    Err(e) if is_broken_pipe(&e) => Ok(141),
                    Err(e) => Err(e.to_string()),
                });
            }
        }
    }

    // Whole-chunk 256 KiB ping-pong pipeline for chained unconditional `s/.../.../` commands
    // (literal `/g` or first, ASCII `[...]+`, chunk-safe simple regex, and single fixed-capture
    // regex such as `sed -E -e 's/cat_([0-9]+)/C\1/' -e 's/TAG_([0-9]+)/T\1/'`).
    // Cuts strictly on `\n` (or EOF) and requires replacements to contain no `\n` so line
    // boundaries stay invariant across all steps.
    enum MultiChunkStep<'a> {
        LitGlobal(memchr::memmem::Finder<'a>, &'a [u8], &'a [u8]),
        LitFirst(memchr::memmem::Finder<'a>, &'a [u8], &'a [u8]),
        AsciiClassPlus(Box<[bool; 256]>, &'a [u8], bool),
        PrefixClassCap(memchr::memmem::Finder<'a>, usize, Box<[bool; 256]>, &'a [u8], &'a [SubstRepl], bool),
        TwoClassDelimCap(Box<[bool; 256]>, u8, Box<[bool; 256]>, &'a [SubstRepl], bool),
        SimpleRe(&'a FastRegex, &'a [u8], bool),
        FixedCap(&'a FastRegex, &'a [SubstRepl], usize, usize, bool),
    }
    let multi_steps: Option<(Vec<MultiChunkStep<'_>>, bool)> = if !quiet {
        let mut steps = Vec::with_capacity(cmds.len());
        let mut has_re = false;
        let mut ok = true;
        for c in cmds {
            if let Action::Subst(sc) = &c.action {
                let fast = match sc.re.as_ref().unwrap() {
                    SedRegex::Fast(f) => f,
                    _ => unreachable!(),
                };
                if !sc.print && sc.nth <= 1 {
                    if let Some(rep) = sc.simple_repl.as_deref().filter(|r| !r.contains(&b'\n')) {
                        if is_plain_lit_pat(fast) {
                            let f = memchr::memmem::Finder::new(fast.raw_pat.as_bytes());
                            if sc.global {
                                steps.push(MultiChunkStep::LitGlobal(f, fast.raw_pat.as_bytes(), rep));
                            } else {
                                steps.push(MultiChunkStep::LitFirst(f, fast.raw_pat.as_bytes(), rep));
                            }
                            continue;
                        }
                        if is_re_chunk_safe(fast) {
                            if let Some(mut lut) = parse_sed_ascii_class_plus(&fast.raw_pat, fast.icase) {
                                lut[b'\n' as usize] = false;
                                steps.push(MultiChunkStep::AsciiClassPlus(lut, rep, sc.global));
                            } else {
                                has_re = true;
                                steps.push(MultiChunkStep::SimpleRe(fast, rep, sc.global));
                            }
                            continue;
                        }
                    } else if is_re_chunk_safe(fast)
                        && !sc.repl.iter().any(|p| matches!(p, SubstRepl::Lit(b) if b.contains(&b'\n')))
                    {
                        if let Some((pre, lut, suf)) = parse_sed_prefix_class_cap(fast, &sc.repl) {
                            if lut[0x80] {
                                has_re = true;
                            }
                            steps.push(MultiChunkStep::PrefixClassCap(
                                memchr::memmem::Finder::new(pre),
                                pre.len(),
                                lut,
                                suf,
                                &sc.repl,
                                sc.global,
                            ));
                            continue;
                        }
                        if let Some((lut1, mid, lut2)) = parse_sed_two_class_delim_cap(fast, &sc.repl) {
                            if !lut1[0x80] && !lut2[0x80] {
                                steps.push(MultiChunkStep::TwoClassDelimCap(
                                    lut1,
                                    mid,
                                    lut2,
                                    &sc.repl,
                                    sc.global,
                                ));
                                continue;
                            }
                        }
                        if let Some((pre, suf)) = single_fixed_capture_offsets(fast, &sc.repl) {
                            has_re = true;
                            steps.push(MultiChunkStep::FixedCap(fast, &sc.repl, pre, suf, sc.global));
                            continue;
                        }
                    }
                }
            }
            ok = false;
            break;
        }
        if ok { Some((steps, has_re)) } else { None }
    } else {
        None
    };

    if let Some((ref steps, has_re)) = multi_steps {
        if line_buf.len() < 256 * 1024 {
            line_buf.resize(256 * 1024, 0);
        }
        let mut buf_a: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut buf_b: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut unterminated_out = false;
        #[derive(Clone, Copy)]
        enum ChunkBuf { In, A, B }

        for entry in files {
            let mut raw_rd: File = match entry {
                None => match stdin.take() {
                    Some(f) => f,
                    None => continue,
                },
                Some(p) => match sed_open_file(p) {
                    Ok(f) => f,
                    Err((true, msg)) => {
                        let _ = out.flush();
                        return Some(Err(msg));
                    }
                    Err((false, msg)) => {
                        if abort_on_read_err {
                            return Some(Err(msg));
                        }
                        io.errf(format_args!("sed: {}\n", msg));
                        had_read_err = true;
                        continue;
                    }
                },
            };
            let mut valid = 0usize;
            let mut eof = false;
            while !eof || valid > 0 {
                while !eof && valid < line_buf.len() {
                    match raw_rd.read(&mut line_buf[valid..]) {
                        Ok(0) => eof = true,
                        Ok(n) => valid += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                    }
                }
                if valid == 0 {
                    break;
                }
                let cut = if eof {
                    valid
                } else if let Some(nl) = memchr::memrchr(b'\n', &line_buf[..valid]) {
                    nl + 1
                } else {
                    0
                };
                if cut == 0 {
                    line_buf.resize(line_buf.len() * 2, 0);
                    continue;
                }
                if unterminated_out {
                    if let Err(e) = out.write_all(b"\n") {
                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                    }
                    unterminated_out = false;
                }
                let mut cur_buf = ChunkBuf::In;
                let mut cur_utf8 = !has_re || line_buf[..cut].is_ascii() || std::str::from_utf8(&line_buf[..cut]).is_ok();
                for step in steps {
                    let (src, dst, next_buf): (&[u8], &mut Vec<u8>, ChunkBuf) = match cur_buf {
                        ChunkBuf::In => (&line_buf[..cut], &mut buf_a, ChunkBuf::A),
                        ChunkBuf::A => (&buf_a, &mut buf_b, ChunkBuf::B),
                        ChunkBuf::B => (&buf_b, &mut buf_a, ChunkBuf::A),
                    };
                    let mut changed = false;
                    match step {
                        MultiChunkStep::LitGlobal(finder, pat_b, rep) => {
                            if let Some(first) = finder.find(src) {
                                dst.clear();
                                dst.extend_from_slice(&src[..first]);
                                dst.extend_from_slice(rep);
                                let base = first + pat_b.len();
                                let mut last = base;
                                for rel in finder.find_iter(&src[base..]) {
                                    let pos = base + rel;
                                    dst.extend_from_slice(&src[last..pos]);
                                    dst.extend_from_slice(rep);
                                    last = pos + pat_b.len();
                                }
                                dst.extend_from_slice(&src[last..]);
                                changed = true;
                            }
                        }
                        MultiChunkStep::LitFirst(finder, pat_b, rep) => {
                            let mut write_pos = 0usize;
                            let mut search_pos = 0usize;
                            while search_pos < src.len() {
                                let Some(rel) = finder.find(&src[search_pos..]) else { break };
                                let pos = search_pos + rel;
                                if !changed {
                                    dst.clear();
                                    changed = true;
                                }
                                dst.extend_from_slice(&src[write_pos..pos]);
                                dst.extend_from_slice(rep);
                                write_pos = pos + pat_b.len();
                                search_pos = match memchr::memchr(b'\n', &src[write_pos..]) {
                                    Some(r) => write_pos + r + 1,
                                    None => break,
                                };
                            }
                            if changed {
                                dst.extend_from_slice(&src[write_pos..]);
                            }
                        }
                        MultiChunkStep::AsciiClassPlus(lut, rep, global) => {
                            let mut write_pos = 0usize;
                            let mut i = 0usize;
                            while i < src.len() {
                                while i < src.len() && !lut[src[i] as usize] {
                                    i += 1;
                                }
                                if i >= src.len() {
                                    break;
                                }
                                let ms = i;
                                i += 1;
                                while i < src.len() && lut[src[i] as usize] {
                                    i += 1;
                                }
                                if !changed {
                                    dst.clear();
                                    changed = true;
                                }
                                dst.extend_from_slice(&src[write_pos..ms]);
                                dst.extend_from_slice(rep);
                                write_pos = i;
                                if !*global {
                                    match memchr::memchr(b'\n', &src[i..]) {
                                        Some(r) => i += r + 1,
                                        None => break,
                                    }
                                }
                            }
                            if changed {
                                dst.extend_from_slice(&src[write_pos..]);
                            }
                        }
                        MultiChunkStep::PrefixClassCap(finder, pre_len, lut, suf, repl, global) => {
                            changed = subst_prefix_class_cap_chunk(
                                src, finder, *pre_len, lut, suf, repl, *global, dst,
                            );
                        }
                        MultiChunkStep::TwoClassDelimCap(lut1, mid, lut2, repl, global) => {
                            changed = subst_two_class_delim_cap_chunk(
                                src, lut1, *mid, lut2, repl, *global, dst,
                            );
                        }
                        MultiChunkStep::SimpleRe(fast, rep, global) => {
                            if cur_utf8 {
                                let mut write_pos = 0usize;
                                let mut search_pos = 0usize;
                                while search_pos < src.len() {
                                    let Some(m) = fast.utf8.find_at(src, search_pos) else { break };
                                    if !changed {
                                        dst.clear();
                                        changed = true;
                                    }
                                    dst.extend_from_slice(&src[write_pos..m.start()]);
                                    dst.extend_from_slice(rep);
                                    write_pos = m.end();
                                    search_pos = if *global {
                                        m.end()
                                    } else {
                                        match memchr::memchr(b'\n', &src[m.end()..]) {
                                            Some(r) => m.end() + r + 1,
                                            None => break,
                                        }
                                    };
                                }
                                if changed {
                                    dst.extend_from_slice(&src[write_pos..]);
                                }
                            } else {
                                dst.clear();
                                let mut start = 0usize;
                                while start < src.len() {
                                    let (line, has_nl, next_start) = match memchr::memchr(b'\n', &src[start..]) {
                                        Some(r) => (&src[start..start + r], true, start + r + 1),
                                        None => (&src[start..], false, src.len()),
                                    };
                                    let re = fast.pick(line);
                                    let mut lp = 0usize;
                                    let mut sp = 0usize;
                                    while sp <= line.len() {
                                        let Some(m) = re.find_at(line, sp) else { break };
                                        dst.extend_from_slice(&line[lp..m.start()]);
                                        dst.extend_from_slice(rep);
                                        lp = m.end();
                                        if !*global {
                                            break;
                                        }
                                        sp = m.end();
                                    }
                                    dst.extend_from_slice(&line[lp..]);
                                    if has_nl {
                                        dst.push(b'\n');
                                    }
                                    start = next_start;
                                }
                                changed = true;
                            }
                        }
                        MultiChunkStep::FixedCap(fast, repl, pre, suf, global) => {
                            if cur_utf8 {
                                let mut write_pos = 0usize;
                                let mut search_pos = 0usize;
                                while search_pos < src.len() {
                                    let Some(m) = fast.utf8.find_at(src, search_pos) else { break };
                                    if !changed {
                                        dst.clear();
                                        changed = true;
                                    }
                                    dst.extend_from_slice(&src[write_pos..m.start()]);
                                    push_repl_fixed_cap(repl, src, m.start(), m.end(), *pre, *suf, dst);
                                    write_pos = m.end();
                                    search_pos = if *global {
                                        m.end()
                                    } else {
                                        match memchr::memchr(b'\n', &src[m.end()..]) {
                                            Some(r) => m.end() + r + 1,
                                            None => break,
                                        }
                                    };
                                }
                                if changed {
                                    dst.extend_from_slice(&src[write_pos..]);
                                }
                            } else {
                                dst.clear();
                                let mut start = 0usize;
                                while start < src.len() {
                                    let (line, has_nl, next_start) = match memchr::memchr(b'\n', &src[start..]) {
                                        Some(r) => (&src[start..start + r], true, start + r + 1),
                                        None => (&src[start..], false, src.len()),
                                    };
                                    let re = fast.pick(line);
                                    let mut lp = 0usize;
                                    let mut sp = 0usize;
                                    while sp <= line.len() {
                                        let Some(m) = re.find_at(line, sp) else { break };
                                        dst.extend_from_slice(&line[lp..m.start()]);
                                        push_repl_fixed_cap(repl, line, m.start(), m.end(), *pre, *suf, dst);
                                        lp = m.end();
                                        if !*global {
                                            break;
                                        }
                                        sp = m.end();
                                    }
                                    dst.extend_from_slice(&line[lp..]);
                                    if has_nl {
                                        dst.push(b'\n');
                                    }
                                    start = next_start;
                                }
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        cur_buf = next_buf;
                        if has_re && cur_utf8 {
                            let check_slice = match cur_buf {
                                ChunkBuf::In => &line_buf[..cut],
                                ChunkBuf::A => &buf_a,
                                ChunkBuf::B => &buf_b,
                            };
                            cur_utf8 = check_slice.is_ascii() || std::str::from_utf8(check_slice).is_ok();
                        }
                    }
                }
                let final_chunk: &[u8] = match cur_buf {
                    ChunkBuf::In => &line_buf[..cut],
                    ChunkBuf::A => &buf_a,
                    ChunkBuf::B => &buf_b,
                };
                if let Err(e) = out.write_all(final_chunk) {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
                if eof && cut == valid {
                    unterminated_out = line_buf[..cut].last().copied().is_some_and(|b| b != b'\n');
                }
                if cut < valid {
                    line_buf.copy_within(cut..valid, 0);
                }
                valid -= cut;
            }
        }
        return Some(match out.flush() {
            Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
            Err(e) if is_broken_pipe(&e) => Ok(141),
            Err(e) => Err(e.to_string()),
        });
    }

    // Zero-allocation line-by-line ping-pong fast path for multi-command `s/.../.../` scripts
    // (covers regexes, `-n`, `p`, `nth`, `!global`, `\1`/`&`, and `\u`/`\U`/`\l`/`\L`/`\E`).
    {
        struct MultiStep<'a> {
            sc: &'a SubstCmd,
            fast: &'a FastRegex,
            lit: Option<(memchr::memmem::Finder<'a>, &'a [u8])>,
            fixed_cap: Option<(usize, usize)>,
            utf8_locs: CaptureLocations,
            raw_locs: Option<CaptureLocations>,
        }
        let mut steps: Vec<MultiStep<'_>> = Vec::with_capacity(cmds.len());
        for c in cmds {
            if let Action::Subst(sc) = &c.action {
                let fast = match sc.re.as_ref().unwrap() {
                    SedRegex::Fast(f) => f,
                    _ => unreachable!(),
                };
                let lit = if !fast.icase
                    && !fast.raw_pat.is_empty()
                    && !fast.raw_pat.as_bytes().iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b))
                {
                    Some((memchr::memmem::Finder::new(fast.raw_pat.as_bytes()), fast.raw_pat.as_bytes()))
                } else {
                    None
                };
                let fixed_cap = if sc.simple_repl.is_none() {
                    single_fixed_capture_offsets(fast, &sc.repl)
                } else {
                    None
                };
                let utf8_locs = fast.utf8.capture_locations();
                steps.push(MultiStep { sc, fast, lit, fixed_cap, utf8_locs, raw_locs: None });
            }
        }
        #[derive(Clone, Copy)]
        enum LineBuf { In, Pat, Scratch }
        if line_buf.len() < 256 * 1024 {
            line_buf.resize(256 * 1024, 0);
        }
        let mut pat = Vec::with_capacity(4096);
        let mut scratch = Vec::with_capacity(4096);
        let mut out_batch = Vec::with_capacity(68 * 1024);
        let mut unterminated = false;

        for entry in files {
            let mut raw_rd: File = match entry {
                None => match stdin.take() {
                    Some(f) => f,
                    None => continue,
                },
                Some(p) => match sed_open_file(p) {
                    Ok(f) => f,
                    Err((true, msg)) => {
                        if !out_batch.is_empty() {
                            let _ = out.write_all(&out_batch);
                        }
                        let _ = out.flush();
                        return Some(Err(msg));
                    }
                    Err((false, msg)) => {
                        if abort_on_read_err {
                            return Some(Err(msg));
                        }
                        io.errf(format_args!("sed: {}\n", msg));
                        had_read_err = true;
                        continue;
                    }
                },
            };
            let mut valid = 0usize;
            let mut eof = false;
            while !eof || valid > 0 {
                while !eof && valid < line_buf.len() {
                    match raw_rd.read(&mut line_buf[valid..]) {
                        Ok(0) => eof = true,
                        Ok(n) => valid += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                    }
                }
                if valid == 0 {
                    break;
                }
                let cut = if eof {
                    valid
                } else if let Some(nl) = memchr::memrchr(b'\n', &line_buf[..valid]) {
                    nl + 1
                } else {
                    0
                };
                if cut == 0 {
                    line_buf.resize(line_buf.len() * 2, 0);
                    continue;
                }
                let chunk = &line_buf[..cut];
                let mut lstart = 0usize;
                while lstart < chunk.len() {
                    let (raw_line, had_nl, next_lstart) = match memchr::memchr(b'\n', &chunk[lstart..]) {
                        Some(rel) => (&chunk[lstart..lstart + rel], true, lstart + rel + 1),
                        None => (&chunk[lstart..], false, chunk.len()),
                    };
                    lstart = next_lstart;
                    let mut cur_buf = LineBuf::In;
                    for step in &mut steps {
                        let (src, dst, next_buf): (&[u8], &mut Vec<u8>, LineBuf) = match cur_buf {
                            LineBuf::In => (raw_line, &mut pat, LineBuf::Pat),
                            LineBuf::Pat => (pat.as_slice(), &mut scratch, LineBuf::Scratch),
                            LineBuf::Scratch => (scratch.as_slice(), &mut pat, LineBuf::Pat),
                        };
                        let sc = step.sc;
                        let want_nth = if sc.nth > 0 { sc.nth } else { 1 };
                        let did = if let (Some((ref finder, pat_b)), Some(rep)) = (&step.lit, sc.simple_repl.as_deref()) {
                            let mut idx = 0usize;
                            let mut write_pos = 0usize;
                            let mut search_pos = 0usize;
                            let mut changed = false;
                            while let Some(rel) = finder.find(&src[search_pos..]) {
                                let ms = search_pos + rel;
                                let me = ms + pat_b.len();
                                idx += 1;
                                if idx == want_nth || (sc.global && idx >= want_nth) {
                                    if !changed {
                                        dst.clear();
                                        changed = true;
                                    }
                                    dst.extend_from_slice(&src[write_pos..ms]);
                                    dst.extend_from_slice(rep);
                                    write_pos = me;
                                    if !sc.global {
                                        break;
                                    }
                                }
                                search_pos = me;
                            }
                            if changed {
                                dst.extend_from_slice(&src[write_pos..]);
                            }
                            changed
                        } else if let Some(rep) = sc.simple_repl.as_deref() {
                            let is_utf8 = src.is_ascii() || std::str::from_utf8(src).is_ok();
                            let re = if is_utf8 { &step.fast.utf8 } else { step.fast.pick(src) };
                            if let Some(first_m) = re.find(src) {
                                let mut m = first_m;
                                let mut write_pos = 0usize;
                                let mut prev_match_end = 0usize;
                                let mut idx = 0usize;
                                let mut changed = false;
                                let mut prev_nonempty = false;
                                loop {
                                    let ms = m.start();
                                    let me = m.end();
                                    let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                    if !skip_empty {
                                        idx += 1;
                                        prev_nonempty = me > ms;
                                        prev_match_end = me;
                                        if idx == want_nth || (sc.global && idx >= want_nth) {
                                            if !changed {
                                                dst.clear();
                                                changed = true;
                                            }
                                            dst.extend_from_slice(&src[write_pos..ms]);
                                            dst.extend_from_slice(rep);
                                            write_pos = me;
                                            if !sc.global {
                                                break;
                                            }
                                        }
                                    }
                                    let next_pos = if ms == me {
                                        match advance_after_empty(src, me, is_utf8) {
                                            Some(np) => np,
                                            None => break,
                                        }
                                    } else {
                                        me
                                    };
                                    if next_pos > src.len() {
                                        break;
                                    }
                                    match re.find_at(src, next_pos) {
                                        Some(nm) => m = nm,
                                        None => break,
                                    }
                                }
                                if changed {
                                    dst.extend_from_slice(&src[write_pos..]);
                                }
                                changed
                            } else {
                                false
                            }
                        } else if let Some((pre, suf)) = step.fixed_cap {
                            let is_utf8 = src.is_ascii() || std::str::from_utf8(src).is_ok();
                            let re = if is_utf8 { &step.fast.utf8 } else { step.fast.pick(src) };
                            if let Some(first_m) = re.find(src) {
                                let mut m = first_m;
                                let mut write_pos = 0usize;
                                let mut prev_match_end = 0usize;
                                let mut idx = 0usize;
                                let mut changed = false;
                                let mut prev_nonempty = false;
                                loop {
                                    let ms = m.start();
                                    let me = m.end();
                                    let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                    if !skip_empty {
                                        idx += 1;
                                        prev_nonempty = me > ms;
                                        prev_match_end = me;
                                        if idx == want_nth || (sc.global && idx >= want_nth) {
                                            if !changed {
                                                dst.clear();
                                                changed = true;
                                            }
                                            dst.extend_from_slice(&src[write_pos..ms]);
                                            push_repl_fixed_cap(&sc.repl, src, ms, me, pre, suf, dst);
                                            write_pos = me;
                                            if !sc.global {
                                                break;
                                            }
                                        }
                                    }
                                    let next_pos = if ms == me {
                                        match advance_after_empty(src, me, is_utf8) {
                                            Some(np) => np,
                                            None => break,
                                        }
                                    } else {
                                        me
                                    };
                                    if next_pos > src.len() {
                                        break;
                                    }
                                    match re.find_at(src, next_pos) {
                                        Some(nm) => m = nm,
                                        None => break,
                                    }
                                }
                                if changed {
                                    dst.extend_from_slice(&src[write_pos..]);
                                }
                                changed
                            } else {
                                false
                            }
                        } else {
                            let is_utf8 = src.is_ascii() || std::str::from_utf8(src).is_ok();
                            let (re, locs) = if is_utf8 {
                                (&step.fast.utf8, &mut step.utf8_locs)
                            } else {
                                let r = step.fast.pick(src);
                                let l = step.raw_locs.get_or_insert_with(|| r.capture_locations());
                                (r, l)
                            };
                            if let Some(first_m) = re.captures_read(locs, src) {
                                let mut m = first_m;
                                let mut write_pos = 0usize;
                                let mut prev_match_end = 0usize;
                                let mut idx = 0usize;
                                let mut changed = false;
                                let mut prev_nonempty = false;
                                loop {
                                    let ms = m.start();
                                    let me = m.end();
                                    let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                                    if !skip_empty {
                                        idx += 1;
                                        prev_nonempty = me > ms;
                                        prev_match_end = me;
                                        if idx == want_nth || (sc.global && idx >= want_nth) {
                                            if !changed {
                                                dst.clear();
                                                changed = true;
                                            }
                                            dst.extend_from_slice(&src[write_pos..ms]);
                                            push_repl_locs(&sc.repl, locs, src, dst);
                                            write_pos = me;
                                            if !sc.global {
                                                break;
                                            }
                                        }
                                    }
                                    let next_pos = if ms == me {
                                        match advance_after_empty(src, me, is_utf8) {
                                            Some(np) => np,
                                            None => break,
                                        }
                                    } else {
                                        me
                                    };
                                    if next_pos > src.len() {
                                        break;
                                    }
                                    match re.captures_read_at(locs, src, next_pos) {
                                        Some(nm) => m = nm,
                                        None => break,
                                    }
                                }
                                if changed {
                                    dst.extend_from_slice(&src[write_pos..]);
                                }
                                changed
                            } else {
                                false
                            }
                        };
                        if did {
                            cur_buf = next_buf;
                            if sc.print {
                                let out_b: &[u8] = match cur_buf {
                                    LineBuf::In => raw_line,
                                    LineBuf::Pat => pat.as_slice(),
                                    LineBuf::Scratch => scratch.as_slice(),
                                };
                                if unterminated {
                                    out_batch.push(b'\n');
                                    unterminated = false;
                                }
                                out_batch.extend_from_slice(out_b);
                                if had_nl {
                                    out_batch.push(b'\n');
                                } else {
                                    unterminated = true;
                                }
                            }
                        }
                    }
                    if !quiet {
                        let out_b: &[u8] = match cur_buf {
                            LineBuf::In => raw_line,
                            LineBuf::Pat => pat.as_slice(),
                            LineBuf::Scratch => scratch.as_slice(),
                        };
                        if unterminated {
                            out_batch.push(b'\n');
                            unterminated = false;
                        }
                        out_batch.extend_from_slice(out_b);
                        if had_nl {
                            out_batch.push(b'\n');
                        } else {
                            unterminated = true;
                        }
                    }
                    if out_batch.len() >= 64 * 1024 {
                        if let Err(e) = out.write_all(&out_batch) {
                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                        }
                        out_batch.clear();
                    }
                }
                if cut < valid {
                    line_buf.copy_within(cut..valid, 0);
                }
                valid -= cut;
            }
        }
        if !out_batch.is_empty() {
            if let Err(e) = out.write_all(&out_batch) {
                return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
            }
        }
        Some(match out.flush() {
            Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
            Err(e) if is_broken_pipe(&e) => Ok(141),
            Err(e) => Err(e.to_string()),
        })
    }
}

/// Fast path for `sed -n 'A,Bp'` / `'Np'` / `'A,+Np'` / `'A,$p'` (single Print command,
/// newline-delimited, no negation). Scans 128 KiB chunks with SIMD `memchr`, writes matching
/// ranges in bulk, and stops reading early after line `end` when reading regular files.
pub(super) fn try_fast_range_print(
    cmds: &[Cmd],
    quiet: bool,
    sep: u8,
    files: &[Option<PathBuf>],
    stdin: Option<File>,
    out: &mut dyn Write,
    io: &Io,
    abort_on_read_err: bool,
) -> Option<Result<i32, String>> {
    if !quiet || sep != b'\n' || !(cmds.len() == 1 || cmds.len() == 2) {
        return None;
    }
    let c = &cmds[0];
    if c.addr.negate || !matches!(c.action, Action::Print) {
        return None;
    }
    let (start_line, end_line) = match (&c.addr.start, &c.addr.end) {
        (Some(Addr::Line(a)), None) if *a >= 1 => (*a, *a),
        (Some(Addr::Line(a)), Some(AddrEnd::Addr(Addr::Line(b)))) if *a >= 1 => (*a, (*b).max(*a)),
        (Some(Addr::Line(a)), Some(AddrEnd::RelLines(n))) if *a >= 1 => (*a, a.saturating_add(*n)),
        (Some(Addr::Line(a)), Some(AddrEnd::Addr(Addr::Last))) if *a >= 1 => (*a, usize::MAX),
        _ => return None,
    };
    // Optional second command: `sed -n 'A,Bp;Cq'` / `sed -n 'A,Bp;CQ'` early-quit after range.
    let quit_spec: Option<(usize, i32)> = if cmds.len() == 2 {
        let q = &cmds[1];
        if q.addr.negate || q.addr.end.is_some() {
            return None;
        }
        let code = match q.action {
            Action::Quit(code, _) => code,
            _ => return None,
        };
        match q.addr.start {
            Some(Addr::Line(ql)) if ql >= end_line => Some((ql, code)),
            _ => return None,
        }
    } else {
        None
    };

    let mut stdin = stdin;
    let mut buf = vec![0u8; 128 * 1024];
    let mut cur_line: usize = 1;
    let mut unterminated_out = false;
    let mut had_read_err = false;
    let mut quit_exit: Option<i32> = None;

    'all_files: for entry in files {
        let (mut rd, is_file): (File, bool) = match entry {
            None => match stdin.take() {
                Some(f) => (f, false),
                None => continue,
            },
            Some(p) => match sed_open_file(p) {
                Ok(f) => (f, true),
                Err((true, msg)) => {
                    let _ = out.flush();
                    return Some(Err(msg));
                }
                Err((false, msg)) => {
                    if abort_on_read_err {
                        return Some(Err(msg));
                    }
                    io.errf(format_args!("sed: {}\n", msg));
                    had_read_err = true;
                    continue;
                }
            },
        };
        if cur_line > end_line && is_file && quit_spec.map_or(true, |(_, qc)| qc == 0) {
            // Regular file after range end: already verified openable; no need to read it.
            continue;
        }
        let mut line_has_bytes = false;
        'read_file: loop {
            let n = match rd.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
            };
            if cur_line > end_line {
                if let Some((qline, qcode)) = quit_spec {
                    if cur_line >= qline {
                        quit_exit = Some(qcode);
                        break 'all_files;
                    }
                    for rel in memchr::memchr_iter(b'\n', &buf[..n]) {
                        cur_line += 1;
                        if cur_line >= qline && (rel + 1 < n || qline < cur_line) {
                            quit_exit = Some(qcode);
                            break 'all_files;
                        }
                    }
                    line_has_bytes = buf[n - 1] != b'\n';
                    continue;
                }
                // Draining stdin to EOF to match GNU sed without `q`.
                continue;
            }
            let mut pos = 0usize;
            if cur_line < start_line {
                for rel in memchr::memchr_iter(b'\n', &buf[..n]) {
                    cur_line += 1;
                    pos = rel + 1;
                    if cur_line == start_line {
                        break;
                    }
                }
                if cur_line < start_line {
                    line_has_bytes = pos < n;
                    continue;
                }
                if pos >= n {
                    line_has_bytes = false;
                    continue;
                }
            }
            // Now cur_line is in start_line..=end_line and pos < n.
            if unterminated_out {
                if let Err(e) = out.write_all(b"\n") {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
                unterminated_out = false;
            }
            let emit_start = pos;
            let mut hit_end = false;
            let mut emit_end = n;
            for rel in memchr::memchr_iter(b'\n', &buf[emit_start..n]) {
                cur_line += 1;
                if cur_line > end_line {
                    emit_end = emit_start + rel + 1;
                    hit_end = true;
                    break;
                }
            }
            if let Err(e) = out.write_all(&buf[emit_start..emit_end]) {
                return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
            }
            if hit_end {
                line_has_bytes = false;
                if let Some((qline, qcode)) = quit_spec {
                    if qline == end_line {
                        quit_exit = Some(qcode);
                        break 'all_files;
                    }
                    if qcode == 0 && is_file && files.len() == 1 {
                        break 'all_files;
                    }
                    if emit_end < n {
                        if cur_line >= qline {
                            quit_exit = Some(qcode);
                            break 'all_files;
                        }
                        for rel in memchr::memchr_iter(b'\n', &buf[emit_end..n]) {
                            cur_line += 1;
                            if cur_line >= qline && emit_end + rel + 1 < n {
                                quit_exit = Some(qcode);
                                break 'all_files;
                            }
                        }
                        line_has_bytes = buf[n - 1] != b'\n';
                    }
                } else if is_file {
                    break 'read_file;
                }
            } else {
                line_has_bytes = buf[n - 1] != b'\n';
            }
        }
        if line_has_bytes {
            if cur_line >= start_line && cur_line <= end_line {
                unterminated_out = true;
            }
            if let Some((qline, qcode)) = quit_spec {
                if cur_line >= qline {
                    quit_exit = Some(qcode);
                    break 'all_files;
                }
            }
            cur_line += 1;
        }
    }

    Some(match out.flush() {
        Ok(()) => Ok(if let Some(qc) = quit_exit {
            qc
        } else if had_read_err {
            2
        } else {
            0
        }),
        Err(e) if is_broken_pipe(&e) => Ok(141),
        Err(e) => Err(e.to_string()),
    })
}

/// Fast SIMD chunk-skipping path for `sed 'A,Bd'`, `sed 'Nd'`, `sed 'A,+Nd'`, `sed 'A,$d'`.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_fast_range_delete(
    cmds: &[Cmd],
    quiet: bool,
    sep: u8,
    files: &[Option<PathBuf>],
    stdin: Option<File>,
    out: &mut dyn Write,
    io: &Io,
    abort_on_read_err: bool,
) -> Option<Result<i32, String>> {
    if quiet || sep != b'\n' || cmds.len() != 1 {
        return None;
    }
    let c = &cmds[0];
    if c.addr.negate || !matches!(c.action, Action::Delete) {
        return None;
    }
    let (start_line, end_line) = match (&c.addr.start, &c.addr.end) {
        (Some(Addr::Line(a)), None) if *a >= 1 => (*a, *a),
        (Some(Addr::Line(a)), Some(AddrEnd::Addr(Addr::Line(b)))) if *a >= 1 => (*a, (*b).max(*a)),
        (Some(Addr::Line(a)), Some(AddrEnd::RelLines(n))) if *a >= 1 => (*a, a.saturating_add(*n)),
        (Some(Addr::Line(a)), Some(AddrEnd::Addr(Addr::Last))) if *a >= 1 => (*a, usize::MAX),
        _ => return None,
    };

    let mut stdin = stdin;
    let mut buf = vec![0u8; 256 * 1024];
    let mut cur_line: usize = 1;
    let mut unterminated_out = false;
    let mut had_read_err = false;

    for entry in files {
        let (mut rd, is_file): (File, bool) = match entry {
            None => match stdin.take() {
                Some(f) => (f, false),
                None => continue,
            },
            Some(p) => match sed_open_file(p) {
                Ok(f) => (f, true),
                Err((true, msg)) => {
                    let _ = out.flush();
                    return Some(Err(msg));
                }
                Err((false, msg)) => {
                    if abort_on_read_err {
                        return Some(Err(msg));
                    }
                    io.errf(format_args!("sed: {}\n", msg));
                    had_read_err = true;
                    continue;
                }
            },
        };
        if end_line == usize::MAX && cur_line >= start_line && is_file {
            continue;
        }
        let mut line_has_bytes = false;
        let mut last_emitted_unterm = false;
        loop {
            let n = match rd.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
            };
            if cur_line > end_line {
                // Past deleted range: copy raw chunks straight to output without scanning newlines.
                if unterminated_out {
                    if let Err(e) = out.write_all(b"\n") {
                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                    }
                    unterminated_out = false;
                }
                if let Err(e) = out.write_all(&buf[..n]) {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
                last_emitted_unterm = buf[n - 1] != b'\n';
                line_has_bytes = last_emitted_unterm;
                continue;
            }
            if end_line == usize::MAX && cur_line >= start_line {
                // Draining stdin for `A,$d`
                continue;
            }
            let mut pos = 0usize;
            if cur_line < start_line {
                let mut emit_end = n;
                for rel in memchr::memchr_iter(b'\n', &buf[..n]) {
                    cur_line += 1;
                    if cur_line == start_line {
                        emit_end = rel + 1;
                        break;
                    }
                }
                if emit_end > 0 {
                    if unterminated_out {
                        if let Err(e) = out.write_all(b"\n") {
                            return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                        }
                        unterminated_out = false;
                    }
                    if let Err(e) = out.write_all(&buf[..emit_end]) {
                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                    }
                    last_emitted_unterm = buf[emit_end - 1] != b'\n';
                }
                pos = emit_end;
                if cur_line < start_line {
                    line_has_bytes = pos < n || last_emitted_unterm;
                    continue;
                }
                if pos >= n {
                    line_has_bytes = false;
                    continue;
                }
            }
            // Now cur_line is in start_line..=end_line and pos < n.
            if end_line == usize::MAX {
                line_has_bytes = false;
                last_emitted_unterm = false;
                if is_file {
                    break;
                }
                continue;
            }
            let mut skip_end = n;
            for rel in memchr::memchr_iter(b'\n', &buf[pos..n]) {
                cur_line += 1;
                if cur_line > end_line {
                    skip_end = pos + rel + 1;
                    break;
                }
            }
            if cur_line <= end_line {
                line_has_bytes = buf[n - 1] != b'\n';
                last_emitted_unterm = false;
                continue;
            }
            pos = skip_end;
            if pos < n {
                if unterminated_out {
                    if let Err(e) = out.write_all(b"\n") {
                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                    }
                    unterminated_out = false;
                }
                if let Err(e) = out.write_all(&buf[pos..n]) {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
                last_emitted_unterm = buf[n - 1] != b'\n';
                line_has_bytes = last_emitted_unterm;
            } else {
                line_has_bytes = false;
                last_emitted_unterm = false;
            }
        }
        if line_has_bytes {
            if last_emitted_unterm && (cur_line < start_line || cur_line > end_line) {
                unterminated_out = true;
            }
            cur_line += 1;
        }
    }

    Some(match out.flush() {
        Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
        Err(e) if is_broken_pipe(&e) => Ok(141),
        Err(e) => Err(e.to_string()),
    })
}

/// Fast path for `sed '/re/d'`, `sed '/re/!d'`, `sed -n '/re/p'`, `sed -n '/re/!p'`
/// (single regex-addressed Delete/Print, newline-delimited). Reuses a single line buffer
/// and uses SIMD `memchr::memmem::Finder` for literal ASCII patterns.
pub(super) fn try_fast_regex_filter(
    cmds: &[Cmd],
    quiet: bool,
    sep: u8,
    files: &[Option<PathBuf>],
    stdin: Option<File>,
    out: &mut dyn Write,
    io: &Io,
    abort_on_read_err: bool,
) -> Option<Result<i32, String>> {
    if sep != b'\n' || cmds.len() != 1 {
        return None;
    }
    let c = &cmds[0];
    if c.addr.end.is_some() {
        return None;
    }
    let emit_on_match = match (&c.action, quiet) {
        (Action::Delete, false) => c.addr.negate,
        (Action::Print, true) => !c.addr.negate,
        _ => return None,
    };
    let Some(Addr::Regex(Some(SedRegex::Fast(f)))) = &c.addr.start else {
        return None;
    };
    enum FastMatcher<'a> {
        Lit(memchr::memmem::Finder<'a>),
        Re(&'a FastRegex),
    }
    let lit_pat: Option<&str> = if !f.icase && !f.multiline {
        match crate::applets::grep::parse_simple_re(&f.raw_pat) {
            Some(crate::applets::grep::SimpleRe::Contains(s)) if !s.is_empty() && s.is_ascii() => Some(s),
            _ => None,
        }
    } else {
        None
    };
    let matcher = match lit_pat {
        Some(s) => FastMatcher::Lit(memchr::memmem::Finder::new(s.as_bytes())),
        None => FastMatcher::Re(f.as_ref()),
    };

    let mut stdin = stdin;
    let mut line_buf = Vec::with_capacity(4096);
    let mut unterminated_out = false;
    let mut had_read_err = false;

    for entry in files {
        let mut rd: Box<dyn BufRead> = match entry {
            None => match stdin.take() {
                Some(f) => Box::new(BufReader::with_capacity(64 * 1024, f)),
                None => continue,
            },
            Some(p) => match sed_open_file(p) {
                Ok(f) => Box::new(BufReader::with_capacity(64 * 1024, f)),
                Err((true, msg)) => {
                    let _ = out.flush();
                    return Some(Err(msg));
                }
                Err((false, msg)) => {
                    if abort_on_read_err {
                        return Some(Err(msg));
                    }
                    io.errf(format_args!("sed: {}\n", msg));
                    had_read_err = true;
                    continue;
                }
            },
        };
        loop {
            line_buf.clear();
            match rd.read_until(b'\n', &mut line_buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
            }
            let had_nl = line_buf.last() == Some(&b'\n');
            let sb = if had_nl { &line_buf[..line_buf.len() - 1] } else { &line_buf[..] };
            let matched = match &matcher {
                FastMatcher::Lit(finder) => finder.find(sb).is_some(),
                FastMatcher::Re(re) => re.pick(sb).is_match(sb),
            };
            if matched == emit_on_match {
                let res = (|| -> std::io::Result<()> {
                    if unterminated_out {
                        out.write_all(b"\n")?;
                        unterminated_out = false;
                    }
                    if had_nl {
                        out.write_all(&line_buf)?;
                    } else {
                        out.write_all(sb)?;
                        unterminated_out = true;
                    }
                    Ok(())
                })();
                if let Err(e) = res {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
            }
        }
    }
    Some(match out.flush() {
        Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
        Err(e) if is_broken_pipe(&e) => Ok(141),
        Err(e) => Err(e.to_string()),
    })
}
