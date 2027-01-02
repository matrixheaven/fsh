use super::*;

/// Write `repl` parts directly into a byte writer using pre-populated `CaptureLocations`.
#[inline]
pub(super) fn write_repl_locs(
    parts: &[SubstRepl],
    locs: &CaptureLocations,
    sb: &[u8],
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let mut state = CaseState::default();
    let mut styled: Vec<u8> = Vec::new();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() {
                    out.write_all(lit)?;
                } else {
                    styled.clear();
                    push_styled_bytes(lit, &mut state, &mut styled);
                    out.write_all(&styled)?;
                }
            }
            SubstRepl::Group(g) => {
                if let Some((gs, ge)) = locs.get(*g) {
                    if state.is_plain() {
                        out.write_all(&sb[gs..ge])?;
                    } else {
                        styled.clear();
                        push_styled_bytes(&sb[gs..ge], &mut state, &mut styled);
                        out.write_all(&styled)?;
                    }
                }
            }
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
    Ok(())
}

/// Append `repl` parts directly into a byte `Vec` using pre-populated `CaptureLocations`.
#[inline]
pub(super) fn push_repl_locs(parts: &[SubstRepl], locs: &CaptureLocations, sb: &[u8], dst: &mut Vec<u8>) {
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() {
                    dst.extend_from_slice(lit);
                } else {
                    push_styled_bytes(lit, &mut state, dst);
                }
            }
            SubstRepl::Group(g) => {
                if let Some((gs, ge)) = locs.get(*g) {
                    if state.is_plain() {
                        dst.extend_from_slice(&sb[gs..ge]);
                    } else {
                        push_styled_bytes(&sb[gs..ge], &mut state, dst);
                    }
                }
            }
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

#[inline]
pub(super) fn is_plain_lit_pat(fast: &FastRegex) -> bool {
    !fast.icase
        && !fast.raw_pat.is_empty()
        && !fast.raw_pat.as_bytes().iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b))
}

#[inline]
pub(super) fn is_plain_ascii_icase_lit_pat(fast: &FastRegex) -> bool {
    fast.icase
        && !fast.raw_pat.is_empty()
        && fast.raw_pat.is_ascii()
        && !fast.raw_pat.as_bytes().iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b))
}

/// If `fast` is case-sensitive and has the shape `PREFIX(INNER)SUFFIX` with plain literal
/// `PREFIX` and `SUFFIX` (fixed byte lengths) and a single capturing group `(INNER)` containing
/// no nested `(` or `(?:...)`, returns `Some((prefix_len, suffix_len))` so group 1 can be sliced
/// directly from a pure-DFA `find` match without invoking the NFA capture engine.
pub(super) fn single_fixed_capture_offsets(fast: &FastRegex, repl: &[SubstRepl]) -> Option<(usize, usize)> {
    if fast.icase {
        return None;
    }
    if repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > 1)) {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    let mut open = None;
    for (i, &b) in bs.iter().enumerate() {
        if b == b'(' {
            open = Some(i);
            break;
        }
        if b == b'\n' || b"^$.[]|)*+?{}\\".contains(&b) {
            return None;
        }
    }
    let open = open?;
    if bs.get(open + 1) == Some(&b'?') {
        return None;
    }
    // Scan inner group to its matching ')' (respecting [...] and \ escapes; reject nested '(').
    let mut i = open + 1;
    let mut in_class = false;
    let mut close = None;
    while i < bs.len() {
        let b = bs[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
            }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(i + 1) == Some(&b'^') {
                        i += 1;
                    }
                    if bs.get(i + 1) == Some(&b']') {
                        i += 1;
                    }
                }
                b'(' => return None,
                b')' => {
                    close = Some(i);
                    break;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let close = close?;
    // Suffix after ')' must be a plain literal (no quantifier on the group, no alternation, no meta).
    let suffix = &bs[close + 1..];
    if suffix.iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b)) {
        return None;
    }
    Some((open, suffix.len()))
}

/// If `fast` is case-sensitive and has the shape `PREFIX(CLASS)SUFFIX` where `PREFIX` is a
/// non-empty plain literal, `CLASS` is an ASCII `[...]+` / `[^...]+` class accepted by
/// `parse_sed_ascii_class_plus`, and `SUFFIX` is a plain literal not starting with a byte in
/// `CLASS` (guaranteeing zero backtracking), returns `(prefix, lut, suffix)` so matching runs
/// via SIMD `memmem` + 256-byte LUT completely bypassing the regex engine.
pub(super) fn parse_sed_prefix_class_cap<'a>(fast: &'a FastRegex, repl: &[SubstRepl]) -> Option<(&'a [u8], Box<[bool; 256]>, &'a [u8])> {
    if fast.icase || repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > 1)) {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    let open = bs.iter().position(|&b| b == b'(')?;
    if open == 0 {
        return None;
    }
    let prefix = &bs[..open];
    if prefix.iter().any(|&b| b == b'\n' || b"^$.[]|)*+?{}\\".contains(&b)) {
        return None;
    }
    if bs.get(open + 1) == Some(&b'?') {
        return None;
    }
    let mut i = open + 1;
    let mut in_class = false;
    let mut close = None;
    while i < bs.len() {
        let b = bs[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
            }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(i + 1) == Some(&b'^') { i += 1; }
                    if bs.get(i + 1) == Some(&b']') { i += 1; }
                }
                b'(' => return None,
                b')' => {
                    close = Some(i);
                    break;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let close = close?;
    let inner = std::str::from_utf8(&bs[open + 1..close]).ok()?;
    let mut lut = parse_sed_ascii_class_plus(inner, false)?;
    lut[b'\n' as usize] = false;
    let suffix = &bs[close + 1..];
    if suffix.iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b)) {
        return None;
    }
    if !suffix.is_empty() && lut[suffix[0] as usize] {
        return None;
    }
    Some((prefix, lut, suffix))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn subst_prefix_class_cap_chunk(
    src: &[u8],
    finder: &memchr::memmem::Finder<'_>,
    pre_len: usize,
    lut: &[bool; 256],
    suf: &[u8],
    repl: &[SubstRepl],
    global: bool,
    dst: &mut Vec<u8>,
) -> bool {
    let mut changed = false;
    let mut write_pos = 0usize;
    let mut search_pos = 0usize;
    let suf_len = suf.len();
    while search_pos < src.len() {
        let Some(rel) = finder.find(&src[search_pos..]) else { break };
        let ms = search_pos + rel;
        let g_start = ms + pre_len;
        if g_start >= src.len() || !lut[src[g_start] as usize] {
            search_pos = ms + 1;
            continue;
        }
        let mut g_end = g_start + 1;
        while g_end < src.len() && lut[src[g_end] as usize] {
            g_end += 1;
        }
        let me = g_end + suf_len;
        if suf_len > 0 && (me > src.len() || &src[g_end..me] != suf) {
            search_pos = ms + 1;
            continue;
        }
        if !changed {
            dst.clear();
            changed = true;
        }
        dst.extend_from_slice(&src[write_pos..ms]);
        push_repl_fixed_cap(repl, src, ms, me, pre_len, suf_len, dst);
        write_pos = me;
        search_pos = if global {
            me
        } else {
            match memchr::memchr(b'\n', &src[me..]) {
                Some(r) => me + r + 1,
                None => break,
            }
        };
    }
    if changed {
        dst.extend_from_slice(&src[write_pos..]);
    }
    changed
}

/// If `fast` is case-sensitive and has the shape `PRE(G1)MID(G2)SUF` with plain-literal
/// `PRE`/`SUF`, a single ASCII literal byte `MID`, and `G1` being an ASCII bracket class
/// `[...]+` / `[^...]+` / `\d+` guaranteed not to contain `MID` (and `G2` containing no nested `(`),
/// returns `Some((pre_len, mid_byte, suf_len))` so both capture groups can be sliced directly
/// from a pure-DFA `find` match via `memchr(mid_byte)` without invoking the NFA capture engine.
pub(super) fn two_fixed_delim_captures(fast: &FastRegex, repl: &[SubstRepl]) -> Option<(usize, u8, usize)> {
    if fast.icase {
        return None;
    }
    if repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > 2)) {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    let mut open1 = None;
    for (i, &b) in bs.iter().enumerate() {
        if b == b'(' {
            open1 = Some(i);
            break;
        }
        if b == b'\n' || b"^$.[]|)*+?{}\\".contains(&b) {
            return None;
        }
    }
    let open1 = open1?;
    if bs.get(open1 + 1) == Some(&b'?') {
        return None;
    }
    // Find closing ')' of group 1 (no nested '(').
    let mut i = open1 + 1;
    let mut in_class = false;
    let mut close1 = None;
    while i < bs.len() {
        let b = bs[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
            }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(i + 1) == Some(&b'^') {
                        i += 1;
                    }
                    if bs.get(i + 1) == Some(&b']') {
                        i += 1;
                    }
                }
                b'(' => return None,
                b')' => {
                    close1 = Some(i);
                    break;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let close1 = close1?;
    let g1 = &bs[open1 + 1..close1];
    // Expect a single plain ASCII delimiter byte immediately followed by '('.
    let &mid = bs.get(close1 + 1)?;
    if mid >= 0x80 || mid == b'\n' || b"^$.[]|()*+?{}\\".contains(&mid) {
        return None;
    }
    if bs.get(close1 + 2) != Some(&b'(') || bs.get(close1 + 3) == Some(&b'?') {
        return None;
    }
    // Verify g1 is a simple ASCII class (`[...]+` / `[^...]+` / `\d+`) that cannot match `mid`.
    let g1_excludes_mid = if g1 == b"\\d+" || g1 == b"\\d*" {
        !mid.is_ascii_digit()
    } else if g1.len() >= 4 && g1[0] == b'[' && g1[g1.len() - 2] == b']' && matches!(g1[g1.len() - 1], b'+' | b'*') {
        let mut body = &g1[1..g1.len() - 2];
        let neg = if body.first() == Some(&b'^') {
            body = &body[1..];
            true
        } else {
            false
        };
        if body.is_empty() || body.iter().any(|&b| b >= 0x80 || b == b'\\' || b == b']') || body.windows(2).any(|w| w == b"[:") {
            false
        } else {
            let mut in_set = false;
            let mut k = 0usize;
            let mut ok = true;
            while k < body.len() {
                if k + 2 < body.len() && body[k + 1] == b'-' {
                    let (lo, hi) = (body[k], body[k + 2]);
                    if lo > hi {
                        ok = false;
                        break;
                    }
                    if mid >= lo && mid <= hi {
                        in_set = true;
                    }
                    k += 3;
                } else {
                    if body[k] == mid {
                        in_set = true;
                    }
                    k += 1;
                }
            }
            ok && if neg { in_set } else { !in_set }
        }
    } else {
        false
    };
    if !g1_excludes_mid {
        return None;
    }
    // Find closing ')' of group 2 (no nested '(').
    let mut j = close1 + 3;
    in_class = false;
    let mut close2 = None;
    while j < bs.len() {
        let b = bs[j];
        if b == b'\\' {
            j += 2;
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
            }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(j + 1) == Some(&b'^') {
                        j += 1;
                    }
                    if bs.get(j + 1) == Some(&b']') {
                        j += 1;
                    }
                }
                b'(' => return None,
                b')' => {
                    close2 = Some(j);
                    break;
                }
                _ => {}
            }
        }
        j += 1;
    }
    let close2 = close2?;
    let suffix = &bs[close2 + 1..];
    if suffix.iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b)) {
        return None;
    }
    Some((open1, mid, suffix.len()))
}

/// If `fast` is case-sensitive and has the shape `(CLASS1)MID(CLASS2)` where `CLASS1` and
/// `CLASS2` are ASCII `[...]+` / `[^...]+` / `\d+` classes accepted by
/// `parse_sed_ascii_class_plus`, `MID` is a single plain ASCII delimiter byte excluded from
/// both classes (guaranteeing zero backtracking and exact leftmost-longest matching even when
/// `CLASS1` and `CLASS2` overlap), returns `(lut1, mid, lut2)` so matching runs via SIMD
/// `memchr(mid)` + 256-byte LUT expansion completely bypassing the regex engine.
pub(super) fn parse_sed_two_class_delim_cap(fast: &FastRegex, repl: &[SubstRepl]) -> Option<(Box<[bool; 256]>, u8, Box<[bool; 256]>)> {
    if fast.icase || repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > 2)) {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    if bs.first() != Some(&b'(') || bs.get(1) == Some(&b'?') || bs.last() != Some(&b')') {
        return None;
    }
    let mut i = 1usize;
    let mut in_class = false;
    let mut close1 = None;
    while i < bs.len() {
        let b = bs[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if in_class {
            if b == b']' { in_class = false; }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(i + 1) == Some(&b'^') { i += 1; }
                    if bs.get(i + 1) == Some(&b']') { i += 1; }
                }
                b'(' => return None,
                b')' => { close1 = Some(i); break; }
                _ => {}
            }
        }
        i += 1;
    }
    let close1 = close1?;
    let &mid = bs.get(close1 + 1)?;
    if mid >= 0x80 || mid == b'\n' || b"^$.[]|()*+?{}\\".contains(&mid) {
        return None;
    }
    if bs.get(close1 + 2) != Some(&b'(') || bs.get(close1 + 3) == Some(&b'?') {
        return None;
    }
    let mut j = close1 + 3;
    in_class = false;
    let mut close2 = None;
    while j < bs.len() {
        let b = bs[j];
        if b == b'\\' {
            j += 2;
            continue;
        }
        if in_class {
            if b == b']' { in_class = false; }
        } else {
            match b {
                b'[' => {
                    in_class = true;
                    if bs.get(j + 1) == Some(&b'^') { j += 1; }
                    if bs.get(j + 1) == Some(&b']') { j += 1; }
                }
                b'(' => return None,
                b')' => { close2 = Some(j); break; }
                _ => {}
            }
        }
        j += 1;
    }
    let close2 = close2?;
    if close2 + 1 != bs.len() {
        return None;
    }
    let g1_str = std::str::from_utf8(&bs[1..close1]).ok()?;
    let g2_str = std::str::from_utf8(&bs[close1 + 3..close2]).ok()?;
    let mut lut1 = parse_sed_ascii_class_plus(g1_str, false)?;
    let mut lut2 = parse_sed_ascii_class_plus(g2_str, false)?;
    lut1[b'\n' as usize] = false;
    lut2[b'\n' as usize] = false;
    if lut1[mid as usize] {
        return None;
    }
    Some((lut1, mid, lut2))
}

#[inline]
fn is_neg_single_lut(lut: &[bool; 256], excl: u8) -> bool {
    let mut b = 0usize;
    while b < 256 {
        let want = b != excl as usize && b != b'\n' as usize;
        if lut[b] != want {
            return false;
        }
        b += 1;
    }
    true
}

/// Detects `^(CLASS1)MID(CLASS2)(TAIL_DELIM)?(.*|\(\.\*\))$?` where `CLASS1` and `CLASS2` are
/// ASCII `[...]+` / `[^...]+` classes, `MID` is a plain ASCII byte excluded from `CLASS1`
/// and `CLASS2`, and optional `TAIL_DELIM` is a plain ASCII byte excluded from `CLASS2`.
/// Pinning at `^` eliminates scanning and trailing `.*` / `(.*)` consumes the rest of the line in O(1).
pub(super) fn parse_sed_anchored_two_class_delim_rest(
    fast: &FastRegex,
    repl: &[SubstRepl],
    nth: usize,
) -> Option<(Box<[bool; 256]>, u8, Box<[bool; 256]>, Option<u8>, bool)> {
    if fast.icase || nth > 1 {
        return None;
    }
    let mut bs = fast.raw_pat.as_bytes();
    if bs.first() != Some(&b'^') {
        return None;
    }
    bs = &bs[1..];
    if bs.last() == Some(&b'$') && bs.get(bs.len().wrapping_sub(2)) != Some(&b'\\') {
        bs = &bs[..bs.len() - 1];
    }
    let (cap_rest, bs) = if bs.len() >= 10 && &bs[bs.len() - 4..] == b"(.*)" {
        (true, &bs[..bs.len() - 4])
    } else if bs.len() >= 8 && &bs[bs.len() - 2..] == b".*" {
        (false, &bs[..bs.len() - 2])
    } else {
        return None;
    };
    let max_g = if cap_rest { 3 } else { 2 };
    if repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > max_g)) {
        return None;
    }
    if bs.first() != Some(&b'(') || bs.get(1) == Some(&b'?') {
        return None;
    }
    let find_close = |slice: &[u8], start: usize| -> Option<usize> {
        let mut idx = start;
        let mut in_class = false;
        while idx < slice.len() {
            let b = slice[idx];
            if b == b'\\' {
                idx += 2;
                continue;
            }
            if in_class {
                if b == b']' { in_class = false; }
            } else {
                match b {
                    b'[' => {
                        in_class = true;
                        if slice.get(idx + 1) == Some(&b'^') { idx += 1; }
                        if slice.get(idx + 1) == Some(&b']') { idx += 1; }
                    }
                    b'(' => return None,
                    b')' => return Some(idx),
                    _ => {}
                }
            }
            idx += 1;
        }
        None
    };
    let close1 = find_close(bs, 1)?;
    let &mid = bs.get(close1 + 1)?;
    if mid >= 0x80 || mid == b'\n' || b"^$.[]|()*+?{}\\".contains(&mid) {
        return None;
    }
    if bs.get(close1 + 2) != Some(&b'(') || bs.get(close1 + 3) == Some(&b'?') {
        return None;
    }
    let close2 = find_close(bs, close1 + 3)?;
    let tail_delim = if close2 + 1 == bs.len() {
        None
    } else if close2 + 2 == bs.len() {
        let d2 = bs[close2 + 1];
        if d2 >= 0x80 || d2 == b'\n' || b"^$.[]|()*+?{}\\".contains(&d2) {
            return None;
        }
        Some(d2)
    } else {
        return None;
    };
    let g1_str = std::str::from_utf8(&bs[1..close1]).ok()?;
    let g2_str = std::str::from_utf8(&bs[close1 + 3..close2]).ok()?;
    let mut lut1 = parse_sed_ascii_class_plus(g1_str, false)?;
    let mut lut2 = parse_sed_ascii_class_plus(g2_str, false)?;
    lut1[b'\n' as usize] = false;
    lut2[b'\n' as usize] = false;
    if lut1[mid as usize] || lut2[mid as usize] {
        return None;
    }
    if let Some(d2) = tail_delim {
        if lut2[d2 as usize] {
            return None;
        }
    }
    Some((lut1, mid, lut2, tail_delim, cap_rest))
}

/// Detects `([CLASS]+)` or bare `[CLASS]+` (with `&`/`\0`/`\1` and optional `\U`/`\L`/`\u`/`\l`/`\E`
/// case escapes in replacement) for whole-chunk 256-byte LUT replacement without regex overhead.
pub(super) fn parse_sed_single_class_cap(
    fast: &FastRegex,
    repl: &[SubstRepl],
    nth: usize,
) -> Option<Box<[bool; 256]>> {
    if fast.icase || nth > 1 {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    let (inner, has_group) = if bs.len() >= 3 && bs[0] == b'(' && bs[1] != b'?' && bs[bs.len() - 1] == b')' {
        (&bs[1..bs.len() - 1], true)
    } else {
        (bs, false)
    };
    let max_g = if has_group { 1 } else { 0 };
    if repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > max_g)) {
        return None;
    }
    let pat_str = std::str::from_utf8(inner).ok()?;
    let mut lut = parse_sed_ascii_class_plus(pat_str, false)?;
    lut[b'\n' as usize] = false;
    Some(lut)
}

pub(super) fn subst_single_class_cap_chunk(
    src: &[u8],
    lut: &[bool; 256],
    repl: &[SubstRepl],
    global: bool,
    dst: &mut Vec<u8>,
) -> bool {
    let mut changed = false;
    let mut write_pos = 0usize;
    let mut i = 0usize;
    let n = src.len();
    while i < n {
        if !lut[src[i] as usize] {
            i += 1;
            continue;
        }
        let ms = i;
        i += 1;
        while i < n && lut[src[i] as usize] {
            i += 1;
        }
        let me = i;
        if !changed {
            dst.clear();
            changed = true;
        }
        dst.extend_from_slice(&src[write_pos..ms]);
        let matched = &src[ms..me];
        let mut state = CaseState::default();
        for part in repl {
            match part {
                SubstRepl::Lit(lit) => {
                    if state.is_plain() {
                        dst.extend_from_slice(lit);
                    } else {
                        push_styled_bytes(lit, &mut state, dst);
                    }
                }
                SubstRepl::Group(0 | 1) => {
                    if state.is_plain() {
                        dst.extend_from_slice(matched);
                    } else {
                        push_styled_bytes(matched, &mut state, dst);
                    }
                }
                SubstRepl::Group(_) => {}
                SubstRepl::Case(c) => state.apply(*c),
            }
        }
        write_pos = me;
        if !global {
            match memchr::memchr(b'\n', &src[me..]) {
                Some(r) => i = me + r + 1,
                None => break,
            }
        }
    }
    if changed {
        dst.extend_from_slice(&src[write_pos..]);
    }
    changed
}

/// Detects `^(CLASS1)D1(CLASS2)D2(CLASS3)(D3)?(.*|\(\.\*\))$?` for 3-column anchored extraction.
pub(super) fn parse_sed_anchored_three_class_delim_rest(
    fast: &FastRegex,
    repl: &[SubstRepl],
    nth: usize,
) -> Option<(Box<[bool; 256]>, u8, Box<[bool; 256]>, u8, Box<[bool; 256]>, Option<u8>, bool)> {
    if fast.icase || nth > 1 {
        return None;
    }
    let mut bs = fast.raw_pat.as_bytes();
    if bs.first() != Some(&b'^') {
        return None;
    }
    bs = &bs[1..];
    if bs.last() == Some(&b'$') && bs.get(bs.len().wrapping_sub(2)) != Some(&b'\\') {
        bs = &bs[..bs.len() - 1];
    }
    let (cap_rest, bs) = if bs.len() >= 14 && &bs[bs.len() - 4..] == b"(.*)" {
        (true, &bs[..bs.len() - 4])
    } else if bs.len() >= 12 && &bs[bs.len() - 2..] == b".*" {
        (false, &bs[..bs.len() - 2])
    } else {
        return None;
    };
    let max_g = if cap_rest { 4 } else { 3 };
    if repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > max_g)) {
        return None;
    }
    let find_close = |slice: &[u8], start: usize| -> Option<usize> {
        let mut idx = start;
        let mut in_class = false;
        while idx < slice.len() {
            let b = slice[idx];
            if b == b'\\' {
                idx += 2;
                continue;
            }
            if in_class {
                if b == b']' { in_class = false; }
            } else {
                match b {
                    b'[' => {
                        in_class = true;
                        if slice.get(idx + 1) == Some(&b'^') { idx += 1; }
                        if slice.get(idx + 1) == Some(&b']') { idx += 1; }
                    }
                    b'(' => return None,
                    b')' => return Some(idx),
                    _ => {}
                }
            }
            idx += 1;
        }
        None
    };
    let ok_delim = |b: u8| b < 0x80 && b != b'\n' && !b"^$.[]|()*+?{}\\".contains(&b);
    if bs.first() != Some(&b'(') || bs.get(1) == Some(&b'?') { return None; }
    let c1 = find_close(bs, 1)?;
    let d1 = *bs.get(c1 + 1)?;
    if !ok_delim(d1) { return None; }
    if bs.get(c1 + 2) != Some(&b'(') || bs.get(c1 + 3) == Some(&b'?') { return None; }
    let c2 = find_close(bs, c1 + 3)?;
    let d2 = *bs.get(c2 + 1)?;
    if !ok_delim(d2) { return None; }
    if bs.get(c2 + 2) != Some(&b'(') || bs.get(c2 + 3) == Some(&b'?') { return None; }
    let c3 = find_close(bs, c2 + 3)?;
    let tail_delim = if c3 + 1 == bs.len() {
        None
    } else if c3 + 2 == bs.len() {
        let d3 = bs[c3 + 1];
        if !ok_delim(d3) { return None; }
        Some(d3)
    } else {
        return None;
    };
    let mut lut1 = parse_sed_ascii_class_plus(std::str::from_utf8(&bs[1..c1]).ok()?, false)?;
    let mut lut2 = parse_sed_ascii_class_plus(std::str::from_utf8(&bs[c1 + 3..c2]).ok()?, false)?;
    let mut lut3 = parse_sed_ascii_class_plus(std::str::from_utf8(&bs[c2 + 3..c3]).ok()?, false)?;
    lut1[b'\n' as usize] = false;
    lut2[b'\n' as usize] = false;
    lut3[b'\n' as usize] = false;
    if lut1[d1 as usize] || lut2[d1 as usize] || lut2[d2 as usize] || lut3[d2 as usize] {
        return None;
    }
    if let Some(d3) = tail_delim {
        if lut3[d3 as usize] { return None; }
    }
    Some((lut1, d1, lut2, d2, lut3, tail_delim, cap_rest))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn subst_anchored_three_class_delim_rest_chunk(
    src: &[u8],
    lut1: &[bool; 256],
    d1: u8,
    lut2: &[bool; 256],
    d2: u8,
    lut3: &[bool; 256],
    tail_delim: Option<u8>,
    cap_rest: bool,
    repl: &[SubstRepl],
    dst: &mut Vec<u8>,
) -> bool {
    let plain_repl = !repl.iter().any(|p| matches!(p, SubstRepl::Case(_)));
    let lut1_neg_d1 = is_neg_single_lut(lut1, d1);
    let lut2_neg_d2 = is_neg_single_lut(lut2, d2);
    let lut3_neg_td = tail_delim.is_some_and(|d3| is_neg_single_lut(lut3, d3));
    let mut changed = false;
    let mut ls = 0usize;
    let n = src.len();
    while ls < n {
        let nl_opt = memchr::memchr(b'\n', &src[ls..]);
        let le = nl_opt.map_or(n, |r| ls + r);
        let sb = &src[ls..le];
        let p1_opt = if lut1_neg_d1 {
            memchr::memchr(d1, sb).filter(|&p| p > 0)
        } else {
            let mut p1 = 0usize;
            while p1 < sb.len() && lut1[sb[p1] as usize] { p1 += 1; }
            if p1 > 0 && sb.get(p1) == Some(&d1) { Some(p1) } else { None }
        };
        let matched = if let Some(p1) = p1_opt {
            let p2_opt = if lut2_neg_d2 {
                memchr::memchr(d2, &sb[p1 + 1..]).and_then(|rel| if rel > 0 { Some(p1 + 1 + rel) } else { None })
            } else {
                let mut p2 = p1 + 1;
                while p2 < sb.len() && lut2[sb[p2] as usize] { p2 += 1; }
                if p2 > p1 + 1 && sb.get(p2) == Some(&d2) { Some(p2) } else { None }
            };
            if let Some(p2) = p2_opt {
                let p3_opt = if lut3_neg_td {
                    let d3 = tail_delim.unwrap();
                    memchr::memchr(d3, &sb[p2 + 1..]).and_then(|rel| if rel > 0 { Some(p2 + 1 + rel) } else { None })
                } else {
                    let mut p3 = p2 + 1;
                    while p3 < sb.len() && lut3[sb[p3] as usize] { p3 += 1; }
                    if p3 > p2 + 1 && tail_delim.map_or(true, |d3| sb.get(p3) == Some(&d3)) {
                        Some(p3)
                    } else {
                        None
                    }
                };
                p3_opt.map(|p3| (p1, p2, p3))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((mp1, mp2, end3)) = matched {
            if !changed {
                dst.clear();
                dst.reserve(n);
                dst.extend_from_slice(&src[..ls]);
                changed = true;
            }
            let g1 = &sb[..mp1];
            let g2 = &sb[mp1 + 1..mp2];
            let g3 = &sb[mp2 + 1..end3];
            let g4 = if cap_rest {
                let rest_start = if tail_delim.is_some() { end3 + 1 } else { end3 };
                &sb[rest_start..]
            } else {
                b""
            };
            if plain_repl {
                for part in repl {
                    match part {
                        SubstRepl::Lit(lit) => {
                            if lit.len() == 1 { dst.push(lit[0]); } else { dst.extend_from_slice(lit); }
                        }
                        SubstRepl::Group(0) => dst.extend_from_slice(sb),
                        SubstRepl::Group(1) => dst.extend_from_slice(g1),
                        SubstRepl::Group(2) => dst.extend_from_slice(g2),
                        SubstRepl::Group(3) => dst.extend_from_slice(g3),
                        SubstRepl::Group(4) => dst.extend_from_slice(g4),
                        _ => {}
                    }
                }
            } else {
                let mut state = CaseState::default();
                for part in repl {
                    match part {
                        SubstRepl::Lit(lit) => {
                            if state.is_plain() { dst.extend_from_slice(lit); } else { push_styled_bytes(lit, &mut state, dst); }
                        }
                        SubstRepl::Group(0) => {
                            if state.is_plain() { dst.extend_from_slice(sb); } else { push_styled_bytes(sb, &mut state, dst); }
                        }
                        SubstRepl::Group(1) => {
                            if state.is_plain() { dst.extend_from_slice(g1); } else { push_styled_bytes(g1, &mut state, dst); }
                        }
                        SubstRepl::Group(2) => {
                            if state.is_plain() { dst.extend_from_slice(g2); } else { push_styled_bytes(g2, &mut state, dst); }
                        }
                        SubstRepl::Group(3) => {
                            if state.is_plain() { dst.extend_from_slice(g3); } else { push_styled_bytes(g3, &mut state, dst); }
                        }
                        SubstRepl::Group(4) => {
                            if state.is_plain() { dst.extend_from_slice(g4); } else { push_styled_bytes(g4, &mut state, dst); }
                        }
                        SubstRepl::Group(_) => {}
                        SubstRepl::Case(c) => state.apply(*c),
                    }
                }
            }
            if nl_opt.is_some() { dst.push(b'\n'); }
        } else if changed {
            let line_end_with_nl = if nl_opt.is_some() { le + 1 } else { le };
            dst.extend_from_slice(&src[ls..line_end_with_nl]);
        }
        ls = if nl_opt.is_some() { le + 1 } else { n };
    }
    changed
}

#[allow(clippy::too_many_arguments)]
pub(super) fn subst_anchored_two_class_delim_rest_chunk(
    src: &[u8],
    lut1: &[bool; 256],
    mid: u8,
    lut2: &[bool; 256],
    tail_delim: Option<u8>,
    cap_rest: bool,
    repl: &[SubstRepl],
    dst: &mut Vec<u8>,
) -> bool {
    let plain_repl = !repl.iter().any(|p| matches!(p, SubstRepl::Case(_)));
    let lut1_neg_mid = is_neg_single_lut(lut1, mid);
    let lut2_neg_td = tail_delim.is_some_and(|d2| is_neg_single_lut(lut2, d2));
    let mut changed = false;
    let mut ls = 0usize;
    let n = src.len();
    while ls < n {
        let nl_opt = memchr::memchr(b'\n', &src[ls..]);
        let le = nl_opt.map_or(n, |r| ls + r);
        let sb = &src[ls..le];
        let p_opt = if lut1_neg_mid {
            memchr::memchr(mid, sb).filter(|&p| p > 0)
        } else {
            let mut p = 0usize;
            while p < sb.len() && lut1[sb[p] as usize] {
                p += 1;
            }
            if p > 0 && sb.get(p) == Some(&mid) { Some(p) } else { None }
        };
        let matched = if let Some(p) = p_opt {
            if lut2_neg_td {
                let d2 = tail_delim.unwrap();
                memchr::memchr(d2, &sb[p + 1..])
                    .and_then(|rel| if rel > 0 { Some((p, p + 1 + rel)) } else { None })
            } else {
                let mut q = p + 1;
                while q < sb.len() && lut2[sb[q] as usize] {
                    q += 1;
                }
                if q > p + 1 && tail_delim.map_or(true, |d2| sb.get(q) == Some(&d2)) {
                    Some((p, q))
                } else {
                    None
                }
            }
        } else {
            None
        };
        if let Some((mp, end2)) = matched {
            if !changed {
                dst.clear();
                dst.reserve(n);
                dst.extend_from_slice(&src[..ls]);
                changed = true;
            }
            let g1 = &sb[..mp];
            let g2 = &sb[mp + 1..end2];
            let g3 = if cap_rest {
                let rest_start = if tail_delim.is_some() { end2 + 1 } else { end2 };
                &sb[rest_start..]
            } else {
                b""
            };
            if plain_repl {
                for part in repl {
                    match part {
                        SubstRepl::Lit(lit) => {
                            if lit.len() == 1 { dst.push(lit[0]); } else { dst.extend_from_slice(lit); }
                        }
                        SubstRepl::Group(0) => dst.extend_from_slice(sb),
                        SubstRepl::Group(1) => dst.extend_from_slice(g1),
                        SubstRepl::Group(2) => dst.extend_from_slice(g2),
                        SubstRepl::Group(3) => dst.extend_from_slice(g3),
                        _ => {}
                    }
                }
            } else {
                let mut state = CaseState::default();
                for part in repl {
                    match part {
                        SubstRepl::Lit(lit) => {
                            if state.is_plain() {
                                dst.extend_from_slice(lit);
                            } else {
                                push_styled_bytes(lit, &mut state, dst);
                            }
                        }
                        SubstRepl::Group(0) => {
                            if state.is_plain() {
                                dst.extend_from_slice(sb);
                            } else {
                                push_styled_bytes(sb, &mut state, dst);
                            }
                        }
                        SubstRepl::Group(1) => {
                            if state.is_plain() {
                                dst.extend_from_slice(g1);
                            } else {
                                push_styled_bytes(g1, &mut state, dst);
                            }
                        }
                        SubstRepl::Group(2) => {
                            if state.is_plain() {
                                dst.extend_from_slice(g2);
                            } else {
                                push_styled_bytes(g2, &mut state, dst);
                            }
                        }
                        SubstRepl::Group(3) => {
                            if state.is_plain() {
                                dst.extend_from_slice(g3);
                            } else {
                                push_styled_bytes(g3, &mut state, dst);
                            }
                        }
                        SubstRepl::Group(_) => {}
                        SubstRepl::Case(c) => state.apply(*c),
                    }
                }
            }
            if nl_opt.is_some() {
                dst.push(b'\n');
            }
        } else if changed {
            let line_end_with_nl = if nl_opt.is_some() { le + 1 } else { le };
            dst.extend_from_slice(&src[ls..line_end_with_nl]);
        }
        ls = if nl_opt.is_some() { le + 1 } else { n };
    }
    changed
}

#[inline]
fn push_repl_two_delim_known(
    parts: &[SubstRepl],
    sb: &[u8],
    ms: usize,
    mp: usize,
    me: usize,
    dst: &mut Vec<u8>,
) {
    let g1 = &sb[ms..mp];
    let g2 = &sb[mp + 1..me];
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() {
                    dst.extend_from_slice(lit);
                } else {
                    push_styled_bytes(lit, &mut state, dst);
                }
            }
            SubstRepl::Group(0) => {
                if state.is_plain() {
                    dst.extend_from_slice(&sb[ms..me]);
                } else {
                    push_styled_bytes(&sb[ms..me], &mut state, dst);
                }
            }
            SubstRepl::Group(1) => {
                if state.is_plain() {
                    dst.extend_from_slice(g1);
                } else {
                    push_styled_bytes(g1, &mut state, dst);
                }
            }
            SubstRepl::Group(2) => {
                if state.is_plain() {
                    dst.extend_from_slice(g2);
                } else {
                    push_styled_bytes(g2, &mut state, dst);
                }
            }
            SubstRepl::Group(_) => {}
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn subst_two_class_delim_cap_chunk(
    src: &[u8],
    lut1: &[bool; 256],
    mid: u8,
    lut2: &[bool; 256],
    repl: &[SubstRepl],
    global: bool,
    dst: &mut Vec<u8>,
) -> bool {
    let n = src.len();
    let mut changed = false;
    let mut min_start = 0usize;

    // Fast same-length in-place patch paths for `\2<sep>\1` and `\1<sep>\2` (1-byte sep):
    // copies the entire 256 KiB chunk once via SIMD memcpy on first hit and only patches matched spans.
    enum TwoCapSameLen {
        SwapByte(u8),
        KeepByte(u8),
    }
    let same_len_mode = match repl {
        [SubstRepl::Group(2), SubstRepl::Lit(sep), SubstRepl::Group(1)] if sep.len() == 1 => {
            Some(TwoCapSameLen::SwapByte(sep[0]))
        }
        [SubstRepl::Group(1), SubstRepl::Lit(sep), SubstRepl::Group(2)] if sep.len() == 1 => {
            Some(TwoCapSameLen::KeepByte(sep[0]))
        }
        _ => None,
    };

    if let Some(sl_mode) = same_len_mode {
        match sl_mode {
            TwoCapSameLen::SwapByte(sep) => {
                if global {
                    for mp in memchr::memchr_iter(mid, src) {
                        if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                            continue;
                        }
                        let mut ms = mp - 1;
                        while ms > min_start && lut1[src[ms - 1] as usize] {
                            ms -= 1;
                        }
                        let mut me = mp + 2;
                        while me < n && lut2[src[me] as usize] {
                            me += 1;
                        }
                        if !changed {
                            dst.clear();
                            dst.extend_from_slice(src);
                            changed = true;
                        }
                        let g2_len = me - (mp + 1);
                        dst[ms..ms + g2_len].copy_from_slice(&src[mp + 1..me]);
                        dst[ms + g2_len] = sep;
                        dst[ms + g2_len + 1..me].copy_from_slice(&src[ms..mp]);
                        min_start = me;
                    }
                } else {
                    let mut search_pos = 0usize;
                    while search_pos < n {
                        let Some(rel) = memchr::memchr(mid, &src[search_pos..]) else { break };
                        let mp = search_pos + rel;
                        if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                            search_pos = mp + 1;
                            continue;
                        }
                        let mut ms = mp - 1;
                        while ms > min_start && lut1[src[ms - 1] as usize] {
                            ms -= 1;
                        }
                        let mut me = mp + 2;
                        while me < n && lut2[src[me] as usize] {
                            me += 1;
                        }
                        if !changed {
                            dst.clear();
                            dst.extend_from_slice(src);
                            changed = true;
                        }
                        let g2_len = me - (mp + 1);
                        dst[ms..ms + g2_len].copy_from_slice(&src[mp + 1..me]);
                        dst[ms + g2_len] = sep;
                        dst[ms + g2_len + 1..me].copy_from_slice(&src[ms..mp]);
                        match memchr::memchr(b'\n', &src[me..]) {
                            Some(r) => {
                                let nl_next = me + r + 1;
                                min_start = nl_next;
                                search_pos = nl_next;
                            }
                            None => break,
                        }
                    }
                }
            }
            TwoCapSameLen::KeepByte(sep) => {
                if global {
                    for mp in memchr::memchr_iter(mid, src) {
                        if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                            continue;
                        }
                        let mut me = mp + 2;
                        while me < n && lut2[src[me] as usize] {
                            me += 1;
                        }
                        if !changed {
                            dst.clear();
                            dst.extend_from_slice(src);
                            changed = true;
                        }
                        dst[mp] = sep;
                        min_start = me;
                    }
                } else {
                    let mut search_pos = 0usize;
                    while search_pos < n {
                        let Some(rel) = memchr::memchr(mid, &src[search_pos..]) else { break };
                        let mp = search_pos + rel;
                        if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                            search_pos = mp + 1;
                            continue;
                        }
                        let mut me = mp + 2;
                        while me < n && lut2[src[me] as usize] {
                            me += 1;
                        }
                        if !changed {
                            dst.clear();
                            dst.extend_from_slice(src);
                            changed = true;
                        }
                        dst[mp] = sep;
                        match memchr::memchr(b'\n', &src[me..]) {
                            Some(r) => {
                                let nl_next = me + r + 1;
                                min_start = nl_next;
                                search_pos = nl_next;
                            }
                            None => break,
                        }
                    }
                }
            }
        }
        return changed;
    }

    let plain_repl = !repl.iter().any(|p| matches!(p, SubstRepl::Case(_)));
    let mut write_pos = 0usize;
    let emit_match = |ms: usize, mp: usize, me: usize, dst: &mut Vec<u8>, changed: &mut bool, write_pos: &mut usize| {
        if !*changed {
            dst.clear();
            dst.reserve(n);
            *changed = true;
        }
        dst.extend_from_slice(&src[*write_pos..ms]);
        if plain_repl {
            let g1 = &src[ms..mp];
            let g2 = &src[mp + 1..me];
            for p in repl {
                match p {
                    SubstRepl::Lit(lit) => {
                        if lit.len() == 1 { dst.push(lit[0]); } else { dst.extend_from_slice(lit); }
                    }
                    SubstRepl::Group(0) => dst.extend_from_slice(&src[ms..me]),
                    SubstRepl::Group(1) => dst.extend_from_slice(g1),
                    SubstRepl::Group(2) => dst.extend_from_slice(g2),
                    _ => {}
                }
            }
        } else {
            push_repl_two_delim_known(repl, src, ms, mp, me, dst);
        }
        *write_pos = me;
    };

    if global {
        for mp in memchr::memchr_iter(mid, src) {
            if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                continue;
            }
            let mut ms = mp - 1;
            while ms > min_start && lut1[src[ms - 1] as usize] {
                ms -= 1;
            }
            let mut me = mp + 2;
            while me < n && lut2[src[me] as usize] {
                me += 1;
            }
            emit_match(ms, mp, me, dst, &mut changed, &mut write_pos);
            min_start = me;
        }
    } else {
        let mut search_pos = 0usize;
        while search_pos < n {
            let Some(rel) = memchr::memchr(mid, &src[search_pos..]) else { break };
            let mp = search_pos + rel;
            if mp <= min_start || mp + 1 >= n || !lut1[src[mp - 1] as usize] || !lut2[src[mp + 1] as usize] {
                search_pos = mp + 1;
                continue;
            }
            let mut ms = mp - 1;
            while ms > min_start && lut1[src[ms - 1] as usize] {
                ms -= 1;
            }
            let mut me = mp + 2;
            while me < n && lut2[src[me] as usize] {
                me += 1;
            }
            emit_match(ms, mp, me, dst, &mut changed, &mut write_pos);
            match memchr::memchr(b'\n', &src[me..]) {
                Some(r) => {
                    let nl_next = me + r + 1;
                    min_start = nl_next;
                    search_pos = nl_next;
                }
                None => break,
            }
        }
    }
    if changed {
        dst.extend_from_slice(&src[write_pos..]);
    }
    changed
}

/// Matches `(CLASS1)D1(CLASS2)D2(CLASS3)` where each `CLASS` is an ASCII `[...]+` / `[^...]+` /
/// `\d+` class accepted by `parse_sed_ascii_class_plus`, `D1`/`D2` are single plain ASCII
/// delimiter bytes with `!lut1[D1]` and `!lut2[D2]` (guaranteeing exact greedy leftmost-first
/// matching without regex engine overhead).
pub(super) fn parse_sed_three_class_delim_cap(
    fast: &FastRegex,
    repl: &[SubstRepl],
) -> Option<(Box<[bool; 256]>, u8, Box<[bool; 256]>, u8, Box<[bool; 256]>)> {
    if fast.icase || repl.iter().any(|p| matches!(p, SubstRepl::Group(g) if *g > 3)) {
        return None;
    }
    let bs = fast.raw_pat.as_bytes();
    let scan_group = |open: usize| -> Option<usize> {
        if bs.get(open) != Some(&b'(') || bs.get(open + 1) == Some(&b'?') {
            return None;
        }
        let mut i = open + 1;
        let mut in_class = false;
        while i < bs.len() {
            let b = bs[i];
            if b == b'\\' {
                i += 2;
                continue;
            }
            if in_class {
                if b == b']' { in_class = false; }
            } else {
                match b {
                    b'[' => {
                        in_class = true;
                        if bs.get(i + 1) == Some(&b'^') { i += 1; }
                        if bs.get(i + 1) == Some(&b']') { i += 1; }
                    }
                    b'(' => return None,
                    b')' => return Some(i),
                    _ => {}
                }
            }
            i += 1;
        }
        None
    };
    let close1 = scan_group(0)?;
    let &d1 = bs.get(close1 + 1)?;
    if d1 >= 0x80 || d1 == b'\n' || b"^$.[]|()*+?{}\\".contains(&d1) {
        return None;
    }
    let close2 = scan_group(close1 + 2)?;
    let &d2 = bs.get(close2 + 1)?;
    if d2 >= 0x80 || d2 == b'\n' || b"^$.[]|()*+?{}\\".contains(&d2) {
        return None;
    }
    let close3 = scan_group(close2 + 2)?;
    if close3 + 1 != bs.len() {
        return None;
    }
    let g1_str = std::str::from_utf8(&bs[1..close1]).ok()?;
    let g2_str = std::str::from_utf8(&bs[close1 + 3..close2]).ok()?;
    let g3_str = std::str::from_utf8(&bs[close2 + 3..close3]).ok()?;
    let mut lut1 = parse_sed_ascii_class_plus(g1_str, false)?;
    let mut lut2 = parse_sed_ascii_class_plus(g2_str, false)?;
    let mut lut3 = parse_sed_ascii_class_plus(g3_str, false)?;
    lut1[b'\n' as usize] = false;
    lut2[b'\n' as usize] = false;
    lut3[b'\n' as usize] = false;
    if lut1[d1 as usize] || lut2[d2 as usize] {
        return None;
    }
    Some((lut1, d1, lut2, d2, lut3))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn push_repl_three_delim_known(
    parts: &[SubstRepl],
    sb: &[u8],
    ms: usize,
    mp1: usize,
    mp2: usize,
    me: usize,
    dst: &mut Vec<u8>,
) {
    let g1 = &sb[ms..mp1];
    let g2 = &sb[mp1 + 1..mp2];
    let g3 = &sb[mp2 + 1..me];
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() { dst.extend_from_slice(lit); } else { push_styled_bytes(lit, &mut state, dst); }
            }
            SubstRepl::Group(0) => {
                if state.is_plain() { dst.extend_from_slice(&sb[ms..me]); } else { push_styled_bytes(&sb[ms..me], &mut state, dst); }
            }
            SubstRepl::Group(1) => {
                if state.is_plain() { dst.extend_from_slice(g1); } else { push_styled_bytes(g1, &mut state, dst); }
            }
            SubstRepl::Group(2) => {
                if state.is_plain() { dst.extend_from_slice(g2); } else { push_styled_bytes(g2, &mut state, dst); }
            }
            SubstRepl::Group(3) => {
                if state.is_plain() { dst.extend_from_slice(g3); } else { push_styled_bytes(g3, &mut state, dst); }
            }
            SubstRepl::Group(_) => {}
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn subst_three_class_delim_cap_chunk(
    src: &[u8],
    lut1: &[bool; 256],
    d1: u8,
    lut2: &[bool; 256],
    d2: u8,
    lut3: &[bool; 256],
    repl: &[SubstRepl],
    global: bool,
    dst: &mut Vec<u8>,
) -> bool {
    let plain_repl = !repl.iter().any(|p| matches!(p, SubstRepl::Case(_)));
    let mut changed = false;
    let mut write_pos = 0usize;
    let mut min_start = 0usize;
    let n = src.len();
    let emit_match = |ms: usize, mp1: usize, mp2: usize, me: usize, dst: &mut Vec<u8>, changed: &mut bool, write_pos: &mut usize| {
        if !*changed {
            dst.clear();
            dst.reserve(n);
            *changed = true;
        }
        dst.extend_from_slice(&src[*write_pos..ms]);
        if plain_repl {
            let g1 = &src[ms..mp1];
            let g2 = &src[mp1 + 1..mp2];
            let g3 = &src[mp2 + 1..me];
            for p in repl {
                match p {
                    SubstRepl::Lit(lit) => {
                        if lit.len() == 1 { dst.push(lit[0]); } else { dst.extend_from_slice(lit); }
                    }
                    SubstRepl::Group(0) => dst.extend_from_slice(&src[ms..me]),
                    SubstRepl::Group(1) => dst.extend_from_slice(g1),
                    SubstRepl::Group(2) => dst.extend_from_slice(g2),
                    SubstRepl::Group(3) => dst.extend_from_slice(g3),
                    _ => {}
                }
            }
        } else {
            push_repl_three_delim_known(repl, src, ms, mp1, mp2, me, dst);
        }
        *write_pos = me;
    };
    if global {
        for mp1 in memchr::memchr_iter(d1, src) {
            if mp1 <= min_start || mp1 + 3 >= n || !lut1[src[mp1 - 1] as usize] || !lut2[src[mp1 + 1] as usize] {
                continue;
            }
            let mut mp2 = mp1 + 2;
            while mp2 < n && lut2[src[mp2] as usize] {
                mp2 += 1;
            }
            if mp2 + 1 >= n || src[mp2] != d2 || !lut3[src[mp2 + 1] as usize] {
                continue;
            }
            let mut ms = mp1 - 1;
            while ms > min_start && lut1[src[ms - 1] as usize] {
                ms -= 1;
            }
            let mut me = mp2 + 2;
            while me < n && lut3[src[me] as usize] {
                me += 1;
            }
            emit_match(ms, mp1, mp2, me, dst, &mut changed, &mut write_pos);
            min_start = me;
        }
    } else {
        let mut search_pos = 0usize;
        while search_pos < n {
            let Some(rel) = memchr::memchr(d1, &src[search_pos..]) else { break };
            let mp1 = search_pos + rel;
            if mp1 <= min_start || mp1 + 3 >= n || !lut1[src[mp1 - 1] as usize] || !lut2[src[mp1 + 1] as usize] {
                search_pos = mp1 + 1;
                continue;
            }
            let mut mp2 = mp1 + 2;
            while mp2 < n && lut2[src[mp2] as usize] {
                mp2 += 1;
            }
            if mp2 + 1 >= n || src[mp2] != d2 || !lut3[src[mp2 + 1] as usize] {
                search_pos = mp1 + 1;
                continue;
            }
            let mut ms = mp1 - 1;
            while ms > min_start && lut1[src[ms - 1] as usize] {
                ms -= 1;
            }
            let mut me = mp2 + 2;
            while me < n && lut3[src[me] as usize] {
                me += 1;
            }
            emit_match(ms, mp1, mp2, me, dst, &mut changed, &mut write_pos);
            match memchr::memchr(b'\n', &src[me..]) {
                Some(r) => {
                    let nl_next = me + r + 1;
                    min_start = nl_next;
                    search_pos = nl_next;
                }
                None => break,
            }
        }
    }
    if changed {
        dst.extend_from_slice(&src[write_pos..]);
    }
    changed
}

#[inline]
pub(super) fn push_repl_two_delim_cap(
    parts: &[SubstRepl],
    sb: &[u8],
    ms: usize,
    me: usize,
    pre: usize,
    mid: u8,
    suf: usize,
    dst: &mut Vec<u8>,
) {
    let inner = &sb[ms + pre..me - suf];
    let split = memchr::memchr(mid, inner).unwrap_or(inner.len());
    let g1 = &inner[..split];
    let g2 = if split < inner.len() { &inner[split + 1..] } else { b"" };
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() {
                    dst.extend_from_slice(lit);
                } else {
                    push_styled_bytes(lit, &mut state, dst);
                }
            }
            SubstRepl::Group(0) => {
                if state.is_plain() {
                    dst.extend_from_slice(&sb[ms..me]);
                } else {
                    push_styled_bytes(&sb[ms..me], &mut state, dst);
                }
            }
            SubstRepl::Group(1) => {
                if state.is_plain() {
                    dst.extend_from_slice(g1);
                } else {
                    push_styled_bytes(g1, &mut state, dst);
                }
            }
            SubstRepl::Group(2) => {
                if state.is_plain() {
                    dst.extend_from_slice(g2);
                } else {
                    push_styled_bytes(g2, &mut state, dst);
                }
            }
            SubstRepl::Group(_) => {}
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

#[inline]
pub(super) fn push_repl_fixed_cap(parts: &[SubstRepl], sb: &[u8], ms: usize, me: usize, pre: usize, suf: usize, dst: &mut Vec<u8>) {
    let mut state = CaseState::default();
    for p in parts {
        match p {
            SubstRepl::Lit(lit) => {
                if state.is_plain() {
                    dst.extend_from_slice(lit);
                } else {
                    push_styled_bytes(lit, &mut state, dst);
                }
            }
            SubstRepl::Group(0) => {
                if state.is_plain() {
                    dst.extend_from_slice(&sb[ms..me]);
                } else {
                    push_styled_bytes(&sb[ms..me], &mut state, dst);
                }
            }
            SubstRepl::Group(1) => {
                let slice = &sb[ms + pre..me - suf];
                if state.is_plain() {
                    dst.extend_from_slice(slice);
                } else {
                    push_styled_bytes(slice, &mut state, dst);
                }
            }
            SubstRepl::Group(_) => {}
            SubstRepl::Case(c) => state.apply(*c),
        }
    }
}

/// True when `fast` can safely be searched across a whole 256 KiB multi-line chunk without
/// changing match positions vs per-line execution (cannot match empty or `\n`, has no `.`,
/// no anchors, no negated or POSIX classes, no control bytes `< 0x20`, no inline flags, and
/// only explicitly newline-free escapes).
pub(super) fn is_re_chunk_safe(fast: &FastRegex) -> bool {
    if fast.raw_pat.is_empty() || fast.utf8.is_match(b"") || fast.utf8.is_match(b"\n") {
        return false;
    }
    let bs = fast.raw_pat.as_bytes();
    let mut i = 0;
    while i < bs.len() {
        let b = bs[i];
        if b < 0x20 || matches!(b, b'^' | b'$' | b'.') {
            return false;
        }
        if (b == b'(' && bs.get(i + 1) == Some(&b'?')) || (b == b'[' && bs.get(i + 1) == Some(&b':')) {
            return false;
        }
        if b == b'\\' {
            i += 1;
            let Some(&next) = bs.get(i) else { return false };
            if !matches!(
                next,
                b'd' | b'w' | b'S' | b'\\' | b'.' | b'+' | b'*' | b'?' | b'(' | b')'
                    | b'[' | b']' | b'{' | b'}' | b'|' | b'^' | b'$' | b'/' | b'-'
                    | b',' | b'=' | b':' | b'_'
            ) {
                return false;
            }
        }
        i += 1;
    }
    true
}

/// Fast 256 KiB chunked streaming path for single unconditional `y/src/dst/`
/// (both ASCII in-place LUT and self-synchronizing UTF-8 lead-byte scan).
#[allow(clippy::too_many_arguments)]
pub(super) fn try_fast_trans(
    cmds: &[Cmd],
    quiet: bool,
    sep: u8,
    files: &[Option<PathBuf>],
    stdin: Option<File>,
    out: &mut dyn Write,
    io: &Io,
    abort_on_read_err: bool,
) -> Option<Result<i32, String>> {
    if sep != b'\n' || quiet || cmds.len() != 1 {
        return None;
    }
    let c = &cmds[0];
    if c.addr.start.is_some() || c.addr.negate {
        return None;
    }
    let tm = match &c.action {
        Action::Trans(tm) => tm,
        _ => return None,
    };
    if let Some(lut) = tm.ascii_lut {
        if lut[b'\n' as usize] != b'\n' {
            return None;
        }
        let mut stdin = stdin;
        let mut buf = vec![0u8; 256 * 1024];
        let mut had_read_err = false;
        let mut unterminated_out = false;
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
            let mut last_byte: Option<u8> = None;
            loop {
                let n = match raw_rd.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Some(Err(crate::shell::io_err_text(&e))),
                };
                if unterminated_out {
                    if let Err(e) = out.write_all(b"\n") {
                        return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                    }
                    unterminated_out = false;
                }
                for b in &mut buf[..n] {
                    *b = lut[*b as usize];
                }
                last_byte = Some(buf[n - 1]);
                if let Err(e) = out.write_all(&buf[..n]) {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
            }
            if last_byte.is_some_and(|b| b != b'\n') {
                unterminated_out = true;
            }
        }
        return Some(match out.flush() {
            Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
            Err(e) if is_broken_pipe(&e) => Ok(141),
            Err(e) => Err(e.to_string()),
        });
    }
    // UTF-8 chunked `y///`: UTF-8 is self-synchronizing (lead bytes never appear as continuation
    // bytes), so filtering with `lead_hit[256]` skips non-matching bytes at full memory bandwidth.
    if tm.pairs.iter().any(|&(f, _)| f == '\n') {
        return None;
    }
    let mut lead_hit = [false; 256];
    let mut rules: Vec<([u8; 4], u8, [u8; 4], u8)> = Vec::with_capacity(tm.pairs.len());
    for &(fc, tc) in tm.pairs.iter().rev() {
        let mut fb = [0u8; 4];
        let fl = fc.encode_utf8(&mut fb).len() as u8;
        if rules.iter().any(|&(sb, sl, _, _)| sl == fl && sb[..sl as usize] == fb[..fl as usize]) {
            continue;
        }
        let mut tb = [0u8; 4];
        let tl = tc.encode_utf8(&mut tb).len() as u8;
        lead_hit[fb[0] as usize] = true;
        rules.push((fb, fl, tb, tl));
    }
    let mut stdin = stdin;
    let mut buf = vec![0u8; 256 * 1024];
    let mut out_chunk: Vec<u8> = Vec::with_capacity(256 * 1024 + 4096);
    let mut had_read_err = false;
    let mut unterminated_out = false;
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
        let mut last_byte: Option<u8> = None;
        while !eof || valid > 0 {
            while !eof && valid < buf.len() {
                match raw_rd.read(&mut buf[valid..]) {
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
            } else if let Some(nl) = memchr::memrchr(b'\n', &buf[..valid]) {
                nl + 1
            } else {
                // Keep up to 3 trailing bytes in case a multibyte UTF-8 sequence straddles the chunk.
                let mut c = valid.saturating_sub(3);
                while c > 0 && (buf[c] & 0xC0) == 0x80 {
                    c -= 1;
                }
                if c == 0 { valid } else { c }
            };
            if unterminated_out {
                if let Err(e) = out.write_all(b"\n") {
                    return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
                }
                unterminated_out = false;
            }
            let chunk = &buf[..cut];
            out_chunk.clear();
            let mut copy_from = 0usize;
            let mut i = 0usize;
            while i < chunk.len() {
                let b = chunk[i];
                if !lead_hit[b as usize] {
                    i += 1;
                    continue;
                }
                let mut matched = false;
                for &(ref sb, sl, ref tb, tl) in &rules {
                    let sl = sl as usize;
                    if sb[0] == b && i + sl <= chunk.len() && chunk[i..i + sl] == sb[..sl] {
                        out_chunk.extend_from_slice(&chunk[copy_from..i]);
                        out_chunk.extend_from_slice(&tb[..tl as usize]);
                        i += sl;
                        copy_from = i;
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    i += 1;
                }
            }
            let wr = if copy_from == 0 {
                out.write_all(chunk)
            } else {
                out_chunk.extend_from_slice(&chunk[copy_from..]);
                out.write_all(&out_chunk)
            };
            if let Err(e) = wr {
                return Some(if is_broken_pipe(&e) { Ok(141) } else { Err(e.to_string()) });
            }
            if !chunk.is_empty() {
                last_byte = Some(chunk[chunk.len() - 1]);
            }
            if cut < valid {
                buf.copy_within(cut..valid, 0);
            }
            valid -= cut;
        }
        if last_byte.is_some_and(|b| b != b'\n') {
            unterminated_out = true;
        }
    }
    Some(match out.flush() {
        Ok(()) => Ok(if had_read_err { 2 } else { 0 }),
        Err(e) if is_broken_pipe(&e) => Ok(141),
        Err(e) => Err(e.to_string()),
    })
}
