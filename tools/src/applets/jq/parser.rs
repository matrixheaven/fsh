use super::*;

// ------------------------------------------------------------------ JSON parsing

/// Nesting limits. JSON input: jq 1.7's MAX_PARSING_DEPTH. Output: jq prints values nested
/// deeper than this as `<skipped: too deep>`. Filter text and evaluation get limits of their own
/// so no input or program can run the recursive code off a 1 MiB (Windows main thread) stack.
pub(super) const MAX_PARSE_DEPTH: usize = 256;
pub(super) const MAX_PRINT_DEPTH: usize = 256;
pub(super) const MAX_FILTER_DEPTH: usize = 256;
pub(super) const MAX_EVAL_DEPTH: u32 = 512;
/// Longest filter accepted, in tokens: bounds how deep an operator chain (`1+1+1...`, `a|b|c...`)
/// can make the syntax tree, which is walked and dropped recursively.
pub(super) const MAX_FILTER_TOKENS: usize = 10000;

thread_local! {
    pub(super) static EVAL_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[inline]
fn str_cache_slot(b: &[u8], mask: usize) -> usize {
    let len = b.len();
    if len == 0 {
        return 0;
    }
    let h = (b[0] as usize)
        .wrapping_mul(31)
        .wrapping_add(b[len - 1] as usize)
        .wrapping_mul(31)
        .wrapping_add(b[len >> 1] as usize)
        .wrapping_mul(31)
        .wrapping_add(len);
    (h ^ (h >> 8)) & mask
}

pub(super) struct Parser<'a> {
    pub(super) s: &'a [u8],
    pub(super) i: usize,
    pub(super) strict_data: bool,
    pub(super) valid_utf8: bool,
    pub(super) keys: crate::shell::HashMap<Rc<str>, ()>,
    pub(super) key_cache: Box<[Option<Rc<str>>; 64]>,
    pub(super) val_cache: Box<[Option<Rc<str>>; 256]>,
    pub(super) free_objs: Vec<Rc<JObj>>,
}

pub(super) enum FastEqVal<'a> {
    Str(&'a [u8]),
    Bool(bool),
    Null,
    Num(f64),
}

pub(super) enum FastAtomOp<'a> {
    Eq(FastEqVal<'a>, bool),
    /// Numeric comparison against finite literal: 0=`<`, 1=`<=`, 2=`>`, 3=`>=`
    NumCmp(u8, f64),
    /// Bare truthiness check (`.k` or `.k | not`)
    Truthy(bool),
    /// String prefix/suffix/substring predicate: 0=`startswith`, 1=`endswith`, 2=`contains`
    StrPred(u8, &'a [u8]),
    /// Length comparison against finite literal: 0=`<`, 1=`<=`, 2=`>`, 3=`>=`, 4=`==`, 5=`!=`
    LenCmp(u8, f64),
}

pub(super) struct FastRawAtom<'a> {
    pub(super) key: &'a [u8],
    pub(super) op: FastAtomOp<'a>,
}

pub(super) struct FastRawPred<'a> {
    pub(super) atoms: Vec<FastRawAtom<'a>>,
    pub(super) key_mask: u64,
}

#[inline(always)]
pub(super) fn fast_key_bit(b: &[u8]) -> u64 {
    let len = b.len();
    let f = b.first().copied().unwrap_or(0) as usize;
    let l = b.last().copied().unwrap_or(0) as usize;
    1u64 << ((len ^ (f << 2) ^ (l << 4)) & 63)
}

pub(super) enum ExtractEqRes {
    Matched(Rc<JObj>),
    Skipped,
    Fallback(Rc<JObj>),
}

impl FastRawPred<'_> {
    #[inline(always)]
    pub(super) fn has_str_pred(&self) -> bool {
        self.atoms.iter().any(|a| matches!(a.op, FastAtomOp::StrPred(..)))
    }

    #[inline(always)]
    pub(super) fn matches_obj(&self, obj: &JObj) -> bool {
        self.atoms.iter().all(|a| {
            let key = std::str::from_utf8(a.key).unwrap_or("");
            let val = obj.get(key).unwrap_or(&J::Null);
            match &a.op {
                FastAtomOp::Eq(ev, neg) => {
                    let hit = match (ev, val) {
                        (FastEqVal::Str(lit), J::Str(st)) => st.as_bytes() == *lit,
                        (FastEqVal::Bool(eb), J::Bool(vb)) => eb == vb,
                        (FastEqVal::Null, J::Null) => true,
                        (FastEqVal::Num(en), J::Num(vn, _)) => en == vn,
                        _ => false,
                    };
                    hit ^ *neg
                }
                FastAtomOp::NumCmp(c, rhs) => match val {
                    J::Num(vn, _) => match *c {
                        0 => *vn < *rhs,
                        1 => *vn <= *rhs,
                        2 => *vn > *rhs,
                        _ => *vn >= *rhs,
                    },
                    J::Null | J::Bool(_) => *c <= 1,
                    J::Str(_) | J::Arr(_) | J::Obj(_) => *c >= 2,
                },
                FastAtomOp::Truthy(neg) => val.truthy() ^ *neg,
                FastAtomOp::StrPred(..) => false,
                FastAtomOp::LenCmp(c, rhs) => match val {
                    J::Null => cmp_len_op(*c, 0.0, *rhs),
                    J::Arr(a) => cmp_len_op(*c, a.len() as f64, *rhs),
                    J::Obj(o) => cmp_len_op(*c, o.len() as f64, *rhs),
                    J::Str(s) => cmp_len_op(*c, s.chars().count() as f64, *rhs),
                    J::Num(n, _) => cmp_len_op(*c, n.abs(), *rhs),
                    J::Bool(_) => false,
                },
            }
        })
    }

    #[inline(always)]
    pub(super) fn missing_ok(&self) -> bool {
        self.atoms.iter().all(|a| match &a.op {
            FastAtomOp::Eq(FastEqVal::Null, neg) => !*neg,
            FastAtomOp::Eq(_, neg) => *neg,
            FastAtomOp::NumCmp(c, _) => *c <= 1,
            FastAtomOp::Truthy(neg) => *neg,
            FastAtomOp::StrPred(..) => false,
            FastAtomOp::LenCmp(c, rhs) => cmp_len_op(*c, 0.0, *rhs),
        })
    }

    #[inline(always)]
    fn find_atom(&self, raw: &[u8]) -> Option<usize> {
        if (self.key_mask & fast_key_bit(raw)) == 0 {
            return None;
        }
        if self.atoms.len() == 1 {
            return if self.atoms[0].key == raw { Some(0) } else { None };
        }
        self.atoms.iter().position(|a| a.key == raw)
    }
}

#[derive(Clone, Copy)]
pub(super) enum MapScalarOp {
    AsciiUpcase,
    AsciiDowncase,
    ToString,
    ToNumber,
    Length,
}

#[derive(Clone, Copy)]
pub(super) enum StrUpdateOp<'a> {
    AsciiUpcase,
    AsciiDowncase,
    LTrimStr(&'a str),
    RTrimStr(&'a str),
    Trim(u8), // 0=trim, 1=ltrim, 2=rtrim
    SubLit { pat: &'a str, flags: &'a str, repl: &'a str, global: bool, plain_lit: bool },
}

pub(super) enum FastUpdateRhs<'a> {
    Lit(&'a J),
    Field(&'a str),
    FieldLen(&'a str),
    FieldArrIdx(&'a str, i64),
    FieldArith(&'a str, &'static str, f64, bool),
    StrTransform(StrUpdateOp<'a>),
    ArrMap(MapScalarOp),
}

pub(super) struct FastUpdateStep<'a> {
    pub(super) op: &'static str,
    pub(super) key: &'a Rc<str>,
    pub(super) rhs: FastUpdateRhs<'a>,
}

pub(super) enum PatchSlot {
    Raw { ks: usize, ke: usize, vs: usize, ve: usize },
    RawArrCase { ks: usize, ke: usize, vs: usize, ve: usize, up: bool },
    Parsed { ks: usize, ke: usize, owned_key: Option<Rc<str>>, val: J },
}

pub(super) enum NestedOut {
    Scratch,
    Val(J),
    Suppress,
    RuntimeErr(String),
}

#[derive(Clone, Copy)]
pub(super) enum ArrProjOp {
    Field(usize),
    FieldLen(usize),
    Lit(usize),
}

pub(super) enum FastObjVal<'a> {
    Identity,
    Lit(&'a J),
    Field(&'a str),
    FieldLen(&'a str),
    FieldArrIdx(&'a str, i64),
    FieldArith(&'a str, &'static str, f64, bool),
}

pub(super) enum FastInterpPart<'a> {
    Lit(&'a str),
    Field(&'a str),
}

pub(super) struct ObjProjPlan<'a> {
    pub(super) uniq_keys: [&'a [u8]; 16],
    pub(super) nuniq: usize,
    pub(super) key_mask: u64,
    pub(super) field_slot: [u8; 16],
    pub(super) prefixes: Vec<String>,
}

impl<'a> ObjProjPlan<'a> {
    pub(super) fn build(fields: &[(&'a str, FastObjVal<'a>)]) -> Option<Self> {
        if fields.is_empty() || fields.len() > 16 {
            return None;
        }
        let mut uniq_keys: [&'a [u8]; 16] = [b""; 16];
        let mut nuniq = 0usize;
        let mut key_mask = 0u64;
        let mut field_slot: [u8; 16] = [0; 16];
        let mut prefixes = Vec::with_capacity(fields.len());
        for (fi, (ok, vf)) in fields.iter().enumerate() {
            match vf {
                FastObjVal::Identity => return None,
                FastObjVal::Lit(_) => {}
                FastObjVal::Field(fk)
                | FastObjVal::FieldLen(fk)
                | FastObjVal::FieldArrIdx(fk, _)
                | FastObjVal::FieldArith(fk, ..) => {
                    let kb = fk.as_bytes();
                    let pos = if let Some(p) = uniq_keys[..nuniq].iter().position(|&k| k == kb) {
                        p
                    } else {
                        let p = nuniq;
                        uniq_keys[p] = kb;
                        key_mask |= fast_key_bit(kb);
                        nuniq += 1;
                        p
                    };
                    field_slot[fi] = pos as u8;
                }
            }
            let mut pfx = String::with_capacity(ok.len() + 4);
            pfx.push(if fi == 0 { '{' } else { ',' });
            put_str(&mut pfx, ok);
            pfx.push(':');
            prefixes.push(pfx);
        }
        Some(Self { uniq_keys, nuniq, key_mask, field_slot, prefixes })
    }
}

pub(super) struct StrInterpPlan<'a> {
    pub(super) uniq_keys: [&'a [u8]; 16],
    pub(super) nuniq: usize,
    pub(super) key_mask: u64,
    pub(super) part_slot: [u8; 32],
}

impl<'a> StrInterpPlan<'a> {
    pub(super) fn build(iparts: &[FastInterpPart<'a>]) -> Option<Self> {
        if iparts.len() > 32 {
            return None;
        }
        let mut uniq_keys: [&'a [u8]; 16] = [b""; 16];
        let mut nuniq = 0usize;
        let mut key_mask = 0u64;
        let mut part_slot: [u8; 32] = [0; 32];
        for (pi, part) in iparts.iter().enumerate() {
            if let FastInterpPart::Field(fk) = part {
                let kb = fk.as_bytes();
                let pos = if let Some(p) = uniq_keys[..nuniq].iter().position(|&k| k == kb) {
                    p
                } else {
                    if nuniq >= 16 {
                        return None;
                    }
                    let p = nuniq;
                    uniq_keys[p] = kb;
                    key_mask |= fast_key_bit(kb);
                    nuniq += 1;
                    p
                };
                part_slot[pi] = pos as u8;
            }
        }
        Some(Self { uniq_keys, nuniq, key_mask, part_slot })
    }
}

pub(super) enum PredKeyRes {
    Skipped,
    MatchedStr,
    MatchedVal(J),
    Fallback,
}

pub(super) enum ToEntriesPart<'a> {
    Lit(&'a str),
    Key,
    Val,
}

pub(super) enum PatchOutcome {
    Done,
    Skipped,
    RuntimeErr(String),
    Fallback,
}

#[inline(always)]
fn cmp_len_op(c: u8, lhs: f64, rhs: f64) -> bool {
    match c {
        0 => lhs < rhs,
        1 => lhs <= rhs,
        2 => lhs > rhs,
        3 => lhs >= rhs,
        4 => lhs == rhs,
        _ => lhs != rhs,
    }
}

#[inline(always)]
fn fast_atom_missing_ok(op: &FastAtomOp<'_>) -> Option<bool> {
    match op {
        FastAtomOp::Eq(FastEqVal::Null, neg) => Some(!*neg),
        FastAtomOp::Eq(_, neg) => Some(*neg),
        FastAtomOp::NumCmp(c, _) => Some(*c <= 1),
        FastAtomOp::Truthy(neg) => Some(*neg),
        FastAtomOp::StrPred(..) => None,
        FastAtomOp::LenCmp(c, rhs) => Some(cmp_len_op(*c, 0.0, *rhs)),
    }
}

#[inline(always)]
fn skip_ws_slice(raw: &[u8], i: &mut usize) {
    while *i < raw.len() && matches!(raw[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn skip_json_val_slice(raw: &[u8], i: &mut usize, depth: usize) -> bool {
    if depth >= MAX_PARSE_DEPTH {
        return false;
    }
    let Some(&c) = raw.get(*i) else { return false };
    match c {
        b'"' => {
            let mut k = *i + 1;
            while k < raw.len() {
                let b = raw[k];
                if b == b'"' {
                    *i = k + 1;
                    return true;
                }
                if b == b'\\' {
                    k += 2;
                    continue;
                }
                k += 1;
            }
            false
        }
        b'[' => {
            *i += 1;
            skip_ws_slice(raw, i);
            if raw.get(*i) == Some(&b']') {
                *i += 1;
                return true;
            }
            loop {
                if !skip_json_val_slice(raw, i, depth + 1) {
                    return false;
                }
                skip_ws_slice(raw, i);
                match raw.get(*i) {
                    Some(b',') => {
                        *i += 1;
                        skip_ws_slice(raw, i);
                    }
                    Some(b']') => {
                        *i += 1;
                        return true;
                    }
                    _ => return false,
                }
            }
        }
        b'{' => {
            *i += 1;
            skip_ws_slice(raw, i);
            if raw.get(*i) == Some(&b'}') {
                *i += 1;
                return true;
            }
            loop {
                if raw.get(*i) != Some(&b'"') || !skip_json_val_slice(raw, i, depth + 1) {
                    return false;
                }
                skip_ws_slice(raw, i);
                if raw.get(*i) != Some(&b':') {
                    return false;
                }
                *i += 1;
                skip_ws_slice(raw, i);
                if !skip_json_val_slice(raw, i, depth + 1) {
                    return false;
                }
                skip_ws_slice(raw, i);
                match raw.get(*i) {
                    Some(b',') => {
                        *i += 1;
                        skip_ws_slice(raw, i);
                    }
                    Some(b'}') => {
                        *i += 1;
                        return true;
                    }
                    _ => return false,
                }
            }
        }
        b't' if raw[*i..].starts_with(b"true") => {
            *i += 4;
            true
        }
        b'f' if raw[*i..].starts_with(b"false") => {
            *i += 5;
            true
        }
        b'n' if raw[*i..].starts_with(b"null") => {
            *i += 4;
            true
        }
        b'-' | b'0'..=b'9' => {
            let mut k = *i;
            while k < raw.len()
                && matches!(raw[k], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
            {
                k += 1;
            }
            *i = k;
            true
        }
        _ => false,
    }
}

#[inline]
fn parse_raw_scalar(raw: &[u8]) -> Option<J> {
    let &first = raw.first()?;
    match first {
        b'"' if raw.len() >= 2 && raw[raw.len() - 1] == b'"' => {
            let inner = &raw[1..raw.len() - 1];
            if memchr::memchr(b'\\', inner).is_some() {
                return None;
            }
            std::str::from_utf8(inner).ok().map(|s| J::Str(Rc::from(s)))
        }
        b't' if raw == b"true" => Some(J::Bool(true)),
        b'f' if raw == b"false" => Some(J::Bool(false)),
        b'n' if raw == b"null" => Some(J::Null),
        b'-' | b'0'..=b'9' => {
            let mut pos = 0usize;
            let neg = first == b'-';
            if neg {
                pos += 1;
            }
            let d0 = pos;
            let mut acc = 0u64;
            while pos < raw.len() && raw[pos].is_ascii_digit() {
                if pos - d0 < 15 {
                    acc = acc * 10 + (raw[pos] - b'0') as u64;
                }
                pos += 1;
            }
            if pos == raw.len()
                && pos > d0
                && pos - d0 <= 15
                && !(pos - d0 > 1 && raw[d0] == b'0')
                && !(neg && acc == 0)
            {
                Some(J::num(if neg { -(acc as f64) } else { acc as f64 }))
            } else {
                None
            }
        }
        _ => None,
    }
}

#[inline]
fn raw_slice_len(raw: &[u8]) -> Option<usize> {
    let &first = raw.first()?;
    match first {
        b'n' if raw == b"null" => Some(0),
        b'"' if raw.len() >= 2 && raw[raw.len() - 1] == b'"' => {
            let inner = &raw[1..raw.len() - 1];
            if inner.iter().all(|&b| b >= 0x20 && b < 0x7f && b != b'\\') {
                Some(inner.len())
            } else {
                None
            }
        }
        b'[' => {
            let mut i = 1usize;
            skip_ws_slice(raw, &mut i);
            if raw.get(i) == Some(&b']') {
                return Some(0);
            }
            let mut cnt = 0usize;
            loop {
                if !skip_json_val_slice(raw, &mut i, 2) {
                    return None;
                }
                cnt += 1;
                skip_ws_slice(raw, &mut i);
                match raw.get(i) {
                    Some(b',') => {
                        i += 1;
                        skip_ws_slice(raw, &mut i);
                    }
                    Some(b']') => return Some(cnt),
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

#[inline]
fn raw_slice_arr_idx(raw: &[u8], idx: i64) -> Option<Option<(usize, usize)>> {
    let &first = raw.first()?;
    if first == b'n' && raw == b"null" {
        return Some(None);
    }
    if first != b'[' {
        return None;
    }
    let mut i = 1usize;
    skip_ws_slice(raw, &mut i);
    if raw.get(i) == Some(&b']') {
        return Some(None);
    }
    if idx >= 0 {
        let target = idx as usize;
        let mut cur = 0usize;
        loop {
            let es = i;
            if !skip_json_val_slice(raw, &mut i, 2) {
                return None;
            }
            let ee = i;
            if cur == target {
                return Some(Some((es, ee)));
            }
            cur += 1;
            skip_ws_slice(raw, &mut i);
            match raw.get(i) {
                Some(b',') => {
                    i += 1;
                    skip_ws_slice(raw, &mut i);
                }
                Some(b']') => return Some(None),
                _ => return None,
            }
        }
    } else {
        let mut spans = [(0usize, 0usize); 64];
        let mut n = 0usize;
        loop {
            if n >= 64 {
                return None;
            }
            let es = i;
            if !skip_json_val_slice(raw, &mut i, 2) {
                return None;
            }
            let ee = i;
            spans[n] = (es, ee);
            n += 1;
            skip_ws_slice(raw, &mut i);
            match raw.get(i) {
                Some(b',') => {
                    i += 1;
                    skip_ws_slice(raw, &mut i);
                }
                Some(b']') => break,
                _ => return None,
            }
        }
        let pos = (n as i64) + idx;
        if pos >= 0 && (pos as usize) < n {
            Some(Some(spans[pos as usize]))
        } else {
            Some(None)
        }
    }
}

#[inline]
pub(super) fn is_fast_tonumber_canonical(pb: &[u8]) -> bool {
    if pb.is_empty() {
        return false;
    }
    let mut i = 0usize;
    if pb[0] == b'-' {
        i = 1;
        if i >= pb.len() {
            return false;
        }
    }
    let d0 = i;
    while i < pb.len() && pb[i].is_ascii_digit() {
        i += 1;
    }
    let ndig = i - d0;
    if ndig == 0 || (ndig > 1 && pb[d0] == b'0') {
        return false;
    }
    if i == pb.len() {
        return ndig <= 15;
    }
    if pb[i] != b'.' {
        return false;
    }
    i += 1;
    let f0 = i;
    while i < pb.len() && pb[i].is_ascii_digit() {
        i += 1;
    }
    let fdig = i - f0;
    if i != pb.len() || fdig == 0 || ndig + fdig > 14 {
        return false;
    }
    if pb[i - 1] == b'0' {
        ndig > 1 || pb[d0] != b'0' || fdig <= 5
    } else if ndig == 1 && pb[d0] == b'0' {
        let mut lz = 0usize;
        while lz < fdig && pb[f0 + lz] == b'0' {
            lz += 1;
        }
        lz <= 3
    } else {
        true
    }
}

#[inline]
pub(super) fn can_fast_arr_map(cur: &J, mop: MapScalarOp) -> bool {
    let J::Arr(a) = cur else {
        return false;
    };
    match mop {
        MapScalarOp::AsciiUpcase | MapScalarOp::AsciiDowncase => {
            a.iter().all(|x| matches!(x, J::Str(_)))
        }
        MapScalarOp::ToString => true,
        MapScalarOp::ToNumber => a.iter().all(|x| match x {
            J::Num(..) => true,
            J::Str(s) => is_fast_tonumber_canonical(s.as_bytes()),
            _ => false,
        }),
        MapScalarOp::Length => a.iter().all(|x| !matches!(x, J::Bool(_))),
    }
}

#[inline]
pub(super) fn apply_arr_map_in_place(cur: &mut J, mop: MapScalarOp) -> bool {
    if !can_fast_arr_map(cur, mop) {
        return false;
    }
    let J::Arr(rc) = cur else {
        return false;
    };
    let arr = Rc::make_mut(rc);
    match mop {
        MapScalarOp::AsciiUpcase => {
            for item in arr.iter_mut() {
                let next = match &*item {
                    J::Str(s) if s.as_bytes().iter().any(|b| b.is_ascii_lowercase()) => {
                        Some(J::Str(s.to_ascii_uppercase().into()))
                    }
                    _ => None,
                };
                if let Some(nv) = next {
                    *item = nv;
                }
            }
        }
        MapScalarOp::AsciiDowncase => {
            for item in arr.iter_mut() {
                let next = match &*item {
                    J::Str(s) if s.as_bytes().iter().any(|b| b.is_ascii_uppercase()) => {
                        Some(J::Str(s.to_ascii_lowercase().into()))
                    }
                    _ => None,
                };
                if let Some(nv) = next {
                    *item = nv;
                }
            }
        }
        MapScalarOp::ToString => {
            let mut buf = String::new();
            for item in arr.iter_mut() {
                if !matches!(item, J::Str(_)) {
                    buf.clear();
                    dump(&mut buf, item, None, 0, false);
                    let nv = J::Str(buf.as_str().into());
                    *item = nv;
                }
            }
        }
        MapScalarOp::ToNumber => {
            for item in arr.iter_mut() {
                let next = match &*item {
                    J::Str(s) => {
                        if let Ok(n) = s.parse::<f64>() {
                            let keep_lit = s.as_bytes().contains(&b'.') && s.as_bytes().last() == Some(&b'0');
                            Some(if keep_lit {
                                J::Num(n, Some(Rc::clone(s)))
                            } else {
                                J::num(n)
                            })
                        } else {
                            return false;
                        }
                    }
                    _ => None,
                };
                if let Some(nv) = next {
                    *item = nv;
                }
            }
        }
        MapScalarOp::Length => {
            for item in arr.iter_mut() {
                let lv = match length(item) {
                    Ok(lv) => lv,
                    Err(_) => return false,
                };
                *item = lv;
            }
        }
    }
    true
}

#[inline]
fn raw_slice_num_arith(raw: &[u8], op: &str, k: f64, lhs_is_lit: bool) -> Option<f64> {
    let &first = raw.first()?;
    if !(first.is_ascii_digit() || first == b'-') {
        return None;
    }
    let mut pos = 0usize;
    let neg = first == b'-';
    if neg {
        pos += 1;
    }
    let d0 = pos;
    let mut acc = 0u64;
    while pos < raw.len() && raw[pos].is_ascii_digit() {
        if pos - d0 < 15 {
            acc = acc * 10 + (raw[pos] - b'0') as u64;
        }
        pos += 1;
    }
    let vn = if pos == raw.len() && pos > d0 && pos - d0 <= 15 && !(pos - d0 > 1 && raw[d0] == b'0') {
        if neg { -(acc as f64) } else { acc as f64 }
    } else {
        let f = std::str::from_utf8(raw).ok()?.parse::<f64>().ok()?;
        if !f.is_finite() {
            return None;
        }
        f
    };
    let (a, b) = if lhs_is_lit { (k, vn) } else { (vn, k) };
    let res = match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" => {
            if b == 0.0 {
                return None;
            }
            a / b
        }
        _ => return None,
    };
    if res.is_finite() { Some(res) } else { None }
}

#[inline]
fn push_f64_json(out: &mut String, x: f64) {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        if x == 0.0 {
            out.push_str(if x.is_sign_negative() { "-0" } else { "0" });
        } else {
            push_i64_fast(out, x as i64);
        }
    } else {
        out.push_str(&fmt_num(x));
    }
}

#[inline(always)]
fn push_i64_raw(out: &mut String, n: i64) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 24];
    let neg = n < 0;
    let mut u = n.unsigned_abs();
    let mut pos = buf.len();
    while u > 0 {
        pos -= 1;
        buf[pos] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[pos..]) });
}

pub(super) fn try_simple_num_binop(f: &F) -> Option<(&'static str, f64, bool)> {
    let F::Bin(op @ ("+" | "-" | "*" | "/"), a, b) = f else {
        return None;
    };
    if matches!(**a, F::Identity) {
        if let F::Lit(J::Num(rhs, _)) = **b {
            if rhs.is_finite() {
                return Some((op, rhs, false));
            }
        }
    } else if matches!(**b, F::Identity) {
        if let F::Lit(J::Num(lhs, _)) = **a {
            if lhs.is_finite() {
                return Some((op, lhs, true));
            }
        }
    }
    None
}

impl<'a> Parser<'a> {
    pub(super) fn new(s: &'a [u8]) -> Self {
        Self {
            s,
            i: 0,
            strict_data: false,
            valid_utf8: std::str::from_utf8(s).is_ok(),
            keys: crate::shell::HashMap::default(),
            key_cache: Box::new(std::array::from_fn(|_| None)),
            val_cache: Box::new(std::array::from_fn(|_| None)),
            free_objs: Vec::new(),
        }
    }
    #[inline]
    fn alloc_obj(&mut self) -> Rc<JObj> {
        self.free_objs.pop().unwrap_or_else(|| Rc::new(JObj::default()))
    }
    #[inline]
    pub(super) fn recycle_obj(&mut self, mut rc: Rc<JObj>) {
        if self.free_objs.len() < 16 {
            if let Some(jo) = Rc::get_mut(&mut rc) {
                jo.clear();
                self.free_objs.push(rc);
            }
        }
    }
    #[inline(always)]
    pub(super) fn ws(&mut self) {
        let s = self.s;
        let mut i = self.i;
        if i < s.len() && s[i] > b' ' {
            return;
        }
        while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        self.i = i;
    }
    pub(super) fn line(&self) -> usize {
        1 + self.s[..self.i.min(self.s.len())].iter().filter(|&&b| b == b'\n').count()
    }
    pub(super) fn err<T>(&self, msg: &str) -> Result<T, String> {
        Err(msg.to_string())
    }
    pub(super) fn value(&mut self, depth: usize) -> Result<J, String> {
        self.ws();
        let Some(&c) = self.s.get(self.i) else { return self.err("Unfinished JSON term at EOF") };
        // like jq 1.7 (MAX_PARSING_DEPTH 256 on its parser stack, where an array takes 1 slot and
        // an object 2: itself and the key being filled): a `[` / `{` opened with 256 slots in
        // use is refused. Keeps the recursive parser well inside a 1 MiB Windows main stack.
        if depth >= MAX_PARSE_DEPTH && (c == b'[' || c == b'{') {
            self.i += 1;
            return self.err("Exceeds depth limit for parsing");
        }
        if !self.strict_data && matches!(c, b'N' | b'n' | b'i' | b'I' | b'+' | b'-') {
            if let Some(n) = self.special_number() {
                return Ok(J::num(n));
            }
        }
        match c {
            b'{' => {
                self.i += 1;
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(J::Obj(self.alloc_obj()));
                }
                let mut rc = self.alloc_obj();
                let v = Rc::get_mut(&mut rc).unwrap();
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.err("Object keys must be strings");
                    }
                    let k = self.key()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return self.err("Objects must consist of key:value pairs");
                    }
                    self.i += 1;
                    // jq's parser stack holds the object and then its pending key: 2 slots
                    let val = self.value(depth + 2)?;
                    // a repeated key keeps its first position and takes the last value (like jq)
                    if self.strict_data && v.get(&k).is_some() { return self.err("duplicate JSON key"); }
                    v.insert(k, val);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(J::Obj(rc));
                        }
                        None => return self.err("Unfinished JSON term at EOF"),
                        _ => return self.err("Expected separator between values"),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = vec![];
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(J::Arr(Rc::new(v)));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(J::Arr(Rc::new(v)));
                        }
                        None => return self.err("Unfinished JSON term at EOF"),
                        _ => return self.err("Expected separator between values"),
                    }
                }
            }
            b'"' => Ok(J::Str(self.string()?)),
            b't' if self.s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(J::Bool(true))
            }
            b'f' if self.s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) => {
                self.i += 5;
                Ok(J::Bool(false))
            }
            b'n' if self.s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(J::Null)
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.err("Invalid literal"),
        }
    }
    fn special_number(&mut self) -> Option<f64> {
        let start = self.i;
        let neg = self.s[start] == b'-';
        let i = start + usize::from(neg || self.s[start] == b'+');
        for (name, n) in [("NaN", f64::NAN), ("Infinity", f64::INFINITY), ("Inf", f64::INFINITY)] {
            let end = i + name.len();
            if self.s.get(i..end).is_some_and(|s| s.eq_ignore_ascii_case(name.as_bytes()))
                && self.is_token_end(end) {
                self.i = end;
                return Some(if neg { -n } else { n });
            }
        }
        None
    }
    fn is_token_end(&self, pos: usize) -> bool {
        match self.s.get(pos) {
            None => true,
            Some(&b) => matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b',' | b']' | b'}' | b':' | b'"' | b'[' | b'{'),
        }
    }
    pub(super) fn number(&mut self) -> Result<J, String> {
        let st = self.i;
        let s = self.s;
        let mut i = self.i;
        let neg = s.get(i) == Some(&b'-');
        if neg {
            i += 1;
        }
        let d0 = i;
        let mut acc: i64 = 0;
        while i < s.len() {
            let d = s[i].wrapping_sub(b'0');
            if d > 9 {
                break;
            }
            if i - d0 < 15 {
                acc = acc * 10 + d as i64;
            }
            i += 1;
        }
        if i == d0 || self.strict_data && i > d0 + 1 && s[d0] == b'0' {
            return self.err("Invalid numeric literal");
        }
        let next = s.get(i).copied();
        if next != Some(b'.') && !matches!(next, Some(b'e' | b'E')) {
            if !self.is_token_end(i) {
                return self.err("Invalid numeric literal");
            }
            let ndig = i - d0;
            // Short canonical JSON integer (|n| < 10^15 < 2^53, no leading zero):
            // exact in f64, prints and compares identically with `lit = None` (zero heap alloc).
            if ndig <= 15 && (ndig == 1 || s[d0] != b'0') {
                self.i = i;
                let v = if neg { -(acc as f64) } else { acc as f64 };
                return Ok(J::Num(v, None));
            }
            self.i = i;
            let text = std::str::from_utf8(&s[st..i]).unwrap();
            let v: f64 = text.parse().unwrap_or(f64::NAN);
            return Ok(J::Num(v, Some(canonical_literal(text).into())));
        }
        if next == Some(b'.') {
            i += 1;
            let f0 = i;
            let mut f_acc = acc;
            let mut sig = i - 1 - d0;
            while i < s.len() {
                let d = s[i].wrapping_sub(b'0');
                if d > 9 {
                    break;
                }
                if sig < 16 {
                    f_acc = f_acc * 10 + d as i64;
                    sig += 1;
                }
                i += 1;
            }
            let fdig = i - f0;
            if fdig == 0 {
                return self.err("Invalid numeric literal");
            }
            let ndig = f0 - 1 - d0;
            if !matches!(s.get(i), Some(b'e' | b'E'))
                && self.is_token_end(i)
                && sig <= 15
                && fdig <= 15
                && (ndig == 1 || s[d0] != b'0')
                && s[i - 1] != b'0'
            {
                const POW10: [f64; 16] = [
                    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7,
                    1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
                ];
                self.i = i;
                let v = (f_acc as f64) / POW10[fdig];
                return Ok(J::Num(if neg { -v } else { v }, None));
            }
        }
        if matches!(s.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(s.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let e0 = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            if i == e0 {
                return self.err("Invalid numeric literal");
            }
        }
        if !self.is_token_end(i) {
            return self.err("Invalid numeric literal");
        }
        self.i = i;
        let text = std::str::from_utf8(&s[st..i]).unwrap();
        let v: f64 = text.parse().unwrap_or(f64::NAN);
        Ok(J::Num(v, Some(canonical_literal(text).into())))
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).ok_or("Invalid escape")?;
        let t = std::str::from_utf8(h).map_err(|_| "Invalid escape")?;
        let v = u32::from_str_radix(t, 16).map_err(|_| "Invalid escape")?;
        self.i += 4;
        Ok(v)
    }
    /// Validate and skip a JSON string starting at `self.s[self.i] == b'"'` with zero allocations.
    #[inline]
    fn skip_string(&mut self) -> Result<(), String> {
        let s = self.s;
        let mut j = self.i + 1;
        while j < s.len() {
            let b = s[j];
            if b == b'"' {
                self.i = j + 1;
                return Ok(());
            }
            if b == b'\\' {
                let _ = self.string()?;
                return Ok(());
            }
            if b < 0x20 {
                return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
            }
            j += 1;
        }
        self.err("Unfinished string at EOF")
    }
    /// Validate and skip a JSON number with zero allocations.
    #[inline]
    fn skip_number(&mut self) -> Result<(), String> {
        let s = self.s;
        let mut i = self.i;
        if s.get(i) == Some(&b'-') {
            i += 1;
        }
        let d0 = i;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        if i == d0 {
            return self.err("Invalid numeric literal");
        }
        if s.get(i) == Some(&b'.') {
            i += 1;
            let f0 = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            if i == f0 {
                return self.err("Invalid numeric literal");
            }
        }
        if matches!(s.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(s.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let e0 = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            if i == e0 {
                return self.err("Invalid numeric literal");
            }
        }
        if !self.is_token_end(i) {
            return self.err("Invalid numeric literal");
        }
        self.i = i;
        Ok(())
    }
    /// Validate and skip any JSON value at `depth` with zero heap allocations.
    pub(super) fn skip_value(&mut self, depth: usize) -> Result<(), String> {
        self.ws();
        let Some(&c) = self.s.get(self.i) else { return self.err("Unfinished JSON term at EOF") };
        if depth >= MAX_PARSE_DEPTH && (c == b'[' || c == b'{') {
            self.i += 1;
            return self.err("Exceeds depth limit for parsing");
        }
        if !self.strict_data && matches!(c, b'N' | b'n' | b'i' | b'I' | b'+' | b'-') {
            if self.special_number().is_some() {
                return Ok(());
            }
        }
        match c {
            b'"' => self.skip_string(),
            b'-' | b'0'..=b'9' => self.skip_number(),
            b't' if self.s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(())
            }
            b'f' if self.s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) => {
                self.i += 5;
                Ok(())
            }
            b'n' if self.s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(())
            }
            b'{' => {
                self.i += 1;
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(());
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.err("Object keys must be strings");
                    }
                    self.skip_string()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return self.err("Objects must consist of key:value pairs");
                    }
                    self.i += 1;
                    self.skip_value(depth + 2)?;
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(());
                        }
                        None => return self.err("Unfinished JSON term at EOF"),
                        _ => return self.err("Expected separator between values"),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value(depth + 1)?;
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(());
                        }
                        None => return self.err("Unfinished JSON term at EOF"),
                        _ => return self.err("Expected separator between values"),
                    }
                }
            }
            _ => self.err("Invalid literal"),
        }
    }
    /// Streaming zero-alloc single-field extraction for top-level `{...}` JSON objects
    /// (used by `FastProg::Field` in non-slurp NDJSON mode): skips all non-matching keys/values
    /// while preserving exact JSON syntax validation, depth limits, and duplicate-key last-wins.
    pub(super) fn extract_top_field(&mut self, target: &str) -> Result<J, String> {
        let tb = target.as_bytes();
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(J::Null);
        }
        let mut found: Option<J> = None;
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            // Fast unescaped key comparison directly against input bytes
            let s = self.s;
            let start = self.i + 1;
            let mut j = start;
            let is_match = loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    self.i = j + 1;
                    break &s[start..j] == tb;
                }
                if b == b'\\' {
                    let ks = self.string()?;
                    break ks.as_bytes() == tb;
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            };
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if is_match {
                found = Some(self.value(2)?);
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(found.unwrap_or(J::Null));
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    /// Streaming zero-alloc single-field extractor that writes an unescaped JSON string value into
    /// `scratch` (returning `Ok(None)`) to avoid `Rc<str>` allocation per NDJSON record; returns
    /// `Ok(Some(val))` for non-string, escaped-string, or missing (`J::Null`) values.
    #[inline(never)]
    pub(super) fn extract_top_field_str_or_val(&mut self, target: &str, scratch: &mut String) -> Result<Option<J>, String> {
        let tb = target.as_bytes();
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(Some(J::Null));
        }
        let mut found_str = false;
        let mut found_val: Option<J> = None;
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let s = self.s;
            let start = self.i + 1;
            let mut j = start;
            let is_match = loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    self.i = j + 1;
                    break &s[start..j] == tb;
                }
                if b == b'\\' {
                    let ks = self.string()?;
                    break ks.as_bytes() == tb;
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            };
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if is_match {
                self.ws();
                if self.s.get(self.i) == Some(&b'"') {
                    let vs = self.i + 1;
                    let mut vj = vs;
                    let mut fast_end: Option<usize> = None;
                    while vj < s.len() {
                        let b = s[vj];
                        if b == b'"' {
                            fast_end = Some(vj);
                            break;
                        }
                        if b == b'\\' {
                            break;
                        }
                        if b < 0x20 {
                            return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                        }
                        vj += 1;
                    }
                    if let Some(ve) = fast_end {
                        match std::str::from_utf8(&s[vs..ve]) {
                            Ok(txt) => {
                                scratch.clear();
                                scratch.push_str(txt);
                                self.i = ve + 1;
                                found_str = true;
                                found_val = None;
                            }
                            Err(_) => return self.err("Invalid UTF-8 in string"),
                        }
                    } else {
                        found_val = Some(J::Str(self.string()?));
                        found_str = false;
                    }
                } else {
                    found_val = Some(self.value(2)?);
                    found_str = false;
                }
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return if found_str { Ok(None) } else { Ok(Some(found_val.unwrap_or(J::Null))) };
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    /// Streaming zero-alloc nested field extraction for `.a.b` / `.a.b.c` on top-level `{...}`
    /// JSON objects: skips all non-matching keys at every level with exact syntax validation and
    /// duplicate-key last-wins semantics. Writes unescaped leaf strings into `scratch` (returning
    /// `Ok(NestedOut::Scratch)`) to avoid per-record `Rc<str>` allocation.
    #[inline(never)]
    pub(super) fn extract_nested_field_raw(
        &mut self,
        path: &[&str],
        opt: bool,
        depth: usize,
        scratch: &mut String,
    ) -> Result<NestedOut, String> {
        if depth > MAX_PARSE_DEPTH {
            return self.err("Exceeds depth limit for parsing");
        }
        if path.len() == 1 {
            return match self.extract_top_field_str_or_val(path[0], scratch)? {
                None => Ok(NestedOut::Scratch),
                Some(v) => Ok(NestedOut::Val(v)),
            };
        }
        let tb = path[0].as_bytes();
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(NestedOut::Val(J::Null));
        }
        let mut found: Option<NestedOut> = None;
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let s = self.s;
            let start = self.i + 1;
            let mut j = start;
            let is_match = loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    self.i = j + 1;
                    break &s[start..j] == tb;
                }
                if b == b'\\' {
                    let ks = self.string()?;
                    break ks.as_bytes() == tb;
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            };
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if is_match {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'{') => {
                        found = Some(self.extract_nested_field_raw(&path[1..], opt, depth + 1, scratch)?);
                    }
                    Some(b'n') => {
                        self.skip_value(depth + 1)?;
                        found = Some(NestedOut::Val(J::Null));
                    }
                    _ => {
                        let mut cur = self.value(depth + 1)?;
                        let mut res = NestedOut::Val(J::Null);
                        let mut failed = false;
                        for &seg in &path[1..] {
                            match index(&cur, &J::Str(Rc::from(seg))) {
                                Ok(nv) => cur = nv,
                                Err(e) => {
                                    res = if opt { NestedOut::Suppress } else { NestedOut::RuntimeErr(e) };
                                    failed = true;
                                    break;
                                }
                            }
                        }
                        if !failed {
                            res = NestedOut::Val(cur);
                        }
                        found = Some(res);
                    }
                }
            } else {
                self.skip_value(depth + 1)?;
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(found.unwrap_or(NestedOut::Val(J::Null)));
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    /// Skip a JSON value while computing jq's `length` directly without allocating array elements
    /// or object entries.
    #[inline(never)]
    fn skip_value_and_len(
        &mut self,
        depth: usize,
        key_spans: &mut Vec<(usize, usize)>,
    ) -> Result<Result<J, String>, String> {
        if depth > MAX_PARSE_DEPTH {
            return self.err("Exceeds depth limit for parsing");
        }
        self.ws();
        match self.s.get(self.i) {
            Some(b'[') => {
                self.i += 1;
                self.ws();
                let mut cnt = 0usize;
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        self.skip_value(depth + 1)?;
                        cnt += 1;
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            None => return self.err("Unfinished JSON term at EOF"),
                            _ => return self.err("Expected separator between values"),
                        }
                    }
                }
                Ok(Ok(J::num(cnt as f64)))
            }
            Some(b'{') => {
                let Some(n) = self.extract_top_keys_compact(false, true, None, key_spans)? else {
                    unreachable!();
                };
                Ok(Ok(n))
            }
            Some(b'"') => {
                let s = self.s;
                let vs = self.i + 1;
                let mut j = vs;
                let mut all_ascii = true;
                let mut fast_end: Option<usize> = None;
                while j < s.len() {
                    let b = s[j];
                    if b == b'"' {
                        fast_end = Some(j);
                        break;
                    }
                    if b == b'\\' {
                        break;
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    if b >= 0x80 {
                        all_ascii = false;
                    }
                    j += 1;
                }
                if let Some(ve) = fast_end {
                    let n = if all_ascii {
                        ve - vs
                    } else {
                        match std::str::from_utf8(&s[vs..ve]) {
                            Ok(txt) => txt.chars().count(),
                            Err(_) => return self.err("Invalid UTF-8 in string"),
                        }
                    };
                    self.i = ve + 1;
                    Ok(Ok(J::num(n as f64)))
                } else {
                    let st = self.string()?;
                    Ok(Ok(J::num(st.chars().count() as f64)))
                }
            }
            Some(b'n') => {
                self.skip_value(depth)?;
                Ok(Ok(J::num(0.0)))
            }
            _ => {
                let v = self.value(depth)?;
                Ok(length(&v))
            }
        }
    }
    /// Streaming zero-alloc compact array projection (`[select(pred) |] [.a, (.tags | length), .score]`):
    /// skips unreferenced keys, evaluates optional `FastRawPred` inline, counts `FieldLen`-only
    /// arrays/objects/strings via `skip_value_and_len` with zero element allocations, and emits
    /// compact JSON directly into `out`.
    #[inline(never)]
    pub(super) fn extract_arr_proj_compact(
        &mut self,
        keys: &[&[u8]],
        len_only: &[bool],
        items: &[ArrProjOp],
        lits: &[&J],
        pred: Option<&FastRawPred<'_>>,
        key_spans: &mut Vec<(usize, usize)>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        enum SlotVal {
            Empty,
            Raw(usize, usize),
            Val(J),
            LenErr(String),
        }
        let start_i = self.i;
        let mut key_mask = 0u64;
        for &k in keys {
            key_mask |= fast_key_bit(k);
        }
        let mut slots: [SlotVal; 16] = std::array::from_fn(|_| SlotVal::Empty);
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
        } else {
            loop {
                self.ws();
                if self.s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let s = self.s;
                let ks = self.i + 1;
                let mut j = ks;
                let mut escaped_key = false;
                let key_idx = loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        self.i = j + 1;
                        let kb = &s[ks..j];
                        if !rejected && (key_mask & fast_key_bit(kb)) != 0 {
                            break keys.iter().position(|&k| k == kb);
                        }
                        break None;
                    }
                    if b == b'\\' {
                        if pred.is_some() {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                        escaped_key = true;
                        let kst = self.string()?;
                        let kb = kst.as_bytes();
                        break keys.iter().position(|&k| k == kb);
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                };
                let atom_idx = if !escaped_key {
                    pred.and_then(|pr| pr.find_atom(&s[ks..j]))
                } else {
                    None
                };
                self.ws();
                if self.s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                if let Some(ai) = atom_idx {
                    if atom_states[ai].is_some() {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    let pr = pred.unwrap();
                    self.ws();
                    let vs = self.i;
                    match self.eval_fast_atom(&pr.atoms[ai])? {
                        Some((ok, is_canon)) => {
                            atom_states[ai] = Some(ok);
                            if !ok {
                                rejected = true;
                            } else if let Some(ki) = key_idx {
                                let ve = self.i;
                                if len_only[ki] {
                                    self.i = vs;
                                    match self.skip_value_and_len(2, key_spans)? {
                                        Ok(n) => slots[ki] = SlotVal::Val(n),
                                        Err(e) => slots[ki] = SlotVal::LenErr(e),
                                    }
                                } else {
                                    let slice = &self.s[vs..ve];
                                    let first = slice.first().copied();
                                    let safe_raw = is_canon
                                        && self.valid_utf8
                                        && match first {
                                            Some(b't' | b'f' | b'n' | b'"') => true,
                                            Some(b'0'..=b'9' | b'-') => {
                                                slice.len() <= 15
                                                    && !slice.contains(&b'.')
                                                    && !slice.contains(&b'e')
                                                    && !slice.contains(&b'E')
                                                    && slice != b"-0"
                                            }
                                            _ => false,
                                        };
                                    if safe_raw {
                                        slots[ki] = SlotVal::Raw(vs, ve);
                                    } else {
                                        self.i = vs;
                                        slots[ki] = SlotVal::Val(self.value(2)?);
                                    }
                                }
                            }
                        }
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    }
                } else if let Some(ki) = key_idx {
                    if len_only[ki] {
                        match self.skip_value_and_len(2, key_spans)? {
                            Ok(n) => slots[ki] = SlotVal::Val(n),
                            Err(e) => slots[ki] = SlotVal::LenErr(e),
                        }
                    } else {
                        self.ws();
                        let vs = self.i;
                        let first = self.s.get(vs).copied();
                        if self.valid_utf8 && matches!(first, Some(b'0'..=b'9' | b'-' | b't' | b'f' | b'n' | b'"')) {
                            let mut fast_raw = true;
                            if first == Some(b'"') {
                                let mut q = vs + 1;
                                while q < self.s.len() {
                                    let b = self.s[q];
                                    if b == b'"' { break; }
                                    if b == b'\\' || b == 0x7f || b < 0x20 { fast_raw = false; break; }
                                    q += 1;
                                }
                            }
                            if fast_raw {
                                self.skip_value(2)?;
                                let ve = self.i;
                                let slice = &self.s[vs..ve];
                                let safe_raw = if matches!(first, Some(b'0'..=b'9' | b'-')) {
                                    slice.len() <= 15
                                        && !slice.contains(&b'.')
                                        && !slice.contains(&b'e')
                                        && !slice.contains(&b'E')
                                        && slice != b"-0"
                                } else {
                                    true
                                };
                                if safe_raw {
                                    slots[ki] = SlotVal::Raw(vs, ve);
                                } else {
                                    self.i = vs;
                                    slots[ki] = SlotVal::Val(self.value(2)?);
                                }
                            } else {
                                slots[ki] = SlotVal::Val(self.value(2)?);
                            }
                        } else {
                            slots[ki] = SlotVal::Val(self.value(2)?);
                        }
                    }
                } else {
                    self.skip_value(2)?;
                }
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
            if let Some(pr) = pred {
                if rejected {
                    return Ok(PatchOutcome::Skipped);
                }
                let mut final_ok = true;
                for idx in 0..pr.atoms.len() {
                    match atom_states[idx] {
                        Some(b) => final_ok &= b,
                        None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                            Some(b) => final_ok &= b,
                            None => {
                                self.i = start_i;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                    }
                }
                if !final_ok {
                    return Ok(PatchOutcome::Skipped);
                }
            }
        }
        for op in items {
            if let ArrProjOp::FieldLen(ki) = *op {
                match &slots[ki] {
                    SlotVal::LenErr(msg) => return Ok(PatchOutcome::RuntimeErr(msg.clone())),
                    SlotVal::Val(v) if !len_only[ki] => {
                        if let Err(e) = length(v) {
                            return Ok(PatchOutcome::RuntimeErr(e));
                        }
                    }
                    SlotVal::Raw(a, b) => {
                        let b0 = self.s[*a];
                        if b0 == b't' || b0 == b'f' {
                            let lit = unsafe { std::str::from_utf8_unchecked(&self.s[*a..*b]) };
                            return Ok(PatchOutcome::RuntimeErr(format!("boolean ({}) has no length", lit)));
                        }
                    }
                    _ => {}
                }
            }
        }
        out.push('[');
        for (idx, op) in items.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            match *op {
                ArrProjOp::Lit(li) => dump(out, lits[li], None, 0, false),
                ArrProjOp::Field(ki) => match &slots[ki] {
                    SlotVal::Empty => out.push_str("null"),
                    SlotVal::Raw(a, b) => out.push_str(unsafe { std::str::from_utf8_unchecked(&self.s[*a..*b]) }),
                    SlotVal::Val(v) => dump(out, v, None, 0, false),
                    SlotVal::LenErr(_) => unreachable!(),
                },
                ArrProjOp::FieldLen(ki) => match &slots[ki] {
                    SlotVal::Empty => out.push('0'),
                    SlotVal::Val(v) if len_only[ki] => dump(out, v, None, 0, false),
                    SlotVal::Val(v) => {
                        let lv = length(v).unwrap();
                        dump(out, &lv, None, 0, false);
                    }
                    SlotVal::Raw(a, b) => {
                        let sl = &self.s[*a..*b];
                        match sl[0] {
                            b'n' => out.push('0'),
                            b'"' => {
                                let inner = unsafe { std::str::from_utf8_unchecked(&sl[1..sl.len() - 1]) };
                                let n = if inner.is_ascii() { inner.len() } else { inner.chars().count() };
                                push_i64_fast(out, n as i64);
                            }
                            _ => {
                                let txt = unsafe { std::str::from_utf8_unchecked(sl) };
                                if let Some(rest) = txt.strip_prefix('-') {
                                    out.push_str(rest);
                                } else {
                                    out.push_str(txt);
                                }
                            }
                        }
                    }
                    SlotVal::LenErr(_) => unreachable!(),
                },
            }
        }
        out.push(']');
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc raw JSON -> `@csv` / `@tsv` row emitter for `jq -r '[.f1, .f2, ...] | @csv/@tsv'`
    /// and `jq -r 'select(pred) | [.f1, .f2, ...] | @csv/@tsv'`.
    /// Falls back to full parse/eval if any selected field is an array/object (so errors match jq 1.7).
    #[inline(never)]
    pub(super) fn extract_row_fmt_raw(
        &mut self,
        fields: &[&str],
        is_csv: bool,
        pred: Option<&FastRawPred<'_>>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        let start_i = self.i;
        let mut uniq_keys: [&[u8]; 16] = [b""; 16];
        let mut nuniq = 0usize;
        let mut key_mask = 0u64;
        let mut field_slot: [usize; 16] = [0; 16];
        for (fi, &fk) in fields.iter().enumerate() {
            let kb = fk.as_bytes();
            let pos = if let Some(p) = uniq_keys[..nuniq].iter().position(|&k| k == kb) {
                p
            } else {
                let p = nuniq;
                uniq_keys[p] = kb;
                key_mask |= fast_key_bit(kb);
                nuniq += 1;
                p
            };
            field_slot[fi] = pos;
        }
        enum RowSlot {
            Empty,
            RawNumOrBool(usize, usize),
            RawStr(usize, usize),
            Val(J),
        }
        let mut slots: [RowSlot; 16] = std::array::from_fn(|_| RowSlot::Empty);
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
        } else {
            loop {
                self.ws();
                if self.s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let s = self.s;
                let ks = self.i + 1;
                let mut j = ks;
                let mut escaped_key = false;
                let key_idx = loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        self.i = j + 1;
                        let kb = &s[ks..j];
                        if !rejected && (key_mask & fast_key_bit(kb)) != 0 {
                            break uniq_keys[..nuniq].iter().position(|&k| k == kb);
                        }
                        break None;
                    }
                    if b == b'\\' {
                        if pred.is_some() {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                        escaped_key = true;
                        let kst = self.string()?;
                        let kb = kst.as_bytes();
                        break uniq_keys[..nuniq].iter().position(|&k| k == kb);
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                };
                let atom_idx = if !escaped_key {
                    pred.and_then(|pr| pr.find_atom(&s[ks..j]))
                } else {
                    None
                };
                self.ws();
                if self.s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                if let Some(ai) = atom_idx {
                    if atom_states[ai].is_some() {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    let pr = pred.unwrap();
                    self.ws();
                    let vs = self.i;
                    let first = self.s.get(vs).copied();
                    match self.eval_fast_atom(&pr.atoms[ai])? {
                        Some((ok, is_canon)) => {
                            atom_states[ai] = Some(ok);
                            if !ok {
                                rejected = true;
                            } else if let Some(ki) = key_idx {
                                let ve = self.i;
                                match first {
                                    Some(b'[' | b'{') => {
                                        self.i = start_i;
                                        return Ok(PatchOutcome::Fallback);
                                    }
                                    Some(b'"') if self.valid_utf8 && is_canon => {
                                        slots[ki] = RowSlot::RawStr(vs + 1, ve - 1);
                                    }
                                    Some(b'n') => {
                                        slots[ki] = RowSlot::Empty;
                                    }
                                    Some(b't' | b'f') if self.valid_utf8 => {
                                        slots[ki] = RowSlot::RawNumOrBool(vs, ve);
                                    }
                                    Some(b'0'..=b'9' | b'-') if self.valid_utf8 && is_canon => {
                                        slots[ki] = RowSlot::RawNumOrBool(vs, ve);
                                    }
                                    _ => {
                                        self.i = vs;
                                        slots[ki] = RowSlot::Val(self.value(2)?);
                                    }
                                }
                            }
                        }
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    }
                } else if !rejected {
                    if let Some(ki) = key_idx {
                        self.ws();
                        let vs = self.i;
                        let first = self.s.get(vs).copied();
                        match first {
                            Some(b'[' | b'{') => {
                                self.i = start_i;
                                return Ok(PatchOutcome::Fallback);
                            }
                            Some(b'"') if self.valid_utf8 => {
                                let mut q = vs + 1;
                                let mut plain = true;
                                while q < self.s.len() {
                                    let b = self.s[q];
                                    if b == b'"' {
                                        break;
                                    }
                                    if b == b'\\' || b < 0x20 {
                                        plain = false;
                                        break;
                                    }
                                    q += 1;
                                }
                                if plain && q < self.s.len() {
                                    self.i = q + 1;
                                    slots[ki] = RowSlot::RawStr(vs + 1, q);
                                } else {
                                    slots[ki] = RowSlot::Val(self.value(2)?);
                                }
                            }
                            Some(b'0'..=b'9' | b'-' | b't' | b'f' | b'n') if self.valid_utf8 => {
                                self.skip_value(2)?;
                                let ve = self.i;
                                let sl = &self.s[vs..ve];
                                if first == Some(b'n') {
                                    slots[ki] = RowSlot::Empty;
                                } else if matches!(first, Some(b't' | b'f'))
                                    || (sl.len() <= 15
                                        && !sl.contains(&b'.')
                                        && !sl.contains(&b'e')
                                        && !sl.contains(&b'E')
                                        && sl != b"-0")
                                {
                                    slots[ki] = RowSlot::RawNumOrBool(vs, ve);
                                } else {
                                    self.i = vs;
                                    slots[ki] = RowSlot::Val(self.value(2)?);
                                }
                            }
                            _ => {
                                slots[ki] = RowSlot::Val(self.value(2)?);
                            }
                        }
                    } else {
                        self.skip_value(2)?;
                    }
                } else {
                    self.skip_value(2)?;
                }
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
            if let Some(pr) = pred {
                let mut final_ok = true;
                for idx in 0..pr.atoms.len() {
                    match atom_states[idx] {
                        Some(b) => final_ok &= b,
                        None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                            Some(b) => final_ok &= b,
                            None => {
                                self.i = start_i;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                    }
                }
                if !final_ok {
                    return Ok(PatchOutcome::Skipped);
                }
            }
        }
        let sep = if is_csv { ',' } else { '\t' };
        for idx in 0..fields.len() {
            if idx > 0 {
                out.push(sep);
            }
            match &slots[field_slot[idx]] {
                RowSlot::Empty => {}
                RowSlot::RawNumOrBool(a, b) => {
                    out.push_str(unsafe { std::str::from_utf8_unchecked(&self.s[*a..*b]) });
                }
                RowSlot::RawStr(a, b) => {
                    let st = unsafe { std::str::from_utf8_unchecked(&self.s[*a..*b]) };
                    if is_csv {
                        out.push('"');
                        out.push_str(st);
                        out.push('"');
                    } else {
                        out.push_str(st);
                    }
                }
                RowSlot::Val(vr) => match vr {
                    J::Null => {}
                    J::Bool(_) | J::Num(..) => dump(out, vr, None, 0, false),
                    J::Str(st) if is_csv => {
                        out.push('"');
                        if memchr::memchr(b'"', st.as_bytes()).is_none() {
                            out.push_str(st);
                        } else {
                            for ch in st.chars() {
                                if ch == '"' { out.push_str("\"\""); } else { out.push(ch); }
                            }
                        }
                        out.push('"');
                    }
                    J::Str(st) => {
                        if !st.as_bytes().iter().any(|&b| matches!(b, b'\\' | b'\t' | b'\r' | b'\n')) {
                            out.push_str(st);
                        } else {
                            for ch in st.chars() {
                                match ch {
                                    '\\' => out.push_str("\\\\"),
                                    '\t' => out.push_str("\\t"),
                                    '\r' => out.push_str("\\r"),
                                    '\n' => out.push_str("\\n"),
                                    _ => out.push(ch),
                                }
                            }
                        }
                    }
                    J::Arr(_) | J::Obj(_) => unreachable!(),
                },
            }
        }
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc raw streaming array-field iterator for `.field[]` / `.field[]?`.
    /// Returns `Ok(Some(last_truthy))` when emitted directly into `out` (with per-item newlines
    /// unless `join`), or `Ok(None)` after rewinding and truncating `out` to fall back.
    #[inline(never)]
    pub(super) fn extract_field_iter_raw(
        &mut self,
        target: &[u8],
        raw: bool,
        join: bool,
        compact_nosort: bool,
        out: &mut String,
    ) -> Result<Option<Option<bool>>, String> {
        if !self.valid_utf8 {
            return Ok(None);
        }
        let start_i = self.i;
        let out_mark = out.len();
        let s = self.s;
        let tlen = target.len();
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            self.i = start_i;
            return Ok(None);
        }
        let mut found = false;
        let mut last_truthy: Option<bool> = None;
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                out.truncate(out_mark);
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    out.truncate(out_mark);
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(None);
                }
                if b < 0x20 {
                    out.truncate(out_mark);
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                out.truncate(out_mark);
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if raw_key.len() == tlen && raw_key == target {
                if found {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(None);
                }
                self.ws();
                if s.get(self.i) != Some(&b'[') {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(None);
                }
                self.i += 1; // skip '['
                self.ws();
                if s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        let vs = self.i;
                        match s.get(vs).copied() {
                            Some(b'"') => {
                                let mut q = vs + 1;
                                let mut plain = true;
                                while q < s.len() {
                                    let b = s[q];
                                    if b == b'"' {
                                        break;
                                    }
                                    if b == b'\\' || b == 0x7f || b < 0x20 {
                                        plain = false;
                                        break;
                                    }
                                    q += 1;
                                }
                                if plain && q < s.len() {
                                    self.i = q + 1;
                                    let slice = if raw { &s[vs + 1..q] } else { &s[vs..q + 1] };
                                    out.push_str(unsafe { std::str::from_utf8_unchecked(slice) });
                                } else {
                                    let st = match self.string() {
                                        Ok(st) => st,
                                        Err(e) => {
                                            out.truncate(out_mark);
                                            return Err(e);
                                        }
                                    };
                                    if raw {
                                        out.push_str(&st);
                                    } else {
                                        put_str(out, &st);
                                    }
                                }
                                last_truthy = Some(true);
                            }
                            Some(first @ (b'0'..=b'9' | b'-' | b't' | b'f' | b'n')) => {
                                if let Err(e) = self.skip_value(3) {
                                    out.truncate(out_mark);
                                    return Err(e);
                                }
                                let ve = self.i;
                                let sl = &s[vs..ve];
                                if matches!(first, b't' | b'f' | b'n')
                                    || (sl.len() <= 15
                                        && !sl.contains(&b'.')
                                        && !sl.contains(&b'e')
                                        && !sl.contains(&b'E')
                                        && sl != b"-0")
                                {
                                    out.push_str(unsafe { std::str::from_utf8_unchecked(sl) });
                                    last_truthy = Some(first != b'f' && first != b'n');
                                } else {
                                    self.i = vs;
                                    let v = match self.value(3) {
                                        Ok(v) => v,
                                        Err(e) => {
                                            out.truncate(out_mark);
                                            return Err(e);
                                        }
                                    };
                                    last_truthy = Some(v.truthy());
                                    dump(out, &v, None, 0, false);
                                }
                            }
                            Some(b'[' | b'{') if compact_nosort => {
                                let v = match self.value(3) {
                                    Ok(v) => v,
                                    Err(e) => {
                                        out.truncate(out_mark);
                                        return Err(e);
                                    }
                                };
                                last_truthy = Some(true);
                                dump(out, &v, None, 0, false);
                            }
                            _ => {
                                out.truncate(out_mark);
                                self.i = start_i;
                                return Ok(None);
                            }
                        }
                        if !join {
                            out.push('\n');
                        }
                        self.ws();
                        match s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            None => {
                                out.truncate(out_mark);
                                return self.err("Unfinished JSON term at EOF");
                            }
                            _ => {
                                out.truncate(out_mark);
                                return self.err("Expected separator between values");
                            }
                        }
                    }
                }
                found = true;
            } else if let Err(e) = self.skip_value(2) {
                out.truncate(out_mark);
                return Err(e);
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => {
                    out.truncate(out_mark);
                    return self.err("Unfinished JSON term at EOF");
                }
                _ => {
                    out.truncate(out_mark);
                    return self.err("Expected separator between values");
                }
            }
        }
        if !found {
            out.truncate(out_mark);
            self.i = start_i;
            return Ok(None);
        }
        Ok(Some(last_truthy))
    }
    /// Zero-alloc raw streaming array-field join for `.field | join("sep")`.
    /// Writes directly into `out` when `raw`, or via `scratch` + `put_str` when `!raw`.
    /// Rewinds & truncates `out` to fall back on missing/duplicate/non-array/nested elements.
    #[inline(never)]
    pub(super) fn extract_field_join_raw(
        &mut self,
        target: &[u8],
        sep: &str,
        raw: bool,
        scratch: &mut String,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        if !self.valid_utf8 {
            return Ok(PatchOutcome::Fallback);
        }
        let start_i = self.i;
        let out_mark = out.len();
        let s = self.s;
        let tlen = target.len();
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            self.i = start_i;
            return Ok(PatchOutcome::Fallback);
        }
        let mut found = false;
        if !raw {
            scratch.clear();
        }
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                out.truncate(out_mark);
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    out.truncate(out_mark);
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                if b < 0x20 {
                    out.truncate(out_mark);
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                out.truncate(out_mark);
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if raw_key.len() == tlen && raw_key == target {
                if found {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.ws();
                if s.get(self.i) != Some(&b'[') {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1; // skip '['
                self.ws();
                let dst: &mut String = if raw { out } else { scratch };
                if s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    let mut idx = 0usize;
                    loop {
                        self.ws();
                        if idx > 0 {
                            dst.push_str(sep);
                        }
                        let vs = self.i;
                        match s.get(vs).copied() {
                            Some(b'"') => {
                                let mut q = vs + 1;
                                let mut plain = true;
                                while q < s.len() {
                                    let b = s[q];
                                    if b == b'"' {
                                        break;
                                    }
                                    if b == b'\\' || b < 0x20 {
                                        plain = false;
                                        break;
                                    }
                                    q += 1;
                                }
                                if plain && q < s.len() {
                                    self.i = q + 1;
                                    dst.push_str(unsafe { std::str::from_utf8_unchecked(&s[vs + 1..q]) });
                                } else {
                                    let st = match self.string() {
                                        Ok(st) => st,
                                        Err(e) => {
                                            out.truncate(out_mark);
                                            return Err(e);
                                        }
                                    };
                                    dst.push_str(&st);
                                }
                            }
                            Some(b'n') => {
                                if let Err(e) = self.skip_value(3) {
                                    out.truncate(out_mark);
                                    return Err(e);
                                }
                                // null contributes "" in jq join()
                            }
                            Some(first @ (b'0'..=b'9' | b'-' | b't' | b'f')) => {
                                if let Err(e) = self.skip_value(3) {
                                    out.truncate(out_mark);
                                    return Err(e);
                                }
                                let ve = self.i;
                                let sl = &s[vs..ve];
                                if matches!(first, b't' | b'f')
                                    || (sl.len() <= 15
                                        && !sl.contains(&b'.')
                                        && !sl.contains(&b'e')
                                        && !sl.contains(&b'E')
                                        && sl != b"-0")
                                {
                                    dst.push_str(unsafe { std::str::from_utf8_unchecked(sl) });
                                } else {
                                    self.i = vs;
                                    let v = match self.value(3) {
                                        Ok(v) => v,
                                        Err(e) => {
                                            out.truncate(out_mark);
                                            return Err(e);
                                        }
                                    };
                                    dump(dst, &v, None, 0, false);
                                }
                            }
                            _ => {
                                out.truncate(out_mark);
                                self.i = start_i;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                        idx += 1;
                        self.ws();
                        match s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            None => {
                                out.truncate(out_mark);
                                return self.err("Unfinished JSON term at EOF");
                            }
                            _ => {
                                out.truncate(out_mark);
                                return self.err("Expected separator between values");
                            }
                        }
                    }
                }
                found = true;
            } else if let Err(e) = self.skip_value(2) {
                out.truncate(out_mark);
                return Err(e);
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => {
                    out.truncate(out_mark);
                    return self.err("Unfinished JSON term at EOF");
                }
                _ => {
                    out.truncate(out_mark);
                    return self.err("Expected separator between values");
                }
            }
        }
        if !found {
            out.truncate(out_mark);
            self.i = start_i;
            return Ok(PatchOutcome::Fallback);
        }
        if !raw {
            put_str(out, scratch);
        }
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc compact JSON pass-through filter for `jq -c 'select(pred)'`.
    /// Rejected objects return `PatchOutcome::Skipped` with zero allocation (even if pretty-printed);
    /// matched canonical compact objects are memcpy'd straight from `&self.s[obj_start..self.i]`.
    #[inline(never)]
    pub(super) fn extract_select_only_compact(
        &mut self,
        pred: &FastRawPred<'_>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        let obj_start = self.i;
        let s = self.s;
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        let mut can_copy_raw = true;
        let mut seen_mask = 0u64;
        let mut raw_keys: [(usize, usize); 16] = [(0, 0); 16];
        let mut nkeys = 0usize;
        self.i += 1; // skip '{'
        let p0 = self.i;
        self.ws();
        if self.i != p0 {
            can_copy_raw = false;
        }
        if s.get(self.i) == Some(&b'}') {
            if pred.has_str_pred() {
                self.i = obj_start;
                return Ok(PatchOutcome::Fallback);
            }
            self.i += 1;
            if !pred.missing_ok() {
                return Ok(PatchOutcome::Skipped);
            }
            out.push_str("{}");
            return Ok(PatchOutcome::Done);
        }
        loop {
            let p1 = self.i;
            self.ws();
            if self.i != p1 {
                can_copy_raw = false;
            }
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' || b == 0x7f {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            let atom_idx = pred.find_atom(raw_key);
            if let Some(ai) = atom_idx {
                if atom_states[ai].is_some() {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
            }
            if !rejected && can_copy_raw {
                let kb = fast_key_bit(raw_key);
                if (seen_mask & kb) != 0 {
                    for &(pks, pke) in &raw_keys[..nkeys] {
                        if pke - pks == raw_key.len() && &s[pks..pke] == raw_key {
                            can_copy_raw = false;
                            break;
                        }
                    }
                }
                seen_mask |= kb;
                if nkeys < 16 {
                    raw_keys[nkeys] = (ks, j);
                    nkeys += 1;
                } else {
                    can_copy_raw = false;
                }
            }
            let p2 = self.i;
            self.ws();
            if self.i != p2 {
                can_copy_raw = false;
            }
            if s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            let p3 = self.i;
            self.ws();
            if self.i != p3 {
                can_copy_raw = false;
            }
            if let Some(ai) = atom_idx {
                match self.eval_fast_atom(&pred.atoms[ai])? {
                    Some((ok, is_canon)) => {
                        atom_states[ai] = Some(ok);
                        if !ok {
                            rejected = true;
                        } else if !is_canon {
                            can_copy_raw = false;
                        }
                    }
                    None => {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
            } else if rejected || !can_copy_raw {
                self.skip_value(2)?;
            } else {
                let vs = self.i;
                if !self.skip_canonical_value(2)? {
                    can_copy_raw = false;
                    self.i = vs;
                    self.skip_value(2)?;
                }
            }
            let p4 = self.i;
            self.ws();
            if self.i != p4 {
                can_copy_raw = false;
            }
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
        if rejected {
            return Ok(PatchOutcome::Skipped);
        }
        let mut final_ok = true;
        for idx in 0..pred.atoms.len() {
            match atom_states[idx] {
                Some(b) => final_ok &= b,
                None => match fast_atom_missing_ok(&pred.atoms[idx].op) {
                    Some(b) => final_ok &= b,
                    None => {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                },
            }
        }
        if !final_ok {
            return Ok(PatchOutcome::Skipped);
        }
        if can_copy_raw {
            out.push_str(unsafe { std::str::from_utf8_unchecked(&s[obj_start..self.i]) });
            Ok(PatchOutcome::Done)
        } else {
            self.i = obj_start;
            Ok(PatchOutcome::Fallback)
        }
    }
    /// Single-pass raw object scanner evaluating `pred` and extracting top-level field `target`
    /// into `scratch` (for plain strings) or `J`. Used by filtered `SlurpFast` pipelines
    /// (`map(select(pred)) | sort_by(.k) | ...`, `max_by`, `group_by`).
    #[inline(never)]
    pub(super) fn extract_top_field_str_or_val_with_pred(
        &mut self,
        target: &[u8],
        pred: &FastRawPred<'_>,
        scratch: &mut String,
    ) -> Result<PredKeyRes, String> {
        enum TgtSlot {
            Missing,
            RawStr(usize, usize),
            Val(J),
        }
        let start_i = self.i;
        let s = self.s;
        let tlen = target.len();
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        let mut tgt = TgtSlot::Missing;
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            if pred.has_str_pred() {
                self.i = start_i;
                return Ok(PredKeyRes::Fallback);
            }
            self.i += 1;
            return Ok(if pred.missing_ok() {
                PredKeyRes::MatchedVal(J::Null)
            } else {
                PredKeyRes::Skipped
            });
        }
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    self.i = start_i;
                    return Ok(PredKeyRes::Fallback);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let atom_idx = pred.find_atom(raw_key);
            let is_tgt = !rejected && raw_key.len() == tlen && raw_key == target;
            if let Some(ai) = atom_idx {
                if atom_states[ai].is_some() {
                    self.i = start_i;
                    return Ok(PredKeyRes::Fallback);
                }
                let vs = self.i;
                match self.eval_fast_atom(&pred.atoms[ai])? {
                    Some((ok, is_canon)) => {
                        atom_states[ai] = Some(ok);
                        if !ok {
                            rejected = true;
                        } else if is_tgt {
                            let ve = self.i;
                            if self.valid_utf8 && s.get(vs) == Some(&b'"') && is_canon {
                                tgt = TgtSlot::RawStr(vs + 1, ve - 1);
                            } else {
                                self.i = vs;
                                tgt = TgtSlot::Val(self.value(2)?);
                            }
                        }
                    }
                    None => {
                        self.i = start_i;
                        return Ok(PredKeyRes::Fallback);
                    }
                }
            } else if is_tgt {
                let vs = self.i;
                if self.valid_utf8 && s.get(vs) == Some(&b'"') {
                    let mut q = vs + 1;
                    let mut plain = true;
                    while q < s.len() {
                        let b = s[q];
                        if b == b'"' {
                            break;
                        }
                        if b == b'\\' || b < 0x20 {
                            plain = false;
                            break;
                        }
                        q += 1;
                    }
                    if plain && q < s.len() {
                        self.i = q + 1;
                        tgt = TgtSlot::RawStr(vs + 1, q);
                    } else {
                        tgt = TgtSlot::Val(self.value(2)?);
                    }
                } else {
                    tgt = TgtSlot::Val(self.value(2)?);
                }
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
        if rejected {
            return Ok(PredKeyRes::Skipped);
        }
        let mut final_ok = true;
        for idx in 0..pred.atoms.len() {
            match atom_states[idx] {
                Some(b) => final_ok &= b,
                None => match fast_atom_missing_ok(&pred.atoms[idx].op) {
                    Some(b) => final_ok &= b,
                    None => {
                        self.i = start_i;
                        return Ok(PredKeyRes::Fallback);
                    }
                },
            }
        }
        if !final_ok {
            return Ok(PredKeyRes::Skipped);
        }
        match tgt {
            TgtSlot::Missing => Ok(PredKeyRes::MatchedVal(J::Null)),
            TgtSlot::RawStr(a, b) => {
                scratch.clear();
                scratch.push_str(unsafe { std::str::from_utf8_unchecked(&s[a..b]) });
                Ok(PredKeyRes::MatchedStr)
            }
            TgtSlot::Val(v) => Ok(PredKeyRes::MatchedVal(v)),
        }
    }
    /// Zero-alloc streaming emitter for `to_entries[] | "\(.key)=\(.value)"` on top-level objects.
    /// Returns `Ok(Some(last_truthy))` when emitted directly into `out`, or `Ok(None)` after
    /// rewinding & truncating `out` on escaped/duplicate keys or >64 keys.
    #[inline(never)]
    pub(super) fn extract_to_entries_interp_raw(
        &mut self,
        parts: &[ToEntriesPart<'_>],
        raw: bool,
        join: bool,
        scratch: &mut String,
        out: &mut String,
    ) -> Result<Option<Option<bool>>, String> {
        if !self.valid_utf8 {
            return Ok(None);
        }
        let start_i = self.i;
        let out_mark = out.len();
        let s = self.s;
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(Some(None));
        }
        let mut seen_mask = 0u64;
        let mut raw_keys: [(usize, usize); 64] = [(0, 0); 64];
        let mut nkeys = 0usize;
        let mut val_buf = String::new();
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                out.truncate(out_mark);
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    out.truncate(out_mark);
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(None);
                }
                if b < 0x20 {
                    out.truncate(out_mark);
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            let kb = fast_key_bit(raw_key);
            if (seen_mask & kb) != 0 {
                for &(pks, pke) in &raw_keys[..nkeys] {
                    if pke - pks == raw_key.len() && &s[pks..pke] == raw_key {
                        out.truncate(out_mark);
                        self.i = start_i;
                        return Ok(None);
                    }
                }
            }
            if nkeys >= 64 {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(None);
            }
            seen_mask |= kb;
            raw_keys[nkeys] = (ks, j);
            nkeys += 1;
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                out.truncate(out_mark);
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let vs = self.i;
            let val_slice: Option<&str> = match s.get(vs).copied() {
                Some(b'"') => {
                    let mut q = vs + 1;
                    let mut plain = true;
                    while q < s.len() {
                        let b = s[q];
                        if b == b'"' {
                            break;
                        }
                        if b == b'\\' || b < 0x20 {
                            plain = false;
                            break;
                        }
                        q += 1;
                    }
                    if plain && q < s.len() {
                        self.i = q + 1;
                        Some(unsafe { std::str::from_utf8_unchecked(&s[vs + 1..q]) })
                    } else {
                        val_buf.clear();
                        match self.string() {
                            Ok(st) => {
                                val_buf.push_str(&st);
                                None
                            }
                            Err(e) => {
                                out.truncate(out_mark);
                                return Err(e);
                            }
                        }
                    }
                }
                Some(first @ (b'0'..=b'9' | b'-' | b't' | b'f' | b'n')) => {
                    if let Err(e) = self.skip_value(2) {
                        out.truncate(out_mark);
                        return Err(e);
                    }
                    let ve = self.i;
                    let sl = &s[vs..ve];
                    if matches!(first, b't' | b'f' | b'n')
                        || (sl.len() <= 15
                            && !sl.contains(&b'.')
                            && !sl.contains(&b'e')
                            && !sl.contains(&b'E')
                            && sl != b"-0")
                    {
                        Some(unsafe { std::str::from_utf8_unchecked(sl) })
                    } else {
                        self.i = vs;
                        let v = match self.value(2) {
                            Ok(v) => v,
                            Err(e) => {
                                out.truncate(out_mark);
                                return Err(e);
                            }
                        };
                        val_buf.clear();
                        dump(&mut val_buf, &v, None, 0, false);
                        None
                    }
                }
                _ => {
                    let v = match self.value(2) {
                        Ok(v) => v,
                        Err(e) => {
                            out.truncate(out_mark);
                            return Err(e);
                        }
                    };
                    val_buf.clear();
                    dump(&mut val_buf, &v, None, 0, false);
                    None
                }
            };
            let key_str = unsafe { std::str::from_utf8_unchecked(raw_key) };
            let vstr = val_slice.unwrap_or(val_buf.as_str());
            if raw {
                for p in parts {
                    match p {
                        ToEntriesPart::Lit(t) => out.push_str(t),
                        ToEntriesPart::Key => out.push_str(key_str),
                        ToEntriesPart::Val => out.push_str(vstr),
                    }
                }
            } else {
                scratch.clear();
                for p in parts {
                    match p {
                        ToEntriesPart::Lit(t) => scratch.push_str(t),
                        ToEntriesPart::Key => scratch.push_str(key_str),
                        ToEntriesPart::Val => scratch.push_str(vstr),
                    }
                }
                put_str(out, scratch);
            }
            if !join {
                out.push('\n');
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => {
                    out.truncate(out_mark);
                    return self.err("Unfinished JSON term at EOF");
                }
                _ => {
                    out.truncate(out_mark);
                    return self.err("Expected separator between values");
                }
            }
        }
        Ok(Some(Some(true)))
    }
    /// Zero-alloc raw compact `to_entries` emitter for top-level `{...}` JSON objects.
    /// Streams `[{"key":...,"value":...},...]` directly from validated raw slices when all keys
    /// are distinct and all values are already compact JSON (scalars or compact scalar arrays);
    /// rewinds and returns `Fallback` on duplicate keys or non-compact nested values.
    #[inline(never)]
    pub(super) fn extract_to_entries_compact(&mut self, out: &mut String) -> Result<PatchOutcome, String> {
        let start_i = self.i;
        let s = self.s;
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            out.push_str("[]");
            return Ok(PatchOutcome::Done);
        }
        let mut pairs: [(usize, usize, usize, usize); 32] = [(0, 0, 0, 0); 32];
        let mut npairs = 0usize;
        let is_plain_str = |s: &[u8], start: usize| -> Option<usize> {
            let mut q = start + 1;
            while q < s.len() {
                let b = s[q];
                if b == b'"' {
                    return Some(q + 1);
                }
                if b == b'\\' || b < 0x20 {
                    return None;
                }
                q += 1;
            }
            None
        };
        let is_compact_scalar = |p: &mut Parser<'_>| -> Result<Option<(usize, usize)>, String> {
            let vs = p.i;
            match p.s.get(vs).copied() {
                Some(b'"') => {
                    if let Some(ve) = is_plain_str(p.s, vs) {
                        p.i = ve;
                        Ok(Some((vs, ve)))
                    } else {
                        Ok(None)
                    }
                }
                Some(b't' | b'f' | b'n') => {
                    p.skip_value(2)?;
                    Ok(Some((vs, p.i)))
                }
                Some(b'0'..=b'9' | b'-') => {
                    p.skip_value(2)?;
                    let ve = p.i;
                    let sl = &p.s[vs..ve];
                    if sl.len() <= 15
                        && !sl.contains(&b'.')
                        && !sl.contains(&b'e')
                        && !sl.contains(&b'E')
                        && sl != b"-0"
                    {
                        Ok(Some((vs, ve)))
                    } else {
                        Ok(None)
                    }
                }
                _ => Ok(None),
            }
        };
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            if npairs >= 32 {
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            }
            let ks = self.i;
            let Some(ke) = is_plain_str(s, ks) else {
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            };
            self.i = ke;
            let kb = &s[ks..ke];
            for idx in 0..npairs {
                if &s[pairs[idx].0..pairs[idx].1] == kb {
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
            }
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let vs = self.i;
            let ve = if self.s.get(vs) == Some(&b'[') {
                self.i += 1;
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    self.i
                } else {
                    let mut ok_arr = true;
                    loop {
                        match is_compact_scalar(self)? {
                            Some(_) => {}
                            None => {
                                ok_arr = false;
                                break;
                            }
                        }
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            _ => {
                                ok_arr = false;
                                break;
                            }
                        }
                    }
                    if !ok_arr {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    self.i
                }
            } else {
                match is_compact_scalar(self)? {
                    Some((_, end)) => end,
                    None => {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
            };
            pairs[npairs] = (ks, ke, vs, ve);
            npairs += 1;
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
        out.push('[');
        for idx in 0..npairs {
            if idx > 0 {
                out.push(',');
            }
            let (ks, ke, vs, ve) = pairs[idx];
            out.push_str("{\"key\":");
            out.push_str(unsafe { std::str::from_utf8_unchecked(&s[ks..ke]) });
            out.push_str(",\"value\":");
            out.push_str(unsafe { std::str::from_utf8_unchecked(&s[vs..ve]) });
            out.push('}');
        }
        out.push(']');
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc raw-slice streaming emitter for compact `{k1: .f1, k2: .f2, ...}` projections
    /// (`FastProg::ObjProj(None, fields)` when `indent.is_none() && !sort_keys && valid_utf8`).
    /// Scans the top-level object once, capturing canonical slices for referenced fields and
    /// skipping all other values; rewinds and returns `Fallback` on escaped keys or non-canonical values.
    /// Evaluate a single `FastRawAtom` directly at `self.i` without allocating `J`.
    /// Returns `Ok(Some((matched, is_canon)))` on fast evaluation (advancing `self.i` past the
    /// value), `Ok(None)` if caller should rewind and fall back, or `Err(e)` on JSON syntax error.
    #[inline]
    fn eval_fast_atom(&mut self, atom: &FastRawAtom<'_>) -> Result<Option<(bool, bool)>, String> {
        let s = self.s;
        let Some(&c) = s.get(self.i) else { return Ok(None) };
        match (&atom.op, c) {
            (FastAtomOp::Eq(FastEqVal::Str(lit), neg), b'"') => {
                let st0 = self.i + 1;
                let mut k = st0;
                while k < s.len() {
                    let b = s[k];
                    if b == b'"' {
                        self.i = k + 1;
                        return Ok(Some(((&s[st0..k] == *lit) ^ *neg, true)));
                    }
                    if b == b'\\' || b == 0x7f || b < 0x20 {
                        return Ok(None);
                    }
                    k += 1;
                }
                self.err("Unfinished string at EOF")
            }
            (FastAtomOp::Eq(FastEqVal::Bool(eb), neg), b't')
                if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some(((*eb) ^ *neg, true)))
            }
            (FastAtomOp::Eq(FastEqVal::Bool(eb), neg), b'f')
                if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
            {
                self.i += 5;
                Ok(Some(((!*eb) ^ *neg, true)))
            }
            (FastAtomOp::Eq(FastEqVal::Null, neg), b'n')
                if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((!*neg, true)))
            }
            (FastAtomOp::Truthy(neg), b't')
                if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((!*neg, true)))
            }
            (FastAtomOp::Truthy(neg), b'f')
                if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
            {
                self.i += 5;
                Ok(Some((*neg, true)))
            }
            (FastAtomOp::Truthy(neg), b'n')
                if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((*neg, true)))
            }
            (FastAtomOp::NumCmp(_, rhs), b'-' | b'0'..=b'9')
            | (FastAtomOp::Eq(FastEqVal::Num(rhs), _), b'-' | b'0'..=b'9') => {
                let mut k = self.i;
                let is_neg = s[k] == b'-';
                if is_neg { k += 1; }
                let d0 = k;
                let mut acc = 0u64;
                while k < s.len() && s[k].is_ascii_digit() {
                    if k - d0 < 15 {
                        acc = acc * 10 + (s[k] - b'0') as u64;
                    }
                    k += 1;
                }
                let ndig = k - d0;
                if ndig > 0
                    && ndig <= 15
                    && !(ndig > 1 && s[d0] == b'0')
                    && !(is_neg && acc == 0)
                    && !matches!(s.get(k), Some(b'.' | b'e' | b'E'))
                    && self.is_token_end(k)
                {
                    self.i = k;
                    let vn = if is_neg { -(acc as f64) } else { acc as f64 };
                    let ok = match &atom.op {
                        FastAtomOp::NumCmp(c, _) => match *c {
                            0 => vn < *rhs,
                            1 => vn <= *rhs,
                            2 => vn > *rhs,
                            _ => vn >= *rhs,
                        },
                        FastAtomOp::Eq(FastEqVal::Num(_), neg) => (vn == *rhs) ^ *neg,
                        _ => unreachable!(),
                    };
                    Ok(Some((ok, true)))
                } else {
                    Ok(None)
                }
            }
            (FastAtomOp::NumCmp(c, _), b't')
                if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((*c <= 1, true)))
            }
            (FastAtomOp::NumCmp(c, _), b'f')
                if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
            {
                self.i += 5;
                Ok(Some((*c <= 1, true)))
            }
            (FastAtomOp::NumCmp(c, _), b'n')
                if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((*c <= 1, true)))
            }
            (FastAtomOp::StrPred(kind, lit), b'"') => {
                let st0 = self.i + 1;
                let mut k = st0;
                while k < s.len() {
                    let b = s[k];
                    if b == b'"' {
                        self.i = k + 1;
                        let raw_v = &s[st0..k];
                        let ok = match *kind {
                            0 => raw_v.starts_with(lit),
                            1 => raw_v.ends_with(lit),
                            _ => lit.is_empty() || memchr::memmem::find(raw_v, lit).is_some(),
                        };
                        return Ok(Some((ok, true)));
                    }
                    if b == b'\\' || b == 0x7f || b < 0x20 {
                        return Ok(None);
                    }
                    k += 1;
                }
                self.err("Unfinished string at EOF")
            }
            (FastAtomOp::LenCmp(c, rhs), b'[') => {
                self.i += 1;
                let pre0 = self.i;
                self.ws();
                let mut is_canon = self.i == pre0;
                let mut cnt = 0usize;
                if s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        let es = self.i;
                        if is_canon {
                            if !self.skip_canonical_value(3)? {
                                self.i = es;
                                self.skip_value(3)?;
                                is_canon = false;
                            }
                        } else {
                            self.skip_value(3)?;
                        }
                        cnt += 1;
                        let pre_ws = self.i;
                        self.ws();
                        if self.i != pre_ws {
                            is_canon = false;
                        }
                        match s.get(self.i) {
                            Some(b',') => {
                                self.i += 1;
                                let pre_ws2 = self.i;
                                self.ws();
                                if self.i != pre_ws2 {
                                    is_canon = false;
                                }
                            }
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            None => return self.err("Unfinished array at EOF"),
                            _ => return self.err("Expected separator between values"),
                        }
                    }
                }
                Ok(Some((cmp_len_op(*c, cnt as f64, *rhs), is_canon)))
            }
            (FastAtomOp::LenCmp(c, rhs), b'"') => {
                let st0 = self.i + 1;
                let mut k = st0;
                while k < s.len() {
                    let b = s[k];
                    if b == b'"' {
                        self.i = k + 1;
                        return Ok(Some((cmp_len_op(*c, (k - st0) as f64, *rhs), true)));
                    }
                    if b == b'\\' || b >= 0x7f || b < 0x20 {
                        return Ok(None);
                    }
                    k += 1;
                }
                self.err("Unfinished string at EOF")
            }
            (FastAtomOp::LenCmp(c, rhs), b'n')
                if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
            {
                self.i += 4;
                Ok(Some((cmp_len_op(*c, 0.0, *rhs), true)))
            }
            _ => Ok(None),
        }
    }
    /// Zero-alloc predicate-only raw scanner for `SlurpFast::SelectCount`
    /// (`map(select(pred)) | length` / `[.[] | select(pred)] | length`).
    /// Returns `Ok(Some(matched))` when evaluated raw, or `Ok(None)` after rewinding to fall back.
    #[inline(never)]
    pub(super) fn eval_raw_pred_only(&mut self, pred: &FastRawPred<'_>) -> Result<Option<bool>, String> {
        let start_i = self.i;
        let s = self.s;
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            if pred.has_str_pred() {
                self.i = start_i;
                return Ok(None);
            }
            self.i += 1;
            return Ok(Some(pred.missing_ok()));
        }
        let natoms = pred.atoms.len();
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' { break; }
                if b == b'\\' {
                    self.i = start_i;
                    return Ok(None);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            if let Some(ai) = pred.find_atom(raw_key) {
                match self.eval_fast_atom(&pred.atoms[ai])? {
                    Some((ok, _)) => atom_states[ai] = Some(ok),
                    None => {
                        self.i = start_i;
                        return Ok(None);
                    }
                }
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    let mut final_ok = true;
                    for idx in 0..natoms {
                        match atom_states[idx] {
                            Some(b) => final_ok &= b,
                            None => match fast_atom_missing_ok(&pred.atoms[idx].op) {
                                Some(b) => final_ok &= b,
                                None => {
                                    self.i = start_i;
                                    return Ok(None);
                                }
                            },
                        }
                    }
                    return Ok(Some(final_ok));
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    #[inline(never)]
    pub(super) fn extract_obj_proj_raw(
        &mut self,
        fields: &[(&str, FastObjVal<'_>)],
        plan: &ObjProjPlan<'_>,
        pred: Option<&FastRawPred<'_>>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        let uniq_keys = &plan.uniq_keys[..plan.nuniq];
        let key_mask = plan.key_mask;
        let start_i = self.i;
        let s = self.s;
        let mut slots: [Option<(usize, usize)>; 16] = [None; 16];
        let mut non_canon: [bool; 16] = [false; 16];
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
        } else {
            loop {
                self.ws();
                if s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let ks = self.i + 1;
                let mut j = ks;
                loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        break;
                    }
                    if b == b'\\' {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                }
                let raw_key = &s[ks..j];
                self.i = j + 1;
                self.ws();
                if s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                self.ws();
                let atom_idx = pred.and_then(|pr| pr.find_atom(raw_key));
                let proj_idx = if (key_mask & fast_key_bit(raw_key)) != 0 {
                    uniq_keys.iter().position(|&k| k == raw_key)
                } else {
                    None
                };
                if let Some(ai) = atom_idx {
                    let vs = self.i;
                    let pr = pred.unwrap();
                    match self.eval_fast_atom(&pr.atoms[ai])? {
                        Some((ok, is_canon)) => {
                            atom_states[ai] = Some(ok);
                            if let Some(ki) = proj_idx {
                                if is_canon {
                                    slots[ki] = Some((vs, self.i));
                                    non_canon[ki] = false;
                                } else {
                                    non_canon[ki] = true;
                                }
                            }
                        }
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    }
                } else if let Some(ki) = proj_idx {
                    let vs = self.i;
                    if self.skip_canonical_value(2)? {
                        slots[ki] = Some((vs, self.i));
                        non_canon[ki] = false;
                    } else {
                        self.i = vs;
                        self.skip_value(2)?;
                        non_canon[ki] = true;
                    }
                } else {
                    self.skip_value(2)?;
                }
                self.ws();
                match s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
        }
        if let Some(pr) = pred {
            let mut final_ok = true;
            for idx in 0..pr.atoms.len() {
                match atom_states[idx] {
                    Some(b) => final_ok &= b,
                    None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                        Some(b) => final_ok &= b,
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                }
            }
            if !final_ok {
                return Ok(PatchOutcome::Skipped);
            }
        }
        if non_canon[..plan.nuniq].iter().any(|&b| b) {
            self.i = start_i;
            return Ok(PatchOutcome::Fallback);
        }
        let out_mark = out.len();
        for (idx, (_, vf)) in fields.iter().enumerate() {
            out.push_str(&plan.prefixes[idx]);
            match vf {
                FastObjVal::Lit(j) => dump(out, j, None, 0, false),
                FastObjVal::Field(_) => match slots[plan.field_slot[idx] as usize] {
                    Some((a, b)) => {
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[a..b]) });
                    }
                    None => out.push_str("null"),
                },
                FastObjVal::FieldLen(_) => match slots[plan.field_slot[idx] as usize] {
                    Some((a, b)) => match raw_slice_len(&s[a..b]) {
                        Some(n) => push_i64_fast(out, n as i64),
                        None => {
                            out.truncate(out_mark);
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                    None => out.push('0'),
                },
                FastObjVal::FieldArrIdx(_, aidx) => match slots[plan.field_slot[idx] as usize] {
                    Some((a, b)) => match raw_slice_arr_idx(&s[a..b], *aidx) {
                        Some(Some((es, ee))) => {
                            out.push_str(unsafe { std::str::from_utf8_unchecked(&s[a + es..a + ee]) });
                        }
                        Some(None) => out.push_str("null"),
                        None => {
                            out.truncate(out_mark);
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                    None => out.push_str("null"),
                },
                FastObjVal::FieldArith(_, op, k, lhs_is_lit) => {
                    match slots[plan.field_slot[idx] as usize] {
                        Some((a, b)) => match raw_slice_num_arith(&s[a..b], op, *k, *lhs_is_lit) {
                            Some(res) => push_f64_json(out, res),
                            None => {
                                out.truncate(out_mark);
                                self.i = start_i;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                        None => {
                            out.truncate(out_mark);
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    }
                }
                FastObjVal::Identity => unreachable!(),
            }
        }
        out.push('}');
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc raw-slice streaming emitter for `-r` string interpolation
    /// (`FastProg::StrInterp(None|Some(pred), iparts)` when `o.raw && valid_utf8`).
    /// Rewinds and falls back on escaped keys, escaped string values, or non-canonical values.
    #[inline(never)]
    pub(super) fn extract_str_interp_raw(
        &mut self,
        iparts: &[FastInterpPart<'_>],
        plan: &StrInterpPlan<'_>,
        pred: Option<&FastRawPred<'_>>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        let uniq_keys = &plan.uniq_keys[..plan.nuniq];
        let key_mask = plan.key_mask;
        let start_i = self.i;
        let s = self.s;
        let mut slots: [Option<(usize, usize)>; 16] = [None; 16];
        let mut non_canon: [bool; 16] = [false; 16];
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
        } else {
            loop {
                self.ws();
                if s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let ks = self.i + 1;
                let mut j = ks;
                loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        break;
                    }
                    if b == b'\\' {
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                }
                let raw_key = &s[ks..j];
                self.i = j + 1;
                self.ws();
                if s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                self.ws();
                let atom_idx = pred.and_then(|pr| pr.find_atom(raw_key));
                let proj_idx = if (key_mask & fast_key_bit(raw_key)) != 0 {
                    uniq_keys.iter().position(|&k| k == raw_key)
                } else {
                    None
                };
                if let Some(ai) = atom_idx {
                    let vs = self.i;
                    let pr = pred.unwrap();
                    match self.eval_fast_atom(&pr.atoms[ai])? {
                        Some((ok, is_canon)) => {
                            atom_states[ai] = Some(ok);
                            if let Some(ki) = proj_idx {
                                if is_canon {
                                    slots[ki] = Some((vs, self.i));
                                    non_canon[ki] = false;
                                } else {
                                    non_canon[ki] = true;
                                }
                            }
                        }
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    }
                } else if let Some(ki) = proj_idx {
                    let vs = self.i;
                    if self.skip_canonical_value(2)? {
                        slots[ki] = Some((vs, self.i));
                        non_canon[ki] = false;
                    } else {
                        self.i = vs;
                        self.skip_value(2)?;
                        non_canon[ki] = true;
                    }
                } else {
                    self.skip_value(2)?;
                }
                self.ws();
                match s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
        }
        if let Some(pr) = pred {
            let mut final_ok = true;
            for idx in 0..pr.atoms.len() {
                match atom_states[idx] {
                    Some(b) => final_ok &= b,
                    None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                        Some(b) => final_ok &= b,
                        None => {
                            self.i = start_i;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                }
            }
            if !final_ok {
                return Ok(PatchOutcome::Skipped);
            }
        }
        if non_canon[..plan.nuniq].iter().any(|&b| b) {
            self.i = start_i;
            return Ok(PatchOutcome::Fallback);
        }
        for (pi, part) in iparts.iter().enumerate() {
            match part {
                FastInterpPart::Lit(lit) => out.push_str(lit),
                FastInterpPart::Field(_) => match slots[plan.part_slot[pi] as usize] {
                    None => out.push_str("null"),
                    Some((a, b)) => {
                        let sl = &s[a..b];
                        let emit = if sl.len() >= 2 && sl[0] == b'"' {
                            &sl[1..sl.len() - 1]
                        } else {
                            sl
                        };
                        out.push_str(unsafe { std::str::from_utf8_unchecked(emit) });
                    }
                },
            }
        }
        Ok(PatchOutcome::Done)
    }
    /// Zero-alloc raw-slice streaming patcher for compact `map_values(. op K)` / `map_values(K op .)`
    /// on numeric JSON objects (`indent.is_none() && !sort_keys && valid_utf8`).
    /// Rewinds and falls back on duplicate/escaped keys, >64 keys, non-numeric values, or division by zero.
    #[inline(never)]
    pub(super) fn patch_map_values_num_raw(
        &mut self,
        op: &str,
        k: f64,
        lhs_is_lit: bool,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        let start_i = self.i;
        let out_mark = out.len();
        let s = self.s;
        let k_int_opt = if k.fract() == 0.0
            && k.abs() < 9_007_199_254_740_992.0
            && !(k == 0.0 && k.is_sign_negative())
        {
            Some(k as i64)
        } else {
            None
        };
        self.i += 1; // skip '{'
        self.ws();
        if s.get(self.i) == Some(&b'}') {
            self.i += 1;
            out.push_str("{}");
            return Ok(PatchOutcome::Done);
        }
        out.push('{');
        let mut seen_keys: [(usize, usize); 64] = [(0, 0); 64];
        let mut nkeys = 0usize;
        let mut seen_mask = 0u64;
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                out.truncate(out_mark);
                return self.err("Object keys must be strings");
            }
            if nkeys >= 64 {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    out.truncate(out_mark);
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' || b == 0x7f {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                if b < 0x20 {
                    out.truncate(out_mark);
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            let kb = fast_key_bit(raw_key);
            if (seen_mask & kb) != 0 && seen_keys[..nkeys].iter().any(|&(a, b)| &s[a..b] == raw_key) {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            }
            seen_mask |= kb;
            seen_keys[nkeys] = (ks, j);
            self.ws();
            if s.get(self.i) != Some(&b':') {
                out.truncate(out_mark);
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let vs = self.i;
            let Some(&first) = s.get(vs) else {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            };
            if !matches!(first, b'-' | b'0'..=b'9') {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            }
            let mut p = vs;
            let is_neg = s[p] == b'-';
            if is_neg {
                p += 1;
            }
            let d0 = p;
            let mut acc = 0u64;
            while p < s.len() && s[p].is_ascii_digit() {
                if p - d0 < 15 {
                    acc = acc * 10 + (s[p] - b'0') as u64;
                }
                p += 1;
            }
            let ndig = p - d0;
            if ndig == 0 || (ndig > 1 && s[d0] == b'0') {
                out.truncate(out_mark);
                self.i = start_i;
                return Ok(PatchOutcome::Fallback);
            }
            if nkeys > 0 {
                out.push(',');
            }
            out.push_str(unsafe { std::str::from_utf8_unchecked(&s[ks - 1..j + 1]) });
            out.push(':');
            if ndig <= 15
                && !(is_neg && acc == 0)
                && !matches!(s.get(p), Some(b'.' | b'e' | b'E'))
                && self.is_token_end(p)
            {
                self.i = p;
                let vi = if is_neg { -(acc as i64) } else { acc as i64 };
                if op != "/" {
                    if let Some(ki) = k_int_opt {
                        let (a, b) = if lhs_is_lit { (ki, vi) } else { (vi, ki) };
                        let r128 = match op {
                            "+" => (a as i128) + (b as i128),
                            "-" => (a as i128) - (b as i128),
                            _ => (a as i128) * (b as i128),
                        };
                        if r128.unsigned_abs() < 9_007_199_254_740_992 {
                            if op == "*" && r128 == 0 && ((a == 0 && b < 0) || (b == 0 && a < 0)) {
                                out.push_str("-0");
                            } else {
                                push_i64_raw(out, r128 as i64);
                            }
                        } else {
                            let (af, bf) = (a as f64, b as f64);
                            let rf = match op {
                                "+" => af + bf,
                                "-" => af - bf,
                                _ => af * bf,
                            };
                            out.push_str(&fmt_num(rf));
                        }
                    } else {
                        let vf = vi as f64;
                        let (af, bf) = if lhs_is_lit { (k, vf) } else { (vf, k) };
                        let rf = match op {
                            "+" => af + bf,
                            "-" => af - bf,
                            _ => af * bf,
                        };
                        out.push_str(&fmt_num(rf));
                    }
                } else {
                    let vf = vi as f64;
                    let (af, bf) = if lhs_is_lit { (k, vf) } else { (vf, k) };
                    if bf == 0.0 {
                        out.truncate(out_mark);
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                    out.push_str(&fmt_num(af / bf));
                }
            } else {
                if s.get(p) == Some(&b'.') {
                    p += 1;
                    let f0 = p;
                    while p < s.len() && s[p].is_ascii_digit() {
                        p += 1;
                    }
                    if p == f0 {
                        out.truncate(out_mark);
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
                if matches!(s.get(p), Some(b'e' | b'E')) {
                    p += 1;
                    if matches!(s.get(p), Some(b'+' | b'-')) {
                        p += 1;
                    }
                    let e0 = p;
                    while p < s.len() && s[p].is_ascii_digit() {
                        p += 1;
                    }
                    if p == e0 {
                        out.truncate(out_mark);
                        self.i = start_i;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
                if !self.is_token_end(p) {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                let Ok(vf) = unsafe { std::str::from_utf8_unchecked(&s[vs..p]) }.parse::<f64>() else {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                };
                if !vf.is_finite() {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i = p;
                let (af, bf) = if lhs_is_lit { (k, vf) } else { (vf, k) };
                if op == "/" && bf == 0.0 {
                    out.truncate(out_mark);
                    self.i = start_i;
                    return Ok(PatchOutcome::Fallback);
                }
                let rf = match op {
                    "+" => af + bf,
                    "-" => af - bf,
                    "*" => af * bf,
                    _ => af / bf,
                };
                out.push_str(&fmt_num(rf));
            }
            nkeys += 1;
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    out.push('}');
                    return Ok(PatchOutcome::Done);
                }
                None => {
                    out.truncate(out_mark);
                    return self.err("Unfinished JSON term at EOF");
                }
                _ => {
                    out.truncate(out_mark);
                    return self.err("Expected separator between values");
                }
            }
        }
    }
    /// Streaming zero-alloc multi-field extraction for top-level `{...}` JSON objects
    /// (used by `FastProg::ObjProj`, `FastProg::SelectField`, `FastProg::StrInterp` in non-slurp
    /// NDJSON mode): skips all unreferenced keys/values with exact JSON syntax validation while
    /// reusing `self.alloc_obj()` and pre-interned `wanted` `Rc<str>` keys.
    #[inline(never)]
    pub(super) fn extract_top_fields(&mut self, wanted: &[Rc<str>]) -> Result<Rc<JObj>, String> {
        self.i += 1; // skip '{'
        self.ws();
        let mut rc = self.alloc_obj();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(rc);
        }
        let obj = Rc::get_mut(&mut rc).unwrap();
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let s = self.s;
            let start = self.i + 1;
            let mut j = start;
            let matched_key: Option<Rc<str>> = loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    self.i = j + 1;
                    let raw = &s[start..j];
                    break wanted.iter().find(|w| w.as_bytes() == raw).cloned();
                }
                if b == b'\\' {
                    let ks = self.string()?;
                    break wanted.iter().find(|w| w.as_bytes() == ks.as_bytes()).cloned();
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            };
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if let Some(k) = matched_key {
                let val = self.value(2)?;
                obj.insert(k, val);
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(rc);
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }

    /// Zero-allocation raw-slice streaming fast path for `select(pred) | .field` (`FastProg::SelectField`
    /// with `FastRawPred`): evaluates all predicate atoms and captures the canonical raw bytes of
    /// `target_key` without constructing any `JObj` or `J` values.
    /// Returns `Ok(Some(Some(truthy)))` when matched & emitted to `out`,
    /// `Ok(Some(None))` when filtered out (no output), or `Ok(None)` after rewinding to fall back.
    #[inline(never)]
    pub(super) fn extract_select_field_raw(
        &mut self,
        target_key: &[u8],
        pred: &FastRawPred<'_>,
        raw_out: bool,
        out: &mut String,
    ) -> Result<Option<Option<bool>>, String> {
        #[inline(always)]
        fn atom_missing_ok(op: &FastAtomOp<'_>) -> Option<bool> {
            fast_atom_missing_ok(op)
        }
        let obj_start = self.i;
        self.i += 1; // skip '{'
        self.ws();
        let s = self.s;
        if s.get(self.i) == Some(&b'}') {
            if pred.has_str_pred() {
                self.i = obj_start;
                return Ok(None);
            }
            self.i += 1;
            if pred.missing_ok() {
                out.push_str("null");
                return Ok(Some(Some(false)));
            }
            return Ok(Some(None));
        }
        let natoms = pred.atoms.len();
        let tbit = fast_key_bit(target_key);
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut target_span: Option<(usize, usize)> = None;
        let mut target_non_canon = false;
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    self.i = obj_start;
                    return Ok(None);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let atom_idx = pred.find_atom(raw_key);
            let is_target = (tbit & fast_key_bit(raw_key)) != 0 && raw_key == target_key;
            if let Some(ai) = atom_idx {
                let vs = self.i;
                let atom = &pred.atoms[ai];
                let Some((ok, is_canon)) = self.eval_fast_atom(atom)? else {
                    self.i = obj_start;
                    return Ok(None);
                };
                atom_states[ai] = Some(ok);
                if is_target {
                    if is_canon {
                        target_span = Some((vs, self.i));
                        target_non_canon = false;
                    } else {
                        target_non_canon = true;
                    }
                }
            } else if is_target {
                let vs = self.i;
                if self.skip_canonical_value(2)? {
                    target_span = Some((vs, self.i));
                    target_non_canon = false;
                } else {
                    self.i = vs;
                    self.skip_value(2)?;
                    target_non_canon = true;
                }
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    let mut final_ok = true;
                    for idx in 0..natoms {
                        match atom_states[idx] {
                            Some(b) => final_ok &= b,
                            None => match atom_missing_ok(&pred.atoms[idx].op) {
                                Some(b) => final_ok &= b,
                                None => {
                                    self.i = obj_start;
                                    return Ok(None);
                                }
                            },
                        }
                    }
                    if !final_ok {
                        return Ok(Some(None));
                    }
                    if target_non_canon {
                        self.i = obj_start;
                        return Ok(None);
                    }
                    match target_span {
                        None => {
                            out.push_str("null");
                            return Ok(Some(Some(false)));
                        }
                        Some((vs, ve)) => {
                            let slice = &s[vs..ve];
                            let truthy = slice != b"null" && slice != b"false";
                            let emit = if raw_out && slice.len() >= 2 && slice[0] == b'"' {
                                &slice[1..slice.len() - 1]
                            } else {
                                slice
                            };
                            out.push_str(unsafe { std::str::from_utf8_unchecked(emit) });
                            return Ok(Some(Some(truthy)));
                        }
                    }
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    /// Streaming zero-alloc early-reject extractor for `select(.key == lit) | ...` on top-level
    /// `{...}` NDJSON objects. Evaluates `eq` inline on raw bytes without allocating `JObj` or
    /// `Rc<str>` when the predicate fails, skipping all remaining fields (even `wanted` ones).
    /// Handles duplicate keys with exact last-wins semantics via a cold rewind guard.
    pub(super) fn extract_top_fields_eq(
        &mut self,
        wanted: &[Rc<str>],
        pred: &FastRawPred<'_>,
    ) -> Result<ExtractEqRes, String> {
        #[inline(always)]
        fn atom_missing_ok(op: &FastAtomOp<'_>) -> Option<bool> {
            fast_atom_missing_ok(op)
        }
        #[inline(always)]
        fn atom_val_ok(op: &FastAtomOp<'_>, val: &J) -> Option<bool> {
            match op {
                FastAtomOp::Eq(ev, neg) => {
                    let hit = match (ev, val) {
                        (FastEqVal::Str(lit), J::Str(st)) => st.as_bytes() == *lit,
                        (FastEqVal::Bool(eb), J::Bool(vb)) => eb == vb,
                        (FastEqVal::Null, J::Null) => true,
                        (FastEqVal::Num(en), J::Num(vn, _)) => en == vn,
                        _ => false,
                    };
                    Some(hit ^ *neg)
                }
                FastAtomOp::NumCmp(c, rhs) => Some(match val {
                    J::Num(vn, _) => match *c {
                        0 => *vn < *rhs,
                        1 => *vn <= *rhs,
                        2 => *vn > *rhs,
                        _ => *vn >= *rhs,
                    },
                    J::Null | J::Bool(_) => *c <= 1,
                    J::Str(_) | J::Arr(_) | J::Obj(_) => *c >= 2,
                }),
                FastAtomOp::Truthy(neg) => Some(val.truthy() ^ *neg),
                FastAtomOp::StrPred(kind, lit) => match val {
                    J::Str(st) => {
                        let sb = st.as_bytes();
                        Some(match *kind {
                            0 => sb.starts_with(lit),
                            1 => sb.ends_with(lit),
                            _ => lit.is_empty() || memchr::memmem::find(sb, lit).is_some(),
                        })
                    }
                    _ => None,
                },
                FastAtomOp::LenCmp(c, rhs) => match val {
                    J::Null => Some(cmp_len_op(*c, 0.0, *rhs)),
                    J::Arr(a) => Some(cmp_len_op(*c, a.len() as f64, *rhs)),
                    J::Obj(o) => Some(cmp_len_op(*c, o.len() as f64, *rhs)),
                    J::Str(s) => Some(cmp_len_op(*c, s.chars().count() as f64, *rhs)),
                    J::Num(n, _) => Some(cmp_len_op(*c, n.abs(), *rhs)),
                    J::Bool(_) => None,
                },
            }
        }
        let obj_start = self.i;
        self.i += 1; // skip '{'
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            if pred.has_str_pred() {
                self.i = obj_start;
                return self.extract_top_fields(wanted).map(ExtractEqRes::Fallback);
            }
            self.i += 1;
            let matched = pred.missing_ok();
            return Ok(if matched { ExtractEqRes::Matched(self.alloc_obj()) } else { ExtractEqRes::Skipped });
        }
        let natoms = pred.atoms.len();
        let mut rc: Option<Rc<JObj>> = None;
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut any_false = false;
        let mut skipped_wanted = false;
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let s = self.s;
            let start = self.i + 1;
            let mut j = start;
            let atom_idx: Option<usize>;
            let mut matched_key: Option<Rc<str>> = None;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    self.i = j + 1;
                    let raw = &s[start..j];
                    atom_idx = pred.find_atom(raw);
                    if !any_false {
                        matched_key = wanted.iter().find(|w| w.as_bytes() == raw).cloned();
                    } else if atom_idx.is_none() && !skipped_wanted && wanted.iter().any(|w| w.as_bytes() == raw) {
                        skipped_wanted = true;
                    }
                    break;
                }
                if b == b'\\' {
                    let ks = self.string()?;
                    let kb = ks.as_bytes();
                    atom_idx = pred.find_atom(kb);
                    if !any_false {
                        matched_key = wanted.iter().find(|w| w.as_bytes() == kb).cloned();
                    } else if atom_idx.is_none() && !skipped_wanted && wanted.iter().any(|w| w.as_bytes() == kb) {
                        skipped_wanted = true;
                    }
                    break;
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            if let Some(ai) = atom_idx {
                self.ws();
                let prev_false = atom_states[ai] == Some(false);
                let atom = &pred.atoms[ai];
                let mut inline_done: Option<(bool, Option<J>)> = None;
                let s = self.s;
                if let Some(&c) = s.get(self.i) {
                    match (&atom.op, c) {
                        (FastAtomOp::Eq(FastEqVal::Str(lit), neg), b'"') => {
                            let vs = self.i + 1;
                            let mut k = vs;
                            let mut clean = true;
                            while k < s.len() {
                                let b = s[k];
                                if b == b'"' {
                                    self.i = k + 1;
                                    let eq_hit = &s[vs..k] == *lit;
                                    let ok = eq_hit ^ *neg;
                                    let vopt = if ok && !any_false && matched_key.is_some() {
                                        let st = if self.valid_utf8 {
                                            unsafe { std::str::from_utf8_unchecked(&s[vs..k]) }
                                        } else {
                                            std::str::from_utf8(&s[vs..k]).unwrap_or("")
                                        };
                                        Some(J::Str(Rc::from(st)))
                                    } else {
                                        None
                                    };
                                    inline_done = Some((ok, vopt));
                                    clean = false;
                                    break;
                                }
                                if b == b'\\' || b < 0x20 {
                                    clean = false;
                                    break;
                                }
                                k += 1;
                            }
                            if clean {
                                return self.err("Unfinished string at EOF");
                            }
                        }
                        (FastAtomOp::Eq(FastEqVal::Bool(eb), neg), b't')
                            if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some(((*eb) ^ *neg, Some(J::Bool(true))));
                        }
                        (FastAtomOp::Eq(FastEqVal::Bool(eb), neg), b'f')
                            if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
                        {
                            self.i += 5;
                            inline_done = Some(((!*eb) ^ *neg, Some(J::Bool(false))));
                        }
                        (FastAtomOp::Eq(FastEqVal::Null, neg), b'n')
                            if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some((!*neg, Some(J::Null)));
                        }
                        (FastAtomOp::Truthy(neg), b't')
                            if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some((!*neg, Some(J::Bool(true))));
                        }
                        (FastAtomOp::Truthy(neg), b'f')
                            if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
                        {
                            self.i += 5;
                            inline_done = Some((*neg, Some(J::Bool(false))));
                        }
                        (FastAtomOp::Truthy(neg), b'n')
                            if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some((*neg, Some(J::Null)));
                        }
                        (FastAtomOp::NumCmp(_, rhs), b'-' | b'0'..=b'9')
                        | (FastAtomOp::Eq(FastEqVal::Num(rhs), _), b'-' | b'0'..=b'9') => {
                            let mut k = self.i;
                            let is_neg = s[k] == b'-';
                            if is_neg { k += 1; }
                            let d0 = k;
                            let mut acc = 0u64;
                            while k < s.len() && s[k].is_ascii_digit() {
                                if k - d0 < 15 {
                                    acc = acc * 10 + (s[k] - b'0') as u64;
                                }
                                k += 1;
                            }
                            let ndig = k - d0;
                            if ndig > 0
                                && ndig <= 15
                                && !(ndig > 1 && s[d0] == b'0')
                                && !(is_neg && acc == 0)
                                && !matches!(s.get(k), Some(b'.' | b'e' | b'E'))
                                && self.is_token_end(k)
                            {
                                self.i = k;
                                let vn = if is_neg { -(acc as f64) } else { acc as f64 };
                                let ok = match &atom.op {
                                    FastAtomOp::NumCmp(c, _) => match *c {
                                        0 => vn < *rhs,
                                        1 => vn <= *rhs,
                                        2 => vn > *rhs,
                                        _ => vn >= *rhs,
                                    },
                                    FastAtomOp::Eq(FastEqVal::Num(_), neg) => (vn == *rhs) ^ *neg,
                                    _ => unreachable!(),
                                };
                                let vopt = if ok && !any_false && matched_key.is_some() {
                                    Some(J::num(vn))
                                } else {
                                    None
                                };
                                inline_done = Some((ok, vopt));
                            }
                        }
                        (FastAtomOp::NumCmp(cmp_op, _), b't')
                            if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some((*cmp_op <= 1, Some(J::Bool(true))));
                        }
                        (FastAtomOp::NumCmp(cmp_op, _), b'f')
                            if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) =>
                        {
                            self.i += 5;
                            inline_done = Some((*cmp_op <= 1, Some(J::Bool(false))));
                        }
                        (FastAtomOp::NumCmp(cmp_op, _), b'n')
                            if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) =>
                        {
                            self.i += 4;
                            inline_done = Some((*cmp_op <= 1, Some(J::Null)));
                        }
                        (FastAtomOp::StrPred(kind, lit), b'"') => {
                            let vs = self.i + 1;
                            let mut k = vs;
                            let mut clean = true;
                            while k < s.len() {
                                let b = s[k];
                                if b == b'"' {
                                    self.i = k + 1;
                                    let raw_v = &s[vs..k];
                                    let ok = match *kind {
                                        0 => raw_v.starts_with(lit),
                                        1 => raw_v.ends_with(lit),
                                        _ => lit.is_empty() || memchr::memmem::find(raw_v, lit).is_some(),
                                    };
                                    let vopt = if ok && !any_false && matched_key.is_some() {
                                        let st = if self.valid_utf8 {
                                            unsafe { std::str::from_utf8_unchecked(raw_v) }
                                        } else {
                                            std::str::from_utf8(raw_v).unwrap_or("")
                                        };
                                        Some(J::Str(Rc::from(st)))
                                    } else {
                                        None
                                    };
                                    inline_done = Some((ok, vopt));
                                    clean = false;
                                    break;
                                }
                                if b == b'\\' || b < 0x20 {
                                    clean = false;
                                    break;
                                }
                                k += 1;
                            }
                            if clean {
                                return self.err("Unfinished string at EOF");
                            }
                        }
                        _ => {}
                    }
                }
                let (ok_atom, val_opt) = match inline_done {
                    Some((b, v)) => (b, v),
                    None => {
                        let val = self.value(2)?;
                        let Some(ok) = atom_val_ok(&atom.op, &val) else {
                            if let Some(old) = rc.take() {
                                self.recycle_obj(old);
                            }
                            self.i = obj_start;
                            return self.extract_top_fields(wanted).map(ExtractEqRes::Fallback);
                        };
                        (ok, Some(val))
                    }
                };
                atom_states[ai] = Some(ok_atom);
                if prev_false && ok_atom && skipped_wanted {
                    // Cold duplicate-key rewind: an earlier wanted key was skipped while an atom was false.
                    if let Some(old) = rc.take() {
                        self.recycle_obj(old);
                    }
                    self.i = obj_start;
                    return self.extract_top_fields(wanted).map(ExtractEqRes::Fallback);
                }
                any_false = (0..natoms).any(|idx| atom_states[idx] == Some(false));
                if !any_false {
                    if let Some(k) = matched_key {
                        let val = match val_opt {
                            Some(v) => v,
                            None => match &atom.op {
                                FastAtomOp::Eq(FastEqVal::Str(lit), _) => {
                                    J::Str(std::str::from_utf8(lit).unwrap_or("").into())
                                }
                                FastAtomOp::Eq(FastEqVal::Bool(b), _) => J::Bool(*b),
                                FastAtomOp::Eq(FastEqVal::Null, _) => J::Null,
                                FastAtomOp::Eq(FastEqVal::Num(n), _) => J::num(*n),
                                _ => {
                                    if let Some(old) = rc.take() {
                                        self.recycle_obj(old);
                                    }
                                    self.i = obj_start;
                                    return self.extract_top_fields(wanted).map(ExtractEqRes::Fallback);
                                }
                            },
                        };
                        let obj_rc = rc.get_or_insert_with(|| self.alloc_obj());
                        Rc::get_mut(obj_rc).unwrap().insert(k, val);
                    }
                }
            } else if let Some(k) = matched_key {
                let val = self.value(2)?;
                let obj_rc = rc.get_or_insert_with(|| self.alloc_obj());
                Rc::get_mut(obj_rc).unwrap().insert(k, val);
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    let mut final_ok = true;
                    for idx in 0..natoms {
                        match atom_states[idx] {
                            Some(b) => final_ok &= b,
                            None => match atom_missing_ok(&pred.atoms[idx].op) {
                                Some(b) => final_ok &= b,
                                None => {
                                    if let Some(old) = rc.take() {
                                        self.recycle_obj(old);
                                    }
                                    self.i = obj_start;
                                    return self.extract_top_fields(wanted).map(ExtractEqRes::Fallback);
                                }
                            },
                        }
                    }
                    if final_ok {
                        return Ok(ExtractEqRes::Matched(rc.unwrap_or_else(|| self.alloc_obj())));
                    } else {
                        if let Some(old) = rc {
                            self.recycle_obj(old);
                        }
                        return Ok(ExtractEqRes::Skipped);
                    }
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }
    /// Zero-allocation raw-slice length extraction for `.field | length` (`FastProg::FieldLen`):
    /// skips all other keys and counts array elements / string chars / object keys / null (0)
    /// directly on the input slice without constructing any `J` values.
    /// Returns `Ok(Some(len))` on fast path, or `Ok(None)` after rewinding to fall back.
    #[inline(never)]
    pub(super) fn extract_field_len_raw(&mut self, target_key: &[u8]) -> Result<Option<usize>, String> {
        let obj_start = self.i;
        self.i += 1; // skip '{'
        self.ws();
        let s = self.s;
        if s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(Some(0));
        }
        let tbit = fast_key_bit(target_key);
        let mut found_len: Option<usize> = None;
        let mut need_fallback = false;
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' {
                    self.i = obj_start;
                    return Ok(None);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let raw_key = &s[ks..j];
            self.i = j + 1;
            self.ws();
            if s.get(self.i) != Some(&b':') {
                return self.err("Objects must consist of key:value pairs");
            }
            self.i += 1;
            self.ws();
            let is_target = (tbit & fast_key_bit(raw_key)) != 0 && raw_key == target_key;
            if is_target {
                match s.get(self.i) {
                    Some(b'[') => {
                        self.i += 1;
                        self.ws();
                        let mut cnt = 0usize;
                        if s.get(self.i) == Some(&b']') {
                            self.i += 1;
                        } else {
                            loop {
                                self.skip_value(3)?;
                                cnt += 1;
                                self.ws();
                                match s.get(self.i) {
                                    Some(b',') => {
                                        self.i += 1;
                                        self.ws();
                                    }
                                    Some(b']') => {
                                        self.i += 1;
                                        break;
                                    }
                                    None => return self.err("Unfinished JSON term at EOF"),
                                    _ => return self.err("Expected separator between values"),
                                }
                            }
                        }
                        found_len = Some(cnt);
                        need_fallback = false;
                    }
                    Some(b'"') => {
                        let vs = self.i + 1;
                        let mut k = vs;
                        let mut ascii_only = true;
                        let mut has_esc = false;
                        loop {
                            if k >= s.len() {
                                return self.err("Unfinished string at EOF");
                            }
                            let b = s[k];
                            if b == b'"' {
                                break;
                            }
                            if b == b'\\' {
                                has_esc = true;
                                break;
                            }
                            if b < 0x20 {
                                return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                            }
                            if b >= 0x80 {
                                ascii_only = false;
                            }
                            k += 1;
                        }
                        if has_esc {
                            self.skip_value(2)?;
                            need_fallback = true;
                        } else {
                            self.i = k + 1;
                            let sl = &s[vs..k];
                            let clen = if ascii_only {
                                sl.len()
                            } else if self.valid_utf8 {
                                unsafe { std::str::from_utf8_unchecked(sl) }.chars().count()
                            } else {
                                std::str::from_utf8(sl).map_or(sl.len(), |st| st.chars().count())
                            };
                            found_len = Some(clen);
                            need_fallback = false;
                        }
                    }
                    Some(b'n') if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) => {
                        self.i += 4;
                        found_len = Some(0);
                        need_fallback = false;
                    }
                    _ => {
                        self.skip_value(2)?;
                        need_fallback = true;
                    }
                }
            } else {
                self.skip_value(2)?;
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    if need_fallback {
                        self.i = obj_start;
                        return Ok(None);
                    }
                    return Ok(Some(found_len.unwrap_or(0)));
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
    }

    /// Validate and skip a JSON value if and only if its raw bytes are already
    /// 100% byte-identical to compact `jq -c` (`dump(..., indent=None)`) output.
    /// Does NOT skip leading whitespace (caller calls `self.ws()` at top level).
    /// Returns `Ok(true)` when canonical (advancing `self.i`), `Ok(false)` when
    /// valid-or-invalid non-canonical input should fall back to `self.value()`.
    fn skip_canonical_value(&mut self, depth: usize) -> Result<bool, String> {
        let s = self.s;
        let Some(&c) = s.get(self.i) else { return Ok(false) };
        match c {
            b'"' => {
                let mut j = self.i + 1;
                while j < s.len() {
                    let b = s[j];
                    if b == b'"' {
                        self.i = j + 1;
                        return Ok(true);
                    }
                    if b == b'\\' || b == 0x7f || b < 0x20 {
                        return Ok(false);
                    }
                    j += 1;
                }
                Ok(false)
            }
            b't' if s[self.i..].starts_with(b"true") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(true)
            }
            b'f' if s[self.i..].starts_with(b"false") && self.is_token_end(self.i + 5) => {
                self.i += 5;
                Ok(true)
            }
            b'n' if s[self.i..].starts_with(b"null") && self.is_token_end(self.i + 4) => {
                self.i += 4;
                Ok(true)
            }
            b'-' | b'0'..=b'9' => {
                let mut i = self.i;
                if s[i] == b'-' {
                    i += 1;
                }
                let d0 = i;
                while i < s.len() && s[i].is_ascii_digit() {
                    i += 1;
                }
                let ndig = i - d0;
                if ndig == 0 || (ndig > 1 && s[d0] == b'0') {
                    return Ok(false);
                }
                if s.get(i) == Some(&b'.') {
                    i += 1;
                    let f0 = i;
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                    let fdig = i - f0;
                    if fdig == 0
                        || matches!(s.get(i), Some(b'e' | b'E'))
                        || !self.is_token_end(i)
                        || s[i - 1] == b'0'
                        || ndig + fdig > 14
                    {
                        return Ok(false);
                    }
                    if ndig == 1 && s[d0] == b'0' {
                        // `fmt_num` switches to scientific notation at `decpt <= -4` (e.g. `0.00005` -> `5e-05`).
                        let mut lz = 0usize;
                        while lz < fdig && s[f0 + lz] == b'0' {
                            lz += 1;
                        }
                        if lz > 3 {
                            return Ok(false);
                        }
                    }
                    self.i = i;
                    Ok(true)
                } else if matches!(s.get(i), Some(b'e' | b'E')) || !self.is_token_end(i) || ndig > 15 {
                    Ok(false)
                } else {
                    self.i = i;
                    Ok(true)
                }
            }
            b'[' => {
                if depth >= MAX_PARSE_DEPTH {
                    return Ok(false);
                }
                self.i += 1;
                if s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(true);
                }
                loop {
                    if !self.skip_canonical_value(depth + 1)? {
                        return Ok(false);
                    }
                    match s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(true);
                        }
                        _ => return Ok(false),
                    }
                }
            }
            b'{' => {
                if depth >= MAX_PARSE_DEPTH {
                    return Ok(false);
                }
                if s.get(self.i + 1) == Some(&b'}') {
                    self.i += 2;
                    return Ok(true);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
    /// Evaluate a `FastRawAtom` directly against an already-parsed `J` value.
    #[inline]
    fn eval_fast_atom_val(atom: &FastRawAtom<'_>, val: &J) -> Option<bool> {
        match &atom.op {
            FastAtomOp::Truthy(neg) => Some(val.truthy() ^ *neg),
            FastAtomOp::Eq(ev, neg) => {
                let eq = match (ev, val) {
                    (FastEqVal::Str(sb), J::Str(s)) => s.as_bytes() == *sb,
                    (FastEqVal::Bool(b), J::Bool(vb)) => *vb == *b,
                    (FastEqVal::Null, J::Null) => true,
                    (FastEqVal::Num(n), J::Num(vn, _)) => *vn == *n,
                    _ => false,
                };
                Some(eq ^ *neg)
            }
            FastAtomOp::NumCmp(c, rhs) => {
                let ord = cmp(val, &J::num(*rhs));
                Some(match *c {
                    0 => ord == std::cmp::Ordering::Less,
                    1 => ord != std::cmp::Ordering::Greater,
                    2 => ord == std::cmp::Ordering::Greater,
                    _ => ord != std::cmp::Ordering::Less,
                })
            }
            FastAtomOp::StrPred(kind, lit) => match val {
                J::Str(s) => {
                    let sb = s.as_bytes();
                    Some(match *kind {
                        0 => sb.starts_with(lit),
                        1 => sb.ends_with(lit),
                        _ => lit.is_empty() || memchr::memmem::find(sb, lit).is_some(),
                    })
                }
                _ => None,
            },
            FastAtomOp::LenCmp(c, rhs) => match val {
                J::Null => Some(cmp_len_op(*c, 0.0, *rhs)),
                J::Arr(a) => Some(cmp_len_op(*c, a.len() as f64, *rhs)),
                J::Obj(o) => Some(cmp_len_op(*c, o.len() as f64, *rhs)),
                J::Str(s) => Some(cmp_len_op(*c, s.chars().count() as f64, *rhs)),
                J::Num(n, _) => Some(cmp_len_op(*c, n.abs(), *rhs)),
                J::Bool(_) => None,
            },
        }
    }
    /// Streaming zero-alloc compact object patcher for `FastProg::UpdateChain` under `jq -c`
    /// (`indent == None && !sort_keys`), with optional inline `select(pred)` filtering.
    /// Untouched canonical fields are copied straight from raw JSON slices into `out`,
    /// parsing only keys referenced by `steps` (and any non-canonical field).
    /// Escaped keys or duplicate keys transparently rewind and return `PatchOutcome::Fallback`.
    #[inline(never)]
    pub(super) fn patch_top_object(
        &mut self,
        touched: &[&[u8]],
        touched_mask: u64,
        steps: &[FastUpdateStep<'_>],
        pred: Option<&FastRawPred<'_>>,
        slots: &mut Vec<PatchSlot>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        #[inline(always)]
        fn key_bit(b: &[u8]) -> u64 {
            let len = b.len();
            let f = b.first().copied().unwrap_or(0) as usize;
            let l = b.last().copied().unwrap_or(0) as usize;
            1u64 << ((len ^ (f << 2) ^ (l << 4)) & 63)
        }
        let obj_start = self.i;
        slots.clear();
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        let single_arr_case: Option<(&[u8], bool)> = if steps.len() == 1 {
            match steps[0].rhs {
                FastUpdateRhs::ArrMap(MapScalarOp::AsciiUpcase) => Some((steps[0].key.as_bytes(), true)),
                FastUpdateRhs::ArrMap(MapScalarOp::AsciiDowncase) => Some((steps[0].key.as_bytes(), false)),
                _ => None,
            }
        } else {
            None
        };
        self.i += 1; // skip '{'
        self.ws();
        let s = self.s;
        if s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
        } else {
            let mut seen_mask = 0u64;
            loop {
                self.ws();
                if s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let ks = self.i + 1;
                let mut j = ks;
                loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        break;
                    }
                    if b == b'\\' || b == 0x7f {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                }
                let ke = j;
                self.i = j + 1;
                let raw_key = &s[ks..ke];
                let rlen = raw_key.len();
                let kb = key_bit(raw_key);
                let atom_idx = pred.and_then(|pr| pr.find_atom(raw_key));
                if let Some(ai) = atom_idx {
                    if atom_states[ai].is_some() {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
                if !rejected {
                    // Guard against duplicate keys using 64-bit Bloom filter (0 inner-loop iterations on miss).
                    if (seen_mask & kb) != 0 {
                        for prev in slots.iter() {
                            let (pks, pke) = match prev {
                                PatchSlot::Raw { ks, ke, .. }
                                | PatchSlot::RawArrCase { ks, ke, .. }
                                | PatchSlot::Parsed { ks, ke, .. } => (*ks, *ke),
                            };
                            if pke - pks == rlen && &s[pks..pke] == raw_key {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                    }
                    seen_mask |= kb;
                }
                self.ws();
                if s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                self.ws();
                if rejected {
                    self.skip_value(2)?;
                } else {
                    let is_touched = (touched_mask & kb) != 0
                        && touched.iter().any(|tk| tk.len() == rlen && *tk == raw_key);
                    if let Some(ai) = atom_idx {
                        let pr = pred.unwrap();
                        if is_touched {
                            let val = self.value(2)?;
                            match Self::eval_fast_atom_val(&pr.atoms[ai], &val) {
                                Some(ok) => {
                                    atom_states[ai] = Some(ok);
                                    if ok {
                                        slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                                    } else {
                                        rejected = true;
                                    }
                                }
                                None => {
                                    self.i = obj_start;
                                    return Ok(PatchOutcome::Fallback);
                                }
                            }
                        } else {
                            let vs = self.i;
                            match self.eval_fast_atom(&pr.atoms[ai])? {
                                Some((ok, is_canon)) => {
                                    atom_states[ai] = Some(ok);
                                    if !ok {
                                        rejected = true;
                                    } else if is_canon {
                                        let ve = self.i;
                                        slots.push(PatchSlot::Raw { ks, ke, vs, ve });
                                    } else {
                                        self.i = vs;
                                        let val = self.value(2)?;
                                        slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                                    }
                                }
                                None => {
                                    self.i = obj_start;
                                    return Ok(PatchOutcome::Fallback);
                                }
                            }
                        }
                    } else if is_touched {
                        let mut pushed_raw_case = false;
                        if let Some((ckey, up)) = single_arr_case {
                            if ckey.len() == rlen && ckey == raw_key && s.get(self.i) == Some(&b'[') {
                                let vs = self.i;
                                let mut p = vs + 1;
                                let mut ok_arr = false;
                                if s.get(p) == Some(&b']') {
                                    p += 1;
                                    ok_arr = true;
                                } else {
                                    loop {
                                        if s.get(p) != Some(&b'"') {
                                            break;
                                        }
                                        p += 1;
                                        let mut closed = false;
                                        while p < s.len() {
                                            let b = s[p];
                                            if b == b'"' {
                                                p += 1;
                                                closed = true;
                                                break;
                                            }
                                            if b == b'\\' || b == 0x7f || b < 0x20 {
                                                break;
                                            }
                                            p += 1;
                                        }
                                        if !closed {
                                            break;
                                        }
                                        match s.get(p) {
                                            Some(b',') => p += 1,
                                            Some(b']') => {
                                                p += 1;
                                                ok_arr = true;
                                                break;
                                            }
                                            _ => break,
                                        }
                                    }
                                }
                                if ok_arr {
                                    self.i = p;
                                    slots.push(PatchSlot::RawArrCase { ks, ke, vs, ve: p, up });
                                    pushed_raw_case = true;
                                }
                            }
                        }
                        if !pushed_raw_case {
                            let val = self.value(2)?;
                            slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                        }
                    } else {
                        let vs = self.i;
                        if self.skip_canonical_value(2)? {
                            let ve = self.i;
                            slots.push(PatchSlot::Raw { ks, ke, vs, ve });
                        } else {
                            self.i = vs;
                            let val = self.value(2)?;
                            slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                        }
                    }
                }
                self.ws();
                match s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
            if let Some(pr) = pred {
                if rejected {
                    return Ok(PatchOutcome::Skipped);
                }
                let mut final_ok = true;
                for idx in 0..pr.atoms.len() {
                    match atom_states[idx] {
                        Some(b) => final_ok &= b,
                        None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                            Some(b) => final_ok &= b,
                            None => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                    }
                }
                if !final_ok {
                    return Ok(PatchOutcome::Skipped);
                }
            }
        }
        // Apply update steps in order (all referenced keys are guaranteed Parsed if present).
        let find_slot = |slots: &[PatchSlot], key: &[u8]| -> Option<usize> {
            let klen = key.len();
            for (idx, sl) in slots.iter().enumerate() {
                match sl {
                    PatchSlot::Parsed { owned_key: Some(ok), .. } => {
                        if ok.len() == klen && ok.as_bytes() == key {
                            return Some(idx);
                        }
                    }
                    PatchSlot::Parsed { ks, ke, owned_key: None, .. }
                    | PatchSlot::Raw { ks, ke, .. }
                    | PatchSlot::RawArrCase { ks, ke, .. } => {
                        if ke - ks == klen && &s[*ks..*ke] == key {
                            return Some(idx);
                        }
                    }
                }
            }
            None
        };
        for step in steps {
            if let FastUpdateRhs::ArrMap(mop) = step.rhs {
                match find_slot(slots, step.key.as_bytes()) {
                    Some(idx) => match &mut slots[idx] {
                        PatchSlot::RawArrCase { .. } => {}
                        PatchSlot::Parsed { val: cur, .. } => {
                            if !apply_arr_map_in_place(cur, mop) {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                        PatchSlot::Raw { .. } => {
                            self.i = obj_start;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                    None => {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                }
                continue;
            }
            if let FastUpdateRhs::StrTransform(sop) = step.rhs {
                match find_slot(slots, step.key.as_bytes()) {
                    Some(idx) => {
                        if let PatchSlot::Parsed { val: cur, .. } = &mut slots[idx] {
                            match apply_str_update(cur, sop) {
                                Ok(nv) => *cur = nv,
                                Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                            }
                        }
                    }
                    None => match apply_str_update(&J::Null, sop) {
                        Ok(nv) => {
                            slots.push(PatchSlot::Parsed {
                                ks: 0,
                                ke: 0,
                                owned_key: Some(Rc::clone(step.key)),
                                val: nv,
                            });
                        }
                        Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                    },
                }
                continue;
            }
            let rhs_val = match step.rhs {
                FastUpdateRhs::Lit(j) => j.clone(),
                FastUpdateRhs::Field(rk) => match find_slot(slots, rk.as_bytes()) {
                    Some(idx) => match &slots[idx] {
                        PatchSlot::Parsed { val, .. } => val.clone(),
                        PatchSlot::Raw { .. } | PatchSlot::RawArrCase { .. } => J::Null,
                    },
                    None => J::Null,
                },
                FastUpdateRhs::FieldLen(rk) => match find_slot(slots, rk.as_bytes()) {
                    Some(idx) => match &slots[idx] {
                        PatchSlot::Parsed { val, .. } => match length(val) {
                            Ok(v) => v,
                            Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                        },
                        PatchSlot::Raw { vs, ve, .. } => match raw_slice_len(&s[*vs..*ve]) {
                            Some(n) => J::num(n as f64),
                            None => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                        PatchSlot::RawArrCase { .. } => unreachable!(),
                    },
                    None => J::num(0.0),
                },
                FastUpdateRhs::FieldArrIdx(rk, aidx) => match find_slot(slots, rk.as_bytes()) {
                    Some(idx) => match &slots[idx] {
                        PatchSlot::Parsed { val, .. } => match val {
                            J::Null => J::Null,
                            J::Arr(a) => {
                                let pos = if aidx < 0 { a.len() as i64 + aidx } else { aidx };
                                if pos >= 0 && (pos as usize) < a.len() {
                                    a[pos as usize].clone()
                                } else {
                                    J::Null
                                }
                            }
                            _ => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                        PatchSlot::Raw { vs, ve, .. } => match raw_slice_arr_idx(&s[*vs..*ve], aidx) {
                            Some(Some((es, ee))) => {
                                let elem = &s[*vs + es..*vs + ee];
                                if let Some(v) = parse_raw_scalar(elem) {
                                    v
                                } else {
                                    let mut ep = Parser::new(elem);
                                    match ep.value(0) {
                                        Ok(v) => v,
                                        Err(_) => {
                                            self.i = obj_start;
                                            return Ok(PatchOutcome::Fallback);
                                        }
                                    }
                                }
                            }
                            Some(None) => J::Null,
                            None => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        },
                        PatchSlot::RawArrCase { .. } => unreachable!(),
                    },
                    None => J::Null,
                },
                FastUpdateRhs::FieldArith(rk, op, k, lhs_is_lit) => {
                    match find_slot(slots, rk.as_bytes()) {
                        Some(idx) => match &slots[idx] {
                            PatchSlot::Parsed { val, .. } => {
                                let kv = J::num(k);
                                let res = if lhs_is_lit {
                                    arith(op, &kv, val)
                                } else {
                                    arith(op, val, &kv)
                                };
                                match res {
                                    Ok(v) => v,
                                    Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                                }
                            }
                            PatchSlot::Raw { vs, ve, .. } => {
                                match raw_slice_num_arith(&s[*vs..*ve], op, k, lhs_is_lit) {
                                    Some(res) => J::num(res),
                                    None => {
                                        self.i = obj_start;
                                        return Ok(PatchOutcome::Fallback);
                                    }
                                }
                            }
                            PatchSlot::RawArrCase { .. } => unreachable!(),
                        },
                        None => {
                            let kv = J::num(k);
                            let res = if lhs_is_lit {
                                arith(op, &kv, &J::Null)
                            } else {
                                arith(op, &J::Null, &kv)
                            };
                            match res {
                                Ok(v) => v,
                                Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                            }
                        }
                    }
                }
                FastUpdateRhs::StrTransform(_) | FastUpdateRhs::ArrMap(_) => unreachable!(),
            };
            match find_slot(slots, step.key.as_bytes()) {
                Some(idx) => {
                    if let PatchSlot::Parsed { val: cur, .. } = &mut slots[idx] {
                        match step.op {
                            "=" => *cur = rhs_val,
                            "//=" => {
                                if !cur.truthy() {
                                    *cur = rhs_val;
                                }
                            }
                            _ => match arith(&step.op[..step.op.len() - 1], cur, &rhs_val) {
                                Ok(nv) => *cur = nv,
                                Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                            },
                        }
                    }
                }
                None => {
                    let nv = match step.op {
                        "=" | "//=" => rhs_val,
                        _ => match arith(&step.op[..step.op.len() - 1], &J::Null, &rhs_val) {
                            Ok(nv) => nv,
                            Err(e) => return Ok(PatchOutcome::RuntimeErr(e)),
                        },
                    };
                    slots.push(PatchSlot::Parsed {
                        ks: 0,
                        ke: 0,
                        owned_key: Some(Rc::clone(step.key)),
                        val: nv,
                    });
                }
            }
        }
        // Emit compact JSON directly into `out`, coalescing runs of contiguous Raw fields into one memcpy.
        // Soundness of `from_utf8_unchecked`: caller verified `self.valid_utf8 == true`,
        // and `ks - 1`, `ks`, `ke`, `vs`, `ve` all land on ASCII boundaries.
        out.push('{');
        let nslots = slots.len();
        let mut idx = 0usize;
        while idx < nslots {
            if idx > 0 {
                out.push(',');
            }
            match &slots[idx] {
                PatchSlot::Raw { ks, ke, vs, ve } => {
                    if *vs == *ke + 2 && s[*ke + 1] == b':' {
                        let run_start = *ks - 1;
                        let mut run_end = *ve;
                        while idx + 1 < nslots {
                            if let PatchSlot::Raw { ks: nks, ke: nke, vs: nvs, ve: nve } = &slots[idx + 1] {
                                if *nks == run_end + 2
                                    && s[run_end] == b','
                                    && *nvs == *nke + 2
                                    && s[*nke + 1] == b':'
                                {
                                    run_end = *nve;
                                    idx += 1;
                                    continue;
                                }
                            }
                            break;
                        }
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[run_start..run_end]) });
                    } else {
                        out.push('"');
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*ks..*ke]) });
                        out.push_str("\":");
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*vs..*ve]) });
                    }
                }
                PatchSlot::RawArrCase { ks, ke, vs, ve, up } => {
                    out.push('"');
                    out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*ks..*ke]) });
                    out.push_str("\":");
                    let mark = out.len();
                    out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*vs..*ve]) });
                    let dst = unsafe { &mut out.as_bytes_mut()[mark..] };
                    if *up {
                        dst.make_ascii_uppercase();
                    } else {
                        dst.make_ascii_lowercase();
                    }
                }
                PatchSlot::Parsed { ks, ke, owned_key, val } => {
                    if let Some(ok) = owned_key {
                        put_str(out, ok);
                        out.push(':');
                    } else {
                        out.push('"');
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*ks..*ke]) });
                        out.push_str("\":");
                    }
                    dump(out, val, None, 1, false);
                }
            }
            idx += 1;
        }
        out.push('}');
        Ok(PatchOutcome::Done)
    }
    /// Streaming top-level key extraction (`keys`, `keys_unsorted`, `length`) skipping all field
    /// values via `skip_value` with zero `J` value allocations. Reuses `raw_spans` on the common
    /// unescaped-key path to eliminate per-record `Vec` allocations.
    #[inline(never)]
    pub(super) fn extract_top_keys_compact(
        &mut self,
        sorted: bool,
        count_only: bool,
        compact_out: Option<&mut String>,
        raw_spans: &mut Vec<(usize, usize)>,
    ) -> Result<Option<J>, String> {
        #[inline(always)]
        fn key_bit(b: &[u8]) -> u64 {
            let len = b.len();
            let f = b.first().copied().unwrap_or(0) as usize;
            let l = b.last().copied().unwrap_or(0) as usize;
            1u64 << ((len ^ (f << 2) ^ (l << 4)) & 63)
        }
        let obj_start = self.i;
        self.i += 1; // skip '{'
        self.ws();
        let s = self.s;
        if self.valid_utf8 {
            raw_spans.clear();
            let mut hit_escape = false;
            if s.get(self.i) == Some(&b'}') {
                self.i += 1;
            } else {
                let mut seen_mask = 0u64;
                loop {
                    self.ws();
                    if s.get(self.i) != Some(&b'"') {
                        return self.err("Object keys must be strings");
                    }
                    let ks = self.i + 1;
                    let mut j = ks;
                    loop {
                        if j >= s.len() {
                            return self.err("Unfinished string at EOF");
                        }
                        let b = s[j];
                        if b == b'"' {
                            break;
                        }
                        if b == b'\\' {
                            hit_escape = true;
                            break;
                        }
                        if b < 0x20 {
                            return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                        }
                        j += 1;
                    }
                    if hit_escape {
                        break;
                    }
                    self.i = j + 1;
                    let kb_bytes = &s[ks..j];
                    let kb = key_bit(kb_bytes);
                    let mut dup = false;
                    if (seen_mask & kb) != 0 {
                        if raw_spans.iter().any(|&(a, b)| &s[a..b] == kb_bytes) {
                            dup = true;
                        }
                    }
                    if !dup {
                        seen_mask |= kb;
                        raw_spans.push((ks, j));
                    }
                    self.ws();
                    if s.get(self.i) != Some(&b':') {
                        return self.err("Objects must consist of key:value pairs");
                    }
                    self.i += 1;
                    self.skip_value(2)?;
                    self.ws();
                    match s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            break;
                        }
                        None => return self.err("Unfinished JSON term at EOF"),
                        _ => return self.err("Expected separator between values"),
                    }
                }
            }
            if !hit_escape {
                if count_only {
                    return Ok(Some(J::num(raw_spans.len() as f64)));
                }
                if sorted {
                    raw_spans.sort_unstable_by(|a, b| s[a.0..a.1].cmp(&s[b.0..b.1]));
                }
                if let Some(out) = compact_out {
                    out.push('[');
                    for (idx, &(a, b)) in raw_spans.iter().enumerate() {
                        if idx > 0 {
                            out.push(',');
                        }
                        // `s[a - 1]` and `s[b]` are both `b'"'`, and `s[a..b]` has no `< 0x20`, `"`, or `\`.
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[a - 1..b + 1]) });
                    }
                    out.push(']');
                    return Ok(None);
                } else {
                    let arr: Vec<J> = raw_spans
                        .iter()
                        .map(|&(a, b)| J::Str(Rc::from(unsafe { std::str::from_utf8_unchecked(&s[a..b]) })))
                        .collect();
                    return Ok(Some(J::Arr(Rc::new(arr))));
                }
            }
            self.i = obj_start + 1;
            self.ws();
        }
        enum KeySlice {
            Raw(usize, usize),
            Owned(String),
        }
        impl KeySlice {
            #[inline]
            fn as_str<'a>(&'a self, s: &'a [u8]) -> &'a str {
                match self {
                    KeySlice::Raw(a, b) => unsafe { std::str::from_utf8_unchecked(&s[*a..*b]) },
                    KeySlice::Owned(st) => st.as_str(),
                }
            }
        }
        let mut keys: Vec<KeySlice> = Vec::new();
        if s.get(self.i) == Some(&b'}') {
            self.i += 1;
        } else {
            let mut seen_mask = 0u64;
            loop {
                self.ws();
                if s.get(self.i) != Some(&b'"') {
                    return self.err("Object keys must be strings");
                }
                let ks = self.i + 1;
                let mut j = ks;
                let mut escaped = false;
                loop {
                    if j >= s.len() {
                        return self.err("Unfinished string at EOF");
                    }
                    let b = s[j];
                    if b == b'"' {
                        break;
                    }
                    if b == b'\\' {
                        escaped = true;
                        break;
                    }
                    if b < 0x20 {
                        return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                    }
                    j += 1;
                }
                let kitem = if !escaped && self.valid_utf8 {
                    self.i = j + 1;
                    KeySlice::Raw(ks, j)
                } else {
                    KeySlice::Owned(self.string()?.to_string())
                };
                let kb_bytes = match &kitem {
                    KeySlice::Raw(a, b) => &s[*a..*b],
                    KeySlice::Owned(st) => st.as_bytes(),
                };
                let kb = key_bit(kb_bytes);
                let mut dup = false;
                if (seen_mask & kb) != 0 {
                    let kstr = kitem.as_str(s);
                    if keys.iter().any(|prev| prev.as_str(s) == kstr) {
                        dup = true;
                    }
                }
                if !dup {
                    seen_mask |= kb;
                    keys.push(kitem);
                }
                self.ws();
                if s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                self.skip_value(2)?;
                self.ws();
                match s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        break;
                    }
                    None => return self.err("Unfinished JSON term at EOF"),
                    _ => return self.err("Expected separator between values"),
                }
            }
        }
        if count_only {
            return Ok(Some(J::num(keys.len() as f64)));
        }
        if sorted {
            keys.sort_unstable_by(|a, b| a.as_str(s).cmp(b.as_str(s)));
        }
        if let Some(out) = compact_out {
            out.push('[');
            for (idx, k) in keys.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                match k {
                    KeySlice::Raw(a, b) => {
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*a - 1..*b + 1]) });
                    }
                    KeySlice::Owned(st) => put_str(out, st),
                }
            }
            out.push(']');
            Ok(None)
        } else {
            let arr: Vec<J> = keys.into_iter().map(|k| match k {
                KeySlice::Raw(a, b) => J::Str(Rc::from(unsafe { std::str::from_utf8_unchecked(&s[a..b]) })),
                KeySlice::Owned(st) => J::Str(Rc::from(st)),
            }).collect();
            Ok(Some(J::Arr(Rc::new(arr))))
        }
    }
    /// Streaming compact JSON top-object field deletion for `del(.k1, .k2, ...)` and
    /// `select(pred) | del(.k1, .k2, ...)` when `indent == None && !sort_keys`.
    /// Untouched canonical fields are copied straight from raw JSON slices; deleted fields are
    /// skipped via `skip_value`. Escaped or duplicate keys rewind and return `PatchOutcome::Fallback`.
    #[inline(never)]
    pub(super) fn patch_top_object_del(
        &mut self,
        del_keys: &[&[u8]],
        del_mask: u64,
        pred: Option<&FastRawPred<'_>>,
        slots: &mut Vec<PatchSlot>,
        out: &mut String,
    ) -> Result<PatchOutcome, String> {
        #[inline(always)]
        fn key_bit(b: &[u8]) -> u64 {
            let len = b.len();
            let f = b.first().copied().unwrap_or(0) as usize;
            let l = b.last().copied().unwrap_or(0) as usize;
            1u64 << ((len ^ (f << 2) ^ (l << 4)) & 63)
        }
        let obj_start = self.i;
        slots.clear();
        let mut atom_states: [Option<bool>; 4] = [None; 4];
        let mut rejected = false;
        self.i += 1; // skip '{'
        self.ws();
        let s = self.s;
        if s.get(self.i) == Some(&b'}') {
            if let Some(pr) = pred {
                if pr.has_str_pred() {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
                self.i += 1;
                if !pr.missing_ok() {
                    return Ok(PatchOutcome::Skipped);
                }
            } else {
                self.i += 1;
            }
            out.push_str("{}");
            return Ok(PatchOutcome::Done);
        }
        let mut seen_mask = 0u64;
        let mut del_seen_mask = 0u64;
        loop {
            self.ws();
            if s.get(self.i) != Some(&b'"') {
                return self.err("Object keys must be strings");
            }
            let ks = self.i + 1;
            let mut j = ks;
            loop {
                if j >= s.len() {
                    return self.err("Unfinished string at EOF");
                }
                let b = s[j];
                if b == b'"' {
                    break;
                }
                if b == b'\\' || b == 0x7f {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
                if b < 0x20 {
                    return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped");
                }
                j += 1;
            }
            let ke = j;
            self.i = j + 1;
            let raw_key = &s[ks..ke];
            let rlen = raw_key.len();
            let kb = key_bit(raw_key);
            let atom_idx = pred.and_then(|pr| pr.find_atom(raw_key));
            if let Some(ai) = atom_idx {
                if atom_states[ai].is_some() {
                    self.i = obj_start;
                    return Ok(PatchOutcome::Fallback);
                }
            }
            if rejected {
                self.ws();
                if s.get(self.i) != Some(&b':') {
                    return self.err("Objects must consist of key:value pairs");
                }
                self.i += 1;
                self.skip_value(2)?;
            } else {
                let is_del = (del_mask & kb) != 0 && del_keys.iter().any(|dk| dk.len() == rlen && *dk == raw_key);
                if is_del {
                    if (del_seen_mask & kb) != 0 {
                        self.i = obj_start;
                        return Ok(PatchOutcome::Fallback);
                    }
                    del_seen_mask |= kb;
                    self.ws();
                    if s.get(self.i) != Some(&b':') {
                        return self.err("Objects must consist of key:value pairs");
                    }
                    self.i += 1;
                    if let Some(ai) = atom_idx {
                        self.ws();
                        let pr = pred.unwrap();
                        match self.eval_fast_atom(&pr.atoms[ai])? {
                            Some((ok, _)) => {
                                atom_states[ai] = Some(ok);
                                if !ok {
                                    rejected = true;
                                }
                            }
                            None => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                    } else {
                        self.skip_value(2)?;
                    }
                } else {
                    if (seen_mask & kb) != 0 {
                        for prev in slots.iter() {
                            let (pks, pke) = match prev {
                                PatchSlot::Raw { ks, ke, .. }
                                | PatchSlot::RawArrCase { ks, ke, .. }
                                | PatchSlot::Parsed { ks, ke, .. } => (*ks, *ke),
                            };
                            if pke - pks == rlen && &s[pks..pke] == raw_key {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                    }
                    seen_mask |= kb;
                    self.ws();
                    if s.get(self.i) != Some(&b':') {
                        return self.err("Objects must consist of key:value pairs");
                    }
                    self.i += 1;
                    self.ws();
                    if let Some(ai) = atom_idx {
                        let pr = pred.unwrap();
                        let vs = self.i;
                        match self.eval_fast_atom(&pr.atoms[ai])? {
                            Some((ok, is_canon)) => {
                                atom_states[ai] = Some(ok);
                                if !ok {
                                    rejected = true;
                                } else if is_canon {
                                    let ve = self.i;
                                    slots.push(PatchSlot::Raw { ks, ke, vs, ve });
                                } else {
                                    self.i = vs;
                                    let val = self.value(2)?;
                                    slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                                }
                            }
                            None => {
                                self.i = obj_start;
                                return Ok(PatchOutcome::Fallback);
                            }
                        }
                    } else {
                        let vs = self.i;
                        if self.skip_canonical_value(2)? {
                            let ve = self.i;
                            slots.push(PatchSlot::Raw { ks, ke, vs, ve });
                        } else {
                            self.i = vs;
                            let val = self.value(2)?;
                            slots.push(PatchSlot::Parsed { ks, ke, owned_key: None, val });
                        }
                    }
                }
            }
            self.ws();
            match s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.err("Unfinished JSON term at EOF"),
                _ => return self.err("Expected separator between values"),
            }
        }
        if let Some(pr) = pred {
            if rejected {
                return Ok(PatchOutcome::Skipped);
            }
            let mut final_ok = true;
            for idx in 0..pr.atoms.len() {
                match atom_states[idx] {
                    Some(b) => final_ok &= b,
                    None => match fast_atom_missing_ok(&pr.atoms[idx].op) {
                        Some(b) => final_ok &= b,
                        None => {
                            self.i = obj_start;
                            return Ok(PatchOutcome::Fallback);
                        }
                    },
                }
            }
            if !final_ok {
                return Ok(PatchOutcome::Skipped);
            }
        }
        out.push('{');
        let nslots = slots.len();
        let mut idx = 0usize;
        while idx < nslots {
            if idx > 0 {
                out.push(',');
            }
            match &slots[idx] {
                PatchSlot::Raw { ks, ke, vs, ve } => {
                    if *vs == *ke + 2 && s[*ke + 1] == b':' {
                        let run_start = *ks - 1;
                        let mut run_end = *ve;
                        while idx + 1 < nslots {
                            if let PatchSlot::Raw { ks: nks, ke: nke, vs: nvs, ve: nve } = &slots[idx + 1] {
                                if *nks == run_end + 2
                                    && s[run_end] == b','
                                    && *nvs == *nke + 2
                                    && s[*nke + 1] == b':'
                                {
                                    run_end = *nve;
                                    idx += 1;
                                    continue;
                                }
                            }
                            break;
                        }
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[run_start..run_end]) });
                    } else {
                        out.push('"');
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*ks..*ke]) });
                        out.push_str("\":");
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*vs..*ve]) });
                    }
                }
                PatchSlot::RawArrCase { .. } => unreachable!(),
                PatchSlot::Parsed { ks, ke, owned_key, val } => {
                    if let Some(ok) = owned_key {
                        put_str(out, ok);
                        out.push(':');
                    } else {
                        out.push('"');
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[*ks..*ke]) });
                        out.push_str("\":");
                    }
                    dump(out, val, None, 1, false);
                }
            }
            idx += 1;
        }
        out.push('}');
        Ok(PatchOutcome::Done)
    }
    pub(super) fn key(&mut self) -> Result<Rc<str>, String> {
        let s = self.s;
        let start = self.i + 1;
        let mut j = start;
        while j < s.len() {
            let b = s[j];
            if b == b'"' {
                let raw = &s[start..j];
                let slot = str_cache_slot(raw, 63);
                if let Some(ref cached) = self.key_cache[slot] {
                    if cached.as_bytes() == raw {
                        self.i = j + 1;
                        return Ok(Rc::clone(cached));
                    }
                }
                let kstr_opt = if self.valid_utf8 {
                    // Sound: `self.s` passed `from_utf8` in `Parser::new`, and both `start - 1`
                    // and `j` are ASCII `b'"'` (guaranteed UTF-8 char boundaries).
                    Some(unsafe { std::str::from_utf8_unchecked(raw) })
                } else {
                    std::str::from_utf8(raw).ok()
                };
                if let Some(kstr) = kstr_opt {
                    self.i = j + 1;
                    let rc = if let Some((existing, _)) = self.keys.get_key_value(kstr) {
                        Rc::clone(existing)
                    } else {
                        let rc: Rc<str> = Rc::from(kstr);
                        if self.keys.len() < 2048 {
                            self.keys.insert(Rc::clone(&rc), ());
                        }
                        rc
                    };
                    self.key_cache[slot] = Some(Rc::clone(&rc));
                    return Ok(rc);
                }
                break;
            }
            if b == b'\\' || b < 0x20 {
                break;
            }
            j += 1;
        }
        let rc = self.string()?;
        if let Some((existing, _)) = self.keys.get_key_value(&rc) {
            return Ok(Rc::clone(existing));
        }
        if self.keys.len() < 2048 {
            self.keys.insert(Rc::clone(&rc), ());
        }
        Ok(rc)
    }
    pub(super) fn string(&mut self) -> Result<Rc<str>, String> {
        let s = self.s;
        let start = self.i + 1; // after opening quote
        let mut j = start;
        while j < s.len() {
            let b = s[j];
            if b == b'"' {
                self.i = j + 1;
                let raw = &s[start..j];
                if raw.len() <= 24 {
                    let slot = str_cache_slot(raw, 255);
                    if let Some(ref cached) = self.val_cache[slot] {
                        if cached.as_bytes() == raw {
                            return Ok(Rc::clone(cached));
                        }
                    }
                    let t_opt = if self.valid_utf8 {
                        Some(unsafe { std::str::from_utf8_unchecked(raw) })
                    } else {
                        std::str::from_utf8(raw).ok()
                    };
                    if let Some(t) = t_opt {
                        let rc: Rc<str> = Rc::from(t);
                        self.val_cache[slot] = Some(Rc::clone(&rc));
                        return Ok(rc);
                    }
                }
                if self.valid_utf8 {
                    return Ok(Rc::from(unsafe { std::str::from_utf8_unchecked(raw) }));
                }
                return Ok(match std::str::from_utf8(raw) {
                    Ok(t) => Rc::from(t),
                    Err(_) => String::from_utf8_lossy(raw).into(),
                });
            }
            if b == b'\\' || b < 0x20 {
                break;
            }
            j += 1;
        }
        self.i = j;
        let mut out: Vec<u8> = Vec::with_capacity((j - start) + 16);
        out.extend_from_slice(&s[start..j]);
        loop {
            let Some(&c) = self.s.get(self.i) else { return self.err("Unfinished string at EOF") };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return self.err("Unfinished string at EOF") };
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                if self.s.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return self.err("Invalid \\uXXXX\\uXXXX surrogate pair escape");
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return self.err("Invalid \\uXXXX\\uXXXX surrogate pair escape");
                                }
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                            } else if self.strict_data && (0xDC00..0xE000).contains(&cp) {
                                return self.err("Invalid \\uXXXX\\uXXXX surrogate pair escape");
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                            let mut b = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                        }
                        _ => return self.err("Invalid escape"),
                    }
                }
                c if c < 0x20 => return self.err("Invalid string: control characters from U+0000 through U+001F must be escaped"),
                _ => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into())
    }
}

/// decNumber's to-scientific-string for a JSON number literal (what jq 1.7 prints for numbers
/// it read and did not change): `1.50` -> `1.50`, `1e2` -> `1E+2`, `12e-1` -> `1.2`.
pub(super) fn canonical_literal(t: &str) -> String {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let (mant, exp) = match t.find(['e', 'E']) {
        Some(p) => (&t[..p], t[p + 1..].parse::<i64>().unwrap_or(0)),
        None => (t, 0),
    };
    let (ip, fp) = match mant.find('.') {
        Some(p) => (&mant[..p], &mant[p + 1..]),
        None => (mant, ""),
    };
    let mut c: String = format!("{}{}", ip, fp).trim_start_matches('0').to_string();
    if c.is_empty() {
        c.push('0');
    }
    let e = exp - fp.len() as i64;
    let adj = e + c.len() as i64 - 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if e <= 0 && adj >= -6 {
        if e == 0 {
            out.push_str(&c);
        } else {
            let p = c.len() as i64 + e;
            if p > 0 {
                out.push_str(&c[..p as usize]);
                out.push('.');
                out.push_str(&c[p as usize..]);
            } else {
                out.push_str("0.");
                for _ in 0..(-p) {
                    out.push('0');
                }
                out.push_str(&c);
            }
        }
    } else {
        out.push_str(&c[..1]);
        if c.len() > 1 {
            out.push('.');
            out.push_str(&c[1..]);
        }
        out.push('E');
        out.push(if adj >= 0 { '+' } else { '-' });
        out.push_str(&adj.unsigned_abs().to_string());
    }
    out
}

/// jq 1.7's format for a computed number (jvp_dtoa_fmt: shortest digits, exponent form when the
/// decimal point is far away, exponent with at least two digits).
pub(super) fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        return "null".into();
    }
    let x = if x.is_infinite() { f64::MAX.copysign(x) } else { x };
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        return (x as i64).to_string();
    }
    let s = format!("{:e}", x.abs()); // shortest round-trip: "1.5e16"
    let (m, e) = s.split_once('e').unwrap();
    let digits: String = m.chars().filter(|c| *c != '.').collect();
    let e: i64 = e.parse().unwrap();
    let nd = digits.len() as i64;
    let decpt = e + 1;
    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    if decpt <= -4 || decpt > nd + 15 {
        out.push_str(&digits[..1]);
        if nd > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        let ex = decpt - 1;
        out.push(if ex < 0 { '-' } else { '+' });
        use std::fmt::Write as _;
        let _ = write!(out, "{:02}", ex.unsigned_abs());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else if decpt >= nd {
        out.push_str(&digits);
        for _ in 0..(decpt - nd) {
            out.push('0');
        }
    } else {
        out.push_str(&digits[..decpt as usize]);
        out.push('.');
        out.push_str(&digits[decpt as usize..]);
    }
    out
}
