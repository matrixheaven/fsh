use super::*;

impl<'a> Interp<'a> {
    /// Streaming 256 KiB chunked field-projection / `printf` fast path for single-rule awk
    /// programs (`{print substr($1,1,10), $2, $4}`, `{print tolower($2), $4}`,
    /// `{printf "%s:%d\n", $2, $4}`, `$6=="err" {printf "%s=%s\n", $2, $4}`): avoids per-line
    /// `String` record copies, full field splitting, `NR`/`FNR` updates, and AST dispatch.
    #[inline(never)]
    pub(super) fn try_fast_field_emit(&mut self) -> Option<i32> {
        const F_MINUS: u8 = 1;
        const F_PLUS: u8 = 2;
        const F_SPACE: u8 = 4;
        const F_HASH: u8 = 8;
        const F_ZERO: u8 = 16;

        let prog = self.prog;
        if !prog.end.is_empty()
            || !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 1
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
        let ofs_bytes = self.sget_slot(self.sp.ofs).as_bytes().to_vec();

        enum FastCond<'a> {
            Always,
            StrEq(usize, &'a [u8], bool), // (field_idx_0based, lit, negate)
            NumCmp(usize, &'static str, f64, String, bool), // (field_idx_0based, op, y, y_str, swap)
            NrCmp(&'static str, f64, bool, bool), // (op, y, swap, is_fnr)
            NrRange(f64, f64, bool, bool),        // (lo, hi, lo_inclusive, hi_inclusive)
            NfCmp(&'static str, f64, bool),       // (op, y, swap)
            LenCmp(usize, &'static str, f64, bool), // (field_idx 0=$0..=16, op, y, swap)
            FieldRegex(usize, FastFieldRe<'a>, bool), // (field_idx 0=$0..=16, re, negate)
        }
        let mut max_k = 0usize;
        let mut uses_nr_fnr = false;
        let mut uses_cond_nf_len = false;
        let convfmt = self.convfmt();
        let ofmt = self.ofmt();
        let parse_nr_cmp = |ce: &Expr| -> Option<(&'static str, f64, bool, bool)> {
            let Expr::Cmp(op, a, b) = unwrap_grp(ce) else { return None };
            let ua = unwrap_grp(a);
            let ub = unwrap_grp(b);
            if let (Expr::Var(v, _), Some(y)) = (ua, parse_num_lit(ub)) {
                if v == "NR" || v == "FNR" {
                    return Some((op, y, false, v == "FNR"));
                }
            } else if let (Some(y), Expr::Var(v, _)) = (parse_num_lit(ua), ub) {
                if v == "NR" || v == "FNR" {
                    return Some((op, y, true, v == "FNR"));
                }
            }
            None
        };
        let parse_len_field = |e: &Expr| -> Option<usize> {
            let Expr::Builtin(bn, bargs) = unwrap_grp(e) else { return None };
            if bn != "length" { return None; }
            if bargs.is_empty() {
                return Some(0);
            }
            if bargs.len() == 1 {
                if let Expr::Field(fe) = unwrap_grp(&bargs[0]) {
                    if let Expr::Num(kf) = **fe {
                        let ki = kf as usize;
                        if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                            return Some(ki);
                        }
                    }
                }
            }
            None
        };
        let cond = match &prog.rules[0].0 {
            Pattern::All => FastCond::Always,
            Pattern::Expr(pe) => match unwrap_grp(pe) {
                e @ Expr::Cmp(op, a, b) => {
                    if let Some((nop, y, swap, is_fnr)) = parse_nr_cmp(e) {
                        uses_nr_fnr = true;
                        FastCond::NrCmp(nop, y, swap, is_fnr)
                    } else {
                        let ua = unwrap_grp(a);
                        let ub = unwrap_grp(b);
                        if let (Expr::Var(v, _), Some(y)) = (ua, parse_num_lit(ub)) {
                            if v == "NF" {
                                uses_cond_nf_len = true;
                                FastCond::NfCmp(op, y, false)
                            } else {
                                return None;
                            }
                        } else if let (Some(y), Expr::Var(v, _)) = (parse_num_lit(ua), ub) {
                            if v == "NF" {
                                uses_cond_nf_len = true;
                                FastCond::NfCmp(op, y, true)
                            } else {
                                return None;
                            }
                        } else if let (Some(lk), Some(y)) = (parse_len_field(ua), parse_num_lit(ub)) {
                            if lk > max_k { max_k = lk; }
                            uses_cond_nf_len = true;
                            FastCond::LenCmp(lk, op, y, false)
                        } else if let (Some(y), Some(lk)) = (parse_num_lit(ua), parse_len_field(ub)) {
                            if lk > max_k { max_k = lk; }
                            uses_cond_nf_len = true;
                            FastCond::LenCmp(lk, op, y, true)
                        } else {
                            let parse_fld = |x: &Expr| -> Option<usize> {
                                if let Expr::Field(fe) = unwrap_grp(x) {
                                    if let Expr::Num(kf) = **fe {
                                        let ki = kf as usize;
                                        if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
                                            return Some(ki);
                                        }
                                    }
                                }
                                None
                            };
                            match (parse_fld(ua), ub, parse_fld(ub), ua) {
                                (Some(ki), Expr::Str(lit), _, _)
                                    if (*op == "==" || *op == "!=")
                                        && looks_numeric(lit).is_none()
                                        && !crate::shell::has_raw_tunnel(lit) =>
                                {
                                    if ki > max_k { max_k = ki; }
                                    FastCond::StrEq(ki - 1, lit.as_bytes(), *op == "!=")
                                }
                                (_, _, Some(ki), Expr::Str(lit))
                                    if (*op == "==" || *op == "!=")
                                        && looks_numeric(lit).is_none()
                                        && !crate::shell::has_raw_tunnel(lit) =>
                                {
                                    if ki > max_k { max_k = ki; }
                                    FastCond::StrEq(ki - 1, lit.as_bytes(), *op == "!=")
                                }
                                (Some(ki), _, _, _) => {
                                    let y = parse_num_lit(ub)?;
                                    if ki > max_k { max_k = ki; }
                                    FastCond::NumCmp(ki - 1, op, y, fmt_num(y, &convfmt), false)
                                }
                                (_, _, Some(ki), _) => {
                                    let y = parse_num_lit(ua)?;
                                    if ki > max_k { max_k = ki; }
                                    FastCond::NumCmp(ki - 1, op, y, fmt_num(y, &convfmt), true)
                                }
                                _ => return None,
                            }
                        }
                    }
                }
                Expr::And(lhs, rhs) => {
                    let (Some((op1, y1, sw1, f1)), Some((op2, y2, sw2, f2))) =
                        (parse_nr_cmp(lhs), parse_nr_cmp(rhs))
                    else {
                        return None;
                    };
                    if f1 || f2 {
                        return None;
                    }
                    fn norm(op: &str, sw: bool) -> &str {
                        if !sw { op } else {
                            match op { "<" => ">", "<=" => ">=", ">" => "<", ">=" => "<=", o => o }
                        }
                    }
                    let (n1, n2) = (norm(op1, sw1), norm(op2, sw2));
                    let range = match (n1, n2) {
                        (">" | ">=", "<" | "<=") => Some((y1, y2, n1 == ">=", n2 == "<=")),
                        ("<" | "<=", ">" | ">=") => Some((y2, y1, n2 == ">=", n1 == "<=")),
                        _ => None,
                    }?;
                    uses_nr_fnr = true;
                    FastCond::NrRange(range.0, range.1, range.2, range.3)
                }
                _ => {
                    let (ki, re, neg) = parse_field_regex_cond(pe, &prog.regexes)?;
                    if ki > max_k { max_k = ki; }
                    FastCond::FieldRegex(ki, re, neg)
                }
            },
            _ => return None,
        };

        enum SplitSep {
            Ws,
            Byte(u8),
            Lit(Vec<u8>),
        }
        let mut field_sub: Option<(usize, Vec<u8>, Vec<u8>, bool)> = None;
        let mut field_split: Option<(usize, String, SplitSep, Option<String>)> = None;
        let mut field_rewrite_ast: Option<(usize, &Expr)> = None;
        let mut max_split_k = 0usize;
        let mut uses_split_count = false;
        let is_awk_special_var = |v: &str| -> bool {
            matches!(
                v,
                "ARGC" | "ARGV" | "CONVFMT" | "ENVIRON" | "FIELDWIDTHS" | "FILENAME" | "FNR"
                    | "FPAT" | "FS" | "FUNCTAB" | "IGNORECASE" | "NF" | "NR" | "OFMT" | "OFS"
                    | "ORS" | "PROCINFO" | "RLENGTH" | "RS" | "RSTART" | "RT" | "SUBSEP" | "SYMTAB"
            )
        };
        let single_stmt: Option<&Stmt> = match &prog.rules[0].1 {
            Some(Stmt::Block(stmts)) if stmts.len() == 1 => Some(&stmts[0]),
            Some(Stmt::Block(stmts)) if stmts.len() == 2 => {
                let rewrite_match: Option<(usize, &Expr)> = match (&stmts[0], &stmts[1]) {
                    (Stmt::Expr(Expr::Assign("=", lhs, rhs)), Stmt::Print(pargs, None))
                        if pargs.is_empty()
                            || (pargs.len() == 1
                                && matches!(&pargs[0], Expr::Field(fe) if matches!(**fe, Expr::Num(k) if k == 0.0))) =>
                    {
                        if let Expr::Field(fe) = &**lhs {
                            if let Expr::Num(kf) = **fe {
                                let ki = kf as usize;
                                if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
                                    Some((ki, &**rhs))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some((rk, rhs_e)) = rewrite_match {
                    if rk > max_k { max_k = rk; }
                    field_rewrite_ast = Some((rk, rhs_e));
                    Some(&stmts[1])
                } else {
                let split_call: Option<(Option<&str>, &[Expr])> = match &stmts[0] {
                    Stmt::Expr(Expr::Builtin(bname, bargs)) if bname == "split" => Some((None, bargs.as_slice())),
                    Stmt::Expr(Expr::Assign("=", lhs, rhs)) => {
                        if let (Expr::Var(vn, _), Expr::Builtin(bname, bargs)) = (&**lhs, &**rhs) {
                            if bname == "split" && !is_awk_special_var(vn) {
                                Some((Some(vn.as_str()), bargs.as_slice()))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some((cnt_var, bargs)) = split_call {
                    if bargs.len() == 2 || bargs.len() == 3 {
                        let src_k = if let Expr::Field(fe) = &bargs[0] {
                            if let Expr::Num(kf) = **fe {
                                let ki = kf as usize;
                                if kf >= 0.0 && ki <= 16 && (ki as f64) == kf { Some(ki) } else { None }
                            } else { None }
                        } else { None };
                        let arr_name = match &bargs[1] {
                            Expr::Var(an, _) if !is_awk_special_var(an) && cnt_var != Some(an.as_str()) => Some(an.as_str()),
                            _ => None,
                        };
                        let sep_opt: Option<SplitSep> = match bargs.get(2) {
                            None => Some(if fs_byte == b' ' { SplitSep::Ws } else { SplitSep::Byte(fs_byte) }),
                            Some(Expr::Str(s)) => {
                                if s == " " {
                                    Some(SplitSep::Ws)
                                } else if s.len() == 1 && s.as_bytes()[0] < 0x80 {
                                    Some(SplitSep::Byte(s.as_bytes()[0]))
                                } else if !s.is_empty() && s.is_ascii() && !s.as_bytes().contains(&b'\n') {
                                    if let Some(crate::applets::grep::SimpleRe::Contains(lit)) =
                                        crate::applets::grep::parse_simple_re(s)
                                    {
                                        if lit.len() == 1 {
                                            Some(SplitSep::Byte(lit.as_bytes()[0]))
                                        } else {
                                            Some(SplitSep::Lit(lit.as_bytes().to_vec()))
                                        }
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            }
                            Some(Expr::Ere(ei)) => {
                                let ps = prog.regexes[*ei].as_str();
                                if let Some(crate::applets::grep::SimpleRe::Contains(lit)) =
                                    crate::applets::grep::parse_simple_re(ps)
                                {
                                    if !lit.is_empty() && lit.is_ascii() && !lit.as_bytes().contains(&b'\n') {
                                        if lit.len() == 1 {
                                            Some(SplitSep::Byte(lit.as_bytes()[0]))
                                        } else {
                                            Some(SplitSep::Lit(lit.as_bytes().to_vec()))
                                        }
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let (Some(sk), Some(an), Some(sep)) = (src_k, arr_name, sep_opt) {
                            if sk > max_k { max_k = sk; }
                            field_split = Some((sk, an.to_string(), sep, cnt_var.map(|s| s.to_string())));
                            Some(&stmts[1])
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                } else if let Stmt::Expr(Expr::Builtin(bname, bargs)) = &stmts[0] {
                    let global = match bname.as_str() {
                        "gsub" => Some(true),
                        "sub" => Some(false),
                        _ => None,
                    };
                    if let (Some(global), 3) = (global, bargs.len()) {
                        let target_k = if let Expr::Field(fe) = &bargs[2] {
                            if let Expr::Num(kf) = **fe {
                                let ki = kf as usize;
                                if kf >= 1.0 && ki <= 16 && (ki as f64) == kf { Some(ki) } else { None }
                            } else { None }
                        } else { None };
                        let pat_str = match &bargs[0] {
                            Expr::Ere(idx) => Some(prog.regexes[*idx].as_str()),
                            Expr::Str(s) => Some(s.as_str()),
                            _ => None,
                        };
                        let repl_s = match &bargs[1] {
                            Expr::Str(s) => Some(s.as_str()),
                            _ => None,
                        };
                        if let (Some(tk), Some(ps), Some(rs)) = (target_k, pat_str, repl_s) {
                            if let Some(crate::applets::grep::SimpleRe::Contains(lit)) =
                                crate::applets::grep::parse_simple_re(ps)
                            {
                                if !lit.is_empty() && lit.is_ascii() && !lit.as_bytes().contains(&b'\n') {
                                    let mut exp = String::with_capacity(rs.len());
                                    if rs.as_bytes().iter().any(|&b| b == b'&' || b == b'\\') {
                                        push_awk_repl(&mut exp, rs, lit);
                                    } else {
                                        exp.push_str(rs);
                                    }
                                    if tk > max_k { max_k = tk; }
                                    field_sub = Some((tk, lit.as_bytes().to_vec(), exp.into_bytes(), global));
                                    Some(&stmts[1])
                                } else {
                                    return None;
                                }
                            } else {
                                return None;
                            }
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
                }
            }
            Some(st) => Some(st),
            None => None,
        };

        enum EmitOp<'a> {
            Lit(&'a [u8]),
            Field(usize), // 0 = $0, 1..=16 = $k
            FieldArith(usize, u8, f64, bool, bool), // (k, op 0..=4, c, lhs_is_const, use_ofmt)
            FieldBinField(usize, u8, usize, bool),  // (k1, op 0..=2 (+,-,*), k2, use_ofmt)
            SplitElem(usize), // 1..=16 = arr[k]
            SplitCount,
            Nr,
            Fnr,
            Substr(usize, usize, Option<usize>), // (k, skip0, len_opt)
            SubstrEmpty,
            Lower(usize),
            Upper(usize),
            Len(usize),
            Int { k: usize, const_v: Option<f64>, var_kind: u8, conv: u8, flags: u8, width: Option<usize>, prec: Option<usize> },
            Float { k: usize, const_v: Option<f64>, flags: u8, width: Option<usize>, prec: usize },
        }

        let split_arr_ref = field_split.as_ref().map(|(_, an, _, _)| an.as_str());
        let split_cnt_ref = field_split.as_ref().and_then(|(_, _, _, cv)| cv.as_deref());

        fn push_atom_ops<'a>(
            e: &'a Expr,
            split_arr: Option<&str>,
            split_cnt: Option<&str>,
            top_print: bool,
            max_k: &mut usize,
            max_split_k: &mut usize,
            uses_nr_fnr: &mut bool,
            uses_split_count: &mut bool,
            ops: &mut Vec<EmitOp<'a>>,
        ) -> bool {
            match e {
                Expr::Str(s) => {
                    if !s.is_empty() {
                        ops.push(EmitOp::Lit(s.as_bytes()));
                    }
                    true
                }
                Expr::Var(v, _) if v == "NR" => {
                    *uses_nr_fnr = true;
                    ops.push(EmitOp::Nr);
                    true
                }
                Expr::Var(v, _) if v == "FNR" => {
                    *uses_nr_fnr = true;
                    ops.push(EmitOp::Fnr);
                    true
                }
                Expr::Var(v, _) if split_cnt == Some(v.as_str()) => {
                    *uses_split_count = true;
                    ops.push(EmitOp::SplitCount);
                    true
                }
                Expr::Index(an, idxs, _) if split_arr == Some(an.as_str()) && idxs.len() == 1 => {
                    if let Expr::Num(kf) = idxs[0] {
                        let ki = kf as usize;
                        if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
                            if ki > *max_split_k { *max_split_k = ki; }
                            ops.push(EmitOp::SplitElem(ki));
                            return true;
                        }
                    }
                    false
                }
                Expr::Field(fe) => {
                    if let Expr::Num(kf) = **fe {
                        let ki = kf as usize;
                        if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                            if ki > *max_k { *max_k = ki; }
                            ops.push(EmitOp::Field(ki));
                            return true;
                        }
                    }
                    false
                }
                Expr::Bin(bop @ ("+" | "-" | "*" | "/" | "%"), a, b) => {
                    let op_code = match *bop {
                        "+" => 0u8,
                        "-" => 1u8,
                        "*" => 2u8,
                        "/" => 3u8,
                        _ => 4u8,
                    };
                    let parse_fld = |x: &Expr| -> Option<usize> {
                        if let Expr::Field(fe) = x {
                            if let Expr::Num(kf) = **fe {
                                let ki = kf as usize;
                                if kf >= 0.0 && ki <= 16 && (ki as f64) == kf {
                                    return Some(ki);
                                }
                            }
                        }
                        None
                    };
                    match (parse_fld(a), &**b, parse_fld(b), &**a) {
                        (Some(ki), Expr::Num(c), _, _) if (op_code < 3 || *c != 0.0) && c.is_finite() => {
                            if ki > *max_k { *max_k = ki; }
                            ops.push(EmitOp::FieldArith(ki, op_code, *c, false, top_print));
                            true
                        }
                        (_, _, Some(ki), Expr::Num(c)) if op_code < 3 && c.is_finite() => {
                            if ki > *max_k { *max_k = ki; }
                            ops.push(EmitOp::FieldArith(ki, op_code, *c, true, top_print));
                            true
                        }
                        (Some(k1), _, Some(k2), _) if op_code < 3 => {
                            if k1 > *max_k { *max_k = k1; }
                            if k2 > *max_k { *max_k = k2; }
                            ops.push(EmitOp::FieldBinField(k1, op_code, k2, top_print));
                            true
                        }
                        _ => false,
                    }
                }
                Expr::Concat(a, b) => {
                    push_atom_ops(a, split_arr, split_cnt, false, max_k, max_split_k, uses_nr_fnr, uses_split_count, ops)
                        && push_atom_ops(b, split_arr, split_cnt, false, max_k, max_split_k, uses_nr_fnr, uses_split_count, ops)
                }
                Expr::Builtin(bname, bargs) => match bname.as_str() {
                    "substr" if matches!(bargs.len(), 2 | 3) => {
                        let Expr::Field(fe) = &bargs[0] else { return false };
                        let Expr::Num(kf) = **fe else { return false };
                        let ki = kf as usize;
                        if !(kf >= 0.0 && ki <= 16 && (ki as f64) == kf) { return false; }
                        let Expr::Num(m) = bargs[1] else { return false };
                        let start = if m.is_nan() || m < 1.0 { 1.0 } else { m.trunc() };
                        if start > (usize::MAX as f64) { return false; }
                        let skip = (start as usize) - 1;
                        let len_opt = match bargs.get(2) {
                            None => None,
                            Some(Expr::Num(l)) => {
                                if !(*l >= 1.0) {
                                    ops.push(EmitOp::SubstrEmpty);
                                    return true;
                                }
                                if l.is_infinite() || *l > (usize::MAX as f64) {
                                    None
                                } else {
                                    Some(l.trunc() as usize)
                                }
                            }
                            _ => return false,
                        };
                        if ki > *max_k { *max_k = ki; }
                        ops.push(EmitOp::Substr(ki, skip, len_opt));
                        true
                    }
                    "tolower" | "toupper" | "length" if bargs.len() == 1 => {
                        let Expr::Field(fe) = &bargs[0] else { return false };
                        let Expr::Num(kf) = **fe else { return false };
                        let ki = kf as usize;
                        if !(kf >= 0.0 && ki <= 16 && (ki as f64) == kf) { return false; }
                        if ki > *max_k { *max_k = ki; }
                        match bname.as_str() {
                            "tolower" => ops.push(EmitOp::Lower(ki)),
                            "toupper" => ops.push(EmitOp::Upper(ki)),
                            _ => ops.push(EmitOp::Len(ki)),
                        }
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        }

        let mut ops: Vec<EmitOp<'_>> = Vec::with_capacity(12);
        let mut field_rewrite: Option<(usize, Vec<EmitOp<'_>>)> = None;
        let append_nl: bool;
        if let Some((rk, rhs_e)) = field_rewrite_ast {
            let mut rops: Vec<EmitOp<'_>> = Vec::with_capacity(6);
            if !push_atom_ops(
                rhs_e,
                None,
                None,
                false,
                &mut max_k,
                &mut max_split_k,
                &mut uses_nr_fnr,
                &mut uses_split_count,
                &mut rops,
            ) {
                return None;
            }
            field_rewrite = Some((rk, rops));
            append_nl = true;
        } else {
        match single_stmt {
            None => {
                ops.push(EmitOp::Field(0));
                append_nl = true;
            }
            Some(Stmt::Print(args, None)) if args.is_empty() => {
                ops.push(EmitOp::Field(0));
                append_nl = true;
            }
            Some(Stmt::Print(args, None)) => {
                for (idx, a) in args.iter().enumerate() {
                    if idx > 0 && !ofs_bytes.is_empty() {
                        ops.push(EmitOp::Lit(&ofs_bytes));
                    }
                    if !push_atom_ops(
                        a,
                        split_arr_ref,
                        split_cnt_ref,
                        true,
                        &mut max_k,
                        &mut max_split_k,
                        &mut uses_nr_fnr,
                        &mut uses_split_count,
                        &mut ops,
                    ) {
                        return None;
                    }
                }
                append_nl = true;
            }
            Some(Stmt::Printf(pargs, None)) => {
                let Some(Expr::Str(fmt)) = pargs.first() else {
                    return None;
                };
                let args = &pargs[1..];
                let parts = compile_printf_simple(fmt)?;
                let needed = parts
                    .iter()
                    .filter(|p| !matches!(p, PrintfPart::Lit(..) | PrintfPart::Pct))
                    .count();
                if needed != args.len() {
                    return None;
                }
                let fb = fmt.as_bytes();
                let mut ai = 0usize;
                for part in parts {
                    match part {
                        PrintfPart::Lit(s, e) => {
                            if e > s {
                                ops.push(EmitOp::Lit(&fb[s..e]));
                            }
                        }
                        PrintfPart::Pct => ops.push(EmitOp::Lit(b"%")),
                        PrintfPart::Str => {
                            if !push_atom_ops(
                                &args[ai],
                                split_arr_ref,
                                split_cnt_ref,
                                false,
                                &mut max_k,
                                &mut max_split_k,
                                &mut uses_nr_fnr,
                                &mut uses_split_count,
                                &mut ops,
                            ) {
                                return None;
                            }
                            ai += 1;
                        }
                        PrintfPart::Int { conv, flags, width, prec } => {
                            let (k, const_v, var_kind) = match &args[ai] {
                                Expr::Field(fe) => {
                                    let Expr::Num(kf) = **fe else { return None };
                                    let ki = kf as usize;
                                    if !(kf >= 0.0 && ki <= 16 && (ki as f64) == kf) { return None };
                                    if ki > max_k { max_k = ki; }
                                    (ki, None, 0u8)
                                }
                                Expr::Num(n) => (0, Some(*n), 0u8),
                                Expr::Var(v, _) if v == "NR" => {
                                    uses_nr_fnr = true;
                                    (0, None, 1u8)
                                }
                                Expr::Var(v, _) if v == "FNR" => {
                                    uses_nr_fnr = true;
                                    (0, None, 2u8)
                                }
                                Expr::Var(v, _) if split_cnt_ref == Some(v.as_str()) => {
                                    uses_split_count = true;
                                    (0, None, 3u8)
                                }
                                _ => return None,
                            };
                            ops.push(EmitOp::Int { k, const_v, var_kind, conv, flags, width, prec });
                            ai += 1;
                        }
                        PrintfPart::Float { flags, width, prec } => {
                            let (k, const_v) = match &args[ai] {
                                Expr::Field(fe) => {
                                    let Expr::Num(kf) = **fe else { return None };
                                    let ki = kf as usize;
                                    if !(kf >= 0.0 && ki <= 16 && (ki as f64) == kf) { return None };
                                    if ki > max_k { max_k = ki; }
                                    (ki, None)
                                }
                                Expr::Num(n) => (0, Some(*n)),
                                _ => return None,
                            };
                            ops.push(EmitOp::Float { k, const_v, flags, width, prec });
                            ai += 1;
                        }
                    }
                }
                append_nl = false;
            }
            _ => return None,
        }
        }
        if max_k == 0
            && !uses_nr_fnr
            && !uses_cond_nf_len
            && !matches!(cond, FastCond::FieldRegex(..))
            && field_split.is_none()
            && field_rewrite.is_none()
        {
            return None;
        }
        if let Some((sub_k, ..)) = &field_sub {
            for op in &ops {
                match op {
                    EmitOp::Field(0) => return None,
                    EmitOp::Field(_) | EmitOp::SplitElem(_) | EmitOp::SplitCount | EmitOp::Lit(_) | EmitOp::Nr | EmitOp::Fnr | EmitOp::SubstrEmpty => {}
                    EmitOp::FieldBinField(k1, _, k2, _) => {
                        if *k1 == 0 || *k1 == *sub_k || *k2 == 0 || *k2 == *sub_k { return None; }
                    }
                    EmitOp::FieldArith(k, ..)
                    | EmitOp::Substr(k, _, _)
                    | EmitOp::Lower(k)
                    | EmitOp::Upper(k)
                    | EmitOp::Len(k) => {
                        if *k == 0 || *k == *sub_k { return None; }
                    }
                    EmitOp::Int { k, const_v: None, var_kind: 0, .. }
                    | EmitOp::Float { k, const_v: None, .. } => {
                        if *k == 0 || *k == *sub_k { return None; }
                    }
                    EmitOp::Int { .. } | EmitOp::Float { .. } => {}
                }
            }
        }
        let field_sub_finder = field_sub
            .as_ref()
            .map(|(_, lit, _, _)| memchr::memmem::Finder::new(lit).into_owned());
        let field_split_finder = field_split.as_ref().and_then(|(_, _, sep, _)| match sep {
            SplitSep::Lit(lit) => Some(memchr::memmem::Finder::new(lit).into_owned()),
            _ => None,
        });
        let has_argv_assign = self.has_pending_argv_assign();
        if uses_nr_fnr && (self.cur.is_some() || has_argv_assign) {
            return None;
        }
        let init_nr = if uses_nr_fnr {
            let n = match &self.globals.vals[self.sp.nr] {
                Cell::Scalar(v) => num_of(v),
                _ => return None,
            };
            if n != 0.0 { return None; }
            0u64
        } else {
            0u64
        };
        let cond_k: usize = match &cond {
            FastCond::Always | FastCond::NrCmp(..) | FastCond::NrRange(..) | FastCond::NfCmp(..) => 0,
            FastCond::StrEq(fi, ..) | FastCond::NumCmp(fi, ..) => *fi + 1,
            FastCond::LenCmp(lk, ..) | FastCond::FieldRegex(lk, ..) => *lk,
        };
        let block_prefilter: Option<(memchr::memmem::Finder<'_>, bool)> =
            if !uses_nr_fnr && !has_argv_assign {
                match &cond {
                    FastCond::FieldRegex(ki, re, false) => match re {
                        FastFieldRe::Contains(finder) if !finder.needle().is_empty() => {
                            Some((memchr::memmem::Finder::new(finder.needle()), *ki == 0))
                        }
                        FastFieldRe::Exact(lit) | FastFieldRe::Prefix(lit) | FastFieldRe::Suffix(lit)
                            if !lit.is_empty() =>
                        {
                            Some((memchr::memmem::Finder::new(*lit), false))
                        }
                        _ => None,
                    },
                    FastCond::StrEq(_, lit, false)
                        if !lit.is_empty() && !lit.contains(&b'\n') =>
                    {
                        Some((memchr::memmem::Finder::new(*lit), false))
                    }
                    _ => None,
                }
            } else {
                None
            };

        #[derive(Clone, Copy)]
        enum SimpleEmitOp<'a> {
            Lit(&'a [u8]),
            Byte(u8),
            Field(usize),
            PlainInt(usize, bool),
        }
        let simple_ops: Option<Vec<SimpleEmitOp<'_>>> = if matches!(cond, FastCond::Always)
            && !has_argv_assign
            && !uses_nr_fnr
            && field_sub.is_none()
            && field_split.is_none()
            && field_rewrite.is_none()
        {
            let mut sops = Vec::with_capacity(ops.len() + usize::from(append_nl));
            let mut ok = true;
            for op in &ops {
                match op {
                    EmitOp::Lit(b) if b.len() == 1 => sops.push(SimpleEmitOp::Byte(b[0])),
                    EmitOp::Lit(b) => sops.push(SimpleEmitOp::Lit(*b)),
                    EmitOp::Field(k) => sops.push(SimpleEmitOp::Field(*k)),
                    EmitOp::Int {
                        k,
                        const_v: None,
                        var_kind: 0,
                        conv,
                        flags: 0,
                        width: None,
                        prec: None,
                    } if matches!(*conv, b'd' | b'i' | b'u') => {
                        sops.push(SimpleEmitOp::PlainInt(*k, *conv == b'u'));
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                if append_nl {
                    sops.push(SimpleEmitOp::Byte(b'\n'));
                }
                Some(sops)
            } else {
                None
            }
        } else {
            None
        };

        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut num_tmp = String::with_capacity(64);
        let mut spans = [(0usize, 0usize); 16];
        let mut split_spans = [(0usize, 0usize); 16];
        let mut total_nr: u64 = init_nr;
        let mut cur_fnr: u64 = 0;

        let mut process_line = |line: &[u8], nr: u64, fnr: u64, skip_cond: bool, out_buf: &mut Vec<u8>| {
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
                match &cond {
                    FastCond::Always => {}
                    FastCond::NrCmp(op, y, swap, is_fnr) => {
                        let x = if *is_fnr { fnr as f64 } else { nr as f64 };
                        let hit = if *swap { cmp_num(op, *y, x) } else { cmp_num(op, x, *y) };
                        if !hit { return; }
                    }
                    FastCond::NrRange(lo, hi, lo_inc, hi_inc) => {
                        let x = nr as f64;
                        let ok_lo = if *lo_inc { x >= *lo } else { x > *lo };
                        let ok_hi = if *hi_inc { x <= *hi } else { x < *hi };
                        if !(ok_lo && ok_hi) { return; }
                    }
                    FastCond::NfCmp(op, y, swap) => {
                        let nf: usize = if line.is_empty() {
                            0
                        } else if fs_byte == b' ' {
                            let mut n = 0usize;
                            let mut pos = 0usize;
                            while pos < line.len() {
                                while pos < line.len() && matches!(line[pos], b' ' | b'\t' | b'\n') {
                                    pos += 1;
                                }
                                if pos >= line.len() { break; }
                                n += 1;
                                match memchr::memchr3(b' ', b'\t', b'\n', &line[pos..]) {
                                    Some(rel) => pos += rel + 1,
                                    None => break,
                                }
                            }
                            n
                        } else {
                            1 + memchr::memchr_iter(fs_byte, line).count()
                        };
                        let x = nf as f64;
                        let hit = if *swap { cmp_num(op, *y, x) } else { cmp_num(op, x, *y) };
                        if !hit { return; }
                    }
                    FastCond::LenCmp(lk, op, y, swap) => {
                        let fb = if *lk == 0 {
                            line
                        } else if *lk <= count {
                            let (s, e) = spans[*lk - 1];
                            &line[s..e]
                        } else {
                            b""
                        };
                        let len = if fb.is_ascii() {
                            fb.len()
                        } else if let Ok(s) = std::str::from_utf8(fb) {
                            s.chars().count()
                        } else {
                            let s = bytes_to_string(fb.to_vec());
                            crate::shell::logical_char_count(&s)
                        };
                        let x = len as f64;
                        let hit = if *swap { cmp_num(op, *y, x) } else { cmp_num(op, x, *y) };
                        if !hit { return; }
                    }
                    FastCond::StrEq(fi, lit, neg) => {
                        let fb = if *fi < count {
                            let (s, e) = spans[*fi];
                            &line[s..e]
                        } else {
                            b""
                        };
                        if (fb == *lit) == *neg {
                            return;
                        }
                    }
                    FastCond::NumCmp(fi, op, y, y_str, swap) => {
                        let fb = if *fi < count {
                            let (s, e) = spans[*fi];
                            &line[s..e]
                        } else {
                            b""
                        };
                        if !eval_fast_num_cmp(fb, op, *y, y_str.as_str(), *swap) {
                            return;
                        }
                    }
                    FastCond::FieldRegex(ki, re, neg) => {
                        let fb = if *ki == 0 {
                            line
                        } else if *ki <= count {
                            let (s, e) = spans[*ki - 1];
                            &line[s..e]
                        } else {
                            b""
                        };
                        if re.is_match(fb) == *neg {
                            return;
                        }
                    }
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
            let mut split_count: usize = 0;
            let mut split_src: &[u8] = b"";
            if let Some((src_k, _, ref sep, _)) = field_split {
                split_src = get_f(src_k);
                if !split_src.is_empty() {
                    let lim = if uses_split_count { usize::MAX } else { max_split_k };
                    if lim > 0 {
                        match sep {
                            SplitSep::Ws => {
                                let mut pos = 0usize;
                                while split_count < lim && pos < split_src.len() {
                                    while pos < split_src.len() && matches!(split_src[pos], b' ' | b'\t' | b'\n') {
                                        pos += 1;
                                    }
                                    if pos >= split_src.len() {
                                        break;
                                    }
                                    let s = pos;
                                    match memchr::memchr3(b' ', b'\t', b'\n', &split_src[s..]) {
                                        Some(rel) => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (s, s + rel);
                                            }
                                            split_count += 1;
                                            pos = s + rel + 1;
                                        }
                                        None => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (s, split_src.len());
                                            }
                                            split_count += 1;
                                            break;
                                        }
                                    }
                                }
                            }
                            SplitSep::Byte(sb) => {
                                let mut pos = 0usize;
                                while split_count < lim {
                                    match memchr::memchr(*sb, &split_src[pos..]) {
                                        Some(rel) => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (pos, pos + rel);
                                            }
                                            split_count += 1;
                                            pos += rel + 1;
                                        }
                                        None => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (pos, split_src.len());
                                            }
                                            split_count += 1;
                                            break;
                                        }
                                    }
                                }
                            }
                            SplitSep::Lit(lit) => {
                                let finder = field_split_finder.as_ref().unwrap();
                                let mut pos = 0usize;
                                while split_count < lim {
                                    match finder.find(&split_src[pos..]) {
                                        Some(rel) => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (pos, pos + rel);
                                            }
                                            split_count += 1;
                                            pos += rel + lit.len();
                                        }
                                        None => {
                                            if split_count < max_split_k {
                                                split_spans[split_count] = (pos, split_src.len());
                                            }
                                            split_count += 1;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let parse_fast_f64 = |fb: &[u8]| -> f64 {
                if !fb.is_empty() && fb.len() <= 15 && fb[0].is_ascii_digit() && fb[1..].iter().all(u8::is_ascii_digit) {
                    let mut v = 0u64;
                    for &b in fb {
                        v = v * 10 + (b - b'0') as u64;
                    }
                    v as f64
                } else if fb.len() >= 2
                    && fb.len() <= 16
                    && fb[0] == b'-'
                    && fb[1].is_ascii_digit()
                    && fb[2..].iter().all(u8::is_ascii_digit)
                {
                    let mut v = 0u64;
                    for &b in &fb[1..] {
                        v = v * 10 + (b - b'0') as u64;
                    }
                    -(v as f64)
                } else {
                    str_to_num(std::str::from_utf8(fb).unwrap_or(""))
                }
            };
            let emit_num_fast = |res: f64, use_ofmt: bool, out_buf: &mut Vec<u8>| {
                if res == 0.0 {
                    out_buf.push(b'0');
                } else if res.is_finite() && res == res.trunc() && res.abs() < 9e18 {
                    let iv = res as i64;
                    let mut nb = [0u8; 24];
                    if iv < 0 {
                        out_buf.push(b'-');
                        out_buf.extend_from_slice(fmt_u64_stack(iv.unsigned_abs(), b'u', &mut nb).as_bytes());
                    } else {
                        out_buf.extend_from_slice(fmt_u64_stack(iv as u64, b'u', &mut nb).as_bytes());
                    }
                } else {
                    let fmt_s = if use_ofmt { ofmt.as_str() } else { convfmt.as_str() };
                    out_buf.extend_from_slice(fmt_num(res, fmt_s).as_bytes());
                }
            };
            let emit_arith = |k: usize, op_code: u8, c: f64, lhs_is_const: bool, use_ofmt: bool, out_buf: &mut Vec<u8>| {
                let x = parse_fast_f64(get_f(k));
                let (a, b) = if lhs_is_const { (c, x) } else { (x, c) };
                let res = match op_code {
                    0 => a + b,
                    1 => a - b,
                    2 => a * b,
                    3 => a / b,
                    _ => a % b,
                };
                emit_num_fast(res, use_ofmt, out_buf);
            };
            let emit_bin_field = |k1: usize, op_code: u8, k2: usize, use_ofmt: bool, out_buf: &mut Vec<u8>| {
                let a = parse_fast_f64(get_f(k1));
                let b = parse_fast_f64(get_f(k2));
                let res = match op_code {
                    0 => a + b,
                    1 => a - b,
                    _ => a * b,
                };
                emit_num_fast(res, use_ofmt, out_buf);
            };
            if let Some((rk, ref rops)) = field_rewrite {
                let emit_rops = |out_buf: &mut Vec<u8>| {
                    for op in rops {
                        match op {
                            EmitOp::Lit(b) => out_buf.extend_from_slice(b),
                            EmitOp::Field(k) => out_buf.extend_from_slice(get_f(*k)),
                            EmitOp::FieldArith(k, oc, c, lic, uo) => emit_arith(*k, *oc, *c, *lic, *uo, out_buf),
                            EmitOp::FieldBinField(k1, oc, k2, uo) => emit_bin_field(*k1, *oc, *k2, *uo, out_buf),
                            EmitOp::Nr => {
                                let mut nb = [0u8; 24];
                                out_buf.extend_from_slice(fmt_u64_stack(nr, b'u', &mut nb).as_bytes());
                            }
                            EmitOp::Fnr => {
                                let mut nb = [0u8; 24];
                                out_buf.extend_from_slice(fmt_u64_stack(fnr, b'u', &mut nb).as_bytes());
                            }
                            EmitOp::SubstrEmpty => {}
                            EmitOp::Substr(k, skip, len_opt) => {
                                let fb = get_f(*k);
                                if fb.is_ascii() {
                                    if *skip < fb.len() {
                                        let end = match len_opt {
                                            Some(l) => skip.saturating_add(*l).min(fb.len()),
                                            None => fb.len(),
                                        };
                                        out_buf.extend_from_slice(&fb[*skip..end]);
                                    }
                                } else if let Ok(s) = std::str::from_utf8(fb) {
                                    let take = len_opt.unwrap_or(usize::MAX);
                                    for ch in s.chars().skip(*skip).take(take) {
                                        let mut enc = [0u8; 4];
                                        out_buf.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
                                    }
                                } else {
                                    let s = bytes_to_string(fb.to_vec());
                                    let take = len_opt.unwrap_or(usize::MAX);
                                    let sub = crate::shell::logical_char_slice(&s, *skip, take);
                                    let raw = crate::shell::decode_raw_bytes(&sub);
                                    out_buf.extend_from_slice(raw.as_ref());
                                }
                            }
                            EmitOp::Lower(k) => {
                                let fb = get_f(*k);
                                if fb.is_ascii() {
                                    let start = out_buf.len();
                                    out_buf.extend_from_slice(fb);
                                    out_buf[start..].make_ascii_lowercase();
                                } else if let Ok(s) = std::str::from_utf8(fb) {
                                    out_buf.extend_from_slice(s.to_lowercase().as_bytes());
                                } else {
                                    let start = out_buf.len();
                                    out_buf.extend_from_slice(fb);
                                    out_buf[start..].make_ascii_lowercase();
                                }
                            }
                            EmitOp::Upper(k) => {
                                let fb = get_f(*k);
                                if fb.is_ascii() {
                                    let start = out_buf.len();
                                    out_buf.extend_from_slice(fb);
                                    out_buf[start..].make_ascii_uppercase();
                                } else if let Ok(s) = std::str::from_utf8(fb) {
                                    out_buf.extend_from_slice(s.to_uppercase().as_bytes());
                                } else {
                                    let start = out_buf.len();
                                    out_buf.extend_from_slice(fb);
                                    out_buf[start..].make_ascii_uppercase();
                                }
                            }
                            EmitOp::Len(k) => {
                                let fb = get_f(*k);
                                let n = if fb.is_ascii() {
                                    fb.len()
                                } else if let Ok(s) = std::str::from_utf8(fb) {
                                    s.chars().count()
                                } else {
                                    let s = bytes_to_string(fb.to_vec());
                                    crate::shell::logical_char_count(&s)
                                };
                                let mut nb = [0u8; 24];
                                out_buf.extend_from_slice(fmt_u64_stack(n as u64, b'u', &mut nb).as_bytes());
                            }
                            EmitOp::SplitElem(_) | EmitOp::SplitCount | EmitOp::Int { .. } | EmitOp::Float { .. } => {}
                        }
                    }
                };
                if fs_byte != b' ' && ofs_bytes.len() == 1 && ofs_bytes[0] == fs_byte && rk <= count {
                    let (s, e) = spans[rk - 1];
                    out_buf.extend_from_slice(&line[..s]);
                    emit_rops(out_buf);
                    out_buf.extend_from_slice(&line[e..]);
                } else {
                    let mut fi = 0usize;
                    if !line.is_empty() {
                        if fs_byte == b' ' {
                            let mut pos = 0usize;
                            while pos < line.len() {
                                while pos < line.len() && matches!(line[pos], b' ' | b'\t' | b'\n') {
                                    pos += 1;
                                }
                                if pos >= line.len() {
                                    break;
                                }
                                let s = pos;
                                let e = memchr::memchr3(b' ', b'\t', b'\n', &line[s..]).map_or(line.len(), |r| s + r);
                                fi += 1;
                                if fi > 1 {
                                    out_buf.extend_from_slice(&ofs_bytes);
                                }
                                if fi == rk {
                                    emit_rops(out_buf);
                                } else {
                                    out_buf.extend_from_slice(&line[s..e]);
                                }
                                pos = if e < line.len() { e + 1 } else { line.len() };
                            }
                        } else {
                            let mut pos = 0usize;
                            loop {
                                let rel = memchr::memchr(fs_byte, &line[pos..]);
                                let e = rel.map_or(line.len(), |r| pos + r);
                                fi += 1;
                                if fi > 1 {
                                    out_buf.extend_from_slice(&ofs_bytes);
                                }
                                if fi == rk {
                                    emit_rops(out_buf);
                                } else {
                                    out_buf.extend_from_slice(&line[pos..e]);
                                }
                                if rel.is_none() {
                                    break;
                                }
                                pos = e + 1;
                            }
                        }
                    }
                    while fi < rk {
                        fi += 1;
                        if fi > 1 {
                            out_buf.extend_from_slice(&ofs_bytes);
                        }
                        if fi == rk {
                            emit_rops(out_buf);
                        }
                    }
                }
                out_buf.push(b'\n');
                return;
            }
            for op in &ops {
                match op {
                    EmitOp::Lit(b) => {
                        if b.len() == 1 {
                            out_buf.push(b[0]);
                        } else {
                            out_buf.extend_from_slice(b);
                        }
                    }
                    EmitOp::FieldArith(k, oc, c, lic, uo) => emit_arith(*k, *oc, *c, *lic, *uo, out_buf),
                    EmitOp::FieldBinField(k1, oc, k2, uo) => emit_bin_field(*k1, *oc, *k2, *uo, out_buf),
                    EmitOp::SplitElem(k) => {
                        if *k <= split_count && *k <= max_split_k {
                            let (s, e) = split_spans[*k - 1];
                            out_buf.extend_from_slice(&split_src[s..e]);
                        }
                    }
                    EmitOp::SplitCount => {
                        let mut nb = [0u8; 24];
                        out_buf.extend_from_slice(fmt_u64_stack(split_count as u64, b'u', &mut nb).as_bytes());
                    }
                    EmitOp::Field(k) => {
                        let fb = get_f(*k);
                        if let Some((sub_k, ref lit, ref repl, global)) = field_sub {
                            if *k == sub_k {
                                let finder = field_sub_finder.as_ref().unwrap();
                                if global {
                                    let mut last = 0usize;
                                    for pos in finder.find_iter(fb) {
                                        out_buf.extend_from_slice(&fb[last..pos]);
                                        out_buf.extend_from_slice(repl);
                                        last = pos + lit.len();
                                    }
                                    out_buf.extend_from_slice(&fb[last..]);
                                } else if let Some(pos) = finder.find(fb) {
                                    out_buf.extend_from_slice(&fb[..pos]);
                                    out_buf.extend_from_slice(repl);
                                    out_buf.extend_from_slice(&fb[pos + lit.len()..]);
                                } else {
                                    out_buf.extend_from_slice(fb);
                                }
                                continue;
                            }
                        }
                        out_buf.extend_from_slice(fb);
                    }
                    EmitOp::Nr => {
                        let mut nb = [0u8; 24];
                        out_buf.extend_from_slice(fmt_u64_stack(nr, b'u', &mut nb).as_bytes());
                    }
                    EmitOp::Fnr => {
                        let mut nb = [0u8; 24];
                        out_buf.extend_from_slice(fmt_u64_stack(fnr, b'u', &mut nb).as_bytes());
                    }
                    EmitOp::SubstrEmpty => {}
                    EmitOp::Substr(k, skip, len_opt) => {
                        let fb = get_f(*k);
                        if fb.is_ascii() {
                            if *skip < fb.len() {
                                let end = match len_opt {
                                    Some(l) => skip.saturating_add(*l).min(fb.len()),
                                    None => fb.len(),
                                };
                                out_buf.extend_from_slice(&fb[*skip..end]);
                            }
                        } else if let Ok(s) = std::str::from_utf8(fb) {
                            let take = len_opt.unwrap_or(usize::MAX);
                            for ch in s.chars().skip(*skip).take(take) {
                                let mut enc = [0u8; 4];
                                out_buf.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
                            }
                        } else {
                            let s = bytes_to_string(fb.to_vec());
                            let take = len_opt.unwrap_or(usize::MAX);
                            let sub = crate::shell::logical_char_slice(&s, *skip, take);
                            let raw = crate::shell::decode_raw_bytes(&sub);
                            out_buf.extend_from_slice(raw.as_ref());
                        }
                    }
                    EmitOp::Lower(k) => {
                        let fb = get_f(*k);
                        if fb.is_ascii() {
                            let start = out_buf.len();
                            out_buf.extend_from_slice(fb);
                            out_buf[start..].make_ascii_lowercase();
                        } else if let Ok(s) = std::str::from_utf8(fb) {
                            out_buf.extend_from_slice(s.to_lowercase().as_bytes());
                        } else {
                            let start = out_buf.len();
                            out_buf.extend_from_slice(fb);
                            out_buf[start..].make_ascii_lowercase();
                        }
                    }
                    EmitOp::Upper(k) => {
                        let fb = get_f(*k);
                        if fb.is_ascii() {
                            let start = out_buf.len();
                            out_buf.extend_from_slice(fb);
                            out_buf[start..].make_ascii_uppercase();
                        } else if let Ok(s) = std::str::from_utf8(fb) {
                            out_buf.extend_from_slice(s.to_uppercase().as_bytes());
                        } else {
                            let start = out_buf.len();
                            out_buf.extend_from_slice(fb);
                            out_buf[start..].make_ascii_uppercase();
                        }
                    }
                    EmitOp::Len(k) => {
                        let fb = get_f(*k);
                        let n = if fb.is_ascii() {
                            fb.len()
                        } else if let Ok(s) = std::str::from_utf8(fb) {
                            s.chars().count()
                        } else {
                            let s = bytes_to_string(fb.to_vec());
                            crate::shell::logical_char_count(&s)
                        };
                        let mut nb = [0u8; 24];
                        out_buf.extend_from_slice(fmt_u64_stack(n as u64, b'u', &mut nb).as_bytes());
                    }
                    EmitOp::Int { k, const_v, var_kind, conv, flags, width, prec } => {
                        if *var_kind != 0 {
                            let nv = match *var_kind {
                                1 => nr,
                                2 => fnr,
                                _ => split_count as u64,
                            };
                            if *flags == 0 && width.is_none() && prec.is_none() && matches!(*conv, b'd' | b'i' | b'u') {
                                let mut nb = [0u8; 24];
                                out_buf.extend_from_slice(fmt_u64_stack(nv, b'u', &mut nb).as_bytes());
                                continue;
                            }
                            num_tmp.clear();
                            push_int_formatted(&mut num_tmp, nv as f64, *conv, *flags, *width, *prec);
                            out_buf.extend_from_slice(num_tmp.as_bytes());
                            continue;
                        }
                        if const_v.is_none()
                            && *flags == 0
                            && width.is_none()
                            && prec.is_none()
                            && matches!(*conv, b'd' | b'i' | b'u')
                        {
                            emit_fast_plain_int(get_f(*k), *conv == b'u', out_buf);
                            continue;
                        }
                        let v = match const_v {
                            Some(n) => *n,
                            None => parse_fast_f64(get_f(*k)),
                        };
                        num_tmp.clear();
                        push_int_formatted(&mut num_tmp, v, *conv, *flags, *width, *prec);
                        out_buf.extend_from_slice(num_tmp.as_bytes());
                    }
                    EmitOp::Float { k, const_v, flags, width, prec } => {
                        let v = match const_v {
                            Some(n) => *n,
                            None => parse_fast_f64(get_f(*k)),
                        };
                        num_tmp.clear();
                        if !push_float_fixed_fast(&mut num_tmp, v, *flags, *width, *prec) {
                            let mut s = if v.is_infinite() {
                                "inf".to_string()
                            } else if v.is_nan() {
                                "nan".to_string()
                            } else {
                                format!("{:.*}", *prec, v.abs())
                            };
                            if (*flags & F_HASH) != 0 && *prec == 0 {
                                s.push('.');
                            }
                            let sign = if v < 0.0 {
                                "-"
                            } else if (*flags & F_PLUS) != 0 {
                                "+"
                            } else if (*flags & F_SPACE) != 0 {
                                " "
                            } else {
                                ""
                            };
                            let left = (*flags & F_MINUS) != 0;
                            let zero = (*flags & F_ZERO) != 0 && !left;
                            let pad = width.unwrap_or(0).saturating_sub(sign.len() + s.len());
                            if zero && v.is_finite() {
                                num_tmp.push_str(sign);
                                push_zeros(&mut num_tmp, pad);
                                num_tmp.push_str(&s);
                            } else if left {
                                num_tmp.push_str(sign);
                                num_tmp.push_str(&s);
                                push_spaces(&mut num_tmp, pad);
                            } else {
                                push_spaces(&mut num_tmp, pad);
                                num_tmp.push_str(sign);
                                num_tmp.push_str(&s);
                            }
                        }
                        out_buf.extend_from_slice(num_tmp.as_bytes());
                    }
                }
            }
            if append_nl {
                out_buf.push(b'\n');
            }
        };

        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {
                        cur_fnr = 0;
                    }
                    Ok(false) => break,
                    Err(Ctl::Exit(c)) => {
                        if !out_buf.is_empty() {
                            if let Some(w) = self.out.as_mut() {
                                let _ = w.write_all(&out_buf);
                            }
                        }
                        let _ = self.flush_out_buf();
                        return Some(c);
                    }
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
                if self.field_mode != 0
                    || self.icase()
                    || self.sget_slot(self.sp.rs).as_str() != "\n"
                    || self.sget_slot(self.sp.ors).as_str() != "\n"
                    || self.sget_slot(self.sp.fs).as_bytes() != [fs_byte]
                    || self.sget_slot(self.sp.ofs).as_bytes() != ofs_bytes.as_slice()
                {
                    if total_nr != init_nr {
                        self.globals.vals[self.sp.nr] = Cell::Scalar(Val::Num(total_nr as f64));
                        self.globals.vals[self.sp.fnr] = Cell::Scalar(Val::Num(cur_fnr as f64));
                    }
                    if !out_buf.is_empty() {
                        if let Some(w) = self.out.as_mut() {
                            if w.write_all(&out_buf).is_err() {
                                self.broken = true;
                                return Some(141);
                            }
                        }
                    }
                    return None;
                }
            }
            let cur = self.cur.as_mut().unwrap();
            if cur.pos < cur.pending.len() {
                if total_nr != init_nr {
                    self.globals.vals[self.sp.nr] = Cell::Scalar(Val::Num(total_nr as f64));
                    self.globals.vals[self.sp.fnr] = Cell::Scalar(Val::Num(cur_fnr as f64));
                }
                if !out_buf.is_empty() {
                    if let Some(w) = self.out.as_mut() {
                        if w.write_all(&out_buf).is_err() {
                            self.broken = true;
                            return Some(141);
                        }
                    }
                }
                return None;
            }
            loop {
                let consumed = {
                    let rd = &mut self.cur.as_mut().unwrap().rd;
                    match rd.fill_buf() {
                        Ok([]) => None,
                        Ok(avail) => {
                            if let Some(last_nl) = memchr::memrchr(b'\n', avail) {
                                let block = &avail[..last_nl + 1];
                                if let Some(ref sops) = simple_ops {
                                    let mut s_spans = [(0usize, 0usize); 16];
                                    let mut pos = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', block) {
                                        let line = &block[pos..nl];
                                        pos = nl + 1;
                                        let mut count = 0usize;
                                        let mut split_pos = 0usize;
                                        let mut split_eof = line.is_empty();
                                        if max_k > 0 {
                                            split_fields_to(
                                                line,
                                                fs_byte,
                                                max_k,
                                                &mut s_spans,
                                                &mut count,
                                                &mut split_pos,
                                                &mut split_eof,
                                            );
                                        }
                                        for sop in sops {
                                            match *sop {
                                                SimpleEmitOp::Lit(b) => out_buf.extend_from_slice(b),
                                                SimpleEmitOp::Byte(b) => out_buf.push(b),
                                                SimpleEmitOp::Field(k) => {
                                                    let fb = if k == 0 {
                                                        line
                                                    } else if k <= count {
                                                        let (s, e) = s_spans[k - 1];
                                                        &line[s..e]
                                                    } else {
                                                        b""
                                                    };
                                                    out_buf.extend_from_slice(fb);
                                                }
                                                SimpleEmitOp::PlainInt(k, is_u) => {
                                                    let fb = if k == 0 {
                                                        line
                                                    } else if k <= count {
                                                        let (s, e) = s_spans[k - 1];
                                                        &line[s..e]
                                                    } else {
                                                        b""
                                                    };
                                                    emit_fast_plain_int(fb, is_u, &mut out_buf);
                                                }
                                            }
                                        }
                                    }
                                } else if let Some((ref finder, skip_cond)) = block_prefilter {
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
                                        process_line(&block[ls..le], 0, 0, skip_cond, &mut out_buf);
                                        scan = le + 1;
                                    }
                                } else {
                                    let mut pos = 0usize;
                                    for nl in memchr::memchr_iter(b'\n', block) {
                                        total_nr += 1;
                                        cur_fnr += 1;
                                        process_line(&block[pos..nl], total_nr, cur_fnr, false, &mut out_buf);
                                        pos = nl + 1;
                                    }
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
                        cur_fnr += 1;
                        process_line(line, total_nr, cur_fnr, false, &mut out_buf);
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

}
