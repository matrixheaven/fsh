use super::*;

// ===================================================================== runtime

pub(super) type Arr = Rc<RefCell<OrdMap>>;

thread_local! {
    static NUM_KEYS: Vec<Rc<str>> = (0..=64).map(|i| Rc::from(i.to_string())).collect();
}

#[inline]
pub(super) fn num_key_rc(i: usize) -> Rc<str> {
    if i <= 64 {
        NUM_KEYS.with(|v| v[i].clone())
    } else {
        Rc::from(i.to_string())
    }
}

/// Regex-free SIMD fast matcher for `PREFIX(CLASS+)SUFFIX` / `PREFIXCLASS+SUFFIX`
/// where `PREFIX` is non-empty literal ASCII, `CLASS` is a positive ASCII character class,
/// and optional `SUFFIX` is literal ASCII whose first byte is not in `CLASS`.
pub(super) struct AwkPrefixClassCap {
    pub(super) prefix: Box<[u8]>,
    pub(super) finder: memchr::memmem::Finder<'static>,
    pub(super) lut: [bool; 256],
    pub(super) min_len: usize,
    pub(super) suffix: Box<[u8]>,
    pub(super) has_cap: bool,
}

impl AwkPrefixClassCap {
    #[inline]
    pub(super) fn find_at(&self, sb: &[u8], mut pos: usize) -> Option<(usize, usize)> {
        let pre_len = self.prefix.len();
        let suf_len = self.suffix.len();
        while pos + pre_len <= sb.len() {
            let rel = self.finder.find(&sb[pos..])?;
            let ms = pos + rel;
            let cap_start = ms + pre_len;
            let mut cap_end = cap_start;
            while cap_end < sb.len() && self.lut[sb[cap_end] as usize] {
                cap_end += 1;
            }
            if cap_end - cap_start >= self.min_len
                && (suf_len == 0 || sb[cap_end..].starts_with(&self.suffix))
            {
                return Some((ms, cap_end + suf_len));
            }
            pos = ms + 1;
        }
        None
    }
}

fn parse_awk_prefix_class_cap(src: &str, icase: bool) -> Option<AwkPrefixClassCap> {
    if icase || src.is_empty() || !src.is_ascii() {
        return None;
    }
    let b = src.as_bytes();
    let is_meta = |c: u8| matches!(c, b'^' | b'$' | b'.' | b'[' | b']' | b'(' | b')' | b'|' | b'*' | b'+' | b'?' | b'{' | b'}' | b'\\');
    let mut i = 0usize;
    while i < b.len() && !is_meta(b[i]) {
        i += 1;
    }
    // Check if the last prefix char had a quantifier (`a+`) — reject if next is `*`/`+`/`?`/`{`.
    if i == 0 || i >= b.len() || matches!(b[i], b'*' | b'+' | b'?' | b'{') {
        return None;
    }
    let prefix = b[..i].to_vec();
    let has_cap = if b[i] == b'(' {
        i += 1;
        if i < b.len() && b[i] == b'?' {
            return None;
        }
        true
    } else {
        false
    };
    if i >= b.len() {
        return None;
    }
    let mut lut = [false; 256];
    if b[i] == b'[' {
        i += 1;
        if i >= b.len() || b[i] == b'^' {
            return None;
        }
        let start_c = i;
        while i < b.len() {
            if b[i] == b']' && i > start_c {
                i += 1;
                break;
            }
            if b[i] == b'[' && i + 1 < b.len() && b[i + 1] == b':' {
                // Reject POSIX classes inside brackets here (let regex handle rare [:...:])
                return None;
            }
            if b[i] == b'\\' {
                return None;
            }
            if i + 2 < b.len() && b[i + 1] == b'-' && b[i + 2] != b']' {
                let lo = b[i];
                let hi = b[i + 2];
                if lo > hi || hi >= 0x80 {
                    return None;
                }
                for c in lo..=hi {
                    lut[c as usize] = true;
                }
                i += 3;
            } else {
                lut[b[i] as usize] = true;
                i += 1;
            }
        }
        if b.get(i.wrapping_sub(1)) != Some(&b']') {
            return None;
        }
    } else if b[i] == b'\\' && i + 1 < b.len() {
        match b[i + 1] {
            b'd' => {
                for c in b'0'..=b'9' {
                    lut[c as usize] = true;
                }
            }
            b'w' => {
                for c in b'0'..=b'9' { lut[c as usize] = true; }
                for c in b'A'..=b'Z' { lut[c as usize] = true; }
                for c in b'a'..=b'z' { lut[c as usize] = true; }
                lut[b'_' as usize] = true;
            }
            _ => return None,
        }
        i += 2;
    } else {
        return None;
    }
    let min_len = match b.get(i).copied() {
        Some(b'+') => {
            i += 1;
            1usize
        }
        Some(b'*') => {
            i += 1;
            0usize
        }
        _ => return None,
    };
    if has_cap {
        if b.get(i) != Some(&b')') {
            return None;
        }
        i += 1;
    }
    let suf_start = i;
    while i < b.len() {
        if is_meta(b[i]) {
            return None;
        }
        i += 1;
    }
    let suffix = b[suf_start..].to_vec();
    if let Some(&first_suf) = suffix.first() {
        if lut[first_suf as usize] {
            return None;
        }
    }
    let finder = memchr::memmem::Finder::new(&prefix).into_owned();
    Some(AwkPrefixClassCap {
        prefix: prefix.into_boxed_slice(),
        finder,
        lut,
        min_len,
        suffix: suffix.into_boxed_slice(),
        has_cap,
    })
}

pub(super) struct AwkRegex {
    pub(super) re: Regex,
    pub(super) posix_alts: Option<(usize, Vec<(Regex, Vec<usize>)>)>,
    /// For each branch in `posix_alts`, optional `(first_byte, anchored_re)` used when a
    /// previous branch already matched at `pos` so later branches only check at `pos`.
    pub(super) anchored_alts: Option<Vec<(Option<u8>, Option<Regex>)>>,
    pub(super) fixed_cap1: Option<(usize, usize)>,
    /// Two-group fixed-delimiter fast path: `(prefix_len, delim_bytes, suffix_len)` for
    /// `PREFIX(CLASS+)DELIM(INNER2)SUFFIX` where `CLASS` cannot match `DELIM[0]`.
    pub(super) fixed_cap2: Option<(usize, Vec<u8>, usize)>,
    pub(super) ascii_class_plus: Option<(Box<[bool; 256]>, bool)>,
    pub(super) prefix_class_cap: Option<Box<AwkPrefixClassCap>>,
    pub(super) cap_locs: RefCell<Option<regex::CaptureLocations>>,
}

impl AwkRegex {
    #[inline]
    pub(super) fn is_match(&self, s: &str) -> bool {
        if let Some(ref pcc) = self.prefix_class_cap {
            return pcc.find_at(s.as_bytes(), 0).is_some();
        }
        self.re.is_match(s)
    }

    #[inline]
    pub(super) fn find_posix(&self, s: &str) -> Option<(usize, usize)> {
        self.find_at_posix(s, 0)
    }

    #[inline]
    pub(super) fn find_at_posix(&self, s: &str, pos: usize) -> Option<(usize, usize)> {
        if let Some(ref pcc) = self.prefix_class_cap {
            return pcc.find_at(s.as_bytes(), pos);
        }
        let Some((_, ref alts)) = self.posix_alts else {
            return self.re.find_at(s, pos).map(|m| (m.start(), m.end()));
        };
        let anc = self.anchored_alts.as_deref();
        let mut best: Option<(usize, usize)> = None;
        for (idx, (b, _)) in alts.iter().enumerate() {
            if let Some(cur) = best {
                if cur.0 == pos {
                    if let Some((fb, ref are)) = anc.and_then(|v| v.get(idx)) {
                        if let Some(byte) = fb {
                            if pos >= s.len() || s.as_bytes()[pos] != *byte {
                                continue;
                            }
                        }
                        if let Some(are) = are {
                            if let Some(m) = are.find(&s[pos..]) {
                                let end = pos + m.end();
                                if end > cur.1 {
                                    best = Some((pos, end));
                                }
                            }
                            continue;
                        }
                    }
                }
            }
            if let Some(m) = b.find_at(s, pos) {
                let cand = (m.start(), m.end());
                best = match best {
                    None => Some(cand),
                    Some(cur) if cand.0 < cur.0 || (cand.0 == cur.0 && cand.1 > cur.1) => Some(cand),
                    cur => cur,
                };
            }
        }
        best
    }

    #[inline]
    pub(super) fn captures_posix_spans(&self, s: &str) -> Option<Vec<Option<(usize, usize)>>> {
        self.captures_at_posix_spans(s, 0)
    }

    #[inline]
    pub(super) fn captures_at_posix_spans(&self, s: &str, pos: usize) -> Option<Vec<Option<(usize, usize)>>> {
        let Some((total_caps, ref alts)) = self.posix_alts else {
            let mut locs = self.re.capture_locations();
            self.re.captures_read_at(&mut locs, s, pos)?;
            let n = locs.len();
            let mut out = Vec::with_capacity(n);
            for g in 0..n {
                out.push(locs.get(g));
            }
            return Some(out);
        };
        let mut best: Option<Vec<Option<(usize, usize)>>> = None;
        let mut cand: Vec<Option<(usize, usize)>> = vec![None; total_caps];
        for (b, map) in alts {
            let mut locs = b.capture_locations();
            let Some(m) = b.captures_read_at(&mut locs, s, pos) else {
                continue;
            };
            cand.fill(None);
            for (li, &gi) in map.iter().enumerate() {
                cand[gi] = locs.get(li);
            }
            let better = match &best {
                None => true,
                Some(cur) => {
                    let (bs, be) = cur[0].unwrap();
                    if m.start() != bs {
                        m.start() < bs
                    } else if m.end() != be {
                        m.end() > be
                    } else {
                        let n = total_caps.min(cur.len());
                        let mut res = false;
                        for g in 1..n {
                            match (cand[g], cur[g]) {
                                (Some((cs, ce)), Some((os, oe))) if (ce - cs) != (oe - os) => {
                                    res = (ce - cs) > (oe - os);
                                    break;
                                }
                                (Some(_), None) => {
                                    res = true;
                                    break;
                                }
                                (None, Some(_)) => {
                                    res = false;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        res
                    }
                }
            };
            if better {
                best = Some(cand.clone());
            }
        }
        best
    }
}

fn awk_single_fixed_cap1(rust_pat: &str, icase: bool) -> Option<(usize, usize)> {
    if icase {
        return None;
    }
    let bs = rust_pat.as_bytes();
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
    let suffix = &bs[close + 1..];
    if suffix.iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b)) {
        return None;
    }
    Some((open, suffix.len()))
}

fn awk_two_fixed_cap2(rust_pat: &str, icase: bool) -> Option<(usize, Vec<u8>, usize)> {
    if icase {
        return None;
    }
    let bs = rust_pat.as_bytes();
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
    let find_group_close = |start: usize| -> Option<usize> {
        let mut i = start;
        let mut in_class = false;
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
                    b')' => return Some(i),
                    _ => {}
                }
            }
            i += 1;
        }
        None
    };
    let close1 = find_group_close(open1 + 1)?;
    let inner1 = &rust_pat[open1 + 1..close1];
    let (lut1, _) = parse_ascii_class_plus(inner1, false)?;
    let mut open2 = None;
    for (i, &b) in bs.iter().enumerate().skip(close1 + 1) {
        if b == b'(' {
            open2 = Some(i);
            break;
        }
        if b >= 0x80 || b == b'\n' || b"^$.[]|)*+?{}\\".contains(&b) {
            return None;
        }
    }
    let open2 = open2?;
    let delim = &bs[close1 + 1..open2];
    if delim.is_empty() || lut1[delim[0] as usize] {
        return None;
    }
    if bs.get(open2 + 1) == Some(&b'?') {
        return None;
    }
    let close2 = find_group_close(open2 + 1)?;
    let suffix = &bs[close2 + 1..];
    if suffix.iter().any(|&b| b == b'\n' || b"^$.[]|()*+?{}\\".contains(&b)) {
        return None;
    }
    Some((open1, delim.to_vec(), suffix.len()))
}

fn alt_required_first_byte(alt: &str, icase: bool) -> Option<u8> {
    if icase {
        return None;
    }
    let mut s = alt;
    // Strip outer grouping parens (top-level `|` was already expanded by `expand_posix_alts`).
    while let Some(rest) = s.strip_prefix('(') {
        if rest.starts_with('?') {
            return None;
        }
        s = rest;
    }
    let bs = s.as_bytes();
    let &b = bs.first()?;
    if b >= 0x80 || b"^$.[]|()*+?{\\".contains(&b) {
        return None;
    }
    if matches!(bs.get(1), Some(b'?' | b'*' | b'{')) {
        return None;
    }
    Some(b)
}

/// Expand AWK/gawk numeric regex escapes (`\xHH` 1-2 hex digits and `\OOO` 1-3 octal digits)
/// before ERE parsing, preserving `\\` so `\\x27` / `\\047` stay escaped.
fn awk_expand_num_escapes(src: &str) -> std::borrow::Cow<'_, str> {
    if !src.contains('\\') {
        return std::borrow::Cow::Borrowed(src);
    }
    let cs: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut raw_bytes: Vec<u8> = Vec::new();
    let flush_raw = |raw: &mut Vec<u8>, out: &mut String| {
        if !raw.is_empty() {
            let decoded = bytes_to_awk_str(raw);
            for ch in decoded.chars() {
                if ch == '\\' {
                    out.push('\\');
                    out.push('\\');
                } else {
                    out.push(ch);
                }
            }
            raw.clear();
        }
    };
    let mut i = 0usize;
    while i < cs.len() {
        if cs[i] == '\\' && i + 1 < cs.len() {
            match cs[i + 1] {
                '\\' => {
                    flush_raw(&mut raw_bytes, &mut out);
                    out.push('\\');
                    out.push('\\');
                    i += 2;
                    continue;
                }
                'x' => {
                    let mut j = i + 2;
                    let mut v = 0u32;
                    let mut k = 0;
                    while k < 2 && j < cs.len() {
                        if let Some(d) = cs[j].to_digit(16) {
                            v = (v << 4) | d;
                            j += 1;
                            k += 1;
                        } else {
                            break;
                        }
                    }
                    if k > 0 {
                        raw_bytes.push((v & 0xff) as u8);
                        i = j;
                        continue;
                    }
                }
                '0'..='7' => {
                    let mut j = i + 1;
                    let mut v = 0u32;
                    let mut k = 0;
                    while k < 3 && j < cs.len() {
                        if let Some(d) = cs[j].to_digit(8) {
                            v = (v << 3) | d;
                            j += 1;
                            k += 1;
                        } else {
                            break;
                        }
                    }
                    raw_bytes.push((v & 0xff) as u8);
                    i = j;
                    continue;
                }
                _ => {}
            }
            flush_raw(&mut raw_bytes, &mut out);
            out.push('\\');
            out.push(cs[i + 1]);
            i += 2;
            continue;
        }
        flush_raw(&mut raw_bytes, &mut out);
        out.push(cs[i]);
        i += 1;
    }
    flush_raw(&mut raw_bytes, &mut out);
    std::borrow::Cow::Owned(out)
}

/// Convert an AWK/gawk ERE (already passed through `awk_expand_num_escapes`) into Rust `regex`
/// syntax. Unlike POSIX `grep`, AWK interprets C/gawk escapes both outside and inside `[...]`
/// (`\a \b \f \n \r \t \v`, `\]`, `\-`, `\^`, `\\`, `\/`) and never treats `[!a]` as negation.
fn awk_ere_to_rust_inner(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut o = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < c.len() {
        match c[i] {
            '\\' if i + 1 < c.len() => {
                match c[i + 1] {
                    '<' | '>' | 'y' => o.push_str("\\b"),
                    'a' => o.push('\x07'),
                    'b' => o.push('\x08'),
                    'f' => o.push('\x0c'),
                    'n' => o.push('\n'),
                    'r' => o.push('\r'),
                    't' => o.push('\t'),
                    'v' => o.push('\x0b'),
                    '/' => o.push('/'),
                    'w' | 'W' | 's' | 'S' | 'd' | 'D' | 'B' | '.' | '^' | '$' | '*' | '+' | '?'
                    | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' => {
                        o.push('\\');
                        o.push(c[i + 1]);
                    }
                    x => o.push(x),
                }
                i += 2;
            }
            '[' => {
                let mut j = i + 1;
                let mut cls = String::from("[");
                if j < c.len() && c[j] == '^' {
                    cls.push('^');
                    j += 1;
                }
                if j < c.len() && c[j] == ']' {
                    cls.push_str("\\]");
                    j += 1;
                }
                let mut closed = false;
                while j < c.len() {
                    if c[j] == ']' {
                        closed = true;
                        j += 1;
                        break;
                    }
                    if c[j] == '\\' && j + 1 < c.len() {
                        let esc = c[j + 1];
                        match esc {
                            'a' => cls.push('\x07'),
                            'b' => cls.push('\x08'),
                            'f' => cls.push('\x0c'),
                            'n' => cls.push('\n'),
                            'r' => cls.push('\r'),
                            't' => cls.push('\t'),
                            'v' => cls.push('\x0b'),
                            ']' => cls.push_str("\\]"),
                            '-' => cls.push_str("\\-"),
                            '^' => cls.push_str("\\^"),
                            '\\' => cls.push_str("\\\\"),
                            '[' | '&' | '~' => {
                                cls.push('\\');
                                cls.push(esc);
                            }
                            other => cls.push(other),
                        }
                        j += 2;
                        continue;
                    }
                    if c[j] == '[' && j + 1 < c.len() && matches!(c[j + 1], ':' | '.' | '=') {
                        let kind = c[j + 1];
                        let mut k = j + 2;
                        while k + 1 < c.len() && !(c[k] == kind && c[k + 1] == ']') {
                            k += 1;
                        }
                        let inner: String = c[j + 2..k.min(c.len())].iter().collect();
                        if kind == ':' {
                            cls.push_str(&format!("[:{}:]", inner));
                        } else {
                            cls.push_str(&regex::escape(&inner));
                        }
                        j = k + 2;
                        continue;
                    }
                    match c[j] {
                        '\\' | '[' | '&' | '~' => {
                            cls.push('\\');
                            cls.push(c[j]);
                        }
                        x => cls.push(x),
                    }
                    j += 1;
                }
                if closed {
                    cls.push(']');
                    o.push_str(&cls);
                    i = j;
                } else {
                    o.push('[');
                    i += 1;
                }
            }
            '{' => {
                let mut j = i + 1;
                while j < c.len() && (c[j].is_ascii_digit() || c[j] == ',') {
                    j += 1;
                }
                if j < c.len() && c[j] == '}' && j > i + 1 && c[i + 1].is_ascii_digit() && !o.is_empty() {
                    o.extend(c[i..=j].iter());
                    i = j + 1;
                } else {
                    o.push_str("\\{");
                    i += 1;
                }
            }
            '}' => {
                o.push_str("\\}");
                i += 1;
            }
            x => {
                o.push(x);
                i += 1;
            }
        }
    }
    o
}

pub(super) fn awk_ere_to_rust(src: &str) -> String {
    let pre = awk_expand_num_escapes(src);
    awk_ere_to_rust_inner(&pre)
}

pub(super) fn compile_awk_re(src: &str, icase: bool) -> Result<AwkRegex, String> {
    let pre = awk_expand_num_escapes(src);
    let conv = awk_ere_to_rust_inner(&pre);
    let re = regex::RegexBuilder::new(&conv)
        .case_insensitive(icase)
        .build()
        .map_err(|e| format!("invalid regexp /{}/: {}", src, e.to_string().lines().last().unwrap_or("")))?;
    let (posix_alts, anchored_alts) = if pre.contains('|') {
        if let Some((total_caps, alt_strs)) = crate::applets::grep::expand_posix_alts_caps(&pre, 16) {
            let compiled: Option<Vec<(Regex, Vec<usize>)>> = alt_strs
                .iter()
                .map(|(a, map)| {
                    let rpat = awk_ere_to_rust_inner(a);
                    let bre = regex::RegexBuilder::new(&rpat).case_insensitive(icase).build().ok()?;
                    if bre.captures_len() != map.len() {
                        return None;
                    }
                    Some((bre, map.clone()))
                })
                .collect();
            if let Some(alts) = compiled {
                let anc: Vec<(Option<u8>, Option<Regex>)> = alt_strs
                    .iter()
                    .map(|(a, _)| {
                        let safe = !a.contains('^')
                            && !a.contains("\\b")
                            && !a.contains("\\B")
                            && !a.contains("\\<")
                            && !a.contains("\\>")
                            && !a.contains("\\y");
                        let are = if safe {
                            let rpat = format!(r"\A(?:{})", awk_ere_to_rust_inner(a));
                            regex::RegexBuilder::new(&rpat).case_insensitive(icase).build().ok()
                        } else {
                            None
                        };
                        let fb = if safe { alt_required_first_byte(a, icase) } else { None };
                        (fb, are)
                    })
                    .collect();
                (Some((total_caps, alts)), Some(anc))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    let fixed_cap1 = if posix_alts.is_none() {
        awk_single_fixed_cap1(&conv, icase)
    } else {
        None
    };
    let fixed_cap2 = if posix_alts.is_none() && fixed_cap1.is_none() {
        awk_two_fixed_cap2(&conv, icase)
    } else {
        None
    };
    let ascii_class_plus = if posix_alts.is_none() {
        parse_ascii_class_plus(&pre, icase)
    } else {
        None
    };
    let prefix_class_cap = if posix_alts.is_none() {
        parse_awk_prefix_class_cap(&pre, icase).map(Box::new)
    } else {
        None
    };
    Ok(AwkRegex { re, posix_alts, anchored_alts, fixed_cap1, fixed_cap2, ascii_class_plus, prefix_class_cap, cap_locs: RefCell::new(None) })
}

pub(super) fn parse_csv_fpat(fpat: &str, icase: bool) -> Option<(u8, u8, bool)> {
    // Recognizes canonical gawk CSV FPAT: `([^,]*)|("[^"]+")`, `([^,]+)|("[^"]+")` (either order, with or without parens).
    let (lhs, rhs) = fpat.split_once('|')?;
    if rhs.contains('|') {
        return None;
    }
    fn strip_p(s: &str) -> &str {
        s.strip_prefix('(').and_then(|t| t.strip_suffix(')')).unwrap_or(s)
    }
    let parse_neg = |s: &str| -> Option<(u8, bool)> {
        let bs = strip_p(s).as_bytes();
        if bs.len() != 5 || bs[0] != b'[' || bs[1] != b'^' || bs[3] != b']' {
            return None;
        }
        let allow_empty = match bs[4] {
            b'*' => true,
            b'+' => false,
            _ => return None,
        };
        let sep = bs[2];
        if sep >= 0x80 || matches!(sep, b'^' | b']' | b'\\' | b'-') || (icase && sep.is_ascii_alphabetic()) {
            return None;
        }
        Some((sep, allow_empty))
    };
    let parse_quoted = |s: &str| -> Option<u8> {
        let bs = strip_p(s).as_bytes();
        if bs.len() != 7 || bs[1] != b'[' || bs[2] != b'^' || bs[4] != b']' || bs[5] != b'+' {
            return None;
        }
        let q = bs[0];
        if bs[3] != q || bs[6] != q || q >= 0x80 || matches!(q, b'^' | b']' | b'\\' | b'-') || (icase && q.is_ascii_alphabetic()) {
            return None;
        }
        Some(q)
    };
    if let (Some((sep, ae)), Some(q)) = (parse_neg(lhs), parse_quoted(rhs)) {
        if sep != q {
            return Some((sep, q, ae));
        }
    }
    if let (Some(q), Some((sep, ae))) = (parse_quoted(lhs), parse_neg(rhs)) {
        if sep != q {
            return Some((sep, q, ae));
        }
    }
    None
}

pub(super) fn parse_ascii_class_plus(pat: &str, icase: bool) -> Option<(Box<[bool; 256]>, bool)> {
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
    if body.is_empty() || body.windows(2).any(|w| w == b"[:") {
        return None;
    }
    if body.iter().any(|&b| b >= 0x80) {
        return None;
    }
    // Parse class atoms (handling common escapes and rejecting unescaped `]` so `[a]+[b]+` fails).
    let mut atoms: Vec<(u8, bool)> = Vec::with_capacity(body.len()); // (byte, escaped)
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
                b'a' => 0x07,
                b'b' => 0x08,
                b'f' => 0x0c,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'v' => 0x0b,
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
    Some((lut, neg))
}

pub(super) fn parse_ascii_class_sep(fs: &str, icase: bool) -> Option<(Box<[bool; 256]>, bool)> {
    let bs = fs.as_bytes();
    let (body, is_plus) = if bs.len() >= 4 && bs[0] == b'[' && bs[bs.len() - 2] == b']' && bs[bs.len() - 1] == b'+' {
        (&bs[1..bs.len() - 2], true)
    } else if bs.len() >= 3 && bs[0] == b'[' && bs[bs.len() - 1] == b']' {
        (&bs[1..bs.len() - 1], false)
    } else {
        return None;
    };
    if body.is_empty() || body[0] == b'^' {
        return None;
    }
    if body.iter().any(|&b| b >= 0x80 || b == b'\\' || b == b']') {
        return None;
    }
    if body.windows(2).any(|w| w == b"[:") {
        return None;
    }
    let mut lut = Box::new([false; 256]);
    let mut i = 0usize;
    while i < body.len() {
        if i + 2 < body.len() && body[i + 1] == b'-' {
            let lo = body[i];
            let hi = body[i + 2];
            if lo > hi {
                return None;
            }
            for b in lo..=hi {
                lut[b as usize] = true;
                if icase && b.is_ascii_alphabetic() {
                    lut[b.to_ascii_lowercase() as usize] = true;
                    lut[b.to_ascii_uppercase() as usize] = true;
                }
            }
            i += 3;
        } else {
            let b = body[i];
            lut[b as usize] = true;
            if icase && b.is_ascii_alphabetic() {
                lut[b.to_ascii_lowercase() as usize] = true;
                lut[b.to_ascii_uppercase() as usize] = true;
            }
            i += 1;
        }
    }
    Some((lut, is_plus))
}

#[inline]
pub(super) fn field_slice_lut_fast<'a>(rec: &'a str, target: usize, lut: &[bool; 256], is_plus: bool) -> &'a str {
    if rec.is_empty() || target == 0 {
        return if target == 0 { rec } else { "" };
    }
    let bs = rec.as_bytes();
    let mut cur = 1usize;
    let mut pos = 0usize;
    while cur < target {
        while pos < bs.len() && !lut[bs[pos] as usize] {
            pos += 1;
        }
        if pos >= bs.len() {
            return "";
        }
        if is_plus {
            while pos < bs.len() && lut[bs[pos] as usize] {
                pos += 1;
            }
        } else {
            pos += 1;
        }
        cur += 1;
    }
    let start = pos;
    while pos < bs.len() && !lut[bs[pos] as usize] {
        pos += 1;
    }
    &rec[start..pos]
}

#[inline]
pub(super) fn parse_dense_idx(k: &str) -> Option<usize> {
    let b = k.as_bytes();
    if b.is_empty() || b.len() > 8 {
        return None;
    }
    if b.len() > 1 && b[0] == b'0' {
        return None;
    }
    let mut n = 0usize;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        n = n * 10 + (c - b'0') as usize;
    }
    if n < 16_777_216 { Some(n) } else { None }
}

/// Insertion-ordered map (so `for (k in a)` is stable and predictable) with O(n) key iteration
/// (no sorting), FxHash lookups, and a zero-allocation dense integer array fast path for
/// sequential non-negative integer keys `0..N` / `1..=N`.
#[derive(Default)]
pub(super) struct OrdMap {
    pub(super) map: HashMap<Rc<str>, usize>,
    pub(super) entries: Vec<Option<(Rc<str>, Val)>>,
    /// When `> 0`, `entries[0..seq_len]` holds exact contiguous keys `"1".."seq_len"` with no
    /// tombstones, enabling zero-allocation, zero-hash in-place reuse across repeated `split()`.
    pub(super) seq_len: usize,
    /// When `> 0`, `entries[0..3*match_ngroups]` holds exact contiguous `match(s, r, arr)`
    /// triplets `(i, i\x1cstart, i\x1clength)` for `0..match_ngroups`, enabling zero-hash
    /// in-place reuse across repeated `match()` calls and O(1) `arr[i]` reads.
    pub(super) match_ngroups: usize,
    /// Monotonic counter incremented on removals/clears so `for (k in a)` skips per-iteration
    /// `contains_key` hash probes when the body does not delete from `a`.
    pub(super) del_gen: u64,
    /// When `!dense_disabled`, `map` and `entries` are empty and live keys are stored directly
    /// in `dense[i]` for ascending non-negative integer keys `0..dense.len()`.
    pub(super) dense: Vec<Option<Val>>,
    pub(super) dense_len: usize,
    pub(super) dense_disabled: bool,
    /// Zero-copy lazy 1-based `split()` buffer: stores a contiguous copy of the input string and
    /// `(lo, hi)` byte spans so `split($0, a, ",")` avoids per-field `Rc<String>` writes and
    /// `looks_numeric` parsing on unread elements. Materializes into `dense` on any mutation.
    pub(super) lazy_active: bool,
    pub(super) lazy_buf: String,
    pub(super) lazy_spans: Vec<(u32, u32)>,
}

thread_local! {
    static MATCH_DEFAULT_KEYS: [[Rc<str>; 3]; 16] = std::array::from_fn(|i| {
        [
            Rc::from(i.to_string()),
            Rc::from(format!("{}\x1cstart", i)),
            Rc::from(format!("{}\x1clength", i)),
        ]
    });
}

#[inline]
pub(super) fn match_default_keys(i: usize) -> [Rc<str>; 3] {
    if i < 16 {
        MATCH_DEFAULT_KEYS.with(|tbl| [tbl[i][0].clone(), tbl[i][1].clone(), tbl[i][2].clone()])
    } else {
        [
            Rc::from(i.to_string()),
            Rc::from(format!("{}\x1cstart", i)),
            Rc::from(format!("{}\x1clength", i)),
        ]
    }
}

#[inline]
pub(super) fn update_val_str(slot: &mut Val, part: &str) {
    if let Val::Str(rc) = slot {
        if let Some(s) = Rc::get_mut(rc) {
            s.clear();
            s.push_str(part);
            return;
        }
    }
    *slot = val_str_ref(part);
}

#[inline]
pub(super) fn update_val_strnum(slot: &mut Val, part: &str) {
    if let Val::Str(rc) | Val::StrNum(rc, _) = slot {
        if let Some(s) = Rc::get_mut(rc) {
            s.clear();
            s.push_str(part);
            let num = looks_numeric(part);
            match (slot, num) {
                (Val::Str(_), None) => return,
                (Val::StrNum(_, n), Some(v)) => {
                    *n = v;
                    return;
                }
                (slot_ref, Some(v)) => {
                    let Val::Str(owned) = std::mem::replace(slot_ref, Val::Uninit) else { unreachable!() };
                    *slot_ref = Val::StrNum(owned, v);
                    return;
                }
                (slot_ref, None) => {
                    let Val::StrNum(owned, _) = std::mem::replace(slot_ref, Val::Uninit) else { unreachable!() };
                    *slot_ref = Val::Str(owned);
                    return;
                }
            }
        }
    }
    *slot = strnum(part);
}
