use super::*;

impl OrdMap {
    #[inline]
    fn materialize_lazy(&mut self) {
        if !self.lazy_active {
            return;
        }
        self.lazy_active = false;
        self.dense_disabled = false;
        self.dense.clear();
        let n = self.lazy_spans.len();
        if n > 0 {
            self.dense.reserve(n + 1);
            self.dense.push(None);
            for &(lo, hi) in &self.lazy_spans {
                self.dense.push(Some(strnum(&self.lazy_buf[lo as usize..hi as usize])));
            }
        }
        self.dense_len = n;
        self.seq_len = n;
    }
    #[inline]
    pub(super) fn set_lazy_split_byte(&mut self, st: &str, sep: u8) -> usize {
        if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        if !self.lazy_active {
            self.map.clear();
            self.entries.clear();
            self.dense.clear();
            self.dense_len = 0;
            self.dense_disabled = false;
            self.seq_len = 0;
            self.match_ngroups = 0;
        }
        self.lazy_buf.clear();
        self.lazy_buf.push_str(st);
        self.lazy_spans.clear();
        if !st.is_empty() {
            let bs = self.lazy_buf.as_bytes();
            let mut start = 0usize;
            for pos in memchr::memchr_iter(sep, bs) {
                self.lazy_spans.push((start as u32, pos as u32));
                start = pos + 1;
            }
            self.lazy_spans.push((start as u32, bs.len() as u32));
        }
        self.lazy_active = true;
        self.lazy_spans.len()
    }
    #[inline]
    pub(super) fn set_lazy_split_ws(&mut self, st: &str) -> usize {
        if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        if !self.lazy_active {
            self.map.clear();
            self.entries.clear();
            self.dense.clear();
            self.dense_len = 0;
            self.dense_disabled = false;
            self.seq_len = 0;
            self.match_ngroups = 0;
        }
        self.lazy_buf.clear();
        self.lazy_buf.push_str(st);
        self.lazy_spans.clear();
        let bs = self.lazy_buf.as_bytes();
        let n = bs.len();
        let mut i = 0usize;
        while i < n {
            while i < n && matches!(bs[i], b' ' | b'\t' | b'\n') {
                i += 1;
            }
            if i >= n {
                break;
            }
            let s = i;
            i = memchr::memchr3(b' ', b'\t', b'\n', &bs[i..]).map_or(n, |r| i + r);
            self.lazy_spans.push((s as u32, i as u32));
        }
        self.lazy_active = true;
        self.lazy_spans.len()
    }
    #[inline]
    fn get_lazy_slice(&self, i: usize) -> Option<&str> {
        if i >= 1 && i <= self.lazy_spans.len() {
            let (lo, hi) = self.lazy_spans[i - 1];
            Some(&self.lazy_buf[lo as usize..hi as usize])
        } else {
            None
        }
    }
    fn materialize_dense(&mut self) {
        self.materialize_lazy();
        if self.dense_disabled {
            return;
        }
        self.dense_disabled = true;
        if self.dense_len == 0 {
            self.dense.clear();
            return;
        }
        self.entries.reserve(self.dense_len);
        self.map.reserve(self.dense_len);
        for (i, slot) in self.dense.drain(..).enumerate() {
            if let Some(v) = slot {
                let rk = num_key_rc(i);
                let pos = self.entries.len();
                self.entries.push(Some((rk.clone(), v)));
                self.map.insert(rk, pos);
            }
        }
        self.dense_len = 0;
    }
    #[inline]
    pub(super) fn len(&self) -> usize {
        if self.lazy_active {
            return self.lazy_spans.len();
        }
        if !self.dense_disabled { self.dense_len } else { self.map.len() }
    }
    #[inline]
    pub(super) fn get_val(&self, k: &str) -> Option<Val> {
        if self.lazy_active {
            return parse_dense_idx(k).and_then(|i| self.get_lazy_slice(i).map(strnum));
        }
        if !self.dense_disabled {
            return parse_dense_idx(k).and_then(|i| self.dense.get(i).and_then(|o| o.as_ref())).cloned();
        }
        self.map.get(k).and_then(|&i| self.entries[i].as_ref().map(|(_, v)| v.clone()))
    }
    #[inline]
    pub(super) fn get_num(&self, k: &str) -> Option<f64> {
        if self.lazy_active {
            return parse_dense_idx(k).and_then(|i| self.get_lazy_slice(i).map(str_to_num));
        }
        if !self.dense_disabled {
            return parse_dense_idx(k).and_then(|i| self.dense.get(i).and_then(|o| o.as_ref())).map(num_of);
        }
        self.map.get(k).and_then(|&i| self.entries[i].as_ref().map(|(_, v)| num_of(v)))
    }
    #[inline]
    pub(super) fn contains_key(&self, k: &str) -> bool {
        if self.lazy_active {
            return parse_dense_idx(k).is_some_and(|i| i >= 1 && i <= self.lazy_spans.len());
        }
        if !self.dense_disabled {
            return parse_dense_idx(k).and_then(|i| self.dense.get(i).and_then(|o| o.as_ref())).is_some();
        }
        self.map.contains_key(k)
    }
    #[inline]
    pub(super) fn get_int_val(&self, i: usize) -> Option<Val> {
        if self.lazy_active {
            return self.get_lazy_slice(i).map(strnum);
        }
        if !self.dense_disabled {
            return self.dense.get(i).and_then(|o| o.as_ref()).cloned();
        }
        if i < self.match_ngroups {
            return self.entries[i * 3].as_ref().map(|(_, v)| v.clone());
        }
        let mut buf = [0u8; 24];
        let ks = fmt_u64_stack(i as u64, b'u', &mut buf);
        self.map.get(ks).and_then(|&p| self.entries[p].as_ref().map(|(_, v)| v.clone()))
    }
    #[inline]
    pub(super) fn get_int_num(&self, i: usize) -> Option<f64> {
        if self.lazy_active {
            return self.get_lazy_slice(i).map(str_to_num);
        }
        if !self.dense_disabled {
            return self.dense.get(i).and_then(|o| o.as_ref()).map(num_of);
        }
        if i < self.match_ngroups {
            return self.entries[i * 3].as_ref().map(|(_, v)| num_of(v));
        }
        let mut buf = [0u8; 24];
        let ks = fmt_u64_stack(i as u64, b'u', &mut buf);
        self.map.get(ks).and_then(|&p| self.entries[p].as_ref().map(|(_, v)| num_of(v)))
    }
    #[inline]
    pub(super) fn contains_int(&self, i: usize) -> bool {
        if self.lazy_active {
            return i >= 1 && i <= self.lazy_spans.len();
        }
        if !self.dense_disabled {
            return self.dense.get(i).and_then(|o| o.as_ref()).is_some();
        }
        if i < self.match_ngroups {
            return self.entries[i * 3].is_some();
        }
        let mut buf = [0u8; 24];
        let ks = fmt_u64_stack(i as u64, b'u', &mut buf);
        self.map.contains_key(ks)
    }
    #[inline]
    pub(super) fn set_int(&mut self, i: usize, v: Val) {
        self.materialize_lazy();
        self.seq_len = 0;
        self.match_ngroups = 0;
        if !self.dense_disabled {
            if i < self.dense.len() {
                if self.dense[i].is_some() {
                    self.dense[i] = Some(v);
                    return;
                }
                self.materialize_dense();
            } else if i < 16_777_216 && (i <= self.dense.len() + 64 || i <= self.dense_len.saturating_mul(4) + 64) {
                if i > self.dense.len() {
                    self.dense.resize_with(i, || None);
                }
                self.dense.push(Some(v));
                self.dense_len += 1;
                return;
            } else {
                self.materialize_dense();
            }
        }
        let mut buf = [0u8; 24];
        let ks = fmt_u64_stack(i as u64, b'u', &mut buf);
        self.set_str(ks, v);
    }
    #[inline]
    pub(super) fn set_str(&mut self, k: &str, v: Val) {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(k) {
            if let Some(ref mut e) = self.entries[i] {
                e.1 = v;
                return;
            }
        }
        let rk: Rc<str> = Rc::from(k);
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), v)));
        self.map.insert(rk, idx);
    }
    #[inline]
    pub(super) fn clear(&mut self) {
        if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        self.lazy_active = false;
        self.lazy_spans.clear();
        self.map.clear();
        self.entries.clear();
        self.seq_len = 0;
        self.match_ngroups = 0;
        self.dense.clear();
        self.dense_len = 0;
        self.dense_disabled = false;
    }
    #[inline]
    pub(super) fn clear_for_match(&mut self) {
        if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        self.lazy_active = false;
        self.lazy_spans.clear();
        self.map.clear();
        self.entries.clear();
        self.seq_len = 0;
        self.match_ngroups = 0;
        self.dense.clear();
        self.dense_len = 0;
        self.dense_disabled = true;
    }
    /// Populate `match(s, r, arr)` with default `SUBSEP = "\x1c"` when all groups `0..groups.len()`
    /// matched. Reuses existing `entries` slots and `Rc<String>` buffers in-place with zero hashing.
    #[inline]
    pub(super) fn set_match_groups_default(&mut self, groups: &[(&str, f64, f64)]) {
        let n = groups.len();
        if self.dense_disabled && self.match_ngroups == n && self.entries.len() == n * 3 {
            for (i, &(txt, gs, gl)) in groups.iter().enumerate() {
                let base = i * 3;
                if let Some((_, ref mut slot)) = self.entries[base] {
                    update_val_strnum(slot, txt);
                }
                if let Some((_, ref mut slot)) = self.entries[base + 1] {
                    *slot = Val::Num(gs);
                }
                if let Some((_, ref mut slot)) = self.entries[base + 2] {
                    *slot = Val::Num(gl);
                }
            }
            return;
        }
        self.clear_for_match();
        let need = n * 3;
        if self.entries.capacity() < need {
            self.entries.reserve(need - self.entries.len());
        }
        if self.map.capacity() < need {
            self.map.reserve(need - self.map.len());
        }
        for (i, &(txt, gs, gl)) in groups.iter().enumerate() {
            let [k0, ks, kl] = match_default_keys(i);
            let b = self.entries.len();
            self.entries.push(Some((k0.clone(), strnum(txt))));
            self.map.insert(k0, b);
            self.entries.push(Some((ks.clone(), Val::Num(gs))));
            self.map.insert(ks, b + 1);
            self.entries.push(Some((kl.clone(), Val::Num(gl))));
            self.map.insert(kl, b + 2);
        }
        self.match_ngroups = n;
    }
    #[inline]
    pub(super) fn prepare_seq(&mut self) -> usize {
        if self.lazy_active {
            self.lazy_active = false;
            self.lazy_spans.clear();
            self.del_gen = self.del_gen.wrapping_add(1);
        } else if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        self.match_ngroups = 0;
        if self.dense_disabled {
            self.map.clear();
            self.entries.clear();
            self.dense.clear();
            self.dense_len = 0;
            self.dense_disabled = false;
            self.seq_len = 0;
        } else if self.seq_len == 0 && !self.dense.is_empty() {
            self.dense.clear();
            self.dense_len = 0;
        }
        self.seq_len
    }
    #[inline]
    pub(super) fn put_seq_part(&mut self, idx: usize, prev_seq: usize, part: &str) {
        if idx == 0 && self.dense.is_empty() {
            self.dense.push(None);
        }
        if idx < prev_seq {
            let slot = self.dense[idx + 1].as_mut().unwrap();
            update_val_strnum(slot, part);
        } else {
            self.dense.push(Some(strnum(part)));
        }
    }
    #[inline]
    pub(super) fn put_seq_str(&mut self, idx: usize, prev_seq: usize, s: &str) {
        if idx == 0 && self.dense.is_empty() {
            self.dense.push(None);
        }
        if idx < prev_seq {
            let slot = self.dense[idx + 1].as_mut().unwrap();
            update_val_str(slot, s);
        } else {
            self.dense.push(Some(val_str_ref(s)));
        }
    }
    #[inline]
    pub(super) fn put_seq_val(&mut self, idx: usize, prev_seq: usize, v: Val) {
        if idx == 0 && self.dense.is_empty() {
            self.dense.push(None);
        }
        if idx < prev_seq {
            self.dense[idx + 1] = Some(v);
        } else {
            self.dense.push(Some(v));
        }
    }
    #[inline]
    pub(super) fn finish_seq(&mut self, cnt: usize, prev_seq: usize) {
        if cnt == 0 {
            self.dense.clear();
        } else if cnt < prev_seq {
            self.dense.truncate(cnt + 1);
        }
        self.dense_len = cnt;
        self.seq_len = cnt;
    }
    #[inline]
    pub(super) fn prepare_seq0(&mut self) -> usize {
        if self.lazy_active {
            self.lazy_active = false;
            self.lazy_spans.clear();
            self.del_gen = self.del_gen.wrapping_add(1);
        } else if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        self.match_ngroups = 0;
        self.seq_len = 0;
        if self.dense_disabled {
            self.map.clear();
            self.entries.clear();
            self.dense.clear();
            self.dense_len = 0;
            self.dense_disabled = false;
            return 0;
        }
        if self.dense_len == self.dense.len() {
            self.dense_len
        } else {
            self.dense.clear();
            self.dense_len = 0;
            0
        }
    }
    #[inline]
    pub(super) fn put_seq0_str(&mut self, idx: usize, prev_len: usize, s: &str) {
        if idx < prev_len {
            let slot = self.dense[idx].as_mut().unwrap();
            update_val_str(slot, s);
        } else {
            self.dense.push(Some(val_str_ref(s)));
        }
    }
    #[inline]
    pub(super) fn finish_seq0(&mut self, cnt: usize, prev_len: usize) {
        if cnt < prev_len {
            self.dense.truncate(cnt);
        }
        self.dense_len = cnt;
        self.seq_len = 0;
    }
    #[inline]
    pub(super) fn set_rc(&mut self, rk: Rc<str>, v: Val) {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(rk.as_ref()) {
            if let Some(ref mut e) = self.entries[i] {
                e.1 = v;
                return;
            }
        }
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), v)));
        self.map.insert(rk, idx);
    }
    #[inline]
    pub(super) fn set(&mut self, k: String, v: Val) {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(k.as_str()) {
            if let Some(ref mut e) = self.entries[i] {
                e.1 = v;
                return;
            }
        }
        let rk: Rc<str> = Rc::from(k);
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), v)));
        self.map.insert(rk, idx);
    }
    #[inline]
    pub(super) fn update_num_int(&mut self, i: usize, op: &str, r: f64) -> EResult<f64> {
        self.materialize_lazy();
        self.seq_len = 0;
        self.match_ngroups = 0;
        if !self.dense_disabled {
            if let Some(Some(v)) = self.dense.get_mut(i) {
                let old = num_of(v);
                let nv = arith(op, old, r)?;
                *v = Val::Num(nv);
                return Ok(nv);
            }
            let nv = arith(op, 0.0, r)?;
            self.set_int(i, Val::Num(nv));
            return Ok(nv);
        }
        let mut buf = [0u8; 24];
        let ks = fmt_u64_stack(i as u64, b'u', &mut buf);
        self.update_num(ks, op, r)
    }
    #[inline]
    pub(super) fn update_num(&mut self, k: &str, op: &str, r: f64) -> EResult<f64> {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(k) {
            if let Some(ref mut e) = self.entries[i] {
                let old = num_of(&e.1);
                let nv = arith(op, old, r)?;
                e.1 = Val::Num(nv);
                return Ok(nv);
            }
        }
        let nv = arith(op, 0.0, r)?;
        let rk: Rc<str> = Rc::from(k);
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), Val::Num(nv))));
        self.map.insert(rk, idx);
        Ok(nv)
    }
    #[inline]
    pub(super) fn remove(&mut self, k: &str) {
        self.materialize_lazy();
        self.seq_len = 0;
        self.match_ngroups = 0;
        if !self.dense_disabled {
            if let Some(i) = parse_dense_idx(k) {
                if i < self.dense.len() && self.dense[i].take().is_some() {
                    self.dense_len -= 1;
                    self.del_gen = self.del_gen.wrapping_add(1);
                }
            }
            return;
        }
        if let Some(i) = self.map.remove(k) {
            self.entries[i] = None;
            self.del_gen = self.del_gen.wrapping_add(1);
        }
    }
    /// `m[k] += d` for a numeric step: (old, new) value; the key is copied only when it is new
    #[inline]
    pub(super) fn add_num(&mut self, k: &str, d: f64) -> (f64, f64) {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(k) {
            if let Some(ref mut e) = self.entries[i] {
                if let Val::Num(ref mut x) = e.1 {
                    let old = *x;
                    let nv = old + d;
                    *x = nv;
                    return (old, nv);
                }
                let old = num_of(&e.1);
                e.1 = Val::Num(old + d);
                return (old, old + d);
            }
        }
        let rk: Rc<str> = Rc::from(k);
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), Val::Num(d))));
        self.map.insert(rk, idx);
        (0.0, d)
    }
    pub(super) fn append_parts(&mut self, k: &str, parts: &[&str], cf: &str) -> Val {
        if !self.dense_disabled {
            self.materialize_dense();
        }
        self.seq_len = 0;
        self.match_ngroups = 0;
        if let Some(&i) = self.map.get(k) {
            if let Some(ref mut e) = self.entries[i] {
                append_val_in_place(&mut e.1, parts, cf);
                return e.1.clone();
            }
        }
        let total: usize = parts.iter().map(|s| s.len()).sum();
        let mut s = String::with_capacity(total);
        for p in parts {
            s.push_str(p);
        }
        let v = val_str(s);
        let rk: Rc<str> = Rc::from(k);
        let idx = self.entries.len();
        self.entries.push(Some((rk.clone(), v.clone())));
        self.map.insert(rk, idx);
        v
    }
    pub(super) fn keys_with_idx(&self) -> Vec<(Rc<str>, usize)> {
        if self.lazy_active {
            return (1..=self.lazy_spans.len()).map(|i| (num_key_rc(i), usize::MAX)).collect();
        }
        if !self.dense_disabled {
            let mut out = Vec::with_capacity(self.dense_len);
            for (i, slot) in self.dense.iter().enumerate() {
                if slot.is_some() {
                    out.push((num_key_rc(i), usize::MAX));
                }
            }
            return out;
        }
        let mut out = Vec::with_capacity(self.map.len());
        for (idx, e) in self.entries.iter().enumerate() {
            if let Some((k, _)) = e {
                out.push((k.clone(), idx));
            }
        }
        out
    }
    pub(super) fn to_entries_with_idx(&self) -> Vec<(Rc<str>, Val, usize)> {
        if self.lazy_active {
            return self
                .lazy_spans
                .iter()
                .enumerate()
                .map(|(i, &(lo, hi))| (num_key_rc(i + 1), strnum(&self.lazy_buf[lo as usize..hi as usize]), usize::MAX))
                .collect();
        }
        if !self.dense_disabled {
            let mut out = Vec::with_capacity(self.dense_len);
            for (i, slot) in self.dense.iter().enumerate() {
                if let Some(v) = slot {
                    out.push((num_key_rc(i), v.clone(), usize::MAX));
                }
            }
            return out;
        }
        let mut out = Vec::with_capacity(self.map.len());
        for (idx, e) in self.entries.iter().enumerate() {
            if let Some((k, v)) = e {
                out.push((k.clone(), v.clone(), idx));
            }
        }
        out
    }
    pub(super) fn to_entries_vec(&self) -> Vec<(Rc<str>, Val)> {
        if self.lazy_active {
            return self
                .lazy_spans
                .iter()
                .enumerate()
                .map(|(i, &(lo, hi))| (num_key_rc(i + 1), strnum(&self.lazy_buf[lo as usize..hi as usize])))
                .collect();
        }
        if !self.dense_disabled {
            let mut out = Vec::with_capacity(self.dense_len);
            for (i, slot) in self.dense.iter().enumerate() {
                if let Some(v) = slot {
                    out.push((num_key_rc(i), v.clone()));
                }
            }
            return out;
        }
        self.entries.iter().filter_map(|e| e.clone()).collect()
    }
    pub(super) fn to_vals_vec(&self) -> Vec<Val> {
        if self.lazy_active {
            return self
                .lazy_spans
                .iter()
                .map(|&(lo, hi)| strnum(&self.lazy_buf[lo as usize..hi as usize]))
                .collect();
        }
        if !self.dense_disabled {
            let mut out = Vec::with_capacity(self.dense_len);
            for slot in &self.dense {
                if let Some(v) = slot {
                    out.push(v.clone());
                }
            }
            return out;
        }
        let mut out = Vec::with_capacity(self.map.len());
        for e in &self.entries {
            if let Some((_, v)) = e {
                out.push(v.clone());
            }
        }
        out
    }
    pub(super) fn set_from_1based_vals(&mut self, vals: Vec<Val>) {
        if self.len() > 0 {
            self.del_gen = self.del_gen.wrapping_add(1);
        }
        self.lazy_active = false;
        self.lazy_spans.clear();
        self.seq_len = 0;
        self.match_ngroups = 0;
        self.entries.clear();
        self.map.clear();
        self.dense.clear();
        let n = vals.len();
        if n == 0 {
            self.dense_len = 0;
            self.dense_disabled = false;
            return;
        }
        if n < 16_777_216 {
            self.dense.reserve(n + 1);
            self.dense.push(None);
            for v in vals {
                self.dense.push(Some(v));
            }
            self.dense_len = n;
            self.dense_disabled = false;
        } else {
            self.dense_len = 0;
            self.dense_disabled = true;
            for (i, v) in vals.into_iter().enumerate() {
                self.set((i + 1).to_string(), v);
            }
        }
    }
}

pub(super) fn append_val_in_place(v: &mut Val, parts: &[&str], cf: &str) {
    let extra: usize = parts.iter().map(|p| p.len()).sum();
    match v {
        Val::Str(rc) => {
            let s = Rc::make_mut(rc);
            s.reserve(extra);
            for p in parts {
                s.push_str(p);
            }
        }
        Val::StrNum(rc, _) => {
            let mut moved = Rc::clone(rc);
            *v = Val::Uninit; // drop old ref so strong_count can be 1
            let s = Rc::make_mut(&mut moved);
            s.reserve(extra);
            for p in parts {
                s.push_str(p);
            }
            *v = Val::Str(moved);
        }
        Val::Uninit => {
            let mut s = String::with_capacity(extra);
            for p in parts {
                s.push_str(p);
            }
            *v = Val::Str(Rc::new(s));
        }
        Val::Num(n) => {
            let mut s = fmt_num(*n, cf);
            s.reserve(extra);
            for p in parts {
                s.push_str(p);
            }
            *v = Val::Str(Rc::new(s));
        }
    }
}

pub(super) fn flatten_concat<'b>(e: &'b Expr, out: &mut Vec<&'b Expr>) {
    match e {
        Expr::Concat(a, b) => {
            flatten_concat(a, out);
            flatten_concat(b, out);
        }
        _ => out.push(e),
    }
}

fn func_expr_pure(e: &Expr, f: &Func, prog: &Program, pure: &[bool]) -> bool {
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Ere(_) | Expr::Var(..) => true,
        Expr::Field(a) | Expr::Group(a) | Expr::Not(a) | Expr::Neg(a) | Expr::Plus(a) => {
            func_expr_pure(a, f, prog, pure)
        }
        Expr::Bin(_, a, b)
        | Expr::Cmp(_, a, b)
        | Expr::Concat(a, b)
        | Expr::Match(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b) => func_expr_pure(a, f, prog, pure) && func_expr_pure(b, f, prog, pure),
        Expr::Cond(a, b, c) => {
            func_expr_pure(a, f, prog, pure)
                && func_expr_pure(b, f, prog, pure)
                && func_expr_pure(c, f, prog, pure)
        }
        // Reading an array element auto-vivifies missing keys in AWK, so disallow any array indexing.
        Expr::Index(..) => false,
        Expr::In(idx, _) => idx.iter().all(|x| func_expr_pure(x, f, prog, pure)),
        Expr::Assign(_, lv, rhs) => {
            matches!(&**lv, Expr::Var(v, _) if !special_scalar(v) && f.param_index(v).is_some())
                && func_expr_pure(rhs, f, prog, pure)
        }
        Expr::Incr(_, _, lv) => {
            matches!(&**lv, Expr::Var(v, _) if !special_scalar(v) && f.param_index(v).is_some())
        }
        Expr::Builtin(name, args) => {
            !matches!(
                name.as_str(),
                "sub"
                    | "gsub"
                    | "split"
                    | "patsplit"
                    | "match"
                    | "asort"
                    | "asorti"
                    | "system"
                    | "close"
                    | "fflush"
                    | "rand"
                    | "srand"
            ) && args.iter().all(|x| func_expr_pure(x, f, prog, pure))
        }
        Expr::Call(name, args, _) => {
            if name == "\u{0}list" {
                args.iter().all(|x| func_expr_pure(x, f, prog, pure))
            } else {
                prog.func_idx.get(name).is_some_and(|&idx| pure[idx])
                    && args.iter().all(|x| func_expr_pure(x, f, prog, pure))
            }
        }
        Expr::IndirectCall(..) | Expr::Getline(..) => false,
    }
}

fn func_stmt_pure(s: &Stmt, f: &Func, prog: &Program, pure: &[bool]) -> bool {
    match s {
        Stmt::Expr(e) => func_expr_pure(e, f, prog, pure),
        Stmt::Return(opt) => opt.as_ref().map_or(true, |e| func_expr_pure(e, f, prog, pure)),
        Stmt::Break | Stmt::Continue => true,
        Stmt::Block(v) => v.iter().all(|st| func_stmt_pure(st, f, prog, pure)),
        Stmt::If(c, a, b) => {
            func_expr_pure(c, f, prog, pure)
                && func_stmt_pure(a, f, prog, pure)
                && b.as_ref().map_or(true, |x| func_stmt_pure(x, f, prog, pure))
        }
        Stmt::While(c, b) => func_expr_pure(c, f, prog, pure) && func_stmt_pure(b, f, prog, pure),
        Stmt::Do(b, c) => func_stmt_pure(b, f, prog, pure) && func_expr_pure(c, f, prog, pure),
        Stmt::For(i, c, st, b) => {
            i.as_ref().map_or(true, |x| func_stmt_pure(x, f, prog, pure))
                && c.as_ref().map_or(true, |x| func_expr_pure(x, f, prog, pure))
                && st.as_ref().map_or(true, |x| func_stmt_pure(x, f, prog, pure))
                && func_stmt_pure(b, f, prog, pure)
        }
        Stmt::ForIn(v, _, b) => {
            !special_scalar(v) && f.param_index(v).is_some() && func_stmt_pure(b, f, prog, pure)
        }
        Stmt::Switch(e, arms) => {
            func_expr_pure(e, f, prog, pure)
                && arms.iter().all(|(_, stmts)| stmts.iter().all(|st| func_stmt_pure(st, f, prog, pure)))
        }
        Stmt::Print(..)
        | Stmt::Printf(..)
        | Stmt::Next
        | Stmt::NextFile
        | Stmt::Exit(..)
        | Stmt::Delete(..) => false,
    }
}

/// Conservative fixed-point purity summary for user-defined functions: a function is pure
/// only if it performs no I/O, no global/field/array mutations, and only calls pure helpers.
pub(super) fn compute_func_purity(prog: &Program) -> Vec<bool> {
    let n = prog.funcs.len();
    let mut pure = vec![true; n];
    loop {
        let mut changed = false;
        for i in 0..n {
            if pure[i] && !func_stmt_pure(&prog.funcs[i].1.body, &prog.funcs[i].1, prog, &pure) {
                pure[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    pure
}

pub(super) fn expr_can_mutate(e: &Expr, prog: &Program) -> bool {
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Ere(_) | Expr::Var(..) => false,
        Expr::Field(a) | Expr::Group(a) | Expr::Not(a) | Expr::Neg(a) | Expr::Plus(a) => {
            expr_can_mutate(a, prog)
        }
        Expr::Bin(_, a, b)
        | Expr::Cmp(_, a, b)
        | Expr::Concat(a, b)
        | Expr::Match(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b) => expr_can_mutate(a, prog) || expr_can_mutate(b, prog),
        Expr::Cond(a, b, c) => {
            expr_can_mutate(a, prog) || expr_can_mutate(b, prog) || expr_can_mutate(c, prog)
        }
        Expr::Index(_, idx, _) | Expr::In(idx, _) => idx.iter().any(|x| expr_can_mutate(x, prog)),
        Expr::Builtin(name, args) => {
            matches!(
                name.as_str(),
                "sub" | "gsub" | "split" | "patsplit" | "match" | "asort" | "asorti" | "system" | "close" | "fflush" | "rand" | "srand"
            ) || args.iter().any(|x| expr_can_mutate(x, prog))
        }
        Expr::Call(name, args, _) => {
            if name == "\u{0}list" {
                args.iter().any(|x| expr_can_mutate(x, prog))
            } else {
                !prog.func_idx.get(name).is_some_and(|&i| prog.func_pure[i])
                    || args.iter().any(|x| expr_can_mutate(x, prog))
            }
        }
        Expr::Assign(..) | Expr::Incr(..) | Expr::Getline(..) | Expr::IndirectCall(..) => true,
    }
}

#[inline]
pub(super) fn val_as_str<'v>(v: &'v Val, cf: &str, tmp: &'v mut String) -> &'v str {
    match v {
        Val::Uninit => "",
        Val::Str(s) | Val::StrNum(s, _) => s.as_str(),
        Val::Num(n) => {
            *tmp = fmt_num(*n, cf);
            tmp.as_str()
        }
    }
}

#[inline]
pub(super) fn cell_num(c: &Cell) -> f64 {
    match c {
        Cell::Scalar(Val::Num(x) | Val::StrNum(_, x)) => *x,
        Cell::Scalar(Val::Str(s)) => str_to_num(s),
        _ => 0.0,
    }
}

pub(super) fn expr_simple_eq(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Var(x, _), Expr::Var(y, _)) => x == y,
        (Expr::Num(x), Expr::Num(y)) => x.to_bits() == y.to_bits(),
        (Expr::Str(x), Expr::Str(y)) => x == y,
        (Expr::Field(x), Expr::Field(y)) => expr_simple_eq(x, y),
        _ => false,
    }
}

#[derive(Clone)]
pub(super) enum Cell {
    Untyped,
    Scalar(Val),
    Array(Arr),
}

/// Global variables: values in a Vec (AST nodes cache their index, see `Slot`), names in a
/// map for lookups by name. A name, once it has a slot, keeps it (nothing is ever removed;
/// a missing name and an uninitialized scalar behave the same everywhere).
#[derive(Default)]
pub(super) struct Globals {
    pub(super) idx: HashMap<String, u32>,
    pub(super) vals: Vec<Cell>,
}

impl Globals {
    pub(super) fn get(&self, k: &str) -> Option<&Cell> {
        self.idx.get(k).map(|&i| &self.vals[i as usize])
    }
    pub(super) fn get_mut(&mut self, k: &str) -> Option<&mut Cell> {
        match self.idx.get(k) {
            Some(&i) => Some(&mut self.vals[i as usize]),
            None => None,
        }
    }
    pub(super) fn insert(&mut self, k: String, c: Cell) {
        let i = self.slot_of(&k);
        self.vals[i] = c;
    }
    /// the slot for `k`, created (untyped) if needed
    pub(super) fn slot_of(&mut self, k: &str) -> usize {
        if let Some(&i) = self.idx.get(k) {
            return i as usize;
        }
        let i = self.vals.len();
        self.idx.insert(k.to_string(), i as u32);
        self.vals.push(Cell::Untyped);
        i
    }
}

/// Slots of the special variables read per record (fixed at start-up, see `run`).
#[derive(Default, Clone, Copy)]
pub(super) struct Specials {
    pub(super) nr: usize,
    pub(super) fnr: usize,
    pub(super) fs: usize,
    pub(super) fpat: usize,
    pub(super) fieldwidths: usize,
    pub(super) ignorecase: usize,
    pub(super) rs: usize,
    pub(super) rt: usize,
    pub(super) ofs: usize,
    pub(super) ors: usize,
    pub(super) convfmt: usize,
    pub(super) ofmt: usize,
    pub(super) subsep: usize,
    pub(super) rstart: usize,
    pub(super) rlength: usize,
    pub(super) procinfo: usize,
}

pub(super) enum Ctl {
    Next,
    NextFile,
    Exit(i32),
    Return(Val),
    Break,
    Continue,
    Err(String),
}

pub(super) type EResult<T> = Result<T, Ctl>;

pub(super) enum OutTarget {
    Stdout,
    Stderr,
    Stream(usize),
}

pub(super) enum OutStream {
    File(std::io::BufWriter<crate::shell::Stream>),
    Cmd(crate::proc::Child, std::fs::File),
}
