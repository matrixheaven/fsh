use super::*;

// ===================================================================== execution helpers

fn addr_matches(addr: &Addr, line_no: usize, is_last: bool, pat: &[u8], last_re: &mut Option<SedRegex>) -> Result<bool, String> {
    Ok(match addr {
        Addr::Line(n) => line_no == *n,
        Addr::Last => is_last,
        Addr::Step(first, step) => {
            if *step == 0 {
                line_no == *first
            } else {
                line_no >= *first && (line_no - *first) % *step == 0
            }
        }
        Addr::Regex(Some(re)) => {
            *last_re = Some(re.clone());
            re.is_match(pat)?
        }
        Addr::Regex(None) => match last_re.as_ref() {
            Some(re) => re.is_match(pat)?,
            None => return Err("no previous regular expression".into()),
        },
    })
}

pub(super) fn check_addr(spec: &mut AddrSpec, line_no: usize, is_last: bool, pat: &[u8], last_re: &mut Option<SedRegex>) -> Result<bool, String> {
    let matched = match (&spec.start, &spec.end) {
        (None, _) => true,
        (Some(st), None) => addr_matches(st, line_no, is_last, pat, last_re)?,
        (Some(st), Some(end)) => {
            if !spec.in_range {
                let mut entered = addr_matches(st, line_no, is_last, pat, last_re)?;
                let mut start_ln = line_no;
                if !entered {
                    if let Addr::Line(sn) = st {
                        if line_no > *sn {
                            let within = match end {
                                AddrEnd::Addr(Addr::Line(en)) => line_no <= *en,
                                AddrEnd::RelLines(n) => line_no <= sn.saturating_add(*n),
                                _ => false,
                            };
                            if within {
                                entered = true;
                                start_ln = *sn;
                            }
                        }
                    }
                }
                if entered {
                    spec.in_range = true;
                    spec.start_line = start_ln;
                    match end {
                        AddrEnd::Addr(Addr::Line(en)) if line_no >= *en => spec.in_range = false,
                        AddrEnd::Addr(Addr::Step(first, step))
                            if (*step == 0 && line_no >= *first)
                                || (*step > 0 && line_no >= *first && (line_no - *first) % *step == 0) =>
                        {
                            spec.in_range = false;
                        }
                        AddrEnd::RelLines(n) if line_no >= start_ln.saturating_add(*n) => spec.in_range = false,
                        AddrEnd::MultStep(0) => spec.in_range = false,
                        AddrEnd::Addr(Addr::Last) if is_last => spec.in_range = false,
                        _ => {}
                    }
                    true
                } else {
                    false
                }
            } else {
                match end {
                    AddrEnd::Addr(Addr::Line(en)) if line_no > *en => {
                        spec.in_range = false;
                        false
                    }
                    AddrEnd::RelLines(n) if line_no > spec.start_line.saturating_add(*n) => {
                        spec.in_range = false;
                        false
                    }
                    _ => {
                        let done = match end {
                            AddrEnd::Addr(Addr::Line(en)) => line_no >= *en,
                            AddrEnd::Addr(ea) => addr_matches(ea, line_no, is_last, pat, last_re)?,
                            AddrEnd::RelLines(n) => line_no >= spec.start_line.saturating_add(*n),
                            AddrEnd::MultStep(m) => *m == 0 || line_no % *m == 0,
                        };
                        if done {
                            spec.in_range = false;
                        }
                        true
                    }
                }
            }
        }
    };
    Ok(if spec.negate { !matched } else { matched })
}

#[inline]
pub(super) fn advance_after_empty(hay: &[u8], pos: usize, is_utf8: bool) -> Option<usize> {
    if pos >= hay.len() {
        return None;
    }
    if !is_utf8 {
        return Some(pos + 1);
    }
    let (_, adv) = next_unit(hay, pos)?;
    Some(pos + adv)
}

#[derive(Clone, Copy, Default)]
pub(super) struct CaseState {
    pub(super) next: u8,    // 0=none, 1=upper_next, 2=lower_next
    pub(super) persist: u8, // 0=none, 1=upper_all, 2=lower_all
}

impl CaseState {
    #[inline]
    pub(super) fn is_plain(self) -> bool {
        self.next == 0 && self.persist == 0
    }
    #[inline]
    pub(super) fn apply(&mut self, c: char) {
        match c {
            'u' => self.next = 1,
            'l' => self.next = 2,
            'U' => { self.persist = 1; self.next = 0; }
            'L' => { self.persist = 2; self.next = 0; }
            'E' => { self.next = 0; self.persist = 0; }
            _ => {}
        }
    }
}

pub(super) fn push_styled_bytes(bytes: &[u8], state: &mut CaseState, out: &mut Vec<u8>) {
    if state.is_plain() || bytes.is_empty() {
        out.extend_from_slice(bytes);
        return;
    }
    if bytes.is_ascii() {
        out.reserve(bytes.len());
        let mut slice = bytes;
        if state.next != 0 {
            let (&first, rest) = slice.split_first().unwrap();
            out.push(if state.next == 1 { first.to_ascii_uppercase() } else { first.to_ascii_lowercase() });
            state.next = 0;
            slice = rest;
        }
        match state.persist {
            0 => out.extend_from_slice(slice),
            1 => {
                for &b in slice {
                    out.push(b.to_ascii_uppercase());
                }
            }
            2 => {
                for &b in slice {
                    out.push(b.to_ascii_lowercase());
                }
            }
            _ => out.extend_from_slice(slice),
        }
        return;
    }
    let mut i = 0;
    let mut cbuf = [0u8; 4];
    while i < bytes.len() {
        let b = bytes[i];
        let eff = if state.next != 0 { state.next } else { state.persist };
        if b < 0x80 {
            let c = b as char;
            match eff {
                1 => out.push(c.to_ascii_uppercase() as u8),
                2 => out.push(c.to_ascii_lowercase() as u8),
                _ => out.push(b),
            }
            state.next = 0;
            i += 1;
            continue;
        }
        let max_len = (bytes.len() - i).min(4);
        let mut decoded = None;
        for len in 2..=max_len {
            if let Ok(s) = std::str::from_utf8(&bytes[i..i + len]) {
                if let Some(ch) = s.chars().next() {
                    decoded = Some((ch, ch.len_utf8()));
                    break;
                }
            }
        }
        if let Some((c, len)) = decoded {
            match eff {
                1 => {
                    for u in c.to_uppercase() { out.extend_from_slice(u.encode_utf8(&mut cbuf).as_bytes()); }
                }
                2 => {
                    for l in c.to_lowercase() { out.extend_from_slice(l.encode_utf8(&mut cbuf).as_bytes()); }
                }
                _ => out.extend_from_slice(&bytes[i..i + len]),
            }
            state.next = 0;
            i += len;
        } else {
            out.push(b);
            i += 1;
        }
    }
}

fn expand_subst_repl_slices(parts: &[SubstRepl], caps: &[Option<(usize, usize)>], hay: &[u8], out: &mut Vec<u8>) {
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(b) => push_styled_bytes(b, &mut state, out),
            SubstRepl::Group(g) => {
                if let Some(Some((gs, ge))) = caps.get(*g) {
                    push_styled_bytes(&hay[*gs..*ge], &mut state, out);
                }
            }
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

pub(super) fn validate_subst_backrefs(repl: &[SubstRepl], re: &SedRegex) -> Result<(), String> {
    let n = re.captures_len();
    for p in repl {
        if let SubstRepl::Group(g) = p {
            if *g > 0 && *g >= n {
                return Err(format!("invalid reference \\{} on `s' command's RHS", g));
            }
        }
    }
    Ok(())
}

pub(super) fn apply_subst(cmd: &SubstCmd, pat: &mut Vec<u8>, last_re: &mut Option<SedRegex>) -> Result<bool, String> {
    let re_ref = if let Some(ref r) = cmd.re {
        *last_re = Some(r.clone());
        r.clone()
    } else if let Some(ref r) = *last_re {
        validate_subst_backrefs(&cmd.repl, r)?;
        r.clone()
    } else {
        return Err("no previous regular expression".into());
    };
    let want_nth = if cmd.nth > 0 { cmd.nth } else { 1 };

    let mut search_pos = 0usize;
    let mut write_pos = 0usize;
    let mut prev_match_end = 0usize;
    let mut prev_nonempty = false;
    let mut idx = 0usize;
    let mut did = false;
    let mut out = Vec::new();

    // Fast path for `SedRegex::Fast` using reused CaptureLocations
    let is_utf8 = pat.is_ascii() || std::str::from_utf8(pat).is_ok();
    if let SedRegex::Fast(ref fast) = re_ref {
        if !fast.has_posix_alts() {
        let re = fast.pick(pat);
        if let Some(ref lit) = cmd.simple_repl {
            let mut m = match re.find_at(pat, 0) {
                Some(m) => m,
                None => return Ok(false),
            };
            loop {
                let ms = m.start();
                let me = m.end();
                let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
                if !skip_empty {
                    idx += 1;
                    prev_nonempty = me > ms;
                    prev_match_end = me;
                    if idx == want_nth || (cmd.global && idx >= want_nth) {
                        if !did {
                            out.reserve(pat.len());
                            did = true;
                        }
                        out.extend_from_slice(&pat[write_pos..ms]);
                        out.extend_from_slice(lit);
                        write_pos = me;
                        if !cmd.global {
                            break;
                        }
                    }
                }
                let next_pos = if ms == me {
                    match advance_after_empty(pat, me, is_utf8) {
                        Some(np) => np,
                        None => break,
                    }
                } else {
                    me
                };
                if next_pos > pat.len() {
                    break;
                }
                match re.find_at(pat, next_pos) {
                    Some(nm) => m = nm,
                    None => break,
                }
            }
            if did {
                out.extend_from_slice(&pat[write_pos..]);
                *pat = out;
            }
            return Ok(did);
        }

        let mut locs = re.capture_locations();
        let mut m = match re.captures_read_at(&mut locs, pat, 0) {
            Some(m) => m,
            None => return Ok(false),
        };
        let ncaps = locs.len();
        let mut cap_vec = vec![None; ncaps];
        loop {
            let ms = m.start();
            let me = m.end();
            let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
            if !skip_empty {
                idx += 1;
                prev_nonempty = me > ms;
                prev_match_end = me;
                if idx == want_nth || (cmd.global && idx >= want_nth) {
                    if !did {
                        out.reserve(pat.len());
                        did = true;
                    }
                    out.extend_from_slice(&pat[write_pos..ms]);
                    for g in 0..ncaps {
                        cap_vec[g] = locs.get(g);
                    }
                    expand_subst_repl_slices(&cmd.repl, &cap_vec, pat, &mut out);
                    write_pos = me;
                    if !cmd.global {
                        break;
                    }
                }
            }
            let next_pos = if ms == me {
                match advance_after_empty(pat, me, is_utf8) {
                    Some(np) => np,
                    None => break,
                }
            } else {
                me
            };
            if next_pos > pat.len() {
                break;
            }
            match re.captures_read_at(&mut locs, pat, next_pos) {
                Some(nm) => m = nm,
                None => break,
            }
        }
        if did {
            out.extend_from_slice(&pat[write_pos..]);
            *pat = out;
        }
        return Ok(did);
        }
    }

    // Backref path
    while let Some(caps) = re_ref.find_captures_at(pat, search_pos)? {
        let (ms, me) = caps[0].unwrap();
        let skip_empty = ms == me && prev_nonempty && ms == prev_match_end;
        if !skip_empty {
            idx += 1;
            prev_nonempty = me > ms;
            prev_match_end = me;
            if idx == want_nth || (cmd.global && idx >= want_nth) {
                if !did {
                    out.reserve(pat.len());
                    did = true;
                }
                out.extend_from_slice(&pat[write_pos..ms]);
                if let Some(ref lit) = cmd.simple_repl {
                    out.extend_from_slice(lit);
                } else {
                    expand_subst_repl_slices(&cmd.repl, &caps, pat, &mut out);
                }
                write_pos = me;
                if !cmd.global {
                    break;
                }
            }
        }
        search_pos = if ms == me {
            match advance_after_empty(pat, me, is_utf8) {
                Some(np) => np,
                None => break,
            }
        } else {
            me
        };
        if search_pos > pat.len() {
            break;
        }
    }
    if did {
        out.extend_from_slice(&pat[write_pos..]);
        *pat = out;
    }
    Ok(did)
}

pub(super) fn translate_bytes(pat: &[u8], tm: &TransMap) -> Vec<u8> {
    if let Some(lut) = tm.ascii_lut {
        let mut out = Vec::with_capacity(pat.len());
        out.extend(pat.iter().map(|&b| lut[b as usize]));
        return out;
    }
    let map = &tm.pairs;
    let mut out = Vec::with_capacity(pat.len());
    let mut cbuf = [0u8; 4];
    let mut i = 0;
    while i < pat.len() {
        let b = pat[i];
        if b < 0x80 {
            let c = b as char;
            if let Some((_, to)) = map.iter().rfind(|(from, _)| *from == c) {
                out.extend_from_slice(to.encode_utf8(&mut cbuf).as_bytes());
            } else {
                out.push(b);
            }
            i += 1;
            continue;
        }
        let max_len = (pat.len() - i).min(4);
        let mut decoded = None;
        for len in 2..=max_len {
            if let Ok(s) = std::str::from_utf8(&pat[i..i + len]) {
                if let Some(ch) = s.chars().next() {
                    decoded = Some((ch, ch.len_utf8()));
                    break;
                }
            }
        }
        if let Some((c, len)) = decoded {
            if let Some((_, to)) = map.iter().rfind(|(from, _)| *from == c) {
                out.extend_from_slice(to.encode_utf8(&mut cbuf).as_bytes());
            } else {
                out.extend_from_slice(&pat[i..i + len]);
            }
            i += len;
        } else {
            // Raw invalid UTF-8 byte: preserve untouched
            out.push(b);
            i += 1;
        }
    }
    out
}

pub(super) fn run_stream(
    cmds: &mut [Cmd],
    quiet: bool,
    sep: u8,
    files: Vec<(String, Option<PathBuf>)>,
    stdin: Option<File>,
    out: &mut dyn Write,
    cwd: PathBuf,
    io: &Io,
    abort_on_read_err: bool,
    unterminated_out: &mut bool,
    wfiles: &mut WriteFiles,
    env_override: Option<&[(String, String)]>,
) -> Result<StreamExit, String> {
    let mut src = LineSource::new(files, sep, stdin, io, abort_on_read_err)?;
    run_stream_src(cmds, quiet, sep, &mut src, out, cwd, io, unterminated_out, wfiles, env_override)
}

pub(super) fn run_stream_src<'a>(
    cmds: &mut [Cmd],
    quiet: bool,
    sep: u8,
    src: &'a mut LineSource<'a>,
    out: &'a mut dyn Write,
    cwd: PathBuf,
    io: &'a Io,
    unterminated_out: &mut bool,
    wfiles: &'a mut WriteFiles,
    env_override: Option<&'a [(String, String)]>,
) -> Result<StreamExit, String> {
    fn needs_last(cmds: &[Cmd]) -> bool {
        cmds.iter().any(|c| matches!(c.addr.start, Some(Addr::Last))
            || matches!(c.addr.end, Some(AddrEnd::Addr(Addr::Last)))
            || matches!(&c.action, Action::Block(inner) if needs_last(inner)))
    }
    src.lookahead = needs_last(cmds);
    let mut st = ExecState {
        pat: Vec::new(),
        had_sep: true,
        unterminated_out: *unterminated_out,
        hold: Vec::new(),
        hold_had_sep: true,
        line_no: 0,
        filename: "-".to_string(),
        is_last: false,
        subst_made: false,
        quiet,
        sep,
        last_re: None,
        appends: Vec::new(),
        wfiles,
        rfiles: Vec::new(),
        out,
        src,
        io,
        cwd,
        env_override,
    };
    st.preopen_wfiles(cmds)?;
    while let Some((line, had_sep, is_last, fname)) = st.src.next_line()? {
        st.pat = line;
        st.had_sep = had_sep;
        st.is_last = is_last;
        st.filename = fname;
        st.line_no += 1;
        st.subst_made = false;
        let mut seek: Option<String> = None;
        let mut guard = 0usize;
        'cycle: loop {
            guard += 1;
            if guard > 100_000 {
                return Err("branch loop limit exceeded".into());
            }
            match st.exec_block(cmds, &mut seek)? {
                Flow::Next => {
                    if !st.quiet {
                        let p = st.pat.clone();
                        let hs = st.had_sep;
                        if let Err(e) = st.write_line(&p, hs) {
                            if is_broken_pipe(&e) {
                                return Ok(StreamExit::Complete(141));
                            }
                            return Err(e.to_string());
                        }
                    }
                    if let Err(e) = st.flush_appends() {
                        if is_broken_pipe(&e) {
                            return Ok(StreamExit::Complete(141));
                        }
                        return Err(e.to_string());
                    }
                    break 'cycle;
                }
                Flow::DeleteCycle => {
                    let _ = st.flush_appends();
                    break 'cycle;
                }
                Flow::RestartCycle => {
                    seek = None;
                    continue 'cycle;
                }
                Flow::Branch(None) => {
                    if !st.quiet {
                        let p = st.pat.clone();
                        let hs = st.had_sep;
                        let _ = st.write_line(&p, hs);
                    }
                    let _ = st.flush_appends();
                    break 'cycle;
                }
                Flow::Branch(Some(lbl)) => {
                    seek = Some(lbl);
                    continue 'cycle;
                }
                Flow::Quit(code, print_pat) => {
                    if print_pat && !st.quiet {
                        let p = st.pat.clone();
                        let _ = st.write_line(&p, true);
                    }
                    if print_pat {
                        let _ = st.flush_appends();
                    }
                    *unterminated_out = st.unterminated_out;
                    for (_, wf) in st.wfiles.iter_mut() {
                        let _ = wf.flush();
                    }
                    let _ = st.out.flush();
                    return Ok(StreamExit::Quit(if code == 0 && st.src.had_read_err { 2 } else { code }));
                }
            }
        }
    }
    *unterminated_out = st.unterminated_out;
    for (_, wf) in st.wfiles.iter_mut() {
        let _ = wf.flush();
    }
    if let Err(e) = st.out.flush() {
        if is_broken_pipe(&e) {
            return Ok(StreamExit::Complete(141));
        }
        return Err(e.to_string());
    }
    Ok(StreamExit::Complete(if st.src.had_read_err { 2 } else { 0 }))
}

pub(super) fn is_broken_pipe(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::BrokenPipe || e.raw_os_error() == Some(232)
}
