use super::*;

impl<'a> Interp<'a> {
    pub(super) fn awk_tz(&self) -> Option<String> {
        if let Some(Cell::Array(env_arr)) = self.globals.get("ENVIRON") {
            if let Some(v) = env_arr.borrow().get_val("TZ") {
                return Some(str_of(&v, "%.6g"));
            }
        }
        std::env::var("TZ").ok()
    }

    pub(super) fn shell_cmd(&self, cmd: &str) -> std::io::Result<std::process::Command> {
        let exe = crate::shell_program()?;
        let mut c = crate::proc::inherited_command(exe);
        c.arg("-c").arg(cmd).current_dir(&self.cwd);
        crate::umask::apply_to_command(&mut c);
        if let Some(ref ev) = self.env_override {
            c.env_clear();
            for (k, v) in ev {
                c.env(k, v);
            }
        } else if !crate::shell::INHERITED_ENCODED.load(std::sync::atomic::Ordering::Relaxed) {
            c.env_clear();
            for (k, v) in std::env::vars_os() {
                c.env(k, crate::shell::encode_os_str(&v, false));
            }
        }
        c.env_remove("FLASH_SH_APPLET");
        c.env("FLASH_SH_ENCODED", "1");
        Ok(c)
    }

    pub(super) fn getline(&mut self, var: Option<&Expr>, src: Option<&Expr>, is_cmd: bool) -> EResult<Val> {
        match src {
            None => {
                // from the main input
                match self.read_main_record()? {
                    Some(rec) => {
                        self.bump_nr();
                        match var {
                            Some(v) => {
                                self.assign(v, strnum(&rec))?;
                            }
                            None => self.set_record(rec),
                        }
                        Ok(Val::Num(1.0))
                    }
                    None => Ok(Val::Num(0.0)),
                }
            }
            Some(e) => {
                let key_owned: String;
                let key: &str = match e {
                    Expr::Str(lit) => lit.as_str(),
                    _ => {
                        let cf = self.convfmt();
                        let v = self.eval(e)?;
                        key_owned = str_of(&v, &cf);
                        &key_owned
                    }
                };
                if key.is_empty() {
                    let op_s = if is_cmd { "|" } else { "<" };
                    return Err(Ctl::Err(format!("fatal: expression for `{}' redirection has null string value", op_s)));
                }
                let idx = match self.ins.iter().position(|(n, _)| n == key) {
                    Some(pos) => pos,
                    None => {
                        let strm = if is_cmd {
                            let _ = self.flush_out_buf();
                            match self.shell_cmd(key).and_then(|mut c| crate::shell::spawn_piped(&mut c, self.io, 1)) {
                                Ok((c, f)) => InStream::Cmd(c, AwkInput::new(f, 64 * 1024)),
                                Err(e) => {
                                    self.globals.insert("ERRNO".into(), Cell::Scalar(val_str(crate::shell::io_err_text(&e))));
                                    return Ok(Val::Num(-1.0));
                                }
                            }
                        } else if let Some(fd_num) = if key == "-" { Some(0) } else { awk_dev_fd(key) } {
                            if let Some(f) = self.io.get_fd(fd_num) {
                                let f = f.try_clone().map_err(|e| Ctl::Err(e.to_string()))?;
                                InStream::File(AwkInput::new(f, 64 * 1024))
                            } else if cfg!(windows) || fd_num <= 2 {
                                self.globals.insert("ERRNO".into(), Cell::Scalar(val_str_ref("Bad file descriptor")));
                                return Ok(Val::Num(-1.0));
                            } else {
                                match std::fs::File::open(crate::path::resolve(&self.cwd, key)) {
                                    Ok(f) => InStream::File(AwkInput::new(f, 64 * 1024)),
                                    Err(e) => {
                                        self.globals.insert("ERRNO".into(), Cell::Scalar(val_str(crate::shell::io_err_text(&e))));
                                        return Ok(Val::Num(-1.0));
                                    }
                                }
                            }
                        } else {
                            match std::fs::File::open(crate::path::resolve(&self.cwd, key)) {
                                Ok(f) => InStream::File(AwkInput::new(f, 64 * 1024)),
                                Err(e) => {
                                    self.globals.insert("ERRNO".into(), Cell::Scalar(val_str(crate::shell::io_err_text(&e))));
                                    return Ok(Val::Num(-1.0));
                                }
                            }
                        };
                        self.ins.push((key.to_string(), strm));
                        self.ins.len() - 1
                    }
                };
                // Fast path: single-byte RS (e.g. `\n`) or paragraph mode (`RS == ""`) with no pending regex-RS buffer.
                let rs_fast = match &self.globals.vals[self.sp.rs] {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.len() == 1 => Some(Some(s.as_bytes()[0])),
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.is_empty() => Some(None),
                    _ => None,
                };
                if let Some(rs_mode) = rs_fast.filter(|_| !self.csv) {
                    let has_pending = match &self.ins[idx].1 {
                        InStream::File(inp) | InStream::Cmd(_, inp) => inp.pos < inp.pending.len(),
                    };
                    if !has_pending {
                        let mut rec_buf = std::mem::take(&mut self.rec_buf);
                        let (got_ok, para_rt_nls, got_delim) = match rs_mode {
                            Some(d) => {
                                let mut gd = false;
                                let mut found_in_buf: Option<usize> = None;
                                {
                                    let inp = match &mut self.ins[idx].1 {
                                        InStream::File(inp) | InStream::Cmd(_, inp) => inp,
                                    };
                                    match inp.rd.fill_buf() {
                                        Ok([]) | Err(_) => {
                                            self.rec_buf = rec_buf;
                                            return Ok(Val::Num(0.0));
                                        }
                                        Ok(avail) => {
                                            if let Some(rel) = memchr::memchr(d, avail) {
                                                found_in_buf = Some(rel);
                                                gd = true;
                                            }
                                        }
                                    }
                                }
                                rec_buf.clear();
                                if let Some(rel) = found_in_buf {
                                    let inp = match &mut self.ins[idx].1 {
                                        InStream::File(inp) | InStream::Cmd(_, inp) => inp,
                                    };
                                    let avail = inp.rd.fill_buf().unwrap();
                                    rec_buf.extend_from_slice(&avail[..rel]);
                                    inp.rd.consume(rel + 1);
                                } else {
                                    let inp = match &mut self.ins[idx].1 {
                                        InStream::File(inp) | InStream::Cmd(_, inp) => inp,
                                    };
                                    match inp.rd.read_until(d, &mut rec_buf) {
                                        Ok(0) | Err(_) => {
                                            self.rec_buf = rec_buf;
                                            return Ok(Val::Num(0.0));
                                        }
                                        Ok(_) => {}
                                    }
                                    gd = rec_buf.last() == Some(&d);
                                    if gd {
                                        rec_buf.pop();
                                    }
                                }
                                (true, None, gd)
                            }
                            None => {
                                let inp = match &mut self.ins[idx].1 {
                                    InStream::File(inp) | InStream::Cmd(_, inp) => inp,
                                };
                                match read_para_into_buf(&mut inp.rd, &mut rec_buf) {
                                    Some(nls) => (true, Some(nls), false),
                                    None => (false, None, false),
                                }
                            }
                        };
                        if !got_ok {
                            self.rec_buf = rec_buf;
                            return Ok(Val::Num(0.0));
                        }
                        if let Some(nls) = para_rt_nls {
                            self.set_rt_newlines(nls);
                        } else if let Some(d) = rs_mode {
                            let rt_matches = match &self.globals.vals[self.sp.rt] {
                                Cell::Scalar(Val::Str(r)) => {
                                    if got_delim { r.as_bytes() == [d] } else { r.is_empty() }
                                }
                                _ => false,
                            };
                            if !rt_matches {
                                let rt = if got_delim {
                                    self.sget_slot(self.sp.rs)
                                } else {
                                    Rc::new(String::new())
                                };
                                self.globals.vals[self.sp.rt] = Cell::Scalar(Val::Str(rt));
                            }
                        }
                        let assign_res: EResult<()> = (|| {
                            let text_cow = crate::shell::encode_raw_cow(&rec_buf);
                            let text: &str = &text_cow;
                            match var {
                                Some(Expr::Var(vn, vslot)) if !special_scalar(vn) => {
                                    let raw = self.resolve_slot(vn, vslot);
                                    let cell = self.cell_at_mut(raw);
                                    if let Cell::Scalar(v) = cell {
                                        update_val_strnum(v, text);
                                    } else {
                                        *cell = Cell::Scalar(strnum(text));
                                    }
                                }
                                Some(v) => {
                                    self.assign(v, strnum(text))?;
                                }
                                None => {
                                    if self.fields.is_empty() {
                                        self.fields.push(text.to_string());
                                    } else {
                                        self.fields[0].clear();
                                        self.fields[0].push_str(text);
                                    }
                                    self.invalidate_fields();
                                    self.record_valid = true;
                                }
                            }
                            Ok(())
                        })();
                        self.rec_buf = rec_buf;
                        assign_res?;
                        return Ok(Val::Num(1.0));
                    }
                }
                let rs = self.sget_slot(self.sp.rs);
                let rs_re = if rs.len() > 1 {
                    let ic = self.icase();
                    self.get_cached_rs(&rs, ic)
                } else {
                    None
                };
                let inp = match &mut self.ins[idx].1 {
                    InStream::File(r) | InStream::Cmd(_, r) => r,
                };
                match if self.csv { csv_record(inp)? } else { read_record_stream(inp, &rs, rs_re.as_deref()) } {
                    Some((rec, rt)) => {
                        self.globals.vals[self.sp.rt] = Cell::Scalar(val_str(rt));
                        match var {
                            Some(v) => {
                                self.assign(v, strnum(&rec))?;
                            }
                            None => {
                                self.set_record(rec);
                            }
                        }
                        Ok(Val::Num(1.0))
                    }
                    None => Ok(Val::Num(0.0)),
                }
            }
        }
    }

    pub(super) fn bump_nr(&mut self) {
        self.bump_slot(self.sp.nr);
        self.bump_slot(self.sp.fnr);
    }

    fn bump_nr_by(&mut self, delta: u64) {
        if delta == 0 {
            return;
        }
        let d = delta as f64;
        self.bump_slot_by(self.sp.nr, d);
        self.bump_slot_by(self.sp.fnr, d);
    }

    fn bump_slot(&mut self, i: usize) {
        let c = &mut self.globals.vals[i];
        let n = match c {
            Cell::Scalar(v) => num_of(v),
            Cell::Untyped | Cell::Array(_) => 0.0,
        };
        *c = Cell::Scalar(Val::Num(n + 1.0));
    }

    fn bump_slot_by(&mut self, i: usize, d: f64) {
        let c = &mut self.globals.vals[i];
        let n = match c {
            Cell::Scalar(v) => num_of(v),
            Cell::Untyped | Cell::Array(_) => 0.0,
        };
        *c = Cell::Scalar(Val::Num(n + d));
    }

    // ---------------------------------------------------------------- statements

    pub(super) fn exec(&mut self, s: &Stmt) -> EResult<()> {
        match s {
            Stmt::Expr(e) => {
                match e {
                    Expr::Assign("=", lv, rhs) => {
                        if matches!(&**rhs, Expr::Concat(..)) {
                            if self.try_self_concat(lv, rhs, false)?.is_some() {
                                return Ok(());
                            }
                        }
                        if let (Expr::Var(vn, vslot), Expr::Builtin(fname, bargs)) = (&**lv, &**rhs) {
                            if fname == "sprintf" && !bargs.is_empty() && !special_scalar(vn) {
                                if let Expr::Str(fmt_lit) = &bargs[0] {
                                    let pure = bargs[1..].iter().all(|a| expr_is_pure_leaf(a) || !expr_can_mutate(a, self.prog));
                                    if pure {
                                        let mut buf = std::mem::take(&mut self.fmt_buf);
                                        buf.clear();
                                        let ok = self.try_printf_simple(fmt_lit, &bargs[1..], &mut buf);
                                        match ok {
                                            Ok(true) => {
                                                let raw = self.resolve_slot(vn, vslot);
                                                let cell = self.cell_at_mut(raw);
                                                if let Cell::Scalar(v) = cell {
                                                    update_val_str(v, &buf);
                                                } else {
                                                    *cell = Cell::Scalar(val_str_ref(&buf));
                                                }
                                                buf.clear();
                                                self.fmt_buf = buf;
                                                return Ok(());
                                            }
                                            Ok(false) => {
                                                buf.clear();
                                                self.fmt_buf = buf;
                                            }
                                            Err(err) => {
                                                buf.clear();
                                                self.fmt_buf = buf;
                                                return Err(err);
                                            }
                                        }
                                    }
                                }
                            }
                            if fname == "gensub" && bargs.len() >= 3 && !special_scalar(vn) {
                                let re = self.re_of(&bargs[0])?;
                                let repl_owned: String;
                                let repl: &str = match &bargs[1] {
                                    Expr::Str(lit) => lit.as_str(),
                                    e => {
                                        repl_owned = self.with_expr_str(e, |s| s.to_string())?;
                                        &repl_owned
                                    }
                                };
                                let (global, nth) = match &bargs[2] {
                                    Expr::Num(n) => {
                                        let ni = n.trunc() as i64;
                                        (false, if ni < 1 { 1 } else { ni as usize })
                                    }
                                    Expr::Str(s) if s.starts_with('g') || s.starts_with('G') => (true, 1usize),
                                    e => {
                                        let hv = self.eval(e)?;
                                        let cf = self.convfmt();
                                        let hs = str_of(&hv, &cf);
                                        if hs.starts_with('g') || hs.starts_with('G') {
                                            (true, 1usize)
                                        } else {
                                            let ni = num_of(&hv).trunc() as i64;
                                            (false, if ni < 1 { 1 } else { ni as usize })
                                        }
                                    }
                                };
                                let is_field0 = match bargs.get(3) {
                                    None => true,
                                    Some(Expr::Field(fe)) => matches!(&**fe, Expr::Num(k) if *k == 0.0),
                                    _ => false,
                                };
                                let mut buf = std::mem::take(&mut self.fmt_buf);
                                buf.clear();
                                let res: EResult<()> = if is_field0 {
                                    self.ensure_record();
                                    gensub_exec_into(&re, &self.fields[0], repl, global, nth, &mut buf);
                                    Ok(())
                                } else {
                                    self.with_expr_str(bargs.get(3).unwrap(), |src| {
                                        gensub_exec_into(&re, src, repl, global, nth, &mut buf);
                                    })
                                };
                                if res.is_ok() {
                                    let raw = self.resolve_slot(vn, vslot);
                                    let cell = self.cell_at_mut(raw);
                                    if let Cell::Scalar(v) = cell {
                                        update_val_str(v, &buf);
                                    } else {
                                        *cell = Cell::Scalar(val_str_ref(&buf));
                                    }
                                }
                                buf.clear();
                                self.fmt_buf = buf;
                                return res;
                            }
                        }
                        if let (Expr::Index(n, idx, slot), Expr::Field(vf)) = (&**lv, &**rhs) {
                            if let ([Expr::Field(kf)], Expr::Num(vfi)) = (idx.as_slice(), &**vf) {
                                if let Expr::Num(kfi) = **kf {
                                    if kfi >= 0.0 && *vfi >= 0.0 {
                                        let a = self.get_array_at(n, slot)?;
                                        let v = self.get_field(*vfi as usize);
                                        let k = self.field_str(kfi as usize);
                                        a.borrow_mut().set_str(k, v);
                                        return Ok(());
                                    }
                                }
                            }
                        }
                        // Fast paths for `a[i] = rhs` (dense int key) and `a["k" expr] = rhs` (borrowed concat key).
                        if let Expr::Index(n, idx, slot) = &**lv {
                            if let [ke] = idx.as_slice() {
                                if let Some(di) = self.peek_dense_idx(ke) {
                                    let val = self.eval(rhs)?;
                                    let a = self.get_array_at(n, slot)?;
                                    a.borrow_mut().set_int(di, val);
                                    return Ok(());
                                }
                                if let Expr::Concat(ca, cb) = ke {
                                    if let Expr::Str(lit) = &**ca {
                                        let mut key_buf = std::mem::take(&mut self.sub_buf);
                                        key_buf.clear();
                                        key_buf.push_str(lit);
                                        let eval_res: EResult<Val> = (|| {
                                            let kb = self.eval(cb)?;
                                            match &kb {
                                                Val::Str(ys) | Val::StrNum(ys, _) => key_buf.push_str(ys),
                                                Val::Uninit => {}
                                                Val::Num(num) => {
                                                    let cf = self.convfmt();
                                                    push_num_fast(&mut key_buf, *num, &cf);
                                                }
                                            }
                                            self.eval(rhs)
                                        })();
                                        match eval_res {
                                            Ok(val) => {
                                                let a = self.get_array_at(n, slot);
                                                match a {
                                                    Ok(arr) => {
                                                        arr.borrow_mut().set_str(&key_buf, val);
                                                        self.sub_buf = key_buf;
                                                        return Ok(());
                                                    }
                                                    Err(e) => {
                                                        self.sub_buf = key_buf;
                                                        return Err(e);
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                self.sub_buf = key_buf;
                                                return Err(e);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Expr::Incr(_, d, lv) => {
                        if let Expr::Var(n, slot) = &**lv {
                            if n != "NF" {
                                let raw = self.resolve_slot(n, slot);
                                if matches!(self.cell_at(raw), Cell::Array(_)) {
                                    return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                                }
                                self.on_special_raw_write(raw);
                                let old = cell_num(self.cell_at(raw));
                                *self.cell_at_mut(raw) = Cell::Scalar(Val::Num(old + *d as f64));
                                return Ok(());
                            }
                        }
                        if let Expr::Index(n, idx, slot) = &**lv {
                            if let [Expr::Field(fe)] = idx.as_slice() {
                                if let Expr::Num(kf) = **fe {
                                    if kf >= 0.0 {
                                        self.add_num_array_field(n, slot, kf as usize, *d as f64)?;
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }
                    Expr::Assign(op, lv, rhs) if *op != "=" => {
                        if let Expr::Var(n, slot) = &**lv {
                            if n != "NF" {
                                let r = self.eval_num(rhs)?;
                                let raw = self.resolve_slot(n, slot);
                                if matches!(self.cell_at(raw), Cell::Array(_)) {
                                    return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                                }
                                self.on_special_raw_write(raw);
                                let old = cell_num(self.cell_at(raw));
                                let nv = arith(&op[..1], old, r)?;
                                *self.cell_at_mut(raw) = Cell::Scalar(Val::Num(nv));
                                return Ok(());
                            }
                        }
                        if let Expr::Index(n, idx, slot) = &**lv {
                            if let [ke] = idx.as_slice() {
                                if !expr_can_mutate(rhs, self.prog) {
                                    if let Expr::Field(fe) = ke {
                                        if let Expr::Num(kf) = **fe {
                                            if kf >= 0.0 {
                                                let r = self.eval_num(rhs)?;
                                                if *op == "+=" {
                                                    self.add_num_array_field(n, slot, kf as usize, r)?;
                                                    return Ok(());
                                                }
                                                if *op == "-=" {
                                                    self.add_num_array_field(n, slot, kf as usize, -r)?;
                                                    return Ok(());
                                                }
                                                let a = self.get_array_at(n, slot)?;
                                                let k = self.field_str(kf as usize);
                                                let mut m = a.borrow_mut();
                                                m.update_num(k, &op[..1], r)?;
                                                return Ok(());
                                            }
                                        }
                                    } else if let Some(di) = self.peek_dense_idx(ke) {
                                        let r = self.eval_num(rhs)?;
                                        let a = self.get_array_at(n, slot)?;
                                        a.borrow_mut().update_num_int(di, &op[..1], r)?;
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                self.eval(e)?;
            }
            Stmt::Print(args, dest) => {
                self.exec_print(args, dest.as_ref())?;
            }
            Stmt::Printf(args, dest) => {
                if args.is_empty() {
                    return Err(Ctl::Err("printf: no format".into()));
                }
                let mut buf = std::mem::take(&mut self.fmt_buf);
                buf.clear();
                let res: EResult<()> = (|| {
                    if let Expr::Str(fmt_lit) = &args[0] {
                        if !args[1..].iter().any(|a| expr_can_mutate(a, self.prog))
                            && self.try_printf_simple(fmt_lit, &args[1..], &mut buf)?
                        {
                            if dest.is_none() {
                                if let Some(w) = self.out.as_mut() {
                                    if write_awk_str(w, &buf).is_err() {
                                        self.broken = true;
                                        return Err(Ctl::Exit(141));
                                    }
                                }
                                return Ok(());
                            }
                            return self.emit(dest.as_ref(), &buf, "");
                        }
                    }
                    let cf = self.convfmt();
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
                    for a in &args[1..] {
                        match self.eval(a) {
                            Ok(v) => vals.push(v),
                            Err(err) => {
                                vals.clear();
                                self.fmt_args = vals;
                                return Err(err);
                            }
                        }
                    }
                    let s_res = sprintf_into(f, &vals, &mut buf);
                    vals.clear();
                    self.fmt_args = vals;
                    s_res.map_err(Ctl::Err)?;
                    self.emit(dest.as_ref(), &buf, "")
                })();
                self.fmt_buf = buf;
                res?;
            }
            Stmt::If(c, a, b) => {
                if self.eval_cond(c)? {
                    self.exec(a)?;
                } else if let Some(b) = b {
                    self.exec(b)?;
                }
            }
            Stmt::While(c, b) => loop {
                if !self.eval_cond(c)? {
                    break;
                }
                match self.exec(b) {
                    Err(Ctl::Break) => break,
                    Err(Ctl::Continue) => continue,
                    r => r?,
                }
            },
            Stmt::Do(b, c) => loop {
                match self.exec(b) {
                    Err(Ctl::Break) => break,
                    Err(Ctl::Continue) => {}
                    r => r?,
                }
                if !self.eval_cond(c)? {
                    break;
                }
            },
            Stmt::For(init, cond, step, body) => {
                if let Some(i) = init {
                    self.exec(i)?;
                }
                loop {
                    if let Some(c) = cond {
                        if !self.eval_cond(c)? {
                            break;
                        }
                    }
                    match self.exec(body) {
                        Err(Ctl::Break) => break,
                        Err(Ctl::Continue) => {}
                        r => r?,
                    }
                    if let Some(s) = step {
                        self.exec(s)?;
                    }
                }
            }
            Stmt::ForIn(var, arr, body) => {
                let a = self.get_array(arr)?;
                let sorted_in: Option<String> = match &self.globals.vals[self.sp.procinfo] {
                    Cell::Array(pi) => {
                        let bm = pi.borrow();
                        if bm.len() == 0 {
                            None
                        } else {
                            bm.get_val("sorted_in").and_then(|v| {
                                let cf = self.convfmt();
                                let s = str_of(&v, &cf);
                                if s.is_empty() || s == "@unsorted" {
                                    None
                                } else {
                                    Some(s)
                                }
                            })
                        }
                    }
                    _ => None,
                };
                let keys: Vec<(Rc<str>, usize)> = if a.borrow().len() == 0 {
                    Vec::new()
                } else if let Some(how) = sorted_in {
                    match how.as_str() {
                        "@ind_str_asc" => {
                            let mut ks = a.borrow().keys_with_idx();
                            ks.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                            ks
                        }
                        "@ind_str_desc" => {
                            let mut ks = a.borrow().keys_with_idx();
                            ks.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                            ks
                        }
                        "@ind_num_asc" | "@ind_num_desc" => {
                            let desc = how == "@ind_num_desc";
                            let mut ks: Vec<(f64, Rc<str>, usize)> = a
                                .borrow()
                                .keys_with_idx()
                                .into_iter()
                                .map(|(k, idx)| (str_to_num(&k), k, idx))
                                .collect();
                            ks.sort_unstable_by(|a, b| {
                                let ord = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1));
                                if desc { ord.reverse() } else { ord }
                            });
                            ks.into_iter().map(|(_, k, idx)| (k, idx)).collect()
                        }
                        "@val_type_asc"
                        | "@val_type_desc"
                        | "@val_str_asc"
                        | "@val_str_desc"
                        | "@val_num_asc"
                        | "@val_num_desc" => {
                            let cf = self.convfmt();
                            let mut items = a.borrow().to_entries_with_idx();
                            sort_awk_entries_with_idx(&mut items, &how, &cf);
                            items.into_iter().map(|(k, _, idx)| (k, idx)).collect()
                        }
                        _ => {
                            let Some(&fi) = self.prog.func_idx.get(how.as_str()) else {
                                return Err(Ctl::Err(format!("fatal: sort comparison function `{}' is not defined", how)));
                            };
                            let items = a.borrow().to_entries_with_idx();
                            let items = self.sort_entries_by_user_fn(fi, items, |e| (e.0.as_ref(), &e.1))?;
                            items.into_iter().map(|(k, _, idx)| (k, idx)).collect()
                        }
                    }
                } else {
                    a.borrow().keys_with_idx()
                };
                let start_del_gen = a.borrow().del_gen;
                let arr_ptr = Rc::as_ptr(&a) as usize;
                let is_special = special_scalar(var);
                let var_raw: Option<u32> = if !is_special {
                    if let Some(fr) = self.frames.last() {
                        if let Some(pi) = fr.func.param_index(var) {
                            Some(LOCAL_BIT | (pi as u32))
                        } else {
                            Some(self.globals.slot_of(var) as u32)
                        }
                    } else {
                        Some(self.globals.slot_of(var) as u32)
                    }
                } else {
                    None
                };
                let depth = self.frames.len();
                let prev_hint = self.forin_hint;
                let mut res: EResult<()> = Ok(());
                for (k, idx) in keys {
                    if a.borrow().del_gen != start_del_gen && !a.borrow().contains_key(k.as_ref()) {
                        continue;
                    }
                    if let Some(raw) = var_raw {
                        let c = self.cell_at_mut(raw);
                        if let Cell::Scalar(v) = c {
                            update_val_strnum(v, &k);
                        } else {
                            *c = Cell::Scalar(strnum(&k));
                        }
                        self.forin_hint = if idx != usize::MAX {
                            Some((raw, depth, arr_ptr, idx))
                        } else {
                            None
                        };
                    } else {
                        self.set_var(var, strnum(&k));
                        self.forin_hint = None;
                    }
                    match self.exec(body) {
                        Err(Ctl::Break) => break,
                        Err(Ctl::Continue) => {}
                        Err(e) => {
                            res = Err(e);
                            break;
                        }
                        Ok(()) => {}
                    }
                }
                self.forin_hint = prev_hint;
                res?;
            }
            Stmt::Switch(scrut, arms) => {
                let sv = self.eval(scrut)?;
                let numeric = |v: &Val| matches!(v, Val::Num(_) | Val::StrNum(..) | Val::Uninit);
                let mut match_idx: Option<usize> = None;
                let mut default_idx: Option<usize> = None;
                let ic = self.icase();
                let cf = self.convfmt();
                let sv_str = str_of(&sv, &cf);
                for (ai, (label, _)) in arms.iter().enumerate() {
                    match label {
                        None => {
                            if default_idx.is_none() {
                                default_idx = Some(ai);
                            }
                        }
                        Some(SwitchCase::Num(cn)) => {
                            let hit = if numeric(&sv) {
                                num_of(&sv) == *cn
                            } else {
                                let cs = fmt_num(*cn, &cf);
                                if ic { cmp_str_icase(&sv_str, &cs) == std::cmp::Ordering::Equal } else { sv_str == cs }
                            };
                            if hit {
                                match_idx = Some(ai);
                                break;
                            }
                        }
                        Some(SwitchCase::Str(cs)) => {
                            let hit = if ic {
                                cmp_str_icase(&sv_str, cs) == std::cmp::Ordering::Equal
                            } else {
                                sv_str == *cs
                            };
                            if hit {
                                match_idx = Some(ai);
                                break;
                            }
                        }
                        Some(SwitchCase::Ere(ei)) => {
                            let re = self.reg_at(*ei)?;
                            if re.is_match(&sv_str) {
                                match_idx = Some(ai);
                                break;
                            }
                        }
                    }
                }
                if let Some(start_arm) = match_idx.or(default_idx) {
                    'sw: for (_, body) in &arms[start_arm..] {
                        for st in body {
                            match self.exec(st) {
                                Ok(()) => {}
                                Err(Ctl::Break) => break 'sw,
                                Err(e) => return Err(e),
                            }
                        }
                    }
                }
            }
            Stmt::Block(v) => {
                for s in v {
                    self.exec(s)?;
                }
            }
            Stmt::Next => return Err(Ctl::Next),
            Stmt::NextFile => return Err(Ctl::NextFile),
            Stmt::Exit(e) => {
                let code = match e {
                    Some(e) => num_of(&self.eval(e)?) as i32,
                    None => self.exiting.unwrap_or(0),
                };
                return Err(Ctl::Exit(code));
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Val::Uninit,
                };
                return Err(Ctl::Return(v));
            }
            Stmt::Break => return Err(Ctl::Break),
            Stmt::Continue => return Err(Ctl::Continue),
            Stmt::Delete(n, idx) => {
                let a = self.get_array(n)?;
                match idx {
                    None => *a.borrow_mut() = OrdMap::default(),
                    Some(idx) => {
                        let mut key_buf = std::mem::take(&mut self.sub_buf);
                        let r = self.fill_subscript(idx, &mut key_buf);
                        if let Err(e) = r {
                            self.sub_buf = key_buf;
                            return Err(e);
                        }
                        a.borrow_mut().remove(&key_buf);
                        self.sub_buf = key_buf;
                    }
                }
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn exec_print(&mut self, args: &[Expr], dest: Option<&(&'static str, Expr)>) -> EResult<()> {
        let is_field0 = args.is_empty()
            || matches!(args, [Expr::Field(fe)] if matches!(**fe, Expr::Num(k) if k == 0.0));
        if is_field0 {
            self.ensure_record();
            let ors = self.sget_slot(self.sp.ors);
            match dest {
                None => {
                    if let Some(w) = self.out.as_mut() {
                        if write_awk_str(w, &self.fields[0]).is_err() || write_awk_str(w, &ors).is_err() {
                            self.broken = true;
                            return Err(Ctl::Exit(141));
                        }
                    }
                }
                Some((op, e)) => {
                    let key_owned: String;
                    let key: &str = match e {
                        Expr::Str(lit) => lit.as_str(),
                        _ => {
                            let cf = self.convfmt();
                            let v = self.eval(e)?;
                            key_owned = str_of(&v, &cf);
                            &key_owned
                        }
                    };
                    if key.is_empty() {
                        return Err(Ctl::Err(format!("fatal: expression for `{}' redirection has null string value", op)));
                    }
                    match self.resolve_out_target(*op, key)? {
                        OutTarget::Stdout => {
                            if let Some(w) = self.out.as_mut() {
                                if write_awk_str(w, &self.fields[0]).is_err() || write_awk_str(w, &ors).is_err() {
                                    self.broken = true;
                                    return Err(Ctl::Exit(141));
                                }
                            }
                        }
                        OutTarget::Stderr => {
                            let _ = self.flush_out_buf();
                            if let Some(ref f) = self.io.fds[2] {
                                let mut w = &**f;
                                let _ = write_awk_str(&mut w, &self.fields[0]);
                                let _ = write_awk_str(&mut w, &ors);
                            }
                        }
                        OutTarget::Stream(idx) => {
                            let line = &self.fields[0];
                            match &mut self.outs[idx].1 {
                                OutStream::File(f) => {
                                    let _ = write_awk_str(f, line);
                                    let _ = write_awk_str(f, &ors);
                                }
                                OutStream::Cmd(_, writer) => {
                                    let _ = write_awk_str(writer, line);
                                    let _ = write_awk_str(writer, &ors);
                                }
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        let pure_args = !args.iter().any(|a| expr_can_mutate(a, self.prog));
        let mut buf = std::mem::take(&mut self.fmt_buf);
        buf.clear();
        let res: EResult<()> = (|| {
            if pure_args {
                let mut multi_field_done = false;
                if !self.fields_valid && !self.csv && self.field_mode == 0 {
                    fn check_print_atoms(e: &Expr, max_k: &mut usize) -> bool {
                        match e {
                            Expr::Str(_) => true,
                            Expr::Field(fe) => {
                                if let Expr::Num(kf) = **fe {
                                    let ki = kf as usize;
                                    if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
                                        if ki > *max_k {
                                            *max_k = ki;
                                        }
                                        return true;
                                    }
                                }
                                false
                            }
                            Expr::Builtin(bname, bargs) => match bname.as_str() {
                                "substr" if matches!(bargs.len(), 2 | 3) => {
                                    check_print_atoms(&bargs[0], max_k)
                                        && matches!(&bargs[0], Expr::Field(_) | Expr::Str(_))
                                        && matches!(bargs[1], Expr::Num(_))
                                        && bargs.get(2).is_none_or(|e| matches!(e, Expr::Num(_)))
                                }
                                "tolower" | "toupper" | "length" if bargs.len() == 1 => {
                                    matches!(&bargs[0], Expr::Field(_)) && check_print_atoms(&bargs[0], max_k)
                                }
                                _ => false,
                            },
                            Expr::Concat(a, b) => {
                                check_print_atoms(a, max_k) && check_print_atoms(b, max_k)
                            }
                            _ => false,
                        }
                    }
                    fn emit_print_atoms(
                        e: &Expr,
                        rec: &str,
                        spans: &[(usize, usize); 16],
                        count: usize,
                        buf: &mut String,
                    ) {
                        match e {
                            Expr::Str(s) => buf.push_str(s.as_str()),
                            Expr::Field(fe) => {
                                if let Expr::Num(kf) = **fe {
                                    let fi = kf as usize - 1;
                                    if fi < count {
                                        let (s, e) = spans[fi];
                                        buf.push_str(&rec[s..e]);
                                    }
                                }
                            }
                            Expr::Builtin(bname, bargs) => {
                                let src_s: &str = match &bargs[0] {
                                    Expr::Str(lit) => lit.as_str(),
                                    Expr::Field(fe) => {
                                        if let Expr::Num(kf) = **fe {
                                            let fi = kf as usize - 1;
                                            if fi < count {
                                                let (s, e) = spans[fi];
                                                &rec[s..e]
                                            } else {
                                                ""
                                            }
                                        } else {
                                            ""
                                        }
                                    }
                                    _ => "",
                                };
                                match bname.as_str() {
                                    "substr" => {
                                        let m = match bargs[1] { Expr::Num(v) => v, _ => 0.0 };
                                        let start = if m.is_nan() || m < 1.0 { 1.0 } else { m.trunc() };
                                        let len = match bargs.get(2) {
                                            Some(Expr::Num(l)) => {
                                                if !(*l >= 1.0) { return; }
                                                l.trunc()
                                            }
                                            _ => f64::INFINITY,
                                        };
                                        if src_s.is_ascii() {
                                            let n = src_s.len();
                                            if start <= n as f64 {
                                                let skip = start as usize - 1;
                                                let end = if len >= n as f64 { n } else { skip.saturating_add(len as usize).min(n) };
                                                buf.push_str(&src_s[skip..end]);
                                            }
                                        } else {
                                            let nchars = crate::shell::logical_char_count(src_s) as f64;
                                            if start <= nchars {
                                                let skip = start as usize - 1;
                                                let take = if len >= nchars { usize::MAX } else { len as usize };
                                                buf.push_str(&crate::shell::logical_char_slice(src_s, skip, take));
                                            }
                                        }
                                    }
                                    "tolower" | "toupper" => {
                                        let is_lower = bname == "tolower";
                                        if src_s.is_ascii() {
                                            let sb = src_s.as_bytes();
                                            let mut chunk = [0u8; 256];
                                            let mut off = 0usize;
                                            buf.reserve(sb.len());
                                            while off < sb.len() {
                                                let n = (sb.len() - off).min(256);
                                                if is_lower {
                                                    for k in 0..n { chunk[k] = sb[off + k].to_ascii_lowercase(); }
                                                } else {
                                                    for k in 0..n { chunk[k] = sb[off + k].to_ascii_uppercase(); }
                                                }
                                                buf.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
                                                off += n;
                                            }
                                        } else if is_lower {
                                            buf.push_str(&src_s.to_lowercase());
                                        } else {
                                            buf.push_str(&src_s.to_uppercase());
                                        }
                                    }
                                    "length" => {
                                        let n = if src_s.is_ascii() {
                                            src_s.len()
                                        } else {
                                            crate::shell::logical_char_count(src_s)
                                        };
                                        let mut nb = [0u8; 24];
                                        buf.push_str(fmt_u64_stack(n as u64, b'u', &mut nb));
                                    }
                                    _ => {}
                                }
                            }
                            Expr::Concat(a, b) => {
                                emit_print_atoms(a, rec, spans, count, buf);
                                emit_print_atoms(b, rec, spans, count, buf);
                            }
                            _ => {}
                        }
                    }
                    let mut max_k = 0usize;
                    let mut all_const_f = true;
                    for a in args {
                        if !check_print_atoms(a, &mut max_k) {
                            all_const_f = false;
                            break;
                        }
                    }
                    if all_const_f && max_k >= 1 {
                        let rs_nonempty = matches!(
                            &self.globals.vals[self.sp.rs],
                            Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if !s.is_empty()
                        );
                        let fs_sep = if rs_nonempty {
                            match &self.globals.vals[self.sp.fs] {
                                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.len() == 1 => {
                                    let b = s.as_bytes()[0];
                                    if b != b' ' && b < 0x80 && !b"^$.[]|()*+?{\\".contains(&b) {
                                        Some(b)
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            }
                        } else {
                            None
                        };
                        if let Some(fb) = fs_sep {
                            let rec = &self.fields[0];
                            let rb = rec.as_bytes();
                            let mut spans = [(0usize, 0usize); 16];
                            let mut count = 0usize;
                            if !rb.is_empty() {
                                let mut pos = 0usize;
                                while count < max_k {
                                    match memchr::memchr(fb, &rb[pos..]) {
                                        Some(rel) => {
                                            spans[count] = (pos, pos + rel);
                                            count += 1;
                                            pos += rel + 1;
                                        }
                                        None => {
                                            spans[count] = (pos, rb.len());
                                            count += 1;
                                            break;
                                        }
                                    }
                                }
                            }
                            let ofs_rc = if args.len() > 1 {
                                Some(self.sget_slot(self.sp.ofs))
                            } else {
                                None
                            };
                            let ofs_s = ofs_rc.as_deref().map_or("", String::as_str);
                            for (idx, a) in args.iter().enumerate() {
                                if idx > 0 {
                                    buf.push_str(ofs_s);
                                }
                                emit_print_atoms(a, &self.fields[0], &spans, count, &mut buf);
                            }
                            multi_field_done = true;
                        }
                    }
                }
                if !multi_field_done {
                    let ofmt = self.ofmt();
                    let ofs = if args.len() > 1 {
                        Some(self.sget_slot(self.sp.ofs))
                    } else {
                        None
                    };
                    let ofs_s = ofs.as_deref().map_or("", String::as_str);
                    for (idx, a) in args.iter().enumerate() {
                        if idx > 0 {
                            buf.push_str(ofs_s);
                        }
                        self.push_expr_text(a, &ofmt, &mut buf)?;
                    }
                }
            } else {
                let ofmt = self.ofmt();
                let mut parts = Vec::with_capacity(args.len());
                for a in args {
                    let v = self.eval(a)?;
                    parts.push(match v {
                        Val::Num(n) => fmt_num(n, &ofmt),
                        other => str_of(&other, &ofmt),
                    });
                }
                let ofs = self.sget_slot(self.sp.ofs);
                for (idx, p) in parts.iter().enumerate() {
                    if idx > 0 {
                        buf.push_str(&ofs);
                    }
                    buf.push_str(p);
                }
            }
            if dest.is_none() {
                if let Cell::Scalar(Val::Str(ors) | Val::StrNum(ors, _)) = &self.globals.vals[self.sp.ors] {
                    let ors_str: &str = ors.as_str();
                    if let Some(w) = self.out.as_mut() {
                        if write_awk_str(w, &buf).is_err() || write_awk_str(w, ors_str).is_err() {
                            self.broken = true;
                            return Err(Ctl::Exit(141));
                        }
                    }
                    return Ok(());
                }
            }
            let ors = self.sget_slot(self.sp.ors);
            self.emit(dest, &buf, &ors)
        })();
        self.fmt_buf = buf;
        res
    }

    #[inline]
    fn push_concat_text(&mut self, e: &Expr, cf: &str, out: &mut String) -> EResult<()> {
        if let Expr::Concat(a, b) = e {
            self.push_concat_text(a, cf, out)?;
            self.push_concat_text(b, cf, out)
        } else {
            self.push_expr_text(e, cf, out)
        }
    }

    #[inline]
    pub(super) fn push_expr_text(&mut self, e: &Expr, num_fmt: &str, out: &mut String) -> EResult<()> {
        match e {
            Expr::Str(lit) => out.push_str(lit),
            Expr::Num(n) => out.push_str(&fmt_num(*n, num_fmt)),
            Expr::Concat(a, b) => {
                let cf = self.convfmt();
                self.push_concat_text(a, &cf, out)?;
                self.push_concat_text(b, &cf, out)?;
            }
            Expr::Field(fe) => {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        out.push_str(self.field_str(k as usize));
                        return Ok(());
                    }
                }
                let v = self.eval(e)?;
                let mut tmp = String::new();
                out.push_str(val_as_str(&v, num_fmt, &mut tmp));
            }
            Expr::Var(n, slot) if n != "NF" => {
                let raw = self.resolve_slot(n, slot);
                let c = self.cell_at_mut(raw);
                match c {
                    Cell::Untyped => {
                        *c = Cell::Scalar(Val::Uninit);
                    }
                    Cell::Scalar(Val::Uninit) => {}
                    Cell::Array(_) => {
                        return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", n)));
                    }
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => out.push_str(s),
                    Cell::Scalar(Val::Num(x)) => {
                        let x = *x;
                        out.push_str(&fmt_num(x, num_fmt));
                    }
                }
            }
            Expr::Builtin(bname, bargs) => match bname.as_str() {
                "tolower" | "toupper" => {
                    if let Some(e0) = bargs.first() {
                        let is_lower = bname == "tolower";
                        self.with_expr_str(e0, |st| {
                            if st.is_ascii() {
                                let sb = st.as_bytes();
                                let mut chunk = [0u8; 256];
                                let mut off = 0usize;
                                out.reserve(sb.len());
                                while off < sb.len() {
                                    let n = (sb.len() - off).min(256);
                                    if is_lower {
                                        for k in 0..n {
                                            chunk[k] = sb[off + k].to_ascii_lowercase();
                                        }
                                    } else {
                                        for k in 0..n {
                                            chunk[k] = sb[off + k].to_ascii_uppercase();
                                        }
                                    }
                                    // ASCII bytes are always valid UTF-8.
                                    out.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
                                    off += n;
                                }
                            } else if is_lower {
                                out.push_str(&st.to_lowercase());
                            } else {
                                out.push_str(&st.to_uppercase());
                            }
                        })?;
                    }
                }
                "substr" => {
                    if let Some(e0) = bargs.first() {
                        let e0_owned = if expr_can_mutate(e0, self.prog) {
                            Some(self.with_expr_str(e0, |s| s.to_string())?)
                        } else {
                            None
                        };
                        let m = match bargs.get(1) { Some(e) => self.eval_num(e)?, None => 0.0 };
                        let start = if m.is_nan() || m < 1.0 { 1.0 } else { m.trunc() };
                        let len = if let Some(e2) = bargs.get(2) {
                            let l = self.eval_num(e2)?;
                            if !(l >= 1.0) {
                                return Ok(());
                            }
                            l.trunc()
                        } else {
                            f64::INFINITY
                        };
                        let mut push_sub = |st: &str| {
                            if st.is_ascii() {
                                let n = st.len();
                                if start <= n as f64 {
                                    let skip = start as usize - 1;
                                    let end = if len >= n as f64 { n } else { skip.saturating_add(len as usize).min(n) };
                                    out.push_str(&st[skip..end]);
                                }
                            } else {
                                let nchars = crate::shell::logical_char_count(st) as f64;
                                if start <= nchars {
                                    let skip = start as usize - 1;
                                    let take = if len >= nchars { usize::MAX } else { len as usize };
                                    out.push_str(&crate::shell::logical_char_slice(st, skip, take));
                                }
                            }
                        };
                        match e0_owned {
                            Some(ref st) => push_sub(st),
                            None => self.with_expr_str(e0, push_sub)?,
                        }
                    }
                }
                "gensub" if bargs.len() >= 3 => {
                    let re = self.re_of(&bargs[0])?;
                    let repl_owned;
                    let repl: &str = match &bargs[1] {
                        Expr::Str(lit) => lit.as_str(),
                        e => {
                            repl_owned = self.with_expr_str(e, |s| s.to_string())?;
                            &repl_owned
                        }
                    };
                    let (global, nth) = match &bargs[2] {
                        Expr::Num(n) => {
                            let ni = n.trunc() as i64;
                            (false, if ni < 1 { 1 } else { ni as usize })
                        }
                        Expr::Str(s) if s.starts_with('g') || s.starts_with('G') => (true, 1),
                        e => {
                            let hv = self.eval(e)?;
                            let cf = self.convfmt();
                            let hs = str_of(&hv, &cf);
                            if hs.starts_with('g') || hs.starts_with('G') {
                                (true, 1)
                            } else {
                                let ni = num_of(&hv).trunc() as i64;
                                (false, if ni < 1 { 1 } else { ni as usize })
                            }
                        }
                    };
                    if let Some(t) = bargs.get(3) {
                        self.with_expr_str(t, |src| gensub_exec_into(&re, src, repl, global, nth, out))?;
                    } else {
                        self.ensure_record();
                        gensub_exec_into(&re, &self.fields[0], repl, global, nth, out);
                    }
                }
                "sprintf" if !bargs.is_empty() => {
                    if let Expr::Str(fmt_lit) = &bargs[0] {
                        if !bargs[1..].iter().any(|a| expr_can_mutate(a, self.prog))
                            && self.try_printf_simple(fmt_lit, &bargs[1..], out)?
                        {
                            return Ok(());
                        }
                    }
                    let v = self.eval(e)?;
                    let mut tmp = String::new();
                    out.push_str(val_as_str(&v, num_fmt, &mut tmp));
                }
                _ => {
                    let v = self.eval(e)?;
                    let mut tmp = String::new();
                    out.push_str(val_as_str(&v, num_fmt, &mut tmp));
                }
            },
            _ => {
                let v = self.eval(e)?;
                let mut tmp = String::new();
                out.push_str(val_as_str(&v, num_fmt, &mut tmp));
            }
        }
        Ok(())
    }

    /// Zero-allocation fast path for `printf` with a literal format containing only simple
    /// Fast path for `printf`/`sprintf` with simple `%%`, `%s`, `%[-+ #0]*[0-9]*(\.[0-9]*)?[diuxXofF]`
    /// specifiers: evaluates arguments directly into `out` without allocating `Vec<Val>`.
    pub(super) fn try_printf_simple(&mut self, fmt: &str, args: &[Expr], out: &mut String) -> EResult<bool> {
        const F_MINUS: u8 = 1;
        const F_PLUS: u8 = 2;
        const F_SPACE: u8 = 4;
        const F_HASH: u8 = 8;
        const F_ZERO: u8 = 16;
        let cache_hit = self.fmt_cache.as_ref().is_some_and(|(cf, _)| cf == fmt);
        if !cache_hit {
            let compiled = compile_printf_simple(fmt);
            self.fmt_cache = Some((fmt.to_string(), compiled));
        }
        let cached = self.fmt_cache.take();
        let Some((cached_fmt, Some(parts))) = cached else {
            self.fmt_cache = cached;
            return Ok(false);
        };
        let needed_args = parts
            .iter()
            .filter(|p| !matches!(p, PrintfPart::Lit(..) | PrintfPart::Pct))
            .count();
        if args.len() < needed_args {
            self.fmt_cache = Some((cached_fmt, Some(parts)));
            return Ok(false);
        }
        let mut ai = 0usize;
        let res: EResult<()> = (|| {
            if !self.fields_valid && !self.csv && self.field_mode == 0 && !args.is_empty() && needed_args == args.len() {
                let mut max_k = 0usize;
                let mut all_const_f = true;
                let mut pi = 0usize;
                for &part in &parts {
                    match part {
                        PrintfPart::Lit(..) | PrintfPart::Pct => {}
                        PrintfPart::Str | PrintfPart::Int { .. } | PrintfPart::Float { .. } => {
                            let ok = match &args[pi] {
                                Expr::Field(fe) => {
                                    if let Expr::Num(kf) = **fe {
                                        let ki = kf as usize;
                                        if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
                                            if ki > max_k { max_k = ki; }
                                            true
                                        } else { false }
                                    } else { false }
                                }
                                Expr::Num(_) if !matches!(part, PrintfPart::Str) => true,
                                Expr::Str(_) if matches!(part, PrintfPart::Str) => true,
                                _ => false,
                            };
                            if !ok {
                                all_const_f = false;
                                break;
                            }
                            pi += 1;
                        }
                    }
                }
                if all_const_f && max_k >= 1 {
                    let rs_nonempty = matches!(
                        &self.globals.vals[self.sp.rs],
                        Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if !s.is_empty()
                    );
                    let fs_sep = if rs_nonempty {
                        match &self.globals.vals[self.sp.fs] {
                            Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.len() == 1 => {
                                let b = s.as_bytes()[0];
                                if b != b' ' && b < 0x80 {
                                    Some(b)
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(fb) = fs_sep {
                        let rec = &self.fields[0];
                        let rb = rec.as_bytes();
                        let mut spans = [(0usize, 0usize); 16];
                        let mut count = 0usize;
                        if !rb.is_empty() {
                            let mut pos = 0usize;
                            while count < max_k {
                                match memchr::memchr(fb, &rb[pos..]) {
                                    Some(rel) => {
                                        spans[count] = (pos, pos + rel);
                                        count += 1;
                                        pos += rel + 1;
                                    }
                                    None => {
                                        spans[count] = (pos, rb.len());
                                        count += 1;
                                        break;
                                    }
                                }
                            }
                        }
                        fn field_slice<'a>(
                            arg: &'a Expr,
                            rec: &'a str,
                            spans: &[(usize, usize); 16],
                            count: usize,
                        ) -> &'a str {
                            match arg {
                                Expr::Str(lit) => lit.as_str(),
                                Expr::Field(fe) => {
                                    if let Expr::Num(kf) = **fe {
                                        let fi = kf as usize - 1;
                                        if fi < count {
                                            let (s, e) = spans[fi];
                                            return &rec[s..e];
                                        }
                                    }
                                    ""
                                }
                                _ => "",
                            }
                        }
                        let field_num = |arg: &Expr| -> f64 {
                            match arg {
                                Expr::Num(n) => *n,
                                _ => str_to_num(field_slice(arg, rec, &spans, count)),
                            }
                        };
                        for &part in &parts {
                            match part {
                                PrintfPart::Lit(s, e) => out.push_str(&cached_fmt[s..e]),
                                PrintfPart::Pct => out.push('%'),
                                PrintfPart::Str => {
                                    out.push_str(field_slice(&args[ai], rec, &spans, count));
                                    ai += 1;
                                }
                                PrintfPart::Int { conv, flags, width, prec } => {
                                    let v = field_num(&args[ai]);
                                    ai += 1;
                                    push_int_formatted(out, v, conv, flags, width, prec);
                                }
                                PrintfPart::Float { flags, width, prec: p } => {
                                    let v = field_num(&args[ai]);
                                    ai += 1;
                                    if !push_float_fixed_fast(out, v, flags, width, p) {
                                        let mut s = if v.is_infinite() {
                                            "inf".to_string()
                                        } else if v.is_nan() {
                                            "nan".to_string()
                                        } else {
                                            format!("{:.*}", p, v.abs())
                                        };
                                        if (flags & F_HASH) != 0 && p == 0 {
                                            s.push('.');
                                        }
                                        let sign = if v < 0.0 {
                                            "-"
                                        } else if (flags & F_PLUS) != 0 {
                                            "+"
                                        } else if (flags & F_SPACE) != 0 {
                                            " "
                                        } else {
                                            ""
                                        };
                                        let left = (flags & F_MINUS) != 0;
                                        let zero = (flags & F_ZERO) != 0 && !left;
                                        let pad = width.unwrap_or(0).saturating_sub(sign.len() + s.len());
                                        if zero && v.is_finite() {
                                            out.push_str(sign);
                                            push_zeros(out, pad);
                                            out.push_str(&s);
                                        } else if left {
                                            out.push_str(sign);
                                            out.push_str(&s);
                                            push_spaces(out, pad);
                                        } else {
                                            push_spaces(out, pad);
                                            out.push_str(sign);
                                            out.push_str(&s);
                                        }
                                    }
                                }
                            }
                        }
                        return Ok(());
                    }
                }
            }
            for &part in &parts {
                match part {
                    PrintfPart::Lit(s, e) => out.push_str(&cached_fmt[s..e]),
                    PrintfPart::Pct => out.push('%'),
                    PrintfPart::Str => {
                        if let Some(arg) = args.get(ai) {
                            self.push_expr_text(arg, "%.6g", out)?;
                        }
                        ai += 1;
                    }
                    PrintfPart::Int { conv, flags, width, prec } => {
                        let v = match args.get(ai) {
                            Some(arg) => self.eval_num(arg)?,
                            None => 0.0,
                        };
                        ai += 1;
                        push_int_formatted(out, v, conv, flags, width, prec);
                    }
                    PrintfPart::Float { flags, width, prec: p } => {
                        let v = match args.get(ai) {
                            Some(arg) => self.eval_num(arg)?,
                            None => 0.0,
                        };
                        ai += 1;
                        if !push_float_fixed_fast(out, v, flags, width, p) {
                            let mut s = if v.is_infinite() {
                                "inf".to_string()
                            } else if v.is_nan() {
                                "nan".to_string()
                            } else {
                                format!("{:.*}", p, v.abs())
                            };
                            if (flags & F_HASH) != 0 && p == 0 {
                                s.push('.');
                            }
                            let sign = if v < 0.0 {
                                "-"
                            } else if (flags & F_PLUS) != 0 {
                                "+"
                            } else if (flags & F_SPACE) != 0 {
                                " "
                            } else {
                                ""
                            };
                            let left = (flags & F_MINUS) != 0;
                            let zero = (flags & F_ZERO) != 0 && !left;
                            let pad = width.unwrap_or(0).saturating_sub(sign.len() + s.len());
                            if zero && v.is_finite() {
                                out.push_str(sign);
                                push_zeros(out, pad);
                                out.push_str(&s);
                            } else if left {
                                out.push_str(sign);
                                out.push_str(&s);
                                push_spaces(out, pad);
                            } else {
                                push_spaces(out, pad);
                                out.push_str(sign);
                                out.push_str(&s);
                            }
                        }
                    }
                }
            }
            for arg in &args[ai.min(args.len())..] {
                let _ = self.eval(arg)?;
            }
            Ok(())
        })();
        self.fmt_cache = Some((cached_fmt, Some(parts)));
        res?;
        Ok(true)
    }

    fn resolve_out_target(&mut self, op: &'static str, key: &str) -> EResult<OutTarget> {
        if op != "|" {
            if key == "/dev/stdout" || key == "/dev/fd/1" || key == "-" {
                return Ok(OutTarget::Stdout);
            }
            if key == "/dev/stderr" || key == "/dev/fd/2" {
                return Ok(OutTarget::Stderr);
            }
        }
        if let Some(pos) = self.outs.iter().position(|(n, _)| n == key) {
            return Ok(OutTarget::Stream(pos));
        }
        let stream = if op == "|" {
            let _ = self.flush_out_buf();
            let (ch, writer) = self
                .shell_cmd(key)
                .and_then(|mut c| crate::shell::spawn_piped(&mut c, self.io, 0))
                .map_err(|e| Ctl::Err(e.to_string()))?;
            OutStream::Cmd(ch, writer)
        } else if let Some(fd_num) = awk_dev_fd(key) {
            if let Some(fd) = self.io.get_fd(fd_num) {
                match fd.try_clone() {
                    Ok(f) => OutStream::File(std::io::BufWriter::with_capacity(64 * 1024, f.into())),
                    Err(e) => return Err(Ctl::Err(format!("can't redirect to `{}' ({})", key, crate::shell::io_err_text(&e)))),
                }
            } else if cfg!(windows) || fd_num <= 2 {
                return Err(Ctl::Err(format!("can't redirect to `{}' (Bad file descriptor)", key)));
            } else {
                let p = crate::path::resolve(&self.cwd, key);
                let f = if op == ">>" {
                    crate::umask::open_create(&p, std::fs::OpenOptions::new().create(true).append(true))
                } else {
                    crate::umask::open_create(&p, std::fs::OpenOptions::new().write(true).create(true).truncate(true))
                };
                match f {
                    Ok(f) => OutStream::File(std::io::BufWriter::with_capacity(64 * 1024, f.into())),
                    Err(e) => return Err(Ctl::Err(format!("can't redirect to `{}' ({})", key, crate::shell::io_err_text(&e)))),
                }
            }
        } else {
            let p = crate::path::resolve(&self.cwd, key);
            let f = if op == ">>" {
                crate::umask::open_create(&p, std::fs::OpenOptions::new().create(true).append(true))
            } else {
                crate::umask::open_create(&p, std::fs::OpenOptions::new().write(true).create(true).truncate(true))
            };
            match f {
                Ok(f) => OutStream::File(std::io::BufWriter::with_capacity(64 * 1024, f.into())),
                Err(e) => return Err(Ctl::Err(format!("can't redirect to `{}' ({})", key, crate::shell::io_err_text(&e)))),
            }
        };
        self.outs.push((key.to_string(), stream));
        Ok(OutTarget::Stream(self.outs.len() - 1))
    }

    fn emit(&mut self, dest: Option<&(&'static str, Expr)>, s: &str, ors: &str) -> EResult<()> {
        match dest {
            None => {
                if self.write_out_pair(s, ors).is_err() {
                    self.broken = true;
                    return Err(Ctl::Exit(141));
                }
            }
            Some((op, e)) => {
                let key_owned: String;
                let key: &str = match e {
                    Expr::Str(lit) => lit.as_str(),
                    _ => {
                        let cf = self.convfmt();
                        let v = self.eval(e)?;
                        key_owned = str_of(&v, &cf);
                        &key_owned
                    }
                };
                if key.is_empty() {
                    return Err(Ctl::Err(format!("fatal: expression for `{}' redirection has null string value", op)));
                }
                match self.resolve_out_target(*op, key)? {
                    OutTarget::Stdout => {
                        if self.write_out_pair(s, ors).is_err() {
                            return Err(Ctl::Exit(141));
                        }
                    }
                    OutTarget::Stderr => {
                        let _ = self.flush_out_buf();
                        if let Some(ref f) = self.io.fds[2] {
                            let mut w = &**f;
                            let _ = write_awk_str(&mut w, s);
                            let _ = write_awk_str(&mut w, ors);
                        }
                    }
                    OutTarget::Stream(idx) => match &mut self.outs[idx].1 {
                        OutStream::File(f) => {
                            let _ = write_awk_str(f, s);
                            let _ = write_awk_str(f, ors);
                        }
                        OutStream::Cmd(_, writer) => {
                            let _ = write_awk_str(writer, s);
                            let _ = write_awk_str(writer, ors);
                        }
                    },
                }
            }
        }
        Ok(())
    }

    #[inline]
    pub(super) fn set_rt_newlines(&mut self, n: usize) {
        let matches = match &self.globals.vals[self.sp.rt] {
            Cell::Scalar(Val::Str(r)) => {
                r.len() == n && (n == 0 || r.as_bytes().iter().all(|&b| b == b'\n'))
            }
            _ => false,
        };
        if !matches {
            self.globals.vals[self.sp.rt] = Cell::Scalar(val_str("\n".repeat(n)));
        }
    }

    // ---------------------------------------------------------------- main input

    #[inline]
    pub(super) fn put_rec_bytes(fields: &mut Vec<String>, slice: &[u8]) {
        if fields.is_empty() {
            fields.push(String::new());
        }
        let dst = &mut fields[0];
        dst.clear();
        if slice.is_ascii() {
            // SAFETY: ASCII is valid UTF-8 and contains no U+10FF7F..=U+10FFFF raw-tunnel scalars.
            dst.push_str(unsafe { std::str::from_utf8_unchecked(slice) });
            return;
        }
        match std::str::from_utf8(slice) {
            Ok(s) if !crate::shell::has_raw_tunnel(s) => dst.push_str(s),
            _ => *dst = bytes_to_awk_str(slice),
        }
    }

    /// SIMD chunk prefilter for single-rule literal regexes (`RS=="\n"`, `!IGNORECASE`, `END`
    /// does not inspect `$0`/`NF`/`RT`). Skips entire non-matching 256 KiB chunks in one
    /// `memmem::Finder` scan while maintaining exact `NR`/`FNR`/`FILENAME`/`ARGIND`.
    /// Returns `Ok(None)` at EOF, `Ok(Some(true))` when the loaded record already matched the
    /// filter, or `Ok(Some(false))` when fallback loaded a record that still needs `eval_cond`.
    pub(super) fn read_main_into_record_filtered(
        &mut self,
        finder: &memchr::memmem::Finder<'_>,
        needle: &[u8],
        mode: u8, // 0 = Contains, 1 = Prefix, 2 = Suffix, 3 = Exact
    ) -> EResult<Option<bool>> {
        loop {
            if self.cur.is_none() {
                if !self.open_next_file()? {
                    return Ok(None);
                }
            }
            let rs_is_nl = matches!(
                &self.globals.vals[self.sp.rs],
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.as_bytes() == b"\n"
            );
            let has_pending = {
                let inp = self.cur.as_ref().unwrap();
                inp.pos < inp.pending.len()
            };
            if !rs_is_nl || has_pending || self.icase() {
                return Ok(if self.read_main_into_record()? { Some(false) } else { None });
            }
            enum ChunkAct {
                Eof,
                Fallback,
                SkipAll { bytes: usize, lines: u64 },
                Matched { consume: usize, skipped: u64 },
            }
            let act = {
                let rd = &mut self.cur.as_mut().unwrap().rd;
                match rd.fill_buf() {
                    Ok([]) | Err(_) => ChunkAct::Eof,
                    Ok(avail) => match memchr::memrchr(b'\n', avail) {
                        None => ChunkAct::Fallback,
                        Some(last_nl) => {
                            let complete = &avail[..=last_nl];
                            let mut scan = 0usize;
                            let mut found = None;
                            while scan < complete.len() {
                                match finder.find(&complete[scan..]) {
                                    None => break,
                                    Some(rel) => {
                                        let hit = scan + rel;
                                        let ls = memchr::memrchr(b'\n', &complete[..hit]).map_or(0, |p| p + 1);
                                        let le = hit + memchr::memchr(b'\n', &complete[hit..]).unwrap();
                                        let line = &complete[ls..le];
                                        let ok = match mode {
                                            0 => true,
                                            1 => line.starts_with(needle),
                                            2 => line.ends_with(needle),
                                            _ => line == needle,
                                        };
                                        if ok {
                                            found = Some((ls, le));
                                            break;
                                        }
                                        scan = le + 1;
                                    }
                                }
                            }
                            match found {
                                Some((ls, le)) => {
                                    Self::put_rec_bytes(&mut self.fields, &complete[ls..le]);
                                    let skipped = if ls == 0 {
                                        0
                                    } else {
                                        memchr::memchr_iter(b'\n', &complete[..ls]).count() as u64
                                    };
                                    ChunkAct::Matched { consume: le + 1, skipped }
                                }
                                None => {
                                    let lines = memchr::memchr_iter(b'\n', complete).count() as u64;
                                    ChunkAct::SkipAll { bytes: last_nl + 1, lines }
                                }
                            }
                        }
                    },
                }
            };
            match act {
                ChunkAct::Eof => {
                    self.cur = None;
                    continue;
                }
                ChunkAct::Fallback => {
                    return Ok(if self.read_main_into_record()? { Some(false) } else { None });
                }
                ChunkAct::SkipAll { bytes, lines } => {
                    self.cur.as_mut().unwrap().rd.consume(bytes);
                    self.bump_nr_by(lines);
                    continue;
                }
                ChunkAct::Matched { consume, skipped } => {
                    self.cur.as_mut().unwrap().rd.consume(consume);
                    if skipped > 0 {
                        self.bump_nr_by(skipped);
                    }
                    let rt_matches = matches!(
                        &self.globals.vals[self.sp.rt],
                        Cell::Scalar(Val::Str(r)) if r.as_bytes() == b"\n"
                    );
                    if !rt_matches {
                        let rt = self.sget_slot(self.sp.rs);
                        self.globals.vals[self.sp.rt] = Cell::Scalar(Val::Str(rt));
                    }
                    self.invalidate_fields();
                    self.record_valid = true;
                    return Ok(Some(true));
                }
            }
        }
    }

}
