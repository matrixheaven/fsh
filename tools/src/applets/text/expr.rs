use super::*;

// ========================================================================= expr

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExprInt {
    neg: bool,
    /// Little-endian base 10^9 limbs; canonical zero has `limbs.is_empty()` and `neg == false`.
    limbs: Vec<u32>,
}

impl ExprInt {
    const BASE: u64 = 1_000_000_000;

    pub(super) fn zero() -> Self { Self { neg: false, limbs: Vec::new() } }

    /// Strict GNU `expr` integer grammar: `^-?[0-9]+$` (leading `+` is NOT an integer).
    fn parse_strict(s: &str) -> Option<Self> {
        let (neg, body) = match s.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, s),
        };
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let body = body.trim_start_matches('0');
        if body.is_empty() {
            return Some(Self::zero());
        }
        let mut limbs = Vec::with_capacity((body.len() + 8) / 9);
        let mut end = body.len();
        while end > 0 {
            let start = end.saturating_sub(9);
            let chunk: u32 = body[start..end].parse().ok()?;
            limbs.push(chunk);
            end = start;
        }
        let mut r = Self { neg, limbs };
        r.norm();
        Some(r)
    }

    pub(super) fn norm(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.neg = false;
        }
    }

    pub(super) fn is_zero(&self) -> bool { self.limbs.is_empty() }

    fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
        a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
    }

    fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let n = a.len().max(b.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let av = a.get(i).copied().unwrap_or(0) as u64;
            let bv = b.get(i).copied().unwrap_or(0) as u64;
            let s = av + bv + carry;
            out.push((s % Self::BASE) as u32);
            carry = s / Self::BASE;
        }
        if carry > 0 { out.push(carry as u32); }
        out
    }

    /// Requires `cmp_mag(a, b) != Less`.
    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let av = a[i] as i64;
            let bv = b.get(i).copied().unwrap_or(0) as i64;
            let mut d = av - bv - borrow;
            if d < 0 {
                d += Self::BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(d as u32);
        }
        out
    }

    pub(super) fn add(&self, o: &Self) -> Self {
        let mut r = if self.neg == o.neg {
            Self { neg: self.neg, limbs: Self::add_mag(&self.limbs, &o.limbs) }
        } else {
            match Self::cmp_mag(&self.limbs, &o.limbs) {
                Ordering::Less => Self { neg: o.neg, limbs: Self::sub_mag(&o.limbs, &self.limbs) },
                Ordering::Greater => Self { neg: self.neg, limbs: Self::sub_mag(&self.limbs, &o.limbs) },
                Ordering::Equal => Self::zero(),
            }
        };
        r.norm();
        r
    }

    pub(super) fn sub(&self, o: &Self) -> Self {
        let mut neg_o = o.clone();
        if !neg_o.is_zero() { neg_o.neg = !neg_o.neg; }
        self.add(&neg_o)
    }

    pub(super) fn mul(&self, o: &Self) -> Self {
        if self.is_zero() || o.is_zero() { return Self::zero(); }
        let mut out = vec![0u64; self.limbs.len() + o.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in o.limbs.iter().enumerate() {
                let prod = (a as u64) * (b as u64) + out[i + j] + carry;
                out[i + j] = prod % Self::BASE;
                carry = prod / Self::BASE;
            }
            out[i + o.limbs.len()] += carry;
        }
        let mut carry = 0u64;
        let mut limbs = Vec::with_capacity(out.len() + 1);
        for v in out {
            let s = v + carry;
            limbs.push((s % Self::BASE) as u32);
            carry = s / Self::BASE;
        }
        if carry > 0 { limbs.push(carry as u32); }
        let mut r = Self { neg: self.neg != o.neg, limbs };
        r.norm();
        r
    }

    fn cmp_val(&self, o: &Self) -> Ordering {
        match (self.neg, o.neg) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.limbs, &o.limbs),
            (true, true) => Self::cmp_mag(&o.limbs, &self.limbs),
        }
    }

    fn div_rem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
        if Self::cmp_mag(a, b) == Ordering::Less {
            return (Vec::new(), a.to_vec());
        }
        if b.len() == 1 {
            let d = b[0] as u64;
            let mut q = vec![0u32; a.len()];
            let mut rem = 0u64;
            for i in (0..a.len()).rev() {
                let cur = rem * Self::BASE + a[i] as u64;
                q[i] = (cur / d) as u32;
                rem = cur % d;
            }
            let r = if rem == 0 { Vec::new() } else { vec![rem as u32] };
            return (q, r);
        }
        // Long division in base 10^9 using binary search per quotient limb.
        let mut q = vec![0u32; a.len()];
        let mut rem: Vec<u32> = Vec::new();
        let b_int = Self { neg: false, limbs: b.to_vec() };
        for i in (0..a.len()).rev() {
            if !rem.is_empty() || a[i] != 0 {
                rem.insert(0, a[i]);
            }
            if Self::cmp_mag(&rem, b) == Ordering::Less {
                continue;
            }
            let (mut lo, mut hi) = (1u64, Self::BASE - 1);
            let mut best = 0u64;
            while lo <= hi {
                let mid = lo + (hi - lo) / 2;
                let prod = b_int.mul(&Self { neg: false, limbs: vec![mid as u32] });
                match Self::cmp_mag(&prod.limbs, &rem) {
                    Ordering::Greater => hi = mid - 1,
                    _ => {
                        best = mid;
                        lo = mid + 1;
                    }
                }
            }
            q[i] = best as u32;
            let prod = b_int.mul(&Self { neg: false, limbs: vec![best as u32] });
            rem = Self::sub_mag(&rem, &prod.limbs);
            while rem.last() == Some(&0) { rem.pop(); }
        }
        (q, rem)
    }

    fn div_rem(&self, o: &Self) -> Result<(Self, Self), String> {
        if o.is_zero() {
            return Err("division by zero".into());
        }
        let (ql, rl) = Self::div_rem_mag(&self.limbs, &o.limbs);
        let mut q = Self { neg: self.neg != o.neg, limbs: ql };
        let mut r = Self { neg: self.neg, limbs: rl };
        q.norm();
        r.norm();
        Ok((q, r))
    }

    fn to_usize_clamped(&self) -> Option<usize> {
        if self.neg { return None; }
        let mut acc: usize = 0;
        for &l in self.limbs.iter().rev() {
            acc = acc.saturating_mul(Self::BASE as usize).saturating_add(l as usize);
        }
        Some(acc)
    }
}

impl std::fmt::Display for ExprInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.limbs.is_empty() {
            return f.write_str("0");
        }
        if self.neg { f.write_str("-")?; }
        let mut it = self.limbs.iter().rev();
        if let Some(top) = it.next() {
            write!(f, "{}", top)?;
        }
        for limb in it {
            write!(f, "{:09}", limb)?;
        }
        Ok(())
    }
}

// --- POSIX BRE anchored leftmost-longest matcher with backreferences for `expr` ---

#[derive(Clone)]
enum BreClassItem {
    Ch(u32),
    Range(u32, u32),
    Posix(String),
}

#[derive(Clone)]
enum BreNode {
    Alt(Vec<BreNode>),
    Seq(Vec<BreNode>),
    Rep(Box<BreNode>, usize, Option<usize>),
    Group(usize, Box<BreNode>),
    Backref(usize),
    Dot,
    AnchorStart,
    AnchorEnd,
    Lit(u32),
    Bracket(bool, Vec<BreClassItem>),
}

/// Decode an encoded shell string into logical `u32` units for `expr`:
/// - Literal Unicode scalar `c` (including escaped `U+10FF7F..=U+10FFFF`) -> `c as u32`
/// - Unescaped raw byte `b` (`0x80..=0xFF`) -> `0x200000 + b as u32`
fn expr_decode_units(s: &str) -> Vec<u32> {
    if !crate::shell::has_raw_tunnel(s) {
        return s.chars().map(|c| c as u32).collect();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == crate::shell::RAW_BYTE_ESC {
            if let Some(nx) = it.next() {
                if (0x10FF7F..=0x10FFFF).contains(&(nx as u32)) {
                    out.push(nx as u32);
                    continue;
                }
                out.push(c as u32);
                out.push(nx as u32);
                continue;
            }
        }
        let u = c as u32;
        if (0x10FF80..=0x10FFFF).contains(&u) {
            out.push(0x200000 + (u - crate::shell::RAW_BYTE_BASE));
        } else {
            out.push(u);
        }
    }
    out
}

fn expr_encode_units(units: &[u32]) -> String {
    let mut out = String::with_capacity(units.len());
    for &u in units {
        if u >= 0x200000 {
            let b = u - 0x200000;
            if let Some(ch) = char::from_u32(crate::shell::RAW_BYTE_BASE + b) {
                out.push(ch);
            }
        } else if let Some(ch) = char::from_u32(u) {
            if (0x10FF7F..=0x10FFFF).contains(&u) {
                out.push(crate::shell::RAW_BYTE_ESC);
            }
            out.push(ch);
        }
    }
    out
}

struct BreParser<'a> {
    cs: Vec<u32>,
    pos: usize,
    groups: usize,
    _m: std::marker::PhantomData<&'a ()>,
}

impl<'a> BreParser<'a> {
    pub(super) fn new(pat: &'a str, c_locale: bool) -> Self {
        let cs = if c_locale {
            crate::shell::decode_raw_bytes(pat).iter().map(|&b| b as u32).collect()
        } else {
            expr_decode_units(pat)
        };
        Self { cs, pos: 0, groups: 0, _m: std::marker::PhantomData }
    }
    fn peek_u(&self) -> Option<u32> { self.cs.get(self.pos).copied() }
    fn peek2_u(&self) -> Option<u32> { self.cs.get(self.pos + 1).copied() }
    pub(super) fn peek(&self) -> Option<char> { self.peek_u().and_then(char::from_u32) }
    fn peek2(&self) -> Option<char> { self.peek2_u().and_then(char::from_u32) }

    fn parse_alt(&mut self, in_group: bool) -> Result<BreNode, String> {
        let mut branches = vec![self.parse_seq(in_group)?];
        while self.peek() == Some('\\') && self.peek2() == Some('|') {
            self.pos += 2;
            branches.push(self.parse_seq(in_group)?);
        }
        if branches.len() == 1 { Ok(branches.pop().unwrap()) } else { Ok(BreNode::Alt(branches)) }
    }

    fn parse_seq(&mut self, in_group: bool) -> Result<BreNode, String> {
        let mut items: Vec<BreNode> = Vec::new();
        while self.pos < self.cs.len() {
            let cu = self.cs[self.pos];
            if cu == '\\' as u32 {
                match self.peek2_u() {
                    Some(x) if x == '|' as u32 => break,
                    Some(x) if x == ')' as u32 => {
                        if in_group { break; }
                        return Err("Unmatched ) or \\)".into());
                    }
                    Some(x) if x == '(' as u32 => {
                        self.pos += 2;
                        self.groups += 1;
                        let gid = self.groups;
                        let body = self.parse_alt(true)?;
                        if self.peek() != Some('\\') || self.peek2() != Some(')') {
                            return Err("Unmatched ( or \\(".into());
                        }
                        self.pos += 2;
                        let mut node = BreNode::Group(gid, Box::new(body));
                        node = self.parse_quant(node)?;
                        items.push(node);
                        continue;
                    }
                    Some(d) if (b'1' as u32..=b'9' as u32).contains(&d) => {
                        let idx = (d - b'0' as u32) as usize;
                        if idx > self.groups {
                            return Err("Invalid back reference".into());
                        }
                        self.pos += 2;
                        let mut node = BreNode::Backref(idx);
                        node = self.parse_quant(node)?;
                        items.push(node);
                        continue;
                    }
                    Some(esc) => {
                        self.pos += 2;
                        let mut node = BreNode::Lit(esc);
                        node = self.parse_quant(node)?;
                        items.push(node);
                        continue;
                    }
                    None => {
                        return Err("Trailing backslash".into());
                    }
                }
            }
            let node = match char::from_u32(cu) {
                Some('^') if items.is_empty() => {
                    self.pos += 1;
                    BreNode::AnchorStart
                }
                Some('$') if self.at_end_of_branch(in_group) => {
                    self.pos += 1;
                    BreNode::AnchorEnd
                }
                Some('.') => {
                    self.pos += 1;
                    self.parse_quant(BreNode::Dot)?
                }
                Some('*') if items.is_empty() => {
                    self.pos += 1;
                    self.parse_quant(BreNode::Lit('*' as u32))?
                }
                Some('[') => {
                    let b = self.parse_bracket()?;
                    self.parse_quant(b)?
                }
                _ => {
                    self.pos += 1;
                    self.parse_quant(BreNode::Lit(cu))?
                }
            };
            items.push(node);
        }
        Ok(BreNode::Seq(items))
    }

    fn at_end_of_branch(&self, in_group: bool) -> bool {
        let next = self.cs.get(self.pos + 1).copied();
        match next {
            None => true,
            Some(x) if x == '\\' as u32 => {
                let n2 = self.cs.get(self.pos + 2).copied();
                n2 == Some('|' as u32) || (in_group && n2 == Some(')' as u32))
            }
            _ => false,
        }
    }

    fn parse_quant(&mut self, mut node: BreNode) -> Result<BreNode, String> {
        loop {
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    node = BreNode::Rep(Box::new(node), 0, None);
                }
                Some('\\') if self.peek2() == Some('+') => {
                    self.pos += 2;
                    node = BreNode::Rep(Box::new(node), 1, None);
                }
                Some('\\') if self.peek2() == Some('?') => {
                    self.pos += 2;
                    node = BreNode::Rep(Box::new(node), 0, Some(1));
                }
                Some('\\') if self.peek2() == Some('{') => {
                    self.pos += 2;
                    let start = self.pos;
                    while self.pos < self.cs.len() && (b'0' as u32..=b'9' as u32).contains(&self.cs[self.pos]) {
                        self.pos += 1;
                    }
                    let min: usize = self.cs[start..self.pos].iter().filter_map(|&u| char::from_u32(u)).collect::<String>().parse().map_err(|_| "Invalid content of \\{\\}".to_string())?;
                    let max = if self.peek() == Some(',') {
                        self.pos += 1;
                        let ms = self.pos;
                        while self.pos < self.cs.len() && (b'0' as u32..=b'9' as u32).contains(&self.cs[self.pos]) {
                            self.pos += 1;
                        }
                        if self.pos == ms {
                            None
                        } else {
                            let m: usize = self.cs[ms..self.pos].iter().filter_map(|&u| char::from_u32(u)).collect::<String>().parse().map_err(|_| "Invalid content of \\{\\}".to_string())?;
                            if m < min { return Err("Invalid content of \\{\\}".into()); }
                            Some(m)
                        }
                    } else {
                        Some(min)
                    };
                    if self.peek() != Some('\\') || self.peek2() != Some('}') {
                        return Err("Unmatched \\{".into());
                    }
                    self.pos += 2;
                    node = BreNode::Rep(Box::new(node), min, max);
                }
                _ => break,
            }
        }
        Ok(node)
    }

    fn parse_bracket(&mut self) -> Result<BreNode, String> {
        self.pos += 1; // skip '['
        let neg = if self.peek() == Some('^') { self.pos += 1; true } else { false };
        let mut items = Vec::new();
        let mut first = true;
        while self.pos < self.cs.len() {
            let cu = self.cs[self.pos];
            if cu == ']' as u32 && !first {
                self.pos += 1;
                return Ok(BreNode::Bracket(neg, items));
            }
            first = false;
            if cu == '[' as u32 && self.peek2() == Some(':') {
                if let Some(end) = (self.pos + 2..self.cs.len().saturating_sub(1)).find(|&k| self.cs[k] == ':' as u32 && self.cs[k + 1] == ']' as u32) {
                    let cls: String = self.cs[self.pos + 2..end].iter().filter_map(|&u| char::from_u32(u)).collect();
                    items.push(BreClassItem::Posix(cls));
                    self.pos = end + 2;
                    continue;
                }
            }
            self.pos += 1;
            if self.peek() == Some('-') && self.peek2_u().is_some() && self.peek2_u() != Some(']' as u32) {
                self.pos += 1;
                let hi = self.cs[self.pos];
                self.pos += 1;
                items.push(BreClassItem::Range(cu, hi));
            } else {
                items.push(BreClassItem::Ch(cu));
            }
        }
        Err("Unmatched [ or [^".into())
    }
}

fn bre_posix_class(cls: &str, tok: u32, c_locale: bool) -> bool {
    if c_locale {
        let b = tok as u8;
        match cls {
            "alnum" => b.is_ascii_alphanumeric(),
            "alpha" => b.is_ascii_alphabetic(),
            "blank" => matches!(b, b' ' | b'\t'),
            "cntrl" => b.is_ascii_control(),
            "digit" => b.is_ascii_digit(),
            "graph" => b.is_ascii_graphic(),
            "lower" => b.is_ascii_lowercase(),
            "print" => b.is_ascii_graphic() || b == b' ',
            "punct" => b.is_ascii_punctuation(),
            "space" => matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c),
            "upper" => b.is_ascii_uppercase(),
            "xdigit" => b.is_ascii_hexdigit(),
            _ => false,
        }
    } else {
        let Some(c) = char::from_u32(tok) else { return false };
        match cls {
            "alnum" => c.is_alphanumeric(),
            "alpha" => c.is_alphabetic(),
            "blank" => c == ' ' || c == '\t',
            "cntrl" => c.is_control(),
            "digit" => c.is_ascii_digit(),
            "graph" => !c.is_whitespace() && !c.is_control(),
            "lower" => c.is_lowercase(),
            "print" => !c.is_control(),
            "punct" => c.is_ascii_punctuation(),
            "space" => c.is_whitespace(),
            "upper" => c.is_uppercase(),
            "xdigit" => c.is_ascii_hexdigit(),
            _ => false,
        }
    }
}

#[derive(Clone)]
struct BreState {
    pos: usize,
    caps: [Option<(usize, usize)>; 10],
}

fn bre_dedup_preserve(v: &mut Vec<BreState>) {
    if v.len() > 1 {
        let mut seen = std::collections::HashSet::with_capacity(v.len());
        v.retain(|s| seen.insert((s.pos, s.caps)));
    }
}

fn bre_eval(node: &BreNode, hay: &[u32], st: &BreState, c_locale: bool, steps: &mut usize, out: &mut Vec<BreState>) {
    if *steps > 200_000 { return; }
    *steps += 1;
    match node {
        BreNode::Lit(ch) => {
            if hay.get(st.pos) == Some(ch) {
                let mut ns = st.clone();
                ns.pos += 1;
                out.push(ns);
            }
        }
        BreNode::Dot => {
            if st.pos < hay.len() {
                let mut ns = st.clone();
                ns.pos += 1;
                out.push(ns);
            }
        }
        BreNode::AnchorStart => {
            if st.pos == 0 { out.push(st.clone()); }
        }
        BreNode::AnchorEnd => {
            if st.pos == hay.len() { out.push(st.clone()); }
        }
        BreNode::Bracket(neg, items) => {
            if let Some(&tok) = hay.get(st.pos) {
                let matched = items.iter().any(|it| match it {
                    BreClassItem::Ch(c) => tok == *c,
                    BreClassItem::Range(lo, hi) => tok >= *lo && tok <= *hi,
                    BreClassItem::Posix(cls) => bre_posix_class(cls, tok, c_locale),
                });
                if matched != *neg {
                    let mut ns = st.clone();
                    ns.pos += 1;
                    out.push(ns);
                }
            }
        }
        BreNode::Backref(idx) => {
            if let Some((a, b)) = st.caps.get(*idx).copied().flatten() {
                let slice = &hay[a..b];
                if hay.get(st.pos..st.pos + slice.len()) == Some(slice) {
                    let mut ns = st.clone();
                    ns.pos += slice.len();
                    out.push(ns);
                }
            }
        }
        BreNode::Group(idx, body) => {
            let start = st.pos;
            let mut mid = Vec::new();
            bre_eval(body, hay, st, c_locale, steps, &mut mid);
            for mut ns in mid {
                if *idx < ns.caps.len() {
                    ns.caps[*idx] = Some((start, ns.pos));
                }
                out.push(ns);
            }
        }
        BreNode::Alt(branches) => {
            for b in branches {
                bre_eval(b, hay, st, c_locale, steps, out);
            }
        }
        BreNode::Seq(items) => {
            let mut cur = vec![st.clone()];
            for it in items {
                let mut next = Vec::new();
                for s in &cur {
                    bre_eval(it, hay, s, c_locale, steps, &mut next);
                }
                if next.is_empty() { return; }
                // Dedup identical states while preserving greedy/left-to-right priority order.
                bre_dedup_preserve(&mut next);
                cur = next;
            }
            out.extend(cur);
        }
        BreNode::Rep(inner, min, max) => {
            let mut cur = vec![st.clone()];
            let mut levels: Vec<Vec<BreState>> = Vec::new();
            let mut count = 0usize;
            loop {
                if count >= *min {
                    levels.push(cur.clone());
                }
                if max.is_some_and(|m| count >= m) {
                    break;
                }
                let mut next = Vec::new();
                for s in &cur {
                    let before = s.pos;
                    let mut stepped = Vec::new();
                    bre_eval(inner, hay, s, c_locale, steps, &mut stepped);
                    for ns in stepped {
                        // Avoid infinite zero-width repetition loops
                        if ns.pos > before || count < *min {
                            next.push(ns);
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                bre_dedup_preserve(&mut next);
                cur = next;
                count += 1;
            }
            // Emit greedy longest-first (highest repetition count down to `min`), matching GNU `expr`.
            for lvl in levels.into_iter().rev() {
                out.extend(lvl);
            }
        }
    }
}

fn expr_match(s: &str, pat: &str, c_locale: bool) -> Result<String, String> {
    let mut parser = BreParser::new(pat, c_locale);
    let ast = parser.parse_alt(false)?;
    if parser.pos < parser.cs.len() {
        return Err("Unmatched ) or \\)".into());
    }
    let has_group = parser.groups > 0;
    let raw_bytes = if c_locale { Some(crate::shell::decode_raw_bytes(s)) } else { None };
    let hay: Vec<u32> = if let Some(ref b) = raw_bytes {
        b.iter().map(|&x| x as u32).collect()
    } else {
        expr_decode_units(s)
    };
    let init = BreState { pos: 0, caps: [None; 10] };
    let mut results = Vec::new();
    let mut steps = 0usize;
    bre_eval(&ast, &hay, &init, c_locale, &mut steps, &mut results);
    // GNU/POSIX `expr`: pick maximum total match end, breaking ties by first state in
    // greedy-repetition / left-to-right-alternation order.
    let mut best: Option<BreState> = None;
    for st in results {
        if best.as_ref().map_or(true, |b| st.pos > b.pos) {
            best = Some(st);
        }
    }
    if let Some(st) = best {
        if has_group {
            if let Some((a, b)) = st.caps[1] {
                if let Some(ref rb) = raw_bytes {
                    Ok(crate::shell::encode_raw_bytes(&rb[a..b]))
                } else {
                    Ok(expr_encode_units(&hay[a..b]))
                }
            } else {
                Ok(String::new())
            }
        } else {
            Ok(st.pos.to_string())
        }
    } else if has_group {
        Ok(String::new())
    } else {
        Ok("0".into())
    }
}

struct ExprParser<'a> {
    toks: &'a [String],
    pos: usize,
    c_locale: bool,
}

impl<'a> ExprParser<'a> {
    pub(super) fn peek(&self) -> Option<&str> { self.toks.get(self.pos).map(|s| s.as_str()) }
    pub(super) fn next(&mut self) -> Option<&str> {
        let r = self.toks.get(self.pos).map(|s| s.as_str());
        if r.is_some() { self.pos += 1; }
        r
    }
    fn is_truthy(s: &str) -> bool {
        if s.is_empty() { return false; }
        !ExprInt::parse_strict(s).is_some_and(|n| n.is_zero())
    }

    fn parse_or(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_and(eval)?;
        while self.peek() == Some("|") {
            self.next();
            let need_r = eval && !Self::is_truthy(&l);
            let r = self.parse_and(need_r)?;
            if need_r {
                l = if Self::is_truthy(&r) { r } else { "0".into() };
            }
        }
        Ok(l)
    }
    fn parse_and(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_cmp(eval)?;
        while self.peek() == Some("&") {
            self.next();
            let need_r = eval && Self::is_truthy(&l);
            let r = self.parse_cmp(need_r)?;
            if eval && (!Self::is_truthy(&l) || !Self::is_truthy(&r)) {
                l = "0".into();
            }
        }
        Ok(l)
    }
    fn parse_cmp(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_add(eval)?;
        while let Some(op @ ("=" | "==" | "!=" | "<" | "<=" | ">" | ">=")) = self.peek() {
            let op = op.to_string();
            self.next();
            let r = self.parse_add(eval)?;
            if eval {
                let ord = match (ExprInt::parse_strict(&l), ExprInt::parse_strict(&r)) {
                    (Some(a), Some(b)) => a.cmp_val(&b),
                    _ => l.cmp(&r),
                };
                let ok = match op.as_str() {
                    "=" | "==" => ord == Ordering::Equal,
                    "!=" => ord != Ordering::Equal,
                    "<" => ord == Ordering::Less,
                    "<=" => ord != Ordering::Greater,
                    ">" => ord == Ordering::Greater,
                    ">=" => ord != Ordering::Less,
                    _ => false,
                };
                l = if ok { "1".into() } else { "0".into() };
            }
        }
        Ok(l)
    }
    fn parse_add(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_mul(eval)?;
        while let Some(op @ ("+" | "-")) = self.peek() {
            let op = op.to_string();
            self.next();
            let r = self.parse_mul(eval)?;
            if eval {
                let a = ExprInt::parse_strict(&l).ok_or("non-integer argument")?;
                let b = ExprInt::parse_strict(&r).ok_or("non-integer argument")?;
                let res = if op == "+" { a.add(&b) } else { a.sub(&b) };
                l = res.to_string();
            }
        }
        Ok(l)
    }
    fn parse_mul(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_colon(eval)?;
        while let Some(op @ ("*" | "/" | "%")) = self.peek() {
            let op = op.to_string();
            self.next();
            let r = self.parse_colon(eval)?;
            if eval {
                let a = ExprInt::parse_strict(&l).ok_or("non-integer argument")?;
                let b = ExprInt::parse_strict(&r).ok_or("non-integer argument")?;
                let res = match op.as_str() {
                    "*" => a.mul(&b),
                    "/" => a.div_rem(&b)?.0,
                    _ => a.div_rem(&b)?.1,
                };
                l = res.to_string();
            }
        }
        Ok(l)
    }
    fn parse_colon(&mut self, eval: bool) -> Result<String, String> {
        let mut l = self.parse_prim(eval)?;
        while self.peek() == Some(":") {
            self.next();
            let pat = self.parse_prim(eval)?;
            if eval {
                l = expr_match(&l, &pat, self.c_locale)?;
            }
        }
        Ok(l)
    }
    fn parse_prim(&mut self, eval: bool) -> Result<String, String> {
        let t = self.next().ok_or("syntax error: missing argument")?.to_string();
        match t.as_str() {
            "(" => {
                let v = self.parse_or(eval)?;
                if self.next() != Some(")") { return Err("syntax error: expected ')'".into()); }
                Ok(v)
            }
            "+" => self.next().map(|s| s.to_string()).ok_or_else(|| "syntax error".into()),
            "length" => {
                let s = self.parse_prim(eval)?;
                if !eval { return Ok(String::new()); }
                let n = if self.c_locale {
                    crate::shell::decode_raw_bytes(&s).len()
                } else {
                    crate::shell::logical_char_count(&s)
                };
                Ok(n.to_string())
            }
            "match" => {
                let s = self.parse_prim(eval)?;
                let p = self.parse_prim(eval)?;
                if !eval { return Ok(String::new()); }
                expr_match(&s, &p, self.c_locale)
            }
            "substr" => {
                let s = self.parse_prim(eval)?;
                let pos_s = self.parse_prim(eval)?;
                let len_s = self.parse_prim(eval)?;
                if !eval { return Ok(String::new()); }
                let pos = ExprInt::parse_strict(&pos_s).ok_or("non-integer argument")?;
                let len = ExprInt::parse_strict(&len_s).ok_or("non-integer argument")?;
                let (Some(p), Some(l)) = (pos.to_usize_clamped(), len.to_usize_clamped()) else {
                    return Ok(String::new());
                };
                if p == 0 || l == 0 { return Ok(String::new()); }
                if self.c_locale {
                    let raw = crate::shell::decode_raw_bytes(&s);
                    let start = (p - 1).min(raw.len());
                    let end = start.saturating_add(l).min(raw.len());
                    Ok(crate::shell::encode_raw_bytes(&raw[start..end]))
                } else {
                    Ok(crate::shell::logical_char_slice(&s, p - 1, l))
                }
            }
            "index" => {
                let s = self.parse_prim(eval)?;
                let chars = self.parse_prim(eval)?;
                if !eval { return Ok(String::new()); }
                if self.c_locale {
                    let sb = crate::shell::decode_raw_bytes(&s);
                    let cb = crate::shell::decode_raw_bytes(&chars);
                    for (idx, b) in sb.iter().enumerate() {
                        if cb.contains(b) { return Ok((idx + 1).to_string()); }
                    }
                    Ok("0".into())
                } else if crate::shell::has_raw_tunnel(&s) || crate::shell::has_raw_tunnel(&chars) {
                    let su = expr_decode_units(&s);
                    let cu = expr_decode_units(&chars);
                    for (idx, u) in su.iter().enumerate() {
                        if cu.contains(u) { return Ok((idx + 1).to_string()); }
                    }
                    Ok("0".into())
                } else {
                    for (idx, c) in s.chars().enumerate() {
                        if chars.contains(c) { return Ok((idx + 1).to_string()); }
                    }
                    Ok("0".into())
                }
            }
            _ => Ok(t),
        }
    }
}

#[inline(never)]
pub fn expr_with_locale(args: &[String], io: &Io, c_locale: bool) -> i32 {
    let toks = if args.first().map(|s| s.as_str()) == Some("--") { &args[1..] } else { args };
    if toks.is_empty() {
        io.err("expr: missing operand\n");
        return 2;
    }
    let mut p = ExprParser { toks, pos: 0, c_locale };
    match p.parse_or(true) {
        Ok(val) => {
            if p.pos < p.toks.len() {
                crate::applets::err_val(io, "expr", "syntax error: unexpected argument", &(p.toks[p.pos]));
                return 2;
            }
            let raw = crate::shell::decode_raw_bytes(&val);
            let mut out = Vec::with_capacity(raw.len() + 1);
            out.extend_from_slice(&raw);
            out.push(b'\n');
            if let Some(mut w) = out_writer(io) {
                if let Err(e) = w.write_all(&out).and_then(|_| w.flush()) {
                    return if is_broken(&e) { SIGPIPE } else { 2 };
                }
            } else {
                return 2;
            }
            if ExprParser::is_truthy(&val) { 0 } else { 1 }
        }
        Err(e) => {
            crate::applets::err_msg(io, "expr", &(e));
            2
        }
    }
}
