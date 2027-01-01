use super::*;

// ------------------------------------------------------------------ update-assignment

/// One step of a path: an object key, an array index, or an array slice.
#[derive(Clone)]
pub(super) enum PathSeg {
    Key(J),
    Slice(usize, usize),
}

pub(super) type Path = Vec<PathSeg>;

/// The paths `f` refers to (jq's `path(f)`), each with the value found there. Only path
/// expressions: `.`, `.a`, `.[e]`, `.[]`, `?`, `|`, `,`, `select(f)`, `empty`.
pub(super) fn paths(f: &F, v: &J, cur: &Path, env: &Env, out: &mut dyn FnMut(Path, J) -> R) -> R {
    let d = EVAL_DEPTH.with(|c| {
        let d = c.get() + 1;
        c.set(d);
        d
    });
    let r = if d > MAX_EVAL_DEPTH {
        Err(JE::from(format!("filter nested too deeply when evaluated (more than {} levels)", MAX_EVAL_DEPTH)))
    } else {
        paths_inner(f, v, cur, env, out)
    };
    EVAL_DEPTH.with(|c| c.set(d - 1));
    r
}

fn paths_recurse(v: &J, cur: &Path, depth: usize, out: &mut dyn FnMut(Path, J) -> R) -> R {
    if depth > MAX_EVAL_DEPTH as usize {
        return Err(JE::from(format!(
            "filter nested too deeply when evaluated (more than {} levels)",
            MAX_EVAL_DEPTH
        )));
    }
    out(cur.clone(), v.clone())?;
    match v {
        J::Arr(a) => {
            for (i, x) in a.iter().enumerate() {
                let mut q = cur.clone();
                q.push(PathSeg::Key(J::num(i as f64)));
                paths_recurse(x, &q, depth + 1, out)?;
            }
        }
        J::Obj(o) => {
            for (k, x) in o.iter() {
                let mut q = cur.clone();
                q.push(PathSeg::Key(J::Str(k.clone())));
                paths_recurse(x, &q, depth + 1, out)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn paths_inner(f: &F, v: &J, cur: &Path, env: &Env, out: &mut dyn FnMut(Path, J) -> R) -> R {
    match f {
        F::Identity => out(cur.clone(), v.clone()),
        F::Index(t, k, opt) => {
            let ks = collect(k, v, env)?;
            paths(t, v, cur, env, &mut |p, tv| {
                for kv in &ks {
                    match index(&tv, kv) {
                        Ok(x) => {
                            let mut q = p.clone();
                            q.push(PathSeg::Key(kv.clone()));
                            out(q, x)?;
                        }
                        Err(_) if *opt => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                Ok(())
            })
        }
        F::Slice(t, start, end, opt) => {
            let starts = match start {
                Some(s) => collect(s, v, env)?,
                None => vec![J::Null],
            };
            let ends = match end {
                Some(e) => collect(e, v, env)?,
                None => vec![J::Null],
            };
            let norm = |val: &J, len: usize, is_end: bool| -> Result<usize, String> {
                match val {
                    J::Null => Ok(if is_end { len } else { 0 }),
                    J::Num(n, _) => {
                        if n.is_nan() {
                            return Ok(if is_end { len } else { 0 });
                        }
                        let f = if is_end { n.ceil() } else { n.floor() };
                        let adj = if f < 0.0 { len as f64 + f } else { f };
                        if adj <= 0.0 {
                            Ok(0)
                        } else if adj >= len as f64 {
                            Ok(len)
                        } else {
                            Ok(adj as usize)
                        }
                    }
                    _ => Err("Start and end indices of an array slice must be numbers".into()),
                }
            };
            paths(t, v, cur, env, &mut |p, tv| {
                for sv in &starts {
                    for ev in &ends {
                        match &tv {
                            J::Null => {}
                            J::Arr(a) => {
                                match (norm(sv, a.len(), false), norm(ev, a.len(), true)) {
                                    (Ok(s), Ok(e)) => {
                                        let hi = e.max(s);
                                        let mut q = p.clone();
                                        q.push(PathSeg::Slice(s, hi));
                                        out(q, J::Arr(Rc::new(a[s..hi].to_vec())))?;
                                    }
                                    _ if *opt => {}
                                    (Err(e), _) | (_, Err(e)) => return Err(e.into()),
                                }
                            }
                            _ if *opt => {}
                            _ => return Err(format!("Cannot slice {} ({})", tv.kind(), short(&tv)).into()),
                        }
                    }
                }
                Ok(())
            })
        }
        F::Iterate(t, opt) => paths(t, v, cur, env, &mut |p, tv| {
            match &tv {
                J::Arr(a) => {
                    for (i, x) in a.iter().enumerate() {
                        let mut q = p.clone();
                        q.push(PathSeg::Key(J::num(i as f64)));
                        out(q, x.clone())?;
                    }
                }
                J::Obj(o) => {
                    for (k, x) in o.iter() {
                        let mut q = p.clone();
                        q.push(PathSeg::Key(J::Str(k.clone())));
                        out(q, x.clone())?;
                    }
                }
                _ if *opt => {}
                _ => {
                    iter_items(&tv)?;
                }
            }
            Ok(())
        }),
        F::Try(e) => {
            let r = paths(e, v, cur, env, &mut |p, x| {
                out(p, x).map_err(|mut e| {
                    e.pass += 1;
                    e
                })
            });
            match r {
                Err(mut e) if e.pass > 0 => {
                    e.pass -= 1;
                    Err(e)
                }
                _ => Ok(()),
            }
        }
        F::Pipe(a, b) => paths(a, v, cur, env, &mut |p, x| paths(b, &x, &p, env, out)),
        F::Comma(items) => {
            for x in items {
                paths(x, v, cur, env, out)?;
            }
            Ok(())
        }
        F::Recurse => paths_recurse(v, cur, 0, out),
        F::Call("recurse", args) if args.is_empty() => paths_recurse(v, cur, 0, out),
        F::If(c, t, e) => {
            eval(c, v, env, &mut |cv| {
                if cv.truthy() {
                    paths(t, v, cur, env, out)
                } else {
                    paths(e, v, cur, env, out)
                }
            })
        }
        F::Call("select", args) if args.len() == 1 => eval(&args[0], v, env, &mut |c| if c.truthy() { out(cur.clone(), v.clone()) } else { Ok(()) }),
        F::Call("empty", args) if args.is_empty() => Ok(()),
        F::Call(
            name @ (
                "nulls" | "booleans" | "numbers" | "strings" | "arrays" | "objects"
                | "iterables" | "scalars" | "values" | "normals" | "finites"
            ),
            args,
        ) if args.is_empty() => {
            let keep = match *name {
                "nulls" => matches!(v, J::Null),
                "booleans" => matches!(v, J::Bool(_)),
                "numbers" => matches!(v, J::Num(..)),
                "strings" => matches!(v, J::Str(_)),
                "arrays" => matches!(v, J::Arr(_)),
                "objects" => matches!(v, J::Obj(_)),
                "iterables" => matches!(v, J::Arr(_) | J::Obj(_)),
                "scalars" => !matches!(v, J::Arr(_) | J::Obj(_)),
                "values" => !matches!(v, J::Null),
                "normals" => matches!(v, J::Num(n, _) if n.is_normal()),
                "finites" => matches!(v, J::Num(n, _) if n.is_finite()),
                _ => false,
            };
            if keep {
                out(cur.clone(), v.clone())
            } else {
                Ok(())
            }
        }
        _ => {
            // jq evaluates the expression and complains about its first result
            let mut first = None;
            let _ = eval(f, v, env, &mut |x| {
                if first.is_none() {
                    first = Some(x);
                }
                Ok(())
            });
            match first {
                Some(x) => Err(format!("Invalid path expression with result {}", short(&x)).into()),
                None => Ok(()),
            }
        }
    }
}

pub(super) fn getpath(v: &J, p: &[PathSeg]) -> Result<J, JE> {
    let mut cur = v.clone();
    for seg in p {
        if matches!(cur, J::Null) {
            return Ok(J::Null);
        }
        match seg {
            PathSeg::Key(k) => cur = index(&cur, k)?,
            PathSeg::Slice(s, e) => match &cur {
                J::Arr(a) => {
                    let lo = (*s).min(a.len());
                    let hi = (*e).min(a.len()).max(lo);
                    cur = J::Arr(Rc::new(a[lo..hi].to_vec()));
                }
                _ => return Err(format!("Cannot slice {} ({})", cur.kind(), short(&cur)).into()),
            },
        }
    }
    Ok(cur)
}

/// Expand any `PathSeg::Slice(s, e)` segments into concrete element indices for `delpaths`,
/// then normalize negative indices so overlapping deletions (e.g. `del(.[1:3], .[2:4])`) dedup cleanly.
fn expand_del_path(v: &J, p: &[PathSeg], prefix: &mut Vec<J>, out: &mut Vec<Vec<J>>) {
    let Some((seg, rest)) = p.split_first() else {
        out.push(prefix.clone());
        return;
    };
    match seg {
        PathSeg::Key(k) => match (v, k) {
            (J::Arr(a), J::Num(n, _)) if n.is_finite() => {
                let nf = n.floor();
                let idx = if nf < 0.0 { a.len() as f64 + nf } else { nf };
                prefix.push(J::num(idx));
                let next_v = if idx >= 0.0 && (idx as usize) < a.len() { &a[idx as usize] } else { &J::Null };
                expand_del_path(next_v, rest, prefix, out);
                prefix.pop();
            }
            (J::Obj(_), J::Str(s)) => {
                prefix.push(k.clone());
                expand_del_path(v.get(s).unwrap_or(&J::Null), rest, prefix, out);
                prefix.pop();
            }
            _ => {
                prefix.push(k.clone());
                expand_del_path(&J::Null, rest, prefix, out);
                prefix.pop();
            }
        },
        PathSeg::Slice(s, e) => {
            if let J::Arr(a) = v {
                let lo = (*s).min(a.len());
                let hi = (*e).min(a.len()).max(lo);
                for idx in lo..hi {
                    prefix.push(J::num(idx as f64));
                    expand_del_path(&a[idx], rest, prefix, out);
                    prefix.pop();
                }
            }
        }
    }
}

/// jq's `delpaths`: longest / last paths first, so earlier indices stay valid.
pub(super) fn delpaths(v: &J, ps: Vec<Path>) -> Result<J, JE> {
    let mut flat: Vec<Vec<J>> = Vec::with_capacity(ps.len());
    let mut scratch = Vec::new();
    for p in ps {
        scratch.clear();
        expand_del_path(v, &p, &mut scratch, &mut flat);
    }
    crate::applets::sort_cold(&mut flat, |a, b| {
        for (x, y) in a.iter().zip(b.iter()) {
            let c = cmp(x, y);
            if !c.is_eq() {
                return c;
            }
        }
        a.len().cmp(&b.len())
    });
    flat.dedup_by(|a, b| a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| cmp(x, y).is_eq()));
    let mut cur = v.clone();
    for p in flat.iter().rev() {
        cur = delpath(&cur, p)?;
    }
    Ok(cur)
}

fn delpath(v: &J, p: &[J]) -> Result<J, JE> {
    let Some((k, rest)) = p.split_first() else { return Ok(J::Null) };
    match (v, k) {
        (J::Null, _) => Ok(J::Null),
        (J::Obj(o), J::Str(s)) => {
            let mut m = (**o).clone();
            if let Some(i) = m.pos(s) {
                if rest.is_empty() {
                    m.remove_at(i);
                } else {
                    let x = delpath(&m.as_slice()[i].1, rest)?;
                    m.as_mut_slice()[i].1 = x;
                }
            }
            Ok(J::Obj(Rc::new(m)))
        }
        (J::Arr(a), J::Num(n, _)) => {
            let mut a: Vec<J> = (**a).clone();
            let n = n.floor();
            let i = if n < 0.0 { a.len() as f64 + n } else { n };
            if i < 0.0 || i as usize >= a.len() {
                return Ok(J::Arr(Rc::new(a)));
            }
            let i = i as usize;
            if rest.is_empty() {
                a.remove(i);
            } else {
                let x = delpath(&a[i], rest)?;
                a[i] = x;
            }
            Ok(J::Arr(Rc::new(a)))
        }
        _ => Err(JE::from(index(v, k).err().unwrap_or_else(|| format!("Cannot delete field at index of {}", v.kind())))),
    }
}

pub(super) fn all_paths(lhs: &F, v: &J, env: &Env) -> Result<Vec<Path>, JE> {
    let mut ps = vec![];
    paths(lhs, v, &vec![], env, &mut |p, _| {
        ps.push(p);
        Ok(())
    })?;
    Ok(ps)
}

pub(super) fn setpath_owned(v: J, p: &[PathSeg], new: J) -> Result<J, JE> {
    let Some((seg, rest)) = p.split_first() else { return Ok(new) };
    match seg {
        PathSeg::Slice(s, e) => match v {
            J::Arr(mut a_rc) => {
                let a = Rc::make_mut(&mut a_rc);
                let lo = (*s).min(a.len());
                let hi = (*e).min(a.len()).max(lo);
                let repl = if rest.is_empty() {
                    new
                } else {
                    let sub = J::Arr(Rc::new(a[lo..hi].to_vec()));
                    setpath_owned(sub, rest, new)?
                };
                match repl {
                    J::Arr(rep) => {
                        a.splice(lo..hi, rep.iter().cloned());
                        Ok(J::Arr(a_rc))
                    }
                    _ => Err("A slice of an array can only be assigned another array".to_string().into()),
                }
            }
            other => Err(format!("Cannot slice {} ({})", other.kind(), short(&other)).into()),
        },
        PathSeg::Key(k) => match (v, k) {
            (J::Obj(mut o), J::Str(s)) => {
                let m = Rc::make_mut(&mut o);
                match m.pos(s) {
                    Some(i) => {
                        let prev = std::mem::replace(&mut m.as_mut_slice()[i].1, J::Null);
                        match setpath_owned(prev, rest, new) {
                            Ok(x) => m.as_mut_slice()[i].1 = x,
                            Err(e) => return Err(e),
                        }
                    }
                    None => {
                        let x = setpath_owned(J::Null, rest, new)?;
                        m.insert(s.clone(), x);
                    }
                }
                Ok(J::Obj(o))
            }
            (J::Null, J::Str(s)) => Ok(J::Obj(Rc::new(JObj::from_vec(vec![(s.clone(), setpath_owned(J::Null, rest, new)?)])))),
            (J::Arr(mut a_rc), J::Num(n, _)) => {
                if !n.is_finite() {
                    return Err("Array index too large".to_string().into());
                }
                let a = Rc::make_mut(&mut a_rc);
                let n = n.floor();
                let i = if n < 0.0 { a.len() as f64 + n } else { n };
                if i < 0.0 {
                    return Err("Out of bounds negative array index".to_string().into());
                }
                const MAX_JQ_ARRAY_IDX: f64 = 1_000_000.0;
                if i > MAX_JQ_ARRAY_IDX {
                    return Err("Array index too large".to_string().into());
                }
                let i = i as usize;
                if i >= a.len() {
                    a.resize(i + 1, J::Null);
                }
                let prev = std::mem::replace(&mut a[i], J::Null);
                a[i] = setpath_owned(prev, rest, new)?;
                Ok(J::Arr(a_rc))
            }
            (J::Null, J::Num(n, _)) => {
                if !n.is_finite() {
                    return Err("Array index too large".to_string().into());
                }
                let n = n.floor();
                if n < 0.0 {
                    return Err("Out of bounds negative array index".to_string().into());
                }
                const MAX_JQ_ARRAY_IDX: f64 = 1_000_000.0;
                if n > MAX_JQ_ARRAY_IDX {
                    return Err("Array index too large".to_string().into());
                }
                let i = n as usize;
                let mut a = vec![J::Null; i + 1];
                a[i] = setpath_owned(J::Null, rest, new)?;
                Ok(J::Arr(Rc::new(a)))
            }
            (other, k) => Err(JE::from(index(&other, k).err().unwrap_or_else(|| format!("Cannot update field at object index of {}", other.kind())))),
        },
    }
}

/// jq 1.7's definitions: `lhs |= f` updates each path with the first output of `f` (no output:
/// the path is deleted); `lhs = rhs` and `lhs op= rhs` run once per output `$x` of `rhs` (taken
/// on the original input) and set each path to `$x` / `getpath op $x` / `getpath // $x`.
pub(super) fn update(o: &str, lhs: &F, rhs: &F, v: &J, env: &Env, out: &mut dyn FnMut(J) -> R) -> R {
    // Fast path for single-field updates like `.score += 1`, `.x = 0`, `.extra = .cat`, `.a //= "d"`:
    // skips all_paths Vec<Path>, collect(rhs) Vec<J>, and double key lookup.
    if o != "|=" {
        if let F::Index(t, k, false) = lhs {
            if matches!(**t, F::Identity) {
                if let F::Lit(J::Str(key)) = &**k {
                    if let J::Obj(obj_rc) = v {
                        let rhs_fast: Option<J> = match rhs {
                            F::Lit(rhs_val) => Some(rhs_val.clone()),
                            F::Index(rt, rk, false) if matches!(**rt, F::Identity) => {
                                if let F::Lit(J::Str(rkey)) = &**rk {
                                    Some(obj_rc.get(rkey).cloned().unwrap_or(J::Null))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(rhs_val) = rhs_fast {
                            let mut m = (**obj_rc).clone();
                            match m.pos(key) {
                                Some(i) => {
                                    let cur = &m.as_slice()[i].1;
                                    let new = match o {
                                        "=" => rhs_val,
                                        "//=" => if cur.truthy() { cur.clone() } else { rhs_val },
                                        _ => arith(&o[..o.len() - 1], cur, &rhs_val)?,
                                    };
                                    m.as_mut_slice()[i].1 = new;
                                }
                                None => {
                                    let new = match o {
                                        "=" | "//=" => rhs_val,
                                        _ => arith(&o[..o.len() - 1], &J::Null, &rhs_val)?,
                                    };
                                    m.insert(key.clone(), new);
                                }
                            }
                            return out(J::Obj(Rc::new(m)));
                        }
                    }
                }
            }
        }
    }
    let ps = all_paths(lhs, v, env)?;
    if o == "|=" {
        let mut cur = v.clone();
        let mut gone = vec![];
        for p in ps {
            let old = getpath(&cur, &p)?;
            let mut first = None;
            // stop after the first output (an error that every `?` on the way lets through)
            const STOP: &str = "\u{0}first output";
            let r = eval(rhs, &old, env, &mut |x| {
                if first.is_none() {
                    first = Some(x);
                }
                Err(JE { msg: STOP.into(), pass: 1 << 30, val: None })
            });
            match r {
                Err(e) if e.msg == STOP => {}
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            match first {
                Some(x) => cur = setpath_owned(cur, &p, x)?,
                None => gone.push(p),
            }
        }
        if !gone.is_empty() {
            cur = delpaths(&cur, gone)?;
        }
        return out(cur);
    }
    let xs = collect(rhs, v, env)?;
    for x in xs {
        let mut cur = v.clone();
        for p in &ps {
            let new = match o {
                "=" => x.clone(),
                "//=" => {
                    let old = getpath(&cur, p)?;
                    if old.truthy() {
                        old
                    } else {
                        x.clone()
                    }
                }
                _ => {
                    let old = getpath(&cur, p)?;
                    arith(&o[..o.len() - 1], &old, &x)?
                }
            };
            cur = setpath_owned(cur, p, new)?;
        }
        out(cur)?;
    }
    Ok(())
}
