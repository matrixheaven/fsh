use super::*;

// ===================================================================== regex engine

#[derive(Clone)]
pub(super) struct FastRegex {
    pub(super) utf8: BytesRegex,
    pub(super) raw_pat: String,
    pub(super) icase: bool,
    pub(super) multiline: bool,
    pub(super) bytes_re: OnceLock<Option<BytesRegex>>,
    pub(super) posix_alts: Option<(usize, Vec<(FastRegex, Vec<usize>)>)>,
}

impl FastRegex {
    pub(super) fn new(rust_pat: String, icase: bool, multiline: bool) -> Result<Self, String> {
        Self::new_with_alts(rust_pat, icase, multiline, None)
    }

    pub(super) fn new_with_alts(
        rust_pat: String,
        icase: bool,
        multiline: bool,
        posix_alts: Option<(usize, Vec<(FastRegex, Vec<usize>)>)>,
    ) -> Result<Self, String> {
        let utf8 = RegexBuilder::new(&rust_pat)
            .case_insensitive(icase)
            .multi_line(multiline)
            .dot_matches_new_line(true)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { utf8, raw_pat: rust_pat, icase, multiline, bytes_re: OnceLock::new(), posix_alts })
    }

    #[inline]
    pub(super) fn has_posix_alts(&self) -> bool {
        self.posix_alts.is_some()
    }

    fn caps_posix_at(&self, hay: &[u8], start: usize) -> Option<Vec<Option<(usize, usize)>>> {
        let (total_caps, ref alts) = *self.posix_alts.as_ref()?;
        let mut best: Option<Vec<Option<(usize, usize)>>> = None;
        let mut cand: Vec<Option<(usize, usize)>> = vec![None; total_caps];
        for (b, map) in alts {
            let re = b.pick(hay);
            let mut locs = re.capture_locations();
            let Some(m) = re.captures_read_at(&mut locs, hay, start) else {
                continue;
            };
            cand.fill(None);
            for (li, &gi) in map.iter().enumerate() {
                cand[gi] = locs.get(li);
            }
            let better = match &best {
                None => true,
                Some(bv) => {
                    let (bs, be) = bv[0].unwrap();
                    if m.start() != bs {
                        m.start() < bs
                    } else if m.end() != be {
                        m.end() > be
                    } else {
                        let n = total_caps.min(bv.len());
                        let mut res = false;
                        for g in 1..n {
                            match (cand[g], bv[g]) {
                                (Some((cs, ce)), Some((os, oe))) if ce - cs != oe - os => {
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

    #[inline]
    pub(super) fn pick(&self, hay: &[u8]) -> &BytesRegex {
        if hay.is_ascii() || std::str::from_utf8(hay).is_ok() {
            &self.utf8
        } else {
            self.bytes_re
                .get_or_init(|| {
                    RegexBuilder::new(&self.raw_pat)
                        .case_insensitive(self.icase)
                        .multi_line(self.multiline)
                        .dot_matches_new_line(true)
                        .unicode(false)
                        .build()
                        .ok()
                })
                .as_ref()
                .unwrap_or(&self.utf8)
        }
    }
}

#[derive(Clone)]
pub(super) enum SedRegex {
    Fast(Arc<FastRegex>),
    Backref(Arc<BackrefRegex>),
    UnicodeCls(Arc<FastRegex>, Arc<BackrefRegex>),
}

impl SedRegex {
    pub(super) fn captures_len(&self) -> usize {
        match self {
            SedRegex::Fast(f) | SedRegex::UnicodeCls(f, _) => f.utf8.captures_len(),
            SedRegex::Backref(b) => b.num_groups + 1,
        }
    }

    pub(super) fn is_match(&self, hay: &[u8]) -> Result<bool, String> {
        match self {
            SedRegex::Fast(f) => Ok(f.pick(hay).is_match(hay)),
            SedRegex::Backref(b) => Ok(b.find_at(hay, 0)?.is_some()),
            SedRegex::UnicodeCls(f, b) => {
                if !hay.is_ascii() && std::str::from_utf8(hay).is_ok() {
                    Ok(b.find_at(hay, 0)?.is_some())
                } else {
                    Ok(f.pick(hay).is_match(hay))
                }
            }
        }
    }

    pub(super) fn find_captures_at(&self, hay: &[u8], start: usize) -> Result<Option<Vec<Option<(usize, usize)>>>, String> {
        match self {
            SedRegex::Fast(f) => Self::fast_caps(f, hay, start),
            SedRegex::Backref(b) => b.find_at(hay, start),
            SedRegex::UnicodeCls(f, b) => {
                if !hay.is_ascii() && std::str::from_utf8(hay).is_ok() {
                    b.find_at(hay, start)
                } else {
                    Self::fast_caps(f, hay, start)
                }
            }
        }
    }

    fn fast_caps(f: &FastRegex, hay: &[u8], start: usize) -> Result<Option<Vec<Option<(usize, usize)>>>, String> {
        if f.has_posix_alts() {
            return Ok(f.caps_posix_at(hay, start));
        }
        let re = f.pick(hay);
        let mut locs = re.capture_locations();
        if re.captures_read_at(&mut locs, hay, start).is_none() {
            return Ok(None);
        }
        let n = locs.len();
        let mut out = Vec::with_capacity(n);
        for g in 0..n {
            out.push(locs.get(g));
        }
        Ok(Some(out))
    }
}

/// Detect `\1`..`\9` outside bracket expressions `[...]`.
pub(crate) fn has_backref(ere: &str) -> bool {
    let cs: Vec<char> = ere.chars().collect();
    let mut i = 0;
    let mut in_br = false;
    while i < cs.len() {
        let c = cs[i];
        if !in_br {
            if c == '\\' && i + 1 < cs.len() {
                if matches!(cs[i + 1], '1'..='9') {
                    return true;
                }
                i += 2;
                continue;
            }
            if c == '[' {
                in_br = true;
                i += 1;
                if i < cs.len() && cs[i] == '^' {
                    i += 1;
                }
                if i < cs.len() && cs[i] == ']' {
                    i += 1;
                }
                continue;
            }
        } else {
            if c == '[' && i + 1 < cs.len() && matches!(cs[i + 1], ':' | '.' | '=') {
                let kind = cs[i + 1];
                i += 2;
                while i + 1 < cs.len() && !(cs[i] == kind && cs[i + 1] == ']') {
                    i += 1;
                }
                i = (i + 2).min(cs.len());
                continue;
            }
            if c == ']' {
                in_br = false;
            }
        }
        i += 1;
    }
    false
}

// ── Compact backtracking matcher for patterns containing \1..\9 ────────────

#[derive(Clone)]
enum PosixCls {
    Alnum, Alpha, Blank, Cntrl, Digit, Graph, Lower, Print, Punct, Space, Upper, Xdigit, Word,
}

impl PosixCls {
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "alnum" => Self::Alnum,
            "alpha" => Self::Alpha,
            "blank" => Self::Blank,
            "cntrl" => Self::Cntrl,
            "digit" => Self::Digit,
            "graph" => Self::Graph,
            "lower" => Self::Lower,
            "print" => Self::Print,
            "punct" => Self::Punct,
            "space" => Self::Space,
            "upper" => Self::Upper,
            "xdigit" => Self::Xdigit,
            _ => return None,
        })
    }

    pub(super) fn matches(&self, c: char) -> bool {
        match self {
            Self::Alnum => c.is_alphanumeric(),
            Self::Alpha => c.is_alphabetic(),
            Self::Blank => c == ' ' || c == '\t',
            Self::Cntrl => c.is_control(),
            Self::Digit => c.is_ascii_digit(),
            Self::Graph => !c.is_whitespace() && !c.is_control(),
            Self::Lower => c.is_lowercase(),
            Self::Print => !c.is_control(),
            Self::Punct => c.is_ascii_punctuation(),
            Self::Space => c.is_whitespace(),
            Self::Upper => c.is_uppercase(),
            Self::Xdigit => c.is_ascii_hexdigit(),
            Self::Word => c.is_alphanumeric() || c == '_',
        }
    }
}

/// Expand PCRE `\Q...\E` literal quoting (and stray `\E`) before handing a `-P` pattern
/// to Rust `regex` or `BackrefRegex`.
pub(crate) fn pcre_preprocess(pat: &str) -> String {
    if !pat.contains("\\Q") && !pat.contains("\\E") {
        return pat.to_string();
    }
    let cs: Vec<char> = pat.chars().collect();
    let mut out = String::with_capacity(pat.len());
    let mut i = 0usize;
    let mut in_br = false;
    while i < cs.len() {
        let c = cs[i];
        if c == '\\' && i + 1 < cs.len() {
            match cs[i + 1] {
                'Q' => {
                    i += 2;
                    while i < cs.len() {
                        if cs[i] == '\\' && i + 1 < cs.len() && cs[i + 1] == 'E' {
                            i += 2;
                            break;
                        }
                        let ch = cs[i];
                        let need_esc = if in_br {
                            matches!(ch, '\\' | ']' | '-' | '^' | '[')
                        } else {
                            matches!(ch, '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$')
                        };
                        if need_esc {
                            out.push('\\');
                        }
                        out.push(ch);
                        i += 1;
                    }
                    continue;
                }
                'E' => {
                    i += 2;
                    continue;
                }
                next => {
                    out.push('\\');
                    out.push(next);
                    i += 2;
                    continue;
                }
            }
        }
        if !in_br && c == '[' {
            in_br = true;
            out.push('[');
            i += 1;
            if i < cs.len() && cs[i] == '^' {
                out.push('^');
                i += 1;
            }
            if i < cs.len() && cs[i] == ']' {
                out.push(']');
                i += 1;
            }
            continue;
        }
        if in_br && c == ']' {
            in_br = false;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Returns `true` if `pat` contains an unescaped PCRE `\K` match-reset outside `[...]`.
pub(crate) fn has_pcre_reset_k(pat: &str) -> bool {
    if !pat.contains("\\K") {
        return false;
    }
    let cs: Vec<char> = pat.chars().collect();
    let mut i = 0usize;
    let mut in_br = false;
    while i < cs.len() {
        let c = cs[i];
        if !in_br {
            if c == '\\' && i + 1 < cs.len() {
                if cs[i + 1] == 'K' {
                    return true;
                }
                i += 2;
                continue;
            }
            if c == '[' {
                in_br = true;
                i += 1;
                if i < cs.len() && cs[i] == '^' { i += 1; }
                if i < cs.len() && cs[i] == ']' { i += 1; }
                continue;
            }
        } else if c == '\\' && i + 1 < cs.len() {
            i += 2;
            continue;
        } else if c == ']' {
            in_br = false;
        }
        i += 1;
    }
    false
}

#[derive(Clone)]
enum BrNode {
    Seq(Vec<BrNode>),
    Alt(Vec<BrNode>),
    Lit(char),
    RawByte(u8),
    Any,
    Class { neg: bool, ranges: Vec<(char, char)>, classes: Vec<PosixCls>, raw_bytes: Vec<u8> },
    AnchorStart,
    AnchorEnd,
    WordBound(bool), // true = \b, false = \B
    ResetStart,      // PCRE \K
    Group(usize, Box<BrNode>),
    Lookahead(bool, Box<BrNode>),
    Lookbehind(bool, Box<BrNode>),
    Backref(usize),
    Rep { node: Box<BrNode>, min: usize, max: Option<usize>, lazy: bool },
}

#[derive(Clone)]
struct BrClass {
    neg: bool,
    ranges: Vec<(char, char)>,
    classes: Vec<PosixCls>,
    /// Precomputed 128-bit ASCII match mask (already accounts for `neg` and `icase`).
    ascii_lo: u64,
    ascii_hi: u64,
    /// Precomputed 128-bit raw non-ASCII byte (`0x80..=0xFF`) membership bitmap (before `neg`).
    raw_lo: u64,
    raw_hi: u64,
}

impl BrClass {
    pub(super) fn new(neg: bool, ranges: Vec<(char, char)>, classes: Vec<PosixCls>, raw_bytes: Vec<u8>, icase: bool) -> Self {
        let mut ascii_lo = 0u64;
        let mut ascii_hi = 0u64;
        for b in 0u8..128 {
            let ch = b as char;
            let mut hit = ranges.iter().any(|&(lo, hi)| {
                if icase {
                    let cl = ch.to_ascii_lowercase();
                    let lol = lo.to_ascii_lowercase();
                    let hil = hi.to_ascii_lowercase();
                    (cl >= lol && cl <= hil) || (ch >= lo && ch <= hi)
                } else {
                    ch >= lo && ch <= hi
                }
            });
            if !hit {
                hit = classes.iter().any(|c| c.matches(ch));
            }
            if hit != neg {
                if b < 64 {
                    ascii_lo |= 1u64 << b;
                } else {
                    ascii_hi |= 1u64 << (b - 64);
                }
            }
        }
        let mut raw_lo = 0u64;
        let mut raw_hi = 0u64;
        for b in raw_bytes {
            if b >= 128 {
                if b < 192 {
                    raw_lo |= 1u64 << (b - 128);
                } else {
                    raw_hi |= 1u64 << (b - 192);
                }
            }
        }
        Self { neg, ranges, classes, ascii_lo, ascii_hi, raw_lo, raw_hi }
    }

    #[inline]
    fn matches_ascii(&self, b: u8) -> bool {
        if b < 64 {
            ((self.ascii_lo >> b) & 1) != 0
        } else {
            ((self.ascii_hi >> (b - 64)) & 1) != 0
        }
    }

    #[inline]
    fn has_raw(&self) -> bool {
        (self.raw_lo | self.raw_hi) != 0
    }

    #[inline]
    fn matches_raw_byte(&self, b: u8) -> bool {
        if b < 192 {
            ((self.raw_lo >> (b - 128)) & 1) != 0
        } else {
            ((self.raw_hi >> (b - 192)) & 1) != 0
        }
    }
}

#[derive(Clone)]
enum BrInst {
    Lit(char),
    RawByte(u8),
    Any,
    Class(usize),
    AnchorStart,
    AnchorEnd,
    WordBound(bool),
    ResetStart,
    GroupStart(usize),
    GroupEnd(usize),
    Lookahead { want: bool, body: usize, after: usize },
    Lookbehind { want: bool, body: usize, after: usize, fixed_len: Option<usize> },
    Backref(usize),
    Jump(usize),
    Split(usize, usize),
    RepInit(usize),
    RepStep {
        slot: usize,
        min: usize,
        max: Option<usize>,
        lazy: bool,
        body: usize,
        exit: usize,
    },
    Match,
}

#[derive(Clone)]
pub(crate) struct BackrefRegex {
    prog: Vec<BrInst>,
    classes: Vec<BrClass>,
    num_groups: usize,
    num_reps: usize,
    icase: bool,
    multiline: bool,
    pcre: bool,
    anchored_start: bool,
    /// Optional exact literal anchored to the match start (at byte offset `-prefix_offset`,
    /// where `0` is a direct leading literal and `> 0` is a leading fixed-width positive lookbehind).
    prefix_lit: Option<(memchr::memmem::Finder<'static>, usize)>,
    /// Required exact literals that must appear in the haystack (sorted longest-first).
    /// `bool` is `true` if guaranteed at `>= start`, `false` if inside a positive lookbehind.
    req_finders: Vec<(memchr::memmem::Finder<'static>, bool)>,
}

fn br_fixed_byte_len(node: &BrNode, icase: bool) -> Option<usize> {
    match node {
        BrNode::Lit(c) => {
            if !icase || c.is_ascii() {
                Some(c.len_utf8())
            } else {
                None
            }
        }
        BrNode::RawByte(_) => Some(1),
        BrNode::Seq(items) => items.iter().try_fold(0usize, |acc, it| {
            acc.checked_add(br_fixed_byte_len(it, icase)?)
        }),
        BrNode::Alt(branches) => {
            let first = br_fixed_byte_len(branches.first()?, icase)?;
            for b in &branches[1..] {
                if br_fixed_byte_len(b, icase)? != first {
                    return None;
                }
            }
            Some(first)
        }
        BrNode::Group(_, inner) => br_fixed_byte_len(inner, icase),
        BrNode::Rep { node, min, max: Some(m), .. } if *min == *m => {
            br_fixed_byte_len(node, icase)?.checked_mul(*min)
        }
        BrNode::Class { neg: false, ranges, classes, raw_bytes }
            if (!ranges.is_empty() || !classes.is_empty() || !raw_bytes.is_empty())
                && ranges.iter().all(|&(_, hi)| hi <= '\x7f')
                && classes.iter().all(|c| {
                    matches!(c, PosixCls::Blank | PosixCls::Digit | PosixCls::Punct | PosixCls::Xdigit)
                }) =>
        {
            Some(1)
        }
        BrNode::AnchorStart
        | BrNode::AnchorEnd
        | BrNode::WordBound(_)
        | BrNode::ResetStart
        | BrNode::Lookahead(..)
        | BrNode::Lookbehind(..) => Some(0),
        _ => None,
    }
}

fn br_collect_prefix_bytes(node: &BrNode, out: &mut Vec<u8>) -> bool {
    match node {
        BrNode::Lit(c) => {
            let mut tmp = [0u8; 4];
            let s = c.encode_utf8(&mut tmp);
            if s == "\n" || s == "\r" {
                return false;
            }
            out.extend_from_slice(s.as_bytes());
            true
        }
        BrNode::RawByte(b) => {
            out.push(*b);
            true
        }
        BrNode::AnchorStart => out.is_empty(),
        BrNode::Group(_, inner) => br_collect_prefix_bytes(inner, out),
        BrNode::Seq(items) => {
            for it in items {
                if !br_collect_prefix_bytes(it, out) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

fn br_extract_prefix(root: &BrNode, icase: bool) -> Option<(memchr::memmem::Finder<'static>, usize)> {
    if icase {
        return None;
    }
    let mut direct = Vec::new();
    let _ = br_collect_prefix_bytes(root, &mut direct);
    if !direct.is_empty() {
        return Some((memchr::memmem::Finder::new(&direct).into_owned(), 0));
    }
    // Check leading positive fixed-length lookbehind, e.g. `(?<=bar)[0-9]+`.
    let first_non_anchor = match root {
        BrNode::Seq(items) => items.iter().find(|n| !matches!(n, BrNode::AnchorStart)),
        other => Some(other),
    };
    if let Some(BrNode::Lookbehind(true, inner)) = first_non_anchor {
        if let Some(flen) = br_fixed_byte_len(inner, false) {
            if flen > 0 {
                let mut lb_pre = Vec::new();
                let _ = br_collect_prefix_bytes(inner, &mut lb_pre);
                if !lb_pre.is_empty() {
                    return Some((memchr::memmem::Finder::new(&lb_pre).into_owned(), flen));
                }
            }
        }
    }
    None
}

fn br_collect_req_lits(node: &BrNode, in_lb: bool, cur: &mut Vec<u8>, out: &mut Vec<(Vec<u8>, bool)>) {
    let flush = |cur: &mut Vec<u8>, in_lb: bool, out: &mut Vec<(Vec<u8>, bool)>| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), !in_lb));
        }
    };
    match node {
        BrNode::Lit(c) => {
            let mut tmp = [0u8; 4];
            let s = c.encode_utf8(&mut tmp);
            if s == "\n" || s == "\r" {
                flush(cur, in_lb, out);
            } else {
                cur.extend_from_slice(s.as_bytes());
            }
        }
        BrNode::RawByte(b) => {
            cur.push(*b);
        }
        BrNode::Group(_, inner) => br_collect_req_lits(inner, in_lb, cur, out),
        BrNode::Seq(items) => {
            for it in items {
                br_collect_req_lits(it, in_lb, cur, out);
            }
        }
        BrNode::Lookahead(true, inner) => {
            flush(cur, in_lb, out);
            let mut sub = Vec::new();
            br_collect_req_lits(inner, in_lb, &mut sub, out);
            flush(&mut sub, in_lb, out);
        }
        BrNode::Lookbehind(true, inner) => {
            flush(cur, in_lb, out);
            let mut sub = Vec::new();
            br_collect_req_lits(inner, true, &mut sub, out);
            flush(&mut sub, true, out);
        }
        BrNode::Rep { node, min, .. } if *min >= 1 => {
            flush(cur, in_lb, out);
            let mut sub = Vec::new();
            br_collect_req_lits(node, in_lb, &mut sub, out);
            flush(&mut sub, in_lb, out);
        }
        _ => flush(cur, in_lb, out),
    }
}

fn br_extract_req_finders(root: &BrNode, icase: bool, pcre: bool) -> Vec<(memchr::memmem::Finder<'static>, bool)> {
    if icase {
        return Vec::new();
    }
    let mut cur = Vec::new();
    let mut raw = Vec::new();
    br_collect_req_lits(root, false, &mut cur, &mut raw);
    if !cur.is_empty() {
        raw.push((cur, true));
    }
    if !pcre {
        raw.retain(|(b, _)| b.len() >= 2);
    }
    raw.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    let mut dedup: Vec<(Vec<u8>, bool)> = Vec::new();
    for (bytes, from_start) in raw {
        if let Some(existing) = dedup.iter_mut().find(|(b, _)| *b == bytes) {
            existing.1 &= from_start;
        } else {
            dedup.push((bytes, from_start));
        }
    }
    dedup
        .into_iter()
        .take(4)
        .map(|(b, fs)| (memchr::memmem::Finder::new(&b).into_owned(), fs))
        .collect()
}

struct BrCompiler {
    prog: Vec<BrInst>,
    classes: Vec<BrClass>,
    num_reps: usize,
    icase: bool,
}

impl BrCompiler {
    fn compile(node: BrNode, num_groups: usize, icase: bool, multiline: bool, pcre: bool) -> BackrefRegex {
        let prefix_lit = br_extract_prefix(&node, icase);
        let req_finders = br_extract_req_finders(&node, icase, pcre);
        let mut c = Self { prog: Vec::new(), classes: Vec::new(), num_reps: 0, icase };
        c.emit(node);
        c.prog.push(BrInst::Match);
        let anchored_start = matches!(c.prog.first(), Some(BrInst::AnchorStart));
        BackrefRegex {
            prog: c.prog,
            classes: c.classes,
            num_groups,
            num_reps: c.num_reps,
            icase,
            multiline,
            pcre,
            anchored_start,
            prefix_lit,
            req_finders,
        }
    }

    fn emit(&mut self, node: BrNode) {
        match node {
            BrNode::Lit(ch) => self.prog.push(BrInst::Lit(ch)),
            BrNode::RawByte(b) => self.prog.push(BrInst::RawByte(b)),
            BrNode::Any => self.prog.push(BrInst::Any),
            BrNode::Class { neg, ranges, classes, raw_bytes } => {
                let id = self.classes.len();
                self.classes.push(BrClass::new(neg, ranges, classes, raw_bytes, self.icase));
                self.prog.push(BrInst::Class(id));
            }
            BrNode::AnchorStart => self.prog.push(BrInst::AnchorStart),
            BrNode::AnchorEnd => self.prog.push(BrInst::AnchorEnd),
            BrNode::WordBound(w) => self.prog.push(BrInst::WordBound(w)),
            BrNode::ResetStart => self.prog.push(BrInst::ResetStart),
            BrNode::Backref(idx) => self.prog.push(BrInst::Backref(idx)),
            BrNode::Group(idx, inner) => {
                self.prog.push(BrInst::GroupStart(idx));
                self.emit(*inner);
                self.prog.push(BrInst::GroupEnd(idx));
            }
            BrNode::Lookahead(want, inner) => {
                let la_pc = self.prog.len();
                self.prog.push(BrInst::Lookahead { want, body: 0, after: 0 });
                let body_pc = self.prog.len();
                self.emit(*inner);
                self.prog.push(BrInst::Match);
                let after_pc = self.prog.len();
                self.prog[la_pc] = BrInst::Lookahead { want, body: body_pc, after: after_pc };
            }
            BrNode::Lookbehind(want, inner) => {
                let fixed_len = br_fixed_byte_len(&inner, self.icase);
                let lb_pc = self.prog.len();
                self.prog.push(BrInst::Lookbehind { want, body: 0, after: 0, fixed_len });
                let body_pc = self.prog.len();
                self.emit(*inner);
                self.prog.push(BrInst::Match);
                let after_pc = self.prog.len();
                self.prog[lb_pc] = BrInst::Lookbehind { want, body: body_pc, after: after_pc, fixed_len };
            }
            BrNode::Seq(items) => {
                for it in items {
                    self.emit(it);
                }
            }
            BrNode::Alt(branches) => {
                let len = branches.len();
                if len == 0 {
                    return;
                }
                let mut jumps = Vec::with_capacity(len.saturating_sub(1));
                for (i, br) in branches.into_iter().enumerate() {
                    if i + 1 < len {
                        let split_pc = self.prog.len();
                        self.prog.push(BrInst::Split(0, 0));
                        let br_start = self.prog.len();
                        self.emit(br);
                        let jmp_pc = self.prog.len();
                        self.prog.push(BrInst::Jump(0));
                        jumps.push(jmp_pc);
                        let next_pc = self.prog.len();
                        self.prog[split_pc] = BrInst::Split(br_start, next_pc);
                    } else {
                        self.emit(br);
                    }
                }
                let end_pc = self.prog.len();
                for j in jumps {
                    self.prog[j] = BrInst::Jump(end_pc);
                }
            }
            BrNode::Rep { node, min, max, lazy } => {
                let slot = self.num_reps;
                self.num_reps += 1;
                self.prog.push(BrInst::RepInit(slot));
                let step_pc = self.prog.len();
                self.prog.push(BrInst::RepStep { slot, min, max, lazy, body: 0, exit: 0 });
                let body_pc = self.prog.len();
                self.emit(*node);
                self.prog.push(BrInst::Jump(step_pc));
                let exit_pc = self.prog.len();
                self.prog[step_pc] = BrInst::RepStep { slot, min, max, lazy, body: body_pc, exit: exit_pc };
            }
        }
    }
}

pub(super) struct BrParser {
    pub(super) cs: Vec<char>,
    pub(super) pos: usize,
    pub(super) groups: usize,
    pub(super) depth: usize,
    pub(super) pcre: bool,
}

impl BrParser {
    pub(super) fn parse(ere: &str, mut icase: bool, multiline: bool, pcre: bool) -> Result<BackrefRegex, String> {
        let mut src = ere;
        if pcre {
            while let Some(rest) = src.strip_prefix("(?i)") {
                icase = true;
                src = rest;
            }
        }
        let mut p = Self { cs: src.chars().collect(), pos: 0, groups: 0, depth: 0, pcre };
        let root = p.parse_alt()?;
        if p.pos < p.cs.len() {
            return Err("unmatched ')'".into());
        }
        Ok(BrCompiler::compile(root, p.groups, icase, multiline, pcre))
    }

    fn parse_hex_escape(&mut self) -> Result<char, String> {
        if self.pos < self.cs.len() && self.cs[self.pos] == '{' {
            self.pos += 1;
            let start = self.pos;
            let mut val: u32 = 0;
            while self.pos < self.cs.len() && self.cs[self.pos] != '}' {
                let d = self.cs[self.pos].to_digit(16).ok_or_else(|| "invalid hex escape".to_string())?;
                val = val.checked_mul(16).and_then(|v| v.checked_add(d)).ok_or_else(|| "hex escape out of range".to_string())?;
                self.pos += 1;
            }
            if self.pos == start || self.pos >= self.cs.len() || self.cs[self.pos] != '}' {
                return Err("unterminated \\x{...} escape".into());
            }
            self.pos += 1;
            return char::from_u32(val).ok_or_else(|| "invalid Unicode code point in \\x{...}".into());
        }
        let mut val: u32 = 0;
        let mut k = 0;
        while k < 2 && self.pos < self.cs.len() {
            let Some(d) = self.cs[self.pos].to_digit(16) else { break };
            val = val * 16 + d;
            self.pos += 1;
            k += 1;
        }
        Ok(char::from_u32(val).unwrap_or('\0'))
    }

    fn parse_alt(&mut self) -> Result<BrNode, String> {
        if self.depth >= 128 {
            return Err("regular expression nested too deeply".into());
        }
        self.depth += 1;
        let res = (|| {
            let mut branches = vec![self.parse_seq()?];
            while self.pos < self.cs.len() && self.cs[self.pos] == '|' {
                self.pos += 1;
                branches.push(self.parse_seq()?);
            }
            Ok(if branches.len() == 1 { branches.pop().unwrap() } else { BrNode::Alt(branches) })
        })();
        self.depth -= 1;
        res
    }

    fn parse_seq(&mut self) -> Result<BrNode, String> {
        let mut items = Vec::new();
        while self.pos < self.cs.len() && !matches!(self.cs[self.pos], '|' | ')') {
            let mut atom = self.parse_atom()?;
            while self.pos < self.cs.len() {
                let (min, max) = match self.cs[self.pos] {
                    '*' => {
                        self.pos += 1;
                        (0, None)
                    }
                    '+' => {
                        self.pos += 1;
                        (1, None)
                    }
                    '?' => {
                        self.pos += 1;
                        (0, Some(1))
                    }
                    '{' => {
                        if let Some((min, max, next_pos)) = self.try_parse_brace() {
                            self.pos = next_pos;
                            (min, max)
                        } else {
                            break;
                        }
                    }
                    _ => break,
                };
                let mut lazy = false;
                if self.pcre && self.pos < self.cs.len() {
                    if self.cs[self.pos] == '?' {
                        lazy = true;
                        self.pos += 1;
                    } else if self.cs[self.pos] == '+' {
                        return Err("possessive quantifiers are not supported".into());
                    }
                }
                atom = BrNode::Rep { node: Box::new(atom), min, max, lazy };
                if self.pcre {
                    break;
                }
            }
            items.push(atom);
        }
        Ok(if items.len() == 1 { items.pop().unwrap() } else { BrNode::Seq(items) })
    }

    fn try_parse_brace(&self) -> Option<(usize, Option<usize>, usize)> {
        let mut j = self.pos + 1;
        let s1 = j;
        while j < self.cs.len() && self.cs[j].is_ascii_digit() {
            j += 1;
        }
        if j == s1 || j >= self.cs.len() {
            return None;
        }
        let min: usize = self.cs[s1..j].iter().collect::<String>().parse().ok()?;
        if self.cs[j] == '}' {
            return Some((min, Some(min), j + 1));
        }
        if self.cs[j] != ',' {
            return None;
        }
        j += 1;
        let s2 = j;
        while j < self.cs.len() && self.cs[j].is_ascii_digit() {
            j += 1;
        }
        if j >= self.cs.len() || self.cs[j] != '}' {
            return None;
        }
        let max = if j == s2 {
            None
        } else {
            Some(self.cs[s2..j].iter().collect::<String>().parse().ok()?)
        };
        Some((min, max, j + 1))
    }

    fn parse_atom(&mut self) -> Result<BrNode, String> {
        let c = self.cs[self.pos];
        self.pos += 1;
        match c {
            '^' => Ok(BrNode::AnchorStart),
            '$' => Ok(BrNode::AnchorEnd),
            '.' => Ok(BrNode::Any),
            '(' => {
                if self.pcre && self.pos < self.cs.len() && self.cs[self.pos] == '?' {
                    let kind = self.cs.get(self.pos + 1).copied();
                    match kind {
                        Some(':') => {
                            self.pos += 2;
                            let inner = self.parse_alt()?;
                            if self.pos >= self.cs.len() || self.cs[self.pos] != ')' {
                                return Err("unmatched '('".into());
                            }
                            self.pos += 1;
                            return Ok(inner);
                        }
                        Some('=') | Some('!') => {
                            let want = kind == Some('=');
                            self.pos += 2;
                            let inner = self.parse_alt()?;
                            if self.pos >= self.cs.len() || self.cs[self.pos] != ')' {
                                return Err("unmatched '('".into());
                            }
                            self.pos += 1;
                            return Ok(BrNode::Lookahead(want, Box::new(inner)));
                        }
                        Some('<') => {
                            let lb_kind = self.cs.get(self.pos + 2).copied();
                            if matches!(lb_kind, Some('=') | Some('!')) {
                                let want = lb_kind == Some('=');
                                self.pos += 3;
                                let inner = self.parse_alt()?;
                                if self.pos >= self.cs.len() || self.cs[self.pos] != ')' {
                                    return Err("unmatched '('".into());
                                }
                                self.pos += 1;
                                return Ok(BrNode::Lookbehind(want, Box::new(inner)));
                            }
                            return Err("unsupported PCRE group syntax".into());
                        }
                        _ => return Err("unsupported PCRE group syntax".into()),
                    }
                }
                self.groups += 1;
                let idx = self.groups;
                let inner = self.parse_alt()?;
                if self.pos >= self.cs.len() || self.cs[self.pos] != ')' {
                    return Err("unmatched '('".into());
                }
                self.pos += 1;
                Ok(BrNode::Group(idx, Box::new(inner)))
            }
            '[' => self.parse_bracket(),
            '\\' => {
                if self.pos >= self.cs.len() {
                    return Err("trailing backslash".into());
                }
                let n = self.cs[self.pos];
                self.pos += 1;
                match n {
                    '1'..='9' => {
                        let idx = (n as u8 - b'0') as usize;
                        if idx > self.groups {
                            return Err(format!("invalid backreference \\{}", idx));
                        }
                        Ok(BrNode::Backref(idx))
                    }
                    'b' | '<' | '>' => Ok(BrNode::WordBound(true)),
                    'B' => Ok(BrNode::WordBound(false)),
                    'd' => if self.pcre {
                        Ok(BrNode::Class { neg: false, ranges: vec![('0', '9')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: false, ranges: vec![], classes: vec![PosixCls::Digit], raw_bytes: vec![] })
                    },
                    'D' => if self.pcre {
                        Ok(BrNode::Class { neg: true, ranges: vec![('0', '9')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: true, ranges: vec![], classes: vec![PosixCls::Digit], raw_bytes: vec![] })
                    },
                    'w' => if self.pcre {
                        Ok(BrNode::Class { neg: false, ranges: vec![('0', '9'), ('A', 'Z'), ('a', 'z'), ('_', '_')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: false, ranges: vec![], classes: vec![PosixCls::Word], raw_bytes: vec![] })
                    },
                    'W' => if self.pcre {
                        Ok(BrNode::Class { neg: true, ranges: vec![('0', '9'), ('A', 'Z'), ('a', 'z'), ('_', '_')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: true, ranges: vec![], classes: vec![PosixCls::Word], raw_bytes: vec![] })
                    },
                    's' => if self.pcre {
                        Ok(BrNode::Class { neg: false, ranges: vec![(' ', ' '), ('\t', '\t'), ('\n', '\n'), ('\r', '\r'), ('\x0c', '\x0c')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: false, ranges: vec![], classes: vec![PosixCls::Space], raw_bytes: vec![] })
                    },
                    'S' => if self.pcre {
                        Ok(BrNode::Class { neg: true, ranges: vec![(' ', ' '), ('\t', '\t'), ('\n', '\n'), ('\r', '\r'), ('\x0c', '\x0c')], classes: vec![], raw_bytes: vec![] })
                    } else {
                        Ok(BrNode::Class { neg: true, ranges: vec![], classes: vec![PosixCls::Space], raw_bytes: vec![] })
                    },
                    't' if self.pcre => Ok(BrNode::Lit('\t')),
                    'n' if self.pcre => Ok(BrNode::Lit('\n')),
                    'r' if self.pcre => Ok(BrNode::Lit('\r')),
                    'x' if self.pcre => Ok(BrNode::Lit(self.parse_hex_escape()?)),
                    'K' if self.pcre => Ok(BrNode::ResetStart),
                    other if other == crate::shell::RAW_BYTE_ESC => {
                        if self.pos < self.cs.len() && (0x10FF7F..=0x10FFFF).contains(&(self.cs[self.pos] as u32)) {
                            let nx = self.cs[self.pos];
                            self.pos += 1;
                            Ok(BrNode::Lit(nx))
                        } else {
                            Ok(BrNode::Lit(other))
                        }
                    }
                    other if (0x10FF80..=0x10FFFF).contains(&(other as u32)) => {
                        Ok(BrNode::RawByte((other as u32 - crate::shell::RAW_BYTE_BASE) as u8))
                    }
                    other => Ok(BrNode::Lit(other)),
                }
            }
            other if other == crate::shell::RAW_BYTE_ESC => {
                if self.pos < self.cs.len() && (0x10FF7F..=0x10FFFF).contains(&(self.cs[self.pos] as u32)) {
                    let nx = self.cs[self.pos];
                    self.pos += 1;
                    Ok(BrNode::Lit(nx))
                } else {
                    Ok(BrNode::Lit(other))
                }
            }
            other if (0x10FF80..=0x10FFFF).contains(&(other as u32)) => {
                Ok(BrNode::RawByte((other as u32 - crate::shell::RAW_BYTE_BASE) as u8))
            }
            other => Ok(BrNode::Lit(other)),
        }
    }

    fn read_bracket_atom(&mut self) -> Result<Result<char, u8>, String> {
        let c = self.cs[self.pos];
        if c == crate::shell::RAW_BYTE_ESC {
            if self.pos + 1 < self.cs.len() && (0x10FF7F..=0x10FFFF).contains(&(self.cs[self.pos + 1] as u32)) {
                let nx = self.cs[self.pos + 1];
                self.pos += 2;
                return Ok(Ok(nx));
            }
            self.pos += 1;
            return Ok(Ok(c));
        }
        if (0x10FF80..=0x10FFFF).contains(&(c as u32)) {
            self.pos += 1;
            return Ok(Err((c as u32 - crate::shell::RAW_BYTE_BASE) as u8));
        }
        if c == '\\' && self.pos + 1 < self.cs.len() {
            let esc = self.cs[self.pos + 1];
            if esc == crate::shell::RAW_BYTE_ESC
                && self.pos + 2 < self.cs.len()
                && (0x10FF7F..=0x10FFFF).contains(&(self.cs[self.pos + 2] as u32))
            {
                let nx = self.cs[self.pos + 2];
                self.pos += 3;
                return Ok(Ok(nx));
            }
            if (0x10FF80..=0x10FFFF).contains(&(esc as u32)) {
                self.pos += 2;
                return Ok(Err((esc as u32 - crate::shell::RAW_BYTE_BASE) as u8));
            }
            self.pos += 2;
            if self.pcre {
                let ch = match esc {
                    't' => '\t',
                    'n' => '\n',
                    'r' => '\r',
                    'x' => self.parse_hex_escape()?,
                    other => other,
                };
                return Ok(Ok(ch));
            }
            return Ok(Ok(esc));
        }
        self.pos += 1;
        Ok(Ok(c))
    }

    fn parse_bracket(&mut self) -> Result<BrNode, String> {
        let mut neg = false;
        if self.pos < self.cs.len() && self.cs[self.pos] == '^' {
            neg = true;
            self.pos += 1;
        }
        let mut ranges = Vec::new();
        let mut classes = Vec::new();
        let mut raw_bytes = Vec::new();
        let mut first = true;
        while self.pos < self.cs.len() {
            let c = self.cs[self.pos];
            if c == ']' && !first {
                self.pos += 1;
                return Ok(BrNode::Class { neg, ranges, classes, raw_bytes });
            }
            first = false;
            if c == '[' && self.pos + 1 < self.cs.len() && self.cs[self.pos + 1] == ':' {
                let mut k = self.pos + 2;
                while k + 1 < self.cs.len() && !(self.cs[k] == ':' && self.cs[k + 1] == ']') {
                    k += 1;
                }
                if k + 1 < self.cs.len() {
                    let name: String = self.cs[self.pos + 2..k].iter().collect();
                    if let Some(cls) = PosixCls::from_name(&name) {
                        classes.push(cls);
                    }
                    self.pos = k + 2;
                    continue;
                }
            }
            let start_atom = self.read_bracket_atom()?;
            if self.pos + 1 < self.cs.len() && self.cs[self.pos] == '-' && self.cs[self.pos + 1] != ']' {
                self.pos += 1;
                let end_atom = self.read_bracket_atom()?;
                match (start_atom, end_atom) {
                    (Ok(lo), Ok(hi)) => ranges.push((lo, hi)),
                    (Err(lo), Err(hi)) => {
                        for b in lo..=hi {
                            raw_bytes.push(b);
                        }
                    }
                    (a, b) => {
                        match a {
                            Ok(ch) => ranges.push((ch, ch)),
                            Err(rb) => raw_bytes.push(rb),
                        }
                        match b {
                            Ok(ch) => ranges.push((ch, ch)),
                            Err(rb) => raw_bytes.push(rb),
                        }
                    }
                }
            } else {
                match start_atom {
                    Ok(ch) => ranges.push((ch, ch)),
                    Err(rb) => raw_bytes.push(rb),
                }
            }
        }
        Err("unmatched '['".into())
    }
}

/// Decode one character (or raw byte fallback) at `pos` in `hay`, returning `(char, byte_len)`.
#[inline]
pub(super) fn next_unit(hay: &[u8], pos: usize) -> Option<(char, usize)> {
    if pos >= hay.len() {
        return None;
    }
    let b = hay[pos];
    if b < 0x80 {
        return Some((b as char, 1));
    }
    let max_len = (hay.len() - pos).min(4);
    for len in 2..=max_len {
        if let Ok(s) = std::str::from_utf8(&hay[pos..pos + len]) {
            if let Some(ch) = s.chars().next() {
                return Some((ch, ch.len_utf8()));
            }
        }
    }
    Some((b as char, 1))
}

#[inline]
fn prev_is_word(hay: &[u8], pos: usize, ascii_only: bool) -> bool {
    if pos == 0 {
        return false;
    }
    let b = hay[pos - 1];
    if b < 0x80 {
        return b.is_ascii_alphanumeric() || b == b'_';
    }
    if ascii_only {
        return false;
    }
    let start = pos.saturating_sub(4);
    for s in start..pos {
        if let Ok(st) = std::str::from_utf8(&hay[s..pos]) {
            if let Some(ch) = st.chars().last() {
                return ch.is_alphanumeric() || ch == '_';
            }
        }
    }
    false
}

#[inline]
fn cur_is_word(hay: &[u8], pos: usize, ascii_only: bool) -> bool {
    if ascii_only {
        return hay.get(pos).is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_');
    }
    match next_unit(hay, pos) {
        Some((c, _)) => c.is_alphanumeric() || c == '_',
        None => false,
    }
}

#[inline]
fn chars_eq(a: char, b: char, icase: bool) -> bool {
    if a == b {
        true
    } else if icase {
        a.to_lowercase().eq(b.to_lowercase())
    } else {
        false
    }
}

#[inline]
fn bytes_eq_icase(a: &[u8], b: &[u8], icase: bool) -> bool {
    if !icase {
        return a == b;
    }
    if let (Ok(sa), Ok(sb)) = (std::str::from_utf8(a), std::str::from_utf8(b)) {
        sa.chars().count() == sb.chars().count()
            && sa.chars().zip(sb.chars()).all(|(x, y)| chars_eq(x, y, true))
    } else {
        a.eq_ignore_ascii_case(b)
    }
}

const BACKREF_STEP_LIMIT: usize = 2_000_000;

#[derive(Clone, Copy)]
enum BrUndo {
    CapStart(usize, usize),
    Cap(usize, Option<(usize, usize)>),
    Rep(usize, usize, usize),
    ResetStart(Option<usize>),
}

#[derive(Clone, Copy)]
struct BrChoice {
    pc: usize,
    pos: usize,
    trail_len: usize,
}

#[derive(Default)]
struct BrFrame {
    caps: Vec<Option<(usize, usize)>>,
    cap_starts: Vec<usize>,
    reps: Vec<usize>,
    rep_pos: Vec<usize>,
    trail: Vec<BrUndo>,
    choices: Vec<BrChoice>,
    best_caps: Vec<Option<(usize, usize)>>,
    reset_start: Option<usize>,
    best_reset_start: Option<usize>,
}

struct BrFrameGuard(Option<BrFrame>);

thread_local! {
    static BR_FRAME_POOL: std::cell::Cell<Vec<BrFrame>> = const { std::cell::Cell::new(Vec::new()) };
}

impl BrFrameGuard {
    #[inline]
    pub(super) fn take(ncaps: usize, nreps: usize) -> Self {
        let mut frame = BR_FRAME_POOL.with(|c| {
            let mut pool = c.take();
            let f = pool.pop();
            c.set(pool);
            f
        }).unwrap_or_default();
        frame.caps.resize(ncaps, None);
        frame.cap_starts.resize(ncaps, 0);
        frame.reps.resize(nreps, 0);
        frame.rep_pos.resize(nreps, usize::MAX);
        Self(Some(frame))
    }
    #[inline]
    fn get_mut(&mut self) -> &mut BrFrame {
        self.0.as_mut().unwrap()
    }
}

impl Drop for BrFrameGuard {
    #[inline]
    fn drop(&mut self) {
        if let Some(frame) = self.0.take() {
            BR_FRAME_POOL.with(|c| {
                let mut pool = c.take();
                if pool.len() < 8 {
                    pool.push(frame);
                }
                c.set(pool);
            });
        }
    }
}

impl BackrefRegex {
    pub(crate) fn compile_ere(ere: &str, icase: bool, multiline: bool, pcre: bool) -> Result<Self, String> {
        BrParser::parse(ere, icase, multiline, pcre)
    }

    #[inline]
    pub(crate) fn best_req_finder(&self) -> Option<&memchr::memmem::Finder<'static>> {
        self.req_finders
            .first()
            .map(|(f, _)| f)
            .or_else(|| self.prefix_lit.as_ref().map(|(f, _)| f))
    }

    #[inline]
    fn check_req_finders(&self, hay: &[u8], start: usize) -> bool {
        for (finder, from_start) in &self.req_finders {
            let slice = if *from_start { &hay[start..] } else { hay };
            if finder.find(slice).is_none() {
                return false;
            }
        }
        true
    }

    pub(crate) fn find_span_at(&self, hay: &[u8], start: usize, word: bool, longest: bool) -> Result<Option<(usize, usize)>, String> {
        if start > hay.len() {
            return Ok(None);
        }
        if self.anchored_start && !self.multiline && start > 0 {
            return Ok(None);
        }
        if !self.check_req_finders(hay, start) {
            return Ok(None);
        }
        let mut steps = 0usize;
        let ncaps = self.num_groups + 1;
        let want_longest = longest && !self.pcre;

        if self.anchored_start && !self.multiline {
            if let Some((ref pf, 0)) = self.prefix_lit {
                if !hay.starts_with(pf.needle()) {
                    return Ok(None);
                }
            }
            if word && prev_is_word(hay, 0, self.pcre) {
                return Ok(None);
            }
            let mut fg = BrFrameGuard::take(ncaps, self.num_reps);
            let f = fg.get_mut();
            return Ok(self.exec_at(hay, 0, 0, None, word, want_longest, false, &mut steps, f)?.map(|end| (f.reset_start.unwrap_or(0), end)));
        }

        let mut fg = BrFrameGuard::take(ncaps, self.num_reps);
        let f = fg.get_mut();

        if let Some((ref pf, off)) = self.prefix_lit {
            let mut search = start.saturating_sub(off);
            while search <= hay.len() {
                let Some(rel) = pf.find(&hay[search..]) else {
                    return Ok(None);
                };
                let hit = search + rel;
                search = hit + 1;
                let pos = hit + off;
                if pos < start {
                    continue;
                }
                if pos > hay.len() {
                    return Ok(None);
                }
                if (!self.anchored_start || pos == 0 || (self.multiline && hay[pos - 1] == b'\n'))
                    && (!word || !prev_is_word(hay, pos, self.pcre))
                {
                    if let Some(end) = self.exec_at(hay, pos, 0, None, word, want_longest, false, &mut steps, f)? {
                        return Ok(Some((f.reset_start.unwrap_or(pos), end)));
                    }
                }
            }
            return Ok(None);
        }

        let mut pos = start;
        loop {
            if (!self.anchored_start || pos == 0 || (self.multiline && hay[pos - 1] == b'\n'))
                && (!word || !prev_is_word(hay, pos, self.pcre))
            {
                if let Some(end) = self.exec_at(hay, pos, 0, None, word, want_longest, false, &mut steps, f)? {
                    return Ok(Some((f.reset_start.unwrap_or(pos), end)));
                }
            }
            if pos >= hay.len() {
                return Ok(None);
            }
            let Some((_, adv)) = next_unit(hay, pos) else {
                return Ok(None);
            };
            pos += adv;
        }
    }

    pub(crate) fn matches_full(&self, hay: &[u8]) -> Result<bool, String> {
        if !self.check_req_finders(hay, 0) {
            return Ok(false);
        }
        if let Some((ref pf, 0)) = self.prefix_lit {
            if !hay.starts_with(pf.needle()) {
                return Ok(false);
            }
        }
        let mut steps = 0usize;
        let ncaps = self.num_groups + 1;
        let mut fg = BrFrameGuard::take(ncaps, self.num_reps);
        let f = fg.get_mut();
        Ok(self.exec_at(hay, 0, 0, Some(hay.len()), false, false, false, &mut steps, f)?.is_some())
    }

    /// Iterative heap-backed backtracking VM for patterns with `\1..\9` or PCRE lookaround.
    /// Uses O(1) native call stack regardless of input line length and reports an explicit
    /// error when the backtracking step budget (2,000,000 steps) is exceeded.
    pub(super) fn find_at(&self, hay: &[u8], start: usize) -> Result<Option<Vec<Option<(usize, usize)>>>, String> {
        if start > hay.len() {
            return Ok(None);
        }
        if self.anchored_start && !self.multiline && start > 0 {
            return Ok(None);
        }
        if !self.check_req_finders(hay, start) {
            return Ok(None);
        }
        let mut steps = 0usize;
        let ncaps = self.num_groups + 1;
        let mut fg = BrFrameGuard::take(ncaps, self.num_reps);
        let f = fg.get_mut();

        if self.anchored_start && !self.multiline {
            if let Some((ref pf, 0)) = self.prefix_lit {
                if !hay.starts_with(pf.needle()) {
                    return Ok(None);
                }
            }
            if let Some(end) = self.exec_at(hay, 0, 0, None, false, !self.pcre, false, &mut steps, f)? {
                let mut out = f.caps.clone();
                out[0] = Some((0, end));
                return Ok(Some(out));
            }
            return Ok(None);
        }

        if let Some((ref pf, off)) = self.prefix_lit {
            let mut search = start.saturating_sub(off);
            while search <= hay.len() {
                let Some(rel) = pf.find(&hay[search..]) else {
                    return Ok(None);
                };
                let hit = search + rel;
                search = hit + 1;
                let pos = hit + off;
                if pos < start {
                    continue;
                }
                if pos > hay.len() {
                    return Ok(None);
                }
                if !self.anchored_start || pos == 0 || hay[pos - 1] == b'\n' {
                    if let Some(end) = self.exec_at(hay, pos, 0, None, false, !self.pcre, false, &mut steps, f)? {
                        let mut out = f.caps.clone();
                        out[0] = Some((pos, end));
                        return Ok(Some(out));
                    }
                }
            }
            return Ok(None);
        }

        let mut pos = start;
        loop {
            if !self.anchored_start || pos == 0 || hay[pos - 1] == b'\n' {
                if let Some(end) = self.exec_at(hay, pos, 0, None, false, !self.pcre, false, &mut steps, f)? {
                    let mut out = f.caps.clone();
                    out[0] = Some((pos, end));
                    return Ok(Some(out));
                }
            }
            if pos >= hay.len() {
                return Ok(None);
            }
            let Some((_, adv)) = next_unit(hay, pos) else {
                return Ok(None);
            };
            pos += adv;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_at(
        &self,
        hay: &[u8],
        start_pos: usize,
        start_pc: usize,
        require_end_at: Option<usize>,
        require_word_end: bool,
        longest: bool,
        preserve_caps: bool,
        steps: &mut usize,
        f: &mut BrFrame,
    ) -> Result<Option<usize>, String> {
        if !preserve_caps {
            f.caps.fill(None);
            f.cap_starts.fill(0);
        }
        f.reps.fill(0);
        f.rep_pos.fill(usize::MAX);
        f.trail.clear();
        f.choices.clear();
        f.reset_start = None;
        f.best_reset_start = None;

        let mut pc = start_pc;
        let mut pos = start_pos;
        let mut best_end: Option<usize> = None;
        f.best_caps.clear();

        loop {
            *steps += 1;
            if *steps >= BACKREF_STEP_LIMIT {
                return Err("regular expression backtracking limit exceeded".into());
            }
            let prune = require_end_at.is_some_and(|end| pos > end);
            if !prune {
                match self.prog[pc] {
                    BrInst::Match => {
                        if require_end_at.map_or(true, |end| pos == end)
                            && (!require_word_end || !cur_is_word(hay, pos, self.pcre))
                        {
                            if !longest {
                                return Ok(Some(pos));
                            }
                            if best_end.map_or(true, |be| pos > be) {
                                best_end = Some(pos);
                                f.best_caps.clear();
                                f.best_caps.extend_from_slice(&f.caps);
                                f.best_reset_start = f.reset_start;
                            }
                        }
                    }
                    BrInst::Jump(t) => {
                        pc = t;
                        continue;
                    }
                    BrInst::Split(a, b) => {
                        f.choices.push(BrChoice { pc: b, pos, trail_len: f.trail.len() });
                        pc = a;
                        continue;
                    }
                    BrInst::RepInit(slot) => {
                        f.trail.push(BrUndo::Rep(slot, f.reps[slot], f.rep_pos[slot]));
                        f.reps[slot] = 0;
                        f.rep_pos[slot] = usize::MAX;
                        pc += 1;
                        continue;
                    }
                    BrInst::RepStep { slot, min, max, lazy, body, exit } => {
                        let count = f.reps[slot];
                        // Fast tight loop for terminal greedy ASCII character-class runs (`[0-9]+`, `[a-z]*`, etc.).
                        if count == 0
                            && !lazy
                            && max.is_none()
                            && !require_word_end
                            && require_end_at.is_none()
                            && matches!(self.prog.get(body + 1), Some(BrInst::Jump(j)) if *j == pc)
                            && matches!(self.prog.get(exit), Some(BrInst::Match))
                        {
                            if let Some(&BrInst::Class(cid)) = self.prog.get(body) {
                                let cls = &self.classes[cid];
                                let mut p = pos;
                                let mut n = 0usize;
                                while p < hay.len() {
                                    let b0 = hay[p];
                                    if b0 >= 0x80 {
                                        break;
                                    }
                                    if cls.matches_ascii(b0) {
                                        p += 1;
                                        n += 1;
                                    } else {
                                        break;
                                    }
                                }
                                // Only take the direct jump if the run stopped at EOF or an ASCII non-match
                                // (if a non-ASCII byte was hit, fall through to the general Unicode loop).
                                if p == hay.len() || hay[p] < 0x80 {
                                    if n >= min {
                                        pos = p;
                                        pc = exit;
                                        continue;
                                    } else if let Some(ch) = f.choices.pop() {
                                        while f.trail.len() > ch.trail_len {
                                            match f.trail.pop().unwrap() {
                                                BrUndo::CapStart(i, v) => f.cap_starts[i] = v,
                                                BrUndo::Cap(i, v) => f.caps[i] = v,
                                                BrUndo::Rep(s, c, p) => {
                                                    f.reps[s] = c;
                                                    f.rep_pos[s] = p;
                                                }
                                                BrUndo::ResetStart(v) => f.reset_start = v,
                                            }
                                        }
                                        pc = ch.pc;
                                        pos = ch.pos;
                                        continue;
                                    } else {
                                        if let Some(be) = best_end {
                                            f.caps.copy_from_slice(&f.best_caps);
                                            f.reset_start = f.best_reset_start;
                                            return Ok(Some(be));
                                        }
                                        return Ok(None);
                                    }
                                }
                            }
                        }
                        // SIMD fast-skip/jump for `.*` / `.+` immediately followed by `\1..\9` or ASCII literal.
                        if count == 0
                            && !self.icase
                            && max.is_none()
                            && min <= 1
                            && matches!(self.prog.get(body), Some(BrInst::Any))
                            && matches!(self.prog.get(body + 1), Some(BrInst::Jump(j)) if *j == pc)
                        {
                            let search_start = if min == 0 {
                                Some(pos)
                            } else {
                                next_unit(hay, pos).map(|(_, adv)| pos + adv)
                            };
                            if let Some(ss) = search_start {
                                match self.prog.get(exit) {
                                    Some(&BrInst::Backref(idx)) => {
                                        if let Some(Some((gs, ge))) = f.caps.get(idx).copied() {
                                            let cap = &hay[gs..ge];
                                            if !cap.is_empty() {
                                                let direct_match = matches!(self.prog.get(exit + 1), Some(BrInst::Match))
                                                    && require_end_at.is_none()
                                                    && !require_word_end
                                                    && !longest;
                                                if direct_match {
                                                    let hit = if lazy {
                                                        memchr::memmem::find(&hay[ss..], cap)
                                                    } else {
                                                        memchr::memmem::rfind(&hay[ss..], cap)
                                                    };
                                                    if let Some(rel) = hit {
                                                        pos = ss + rel + cap.len();
                                                        pc = exit + 1;
                                                        continue;
                                                    }
                                                } else if memchr::memmem::find(&hay[ss..], cap).is_some() {
                                                    // exists: fall through to normal loop
                                                } else {
                                                    // impossible to match `\idx` anywhere ahead: prune immediately
                                                    // (fall through to choice pop)
                                                    // jump straight past RepStep block
                                                    if let Some(ch) = f.choices.pop() {
                                                        while f.trail.len() > ch.trail_len {
                                                            match f.trail.pop().unwrap() {
                                                                BrUndo::CapStart(i, v) => f.cap_starts[i] = v,
                                                                BrUndo::Cap(i, v) => f.caps[i] = v,
                                                                BrUndo::Rep(s, c, p) => {
                                                                    f.reps[s] = c;
                                                                    f.rep_pos[s] = p;
                                                                }
                                                                BrUndo::ResetStart(v) => f.reset_start = v,
                                                            }
                                                        }
                                                        pc = ch.pc;
                                                        pos = ch.pos;
                                                        continue;
                                                    } else {
                                                        if let Some(be) = best_end {
                                                            f.caps.copy_from_slice(&f.best_caps);
                                                            f.reset_start = f.best_reset_start;
                                                            return Ok(Some(be));
                                                        }
                                                        return Ok(None);
                                                    }
                                                }
                                                if direct_match {
                                                    // No match found in direct_match mode: fail immediately
                                                    if let Some(ch) = f.choices.pop() {
                                                        while f.trail.len() > ch.trail_len {
                                                            match f.trail.pop().unwrap() {
                                                                BrUndo::CapStart(i, v) => f.cap_starts[i] = v,
                                                                BrUndo::Cap(i, v) => f.caps[i] = v,
                                                                BrUndo::Rep(s, c, p) => {
                                                                    f.reps[s] = c;
                                                                    f.rep_pos[s] = p;
                                                                }
                                                                BrUndo::ResetStart(v) => f.reset_start = v,
                                                            }
                                                        }
                                                        pc = ch.pc;
                                                        pos = ch.pos;
                                                        continue;
                                                    } else {
                                                        if let Some(be) = best_end {
                                                            f.caps.copy_from_slice(&f.best_caps);
                                                            f.reset_start = f.best_reset_start;
                                                            return Ok(Some(be));
                                                        }
                                                        return Ok(None);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    Some(&BrInst::Lit(ch)) if ch.is_ascii() => {
                                        if memchr::memchr(ch as u8, &hay[ss..]).is_none() {
                                            if let Some(ch) = f.choices.pop() {
                                                while f.trail.len() > ch.trail_len {
                                                    match f.trail.pop().unwrap() {
                                                        BrUndo::CapStart(i, v) => f.cap_starts[i] = v,
                                                        BrUndo::Cap(i, v) => f.caps[i] = v,
                                                        BrUndo::Rep(s, c, p) => {
                                                            f.reps[s] = c;
                                                            f.rep_pos[s] = p;
                                                        }
                                                        BrUndo::ResetStart(v) => f.reset_start = v,
                                                    }
                                                }
                                                pc = ch.pc;
                                                pos = ch.pos;
                                                continue;
                                            } else {
                                                if let Some(be) = best_end {
                                                    f.caps.copy_from_slice(&f.best_caps);
                                                    f.reset_start = f.best_reset_start;
                                                    return Ok(Some(be));
                                                }
                                                return Ok(None);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if !(count > min && pos == f.rep_pos[slot]) {
                            let can_more = max.map_or(true, |m| count < m);
                            let can_stop = count >= min;
                            if can_more && can_stop {
                                if lazy {
                                    f.trail.push(BrUndo::Rep(slot, count, f.rep_pos[slot]));
                                    f.reps[slot] = count + 1;
                                    f.rep_pos[slot] = pos;
                                    f.choices.push(BrChoice { pc: body, pos, trail_len: f.trail.len() });
                                    pc = exit;
                                } else {
                                    f.choices.push(BrChoice { pc: exit, pos, trail_len: f.trail.len() });
                                    f.trail.push(BrUndo::Rep(slot, count, f.rep_pos[slot]));
                                    f.reps[slot] = count + 1;
                                    f.rep_pos[slot] = pos;
                                    pc = body;
                                }
                                continue;
                            } else if can_more {
                                f.trail.push(BrUndo::Rep(slot, count, f.rep_pos[slot]));
                                f.reps[slot] = count + 1;
                                f.rep_pos[slot] = pos;
                                pc = body;
                                continue;
                            } else if can_stop {
                                pc = exit;
                                continue;
                            }
                        }
                    }
                    BrInst::GroupStart(idx) => {
                        f.trail.push(BrUndo::CapStart(idx, f.cap_starts[idx]));
                        f.cap_starts[idx] = pos;
                        pc += 1;
                        continue;
                    }
                    BrInst::GroupEnd(idx) => {
                        f.trail.push(BrUndo::Cap(idx, f.caps[idx]));
                        f.caps[idx] = Some((f.cap_starts[idx], pos));
                        pc += 1;
                        continue;
                    }
                    BrInst::Lookahead { want, body, after } => {
                        let mut sub_fg = BrFrameGuard::take(f.caps.len(), self.num_reps);
                        let sub = sub_fg.get_mut();
                        if self.num_groups > 0 {
                            sub.caps.copy_from_slice(&f.caps);
                            sub.cap_starts.copy_from_slice(&f.cap_starts);
                        }
                        let matched = self.exec_at(hay, pos, body, None, false, false, true, steps, sub)?.is_some();
                        if matched == want {
                            if want && self.num_groups > 0 {
                                for idx in 1..f.caps.len() {
                                    if sub.caps[idx] != f.caps[idx] {
                                        f.trail.push(BrUndo::Cap(idx, f.caps[idx]));
                                        f.caps[idx] = sub.caps[idx];
                                    }
                                    if sub.cap_starts[idx] != f.cap_starts[idx] {
                                        f.trail.push(BrUndo::CapStart(idx, f.cap_starts[idx]));
                                        f.cap_starts[idx] = sub.cap_starts[idx];
                                    }
                                }
                            }
                            pc = after;
                            continue;
                        }
                    }
                    BrInst::Lookbehind { want, body, after, fixed_len } => {
                        let mut sub_fg = BrFrameGuard::take(f.caps.len(), self.num_reps);
                        let sub = sub_fg.get_mut();
                        let matched = if let Some(flen) = fixed_len {
                            if pos >= flen && (pos - flen == 0 || (hay[pos - flen] & 0xC0) != 0x80) {
                                if self.num_groups > 0 {
                                    sub.caps.copy_from_slice(&f.caps);
                                    sub.cap_starts.copy_from_slice(&f.cap_starts);
                                }
                                self.exec_at(hay, pos - flen, body, Some(pos), false, false, true, steps, sub)?.is_some()
                            } else {
                                false
                            }
                        } else {
                            let mut hit = false;
                            let mut cand = pos;
                            loop {
                                if cand == 0 || cand == hay.len() || (hay[cand] & 0xC0) != 0x80 {
                                    if self.num_groups > 0 {
                                        sub.caps.copy_from_slice(&f.caps);
                                        sub.cap_starts.copy_from_slice(&f.cap_starts);
                                    }
                                    if self.exec_at(hay, cand, body, Some(pos), false, false, true, steps, sub)?.is_some() {
                                        hit = true;
                                        break;
                                    }
                                }
                                if cand == 0 {
                                    break;
                                }
                                cand -= 1;
                            }
                            hit
                        };
                        if matched == want {
                            if want && self.num_groups > 0 {
                                for idx in 1..f.caps.len() {
                                    if sub.caps[idx] != f.caps[idx] {
                                        f.trail.push(BrUndo::Cap(idx, f.caps[idx]));
                                        f.caps[idx] = sub.caps[idx];
                                    }
                                    if sub.cap_starts[idx] != f.cap_starts[idx] {
                                        f.trail.push(BrUndo::CapStart(idx, f.cap_starts[idx]));
                                        f.cap_starts[idx] = sub.cap_starts[idx];
                                    }
                                }
                            }
                            pc = after;
                            continue;
                        }
                    }
                    BrInst::AnchorStart => {
                        if pos == 0 || (self.multiline && hay[pos - 1] == b'\n') {
                            pc += 1;
                            continue;
                        }
                    }
                    BrInst::AnchorEnd => {
                        if pos == hay.len() || (self.multiline && hay[pos] == b'\n') {
                            pc += 1;
                            continue;
                        }
                    }
                    BrInst::WordBound(want) => {
                        let is_b = prev_is_word(hay, pos, self.pcre) != cur_is_word(hay, pos, self.pcre);
                        if is_b == want {
                            pc += 1;
                            continue;
                        }
                    }
                    BrInst::ResetStart => {
                        f.trail.push(BrUndo::ResetStart(f.reset_start));
                        f.reset_start = Some(pos);
                        pc += 1;
                        continue;
                    }
                    BrInst::Any => {
                        if let Some((_, adv)) = next_unit(hay, pos) {
                            pos += adv;
                            pc += 1;
                            continue;
                        }
                    }
                    BrInst::Lit(target) => {
                        if let Some((ch, adv)) = next_unit(hay, pos) {
                            if chars_eq(ch, target, self.icase) {
                                pos += adv;
                                pc += 1;
                                continue;
                            }
                        }
                    }
                    BrInst::RawByte(b) => {
                        if pos < hay.len() && hay[pos] == b {
                            pos += 1;
                            pc += 1;
                            continue;
                        }
                    }
                    BrInst::Class(cid) => {
                        if pos < hay.len() {
                            let b0 = hay[pos];
                            let cls = &self.classes[cid];
                            if b0 < 0x80 {
                                if cls.matches_ascii(b0) {
                                    pos += 1;
                                    pc += 1;
                                    continue;
                                }
                            } else {
                                let raw_hit = cls.has_raw() && cls.matches_raw_byte(b0);
                                if raw_hit && !cls.neg {
                                    pos += 1;
                                    pc += 1;
                                    continue;
                                }
                                if !(raw_hit && cls.neg) {
                                    if let Some((ch, adv)) = next_unit(hay, pos) {
                                        let mut hit = cls.ranges.iter().any(|&(lo, hi)| {
                                            if self.icase {
                                                let cl = ch.to_ascii_lowercase();
                                                let lol = lo.to_ascii_lowercase();
                                                let hil = hi.to_ascii_lowercase();
                                                (cl >= lol && cl <= hil) || (ch >= lo && ch <= hi)
                                            } else {
                                                ch >= lo && ch <= hi
                                            }
                                        });
                                        if !hit {
                                            hit = cls.classes.iter().any(|c| c.matches(ch));
                                        }
                                        if hit != cls.neg {
                                            pos += adv;
                                            pc += 1;
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    BrInst::Backref(idx) => {
                        if let Some(Some((gs, ge))) = f.caps.get(idx).copied() {
                            let slice = &hay[gs..ge];
                            if pos + slice.len() <= hay.len()
                                && bytes_eq_icase(&hay[pos..pos + slice.len()], slice, self.icase)
                            {
                                pos += slice.len();
                                pc += 1;
                                continue;
                            }
                        }
                    }
                }
            }
            if let Some(ch) = f.choices.pop() {
                while f.trail.len() > ch.trail_len {
                    match f.trail.pop().unwrap() {
                        BrUndo::CapStart(i, v) => f.cap_starts[i] = v,
                        BrUndo::Cap(i, v) => f.caps[i] = v,
                        BrUndo::Rep(s, c, p) => {
                            f.reps[s] = c;
                            f.rep_pos[s] = p;
                        }
                        BrUndo::ResetStart(v) => f.reset_start = v,
                    }
                }
                pc = ch.pc;
                pos = ch.pos;
            } else {
                if let Some(be) = best_end {
                    f.caps.copy_from_slice(&f.best_caps);
                    f.reset_start = f.best_reset_start;
                    return Ok(Some(be));
                }
                return Ok(None);
            }
        }
    }
}
