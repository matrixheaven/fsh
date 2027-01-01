use super::*;

// ------------------------------------------------------------------ values

const SMALL_OBJ_CAP: usize = 4;

enum JObjRepr {
    Small {
        len: u8,
        entries: [std::mem::MaybeUninit<(Rc<str>, J)>; SMALL_OBJ_CAP],
    },
    Heap {
        pairs: Vec<(Rc<str>, J)>,
        index: Option<Box<crate::shell::HashMap<Rc<str>, usize>>>,
    },
}

impl Drop for JObjRepr {
    fn drop(&mut self) {
        if let JObjRepr::Small { len, entries } = self {
            let n = *len as usize;
            *len = 0;
            for entry in &mut entries[..n] {
                unsafe { entry.assume_init_drop() };
            }
        }
    }
}

impl Clone for JObjRepr {
    fn clone(&self) -> Self {
        match self {
            JObjRepr::Small { len, entries } => {
                let mut out = JObjRepr::Small {
                    len: 0,
                    entries: [const { std::mem::MaybeUninit::uninit() }; SMALL_OBJ_CAP],
                };
                if let JObjRepr::Small { len: out_len, entries: out_entries } = &mut out {
                    for i in 0..(*len as usize) {
                        let cloned = unsafe { entries[i].assume_init_ref() }.clone();
                        out_entries[i].write(cloned);
                        *out_len = (i + 1) as u8;
                    }
                }
                out
            }
            JObjRepr::Heap { pairs, index } => JObjRepr::Heap {
                pairs: pairs.clone(),
                index: index.clone(),
            },
        }
    }
}

pub struct JObj {
    repr: JObjRepr,
}

impl Default for JObj {
    #[inline]
    fn default() -> Self {
        Self {
            repr: JObjRepr::Small {
                len: 0,
                entries: [const { std::mem::MaybeUninit::uninit() }; SMALL_OBJ_CAP],
            },
        }
    }
}

impl Clone for JObj {
    #[inline]
    fn clone(&self) -> Self {
        Self { repr: self.repr.clone() }
    }
}

impl std::fmt::Debug for JObj {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.as_slice().iter()).finish()
    }
}

impl std::ops::Deref for JObj {
    type Target = [(Rc<str>, J)];
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl JObj {
    const HASH_THRESHOLD: usize = 32;

    #[inline]
    pub(super) fn as_slice(&self) -> &[(Rc<str>, J)] {
        match &self.repr {
            JObjRepr::Small { len, entries } => unsafe {
                std::slice::from_raw_parts(entries.as_ptr() as *const (Rc<str>, J), *len as usize)
            },
            JObjRepr::Heap { pairs, .. } => pairs.as_slice(),
        }
    }

    #[inline]
    pub(super) fn as_mut_slice(&mut self) -> &mut [(Rc<str>, J)] {
        match &mut self.repr {
            JObjRepr::Small { len, entries } => unsafe {
                std::slice::from_raw_parts_mut(entries.as_mut_ptr() as *mut (Rc<str>, J), *len as usize)
            },
            JObjRepr::Heap { pairs, .. } => pairs.as_mut_slice(),
        }
    }

    #[inline]
    pub(super) fn with_capacity(cap: usize) -> Self {
        if cap <= SMALL_OBJ_CAP {
            Self::default()
        } else {
            Self {
                repr: JObjRepr::Heap {
                    pairs: Vec::with_capacity(cap),
                    index: None,
                },
            }
        }
    }

    pub(super) fn from_vec(pairs: Vec<(Rc<str>, J)>) -> Self {
        let index = if pairs.len() >= Self::HASH_THRESHOLD {
            let mut m: crate::shell::HashMap<Rc<str>, usize> =
                crate::shell::HashMap::with_capacity_and_hasher(pairs.len(), Default::default());
            for (i, (k, _)) in pairs.iter().enumerate() {
                m.insert(k.clone(), i);
            }
            Some(Box::new(m))
        } else {
            None
        };
        Self { repr: JObjRepr::Heap { pairs, index } }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        match &mut self.repr {
            JObjRepr::Small { len, entries } => {
                let n = *len as usize;
                *len = 0;
                for entry in &mut entries[..n] {
                    unsafe { entry.assume_init_drop() };
                }
            }
            JObjRepr::Heap { pairs, index } => {
                pairs.clear();
                *index = None;
            }
        }
    }

    #[inline]
    pub(super) fn get(&self, k: &str) -> Option<&J> {
        match &self.repr {
            JObjRepr::Heap { pairs, index: Some(idx) } => idx.get(k).map(|&i| &pairs[i].1),
            _ => self.as_slice().iter().find(|(x, _)| &**x == k).map(|(_, v)| v),
        }
    }

    #[inline]
    pub(super) fn get_mut(&mut self, k: &str) -> Option<&mut J> {
        match &mut self.repr {
            JObjRepr::Heap { pairs, index: Some(idx) } => idx.get(k).copied().map(|i| &mut pairs[i].1),
            JObjRepr::Heap { pairs, index: None } => {
                pairs.iter_mut().find(|(x, _)| &**x == k).map(|(_, v)| v)
            }
            JObjRepr::Small { len, entries } => {
                let sl = unsafe {
                    std::slice::from_raw_parts_mut(entries.as_mut_ptr() as *mut (Rc<str>, J), *len as usize)
                };
                sl.iter_mut().find(|(x, _)| &**x == k).map(|(_, v)| v)
            }
        }
    }

    #[inline]
    pub(super) fn pos(&self, k: &str) -> Option<usize> {
        match &self.repr {
            JObjRepr::Heap { index: Some(idx), .. } => idx.get(k).copied(),
            _ => self.as_slice().iter().position(|(x, _)| &**x == k),
        }
    }

    #[inline]
    pub(super) fn insert(&mut self, k: Rc<str>, v: J) {
        match &mut self.repr {
            JObjRepr::Small { len, entries } => {
                let n = *len as usize;
                let sl = unsafe {
                    std::slice::from_raw_parts_mut(entries.as_mut_ptr() as *mut (Rc<str>, J), n)
                };
                for e in sl.iter_mut() {
                    if Rc::ptr_eq(&e.0, &k) || e.0 == k {
                        e.1 = v;
                        return;
                    }
                }
                if n < SMALL_OBJ_CAP {
                    entries[n].write((k, v));
                    *len = (n + 1) as u8;
                    return;
                }
                let mut pairs = Vec::with_capacity(SMALL_OBJ_CAP * 2);
                *len = 0;
                for entry in &mut entries[..SMALL_OBJ_CAP] {
                    pairs.push(unsafe { entry.assume_init_read() });
                }
                pairs.push((k, v));
                self.repr = JObjRepr::Heap { pairs, index: None };
            }
            JObjRepr::Heap { pairs, index } => {
                if let Some(ref mut idx) = index {
                    if let Some(&pos) = idx.get(&k) {
                        pairs[pos].1 = v;
                    } else {
                        let pos = pairs.len();
                        idx.insert(k.clone(), pos);
                        pairs.push((k, v));
                    }
                    return;
                }
                if let Some(e) = pairs.iter_mut().find(|(x, _)| Rc::ptr_eq(x, &k) || *x == k) {
                    e.1 = v;
                    return;
                }
                pairs.push((k, v));
                if pairs.len() == Self::HASH_THRESHOLD {
                    let mut m: crate::shell::HashMap<Rc<str>, usize> =
                        crate::shell::HashMap::with_capacity_and_hasher(Self::HASH_THRESHOLD * 2, Default::default());
                    for (i, (ek, _)) in pairs.iter().enumerate() {
                        m.insert(ek.clone(), i);
                    }
                    *index = Some(Box::new(m));
                }
            }
        }
    }

    pub(super) fn remove_at(&mut self, i: usize) {
        match &mut self.repr {
            JObjRepr::Small { len, entries } => {
                let n = *len as usize;
                assert!(i < n);
                *len = (n - 1) as u8;
                unsafe {
                    entries[i].assume_init_drop();
                    for j in (i + 1)..n {
                        entries[j - 1].write(entries[j].assume_init_read());
                    }
                }
            }
            JObjRepr::Heap { pairs, index } => {
                pairs.remove(i);
                if pairs.len() < Self::HASH_THRESHOLD {
                    *index = None;
                } else if let Some(ref mut idx) = index {
                    idx.clear();
                    for (j, (ek, _)) in pairs.iter().enumerate() {
                        idx.insert(ek.clone(), j);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum J {
    Null,
    Bool(bool),
    /// value, and the literal text as written in the input (dropped by arithmetic)
    Num(f64, Option<Rc<str>>),
    Str(Rc<str>),
    Arr(Rc<Vec<J>>),
    Obj(Rc<JObj>),
}

/// Decode a bounded data fixture without invoking the jq evaluator.
pub(crate) fn parse_fixture(input: &str) -> Result<J, String> {
    parse_data(input, MAX_PARSE_DEPTH - 16)
}

pub(crate) fn parse_rule(input: &str) -> Result<J, String> {
    parse_data(input, MAX_PARSE_DEPTH - 32)
}

fn parse_data(input: &str, depth: usize) -> Result<J, String> {
    let mut parser = Parser::new(input.as_bytes());
    parser.strict_data = true;
    let value = parser.value(depth)
        .map_err(|e| format!("byte {}: {e}", parser.i))?;
    parser.ws();
    if parser.i != input.len() { return Err(format!("byte {}: trailing JSON data", parser.i)); }
    Ok(value)
}

impl J {
    pub(super) fn num(x: f64) -> J {
        J::Num(x, None)
    }
    pub(super) fn truthy(&self) -> bool {
        !matches!(self, J::Null | J::Bool(false))
    }
    pub(super) fn kind(&self) -> &'static str {
        match self {
            J::Null => "null",
            J::Bool(_) => "boolean",
            J::Num(..) => "number",
            J::Str(_) => "string",
            J::Arr(_) => "array",
            J::Obj(_) => "object",
        }
    }
    pub(super) fn rank(&self) -> u8 {
        match self {
            J::Null => 0,
            J::Bool(false) => 1,
            J::Bool(true) => 2,
            J::Num(..) => 3,
            J::Str(_) => 4,
            J::Arr(_) => 5,
            J::Obj(_) => 6,
        }
    }
    pub(super) fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(o) => o.get(k),
            _ => None,
        }
    }
}

fn dec_parts(s: &str) -> Option<(bool, String, i64)> {
    let (neg, t) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (mant, exp) = match t.find(['e', 'E']) {
        Some(p) => (&t[..p], t[p + 1..].parse::<i64>().ok()?),
        None => (t, 0),
    };
    let (ip, fp) = match mant.find('.') {
        Some(p) => (&mant[..p], &mant[p + 1..]),
        None => (mant, ""),
    };
    let mut all = String::with_capacity(ip.len() + fp.len());
    all.push_str(ip);
    all.push_str(fp);
    let trimmed_lead = all.trim_start_matches('0');
    if trimmed_lead.is_empty() {
        return Some((false, String::new(), 0));
    }
    let e = exp.checked_sub(fp.len() as i64)?;
    let adj = e.checked_add(trimmed_lead.len() as i64 - 1)?;
    let sig = trimmed_lead.trim_end_matches('0').to_string();
    Some((neg, sig, adj))
}

#[cold]
#[inline(never)]
fn cmp_num_dec(x: f64, lx: Option<&str>, y: f64, ly: Option<&str>) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering::*;
    if x.is_nan() || y.is_nan() {
        return None;
    }
    let sx = lx.map(|s| s.to_string()).or_else(|| x.is_finite().then(|| format!("{:e}", x)))?;
    let sy = ly.map(|s| s.to_string()).or_else(|| y.is_finite().then(|| format!("{:e}", y)))?;
    let (na, sa, ea) = dec_parts(&sx)?;
    let (nb, sb, eb) = dec_parts(&sy)?;
    if sa.is_empty() && sb.is_empty() {
        return Some(Equal);
    }
    if sa.is_empty() {
        return Some(if nb { Greater } else { Less });
    }
    if sb.is_empty() {
        return Some(if na { Less } else { Greater });
    }
    if na != nb {
        return Some(if na { Less } else { Greater });
    }
    let mag = ea.cmp(&eb).then_with(|| sa.as_bytes().cmp(sb.as_bytes()));
    Some(if na { mag.reverse() } else { mag })
}

fn cmp_num(x: f64, lx: Option<&str>, y: f64, ly: Option<&str>) -> std::cmp::Ordering {
    if x < y {
        return std::cmp::Ordering::Less;
    }
    if x > y {
        return std::cmp::Ordering::Greater;
    }
    if lx != ly && (lx.is_some() || ly.is_some()) {
        if let Some(ord) = cmp_num_dec(x, lx, y, ly) {
            return ord;
        }
    }
    x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
}

/// jq's total order: null < false < true < numbers < strings < arrays < objects.
pub(super) fn cmp(a: &J, b: &J) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (ra, rb) = (a.rank(), b.rank());
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (J::Num(x, lx), J::Num(y, ly)) => cmp_num(*x, lx.as_deref(), *y, ly.as_deref()),
        (J::Str(x), J::Str(y)) => x.as_bytes().cmp(y.as_bytes()),
        (J::Arr(x), J::Arr(y)) => {
            for (p, q) in x.iter().zip(y.iter()) {
                let c = cmp(p, q);
                if c != Equal {
                    return c;
                }
            }
            x.len().cmp(&y.len())
        }
        (J::Obj(x), J::Obj(y)) => {
            // keys (sorted) first, then the values in key order
            let kx = sorted_keys(x);
            let ky = sorted_keys(y);
            let c = kx.iter().map(|k| k.as_bytes()).cmp(ky.iter().map(|k| k.as_bytes()));
            if c != Equal {
                return c;
            }
            for k in &kx {
                let c = cmp(a.get(k).unwrap(), b.get(k).unwrap());
                if c != Equal {
                    return c;
                }
            }
            Equal
        }
        _ => Equal,
    }
}

pub(super) fn sorted_keys(o: &[(Rc<str>, J)]) -> Vec<Rc<str>> {
    let mut v: Vec<Rc<str>> = o.iter().map(|(k, _)| k.clone()).collect();
    crate::applets::sort_cold(&mut v, |a, b| a.cmp(b));
    v
}
