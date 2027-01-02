use super::*;

impl<'a> Interp<'a> {
    /// Peek a side-effect-free non-negative integer key without boxing `Val` or allocating a `String`.
    #[inline]
    pub(super) fn peek_dense_idx(&mut self, e: &Expr) -> Option<usize> {
        match e {
            Expr::Num(f) if *f >= 0.0 && f.fract() == 0.0 && *f < 16_777_216.0 => Some(*f as usize),
            Expr::Var(n, slot) if n != "NF" => {
                let raw = self.resolve_slot(n, slot);
                if let Cell::Scalar(Val::Num(f)) = self.cell_at(raw) {
                    if *f >= 0.0 && f.fract() == 0.0 && *f < 16_777_216.0 {
                        return Some(*f as usize);
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Evaluate an expression to a borrowed `&str` with zero cloning for `$i`, literals, and string vars.
    #[inline]
    pub(super) fn with_expr_str<R>(&mut self, e: &Expr, f: impl FnOnce(&str) -> R) -> EResult<R> {
        match e {
            Expr::Str(lit) => Ok(f(lit.as_str())),
            Expr::Field(fe) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        let s = self.field_str(k as usize);
                        return Ok(f(s));
                    }
                }
                let v = self.eval(e)?;
                let mut tmp = String::new();
                let cf = if matches!(v, Val::Num(_)) { Some(self.convfmt()) } else { None };
                let s = val_as_str(&v, cf.as_deref().map_or("", String::as_str), &mut tmp);
                Ok(f(s))
            }
            Expr::Var(n, slot) if n != "NF" => {
                let raw = self.resolve_slot(n, slot);
                match self.cell_at(raw) {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => {
                        let rc = Rc::clone(s);
                        Ok(f(&rc))
                    }
                    Cell::Untyped | Cell::Scalar(Val::Uninit) => Ok(f("")),
                    Cell::Scalar(Val::Num(nv)) => {
                        let nv = *nv;
                        let cf = self.convfmt();
                        let s = fmt_num(nv, &cf);
                        Ok(f(&s))
                    }
                    Cell::Array(_) => Err(Ctl::Err(format!("attempt to use array `{}' in a scalar context", n))),
                }
            }
            _ => {
                let v = self.eval(e)?;
                let mut tmp = String::new();
                let cf = if matches!(v, Val::Num(_)) { Some(self.convfmt()) } else { None };
                let s = val_as_str(&v, cf.as_deref().map_or("", String::as_str), &mut tmp);
                Ok(f(s))
            }
        }
    }

    /// An expression in numeric context. Same result as `num_of(&self.eval(e)?)`, but `$i`,
    /// globals, array int lookups, binary ops, and literals evaluate in place without boxing `Val`.
    pub(super) fn eval_num(&mut self, e: &Expr) -> EResult<f64> {
        match e {
            Expr::Num(n) => Ok(*n),
            Expr::Var(n, slot) => {
                if n == "NF" {
                    let nf = self.count_nf();
                    return Ok(nf as f64);
                }
                let raw = self.resolve_slot(n, slot);
                let c = self.cell_at_mut(raw);
                if matches!(c, Cell::Array(_)) {
                    return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                }
                if matches!(c, Cell::Untyped) {
                    *c = Cell::Scalar(Val::Uninit);
                    return Ok(0.0);
                }
                Ok(cell_num(c))
            }
            Expr::Field(fe) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        return Ok(str_to_num(self.field_str(k as usize)));
                    }
                }
                Ok(num_of(&self.eval(e)?))
            }
            Expr::Index(n, idx, slot) => {
                if let [ie] = idx.as_slice() {
                    if let Some(di) = self.peek_dense_idx(ie) {
                        let a = self.get_array_at(n, slot)?;
                        let hit = a.borrow().get_int_num(di);
                        return match hit {
                            Some(nv) => Ok(nv),
                            None => {
                                a.borrow_mut().set_int(di, Val::Uninit);
                                Ok(0.0)
                            }
                        };
                    }
                    if let Expr::Field(fe) = ie {
                        if let Expr::Num(kf) = **fe {
                            if kf >= 0.0 {
                                let a = self.get_array_at(n, slot)?;
                                let k = self.field_str(kf as usize);
                                let hit = a.borrow().get_num(k);
                                return match hit {
                                    Some(nv) => Ok(nv),
                                    None => {
                                        a.borrow_mut().set_str(k, Val::Uninit);
                                        Ok(0.0)
                                    }
                                };
                            }
                        }
                    }
                    if let Expr::Var(vn, vslot) = ie {
                        if vn != "NF" {
                            let vraw = self.resolve_slot(vn, vslot);
                            let key_rc = match self.cell_at(vraw) {
                                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(Some(s.clone())),
                                Cell::Untyped | Cell::Scalar(Val::Uninit) => Some(None),
                                _ => None,
                            };
                            if let Some(opt_rc) = key_rc {
                                let ks = opt_rc.as_deref().map_or("", String::as_str);
                                let a = self.get_array_at(n, slot)?;
                                if let Some((hv, hd, ha, hidx)) = self.forin_hint {
                                    if hv == vraw && hd == self.frames.len() && ha == Rc::as_ptr(&a) as usize {
                                        let bm = a.borrow();
                                        if let Some(Some((ek, ev))) = bm.entries.get(hidx) {
                                            if ek.as_ref() == ks {
                                                return Ok(num_of(ev));
                                            }
                                        }
                                    }
                                }
                                let hit = a.borrow().get_num(ks);
                                return match hit {
                                    Some(nv) => Ok(nv),
                                    None => {
                                        a.borrow_mut().set_str(ks, Val::Uninit);
                                        Ok(0.0)
                                    }
                                };
                            }
                        }
                    }
                }
                Ok(num_of(&self.eval(e)?))
            }
            Expr::Bin(op, a, b) => {
                let x = self.eval_num(a)?;
                let y = self.eval_num(b)?;
                arith(op, x, y)
            }
            Expr::Neg(a) => Ok(-self.eval_num(a)?),
            Expr::Plus(a) => self.eval_num(a),
            Expr::Group(x) => self.eval_num(x),
            Expr::Call(name, args, slot) if name != "\u{0}list" => self.call_num(name, args, slot),
            Expr::Builtin(bname, bargs) if bname == "length" => {
                if bargs.is_empty() {
                    self.ensure_record();
                    let s = &self.fields[0];
                    return Ok((if s.is_ascii() { s.len() } else { s.chars().count() }) as f64);
                }
                match &bargs[0] {
                    Expr::Var(vn, vslot) if vn != "NF" => {
                        let raw = self.resolve_slot(vn, vslot);
                        match self.cell_at(raw) {
                            Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => {
                                return Ok((if s.is_ascii() { s.len() } else { s.chars().count() }) as f64);
                            }
                            Cell::Array(a) => return Ok(a.borrow().len() as f64),
                            Cell::Untyped | Cell::Scalar(Val::Uninit) => return Ok(0.0),
                            _ => {}
                        }
                    }
                    Expr::Field(fe) => {
                        if let Expr::Num(k) = **fe {
                            if k >= 0.0 {
                                let s = self.field_str(k as usize);
                                return Ok((if s.is_ascii() { s.len() } else { s.chars().count() }) as f64);
                            }
                        }
                    }
                    Expr::Builtin(inner, iargs)
                        if matches!(inner.as_str(), "tolower" | "toupper") && iargs.len() == 1 =>
                    {
                        let ascii_len = self.with_expr_str(&iargs[0], |st| {
                            if st.is_ascii() { Some(st.len()) } else { None }
                        })?;
                        if let Some(n) = ascii_len {
                            return Ok(n as f64);
                        }
                    }
                    _ => {}
                }
                Ok(num_of(&self.eval(e)?))
            }
            _ => Ok(num_of(&self.eval(e)?)),
        }
    }

    /// Fast self-concatenation (`s = s expr1 expr2 ...` or `a[k] = a[k] expr1 ...`):
    /// mutates the target `Rc<String>` in-place when unique (`Rc::make_mut`), turning O(N²)
    /// loops into amortized O(N). Returns `Ok(Some(val))` if handled, `Ok(None)` to fall back.
    pub(super) fn try_self_concat(&mut self, lv: &Expr, rhs: &Expr, need_val: bool) -> EResult<Option<Val>> {
        if !matches!(rhs, Expr::Concat(..)) {
            return Ok(None);
        }
        let mut parts: Vec<&Expr> = Vec::new();
        flatten_concat(rhs, &mut parts);
        if parts.len() < 2 || parts[1..].iter().any(|p| expr_can_mutate(p, self.prog)) {
            return Ok(None);
        }
        match (lv, parts[0]) {
            (Expr::Var(n, slot), Expr::Var(n2, _)) if n == n2 && !special_scalar(n) => {
                // Ultra-fast single-tail path: `s = s expr` (zero temporary Vec/String allocation)
                if parts.len() == 2 {
                    match parts[1] {
                        Expr::Str(lit) => {
                            let raw = self.resolve_slot(n, slot);
                            let cf = if matches!(self.cell_at(raw), Cell::Scalar(Val::Num(_))) {
                                Some(self.convfmt())
                            } else {
                                None
                            };
                            let c = self.cell_at_mut(raw);
                            if matches!(c, Cell::Untyped) {
                                *c = Cell::Scalar(Val::Uninit);
                            }
                            if let Cell::Scalar(v) = c {
                                append_val_in_place(v, &[lit.as_str()], cf.as_deref().map_or("", String::as_str));
                                return Ok(Some(if need_val { v.clone() } else { Val::Uninit }));
                            }
                            return Ok(None);
                        }
                        tail => {
                            let tv = self.eval(tail)?;
                            let raw = self.resolve_slot(n, slot);
                            let need_cf = matches!(tv, Val::Num(_))
                                || matches!(self.cell_at(raw), Cell::Scalar(Val::Num(_)));
                            let cf = if need_cf { Some(self.convfmt()) } else { None };
                            let cf_s = cf.as_deref().map_or("", String::as_str);
                            let mut tmp = String::new();
                            let ts = val_as_str(&tv, cf_s, &mut tmp);
                            let c = self.cell_at_mut(raw);
                            if matches!(c, Cell::Untyped) {
                                *c = Cell::Scalar(Val::Uninit);
                            }
                            if let Cell::Scalar(v) = c {
                                append_val_in_place(v, &[ts], cf_s);
                                return Ok(Some(if need_val { v.clone() } else { Val::Uninit }));
                            }
                            return Ok(None);
                        }
                    }
                }
                // General pure tail: evaluate tail parts while target still holds its old value
                let cf = self.convfmt();
                let mut evaled: Vec<String> = Vec::with_capacity(parts.len() - 1);
                for &pe in &parts[1..] {
                    match pe {
                        Expr::Str(lit) => evaled.push(lit.clone()),
                        Expr::Field(fe) => {
                            if let Expr::Num(k) = **fe {
                                if k >= 0.0 {
                                    evaled.push(self.field_str(k as usize).to_string());
                                    continue;
                                }
                            }
                            let v = self.eval(pe)?;
                            evaled.push(str_of(&v, &cf));
                        }
                        _ => {
                            let v = self.eval(pe)?;
                            evaled.push(str_of(&v, &cf));
                        }
                    }
                }
                let refs: Vec<&str> = evaled.iter().map(String::as_str).collect();
                let raw = self.resolve_slot(n, slot);
                let c = self.cell_at_mut(raw);
                if matches!(c, Cell::Untyped) {
                    *c = Cell::Scalar(Val::Uninit);
                }
                match c {
                    Cell::Scalar(v) => {
                        append_val_in_place(v, &refs, &cf);
                        Ok(Some(if need_val { v.clone() } else { Val::Uninit }))
                    }
                    Cell::Array(_) | Cell::Untyped => Ok(None),
                }
            }
            (Expr::Index(n, idx, slot), Expr::Index(n2, idx2, _))
                if n == n2
                    && idx.len() == idx2.len()
                    && !idx.iter().any(|x| expr_can_mutate(x, self.prog))
                    && idx.iter().zip(idx2.iter()).all(|(a, b)| expr_simple_eq(a, b)) =>
            {
                let k = self.subscript(idx)?;
                if parts.len() == 2 {
                    let tv = self.eval(parts[1])?;
                    let cf = self.convfmt();
                    let mut tmp = String::new();
                    let ts = val_as_str(&tv, &cf, &mut tmp);
                    let a = self.get_array_at(n, slot)?;
                    let out_v = a.borrow_mut().append_parts(&k, &[ts], &cf);
                    return Ok(Some(if need_val { out_v } else { Val::Uninit }));
                }
                let cf = self.convfmt();
                let mut evaled: Vec<String> = Vec::with_capacity(parts.len() - 1);
                for &pe in &parts[1..] {
                    if let Expr::Str(lit) = pe {
                        evaled.push(lit.clone());
                    } else {
                        let v = self.eval(pe)?;
                        evaled.push(str_of(&v, &cf));
                    }
                }
                let refs: Vec<&str> = evaled.iter().map(String::as_str).collect();
                let a = self.get_array_at(n, slot)?;
                let out_v = a.borrow_mut().append_parts(&k, &refs, &cf);
                Ok(Some(if need_val { out_v } else { Val::Uninit }))
            }
            _ => Ok(None),
        }
    }

    #[inline]
    fn cached_numeric_var(&self, name: &str, slot: &Slot) -> Option<f64> {
        if name == "NF" {
            return None;
        }
        let raw = slot.0.get();
        if raw == u32::MAX {
            return None;
        }
        let cell = if (raw & LOCAL_BIT) != 0 {
            self.frames.last()?.cells.get((raw & !LOCAL_BIT) as usize)?
        } else {
            self.globals.vals.get(raw as usize)?
        };
        match cell {
            Cell::Scalar(Val::Num(x) | Val::StrNum(_, x)) => Some(*x),
            Cell::Scalar(Val::Uninit) => Some(0.0),
            _ => None,
        }
    }

    #[inline]
    fn try_cmp_field(&mut self, op: &str, a: &Expr, b: &Expr) -> Option<bool> {
        let cmp_ord = |op: &str, ord: std::cmp::Ordering| -> bool {
            use std::cmp::Ordering::*;
            match op {
                "<" => ord == Less,
                "<=" => ord != Greater,
                ">" => ord == Greater,
                ">=" => ord != Less,
                "==" => ord == Equal,
                _ => ord != Equal,
            }
        };
        match (a, b) {
            (Expr::Field(fe), Expr::Num(y)) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        if let Some(x) = looks_numeric(self.field_str(k as usize)) {
                            return Some(cmp_num(op, x, *y));
                        }
                    }
                }
            }
            (Expr::Num(x), Expr::Field(fe)) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        if let Some(y) = looks_numeric(self.field_str(k as usize)) {
                            return Some(cmp_num(op, *x, y));
                        }
                    }
                }
            }
            (Expr::Field(fe), Expr::Str(lit)) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        let ic = self.icase();
                        let fs = self.field_str(k as usize);
                        let ord = if ic { cmp_str_icase(fs, lit.as_str()) } else { fs.cmp(lit.as_str()) };
                        return Some(cmp_ord(op, ord));
                    }
                }
            }
            (Expr::Str(lit), Expr::Field(fe)) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        let ic = self.icase();
                        let fs = self.field_str(k as usize);
                        let ord = if ic { cmp_str_icase(lit.as_str(), fs) } else { lit.as_str().cmp(fs) };
                        return Some(cmp_ord(op, ord));
                    }
                }
            }
            _ => {}
        }
        None
    }

    /// Evaluate a condition expression directly to `bool` without boxing `Val`.
    #[inline]
    pub(super) fn eval_cond(&mut self, e: &Expr) -> EResult<bool> {
        match e {
            Expr::Cmp(op, a, b) => {
                // Fast path: `i < 10000000` or `n < 2` on cached numeric global or local slots
                if let Expr::Var(na, sa) = &**a {
                    if let Some(x) = self.cached_numeric_var(na, sa) {
                        match &**b {
                            Expr::Num(y) => return Ok(cmp_num(op, x, *y)),
                            Expr::Var(nb, sb) => {
                                if let Some(y) = self.cached_numeric_var(nb, sb) {
                                    return Ok(cmp_num(op, x, y));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(r) = self.try_cmp_field(op, a, b) {
                    return Ok(r);
                }
                let v = self.eval(e)?;
                Ok(truthy(&v))
            }
            Expr::Ere(i) => self.ere_matches_record(*i),
            Expr::Match(neg, a, b) => self.eval_match(*neg, a, b),
            Expr::And(a, b) => Ok(self.eval_cond(a)? && self.eval_cond(b)?),
            Expr::Or(a, b) => Ok(self.eval_cond(a)? || self.eval_cond(b)?),
            Expr::Not(a) => Ok(!self.eval_cond(a)?),
            Expr::Group(a) => self.eval_cond(a),
            _ => Ok(truthy(&self.eval(e)?)),
        }
    }

    pub(super) fn eval(&mut self, e: &Expr) -> EResult<Val> {
        Ok(match e {
            Expr::Num(n) => Val::Num(*n),
            Expr::Str(s) => val_str_ref(s),
            Expr::Ere(i) => Val::Num(self.ere_matches_record(*i)? as i32 as f64),
            Expr::Var(n, slot) => self.get_var_at(n, slot)?,
            Expr::Field(i) => {
                let n = self.eval_num(i)?;
                if n < 0.0 {
                    return Err(Ctl::Err(format!("attempt to access field {}", n)));
                }
                self.get_field(n as usize)
            }
            Expr::Index(n, idx, slot) => {
                if let [ie] = idx.as_slice() {
                    if let Some(di) = self.peek_dense_idx(ie) {
                        let a = self.get_array_at(n, slot)?;
                        let v = a.borrow().get_int_val(di);
                        return Ok(match v {
                            Some(v) => v,
                            None => {
                                a.borrow_mut().set_int(di, Val::Uninit);
                                Val::Uninit
                            }
                        });
                    }
                    if let Expr::Field(fe) = ie {
                        if let Expr::Num(kf) = **fe {
                            if kf >= 0.0 {
                                let a = self.get_array_at(n, slot)?;
                                let k = self.field_str(kf as usize);
                                let v = a.borrow().get_val(k);
                                return Ok(match v {
                                    Some(v) => v,
                                    None => {
                                        a.borrow_mut().set_str(k, Val::Uninit);
                                        Val::Uninit
                                    }
                                });
                            }
                        }
                    }
                    if let Expr::Var(vn, vslot) = ie {
                        if vn != "NF" {
                            let vraw = self.resolve_slot(vn, vslot);
                            let key_rc = match self.cell_at(vraw) {
                                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(Some(s.clone())),
                                Cell::Untyped | Cell::Scalar(Val::Uninit) => Some(None),
                                _ => None,
                            };
                            if let Some(opt_rc) = key_rc {
                                let ks = opt_rc.as_deref().map_or("", String::as_str);
                                let a = self.get_array_at(n, slot)?;
                                if let Some((hv, hd, ha, hidx)) = self.forin_hint {
                                    if hv == vraw && hd == self.frames.len() && ha == Rc::as_ptr(&a) as usize {
                                        let bm = a.borrow();
                                        if let Some(Some((ek, ev))) = bm.entries.get(hidx) {
                                            if ek.as_ref() == ks {
                                                return Ok(ev.clone());
                                            }
                                        }
                                    }
                                }
                                let v = a.borrow().get_val(ks);
                                return Ok(match v {
                                    Some(v) => v,
                                    None => {
                                        a.borrow_mut().set_str(ks, Val::Uninit);
                                        Val::Uninit
                                    }
                                });
                            }
                        }
                    }
                }
                let mut key_buf = std::mem::take(&mut self.sub_buf);
                let r = self.fill_subscript(idx, &mut key_buf);
                if let Err(e) = r {
                    self.sub_buf = key_buf;
                    return Err(e);
                }
                let a = self.get_array_at(n, slot)?;
                let v = a.borrow().get_val(&key_buf);
                let res = match v {
                    Some(v) => v,
                    None => {
                        a.borrow_mut().set_str(&key_buf, Val::Uninit);
                        Val::Uninit
                    }
                };
                self.sub_buf = key_buf;
                res
            }
            Expr::Group(e) => self.eval(e)?,
            Expr::Assign(op, lv, rhs) => {
                if *op != "=" {
                    let r = self.eval_num(rhs)?;
                    // `s += x` on a global or local scalar: update `f64` slot directly in place.
                    if let Expr::Var(n, slot) = &**lv {
                        if n != "NF" {
                            let raw = self.resolve_slot(n, slot);
                            if matches!(self.cell_at(raw), Cell::Array(_)) {
                                return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                            }
                            self.on_special_raw_write(raw);
                            let old = cell_num(self.cell_at(raw));
                            let nv = arith(&op[..1], old, r)?;
                            *self.cell_at_mut(raw) = Cell::Scalar(Val::Num(nv));
                            return Ok(Val::Num(nv));
                        }
                    }
                    // `a[k] += x`: borrowed-key & dense-int single lookup fast paths
                    if let Expr::Index(n, idx, slot) = &**lv {
                        if let [ie] = idx.as_slice() {
                            if let Expr::Field(fe) = ie {
                                if let Expr::Num(kf) = **fe {
                                    if kf >= 0.0 {
                                        if *op == "+=" {
                                            let (_, nv) = self.add_num_array_field(n, slot, kf as usize, r)?;
                                            return Ok(Val::Num(nv));
                                        }
                                        if *op == "-=" {
                                            let (_, nv) = self.add_num_array_field(n, slot, kf as usize, -r)?;
                                            return Ok(Val::Num(nv));
                                        }
                                        let a = self.get_array_at(n, slot)?;
                                        let k = self.field_str(kf as usize);
                                        let nv = a.borrow_mut().update_num(k, &op[..1], r)?;
                                        return Ok(Val::Num(nv));
                                    }
                                }
                            }
                            if let Some(di) = self.peek_dense_idx(ie) {
                                let a = self.get_array_at(n, slot)?;
                                let nv = a.borrow_mut().update_num_int(di, &op[..1], r)?;
                                return Ok(Val::Num(nv));
                            }
                        }
                        let mut key_buf = std::mem::take(&mut self.sub_buf);
                        let res = self.fill_subscript(idx, &mut key_buf);
                        if let Err(e) = res {
                            self.sub_buf = key_buf;
                            return Err(e);
                        }
                        let a = self.get_array_at(n, slot)?;
                        let nv = a.borrow_mut().update_num(&key_buf, &op[..1], r);
                        self.sub_buf = key_buf;
                        return Ok(Val::Num(nv?));
                    }
                    let l = self.eval_num(lv)?;
                    let v = Val::Num(arith(&op[..1], l, r)?);
                    return self.assign(lv, v);
                }
                if let Some(v) = self.try_self_concat(lv, rhs, true)? {
                    return Ok(v);
                }
                let r = self.eval(rhs)?;
                self.assign(lv, r)?
            }
            Expr::Cond(c, a, b) => {
                if self.eval_cond(c)? {
                    self.eval(a)?
                } else {
                    self.eval(b)?
                }
            }
            Expr::And(a, b) => Val::Num((self.eval_cond(a)? && self.eval_cond(b)?) as i32 as f64),
            Expr::Or(a, b) => Val::Num((self.eval_cond(a)? || self.eval_cond(b)?) as i32 as f64),
            Expr::Not(a) => Val::Num((!self.eval_cond(a)?) as i32 as f64),
            Expr::Neg(a) => Val::Num(-self.eval_num(a)?),
            Expr::Plus(a) => Val::Num(self.eval_num(a)?),
            Expr::Bin(op, a, b) => {
                let x = self.eval_num(a)?;
                let y = self.eval_num(b)?;
                Val::Num(arith(op, x, y)?)
            }
            Expr::Cmp(op, a, b) => {
                if let Some(r) = self.try_cmp_field(op, a, b) {
                    return Ok(Val::Num(r as i32 as f64));
                }
                let x = self.eval(a)?;
                let y = self.eval(b)?;
                let numeric = |v: &Val| matches!(v, Val::Num(_) | Val::StrNum(..) | Val::Uninit);
                let ord = if numeric(&x) && numeric(&y) {
                    num_of(&x).partial_cmp(&num_of(&y)).unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    let cf = self.convfmt();
                    let sx = str_of(&x, &cf);
                    let sy = str_of(&y, &cf);
                    if self.icase() {
                        cmp_str_icase(&sx, &sy)
                    } else {
                        sx.cmp(&sy)
                    }
                };
                use std::cmp::Ordering::*;
                let r = match *op {
                    "<" => ord == Less,
                    "<=" => ord != Greater,
                    ">" => ord == Greater,
                    ">=" => ord != Less,
                    "==" => ord == Equal,
                    _ => ord != Equal,
                };
                Val::Num(r as i32 as f64)
            }
            Expr::Concat(a, b) => {
                // Zero-intermediate-alloc fast path for `LIT expr` (e.g. `"k" ((i*7919)%50000)`).
                if let Expr::Str(lit) = &**a {
                    let y = self.eval(b)?;
                    let mut s = String::with_capacity(lit.len() + 20);
                    s.push_str(lit);
                    match &y {
                        Val::Str(ys) | Val::StrNum(ys, _) => s.push_str(ys),
                        Val::Uninit => {}
                        Val::Num(n) => {
                            let cf = self.convfmt();
                            push_num_fast(&mut s, *n, &cf);
                        }
                    }
                    return Ok(val_str(s));
                }
                let cf = self.convfmt();
                let mut x = self.eval(a)?;
                let y = self.eval(b)?;
                if let Val::Str(ref mut rc) = x {
                    if Rc::strong_count(rc) == 1 {
                        let s = Rc::make_mut(rc);
                        match &y {
                            Val::Str(ys) | Val::StrNum(ys, _) => s.push_str(ys),
                            Val::Uninit => {}
                            Val::Num(n) => push_num_fast(s, *n, &cf),
                        }
                        return Ok(x);
                    }
                }
                let mut s = str_of(&x, &cf);
                match &y {
                    Val::Str(ys) | Val::StrNum(ys, _) => s.push_str(ys),
                    Val::Uninit => {}
                    Val::Num(n) => push_num_fast(&mut s, *n, &cf),
                }
                val_str(s)
            }
            Expr::Match(neg, a, b) => Val::Num(self.eval_match(*neg, a, b)? as i32 as f64),
            Expr::In(keys, arr) => {
                let has = if let [ke] = keys.as_slice() {
                    if let Expr::Field(fe) = ke {
                        if let Expr::Num(kf) = **fe {
                            if kf >= 0.0 {
                                let a = self.get_array(arr)?;
                                let k = self.field_str(kf as usize);
                                let h = a.borrow().contains_key(k);
                                return Ok(Val::Num(h as i32 as f64));
                            }
                        }
                    }
                    if let Some(di) = self.peek_dense_idx(ke) {
                        let a = self.get_array(arr)?;
                        let h = a.borrow().contains_int(di);
                        return Ok(Val::Num(h as i32 as f64));
                    }
                    let k = self.subscript(keys)?;
                    let a = self.get_array(arr)?;
                    let h = a.borrow().contains_key(k.as_str());
                    h
                } else {
                    let mut key_buf = std::mem::take(&mut self.sub_buf);
                    let r = self.fill_subscript(keys, &mut key_buf);
                    if let Err(e) = r {
                        self.sub_buf = key_buf;
                        return Err(e);
                    }
                    let a = self.get_array(arr)?;
                    let h = a.borrow().contains_key(key_buf.as_str());
                    self.sub_buf = key_buf;
                    h
                };
                Val::Num(has as i32 as f64)
            }
            Expr::Incr(pre, d, lv) => {
                // `i++` on a global or local scalar: update f64 slot directly in place
                if let Expr::Var(n, slot) = &**lv {
                    if n != "NF" {
                        let raw = self.resolve_slot(n, slot);
                        if matches!(self.cell_at(raw), Cell::Array(_)) {
                            return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                        }
                        self.on_special_raw_write(raw);
                        let old = cell_num(self.cell_at(raw));
                        let new = old + *d as f64;
                        *self.cell_at_mut(raw) = Cell::Scalar(Val::Num(new));
                        return Ok(Val::Num(if *pre { new } else { old }));
                    }
                }
                // `c[$1]++` / `c[$1,$2]++`: borrowed key, one map access
                if let Expr::Index(n, idx, slot) = &**lv {
                    if let [Expr::Field(fe)] = idx.as_slice() {
                        if let Expr::Num(kf) = **fe {
                            if kf >= 0.0 {
                                let (old, new) = self.add_num_array_field(n, slot, kf as usize, *d as f64)?;
                                return Ok(Val::Num(if *pre { new } else { old }));
                            }
                        }
                    }
                    let mut key_buf = std::mem::take(&mut self.sub_buf);
                    let r = self.fill_subscript(idx, &mut key_buf);
                    if let Err(e) = r {
                        self.sub_buf = key_buf;
                        return Err(e);
                    }
                    let a = self.get_array_at(n, slot)?;
                    let (old, new) = a.borrow_mut().add_num(&key_buf, *d as f64);
                    self.sub_buf = key_buf;
                    return Ok(Val::Num(if *pre { new } else { old }));
                }
                let old = self.eval_num(lv)?;
                let new = old + *d as f64;
                self.assign(lv, Val::Num(new))?;
                Val::Num(if *pre { new } else { old })
            }
            Expr::Call(name, args, slot) => {
                if name == "\u{0}list" {
                    // (a, b) outside `in`: concatenate with SUBSEP like gawk's grouping
                    let k = self.subscript(args)?;
                    return Ok(val_str(k));
                }
                self.call(name, args, slot)?
            }
            Expr::IndirectCall(target, args) => {
                let tv = self.eval(target)?;
                let cf = self.convfmt();
                let fname = str_of(&tv, &cf);
                if fname.is_empty() {
                    return Err(Ctl::Err("indirect call requires non-empty function name".into()));
                }
                if self.prog.func_idx.contains_key(&fname) {
                    let tmp_slot = Slot::new();
                    self.call(&fname, args, &tmp_slot)?
                } else if BUILTINS.contains(&fname.as_str()) {
                    self.builtin(&fname, args)?
                } else {
                    return Err(Ctl::Err(format!("function `{}' not defined", fname)));
                }
            }
            Expr::Builtin(name, args) => self.builtin(name, args)?,
            Expr::Getline(var, src, is_cmd) => self.getline(var.as_deref(), src.as_deref(), *is_cmd)?,
        })
    }

    #[inline]
    fn single_return_expr(body: &Stmt) -> Option<&Expr> {
        match body {
            Stmt::Return(Some(e)) => Some(e),
            Stmt::Block(v) if v.len() == 1 => match &v[0] {
                Stmt::Return(Some(e)) => Some(e),
                _ => None,
            },
            _ => None,
        }
    }

    fn resolve_func_idx(&self, name: &str, slot: &Slot) -> EResult<usize> {
        let c = slot.0.get();
        if c != u32::MAX {
            Ok(c as usize)
        } else {
            let Some(&idx) = self.prog.func_idx.get(name) else {
                return Err(Ctl::Err(format!("function `{}' not defined", name)));
            };
            slot.0.set(idx as u32);
            Ok(idx)
        }
    }

    fn push_call_frame(&mut self, fi: usize, args: &[Expr]) -> EResult<Vec<(usize, String)>> {
        if self.frames.len() > 256 {
            return Err(Ctl::Err("function call nesting too deep".into()));
        }
        let nparams = self.prog.funcs[fi].1.params.len();
        let mut cells = self.frame_pool.pop().unwrap_or_default();
        cells.clear();
        if cells.capacity() < nparams {
            cells.reserve(nparams - cells.len());
        }
        let mut back: Vec<(usize, String)> = Vec::new();
        for i in 0..nparams {
            let cell = match args.get(i) {
                Some(Expr::Var(n, vslot)) => {
                    if n == "NF" {
                        let nf = self.count_nf();
                        Cell::Scalar(Val::Num(nf as f64))
                    } else {
                        let raw = self.resolve_slot(n, vslot);
                        match self.cell_at(raw) {
                            Cell::Array(a) => Cell::Array(a.clone()),
                            Cell::Untyped if !special_scalar(n) => {
                                back.push((i, n.clone()));
                                Cell::Untyped
                            }
                            Cell::Scalar(v) => Cell::Scalar(v.clone()),
                            Cell::Untyped => Cell::Scalar(Val::Uninit),
                        }
                    }
                }
                Some(e) => Cell::Scalar(self.eval(e)?),
                None => Cell::Untyped,
            };
            cells.push(cell);
        }
        self.frames.push(Frame { func: self.prog.funcs[fi].1.clone(), cells });
        Ok(back)
    }

    fn pop_call_frame(&mut self, back: Vec<(usize, String)>) {
        let mut frame = self.frames.pop().unwrap();
        if !back.is_empty() {
            for (pi, n) in back {
                if let Some(Cell::Array(a)) = frame.cells.get(pi) {
                    if let Some(fr) = self.frames.last_mut() {
                        if let Some(c) = fr.get_mut(&n) {
                            *c = Cell::Array(a.clone());
                            continue;
                        }
                    }
                    self.globals.insert(n, Cell::Array(a.clone()));
                }
            }
        }
        frame.cells.clear();
        if self.frame_pool.len() < 64 {
            self.frame_pool.push(frame.cells);
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], slot: &Slot) -> EResult<Val> {
        let fi = self.resolve_func_idx(name, slot)?;
        let back = self.push_call_frame(fi, args)?;
        let body = &self.prog.funcs[fi].1.body;
        let out = if let Some(ret_e) = Self::single_return_expr(body) {
            self.eval(ret_e)
        } else {
            match self.exec(body) {
                Ok(()) => Ok(Val::Uninit),
                Err(Ctl::Return(v)) => Ok(v),
                Err(e) => Err(e),
            }
        };
        self.pop_call_frame(back);
        out
    }

    fn call_num(&mut self, name: &str, args: &[Expr], slot: &Slot) -> EResult<f64> {
        let fi = self.resolve_func_idx(name, slot)?;
        let back = self.push_call_frame(fi, args)?;
        let body = &self.prog.funcs[fi].1.body;
        let out = if let Some(ret_e) = Self::single_return_expr(body) {
            self.eval_num(ret_e)
        } else {
            match self.exec(body) {
                Ok(()) => Ok(0.0),
                Err(Ctl::Return(v)) => Ok(num_of(&v)),
                Err(e) => Err(e),
            }
        };
        self.pop_call_frame(back);
        out
    }

    fn call_sort_cmp(&mut self, fi: usize, i1: &str, v1: &Val, i2: &str, v2: &Val) -> EResult<std::cmp::Ordering> {
        if self.frames.len() > 256 {
            return Err(Ctl::Err("function call nesting too deep".into()));
        }
        let nparams = self.prog.funcs[fi].1.params.len();
        let mut cells = self.frame_pool.pop().unwrap_or_default();
        cells.clear();
        if cells.capacity() < nparams {
            cells.reserve(nparams - cells.len());
        }
        for pi in 0..nparams {
            let cell = match pi {
                0 => Cell::Scalar(val_str_ref(i1)),
                1 => Cell::Scalar(v1.clone()),
                2 => Cell::Scalar(val_str_ref(i2)),
                3 => Cell::Scalar(v2.clone()),
                _ => Cell::Untyped,
            };
            cells.push(cell);
        }
        self.frames.push(Frame { func: self.prog.funcs[fi].1.clone(), cells });
        let body = &self.prog.funcs[fi].1.body;
        let raw_out: EResult<f64> = if let Some(ret_e) = Self::single_return_expr(body) {
            self.eval_num(ret_e)
        } else {
            match self.exec(body) {
                Ok(()) => Ok(0.0),
                Err(Ctl::Return(v)) => Ok(num_of(&v)),
                Err(e) => Err(e),
            }
        };
        let mut frame = self.frames.pop().unwrap();
        frame.cells.clear();
        if self.frame_pool.len() < 64 {
            self.frame_pool.push(frame.cells);
        }
        let n = match raw_out {
            Ok(v) => v,
            Err(Ctl::Exit(_)) => return Err(Ctl::Err("fatal: `exit' cannot be called in the current context".into())),
            Err(e) => return Err(e),
        };
        Ok(if n < 0.0 {
            std::cmp::Ordering::Less
        } else if n > 0.0 {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        })
    }

    pub(super) fn sort_entries_by_user_fn<T>(
        &mut self,
        fi: usize,
        items: Vec<T>,
        key_val: impl Fn(&T) -> (&str, &Val),
    ) -> EResult<Vec<T>> {
        let len = items.len();
        if len <= 1 {
            return Ok(items);
        }
        let mut cur: Vec<Option<T>> = items.into_iter().map(Some).collect();
        let mut next: Vec<Option<T>> = (0..len).map(|_| None).collect();
        let mut width = 1usize;
        while width < len {
            let mut left = 0usize;
            while left < len {
                let mid = left.saturating_add(width).min(len);
                let right = mid.saturating_add(width).min(len);
                let (mut l, mut r, mut out) = (left, mid, left);
                while l < mid && r < right {
                    let ord = {
                        let (k1, v1) = key_val(cur[l].as_ref().unwrap());
                        let (k2, v2) = key_val(cur[r].as_ref().unwrap());
                        self.call_sort_cmp(fi, k1, v1, k2, v2)?
                    };
                    if ord != std::cmp::Ordering::Greater {
                        next[out] = cur[l].take();
                        l += 1;
                    } else {
                        next[out] = cur[r].take();
                        r += 1;
                    }
                    out += 1;
                }
                while l < mid {
                    next[out] = cur[l].take();
                    l += 1;
                    out += 1;
                }
                while r < right {
                    next[out] = cur[r].take();
                    r += 1;
                    out += 1;
                }
                left = right;
            }
            std::mem::swap(&mut cur, &mut next);
            width = width.saturating_mul(2);
        }
        Ok(cur.into_iter().map(|x| x.unwrap()).collect())
    }

    fn builtin(&mut self, name: &str, args: &[Expr]) -> EResult<Val> {
        if name == "length" {
            let char_len = |s: &str| crate::shell::logical_char_count(s);
            if args.is_empty() {
                self.ensure_record();
                return Ok(Val::Num(char_len(&self.fields[0]) as f64));
            }
            match &args[0] {
                Expr::Str(lit) => return Ok(Val::Num(char_len(lit) as f64)),
                Expr::Field(fe) => {
                    if let Expr::Num(k) = **fe {
                        if k >= 0.0 {
                            return Ok(Val::Num(char_len(self.field_str(k as usize)) as f64));
                        }
                    }
                }
                Expr::Var(n, slot) if n != "NF" => {
                    let raw = self.resolve_slot(n, slot);
                    match self.cell_at(raw) {
                        Cell::Array(a) => return Ok(Val::Num(a.borrow().len() as f64)),
                        Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => {
                            return Ok(Val::Num(char_len(s) as f64));
                        }
                        Cell::Untyped | Cell::Scalar(Val::Uninit) => return Ok(Val::Num(0.0)),
                        Cell::Scalar(Val::Num(_)) => {}
                    }
                }
                Expr::Builtin(cname, cargs) => {
                    if (cname == "tolower" || cname == "toupper") && cargs.len() == 1 {
                        let is_lower = cname == "tolower";
                        let n = self.with_expr_str(&cargs[0], |st| {
                            if st.is_ascii() {
                                st.len()
                            } else if is_lower {
                                crate::shell::logical_char_count(&st.to_lowercase())
                            } else {
                                crate::shell::logical_char_count(&st.to_uppercase())
                            }
                        })?;
                        return Ok(Val::Num(n as f64));
                    }
                    if cname == "substr" && !cargs.is_empty() {
                        let e0 = &cargs[0];
                        let e0_owned = if expr_can_mutate(e0, self.prog) {
                            Some(self.with_expr_str(e0, |s| s.to_string())?)
                        } else {
                            None
                        };
                        let m = match cargs.get(1) { Some(e) => self.eval_num(e)?, None => 0.0 };
                        let start = if m.is_nan() || m < 1.0 { 1.0 } else { m.trunc() };
                        let len = if let Some(e2) = cargs.get(2) {
                            let l = self.eval_num(e2)?;
                            if !(l >= 1.0) {
                                return Ok(Val::Num(0.0));
                            }
                            l.trunc()
                        } else {
                            f64::INFINITY
                        };
                        let len_fn = |st: &str| -> usize {
                            let total = char_len(st);
                            if start > total as f64 {
                                return 0;
                            }
                            let rem = total - (start as usize - 1);
                            if len >= rem as f64 { rem } else { len as usize }
                        };
                        let n = match e0_owned {
                            Some(ref st) => len_fn(st),
                            None => self.with_expr_str(e0, len_fn)?,
                        };
                        return Ok(Val::Num(n as f64));
                    }
                }
                _ => {}
            }
            let v = self.eval(&args[0])?;
            let mut tmp = String::new();
            let cf = if matches!(v, Val::Num(_)) { Some(self.convfmt()) } else { None };
            let st = val_as_str(&v, cf.as_deref().map_or("", String::as_str), &mut tmp);
            return Ok(Val::Num(char_len(st) as f64));
        }
        match name {
            "substr" => {
                let Some(e0) = args.first() else { return Ok(val_str_ref("")); };
                let e0_owned = if expr_can_mutate(e0, self.prog) {
                    Some(self.with_expr_str(e0, |s| s.to_string())?)
                } else {
                    None
                };
                let m = match args.get(1) { Some(e) => self.eval_num(e)?, None => 0.0 };
                let start = if m.is_nan() || m < 1.0 { 1.0 } else { m.trunc() };
                let len = if let Some(e2) = args.get(2) {
                    let l = self.eval_num(e2)?;
                    if !(l >= 1.0) {
                        return Ok(val_str_ref(""));
                    }
                    l.trunc()
                } else {
                    f64::INFINITY
                };
                let slice_fn = |st: &str| {
                    if st.is_ascii() {
                        let n = st.len();
                        if start > n as f64 {
                            return val_str_ref("");
                        }
                        let skip = start as usize - 1;
                        let end = if len >= n as f64 { n } else { skip.saturating_add(len as usize).min(n) };
                        return val_str(st[skip..end].to_string());
                    }
                    let nchars = crate::shell::logical_char_count(st) as f64;
                    if start > nchars {
                        val_str_ref("")
                    } else {
                        let skip = start as usize - 1;
                        let take = if len >= nchars { usize::MAX } else { len as usize };
                        val_str(crate::shell::logical_char_slice(st, skip, take))
                    }
                };
                return match e0_owned {
                    Some(ref st) => Ok(slice_fn(st)),
                    None => self.with_expr_str(e0, slice_fn),
                };
            }
            "index" => {
                if args.len() < 2 {
                    return Ok(Val::Num(0.0));
                }
                let ic = self.icase();
                if !ic {
                    if let Expr::Str(needle) = &args[1] {
                        let nb = needle.as_bytes();
                        let found = self.with_expr_str(&args[0], |hay| {
                            if nb.is_empty() {
                                return 1usize;
                            }
                            let hb = hay.as_bytes();
                            let pos = if nb.len() == 1 {
                                memchr::memchr(nb[0], hb)
                            } else if hb.len() <= 256 && nb.len() <= 16 {
                                let b0 = nb[0];
                                let rest = &nb[1..];
                                let mut p = 0usize;
                                let mut hit = None;
                                while p + nb.len() <= hb.len() {
                                    let Some(rel) = memchr::memchr(b0, &hb[p..hb.len() - rest.len()]) else {
                                        break;
                                    };
                                    let idx = p + rel;
                                    if &hb[idx + 1..idx + nb.len()] == rest {
                                        hit = Some(idx);
                                        break;
                                    }
                                    p = idx + 1;
                                }
                                hit
                            } else {
                                memchr::memmem::find(hb, nb)
                            };
                            match pos {
                                Some(p) if hay.as_bytes()[..p].is_ascii() => p + 1,
                                Some(p) => hay[..p].chars().count() + 1,
                                None => 0,
                            }
                        })?;
                        return Ok(Val::Num(found as f64));
                    }
                }
                let a = self.with_expr_str(&args[0], |s| s.to_string())?;
                let b = self.with_expr_str(&args[1], |s| s.to_string())?;
                let found = if ic {
                    let al = if a.is_ascii() { a.to_ascii_lowercase() } else { a.to_lowercase() };
                    let bl = if b.is_ascii() { b.to_ascii_lowercase() } else { b.to_lowercase() };
                    memchr::memmem::find(al.as_bytes(), bl.as_bytes()).map(|p| {
                        if al.is_ascii() { p + 1 } else { al[..p].chars().count() + 1 }
                    })
                } else {
                    memchr::memmem::find(a.as_bytes(), b.as_bytes()).map(|p| {
                        if a.is_ascii() { p + 1 } else { a[..p].chars().count() + 1 }
                    })
                };
                return Ok(Val::Num(found.unwrap_or(0) as f64));
            }
            "tolower" => {
                let Some(e0) = args.first() else { return Ok(val_str_ref("")); };
                return self.with_expr_str(e0, |st| {
                    if st.is_ascii() {
                        val_str(st.to_ascii_lowercase())
                    } else {
                        val_str(st.to_lowercase())
                    }
                });
            }
            "toupper" => {
                let Some(e0) = args.first() else { return Ok(val_str_ref("")); };
                return self.with_expr_str(e0, |st| {
                    if st.is_ascii() {
                        val_str(st.to_ascii_uppercase())
                    } else {
                        val_str(st.to_uppercase())
                    }
                });
            }
            _ => {}
        }
        let cf = self.convfmt();
        macro_rules! s {
            ($i:expr) => {{
                let v = match args.get($i) {
                    Some(e) => self.eval(e)?,
                    None => Val::Uninit,
                };
                str_of(&v, &cf)
            }};
        }
        macro_rules! n {
            ($i:expr) => {{
                let v = match args.get($i) {
                    Some(e) => self.eval(e)?,
                    None => Val::Uninit,
                };
                num_of(&v)
            }};
        }
        Ok(match name {
            "split" => {
                let (arr_name, arr_slot) = match args.get(1) {
                    Some(Expr::Var(n, sl)) => (n.as_str(), sl),
                    _ => return Err(Ctl::Err("split: second argument is not an array".into())),
                };
                let sep_arr = match args.get(3) {
                    Some(Expr::Var(n, sl)) => Some((n.as_str(), sl)),
                    Some(_) => return Err(Ctl::Err("split: fourth argument is not an array".into())),
                    None => None,
                };
                if self.csv && args.len() == 2 {
                    let parts = csv_fields(&s!(0));
                    let n = parts.len();
                    let arr = self.get_array_at(arr_name, arr_slot)?;
                    arr.borrow_mut().set_from_1based_vals(parts.iter().map(|p| strnum(p)).collect());
                    return Ok(Val::Num(n as f64));
                }
                // Fast path: 2-, 3-, or 4-arg split (single-byte, " " w/o seps, ASCII char-class LUT, or regex).
                // Populates OrdMap directly in place via prepare_seq/put_seq_part/finish_seq without Vec<String>.
                {
                    let is_ere = matches!(args.get(2), Some(Expr::Ere(_)));
                    let pat_owned: String;
                    let pat_rc: Rc<String>;
                    let pat: &str = if let Some(Expr::Ere(ei)) = args.get(2) {
                        self.prog.regexes[*ei].as_str()
                    } else if let Some(Expr::Str(lit)) = args.get(2) {
                        lit.as_str()
                    } else if args.len() > 2 {
                        pat_owned = s!(2);
                        &pat_owned
                    } else {
                        pat_rc = self.sget_slot(self.sp.fs);
                        pat_rc.as_str()
                    };
                    let ic = self.icase();
                    let simple_delim = if !is_ere && pat == " " {
                        if sep_arr.is_none() { Some(None) } else { None }
                    } else if pat.len() == 1 && (!is_ere || !b"^$.[]|()*+?{\\".contains(&pat.as_bytes()[0])) {
                        let b = pat.as_bytes()[0];
                        if b < 0x80 {
                            Some(Some(b))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let is_field0 = matches!(
                        args.first(),
                        Some(Expr::Field(fe)) if matches!(**fe, Expr::Num(k) if k == 0.0)
                    );
                    if let Some(delim_opt) = simple_delim {
                        if is_field0 {
                            self.ensure_record();
                        }
                        let st_owned = if is_field0 { String::new() } else { s!(0) };
                        let a = self.get_array_at(arr_name, arr_slot)?;
                        let sa_opt = match sep_arr {
                            Some((sn, sslot)) => Some(self.get_array_at(sn, sslot)?),
                            None => None,
                        };
                        let aliased = sa_opt.as_ref().is_some_and(|sa| Rc::ptr_eq(&a, sa));
                        if !aliased {
                            let st: &str = if is_field0 { &self.fields[0] } else { &st_owned };
                            let mut m = a.borrow_mut();
                            if sa_opt.is_none() && st.len() <= u32::MAX as usize {
                                let cnt = match delim_opt {
                                    None => m.set_lazy_split_ws(st),
                                    Some(b) => m.set_lazy_split_byte(st, b),
                                };
                                return Ok(Val::Num(cnt as f64));
                            }
                            let prev_seq = m.prepare_seq();
                            if st.is_empty() {
                                m.finish_seq(0, prev_seq);
                                if let Some(ref sa) = sa_opt {
                                    let mut sm = sa.borrow_mut();
                                    let prev_s = sm.prepare_seq();
                                    sm.finish_seq(0, prev_s);
                                }
                                return Ok(Val::Num(0.0));
                            }
                            let mut cnt = 0usize;
                            match delim_opt {
                                None => {
                                    for part in st.split(|c: char| c == ' ' || c == '\t' || c == '\n') {
                                        if !part.is_empty() {
                                            m.put_seq_part(cnt, prev_seq, part);
                                            cnt += 1;
                                        }
                                    }
                                }
                                Some(b) => {
                                    let mut start = 0usize;
                                    for pos in memchr::memchr_iter(b, st.as_bytes()) {
                                        m.put_seq_part(cnt, prev_seq, &st[start..pos]);
                                        cnt += 1;
                                        start = pos + 1;
                                    }
                                    m.put_seq_part(cnt, prev_seq, &st[start..]);
                                    cnt += 1;
                                    if let Some(ref sa) = sa_opt {
                                        let mut sm = sa.borrow_mut();
                                        let prev_s = sm.prepare_seq();
                                        let nsep = cnt.saturating_sub(1);
                                        if nsep > 0 {
                                            let sep_rc = Rc::new(String::from(b as char));
                                            for k in 0..nsep {
                                                sm.put_seq_val(k, prev_s, Val::Str(sep_rc.clone()));
                                            }
                                        }
                                        sm.finish_seq(nsep, prev_s);
                                    }
                                }
                            }
                            m.finish_seq(cnt, prev_seq);
                            return Ok(Val::Num(cnt as f64));
                        }
                    }
                    // Multi-char regex (literal /re/ or string): LUT fastpath for `[...]`/`[...]+`,
                    // or direct `AwkRegex` streaming into OrdMap without intermediate Vec<String>.
                    if is_ere || pat.chars().count() > 1 {
                        let pat_str = pat.to_string();
                        if let Some((r, has_lut)) = self.get_cached_fs(&pat_str, ic) {
                            if is_field0 {
                                self.ensure_record();
                            }
                            let st_owned = if is_field0 { String::new() } else { s!(0) };
                            let a = self.get_array_at(arr_name, arr_slot)?;
                            let sa_opt = match sep_arr {
                                Some((sn, sslot)) => Some(self.get_array_at(sn, sslot)?),
                                None => None,
                            };
                            let aliased = sa_opt.as_ref().is_some_and(|sa| Rc::ptr_eq(&a, sa));
                            if !aliased {
                                let st: &str = if is_field0 { &self.fields[0] } else { &st_owned };
                                let mut m = a.borrow_mut();
                                let prev_seq = m.prepare_seq();
                                let mut sm_opt = sa_opt.as_ref().map(|sa| {
                                    let mut sm = sa.borrow_mut();
                                    let prev_s = sm.prepare_seq();
                                    (sm, prev_s)
                                });
                                if st.is_empty() {
                                    m.finish_seq(0, prev_seq);
                                    if let Some((mut sm, prev_s)) = sm_opt {
                                        sm.finish_seq(0, prev_s);
                                    }
                                    return Ok(Val::Num(0.0));
                                }
                                let mut cnt = 0usize;
                                let mut scnt = 0usize;
                                if has_lut {
                                    let (lut, is_plus) = {
                                        let (ref b, ip) = self.fs_cache.as_ref().unwrap().3.as_ref().unwrap();
                                        (b.as_ref(), *ip)
                                    };
                                    let bs = st.as_bytes();
                                    let mut i = 0usize;
                                    let mut start = 0usize;
                                    while i < bs.len() {
                                        if lut[bs[i] as usize] {
                                            m.put_seq_part(cnt, prev_seq, &st[start..i]);
                                            cnt += 1;
                                            let sep_start = i;
                                            if is_plus {
                                                while i < bs.len() && lut[bs[i] as usize] {
                                                    i += 1;
                                                }
                                            } else {
                                                i += 1;
                                            }
                                            if let Some((ref mut sm, prev_s)) = sm_opt {
                                                sm.put_seq_str(scnt, prev_s, &st[sep_start..i]);
                                                scnt += 1;
                                            }
                                            start = i;
                                        } else {
                                            i += 1;
                                        }
                                    }
                                    m.put_seq_part(cnt, prev_seq, &st[start..]);
                                    cnt += 1;
                                } else {
                                    let mut last = 0usize;
                                    let mut pos = 0usize;
                                    while pos < st.len() {
                                        let hit = if r.posix_alts.is_some() {
                                            r.find_at_posix(st, pos)
                                        } else {
                                            r.re.find_at(st, pos).map(|mat| (mat.start(), mat.end()))
                                        };
                                        let Some((ms, me)) = hit else {
                                            break;
                                        };
                                        if ms == me {
                                            pos = next_char_boundary(st, me);
                                            continue;
                                        }
                                        m.put_seq_part(cnt, prev_seq, &st[last..ms]);
                                        cnt += 1;
                                        if let Some((ref mut sm, prev_s)) = sm_opt {
                                            sm.put_seq_str(scnt, prev_s, &st[ms..me]);
                                            scnt += 1;
                                        }
                                        last = me;
                                        pos = me;
                                    }
                                    m.put_seq_part(cnt, prev_seq, &st[last..]);
                                    cnt += 1;
                                }
                                m.finish_seq(cnt, prev_seq);
                                if let Some((mut sm, prev_s)) = sm_opt {
                                    sm.finish_seq(scnt, prev_s);
                                }
                                return Ok(Val::Num(cnt as f64));
                            }
                        }
                    }
                }
                let st = s!(0);
                let mut sep_entries: Vec<(usize, String)> = Vec::new();
                let seps_opt = sep_arr.as_ref().map(|_| &mut sep_entries);
                let parts = if let Some(Expr::Ere(i)) = args.get(2) {
                    if st.is_empty() {
                        vec![]
                    } else {
                        let r = self.reg_at(*i)?;
                        Self::split_regex_parts(&r, &st, seps_opt)
                    }
                } else {
                    let fs = if args.len() > 2 { s!(2) } else { (*self.sget_slot(self.sp.fs)).clone() };
                    self.split_with_seps(&st, &fs, false, seps_opt)
                };
                let a = self.get_array_at(arr_name, arr_slot)?;
                let mut m = a.borrow_mut();
                m.clear();
                for (i, p) in parts.iter().enumerate() {
                    m.set_rc(num_key_rc(i + 1), strnum(p));
                }
                drop(m);
                if let Some((sn, sslot)) = sep_arr {
                    let sa = self.get_array_at(sn, sslot)?;
                    let mut sm = sa.borrow_mut();
                    sm.clear();
                    for (idx, sep_s) in sep_entries {
                        sm.set_rc(num_key_rc(idx), val_str(sep_s));
                    }
                }
                Val::Num(parts.len() as f64)
            }
            "patsplit" => {
                let (arr_name, arr_slot) = match args.get(1) {
                    Some(Expr::Var(n, sl)) => (n.as_str(), sl),
                    _ => return Err(Ctl::Err("patsplit: second argument is not an array".into())),
                };
                let sep_arr = match args.get(3) {
                    Some(Expr::Var(n, sl)) => Some((n.as_str(), sl)),
                    Some(_) => return Err(Ctl::Err("patsplit: fourth argument is not an array".into())),
                    None => None,
                };
                let is_field0 = matches!(
                    args.first(),
                    Some(Expr::Field(fe)) if matches!(**fe, Expr::Num(k) if k == 0.0)
                );
                let st_owned = if is_field0 { String::new() } else { s!(0) };
                let ic = self.icase();
                let pat_owned: String;
                let fp_rc: Rc<String>;
                let pat: &str = if let Some(e) = args.get(2) {
                    match e {
                        Expr::Ere(i) => self.prog.regexes[*i].as_str(),
                        Expr::Str(lit) => lit.as_str(),
                        _ => {
                            let cf = self.convfmt();
                            let v = self.eval(e)?;
                            pat_owned = str_of(&v, &cf);
                            &pat_owned
                        }
                    }
                } else {
                    fp_rc = self.sget_slot(self.sp.fpat);
                    if fp_rc.is_empty() { "[^ \t\n]+" } else { fp_rc.as_str() }
                };
                let (re, has_lut) = self.get_cached_patsplit(pat, ic)?;
                let a = self.get_array_at(arr_name, arr_slot)?;
                let sa_opt = match sep_arr {
                    Some((sn, sslot)) => Some(self.get_array_at(sn, sslot)?),
                    None => None,
                };
                let aliased = sa_opt.as_ref().is_some_and(|sa| Rc::ptr_eq(&a, sa));
                if is_field0 {
                    self.ensure_record();
                }
                let st: &str = if is_field0 { &self.fields[0] } else { &st_owned };
                if !aliased {
                    let mut m = a.borrow_mut();
                    let prev_seq = m.prepare_seq();
                    let mut sm_opt = sa_opt.as_ref().map(|sa| {
                        let mut sm = sa.borrow_mut();
                        let prev_s = sm.prepare_seq0();
                        (sm, prev_s)
                    });
                    if st.is_empty() {
                        m.finish_seq(0, prev_seq);
                        if let Some((mut sm, prev_s)) = sm_opt {
                            sm.finish_seq0(0, prev_s);
                        }
                        return Ok(Val::Num(0.0));
                    }
                    let mut cnt = 0usize;
                    let use_lut = has_lut && {
                        let neg = self.patsplit_cache.as_ref().unwrap().3.as_ref().unwrap().1;
                        !neg || !ic || st.is_ascii()
                    };
                    if use_lut {
                        let lut = self.patsplit_cache.as_ref().unwrap().3.as_ref().unwrap().0.as_ref();
                        let bs = st.as_bytes();
                        let mut i = 0usize;
                        let mut last_end = 0usize;
                        while i < bs.len() {
                            if lut[bs[i] as usize] {
                                let ms = i;
                                i += 1;
                                while i < bs.len() && lut[bs[i] as usize] {
                                    i += 1;
                                }
                                if let Some((ref mut sm, prev_s)) = sm_opt {
                                    sm.put_seq0_str(cnt, prev_s, &st[last_end..ms]);
                                }
                                m.put_seq_part(cnt, prev_seq, &st[ms..i]);
                                cnt += 1;
                                last_end = i;
                            } else {
                                i += 1;
                            }
                        }
                        if let Some((mut sm, prev_s)) = sm_opt {
                            sm.put_seq0_str(cnt, prev_s, &st[last_end..]);
                            sm.finish_seq0(cnt + 1, prev_s);
                        }
                    } else {
                        let mut pos = 0usize;
                        let mut last_end = 0usize;
                        while pos <= st.len() {
                            match re.find_at_posix(st, pos) {
                                Some((ms, me)) => {
                                    if ms == me && cnt > 0 && ms == last_end {
                                        let next = next_char_boundary(st, ms);
                                        if next > st.len() {
                                            break;
                                        }
                                        pos = next;
                                        continue;
                                    }
                                    if let Some((ref mut sm, prev_s)) = sm_opt {
                                        sm.put_seq0_str(cnt, prev_s, &st[last_end..ms]);
                                    }
                                    m.put_seq_part(cnt, prev_seq, &st[ms..me]);
                                    cnt += 1;
                                    last_end = me;
                                    pos = if me > ms {
                                        me
                                    } else if pos < st.len() {
                                        next_char_boundary(st, pos)
                                    } else {
                                        break;
                                    };
                                }
                                None => break,
                            }
                        }
                        if let Some((mut sm, prev_s)) = sm_opt {
                            sm.put_seq0_str(cnt, prev_s, &st[last_end..]);
                            sm.finish_seq0(cnt + 1, prev_s);
                        }
                    }
                    m.finish_seq(cnt, prev_seq);
                    return Ok(Val::Num(cnt as f64));
                }
                let mut parts: Vec<String> = Vec::new();
                let mut seps: Vec<(usize, String)> = Vec::new();
                if !st.is_empty() {
                    let mut pos = 0usize;
                    let mut last_end = 0usize;
                    while pos <= st.len() {
                        match re.find_at_posix(st, pos) {
                            Some((ms, me)) => {
                                if ms == me && !parts.is_empty() && ms == last_end {
                                    let next = next_char_boundary(st, ms);
                                    if next > st.len() {
                                        break;
                                    }
                                    pos = next;
                                    continue;
                                }
                                seps.push((parts.len(), st[last_end..ms].to_string()));
                                parts.push(st[ms..me].to_string());
                                last_end = me;
                                pos = if me > ms {
                                    me
                                } else if pos < st.len() {
                                    next_char_boundary(st, pos)
                                } else {
                                    break;
                                };
                            }
                            None => break,
                        }
                    }
                    seps.push((parts.len(), st[last_end..].to_string()));
                }
                {
                    let mut m = a.borrow_mut();
                    m.clear();
                    for (i, p) in parts.iter().enumerate() {
                        m.set_rc(num_key_rc(i + 1), strnum(p));
                    }
                }
                if let Some(sa) = sa_opt {
                    let mut sm = sa.borrow_mut();
                    sm.clear();
                    for (idx, sep_s) in seps {
                        sm.set_rc(num_key_rc(idx), val_str(sep_s));
                    }
                }
                Val::Num(parts.len() as f64)
            }
            "typeof" => {
                let kind = match args.first() {
                    None => "untyped",
                    Some(Expr::Var(n, slot)) => {
                        let raw = self.resolve_slot(n, slot);
                        match self.cell_at(raw) {
                            Cell::Array(_) => "array",
                            Cell::Untyped => "untyped",
                            Cell::Scalar(Val::Uninit) => "unassigned",
                            Cell::Scalar(Val::Num(_)) => "number",
                            Cell::Scalar(Val::StrNum(..)) => "strnum",
                            Cell::Scalar(Val::Str(_)) => "string",
                        }
                    }
                    Some(e) => match self.eval(e)? {
                        Val::Num(_) => "number",
                        Val::StrNum(..) => "strnum",
                        Val::Str(_) => "string",
                        Val::Uninit => "unassigned",
                    },
                };
                val_str_ref(kind)
            }
            "isarray" => {
                let is_arr = match args.first() {
                    None => false,
                    Some(Expr::Var(n, slot)) => {
                        let raw = self.resolve_slot(n, slot);
                        matches!(self.cell_at(raw), Cell::Array(_))
                    }
                    Some(e) => {
                        let _ = self.eval(e)?;
                        false
                    }
                };
                Val::Num(if is_arr { 1.0 } else { 0.0 })
            }
            "gensub" => {
                if args.len() < 3 {
                    return Err(Ctl::Err("gensub: missing arguments".into()));
                }
                let re = self.re_of(&args[0])?;
                let repl_owned: String;
                let repl: &str = match &args[1] {
                    Expr::Str(lit) => lit.as_str(),
                    _ => {
                        repl_owned = s!(1);
                        &repl_owned
                    }
                };
                let (global, nth) = match &args[2] {
                    Expr::Num(n) => {
                        let ni = n.trunc() as i64;
                        (false, if ni < 1 { 1 } else { ni as usize })
                    }
                    Expr::Str(lit) if lit.starts_with('g') || lit.starts_with('G') => (true, 1usize),
                    _ => {
                        let how_v = self.eval(&args[2])?;
                        let how_s = str_of(&how_v, &cf);
                        if how_s.starts_with('g') || how_s.starts_with('G') {
                            (true, 1usize)
                        } else {
                            let n = num_of(&how_v).trunc() as i64;
                            (false, if n < 1 { 1 } else { n as usize })
                        }
                    }
                };
                let is_field0 = match args.get(3) {
                    None => true,
                    Some(Expr::Field(fe)) => matches!(**fe, Expr::Num(k) if k == 0.0),
                    _ => false,
                };
                if is_field0 {
                    self.ensure_record();
                }
                let mut out_s = String::with_capacity(self.fields[0].len() + 16);
                if is_field0 {
                    gensub_exec_into(&re, &self.fields[0], repl, global, nth, &mut out_s);
                } else {
                    let tv = self.eval(args.get(3).unwrap())?;
                    let mut ttmp = String::new();
                    let src = val_as_str(&tv, &cf, &mut ttmp);
                    gensub_exec_into(&re, src, repl, global, nth, &mut out_s);
                }
                val_str(out_s)
            }
            "strtonum" => {
                let v = match args.first() {
                    Some(e) => self.eval(e)?,
                    None => Val::Uninit,
                };
                match v {
                    Val::Num(n) => Val::Num(n),
                    Val::Uninit => Val::Num(0.0),
                    Val::Str(s) | Val::StrNum(s, _) => Val::Num(awk_strtonum(&s)),
                }
            }
            "asort" | "asorti" => {
                let by_index = name == "asorti";
                let src_name = match args.first() {
                    Some(Expr::Var(n, _)) => n.clone(),
                    _ => return Err(Ctl::Err(format!("{}: first argument is not an array", name))),
                };
                let dst_name = match args.get(1) {
                    Some(Expr::Var(n, _)) => Some(n.clone()),
                    Some(_) => return Err(Ctl::Err(format!("{}: second argument is not an array", name))),
                    None => None,
                };
                let how = if args.len() > 2 {
                    s!(2)
                } else if by_index {
                    "@ind_str_asc".to_string()
                } else {
                    "@val_type_asc".to_string()
                };
                let src_arr = self.get_array(&src_name)?;
                let dst_arr = match &dst_name {
                    Some(dn) => self.get_array(dn)?,
                    None => src_arr.clone(),
                };
                if !is_builtin_sort_order(&how) {
                    let Some(&fi) = self.prog.func_idx.get(how.as_str()) else {
                        return Err(Ctl::Err(format!("fatal: sort comparison function `{}' is not defined", how)));
                    };
                    let items = src_arr.borrow().to_entries_vec();
                    let items = self.sort_entries_by_user_fn(fi, items, |e| (e.0.as_ref(), &e.1))?;
                    let n = items.len();
                    let out_vals: Vec<Val> = items
                        .into_iter()
                        .map(|(k, v)| if by_index { val_str_ref(&k) } else { v })
                        .collect();
                    dst_arr.borrow_mut().set_from_1based_vals(out_vals);
                    return Ok(Val::Num(n as f64));
                }
                if !by_index && !how.starts_with("@ind_") {
                    let mut vals = src_arr.borrow().to_vals_vec();
                    sort_awk_vals(&mut vals, &how, &cf);
                    let n = vals.len();
                    dst_arr.borrow_mut().set_from_1based_vals(vals);
                    return Ok(Val::Num(n as f64));
                }
                let mut items: Vec<(Rc<str>, Val)> = {
                    let bm = src_arr.borrow();
                    bm.to_entries_vec()
                };
                sort_awk_entries(&mut items, &how, &cf);
                let n = items.len();
                let out_vals: Vec<Val> = items
                    .into_iter()
                    .map(|(k, v)| if by_index { val_str_ref(&k) } else { v })
                    .collect();
                dst_arr.borrow_mut().set_from_1based_vals(out_vals);
                Val::Num(n as f64)
            }
            "sub" | "gsub" => {
                let Some(pat_expr) = args.first() else {
                    return Err(Ctl::Err(format!("{}: missing arguments", name)));
                };
                let global = name == "gsub";
                let is_field0 = match args.get(2) {
                    None => true,
                    Some(Expr::Field(fe)) => matches!(**fe, Expr::Num(k) if k == 0.0),
                    _ => false,
                };
                if let Expr::Ere(i) = pat_expr {
                    let pat_s = self.prog.regexes[*i].as_str();
                    let repl_owned: String;
                    let repl: &str = match args.get(1) {
                        Some(Expr::Str(lit)) => lit.as_str(),
                        None => "",
                        _ => {
                            repl_owned = s!(1);
                            &repl_owned
                        }
                    };
                    let ic = self.icase();
                    if let Some(sr) = crate::applets::grep::parse_simple_re(pat_s) {
                        if is_field0 {
                            self.ensure_record();
                            let mut buf = std::mem::take(&mut self.fmt_buf);
                            buf.clear();
                            let res = substitute_simple_into(sr, &self.fields[0], repl, global, ic, &mut buf);
                            if let Some(n) = res {
                                if n > 0 {
                                    if self.fields.is_empty() {
                                        self.fields.push(std::mem::take(&mut buf));
                                    } else {
                                        std::mem::swap(&mut self.fields[0], &mut buf);
                                    }
                                    self.invalidate_fields();
                                    self.record_valid = true;
                                }
                                buf.clear();
                                self.fmt_buf = buf;
                                return Ok(Val::Num(n as f64));
                            }
                            buf.clear();
                            self.fmt_buf = buf;
                        } else {
                            let target = args.get(2).unwrap();
                            if let Some(n) = self.try_sub_inplace(target, Some(sr), None, repl, global, ic)? {
                                return Ok(Val::Num(n as f64));
                            }
                            let tv = self.eval(target)?;
                            let mut ttmp = String::new();
                            let src = val_as_str(&tv, &cf, &mut ttmp);
                            if let Some((res, n)) = substitute_simple(sr, src, repl, global, ic) {
                                if n > 0 && is_lvalue(target) {
                                    self.assign(target, val_str(res))?;
                                }
                                return Ok(Val::Num(n as f64));
                            }
                        }
                    }
                    let re = self.reg_at(*i)?;
                    if is_field0 {
                        self.ensure_record();
                        let mut buf = std::mem::take(&mut self.fmt_buf);
                        buf.clear();
                        let n = substitute_into(&re, &self.fields[0], repl, global, ic, &mut buf);
                        if n > 0 {
                            if self.fields.is_empty() {
                                self.fields.push(std::mem::take(&mut buf));
                            } else {
                                std::mem::swap(&mut self.fields[0], &mut buf);
                            }
                            self.invalidate_fields();
                            self.record_valid = true;
                        }
                        buf.clear();
                        self.fmt_buf = buf;
                        return Ok(Val::Num(n as f64));
                    }
                    let target = args.get(2).unwrap();
                    if let Some(n) = self.try_sub_inplace(target, None, Some(&re), repl, global, ic)? {
                        return Ok(Val::Num(n as f64));
                    }
                    let tv = self.eval(target)?;
                    let src = str_of(&tv, &cf);
                    let mut res = String::new();
                    let n = substitute_into(&re, &src, repl, global, ic, &mut res);
                    if n > 0 && is_lvalue(target) {
                        self.assign(target, val_str(res))?;
                    }
                    return Ok(Val::Num(n as f64));
                }
                let pv = self.eval(pat_expr)?;
                let mut ptmp = String::new();
                let pat_s = val_as_str(&pv, &cf, &mut ptmp);
                let repl_owned: String;
                let repl: &str = match args.get(1) {
                    Some(Expr::Str(lit)) => lit.as_str(),
                    None => "",
                    _ => {
                        repl_owned = s!(1);
                        &repl_owned
                    }
                };
                let ic = self.icase();
                if let Some(sr) = crate::applets::grep::parse_simple_re(pat_s) {
                    if is_field0 {
                        self.ensure_record();
                        let mut buf = std::mem::take(&mut self.fmt_buf);
                        buf.clear();
                        let res = substitute_simple_into(sr, &self.fields[0], repl, global, ic, &mut buf);
                        if let Some(n) = res {
                            if n > 0 {
                                if self.fields.is_empty() {
                                    self.fields.push(std::mem::take(&mut buf));
                                } else {
                                    std::mem::swap(&mut self.fields[0], &mut buf);
                                }
                                self.invalidate_fields();
                                self.record_valid = true;
                            }
                            buf.clear();
                            self.fmt_buf = buf;
                            return Ok(Val::Num(n as f64));
                        }
                        buf.clear();
                        self.fmt_buf = buf;
                    } else {
                        let target = args.get(2).unwrap();
                        if let Some(n) = self.try_sub_inplace(target, Some(sr), None, repl, global, ic)? {
                            return Ok(Val::Num(n as f64));
                        }
                        let tv = self.eval(target)?;
                        let mut ttmp = String::new();
                        let src = val_as_str(&tv, &cf, &mut ttmp);
                        if let Some((res, n)) = substitute_simple(sr, src, repl, global, ic) {
                            if n > 0 && is_lvalue(target) {
                                self.assign(target, val_str(res))?;
                            }
                            return Ok(Val::Num(n as f64));
                        }
                    }
                }
                let re = self.regex(pat_s)?;
                if is_field0 {
                    self.ensure_record();
                    let mut buf = std::mem::take(&mut self.fmt_buf);
                    buf.clear();
                    let n = substitute_into(&re, &self.fields[0], repl, global, ic, &mut buf);
                    if n > 0 {
                        if self.fields.is_empty() {
                            self.fields.push(std::mem::take(&mut buf));
                        } else {
                            std::mem::swap(&mut self.fields[0], &mut buf);
                        }
                        self.invalidate_fields();
                        self.record_valid = true;
                    }
                    buf.clear();
                    self.fmt_buf = buf;
                    return Ok(Val::Num(n as f64));
                }
                let target = args.get(2).unwrap();
                if let Some(n) = self.try_sub_inplace(target, None, Some(&re), repl, global, ic)? {
                    return Ok(Val::Num(n as f64));
                }
                let tv = self.eval(target)?;
                let src = str_of(&tv, &cf);
                let mut res = String::new();
                let n = substitute_into(&re, &src, repl, global, ic, &mut res);
                if n > 0 && is_lvalue(target) {
                    self.assign(target, val_str(res))?;
                }
                Val::Num(n as f64)
            }
            "match" => {
                let Some(pat_expr) = args.get(1) else {
                    return Err(Ctl::Err("match: missing regexp".into()));
                };
                let is_default_subsep = match &self.globals.vals[self.sp.subsep] {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => s.as_str() == "\x1c",
                    _ => false,
                };
                // Fast zero-alloc path for `match($k, /re/[, arr])` (most common in line processing).
                if let (Some(Expr::Field(fe)), Expr::Ere(re_idx)) = (args.first(), pat_expr) {
                    if let Expr::Num(kf) = **fe {
                        if kf >= 0.0 {
                            let ki = kf as usize;
                            let re = self.reg_at(*re_idx)?;
                            let arr = match args.get(2) {
                                Some(Expr::Var(a, slot)) => Some(self.get_array_at(a, slot)?),
                                _ => None,
                            };
                            let subsep_opt = if arr.is_some() && !is_default_subsep {
                                Some(self.sget_slot(self.sp.subsep))
                            } else {
                                None
                            };
                            let st = self.field_str(ki);
                            let is_ascii = st.is_ascii();
                            let (start, len) = if let Some(arr) = arr {
                                let mut m = arr.borrow_mut();
                                if let Some((pre, suf)) = re.fixed_cap1 {
                                    let hit_span = if let Some(ref pcc) = re.prefix_class_cap {
                                        pcc.find_at(st.as_bytes(), 0)
                                    } else {
                                        re.re.find(st).map(|h| (h.start(), h.end()))
                                    };
                                    if let Some((ms, me)) = hit_span {
                                        let (c1s, c1e) = (ms + pre, me - suf);
                                        let (gs0, gl0, gs1, gl1) = if is_ascii {
                                            ((ms + 1) as f64, (me - ms) as f64, (c1s + 1) as f64, (c1e - c1s) as f64)
                                        } else {
                                            let c0 = st[..ms].chars().count();
                                            let l0 = st[ms..me].chars().count();
                                            let c1 = c0 + st[ms..c1s].chars().count();
                                            let l1 = st[c1s..c1e].chars().count();
                                            ((c0 + 1) as f64, l0 as f64, (c1 + 1) as f64, l1 as f64)
                                        };
                                        if subsep_opt.is_none() {
                                            m.set_match_groups_default(&[(&st[ms..me], gs0, gl0), (&st[c1s..c1e], gs1, gl1)]);
                                        } else {
                                            let subsep = subsep_opt.as_deref().unwrap();
                                            m.clear_for_match();
                                            m.set("0".into(), strnum(&st[ms..me]));
                                            m.set(format!("0{}start", subsep), Val::Num(gs0));
                                            m.set(format!("0{}length", subsep), Val::Num(gl0));
                                            m.set("1".into(), strnum(&st[c1s..c1e]));
                                            m.set(format!("1{}start", subsep), Val::Num(gs1));
                                            m.set(format!("1{}length", subsep), Val::Num(gl1));
                                        }
                                        (gs0, gl0)
                                    } else {
                                        if m.len() > 0 {
                                            m.clear_for_match();
                                        }
                                        (0.0, -1.0)
                                    }
                                } else if let Some((pre, ref delim, suf)) = re.fixed_cap2 {
                                    if let Some(hit) = re.re.find(st) {
                                        let (ms, me) = (hit.start(), hit.end());
                                        let c1s = ms + pre;
                                        let c2e = me - suf;
                                        let mid = &st.as_bytes()[c1s..c2e];
                                        let rel = if delim.len() == 1 {
                                            memchr::memchr(delim[0], mid)
                                        } else {
                                            memchr::memmem::find(mid, delim)
                                        };
                                        let rel = rel.unwrap_or(0);
                                        let c1e = c1s + rel;
                                        let c2s = (c1e + delim.len()).min(c2e);
                                        let (gs0, gl0, gs1, gl1, gs2, gl2) = if is_ascii {
                                            (
                                                (ms + 1) as f64,
                                                (me - ms) as f64,
                                                (c1s + 1) as f64,
                                                (c1e - c1s) as f64,
                                                (c2s + 1) as f64,
                                                (c2e - c2s) as f64,
                                            )
                                        } else {
                                            let c0 = st[..ms].chars().count();
                                            let l0 = st[ms..me].chars().count();
                                            let c1 = c0 + st[ms..c1s].chars().count();
                                            let l1 = st[c1s..c1e].chars().count();
                                            let c2 = c1 + l1 + st[c1e..c2s].chars().count();
                                            let l2 = st[c2s..c2e].chars().count();
                                            ((c0 + 1) as f64, l0 as f64, (c1 + 1) as f64, l1 as f64, (c2 + 1) as f64, l2 as f64)
                                        };
                                        if subsep_opt.is_none() {
                                            m.set_match_groups_default(&[
                                                (&st[ms..me], gs0, gl0),
                                                (&st[c1s..c1e], gs1, gl1),
                                                (&st[c2s..c2e], gs2, gl2),
                                            ]);
                                        } else {
                                            let subsep = subsep_opt.as_deref().unwrap();
                                            m.clear_for_match();
                                            m.set("0".into(), strnum(&st[ms..me]));
                                            m.set(format!("0{}start", subsep), Val::Num(gs0));
                                            m.set(format!("0{}length", subsep), Val::Num(gl0));
                                            m.set("1".into(), strnum(&st[c1s..c1e]));
                                            m.set(format!("1{}start", subsep), Val::Num(gs1));
                                            m.set(format!("1{}length", subsep), Val::Num(gl1));
                                            m.set("2".into(), strnum(&st[c2s..c2e]));
                                            m.set(format!("2{}start", subsep), Val::Num(gs2));
                                            m.set(format!("2{}length", subsep), Val::Num(gl2));
                                        }
                                        (gs0, gl0)
                                    } else {
                                        if m.len() > 0 {
                                            m.clear_for_match();
                                        }
                                        (0.0, -1.0)
                                    }
                                } else if re.posix_alts.is_none() {
                                    // Pure-DFA pre-find: skips PikeVM entirely on non-matching lines and starts
                                    // captures directly at the leftmost match offset on hits.
                                    if let Some(hit) = re.re.find(st) {
                                        let mut locs = re.cap_locs.borrow_mut().take().unwrap_or_else(|| re.re.capture_locations());
                                        let cap_hit = re.re.captures_read_at(&mut locs, st, hit.start());
                                        let res = if cap_hit.is_some() {
                                            let ng = locs.len();
                                            let mut all_some = subsep_opt.is_none();
                                            if all_some {
                                                for i in 0..ng {
                                                    if locs.get(i).is_none() {
                                                        all_some = false;
                                                        break;
                                                    }
                                                }
                                            }
                                            if all_some && ng <= 16 {
                                                let mut groups: [(&str, f64, f64); 16] = [("", 0.0, 0.0); 16];
                                                for i in 0..ng {
                                                    let (bs, be) = locs.get(i).unwrap();
                                                    let (gs, gl) = if is_ascii {
                                                        ((bs + 1) as f64, (be - bs) as f64)
                                                    } else {
                                                        ((st[..bs].chars().count() + 1) as f64, st[bs..be].chars().count() as f64)
                                                    };
                                                    groups[i] = (&st[bs..be], gs, gl);
                                                }
                                                m.set_match_groups_default(&groups[..ng]);
                                                (groups[0].1, groups[0].2)
                                            } else {
                                                m.clear_for_match();
                                                let mut full = (0.0, -1.0);
                                                for i in 0..ng {
                                                    if let Some((bs, be)) = locs.get(i) {
                                                        let (gs, gl) = if is_ascii {
                                                            ((bs + 1) as f64, (be - bs) as f64)
                                                        } else {
                                                            ((st[..bs].chars().count() + 1) as f64, st[bs..be].chars().count() as f64)
                                                        };
                                                        if i == 0 {
                                                            full = (gs, gl);
                                                        }
                                                        if let Some(ref subsep) = subsep_opt {
                                                            m.set(i.to_string(), strnum(&st[bs..be]));
                                                            m.set(format!("{}{}start", i, subsep), Val::Num(gs));
                                                            m.set(format!("{}{}length", i, subsep), Val::Num(gl));
                                                        } else {
                                                            let [k0, ks, kl] = match_default_keys(i);
                                                            m.set_rc(k0, strnum(&st[bs..be]));
                                                            m.set_rc(ks, Val::Num(gs));
                                                            m.set_rc(kl, Val::Num(gl));
                                                        }
                                                    }
                                                }
                                                full
                                            }
                                        } else {
                                            if m.len() > 0 {
                                                m.clear_for_match();
                                            }
                                            (0.0, -1.0)
                                        };
                                        *re.cap_locs.borrow_mut() = Some(locs);
                                        res
                                    } else {
                                        if m.len() > 0 {
                                            m.clear_for_match();
                                        }
                                        (0.0, -1.0)
                                    }
                                } else {
                                    if let Some(spans) = re.captures_posix_spans(st) {
                                        m.clear_for_match();
                                        let mut full = (0.0, -1.0);
                                        for (i, g) in spans.into_iter().enumerate() {
                                            if let Some((s0, e0)) = g {
                                                let txt = &st[s0..e0];
                                                let (gs, gl) = if is_ascii {
                                                    ((s0 + 1) as f64, (e0 - s0) as f64)
                                                } else {
                                                    ((st[..s0].chars().count() + 1) as f64, txt.chars().count() as f64)
                                                };
                                                if i == 0 {
                                                    full = (gs, gl);
                                                }
                                                if let Some(ref subsep) = subsep_opt {
                                                    m.set(i.to_string(), strnum(txt));
                                                    m.set(format!("{}{}start", i, subsep), Val::Num(gs));
                                                    m.set(format!("{}{}length", i, subsep), Val::Num(gl));
                                                } else {
                                                    let [k0, ks, kl] = match_default_keys(i);
                                                    m.set_rc(k0, strnum(txt));
                                                    m.set_rc(ks, Val::Num(gs));
                                                    m.set_rc(kl, Val::Num(gl));
                                                }
                                            }
                                        }
                                        full
                                    } else {
                                        if m.len() > 0 {
                                            m.clear_for_match();
                                        }
                                        (0.0, -1.0)
                                    }
                                }
                            } else {
                                match re.find_posix(st) {
                                    Some((ms, me)) => {
                                        if is_ascii {
                                            ((ms + 1) as f64, (me - ms) as f64)
                                        } else {
                                            ((st[..ms].chars().count() + 1) as f64, st[ms..me].chars().count() as f64)
                                        }
                                    }
                                    None => (0.0, -1.0),
                                }
                            };
                            self.globals.vals[self.sp.rstart] = Cell::Scalar(Val::Num(start));
                            self.globals.vals[self.sp.rlength] = Cell::Scalar(Val::Num(len));
                            return Ok(Val::Num(start));
                        }
                    }
                }
                let st = s!(0);
                let simple_span = if !matches!(pat_expr, Expr::Ere(_)) {
                    let pv = self.eval(pat_expr)?;
                    let mut ptmp = String::new();
                    let pat_s = val_as_str(&pv, &cf, &mut ptmp);
                    let ic = self.icase();
                    if let Some(sr) = crate::applets::grep::parse_simple_re(pat_s) {
                        sr.find(&st, ic).map(|found| (found, None))
                    } else {
                        Some((None, Some(self.regex(pat_s)?)))
                    }
                } else {
                    Some((None, Some(self.re_of(pat_expr)?)))
                };
                let is_ascii = st.is_ascii();
                let (start, len) = match simple_span {
                    Some((found, None)) => {
                        let res = match found {
                            Some((bs, be)) => {
                                let (gs, gl) = if is_ascii {
                                    ((bs + 1) as f64, (be - bs) as f64)
                                } else {
                                    ((st[..bs].chars().count() + 1) as f64, st[bs..be].chars().count() as f64)
                                };
                                (gs, gl, Some(&st[bs..be]))
                            }
                            None => (0.0, -1.0, None),
                        };
                        if let Some(Expr::Var(a, slot)) = args.get(2) {
                            let arr = self.get_array_at(a, slot)?;
                            let mut m = arr.borrow_mut();
                            if let Some(ms) = res.2 {
                                if is_default_subsep {
                                    m.set_match_groups_default(&[(ms, res.0, res.1)]);
                                } else {
                                    let subsep = self.sget_slot(self.sp.subsep);
                                    m.clear_for_match();
                                    m.set("0".into(), strnum(ms));
                                    m.set(format!("0{}start", subsep), Val::Num(res.0));
                                    m.set(format!("0{}length", subsep), Val::Num(res.1));
                                }
                            } else if m.len() > 0 {
                                m.clear_for_match();
                            }
                        }
                        (res.0, res.1)
                    }
                    other => {
                        let re = match other {
                            Some((_, Some(r))) => r,
                            _ => self.re_of(pat_expr)?,
                        };
                        if let Some(Expr::Var(a, slot)) = args.get(2) {
                            let arr = self.get_array_at(a, slot)?;
                            let mut m = arr.borrow_mut();
                            if let Some(spans) = re.captures_posix_spans(&st) {
                                let subsep_opt = if is_default_subsep { None } else { Some(self.sget_slot(self.sp.subsep)) };
                                m.clear_for_match();
                                let mut full = (0.0, -1.0);
                                for (i, g) in spans.into_iter().enumerate() {
                                    if let Some((s0, e0)) = g {
                                        let txt = &st[s0..e0];
                                        let (gs, gl) = if is_ascii {
                                            ((s0 + 1) as f64, (e0 - s0) as f64)
                                        } else {
                                            ((st[..s0].chars().count() + 1) as f64, txt.chars().count() as f64)
                                        };
                                        if i == 0 {
                                            full = (gs, gl);
                                        }
                                        if let Some(ref subsep) = subsep_opt {
                                            m.set(i.to_string(), strnum(txt));
                                            m.set(format!("{}{}start", i, subsep), Val::Num(gs));
                                            m.set(format!("{}{}length", i, subsep), Val::Num(gl));
                                        } else {
                                            let [k0, ks, kl] = match_default_keys(i);
                                            m.set_rc(k0, strnum(txt));
                                            m.set_rc(ks, Val::Num(gs));
                                            m.set_rc(kl, Val::Num(gl));
                                        }
                                    }
                                }
                                full
                            } else {
                                if m.len() > 0 {
                                    m.clear_for_match();
                                }
                                (0.0, -1.0)
                            }
                        } else {
                            match re.find_posix(&st) {
                                Some((ms, me)) => {
                                    if is_ascii {
                                        ((ms + 1) as f64, (me - ms) as f64)
                                    } else {
                                        ((st[..ms].chars().count() + 1) as f64, st[ms..me].chars().count() as f64)
                                    }
                                }
                                None => (0.0, -1.0),
                            }
                        }
                    }
                };
                self.globals.vals[self.sp.rstart] = Cell::Scalar(Val::Num(start));
                self.globals.vals[self.sp.rlength] = Cell::Scalar(Val::Num(len));
                Val::Num(start)
            }
            "sprintf" => {
                if args.is_empty() {
                    return Ok(val_str_ref(""));
                }
                if args.len() == 2 {
                    if let Expr::Str(f) = &args[0] {
                        if f == "%s" {
                            let v = self.eval(&args[1])?;
                            return Ok(match v {
                                Val::Str(_) => v,
                                Val::StrNum(s, _) => Val::Str(s),
                                Val::Uninit => val_str_ref(""),
                                Val::Num(n) => val_str(fmt_num(n, "%.6g")),
                            });
                        }
                    }
                }
                if let Expr::Str(fmt_lit) = &args[0] {
                    if !args[1..].iter().any(|a| expr_can_mutate(a, self.prog)) {
                        let mut out = String::with_capacity(fmt_lit.len() + 16);
                        if self.try_printf_simple(fmt_lit, &args[1..], &mut out)? {
                            return Ok(val_str(out));
                        }
                    }
                }
                let fv;
                let mut ftmp = String::new();
                let f: &str = match &args[0] {
                    Expr::Str(lit) => lit.as_str(),
                    e => {
                        fv = self.eval(e)?;
                        val_as_str(&fv, &cf, &mut ftmp)
                    }
                };
                let mut vals = std::mem::take(&mut self.fmt_args);
                vals.clear();
                for e in &args[1..] {
                    match self.eval(e) {
                        Ok(v) => vals.push(v),
                        Err(err) => {
                            vals.clear();
                            self.fmt_args = vals;
                            return Err(err);
                        }
                    }
                }
                let s_res = sprintf(f, &vals);
                vals.clear();
                self.fmt_args = vals;
                val_str(s_res.map_err(Ctl::Err)?)
            }
            "int" => Val::Num(n!(0).trunc()),
            "sqrt" => Val::Num(n!(0).sqrt()),
            "exp" => Val::Num(n!(0).exp()),
            "log" => Val::Num(n!(0).ln()),
            "sin" => Val::Num(n!(0).sin()),
            "cos" => Val::Num(n!(0).cos()),
            "atan2" => {
                let y = n!(0);
                let x = n!(1);
                Val::Num(y.atan2(x))
            }
            "rand" => {
                // xorshift; deterministic for a given srand seed
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                Val::Num((self.rng >> 11) as f64 / (1u64 << 53) as f64)
            }
            "srand" => {
                let old = self.rand_seed;
                let seed = if args.is_empty() {
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as f64).unwrap_or(0.0)
                } else {
                    n!(0)
                };
                self.rand_seed = seed;
                self.rng = (seed as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
                Val::Num(old)
            }
            "system" => {
                let cmd = s!(0);
                let _ = self.flush_out_buf();
                for (_, o) in &mut self.outs {
                    if let OutStream::File(f) = o {
                        let _ = f.flush();
                    }
                }
                let st = match self.shell_cmd(&cmd).and_then(|mut c| {
                    crate::shell::spawn_with_io(&mut c, self.io, crate::proc::CommandKind::External)
                }) {
                    Ok(mut c) => {
                        let pid = c.id();
                        let code = c.wait().map(crate::proc::status_code).unwrap_or(127);
                        crate::proc::unregister(pid);
                        code
                    }
                    Err(_) => 127,
                };
                Val::Num(st as f64)
            }
            "close" => {
                let k = s!(0);
                let mut r = -1.0;
                if let Some(pos) = self.outs.iter().position(|(n, _)| *n == k) {
                    let (_, o) = self.outs.remove(pos);
                    r = match o {
                        OutStream::File(mut f) => {
                            let _ = f.flush();
                            0.0
                        }
                        OutStream::Cmd(mut c, writer) => {
                            drop(writer);
                            let pid = c.id();
                            let code = c.wait().map(crate::proc::status_code).unwrap_or(1) as f64;
                            crate::proc::unregister(pid);
                            code
                        }
                    };
                }
                if let Some(pos) = self.ins.iter().position(|(n, _)| *n == k) {
                    let (_, i) = self.ins.remove(pos);
                    r = match i {
                        InStream::File(_) => 0.0,
                        InStream::Cmd(mut c, rd) => {
                            drop(rd);
                            let pid = c.id();
                            let code = c.wait().map(crate::proc::status_code).unwrap_or(1) as f64;
                            crate::proc::unregister(pid);
                            code
                        }
                    };
                }
                Val::Num(r)
            }
            "fflush" => {
                let _ = self.flush_out_buf();
                for (_, o) in &mut self.outs {
                    if let OutStream::File(f) = o {
                        let _ = f.flush();
                    }
                }
                Val::Num(0.0)
            }
            "systime" => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as f64)
                    .unwrap_or(0.0);
                Val::Num(secs)
            }
            "strftime" => {
                let fmt_owned: String;
                let fmt: &str = match args.first() {
                    None => "%a %b %e %H:%M:%S %Z %Y",
                    Some(Expr::Str(lit)) => lit.as_str(),
                    Some(_) => {
                        fmt_owned = s!(0);
                        &fmt_owned
                    }
                };
                let ts = if args.len() >= 2 {
                    let v = n!(1);
                    if v.is_finite() { v.trunc() as i64 } else { 0 }
                } else {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                };
                let utc = args.len() >= 3 && n!(2) != 0.0;
                let s = if utc {
                    crate::applets::sys_ops::format_date(fmt, ts, 0, 0, "UTC")
                } else {
                    let tz = self.awk_tz();
                    let (off, tz_name, _) = crate::applets::sys_ops::resolve_tz_at(tz.as_deref(), false, ts);
                    crate::applets::sys_ops::format_date(fmt, ts, 0, off, &tz_name)
                };
                val_str(s)
            }
            "mktime" => {
                let spec = s!(0);
                let utc = args.len() >= 2 && n!(1) != 0.0;
                let tz = self.awk_tz();
                Val::Num(awk_mktime(&spec, utc, tz.as_deref()))
            }
            "and" | "or" | "xor" => {
                if args.len() < 2 {
                    return Err(Ctl::Err(format!("{}: called with less than two arguments", name)));
                }
                let mut acc = 0u64;
                for (k, arg) in args.iter().enumerate() {
                    let v = self.eval_num(arg)?;
                    if !v.is_finite() || v < 0.0 {
                        return Err(Ctl::Err(format!("{}: argument {} negative value is not allowed", name, k + 1)));
                    }
                    let u = v.trunc() as u64;
                    if k == 0 {
                        acc = u;
                    } else {
                        match name {
                            "and" => acc &= u,
                            "or" => acc |= u,
                            _ => acc ^= u,
                        }
                    }
                }
                Val::Num(acc as f64)
            }
            "compl" => {
                let v = n!(0);
                if !v.is_finite() || v < 0.0 {
                    return Err(Ctl::Err("compl: negative value is not allowed".into()));
                }
                let u = v.trunc() as u64;
                Val::Num(((!u) & ((1u64 << 53) - 1)) as f64)
            }
            "lshift" | "rshift" => {
                if args.len() < 2 {
                    return Err(Ctl::Err(format!("{}: called with less than two arguments", name)));
                }
                let v = n!(0);
                let c = n!(1);
                if !v.is_finite() || v < 0.0 || !c.is_finite() || c < 0.0 {
                    return Err(Ctl::Err(format!("{}: negative value is not allowed", name)));
                }
                let u = v.trunc() as u64;
                let sh = c.trunc() as u64;
                let res = if sh >= 64 {
                    0
                } else if name == "lshift" {
                    u.wrapping_shl(sh as u32)
                } else {
                    u.wrapping_shr(sh as u32)
                };
                Val::Num(res as f64)
            }
            _ => return Err(Ctl::Err(format!("unknown function {}", name))),
        })
    }

}
