use super::*;

// ------------------------------------------------------------------ the command

struct Opts {
    raw: bool,
    /// --raw-output0: like -r, NUL-delimited (errors if string contains NUL)
    raw0: bool,
    /// -j / --join-output: like -r, and no newline after each output
    join: bool,
    compact: bool,
    indent: Option<usize>,
    exit_status: bool,
    null_input: bool,
    slurp: bool,
    raw_input: bool,
    sort_keys: bool,
    ascii_output: bool,
    unbuffered: bool,
}

pub fn run(args: Vec<String>, io: &Io, cwd: PathBuf) -> i32 {
    run_with_env(args, io, cwd, None)
}

pub fn run_with_env(args: Vec<String>, io: &Io, cwd: PathBuf, env_override: Option<Vec<(String, String)>>) -> i32 {
    run_core(&args, io, cwd, env_override, None, None)
}

fn is_dev_stdin(p: &str) -> bool {
    matches!(p, "-" | "/dev/stdin" | "/dev/fd/0")
}

#[cfg(test)]
#[test]
fn rule_json_remains_strict() {
    for text in ["NaN", "Infinity", r#""\udc00""#, "01", r#"{"x":0,"x":1}"#] {
        assert!(parse_rule(text).is_err());
    }
}

/// Zero-pipe / zero-thread in-memory `jq` for stdin-only `$(echo/printf ... | jq ...)` pipelines.
/// Returns `None` if files, `--rawfile`, `--slurpfile`, or `ENV` appear (caller falls back to `run`).
pub fn run_in_mem(args: &[String], input: &[u8], io: &Io, cwd: PathBuf) -> Option<(Vec<u8>, i32)> {
    // Reject file arguments, --rawfile/--slurpfile, or ENV references up front so side-effects stay intact.
    let mut filter_seen = false;
    let mut opts_done = false;
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        i += 1;
        if opts_done || !a.starts_with('-') || a == "-" {
            if !filter_seen {
                if a.contains("ENV") {
                    return None;
                }
                filter_seen = true;
            } else if !is_dev_stdin(a) {
                return None;
            }
            continue;
        }
        match a {
            "--" => opts_done = true,
            "--rawfile" | "--slurpfile" | "--args" | "--jsonargs" | "--from-file" | "-f" => return None,
            "--arg" | "--argjson" => {
                if i + 1 >= args.len() {
                    return None;
                }
                i += 2;
            }
            s if !s.starts_with("--") && s[1..].contains('f') => return None,
            _ => {}
        }
    }
    if !filter_seen {
        return None;
    }
    let mut out_bytes = Vec::new();
    let st = run_core(args, io, cwd, None, Some(input), Some(&mut out_bytes));
    Some((out_bytes, st))
}

fn run_core(
    args: &[String],
    io: &Io,
    cwd: PathBuf,
    env_override: Option<Vec<(String, String)>>,
    mem_in: Option<&[u8]>,
    mut mem_out: Option<&mut Vec<u8>>,
) -> i32 {
    let errw = |s: &str| io.write(2, s.as_bytes());
    let mut o = Opts {
        raw: false,
        raw0: false,
        join: false,
        compact: false,
        indent: Some(2),
        exit_status: false,
        null_input: false,
        slurp: false,
        raw_input: false,
        sort_keys: false,
        ascii_output: false,
        unbuffered: false,
    };
    let mut vars: Vec<(String, J)> = vec![];
    let mut named_args = JObj::default();
    let mut pos_args: Vec<J> = vec![];
    let mut filter: Option<String> = None;
    let mut files: Vec<String> = vec![];
    let mut i = 0;
    let mut opts_done = false;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if opts_done || !a.starts_with('-') || a == "-" {
            if filter.is_none() {
                filter = Some(a.clone());
            } else {
                files.push(a.clone());
            }
            continue;
        }
        match a.as_str() {
            "--" => opts_done = true,
            "--args" | "--jsonargs" => {
                let is_json = a == "--jsonargs";
                while i < args.len() {
                    let arg = &args[i];
                    i += 1;
                    if filter.is_none() {
                        filter = Some(arg.clone());
                    } else if is_json {
                        let mut p = Parser::new(arg.as_bytes());
                        match p.value(0).and_then(|v| {
                            p.ws();
                            if p.i < p.s.len() { Err("trailing data".into()) } else { Ok(v) }
                        }) {
                            Ok(v) => pos_args.push(v),
                            Err(_) => {
                                io.err("jq: Invalid JSON text passed to --jsonargs\n");
                                return 2;
                            }
                        }
                    } else {
                        pos_args.push(J::Str(arg.as_str().into()));
                    }
                }
                break;
            }
            "--raw-output" => o.raw = true,
            "--raw-output0" => {
                o.raw = true;
                o.raw0 = true;
                o.join = false;
            }
            "--join-output" => {
                o.raw = true;
                o.join = true;
                o.raw0 = false;
            }
            "--compact-output" => o.compact = true,
            "--exit-status" => o.exit_status = true,
            "--null-input" => o.null_input = true,
            "--slurp" => o.slurp = true,
            "--raw-input" => o.raw_input = true,
            "--sort-keys" => o.sort_keys = true,
            "--ascii-output" => o.ascii_output = true,
            "--monochrome-output" => {}
            "--unbuffered" => o.unbuffered = true,
            "--from-file" => {
                if i >= args.len() {
                    io.err("jq: --from-file takes one parameter\n");
                    return 2;
                }
                let fname = &args[i];
                i += 1;
                let data = if is_dev_stdin(fname) {
                    if let Some(mi) = mem_in {
                        mi.to_vec()
                    } else {
                        let mut d = Vec::new();
                        if let Some(mut h) = io.fds[0].as_deref() {
                            let _ = h.read_to_end(&mut d);
                        }
                        d
                    }
                } else {
                    let p = crate::path::resolve(&cwd, fname);
                    match std::fs::read(&p) {
                        Ok(d) => d,
                        Err(e) => {
                            io.errf(format_args!(
                                "jq: error: Could not open file {}: {}\n",
                                fname,
                                crate::shell::io_err_text(&e)
                            ));
                            return 2;
                        }
                    }
                };
                filter = Some(String::from_utf8_lossy(&data).into_owned());
            }
            "--tab" => o.indent = Some(INDENT_TAB),
            "--indent" => {
                if i >= args.len() {
                    io.err("jq: --indent takes one parameter\n");
                    return 2;
                }
                let raw_n = &args[i];
                i += 1;
                match raw_n.parse::<isize>() {
                    Ok(n) if (0..=7).contains(&n) => o.indent = Some(n as usize),
                    Ok(n) if n < 0 => {
                        io.err("jq: --indent takes a number between -1 and 7\n");
                        return 2;
                    }
                    _ => {
                        io.err("jq: --indent takes a number between -1 and 7\n");
                        return 2;
                    }
                }
            }
            "--rawfile" | "--slurpfile" => {
                if i + 1 >= args.len() {
                    io.errf(format_args!("jq: {} takes two parameters (e.g. {} varname filename)\n", a, a));
                    return 2;
                }
                let name = args[i].clone();
                let fname = &args[i + 1];
                i += 2;
                let data = if matches!(fname.as_str(), "/dev/stdin" | "/dev/fd/0") {
                    let mut d = Vec::new();
                    if let Some(mut h) = io.fds[0].as_deref() {
                        let _ = h.read_to_end(&mut d);
                    }
                    d
                } else {
                    let p = crate::path::resolve(&cwd, fname);
                    match std::fs::read(&p) {
                        Ok(d) => d,
                        Err(e) => {
                            io.errf(format_args!("jq: error: Could not open file {}: {}\n", fname, crate::shell::io_err_text(&e)));
                            return 2;
                        }
                    }
                };
                if a == "--rawfile" {
                    let s = String::from_utf8_lossy(&data);
                    let jv = J::Str(s.as_ref().into());
                    named_args.insert(Rc::from(name.as_str()), jv.clone());
                    vars.push((name, jv));
                } else {
                    let mut parser = Parser::new(&data);
                    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
                        parser.i = 3;
                    }
                    let mut vals = Vec::new();
                    loop {
                        parser.ws();
                        if parser.i >= parser.s.len() {
                            break;
                        }
                        match parser.value(0) {
                            Ok(v) => vals.push(v),
                            Err(e) => {
                                io.errf(format_args!("jq: parse error: {} in --slurpfile {}\n", e, fname));
                                return 2;
                            }
                        }
                    }
                    let jv = J::Arr(Rc::new(vals));
                    named_args.insert(Rc::from(name.as_str()), jv.clone());
                    vars.push((name, jv));
                }
            }
            "--arg" | "--argjson" => {
                if i + 1 >= args.len() {
                    io.errf(format_args!("jq: {} takes two parameters (e.g. {} varname value)\n", a, a));
                    return 2;
                }
                let name = args[i].clone();
                let val = &args[i + 1];
                i += 2;
                let j = if a == "--arg" {
                    J::Str(val.as_str().into())
                } else {
                    let mut p = Parser::new(val.as_bytes());
                    match p.value(0).and_then(|v| {
                        p.ws();
                        if p.i < p.s.len() {
                            Err("trailing data".into())
                        } else {
                            Ok(v)
                        }
                    }) {
                        Ok(v) => v,
                        Err(_) => {
                            io.err("jq: Invalid JSON text passed to --argjson\n");
                            return 2;
                        }
                    }
                };
                named_args.insert(Rc::from(name.as_str()), j.clone());
                vars.push((name, j));
            }
            s if !s.starts_with("--") => {
                for (byte_idx, c) in s[1..].char_indices() {
                    match c {
                        'r' => o.raw = true,
                        'j' => {
                            o.raw = true;
                            o.join = true;
                            o.raw0 = false;
                        }
                        'c' => o.compact = true,
                        'e' => o.exit_status = true,
                        'n' => o.null_input = true,
                        's' => o.slurp = true,
                        'R' => o.raw_input = true,
                        'S' => o.sort_keys = true,
                        'a' => o.ascii_output = true,
                        'M' => {}
                        'f' => {
                            let rest = &s[1 + byte_idx + 1..];
                            let fname = if !rest.is_empty() {
                                rest
                            } else {
                                if i >= args.len() {
                                    io.err("jq: -f takes one parameter\n");
                                    return 2;
                                }
                                let f = args[i].as_str();
                                i += 1;
                                f
                            };
                            let data = if is_dev_stdin(fname) {
                                if let Some(mi) = mem_in {
                                    mi.to_vec()
                                } else {
                                    let mut d = Vec::new();
                                    if let Some(mut h) = io.fds[0].as_deref() {
                                        let _ = h.read_to_end(&mut d);
                                    }
                                    d
                                }
                            } else {
                                let p = crate::path::resolve(&cwd, fname);
                                match std::fs::read(&p) {
                                    Ok(d) => d,
                                    Err(e) => {
                                        io.errf(format_args!(
                                            "jq: error: Could not open file {}: {}\n",
                                            fname,
                                            crate::shell::io_err_text(&e)
                                        ));
                                        return 2;
                                    }
                                }
                            };
                            filter = Some(String::from_utf8_lossy(&data).into_owned());
                            break;
                        }
                        _ => {
                            io.errf(format_args!("jq: error: unsupported option -{}\n", c));
                            return 2;
                        }
                    }
                }
            }
            _ => {
                io.errf(format_args!("jq: error: unsupported option {} (use an external jq by absolute path or place it earlier on PATH)\n", a));
                return 2;
            }
        }
    }
    let Some(filter) = filter else {
        errw("Usage:\tjq [OPTIONS] FILTER [FILES...]\n");
        return 2;
    };
    if ["import ", "include ", "module "].iter().any(|s| filter.trim_start().starts_with(s)) {
        io.err("jq: error: modules require external jq by absolute path or earlier on PATH\n");
        return 3;
    }
    let prog = match compile(&filter) {
        Ok(p) => p,
        Err(e) => {
            if e.starts_with("unsupported") {
                io.errf(format_args!("jq: error: {}\n", e));
            } else {
                io.errf(format_args!("jq: error: {}\njq: 1 compile error\n", e));
            }
            return 3;
        }
    };
    if !vars.iter().any(|(k, _)| k == "ARGS") {
        let mut aobj = JObj::with_capacity(2);
        aobj.insert(Rc::from("positional"), J::Arr(Rc::new(pos_args)));
        aobj.insert(Rc::from("named"), J::Obj(Rc::new(named_args)));
        vars.push(("ARGS".into(), J::Obj(Rc::new(aobj))));
    }
    let env = Env {
        vars,
        env_vars: env_override.map(Rc::new),
        stderr_fd: io.fds[2].clone(),
        inputs: None,
    };
    let mut out = if let Some(mi) = mem_in {
        String::with_capacity(mi.len().clamp(64, 64 * 1024))
    } else {
        String::with_capacity(64 * 1024)
    };
    let is_mem_out = mem_out.is_some();
    // jq 1.7: the exit status is that of the last input (5 if it hit an error); with -e, an input
    // without errors leaves it to the last value printed so far (none: 4, false/null: 1).
    let mut last_err = false;
    let mut open_err = false;
    let mut last: Option<bool> = None; // truthiness of the last output
    let mut broken = false;
    let mut halt_code: Option<i32> = None;
    // Pre-analyze simple streaming filter shapes for zero-allocation NDJSON execution:
    // 1. Single field `.field` (direct-by-ref lookup + dump)
    // 2. `[select(pred) |] {k1: leaf1, ...}` with distinct static keys (direct-to-out dump)
    // 3. Chain of simple single-field updates (`.val += 1 | .cat = "x"`) mutated in-place on owned JObj
    enum FastProg<'a> {
        None,
        Identity,
        ToEntries,
        ToEntriesInterp(Vec<ToEntriesPart<'a>>),
        MapValuesNum(&'static str, f64, bool),
        Field(&'a str, bool),
        FieldPath(Vec<&'a str>, bool),
        FieldIter(&'a str, bool, bool),
        FieldJoin(&'a str, bool, &'a str),
        FieldMapScalar(&'a str, bool, MapScalarOp),
        FieldLen(&'a str, bool),
        TopKeys { sorted: bool },
        TopLen,
        SelectOnly(&'a F),
        DelFields(Option<&'a F>, Vec<&'a [u8]>),
        SelectField(&'a F, &'a str, bool),
        StrInterp(Option<&'a F>, Vec<FastInterpPart<'a>>),
        RowFmt(Option<&'a F>, Vec<&'a str>, bool), // (select_pred, field_keys, is_csv)
        ObjProj(Option<&'a F>, Vec<(&'a str, FastObjVal<'a>)>),
        ArrProj {
            pred: Option<&'a F>,
            keys: Vec<&'a [u8]>,
            len_only: Vec<bool>,
            ops: Vec<ArrProjOp>,
            lits: Vec<&'a J>,
        },
        UpdateChain(Option<&'a F>, Vec<FastUpdateStep<'a>>),
    }
    fn try_nested_field_path<'a>(f: &'a F) -> Option<(Vec<&'a str>, bool)> {
        let mut rev: Vec<&'a str> = Vec::new();
        let mut cur = f;
        let mut any_opt = false;
        let mut all_opt = true;
        while let F::Index(t, k, opt) = cur {
            let F::Lit(J::Str(ks)) = &**k else { return None };
            if rev.len() >= 8 {
                return None;
            }
            any_opt |= *opt;
            all_opt &= *opt;
            rev.push(ks.as_ref());
            cur = t;
        }
        if !matches!(cur, F::Identity) || rev.len() < 2 {
            return None;
        }
        if any_opt != all_opt {
            return None;
        }
        rev.reverse();
        Some((rev, all_opt))
    }
    fn try_simple_arr_proj<'a>(f: &'a F) -> Option<(Vec<&'a [u8]>, Vec<bool>, Vec<ArrProjOp>, Vec<&'a J>)> {
        let F::Collect(Some(inner)) = f else { return None };
        let mut keys: Vec<&'a [u8]> = Vec::new();
        let mut len_only: Vec<bool> = Vec::new();
        let mut ops: Vec<ArrProjOp> = Vec::new();
        let mut lits: Vec<&'a J> = Vec::new();
        let mut has_len_or_multi = false;
        fn push_key<'a>(
            k: &'a [u8],
            is_len: bool,
            keys: &mut Vec<&'a [u8]>,
            len_only: &mut Vec<bool>,
        ) -> Option<usize> {
            if let Some(pos) = keys.iter().position(|&x| x == k) {
                if !is_len {
                    len_only[pos] = false;
                }
                return Some(pos);
            }
            if keys.len() >= 16 {
                return None;
            }
            let pos = keys.len();
            keys.push(k);
            len_only.push(is_len);
            Some(pos)
        }
        fn collect_arr_ops<'a>(
            e: &'a F,
            keys: &mut Vec<&'a [u8]>,
            len_only: &mut Vec<bool>,
            ops: &mut Vec<ArrProjOp>,
            lits: &mut Vec<&'a J>,
            has_len: &mut bool,
        ) -> bool {
            match e {
                F::Comma(items) => items.iter().all(|it| collect_arr_ops(it, keys, len_only, ops, lits, has_len)),
                F::Lit(j) => {
                    if ops.len() >= 16 { return false; }
                    let li = lits.len();
                    lits.push(j);
                    ops.push(ArrProjOp::Lit(li));
                    true
                }
                F::Index(t, k, false) if matches!(**t, F::Identity) => {
                    if ops.len() >= 16 { return false; }
                    let F::Lit(J::Str(ks)) = &**k else { return false };
                    let Some(ki) = push_key(ks.as_bytes(), false, keys, len_only) else { return false };
                    ops.push(ArrProjOp::Field(ki));
                    true
                }
                F::Pipe(a, b) if matches!(&**b, F::Call("length", args) if args.is_empty()) => {
                    if ops.len() >= 16 { return false; }
                    let F::Index(t, k, false) = &**a else { return false };
                    if !matches!(**t, F::Identity) { return false; }
                    let F::Lit(J::Str(ks)) = &**k else { return false };
                    let Some(ki) = push_key(ks.as_bytes(), true, keys, len_only) else { return false };
                    *has_len = true;
                    ops.push(ArrProjOp::FieldLen(ki));
                    true
                }
                _ => false,
            }
        }
        if !collect_arr_ops(inner, &mut keys, &mut len_only, &mut ops, &mut lits, &mut has_len_or_multi) {
            return None;
        }
        if ops.is_empty() || keys.is_empty() {
            return None;
        }
        if !has_len_or_multi && ops.len() < 2 {
            return None;
        }
        Some((keys, len_only, ops, lits))
    }
    fn try_simple_row_fmt<'a>(f: &'a F) -> Option<(Vec<&'a str>, bool)> {
        let F::Pipe(a, b) = f else { return None };
        let is_csv = match **b {
            F::Format("csv") => true,
            F::Format("tsv") => false,
            _ => return None,
        };
        let F::Collect(Some(inner)) = &**a else { return None };
        fn push_fields<'a>(e: &'a F, out: &mut Vec<&'a str>) -> bool {
            match e {
                F::Comma(items) => items.iter().all(|it| push_fields(it, out)),
                F::Index(t, k, false) if matches!(**t, F::Identity) => {
                    if let F::Lit(J::Str(ks)) = &**k {
                        if out.len() >= 16 {
                            return false;
                        }
                        out.push(ks.as_ref());
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        }
        let mut fields = Vec::new();
        if push_fields(inner, &mut fields) && !fields.is_empty() {
            Some((fields, is_csv))
        } else {
            None
        }
    }
    fn collect_del_fields<'a>(f: &'a F, out: &mut Vec<&'a [u8]>) -> bool {
        match f {
            F::Index(t, k, false) if matches!(**t, F::Identity) => {
                if let F::Lit(J::Str(ks)) = &**k {
                    let kb = ks.as_bytes();
                    if !out.contains(&kb) {
                        out.push(kb);
                    }
                    true
                } else {
                    false
                }
            }
            F::Comma(items) if !items.is_empty() => items.iter().all(|x| collect_del_fields(x, out)),
            _ => false,
        }
    }
    fn collect_root_fields(f: &F, keys: &mut Vec<Rc<str>>) -> bool {
        fn push_k(k: &Rc<str>, keys: &mut Vec<Rc<str>>) -> bool {
            if !keys.iter().any(|p| p.as_ref() == k.as_ref()) {
                if keys.len() >= 16 {
                    return false;
                }
                keys.push(Rc::clone(k));
            }
            true
        }
        match f {
            F::Lit(_) | F::Var(_) => true,
            F::Index(t, k, _) => {
                if matches!(**t, F::Identity) {
                    if let F::Lit(J::Str(ks)) = &**k {
                        push_k(ks, keys)
                    } else {
                        false
                    }
                } else {
                    collect_root_fields(t, keys) && collect_root_fields(k, keys)
                }
            }
            F::Slice(t, a, b, _) => {
                collect_root_fields(t, keys)
                    && a.as_ref().map_or(true, |x| collect_root_fields(x, keys))
                    && b.as_ref().map_or(true, |x| collect_root_fields(x, keys))
            }
            F::Iterate(t, _) => collect_root_fields(t, keys),
            F::Try(a) | F::Neg(a) => collect_root_fields(a, keys),
            F::TryCatch(a, b) => collect_root_fields(a, keys) && b.as_deref().map_or(true, |h| collect_root_fields(h, keys)),
            F::Collect(opt) => opt.as_ref().map_or(true, |x| collect_root_fields(x, keys)),
            F::If(c, t, e) => {
                collect_root_fields(c, keys)
                    && collect_root_fields(t, keys)
                    && collect_root_fields(e, keys)
            }
            F::Bind(b) => collect_root_fields(&b.0, keys) && collect_root_fields(&b.2, keys),
            F::StrInterp(parts) => parts.iter().all(|p| match p {
                StrPart::Lit(_) => true,
                StrPart::Expr(e) => collect_root_fields(e, keys),
            }),
            F::Comma(items) => items.iter().all(|x| collect_root_fields(x, keys)),
            F::Bin(_, a, b) | F::And(a, b) | F::Or(a, b) | F::Alt(a, b) => {
                collect_root_fields(a, keys) && collect_root_fields(b, keys)
            }
            F::Object(pairs) => pairs
                .iter()
                .all(|(k, v)| collect_root_fields(k, keys) && collect_root_fields(v, keys)),
            F::Call("empty", args) if args.is_empty() => true,
            F::Call("has", args) if args.len() == 1 => {
                if let F::Lit(J::Str(ks)) = &args[0] {
                    push_k(ks, keys)
                } else {
                    false
                }
            }
            F::Call("with_entries", args) if args.len() == 1 => {
                if let F::Call("select", sargs) = &args[0] {
                    sargs.len() == 1 && extract_entry_key_allowlist(&sargs[0], keys)
                } else {
                    false
                }
            }
            F::Pipe(a, b) => {
                if matches!(&**a, F::Call("to_entries", ta) if ta.is_empty()) {
                    if let F::Pipe(m, fe) = &**b {
                        if matches!(&**fe, F::Call("from_entries", fa) if fa.is_empty()) {
                            if let F::Call("map", margs) = &**m {
                                if margs.len() == 1 {
                                    if let F::Call("select", sargs) = &margs[0] {
                                        if sargs.len() == 1 {
                                            return extract_entry_key_allowlist(&sargs[0], keys);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    false
                } else if let F::Call("select", args) = &**a {
                    args.len() == 1
                        && collect_root_fields(&args[0], keys)
                        && collect_root_fields(b, keys)
                } else {
                    collect_root_fields(a, keys)
                }
            }
            _ => false,
        }
    }
    fn try_simple_interp<'a>(f: &'a F) -> Option<Vec<FastInterpPart<'a>>> {
        let F::StrInterp(parts) = f else { return None };
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            match p {
                StrPart::Lit(s) => out.push(FastInterpPart::Lit(s.as_ref())),
                StrPart::Expr(F::Index(t, k, false)) if matches!(**t, F::Identity) => {
                    if let F::Lit(J::Str(ks)) = &**k {
                        out.push(FastInterpPart::Field(ks.as_ref()));
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        Some(out)
    }
    fn as_top_field<'a>(f: &'a F) -> Option<&'a str> {
        let F::Index(t, k, false) = f else { return None };
        if !matches!(**t, F::Identity) {
            return None;
        }
        match &**k {
            F::Lit(J::Str(ks)) => Some(ks.as_ref()),
            _ => None,
        }
    }
    fn as_const_i64(f: &F) -> Option<i64> {
        match f {
            F::Lit(J::Num(n, _))
                if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 =>
            {
                Some(*n as i64)
            }
            F::Neg(inner) => match &**inner {
                F::Lit(J::Num(n, _))
                    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 =>
                {
                    Some(-(*n as i64))
                }
                _ => None,
            },
            _ => None,
        }
    }
    fn as_finite_num(f: &F) -> Option<f64> {
        match f {
            F::Lit(J::Num(n, _)) if n.is_finite() => Some(*n),
            F::Neg(inner) => match &**inner {
                F::Lit(J::Num(n, _)) if n.is_finite() => Some(-*n),
                _ => None,
            },
            _ => None,
        }
    }
    fn parse_fast_field_expr<'a>(f: &'a F) -> Option<FastUpdateRhs<'a>> {
        match f {
            F::Lit(j) => Some(FastUpdateRhs::Lit(j)),
            F::Index(t, k, false) => {
                if matches!(**t, F::Identity) {
                    if let F::Lit(J::Str(ks)) = &**k {
                        return Some(FastUpdateRhs::Field(ks.as_ref()));
                    }
                    return None;
                }
                let fk = as_top_field(t)?;
                let idx = as_const_i64(k)?;
                Some(FastUpdateRhs::FieldArrIdx(fk, idx))
            }
            F::Pipe(a, b) if matches!(&**b, F::Call("length", args) if args.is_empty()) => {
                let fk = as_top_field(a)?;
                Some(FastUpdateRhs::FieldLen(fk))
            }
            F::Bin(op @ ("+" | "-" | "*" | "/"), a, b) => {
                if let Some(fk) = as_top_field(a) {
                    let n = as_finite_num(b)?;
                    return Some(FastUpdateRhs::FieldArith(fk, op, n, false));
                }
                if let Some(fk) = as_top_field(b) {
                    let n = as_finite_num(a)?;
                    return Some(FastUpdateRhs::FieldArith(fk, op, n, true));
                }
                None
            }
            _ => None,
        }
    }
    fn collect_fast_updates<'a>(f: &'a F, out: &mut Vec<FastUpdateStep<'a>>) -> bool {
        match f {
            F::Pipe(a, b) => collect_fast_updates(a, out) && collect_fast_updates(b, out),
            F::Update("|=", lhs, rhs) => {
                let F::Index(t, k, false) = &**lhs else { return false };
                if !matches!(**t, F::Identity) {
                    return false;
                }
                let F::Lit(J::Str(key)) = &**k else { return false };
                if let F::Call("map", margs) = &**rhs {
                    if margs.len() == 1 {
                        let mop = match &margs[0] {
                            F::Call("ascii_upcase", a) if a.is_empty() => MapScalarOp::AsciiUpcase,
                            F::Call("ascii_downcase", a) if a.is_empty() => MapScalarOp::AsciiDowncase,
                            F::Call("tostring", a) if a.is_empty() => MapScalarOp::ToString,
                            F::Call("tonumber", a) if a.is_empty() => MapScalarOp::ToNumber,
                            F::Call("length", a) if a.is_empty() => MapScalarOp::Length,
                            _ => return false,
                        };
                        out.push(FastUpdateStep { op: "|=", key, rhs: FastUpdateRhs::ArrMap(mop) });
                        return true;
                    }
                    return false;
                }
                let sop = match &**rhs {
                    F::Call("ascii_upcase", a) if a.is_empty() => StrUpdateOp::AsciiUpcase,
                    F::Call("ascii_downcase", a) if a.is_empty() => StrUpdateOp::AsciiDowncase,
                    F::Call("trim", a) if a.is_empty() => StrUpdateOp::Trim(0),
                    F::Call("ltrim", a) if a.is_empty() => StrUpdateOp::Trim(1),
                    F::Call("rtrim", a) if a.is_empty() => StrUpdateOp::Trim(2),
                    F::Call("ltrimstr", a) if a.len() == 1 => match &a[0] {
                        F::Lit(J::Str(p)) => StrUpdateOp::LTrimStr(p.as_ref()),
                        _ => return false,
                    },
                    F::Call("rtrimstr", a) if a.len() == 1 => match &a[0] {
                        F::Lit(J::Str(p)) => StrUpdateOp::RTrimStr(p.as_ref()),
                        _ => return false,
                    },
                    F::Call(cn @ ("sub" | "gsub"), a) if a.len() == 2 || a.len() == 3 => {
                        let (F::Lit(J::Str(pat)), F::Lit(J::Str(repl))) = (&a[0], &a[1]) else {
                            return false;
                        };
                        let flags = match a.get(2) {
                            None | Some(F::Lit(J::Null)) => "",
                            Some(F::Lit(J::Str(fl))) => fl.as_ref(),
                            _ => return false,
                        };
                        let plain_lit = flags.is_empty()
                            && !pat.is_empty()
                            && !pat.as_bytes().iter().any(|&b| {
                                matches!(
                                    b,
                                    b'.' | b'^' | b'$' | b'*' | b'+' | b'?' | b'(' | b')'
                                        | b'[' | b']' | b'{' | b'}' | b'|' | b'\\'
                                )
                            });
                        StrUpdateOp::SubLit {
                            pat: pat.as_ref(),
                            flags,
                            repl: repl.as_ref(),
                            global: *cn == "gsub",
                            plain_lit,
                        }
                    }
                    _ => return false,
                };
                out.push(FastUpdateStep { op: "|=", key, rhs: FastUpdateRhs::StrTransform(sop) });
                true
            }
            F::Update(op, lhs, rhs) if *op != "|=" => {
                let F::Index(t, k, false) = &**lhs else { return false };
                if !matches!(**t, F::Identity) {
                    return false;
                }
                let F::Lit(J::Str(key)) = &**k else { return false };
                let Some(r) = parse_fast_field_expr(rhs) else { return false };
                out.push(FastUpdateStep { op: *op, key, rhs: r });
                true
            }
            F::Bin("+", lhs, rhs) if matches!(**lhs, F::Identity) => {
                let F::Object(pairs) = &**rhs else { return false };
                if pairs.is_empty() {
                    return false;
                }
                let mut seen_keys: Vec<&str> = Vec::with_capacity(pairs.len());
                let mut steps: Vec<FastUpdateStep<'a>> = Vec::with_capacity(pairs.len());
                for (kf, vf) in pairs {
                    let F::Lit(J::Str(key)) = kf else { return false };
                    if seen_keys.contains(&key.as_ref()) {
                        return false;
                    }
                    let Some(r) = parse_fast_field_expr(vf) else { return false };
                    let ref_k = match r {
                        FastUpdateRhs::Field(rk)
                        | FastUpdateRhs::FieldLen(rk)
                        | FastUpdateRhs::FieldArrIdx(rk, _)
                        | FastUpdateRhs::FieldArith(rk, ..) => Some(rk),
                        FastUpdateRhs::Lit(_) | FastUpdateRhs::StrTransform(_) | FastUpdateRhs::ArrMap(_) => None,
                    };
                    if let Some(rk) = ref_k {
                        if seen_keys.contains(&rk) {
                            return false;
                        }
                    }
                    seen_keys.push(key.as_ref());
                    steps.push(FastUpdateStep { op: "=", key, rhs: r });
                }
                out.extend(steps);
                true
            }
            _ => false,
        }
    }
    fn try_simple_obj_proj<'a>(f: &'a F) -> Option<Vec<(&'a str, FastObjVal<'a>)>> {
        let F::Object(items) = f else { return None };
        let mut fields: Vec<(&'a str, FastObjVal<'a>)> = Vec::with_capacity(items.len());
        for (kf, vf) in items {
            let F::Lit(J::Str(ks)) = kf else { return None };
            if fields.iter().any(|(prev, _)| *prev == &**ks) {
                return None;
            }
            let val = match vf {
                F::Identity => FastObjVal::Identity,
                _ => match parse_fast_field_expr(vf)? {
                    FastUpdateRhs::Lit(j) => FastObjVal::Lit(j),
                    FastUpdateRhs::Field(fk) => FastObjVal::Field(fk),
                    FastUpdateRhs::FieldLen(fk) => FastObjVal::FieldLen(fk),
                    FastUpdateRhs::FieldArrIdx(fk, idx) => FastObjVal::FieldArrIdx(fk, idx),
                    FastUpdateRhs::FieldArith(fk, op, n, lhs_is_lit) => {
                        FastObjVal::FieldArith(fk, op, n, lhs_is_lit)
                    }
                    FastUpdateRhs::StrTransform(_) | FastUpdateRhs::ArrMap(_) => return None,
                },
            };
            fields.push((ks, val));
        }
        Some(fields)
    }
    fn try_field_map_scalar<'a>(f: &'a F) -> Option<(&'a str, bool, MapScalarOp)> {
        let F::Pipe(a, b) = f else { return None };
        let F::Index(t, k, opt) = &**a else { return None };
        if !matches!(**t, F::Identity) {
            return None;
        }
        let F::Lit(J::Str(ks)) = &**k else { return None };
        let F::Call("map", margs) = &**b else { return None };
        if margs.len() != 1 {
            return None;
        }
        let op = match &margs[0] {
            F::Call("ascii_upcase", a) if a.is_empty() => MapScalarOp::AsciiUpcase,
            F::Call("ascii_downcase", a) if a.is_empty() => MapScalarOp::AsciiDowncase,
            F::Call("tostring", a) if a.is_empty() => MapScalarOp::ToString,
            F::Call("tonumber", a) if a.is_empty() => MapScalarOp::ToNumber,
            F::Call("length", a) if a.is_empty() => MapScalarOp::Length,
            _ => return None,
        };
        Some((ks.as_ref(), *opt, op))
    }
    fn try_field_len<'a>(f: &'a F) -> Option<(&'a str, bool)> {
        let F::Pipe(a, b) = f else { return None };
        if !matches!(&**b, F::Call("length", args) if args.is_empty()) {
            return None;
        }
        let F::Index(t, k, opt) = &**a else { return None };
        if !matches!(**t, F::Identity) {
            return None;
        }
        let F::Lit(J::Str(ks)) = &**k else { return None };
        Some((ks.as_ref(), *opt))
    }
    fn try_to_entries_interp<'a>(f: &'a F) -> Option<Vec<ToEntriesPart<'a>>> {
        let F::Pipe(a, b) = f else { return None };
        let F::Iterate(inner, false) = &**a else { return None };
        if !matches!(&**inner, F::Call("to_entries", args) if args.is_empty()) {
            return None;
        }
        let F::StrInterp(parts) = &**b else { return None };
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            match p {
                StrPart::Lit(s) => {
                    if !s.is_empty() {
                        out.push(ToEntriesPart::Lit(s.as_ref()));
                    }
                }
                StrPart::Expr(e) => {
                    let F::Index(base, kf, false) = e else { return None };
                    if !matches!(**base, F::Identity) {
                        return None;
                    }
                    match &**kf {
                        F::Lit(J::Str(ks)) if ks.as_ref() == "key" => out.push(ToEntriesPart::Key),
                        F::Lit(J::Str(ks)) if ks.as_ref() == "value" => out.push(ToEntriesPart::Val),
                        _ => return None,
                    }
                }
            }
        }
        Some(out)
    }
    fn try_field_join<'a>(f: &'a F) -> Option<(&'a str, bool, &'a str)> {
        let F::Pipe(a, b) = f else { return None };
        let F::Call("join", jargs) = &**b else { return None };
        if jargs.len() != 1 {
            return None;
        }
        let F::Lit(J::Str(sep)) = &jargs[0] else { return None };
        let F::Index(t, k, opt) = &**a else { return None };
        if !matches!(**t, F::Identity) {
            return None;
        }
        let F::Lit(J::Str(ks)) = &**k else { return None };
        Some((ks.as_ref(), *opt, sep.as_ref()))
    }
    fn flatten_pipes<'a>(f: &'a F, out: &mut Vec<&'a F>) {
        if let F::Pipe(a, b) = f {
            flatten_pipes(a, out);
            flatten_pipes(b, out);
        } else {
            out.push(f);
        }
    }
    enum RawSplitVal<'a> {
        Field(i64),
        FieldToNum(i64),
        Lit(&'a J),
    }
    enum RawSplitBody<'a> {
        Obj(Vec<(String, RawSplitVal<'a>)>),
        RowFmt { cols: Vec<RawSplitVal<'a>>, is_csv: bool },
    }
    struct RawSplitPlan<'a> {
        sep: &'a str,
        pred: Option<(i64, &'a str, bool)>,
        body: RawSplitBody<'a>,
        max_pos: usize,
        needs_all: bool,
    }
    fn parse_split_idx(f: &F) -> Option<i64> {
        let F::Index(base, idx_e, _) = f else { return None };
        if !matches!(**base, F::Identity) {
            return None;
        }
        as_const_i64(idx_e)
    }
    fn parse_split_sep<'a>(f: &'a F) -> Option<&'a str> {
        let F::Call("split", sargs) = f else { return None };
        if sargs.len() != 1 {
            return None;
        }
        match &sargs[0] {
            F::Lit(J::Str(sep)) if !sep.is_empty() => Some(sep.as_ref()),
            _ => None,
        }
    }
    fn parse_split_pred<'a>(f: &'a F) -> Option<(i64, &'a str, bool)> {
        let F::Call("select", sargs) = f else { return None };
        if sargs.len() != 1 {
            return None;
        }
        let F::Bin(op @ ("==" | "!="), x, y) = &sargs[0] else { return None };
        let negate = *op == "!=";
        if let Some(idx) = parse_split_idx(x) {
            if let F::Lit(J::Str(lit)) = &**y {
                return Some((idx, lit.as_ref(), negate));
            }
        }
        if let Some(idx) = parse_split_idx(y) {
            if let F::Lit(J::Str(lit)) = &**x {
                return Some((idx, lit.as_ref(), negate));
            }
        }
        None
    }
    fn parse_split_val<'a>(
        vf: &'a F,
        allow_nonscalar_lit: bool,
        max_pos: &mut usize,
        needs_all: &mut bool,
    ) -> Option<RawSplitVal<'a>> {
        if let Some(idx) = parse_split_idx(vf) {
            if idx < 0 {
                *needs_all = true;
            } else if (idx as usize) > *max_pos {
                *max_pos = idx as usize;
            }
            Some(RawSplitVal::Field(idx))
        } else if let F::Pipe(lhs, rhs) = vf {
            if matches!(&**rhs, F::Call("tonumber", args) if args.is_empty()) {
                let idx = parse_split_idx(lhs)?;
                if idx < 0 {
                    *needs_all = true;
                } else if (idx as usize) > *max_pos {
                    *max_pos = idx as usize;
                }
                Some(RawSplitVal::FieldToNum(idx))
            } else {
                None
            }
        } else if let F::Lit(j) = vf {
            if allow_nonscalar_lit || !matches!(j, J::Arr(_) | J::Obj(_)) {
                Some(RawSplitVal::Lit(j))
            } else {
                None
            }
        } else {
            None
        }
    }
    fn collect_split_row_cols<'a>(
        e: &'a F,
        cols: &mut Vec<RawSplitVal<'a>>,
        max_pos: &mut usize,
        needs_all: &mut bool,
    ) -> bool {
        match e {
            F::Comma(items) => items.iter().all(|it| collect_split_row_cols(it, cols, max_pos, needs_all)),
            other => {
                if cols.len() >= 16 {
                    return false;
                }
                let Some(rv) = parse_split_val(other, false, max_pos, needs_all) else {
                    return false;
                };
                cols.push(rv);
                true
            }
        }
    }
    let raw_split_plan: Option<RawSplitPlan<'_>> =
        if o.raw_input && !o.slurp && !o.null_input && !o.raw0 && !o.ascii_output {
            let mut stages = Vec::with_capacity(4);
            flatten_pipes(&prog, &mut stages);
            if stages.len() >= 2 {
                if let Some(sep) = parse_split_sep(stages[0]) {
                    let (pred, rest) = if stages.len() >= 3 {
                        if let Some(p) = parse_split_pred(stages[1]) {
                            (Some(p), &stages[2..])
                        } else {
                            (None, &stages[1..])
                        }
                    } else {
                        (None, &stages[1..])
                    };
                    let mut max_pos = 0usize;
                    let mut needs_all = false;
                    if let Some((pidx, _, _)) = pred {
                        if pidx < 0 {
                            needs_all = true;
                        } else if (pidx as usize) > max_pos {
                            max_pos = pidx as usize;
                        }
                    }
                    match rest {
                        [F::Object(pairs)] if o.compact && !o.sort_keys => {
                            let mut fields = Vec::with_capacity(pairs.len());
                            let mut seen_ks: Vec<&str> = Vec::with_capacity(pairs.len());
                            let mut ok = true;
                            for (pi, (kf, vf)) in pairs.iter().enumerate() {
                                let F::Lit(J::Str(ks)) = kf else { ok = false; break };
                                if seen_ks.contains(&ks.as_ref()) {
                                    ok = false;
                                    break;
                                }
                                seen_ks.push(ks.as_ref());
                                let mut kprefix = String::with_capacity(ks.len() + 4);
                                kprefix.push(if pi == 0 { '{' } else { ',' });
                                put_str(&mut kprefix, ks);
                                kprefix.push(':');
                                let Some(rval) = parse_split_val(vf, true, &mut max_pos, &mut needs_all) else {
                                    ok = false;
                                    break;
                                };
                                fields.push((kprefix, rval));
                            }
                            if ok && !fields.is_empty() && (needs_all || max_pos < 16) {
                                Some(RawSplitPlan {
                                    sep,
                                    pred,
                                    body: RawSplitBody::Obj(fields),
                                    max_pos,
                                    needs_all,
                                })
                            } else {
                                None
                            }
                        }
                        [F::Collect(Some(inner)), F::Format(fm @ ("csv" | "tsv"))] if o.raw => {
                            let mut cols = Vec::with_capacity(8);
                            if collect_split_row_cols(inner, &mut cols, &mut max_pos, &mut needs_all)
                                && !cols.is_empty()
                                && (needs_all || max_pos < 16)
                            {
                                Some(RawSplitPlan {
                                    sep,
                                    pred,
                                    body: RawSplitBody::RowFmt { cols, is_csv: *fm == "csv" },
                                    max_pos,
                                    needs_all,
                                })
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
    let fast_prog: FastProg<'_> = if o.raw0 || o.ascii_output {
        FastProg::None
    } else if matches!(prog, F::Identity) {
        FastProg::Identity
    } else if matches!(prog, F::Call("to_entries", ref args) if args.is_empty()) {
        FastProg::ToEntries
    } else if let Some(te_parts) = try_to_entries_interp(&prog) {
        FastProg::ToEntriesInterp(te_parts)
    } else if let F::Call("map_values", ref args) = prog {
        if args.len() == 1 {
            if let Some((op, k, lhs_is_lit)) = try_simple_num_binop(&args[0]) {
                FastProg::MapValuesNum(op, k, lhs_is_lit)
            } else {
                FastProg::None
            }
        } else {
            FastProg::None
        }
    } else if matches!(prog, F::Call("keys", ref args) if args.is_empty()) {
        FastProg::TopKeys { sorted: true }
    } else if matches!(prog, F::Call("keys_unsorted", ref args) if args.is_empty()) {
        FastProg::TopKeys { sorted: false }
    } else if matches!(prog, F::Call("length", ref args) if args.is_empty()) {
        FastProg::TopLen
    } else if let Some((ks, opt, op)) = try_field_map_scalar(&prog) {
        FastProg::FieldMapScalar(ks, opt, op)
    } else if let Some((ks, opt)) = try_field_len(&prog) {
        FastProg::FieldLen(ks, opt)
    } else if let Some((ks, opt, sep)) = try_field_join(&prog) {
        FastProg::FieldJoin(ks, opt, sep)
    } else if let F::Call("select", ref args) = prog {
        if args.len() == 1 {
            FastProg::SelectOnly(&args[0])
        } else {
            FastProg::None
        }
    } else if let F::Call("del", ref args) = prog {
        let mut dks = Vec::new();
        if args.len() == 1 && collect_del_fields(&args[0], &mut dks) && !dks.is_empty() {
            FastProg::DelFields(None, dks)
        } else {
            FastProg::None
        }
    } else if let F::Iterate(ref inner, iter_opt) = prog {
        if let F::Index(ref t, ref k, idx_opt) = **inner {
            if matches!(**t, F::Identity) {
                if let F::Lit(J::Str(ref ks)) = **k {
                    FastProg::FieldIter(ks, idx_opt, iter_opt)
                } else {
                    FastProg::None
                }
            } else {
                FastProg::None
            }
        } else {
            FastProg::None
        }
    } else if let F::Index(ref t, ref k, opt) = prog {
        if matches!(**t, F::Identity) {
            if let F::Lit(J::Str(ref ks)) = **k {
                FastProg::Field(ks, opt)
            } else {
                FastProg::None
            }
        } else if let Some((path, popt)) = try_nested_field_path(&prog) {
            FastProg::FieldPath(path, popt)
        } else {
            FastProg::None
        }
    } else if let Some((keys, len_only, ops, lits)) = try_simple_arr_proj(&prog) {
        FastProg::ArrProj { pred: None, keys, len_only, ops, lits }
    } else if let Some(iparts) = try_simple_interp(&prog) {
        FastProg::StrInterp(None, iparts)
    } else if let Some((rfields, is_csv)) = try_simple_row_fmt(&prog) {
        FastProg::RowFmt(None, rfields, is_csv)
    } else if !o.sort_keys {
        let mut upds = Vec::new();
        if collect_fast_updates(&prog, &mut upds) && !upds.is_empty() {
            FastProg::UpdateChain(None, upds)
        } else if let Some(fields) = try_simple_obj_proj(&prog) {
            FastProg::ObjProj(None, fields)
        } else if let F::Pipe(ref a, ref b) = prog {
            if let F::Call("select", ref args) = **a {
                if args.len() == 1 {
                    let mut sel_upds = Vec::new();
                    let mut sel_dks = Vec::new();
                    if let Some(fields) = try_simple_obj_proj(b) {
                        FastProg::ObjProj(Some(&args[0]), fields)
                    } else if let Some((keys, len_only, ops, lits)) = try_simple_arr_proj(b) {
                        FastProg::ArrProj { pred: Some(&args[0]), keys, len_only, ops, lits }
                    } else if let F::Index(ref t, ref k, opt) = **b {
                        if matches!(**t, F::Identity) {
                            if let F::Lit(J::Str(ref ks)) = **k {
                                FastProg::SelectField(&args[0], ks, opt)
                            } else {
                                FastProg::None
                            }
                        } else {
                            FastProg::None
                        }
                    } else if let Some(iparts) = try_simple_interp(b) {
                        FastProg::StrInterp(Some(&args[0]), iparts)
                    } else if let Some((rfields, is_csv)) = try_simple_row_fmt(b) {
                        FastProg::RowFmt(Some(&args[0]), rfields, is_csv)
                    } else if collect_fast_updates(b, &mut sel_upds) && !sel_upds.is_empty() {
                        FastProg::UpdateChain(Some(&args[0]), sel_upds)
                    } else if matches!(&**b, F::Call("del", dargs) if dargs.len() == 1 && collect_del_fields(&dargs[0], &mut sel_dks) && !sel_dks.is_empty()) {
                        FastProg::DelFields(Some(&args[0]), sel_dks)
                    } else {
                        FastProg::None
                    }
                } else {
                    FastProg::None
                }
            } else {
                FastProg::None
            }
        } else {
            FastProg::None
        }
    } else {
        let mut upds = Vec::new();
        if collect_fast_updates(&prog, &mut upds) && !upds.is_empty() {
            FastProg::UpdateChain(None, upds)
        } else if let F::Pipe(ref a, ref b) = prog {
            if let F::Call("select", ref args) = **a {
                if args.len() == 1 {
                    let mut sel_upds = Vec::new();
                    if let Some((keys, len_only, ops, lits)) = try_simple_arr_proj(b) {
                        FastProg::ArrProj { pred: Some(&args[0]), keys, len_only, ops, lits }
                    } else if let F::Index(ref t, ref k, opt) = **b {
                        if matches!(**t, F::Identity) {
                            if let F::Lit(J::Str(ref ks)) = **k {
                                FastProg::SelectField(&args[0], ks, opt)
                            } else {
                                FastProg::None
                            }
                        } else {
                            FastProg::None
                        }
                    } else if let Some(iparts) = try_simple_interp(b) {
                        FastProg::StrInterp(Some(&args[0]), iparts)
                    } else if let Some((rfields, is_csv)) = try_simple_row_fmt(b) {
                        FastProg::RowFmt(Some(&args[0]), rfields, is_csv)
                    } else if collect_fast_updates(b, &mut sel_upds) && !sel_upds.is_empty() {
                        FastProg::UpdateChain(Some(&args[0]), sel_upds)
                    } else {
                        FastProg::None
                    }
                } else {
                    FastProg::None
                }
            } else {
                FastProg::None
            }
        } else {
            FastProg::None
        }
    };
    fn extract_fast_eq_pred<'a>(pred: &'a F) -> Option<FastRawPred<'a>> {
        fn len_cmp_code(op: &str) -> Option<(u8, u8)> {
            match op {
                "<" => Some((0, 2)),
                "<=" => Some((1, 3)),
                ">" => Some((2, 0)),
                ">=" => Some((3, 1)),
                "==" => Some((4, 4)),
                "!=" => Some((5, 5)),
                _ => None,
            }
        }
        fn extract_atom<'a>(p: &'a F) -> Option<FastRawAtom<'a>> {
            match p {
                F::Index(t, k, false) if matches!(**t, F::Identity) => {
                    if let F::Lit(J::Str(ks)) = &**k {
                        return Some(FastRawAtom { key: ks.as_bytes(), op: FastAtomOp::Truthy(false) });
                    }
                    None
                }
                F::Pipe(a, b) => {
                    if let F::Index(t, k, false) = &**a {
                        if matches!(**t, F::Identity) {
                            if let F::Lit(J::Str(ks)) = &**k {
                                match &**b {
                                    F::Call("not", args) if args.is_empty() => {
                                        return Some(FastRawAtom { key: ks.as_bytes(), op: FastAtomOp::Truthy(true) });
                                    }
                                    F::Call(cn @ ("startswith" | "endswith" | "contains"), args) if args.len() == 1 => {
                                        if let F::Lit(J::Str(lit)) = &args[0] {
                                            let kind = match *cn {
                                                "startswith" => 0u8,
                                                "endswith" => 1u8,
                                                _ => 2u8,
                                            };
                                            return Some(FastRawAtom {
                                                key: ks.as_bytes(),
                                                op: FastAtomOp::StrPred(kind, lit.as_bytes()),
                                            });
                                        }
                                    }
                                    F::Bin(op, ba, bb) => {
                                        if let Some((code, flipped)) = len_cmp_code(op) {
                                            let is_len = |x: &F| matches!(x, F::Call("length", args) if args.is_empty());
                                            if is_len(ba) {
                                                if let Some(n) = as_finite_num(bb) {
                                                    return Some(FastRawAtom {
                                                        key: ks.as_bytes(),
                                                        op: FastAtomOp::LenCmp(code, n),
                                                    });
                                                }
                                            } else if is_len(bb) {
                                                if let Some(n) = as_finite_num(ba) {
                                                    return Some(FastRawAtom {
                                                        key: ks.as_bytes(),
                                                        op: FastAtomOp::LenCmp(flipped, n),
                                                    });
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    None
                }
                F::Bin(op, a, b) => {
                    if matches!(*op, "==" | "!=") {
                        let negate = *op == "!=";
                        let as_eq = |x: &'a F, y: &'a F| -> Option<FastRawAtom<'a>> {
                            let F::Index(t, k, false) = x else { return None };
                            if !matches!(**t, F::Identity) { return None; }
                            let F::Lit(J::Str(ks)) = &**k else { return None };
                            let F::Lit(j) = y else { return None };
                            let val = match j {
                                J::Str(s) => FastEqVal::Str(s.as_bytes()),
                                J::Bool(b) => FastEqVal::Bool(*b),
                                J::Null => FastEqVal::Null,
                                J::Num(n, _) if !n.is_nan() => FastEqVal::Num(*n),
                                _ => return None,
                            };
                            Some(FastRawAtom { key: ks.as_bytes(), op: FastAtomOp::Eq(val, negate) })
                        };
                        if let Some(atom) = as_eq(a, b).or_else(|| as_eq(b, a)) {
                            return Some(atom);
                        }
                    } else if let Some(cmp_code) = match *op {
                        "<" => Some(0u8),
                        "<=" => Some(1u8),
                        ">" => Some(2u8),
                        ">=" => Some(3u8),
                        _ => None,
                    } {
                        let as_cmp = |x: &'a F, y: &'a F, code: u8| -> Option<FastRawAtom<'a>> {
                            let F::Index(t, k, false) = x else { return None };
                            if !matches!(**t, F::Identity) { return None; }
                            let F::Lit(J::Str(ks)) = &**k else { return None };
                            let F::Lit(J::Num(n, _)) = y else { return None };
                            if !n.is_finite() { return None; }
                            Some(FastRawAtom { key: ks.as_bytes(), op: FastAtomOp::NumCmp(code, *n) })
                        };
                        let flipped = match cmp_code { 0 => 2, 1 => 3, 2 => 0, _ => 1 };
                        if let Some(atom) = as_cmp(a, b, cmp_code).or_else(|| as_cmp(b, a, flipped)) {
                            return Some(atom);
                        }
                    }
                    if let Some((code, flipped)) = len_cmp_code(op) {
                        let as_len_cmp = |x: &'a F, y: &'a F, c: u8| -> Option<FastRawAtom<'a>> {
                            let F::Pipe(pa, pb) = x else { return None };
                            if !matches!(&**pb, F::Call("length", args) if args.is_empty()) {
                                return None;
                            }
                            let fk = as_top_field(pa)?;
                            let n = as_finite_num(y)?;
                            Some(FastRawAtom { key: fk.as_bytes(), op: FastAtomOp::LenCmp(c, n) })
                        };
                        return as_len_cmp(a, b, code).or_else(|| as_len_cmp(b, a, flipped));
                    }
                    None
                }
                _ => None,
            }
        }
        fn collect_atoms<'a>(p: &'a F, out: &mut Vec<FastRawAtom<'a>>) -> bool {
            if let F::And(a, b) = p {
                return collect_atoms(a, out) && collect_atoms(b, out);
            }
            if out.len() >= 4 {
                return false;
            }
            let Some(atom) = extract_atom(p) else { return false };
            if out.iter().any(|prev| prev.key == atom.key) {
                return false;
            }
            out.push(atom);
            true
        }
        let mut atoms = Vec::with_capacity(4);
        if collect_atoms(pred, &mut atoms) && !atoms.is_empty() {
            let mut key_mask = 0u64;
            for a in &atoms {
                key_mask |= fast_key_bit(a.key);
            }
            Some(FastRawPred { atoms, key_mask })
        } else {
            None
        }
    }
    let pruned_keys: Option<Vec<Rc<str>>> = match &fast_prog {
        FastProg::SelectField(pred, ks, _) => {
            let mut keys = Vec::new();
            if collect_root_fields(pred, &mut keys) {
                if !keys.iter().any(|p| p.as_ref() == *ks) {
                    keys.push(Rc::from(*ks));
                }
                if keys.len() <= 16 { Some(keys) } else { None }
            } else {
                None
            }
        }
        FastProg::ObjProj(pred_opt, fields) => {
            let mut keys = Vec::new();
            let pred_ok = pred_opt.map_or(true, |p| collect_root_fields(p, &mut keys));
            let mut all_ok = pred_ok;
            if all_ok {
                for (_, vf) in fields {
                    match vf {
                        FastObjVal::Identity => {
                            all_ok = false;
                            break;
                        }
                        FastObjVal::Lit(_) => {}
                        FastObjVal::Field(fk)
                        | FastObjVal::FieldLen(fk)
                        | FastObjVal::FieldArrIdx(fk, _)
                        | FastObjVal::FieldArith(fk, ..) => {
                            if !keys.iter().any(|p| p.as_ref() == *fk) {
                                if keys.len() >= 16 {
                                    all_ok = false;
                                    break;
                                }
                                keys.push(Rc::from(*fk));
                            }
                        }
                    }
                }
            }
            if all_ok { Some(keys) } else { None }
        }
        FastProg::StrInterp(pred_opt, iparts) => {
            let mut keys = Vec::new();
            let pred_ok = pred_opt.map_or(true, |p| collect_root_fields(p, &mut keys));
            let mut all_ok = pred_ok;
            if all_ok {
                for p in iparts {
                    if let FastInterpPart::Field(fk) = p {
                        if !keys.iter().any(|k| k.as_ref() == *fk) {
                            if keys.len() >= 16 {
                                all_ok = false;
                                break;
                            }
                            keys.push(Rc::from(*fk));
                        }
                    }
                }
            }
            if all_ok { Some(keys) } else { None }
        }
        FastProg::RowFmt(pred_opt, rfields, _) => {
            let mut keys = Vec::new();
            let mut all_ok = pred_opt.map_or(true, |p| collect_root_fields(p, &mut keys));
            if all_ok {
                for &fk in rfields {
                    if !keys.iter().any(|k| k.as_ref() == fk) {
                        if keys.len() >= 16 {
                            all_ok = false;
                            break;
                        }
                        keys.push(Rc::from(fk));
                    }
                }
            }
            if all_ok { Some(keys) } else { None }
        }
        FastProg::ArrProj { .. } if !o.slurp && !o.raw_input => {
            let mut keys = Vec::new();
            if collect_root_fields(&prog, &mut keys) {
                Some(keys)
            } else {
                None
            }
        }
        FastProg::None if !o.slurp && !o.raw_input => {
            let mut keys = Vec::new();
            if collect_root_fields(&prog, &mut keys) {
                Some(keys)
            } else {
                None
            }
        }
        _ => None,
    };
    let fast_eq_pred: Option<FastRawPred<'_>> = match &fast_prog {
        FastProg::SelectField(pred, _, _) | FastProg::SelectOnly(pred) => extract_fast_eq_pred(pred),
        FastProg::ObjProj(Some(pred), _)
        | FastProg::ArrProj { pred: Some(pred), .. }
        | FastProg::StrInterp(Some(pred), _)
        | FastProg::RowFmt(Some(pred), _, _)
        | FastProg::UpdateChain(Some(pred), _)
        | FastProg::DelFields(Some(pred), _) => extract_fast_eq_pred(pred),
        FastProg::None if pruned_keys.is_some() => {
            if let F::Pipe(ref a, _) = prog {
                if let F::Call("select", ref args) = **a {
                    if args.len() == 1 { extract_fast_eq_pred(&args[0]) } else { None }
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    };
    let obj_proj_plan: Option<ObjProjPlan<'_>> = match &fast_prog {
        FastProg::ObjProj(None, fields) => ObjProjPlan::build(fields),
        FastProg::ObjProj(Some(_), fields) if fast_eq_pred.is_some() => ObjProjPlan::build(fields),
        _ => None,
    };
    let str_interp_plan: Option<StrInterpPlan<'_>> = match &fast_prog {
        FastProg::StrInterp(None, iparts) => StrInterpPlan::build(iparts),
        FastProg::StrInterp(Some(_), iparts) if fast_eq_pred.is_some() => StrInterpPlan::build(iparts),
        _ => None,
    };
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RunMode {
        Normal,
        Extracted,
        PreFiltered,
        Skipped,
        Patched,
        RawEmitted,
        RawMulti,
        PatchErr,
    }
    let (patch_touched, patch_touched_mask): (Vec<&[u8]>, u64) =
        if let FastProg::UpdateChain(_, ref steps) = fast_prog {
            let mut t: Vec<&[u8]> = Vec::with_capacity(steps.len() * 2);
            let mut m = 0u64;
            for st in steps {
                let kb = st.key.as_bytes();
                if !t.contains(&kb) {
                    t.push(kb);
                    let f = kb.first().copied().unwrap_or(0) as usize;
                    let l = kb.last().copied().unwrap_or(0) as usize;
                    m |= 1u64 << ((kb.len() ^ (f << 2) ^ (l << 4)) & 63);
                }
                if let FastUpdateRhs::Field(rk) = st.rhs {
                    let rb = rk.as_bytes();
                    if !t.contains(&rb) {
                        t.push(rb);
                        let f = rb.first().copied().unwrap_or(0) as usize;
                        let l = rb.last().copied().unwrap_or(0) as usize;
                        m |= 1u64 << ((rb.len() ^ (f << 2) ^ (l << 4)) & 63);
                    }
                }
            }
            (t, m)
        } else if let FastProg::DelFields(_, ref dks) = fast_prog {
            let mut m = 0u64;
            for &kb in dks {
                let f = kb.first().copied().unwrap_or(0) as usize;
                let l = kb.last().copied().unwrap_or(0) as usize;
                m |= 1u64 << ((kb.len() ^ (f << 2) ^ (l << 4)) & 63);
            }
            (dks.clone(), m)
        } else {
            (Vec::new(), 0)
        };
    let mut patch_slots: Vec<PatchSlot> = Vec::new();
    let mut key_spans: Vec<(usize, usize)> = Vec::new();
    // Slurp-mode streaming field pruning: when `-s` is active and the top-level program
    // only accesses a small static set of top-level keys on each slurped object element
    // (e.g. `map(.ms) | add`, `[.[] | select(.lvl=="err") | .ms] | add`,
    // `group_by(.svc) | map({svc:.[0].svc, n:length})`, `sort_by(.id) | map(.id)`),
    // extract only those keys per NDJSON object while skipping all other fields.
    fn collect_elem_keys(f: &F, keys: &mut Vec<Rc<str>>) -> bool {
        fn push_k(k: &Rc<str>, keys: &mut Vec<Rc<str>>) -> bool {
            if !keys.iter().any(|p| p.as_ref() == k.as_ref()) {
                if keys.len() >= 16 {
                    return false;
                }
                keys.push(Rc::clone(k));
            }
            true
        }
        match f {
            F::Lit(_) | F::Var(_) => true,
            F::Index(t, k, _) => {
                if matches!(**t, F::Identity) {
                    if let F::Lit(J::Str(ks)) = &**k {
                        push_k(ks, keys)
                    } else {
                        false
                    }
                } else {
                    collect_elem_keys(t, keys) && collect_elem_keys(k, keys)
                }
            }
            F::Bin(_, a, b) | F::And(a, b) | F::Or(a, b) | F::Alt(a, b) => {
                collect_elem_keys(a, keys) && collect_elem_keys(b, keys)
            }
            F::Comma(items) => items.iter().all(|it| collect_elem_keys(it, keys)),
            F::Neg(a) | F::Try(a) => collect_elem_keys(a, keys),
            F::TryCatch(a, b) => collect_elem_keys(a, keys) && b.as_deref().map_or(true, |h| collect_elem_keys(h, keys)),
            F::If(c, t, e) => {
                collect_elem_keys(c, keys) && collect_elem_keys(t, keys) && collect_elem_keys(e, keys)
            }
            F::Collect(Some(a)) => collect_elem_keys(a, keys),
            F::Collect(None) => true,
            F::Object(items) => items
                .iter()
                .all(|(kf, vf)| collect_elem_keys(kf, keys) && collect_elem_keys(vf, keys)),
            F::StrInterp(parts) => parts.iter().all(|p| match p {
                StrPart::Lit(_) => true,
                StrPart::Expr(e) => collect_elem_keys(e, keys),
            }),
            F::Pipe(a, b) => {
                if let F::Call("select", args) = &**a {
                    args.len() == 1 && collect_elem_keys(&args[0], keys) && collect_elem_keys(b, keys)
                } else {
                    // `a` transforms `.` without exposing pruned fields, so `b` can be anything.
                    collect_elem_keys(a, keys)
                }
            }
            _ => false,
        }
    }
    fn collect_group_keys(f: &F, keys: &mut Vec<Rc<str>>) -> bool {
        match f {
            F::Lit(_) | F::Var(_) => true,
            F::Call("length", args) if args.is_empty() => true,
            F::Call("map", args) if args.len() == 1 => collect_elem_keys(&args[0], keys),
            F::Index(t, _k, _) => {
                if matches!(**t, F::Identity) {
                    false // `.[0]` alone returns whole object!
                } else if let F::Index(base, idx_k, _) = &**t {
                    // `.[0].field` / `.[-1].field`
                    matches!(**base, F::Identity)
                        && matches!(**idx_k, F::Lit(J::Num(..)))
                        && matches!(_k.as_ref(), F::Lit(J::Str(ks)) if {
                            if !keys.iter().any(|p| p.as_ref() == ks.as_ref()) {
                                if keys.len() >= 16 { false } else { keys.push(Rc::clone(ks)); true }
                            } else { true }
                        })
                } else {
                    collect_group_keys(t, keys)
                }
            }
            F::Bin(_, a, b) | F::And(a, b) | F::Or(a, b) | F::Alt(a, b) => {
                collect_group_keys(a, keys) && collect_group_keys(b, keys)
            }
            F::Object(items) => items
                .iter()
                .all(|(kf, vf)| matches!(kf, F::Lit(_)) && collect_group_keys(vf, keys)),
            F::Pipe(a, _b) => collect_group_keys(a, keys),
            _ => false,
        }
    }
    fn init_ignores_dot(f: &F) -> bool {
        match f {
            F::Lit(_) | F::Var(_) | F::Collect(None) => true,
            F::Object(items) => items.iter().all(|(k, v)| init_ignores_dot(k) && init_ignores_dot(v)),
            F::Collect(Some(a)) => init_ignores_dot(a),
            F::Comma(items) => items.iter().all(init_ignores_dot),
            _ => false,
        }
    }
    fn collect_var_keys(f: &F, var: &str, keys: &mut Vec<Rc<str>>) -> bool {
        fn push_k(k: &Rc<str>, keys: &mut Vec<Rc<str>>) -> bool {
            if !keys.iter().any(|p| p.as_ref() == k.as_ref()) {
                if keys.len() >= 16 {
                    return false;
                }
                keys.push(Rc::clone(k));
            }
            true
        }
        match f {
            F::Identity | F::Lit(_) | F::Format(_) | F::Collect(None) => true,
            F::Var(v) => v != var,
            F::Index(t, k, _) => {
                if let F::Var(v) = &**t {
                    if v == var {
                        return matches!(&**k, F::Lit(J::Str(ks)) if push_k(ks, keys));
                    }
                }
                collect_var_keys(t, var, keys) && collect_var_keys(k, var, keys)
            }
            F::Bin(_, a, b) | F::And(a, b) | F::Or(a, b) | F::Alt(a, b) | F::Pipe(a, b) | F::Update(_, a, b) => {
                collect_var_keys(a, var, keys) && collect_var_keys(b, var, keys)
            }
            F::Comma(items) => items.iter().all(|it| collect_var_keys(it, var, keys)),
            F::Neg(a) | F::Try(a) | F::Collect(Some(a)) | F::Iterate(a, _) => collect_var_keys(a, var, keys),
            F::TryCatch(a, b) => collect_var_keys(a, var, keys) && b.as_deref().map_or(true, |h| collect_var_keys(h, var, keys)),
            F::If(c, t, e) => {
                collect_var_keys(c, var, keys) && collect_var_keys(t, var, keys) && collect_var_keys(e, var, keys)
            }
            F::Object(items) => items
                .iter()
                .all(|(kf, vf)| collect_var_keys(kf, var, keys) && collect_var_keys(vf, var, keys)),
            F::StrInterp(parts) => parts.iter().all(|p| match p {
                StrPart::Lit(_) => true,
                StrPart::Expr(e) => collect_var_keys(e, var, keys),
            }),
            F::Call(_, args) => args.iter().all(|a| collect_var_keys(a, var, keys)),
            F::Bind(bx) => {
                let (e, bpat, body) = &**bx;
                collect_var_keys(e, var, keys) && (bpat.binds_var(var) || collect_var_keys(body, var, keys))
            }
            F::Reduce(bx) => {
                let (e, rpat, init, upd) = &**bx;
                collect_var_keys(e, var, keys)
                    && collect_var_keys(init, var, keys)
                    && (rpat.binds_var(var) || collect_var_keys(upd, var, keys))
            }
            _ => false,
        }
    }
    fn collect_slurp_array_keys(f: &F, keys: &mut Vec<Rc<str>>) -> bool {
        match f {
            F::Call("map", args) if args.len() == 1 => collect_elem_keys(&args[0], keys),
            F::Collect(Some(inner)) => match &**inner {
                F::Pipe(iter_f, rest) if matches!(&**iter_f, F::Iterate(b, false) if matches!(**b, F::Identity)) => {
                    collect_elem_keys(rest, keys)
                }
                _ => false,
            },
            F::Reduce(bx) => {
                let (expr, pat, init, upd) = &**bx;
                let Some(var) = pat.as_simple_var() else { return false };
                if !init_ignores_dot(init) {
                    return false;
                }
                let expr_ok = match expr {
                    F::Iterate(b, false) if matches!(**b, F::Identity) => true,
                    F::Pipe(a, b) if matches!(&**a, F::Iterate(ib, false) if matches!(**ib, F::Identity)) => {
                        matches!(&**b, F::Call("select", sargs) if sargs.len() == 1 && collect_elem_keys(&sargs[0], keys))
                    }
                    _ => false,
                };
                expr_ok && collect_var_keys(upd, var, keys)
            }
            F::Pipe(a, b) => {
                if let F::Call("sort_by" | "unique_by", args) = &**a {
                    args.len() == 1 && collect_elem_keys(&args[0], keys) && collect_slurp_array_keys(b, keys)
                } else if let F::Call("min_by" | "max_by", args) = &**a {
                    args.len() == 1 && collect_elem_keys(&args[0], keys) && collect_elem_keys(b, keys)
                } else if let F::Call("group_by", args) = &**a {
                    if args.len() == 1 && collect_elem_keys(&args[0], keys) {
                        match &**b {
                            F::Call("map", margs) if margs.len() == 1 => collect_group_keys(&margs[0], keys),
                            F::Pipe(m, _) => matches!(&**m, F::Call("map", margs) if margs.len() == 1 && collect_group_keys(&margs[0], keys)),
                            _ => false,
                        }
                    } else {
                        false
                    }
                } else {
                    collect_slurp_array_keys(a, keys)
                }
            }
            _ => false,
        }
    }
    const MAX_GROUP_AGGS: usize = 6;
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum GroupAggOp<'a> {
        MapAdd(&'a str),
        MapMax(&'a str),
        MapMin(&'a str),
    }
    impl<'a> GroupAggOp<'a> {
        fn field(self) -> &'a str {
            match self {
                GroupAggOp::MapAdd(f) | GroupAggOp::MapMax(f) | GroupAggOp::MapMin(f) => f,
            }
        }
    }
    enum SlurpFast<'a> {
        None,
        /// `length` (counts slurped JSON values without allocating `Vec<J>`)
        Count,
        /// `.[0]`, `.[-1]`, or `.[k]` (k >= 0) without materializing all slurped values
        Index(i64),
        /// `[map(select(pred)) |] map(.k) | add` or `[.[] | .k] | add`
        MapFieldAdd { key: &'a str, opt: bool, pred: Option<(FastRawPred<'a>, &'a F)> },
        /// `[map(select(pred)) |] map(.k) | add / length` or `[.[] | .k] | add / length`
        MapFieldAvg { key: &'a str, opt: bool, pred: Option<(FastRawPred<'a>, &'a F)> },
        /// `[map(select(pred)) |] map(.k) | min` or `max`
        MapFieldMinMax {
            key: &'a str,
            opt: bool,
            is_max: bool,
            pred: Option<(FastRawPred<'a>, &'a F)>,
        },
        /// `[map(select(pred)) |] min_by(.k)` or `max_by(.k)`
        MinMaxByField {
            key: &'a str,
            opt: bool,
            is_max: bool,
            pred: Option<(FastRawPred<'a>, &'a F)>,
        },
        /// `map(select(.p == LIT) | .k) | add` or `[.[] | select(.p == LIT) | .k] | add`
        SelectEqFieldAdd(&'a str, bool, FastRawPred<'a>, Vec<Rc<str>>),
        /// `[map(select(pred)) |] map(.k) | unique` or `[.[] | .k] | unique`
        MapFieldUnique { key: &'a str, opt: bool, pred: Option<(FastRawPred<'a>, &'a F)> },
        /// `[map(select(pred)) |] unique_by(.k) | length` or `map(.k) | unique | length`
        MapFieldUniqueLen { key: &'a str, opt: bool, pred: Option<(FastRawPred<'a>, &'a F)> },
        /// `[map(select(pred)) |] unique_by(.k)`
        UniqueByField { key: &'a str, opt: bool, pred: Option<(FastRawPred<'a>, &'a F)> },
        /// `map(select(pred)) | length` or `[.[] | select(pred)] | length`
        SelectCount(FastRawPred<'a>, &'a F),
        /// `sort_by(.k) | .[-K:]`, `sort_by(.k) | .[:K]`, `sort_by(.k) | reverse | .[:K]`, or `sort_by(.k) | reverse | .[-K:]` (with optional leading `map(select(pred)) |`)
        SortByFieldSlice {
            key: &'a str,
            opt: bool,
            take_last: bool,
            reverse_out: bool,
            limit: usize,
            pred: Option<(FastRawPred<'a>, &'a F)>,
        },
        /// `group_by(.k) | map(body)` (with optional leading `map(select(pred)) |`)
        GroupByAgg {
            key: &'a str,
            body: &'a F,
            aggs: Vec<GroupAggOp<'a>>,
            wanted: Vec<Rc<str>>,
            pred: Option<(FastRawPred<'a>, &'a F)>,
        },
    }
    fn extract_group_agg_op<'a>(f: &'a F) -> Option<GroupAggOp<'a>> {
        let F::Pipe(lhs, rhs) = f else { return None };
        let kind: u8 = match &**rhs {
            F::Call("add", args) if args.is_empty() => 0,
            F::Call("max", args) if args.is_empty() => 1,
            F::Call("min", args) if args.is_empty() => 2,
            _ => return None,
        };
        let field = match &**lhs {
            F::Call("map", args) if args.len() == 1 => match &args[0] {
                F::Index(base, kf, false) if matches!(**base, F::Identity) => match &**kf {
                    F::Lit(J::Str(ks)) => ks.as_ref(),
                    _ => return None,
                },
                _ => return None,
            },
            F::Collect(Some(inner)) => match &**inner {
                F::Pipe(it, proj) if matches!(&**it, F::Iterate(b, false) if matches!(**b, F::Identity)) => {
                    match &**proj {
                        F::Index(base, kf, false) if matches!(**base, F::Identity) => match &**kf {
                            F::Lit(J::Str(ks)) => ks.as_ref(),
                            _ => return None,
                        },
                        _ => return None,
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(match kind {
            0 => GroupAggOp::MapAdd(field),
            1 => GroupAggOp::MapMax(field),
            _ => GroupAggOp::MapMin(field),
        })
    }
    fn collect_group_agg_body<'a>(f: &'a F, key: &str, aggs: &mut Vec<GroupAggOp<'a>>) -> bool {
        if let Some(op) = extract_group_agg_op(f) {
            if !aggs.contains(&op) {
                if aggs.len() >= MAX_GROUP_AGGS {
                    return false;
                }
                aggs.push(op);
            }
            return true;
        }
        match f {
            F::Lit(_) => true,
            F::Call("length", args) if args.is_empty() => true,
            F::Index(base, idx, false) => {
                let key_ok = matches!(&**idx, F::Lit(J::Str(k)) if k.as_ref() == key);
                let base_ok = matches!(&**base, F::Index(t, i, false)
                    if matches!(**t, F::Identity) && matches!(&**i, F::Lit(J::Num(n, _)) if *n == 0.0))
                    || matches!(&**base, F::Call("first", args) if args.is_empty());
                key_ok && base_ok
            }
            F::Bin(op, a, b) if matches!(*op, "+" | "-" | "*" | "/") => {
                collect_group_agg_body(a, key, aggs) && collect_group_agg_body(b, key, aggs)
            }
            F::Object(pairs) => pairs
                .iter()
                .all(|(kf, vf)| matches!(kf, F::Lit(J::Str(_))) && collect_group_agg_body(vf, key, aggs)),
            F::Collect(None) => true,
            F::Collect(Some(inner)) => match &**inner {
                F::Comma(items) => items.iter().all(|it| collect_group_agg_body(it, key, aggs)),
                other => collect_group_agg_body(other, key, aggs),
            },
            F::StrInterp(parts) => parts.iter().all(|p| match p {
                StrPart::Lit(_) => true,
                StrPart::Expr(e) => collect_group_agg_body(e, key, aggs),
            }),
            _ => false,
        }
    }
    fn eval_group_agg_body(
        f: &F,
        key: &str,
        kval: &J,
        count: usize,
        aggs: &[GroupAggOp<'_>],
        agg_vals: &[J],
    ) -> Result<J, String> {
        if let Some(op) = extract_group_agg_op(f) {
            let idx = aggs.iter().position(|&x| x == op).unwrap_or(0);
            return Ok(agg_vals.get(idx).cloned().unwrap_or(J::Null));
        }
        match f {
            F::Lit(j) => Ok(j.clone()),
            F::Call("length", _) => Ok(J::num(count as f64)),
            F::Index(..) => Ok(kval.clone()),
            F::Bin(op, a, b) => {
                let va = eval_group_agg_body(a, key, kval, count, aggs, agg_vals)?;
                let vb = eval_group_agg_body(b, key, kval, count, aggs, agg_vals)?;
                arith(op, &va, &vb)
            }
            F::Object(pairs) => {
                let mut jo = JObj::with_capacity(pairs.len());
                for (kf, vf) in pairs {
                    if let F::Lit(J::Str(ks)) = kf {
                        jo.insert(ks.clone(), eval_group_agg_body(vf, key, kval, count, aggs, agg_vals)?);
                    }
                }
                Ok(J::Obj(Rc::new(jo)))
            }
            F::Collect(None) => Ok(J::Arr(Rc::new(Vec::new()))),
            F::Collect(Some(inner)) => match &**inner {
                F::Comma(items) => {
                    let mut v = Vec::with_capacity(items.len());
                    for it in items {
                        v.push(eval_group_agg_body(it, key, kval, count, aggs, agg_vals)?);
                    }
                    Ok(J::Arr(Rc::new(v)))
                }
                other => Ok(J::Arr(Rc::new(vec![eval_group_agg_body(other, key, kval, count, aggs, agg_vals)?]))),
            },
            F::StrInterp(parts) => {
                let mut s = String::new();
                for p in parts {
                    match p {
                        StrPart::Lit(t) => s.push_str(t),
                        StrPart::Expr(e) => {
                            let val = eval_group_agg_body(e, key, kval, count, aggs, agg_vals)?;
                            match val {
                                J::Str(st) => s.push_str(&st),
                                other => dump(&mut s, &other, None, 0, false),
                            }
                        }
                    }
                }
                Ok(J::Str(s.into()))
            }
            _ => Ok(J::Null),
        }
    }
    fn extract_map_field<'a>(lhs: &'a F) -> Option<(&'a str, bool)> {
        match lhs {
            F::Call("map", args) if args.len() == 1 => match &args[0] {
                F::Index(base, kf, opt) if matches!(**base, F::Identity) => match &**kf {
                    F::Lit(J::Str(ks)) => Some((ks.as_ref(), *opt)),
                    _ => None,
                },
                _ => None,
            },
            F::Collect(Some(inner)) => match &**inner {
                F::Pipe(it, proj) if matches!(&**it, F::Iterate(b, false) if matches!(**b, F::Identity)) => {
                    match &**proj {
                        F::Index(base, kf, opt) if matches!(**base, F::Identity) => match &**kf {
                            F::Lit(J::Str(ks)) => Some((ks.as_ref(), *opt)),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        }
    }
    fn extract_select_eq_field<'a>(
        lhs: &'a F,
        extract_eq: &dyn Fn(&'a F) -> Option<FastRawPred<'a>>,
    ) -> Option<(&'a str, bool, FastRawPred<'a>, Vec<Rc<str>>)> {
        let body: &F = match lhs {
            F::Call("map", args) if args.len() == 1 => &args[0],
            F::Collect(Some(inner)) => match &**inner {
                F::Pipe(it, rest) if matches!(&**it, F::Iterate(b, false) if matches!(**b, F::Identity)) => rest,
                _ => return None,
            },
            _ => return None,
        };
        let F::Pipe(sel, proj) = body else { return None };
        let F::Call("select", sargs) = &**sel else { return None };
        if sargs.len() != 1 {
            return None;
        }
        let eq_pred = extract_eq(&sargs[0])?;
        if eq_pred.has_str_pred() {
            return None;
        }
        let F::Index(base, kf, opt) = &**proj else { return None };
        if !matches!(**base, F::Identity) {
            return None;
        }
        let F::Lit(J::Str(ks)) = &**kf else { return None };
        let mut wanted = Vec::with_capacity(eq_pred.atoms.len() + 1);
        for a in &eq_pred.atoms {
            let pk = std::str::from_utf8(a.key).ok()?;
            if !wanted.iter().any(|w: &Rc<str>| w.as_ref() == pk) {
                wanted.push(Rc::from(pk));
            }
        }
        if !wanted.iter().any(|w: &Rc<str>| w.as_ref() == ks.as_ref()) {
            wanted.push(Rc::clone(ks));
        }
        Some((ks.as_ref(), *opt, eq_pred, wanted))
    }
    fn slice_const_i64(f: &F) -> Option<i64> {
        match f {
            F::Lit(J::Num(n, _)) if n.is_finite() && n.fract() == 0.0 => Some(*n as i64),
            F::Neg(inner) => slice_const_i64(inner).and_then(|v| v.checked_neg()),
            _ => None,
        }
    }
    fn extract_single_field_arg<'a>(f: &'a F, name: &str) -> Option<(&'a str, bool)> {
        let F::Call(cname, args) = f else { return None };
        if *cname != name || args.len() != 1 {
            return None;
        }
        let F::Index(base, kf, opt) = &args[0] else { return None };
        if !matches!(**base, F::Identity) {
            return None;
        }
        let F::Lit(J::Str(ks)) = &**kf else { return None };
        Some((ks.as_ref(), *opt))
    }
    fn extract_map_select<'a>(
        f: &'a F,
        extract_eq: &dyn Fn(&'a F) -> Option<FastRawPred<'a>>,
    ) -> Option<(FastRawPred<'a>, &'a F)> {
        let pf: &F = match f {
            F::Call("map", args) if args.len() == 1 => match &args[0] {
                F::Call("select", sargs) if sargs.len() == 1 => &sargs[0],
                _ => return None,
            },
            F::Collect(Some(inner)) => match &**inner {
                F::Pipe(it, sel) if matches!(&**it, F::Iterate(b, false) if matches!(**b, F::Identity)) => {
                    match &**sel {
                        F::Call("select", sargs) if sargs.len() == 1 => &sargs[0],
                        _ => return None,
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        extract_eq(pf).map(|rp| (rp, pf))
    }
    fn match_slurp_stages<'a>(
        stages: &[&'a F],
        pred: Option<(FastRawPred<'a>, &'a F)>,
        extract_eq: &dyn Fn(&'a F) -> Option<FastRawPred<'a>>,
    ) -> SlurpFast<'a> {
        let parse_slice = |sl: &F| -> Option<(bool, usize)> {
            if let F::Slice(base, st, en, false) = sl {
                if matches!(**base, F::Identity) {
                    return match (
                        st.as_deref().and_then(slice_const_i64),
                        en.as_deref().and_then(slice_const_i64),
                        st.is_some(),
                        en.is_some(),
                    ) {
                        (Some(s), None, true, false) if s < 0 && (-s) <= 1024 => Some((true, (-s) as usize)),
                        (None, Some(e), false, true) if (0..=1024).contains(&e) => Some((false, e as usize)),
                        (Some(0), Some(e), true, true) if (0..=1024).contains(&e) => Some((false, e as usize)),
                        _ => None,
                    };
                }
            }
            None
        };
        match stages {
            [s0] => match s0 {
                F::Call("length", args) if args.is_empty() => match pred {
                    None => SlurpFast::Count,
                    Some((rp, pf)) => SlurpFast::SelectCount(rp, pf),
                },
                F::Index(base, idx_e, _) if pred.is_none() && matches!(**base, F::Identity) => {
                    match slice_const_i64(idx_e) {
                        Some(k) if k >= 0 || k == -1 => SlurpFast::Index(k),
                        _ => SlurpFast::None,
                    }
                }
                F::Call(cn @ ("min_by" | "max_by"), args) if args.len() == 1 => {
                    match extract_single_field_arg(s0, cn) {
                        Some((ks, opt)) => SlurpFast::MinMaxByField {
                            key: ks,
                            opt,
                            is_max: *cn == "max_by",
                            pred,
                        },
                        None => SlurpFast::None,
                    }
                }
                F::Call("unique_by", args) if args.len() == 1 => {
                    match extract_single_field_arg(s0, "unique_by") {
                        Some((ks, opt)) => SlurpFast::UniqueByField { key: ks, opt, pred },
                        None => SlurpFast::None,
                    }
                }
                _ => SlurpFast::None,
            },
            [s0, s1] => {
                if matches!(s1, F::Call("add", args) if args.is_empty()) {
                    if let Some((ks, opt)) = extract_map_field(s0) {
                        return SlurpFast::MapFieldAdd { key: ks, opt, pred };
                    }
                    if pred.is_none() {
                        if let Some((ks, opt, eq_pred, wanted)) = extract_select_eq_field(s0, extract_eq) {
                            return SlurpFast::SelectEqFieldAdd(ks, opt, eq_pred, wanted);
                        }
                    }
                }
                if matches!(
                    s1,
                    F::Bin("/", a, b)
                        if matches!(&**a, F::Call("add", aargs) if aargs.is_empty())
                        && matches!(&**b, F::Call("length", bargs) if bargs.is_empty())
                ) {
                    if let Some((ks, opt)) = extract_map_field(s0) {
                        return SlurpFast::MapFieldAvg { key: ks, opt, pred };
                    }
                }
                if matches!(s1, F::Call("min" | "max", args) if args.is_empty()) {
                    let is_max = matches!(s1, F::Call("max", _));
                    if let Some((ks, opt)) = extract_map_field(s0) {
                        return SlurpFast::MapFieldMinMax { key: ks, opt, is_max, pred };
                    }
                }
                if matches!(s1, F::Call("unique", args) if args.is_empty()) {
                    if let Some((ks, opt)) = extract_map_field(s0) {
                        return SlurpFast::MapFieldUnique { key: ks, opt, pred };
                    }
                }
                if matches!(s1, F::Call("length", args) if args.is_empty()) {
                    if let Some((ks, opt)) = extract_single_field_arg(s0, "unique_by") {
                        return SlurpFast::MapFieldUniqueLen { key: ks, opt, pred };
                    }
                }
                if let Some((ks, opt)) = extract_single_field_arg(s0, "sort_by") {
                    if let Some((take_last, limit)) = parse_slice(s1) {
                        return SlurpFast::SortByFieldSlice {
                            key: ks,
                            opt,
                            take_last,
                            reverse_out: false,
                            limit,
                            pred,
                        };
                    }
                }
                let gkey = match s0 {
                    F::Call("group_by", args) if args.len() == 1 => match &args[0] {
                        F::Index(base, kf, false) if matches!(**base, F::Identity) => match &**kf {
                            F::Lit(J::Str(ks)) => Some(ks.as_ref()),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                };
                let mbody = match s1 {
                    F::Call("map", args) if args.len() == 1 => Some(&args[0]),
                    _ => None,
                };
                if let (Some(ks), Some(body)) = (gkey, mbody) {
                    let mut aggs = Vec::new();
                    if collect_group_agg_body(body, ks, &mut aggs) {
                        let mut wanted = Vec::with_capacity(aggs.len() + 1);
                        wanted.push(Rc::from(ks));
                        for agg in &aggs {
                            let f = agg.field();
                            if !wanted.iter().any(|w: &Rc<str>| w.as_ref() == f) {
                                wanted.push(Rc::from(f));
                            }
                        }
                        return SlurpFast::GroupByAgg { key: ks, body, aggs, wanted, pred };
                    }
                }
                SlurpFast::None
            }
            [s0, s1, s2] => {
                if matches!(s1, F::Call("unique", args) if args.is_empty())
                    && matches!(s2, F::Call("length", args) if args.is_empty())
                {
                    if let Some((ks, opt)) = extract_map_field(s0) {
                        return SlurpFast::MapFieldUniqueLen { key: ks, opt, pred };
                    }
                }
                if matches!(s1, F::Call("reverse", args) if args.is_empty()) {
                    if let Some((ks, opt)) = extract_single_field_arg(s0, "sort_by") {
                        if let Some((tl, limit)) = parse_slice(s2) {
                            return SlurpFast::SortByFieldSlice {
                                key: ks,
                                opt,
                                take_last: !tl,
                                reverse_out: true,
                                limit,
                                pred,
                            };
                        }
                    }
                }
                SlurpFast::None
            }
            _ => SlurpFast::None,
        }
    }
    let slurp_fast: SlurpFast<'_> =
        if o.slurp && !o.raw_input && !o.null_input && !o.raw0 && !o.ascii_output {
            let mut stages = Vec::with_capacity(4);
            flatten_pipes(&prog, &mut stages);
            if stages.len() >= 2 {
                if let Some((rp, pf)) = extract_map_select(stages[0], &extract_fast_eq_pred) {
                    match_slurp_stages(&stages[1..], Some((rp, pf)), &extract_fast_eq_pred)
                } else {
                    match_slurp_stages(&stages, None, &extract_fast_eq_pred)
                }
            } else {
                match_slurp_stages(&stages, None, &extract_fast_eq_pred)
            }
        } else {
            SlurpFast::None
        };
    let slurp_pruned_keys: Option<Vec<Rc<str>>> = if o.slurp && matches!(slurp_fast, SlurpFast::None) {
        let mut keys = Vec::new();
        if collect_slurp_array_keys(&prog, &mut keys) && !keys.is_empty() {
            Some(keys)
        } else {
            None
        }
    } else {
        None
    };
    let indent = if o.compact { None } else { o.indent };
    let emit_val = |r: &J, out: &mut String| -> Result<(), JE> {
        if o.raw0 {
            if let J::Str(s) = r {
                if s.as_bytes().contains(&0) {
                    return Err(JE::from(
                        "Cannot dump a string containing NUL with --raw-output0 option".to_string(),
                    ));
                }
                out.push_str(s);
            } else {
                let mark = out.len();
                dump(out, r, indent, 0, o.sort_keys);
                if o.ascii_output && !out[mark..].is_ascii() {
                    let raw_json = out.split_off(mark);
                    append_json_ascii(out, &raw_json);
                }
            }
            out.push('\0');
        } else {
            match (r, o.raw) {
                (J::Str(s), true) => out.push_str(s),
                _ => {
                    let mark = out.len();
                    dump(out, r, indent, 0, o.sort_keys);
                    if o.ascii_output && !out[mark..].is_ascii() {
                        let raw_json = out.split_off(mark);
                        append_json_ascii(out, &raw_json);
                    }
                }
            }
            if !o.join {
                out.push('\n');
            }
        }
        Ok(())
    };
    let mut run_one = |v: J, loc_fn: &dyn Fn() -> String, out: &mut String, mode: RunMode| -> (bool, Option<Rc<JObj>>) {
        const J_NULL: &J = &J::Null;
        let unwrap_obj = |val: J| -> Option<Rc<JObj>> {
            match val {
                J::Obj(rc) if Rc::strong_count(&rc) == 1 => Some(rc),
                _ => None,
            }
        };
        if mode == RunMode::Skipped {
            last_err = false;
            return (true, None);
        }
        if mode == RunMode::RawMulti {
            last = Some(v.truthy());
            last_err = false;
            if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                if !io.write(1, out.as_bytes()) {
                    return (false, None);
                }
                out.clear();
                if o.unbuffered {
                    crate::shell::flush_out();
                }
            }
            return (true, None);
        }
        if mode == RunMode::Patched || mode == RunMode::RawEmitted {
            last = Some(if mode == RunMode::Patched { true } else { v.truthy() });
            last_err = false;
            if !o.join {
                out.push('\n');
            }
            if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                if !io.write(1, out.as_bytes()) {
                    return (false, None);
                }
                out.clear();
                if o.unbuffered {
                    crate::shell::flush_out();
                }
            }
            return (true, None);
        }
        if mode == RunMode::PatchErr {
            errw_flush(io, out);
            let loc = loc_fn();
            if let J::Str(msg) = v {
                io.errf(format_args!("jq: error (at {}): {}\n", loc, msg));
            }
            last_err = true;
            return (true, None);
        }
        if mode == RunMode::Extracted {
            last = Some(v.truthy());
            match (&v, o.raw) {
                (J::Str(s), true) => out.push_str(s),
                _ => dump(out, &v, indent, 0, o.sort_keys),
            }
            if !o.join {
                out.push('\n');
            }
            if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                if !io.write(1, out.as_bytes()) {
                    return (false, None);
                }
                out.clear();
                if o.unbuffered {
                    crate::shell::flush_out();
                }
            }
            last_err = false;
            return (true, None);
        }
        if let FastProg::UpdateChain(pred_opt, ref steps) = fast_prog {
            let mut run_fast_upd = matches!(v, J::Obj(_));
            if run_fast_upd {
                if let Some(pred) = pred_opt {
                    match eval_pred_fast(pred, &v) {
                        Some(Ok(true)) => {}
                        Some(Ok(false)) => {
                            last_err = false;
                            return (true, unwrap_obj(v));
                        }
                        Some(Err(e)) => {
                            errw_flush(io, out);
                            let loc = loc_fn();
                            io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                            last_err = true;
                            return (true, unwrap_obj(v));
                        }
                        None => run_fast_upd = false,
                    }
                }
            }
            if run_fast_upd {
                for (si, st) in steps.iter().enumerate() {
                    if let FastUpdateRhs::ArrMap(mop) = st.rhs {
                        let earlier_writes = steps[..si].iter().any(|prev| prev.key == st.key);
                        if earlier_writes {
                            run_fast_upd = false;
                            break;
                        }
                        if let J::Obj(ref oref) = v {
                            if !oref.get(st.key).is_some_and(|fv| can_fast_arr_map(fv, mop)) {
                                run_fast_upd = false;
                                break;
                            }
                        }
                    }
                }
            }
            if run_fast_upd {
              if let J::Obj(mut rc) = v {
                let jo = Rc::make_mut(&mut rc);
                let mut err_msg: Option<String> = None;
                for step in steps {
                    if let FastUpdateRhs::ArrMap(mop) = step.rhs {
                        if let Some(idx) = jo.pos(step.key) {
                            let _ = apply_arr_map_in_place(&mut jo.as_mut_slice()[idx].1, mop);
                        }
                        continue;
                    }
                    if let FastUpdateRhs::StrTransform(sop) = step.rhs {
                        match jo.pos(step.key) {
                            Some(idx) => {
                                let cur = &jo.as_slice()[idx].1;
                                match apply_str_update(cur, sop) {
                                    Ok(nv) => jo.as_mut_slice()[idx].1 = nv,
                                    Err(e) => {
                                        err_msg = Some(e);
                                        break;
                                    }
                                }
                            }
                            None => match apply_str_update(&J::Null, sop) {
                                Ok(nv) => jo.insert(step.key.clone(), nv),
                                Err(e) => {
                                    err_msg = Some(e);
                                    break;
                                }
                            },
                        }
                        continue;
                    }
                    let rhs_val = match step.rhs {
                        FastUpdateRhs::Lit(j) => j.clone(),
                        FastUpdateRhs::Field(rk) => jo.get(rk).cloned().unwrap_or(J::Null),
                        FastUpdateRhs::FieldLen(rk) => {
                            let src = jo.get(rk).unwrap_or(J_NULL);
                            match length(src) {
                                Ok(lv) => lv,
                                Err(e) => {
                                    err_msg = Some(e);
                                    break;
                                }
                            }
                        }
                        FastUpdateRhs::FieldArrIdx(rk, aidx) => {
                            let src = jo.get(rk).unwrap_or(J_NULL);
                            match src {
                                J::Null => J::Null,
                                J::Arr(a) => {
                                    let pos = if aidx < 0 { a.len() as i64 + aidx } else { aidx };
                                    if pos >= 0 && (pos as usize) < a.len() {
                                        a[pos as usize].clone()
                                    } else {
                                        J::Null
                                    }
                                }
                                other => {
                                    err_msg = Some(format!("Cannot index {} with number", other.kind()));
                                    break;
                                }
                            }
                        }
                        FastUpdateRhs::FieldArith(rk, op, k, lhs_is_lit) => {
                            let src = jo.get(rk).unwrap_or(J_NULL);
                            let kv = J::num(k);
                            let res = if lhs_is_lit {
                                arith(op, &kv, src)
                            } else {
                                arith(op, src, &kv)
                            };
                            match res {
                                Ok(av) => av,
                                Err(e) => {
                                    err_msg = Some(e);
                                    break;
                                }
                            }
                        }
                        FastUpdateRhs::StrTransform(_) | FastUpdateRhs::ArrMap(_) => unreachable!(),
                    };
                    match jo.pos(step.key) {
                        Some(idx) => {
                            let cur = &jo.as_slice()[idx].1;
                            let new_res = match step.op {
                                "=" => Ok(rhs_val),
                                "//=" => Ok(if cur.truthy() {
                                    cur.clone()
                                } else {
                                    rhs_val
                                }),
                                _ => arith(&step.op[..step.op.len() - 1], cur, &rhs_val),
                            };
                            match new_res {
                                Ok(nv) => jo.as_mut_slice()[idx].1 = nv,
                                Err(e) => {
                                    err_msg = Some(e);
                                    break;
                                }
                            }
                        }
                        None => {
                            let new_res = match step.op {
                                "=" | "//=" => Ok(rhs_val),
                                _ => arith(&step.op[..step.op.len() - 1], &J::Null, &rhs_val),
                            };
                            match new_res {
                                Ok(nv) => jo.insert(step.key.clone(), nv),
                                Err(e) => {
                                    err_msg = Some(e);
                                    break;
                                }
                            }
                        }
                    }
                }
                if let Some(msg) = err_msg {
                    errw_flush(io, out);
                    let loc = loc_fn();
                    io.errf(format_args!("jq: error (at {}): {}\n", loc, msg));
                    last_err = true;
                    return (true, Some(rc));
                }
                last = Some(true);
                dump_obj(out, &rc, indent, 0, o.sort_keys);
                if !o.join {
                    out.push('\n');
                }
                last_err = false;
                if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                    if !io.write(1, out.as_bytes()) {
                        return (false, Some(rc));
                    }
                    out.clear();
                    if o.unbuffered {
                        crate::shell::flush_out();
                    }
                }
                return (true, Some(rc));
              }
            }
            // Non-object input (e.g. null, array, number): fall through to normal eval.
            let r = eval(&prog, &v, &env, &mut |r| {
                emit_val(&r, out)?;
                last = Some(r.truthy());
                if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                    if !io.write(1, out.as_bytes()) {
                        return Err(JE { msg: String::new(), pass: u32::MAX, val: None });
                    }
                    out.clear();
                    if o.unbuffered {
                        crate::shell::flush_out();
                    }
                }
                Ok(())
            });
            return match r {
                Ok(()) => {
                    last_err = false;
                    (true, None)
                }
                Err(e) if e.pass == u32::MAX => (false, None),
                Err(e) if e.pass == JQ_HALT_PASS => {
                    if !e.msg.is_empty() {
                        if !is_mem_out { errw_flush(io, out); }
                        io.write(2, e.msg.as_bytes());
                    }
                    let code = match e.val { Some(J::Num(n, _)) => n as i32, _ => 0 };
                    halt_code = Some(code);
                    (false, None)
                }
                Err(e) => {
                    if !is_mem_out { errw_flush(io, out); }
                    let loc = loc_fn();
                    io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                    last_err = true;
                    (true, None)
                }
            };
        }
        match &fast_prog {
            FastProg::Identity => {
                last = Some(v.truthy());
                match (&v, o.raw) {
                    (J::Str(s), true) => out.push_str(s),
                    _ => dump(out, &v, indent, 0, o.sort_keys),
                }
                if !o.join {
                    out.push('\n');
                }
                if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                    if !io.write(1, out.as_bytes()) {
                        return (false, unwrap_obj(v));
                    }
                    out.clear();
                    if o.unbuffered {
                        crate::shell::flush_out();
                    }
                }
                last_err = false;
                return (true, unwrap_obj(v));
            }
            FastProg::ToEntries if matches!(v, J::Obj(_) | J::Arr(_)) => {
                last = Some(true);
                match &v {
                    J::Obj(obj) => {
                        if obj.is_empty() {
                            out.push_str("[]");
                        } else {
                            out.push('[');
                            for (idx, (k, val)) in obj.iter().enumerate() {
                                if idx > 0 {
                                    out.push(',');
                                }
                                newline(out, indent, 1);
                                out.push('{');
                                newline(out, indent, 2);
                                out.push_str(if indent.is_some() { "\"key\": " } else { "\"key\":" });
                                put_str(out, k);
                                out.push(',');
                                newline(out, indent, 2);
                                out.push_str(if indent.is_some() { "\"value\": " } else { "\"value\":" });
                                dump(out, val, indent, 2, o.sort_keys);
                                newline(out, indent, 1);
                                out.push('}');
                            }
                            newline(out, indent, 0);
                            out.push(']');
                        }
                    }
                    J::Arr(arr) => {
                        if arr.is_empty() {
                            out.push_str("[]");
                        } else {
                            out.push('[');
                            for (idx, val) in arr.iter().enumerate() {
                                if idx > 0 {
                                    out.push(',');
                                }
                                newline(out, indent, 1);
                                out.push('{');
                                newline(out, indent, 2);
                                out.push_str(if indent.is_some() { "\"key\": " } else { "\"key\":" });
                                push_i64_fast(out, idx as i64);
                                out.push(',');
                                newline(out, indent, 2);
                                out.push_str(if indent.is_some() { "\"value\": " } else { "\"value\":" });
                                dump(out, val, indent, 2, o.sort_keys);
                                newline(out, indent, 1);
                                out.push('}');
                            }
                            newline(out, indent, 0);
                            out.push(']');
                        }
                    }
                    _ => unreachable!(),
                }
                if !o.join {
                    out.push('\n');
                }
                if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                    if !io.write(1, out.as_bytes()) {
                        return (false, unwrap_obj(v));
                    }
                    out.clear();
                    if o.unbuffered {
                        crate::shell::flush_out();
                    }
                }
                last_err = false;
                return (true, unwrap_obj(v));
            }
            FastProg::Field(ks, _opt) if matches!(v, J::Obj(_) | J::Null) => {
                let r = match &v {
                    J::Obj(obj) => obj.get(ks).unwrap_or(J_NULL),
                    J::Null => J_NULL,
                    _ => unreachable!(),
                };
                last = Some(r.truthy());
                match (r, o.raw) {
                    (J::Str(s), true) => out.push_str(s),
                    _ => dump(out, r, indent, 0, o.sort_keys),
                }
                if !o.join {
                    out.push('\n');
                }
                if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                    if !io.write(1, out.as_bytes()) {
                        return (false, unwrap_obj(v));
                    }
                    out.clear();
                    if o.unbuffered {
                        crate::shell::flush_out();
                    }
                }
                last_err = false;
                return (true, unwrap_obj(v));
            }
            FastProg::SelectField(pred, ks, _opt) if matches!(v, J::Obj(_) | J::Null) => {
                let pred_res = if mode == RunMode::PreFiltered {
                    Some(Ok(true))
                } else {
                    eval_pred_fast(pred, &v)
                };
                match pred_res {
                    Some(Ok(true)) => {
                        let r = match &v {
                            J::Obj(obj) => obj.get(ks).unwrap_or(J_NULL),
                            J::Null => J_NULL,
                            _ => unreachable!(),
                        };
                        last = Some(r.truthy());
                        match (r, o.raw) {
                            (J::Str(s), true) => out.push_str(s),
                            _ => dump(out, r, indent, 0, o.sort_keys),
                        }
                        if !o.join {
                            out.push('\n');
                        }
                        if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                            if !io.write(1, out.as_bytes()) {
                                return (false, unwrap_obj(v));
                            }
                            out.clear();
                            if o.unbuffered {
                                crate::shell::flush_out();
                            }
                        }
                        last_err = false;
                        return (true, unwrap_obj(v));
                    }
                    Some(Ok(false)) => {
                        last_err = false;
                        return (true, unwrap_obj(v));
                    }
                    Some(Err(e)) => {
                        errw_flush(io, out);
                        let loc = loc_fn();
                        io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                        last_err = true;
                        return (true, unwrap_obj(v));
                    }
                    None => {}
                }
            }
            FastProg::StrInterp(pred_opt, iparts) if matches!(v, J::Obj(_) | J::Null) => {
                let mut ok_pred = true;
                if mode != RunMode::PreFiltered {
                    if let Some(pred) = pred_opt {
                        match eval_pred_fast(pred, &v) {
                            Some(Ok(true)) => {}
                            Some(Ok(false)) => {
                                last_err = false;
                                return (true, unwrap_obj(v));
                            }
                            Some(Err(e)) => {
                                errw_flush(io, out);
                                let loc = loc_fn();
                                io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                                last_err = true;
                                return (true, unwrap_obj(v));
                            }
                            None => ok_pred = false,
                        }
                    }
                }
                if ok_pred {
                    last = Some(true);
                    if o.raw {
                        for p in iparts {
                            match p {
                                FastInterpPart::Lit(s) => out.push_str(s),
                                FastInterpPart::Field(fk) => {
                                    let val_ref = match &v {
                                        J::Obj(obj) => obj.get(fk).unwrap_or(J_NULL),
                                        J::Null => J_NULL,
                                        _ => unreachable!(),
                                    };
                                    match val_ref {
                                        J::Str(s) => out.push_str(s),
                                        other => dump(out, other, None, 0, false),
                                    }
                                }
                            }
                        }
                    } else {
                        let mut tmp = String::with_capacity(64);
                        for p in iparts {
                            match p {
                                FastInterpPart::Lit(s) => tmp.push_str(s),
                                FastInterpPart::Field(fk) => {
                                    let val_ref = match &v {
                                        J::Obj(obj) => obj.get(fk).unwrap_or(J_NULL),
                                        J::Null => J_NULL,
                                        _ => unreachable!(),
                                    };
                                    match val_ref {
                                        J::Str(s) => tmp.push_str(s),
                                        other => dump(&mut tmp, other, None, 0, false),
                                    }
                                }
                            }
                        }
                        put_str(out, &tmp);
                    }
                    if !o.join {
                        out.push('\n');
                    }
                    if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                        if !io.write(1, out.as_bytes()) {
                            return (false, unwrap_obj(v));
                        }
                        out.clear();
                        if o.unbuffered {
                            crate::shell::flush_out();
                        }
                    }
                    last_err = false;
                    return (true, unwrap_obj(v));
                }
            }
            FastProg::RowFmt(pred_opt, ref rfields, is_csv) if matches!(v, J::Obj(_) | J::Null) => {
                let is_csv = *is_csv;
                let mut ok_pred = true;
                if mode != RunMode::PreFiltered {
                    if let Some(pred) = pred_opt {
                        match eval_pred_fast(pred, &v) {
                            Some(Ok(true)) => {}
                            Some(Ok(false)) => {
                                last_err = false;
                                return (true, unwrap_obj(v));
                            }
                            Some(Err(e)) => {
                                errw_flush(io, out);
                                let loc = loc_fn();
                                io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                                last_err = true;
                                return (true, unwrap_obj(v));
                            }
                            None => ok_pred = false,
                        }
                    }
                }
                if ok_pred {
                    let all_scalar = rfields.iter().all(|&fk| {
                        let vr = match &v {
                            J::Obj(obj) => obj.get(fk).unwrap_or(J_NULL),
                            J::Null => J_NULL,
                            _ => unreachable!(),
                        };
                        !matches!(vr, J::Arr(_) | J::Obj(_))
                    });
                    if all_scalar {
                        last = Some(true);
                        let write_row = |dst: &mut String| {
                            let sep = if is_csv { ',' } else { '\t' };
                            for (idx, &fk) in rfields.iter().enumerate() {
                                if idx > 0 {
                                    dst.push(sep);
                                }
                                let vr = match &v {
                                    J::Obj(obj) => obj.get(fk).unwrap_or(J_NULL),
                                    J::Null => J_NULL,
                                    _ => unreachable!(),
                                };
                                match vr {
                                    J::Null => {}
                                    J::Bool(_) | J::Num(..) => dump(dst, vr, None, 0, false),
                                    J::Str(st) if is_csv => {
                                        dst.push('"');
                                        if memchr::memchr(b'"', st.as_bytes()).is_none() {
                                            dst.push_str(st);
                                        } else {
                                            for ch in st.chars() {
                                                if ch == '"' { dst.push_str("\"\""); } else { dst.push(ch); }
                                            }
                                        }
                                        dst.push('"');
                                    }
                                    J::Str(st) => {
                                        if !st.as_bytes().iter().any(|&b| matches!(b, b'\\' | b'\t' | b'\r' | b'\n')) {
                                            dst.push_str(st);
                                        } else {
                                            for ch in st.chars() {
                                                match ch {
                                                    '\\' => dst.push_str("\\\\"),
                                                    '\t' => dst.push_str("\\t"),
                                                    '\r' => dst.push_str("\\r"),
                                                    '\n' => dst.push_str("\\n"),
                                                    _ => dst.push(ch),
                                                }
                                            }
                                        }
                                    }
                                    _ => unreachable!(),
                                }
                            }
                        };
                        if o.raw {
                            write_row(out);
                        } else {
                            let mut tmp = String::with_capacity(64);
                            write_row(&mut tmp);
                            put_str(out, &tmp);
                        }
                        if !o.join {
                            out.push('\n');
                        }
                        if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                            if !io.write(1, out.as_bytes()) {
                                return (false, unwrap_obj(v));
                            }
                            out.clear();
                            if o.unbuffered {
                                crate::shell::flush_out();
                            }
                        }
                        last_err = false;
                        return (true, unwrap_obj(v));
                    }
                }
            }
            FastProg::ObjProj(pred_opt, fields)
                if matches!(v, J::Obj(_) | J::Null)
                    && fields.iter().all(|(_, vf)| {
                        matches!(vf, FastObjVal::Identity | FastObjVal::Lit(_) | FastObjVal::Field(_))
                    }) =>
            {
                let mut ok_pred = true;
                if mode != RunMode::PreFiltered {
                    if let Some(pred) = pred_opt {
                        match eval_pred_fast(pred, &v) {
                            Some(Ok(true)) => {}
                            Some(Ok(false)) => {
                                last_err = false;
                                return (true, unwrap_obj(v));
                            }
                            Some(Err(e)) => {
                                errw_flush(io, out);
                                let loc = loc_fn();
                                io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                                last_err = true;
                                return (true, unwrap_obj(v));
                            }
                            None => ok_pred = false,
                        }
                    }
                }
                if ok_pred {
                    last = Some(true);
                    if fields.is_empty() {
                        out.push_str("{}");
                    } else {
                        out.push('{');
                        for (idx, (k, vf)) in fields.iter().enumerate() {
                            if idx > 0 {
                                out.push(',');
                            }
                            newline(out, indent, 1);
                            put_str(out, k);
                            out.push(':');
                            if indent.is_some() {
                                out.push(' ');
                            }
                            let val_ref: &J = match vf {
                                FastObjVal::Identity => &v,
                                FastObjVal::Lit(j) => j,
                                FastObjVal::Field(fk) => match &v {
                                    J::Obj(obj) => obj.get(fk).unwrap_or(J_NULL),
                                    J::Null => J_NULL,
                                    _ => unreachable!(),
                                },
                                _ => unreachable!(),
                            };
                            dump(out, val_ref, indent, 1, false);
                        }
                        newline(out, indent, 0);
                        out.push('}');
                    }
                    if !o.join {
                        out.push('\n');
                    }
                    if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                        if !io.write(1, out.as_bytes()) {
                            return (false, unwrap_obj(v));
                        }
                        out.clear();
                        if o.unbuffered {
                            crate::shell::flush_out();
                        }
                    }
                    last_err = false;
                    return (true, unwrap_obj(v));
                }
            }
            _ => {}
        }
        let r = eval(&prog, &v, &env, &mut |r| {
            emit_val(&r, out)?;
            last = Some(r.truthy());
            if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                if !io.write(1, out.as_bytes()) {
                    return Err(JE { msg: String::new(), pass: u32::MAX, val: None });
                }
                out.clear();
                if o.unbuffered {
                    crate::shell::flush_out();
                }
            }
            Ok(())
        });
        match r {
            Ok(()) => {
                last_err = false;
                (true, unwrap_obj(v))
            }
            Err(e) if e.pass == u32::MAX => (false, unwrap_obj(v)),
            Err(e) if e.pass == JQ_HALT_PASS => {
                if !e.msg.is_empty() {
                    if !is_mem_out { errw_flush(io, out); }
                    io.write(2, e.msg.as_bytes());
                }
                let code = match e.val { Some(J::Num(n, _)) => n as i32, _ => 0 };
                halt_code = Some(code);
                (false, unwrap_obj(v))
            }
            Err(e) => {
                if !is_mem_out { errw_flush(io, out); }
                let loc = loc_fn();
                io.errf(format_args!("jq: error (at {}): {}\n", loc, e.msg));
                last_err = true;
                (true, unwrap_obj(v))
            }
        }
    };
    let mut parse_failed = false;
    if jq_uses_input(&prog) && !o.slurp {
        let mut q = std::collections::VecDeque::new();
        let in_files: Vec<String> = if files.is_empty() { vec!["-".into()] } else { files.clone() };
        for f in &in_files {
            let owned_data: Vec<u8>;
            let data: &[u8] = if is_dev_stdin(f) {
                if let Some(mi) = mem_in {
                    mi
                } else {
                    let mut d = vec![];
                    if let Some(mut h) = io.fds[0].as_deref() {
                        let _ = h.read_to_end(&mut d);
                    }
                    owned_data = d;
                    &owned_data
                }
            } else {
                let p = crate::path::resolve(&cwd, f);
                match std::fs::read(&p) {
                    Ok(d) => {
                        owned_data = d;
                        &owned_data
                    }
                    Err(e) => {
                        if !is_mem_out { errw_flush(io, &mut out); }
                        io.errf(format_args!("jq: error: Could not open file {}: {}\n", f, crate::shell::io_err_text(&e)));
                        open_err = true;
                        continue;
                    }
                }
            };
            if o.raw_input {
                for line in String::from_utf8_lossy(data).split('\n') {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    q.push_back(J::Str(line.into()));
                }
            } else {
                let mut p = Parser::new(data);
                if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
                    p.i = 3;
                }
                loop {
                    p.ws();
                    if p.i >= p.s.len() {
                        break;
                    }
                    match p.value(0) {
                        Ok(v) => q.push_back(v),
                        Err(e) => {
                            errw_flush(io, &mut out);
                            let line = p.line();
                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                            parse_failed = true;
                            break;
                        }
                    }
                }
            }
            if parse_failed {
                break;
            }
        }
        if !parse_failed {
            let first_val = if o.null_input { Some(J::Null) } else { q.pop_front() };
            let mut env_inp = env.child();
            env_inp.inputs = Some(Rc::new(std::cell::RefCell::new(q)));
            if let Some(fv) = first_val {
                let r = eval(&prog, &fv, &env_inp, &mut |r| {
                    emit_val(&r, &mut out)?;
                    last = Some(r.truthy());
                    if !is_mem_out && (o.unbuffered || out.len() > 64 * 1024) {
                        if !io.write(1, out.as_bytes()) {
                            return Err(JE { msg: String::new(), pass: u32::MAX, val: None });
                        }
                        out.clear();
                        if o.unbuffered {
                            crate::shell::flush_out();
                        }
                    }
                    Ok(())
                });
                match r {
                    Ok(()) => last_err = false,
                    Err(e) if e.pass == u32::MAX => broken = true,
                    Err(e) if e.pass == JQ_HALT_PASS => {
                        if !e.msg.is_empty() {
                            if !is_mem_out { errw_flush(io, &mut out); }
                            io.write(2, e.msg.as_bytes());
                        }
                        halt_code = Some(match e.val { Some(J::Num(n, _)) => n as i32, _ => 0 });
                    }
                    Err(e) => {
                        if !is_mem_out { errw_flush(io, &mut out); }
                        io.errf(format_args!("jq: error (at <stdin>): {}\n", e.msg));
                        last_err = true;
                    }
                }
            }
        }
    } else if o.null_input {
        broken = !run_one(J::Null, &|| "<unknown>".to_string(), &mut out, RunMode::Normal).0;
    } else {
        let stdin_only = files.is_empty();
        if stdin_only {
            files.push("-".into());
        }
        let mut all = vec![];
        // Streaming accumulators for `SlurpFast` (zero per-record `JObj` / `Vec<J>` allocation).
        let mut sf_add_num_sum = 0.0f64;
        let mut sf_add_has_num = false;
        let mut sf_add_gen: Option<J> = None;
        let mut sf_gb_str: rustc_hash::FxHashMap<Rc<str>, usize> = rustc_hash::FxHashMap::default();
        let mut sf_gb_other: Vec<(J, usize)> = Vec::new();
        struct GroupAggSlot {
            count: usize,
            num_acc: [f64; MAX_GROUP_AGGS],
            has_num: [bool; MAX_GROUP_AGGS],
            gen: [Option<J>; MAX_GROUP_AGGS],
        }
        impl GroupAggSlot {
            fn new() -> Self {
                Self {
                    count: 0,
                    num_acc: [0.0; MAX_GROUP_AGGS],
                    has_num: [false; MAX_GROUP_AGGS],
                    gen: [const { None }; MAX_GROUP_AGGS],
                }
            }
            fn add_val_at(&mut self, si: usize, op: GroupAggOp<'_>, val_opt: Option<&J>, err_out: &mut Option<String>) {
                match op {
                    GroupAggOp::MapAdd(_) => match val_opt {
                        None | Some(J::Null) => {}
                        Some(J::Num(n, _)) if self.gen[si].is_none() => {
                            self.num_acc[si] += *n;
                            self.has_num[si] = true;
                        }
                        Some(other) => {
                            let cur = match self.gen[si].take() {
                                Some(g) => g,
                                None if self.has_num[si] => J::num(self.num_acc[si]),
                                None => J::Null,
                            };
                            match arith("+", &cur, other) {
                                Ok(nv) => self.gen[si] = Some(nv),
                                Err(e) => *err_out = Some(e),
                            }
                        }
                    },
                    GroupAggOp::MapMax(_) | GroupAggOp::MapMin(_) => {
                        let is_max = matches!(op, GroupAggOp::MapMax(_));
                        if self.gen[si].is_none() {
                            if let Some(J::Num(n, None)) = val_opt {
                                if !n.is_nan() {
                                    if !self.has_num[si] {
                                        self.num_acc[si] = *n;
                                        self.has_num[si] = true;
                                    } else if (is_max && *n >= self.num_acc[si])
                                        || (!is_max && *n < self.num_acc[si])
                                    {
                                        self.num_acc[si] = *n;
                                    }
                                    return;
                                }
                            }
                            if self.has_num[si] {
                                self.gen[si] = Some(J::num(self.num_acc[si]));
                            }
                        }
                        let val = val_opt.unwrap_or(&J::Null);
                        match &mut self.gen[si] {
                            None => self.gen[si] = Some(val.clone()),
                            Some(best) => {
                                let ord = cmp(val, best);
                                if (is_max && !ord.is_lt()) || (!is_max && ord.is_lt()) {
                                    *best = val.clone();
                                }
                            }
                        }
                    }
                }
            }
            fn add_vals(&mut self, obj: &JObj, aggs: &[GroupAggOp<'_>], err_out: &mut Option<String>) {
                self.count += 1;
                for (si, &op) in aggs.iter().enumerate() {
                    if err_out.is_some() {
                        break;
                    }
                    self.add_val_at(si, op, obj.get(op.field()), err_out);
                }
            }
            fn add_null_rec(&mut self, aggs: &[GroupAggOp<'_>], err_out: &mut Option<String>) {
                self.count += 1;
                for (si, &op) in aggs.iter().enumerate() {
                    if err_out.is_some() {
                        break;
                    }
                    self.add_val_at(si, op, None, err_out);
                }
            }
            fn into_vals(self, nfields: usize) -> (usize, Vec<J>) {
                let mut vs = Vec::with_capacity(nfields);
                for si in 0..nfields {
                    let v = match self.gen[si].as_ref() {
                        Some(g) => g.clone(),
                        None if self.has_num[si] => J::num(self.num_acc[si]),
                        None => J::Null,
                    };
                    vs.push(v);
                }
                (self.count, vs)
            }
        }
        let mut sf_gba_str: rustc_hash::FxHashMap<Rc<str>, GroupAggSlot> = rustc_hash::FxHashMap::default();
        let mut sf_gba_other: Vec<(J, GroupAggSlot)> = Vec::new();
        let mut sf_ub_num: rustc_hash::FxHashMap<u64, usize> = rustc_hash::FxHashMap::default();
        let mut sf_ub_num_degraded = false;
        let mut sf_ub_null: Option<usize> = None;
        let mut sf_ub_false: Option<usize> = None;
        let mut sf_ub_true: Option<usize> = None;
        let mut sf_ub_arena: Vec<u8> = Vec::new();
        let mut sf_ub_spans: Vec<(usize, usize)> = Vec::new();
        let mut sf_topk: Vec<(J, usize, Vec<u8>)> = Vec::new();
        let mut sf_topk_worst: usize = 0;
        let mut sf_topk_seq: usize = 0;
        let mut sf_sel_count: usize = 0;
        let mut sf_add_count: usize = 0;
        let mut sf_idx_raw: Option<Vec<u8>> = None;
        let mut sf_mm_best: Option<(J, Vec<u8>)> = None;
        let mut sf_mm_val: Option<J> = None;
        let mut sf_scratch = String::new();
        let mut sf_runtime_err: Option<String> = None;
        let mut inputs = files.iter().peekable();
        let mut used_stdin = false;
        let mut read_source = |f: &str| -> std::io::Result<std::borrow::Cow<'_, [u8]>> {
            if !is_dev_stdin(f) {
                return std::fs::read(crate::path::resolve(&cwd, f)).map(std::borrow::Cow::Owned);
            }
            if std::mem::replace(&mut used_stdin, true) {
                return Ok(std::borrow::Cow::Borrowed(&[]));
            }
            if let Some(bytes) = mem_in {
                return Ok(std::borrow::Cow::Borrowed(bytes));
            }
            let mut bytes = Vec::new();
            if let Some(mut h) = io.fds[0].as_deref() {
                h.read_to_end(&mut bytes)?;
            }
            Ok(std::borrow::Cow::Owned(bytes))
        };
        let mut done = false;
        'files: while let Some(f) = inputs.next() {
            if done { break; }
            let name = if f == "-" { "<stdin>" } else { f.as_str() };
            let mut source = match read_source(f) {
                Ok(bytes) => bytes,
                Err(e) => {
                    if !is_mem_out { errw_flush(io, &mut out); }
                    io.errf(format_args!("jq: error: Could not open file {}: {}\n", f, crate::shell::io_err_text(&e)));
                    open_err = true;
                    continue;
                }
            };
            // After an open error jq finishes just one input request. With
            // slurp that request covers every remaining file.
            let stop_after_value = open_err && !o.slurp;
            if !o.raw_input && inputs.peek().is_some() {
                // Carry incomplete containers and strings across file boundaries.
                let (mut depth, mut quoted, mut escape) = (0usize, false, false);
                let mut start = 0;
                while inputs.peek().is_some() {
                    for &b in &source[start..] {
                        if escape { escape = false; }
                        else if quoted && b == b'\\' { escape = true; }
                        else if b == b'"' { quoted = !quoted; }
                        else if !quoted {
                            match b {
                                b'[' | b'{' => depth += 1,
                                b']' | b'}' => depth = depth.saturating_sub(1),
                                _ => {}
                            }
                        }
                    }
                    if depth == 0 && !quoted { break; }
                    start = source.len();
                    let next = inputs.next().unwrap();
                    match read_source(next) {
                        Ok(bytes) => source.to_mut().extend_from_slice(&bytes),
                        Err(e) => {
                            if !is_mem_out { errw_flush(io, &mut out); }
                            io.errf(format_args!("jq: error: Could not open file {}: {}\n", next, crate::shell::io_err_text(&e)));
                            open_err = true;
                        }
                    }
                }
            }
            let mut data = source.as_ref();
            if stop_after_value {
                if o.raw_input {
                    if let Some(i) = data.iter().position(|&b| b == b'\n') { data = &data[..=i]; }
                    done = !data.is_empty();
                } else {
                    let mut first = Parser::new(data);
                    if data.starts_with(&[0xef,0xbb,0xbf]) { first.i = 3; }
                    if first.skip_value(0).is_ok() {
                        data = &data[..first.i];
                        done = true;
                    }
                }
            }
            let loc_fn = || format!("{}:{}", name, memchr::memchr_iter(b'\n', data).count());
            if o.raw_input {
                let text = String::from_utf8_lossy(data);
                if o.slurp {
                    all.push(J::Str(text.as_ref().into()));
                } else if let Some(ref plan) = raw_split_plan {
                    let s = text.as_ref();
                    let bytes = s.as_bytes();
                    let sep_b = plan.sep.as_bytes();
                    let single_sep = if sep_b.len() == 1 && sep_b[0] < 0x80 { Some(sep_b[0]) } else { None };
                    let sep_finder = if single_sep.is_none() {
                        Some(memchr::memmem::Finder::new(sep_b))
                    } else {
                        None
                    };
                    let mut spans_arr = [(0usize, 0usize); 16];
                    let mut spans_vec: Vec<(usize, usize)> = Vec::new();
                    let mut pos = 0usize;
                    while pos < bytes.len() {
                        let end = memchr::memchr(b'\n', &bytes[pos..]).map_or(bytes.len(), |r| pos + r);
                        let line_end = if end > pos && bytes[end - 1] == b'\r' { end - 1 } else { end };
                        let lb = &bytes[pos..line_end];
                        let n_parts: usize;
                        if plan.needs_all {
                            spans_vec.clear();
                            if !lb.is_empty() {
                                let mut sp = 0usize;
                                if let Some(sb) = single_sep {
                                    loop {
                                        match memchr::memchr(sb, &lb[sp..]) {
                                            Some(rel) => {
                                                spans_vec.push((pos + sp, pos + sp + rel));
                                                sp += rel + 1;
                                            }
                                            None => {
                                                spans_vec.push((pos + sp, line_end));
                                                break;
                                            }
                                        }
                                    }
                                } else {
                                    let fnd = sep_finder.as_ref().unwrap();
                                    loop {
                                        match fnd.find(&lb[sp..]) {
                                            Some(rel) => {
                                                spans_vec.push((pos + sp, pos + sp + rel));
                                                sp += rel + sep_b.len();
                                            }
                                            None => {
                                                spans_vec.push((pos + sp, line_end));
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            n_parts = spans_vec.len();
                        } else {
                            let lim = plan.max_pos + 1;
                            let mut c = 0usize;
                            if !lb.is_empty() {
                                let mut sp = 0usize;
                                if let Some(sb) = single_sep {
                                    while c < lim {
                                        match memchr::memchr(sb, &lb[sp..]) {
                                            Some(rel) => {
                                                spans_arr[c] = (pos + sp, pos + sp + rel);
                                                c += 1;
                                                sp += rel + 1;
                                            }
                                            None => {
                                                spans_arr[c] = (pos + sp, line_end);
                                                c += 1;
                                                break;
                                            }
                                        }
                                    }
                                } else {
                                    let fnd = sep_finder.as_ref().unwrap();
                                    while c < lim {
                                        match fnd.find(&lb[sp..]) {
                                            Some(rel) => {
                                                spans_arr[c] = (pos + sp, pos + sp + rel);
                                                c += 1;
                                                sp += rel + sep_b.len();
                                            }
                                            None => {
                                                spans_arr[c] = (pos + sp, line_end);
                                                c += 1;
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            n_parts = c;
                        }
                        let spans: &[(usize, usize)] = if plan.needs_all { &spans_vec } else { &spans_arr[..n_parts] };
                        if let Some((pidx, lit, negate)) = plan.pred {
                            let resolved = if pidx < 0 { (n_parts as i64) + pidx } else { pidx };
                            let eq = if resolved < 0 || (resolved as usize) >= n_parts {
                                false
                            } else {
                                let (a, b) = spans[resolved as usize];
                                &bytes[a..b] == lit.as_bytes()
                            };
                            if !(eq ^ negate) {
                                let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                pos = if end < bytes.len() { end + 1 } else { bytes.len() };
                                continue;
                            }
                        }
                        let out_mark = out.len();
                        let mut fallback = false;
                        match &plan.body {
                            RawSplitBody::Obj(fields) => {
                                for (kprefix, rval) in fields {
                                    out.push_str(kprefix);
                                    match rval {
                                        RawSplitVal::Lit(j) => dump(&mut out, j, None, 0, false),
                                        RawSplitVal::Field(idx) => {
                                            let resolved = if *idx < 0 {
                                                (n_parts as i64) + *idx
                                            } else {
                                                *idx
                                            };
                                            if resolved < 0 || (resolved as usize) >= n_parts {
                                                out.push_str("null");
                                            } else {
                                                let (a, b) = spans[resolved as usize];
                                                let part = &s[a..b];
                                                if !part.as_bytes().iter().any(|&c| c == b'"' || c == b'\\' || c == 0x7f || c < 0x20) {
                                                    out.push('"');
                                                    out.push_str(part);
                                                    out.push('"');
                                                } else {
                                                    put_str(&mut out, part);
                                                }
                                            }
                                        }
                                        RawSplitVal::FieldToNum(idx) => {
                                            let resolved = if *idx < 0 {
                                                (n_parts as i64) + *idx
                                            } else {
                                                *idx
                                            };
                                            if resolved < 0 || (resolved as usize) >= n_parts {
                                                fallback = true;
                                                break;
                                            }
                                            let (a, b) = spans[resolved as usize];
                                            if is_fast_tonumber_canonical(&bytes[a..b]) {
                                                out.push_str(&s[a..b]);
                                            } else {
                                                fallback = true;
                                                break;
                                            }
                                        }
                                    }
                                }
                                if !fallback {
                                    out.push('}');
                                }
                            }
                            RawSplitBody::RowFmt { cols, is_csv } => {
                                let is_csv = *is_csv;
                                let col_sep = if is_csv { ',' } else { '\t' };
                                for (ci, rval) in cols.iter().enumerate() {
                                    if ci > 0 {
                                        out.push(col_sep);
                                    }
                                    match rval {
                                        RawSplitVal::Lit(j) => match j {
                                            J::Null => {}
                                            J::Bool(_) | J::Num(..) => dump(&mut out, j, None, 0, false),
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
                                                if !st.as_bytes().iter().any(|&c| matches!(c, b'\\' | b'\t' | b'\r' | b'\n')) {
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
                                        RawSplitVal::Field(idx) => {
                                            let resolved = if *idx < 0 {
                                                (n_parts as i64) + *idx
                                            } else {
                                                *idx
                                            };
                                            if resolved >= 0 && (resolved as usize) < n_parts {
                                                let (a, b) = spans[resolved as usize];
                                                let part = &s[a..b];
                                                if is_csv {
                                                    out.push('"');
                                                    if memchr::memchr(b'"', part.as_bytes()).is_none() {
                                                        out.push_str(part);
                                                    } else {
                                                        for ch in part.chars() {
                                                            if ch == '"' { out.push_str("\"\""); } else { out.push(ch); }
                                                        }
                                                    }
                                                    out.push('"');
                                                } else if !part.as_bytes().iter().any(|&c| matches!(c, b'\\' | b'\t' | b'\r' | b'\n')) {
                                                    out.push_str(part);
                                                } else {
                                                    for ch in part.chars() {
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
                                        }
                                        RawSplitVal::FieldToNum(idx) => {
                                            let resolved = if *idx < 0 {
                                                (n_parts as i64) + *idx
                                            } else {
                                                *idx
                                            };
                                            if resolved < 0 || (resolved as usize) >= n_parts {
                                                fallback = true;
                                                break;
                                            }
                                            let (a, b) = spans[resolved as usize];
                                            if is_fast_tonumber_canonical(&bytes[a..b]) {
                                                out.push_str(&s[a..b]);
                                            } else {
                                                fallback = true;
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if fallback {
                            out.truncate(out_mark);
                            let v = J::Str(s[pos..line_end].into());
                            if !run_one(v, &loc_fn, &mut out, RunMode::Normal).0 {
                                broken = true;
                                break 'files;
                            }
                        } else if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                            broken = true;
                            break 'files;
                        }
                        pos = if end < bytes.len() { end + 1 } else { bytes.len() };
                    }
                } else {
                    let s = text.as_ref();
                    let mut pos = 0usize;
                    let bytes = s.as_bytes();
                    while pos < bytes.len() {
                        let end = memchr::memchr(b'\n', &bytes[pos..]).map_or(bytes.len(), |r| pos + r);
                        let line_end = if end > pos && bytes[end - 1] == b'\r' { end - 1 } else { end };
                        let v = J::Str(s[pos..line_end].into());
                        if !run_one(v, &loc_fn, &mut out, RunMode::Normal).0 {
                            broken = true;
                            break 'files;
                        }
                        pos = if end < bytes.len() { end + 1 } else { bytes.len() };
                    }
                }
                continue;
            }
            let mut p = Parser::new(data);
            // a UTF-8 byte order mark is skipped
            if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
                p.i = 3;
            }
            let mut file_last_span: Option<(usize, usize)> = None;
            loop {
                p.ws();
                if p.i >= p.s.len() {
                    if let Some((ls, le)) = file_last_span {
                        sf_idx_raw = Some(data[ls..le].to_vec());
                    }
                    break;
                }
                match &slurp_fast {
                    SlurpFast::Count => {
                        if let Err(e) = p.skip_value(0) {
                            errw_flush(io, &mut out);
                            let line = p.line();
                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                            parse_failed = true;
                            break 'files;
                        }
                        sf_sel_count += 1;
                        continue;
                    }
                    SlurpFast::Index(target_idx) => {
                        let rec_start = p.i;
                        if let Err(e) = p.skip_value(0) {
                            errw_flush(io, &mut out);
                            let line = p.line();
                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                            parse_failed = true;
                            break 'files;
                        }
                        let rec_end = p.i;
                        if *target_idx == -1 {
                            file_last_span = Some((rec_start, rec_end));
                        } else if sf_add_count == (*target_idx as usize) {
                            sf_idx_raw = Some(data[rec_start..rec_end].to_vec());
                        }
                        sf_add_count += 1;
                        continue;
                    }
                    SlurpFast::MapFieldAdd { key: ks, opt, pred }
                    | SlurpFast::MapFieldAvg { key: ks, opt, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let val_res: Result<Option<J>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(J::Str(Rc::<str>::from(sf_scratch.as_str())))),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(kv)),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(kv)
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field(ks).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => J::Null,
                                _ if opt => J::Null,
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    J::Null
                                }
                            }))
                        };
                        match val_res {
                            Ok(None) => continue,
                            Ok(Some(v)) => {
                                sf_add_count += 1;
                                if sf_runtime_err.is_none() {
                                    match v {
                                        J::Null => {}
                                        J::Num(n, _) if sf_add_gen.is_none() => {
                                            sf_add_num_sum += n;
                                            sf_add_has_num = true;
                                        }
                                        other => {
                                            let cur = match sf_add_gen.take() {
                                                Some(g) => g,
                                                None if sf_add_has_num => J::num(sf_add_num_sum),
                                                None => J::Null,
                                            };
                                            match arith("+", &cur, &other) {
                                                Ok(nv) => sf_add_gen = Some(nv),
                                                Err(e) => sf_runtime_err = Some(e),
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::SelectEqFieldAdd(ks, opt, eq_pred, wanted) => {
                        let ks = *ks;
                        let opt = *opt;
                        let val_res = if p.s.get(p.i) == Some(&b'{') {
                            match p.extract_top_fields_eq(wanted, eq_pred) {
                                Ok(ExtractEqRes::Matched(rc)) => {
                                    let fv = rc.get(ks).cloned().unwrap_or(J::Null);
                                    p.recycle_obj(rc);
                                    Ok(Some(fv))
                                }
                                Ok(ExtractEqRes::Fallback(rc)) => {
                                    let res = if eq_pred.matches_obj(&rc) {
                                        Some(rc.get(ks).cloned().unwrap_or(J::Null))
                                    } else {
                                        None
                                    };
                                    p.recycle_obj(rc);
                                    Ok(res)
                                }
                                Ok(ExtractEqRes::Skipped) => Ok(None),
                                Err(e) => Err(e),
                            }
                        } else {
                            p.value(0).map(|v| match v {
                                J::Null => {
                                    if eq_pred.missing_ok() { Some(J::Null) } else { None }
                                }
                                other => {
                                    if sf_runtime_err.is_none() && !opt {
                                        let pk = eq_pred.atoms.first().and_then(|a| std::str::from_utf8(a.key).ok()).unwrap_or("");
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            pk
                                        ));
                                    }
                                    None
                                }
                            })
                        };
                        match val_res {
                            Ok(None) => continue,
                            Ok(Some(v)) => {
                                if sf_runtime_err.is_none() {
                                    match v {
                                        J::Null => {}
                                        J::Num(n, _) if sf_add_gen.is_none() => {
                                            sf_add_num_sum += n;
                                            sf_add_has_num = true;
                                        }
                                        other => {
                                            let cur = match sf_add_gen.take() {
                                                Some(g) => g,
                                                None if sf_add_has_num => J::num(sf_add_num_sum),
                                                None => J::Null,
                                            };
                                            match arith("+", &cur, &other) {
                                                Ok(nv) => sf_add_gen = Some(nv),
                                                Err(e) => sf_runtime_err = Some(e),
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::GroupByAgg { key: ks, aggs, wanted, pred, .. } if !aggs.is_empty() => {
                        let ks = *ks;
                        let rec_start = p.i;
                        if let Some((raw_pred, pred_f)) = pred {
                            let matched_opt = if p.s.get(p.i) == Some(&b'{') {
                                match p.eval_raw_pred_only(raw_pred) {
                                    Ok(m) => m,
                                    Err(e) => {
                                        errw_flush(io, &mut out);
                                        let line = p.line();
                                        let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                        errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                        parse_failed = true;
                                        break 'files;
                                    }
                                }
                            } else {
                                None
                            };
                            match matched_opt {
                                Some(false) => continue,
                                Some(true) => {
                                    p.i = rec_start;
                                }
                                None => {
                                    match p.value(0) {
                                        Ok(v) => {
                                            let mut keep = false;
                                            if sf_runtime_err.is_none() {
                                                if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                                    if cond.truthy() { keep = true; }
                                                    Ok(())
                                                }) {
                                                    sf_runtime_err = Some(e.msg);
                                                }
                                            }
                                            if !keep || sf_runtime_err.is_some() {
                                                continue;
                                            }
                                            match v {
                                                J::Obj(rc) => {
                                                    let kv = rc.get(ks).cloned().unwrap_or(J::Null);
                                                    if let J::Str(s) = kv {
                                                        if let Some(slot) = sf_gba_str.get_mut(s.as_ref()) {
                                                            slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                                        } else {
                                                            let mut slot = GroupAggSlot::new();
                                                            slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                                            sf_gba_str.insert(s, slot);
                                                        }
                                                    } else if let Some((_, slot)) = sf_gba_other.iter_mut().find(|(k, _)| cmp(k, &kv) == std::cmp::Ordering::Equal) {
                                                        slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                                    } else {
                                                        let mut slot = GroupAggSlot::new();
                                                        slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                                        sf_gba_other.push((kv, slot));
                                                    }
                                                }
                                                J::Null => {
                                                    if let Some((_, slot)) = sf_gba_other.iter_mut().find(|(k, _)| matches!(k, J::Null)) {
                                                        slot.add_null_rec(aggs, &mut sf_runtime_err);
                                                    } else {
                                                        let mut slot = GroupAggSlot::new();
                                                        slot.add_null_rec(aggs, &mut sf_runtime_err);
                                                        sf_gba_other.push((J::Null, slot));
                                                    }
                                                }
                                                other => {
                                                    sf_runtime_err = Some(format!(
                                                        "Cannot index {} with string \"{}\"",
                                                        other.kind(),
                                                        ks
                                                    ));
                                                }
                                            }
                                            continue;
                                        }
                                        Err(e) => {
                                            errw_flush(io, &mut out);
                                            let line = p.line();
                                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            }
                        }
                        let rec_res = if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_fields(wanted).map(Ok)
                        } else {
                            p.value(0).map(Err)
                        };
                        match rec_res {
                            Ok(Ok(rc)) => {
                                if sf_runtime_err.is_none() {
                                    let kv = rc.get(ks).cloned().unwrap_or(J::Null);
                                    if let J::Str(s) = kv {
                                        if let Some(slot) = sf_gba_str.get_mut(s.as_ref()) {
                                            slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                        } else {
                                            let mut slot = GroupAggSlot::new();
                                            slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                            sf_gba_str.insert(s, slot);
                                        }
                                    } else if let Some((_, slot)) = sf_gba_other.iter_mut().find(|(k, _)| cmp(k, &kv) == std::cmp::Ordering::Equal) {
                                        slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                    } else {
                                        let mut slot = GroupAggSlot::new();
                                        slot.add_vals(&rc, aggs, &mut sf_runtime_err);
                                        sf_gba_other.push((kv, slot));
                                    }
                                }
                                p.recycle_obj(rc);
                                continue;
                            }
                            Ok(Err(other)) => {
                                if sf_runtime_err.is_none() {
                                    if matches!(other, J::Null) {
                                        if let Some((_, slot)) = sf_gba_other.iter_mut().find(|(k, _)| matches!(k, J::Null)) {
                                            slot.add_null_rec(aggs, &mut sf_runtime_err);
                                        } else {
                                            let mut slot = GroupAggSlot::new();
                                            slot.add_null_rec(aggs, &mut sf_runtime_err);
                                            sf_gba_other.push((J::Null, slot));
                                        }
                                    } else {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::GroupByAgg { key: ks, pred, .. } => {
                        let ks = *ks;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(None)) => {
                                if sf_runtime_err.is_none() {
                                    if let Some(c) = sf_gb_str.get_mut(sf_scratch.as_str()) {
                                        *c += 1;
                                    } else {
                                        sf_gb_str.insert(Rc::<str>::from(sf_scratch.as_str()), 1);
                                    }
                                }
                                continue;
                            }
                            Ok(Some(Some(kv))) => {
                                if sf_runtime_err.is_none() {
                                    if let J::Str(s) = kv {
                                        if let Some(c) = sf_gb_str.get_mut(s.as_ref()) {
                                            *c += 1;
                                        } else {
                                            sf_gb_str.insert(s, 1);
                                        }
                                    } else if let Some((_, c)) = sf_gb_other.iter_mut().find(|(k, _)| cmp(k, &kv) == std::cmp::Ordering::Equal) {
                                        *c += 1;
                                    } else {
                                        sf_gb_other.push((kv, 1));
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::MapFieldUnique { key: ks, opt, pred }
                    | SlurpFast::MapFieldUniqueLen { key: ks, opt, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                _ if opt => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(None)) => {
                                if sf_runtime_err.is_none() {
                                    if !sf_gb_str.contains_key(sf_scratch.as_str()) {
                                        sf_gb_str.insert(Rc::<str>::from(sf_scratch.as_str()), 1);
                                    }
                                }
                                continue;
                            }
                            Ok(Some(Some(kv))) => {
                                if sf_runtime_err.is_none() {
                                    match kv {
                                        J::Str(s) => {
                                            if !sf_gb_str.contains_key(s.as_ref()) {
                                                sf_gb_str.insert(s, 1);
                                            }
                                        }
                                        J::Num(f, None) if f.is_finite() && !sf_ub_num_degraded => {
                                            let bits = (if f == 0.0 { 0.0 } else { f }).to_bits();
                                            sf_ub_num.entry(bits).or_insert(1);
                                        }
                                        other => {
                                            if matches!(other, J::Num(..)) && !sf_ub_num_degraded {
                                                for (bits, c) in sf_ub_num.drain() {
                                                    sf_gb_other.push((J::num(f64::from_bits(bits)), c));
                                                }
                                                sf_ub_num_degraded = true;
                                            }
                                            if !sf_gb_other.iter().any(|(k, _)| cmp(k, &other) == std::cmp::Ordering::Equal) {
                                                sf_gb_other.push((other, 1));
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::UniqueByField { key: ks, opt, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let rec_start = p.i;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                _ if opt => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        let rec_end = p.i;
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(k_opt)) => {
                                if sf_runtime_err.is_none() {
                                    let push_rec = |arena: &mut Vec<u8>, spans: &mut Vec<(usize, usize)>| -> usize {
                                        let ridx = spans.len();
                                        let a0 = arena.len();
                                        arena.extend_from_slice(&data[rec_start..rec_end]);
                                        spans.push((a0, arena.len()));
                                        ridx
                                    };
                                    match k_opt {
                                        None => {
                                            if !sf_gb_str.contains_key(sf_scratch.as_str()) {
                                                let ridx = push_rec(&mut sf_ub_arena, &mut sf_ub_spans);
                                                sf_gb_str.insert(Rc::<str>::from(sf_scratch.as_str()), ridx);
                                            }
                                        }
                                        Some(J::Str(s)) => {
                                            if !sf_gb_str.contains_key(s.as_ref()) {
                                                let ridx = push_rec(&mut sf_ub_arena, &mut sf_ub_spans);
                                                sf_gb_str.insert(s, ridx);
                                            }
                                        }
                                        Some(J::Null) => {
                                            if sf_ub_null.is_none() {
                                                sf_ub_null = Some(push_rec(&mut sf_ub_arena, &mut sf_ub_spans));
                                            }
                                        }
                                        Some(J::Bool(false)) => {
                                            if sf_ub_false.is_none() {
                                                sf_ub_false = Some(push_rec(&mut sf_ub_arena, &mut sf_ub_spans));
                                            }
                                        }
                                        Some(J::Bool(true)) => {
                                            if sf_ub_true.is_none() {
                                                sf_ub_true = Some(push_rec(&mut sf_ub_arena, &mut sf_ub_spans));
                                            }
                                        }
                                        Some(J::Num(f, None)) if f.is_finite() && !sf_ub_num_degraded => {
                                            let bits = (if f == 0.0 { 0.0 } else { f }).to_bits();
                                            if !sf_ub_num.contains_key(&bits) {
                                                let ridx = push_rec(&mut sf_ub_arena, &mut sf_ub_spans);
                                                sf_ub_num.insert(bits, ridx);
                                            }
                                        }
                                        Some(other) => {
                                            if matches!(other, J::Num(..)) && !sf_ub_num_degraded {
                                                for (bits, ridx) in sf_ub_num.drain() {
                                                    sf_gb_other.push((J::num(f64::from_bits(bits)), ridx));
                                                }
                                                sf_ub_num_degraded = true;
                                            }
                                            if !sf_gb_other.iter().any(|(k, _)| cmp(k, &other) == std::cmp::Ordering::Equal) {
                                                let ridx = push_rec(&mut sf_ub_arena, &mut sf_ub_spans);
                                                sf_gb_other.push((other, ridx));
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::SortByFieldSlice { key: ks, opt, take_last, reverse_out: _, limit, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let take_last = *take_last;
                        let limit = *limit;
                        let rec_start = p.i;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                _ if opt => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        let rec_end = p.i;
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(k_opt)) => {
                                if sf_runtime_err.is_none() && limit > 0 {
                                    let seq = sf_topk_seq;
                                    sf_topk_seq += 1;
                                    let cmp_rec = |a: &(J, usize, Vec<u8>), b: &(J, usize, Vec<u8>)| {
                                        cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1))
                                    };
                                    if sf_topk.len() < limit {
                                        let kv = match k_opt {
                                            Some(v) => v,
                                            None => J::Str(Rc::<str>::from(sf_scratch.as_str())),
                                        };
                                        sf_topk.push((kv, seq, data[rec_start..rec_end].to_vec()));
                                        if sf_topk.len() == limit {
                                            let mut wi = 0usize;
                                            for idx in 1..sf_topk.len() {
                                                let ord = cmp_rec(&sf_topk[idx], &sf_topk[wi]);
                                                if (take_last && ord == std::cmp::Ordering::Less)
                                                    || (!take_last && ord == std::cmp::Ordering::Greater)
                                                {
                                                    wi = idx;
                                                }
                                            }
                                            sf_topk_worst = wi;
                                        }
                                    } else {
                                        let w = &sf_topk[sf_topk_worst];
                                        let ord = match &k_opt {
                                            Some(kv) => cmp(kv, &w.0).then_with(|| seq.cmp(&w.1)),
                                            None => {
                                                let o = match &w.0 {
                                                    J::Str(ws) => sf_scratch.as_bytes().cmp(ws.as_bytes()),
                                                    J::Null | J::Bool(_) | J::Num(..) => std::cmp::Ordering::Greater,
                                                    J::Arr(_) | J::Obj(_) => std::cmp::Ordering::Less,
                                                };
                                                o.then_with(|| seq.cmp(&w.1))
                                            }
                                        };
                                        let better = if take_last {
                                            ord == std::cmp::Ordering::Greater
                                        } else {
                                            ord == std::cmp::Ordering::Less
                                        };
                                        if better {
                                            let kv = match k_opt {
                                                Some(v) => v,
                                                None => J::Str(Rc::<str>::from(sf_scratch.as_str())),
                                            };
                                            sf_topk[sf_topk_worst] = (kv, seq, data[rec_start..rec_end].to_vec());
                                            let mut wi = 0usize;
                                            for idx in 1..sf_topk.len() {
                                                let o2 = cmp_rec(&sf_topk[idx], &sf_topk[wi]);
                                                if (take_last && o2 == std::cmp::Ordering::Less)
                                                    || (!take_last && o2 == std::cmp::Ordering::Greater)
                                                {
                                                    wi = idx;
                                                }
                                            }
                                            sf_topk_worst = wi;
                                        }
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::MinMaxByField { key: ks, opt, is_max, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let is_max = *is_max;
                        let rec_start = p.i;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                _ if opt => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        let rec_end = p.i;
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(k_opt)) => {
                                if sf_runtime_err.is_none() {
                                    let replace = match &sf_mm_best {
                                        None => true,
                                        Some((best_k, _)) => {
                                            let ord = match &k_opt {
                                                Some(kv) => cmp(kv, best_k),
                                                None => match best_k {
                                                    J::Str(bs) => sf_scratch.as_bytes().cmp(bs.as_bytes()),
                                                    J::Null | J::Bool(_) | J::Num(..) => std::cmp::Ordering::Greater,
                                                    J::Arr(_) | J::Obj(_) => std::cmp::Ordering::Less,
                                                },
                                            };
                                            (is_max && !ord.is_lt()) || (!is_max && ord.is_lt())
                                        }
                                    };
                                    if replace {
                                        let kv = match k_opt {
                                            Some(v) => v,
                                            None => J::Str(Rc::<str>::from(sf_scratch.as_str())),
                                        };
                                        sf_mm_best = Some((kv, data[rec_start..rec_end].to_vec()));
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::MapFieldMinMax { key: ks, opt, is_max, pred } => {
                        let ks = *ks;
                        let opt = *opt;
                        let is_max = *is_max;
                        let key_res: Result<Option<Option<J>>, String> = if let Some((raw_pred, pred_f)) = pred {
                            let fast_res = if p.s.get(p.i) == Some(&b'{') {
                                p.extract_top_field_str_or_val_with_pred(ks.as_bytes(), raw_pred, &mut sf_scratch)
                            } else {
                                Ok(PredKeyRes::Fallback)
                            };
                            match fast_res {
                                Ok(PredKeyRes::Skipped) => Ok(None),
                                Ok(PredKeyRes::MatchedStr) => Ok(Some(None)),
                                Ok(PredKeyRes::MatchedVal(kv)) => Ok(Some(Some(kv))),
                                Ok(PredKeyRes::Fallback) => p.value(0).map(|v| {
                                    let mut keep = false;
                                    if sf_runtime_err.is_none() {
                                        if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                            if cond.truthy() { keep = true; }
                                            Ok(())
                                        }) {
                                            sf_runtime_err = Some(e.msg);
                                        }
                                    }
                                    if !keep {
                                        return None;
                                    }
                                    let kv = match v {
                                        J::Obj(rc) => rc.get(ks).cloned().unwrap_or(J::Null),
                                        J::Null => J::Null,
                                        _ if opt => J::Null,
                                        other => {
                                            if sf_runtime_err.is_none() {
                                                sf_runtime_err = Some(format!(
                                                    "Cannot index {} with string \"{}\"",
                                                    other.kind(),
                                                    ks
                                                ));
                                            }
                                            J::Null
                                        }
                                    };
                                    Some(Some(kv))
                                }),
                                Err(e) => Err(e),
                            }
                        } else if p.s.get(p.i) == Some(&b'{') {
                            p.extract_top_field_str_or_val(ks, &mut sf_scratch).map(Some)
                        } else {
                            p.value(0).map(|v| Some(match v {
                                J::Null => Some(J::Null),
                                _ if opt => Some(J::Null),
                                other => {
                                    if sf_runtime_err.is_none() {
                                        sf_runtime_err = Some(format!(
                                            "Cannot index {} with string \"{}\"",
                                            other.kind(),
                                            ks
                                        ));
                                    }
                                    Some(J::Null)
                                }
                            }))
                        };
                        match key_res {
                            Ok(None) => continue,
                            Ok(Some(k_opt)) => {
                                if sf_runtime_err.is_none() {
                                    let replace = match &sf_mm_val {
                                        None => true,
                                        Some(best_k) => {
                                            let ord = match &k_opt {
                                                Some(kv) => cmp(kv, best_k),
                                                None => match best_k {
                                                    J::Str(bs) => sf_scratch.as_bytes().cmp(bs.as_bytes()),
                                                    J::Null | J::Bool(_) | J::Num(..) => std::cmp::Ordering::Greater,
                                                    J::Arr(_) | J::Obj(_) => std::cmp::Ordering::Less,
                                                },
                                            };
                                            (is_max && !ord.is_lt()) || (!is_max && ord.is_lt())
                                        }
                                    };
                                    if replace {
                                        let kv = match k_opt {
                                            Some(v) => v,
                                            None => J::Str(Rc::<str>::from(sf_scratch.as_str())),
                                        };
                                        sf_mm_val = Some(kv);
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::SelectCount(raw_pred, pred_f) => {
                        if p.s.get(p.i) == Some(&b'{') {
                            match p.eval_raw_pred_only(raw_pred) {
                                Ok(Some(true)) => {
                                    if sf_runtime_err.is_none() {
                                        sf_sel_count += 1;
                                    }
                                    continue;
                                }
                                Ok(Some(false)) => continue,
                                Ok(None) => {}
                                Err(e) => {
                                    errw_flush(io, &mut out);
                                    let line = p.line();
                                    let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                    errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        match p.value(0) {
                            Ok(v) => {
                                if sf_runtime_err.is_none() {
                                    if let Err(e) = eval(pred_f, &v, &env, &mut |cond| {
                                        if cond.truthy() {
                                            sf_sel_count += 1;
                                        }
                                        Ok(())
                                    }) {
                                        sf_runtime_err = Some(e.msg);
                                    }
                                }
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                    SlurpFast::None => {}
                }
                if p.s.get(p.i) == Some(&b'{') {
                    if !o.slurp {
                        if let FastProg::Field(ks, _opt) = fast_prog {
                            match p.extract_top_field_str_or_val(ks, &mut sf_scratch) {
                                Ok(None) => {
                                    if o.raw {
                                        out.push_str(&sf_scratch);
                                    } else {
                                        put_str(&mut out, &sf_scratch);
                                    }
                                    if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(Some(r)) => {
                                    if !run_one(r, &loc_fn, &mut out, RunMode::Extracted).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::FieldPath(ref path, opt) = fast_prog {
                            match p.extract_nested_field_raw(path, opt, 1, &mut sf_scratch) {
                                Ok(NestedOut::Scratch) => {
                                    if o.raw {
                                        out.push_str(&sf_scratch);
                                    } else {
                                        put_str(&mut out, &sf_scratch);
                                    }
                                    if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(NestedOut::Val(r)) => {
                                    if !run_one(r, &loc_fn, &mut out, RunMode::Extracted).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(NestedOut::Suppress) => {
                                    let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                    continue;
                                }
                                Ok(NestedOut::RuntimeErr(msg)) => {
                                    let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                    continue;
                                }
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::ToEntriesInterp(ref te_parts) = fast_prog {
                            match p.extract_to_entries_interp_raw(te_parts, o.raw, o.join, &mut sf_scratch, &mut out) {
                                Ok(Some(last_t)) => {
                                    let ok = match last_t {
                                        Some(t) => run_one(J::Bool(t), &loc_fn, &mut out, RunMode::RawMulti).0,
                                        None => run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped).0,
                                    };
                                    if !ok {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::FieldIter(ks, _idx_opt, _iter_opt) = fast_prog {
                            match p.extract_field_iter_raw(
                                ks.as_bytes(),
                                o.raw,
                                o.join,
                                indent.is_none() && !o.sort_keys,
                                &mut out,
                            ) {
                                Ok(Some(last_t)) => {
                                    let ok = match last_t {
                                        Some(t) => run_one(J::Bool(t), &loc_fn, &mut out, RunMode::RawMulti).0,
                                        None => run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped).0,
                                    };
                                    if !ok {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::FieldJoin(ks, _opt, sep) = fast_prog {
                            match p.extract_field_join_raw(ks.as_bytes(), sep, o.raw, &mut sf_scratch, &mut out) {
                                Ok(PatchOutcome::Done) => {
                                    if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(PatchOutcome::Fallback) | Ok(PatchOutcome::Skipped) | Ok(PatchOutcome::RuntimeErr(_)) => {}
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::FieldLen(ks, _opt) = fast_prog {
                            match p.extract_field_len_raw(ks.as_bytes()) {
                                Ok(Some(len)) => {
                                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{}", len));
                                    if !run_one(J::Bool(true), &loc_fn, &mut out, RunMode::RawEmitted).0 {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    errw_flush(io, &mut out);
                                    let line = p.line();
                                    let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                    errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if let FastProg::FieldMapScalar(ks, _opt, op) = fast_prog {
                            let saved_i = p.i;
                            match p.extract_top_field_str_or_val(ks, &mut sf_scratch) {
                                Ok(Some(J::Arr(ref arr))) => {
                                    let can_fast = match op {
                                        MapScalarOp::AsciiUpcase | MapScalarOp::AsciiDowncase => {
                                            arr.iter().all(|x| matches!(x, J::Str(_)))
                                        }
                                        MapScalarOp::ToString => true,
                                        MapScalarOp::ToNumber => {
                                            arr.iter().all(|x| matches!(x, J::Num(..)))
                                        }
                                        MapScalarOp::Length => {
                                            arr.iter().all(|x| !matches!(x, J::Bool(_)))
                                        }
                                    };
                                    if can_fast {
                                        if arr.is_empty() {
                                            out.push_str("[]");
                                        } else {
                                            out.push('[');
                                            for (idx, item) in arr.iter().enumerate() {
                                                if idx > 0 {
                                                    out.push(',');
                                                }
                                                newline(&mut out, indent, 1);
                                                match op {
                                                    MapScalarOp::AsciiUpcase => {
                                                        if let J::Str(s) = item {
                                                            put_str_ascii_case(&mut out, s, true);
                                                        }
                                                    }
                                                    MapScalarOp::AsciiDowncase => {
                                                        if let J::Str(s) = item {
                                                            put_str_ascii_case(&mut out, s, false);
                                                        }
                                                    }
                                                    MapScalarOp::ToString => match item {
                                                        J::Str(s) => put_str(&mut out, s),
                                                        other => {
                                                            let mut tmp = String::new();
                                                            dump(&mut tmp, other, None, 0, false);
                                                            put_str(&mut out, &tmp);
                                                        }
                                                    },
                                                    MapScalarOp::ToNumber => {
                                                        dump(&mut out, item, indent, 1, o.sort_keys);
                                                    }
                                                    MapScalarOp::Length => {
                                                        let lv = length(item).unwrap();
                                                        dump(&mut out, &lv, indent, 1, o.sort_keys);
                                                    }
                                                }
                                            }
                                            newline(&mut out, indent, 0);
                                            out.push(']');
                                        }
                                        if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    // Non-fast item (e.g. error or string tonumber): rewind and let general eval handle.
                                    p.i = saved_i;
                                }
                                Ok(_) => {
                                    p.i = saved_i;
                                }
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                        if o.raw {
                            if let FastProg::RowFmt(pred_opt, ref rfields, is_csv) = fast_prog {
                                let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                if pred_opt.is_none() || pr.is_some() {
                                    match p.extract_row_fmt_raw(rfields, is_csv, pr, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::Skipped) => {
                                            let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(msg)) => {
                                            let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) => {}
                                        Err(e) => {
                                            if !is_mem_out { errw_flush(io, &mut out); }
                                            io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            } else if p.valid_utf8 {
                                if let (FastProg::StrInterp(pred_opt, ref iparts), Some(ref plan)) =
                                    (&fast_prog, &str_interp_plan)
                                {
                                    let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                    if pred_opt.is_none() || pr.is_some() {
                                        match p.extract_str_interp_raw(iparts, plan, pr, &mut out) {
                                            Ok(PatchOutcome::Done) => {
                                                if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                    broken = true;
                                                    break 'files;
                                                }
                                                continue;
                                            }
                                            Ok(PatchOutcome::Skipped) => {
                                                let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                                continue;
                                            }
                                            Ok(PatchOutcome::RuntimeErr(msg)) => {
                                                let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                                continue;
                                            }
                                            Ok(PatchOutcome::Fallback) => {}
                                            Err(e) => {
                                                if !is_mem_out { errw_flush(io, &mut out); }
                                                io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                                parse_failed = true;
                                                break 'files;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if indent.is_none() && !o.sort_keys && p.valid_utf8 {
                            match &fast_prog {
                                FastProg::ToEntries => {
                                    match p.extract_to_entries_compact(&mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(msg)) => {
                                            let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) | Ok(PatchOutcome::Skipped) => {}
                                        Err(e) => {
                                            if !is_mem_out { errw_flush(io, &mut out); }
                                            io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                                FastProg::ObjProj(pred_opt, ref fields) => {
                                    if let Some(ref plan) = obj_proj_plan {
                                        let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                        if pred_opt.is_none() || pr.is_some() {
                                            match p.extract_obj_proj_raw(fields, plan, pr, &mut out) {
                                                Ok(PatchOutcome::Done) => {
                                                    if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                        broken = true;
                                                        break 'files;
                                                    }
                                                    continue;
                                                }
                                                Ok(PatchOutcome::Skipped) => {
                                                    let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                                    continue;
                                                }
                                                Ok(PatchOutcome::RuntimeErr(msg)) => {
                                                    let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                                    continue;
                                                }
                                                Ok(PatchOutcome::Fallback) => {}
                                                Err(e) => {
                                                    if !is_mem_out { errw_flush(io, &mut out); }
                                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                                    parse_failed = true;
                                                    break 'files;
                                                }
                                            }
                                        }
                                    }
                                }
                                FastProg::MapValuesNum(op, k, lhs_is_lit) => {
                                    match p.patch_map_values_num_raw(op, *k, *lhs_is_lit, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(msg)) => {
                                            let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) | Ok(PatchOutcome::Skipped) => {}
                                        Err(e) => {
                                            if !is_mem_out { errw_flush(io, &mut out); }
                                            io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        if indent.is_none() && !o.sort_keys {
                            if let FastProg::ArrProj { pred: pred_opt, ref keys, ref len_only, ref ops, ref lits } = fast_prog {
                                let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                if pred_opt.is_none() || pr.is_some() {
                                    match p.extract_arr_proj_compact(keys, len_only, ops, lits, pr, &mut key_spans, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::Skipped) => {
                                            let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(msg)) => {
                                            let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) => {}
                                        Err(e) => {
                                            if !is_mem_out { errw_flush(io, &mut out); }
                                            io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            }
                        }
                        match fast_prog {
                            FastProg::TopKeys { sorted } => {
                                let compact_target = if indent.is_none() { Some(&mut out) } else { None };
                                match p.extract_top_keys_compact(sorted, false, compact_target, &mut key_spans) {
                                    Ok(None) => {
                                        if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    Ok(Some(r)) => {
                                        if !run_one(r, &loc_fn, &mut out, RunMode::Extracted).0 {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    Err(e) => {
                                        if !is_mem_out { errw_flush(io, &mut out); }
                                        io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                        parse_failed = true;
                                        break 'files;
                                    }
                                }
                            }
                            FastProg::TopLen => {
                                match p.extract_top_keys_compact(false, true, None, &mut key_spans) {
                                    Ok(Some(r)) => {
                                        if !run_one(r, &loc_fn, &mut out, RunMode::Extracted).0 {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    Ok(None) => unreachable!(),
                                    Err(e) => {
                                        if !is_mem_out { errw_flush(io, &mut out); }
                                        io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                        parse_failed = true;
                                        break 'files;
                                    }
                                }
                            }
                            _ => {}
                        }
                        if indent.is_none() && !o.sort_keys && p.valid_utf8 {
                            if let FastProg::SelectOnly(_) = fast_prog {
                                if let Some(ref pr) = fast_eq_pred {
                                    match p.extract_select_only_compact(pr, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::Skipped) => {
                                            let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) | Ok(PatchOutcome::RuntimeErr(_)) => {}
                                        Err(e) => {
                                            errw_flush(io, &mut out);
                                            let line = p.line();
                                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            }
                            if let FastProg::UpdateChain(pred_opt, ref steps) = fast_prog {
                                let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                if pred_opt.is_none() || pr.is_some() {
                                    match p.patch_top_object(&patch_touched, patch_touched_mask, steps, pr, &mut patch_slots, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::Skipped) => {
                                            let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(msg)) => {
                                            let _ = run_one(J::Str(msg.into()), &loc_fn, &mut out, RunMode::PatchErr);
                                            continue;
                                        }
                                        Ok(PatchOutcome::Fallback) => {}
                                        Err(e) => {
                                            errw_flush(io, &mut out);
                                            let line = p.line();
                                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            } else if let FastProg::DelFields(pred_opt, _) = fast_prog {
                                let pr = if pred_opt.is_some() { fast_eq_pred.as_ref() } else { None };
                                if pred_opt.is_none() || pr.is_some() {
                                    match p.patch_top_object_del(&patch_touched, patch_touched_mask, pr, &mut patch_slots, &mut out) {
                                        Ok(PatchOutcome::Done) => {
                                            if !run_one(J::Null, &loc_fn, &mut out, RunMode::Patched).0 {
                                                broken = true;
                                                break 'files;
                                            }
                                            continue;
                                        }
                                        Ok(PatchOutcome::Skipped) => {
                                            let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                            continue;
                                        }
                                        Ok(PatchOutcome::RuntimeErr(_)) | Ok(PatchOutcome::Fallback) => {}
                                        Err(e) => {
                                            errw_flush(io, &mut out);
                                            let line = p.line();
                                            let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                            errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                            parse_failed = true;
                                            break 'files;
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(ref wanted) = pruned_keys {
                            if let Some(ref eq_pred) = fast_eq_pred {
                                if indent.is_none() && !o.sort_keys && p.valid_utf8 {
                                    if let FastProg::SelectField(_, ks, _) = fast_prog {
                                        let out_mark = out.len();
                                        match p.extract_select_field_raw(ks.as_bytes(), eq_pred, o.raw, &mut out) {
                                            Ok(Some(Some(truthy))) => {
                                                if !run_one(J::Bool(truthy), &loc_fn, &mut out, RunMode::RawEmitted).0 {
                                                    broken = true;
                                                    break 'files;
                                                }
                                                continue;
                                            }
                                            Ok(Some(None)) => {
                                                let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                                continue;
                                            }
                                            Ok(None) => {
                                                out.truncate(out_mark);
                                            }
                                            Err(e) => {
                                                out.truncate(out_mark);
                                                if !is_mem_out { errw_flush(io, &mut out); }
                                                io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                                parse_failed = true;
                                                break 'files;
                                            }
                                        }
                                    }
                                }
                                match p.extract_top_fields_eq(wanted, eq_pred) {
                                    Ok(ExtractEqRes::Matched(rc)) => {
                                        let (ok, rec) = run_one(J::Obj(rc), &loc_fn, &mut out, RunMode::PreFiltered);
                                        if let Some(jo) = rec {
                                            p.recycle_obj(jo);
                                        }
                                        if !ok {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    Ok(ExtractEqRes::Fallback(rc)) => {
                                        let (ok, rec) = run_one(J::Obj(rc), &loc_fn, &mut out, RunMode::Normal);
                                        if let Some(jo) = rec {
                                            p.recycle_obj(jo);
                                        }
                                        if !ok {
                                            broken = true;
                                            break 'files;
                                        }
                                        continue;
                                    }
                                    Ok(ExtractEqRes::Skipped) => {
                                        let _ = run_one(J::Null, &loc_fn, &mut out, RunMode::Skipped);
                                        continue;
                                    }
                                    Err(e) => {
                                        if !is_mem_out { errw_flush(io, &mut out); }
                                        io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                        parse_failed = true;
                                        break 'files;
                                    }
                                }
                            }
                            match p.extract_top_fields(wanted) {
                                Ok(rc) => {
                                    let (ok, rec) = run_one(J::Obj(rc), &loc_fn, &mut out, RunMode::Normal);
                                    if let Some(jo) = rec {
                                        p.recycle_obj(jo);
                                    }
                                    if !ok {
                                        broken = true;
                                        break 'files;
                                    }
                                    continue;
                                }
                                Err(e) => {
                                    if !is_mem_out { errw_flush(io, &mut out); }
                                    io.errf(format_args!("jq: parse error: {} at line {}\n", e, p.line()));
                                    parse_failed = true;
                                    break 'files;
                                }
                            }
                        }
                    } else if let Some(ref wanted) = slurp_pruned_keys {
                        match p.extract_top_fields(wanted) {
                            Ok(rc) => {
                                all.push(J::Obj(rc));
                                continue;
                            }
                            Err(e) => {
                                errw_flush(io, &mut out);
                                let line = p.line();
                                let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                                errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                                parse_failed = true;
                                break 'files;
                            }
                        }
                    }
                }
                match p.value(0) {
                    Ok(v) => {
                        if o.slurp {
                            all.push(v);
                        } else {
                            let (ok, rec) = run_one(v, &loc_fn, &mut out, RunMode::Normal);
                            if let Some(jo) = rec {
                                p.recycle_obj(jo);
                            }
                            if !ok {
                                broken = true;
                                break 'files;
                            }
                        }
                    }
                    Err(e) => {
                        errw_flush(io, &mut out);
                        let line = p.line();
                        let col = p.i - p.s[..p.i.min(p.s.len())].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
                        errw(&format!("jq: parse error: {} at line {}, column {}\n", e, line, col));
                        parse_failed = true;
                        break 'files;
                    }
                }
            }
        }
        if o.slurp && !parse_failed {
            match &slurp_fast {
                SlurpFast::MapFieldAdd { .. } | SlurpFast::SelectEqFieldAdd(_, _, _, _) => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let res = match sf_add_gen {
                            Some(g) => g,
                            None if sf_add_has_num => J::num(sf_add_num_sum),
                            None => J::Null,
                        };
                        last = Some(res.truthy());
                        match (&res, o.raw) {
                            (J::Str(s), true) => out.push_str(s),
                            _ => dump(&mut out, &res, indent, 0, o.sort_keys),
                        }
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::MapFieldUnique { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let mut uniq: Vec<J> =
                            Vec::with_capacity(sf_gb_str.len() + sf_ub_num.len() + sf_gb_other.len());
                        for (k, _) in sf_gb_str {
                            uniq.push(J::Str(k));
                        }
                        for (bits, _) in sf_ub_num {
                            uniq.push(J::num(f64::from_bits(bits)));
                        }
                        for (k, _) in sf_gb_other {
                            uniq.push(k);
                        }
                        uniq.sort_by(cmp);
                        let res = J::Arr(Rc::new(uniq));
                        last = Some(true);
                        dump(&mut out, &res, indent, 0, o.sort_keys);
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::MapFieldUniqueLen { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let res = J::num((sf_gb_str.len() + sf_ub_num.len() + sf_gb_other.len()) as f64);
                        last = Some(true);
                        dump(&mut out, &res, indent, 0, o.sort_keys);
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::UniqueByField { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let mut ordered_ridxs: Vec<usize> = Vec::with_capacity(sf_ub_spans.len());
                        if let Some(r) = sf_ub_null {
                            ordered_ridxs.push(r);
                        }
                        if let Some(r) = sf_ub_false {
                            ordered_ridxs.push(r);
                        }
                        if let Some(r) = sf_ub_true {
                            ordered_ridxs.push(r);
                        }
                        let mut other_nums: Vec<(J, usize)> = Vec::new();
                        let mut other_high: Vec<(J, usize)> = Vec::new();
                        for (k, r) in sf_gb_other {
                            if k.rank() == 3 {
                                other_nums.push((k, r));
                            } else {
                                other_high.push((k, r));
                            }
                        }
                        if !sf_ub_num_degraded {
                            let mut nums: Vec<(f64, usize)> =
                                sf_ub_num.into_iter().map(|(b, r)| (f64::from_bits(b), r)).collect();
                            nums.sort_by(|a, b| a.0.total_cmp(&b.0));
                            ordered_ridxs.extend(nums.into_iter().map(|(_, r)| r));
                        } else if !other_nums.is_empty() {
                            other_nums.sort_by(|a, b| cmp(&a.0, &b.0));
                            ordered_ridxs.extend(other_nums.into_iter().map(|(_, r)| r));
                        }
                        if !sf_gb_str.is_empty() {
                            let mut strs: Vec<(Rc<str>, usize)> = sf_gb_str.into_iter().collect();
                            strs.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
                            ordered_ridxs.extend(strs.into_iter().map(|(_, r)| r));
                        }
                        if !other_high.is_empty() {
                            other_high.sort_by(|a, b| cmp(&a.0, &b.0));
                            ordered_ridxs.extend(other_high.into_iter().map(|(_, r)| r));
                        }
                        let mut items = Vec::with_capacity(ordered_ridxs.len());
                        if !ordered_ridxs.is_empty() {
                            let mut parse_buf = Vec::with_capacity(sf_ub_arena.len() + ordered_ridxs.len());
                            for ridx in ordered_ridxs {
                                let (a0, a1) = sf_ub_spans[ridx];
                                parse_buf.extend_from_slice(&sf_ub_arena[a0..a1]);
                                parse_buf.push(b'\n');
                            }
                            let mut wp = Parser::new(&parse_buf);
                            loop {
                                wp.ws();
                                if wp.i >= wp.s.len() {
                                    break;
                                }
                                if let Ok(v) = wp.value(0) {
                                    items.push(v);
                                } else {
                                    break;
                                }
                            }
                        }
                        let res = J::Arr(Rc::new(items));
                        last = Some(true);
                        dump(&mut out, &res, indent, 0, o.sort_keys);
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::SortByFieldSlice { reverse_out, .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        sf_topk.sort_by(|a, b| cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
                        if *reverse_out {
                            sf_topk.reverse();
                        }
                        let mut items = Vec::with_capacity(sf_topk.len());
                        for (_, _, raw) in sf_topk {
                            if let Ok(v) = Parser::new(&raw).value(0) {
                                items.push(v);
                            }
                        }
                        let res = J::Arr(Rc::new(items));
                        last = Some(true);
                        dump(&mut out, &res, indent, 0, o.sort_keys);
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::GroupByAgg { key: ks, body, aggs, .. } => {
                    let ks = *ks;
                    let body = *body;
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else if aggs.is_empty() {
                        let mut groups: Vec<(J, usize)> = Vec::with_capacity(sf_gb_str.len() + sf_gb_other.len());
                        for (k, c) in sf_gb_str {
                            groups.push((J::Str(k), c));
                        }
                        groups.extend(sf_gb_other);
                        groups.sort_by(|(a, _), (b, _)| cmp(a, b));
                        let mut mapped = Vec::with_capacity(groups.len());
                        let mut body_err: Option<String> = None;
                        for (k, c) in &groups {
                            match eval_group_agg_body(body, ks, k, *c, &[], &[]) {
                                Ok(v) => mapped.push(v),
                                Err(e) => { body_err = Some(e); break; }
                            }
                        }
                        if let Some(msg) = body_err {
                            errw_flush(io, &mut out);
                            io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                            last_err = true;
                        } else {
                            let res = J::Arr(Rc::new(mapped));
                            last = Some(true);
                            dump(&mut out, &res, indent, 0, o.sort_keys);
                            if !o.join {
                                out.push('\n');
                            }
                            last_err = false;
                        }
                    } else {
                        let nf = aggs.len();
                        let mut groups: Vec<(J, usize, Vec<J>)> = Vec::with_capacity(sf_gba_str.len() + sf_gba_other.len());
                        for (k, slot) in sf_gba_str {
                            let (c, vs) = slot.into_vals(nf);
                            groups.push((J::Str(k), c, vs));
                        }
                        for (k, slot) in sf_gba_other {
                            let (c, vs) = slot.into_vals(nf);
                            groups.push((k, c, vs));
                        }
                        groups.sort_by(|(a, _, _), (b, _, _)| cmp(a, b));
                        let mut mapped = Vec::with_capacity(groups.len());
                        let mut body_err: Option<String> = None;
                        for (k, c, vs) in &groups {
                            match eval_group_agg_body(body, ks, k, *c, aggs, vs) {
                                Ok(v) => mapped.push(v),
                                Err(e) => { body_err = Some(e); break; }
                            }
                        }
                        if let Some(msg) = body_err {
                            errw_flush(io, &mut out);
                            io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                            last_err = true;
                        } else {
                            let res = J::Arr(Rc::new(mapped));
                            last = Some(true);
                            dump(&mut out, &res, indent, 0, o.sort_keys);
                            if !o.join {
                                out.push('\n');
                            }
                            last_err = false;
                        }
                    }
                }
                SlurpFast::MapFieldAvg { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let sum_v = match sf_add_gen {
                            Some(g) => g,
                            None if sf_add_has_num => J::num(sf_add_num_sum),
                            None => J::Null,
                        };
                        match arith("/", &sum_v, &J::num(sf_add_count as f64)) {
                            Ok(res) => {
                                last = Some(res.truthy());
                                match (&res, o.raw) {
                                    (J::Str(s), true) => out.push_str(s),
                                    _ => dump(&mut out, &res, indent, 0, o.sort_keys),
                                }
                                if !o.join {
                                    out.push('\n');
                                }
                                last_err = false;
                            }
                            Err(msg) => {
                                errw_flush(io, &mut out);
                                io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                                last_err = true;
                            }
                        }
                    }
                }
                SlurpFast::MinMaxByField { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let res = match sf_mm_best {
                            Some((_, raw)) => Parser::new(&raw).value(0).unwrap_or(J::Null),
                            None => J::Null,
                        };
                        last = Some(res.truthy());
                        match (&res, o.raw) {
                            (J::Str(s), true) => out.push_str(s),
                            _ => dump(&mut out, &res, indent, 0, o.sort_keys),
                        }
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::MapFieldMinMax { .. } => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let res = sf_mm_val.unwrap_or(J::Null);
                        last = Some(res.truthy());
                        match (&res, o.raw) {
                            (J::Str(s), true) => out.push_str(s),
                            _ => dump(&mut out, &res, indent, 0, o.sort_keys),
                        }
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::Count | SlurpFast::SelectCount(_, _) => {
                    if let Some(msg) = sf_runtime_err {
                        errw_flush(io, &mut out);
                        io.errf(format_args!("jq: error (at <unknown>): {}\n", msg));
                        last_err = true;
                    } else {
                        let res = J::num(sf_sel_count as f64);
                        last = Some(true);
                        dump(&mut out, &res, indent, 0, o.sort_keys);
                        if !o.join {
                            out.push('\n');
                        }
                        last_err = false;
                    }
                }
                SlurpFast::Index(_) => {
                    let res = match sf_idx_raw {
                        Some(raw) => Parser::new(&raw).value(0).unwrap_or(J::Null),
                        None => J::Null,
                    };
                    last = Some(res.truthy());
                    match (&res, o.raw) {
                        (J::Str(s), true) => out.push_str(s),
                        _ => dump(&mut out, &res, indent, 0, o.sort_keys),
                    }
                    if !o.join {
                        out.push('\n');
                    }
                    last_err = false;
                }
                SlurpFast::None => {
                    let v = if o.raw_input {
                        let mut joined = String::new();
                        for item in all {
                            if let J::Str(s) = item {
                                joined.push_str(&s);
                            }
                        }
                        J::Str(joined.into())
                    } else {
                        J::Arr(Rc::new(all))
                    };
                    broken = !run_one(v, &|| "<unknown>".to_string(), &mut out, RunMode::Normal).0;
                }
            }
        }
    }
    if let Some(hc) = halt_code {
        if let Some(dst) = mem_out.as_deref_mut() {
            *dst = out.into_bytes();
        } else if !out.is_empty() {
            let _ = io.write(1, out.as_bytes());
        }
        return hc;
    }
    if broken {
        return 141;
    }
    if let Some(dst) = mem_out.as_deref_mut() {
        *dst = out.into_bytes();
    } else if !out.is_empty() && !io.write(1, out.as_bytes()) {
        return 141;
    }
    if open_err {
        return 2;
    }
    if parse_failed || last_err {
        return 5;
    }
    if o.exit_status {
        return match last {
            None => 4,
            Some(true) => 0,
            Some(false) => 1,
        };
    }
    0
}

/// Write pending stdout before an error message, so the two interleave like jq's.
fn errw_flush(io: &Io, out: &mut String) {
    if !out.is_empty() {
        io.write(1, out.as_bytes());
        out.clear();
    }
}

pub fn main(args: Vec<String>) -> i32 {
    let io = Io::from_std();
    let r = run(args, &io, std::env::current_dir().unwrap_or_default());
    crate::shell::flush_out();
    r
}
