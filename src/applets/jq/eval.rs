use super::*;

// ------------------------------------------------------------------ evaluation

pub(super) struct Env {
    pub(super) vars: Vec<(String, J)>,
    pub(super) env_vars: Option<Rc<Vec<(String, String)>>>,
    pub(super) stderr_fd: Option<std::sync::Arc<std::fs::File>>,
    pub(super) inputs: Option<Rc<std::cell::RefCell<std::collections::VecDeque<J>>>>,
}

impl Env {
    pub(super) fn child(&self) -> Self {
        Env {
            vars: self.vars.clone(),
            env_vars: self.env_vars.clone(),
            stderr_fd: self.stderr_fd.clone(),
            inputs: self.inputs.clone(),
        }
    }
    fn write_err(&self, bytes: &[u8]) {
        use std::io::Write;
        if let Some(f) = &self.stderr_fd {
            let _ = (&**f).write_all(bytes);
        } else {
            let _ = std::io::stderr().write_all(bytes);
        }
    }
    fn env_obj(&self) -> J {
        let o: Vec<(Rc<str>, J)> = match &self.env_vars {
            Some(ev) => ev
                .iter()
                .map(|(k, v)| (Rc::from(k.as_str()), J::Str(v.as_str().into())))
                .collect(),
            None => std::env::vars()
                .map(|(k, v)| (Rc::from(k.as_str()), J::Str(v.into())))
                .collect(),
        };
        J::Obj(Rc::new(JObj::from_vec(o)))
    }
}

pub(super) fn index(v: &J, k: &J) -> Result<J, String> {
    match (v, k) {
        (J::Obj(_), J::Str(s)) => Ok(v.get(s).cloned().unwrap_or(J::Null)),
        (J::Null, J::Str(_)) | (J::Null, J::Num(..)) | (J::Null, J::Null) => Ok(J::Null),
        (J::Arr(a), J::Num(n, _)) => {
            if n.is_nan() {
                return Ok(J::Null);
            }
            let n = n.floor();
            let i = if n < 0.0 { a.len() as f64 + n } else { n };
            if i < 0.0 || i >= a.len() as f64 {
                Ok(J::Null)
            } else {
                Ok(a[i as usize].clone())
            }
        }
        (_, J::Str(s)) => Err(format!("Cannot index {} with string \"{}\"", v.kind(), s)),
        _ => Err(format!("Cannot index {} with {}", v.kind(), k.kind())),
    }
}

fn merge_obj_recursive(a: &JObj, b: &JObj, depth: usize) -> Result<JObj, String> {
    if depth > MAX_EVAL_DEPTH as usize {
        return Err(format!("filter nested too deeply when evaluated (more than {} levels)", MAX_EVAL_DEPTH));
    }
    let mut m = a.clone();
    for (k, v) in b.iter() {
        let merged = match (m.get(k), v) {
            (Some(J::Obj(ax)), J::Obj(by)) => J::Obj(Rc::new(merge_obj_recursive(ax, by, depth + 1)?)),
            _ => v.clone(),
        };
        m.insert(k.clone(), merged);
    }
    Ok(m)
}

pub(super) fn arith(o: &str, a: &J, b: &J) -> Result<J, String> {
    let bad = |verb: &str| -> Result<J, String> {
        Err(format!("{} ({}) and {} ({}) cannot be {}", a.kind(), short(a), b.kind(), short(b), verb))
    };
    match o {
        "+" => match (a, b) {
            (J::Null, x) | (x, J::Null) => Ok(x.clone()),
            (J::Num(x, _), J::Num(y, _)) => Ok(J::num(x + y)),
            (J::Str(x), J::Str(y)) => {
                let mut s = String::with_capacity(x.len() + y.len());
                s.push_str(x);
                s.push_str(y);
                Ok(J::Str(s.into()))
            }
            (J::Arr(x), J::Arr(y)) => Ok(J::Arr(Rc::new(x.iter().chain(y.iter()).cloned().collect()))),
            (J::Obj(x), J::Obj(y)) => {
                let mut m = (**x).clone();
                for (k, v) in y.iter() {
                    m.insert(k.clone(), v.clone());
                }
                Ok(J::Obj(Rc::new(m)))
            }
            _ => bad("added"),
        },
        "-" => match (a, b) {
            (J::Num(x, _), J::Num(y, _)) => Ok(J::num(x - y)),
            (J::Arr(x), J::Arr(y)) => Ok(J::Arr(Rc::new(x.iter().filter(|e| !y.iter().any(|f| cmp(e, f).is_eq())).cloned().collect()))),
            _ => bad("subtracted"),
        },
        "*" => match (a, b) {
            (J::Num(x, _), J::Num(y, _)) => Ok(J::num(x * y)),
            (J::Obj(x), J::Obj(y)) => Ok(J::Obj(Rc::new(merge_obj_recursive(x, y, 0)?))),
            (J::Str(s), J::Num(n, _)) | (J::Num(n, _), J::Str(s)) => {
                const MAX_STR_MUL_BYTES: usize = 64 * 1024 * 1024;
                if *n <= 0.0 || n.is_nan() {
                    Ok(J::Null)
                } else if !n.is_finite() || *n > MAX_STR_MUL_BYTES as f64 {
                    Err("String repeat result too large".into())
                } else {
                    let k = if *n < 1.0 { 1 } else { *n as usize };
                    if s.len().saturating_mul(k) > MAX_STR_MUL_BYTES {
                        return Err("String repeat result too large".into());
                    }
                    Ok(J::Str(s.repeat(k).into()))
                }
            }
            _ => bad("multiplied"),
        },
        "/" => match (a, b) {
            (J::Num(x, _), J::Num(y, _)) => {
                if *y == 0.0 {
                    return bad("divided because the divisor is zero");
                }
                Ok(J::num(x / y))
            }
            (J::Str(x), J::Str(y)) => {
                let parts: Vec<J> = if x.is_empty() {
                    vec![]
                } else if y.is_empty() {
                    x.chars().map(|c| J::Str(c.to_string().into())).collect()
                } else {
                    x.split(&**y).map(|p| J::Str(p.into())).collect()
                };
                Ok(J::Arr(Rc::new(parts)))
            }
            _ => bad("divided"),
        },
        _ => match (a, b) {
            (J::Num(x, _), J::Num(y, _)) => {
                if x.is_nan() || y.is_nan() {
                    return Ok(J::num(f64::NAN));
                }
                // jq 1.7.1 compares against (double)INT64_MAX, which rounds
                // to 2^63. At equality its x86 conversion returns INT64_MIN.
                fn integer(n: f64) -> i64 {
                    if n == i64::MAX as f64 { i64::MIN } else { n as i64 }
                }
                let yi = integer(*y);
                if yi == 0 {
                    return bad("divided because the divisor is zero");
                }
                let r = integer(*x).wrapping_rem(yi) as f64;
                Ok(J::num(r))
            }
            _ => bad("divided"),
        },
    }
}

/// Short rendering of a value for error messages (jq truncates long ones).
pub(super) fn short(v: &J) -> String {
    let mut s = String::new();
    dump(&mut s, v, None, 0, false);
    if s.len() > 11 {
        let mut end = 10;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("...");
    }
    s
}

pub(super) fn length(v: &J) -> Result<J, String> {
    Ok(match v {
        J::Null => J::num(0.0),
        J::Bool(_) => return Err(format!("boolean ({}) has no length", short(v))),
        J::Num(x, _) => J::num(x.abs()),
        J::Str(s) => J::num(s.chars().count() as f64),
        J::Arr(a) => J::num(a.len() as f64),
        J::Obj(o) => J::num(o.len() as f64),
    })
}

/// A runtime error. `pass` counts the `?` / try layers it has to go through untouched: an error
/// raised *after* a `?` in the pipeline (by a later filter) is not that `?`'s business.
pub(super) struct JE {
    pub(super) msg: String,
    pub(super) pass: u32,
    pub(super) val: Option<J>,
}

impl From<String> for JE {
    fn from(msg: String) -> JE {
        JE { msg, pass: 0, val: None }
    }
}

pub(super) type R = Result<(), JE>;

pub(super) fn collect(f: &F, v: &J, env: &Env) -> Result<Vec<J>, JE> {
    let mut acc = vec![];
    eval(f, v, env, &mut |x| {
        acc.push(x);
        Ok(())
    })?;
    Ok(acc)
}

thread_local! {
    static ENTRY_KEYS: (Rc<str>, Rc<str>) = (Rc::from("key"), Rc::from("value"));
}

/// jq 1.7: `[keys_unsorted[] as $k | {key: $k, value: .[$k]}]`
pub(super) fn to_entries(v: &J) -> Result<J, JE> {
    let (kk, kv) = ENTRY_KEYS.with(|p| (Rc::clone(&p.0), Rc::clone(&p.1)));
    let ent = |k: J, val: J| {
        J::Obj(Rc::new(JObj::from_vec(vec![(Rc::clone(&kk), k), (Rc::clone(&kv), val)])))
    };
    match v {
        J::Obj(o) => {
            let mut out = Vec::with_capacity(o.len());
            for (k, x) in o.iter() {
                out.push(ent(J::Str(Rc::clone(k)), x.clone()));
            }
            Ok(J::Arr(Rc::new(out)))
        }
        J::Arr(a) => {
            let mut out = Vec::with_capacity(a.len());
            for (i, x) in a.iter().enumerate() {
                out.push(ent(J::num(i as f64), x.clone()));
            }
            Ok(J::Arr(Rc::new(out)))
        }
        _ => Err(format!("{} ({}) has no keys", v.kind(), short(v)).into()),
    }
}

/// jq 1.7 (`src/builtin.jq`): each entry becomes `{(.key // .Key // .name // .Name): (if has("value") then .value else .Value end)}`,
/// later keys win; the key must be a string ("Cannot use number (1) as object key").
fn from_entries_slice(items: &[J]) -> Result<J, JE> {
    let mut m = JObj::with_capacity(items.len());
    for x in items {
        let (ks, val): (Rc<str>, J) = match x {
            J::Obj(o) => {
                let mut key_ref: Option<&J> = None;
                for k in ["key", "Key", "name", "Name"] {
                    if let Some(kv) = o.get(k) {
                        key_ref = Some(kv);
                        if kv.truthy() {
                            break;
                        }
                    } else {
                        key_ref = None;
                    }
                }
                let ks = match key_ref {
                    Some(J::Str(s)) => Rc::clone(s),
                    Some(other) => return Err(format!("Cannot use {} ({}) as object key", other.kind(), short(other)).into()),
                    None => return Err("Cannot use null (null) as object key".to_string().into()),
                };
                let val = o.get("value").or_else(|| o.get("Value")).cloned().unwrap_or(J::Null);
                (ks, val)
            }
            J::Null => return Err("Cannot use null (null) as object key".to_string().into()),
            _ => return Err(format!("Cannot index {} with string \"key\"", x.kind()).into()),
        };
        m.insert(ks, val);
    }
    Ok(J::Obj(Rc::new(m)))
}

pub(super) fn from_entries(v: &J) -> Result<J, JE> {
    match v {
        J::Arr(a) => from_entries_slice(a),
        _ => {
            let owned = iter_items(v)?;
            from_entries_slice(&owned)
        }
    }
}

fn cmp_key_vecs(a: &[J], b: &[J]) -> std::cmp::Ordering {
    for (p, q) in a.iter().zip(b.iter()) {
        let c = cmp(p, q);
        if !c.is_eq() {
            return c;
        }
    }
    a.len().cmp(&b.len())
}

fn jq_flatten(items: &[J], depth: Option<usize>, guard: usize, out: &mut Vec<J>) -> Result<(), JE> {
    if guard > MAX_EVAL_DEPTH as usize {
        return Err("flatten nested too deeply".to_string().into());
    }
    if depth == Some(0) {
        out.extend_from_slice(items);
        return Ok(());
    }
    for x in items {
        if let J::Arr(sub) = x {
            jq_flatten(sub, depth.map(|d| d - 1), guard + 1, out)?;
        } else {
            out.push(x.clone());
        }
    }
    Ok(())
}

fn jq_contains_rec(a: &J, b: &J) -> bool {
    match (a, b) {
        (J::Str(sa), J::Str(sb)) => sa.contains(sb.as_ref()),
        (J::Arr(aa), J::Arr(ab)) => ab.iter().all(|y| aa.iter().any(|x| jq_contains_rec(x, y))),
        (J::Obj(oa), J::Obj(ob)) => ob.iter().all(|(k, vb)| oa.get(k).is_some_and(|va| jq_contains_rec(va, vb))),
        _ if a.rank() == b.rank() => cmp(a, b).is_eq(),
        _ => false,
    }
}

fn jq_contains(a: &J, b: &J) -> Result<bool, JE> {
    if a.rank() != b.rank() {
        return Err(format!("{} ({}) and {} ({}) cannot have their containment checked", a.kind(), short(a), b.kind(), short(b)).into());
    }
    Ok(jq_contains_rec(a, b))
}

pub(super) fn iter_items(v: &J) -> Result<Vec<J>, JE> {
    match v {
        J::Arr(a) => Ok(a.to_vec()),
        J::Obj(o) => Ok(o.iter().map(|(_, x)| x.clone()).collect()),
        _ => Err(format!("Cannot iterate over {}{}", v.kind(), if matches!(v, J::Null) { String::new() } else { format!(" ({})", short(v)) }).into()),
    }
}

/// Run filter `f` on input `v`, handing each output to `out` as it is produced (so outputs made
/// before an error are still printed, like jq's generators).
#[inline]
fn eval_leaf_ref<'a>(f: &'a F, v: &'a J) -> Option<&'a J> {
    const J_NULL: &J = &J::Null;
    match f {
        F::Identity => Some(v),
        F::Lit(j) => Some(j),
        F::Index(t, k, _opt) if matches!(**t, F::Identity) => {
            if let F::Lit(J::Str(ks)) = &**k {
                match v {
                    J::Obj(o) => Some(o.get(ks).unwrap_or(J_NULL)),
                    J::Null => Some(J_NULL),
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

#[inline]
fn eval_bin_fast(o: &'static str, a: &F, b: &F, v: &J) -> Option<Result<J, JE>> {
    let l = eval_leaf_ref(a, v)?;
    let r = eval_leaf_ref(b, v)?;
    Some(match o {
        "==" => Ok(J::Bool(cmp(l, r).is_eq())),
        "!=" => Ok(J::Bool(!cmp(l, r).is_eq())),
        "<" => Ok(J::Bool(cmp(l, r).is_lt())),
        "<=" => Ok(J::Bool(cmp(l, r).is_le())),
        ">" => Ok(J::Bool(cmp(l, r).is_gt())),
        ">=" => Ok(J::Bool(cmp(l, r).is_ge())),
        _ => arith(o, l, r).map_err(JE::from),
    })
}

#[inline]
pub(super) fn eval_pred_fast(f: &F, v: &J) -> Option<Result<bool, JE>> {
    match f {
        F::And(a, b) => match eval_pred_fast(a, v)? {
            Ok(false) => Some(Ok(false)),
            Ok(true) => eval_pred_fast(b, v),
            Err(e) => Some(Err(e)),
        },
        F::Or(a, b) => match eval_pred_fast(a, v)? {
            Ok(true) => Some(Ok(true)),
            Ok(false) => eval_pred_fast(b, v),
            Err(e) => Some(Err(e)),
        },
        F::Pipe(a, b) if matches!(&**b, F::Call("not", args) if args.is_empty()) => {
            match eval_pred_fast(a, v)? {
                Ok(r) => Some(Ok(!r)),
                Err(e) => Some(Err(e)),
            }
        }
        F::Bin(o, a, b) => Some(eval_bin_fast(o, a, b, v)?.map(|j| j.truthy())),
        _ => eval_leaf_ref(f, v).map(|j| Ok(j.truthy())),
    }
}

pub(super) fn eval(f: &F, v: &J, env: &Env, out: &mut dyn FnMut(J) -> R) -> R {
    // Leaf and simple single-output filters cannot recurse: short-circuit before TLS depth tracking and Vec allocation.
    match f {
        F::Identity => return out(v.clone()),
        F::Lit(j) => return out(j.clone()),
        F::Index(t, k, opt) if matches!(**t, F::Identity) => {
            if let F::Lit(kv) = &**k {
                return match index(v, kv) {
                    Ok(val) => out(val),
                    Err(_) if *opt => Ok(()),
                    Err(e) => Err(e.into()),
                };
            }
        }
        F::Bin(o, a, b) => {
            if let Some(res) = eval_bin_fast(o, a, b, v) {
                return out(res?);
            }
        }
        F::Call("select", args) if args.len() == 1 => {
            if let Some(res) = eval_pred_fast(&args[0], v) {
                return if res? { out(v.clone()) } else { Ok(()) };
            }
        }
        F::Pipe(a, b) => {
            if let F::Call("select", args) = &**a {
                if args.len() == 1 {
                    if let Some(res) = eval_pred_fast(&args[0], v) {
                        return if res? { eval(b, v, env, out) } else { Ok(()) };
                    }
                }
            }
            // Fused `map(f) | add` and `[src[] | select(pred) | proj] | add` on arrays:
            // accumulates numbers directly without allocating a temporary `Vec<J>` / `Rc<Vec<J>>`.
            if let F::Call("add", aargs) = &**b {
                if aargs.is_empty() {
                    let fused_plan: Option<(&J, Option<&F>, &F)> = match &**a {
                        F::Call("map", margs) if margs.len() == 1 => {
                            if matches!(v, J::Arr(_)) {
                                let (pred_opt, proj): (Option<&F>, &F) = match &margs[0] {
                                    F::Pipe(pa, pb) => match &**pa {
                                        F::Call("select", sargs) if sargs.len() == 1 => (Some(&sargs[0]), &**pb),
                                        _ => (None, &margs[0]),
                                    },
                                    other => (None, other),
                                };
                                Some((v, pred_opt, proj))
                            } else {
                                None
                            }
                        }
                        F::Collect(Some(inner)) => match &**inner {
                            F::Iterate(src, false) => eval_leaf_ref(src, v)
                                .filter(|t| matches!(t, J::Arr(_)))
                                .map(|t| (t, None, &F::Identity)),
                            F::Pipe(iter_f, body) => {
                                if let F::Iterate(src, false) = &**iter_f {
                                    eval_leaf_ref(src, v).filter(|t| matches!(t, J::Arr(_))).map(|t| {
                                        let (pred_opt, proj): (Option<&F>, &F) = match &**body {
                                            F::Pipe(pa, pb) => match &**pa {
                                                F::Call("select", sargs) if sargs.len() == 1 => (Some(&sargs[0]), &**pb),
                                                _ => (None, &**body),
                                            },
                                            other => (None, other),
                                        };
                                        (t, pred_opt, proj)
                                    })
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some((J::Arr(arr), pred_opt, proj)) = fused_plan {
                        let mut sum = 0.0f64;
                        let mut any_num = false;
                        let mut acc: Option<J> = None;
                        let mut fast_ok = true;
                        for x in arr.iter() {
                            if let Some(pred) = pred_opt {
                                match eval_pred_fast(pred, x) {
                                    Some(Ok(true)) => {}
                                    Some(Ok(false)) => continue,
                                    Some(Err(e)) => return Err(e),
                                    None => {
                                        fast_ok = false;
                                        break;
                                    }
                                }
                            }
                            let Some(val) = eval_leaf_ref(proj, x) else {
                                fast_ok = false;
                                break;
                            };
                            match val {
                                J::Null => {}
                                J::Num(n, _) if acc.is_none() => {
                                    sum += *n;
                                    any_num = true;
                                }
                                other => {
                                    let base = acc.take().unwrap_or_else(|| if any_num { J::num(sum) } else { J::Null });
                                    acc = Some(arith("+", &base, other)?);
                                    any_num = false;
                                }
                            }
                        }
                        if fast_ok {
                            let res = match acc {
                                Some(j) => j,
                                None if any_num => J::num(sum),
                                None => J::Null,
                            };
                            return out(res);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    // every nested filter (and every stage of a pipe, which runs inside the one before it) is a
    // native stack frame: cap them so a long pipeline cannot overflow the stack
    let d = EVAL_DEPTH.with(|c| {
        let d = c.get() + 1;
        c.set(d);
        d
    });
    let r = if d > MAX_EVAL_DEPTH {
        Err(JE::from(format!("filter nested too deeply when evaluated (more than {} levels)", MAX_EVAL_DEPTH)))
    } else {
        eval_inner(f, v, env, out)
    };
    EVAL_DEPTH.with(|c| c.set(d - 1));
    r
}

pub(super) fn extract_entry_key_allowlist(f: &F, keys: &mut Vec<Rc<str>>) -> bool {
    match f {
        F::Bin("==", a, b) => {
            fn eq_key<'a>(x: &'a F, y: &'a F) -> Option<&'a Rc<str>> {
                if let F::Index(t, k, false) = x {
                    if matches!(**t, F::Identity) && matches!(&**k, F::Lit(J::Str(ks)) if ks.as_ref() == "key") {
                        if let F::Lit(J::Str(val)) = y {
                            return Some(val);
                        }
                    }
                }
                None
            }
            let Some(ks) = eq_key(a, b).or_else(|| eq_key(b, a)) else {
                return false;
            };
            if !keys.iter().any(|p| p.as_ref() == ks.as_ref()) {
                if keys.len() >= 16 {
                    return false;
                }
                keys.push(Rc::clone(ks));
            }
            true
        }
        F::Or(a, b) => extract_entry_key_allowlist(a, keys) && extract_entry_key_allowlist(b, keys),
        _ => false,
    }
}

#[inline(never)]
fn try_eval_entries_select(v: &J, pred: &F, env: &Env, out: &mut dyn FnMut(J) -> R) -> Option<R> {
    let J::Obj(o) = v else {
        return None;
    };
    let mut allow = Vec::new();
    if extract_entry_key_allowlist(pred, &mut allow) {
        let mut kept = JObj::with_capacity(allow.len().min(o.len()));
        for (k, val) in o.iter() {
            if allow.iter().any(|a| a.as_ref() == k.as_ref()) {
                kept.insert(Rc::clone(k), val.clone());
            }
        }
        return Some(out(J::Obj(Rc::new(kept))));
    }
    let key_rc: Rc<str> = Rc::from("key");
    let val_rc: Rc<str> = Rc::from("value");
    let mut kept = JObj::default();
    for (k, val) in o.iter() {
        let mut entry = JObj::with_capacity(2);
        entry.insert(Rc::clone(&key_rc), J::Str(Rc::clone(k)));
        entry.insert(Rc::clone(&val_rc), val.clone());
        let ej = J::Obj(Rc::new(entry));
        let mut keep = false;
        if let Err(e) = eval(pred, &ej, env, &mut |c| {
            if c.truthy() {
                keep = true;
            }
            Ok(())
        }) {
            return Some(Err(e));
        }
        if keep {
            kept.insert(Rc::clone(k), val.clone());
        }
    }
    Some(out(J::Obj(Rc::new(kept))))
}

#[inline(never)]
fn eval_reduce_fast(
    expr: &F,
    var: &str,
    init: &F,
    upd: &F,
    v: &J,
    out: &mut dyn FnMut(J) -> R,
) -> Option<R> {
    let J::Arr(arr) = v else {
        return None;
    };
    let pred_opt: Option<&F> = match expr {
        F::Iterate(b, false) if matches!(**b, F::Identity) => None,
        F::Pipe(a, b) if matches!(&**a, F::Iterate(ib, false) if matches!(**ib, F::Identity)) => {
            match &**b {
                F::Call("select", sargs) if sargs.len() == 1 => Some(&sargs[0]),
                _ => return None,
            }
        }
        _ => return None,
    };
    fn extract_var_field<'a>(f: &'a F, var: &str) -> Option<&'a str> {
        if let F::Index(t, k, _) = f {
            if matches!(&**t, F::Var(vn) if vn == var) {
                if let F::Lit(J::Str(ks)) = &**k {
                    return Some(ks.as_ref());
                }
            }
        }
        None
    }
    enum RhsNum<'a> {
        Const(f64),
        Field(&'a str),
    }
    fn parse_rhs_num<'a>(f: &'a F, var: &str) -> Option<RhsNum<'a>> {
        match f {
            F::Lit(J::Num(c, _)) => Some(RhsNum::Const(*c)),
            other => extract_var_field(other, var).map(RhsNum::Field),
        }
    }
    // Pattern 1: scalar numeric accumulation (`0; . + $x.ms` or `0; . + 1` or `100; . - $x.ms`)
    if let F::Lit(init_j @ J::Num(init_n, _)) = init {
        if let F::Bin(op @ ("+" | "-"), lhs, rhs) = upd {
            if matches!(**lhs, F::Identity) {
                if let Some(rhs_num) = parse_rhs_num(rhs, var) {
                    let mut acc = *init_n;
                    let mut touched = false;
                    for item in arr.iter() {
                        if let Some(pred) = pred_opt {
                            match eval_pred_fast(pred, item) {
                                Some(Ok(true)) => {}
                                Some(Ok(false)) => continue,
                                _ => return None,
                            }
                        }
                        let d = match rhs_num {
                            RhsNum::Const(c) => c,
                            RhsNum::Field(fk) => match item {
                                J::Obj(o) => match o.get(fk) {
                                    Some(J::Num(n, _)) => *n,
                                    None | Some(J::Null) if *op == "+" => 0.0,
                                    _ => return None,
                                },
                                J::Null if *op == "+" => 0.0,
                                _ => return None,
                            },
                        };
                        if *op == "+" {
                            acc += d;
                        } else {
                            acc -= d;
                        }
                        touched = true;
                    }
                    return Some(out(if touched { J::num(acc) } else { init_j.clone() }));
                }
            }
        }
    }
    // Pattern 2: object tally / group-sum (`{}; .[$x.svc] += 1` or `{}; .[$x.svc] += $x.ms`)
    if let F::Object(items) = init {
        if items.is_empty() {
            if let F::Update("+=", lhs, rhs) = upd {
                if let F::Index(base, key_expr, false) = &**lhs {
                    if matches!(**base, F::Identity) {
                        if let (Some(key_field), Some(rhs_num)) =
                            (extract_var_field(key_expr, var), parse_rhs_num(rhs, var))
                        {
                            let mut obj = JObj::default();
                            for item in arr.iter() {
                                if let Some(pred) = pred_opt {
                                    match eval_pred_fast(pred, item) {
                                        Some(Ok(true)) => {}
                                        Some(Ok(false)) => continue,
                                        _ => return None,
                                    }
                                }
                                let J::Obj(o) = item else {
                                    return None;
                                };
                                let Some(J::Str(ks)) = o.get(key_field) else {
                                    return None;
                                };
                                let delta = match rhs_num {
                                    RhsNum::Const(c) => c,
                                    RhsNum::Field(vf) => match o.get(vf) {
                                        Some(J::Num(n, _)) => *n,
                                        _ => return None,
                                    },
                                };
                                if let Some(slot) = obj.get_mut(ks.as_ref()) {
                                    if let J::Num(cur, raw) = slot {
                                        *cur += delta;
                                        *raw = None;
                                    } else {
                                        return None;
                                    }
                                } else {
                                    obj.insert(Rc::clone(ks), J::Num(delta, None));
                                }
                            }
                            return Some(out(J::Obj(Rc::new(obj))));
                        }
                    }
                }
            }
        }
    }
    None
}

fn set_env_var(env: &mut Env, name: &str, val: J) {
    if let Some(slot) = env.vars.iter_mut().find(|(k, _)| k == name) {
        slot.1 = val;
    } else {
        env.vars.push((name.to_string(), val));
    }
}

fn bind_pat_into(pat: &BindPat, val: &J, env: &mut Env) -> Result<(), JE> {
    match pat {
        BindPat::Var(n) => {
            set_env_var(env, n, val.clone());
            Ok(())
        }
        BindPat::Arr(ps) => match val {
            J::Arr(a) => {
                for (idx, sub) in ps.iter().enumerate() {
                    let elem = a.get(idx).unwrap_or(&J::Null);
                    bind_pat_into(sub, elem, env)?;
                }
                Ok(())
            }
            J::Null => {
                for sub in ps {
                    bind_pat_into(sub, &J::Null, env)?;
                }
                Ok(())
            }
            _ => Err(format!("Cannot index {} with number", val.kind()).into()),
        },
        BindPat::Obj(entries) => match val {
            J::Obj(_) => {
                for e in entries {
                    let elem = val.get(&e.key).unwrap_or(&J::Null);
                    if let Some(kv) = &e.bind_key_var {
                        set_env_var(env, kv, elem.clone());
                    }
                    bind_pat_into(&e.pat, elem, env)?;
                }
                Ok(())
            }
            J::Null => {
                for e in entries {
                    if let Some(kv) = &e.bind_key_var {
                        set_env_var(env, kv, J::Null);
                    }
                    bind_pat_into(&e.pat, &J::Null, env)?;
                }
                Ok(())
            }
            _ => Err(format!("Cannot index {} with string", val.kind()).into()),
        },
    }
}

fn eval_inner(f: &F, v: &J, env: &Env, out: &mut dyn FnMut(J) -> R) -> R {
    match f {
        F::Identity => out(v.clone()),
        F::Recurse => eval_recurse(v, 0, out),
        F::Bind(bx) => {
            let (expr, pat, body) = &**bx;
            eval(expr, v, env, &mut |bv| {
                let mut child = env.child();
                bind_pat_into(pat, &bv, &mut child)?;
                eval(body, v, &child, out)
            })
        }
        F::Reduce(bx) => {
            let (expr, pat, init, upd) = &**bx;
            if let Some(var) = pat.as_simple_var() {
                if let Some(res) = eval_reduce_fast(expr, var, init, upd, v, out) {
                    return res;
                }
            }
            eval(init, v, env, &mut |mut acc| {
                let mut child = env.child();
                let simple_slot = pat.as_simple_var().map(|var| {
                    match child.vars.iter().position(|(k, _)| k == var) {
                        Some(idx) => idx,
                        None => {
                            child.vars.push((var.to_string(), J::Null));
                            child.vars.len() - 1
                        }
                    }
                });
                eval(expr, v, env, &mut |item| {
                    if let Some(slot_idx) = simple_slot {
                        child.vars[slot_idx].1 = item;
                    } else {
                        bind_pat_into(pat, &item, &mut child)?;
                    }
                    let mut next_acc: Option<J> = None;
                    eval(upd, &acc, &child, &mut |u| {
                        next_acc = Some(u);
                        Ok(())
                    })?;
                    if let Some(na) = next_acc {
                        acc = na;
                    }
                    Ok(())
                })?;
                out(acc)
            })
        }
        F::Foreach(bx) => {
            let (expr, pat, init, upd, ext) = &**bx;
            eval(init, v, env, &mut |mut acc| {
                let mut child = env.child();
                let simple_slot = pat.as_simple_var().map(|var| {
                    match child.vars.iter().position(|(k, _)| k == var) {
                        Some(idx) => idx,
                        None => {
                            child.vars.push((var.to_string(), J::Null));
                            child.vars.len() - 1
                        }
                    }
                });
                eval(expr, v, env, &mut |bv| {
                    if let Some(slot_idx) = simple_slot {
                        child.vars[slot_idx].1 = bv;
                    } else {
                        bind_pat_into(pat, &bv, &mut child)?;
                    }
                    let nexts = collect(upd, &acc, &child)?;
                    for nv in nexts {
                        acc = nv;
                        if let Some(ex) = ext {
                            eval(ex, &acc, &child, out)?;
                        } else {
                            out(acc.clone())?;
                        }
                    }
                    Ok(())
                })
            })
        }
        F::Label(lname, body) => {
            match eval(body, v, env, out) {
                Ok(()) => Ok(()),
                Err(e) if e.pass == JQ_BREAK_PASS && e.msg == *lname => Ok(()),
                Err(e) => Err(e),
            }
        }
        F::Break(lname) => {
            Err(JE { msg: lname.clone(), pass: JQ_BREAK_PASS, val: None })
        }
        F::Format(fmt_name) => eval_format(fmt_name, v, out),
        F::Lit(j) => out(j.clone()),
        F::StrInterp(parts) => {
            fn push_j_tostring(buf: &mut String, val: &J) {
                match val {
                    J::Str(s) => buf.push_str(s),
                    other => dump(buf, other, None, 0, false),
                }
            }
            fn emit_interp(
                parts: &[StrPart],
                idx: usize,
                v: &J,
                env: &Env,
                buf: &mut String,
                out: &mut dyn FnMut(J) -> R,
            ) -> R {
                if idx >= parts.len() {
                    return out(J::Str(buf.as_str().into()));
                }
                match &parts[idx] {
                    StrPart::Lit(s) => {
                        let mark = buf.len();
                        buf.push_str(s);
                        let r = emit_interp(parts, idx + 1, v, env, buf, out);
                        buf.truncate(mark);
                        r
                    }
                    StrPart::Expr(e) => {
                        if let Some(val) = eval_leaf_ref(e, v) {
                            let mark = buf.len();
                            push_j_tostring(buf, val);
                            let r = emit_interp(parts, idx + 1, v, env, buf, out);
                            buf.truncate(mark);
                            return r;
                        }
                        let vals = collect(e, v, env)?;
                        let mark = buf.len();
                        for val in &vals {
                            buf.truncate(mark);
                            push_j_tostring(buf, val);
                            emit_interp(parts, idx + 1, v, env, buf, out)?;
                        }
                        buf.truncate(mark);
                        Ok(())
                    }
                }
            }
            let mut buf = String::with_capacity(64);
            emit_interp(parts, 0, v, env, &mut buf, out)
        }
        F::Var(n) => match env.vars.iter().find(|(k, _)| k == n) {
            Some((_, j)) => out(j.clone()),
            None if n == "ENV" => out(env.env_obj()),
            None => Err(format!("${} is not defined", n).into()),
        },
        F::Index(t, k, opt) => {
            if let F::Lit(kv) = &**k {
                return eval(t, v, env, &mut |tv| match index(&tv, kv) {
                    Ok(val) => out(val),
                    Err(_) if *opt => Ok(()),
                    Err(e) => Err(e.into()),
                });
            }
            let ks = collect(k, v, env)?;
            eval(t, v, env, &mut |tv| {
                for kv in &ks {
                    match index(&tv, kv) {
                        Ok(val) => out(val)?,
                        Err(_) if *opt => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                Ok(())
            })
        }
        F::Slice(t, sf, ef, opt) => {
            let starts = match sf {
                Some(f) => collect(f, v, env)?,
                None => vec![J::Null],
            };
            let ends = match ef {
                Some(f) => collect(f, v, env)?,
                None => vec![J::Null],
            };
            let slice_one = |tv: &J, sv: &J, ev: &J| -> Result<J, String> {
                let norm = |idx: &J, len: usize, is_end: bool| -> Result<usize, String> {
                    match idx {
                        J::Null => Ok(if is_end { len } else { 0 }),
                        J::Num(n, _) => {
                            if n.is_nan() {
                                return Ok(if is_end { len } else { 0 });
                            }
                            let x = if is_end { n.ceil() } else { n.floor() };
                            let adj = if x < 0.0 { len as f64 + x } else { x };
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
                match tv {
                    J::Null => Ok(J::Null),
                    J::Arr(a) => {
                        let s = norm(sv, a.len(), false)?;
                        let e = norm(ev, a.len(), true)?;
                        if s >= e {
                            Ok(J::Arr(Rc::new(Vec::new())))
                        } else {
                            Ok(J::Arr(Rc::new(a[s..e].to_vec())))
                        }
                    }
                    J::Str(st) => {
                        if st.is_ascii() {
                            let s = norm(sv, st.len(), false)?;
                            let e = norm(ev, st.len(), true)?;
                            if s >= e {
                                Ok(J::Str(Rc::from("")))
                            } else {
                                Ok(J::Str(Rc::from(&st[s..e])))
                            }
                        } else {
                            let nchars = st.chars().count();
                            let s = norm(sv, nchars, false)?;
                            let e = norm(ev, nchars, true)?;
                            if s >= e {
                                Ok(J::Str(Rc::from("")))
                            } else {
                                let sub: String = st.chars().skip(s).take(e - s).collect();
                                Ok(J::Str(sub.into()))
                            }
                        }
                    }
                    _ => Err(format!("Cannot slice {} ({})", tv.kind(), short(tv))),
                }
            };
            eval(t, v, env, &mut |tv| {
                for sv in &starts {
                    for ev in &ends {
                        match slice_one(&tv, sv, ev) {
                            Ok(val) => out(val)?,
                            Err(_) if *opt => {}
                            Err(e) => return Err(e.into()),
                        }
                    }
                }
                Ok(())
            })
        }
        F::If(cond, th, el) => eval(cond, v, env, &mut |cv| {
            if cv.truthy() {
                eval(th, v, env, out)
            } else {
                eval(el, v, env, out)
            }
        }),
        F::Iterate(t, opt) => {
            if matches!(**t, F::Identity) {
                return match v {
                    J::Arr(a) => {
                        for x in a.iter() {
                            out(x.clone())?;
                        }
                        Ok(())
                    }
                    J::Obj(o) => {
                        for (_, x) in o.iter() {
                            out(x.clone())?;
                        }
                        Ok(())
                    }
                    _ if *opt => Ok(()),
                    _ => Err(format!(
                        "Cannot iterate over {}{}",
                        v.kind(),
                        if matches!(v, J::Null) { String::new() } else { format!(" ({})", short(v)) }
                    )
                    .into()),
                };
            }
            eval(t, v, env, &mut |tv| match &tv {
                J::Arr(a) => {
                    for x in a.iter() {
                        out(x.clone())?;
                    }
                    Ok(())
                }
                J::Obj(o) => {
                    for (_, x) in o.iter() {
                        out(x.clone())?;
                    }
                    Ok(())
                }
                _ if *opt => Ok(()),
                _ => Err(format!(
                    "Cannot iterate over {}{}",
                    tv.kind(),
                    if matches!(tv, J::Null) { String::new() } else { format!(" ({})", short(&tv)) }
                )
                .into()),
            })
        }
        F::Try(e) => {
            let r = eval(e, v, env, &mut |x| {
                out(x).map_err(|mut e| {
                    if e.pass != JQ_BREAK_PASS && e.pass != JQ_HALT_PASS {
                        e.pass += 1;
                    }
                    e
                })
            });
            match r {
                Err(e) if e.pass == JQ_BREAK_PASS || e.pass == JQ_HALT_PASS => Err(e),
                Err(mut e) if e.pass > 0 => {
                    e.pass -= 1;
                    Err(e)
                }
                _ => Ok(()),
            }
        }
        F::TryCatch(body, handler) => {
            let r = eval(body, v, env, &mut |x| {
                out(x).map_err(|mut e| {
                    if e.pass != JQ_BREAK_PASS && e.pass != JQ_HALT_PASS {
                        e.pass += 1;
                    }
                    e
                })
            });
            match r {
                Ok(()) => Ok(()),
                Err(e) if e.pass == JQ_BREAK_PASS || e.pass == JQ_HALT_PASS => Err(e),
                Err(mut e) if e.pass > 0 => {
                    e.pass -= 1;
                    Err(e)
                }
                Err(e) => {
                    if let Some(h) = handler {
                        let ev = e.val.unwrap_or_else(|| J::Str(e.msg.into()));
                        eval(h, &ev, env, out)
                    } else {
                        Ok(())
                    }
                }
            }
        }
        F::Pipe(a, b) => {
            if let (F::Call("split", sargs), F::Call("join", jargs)) = (&**a, &**b) {
                if sargs.len() == 1 && jargs.len() == 1 {
                    if let (F::Lit(J::Str(sep)), F::Lit(J::Str(rep)), J::Str(s)) = (&sargs[0], &jargs[0], v) {
                        if !sep.is_empty() {
                            return out(J::Str(s.replace(sep.as_ref(), rep.as_ref()).into()));
                        }
                    }
                }
            }
            if matches!(&**a, F::Call("to_entries", ta) if ta.is_empty()) {
                if let F::Pipe(m, fe) = &**b {
                    if matches!(&**fe, F::Call("from_entries", fa) if fa.is_empty()) {
                        if let F::Call("map", margs) = &**m {
                            if margs.len() == 1 {
                                if let F::Call("select", sargs) = &margs[0] {
                                    if sargs.len() == 1 {
                                        if let Some(res) = try_eval_entries_select(v, &sargs[0], env, out) {
                                            return res;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            eval(a, v, env, &mut |x| eval(b, &x, env, out))
        }
        F::Update(o, lhs, rhs) => update(o, lhs, rhs, v, env, out),
        F::Comma(items) => {
            for x in items {
                eval(x, v, env, out)?;
            }
            Ok(())
        }
        F::Bin(o, a, b) => {
            let rs = collect(b, v, env)?;
            let ls = collect(a, v, env)?;
            for r in &rs {
                for l in &ls {
                    out(match *o {
                        "==" => J::Bool(cmp(l, r).is_eq()),
                        "!=" => J::Bool(!cmp(l, r).is_eq()),
                        "<" => J::Bool(cmp(l, r).is_lt()),
                        "<=" => J::Bool(cmp(l, r).is_le()),
                        ">" => J::Bool(cmp(l, r).is_gt()),
                        ">=" => J::Bool(cmp(l, r).is_ge()),
                        _ => arith(o, l, r)?,
                    })?;
                }
            }
            Ok(())
        }
        F::And(a, b) => eval(a, v, env, &mut |l| {
            if !l.truthy() {
                return out(J::Bool(false));
            }
            eval(b, v, env, &mut |r| out(J::Bool(r.truthy())))
        }),
        F::Or(a, b) => eval(a, v, env, &mut |l| {
            if l.truthy() {
                return out(J::Bool(true));
            }
            eval(b, v, env, &mut |r| out(J::Bool(r.truthy())))
        }),
        F::Alt(a, b) => {
            let mut good = vec![];
            eval(a, v, env, &mut |x| {
                if x.truthy() {
                    good.push(x);
                }
                Ok(())
            })?;
            if good.is_empty() {
                eval(b, v, env, out)
            } else {
                for x in good {
                    out(x)?;
                }
                Ok(())
            }
        }
        F::Neg(e) => eval(e, v, env, &mut |x| match x {
            J::Num(n, lit) => {
                let nlit = lit.map(|l| {
                    l.strip_prefix('-')
                        .map(|r| Rc::from(r))
                        .unwrap_or_else(|| Rc::from(format!("-{}", l)))
                });
                out(J::Num(-n, nlit))
            }
            other => Err(format!("{} ({}) cannot be negated", other.kind(), short(&other)).into()),
        }),
        F::Collect(e) => {
            let items = match e {
                Some(e) => collect(e, v, env)?,
                None => vec![],
            };
            out(J::Arr(Rc::new(items)))
        }
        F::Object(items) => {
            // Ultra-fast path for `{id, name, score}` / `{k: .f, k2: lit}` where every key is a
            // literal string and every value is a single-output leaf (Identity / Lit / `.field`).
            let all_simple = items.iter().all(|(kf, vf)| {
                matches!(kf, F::Lit(J::Str(_)))
                    && match vf {
                        F::Identity | F::Lit(_) => true,
                        F::Index(t, k, _) => matches!(**t, F::Identity) && matches!(**k, F::Lit(_)),
                        _ => false,
                    }
            });
            if all_simple {
                let mut obj = JObj::with_capacity(items.len());
                for (kf, vf) in items {
                    let F::Lit(J::Str(ks)) = kf else { unreachable!() };
                    let val = match vf {
                        F::Identity => v.clone(),
                        F::Lit(j) => j.clone(),
                        F::Index(_, k, opt) => {
                            let F::Lit(kv) = &**k else { unreachable!() };
                            match index(v, kv) {
                                Ok(val) => val,
                                Err(_) if *opt => return Ok(()),
                                Err(e) => return Err(e.into()),
                            }
                        }
                        _ => unreachable!(),
                    };
                    obj.insert(ks.clone(), val);
                }
                return out(J::Obj(Rc::new(obj)));
            }
            // Fast path: most object constructors emit exactly one key & one value per entry.
            // Build one JObj in-place and only materialize Cartesian Vec<JObj> if any entry yields >1 output.
            let mut single: Option<JObj> = Some(JObj::with_capacity(items.len()));
            let mut acc: Vec<JObj> = Vec::new();
            for (kf, vf) in items {
                let mut k_first: Option<Rc<str>> = None;
                let mut k_extra: Vec<Rc<str>> = Vec::new();
                if let F::Lit(J::Str(ks)) = kf {
                    k_first = Some(ks.clone());
                } else {
                    eval(kf, v, env, &mut |k| {
                        let J::Str(ks) = k else {
                            return Err("Object keys must be strings".to_string().into());
                        };
                        if k_first.is_none() {
                            k_first = Some(ks);
                        } else {
                            k_extra.push(ks);
                        }
                        Ok(())
                    })?;
                }
                let mut v_first: Option<J> = None;
                let mut v_extra: Vec<J> = Vec::new();
                eval(vf, v, env, &mut |val| {
                    if v_first.is_none() {
                        v_first = Some(val);
                    } else {
                        v_extra.push(val);
                    }
                    Ok(())
                })?;
                let (Some(k0), Some(v0)) = (k_first, v_first) else {
                    return Ok(());
                };
                if k_extra.is_empty() && v_extra.is_empty() {
                    if let Some(ref mut obj) = single {
                        obj.insert(k0, v0);
                    } else {
                        for m in &mut acc {
                            m.insert(k0.clone(), v0.clone());
                        }
                    }
                } else {
                    if let Some(obj) = single.take() {
                        acc.push(obj);
                    }
                    let mut next = Vec::with_capacity(acc.len() * (1 + k_extra.len()) * (1 + v_extra.len()));
                    for base in &acc {
                        for k in std::iter::once(&k0).chain(k_extra.iter()) {
                            for val in std::iter::once(&v0).chain(v_extra.iter()) {
                                let mut m = base.clone();
                                m.insert(k.clone(), val.clone());
                                next.push(m);
                            }
                        }
                    }
                    acc = next;
                }
            }
            if let Some(obj) = single {
                out(J::Obj(Rc::new(obj)))?;
            } else {
                for m in acc {
                    out(J::Obj(Rc::new(m)))?;
                }
            }
            Ok(())
        }
        F::Call(name, args) => match *name {
            "empty" => Ok(()),
            "not" => out(J::Bool(!v.truthy())),
            "del" => {
                let ps = all_paths(&args[0], v, env)?;
                let res = delpaths(v, ps)?;
                out(res)
            }
            "length" => out(length(v)?),
            "type" => out(J::Str(v.kind().into())),
            "keys" | "keys_unsorted" => match v {
                J::Obj(o) => {
                    let ks: Vec<Rc<str>> = if *name == "keys" { sorted_keys(o) } else { o.iter().map(|(k, _)| k.clone()).collect() };
                    out(J::Arr(Rc::new(ks.into_iter().map(J::Str).collect())))
                }
                J::Arr(a) => out(J::Arr(Rc::new((0..a.len()).map(|i| J::num(i as f64)).collect()))),
                _ => Err(format!("{} ({}) has no keys", v.kind(), short(v)).into()),
            },
            "add" => {
                if args.len() == 1 {
                    let mut acc: Option<J> = None;
                    eval(&args[0], v, env, &mut |x| {
                        if matches!(x, J::Null) {
                            return Ok(());
                        }
                        acc = Some(match acc.take() {
                            None => x,
                            Some(cur) => arith("+", &cur, &x)?,
                        });
                        Ok(())
                    })?;
                    return out(acc.unwrap_or(J::Null));
                }
                let fold_slice = |items: &[J]| -> Result<J, JE> {
                    let mut idx = 0;
                    while idx < items.len() && matches!(items[idx], J::Null) {
                        idx += 1;
                    }
                    if idx >= items.len() {
                        return Ok(J::Null);
                    }
                    if let J::Num(first, _) = items[idx] {
                        let mut sum = first;
                        let mut k = idx + 1;
                        while k < items.len() {
                            match items[k] {
                                J::Num(x, _) => sum += x,
                                J::Null => {}
                                _ => {
                                    let mut acc = J::num(sum);
                                    for x in &items[k..] {
                                        acc = arith("+", &acc, x)?;
                                    }
                                    return Ok(acc);
                                }
                            }
                            k += 1;
                        }
                        return Ok(J::num(sum));
                    }
                    let mut acc = items[idx].clone();
                    for x in &items[idx + 1..] {
                        acc = arith("+", &acc, x)?;
                    }
                    Ok(acc)
                };
                match v {
                    J::Arr(a) => out(fold_slice(a)?),
                    J::Obj(o) => {
                        let mut acc = J::Null;
                        for (_, x) in o.iter() {
                            acc = arith("+", &acc, x)?;
                        }
                        out(acc)
                    }
                    _ => Err(format!(
                        "Cannot iterate over {}{}",
                        v.kind(),
                        if matches!(v, J::Null) { String::new() } else { format!(" ({})", short(v)) }
                    )
                    .into()),
                }
            }
            "has" => eval(&args[0], v, env, &mut |k| {
                let b = match (v, &k) {
                    (J::Null, J::Str(_)) | (J::Null, J::Num(..)) => false,
                    (J::Obj(_), J::Str(s)) => v.get(s).is_some(),
                    (J::Arr(a), J::Num(n, _)) => *n >= 0.0 && (*n as usize) < a.len(),
                    _ => return Err(format!("Cannot check whether {} has a {} key", v.kind(), k.kind()).into()),
                };
                out(J::Bool(b))
            }),
            "select" => eval(&args[0], v, env, &mut |c| if c.truthy() { out(v.clone()) } else { Ok(()) }),
            "to_entries" => out(to_entries(v)?),
            "from_entries" => out(from_entries(v)?),
            "with_entries" => {
                if let F::Call("select", sargs) = &args[0] {
                    if sargs.len() == 1 {
                        if let Some(res) = try_eval_entries_select(v, &sargs[0], env, out) {
                            return res;
                        }
                    }
                }
                // to_entries | map(f) | from_entries
                let entries = to_entries(v)?;
                let mut res = Vec::new();
                if let J::Arr(a) = &entries {
                    res.reserve(a.len());
                    for x in a.iter() {
                        eval(&args[0], x, env, &mut |y| {
                            res.push(y);
                            Ok(())
                        })?;
                    }
                }
                out(from_entries_slice(&res)?)
            }
            "map" => match v {
                J::Arr(a) => {
                    let (pred_opt, proj): (Option<&F>, &F) = match &args[0] {
                        F::Pipe(pa, pb) => match &**pa {
                            F::Call("select", sargs) if sargs.len() == 1 => (Some(&sargs[0]), &**pb),
                            _ => (None, &args[0]),
                        },
                        other => (None, other),
                    };
                    let mut res = Vec::with_capacity(if pred_opt.is_some() { a.len() / 2 } else { a.len() });
                    let mut idx = 0usize;
                    while idx < a.len() {
                        let x = &a[idx];
                        if let Some(pred) = pred_opt {
                            match eval_pred_fast(pred, x) {
                                Some(Ok(true)) => {}
                                Some(Ok(false)) => {
                                    idx += 1;
                                    continue;
                                }
                                Some(Err(e)) => return Err(e),
                                None => break,
                            }
                        }
                        if let Some(val) = eval_leaf_ref(proj, x) {
                            res.push(val.clone());
                            idx += 1;
                        } else {
                            break;
                        }
                    }
                    for x in &a[idx..] {
                        eval(&args[0], x, env, &mut |y| {
                            res.push(y);
                            Ok(())
                        })?;
                    }
                    out(J::Arr(Rc::new(res)))
                }
                J::Obj(o) => {
                    let mut res = Vec::with_capacity(o.len());
                    for (_, x) in o.iter() {
                        eval(&args[0], x, env, &mut |y| {
                            res.push(y);
                            Ok(())
                        })?;
                    }
                    out(J::Arr(Rc::new(res)))
                }
                _ => Err(format!(
                    "Cannot iterate over {}{}",
                    v.kind(),
                    if matches!(v, J::Null) { String::new() } else { format!(" ({})", short(v)) }
                )
                .into()),
            },
            "values" => if matches!(v, J::Null) { Ok(()) } else { out(v.clone()) },
            "sort" => match v {
                J::Arr(a) => {
                    let mut res = a.to_vec();
                    res.sort_by(cmp);
                    out(J::Arr(Rc::new(res)))
                }
                _ => Err(format!("{} ({}) cannot be sorted, as it is not an array", v.kind(), short(v)).into()),
            },
            "unique" => match v {
                J::Arr(a) => {
                    let mut res = a.to_vec();
                    res.sort_by(cmp);
                    res.dedup_by(|x, y| cmp(x, y).is_eq());
                    out(J::Arr(Rc::new(res)))
                }
                _ => Err(format!("{} ({}) cannot be sorted, as it is not an array", v.kind(), short(v)).into()),
            },
            "reverse" => match v {
                J::Arr(a) => {
                    let mut res = a.to_vec();
                    res.reverse();
                    out(J::Arr(Rc::new(res)))
                }
                _ => Err(format!("Cannot reverse {} ({})", v.kind(), short(v)).into()),
            },
            "min" | "max" => match v {
                J::Arr(a) => {
                    let best = if *name == "min" {
                        a.iter().min_by(|x, y| cmp(x, y))
                    } else {
                        a.iter().max_by(|x, y| cmp(x, y))
                    };
                    out(best.cloned().unwrap_or(J::Null))
                }
                _ => Err(format!("{} ({}) cannot be iterated over", v.kind(), short(v)).into()),
            },
            "sort_by" | "group_by" | "unique_by" => match v {
                J::Arr(a) => {
                    // Zero-clone borrowed-key fast path for `sort_by(.field)` / `group_by(.field)` / `unique_by(.field)`
                    // on arrays of JSON objects/nulls (avoids cloning 50k+ key strings and invoking `eval` per item).
                    let simple_field: Option<&str> = match &args[0] {
                        F::Index(base, kf, _) if matches!(**base, F::Identity) => match &**kf {
                            F::Lit(J::Str(k)) => Some(k.as_ref()),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(fk) = simple_field {
                        if a.iter().all(|x| matches!(x, J::Obj(_) | J::Null)) {
                            let first_k = a.first().and_then(|x| x.get(fk));
                            // Fast path 1: all keys are finite canonical numbers (inline f64 sort, zero pointer chase).
                            if matches!(first_k, Some(J::Num(f, None)) if !f.is_nan()) {
                                let mut num_keys: Vec<(f64, usize)> = Vec::with_capacity(a.len());
                                let mut all_num = true;
                                for (idx, x) in a.iter().enumerate() {
                                    match x.get(fk) {
                                        Some(J::Num(f, None)) if !f.is_nan() => {
                                            num_keys.push((if *f == 0.0 { 0.0 } else { *f }, idx));
                                        }
                                        _ => {
                                            all_num = false;
                                            break;
                                        }
                                    }
                                }
                                if all_num {
                                    num_keys.sort_by(|(ka, _), (kb, _)| ka.total_cmp(kb));
                                    return match *name {
                                        "sort_by" => {
                                            let res = num_keys.into_iter().map(|(_, i)| a[i].clone()).collect();
                                            out(J::Arr(Rc::new(res)))
                                        }
                                        "unique_by" => {
                                            let mut res = Vec::new();
                                            let mut prev: Option<f64> = None;
                                            for (k, i) in num_keys {
                                                if prev.is_none_or(|p| p != k) {
                                                    res.push(a[i].clone());
                                                    prev = Some(k);
                                                }
                                            }
                                            out(J::Arr(Rc::new(res)))
                                        }
                                        _ => {
                                            let mut groups: Vec<J> = Vec::new();
                                            let mut cur: Vec<J> = Vec::new();
                                            let mut prev: Option<f64> = None;
                                            for (k, i) in num_keys {
                                                if let Some(p) = prev {
                                                    if p != k {
                                                        groups.push(J::Arr(Rc::new(std::mem::take(&mut cur))));
                                                        prev = Some(k);
                                                    }
                                                } else {
                                                    prev = Some(k);
                                                }
                                                cur.push(a[i].clone());
                                            }
                                            if !cur.is_empty() {
                                                groups.push(J::Arr(Rc::new(cur)));
                                            }
                                            out(J::Arr(Rc::new(groups)))
                                        }
                                    };
                                }
                            }
                            // Fast path 2: all keys are strings (inline &str sort, zero J::rank/cmp dispatch).
                            if matches!(first_k, Some(J::Str(_))) {
                                let mut str_keys: Vec<(&str, usize)> = Vec::with_capacity(a.len());
                                let mut all_str = true;
                                for (idx, x) in a.iter().enumerate() {
                                    match x.get(fk) {
                                        Some(J::Str(s)) => str_keys.push((s.as_ref(), idx)),
                                        _ => {
                                            all_str = false;
                                            break;
                                        }
                                    }
                                }
                                if all_str {
                                    str_keys.sort_by(|(ka, _), (kb, _)| ka.as_bytes().cmp(kb.as_bytes()));
                                    return match *name {
                                        "sort_by" => {
                                            let res = str_keys.into_iter().map(|(_, i)| a[i].clone()).collect();
                                            out(J::Arr(Rc::new(res)))
                                        }
                                        "unique_by" => {
                                            let mut res = Vec::new();
                                            let mut prev: Option<&str> = None;
                                            for (k, i) in str_keys {
                                                if prev.is_none_or(|p| p.as_bytes() != k.as_bytes()) {
                                                    res.push(a[i].clone());
                                                    prev = Some(k);
                                                }
                                            }
                                            out(J::Arr(Rc::new(res)))
                                        }
                                        _ => {
                                            let mut groups: Vec<J> = Vec::new();
                                            let mut cur: Vec<J> = Vec::new();
                                            let mut prev: Option<&str> = None;
                                            for (k, i) in str_keys {
                                                if let Some(p) = prev {
                                                    if p.as_bytes() != k.as_bytes() {
                                                        groups.push(J::Arr(Rc::new(std::mem::take(&mut cur))));
                                                        prev = Some(k);
                                                    }
                                                } else {
                                                    prev = Some(k);
                                                }
                                                cur.push(a[i].clone());
                                            }
                                            if !cur.is_empty() {
                                                groups.push(J::Arr(Rc::new(cur)));
                                            }
                                            out(J::Arr(Rc::new(groups)))
                                        }
                                    };
                                }
                            }
                            #[inline]
                            fn cmp_opt_j(a: Option<&J>, b: Option<&J>) -> std::cmp::Ordering {
                                match (a, b) {
                                    (Some(x), Some(y)) => cmp(x, y),
                                    (None, None) => std::cmp::Ordering::Equal,
                                    (None, Some(y)) => cmp(&J::Null, y),
                                    (Some(x), None) => cmp(x, &J::Null),
                                }
                            }
                            let mut keyed: Vec<(Option<&J>, usize)> = Vec::with_capacity(a.len());
                            for (idx, x) in a.iter().enumerate() {
                                keyed.push((x.get(fk), idx));
                            }
                            keyed.sort_by(|(ka, _), (kb, _)| cmp_opt_j(*ka, *kb));
                            return match *name {
                                "sort_by" => {
                                    let res = keyed.into_iter().map(|(_, i)| a[i].clone()).collect();
                                    out(J::Arr(Rc::new(res)))
                                }
                                "unique_by" => {
                                    let mut res = Vec::new();
                                    let mut prev: Option<Option<&J>> = None;
                                    for (k, i) in keyed {
                                        if prev.is_none_or(|p| !cmp_opt_j(p, k).is_eq()) {
                                            res.push(a[i].clone());
                                            prev = Some(k);
                                        }
                                    }
                                    out(J::Arr(Rc::new(res)))
                                }
                                _ => {
                                    let mut groups: Vec<J> = Vec::new();
                                    let mut cur: Vec<J> = Vec::new();
                                    let mut prev: Option<Option<&J>> = None;
                                    for (k, i) in keyed {
                                        if let Some(p) = prev {
                                            if !cmp_opt_j(p, k).is_eq() {
                                                groups.push(J::Arr(Rc::new(std::mem::take(&mut cur))));
                                                prev = Some(k);
                                            }
                                        } else {
                                            prev = Some(k);
                                        }
                                        cur.push(a[i].clone());
                                    }
                                    if !cur.is_empty() {
                                        groups.push(J::Arr(Rc::new(cur)));
                                    }
                                    out(J::Arr(Rc::new(groups)))
                                }
                            };
                        }
                    }
                    enum SortKey {
                        One(J),
                        Many(Vec<J>),
                    }
                    #[inline]
                    fn cmp_sort_key(a: &SortKey, b: &SortKey) -> std::cmp::Ordering {
                        match (a, b) {
                            (SortKey::One(x), SortKey::One(y)) => cmp(x, y),
                            (SortKey::One(x), SortKey::Many(ys)) => cmp_key_vecs(std::slice::from_ref(x), ys),
                            (SortKey::Many(xs), SortKey::One(y)) => cmp_key_vecs(xs, std::slice::from_ref(y)),
                            (SortKey::Many(xs), SortKey::Many(ys)) => cmp_key_vecs(xs, ys),
                        }
                    }
                    let mut keyed: Vec<(SortKey, usize)> = Vec::with_capacity(a.len());
                    for (idx, x) in a.iter().enumerate() {
                        let mut first: Option<J> = None;
                        let mut many: Option<Vec<J>> = None;
                        eval(&args[0], x, env, &mut |y| {
                            if let Some(ref mut v) = many {
                                v.push(y);
                            } else if let Some(f0) = first.take() {
                                many = Some(vec![f0, y]);
                            } else {
                                first = Some(y);
                            }
                            Ok(())
                        })?;
                        let key = if let Some(v) = many {
                            SortKey::Many(v)
                        } else if let Some(f0) = first {
                            SortKey::One(f0)
                        } else {
                            SortKey::Many(Vec::new())
                        };
                        keyed.push((key, idx));
                    }
                    keyed.sort_by(|(ka, _), (kb, _)| cmp_sort_key(ka, kb));
                    match *name {
                        "sort_by" => {
                            let res = keyed.into_iter().map(|(_, i)| a[i].clone()).collect();
                            out(J::Arr(Rc::new(res)))
                        }
                        "unique_by" => {
                            let mut res = Vec::new();
                            let mut prev: Option<SortKey> = None;
                            for (k, i) in keyed {
                                if prev.as_ref().is_none_or(|p| !cmp_sort_key(p, &k).is_eq()) {
                                    res.push(a[i].clone());
                                    prev = Some(k);
                                }
                            }
                            out(J::Arr(Rc::new(res)))
                        }
                        _ => {
                            // group_by
                            let mut groups: Vec<J> = Vec::new();
                            let mut cur: Vec<J> = Vec::new();
                            let mut prev: Option<SortKey> = None;
                            for (k, i) in keyed {
                                if let Some(ref p) = prev {
                                    if !cmp_sort_key(p, &k).is_eq() {
                                        groups.push(J::Arr(Rc::new(std::mem::take(&mut cur))));
                                        prev = Some(k);
                                    }
                                } else {
                                    prev = Some(k);
                                }
                                cur.push(a[i].clone());
                            }
                            if !cur.is_empty() {
                                groups.push(J::Arr(Rc::new(cur)));
                            }
                            out(J::Arr(Rc::new(groups)))
                        }
                    }
                }
                _ => Err(format!("{} ({}) cannot be sorted, as it is not an array", v.kind(), short(v)).into()),
            },
            "min_by" | "max_by" => match v {
                J::Arr(a) => {
                    if a.is_empty() {
                        return out(J::Null);
                    }
                    let want_max = *name == "max_by";
                    let mut best_idx = 0usize;
                    let mut best_k = collect(&args[0], &a[0], env)?;
                    for (idx, x) in a.iter().enumerate().skip(1) {
                        let k = collect(&args[0], x, env)?;
                        let ord = cmp_key_vecs(&k, &best_k);
                        if (want_max && !ord.is_lt()) || (!want_max && ord.is_lt()) {
                            best_idx = idx;
                            best_k = k;
                        }
                    }
                    out(a[best_idx].clone())
                }
                _ => Err(format!("{} ({}) cannot be iterated over", v.kind(), short(v)).into()),
            },
            "flatten" => match v {
                J::Arr(a) => {
                    if args.is_empty() {
                        let mut res = Vec::with_capacity(a.len());
                        jq_flatten(a, None, 0, &mut res)?;
                        out(J::Arr(Rc::new(res)))
                    } else {
                        eval(&args[0], v, env, &mut |d| {
                            let J::Num(n, _) = d else {
                                return Err("Flatten depth must be a number".to_string().into());
                            };
                            if n < 0.0 {
                                return Err("Flatten depth must not be negative".to_string().into());
                            }
                            let depth = if n.is_finite() { n.trunc().min(1024.0) as usize } else { 1024 };
                            let mut res = Vec::with_capacity(a.len());
                            jq_flatten(a, Some(depth), 0, &mut res)?;
                            out(J::Arr(Rc::new(res)))
                        })
                    }
                }
                _ => Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into()),
            },
            "any" | "all" => {
                const SHORT_CIRCUIT: u32 = 1 << 30;
                let is_any = *name == "any";
                if args.len() == 2 {
                    let mut res = !is_any;
                    let r = eval(&args[0], v, env, &mut |x| {
                        eval(&args[1], &x, env, &mut |y| {
                            if is_any && y.truthy() {
                                res = true;
                                return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                            }
                            if !is_any && !y.truthy() {
                                res = false;
                                return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                            }
                            Ok(())
                        })
                    });
                    match r {
                        Ok(()) => {}
                        Err(e) if e.pass == SHORT_CIRCUIT => {}
                        Err(e) => return Err(e),
                    }
                    return out(J::Bool(res));
                }
                let items = iter_items(v)?;
                if args.is_empty() {
                    let b = if is_any {
                        items.iter().any(J::truthy)
                    } else {
                        items.iter().all(J::truthy)
                    };
                    out(J::Bool(b))
                } else {
                    let mut res = !is_any;
                    for x in &items {
                        let r = eval(&args[0], x, env, &mut |y| {
                            if is_any && y.truthy() {
                                res = true;
                                return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                            }
                            if !is_any && !y.truthy() {
                                res = false;
                                return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                            }
                            Ok(())
                        });
                        match r {
                            Ok(()) => {}
                            Err(e) if e.pass == SHORT_CIRCUIT => break,
                            Err(e) => return Err(e),
                        }
                    }
                    out(J::Bool(res))
                }
            }
            "first" => {
                if args.is_empty() {
                    match v {
                        J::Arr(a) => out(a.first().cloned().unwrap_or(J::Null)),
                        _ => Err(format!("Cannot index {} with number", v.kind()).into()),
                    }
                } else {
                    const SHORT_CIRCUIT: u32 = 1 << 30;
                    let mut found: Option<J> = None;
                    let r = eval(&args[0], v, env, &mut |y| {
                        found = Some(y);
                        Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None })
                    });
                    match r {
                        Ok(()) => {}
                        Err(e) if e.pass == SHORT_CIRCUIT => {}
                        Err(e) => return Err(e),
                    }
                    if let Some(y) = found {
                        out(y)?;
                    }
                    Ok(())
                }
            }
            "last" => {
                if args.is_empty() {
                    match v {
                        J::Arr(a) => out(a.last().cloned().unwrap_or(J::Null)),
                        _ => Err(format!("Cannot index {} with number", v.kind()).into()),
                    }
                } else {
                    let mut found: Option<J> = None;
                    eval(&args[0], v, env, &mut |y| {
                        found = Some(y);
                        Ok(())
                    })?;
                    if let Some(y) = found {
                        out(y)?;
                    }
                    Ok(())
                }
            }
            "nth" => {
                if args.len() == 1 {
                    eval(&args[0], v, env, &mut |n| {
                        let J::Num(..) = n else {
                            return Err(format!("Cannot index {} with {}", v.kind(), n.kind()).into());
                        };
                        match v {
                            J::Arr(_) => out(index(v, &n).map_err(JE::from)?),
                            _ => Err(format!("Cannot index {} with number", v.kind()).into()),
                        }
                    })
                } else {
                    const SHORT_CIRCUIT: u32 = 1 << 30;
                    eval(&args[0], v, env, &mut |n| {
                        let J::Num(nf, _) = n else {
                            return Err(format!("Cannot index stream with {}", n.kind()).into());
                        };
                        if nf < 0.0 {
                            return Err("nth doesn't support negative indices".to_string().into());
                        }
                        let target = nf.trunc() as u64;
                        let mut idx = 0u64;
                        let mut found: Option<J> = None;
                        let r = eval(&args[1], v, env, &mut |y| {
                            if idx == target {
                                found = Some(y);
                                return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                            }
                            idx += 1;
                            Ok(())
                        });
                        match r {
                            Ok(()) => {}
                            Err(e) if e.pass == SHORT_CIRCUIT => {}
                            Err(e) => return Err(e),
                        }
                        if let Some(y) = found {
                            out(y)?;
                        }
                        Ok(())
                    })
                }
            }
            "limit" => {
                const SHORT_CIRCUIT: u32 = 1 << 30;
                eval(&args[0], v, env, &mut |n| {
                    let J::Num(nf, _) = n else {
                        return Err(format!("limit() count must be a number, not {}", n.kind()).into());
                    };
                    if nf < 0.0 {
                        return Err("limit doesn't support negative count".to_string().into());
                    }
                    let lim = nf.trunc() as u64;
                    if lim == 0 {
                        return Ok(());
                    }
                    let mut cnt = 0u64;
                    let r = eval(&args[1], v, env, &mut |y| {
                        out(y)?;
                        cnt += 1;
                        if cnt >= lim {
                            return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                        }
                        Ok(())
                    });
                    match r {
                        Ok(()) => Ok(()),
                        Err(e) if e.pass == SHORT_CIRCUIT => Ok(()),
                        Err(e) => Err(e),
                    }
                })
            }
            "skip" => eval(&args[0], v, env, &mut |n| {
                let J::Num(nf, _) = n else {
                    return Err(format!("skip() count must be a number, not {}", n.kind()).into());
                };
                if nf < 0.0 {
                    return Err("skip doesn't support negative count".to_string().into());
                }
                let mut rem = nf.trunc() as u64;
                eval(&args[1], v, env, &mut |y| {
                    if rem > 0 {
                        rem -= 1;
                        Ok(())
                    } else {
                        out(y)
                    }
                })
            }),
            "repeat" => {
                let mut stack = vec![v.clone()];
                let mut steps = 0usize;
                while let Some(cur) = stack.pop() {
                    let mut nexts = Vec::new();
                    let r = eval(&args[0], &cur, env, &mut |y| {
                        nexts.push(y);
                        Ok(())
                    });
                    match r {
                        Ok(()) => {
                            for y in &nexts {
                                out(y.clone())?;
                            }
                            steps += 1;
                            if steps > 1_000_000 {
                                return Err("repeat exceeded maximum iterations".to_string().into());
                            }
                            for y in nexts.into_iter().rev() {
                                stack.push(y);
                            }
                        }
                        Err(e) if e.pass == 0 => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            "bsearch" => eval(&args[0], v, env, &mut |target| {
                let J::Arr(a) = v else {
                    return Err(format!("{} ({}) cannot be searched from", v.kind(), short(v)).into());
                };
                let (mut lo, mut hi) = (0usize, a.len());
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    match cmp(&a[mid], &target) {
                        std::cmp::Ordering::Equal => return out(J::num(mid as f64)),
                        std::cmp::Ordering::Less => lo = mid + 1,
                        std::cmp::Ordering::Greater => hi = mid,
                    }
                }
                out(J::num(-1.0 - (lo as f64)))
            }),
            "combinations" => {
                let emit_combos = |lists: &[Vec<J>], out: &mut dyn FnMut(J) -> R| -> R {
                    if lists.is_empty() {
                        return out(J::Arr(Rc::new(Vec::new())));
                    }
                    if lists.iter().any(|l| l.is_empty()) {
                        return Ok(());
                    }
                    let mut idxs = vec![0usize; lists.len()];
                    loop {
                        let mut row = Vec::with_capacity(lists.len());
                        for (li, &idx) in idxs.iter().enumerate() {
                            row.push(lists[li][idx].clone());
                        }
                        out(J::Arr(Rc::new(row)))?;
                        let mut k = lists.len();
                        while k > 0 {
                            k -= 1;
                            idxs[k] += 1;
                            if idxs[k] < lists[k].len() {
                                break;
                            }
                            idxs[k] = 0;
                            if k == 0 {
                                return Ok(());
                            }
                        }
                    }
                };
                if args.is_empty() {
                    let J::Arr(a) = v else {
                        return Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into());
                    };
                    let mut lists = Vec::with_capacity(a.len());
                    for item in a.iter() {
                        let J::Arr(sub) = item else {
                            return Err(format!("Cannot iterate over {} ({})", item.kind(), short(item)).into());
                        };
                        lists.push((**sub).clone());
                    }
                    emit_combos(&lists, out)
                } else {
                    let J::Arr(a) = v else {
                        return Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into());
                    };
                    eval(&args[0], v, env, &mut |nv| {
                        let J::Num(nf, _) = nv else {
                            return Err("combinations count must be a number".to_string().into());
                        };
                        let n = if nf <= 0.0 { 0 } else { (nf.trunc() as usize).min(64) };
                        let lists = vec![(**a).clone(); n];
                        emit_combos(&lists, out)
                    })
                }
            }
            "isempty" => {
                const SHORT_CIRCUIT: u32 = 1 << 30;
                let mut empty = true;
                let r = eval(&args[0], v, env, &mut |_| {
                    empty = false;
                    Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None })
                });
                match r {
                    Ok(()) => {}
                    Err(e) if e.pass == SHORT_CIRCUIT => {}
                    Err(e) => return Err(e),
                }
                out(J::Bool(empty))
            }
            "range" => {
                let emit_range = |from: f64, to: f64, by: f64, out: &mut dyn FnMut(J) -> R| -> R {
                    if by == 0.0 || from.is_nan() || to.is_nan() || by.is_nan() {
                        return Ok(());
                    }
                    let mut cur = from;
                    let mut guard = 0usize;
                    while (by > 0.0 && cur < to) || (by < 0.0 && cur > to) {
                        out(J::num(cur))?;
                        cur += by;
                        guard += 1;
                        if guard > 10_000_000 {
                            return Err("range exceeded maximum iterations".to_string().into());
                        }
                    }
                    Ok(())
                };
                if args.len() == 1 {
                    eval(&args[0], v, env, &mut |to| {
                        let J::Num(t, _) = to else {
                            return Err("Range bounds must be numeric".to_string().into());
                        };
                        emit_range(0.0, t, 1.0, out)
                    })
                } else if args.len() == 2 {
                    eval(&args[0], v, env, &mut |fr| {
                        let J::Num(f, _) = fr else {
                            return Err("Range bounds must be numeric".to_string().into());
                        };
                        eval(&args[1], v, env, &mut |to| {
                            let J::Num(t, _) = to else {
                                return Err("Range bounds must be numeric".to_string().into());
                            };
                            emit_range(f, t, 1.0, out)
                        })
                    })
                } else {
                    eval(&args[0], v, env, &mut |fr| {
                        let J::Num(f, _) = fr else {
                            return Err("Range bounds must be numeric".to_string().into());
                        };
                        eval(&args[1], v, env, &mut |to| {
                            let J::Num(t, _) = to else {
                                return Err("Range bounds must be numeric".to_string().into());
                            };
                            eval(&args[2], v, env, &mut |byv| {
                                let J::Num(b, _) = byv else {
                                    return Err("Range bounds must be numeric".to_string().into());
                                };
                                emit_range(f, t, b, out)
                            })
                        })
                    })
                }
            }
            "while" => {
                let mut stack = vec![v.clone()];
                let mut steps = 0usize;
                while let Some(cur) = stack.pop() {
                    let conds = collect(&args[0], &cur, env)?;
                    for c in conds {
                        if c.truthy() {
                            out(cur.clone())?;
                            steps += 1;
                            if steps > 1_000_000 {
                                return Err("while exceeded maximum iterations".to_string().into());
                            }
                            let nexts = collect(&args[1], &cur, env)?;
                            for nx in nexts.into_iter().rev() {
                                stack.push(nx);
                            }
                        }
                    }
                }
                Ok(())
            }
            "until" => {
                let mut stack = vec![v.clone()];
                let mut steps = 0usize;
                while let Some(cur) = stack.pop() {
                    let conds = collect(&args[0], &cur, env)?;
                    for c in conds {
                        if c.truthy() {
                            out(cur.clone())?;
                        } else {
                            steps += 1;
                            if steps > 1_000_000 {
                                return Err("until exceeded maximum iterations".to_string().into());
                            }
                            let nexts = collect(&args[1], &cur, env)?;
                            for nx in nexts.into_iter().rev() {
                                stack.push(nx);
                            }
                        }
                    }
                }
                Ok(())
            }
            "error" => {
                let throw_val = |ev: J| -> R {
                    if matches!(ev, J::Null) {
                        return Ok(());
                    }
                    let msg = match &ev {
                        J::Str(s) => s.to_string(),
                        other => {
                            let mut buf = String::new();
                            dump(&mut buf, other, None, 0, false);
                            buf
                        }
                    };
                    Err(JE { msg, pass: 0, val: Some(ev) })
                };
                if args.is_empty() {
                    throw_val(v.clone())
                } else {
                    eval(&args[0], v, env, &mut |ev| throw_val(ev))
                }
            }
            "in" => eval(&args[0], v, env, &mut |container| {
                let b = match (&container, v) {
                    (J::Null, J::Str(_)) | (J::Null, J::Num(..)) => false,
                    (J::Obj(_), J::Str(s)) => container.get(s).is_some(),
                    (J::Arr(a), J::Num(n, _)) => *n >= 0.0 && (*n as usize) < a.len(),
                    _ => return Err(format!("Cannot check whether {} has a {} key", container.kind(), v.kind()).into()),
                };
                out(J::Bool(b))
            }),
            "tojson" => {
                let mut buf = String::new();
                dump(&mut buf, v, None, 0, false);
                out(J::Str(buf.into()))
            }
            "fromjson" => match v {
                J::Str(s) => {
                    let mut p = Parser::new(s.as_bytes());
                    p.ws();
                    let parsed = p.value(0).map_err(JE::from)?;
                    p.ws();
                    if p.i < p.s.len() {
                        return Err("parse error: trailing data in fromjson".to_string().into());
                    }
                    out(parsed)
                }
                _ => Err(format!("{} ({}) only strings can be parsed", v.kind(), short(v)).into()),
            },
            "floor" | "ceil" | "round" | "sqrt" | "fabs" | "abs" | "trunc" => match v {
                J::Num(n, _) => {
                    let res = match *name {
                        "floor" => n.floor(),
                        "ceil" => n.ceil(),
                        "round" => n.round(),
                        "sqrt" => n.sqrt(),
                        "fabs" | "abs" => n.abs(),
                        _ => n.trunc(),
                    };
                    out(J::num(res))
                }
                _ => Err(format!("{} ({}) number required", v.kind(), short(v)).into()),
            },
            "ltrim" | "rtrim" | "trim" => match v {
                J::Str(s) => {
                    let t = match *name {
                        "ltrim" => s.trim_start(),
                        "rtrim" => s.trim_end(),
                        _ => s.trim(),
                    };
                    out(J::Str(t.into()))
                }
                _ => Err(format!("{} ({}) only strings can be trimmed", v.kind(), short(v)).into()),
            },
            "nan" => out(J::num(f64::NAN)),
            "infinite" => out(J::num(f64::INFINITY)),
            "isnan" => out(J::Bool(matches!(v, J::Num(n, _) if n.is_nan()))),
            "isinfinite" => out(J::Bool(matches!(v, J::Num(n, _) if n.is_infinite()))),
            "isfinite" => out(J::Bool(matches!(v, J::Num(n, _) if n.is_finite()))),
            "isnormal" => out(J::Bool(matches!(v, J::Num(n, _) if n.is_normal()))),
            "utf8bytelength" => match v {
                J::Str(s) => out(J::num(s.len() as f64)),
                _ => Err(format!("{} ({}) only strings have UTF-8 byte length", v.kind(), short(v)).into()),
            },
            "explode" => match v {
                J::Str(s) => out(J::Arr(Rc::new(s.chars().map(|c| J::num(c as u32 as f64)).collect()))),
                _ => Err("explode input must be a string".to_string().into()),
            },
            "implode" => match v {
                J::Arr(a) => {
                    let mut buf = String::with_capacity(a.len());
                    for item in a.iter() {
                        match item {
                            J::Num(n, _) if n.is_finite() => {
                                let cp = n.trunc() as i64;
                                let ch = if (0..=0x10FFFF).contains(&cp) {
                                    char::from_u32(cp as u32).unwrap_or('\u{FFFD}')
                                } else {
                                    '\u{FFFD}'
                                };
                                buf.push(ch);
                            }
                            other => {
                                return Err(format!("{} ({}) can't be imploded, unicode codepoint needs to be numeric", other.kind(), short(other)).into());
                            }
                        }
                    }
                    out(J::Str(buf.into()))
                }
                _ => Err("implode input must be an array".to_string().into()),
            },
            "transpose" => match v {
                J::Arr(rows) => {
                    let mut max_len = 0usize;
                    for r in rows.iter() {
                        match r {
                            J::Arr(a) => max_len = max_len.max(a.len()),
                            other => return Err(format!("Cannot index {} with number", other.kind()).into()),
                        }
                    }
                    let mut res = Vec::with_capacity(max_len);
                    for col in 0..max_len {
                        let mut out_row = Vec::with_capacity(rows.len());
                        for r in rows.iter() {
                            if let J::Arr(a) = r {
                                out_row.push(a.get(col).cloned().unwrap_or(J::Null));
                            }
                        }
                        res.push(J::Arr(Rc::new(out_row)));
                    }
                    out(J::Arr(Rc::new(res)))
                }
                _ => Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into()),
            },
            "index" | "rindex" | "indices" => eval(&args[0], v, env, &mut |needle| {
                let positions = jq_index_positions(v, &needle)?;
                match *name {
                    "index" => out(positions.first().map_or(J::Null, |&i| J::num(i as f64))),
                    "rindex" => out(positions.last().map_or(J::Null, |&i| J::num(i as f64))),
                    _ => out(J::Arr(Rc::new(positions.into_iter().map(|i| J::num(i as f64)).collect()))),
                }
            }),
            "path" => paths(&args[0], v, &Vec::new(), env, &mut |p, _| {
                let mut arr = Vec::with_capacity(p.len());
                for seg in p {
                    match seg {
                        PathSeg::Key(k) => arr.push(k),
                        PathSeg::Slice(s, e) => {
                            let mut jo = JObj::with_capacity(2);
                            jo.insert(Rc::from("start"), J::num(s as f64));
                            jo.insert(Rc::from("end"), J::num(e as f64));
                            arr.push(J::Obj(Rc::new(jo)));
                        }
                    }
                }
                out(J::Arr(Rc::new(arr)))
            }),
            "paths" => {
                let pred = args.first();
                let mut cur_path = Vec::new();
                jq_emit_paths(v, &mut cur_path, pred, env, out)
            }
            "leaf_paths" => {
                let pred = F::Call("scalars", vec![]);
                let mut cur_path = Vec::new();
                jq_emit_paths(v, &mut cur_path, Some(&pred), env, out)
            }
            "getpath" => eval(&args[0], v, env, &mut |pv| {
                let segs = jq_val_to_path_segs(&pv)?;
                out(getpath(v, &segs)?)
            }),
            "setpath" => eval(&args[0], v, env, &mut |pv| {
                let segs = jq_val_to_path_segs(&pv)?;
                eval(&args[1], v, env, &mut |nv| out(setpath_owned(v.clone(), &segs, nv)?))
            }),
            "delpaths" => eval(&args[0], v, env, &mut |psv| {
                let J::Arr(arr) = psv else {
                    return Err("Paths must be specified as an array".to_string().into());
                };
                let mut ps = Vec::with_capacity(arr.len());
                for item in arr.iter() {
                    ps.push(jq_val_to_path_segs(item)?);
                }
                out(delpaths(v, ps)?)
            }),
            "map_values" => {
                if let Some((op, k, lhs_is_lit)) = try_simple_num_binop(&args[0]) {
                    let k_j = J::num(k);
                    let apply_one = |val: &J| -> Result<J, JE> {
                        if let J::Num(n, _) = val {
                            let (a, b) = if lhs_is_lit { (k, *n) } else { (*n, k) };
                            if op == "/" && b == 0.0 {
                                let (la, lb) = if lhs_is_lit { (&k_j, val) } else { (val, &k_j) };
                                return arith(op, la, lb).map_err(Into::into);
                            }
                            let r = match op {
                                "+" => a + b,
                                "-" => a - b,
                                "*" => a * b,
                                _ => a / b,
                            };
                            return Ok(J::num(r));
                        }
                        let (la, lb) = if lhs_is_lit { (&k_j, val) } else { (val, &k_j) };
                        arith(op, la, lb).map_err(Into::into)
                    };
                    return match v {
                        J::Obj(o) => {
                            let mut no = JObj::with_capacity(o.len());
                            for (key, val) in o.iter() {
                                no.insert(key.clone(), apply_one(val)?);
                            }
                            out(J::Obj(Rc::new(no)))
                        }
                        J::Arr(a) => {
                            let mut na = Vec::with_capacity(a.len());
                            for val in a.iter() {
                                na.push(apply_one(val)?);
                            }
                            out(J::Arr(Rc::new(na)))
                        }
                        _ => Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into()),
                    };
                }
                const FIRST_ONLY: u32 = (1 << 30) + 3;
                let eval_first = |elem: &J| -> Result<Option<J>, JE> {
                    let mut first = None;
                    let r = eval(&args[0], elem, env, &mut |y| {
                        first = Some(y);
                        Err(JE { msg: String::new(), pass: FIRST_ONLY, val: None })
                    });
                    match r {
                        Ok(()) => Ok(first),
                        Err(e) if e.pass == FIRST_ONLY => Ok(first),
                        Err(e) => Err(e),
                    }
                };
                match v {
                    J::Obj(o) => {
                        let mut no = JObj::with_capacity(o.len());
                        for (k, val) in o.iter() {
                            if let Some(nv) = eval_first(val)? {
                                no.insert(k.clone(), nv);
                            }
                        }
                        out(J::Obj(Rc::new(no)))
                    }
                    J::Arr(a) => {
                        let mut na = Vec::with_capacity(a.len());
                        for val in a.iter() {
                            if let Some(nv) = eval_first(val)? {
                                na.push(nv);
                            }
                        }
                        out(J::Arr(Rc::new(na)))
                    }
                    _ => Err(format!("Cannot iterate over {} ({})", v.kind(), short(v)).into()),
                }
            }
            "IN" => {
                const SHORT_CIRCUIT: u32 = 1 << 30;
                if args.len() == 1 {
                    let mut found = false;
                    let r = eval(&args[0], v, env, &mut |cand| {
                        if cmp(v, &cand) == std::cmp::Ordering::Equal {
                            found = true;
                            return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                        }
                        Ok(())
                    });
                    match r {
                        Ok(()) => {}
                        Err(e) if e.pass == SHORT_CIRCUIT => {}
                        Err(e) => return Err(e),
                    }
                    out(J::Bool(found))
                } else {
                    let targets = collect(&args[1], v, env)?;
                    let mut found = false;
                    let r = eval(&args[0], v, env, &mut |src_val| {
                        if targets.iter().any(|t| cmp(&src_val, t) == std::cmp::Ordering::Equal) {
                            found = true;
                            return Err(JE { msg: String::new(), pass: SHORT_CIRCUIT, val: None });
                        }
                        Ok(())
                    });
                    match r {
                        Ok(()) => {}
                        Err(e) if e.pass == SHORT_CIRCUIT => {}
                        Err(e) => return Err(e),
                    }
                    out(J::Bool(found))
                }
            }
            "INDEX" => {
                let mut map = JObj::default();
                let to_key = |kv: &J| -> Rc<str> {
                    match kv {
                        J::Str(s) => s.clone(),
                        other => {
                            let mut buf = String::new();
                            dump(&mut buf, other, None, 0, false);
                            Rc::from(buf)
                        }
                    }
                };
                if args.len() == 1 {
                    let items = iter_items(v)?;
                    for item in items {
                        eval(&args[0], &item, env, &mut |kv| {
                            map.insert(to_key(&kv), item.clone());
                            Ok(())
                        })?;
                    }
                } else {
                    eval(&args[0], v, env, &mut |item| {
                        eval(&args[1], &item, env, &mut |kv| {
                            map.insert(to_key(&kv), item.clone());
                            Ok(())
                        })
                    })?;
                }
                out(J::Obj(Rc::new(map)))
            }
            "JOIN" => {
                let idxs = collect(&args[0], v, env)?;
                let idx_obj = idxs.into_iter().last().unwrap_or(J::Null);
                let to_key = |kv: &J| -> String {
                    match kv {
                        J::Str(s) => s.to_string(),
                        other => {
                            let mut buf = String::new();
                            dump(&mut buf, other, None, 0, false);
                            buf
                        }
                    }
                };
                eval(&args[1], v, env, &mut |item| {
                    eval(&args[2], &item, env, &mut |kv| {
                        let k = to_key(&kv);
                        let matched = match &idx_obj {
                            J::Obj(_) => idx_obj.get(&k).cloned().unwrap_or(J::Null),
                            J::Null => J::Null,
                            _ => return Err(format!("Cannot index {} with string \"{}\"", idx_obj.kind(), k).into()),
                        };
                        let pair = J::Arr(Rc::new(vec![item.clone(), matched]));
                        if args.len() == 4 {
                            eval(&args[3], &pair, env, out)
                        } else {
                            out(pair)
                        }
                    })
                })
            }
            "env" => out(env.env_obj()),
            "debug" => {
                let emit_dbg = |val: &J| {
                    let mut buf = String::from("[\"DEBUG:\",");
                    dump(&mut buf, val, None, 0, false);
                    buf.push_str("]\n");
                    env.write_err(buf.as_bytes());
                };
                if args.is_empty() {
                    emit_dbg(v);
                } else {
                    eval(&args[0], v, env, &mut |mv| {
                        emit_dbg(&mv);
                        Ok(())
                    })?;
                }
                out(v.clone())
            }
            "stderr" => {
                match v {
                    J::Str(s) => env.write_err(s.as_bytes()),
                    other => {
                        let mut buf = String::new();
                        dump(&mut buf, other, None, 0, false);
                        env.write_err(buf.as_bytes());
                    }
                }
                out(v.clone())
            }
            "input" => {
                let next = env.inputs.as_ref().and_then(|q| q.borrow_mut().pop_front());
                match next {
                    Some(jv) => out(jv),
                    None => Err("break".to_string().into()),
                }
            }
            "inputs" => {
                if let Some(q) = &env.inputs {
                    loop {
                        let next = q.borrow_mut().pop_front();
                        match next {
                            Some(jv) => out(jv)?,
                            None => break,
                        }
                    }
                }
                Ok(())
            }
            "tostream" => jq_tostream(v, &mut Vec::new(), out),
            "fromstream" => jq_fromstream(&args[0], v, env, out),
            "builtins" => {
                const BUILTIN_LIST: &[&str] = &[
                    "add/0", "add/1", "all/0", "all/1", "all/2", "any/0", "any/1", "any/2",
                    "arrays/0", "ascii_downcase/0", "ascii_upcase/0", "abs/0", "acos/0", "asin/0", "atan/0", "atan2/2",
                    "booleans/0", "bsearch/1", "builtins/0", "capture/1", "capture/2", "cbrt/0", "ceil/0",
                    "combinations/0", "combinations/1", "contains/1", "cos/0", "debug/0", "debug/1", "del/1", "delpaths/1",
                    "empty/0", "endswith/1", "env/0", "error/0", "error/1", "exp/0", "exp2/0", "explode/0",
                    "fabs/0", "first/0", "first/1", "flatten/0", "flatten/1", "floor/0", "fmax/2", "fmin/2", "fmod/2",
                    "from_entries/0", "fromdate/0", "fromdateiso8601/0", "fromjson/0", "fromstream/1",
                    "getpath/1", "gmtime/0", "group_by/1", "gsub/2", "gsub/3", "halt/0", "halt_error/0", "halt_error/1",
                    "has/1", "hypot/2", "implode/0", "in/1", "IN/1", "IN/2", "INDEX/1", "INDEX/2",
                    "index/1", "indices/1", "infinite/0", "input/0", "inputs/0", "inside/1", "isempty/1",
                    "isfinite/0", "isinfinite/0", "isnan/0", "isnormal/0", "iterables/0",
                    "JOIN/3", "JOIN/4", "join/1", "keys/0", "keys_unsorted/0", "last/0", "last/1", "leaf_paths/0",
                    "length/0", "limit/2", "log/0", "log10/0", "log2/0", "ltrim/0", "ltrimstr/1",
                    "map/1", "map_values/1", "match/1", "match/2", "max/0", "max_by/1", "min/0", "min_by/1", "mktime/0",
                    "nan/0", "not/0", "now/0", "nth/1", "nth/2", "nulls/0", "numbers/0", "objects/0",
                    "path/1", "paths/0", "paths/1", "pick/1", "pow/2", "range/1", "range/2", "range/3",
                    "recurse/0", "recurse/1", "recurse/2", "remainder/2", "repeat/1", "reverse/0", "rindex/1",
                    "round/0", "rtrim/0", "rtrimstr/1", "scalars/0", "scan/1", "scan/2", "select/1", "setpath/2",
                    "sin/0", "skip/2", "sort/0", "sort_by/1", "split/1", "split/2", "splits/1", "splits/2", "sqrt/0",
                    "startswith/1", "stderr/0", "strftime/1", "strings/0", "strptime/1", "sub/2", "sub/3",
                    "tan/0", "test/1", "test/2", "to_entries/0", "toboolean/0", "todate/0", "todateiso8601/0", "tojson/0", "tonumber/0",
                    "tostream/0", "tostring/0", "transpose/0", "trim/0", "trimstr/1", "trunc/0", "type/0",
                    "unique/0", "unique_by/1", "until/2", "utf8bytelength/0", "values/0", "walk/1", "while/2", "with_entries/1",
                ];
                out(J::Arr(Rc::new(BUILTIN_LIST.iter().map(|&s| J::Str(Rc::from(s))).collect())))
            }
            "cbrt" | "log" | "log10" | "log2" | "exp" | "exp2" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" => match v {
                J::Num(n, _) => {
                    let r = match *name {
                        "cbrt" => n.cbrt(),
                        "log" => n.ln(),
                        "log10" => n.log10(),
                        "log2" => n.log2(),
                        "exp" => n.exp(),
                        "exp2" => n.exp2(),
                        "sin" => n.sin(),
                        "cos" => n.cos(),
                        "tan" => n.tan(),
                        "asin" => n.asin(),
                        "acos" => n.acos(),
                        _ => n.atan(),
                    };
                    out(J::num(r))
                }
                _ => Err(format!("{} ({}) number required", v.kind(), short(v)).into()),
            },
            "pow" | "atan2" | "hypot" | "fmin" | "fmax" | "fmod" | "remainder" => {
                eval(&args[0], v, env, &mut |a| {
                    let J::Num(x, _) = a else {
                        return Err(format!("{}() requires numeric arguments", name).into());
                    };
                    eval(&args[1], v, env, &mut |b| {
                        let J::Num(y, _) = b else {
                            return Err(format!("{}() requires numeric arguments", name).into());
                        };
                        let r = match *name {
                            "pow" => x.powf(y),
                            "atan2" => x.atan2(y),
                            "hypot" => x.hypot(y),
                            "fmin" => x.min(y),
                            "fmax" => x.max(y),
                            "fmod" => x % y,
                            _ => x - (x / y).round_ties_even() * y,
                        };
                        out(J::num(r))
                    })
                })
            }
            "walk" => jq_walk(v, &args[0], env, 0, out),
            "recurse" => {
                if args.is_empty() {
                    eval_recurse(v, 0, out)
                } else if args.len() == 1 {
                    jq_recurse_fn(&args[0], None, v, env, 0, out)
                } else {
                    jq_recurse_fn(&args[0], Some(&args[1]), v, env, 0, out)
                }
            }
            "pick" => {
                let ps = all_paths(&args[0], v, env)?;
                let mut acc = J::Null;
                for p in ps {
                    let val = getpath(v, &p)?;
                    acc = setpath_owned(acc, &p, val)?;
                }
                out(acc)
            }
            "now" => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |d| d.as_secs_f64());
                out(J::num(secs))
            }
            "gmtime" => match v {
                J::Num(n, _) if n.is_finite() => out(jq_epoch_to_tm_j(*n)),
                _ => Err("gmtime requires a numeric input".to_string().into()),
            },
            "mktime" => match v {
                J::Arr(a) => out(J::num(jq_tm_to_epoch(a)?)),
                _ => Err("mktime requires parsed datetime inputs".to_string().into()),
            },
            "todate" | "todateiso8601" => match v {
                J::Num(n, _) if n.is_finite() => out(J::Str(jq_format_iso8601(*n).into())),
                _ => Err(format!("{} requires a numeric input", name).into()),
            },
            "fromdate" | "fromdateiso8601" => match v {
                J::Str(s) => out(J::num(jq_parse_iso8601(s)?)),
                _ => Err(format!("{} requires a string input", name).into()),
            },
            "strftime" => eval(&args[0], v, env, &mut |fv| {
                let J::Str(fmt) = fv else {
                    return Err("strftime/1 requires a string format".to_string().into());
                };
                let tm = match v {
                    J::Num(n, _) if n.is_finite() => jq_epoch_to_tm_arr(*n),
                    J::Arr(a) => jq_jarr_to_tm(a)?,
                    _ => return Err("strftime/1 requires parsed datetime inputs".to_string().into()),
                };
                out(J::Str(jq_strftime(&fmt, &tm).into()))
            }),
            "strptime" => eval(&args[0], v, env, &mut |fv| {
                let J::Str(fmt) = fv else {
                    return Err("strptime/1 requires a string format".to_string().into());
                };
                let J::Str(s) = v else {
                    return Err("strptime/1 requires string inputs and arguments".to_string().into());
                };
                out(jq_strptime(s, &fmt)?)
            }),
            "halt" => Err(JE { msg: String::new(), pass: JQ_HALT_PASS, val: Some(J::num(0.0)) }),
            "halt_error" => {
                let code = if args.is_empty() {
                    5.0
                } else {
                    let mut cval = None;
                    eval(&args[0], v, env, &mut |cv| {
                        if cval.is_none() {
                            cval = Some(cv);
                        }
                        Ok(())
                    })?;
                    match cval {
                        Some(J::Num(n, _)) if n.is_finite() => n,
                        _ => return Err("halt_error/1: number required".to_string().into()),
                    }
                };
                let msg = match v {
                    J::Null => String::new(),
                    J::Str(s) => s.to_string(),
                    other => {
                        let mut buf = String::new();
                        dump(&mut buf, other, None, 0, false);
                        buf
                    }
                };
                Err(JE { msg, pass: JQ_HALT_PASS, val: Some(J::num(code)) })
            }
            "test" | "match" | "capture" | "scan" | "splits" => {
                let J::Str(s) = v else {
                    return Err(format!("{} ({}) cannot be matched, as it is not a string", v.kind(), short(v)).into());
                };
                let run_rx = |pat: &str, flags: &str, out: &mut dyn FnMut(J) -> R| -> R {
                    let (rx, global) = jq_compile_regex(pat, flags)?;
                    match *name {
                        "test" => out(J::Bool(rx.is_match(s))),
                        "match" => {
                            if global {
                                for caps in rx.captures_iter(s) {
                                    out(jq_match_obj(s, &rx, &caps))?;
                                }
                                Ok(())
                            } else if let Some(caps) = rx.captures(s) {
                                out(jq_match_obj(s, &rx, &caps))
                            } else {
                                Ok(())
                            }
                        }
                        "capture" => {
                            if global {
                                for caps in rx.captures_iter(s) {
                                    out(jq_capture_obj(&rx, &caps))?;
                                }
                                Ok(())
                            } else if let Some(caps) = rx.captures(s) {
                                out(jq_capture_obj(&rx, &caps))
                            } else {
                                Ok(())
                            }
                        }
                        "scan" => {
                            let ncap = rx.captures_len();
                            for caps in rx.captures_iter(s) {
                                if ncap <= 1 {
                                    let m = caps.get(0).unwrap();
                                    out(J::Str(m.as_str().into()))?;
                                } else {
                                    let mut arr = Vec::with_capacity(ncap - 1);
                                    for gi in 1..ncap {
                                        arr.push(match caps.get(gi) {
                                            Some(m) => J::Str(m.as_str().into()),
                                            None => J::Null,
                                        });
                                    }
                                    out(J::Arr(Rc::new(arr)))?;
                                }
                            }
                            Ok(())
                        }
                        "splits" => {
                            for piece in rx.split(s) {
                                out(J::Str(piece.into()))?;
                            }
                            Ok(())
                        }
                        _ => unreachable!(),
                    }
                };
                if args.len() == 1 {
                    eval(&args[0], v, env, &mut |pv| match &pv {
                        J::Str(pat) => run_rx(pat, "", out),
                        J::Arr(a) if !a.is_empty() && a.len() <= 2 => {
                            let J::Str(pat) = &a[0] else {
                                return Err("regex pattern must be a string".to_string().into());
                            };
                            let flags = match a.get(1) {
                                None | Some(J::Null) => "",
                                Some(J::Str(fl)) => fl.as_ref(),
                                _ => return Err("regex flags must be a string".to_string().into()),
                            };
                            run_rx(pat, flags, out)
                        }
                        _ => Err("regex pattern must be a string".to_string().into()),
                    })
                } else {
                    eval(&args[0], v, env, &mut |pv| {
                        let J::Str(pat) = pv else {
                            return Err("regex pattern must be a string".to_string().into());
                        };
                        eval(&args[1], v, env, &mut |fv| {
                            let flags = match &fv {
                                J::Str(fl) => fl.as_ref(),
                                J::Null => "",
                                _ => return Err("regex flags must be a string".to_string().into()),
                            };
                            run_rx(&pat, flags, out)
                        })
                    })
                }
            }
            "sub" | "gsub" => {
                let J::Str(s) = v else {
                    return Err(format!("{} ({}) cannot be matched, as it is not a string", v.kind(), short(v)).into());
                };
                let is_global = *name == "gsub";
                let run_sub = |pat: &str, flags: &str, out: &mut dyn FnMut(J) -> R| -> R {
                    let (rx, _) = jq_compile_regex(pat, flags)?;
                    jq_sub_str(s, &rx, &args[1], is_global, env, out)
                };
                if args.len() == 2 {
                    eval(&args[0], v, env, &mut |pv| {
                        let J::Str(pat) = pv else {
                            return Err("regex pattern must be a string".to_string().into());
                        };
                        run_sub(&pat, "", out)
                    })
                } else {
                    eval(&args[0], v, env, &mut |pv| {
                        let J::Str(pat) = pv else {
                            return Err("regex pattern must be a string".to_string().into());
                        };
                        eval(&args[2], v, env, &mut |fv| {
                            let flags = match &fv {
                                J::Str(fl) => fl.as_ref(),
                                J::Null => "",
                                _ => return Err("regex flags must be a string".to_string().into()),
                            };
                            run_sub(&pat, flags, out)
                        })
                    })
                }
            }
            "ascii_downcase" => match v {
                J::Str(s) => out(J::Str(s.to_ascii_lowercase().into())),
                _ => Err(format!("{} ({}) is not a string", v.kind(), short(v)).into()),
            },
            "ascii_upcase" => match v {
                J::Str(s) => out(J::Str(s.to_ascii_uppercase().into())),
                _ => Err(format!("{} ({}) is not a string", v.kind(), short(v)).into()),
            },
            "tostring" => match v {
                J::Str(_) => out(v.clone()),
                other => {
                    let mut buf = String::new();
                    dump(&mut buf, other, None, 0, false);
                    out(J::Str(buf.into()))
                }
            },
            "toboolean" => match v {
                J::Bool(b) => out(J::Bool(*b)),
                J::Str(s) if s.as_ref() == "true" => out(J::Bool(true)),
                J::Str(s) if s.as_ref() == "false" => out(J::Bool(false)),
                _ => Err(format!("{} ({}) cannot be parsed as a boolean", v.kind(), short(v)).into()),
            },
            "tonumber" => match v {
                J::Num(..) => out(v.clone()),
                J::Str(s) => {
                    let mut p = Parser::new(s.as_bytes());
                    match p.value(0) {
                        Ok(num @ J::Num(..)) if p.i == s.len() => out(num),
                        _ => Err(format!("string ({}) cannot be parsed as a number", short(v)).into()),
                    }
                }
                _ => Err(format!("{} ({}) cannot be parsed as a number", v.kind(), short(v)).into()),
            },
            "startswith" | "endswith" => {
                let is_start = *name == "startswith";
                eval(&args[0], v, env, &mut |arg| match (v, &arg) {
                    (J::Str(s), J::Str(p)) => {
                        let b = if is_start { s.starts_with(p.as_ref()) } else { s.ends_with(p.as_ref()) };
                        out(J::Bool(b))
                    }
                    _ => Err(format!("{}() requires string inputs", name).into()),
                })
            }
            "ltrimstr" | "rtrimstr" | "trimstr" => {
                let kind = *name;
                eval(&args[0], v, env, &mut |arg| match (v, &arg) {
                    (J::Str(s), J::Str(p)) => {
                        let trimmed = match kind {
                            "ltrimstr" => s.strip_prefix(p.as_ref()).unwrap_or(s),
                            "rtrimstr" => s.strip_suffix(p.as_ref()).unwrap_or(s),
                            _ => {
                                let t = s.strip_prefix(p.as_ref()).unwrap_or(s);
                                t.strip_suffix(p.as_ref()).unwrap_or(t)
                            }
                        };
                        out(J::Str(trimmed.into()))
                    }
                    _ => out(v.clone()),
                })
            }
            "split" => {
                if args.len() == 1 {
                    eval(&args[0], v, env, &mut |sep| match (v, &sep) {
                        (J::Str(s), J::Str(d)) => {
                            let parts: Vec<J> = if d.is_empty() {
                                s.chars().map(|c| J::Str(c.to_string().into())).collect()
                            } else if s.is_empty() {
                                Vec::new()
                            } else {
                                s.split(d.as_ref()).map(|p| J::Str(p.into())).collect()
                            };
                            out(J::Arr(Rc::new(parts)))
                        }
                        _ => Err("split input and separator must be strings".to_string().into()),
                    })
                } else {
                    let J::Str(s) = v else {
                        return Err("split input and separator must be strings".to_string().into());
                    };
                    eval(&args[0], v, env, &mut |pv| {
                        let J::Str(pat) = pv else {
                            return Err("split input and separator must be strings".to_string().into());
                        };
                        eval(&args[1], v, env, &mut |fv| {
                            let flags = match &fv {
                                J::Str(fl) => fl.as_ref(),
                                J::Null => "",
                                _ => return Err("regex flags must be a string".to_string().into()),
                            };
                            let (rx, _) = jq_compile_regex(&pat, flags)?;
                            let parts: Vec<J> = rx.split(s).map(|p| J::Str(p.into())).collect();
                            out(J::Arr(Rc::new(parts)))
                        })
                    })
                }
            }
            "join" => eval(&args[0], v, env, &mut |sep| {
                let J::Str(d) = sep else {
                    return Err("join separator must be a string".to_string().into());
                };
                let push_item = |buf: &mut String, item: &J| -> Result<(), JE> {
                    match item {
                        J::Null => {}
                        J::Bool(b) => buf.push_str(if *b { "true" } else { "false" }),
                        J::Str(s) => buf.push_str(s),
                        J::Num(x, lit) => match lit {
                            Some(l) => buf.push_str(l),
                            None if x.is_finite() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 => {
                                if *x == 0.0 {
                                    buf.push_str(if x.is_sign_negative() { "-0" } else { "0" });
                                } else {
                                    push_i64_fast(buf, *x as i64);
                                }
                            }
                            None => buf.push_str(&fmt_num(*x)),
                        },
                        other => {
                            return Err(format!("string ({}) and {} ({}) cannot be added", short(&J::Str(d.clone())), other.kind(), short(other)).into());
                        }
                    }
                    Ok(())
                };
                let mut buf = String::new();
                match v {
                    J::Arr(a) => {
                        buf.reserve(a.len() * 8);
                        for (i, item) in a.iter().enumerate() {
                            if i > 0 {
                                buf.push_str(&d);
                            }
                            push_item(&mut buf, item)?;
                        }
                    }
                    J::Obj(o) => {
                        buf.reserve(o.len() * 8);
                        for (i, (_, item)) in o.iter().enumerate() {
                            if i > 0 {
                                buf.push_str(&d);
                            }
                            push_item(&mut buf, item)?;
                        }
                    }
                    _ => {
                        return Err(format!(
                            "Cannot iterate over {}{}",
                            v.kind(),
                            if matches!(v, J::Null) { String::new() } else { format!(" ({})", short(v)) }
                        )
                        .into());
                    }
                }
                out(J::Str(buf.into()))
            }),
            "contains" => eval(&args[0], v, env, &mut |arg| out(J::Bool(jq_contains(v, &arg)?))),
            "inside" => eval(&args[0], v, env, &mut |arg| out(J::Bool(jq_contains(&arg, v)?))),
            "numbers" => if matches!(v, J::Num(..)) { out(v.clone()) } else { Ok(()) },
            "strings" => if matches!(v, J::Str(..)) { out(v.clone()) } else { Ok(()) },
            "booleans" => if matches!(v, J::Bool(..)) { out(v.clone()) } else { Ok(()) },
            "nulls" => if matches!(v, J::Null) { out(v.clone()) } else { Ok(()) },
            "arrays" => if matches!(v, J::Arr(..)) { out(v.clone()) } else { Ok(()) },
            "objects" => if matches!(v, J::Obj(..)) { out(v.clone()) } else { Ok(()) },
            "iterables" => if matches!(v, J::Arr(..) | J::Obj(..)) { out(v.clone()) } else { Ok(()) },
            "scalars" => if !matches!(v, J::Arr(..) | J::Obj(..)) { out(v.clone()) } else { Ok(()) },
            _ => Err(format!("unsupported: {}", name).into()),
        },
    }
}
