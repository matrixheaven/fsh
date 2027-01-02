use super::*;

// ------------------------------------------------------------------ filter language

#[derive(Debug, Clone)]
pub(super) enum StrPart {
    Lit(Rc<str>),
    Expr(F),
}

pub(super) const JQ_BREAK_PASS: u32 = (1 << 30) + 1;
pub(super) const JQ_HALT_PASS: u32 = (1 << 30) + 2;

#[derive(Debug, Clone)]
pub(super) struct ObjBindEntry {
    pub(super) key: String,
    pub(super) bind_key_var: Option<String>,
    pub(super) pat: BindPat,
}

#[derive(Debug, Clone)]
pub(super) enum BindPat {
    Var(String),
    Arr(Vec<BindPat>),
    Obj(Vec<ObjBindEntry>),
}

impl BindPat {
    pub(super) fn as_simple_var(&self) -> Option<&str> {
        match self {
            BindPat::Var(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub(super) fn binds_var(&self, name: &str) -> bool {
        match self {
            BindPat::Var(s) => s == name,
            BindPat::Arr(ps) => ps.iter().any(|p| p.binds_var(name)),
            BindPat::Obj(es) => es.iter().any(|e| {
                e.bind_key_var.as_deref() == Some(name) || e.pat.binds_var(name)
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum F {
    Identity,
    /// `..`: recursive descent
    Recurse,
    /// `.a`, `."a"`, `.["a"]`, `.[n]`: (target, key expression, optional `?`)
    Index(Box<F>, Box<F>, bool),
    /// `.[a:b]` / `.[:b]` / `.[a:]`: (target, start, end, optional `?`)
    Slice(Box<F>, Option<Box<F>>, Option<Box<F>>, bool),
    Iterate(Box<F>, bool),
    Try(Box<F>),
    /// `try expr [catch handler]`
    TryCatch(Box<F>, Option<Box<F>>),
    If(Box<F>, Box<F>, Box<F>),
    /// `expr as $var | body` (supports array/object destructuring)
    Bind(Box<(F, BindPat, F)>),
    /// `reduce expr as $var (init; update)`
    Reduce(Box<(F, BindPat, F, F)>),
    /// `foreach expr as $var (init; update [; extract])`
    Foreach(Box<(F, BindPat, F, F, Option<F>)>),
    /// `label $name | body`
    Label(String, Box<F>),
    /// `break $name`
    Break(String),
    /// `@csv`, `@tsv`, `@json`, `@text`, `@sh`, `@uri`, `@html`, `@base64`, `@base64d`
    Format(&'static str),
    Lit(J),
    StrInterp(Vec<StrPart>),
    Var(String),
    Pipe(Box<F>, Box<F>),
    /// `a, b, c`: kept flat, so a long list neither recurses when run nor when dropped
    Comma(Vec<F>),
    Bin(&'static str, Box<F>, Box<F>),
    And(Box<F>, Box<F>),
    Or(Box<F>, Box<F>),
    Alt(Box<F>, Box<F>),
    Neg(Box<F>),
    Collect(Option<Box<F>>),
    /// `{k: v, ...}`: key expression and value expression
    Object(Vec<(F, F)>),
    Call(&'static str, Vec<F>),
    /// `lhs |= f`, `lhs = rhs`, `lhs += rhs` (and `-= *= /= %= //=`): operator, paths, value
    Update(&'static str, Box<F>, Box<F>),
}

#[derive(Debug, Clone, PartialEq)]
enum StrPartTok {
    Lit(String),
    Expr(Vec<Tok>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Dot,
    Recurse,
    Field(String),
    Format(String),
    Num(f64, String),
    Str(String),
    Interp(Vec<StrPartTok>),
    Ident(String),
    Var(String),
    Op(&'static str),
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Dot => f.write_str("'.'"),
            Tok::Recurse => f.write_str("'..'"),
            Tok::Field(s) => write!(f, "'.{}'", s),
            Tok::Format(s) => write!(f, "'@{}'", s),
            Tok::Num(_, raw) => write!(f, "'{}'", raw),
            Tok::Str(s) => write!(f, "\"{}\"", s),
            Tok::Interp(_) => f.write_str("\"...\\(...)...\""),
            Tok::Ident(s) => write!(f, "'{}'", s),
            Tok::Var(s) => write!(f, "'${}'", s),
            Tok::Op(o) => write!(f, "'{}'", o),
        }
    }
}

#[cold]
#[inline(never)]
fn unsupported_err(what: &str) -> String {
    format!("unsupported: {}", what)
}

#[cold]
#[inline(never)]
fn unsupported_tok(what: &str) -> String {
    format!("unsupported: `{}`", what)
}

pub(super) fn unsupported<T>(what: &str) -> Result<T, String> {
    Err(unsupported_err(what))
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let cs: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '.' {
            if i + 1 < cs.len() && cs[i + 1] == '.' {
                out.push(Tok::Recurse);
                i += 2;
                continue;
            }
            if i + 1 < cs.len() && (cs[i + 1].is_alphabetic() || cs[i + 1] == '_') {
                let mut j = i + 1;
                while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                    j += 1;
                }
                out.push(Tok::Field(cs[i + 1..j].iter().collect()));
                i = j;
                continue;
            }
            if i + 1 < cs.len() && cs[i + 1].is_ascii_digit() {
                // `.5` number
            } else {
                out.push(Tok::Dot);
                i += 1;
                continue;
            }
        }
        if c.is_ascii_digit() || c == '.' {
            let mut j = i;
            while j < cs.len() && (cs[j].is_ascii_digit() || cs[j] == '.') {
                j += 1;
            }
            if j < cs.len() && (cs[j] == 'e' || cs[j] == 'E') {
                let mut k = j + 1;
                if k < cs.len() && (cs[k] == '+' || cs[k] == '-') {
                    k += 1;
                }
                if k < cs.len() && cs[k].is_ascii_digit() {
                    j = k;
                    while j < cs.len() && cs[j].is_ascii_digit() {
                        j += 1;
                    }
                }
            }
            let t: String = cs[i..j].iter().collect();
            let v: f64 = t.parse().map_err(|_| format!("syntax error: bad number {}", t))?;
            out.push(Tok::Num(v, t));
            i = j;
            continue;
        }
        if c == '"' {
            let mut j = i + 1;
            let mut s = String::new();
            let mut parts: Option<Vec<StrPartTok>> = None;
            loop {
                if j >= cs.len() {
                    return Err("syntax error: unterminated string".into());
                }
                let d = cs[j];
                if d == '"' {
                    j += 1;
                    break;
                }
                if d == '\\' {
                    j += 1;
                    let e = *cs.get(j).ok_or("syntax error: unterminated string")?;
                    match e {
                        '"' => s.push('"'),
                        '\\' => s.push('\\'),
                        '/' => s.push('/'),
                        'b' => s.push('\u{8}'),
                        'f' => s.push('\u{c}'),
                        'n' => s.push('\n'),
                        'r' => s.push('\r'),
                        't' => s.push('\t'),
                        'u' => {
                            let h: String = cs.get(j + 1..j + 5).ok_or("syntax error: bad \\u escape")?.iter().collect();
                            let cp = u32::from_str_radix(&h, 16).map_err(|_| "syntax error: bad \\u escape")?;
                            s.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                            j += 4;
                        }
                        '(' => {
                            let pv = parts.get_or_insert_with(Vec::new);
                            if !s.is_empty() {
                                pv.push(StrPartTok::Lit(std::mem::take(&mut s)));
                            }
                            j += 1; // move past '('
                            let expr_start = j;
                            // 0 = inside inner "...", >0 = paren depth inside expression
                            let mut stack: Vec<usize> = vec![1];
                            while j < cs.len() && !stack.is_empty() {
                                let ch = cs[j];
                                if *stack.last().unwrap() == 0 {
                                    if ch == '\\' {
                                        if cs.get(j + 1) == Some(&'(') {
                                            stack.push(1);
                                            j += 2;
                                            continue;
                                        }
                                        j += 2;
                                        continue;
                                    }
                                    if ch == '"' {
                                        stack.pop();
                                    }
                                    j += 1;
                                } else {
                                    match ch {
                                        '"' => {
                                            stack.push(0);
                                            j += 1;
                                        }
                                        '(' => {
                                            *stack.last_mut().unwrap() += 1;
                                            j += 1;
                                        }
                                        ')' => {
                                            let top = stack.last_mut().unwrap();
                                            *top -= 1;
                                            if *top == 0 {
                                                stack.pop();
                                                if stack.is_empty() {
                                                    break;
                                                }
                                            }
                                            j += 1;
                                        }
                                        _ => j += 1,
                                    }
                                }
                            }
                            if !stack.is_empty() {
                                return Err("syntax error: unterminated string interpolation".into());
                            }
                            let inner: String = cs[expr_start..j].iter().collect();
                            let inner_toks = lex(&inner)?;
                            pv.push(StrPartTok::Expr(inner_toks));
                            j += 1; // move past ')'
                            continue;
                        }
                        _ => return Err(format!("syntax error: invalid escape \\{}", e)),
                    }
                    j += 1;
                    continue;
                }
                s.push(d);
                j += 1;
            }
            if let Some(mut pv) = parts {
                if !s.is_empty() {
                    pv.push(StrPartTok::Lit(s));
                }
                out.push(Tok::Interp(pv));
            } else {
                out.push(Tok::Str(s));
            }
            i = j;
            continue;
        }
        if c == '$' {
            let mut j = i + 1;
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            if j == i + 1 {
                return Err("syntax error: `$` without a name".into());
            }
            out.push(Tok::Var(cs[i + 1..j].iter().collect()));
            i = j;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            if j < cs.len() && cs[j] == ':' && j + 1 < cs.len() && cs[j + 1] == ':' {
                return unsupported("module syntax");
            }
            out.push(Tok::Ident(cs[i..j].iter().collect()));
            i = j;
            continue;
        }
        if c == '@' {
            if i + 1 < cs.len() && (cs[i + 1].is_alphabetic() || cs[i + 1] == '_') {
                let mut j = i + 1;
                while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                    j += 1;
                }
                out.push(Tok::Format(cs[i + 1..j].iter().collect()));
                i = j;
                continue;
            }
            return Err(unsupported_tok("@"));
        }
        const OPS: &[&str] = &["//=", "|=", "+=", "-=", "*=", "/=", "%=", "==", "!=", "<=", ">=", "//", "?//", "|", ",", "(", ")", "[", "]", "{", "}", ":", "?", "<", ">", "+", "-", "*", "/", "%", "=", ";", "@"];
        let rest: String = cs[i..(i + 3).min(cs.len())].iter().collect();
        match OPS.iter().find(|o| rest.starts_with(**o)) {
            Some(o) => {
                if matches!(*o, "@" | "?//") {
                    return Err(unsupported_tok(o));
                }
                out.push(Tok::Op(o));
                i += o.chars().count();
            }
            None => return Err(format!("syntax error: unexpected character '{}'", c)),
        }
    }
    Ok(out)
}

struct P {
    t: Vec<Tok>,
    i: usize,
    /// how many terms (parentheses, arrays, objects ...) are open around the current one
    depth: usize,
}

impl P {
    pub(super) fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn is_op(&self, o: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(x)) if *x == o)
    }
    fn is_ident(&self, o: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(x)) if x == o)
    }
    fn expect(&mut self, o: &str) -> Result<(), String> {
        if self.is_op(o) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("syntax error: expected `{}`", o))
        }
    }
    fn expect_ident(&mut self, kw: &str) -> Result<(), String> {
        if self.is_ident(kw) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("syntax error: expected `{}`", kw))
        }
    }
    pub(super) fn pipe(&mut self) -> Result<F, String> {
        // `a | b | c ...` is read in a loop (a long chain must not recurse while parsing)
        let mut parts = vec![];
        loop {
            if self.is_ident("def") || self.is_ident("import") || self.is_ident("include") {
                if let Some(Tok::Ident(x)) = self.peek() {
                    return Err(unsupported_tok(x));
                }
            }
            if self.is_ident("label") {
                self.i += 1;
                let lname = match self.peek().cloned() {
                    Some(Tok::Var(vn)) => {
                        self.i += 1;
                        vn
                    }
                    _ => return Err("syntax error: expected $label after `label`".into()),
                };
                self.expect("|")?;
                let body = self.pipe()?;
                let lbl = F::Label(lname, Box::new(body));
                if parts.is_empty() {
                    return Ok(lbl);
                }
                parts.push(lbl);
                break;
            }
            let l = self.comma()?;
            if self.is_ident("as") {
                self.i += 1;
                let pat = self.bind_pat()?;
                self.expect("|")?;
                let body = self.pipe()?;
                parts.push(F::Bind(Box::new((l, pat, body))));
                break;
            }
            parts.push(l);
            if self.is_op("|") {
                self.i += 1;
                continue;
            }
            break;
        }
        let mut f = parts.pop().expect("one part");
        while let Some(l) = parts.pop() {
            f = F::Pipe(Box::new(l), Box::new(f));
        }
        Ok(f)
    }
    fn comma(&mut self) -> Result<F, String> {
        let l = self.alt()?;
        if !self.is_op(",") {
            return Ok(l);
        }
        let mut items = vec![l];
        while self.is_op(",") {
            self.i += 1;
            items.push(self.alt()?);
        }
        Ok(F::Comma(items))
    }
    fn alt(&mut self) -> Result<F, String> {
        // right-associative, read in a loop (a long `a // b // c ...` must not recurse)
        let mut parts = vec![self.assign()?];
        while self.is_op("//") {
            self.i += 1;
            parts.push(self.assign()?);
        }
        let mut f = parts.pop().expect("one part");
        while let Some(l) = parts.pop() {
            f = F::Alt(Box::new(l), Box::new(f));
        }
        Ok(f)
    }
    /// jq's update-assignment operators: tighter than `//`, looser than `or`, not chained.
    fn assign(&mut self) -> Result<F, String> {
        let l = self.or()?;
        for o in ["|=", "=", "+=", "-=", "*=", "/=", "%=", "//="] {
            if self.is_op(o) {
                self.i += 1;
                let r = self.or()?;
                if ["|=", "=", "+=", "-=", "*=", "/=", "%=", "//="].iter().any(|x| self.is_op(x)) {
                    return Err("syntax error: assignment operators do not chain".into());
                }
                return Ok(F::Update(o_static(o), Box::new(l), Box::new(r)));
            }
        }
        Ok(l)
    }
    pub(super) fn or(&mut self) -> Result<F, String> {
        let mut l = self.and()?;
        while self.is_ident("or") {
            self.i += 1;
            let r = self.and()?;
            l = F::Or(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    pub(super) fn and(&mut self) -> Result<F, String> {
        let mut l = self.cmp()?;
        while self.is_ident("and") {
            self.i += 1;
            let r = self.cmp()?;
            l = F::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    pub(super) fn cmp(&mut self) -> Result<F, String> {
        let l = self.add()?;
        for o in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.is_op(o) {
                self.i += 1;
                let r = self.add()?;
                if ["==", "!=", "<=", ">=", "<", ">"].iter().any(|x| self.is_op(x)) {
                    return Err("syntax error: comparison operators do not chain".into());
                }
                return Ok(F::Bin(o_static(o), Box::new(l), Box::new(r)));
            }
        }
        Ok(l)
    }
    pub(super) fn add(&mut self) -> Result<F, String> {
        let mut l = self.mul()?;
        loop {
            let o = if self.is_op("+") {
                "+"
            } else if self.is_op("-") {
                "-"
            } else {
                break;
            };
            self.i += 1;
            let r = self.mul()?;
            l = F::Bin(o, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn mul(&mut self) -> Result<F, String> {
        let mut l = self.unary()?;
        loop {
            let o = if self.is_op("*") {
                "*"
            } else if self.is_op("/") {
                "/"
            } else if self.is_op("%") {
                "%"
            } else {
                break;
            };
            self.i += 1;
            let r = self.unary()?;
            l = F::Bin(o, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<F, String> {
        let mut negs = 0usize;
        while self.is_op("-") {
            self.i += 1;
            negs += 1;
        }
        let mut e = self.postfix()?;
        for _ in 0..negs {
            e = F::Neg(Box::new(e));
        }
        Ok(e)
    }
    pub(super) fn postfix(&mut self) -> Result<F, String> {
        let is_paren = self.is_op("(");
        let mut e = self.term()?;
        // `?` immediately after an unparenthesized postfix step (`.a?`, `.[0]?`, `[]?`) suppresses
        // only that step's indexing/iteration error, never errors from an earlier target (e.g.
        // `.a[]?` on `5` fails on `.a`). A parenthesized expression like `(.a.b)?` wraps the entire
        // grouped expression in `F::Try` (equivalent to `try (.a.b)`).
        let mut step_opt = !is_paren && matches!(e, F::Index(_, _, false));
        loop {
            match self.peek() {
                Some(Tok::Field(name)) => {
                    let k = F::Lit(J::Str(name.as_str().into()));
                    self.i += 1;
                    e = F::Index(Box::new(e), Box::new(k), false);
                    step_opt = true;
                }
                Some(Tok::Dot) if matches!(self.t.get(self.i + 1), Some(Tok::Str(_)) | Some(Tok::Op("["))) => {
                    self.i += 1;
                    if let Some(Tok::Str(s)) = self.peek().cloned() {
                        self.i += 1;
                        e = F::Index(Box::new(e), Box::new(F::Lit(J::Str(s.into()))), false);
                        step_opt = true;
                    }
                }
                Some(Tok::Op("[")) => {
                    self.i += 1;
                    if self.is_op("]") {
                        self.i += 1;
                        e = F::Iterate(Box::new(e), false);
                    } else if self.is_op(":") {
                        self.i += 1;
                        let end = if self.is_op("]") { None } else { Some(Box::new(self.pipe()?)) };
                        self.expect("]")?;
                        e = F::Slice(Box::new(e), None, end, false);
                    } else {
                        let k = self.pipe()?;
                        if self.is_op(":") {
                            self.i += 1;
                            let end = if self.is_op("]") { None } else { Some(Box::new(self.pipe()?)) };
                            self.expect("]")?;
                            e = F::Slice(Box::new(e), Some(Box::new(k)), end, false);
                        } else {
                            self.expect("]")?;
                            e = F::Index(Box::new(e), Box::new(k), false);
                        }
                    }
                    step_opt = true;
                }
                Some(Tok::Op("?")) => {
                    self.i += 1;
                    if step_opt {
                        match &mut e {
                            F::Index(_, _, opt) | F::Iterate(_, opt) | F::Slice(_, _, _, opt) => *opt = true,
                            _ => e = F::Try(Box::new(e)),
                        }
                    } else {
                        e = F::Try(Box::new(e));
                    }
                    step_opt = false;
                }
                _ => break,
            }
        }
        Ok(e)
    }
    pub(super) fn term(&mut self) -> Result<F, String> {
        if self.depth >= MAX_FILTER_DEPTH {
            return Err(format!("syntax error: filter nested too deeply (more than {} levels)", MAX_FILTER_DEPTH));
        }
        self.depth += 1;
        let r = self.term_inner();
        self.depth -= 1;
        r
    }
    fn parse_interp(&self, parts: Vec<StrPartTok>) -> Result<F, String> {
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            match p {
                StrPartTok::Lit(s) => out.push(StrPart::Lit(s.into())),
                StrPartTok::Expr(toks) => {
                    if toks.is_empty() {
                        return Err("syntax error: empty string interpolation".into());
                    }
                    let mut sub = P { t: toks, i: 0, depth: self.depth + 1 };
                    let f = sub.pipe()?;
                    if sub.peek().is_some() {
                        return Err(format!("syntax error: unexpected {}", sub.peek().unwrap()));
                    }
                    out.push(StrPart::Expr(f));
                }
            }
        }
        Ok(F::StrInterp(out))
    }
    fn term_inner(&mut self) -> Result<F, String> {
        let Some(t) = self.peek().cloned() else { return Err("syntax error: unexpected end of filter".into()) };
        self.i += 1;
        Ok(match t {
            Tok::Dot => {
                // `.` followed directly by a string: `."a"` or `."\(.a)"`
                if let Some(Tok::Str(s)) = self.peek().cloned() {
                    self.i += 1;
                    F::Index(Box::new(F::Identity), Box::new(F::Lit(J::Str(s.into()))), false)
                } else if let Some(Tok::Interp(parts)) = self.peek().cloned() {
                    self.i += 1;
                    let ke = self.parse_interp(parts)?;
                    F::Index(Box::new(F::Identity), Box::new(ke), false)
                } else {
                    F::Identity
                }
            }
            Tok::Recurse => F::Recurse,
            Tok::Field(name) => F::Index(Box::new(F::Identity), Box::new(F::Lit(J::Str(name.into()))), false),
            Tok::Format(name) => {
                if matches!(self.peek(), Some(Tok::Str(_) | Tok::Interp(_))) {
                    return unsupported(&format!("@{} string interpolation", name));
                }
                let fm = match name.as_str() {
                    "csv" => "csv",
                    "tsv" => "tsv",
                    "json" => "json",
                    "text" => "text",
                    "sh" => "sh",
                    "uri" => "uri",
                    "urid" => "urid",
                    "html" => "html",
                    "base64" => "base64",
                    "base64d" => "base64d",
                    _ => return unsupported(&format!("@{}", name)),
                };
                F::Format(fm)
            }
            Tok::Num(v, raw) => F::Lit(J::Num(v, Some(canonical_literal(&raw).into()))),
            Tok::Str(s) => F::Lit(J::Str(s.into())),
            Tok::Interp(parts) => self.parse_interp(parts)?,
            Tok::Var(v) => F::Var(v),
            Tok::Op("(") => {
                let e = self.pipe()?;
                self.expect(")")?;
                e
            }
            Tok::Op("[") => {
                if self.is_op("]") {
                    self.i += 1;
                    F::Collect(None)
                } else {
                    let e = self.pipe()?;
                    self.expect("]")?;
                    F::Collect(Some(Box::new(e)))
                }
            }
            Tok::Op("{") => {
                let mut items = vec![];
                if !self.is_op("}") {
                    loop {
                        let (k, short) = match self.peek().cloned() {
                            Some(Tok::Ident(n)) => {
                                self.i += 1;
                                (F::Lit(J::Str(n.into())), true)
                            }
                            Some(Tok::Str(s)) => {
                                self.i += 1;
                                (F::Lit(J::Str(s.into())), true)
                            }
                            Some(Tok::Interp(parts)) => {
                                self.i += 1;
                                (self.parse_interp(parts)?, false)
                            }
                            Some(Tok::Var(v)) => {
                                self.i += 1;
                                if self.is_op(":") {
                                    return unsupported("`$name: value` object keys");
                                }
                                items.push((F::Lit(J::Str(v.as_str().into())), F::Var(v)));
                                if self.is_op(",") {
                                    self.i += 1;
                                    continue;
                                }
                                break;
                            }
                            Some(Tok::Op("(")) => {
                                self.i += 1;
                                let e = self.pipe()?;
                                self.expect(")")?;
                                (e, false)
                            }
                            _ => return unsupported("this object key"),
                        };
                        let v = if self.is_op(":") {
                            self.i += 1;
                            self.objval()?
                        } else if short {
                            // `{a}` = `{a: .a}`
                            F::Index(Box::new(F::Identity), Box::new(k.clone()), false)
                        } else {
                            return Err("syntax error: expected `:`".into());
                        };
                        items.push((k, v));
                        if self.is_op(",") {
                            self.i += 1;
                            continue;
                        }
                        break;
                    }
                }
                self.expect("}")?;
                F::Object(items)
            }
            Tok::Ident(name) => match name.as_str() {
                "true" => F::Lit(J::Bool(true)),
                "false" => F::Lit(J::Bool(false)),
                "null" => F::Lit(J::Null),
                "if" => {
                    let mut branches: Vec<(F, F)> = Vec::new();
                    let cond = self.pipe()?;
                    self.expect_ident("then")?;
                    let th = self.pipe()?;
                    branches.push((cond, th));
                    while self.is_ident("elif") {
                        self.i += 1;
                        let ec = self.pipe()?;
                        self.expect_ident("then")?;
                        let et = self.pipe()?;
                        branches.push((ec, et));
                    }
                    let mut acc = if self.is_ident("else") {
                        self.i += 1;
                        self.pipe()?
                    } else {
                        F::Identity
                    };
                    self.expect_ident("end")?;
                    while let Some((c, t)) = branches.pop() {
                        acc = F::If(Box::new(c), Box::new(t), Box::new(acc));
                    }
                    acc
                }
                "reduce" => {
                    let expr = self.comma()?;
                    self.expect_ident("as")?;
                    let pat = self.bind_pat()?;
                    self.expect("(")?;
                    let init = self.pipe()?;
                    self.expect(";")?;
                    let upd = self.pipe()?;
                    self.expect(")")?;
                    F::Reduce(Box::new((expr, pat, init, upd)))
                }
                "foreach" => {
                    let expr = self.comma()?;
                    self.expect_ident("as")?;
                    let pat = self.bind_pat()?;
                    self.expect("(")?;
                    let init = self.pipe()?;
                    self.expect(";")?;
                    let upd = self.pipe()?;
                    let ext = if self.is_op(";") {
                        self.i += 1;
                        Some(self.pipe()?)
                    } else {
                        None
                    };
                    self.expect(")")?;
                    F::Foreach(Box::new((expr, pat, init, upd, ext)))
                }
                "break" => {
                    let lname = match self.peek().cloned() {
                        Some(Tok::Var(vn)) => {
                            self.i += 1;
                            vn
                        }
                        _ => return Err("syntax error: expected $label after `break`".into()),
                    };
                    F::Break(lname)
                }
                "try" => {
                    let body = self.alt()?;
                    let handler = if self.is_ident("catch") {
                        self.i += 1;
                        Some(Box::new(self.alt()?))
                    } else {
                        None
                    };
                    F::TryCatch(Box::new(body), handler)
                }
                "keys" | "keys_unsorted" | "length" | "not" | "empty" | "type" | "to_entries" | "from_entries"
                | "sort" | "unique" | "reverse" | "min" | "max"
                | "ascii_downcase" | "ascii_upcase" | "tonumber" | "tostring" | "toboolean" | "tojson" | "fromjson" | "values"
                | "numbers" | "strings" | "booleans" | "nulls" | "arrays" | "objects" | "iterables" | "scalars"
                | "floor" | "ceil" | "round" | "sqrt" | "cbrt" | "fabs" | "abs" | "trunc"
                | "log" | "log10" | "log2" | "exp" | "exp2" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan"
                | "isnan" | "isinfinite" | "isfinite" | "isnormal" | "nan" | "infinite"
                | "utf8bytelength" | "explode" | "implode" | "transpose" | "leaf_paths"
                | "ltrim" | "rtrim" | "trim"
                | "now" | "gmtime" | "mktime" | "todate" | "todateiso8601" | "fromdate" | "fromdateiso8601"
                | "halt" | "env" | "stderr" | "input" | "inputs" | "tostream" | "builtins" => {
                    if self.is_op("(") {
                        return Err(format!("unsupported: `{}` with arguments", name));
                    }
                    F::Call(o_static(&name), vec![])
                }
                "add" | "flatten" | "first" | "last" | "paths" | "error" | "combinations" | "halt_error" | "debug" => {
                    if self.is_op("(") {
                        self.i += 1;
                        let a = self.pipe()?;
                        if self.is_op(";") {
                            return unsupported("extra arguments");
                        }
                        self.expect(")")?;
                        F::Call(o_static(&name), vec![a])
                    } else {
                        F::Call(o_static(&name), vec![])
                    }
                }
                "any" | "all" | "recurse" => {
                    if self.is_op("(") {
                        self.i += 1;
                        let mut cargs = vec![self.pipe()?];
                        if self.is_op(";") {
                            self.i += 1;
                            cargs.push(self.pipe()?);
                        }
                        if self.is_op(";") {
                            return unsupported("extra arguments");
                        }
                        self.expect(")")?;
                        F::Call(o_static(&name), cargs)
                    } else {
                        F::Call(o_static(&name), vec![])
                    }
                }
                "select" | "map" | "map_values" | "has" | "in" | "del" | "with_entries"
                | "sort_by" | "group_by" | "unique_by" | "min_by" | "max_by"
                | "startswith" | "endswith" | "ltrimstr" | "rtrimstr" | "trimstr"
                | "join" | "contains" | "inside"
                | "index" | "rindex" | "indices"
                | "getpath" | "delpaths" | "path" | "walk" | "isempty" | "bsearch" | "repeat"
                | "pick" | "strftime" | "strptime" | "fromstream" => {
                    self.expect("(")?;
                    let a = self.pipe()?;
                    if self.is_op(";") {
                        return unsupported("extra arguments");
                    }
                    self.expect(")")?;
                    F::Call(o_static(&name), vec![a])
                }
                "nth" | "split" | "test" | "match" | "capture" | "scan" | "splits" | "IN" | "INDEX" => {
                    self.expect("(")?;
                    let mut cargs = vec![self.pipe()?];
                    if self.is_op(";") {
                        self.i += 1;
                        cargs.push(self.pipe()?);
                    }
                    if self.is_op(";") {
                        return unsupported("extra arguments");
                    }
                    self.expect(")")?;
                    F::Call(o_static(&name), cargs)
                }
                "setpath" | "limit" | "skip" | "while" | "until"
                | "pow" | "atan2" | "hypot" | "fmin" | "fmax" | "fmod" | "remainder" => {
                    self.expect("(")?;
                    let a = self.pipe()?;
                    self.expect(";")?;
                    let b = self.pipe()?;
                    if self.is_op(";") {
                        return unsupported("extra arguments");
                    }
                    self.expect(")")?;
                    F::Call(o_static(&name), vec![a, b])
                }
                "JOIN" => {
                    self.expect("(")?;
                    let mut cargs = vec![self.pipe()?];
                    while self.is_op(";") {
                        self.i += 1;
                        cargs.push(self.pipe()?);
                    }
                    self.expect(")")?;
                    if !(3..=4).contains(&cargs.len()) {
                        return Err("syntax error: `JOIN` expects 3 or 4 arguments".into());
                    }
                    F::Call("JOIN", cargs)
                }
                "sub" | "gsub" | "range" => {
                    self.expect("(")?;
                    let a = self.pipe()?;
                    let mut cargs = vec![a];
                    if self.is_op(";") {
                        self.i += 1;
                        cargs.push(self.pipe()?);
                    }
                    if self.is_op(";") {
                        self.i += 1;
                        cargs.push(self.pipe()?);
                    }
                    if self.is_op(";") {
                        return unsupported("extra arguments");
                    }
                    self.expect(")")?;
                    if (name == "sub" || name == "gsub") && cargs.len() < 2 {
                        return Err(format!("syntax error: `{}` expects at least 2 arguments", name));
                    }
                    F::Call(o_static(&name), cargs)
                }
                other => return Err(unsupported_tok(other)),
            },
            Tok::Op(o) => return Err(format!("syntax error: unexpected `{}`", o)),
        })
    }
    fn bind_pat(&mut self) -> Result<BindPat, String> {
        match self.peek().cloned() {
            Some(Tok::Var(vn)) => {
                self.i += 1;
                Ok(BindPat::Var(vn))
            }
            Some(Tok::Op(o)) if o == "[" => {
                self.i += 1;
                let mut pats = Vec::new();
                if !self.is_op("]") {
                    loop {
                        pats.push(self.bind_pat()?);
                        if self.is_op(",") {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect("]")?;
                Ok(BindPat::Arr(pats))
            }
            Some(Tok::Op(o)) if o == "{" => {
                self.i += 1;
                let mut entries = Vec::new();
                if !self.is_op("}") {
                    loop {
                        match self.peek().cloned() {
                            Some(Tok::Var(vn)) => {
                                self.i += 1;
                                if self.is_op(":") {
                                    self.i += 1;
                                    let sub = self.bind_pat()?;
                                    entries.push(ObjBindEntry {
                                        key: vn.clone(),
                                        bind_key_var: Some(vn),
                                        pat: sub,
                                    });
                                } else {
                                    entries.push(ObjBindEntry {
                                        key: vn.clone(),
                                        bind_key_var: None,
                                        pat: BindPat::Var(vn),
                                    });
                                }
                            }
                            Some(Tok::Ident(k)) | Some(Tok::Str(k)) => {
                                self.i += 1;
                                self.expect(":")?;
                                let sub = self.bind_pat()?;
                                entries.push(ObjBindEntry { key: k, bind_key_var: None, pat: sub });
                            }
                            _ => return unsupported("destructuring `as` pattern"),
                        }
                        if self.is_op(",") {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect("}")?;
                Ok(BindPat::Obj(entries))
            }
            _ => unsupported("destructuring `as` pattern"),
        }
    }
    /// An object value: like jq, `{a: 1, b: 2}` stops at `,`, so values are "alt" expressions
    /// (pipes need parentheses).
    fn objval(&mut self) -> Result<F, String> {
        let mut parts = vec![self.alt()?];
        while self.is_op("|") {
            self.i += 1;
            parts.push(self.alt()?);
        }
        let mut f = parts.pop().expect("one part");
        while let Some(l) = parts.pop() {
            f = F::Pipe(Box::new(l), Box::new(f));
        }
        Ok(f)
    }
}

fn o_static(s: &str) -> &'static str {
    const ALL: &[&str] = &[
        "|=", "=", "+=", "-=", "*=", "/=", "%=", "//=", "==", "!=", "<=", ">=", "<", ">",
        "keys", "keys_unsorted", "length", "not", "empty", "type", "add", "select", "map", "map_values", "has", "in", "del",
        "to_entries", "from_entries", "with_entries",
        "sort", "sort_by", "group_by", "unique", "unique_by", "reverse", "min", "max", "min_by", "max_by",
        "flatten", "any", "all", "first", "last", "nth", "values",
        "numbers", "strings", "booleans", "nulls", "arrays", "objects", "iterables", "scalars",
        "ascii_downcase", "ascii_upcase", "tonumber", "tostring", "toboolean", "tojson", "fromjson",
        "startswith", "endswith", "ltrimstr", "rtrimstr", "trimstr", "split", "join", "contains", "inside",
        "index", "rindex", "indices", "floor", "ceil", "round", "sqrt", "cbrt", "fabs", "abs", "trunc",
        "log", "log10", "log2", "exp", "exp2", "sin", "cos", "tan", "asin", "acos", "atan",
        "pow", "atan2", "hypot", "fmin", "fmax", "fmod", "remainder",
        "isnan", "isinfinite", "isfinite", "isnormal", "nan", "infinite",
        "utf8bytelength", "explode", "implode", "transpose", "ltrim", "rtrim", "trim",
        "path", "paths", "leaf_paths", "getpath", "setpath", "delpaths", "walk",
        "limit", "skip", "isempty", "while", "until", "error", "range",
        "bsearch", "combinations", "repeat", "recurse", "pick",
        "now", "gmtime", "mktime", "todate", "todateiso8601", "fromdate", "fromdateiso8601", "strftime", "strptime",
        "halt", "halt_error", "IN", "INDEX", "JOIN", "env", "debug", "stderr", "input", "inputs",
        "tostream", "fromstream", "builtins",
        "test", "match", "capture", "sub", "gsub", "scan", "splits",
    ];
    ALL.iter().find(|x| **x == s).copied().unwrap_or("?")
}

pub(super) fn compile(src: &str) -> Result<F, String> {
    let toks = lex(src)?;
    if toks.len() > MAX_FILTER_TOKENS {
        return Err(format!("syntax error: filter too long (more than {} tokens)", MAX_FILTER_TOKENS));
    }
    if toks.is_empty() {
        return Ok(F::Identity);
    }
    let mut p = P { t: toks, i: 0, depth: 0 };
    let f = p.pipe()?;
    if p.i < p.t.len() {
        return Err(format!("syntax error: unexpected {}", p.t[p.i]));
    }
    Ok(f)
}
