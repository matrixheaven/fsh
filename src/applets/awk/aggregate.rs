use super::*;

impl<'a> Interp<'a> {
    pub(super) fn has_pending_argv_assign(&mut self) -> bool {
        let argc = num_of(&self.get_var("ARGC"));
        let argc = if argc.is_finite() && argc > 0.0 { (argc as usize).min(1_000_000) } else { 0 };
        if self.argv_idx >= argc {
            return false;
        }
        let cf = self.convfmt();
        let Some(Cell::Array(arr)) = self.globals.get("ARGV") else {
            return false;
        };
        let b = arr.borrow();
        for idx in self.argv_idx..argc {
            let key = num_key_rc(idx);
            if let Some(v) = b.get_val(&key) {
                let s = str_of(&v, &cf);
                if !s.is_empty() && is_assign_operand(&s) {
                    return true;
                }
            }
        }
        false
    }

    /// Streaming 256 KiB chunked dedup fast path for `!seen[$0]++` / `!seen[$k]++`.
    #[inline(never)]
    pub(super) fn try_fast_dedup(&mut self) -> Option<i32> {
        let prog = self.prog;
        if !prog.end.is_empty()
            || !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 1
            || self.cur.is_some()
            || self.has_pending_argv_assign()
        {
            return None;
        }
        if self.field_mode != 0
            || self.icase()
            || self.sget_slot(self.sp.rs).as_str() != "\n"
            || self.sget_slot(self.sp.ors).as_str() != "\n"
        {
            return None;
        }
        let fs_str = self.sget_slot(self.sp.fs);
        if fs_str.len() != 1 || fs_str.as_bytes()[0] >= 0x80 {
            return None;
        }
        let fs_byte = fs_str.as_bytes()[0];

        // Match pattern `!arr[$k]++` with default or `{print}` / `{print $0}` action.
        let Pattern::Expr(Expr::Not(inner)) = &prog.rules[0].0 else {
            return None;
        };
        let Expr::Incr(false, 1, target) = &**inner else {
            return None;
        };
        let Expr::Index(arr_name, idxs, _) = &**target else {
            return None;
        };
        if idxs.len() != 1
            || matches!(arr_name.as_str(), "ENVIRON" | "PROCINFO" | "ARGV" | "SYMTAB")
            || !matches!(self.globals.get(arr_name), None | Some(Cell::Untyped))
        {
            return None;
        }
        let Expr::Field(fe) = &idxs[0] else {
            return None;
        };
        let Expr::Num(kf) = **fe else {
            return None;
        };
        let key_k = kf as usize;
        if !(kf >= 0.0 && key_k <= 16 && (key_k as f64) == kf) {
            return None;
        }
        let action_ok = match &prog.rules[0].1 {
            None => true,
            Some(Stmt::Print(args, None)) => {
                args.is_empty()
                    || (args.len() == 1
                        && matches!(&args[0], Expr::Field(f) if matches!(&**f, Expr::Num(n) if *n == 0.0)))
            }
            Some(Stmt::Block(stmts)) if stmts.len() == 1 => match &stmts[0] {
                Stmt::Print(args, None) => {
                    args.is_empty()
                        || (args.len() == 1
                            && matches!(&args[0], Expr::Field(f) if matches!(&**f, Expr::Num(n) if *n == 0.0)))
                }
                _ => false,
            },
            _ => false,
        };
        if !action_ok {
            return None;
        }

        let mut seen: rustc_hash::FxHashSet<Box<[u8]>> = rustc_hash::FxHashSet::default();
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut spans = [(0usize, 0usize); 16];

        let mut process_line = |line: &[u8], out_buf: &mut Vec<u8>| {
            let key: &[u8] = if key_k == 0 {
                line
            } else {
                let mut count = 0usize;
                if !line.is_empty() {
                    if fs_byte == b' ' {
                        let mut pos = 0usize;
                        while count < key_k && pos < line.len() {
                            while pos < line.len() && matches!(line[pos], b' ' | b'\t' | b'\n') {
                                pos += 1;
                            }
                            if pos >= line.len() {
                                break;
                            }
                            let s = pos;
                            match memchr::memchr3(b' ', b'\t', b'\n', &line[s..]) {
                                Some(rel) => {
                                    spans[count] = (s, s + rel);
                                    count += 1;
                                    pos = s + rel + 1;
                                }
                                None => {
                                    spans[count] = (s, line.len());
                                    count += 1;
                                    break;
                                }
                            }
                        }
                    } else {
                        let mut pos = 0usize;
                        while count < key_k {
                            match memchr::memchr(fs_byte, &line[pos..]) {
                                Some(rel) => {
                                    spans[count] = (pos, pos + rel);
                                    count += 1;
                                    pos += rel + 1;
                                }
                                None => {
                                    spans[count] = (pos, line.len());
                                    count += 1;
                                    break;
                                }
                            }
                        }
                    }
                }
                if key_k <= count {
                    let (s, e) = spans[key_k - 1];
                    &line[s..e]
                } else {
                    b""
                }
            };
            if !seen.contains(key) {
                seen.insert(key.into());
                out_buf.extend_from_slice(line);
                out_buf.push(b'\n');
            }
        };

        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(Ctl::Err(e)) => {
                        if !out_buf.is_empty() {
                            if let Some(w) = self.out.as_mut() {
                                let _ = w.write_all(&out_buf);
                            }
                        }
                        self.err(&e);
                        let _ = self.flush_out_buf();
                        return Some(2);
                    }
                    Err(_) => break,
                }
            }
            loop {
                let consumed = {
                    let rd = &mut self.cur.as_mut().unwrap().rd;
                    match rd.fill_buf() {
                        Ok([]) => None,
                        Ok(avail) => {
                            if let Some(last_nl) = memchr::memrchr(b'\n', avail) {
                                let block = &avail[..last_nl + 1];
                                let mut pos = 0usize;
                                for nl in memchr::memchr_iter(b'\n', block) {
                                    process_line(&block[pos..nl], &mut out_buf);
                                    pos = nl + 1;
                                }
                                Some(last_nl + 1)
                            } else {
                                Some(0)
                            }
                        }
                        Err(_) => None,
                    }
                };
                match consumed {
                    None => {
                        self.cur = None;
                        break;
                    }
                    Some(n) if n > 0 => {
                        self.cur.as_mut().unwrap().rd.consume(n);
                    }
                    Some(_) => {
                        self.rec_buf.clear();
                        let rd = &mut self.cur.as_mut().unwrap().rd;
                        match rd.read_until(b'\n', &mut self.rec_buf) {
                            Ok(0) | Err(_) => {
                                self.cur = None;
                                break;
                            }
                            Ok(_) => {}
                        }
                        let had_nl = self.rec_buf.last() == Some(&b'\n');
                        let line = if had_nl {
                            &self.rec_buf[..self.rec_buf.len() - 1]
                        } else {
                            &self.rec_buf[..]
                        };
                        process_line(line, &mut out_buf);
                    }
                }
                if out_buf.len() >= 128 * 1024 {
                    if let Some(w) = self.out.as_mut() {
                        if w.write_all(&out_buf).is_err() {
                            self.broken = true;
                            return Some(141);
                        }
                    }
                    out_buf.clear();
                }
            }
        }
        if !out_buf.is_empty() {
            if let Some(w) = self.out.as_mut() {
                if w.write_all(&out_buf).is_err() {
                    self.broken = true;
                    return Some(141);
                }
            }
        }
        let mut code = if self.open_err { 2 } else { 0 };
        if self.flush_out_buf().is_err() && code == 0 {
            code = 141;
        }
        Some(code)
    }

    /// Streaming 256 KiB chunked two-file hash-join fast path for classic awk join idioms:
    /// `NR == FNR { a[$k1] = $v1; next } $k2 in a { print $0, a[$k2] }` (and anti-join
    /// `!($k2 in a) { print ... }`). Avoids per-line `String`/`Val`/`OrdMap` allocations.
    #[inline(never)]
    pub(super) fn try_fast_hash_join(&mut self) -> Option<i32> {
        let prog = self.prog;
        if !prog.end.is_empty()
            || !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 2
            || self.cur.is_some()
            || self.has_pending_argv_assign()
        {
            return None;
        }
        if self.field_mode != 0
            || self.icase()
            || self.sget_slot(self.sp.rs).as_str() != "\n"
            || self.sget_slot(self.sp.ors).as_str() != "\n"
        {
            return None;
        }
        let init_nr = match &self.globals.vals[self.sp.nr] {
            Cell::Scalar(v) => num_of(v),
            _ => return None,
        };
        if init_nr != 0.0 {
            return None;
        }
        let fs_str = self.sget_slot(self.sp.fs);
        if fs_str.len() != 1 || fs_str.as_bytes()[0] >= 0x80 {
            return None;
        }
        let fs_byte = fs_str.as_bytes()[0];
        let ofs_bytes = self.sget_slot(self.sp.ofs).as_bytes().to_vec();

        let Pattern::Expr(Expr::Cmp("==", lhs0, rhs0)) = &prog.rules[0].0 else {
            return None;
        };
        let nr_eq_fnr = matches!(
            (&**lhs0, &**rhs0),
            (Expr::Var(a, _), Expr::Var(b, _))
                if (a == "NR" && b == "FNR") || (a == "FNR" && b == "NR")
        );
        if !nr_eq_fnr {
            return None;
        }
        let Some(Stmt::Block(b0)) = &prog.rules[0].1 else {
            return None;
        };
        if b0.len() != 2 || !matches!(b0[1], Stmt::Next) {
            return None;
        }
        let Stmt::Expr(Expr::Assign("=", lv0, rv0)) = &b0[0] else {
            return None;
        };
        let Expr::Index(arr_name, idxs0, _) = &**lv0 else {
            return None;
        };
        if idxs0.len() != 1 {
            return None;
        }
        if let Some(c) = self.globals.get(arr_name) {
            if !matches!(c, Cell::Untyped) {
                return None;
            }
        }
        let parse_fld = |e: &Expr| -> Option<usize> {
            let Expr::Field(fe) = e else { return None };
            let Expr::Num(kf) = **fe else { return None };
            let ki = kf as usize;
            if kf >= 0.0 && ki <= 16 && (ki as f64) == kf { Some(ki) } else { None }
        };
        let k1 = parse_fld(&idxs0[0])?;
        enum BuildVal<'a> {
            Field(usize),
            Const(&'a [u8]),
        }
        let mut const_val_buf: Vec<u8> = Vec::new();
        let build_val = match &**rv0 {
            e if parse_fld(e).is_some() => BuildVal::Field(parse_fld(e).unwrap()),
            Expr::Str(s) => BuildVal::Const(s.as_bytes()),
            Expr::Num(n) => {
                const_val_buf = fmt_num(*n, &self.convfmt()).into_bytes();
                BuildVal::Const(&[])
            }
            _ => return None,
        };
        let build_val_is_num = !const_val_buf.is_empty();
        let build_max_k = match build_val {
            BuildVal::Field(vk) => k1.max(vk),
            BuildVal::Const(_) => k1,
        };

        let (k2, negate) = match &prog.rules[1].0 {
            Pattern::Expr(Expr::In(idxs, an)) if an == arr_name && idxs.len() == 1 => {
                (parse_fld(&idxs[0])?, false)
            }
            Pattern::Expr(Expr::Not(inner)) => match &**inner {
                Expr::In(idxs, an) if an == arr_name && idxs.len() == 1 => {
                    (parse_fld(&idxs[0])?, true)
                }
                _ => return None,
            },
            _ => return None,
        };

        enum JoinEmit<'a> {
            Lit(&'a [u8]),
            Field(usize),
            JoinedVal,
        }
        fn push_join_ops<'a>(
            e: &'a Expr,
            arr_name: &str,
            k2: usize,
            negate: bool,
            probe_max_k: &mut usize,
            ops: &mut Vec<JoinEmit<'a>>,
        ) -> bool {
            match e {
                Expr::Str(s) => {
                    if !s.is_empty() {
                        ops.push(JoinEmit::Lit(s.as_bytes()));
                    }
                    true
                }
                Expr::Field(fe) => {
                    if let Expr::Num(kf) = **fe {
                        let ki = kf as usize;
                        if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                            if ki > *probe_max_k { *probe_max_k = ki; }
                            ops.push(JoinEmit::Field(ki));
                            return true;
                        }
                    }
                    false
                }
                Expr::Index(an, idxs, _) if !negate && an == arr_name && idxs.len() == 1 => {
                    if let Expr::Field(fe) = &idxs[0] {
                        if let Expr::Num(kf) = **fe {
                            let ki = kf as usize;
                            if kf >= 0.0 && ki == k2 && (ki as f64) == kf {
                                ops.push(JoinEmit::JoinedVal);
                                return true;
                            }
                        }
                    }
                    false
                }
                Expr::Concat(a, b) => {
                    push_join_ops(a, arr_name, k2, negate, probe_max_k, ops)
                        && push_join_ops(b, arr_name, k2, negate, probe_max_k, ops)
                }
                _ => false,
            }
        }
        let mut probe_max_k = k2;
        let mut ops: Vec<JoinEmit<'_>> = Vec::with_capacity(8);
        let stmt1 = match &prog.rules[1].1 {
            Some(Stmt::Block(st)) if st.len() == 1 => Some(&st[0]),
            Some(st) => Some(st),
            None => None,
        };
        match stmt1 {
            None => ops.push(JoinEmit::Field(0)),
            Some(Stmt::Print(args, None)) if args.is_empty() => ops.push(JoinEmit::Field(0)),
            Some(Stmt::Print(args, None)) => {
                for (idx, a) in args.iter().enumerate() {
                    if idx > 0 && !ofs_bytes.is_empty() {
                        ops.push(JoinEmit::Lit(&ofs_bytes));
                    }
                    if !push_join_ops(a, arr_name, k2, negate, &mut probe_max_k, &mut ops) {
                        return None;
                    }
                }
            }
            _ => return None,
        }

        let mut map: rustc_hash::FxHashMap<Box<[u8]>, Box<[u8]>> = rustc_hash::FxHashMap::default();
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut spans = [(0usize, 0usize); 16];
        let mut building = true;
        let mut total_nr = 0u64;

        let split_into = |line: &[u8], max_k: usize, spans: &mut [(usize, usize); 16]| -> usize {
            let mut count = 0usize;
            if max_k > 0 && !line.is_empty() {
                if fs_byte == b' ' {
                    let mut pos = 0usize;
                    while count < max_k && pos < line.len() {
                        while pos < line.len() && matches!(line[pos], b' ' | b'\t' | b'\n') {
                            pos += 1;
                        }
                        if pos >= line.len() { break; }
                        let s = pos;
                        match memchr::memchr3(b' ', b'\t', b'\n', &line[s..]) {
                            Some(rel) => {
                                spans[count] = (s, s + rel);
                                count += 1;
                                pos = s + rel + 1;
                            }
                            None => {
                                spans[count] = (s, line.len());
                                count += 1;
                                break;
                            }
                        }
                    }
                } else {
                    let mut pos = 0usize;
                    while count < max_k {
                        match memchr::memchr(fs_byte, &line[pos..]) {
                            Some(rel) => {
                                spans[count] = (pos, pos + rel);
                                count += 1;
                                pos += rel + 1;
                            }
                            None => {
                                spans[count] = (pos, line.len());
                                count += 1;
                                break;
                            }
                        }
                    }
                }
            }
            count
        };

        let mut handle_line = |line: &[u8], building: bool, out_buf: &mut Vec<u8>| {
            if building {
                let count = split_into(line, build_max_k, &mut spans);
                let get_f = |k: usize| -> &[u8] {
                    if k == 0 { line } else if k <= count { let (s, e) = spans[k - 1]; &line[s..e] } else { b"" }
                };
                let key = get_f(k1);
                let val: &[u8] = if build_val_is_num {
                    &const_val_buf
                } else {
                    match build_val {
                        BuildVal::Field(vk) => get_f(vk),
                        BuildVal::Const(c) => c,
                    }
                };
                if let Some(slot) = map.get_mut(key) {
                    *slot = val.into();
                } else {
                    map.insert(key.into(), val.into());
                }
            } else {
                let count = split_into(line, probe_max_k, &mut spans);
                let get_f = |k: usize| -> &[u8] {
                    if k == 0 { line } else if k <= count { let (s, e) = spans[k - 1]; &line[s..e] } else { b"" }
                };
                let found = map.get(get_f(k2));
                if negate {
                    if found.is_some() { return; }
                } else if found.is_none() {
                    return;
                }
                let jv = found.map(|b| b.as_ref()).unwrap_or(b"");
                for op in &ops {
                    match op {
                        JoinEmit::Lit(b) => out_buf.extend_from_slice(b),
                        JoinEmit::Field(k) => out_buf.extend_from_slice(get_f(*k)),
                        JoinEmit::JoinedVal => out_buf.extend_from_slice(jv),
                    }
                }
                out_buf.push(b'\n');
            }
        };

        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {
                        if total_nr > 0 {
                            building = false;
                        }
                    }
                    Ok(false) => break,
                    Err(Ctl::Err(e)) => {
                        if !out_buf.is_empty() {
                            if let Some(w) = self.out.as_mut() {
                                let _ = w.write_all(&out_buf);
                            }
                        }
                        self.err(&e);
                        let _ = self.flush_out_buf();
                        return Some(2);
                    }
                    Err(_) => break,
                }
            }
            loop {
                let consumed = {
                    let rd = &mut self.cur.as_mut().unwrap().rd;
                    match rd.fill_buf() {
                        Ok([]) => None,
                        Ok(avail) => {
                            if let Some(last_nl) = memchr::memrchr(b'\n', avail) {
                                let block = &avail[..last_nl + 1];
                                let mut pos = 0usize;
                                for nl in memchr::memchr_iter(b'\n', block) {
                                    total_nr += 1;
                                    handle_line(&block[pos..nl], building, &mut out_buf);
                                    pos = nl + 1;
                                }
                                Some(last_nl + 1)
                            } else {
                                Some(0)
                            }
                        }
                        Err(_) => None,
                    }
                };
                match consumed {
                    None => {
                        self.cur = None;
                        break;
                    }
                    Some(n) if n > 0 => {
                        self.cur.as_mut().unwrap().rd.consume(n);
                    }
                    Some(_) => {
                        self.rec_buf.clear();
                        let rd = &mut self.cur.as_mut().unwrap().rd;
                        match rd.read_until(b'\n', &mut self.rec_buf) {
                            Ok(0) | Err(_) => {
                                self.cur = None;
                                break;
                            }
                            Ok(_) => {}
                        }
                        let had_nl = self.rec_buf.last() == Some(&b'\n');
                        let line = if had_nl {
                            &self.rec_buf[..self.rec_buf.len() - 1]
                        } else {
                            &self.rec_buf[..]
                        };
                        total_nr += 1;
                        handle_line(line, building, &mut out_buf);
                    }
                }
                if out_buf.len() >= 128 * 1024 {
                    if let Some(w) = self.out.as_mut() {
                        if w.write_all(&out_buf).is_err() {
                            self.broken = true;
                            return Some(141);
                        }
                    }
                    out_buf.clear();
                }
            }
        }
        if !out_buf.is_empty() {
            if let Some(w) = self.out.as_mut() {
                if w.write_all(&out_buf).is_err() {
                    self.broken = true;
                    return Some(141);
                }
            }
        }
        let mut code = if self.open_err { 2 } else { 0 };
        if self.flush_out_buf().is_err() && code == 0 {
            code = 141;
        }
        Some(code)
    }

    /// Streaming 256 KiB chunked scalar aggregation fast path for single-rule awk programs
    /// (`{s+=$3}`, `{s+=$3; n++}`, `{if($3>m) m=$3}`, `{if(NR==1 || $3<m) m=$3}`, with optional
    /// filter conditions like `NR > 1`, `$2 == "grp_7"`, `$2 ~ /re/`, `$3 > 50000`): avoids
    /// per-line `String` copies, full field splitting, and AST dispatch, populating scalar globals
    /// and final `NR`/`FNR`/`$0` before `END` runs.
    #[inline(never)]
    pub(super) fn try_fast_scalar_agg(&mut self) -> Result<bool, i32> {
        let prog = self.prog;
        if !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 1
            || self.cur.is_some()
            || self.has_pending_argv_assign()
        {
            return Ok(false);
        }
        if self.field_mode != 0
            || self.icase()
            || self.sget_slot(self.sp.rs).as_str() != "\n"
        {
            return Ok(false);
        }
        let fs_str = self.sget_slot(self.sp.fs);
        if fs_str.len() != 1 || fs_str.as_bytes()[0] >= 0x80 {
            return Ok(false);
        }
        let fs_byte = fs_str.as_bytes()[0];
        let cf = self.convfmt();
        let Some(cond) = parse_fast_rule_cond(&prog.rules[0].0, &prog.regexes, &cf) else {
            return Ok(false);
        };
        let cond_k = cond.cond_k();
        let stmts: &[Stmt] = match &prog.rules[0].1 {
            Some(Stmt::Block(v)) if (1..=4).contains(&v.len()) => v.as_slice(),
            Some(st) => std::slice::from_ref(st),
            None => return Ok(false),
        };
        let is_safe_scalar = |name: &str| -> bool {
            !matches!(
                name,
                "NR" | "FNR" | "NF" | "FS" | "RS" | "OFS" | "ORS" | "OFMT" | "CONVFMT" | "SUBSEP"
                    | "FILENAME" | "ARGIND" | "ARGC" | "ARGV" | "ENVIRON" | "PROCINFO" | "SYMTAB"
                    | "RLENGTH" | "RSTART" | "IGNORECASE" | "BINMODE" | "FPAT" | "FIELDWIDTHS"
                    | "RT" | "ERRNO"
            ) && !matches!(self.globals.get(name), Some(Cell::Array(_)))
        };
        let parse_field_idx = |e: &Expr| -> Option<usize> {
            let Expr::Field(fe) = e else { return None };
            let Expr::Num(kf) = **fe else { return None };
            let ki = kf as usize;
            if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                Some(ki)
            } else {
                None
            }
        };
        enum ScalarOp<'a> {
            AddConst(&'a str, f64),
            AddField(&'a str, usize, f64),
            ExtField {
                name: &'a str,
                k: usize,
                is_max: bool,
                init_on_nr1: bool,
            },
        }
        let mut ops: Vec<ScalarOp<'_>> = Vec::with_capacity(stmts.len());
        let mut names_seen: Vec<&str> = Vec::with_capacity(stmts.len());
        let mut max_k = 0usize;
        let mut has_init_on_nr1 = false;
        for st in stmts {
            let op = match st {
                Stmt::Expr(Expr::Incr(_, dir, target)) => {
                    let Expr::Var(name, _) = &**target else { return Ok(false) };
                    ScalarOp::AddConst(name.as_str(), *dir as f64)
                }
                Stmt::Expr(Expr::Assign(op @ ("+=" | "-="), lhs, rhs)) => {
                    let Expr::Var(name, _) = &**lhs else { return Ok(false) };
                    let sign = if *op == "+=" { 1.0 } else { -1.0 };
                    match &**rhs {
                        Expr::Num(n) => ScalarOp::AddConst(name.as_str(), sign * *n),
                        other => match parse_field_idx(other) {
                            Some(vk) => {
                                max_k = max_k.max(vk);
                                ScalarOp::AddField(name.as_str(), vk, sign)
                            }
                            None => return Ok(false),
                        },
                    }
                }
                Stmt::If(if_cond, then_b, None) => {
                    let then_stmt = match &**then_b {
                        Stmt::Block(v) if v.len() == 1 => &v[0],
                        other => other,
                    };
                    let Stmt::Expr(Expr::Assign("=", lhs, rhs)) = then_stmt else { return Ok(false) };
                    let Expr::Var(mname, _) = &**lhs else { return Ok(false) };
                    let Some(fk) = parse_field_idx(rhs) else { return Ok(false) };
                    let parse_cmp = |ce: &Expr| -> Option<bool> {
                        let Expr::Cmp(cop, a, b) = ce else { return None };
                        if parse_field_idx(a) == Some(fk) && matches!(&**b, Expr::Var(v, _) if v == mname) {
                            match *cop {
                                ">" => Some(true),
                                "<" => Some(false),
                                _ => None,
                            }
                        } else if matches!(&**a, Expr::Var(v, _) if v == mname) && parse_field_idx(b) == Some(fk) {
                            match *cop {
                                "<" => Some(true),
                                ">" => Some(false),
                                _ => None,
                            }
                        } else {
                            None
                        }
                    };
                    let is_nr_eq_1 = |ce: &Expr| -> bool {
                        matches!(
                            ce,
                            Expr::Cmp("==", a, b)
                                if (matches!(&**a, Expr::Var(v, _) if v == "NR") && matches!(&**b, Expr::Num(n) if *n == 1.0))
                                    || (matches!(&**b, Expr::Var(v, _) if v == "NR") && matches!(&**a, Expr::Num(n) if *n == 1.0))
                        )
                    };
                    let (is_max, init_on_nr1) = if let Some(im) = parse_cmp(if_cond) {
                        (im, false)
                    } else if let Expr::Or(a, b) = if_cond {
                        if is_nr_eq_1(a) {
                            let Some(im) = parse_cmp(b) else { return Ok(false) };
                            (im, true)
                        } else if is_nr_eq_1(b) {
                            let Some(im) = parse_cmp(a) else { return Ok(false) };
                            (im, true)
                        } else {
                            return Ok(false);
                        }
                    } else {
                        return Ok(false);
                    };
                    if init_on_nr1 {
                        has_init_on_nr1 = true;
                    }
                    max_k = max_k.max(fk);
                    ScalarOp::ExtField { name: mname.as_str(), k: fk, is_max, init_on_nr1 }
                }
                _ => return Ok(false),
            };
            let tname = match &op {
                ScalarOp::AddConst(n, _) | ScalarOp::AddField(n, _, _) | ScalarOp::ExtField { name: n, .. } => *n,
            };
            if !is_safe_scalar(tname) || names_seen.contains(&tname) {
                return Ok(false);
            }
            names_seen.push(tname);
            ops.push(op);
        }

        if matches!(cond, FastRuleCond::NrCmp(..)) || has_init_on_nr1 {
            let init_nr = match &self.globals.vals[self.sp.nr] {
                Cell::Scalar(v) => num_of(v),
                _ => return Ok(false),
            };
            let init_fnr = match &self.globals.vals[self.sp.fnr] {
                Cell::Scalar(v) => num_of(v),
                _ => return Ok(false),
            };
            if init_nr != 0.0 || init_fnr != 0.0 {
                return Ok(false);
            }
        }

        #[inline(always)]
        fn parse_fast_int(fb: &[u8]) -> Option<f64> {
            if !fb.is_empty() && fb.len() <= 15 {
                let (neg, digs) = if fb[0] == b'-' { (true, &fb[1..]) } else { (false, fb) };
                if !digs.is_empty() && digs.iter().all(u8::is_ascii_digit) {
                    let mut n = 0u64;
                    for &b in digs {
                        n = n * 10 + (b - b'0') as u64;
                    }
                    let f = n as f64;
                    return Some(if neg { -f } else { f });
                }
            }
            None
        }

        #[inline(always)]
        fn fast_parse_num(fb: &[u8]) -> f64 {
            if let Some(f) = parse_fast_int(fb) {
                return f;
            }
            std::str::from_utf8(fb).map_or(0.0, str_to_num)
        }

        struct ExtState {
            val: Val,
            cur_num: f64,
            is_num: bool,
            best_raw: Vec<u8>,
            raw_dirty: bool,
            mutated: bool,
        }

        enum OpState {
            Sum(f64),
            Ext(ExtState),
        }

        let mut states: Vec<OpState> = Vec::with_capacity(ops.len());
        for op in &ops {
            match op {
                ScalarOp::AddConst(name, _) | ScalarOp::AddField(name, _, _) => {
                    let init = match self.globals.get(name) {
                        Some(Cell::Scalar(v)) => num_of(v),
                        _ => 0.0,
                    };
                    states.push(OpState::Sum(init));
                }
                ScalarOp::ExtField { name, .. } => {
                    let init_val = match self.globals.get(name) {
                        Some(Cell::Scalar(v)) => v.clone(),
                        _ => Val::Uninit,
                    };
                    let is_num = matches!(init_val, Val::Num(_) | Val::StrNum(..) | Val::Uninit);
                    let cur_num = if is_num { num_of(&init_val) } else { 0.0 };
                    states.push(OpState::Ext(ExtState {
                        val: init_val,
                        cur_num,
                        is_num,
                        best_raw: Vec::new(),
                        raw_dirty: false,
                        mutated: false,
                    }));
                }
            }
        }

        let block_prefilter = if !has_init_on_nr1 { cond.block_prefilter() } else { None };
        let mut spans = [(0usize, 0usize); 16];
        let mut total_nr: u64 = 0;
        let mut cur_fnr: u64 = 0;
        let mut matched_any = false;
        let mut last_line: Vec<u8> = Vec::new();
        let need_last_rec = stmts_use_record(&prog.end);

        let mut process_line = |line: &[u8], nr: u64, fnr: u64, skip_cond: bool| {
            let mut count = 0usize;
            let mut split_pos = 0usize;
            let mut split_eof = line.is_empty();
            if !skip_cond {
                if cond_k > 0 {
                    split_fields_to(
                        line,
                        fs_byte,
                        cond_k,
                        &mut spans,
                        &mut count,
                        &mut split_pos,
                        &mut split_eof,
                    );
                }
                if !cond.matches(line, &spans, count, nr, fnr) {
                    return;
                }
            }
            matched_any = true;
            if max_k > count {
                split_fields_to(
                    line,
                    fs_byte,
                    max_k,
                    &mut spans,
                    &mut count,
                    &mut split_pos,
                    &mut split_eof,
                );
            }
            let get_f = |k: usize| -> &[u8] {
                if k == 0 {
                    line
                } else if k <= count {
                    let (s, e) = spans[k - 1];
                    &line[s..e]
                } else {
                    b""
                }
            };
            for (op, st) in ops.iter().zip(states.iter_mut()) {
                match (op, st) {
                    (ScalarOp::AddConst(_, d), OpState::Sum(acc)) => {
                        *acc += *d;
                    }
                    (ScalarOp::AddField(_, k, sign), OpState::Sum(acc)) => {
                        *acc += *sign * fast_parse_num(get_f(*k));
                    }
                    (ScalarOp::ExtField { k, is_max, init_on_nr1, .. }, OpState::Ext(es)) => {
                        let fb = get_f(*k);
                        if let Some(f) = parse_fast_int(fb) {
                            if (*init_on_nr1 && nr == 1)
                                || (es.is_num && if *is_max { f > es.cur_num } else { f < es.cur_num })
                            {
                                es.cur_num = f;
                                es.is_num = true;
                                es.best_raw.clear();
                                es.best_raw.extend_from_slice(fb);
                                es.raw_dirty = true;
                                es.mutated = true;
                                continue;
                            }
                            if es.is_num {
                                continue;
                            }
                        }
                        // Cold path: non-integer field or non-numeric current extremum
                        if es.raw_dirty {
                            let bs = std::mem::take(&mut es.best_raw);
                            es.val = Val::StrNum(Rc::new(bytes_to_string(bs)), es.cur_num);
                            es.raw_dirty = false;
                        }
                        let fs_owned = bytes_to_string(fb.to_vec());
                        let fval = if let Some(x) = looks_numeric(&fs_owned) {
                            Val::StrNum(Rc::new(fs_owned), x)
                        } else {
                            Val::Str(Rc::new(fs_owned))
                        };
                        let take = if *init_on_nr1 && nr == 1 {
                            true
                        } else {
                            let f_num = matches!(fval, Val::StrNum(..));
                            let ord = if f_num && es.is_num {
                                num_of(&fval).partial_cmp(&es.cur_num).unwrap_or(std::cmp::Ordering::Equal)
                            } else {
                                str_of(&fval, &cf).cmp(&str_of(&es.val, &cf))
                            };
                            if *is_max {
                                ord == std::cmp::Ordering::Greater
                            } else {
                                ord == std::cmp::Ordering::Less
                            }
                        };
                        if take {
                            es.is_num = matches!(fval, Val::StrNum(..));
                            es.cur_num = if es.is_num { num_of(&fval) } else { 0.0 };
                            es.val = fval;
                            es.mutated = true;
                        }
                    }
                    _ => {}
                }
            }
        };

        let mut last_had_nl = false;
        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {
                        cur_fnr = 0;
                    }
                    Ok(false) => break,
                    Err(Ctl::Err(e)) => {
                        self.err(&e);
                        let _ = self.flush_out_buf();
                        return Err(2);
                    }
                    Err(_) => break,
                }
            }
            loop {
                let consumed = {
                    let rd = &mut self.cur.as_mut().unwrap().rd;
                    match rd.fill_buf() {
                        Ok([]) => None,
                        Ok(avail) => {
                            if let Some(last_nl) = memchr::memrchr(b'\n', avail) {
                                let block = &avail[..last_nl + 1];
                                if let Some((ref finder, skip_cond)) = block_prefilter {
                                    let lines = memchr::memchr_iter(b'\n', block).count() as u64;
                                    total_nr += lines;
                                    cur_fnr += lines;
                                    if need_last_rec {
                                        let ls = memchr::memrchr(b'\n', &block[..last_nl])
                                            .map_or(0, |p| p + 1);
                                        last_line.clear();
                                        last_line.extend_from_slice(&block[ls..last_nl]);
                                    }
                                    let mut scan = 0usize;
                                    while scan < block.len() {
                                        let Some(rel) = finder.find(&block[scan..]) else {
                                            break;
                                        };
                                        let hit = scan + rel;
                                        let ls = scan
                                            + memchr::memrchr(b'\n', &block[scan..hit])
                                                .map_or(0, |p| p + 1);
                                        let le = hit + memchr::memchr(b'\n', &block[hit..]).unwrap();
                                        process_line(&block[ls..le], 0, 0, skip_cond);
                                        scan = le + 1;
                                    }
                                } else {
                                    let mut pos = 0usize;
                                    let mut last_s = 0usize;
                                    let mut last_e = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', block) {
                                        total_nr += 1;
                                        cur_fnr += 1;
                                        process_line(&block[pos..nl], total_nr, cur_fnr, false);
                                        last_s = pos;
                                        last_e = nl;
                                        pos = nl + 1;
                                    }
                                    if need_last_rec && pos > 0 {
                                        last_line.clear();
                                        last_line.extend_from_slice(&block[last_s..last_e]);
                                    }
                                }
                                last_had_nl = true;
                                Some(last_nl + 1)
                            } else {
                                Some(0)
                            }
                        }
                        Err(_) => None,
                    }
                };
                match consumed {
                    None => {
                        self.cur = None;
                        break;
                    }
                    Some(n) if n > 0 => {
                        self.cur.as_mut().unwrap().rd.consume(n);
                    }
                    Some(_) => {
                        self.rec_buf.clear();
                        let rd = &mut self.cur.as_mut().unwrap().rd;
                        match rd.read_until(b'\n', &mut self.rec_buf) {
                            Ok(0) | Err(_) => {
                                self.cur = None;
                                break;
                            }
                            Ok(_) => {}
                        }
                        let had_nl = self.rec_buf.last() == Some(&b'\n');
                        last_had_nl = had_nl;
                        let line = if had_nl {
                            &self.rec_buf[..self.rec_buf.len() - 1]
                        } else {
                            &self.rec_buf[..]
                        };
                        total_nr += 1;
                        cur_fnr += 1;
                        process_line(line, total_nr, cur_fnr, false);
                        if need_last_rec {
                            last_line.clear();
                            last_line.extend_from_slice(line);
                        }
                    }
                }
            }
        }
        if total_nr > 0 {
            self.globals.vals[self.sp.nr] = Cell::Scalar(Val::Num(total_nr as f64));
            self.globals.vals[self.sp.fnr] = Cell::Scalar(Val::Num(cur_fnr as f64));
            self.globals.vals[self.sp.rt] = Cell::Scalar(val_str(if last_had_nl { "\n".to_string() } else { String::new() }));
            if matched_any {
                for (op, st) in ops.iter().zip(states.into_iter()) {
                    match (op, st) {
                        (ScalarOp::AddConst(name, _) | ScalarOp::AddField(name, _, _), OpState::Sum(acc)) => {
                            self.set_var(name, Val::Num(acc));
                        }
                        (ScalarOp::ExtField { name, .. }, OpState::Ext(es)) => {
                            if es.mutated {
                                let v = if es.raw_dirty {
                                    Val::StrNum(Rc::new(bytes_to_string(es.best_raw)), es.cur_num)
                                } else {
                                    es.val
                                };
                                self.set_var(name, v);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if need_last_rec {
                self.set_record(bytes_to_string(last_line));
            }
        }
        Ok(true)
    }

    /// Streaming 256 KiB chunked group-by aggregation fast path for single-rule awk programs
    /// (`{s[$k]+=$v}`, `{s[$k]-=$v}`, `{s[$k]++}`, `{s[$k]+=CONST}`, optional filter conditions
    /// like `$3 > 50000` / `$2 ~ /pat/` / `NR > 1`, and multi-array same-key blocks like
    /// `{s[$k]+=$v; c[$k]++}`): avoids per-line `String` record/key/value allocations, then
    /// populates the awk arrays and final `NR`/`FNR`/`$0` before `END` runs.
    #[inline(never)]
    pub(super) fn try_fast_group_agg(&mut self) -> Result<bool, i32> {
        let prog = self.prog;
        if !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 1
            || self.cur.is_some()
            || self.has_pending_argv_assign()
        {
            return Ok(false);
        }
        if self.field_mode != 0
            || self.icase()
            || self.sget_slot(self.sp.rs).as_str() != "\n"
        {
            return Ok(false);
        }
        let fs_str = self.sget_slot(self.sp.fs);
        if fs_str.len() != 1 || fs_str.as_bytes()[0] >= 0x80 {
            return Ok(false);
        }
        let fs_byte = fs_str.as_bytes()[0];
        let convfmt = self.convfmt();
        let Some(cond) = parse_fast_rule_cond(&prog.rules[0].0, &prog.regexes, &convfmt) else {
            return Ok(false);
        };
        if matches!(cond, FastRuleCond::NrCmp(..)) {
            let init_nr = match &self.globals.vals[self.sp.nr] {
                Cell::Scalar(v) => num_of(v),
                _ => return Ok(false),
            };
            let init_fnr = match &self.globals.vals[self.sp.fnr] {
                Cell::Scalar(v) => num_of(v),
                _ => return Ok(false),
            };
            if init_nr != 0.0 || init_fnr != 0.0 {
                return Ok(false);
            }
        }
        let cond_k = cond.cond_k();
        let stmts: &[Stmt] = match &prog.rules[0].1 {
            Some(Stmt::Block(v)) if (1..=3).contains(&v.len()) => v.as_slice(),
            Some(st) => std::slice::from_ref(st),
            None => return Ok(false),
        };
        let parse_field_idx = |e: &Expr| -> Option<usize> {
            let Expr::Field(fe) = e else { return None };
            let Expr::Num(kf) = **fe else { return None };
            let ki = kf as usize;
            if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                Some(ki)
            } else {
                None
            }
        };
        #[derive(Clone, Copy)]
        enum AggVal {
            Const(f64),
            Field(usize, f64), // (field_idx, sign: +1.0 or -1.0)
            MinMaxField(usize, bool), // (field_idx, is_max)
        }
        let mut key_k_opt: Option<usize> = None;
        let mut arr_names: Vec<&str> = Vec::with_capacity(stmts.len());
        let mut agg_vals: [AggVal; 3] = [AggVal::Const(0.0); 3];
        let mut max_k = cond_k;
        for (si, st) in stmts.iter().enumerate() {
            let (arr_name, kk, av): (&str, usize, AggVal) = match st {
                Stmt::If(cond, then_st, None) => {
                    let assign_st = match &**then_st {
                        Stmt::Block(v) if v.len() == 1 => &v[0],
                        other => other,
                    };
                    let Stmt::Expr(Expr::Assign("=", lhs, rhs)) = assign_st else { return Ok(false) };
                    let Expr::Index(name, idxs, _) = &**lhs else { return Ok(false) };
                    if idxs.len() != 1 { return Ok(false); }
                    let Some(kk) = parse_field_idx(&idxs[0]) else { return Ok(false) };
                    let Some(vk) = parse_field_idx(rhs) else { return Ok(false) };
                    let Expr::Or(c_lhs, c_rhs) = unwrap_grp(cond) else { return Ok(false) };
                    let Expr::Not(not_in) = unwrap_grp(c_lhs) else { return Ok(false) };
                    let Expr::In(in_idxs, in_name) = unwrap_grp(not_in) else { return Ok(false) };
                    if in_name != name || in_idxs.len() != 1 || parse_field_idx(&in_idxs[0]) != Some(kk) {
                        return Ok(false);
                    }
                    let Expr::Cmp(cop, ca, cb) = unwrap_grp(c_rhs) else { return Ok(false) };
                    let is_same_arr_elem = |e: &Expr| -> bool {
                        matches!(e, Expr::Index(n2, i2, _) if n2 == name && i2.len() == 1 && parse_field_idx(&i2[0]) == Some(kk))
                    };
                    let is_max = if parse_field_idx(ca) == Some(vk) && is_same_arr_elem(cb) {
                        match *cop {
                            ">" => true,
                            "<" => false,
                            _ => return Ok(false),
                        }
                    } else if is_same_arr_elem(ca) && parse_field_idx(cb) == Some(vk) {
                        match *cop {
                            "<" => true,
                            ">" => false,
                            _ => return Ok(false),
                        }
                    } else {
                        return Ok(false);
                    };
                    (name.as_str(), kk, AggVal::MinMaxField(vk, is_max))
                }
                Stmt::Expr(expr) => match expr {
                    Expr::Incr(_, dir, target) => {
                        let Expr::Index(name, idxs, _) = &**target else { return Ok(false) };
                        if idxs.len() != 1 { return Ok(false); }
                        let Some(kk) = parse_field_idx(&idxs[0]) else { return Ok(false) };
                        (name.as_str(), kk, AggVal::Const(*dir as f64))
                    }
                    Expr::Assign(op @ ("+=" | "-="), lhs, rhs) => {
                        let Expr::Index(name, idxs, _) = &**lhs else { return Ok(false) };
                        if idxs.len() != 1 { return Ok(false); }
                        let Some(kk) = parse_field_idx(&idxs[0]) else { return Ok(false) };
                        let sign = if *op == "+=" { 1.0 } else { -1.0 };
                        let av = match &**rhs {
                            Expr::Num(n) => AggVal::Const(sign * *n),
                            other => match parse_field_idx(other) {
                                Some(vk) => AggVal::Field(vk, sign),
                                None => return Ok(false),
                            },
                        };
                        (name.as_str(), kk, av)
                    }
                    _ => return Ok(false),
                },
                _ => return Ok(false),
            };
            if let Some(prev_k) = key_k_opt {
                if prev_k != kk {
                    return Ok(false);
                }
            } else {
                key_k_opt = Some(kk);
            }
            if matches!(arr_name, "ENVIRON" | "PROCINFO" | "ARGV" | "SYMTAB")
                || !matches!(self.globals.get(arr_name), None | Some(Cell::Untyped))
                || arr_names.contains(&arr_name)
            {
                return Ok(false);
            }
            arr_names.push(arr_name);
            agg_vals[si] = av;
            max_k = max_k.max(kk);
            match av {
                AggVal::Field(vk, _) | AggVal::MinMaxField(vk, _) => max_k = max_k.max(vk),
                AggVal::Const(_) => {}
            }
        }
        let key_k = key_k_opt.unwrap();
        let n_ops = arr_names.len();

        #[inline(always)]
        fn fast_parse_num(fb: &[u8]) -> f64 {
            if !fb.is_empty() && fb.len() <= 15 {
                let (neg, digs) = if fb[0] == b'-' { (true, &fb[1..]) } else { (false, fb) };
                if !digs.is_empty() && digs.iter().all(u8::is_ascii_digit) {
                    let mut n = 0u64;
                    for &b in digs {
                        n = n * 10 + (b - b'0') as u64;
                    }
                    let f = n as f64;
                    return if neg { -f } else { f };
                }
            }
            std::str::from_utf8(fb).map_or(0.0, str_to_num)
        }
        #[inline(always)]
        fn fast_parse_num_opt(fb: &[u8]) -> Option<f64> {
            if !fb.is_empty() && fb.len() <= 15 {
                let (neg, digs) = if fb[0] == b'-' { (true, &fb[1..]) } else { (false, fb) };
                if !digs.is_empty() && digs.iter().all(u8::is_ascii_digit) {
                    let mut n = 0u64;
                    for &b in digs {
                        n = n * 10 + (b - b'0') as u64;
                    }
                    let f = n as f64;
                    return Some(if neg { -f } else { f });
                }
            }
            std::str::from_utf8(fb).ok().and_then(looks_numeric)
        }

        enum GrpSlot {
            Unset,
            Num(f64),
            StrNum(Box<[u8]>, f64),
            Str(Box<[u8]>),
        }

        let block_prefilter = cond.block_prefilter();
        let mut entries: Vec<(Box<[u8]>, [GrpSlot; 3])> = Vec::new();
        let mut idx_map: rustc_hash::FxHashMap<Box<[u8]>, usize> = rustc_hash::FxHashMap::default();
        let mut spans = [(0usize, 0usize); 16];
        let mut total_nr: u64 = 0;
        let mut cur_fnr: u64 = 0;
        let mut last_line: Vec<u8> = Vec::new();
        let need_last_rec = stmts_use_record(&prog.end);

        let mut process_line = |line: &[u8], nr: u64, fnr: u64, skip_cond: bool| {
            let mut count = 0usize;
            let mut split_pos = 0usize;
            let mut split_eof = line.is_empty();
            if !skip_cond {
                if cond_k > 0 {
                    split_fields_to(
                        line,
                        fs_byte,
                        cond_k,
                        &mut spans,
                        &mut count,
                        &mut split_pos,
                        &mut split_eof,
                    );
                }
                if !cond.matches(line, &spans, count, nr, fnr) {
                    return;
                }
            }
            if max_k > count {
                split_fields_to(
                    line,
                    fs_byte,
                    max_k,
                    &mut spans,
                    &mut count,
                    &mut split_pos,
                    &mut split_eof,
                );
            }
            let get_f = |k: usize| -> &[u8] {
                if k == 0 {
                    line
                } else if k <= count {
                    let (s, e) = spans[k - 1];
                    &line[s..e]
                } else {
                    b""
                }
            };
            let key = get_f(key_k);
            let pos = if let Some(&p) = idx_map.get(key) {
                p
            } else {
                let boxed: Box<[u8]> = key.into();
                let p = entries.len();
                idx_map.insert(boxed.clone(), p);
                entries.push((boxed, [GrpSlot::Unset, GrpSlot::Unset, GrpSlot::Unset]));
                p
            };
            let accs = &mut entries[pos].1;
            for si in 0..n_ops {
                match agg_vals[si] {
                    AggVal::Const(c) => {
                        match &mut accs[si] {
                            GrpSlot::Num(v) => *v += c,
                            slot => *slot = GrpSlot::Num(c),
                        }
                    }
                    AggVal::Field(vk, sign) => {
                        let delta = sign * fast_parse_num(get_f(vk));
                        match &mut accs[si] {
                            GrpSlot::Num(v) => *v += delta,
                            slot => *slot = GrpSlot::Num(delta),
                        }
                    }
                    AggVal::MinMaxField(vk, is_max) => {
                        let fb = get_f(vk);
                        let new_num = fast_parse_num_opt(fb);
                        match &mut accs[si] {
                            GrpSlot::Unset => {
                                accs[si] = match new_num {
                                    Some(n) => GrpSlot::StrNum(fb.into(), n),
                                    None => GrpSlot::Str(fb.into()),
                                };
                            }
                            GrpSlot::StrNum(cur_b, cur_n) => {
                                if let Some(nn) = new_num {
                                    if (is_max && nn > *cur_n) || (!is_max && nn < *cur_n) {
                                        *cur_b = fb.into();
                                        *cur_n = nn;
                                    }
                                } else {
                                    let ord = fb.cmp(cur_b.as_ref());
                                    if (is_max && ord.is_gt()) || (!is_max && ord.is_lt()) {
                                        accs[si] = GrpSlot::Str(fb.into());
                                    }
                                }
                            }
                            GrpSlot::Str(cur_b) => {
                                let ord = fb.cmp(cur_b.as_ref());
                                if (is_max && ord.is_gt()) || (!is_max && ord.is_lt()) {
                                    accs[si] = match new_num {
                                        Some(n) => GrpSlot::StrNum(fb.into(), n),
                                        None => GrpSlot::Str(fb.into()),
                                    };
                                }
                            }
                            GrpSlot::Num(cur_n) => {
                                let ord_gt = match new_num {
                                    Some(nn) => if is_max { nn > *cur_n } else { nn < *cur_n },
                                    None => {
                                        let cs = fmt_num(*cur_n, &convfmt);
                                        let ord = fb.cmp(cs.as_bytes());
                                        if is_max { ord.is_gt() } else { ord.is_lt() }
                                    }
                                };
                                if ord_gt {
                                    accs[si] = match new_num {
                                        Some(n) => GrpSlot::StrNum(fb.into(), n),
                                        None => GrpSlot::Str(fb.into()),
                                    };
                                }
                            }
                        }
                    }
                }
            }
        };

        let mut last_had_nl = false;
        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {
                        cur_fnr = 0;
                    }
                    Ok(false) => break,
                    Err(Ctl::Err(e)) => {
                        self.err(&e);
                        let _ = self.flush_out_buf();
                        return Err(2);
                    }
                    Err(_) => break,
                }
            }
            loop {
                let consumed = {
                    let rd = &mut self.cur.as_mut().unwrap().rd;
                    match rd.fill_buf() {
                        Ok([]) => None,
                        Ok(avail) => {
                            if let Some(last_nl) = memchr::memrchr(b'\n', avail) {
                                let block = &avail[..last_nl + 1];
                                if let Some((ref finder, skip_cond)) = block_prefilter {
                                    let lines = memchr::memchr_iter(b'\n', block).count() as u64;
                                    total_nr += lines;
                                    cur_fnr += lines;
                                    if need_last_rec {
                                        let ls = memchr::memrchr(b'\n', &block[..last_nl])
                                            .map_or(0, |p| p + 1);
                                        last_line.clear();
                                        last_line.extend_from_slice(&block[ls..last_nl]);
                                    }
                                    let mut scan = 0usize;
                                    while scan < block.len() {
                                        let Some(rel) = finder.find(&block[scan..]) else {
                                            break;
                                        };
                                        let hit = scan + rel;
                                        let ls = scan
                                            + memchr::memrchr(b'\n', &block[scan..hit])
                                                .map_or(0, |p| p + 1);
                                        let le = hit + memchr::memchr(b'\n', &block[hit..]).unwrap();
                                        process_line(&block[ls..le], 0, 0, skip_cond);
                                        scan = le + 1;
                                    }
                                } else {
                                    let mut pos = 0usize;
                                    let mut last_s = 0usize;
                                    let mut last_e = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', block) {
                                        total_nr += 1;
                                        cur_fnr += 1;
                                        process_line(&block[pos..nl], total_nr, cur_fnr, false);
                                        last_s = pos;
                                        last_e = nl;
                                        pos = nl + 1;
                                    }
                                    if need_last_rec && pos > 0 {
                                        last_line.clear();
                                        last_line.extend_from_slice(&block[last_s..last_e]);
                                    }
                                }
                                last_had_nl = true;
                                Some(last_nl + 1)
                            } else {
                                Some(0)
                            }
                        }
                        Err(_) => None,
                    }
                };
                match consumed {
                    None => {
                        self.cur = None;
                        break;
                    }
                    Some(n) if n > 0 => {
                        self.cur.as_mut().unwrap().rd.consume(n);
                    }
                    Some(_) => {
                        self.rec_buf.clear();
                        let rd = &mut self.cur.as_mut().unwrap().rd;
                        match rd.read_until(b'\n', &mut self.rec_buf) {
                            Ok(0) | Err(_) => {
                                self.cur = None;
                                break;
                            }
                            Ok(_) => {}
                        }
                        let had_nl = self.rec_buf.last() == Some(&b'\n');
                        last_had_nl = had_nl;
                        let line = if had_nl {
                            &self.rec_buf[..self.rec_buf.len() - 1]
                        } else {
                            &self.rec_buf[..]
                        };
                        total_nr += 1;
                        cur_fnr += 1;
                        process_line(line, total_nr, cur_fnr, false);
                        if need_last_rec {
                            last_line.clear();
                            last_line.extend_from_slice(line);
                        }
                    }
                }
            }
        }
        if total_nr > 0 {
            self.globals.vals[self.sp.nr] = Cell::Scalar(Val::Num(total_nr as f64));
            self.globals.vals[self.sp.fnr] = Cell::Scalar(Val::Num(cur_fnr as f64));
            self.globals.vals[self.sp.rt] = Cell::Scalar(val_str(if last_had_nl { "\n".to_string() } else { String::new() }));
            if !entries.is_empty() {
                let keys_rc: Vec<Rc<str>> = entries
                    .iter()
                    .map(|(kb, _)| match std::str::from_utf8(kb) {
                        Ok(s) => Rc::from(s),
                        Err(_) => Rc::from(bytes_to_string(kb.to_vec())),
                    })
                    .collect();
                for (si, &aname) in arr_names.iter().enumerate() {
                    if let Ok(arr) = self.get_array(aname) {
                        let mut m = arr.borrow_mut();
                        for (ei, ks) in keys_rc.iter().enumerate() {
                            let val = match &entries[ei].1[si] {
                                GrpSlot::Unset => Val::Num(0.0),
                                GrpSlot::Num(v) => Val::Num(*v),
                                GrpSlot::StrNum(b, n) => {
                                    let s = match std::str::from_utf8(b) {
                                        Ok(s) => Rc::new(s.to_owned()),
                                        Err(_) => Rc::new(bytes_to_string(b.to_vec())),
                                    };
                                    Val::StrNum(s, *n)
                                }
                                GrpSlot::Str(b) => {
                                    let s = match std::str::from_utf8(b) {
                                        Ok(s) => Rc::new(s.to_owned()),
                                        Err(_) => Rc::new(bytes_to_string(b.to_vec())),
                                    };
                                    Val::Str(s)
                                }
                            };
                            m.set_rc(Rc::clone(ks), val);
                        }
                    }
                }
            }
            if need_last_rec {
                self.set_record(bytes_to_string(last_line));
            }
        }
        Ok(true)
    }

}
