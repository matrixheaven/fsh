use super::*;

// ===================================================================== lexer

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Num(f64),
    Str(String),
    Ere(String),
    Name(String),
    FuncName(String), // name immediately followed by '('
    Builtin(String),
    Kw(&'static str),
    Op(&'static str),
    Newline,
    Eof,
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Num(n) => write!(f, "'{}'", n),
            Tok::Str(s) => write!(f, "\"{}\"", s),
            Tok::Ere(r) => write!(f, "/{}/", r),
            Tok::Name(s) | Tok::FuncName(s) | Tok::Builtin(s) => write!(f, "'{}'", s),
            Tok::Kw(k) | Tok::Op(k) => write!(f, "'{}'", k),
            Tok::Newline => f.write_str("newline"),
            Tok::Eof => f.write_str("end of input"),
        }
    }
}

const KEYWORDS: &[&str] = &[
    "BEGIN", "END", "BEGINFILE", "ENDFILE", "function", "func", "if", "else", "while", "for", "do", "break", "continue", "next", "nextfile", "exit",
    "return", "delete", "in", "getline", "print", "printf",
];
pub(super) const BUILTINS: &[&str] = &[
    "length", "substr", "index", "split", "patsplit", "sub", "gsub", "gensub", "match", "sprintf", "tolower", "toupper", "strtonum", "asort", "asorti", "typeof", "isarray",
    "int", "sqrt", "exp", "log", "sin", "cos", "atan2", "rand", "srand", "system", "close", "fflush",
    "systime", "strftime", "mktime", "and", "or", "xor", "compl", "lshift", "rshift",
];
const OPS: &[&str] = &[
    "+=", "-=", "*=", "/=", "%=", "^=", "**=", "**", "==", "<=", ">=", "!=", "++", "--", "&&", "||", ">>", "!~", "+", "-", "*", "/",
    "%", "^", "!", ">", "<", "|", "?", ":", "~", "$", "@", "=", "(", ")", "[", "]", "{", "}", ",", ";",
];

pub(super) fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out: Vec<Tok> = vec![];
    let regex_ok = |out: &[Tok]| -> bool {
        match out.last() {
            Some(Tok::Name(n)) if n == "case" => matches!(
                out.len().checked_sub(2).and_then(|j| out.get(j)),
                None | Some(Tok::Op("{")) | Some(Tok::Op(";")) | Some(Tok::Op(":")) | Some(Tok::Newline)
            ),
            prev => !matches!(
                prev,
                Some(Tok::Num(_)) | Some(Tok::Str(_)) | Some(Tok::Name(_)) | Some(Tok::Builtin(_)) | Some(Tok::Ere(_))
                    | Some(Tok::Op(")")) | Some(Tok::Op("]")) | Some(Tok::Op("$")) | Some(Tok::Op("++")) | Some(Tok::Op("--"))
            ),
        }
    };
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' && i + 1 < c.len() && c[i + 1] == '\n' {
            i += 2;
            continue;
        }
        if ch == '\\' && i + 2 < c.len() && c[i + 1] == '\r' && c[i + 2] == '\n' {
            i += 3;
            continue;
        }
        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            continue;
        }
        if ch == '#' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '\n' {
            out.push(Tok::Newline);
            i += 1;
            continue;
        }
        if ch == '"' {
            let mut s = String::new();
            let mut raw_bytes: Vec<u8> = Vec::new();
            i += 1;
            while i < c.len() && c[i] != '"' {
                if c[i] == '\n' {
                    return Err("unterminated string".into());
                }
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                    let e = c[i];
                    match e {
                        'x' => {
                            let mut v = 0u32;
                            let mut k = 0;
                            while k < 2 && i + 1 < c.len() {
                                if let Some(d) = c[i + 1].to_digit(16) {
                                    v = (v << 4) | d;
                                    i += 1;
                                    k += 1;
                                } else {
                                    break;
                                }
                            }
                            if k > 0 {
                                raw_bytes.push((v & 0xff) as u8);
                            } else {
                                if !raw_bytes.is_empty() {
                                    s.push_str(&bytes_to_awk_str(&raw_bytes));
                                    raw_bytes.clear();
                                }
                                s.push('\\');
                                s.push('x');
                            }
                        }
                        '0'..='7' => {
                            let mut v = 0u32;
                            let mut k = 0;
                            while k < 3 && i < c.len() && c[i].is_digit(8) {
                                v = v * 8 + c[i].to_digit(8).unwrap();
                                i += 1;
                                k += 1;
                            }
                            i -= 1;
                            raw_bytes.push((v & 0xff) as u8);
                        }
                        '\n' => {}
                        other => {
                            if !raw_bytes.is_empty() {
                                s.push_str(&bytes_to_awk_str(&raw_bytes));
                                raw_bytes.clear();
                            }
                            match other {
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                'r' => s.push('\r'),
                                '\\' => s.push('\\'),
                                '"' => s.push('"'),
                                '/' => s.push('/'),
                                'a' => s.push('\x07'),
                                'b' => s.push('\x08'),
                                'f' => s.push('\x0c'),
                                'v' => s.push('\x0b'),
                                '&' => s.push('&'),
                                _ => {
                                    // gawk keeps the backslash for unknown escapes in strings used as regexps
                                    s.push('\\');
                                    s.push(other);
                                }
                            }
                        }
                    }
                    i += 1;
                    continue;
                }
                if !raw_bytes.is_empty() {
                    s.push_str(&bytes_to_awk_str(&raw_bytes));
                    raw_bytes.clear();
                }
                s.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err("unterminated string".into());
            }
            if !raw_bytes.is_empty() {
                s.push_str(&bytes_to_awk_str(&raw_bytes));
            }
            i += 1;
            out.push(Tok::Str(s));
            continue;
        }
        if ch == '/' && regex_ok(&out) {
            let mut s = String::new();
            i += 1;
            let mut in_br = false;
            while i < c.len() && (c[i] != '/' || in_br) {
                if c[i] == '\n' {
                    return Err("newline in regex".into());
                }
                if c[i] == '\\' && i + 1 < c.len() {
                    if c[i + 1] == '/' {
                        s.push('/');
                    } else {
                        s.push('\\');
                        s.push(c[i + 1]);
                    }
                    i += 2;
                    continue;
                }
                if c[i] == '[' && !in_br {
                    in_br = true;
                    s.push('[');
                    i += 1;
                    if i < c.len() && c[i] == '^' {
                        s.push('^');
                        i += 1;
                    }
                    if i < c.len() && c[i] == ']' {
                        s.push(']');
                        i += 1;
                    }
                    continue;
                }
                if c[i] == '[' && in_br && i + 1 < c.len() && c[i + 1] == ':' {
                    // [:class:]
                    while i < c.len() && !(c[i] == ']' && c[i - 1] == ':') {
                        s.push(c[i]);
                        i += 1;
                    }
                    if i < c.len() {
                        s.push(']');
                        i += 1;
                    }
                    continue;
                }
                if c[i] == ']' && in_br {
                    in_br = false;
                }
                s.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err("unterminated regexp".into());
            }
            i += 1;
            out.push(Tok::Ere(s));
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < c.len() && c[i + 1].is_ascii_digit()) {
            let st = i;
            if ch == '0' && i + 1 < c.len() && (c[i + 1] == 'x' || c[i + 1] == 'X') && i + 2 < c.len() && c[i + 2].is_ascii_hexdigit() {
                i += 2;
                while i < c.len() && c[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let h: String = c[st + 2..i].iter().collect();
                out.push(Tok::Num(i64::from_str_radix(&h, 16).unwrap_or(0) as f64));
                continue;
            }
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let save = i;
                i += 1;
                if i < c.len() && (c[i] == '+' || c[i] == '-') {
                    i += 1;
                }
                if i < c.len() && c[i].is_ascii_digit() {
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = save;
                }
            }
            let s: String = c[st..i].iter().collect();
            // gawk: 017 in program text is octal (an extension), 018 is decimal
            if s.len() > 1 && s.starts_with('0') && s.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
                out.push(Tok::Num(i64::from_str_radix(&s, 8).unwrap_or(0) as f64));
                continue;
            }
            out.push(Tok::Num(s.parse().unwrap_or(0.0)));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let w: String = c[st..i].iter().collect();
            if let Some(k) = KEYWORDS.iter().find(|k| **k == w) {
                out.push(Tok::Kw(k));
            } else if BUILTINS.contains(&w.as_str()) {
                out.push(Tok::Builtin(w));
            } else if i < c.len() && c[i] == '(' {
                out.push(Tok::FuncName(w));
            } else {
                out.push(Tok::Name(w));
            }
            continue;
        }
        let rest: String = c[i..(i + 3).min(c.len())].iter().collect();
        match OPS.iter().find(|o| rest.starts_with(**o)) {
            Some(o) => {
                out.push(Tok::Op(o));
                i += o.chars().count();
            }
            None => return Err(format!("syntax error at '{}'", ch)),
        }
    }
    out.push(Tok::Eof);
    Ok(out)
}

// ===================================================================== AST

pub(super) const LOCAL_BIT: u32 = 1 << 31;

/// Where a variable/function lives, cached in the AST node on first use.
/// For `Expr::Var` / `Expr::Index`, bit 31 (`LOCAL_BIT`) marks a local parameter slot
/// in the current function's `Frame::cells`; otherwise it is an index into `Globals::vals`.
#[derive(Debug)]
pub(super) struct Slot(pub(super) std::cell::Cell<u32>);

impl Slot {
    pub(super) fn new() -> Slot {
        Slot(std::cell::Cell::new(u32::MAX))
    }
}

#[derive(Debug)]
pub(super) enum Expr {
    Num(f64),
    Str(String),
    Ere(usize),
    Var(String, Slot),
    Field(Box<Expr>),
    Index(String, Vec<Expr>, Slot),
    Assign(&'static str, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Plus(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Cmp(&'static str, Box<Expr>, Box<Expr>),
    Concat(Box<Expr>, Box<Expr>),
    Match(bool, Box<Expr>, Box<Expr>),
    In(Vec<Expr>, String),
    Incr(bool, i8, Box<Expr>), // pre?, +1/-1
    Call(String, Vec<Expr>, Slot),
    IndirectCall(Box<Expr>, Vec<Expr>),
    Builtin(String, Vec<Expr>),
    Getline(Option<Box<Expr>>, Option<Box<Expr>>, bool), // var, source, source is a command
    Group(Box<Expr>),
}

#[derive(Debug)]
pub(super) enum SwitchCase {
    Num(f64),
    Str(String),
    Ere(usize),
}

#[derive(Debug)]
pub(super) enum Stmt {
    Expr(Expr),
    Print(Vec<Expr>, Option<(&'static str, Expr)>),
    Printf(Vec<Expr>, Option<(&'static str, Expr)>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    Do(Box<Stmt>, Expr),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Box<Stmt>>, Box<Stmt>),
    ForIn(String, String, Box<Stmt>),
    Switch(Expr, Vec<(Option<SwitchCase>, Vec<Stmt>)>),
    Block(Vec<Stmt>),
    Next,
    NextFile,
    Exit(Option<Expr>),
    Return(Option<Expr>),
    Break,
    Continue,
    Delete(String, Option<Vec<Expr>>),
}

pub(super) enum Pattern {
    All,
    Expr(Expr),
    Range(Expr, Expr),
}

pub(super) struct Func {
    pub(super) params: Vec<String>,
    pub(super) param_idx: HashMap<String, usize>,
    pub(super) body: Stmt,
}

impl Func {
    pub(super) fn new(params: Vec<String>, body: Stmt) -> Self {
        let mut param_idx = HashMap::default();
        if params.len() > 8 {
            for (i, p) in params.iter().enumerate() {
                param_idx.insert(p.clone(), i);
            }
        }
        Self { params, param_idx, body }
    }

    #[inline]
    pub(super) fn param_index(&self, name: &str) -> Option<usize> {
        if self.params.len() <= 8 {
            self.params.iter().rposition(|p| p == name)
        } else {
            self.param_idx.get(name).copied()
        }
    }
}

pub(super) struct Program {
    pub(super) begin: Vec<Stmt>,
    pub(super) beginfile: Vec<Stmt>,
    pub(super) endfile: Vec<Stmt>,
    pub(super) end: Vec<Stmt>,
    pub(super) rules: Vec<(Pattern, Option<Stmt>)>,
    pub(super) funcs: Vec<(String, Rc<Func>)>,
    pub(super) func_idx: HashMap<String, usize>,
    pub(super) func_pure: Vec<bool>,
    pub(super) regexes: Vec<String>,
}

// ===================================================================== parser

pub(super) struct Parser {
    pub(super) t: Vec<Tok>,
    pub(super) p: usize,
    pub(super) regexes: Vec<String>,
    pub(super) no_gt: usize,
    pub(super) no_in: usize,
    pub(super) block_ctx: u8, // 0 = rule/func, 1 = BEGIN/END/ENDFILE, 2 = BEGINFILE
    pub(super) in_func: bool,
    pub(super) loop_depth: usize,
    pub(super) switch_depth: usize,
}

type PResult<T> = Result<T, String>;

impl Parser {
    pub(super) fn peek(&self) -> &Tok {
        &self.t[self.p]
    }
    fn peek2(&self) -> &Tok {
        self.t.get(self.p + 1).unwrap_or(&Tok::Eof)
    }
    pub(super) fn next(&mut self) -> Tok {
        let t = self.t[self.p].clone();
        if self.p + 1 < self.t.len() {
            self.p += 1;
        }
        t
    }
    fn is_op(&self, o: &str) -> bool {
        matches!(self.peek(), Tok::Op(x) if *x == o)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == k)
    }
    fn expect_op(&mut self, o: &str) -> PResult<()> {
        if self.is_op(o) {
            self.next();
            Ok(())
        } else {
            Err(format!("syntax error: expected '{}' near {}", o, self.peek()))
        }
    }
    fn skip_nl(&mut self) {
        while matches!(self.peek(), Tok::Newline) {
            self.next();
        }
    }
    fn skip_terms(&mut self) {
        while matches!(self.peek(), Tok::Newline) || self.is_op(";") {
            self.next();
        }
    }

    pub(super) fn program(&mut self) -> PResult<Program> {
        let mut prog = Program {
            begin: vec![],
            beginfile: vec![],
            endfile: vec![],
            end: vec![],
            rules: vec![],
            funcs: Vec::new(),
            func_idx: HashMap::default(),
            func_pure: Vec::new(),
            regexes: vec![],
        };
        self.skip_terms();
        while !matches!(self.peek(), Tok::Eof) {
            if self.is_kw("BEGIN") {
                self.next();
                self.skip_nl();
                self.block_ctx = 1;
                let b = self.block()?;
                self.block_ctx = 0;
                prog.begin.push(b);
            } else if self.is_kw("BEGINFILE") {
                self.next();
                self.skip_nl();
                self.block_ctx = 2;
                let b = self.block()?;
                self.block_ctx = 0;
                prog.beginfile.push(b);
            } else if self.is_kw("ENDFILE") {
                self.next();
                self.skip_nl();
                self.block_ctx = 1;
                let b = self.block()?;
                self.block_ctx = 0;
                prog.endfile.push(b);
            } else if self.is_kw("END") {
                self.next();
                self.skip_nl();
                self.block_ctx = 1;
                let b = self.block()?;
                self.block_ctx = 0;
                prog.end.push(b);
            } else if self.is_kw("function") || self.is_kw("func") {
                self.next();
                let name = match self.next() {
                    Tok::FuncName(n) | Tok::Name(n) => n,
                    t => return Err(format!("bad function name {}", t)),
                };
                self.expect_op("(")?;
                let mut params = vec![];
                while !self.is_op(")") {
                    match self.next() {
                        Tok::Name(n) => params.push(n),
                        t => return Err(format!("bad parameter {}", t)),
                    }
                    if self.is_op(",") {
                        self.next();
                        self.skip_nl();
                    }
                }
                self.next();
                self.skip_nl();
                let prev_in_func = self.in_func;
                self.in_func = true;
                let body_res = self.block();
                self.in_func = prev_in_func;
                let body = body_res?;
                let f = Rc::new(Func::new(params, body));
                if let Some(&idx) = prog.func_idx.get(&name) {
                    prog.funcs[idx].1 = f;
                } else {
                    let idx = prog.funcs.len();
                    prog.func_idx.insert(name.clone(), idx);
                    prog.funcs.push((name, f));
                }
            } else {
                let pat = if self.is_op("{") {
                    Pattern::All
                } else {
                    let a = self.expr()?;
                    if self.is_op(",") {
                        self.next();
                        self.skip_nl();
                        let b = self.expr()?;
                        Pattern::Range(a, b)
                    } else {
                        Pattern::Expr(a)
                    }
                };
                let act = if self.is_op("{") { Some(self.block()?) } else { None };
                prog.rules.push((pat, act));
            }
            self.skip_terms();
        }
        prog.regexes = std::mem::take(&mut self.regexes);
        prog.func_pure = compute_func_purity(&prog);
        Ok(prog)
    }

    pub(super) fn block(&mut self) -> PResult<Stmt> {
        self.expect_op("{")?;
        let mut v = vec![];
        self.skip_terms();
        while !self.is_op("}") {
            if matches!(self.peek(), Tok::Eof) {
                return Err("unexpected end of program (missing '}')".into());
            }
            v.push(self.stmt()?);
            self.skip_terms();
        }
        self.next();
        Ok(Stmt::Block(v))
    }

    fn simple_end(&mut self) -> PResult<()> {
        if self.is_op(";") || matches!(self.peek(), Tok::Newline) {
            self.next();
            return Ok(());
        }
        if self.is_op("}") || matches!(self.peek(), Tok::Eof) {
            return Ok(());
        }
        Err(format!("syntax error near {}", self.peek()))
    }

    fn stmt_body(&mut self) -> PResult<Stmt> {
        self.skip_nl();
        if self.is_op(";") {
            self.next();
            return Ok(Stmt::Block(vec![]));
        }
        self.stmt()
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        if self.is_op("{") {
            return self.block();
        }
        // Context-sensitive gawk `switch (expr) { case ...: ... default: ... }`:
        // only treated as a switch statement if `)` is followed by `{`, so user functions
        // or variables named `switch`, `case`, or `default` remain valid POSIX awk.
        let maybe_switch = matches!(self.peek(), Tok::FuncName(n) if n == "switch")
            || (matches!(self.peek(), Tok::Name(n) if n == "switch") && matches!(self.peek2(), Tok::Op("(")));
        if maybe_switch {
            let save = self.p;
            let save_re_len = self.regexes.len();
            self.next();
            if self.is_op("(") {
                self.next();
                self.skip_nl();
                if let Ok(scrut) = self.expr() {
                    self.skip_nl();
                    if self.is_op(")") {
                        self.next();
                        self.skip_nl();
                        if self.is_op("{") {
                            self.next();
                            self.switch_depth += 1;
                            let sw_res: PResult<Vec<(Option<SwitchCase>, Vec<Stmt>)>> = (|| {
                                let mut arms: Vec<(Option<SwitchCase>, Vec<Stmt>)> = Vec::new();
                                self.skip_terms();
                                while !self.is_op("}") && !matches!(self.peek(), Tok::Eof) {
                                    let label = if matches!(self.peek(), Tok::Name(n) if n == "case") {
                                        self.next();
                                        self.skip_nl();
                                        let pat = match self.next() {
                                            Tok::Num(n) => SwitchCase::Num(n),
                                            Tok::Op("-") => match self.next() {
                                                Tok::Num(n) => SwitchCase::Num(-n),
                                                t => return Err(format!("syntax error: expected constant after 'case -' near {}", t)),
                                            },
                                            Tok::Op("+") => match self.next() {
                                                Tok::Num(n) => SwitchCase::Num(n),
                                                t => return Err(format!("syntax error: expected constant after 'case +' near {}", t)),
                                            },
                                            Tok::Str(s) => SwitchCase::Str(s),
                                            Tok::Ere(r) => {
                                                self.regexes.push(r);
                                                SwitchCase::Ere(self.regexes.len() - 1)
                                            }
                                            t => return Err(format!("syntax error: invalid case value near {}", t)),
                                        };
                                        self.skip_nl();
                                        self.expect_op(":")?;
                                        Some(pat)
                                    } else if matches!(self.peek(), Tok::Name(n) if n == "default") && matches!(self.peek2(), Tok::Op(":")) {
                                        self.next();
                                        self.next();
                                        None
                                    } else {
                                        return Err(format!("syntax error in switch near {}", self.peek()));
                                    };
                                    self.skip_terms();
                                    let mut body = Vec::new();
                                    while !self.is_op("}")
                                        && !matches!(self.peek(), Tok::Eof)
                                        && !matches!(self.peek(), Tok::Name(n) if n == "case")
                                        && !(matches!(self.peek(), Tok::Name(n) if n == "default") && matches!(self.peek2(), Tok::Op(":")))
                                    {
                                        body.push(self.stmt()?);
                                        self.skip_terms();
                                    }
                                    arms.push((label, body));
                                }
                                self.expect_op("}")?;
                                Ok(arms)
                            })();
                            self.switch_depth -= 1;
                            return Ok(Stmt::Switch(scrut, sw_res?));
                        }
                    }
                }
            }
            self.p = save;
            self.regexes.truncate(save_re_len);
        }
        if let Tok::Kw(k) = self.peek().clone() {
            match k {
                "if" => {
                    self.next();
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    let th = self.stmt_body()?;
                    // optional else (possibly after newlines / ;)
                    let save = self.p;
                    self.skip_terms();
                    if self.is_kw("else") {
                        self.next();
                        let el = self.stmt_body()?;
                        return Ok(Stmt::If(c, Box::new(th), Some(Box::new(el))));
                    }
                    self.p = save;
                    return Ok(Stmt::If(c, Box::new(th), None));
                }
                "while" => {
                    self.next();
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    if self.is_op(";") {
                        self.next();
                        return Ok(Stmt::While(c, Box::new(Stmt::Block(vec![]))));
                    }
                    self.loop_depth += 1;
                    let b = self.stmt_body();
                    self.loop_depth -= 1;
                    return Ok(Stmt::While(c, Box::new(b?)));
                }
                "do" => {
                    self.next();
                    self.loop_depth += 1;
                    let b = self.stmt_body();
                    self.loop_depth -= 1;
                    let b = b?;
                    self.skip_terms();
                    if !self.is_kw("while") {
                        return Err("syntax error: do without while".into());
                    }
                    self.next();
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    self.simple_end()?;
                    return Ok(Stmt::Do(Box::new(b), c));
                }
                "for" => {
                    self.next();
                    self.expect_op("(")?;
                    // for (k in arr)
                    if let (Tok::Name(v), Tok::Kw("in")) = (self.peek().clone(), self.peek2().clone()) {
                        let save = self.p;
                        self.next();
                        self.next();
                        if let Tok::Name(a) = self.peek().clone() {
                            self.next();
                            if self.is_op(")") {
                                self.next();
                                self.loop_depth += 1;
                                let b = self.stmt_body();
                                self.loop_depth -= 1;
                                return Ok(Stmt::ForIn(v, a, Box::new(b?)));
                            }
                        }
                        self.p = save;
                    }
                    let init = if self.is_op(";") { None } else { Some(Box::new(self.simple_stmt()?)) };
                    self.expect_op(";")?;
                    self.skip_nl();
                    let cond = if self.is_op(";") { None } else { Some(self.expr()?) };
                    self.expect_op(";")?;
                    self.skip_nl();
                    let step = if self.is_op(")") { None } else { Some(Box::new(self.simple_stmt()?)) };
                    self.expect_op(")")?;
                    if self.is_op(";") {
                        self.next();
                        return Ok(Stmt::For(init, cond, step, Box::new(Stmt::Block(vec![]))));
                    }
                    self.loop_depth += 1;
                    let b = self.stmt_body();
                    self.loop_depth -= 1;
                    return Ok(Stmt::For(init, cond, step, Box::new(b?)));
                }
                "break" => {
                    if self.loop_depth == 0 && self.switch_depth == 0 {
                        return Err("`break' is not allowed outside a loop or switch".into());
                    }
                    self.next();
                    self.simple_end()?;
                    return Ok(Stmt::Break);
                }
                "continue" => {
                    if self.loop_depth == 0 {
                        return Err("`continue' is not allowed outside a loop".into());
                    }
                    self.next();
                    self.simple_end()?;
                    return Ok(Stmt::Continue);
                }
                "next" => {
                    if self.block_ctx != 0 {
                        return Err("`next' used in BEGIN/END/BEGINFILE/ENDFILE action".into());
                    }
                    self.next();
                    self.simple_end()?;
                    return Ok(Stmt::Next);
                }
                "nextfile" => {
                    if self.block_ctx == 1 {
                        return Err("`nextfile' used in BEGIN/END/ENDFILE action".into());
                    }
                    self.next();
                    self.simple_end()?;
                    return Ok(Stmt::NextFile);
                }
                "exit" => {
                    self.next();
                    let e = if self.at_stmt_end() { None } else { Some(self.expr()?) };
                    self.simple_end()?;
                    return Ok(Stmt::Exit(e));
                }
                "return" => {
                    if !self.in_func {
                        return Err("`return' used outside function context".into());
                    }
                    self.next();
                    let e = if self.at_stmt_end() { None } else { Some(self.expr()?) };
                    self.simple_end()?;
                    return Ok(Stmt::Return(e));
                }
                _ => {}
            }
        }
        let s = self.simple_stmt()?;
        self.simple_end()?;
        Ok(s)
    }

    fn at_stmt_end(&self) -> bool {
        self.is_op(";") || self.is_op("}") || matches!(self.peek(), Tok::Newline | Tok::Eof)
    }

    fn simple_stmt(&mut self) -> PResult<Stmt> {
        if self.is_kw("print") || self.is_kw("printf") {
            let is_printf = self.is_kw("printf");
            self.next();
            let mut args = vec![];
            if !self.at_stmt_end() && !self.is_op(">") && !self.is_op(">>") && !self.is_op("|") {
                // print (a, b) > "f"  vs  print (a) (b)
                self.no_gt += 1;
                let r = self.expr_list();
                self.no_gt -= 1;
                args = r?;
                if args.len() == 1 {
                    if let Expr::Group(_) = &args[0] {}
                }
            }
            // unwrap print (a,b): parsed as a grouping list
            if args.len() == 1 && matches!(&args[0], Expr::Call(n, _, _) if n == "\u{0}list") {
                if let Expr::Call(_, inner, _) = args.pop().unwrap() {
                    args = inner;
                }
            }
            let dest = if self.is_op(">") || self.is_op(">>") || self.is_op("|") {
                let op = match self.next() {
                    Tok::Op(o) => o,
                    _ => unreachable!(),
                };
                self.no_gt += 1;
                let d = self.concat();
                self.no_gt -= 1;
                Some((op, d?))
            } else {
                None
            };
            return Ok(if is_printf { Stmt::Printf(args, dest) } else { Stmt::Print(args, dest) });
        }
        if self.is_kw("delete") {
            self.next();
            let name = match self.next() {
                Tok::Name(n) => n,
                t => return Err(format!("delete: bad target {}", t)),
            };
            if self.is_op("[") {
                self.next();
                let idx = self.expr_list()?;
                self.expect_op("]")?;
                return Ok(Stmt::Delete(name, Some(idx)));
            }
            return Ok(Stmt::Delete(name, None));
        }
        Ok(Stmt::Expr(self.expr()?))
    }

    fn expr_list(&mut self) -> PResult<Vec<Expr>> {
        let mut v = vec![self.expr()?];
        while self.is_op(",") {
            self.next();
            self.skip_nl();
            v.push(self.expr()?);
        }
        Ok(v)
    }

    pub(super) fn expr(&mut self) -> PResult<Expr> {
        let lhs = self.ternary()?;
        if let Tok::Op(o) = self.peek().clone() {
            if matches!(o, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "**=") && is_lvalue(&lhs) {
                self.next();
                self.skip_nl();
                let rhs = self.expr()?;
                let o = if o == "**=" { "^=" } else { o };
                return Ok(Expr::Assign(o, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }

    fn ternary(&mut self) -> PResult<Expr> {
        let c = self.or()?;
        if self.is_op("?") {
            self.next();
            self.skip_nl();
            let a = self.expr()?;
            self.skip_nl();
            self.expect_op(":")?;
            self.skip_nl();
            let b = self.expr()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    pub(super) fn or(&mut self) -> PResult<Expr> {
        let mut a = self.and()?;
        while self.is_op("||") {
            self.next();
            self.skip_nl();
            let b = self.and()?;
            a = Expr::Or(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    pub(super) fn and(&mut self) -> PResult<Expr> {
        let mut a = self.in_expr()?;
        while self.is_op("&&") {
            self.next();
            self.skip_nl();
            let b = self.in_expr()?;
            a = Expr::And(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn in_expr(&mut self) -> PResult<Expr> {
        let mut a = self.matching()?;
        while self.is_kw("in") && self.no_in == 0 {
            self.next();
            let arr = match self.next() {
                Tok::Name(n) => n,
                t => return Err(format!("in: bad array {}", t)),
            };
            let keys = match a {
                Expr::Call(n, v, _) if n == "\u{0}list" => v,
                Expr::Group(e) => vec![*e],
                e => vec![e],
            };
            a = Expr::In(keys, arr);
        }
        Ok(a)
    }

    pub(super) fn matching(&mut self) -> PResult<Expr> {
        let mut a = self.comparison()?;
        loop {
            if self.is_op("~") || self.is_op("!~") {
                let neg = self.is_op("!~");
                self.next();
                let b = self.comparison()?;
                a = Expr::Match(neg, Box::new(a), Box::new(b));
            } else {
                return Ok(a);
            }
        }
    }

    pub(super) fn comparison(&mut self) -> PResult<Expr> {
        let a = self.pipe_getline()?;
        if let Tok::Op(o) = self.peek().clone() {
            let ok = match o {
                "<" | "<=" | "==" | "!=" | ">=" => true,
                ">" => self.no_gt == 0,
                _ => false,
            };
            if ok {
                self.next();
                let b = self.pipe_getline()?;
                return Ok(Expr::Cmp(o, Box::new(a), Box::new(b)));
            }
        }
        Ok(a)
    }

    fn pipe_getline(&mut self) -> PResult<Expr> {
        let mut a = self.concat()?;
        while self.is_op("|") && matches!(self.peek2(), Tok::Kw("getline")) {
            self.next();
            self.next();
            let var = if self.starts_lvalue() { Some(Box::new(self.primary_lvalue()?)) } else { None };
            a = Expr::Getline(var, Some(Box::new(a)), true);
        }
        Ok(a)
    }

    fn starts_concat_operand(&self) -> bool {
        match self.peek() {
            Tok::Num(_) | Tok::Str(_) | Tok::Ere(_) | Tok::Name(_) | Tok::FuncName(_) | Tok::Builtin(_) => true,
            Tok::Op(o) => matches!(*o, "$" | "@" | "(" | "!" | "-" | "+" | "++" | "--"),
            Tok::Kw(k) => *k == "getline" ,
            _ => false,
        }
    }

    pub(super) fn concat(&mut self) -> PResult<Expr> {
        let mut a = self.additive()?;
        loop {
            if self.is_kw("in") || !self.starts_concat_operand() {
                return Ok(a);
            }
            // `a -1` / `a +1` are subtraction/addition (handled in additive); `!` would be odd
            if self.is_op("-") || self.is_op("+") || self.is_op("!") {
                return Ok(a);
            }
            let b = self.additive()?;
            a = Expr::Concat(Box::new(a), Box::new(b));
        }
    }

    fn additive(&mut self) -> PResult<Expr> {
        let mut a = self.mult()?;
        while self.is_op("+") || self.is_op("-") {
            let o = if self.is_op("+") { "+" } else { "-" };
            self.next();
            self.skip_nl_soft();
            let b = self.mult()?;
            a = Expr::Bin(o, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn skip_nl_soft(&mut self) {}

    fn mult(&mut self) -> PResult<Expr> {
        let mut a = self.unary()?;
        while self.is_op("*") || self.is_op("/") || self.is_op("%") {
            let o = match self.next() {
                Tok::Op(o) => o,
                _ => unreachable!(),
            };
            let b = self.unary()?;
            a = Expr::Bin(o, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn unary(&mut self) -> PResult<Expr> {
        if self.is_op("!") {
            self.next();
            let e = self.unary()?;
            return Ok(Expr::Not(Box::new(e)));
        }
        if self.is_op("-") {
            self.next();
            let e = self.unary()?;
            return Ok(Expr::Neg(Box::new(e)));
        }
        if self.is_op("+") {
            self.next();
            let e = self.unary()?;
            return Ok(Expr::Plus(Box::new(e)));
        }
        self.power()
    }

    fn power(&mut self) -> PResult<Expr> {
        let a = self.postfix()?;
        if self.is_op("^") || self.is_op("**") {
            self.next();
            // right associative, and binds tighter than unary minus on its left only
            let b = if self.is_op("-") {
                self.next();
                Expr::Neg(Box::new(self.power()?))
            } else {
                self.power()?
            };
            return Ok(Expr::Bin("^", Box::new(a), Box::new(b)));
        }
        Ok(a)
    }

    fn postfix(&mut self) -> PResult<Expr> {
        if self.is_op("++") || self.is_op("--") {
            let d = if self.is_op("++") { 1 } else { -1 };
            self.next();
            let e = self.primary_lvalue()?;
            return Ok(Expr::Incr(true, d, Box::new(e)));
        }
        let e = self.primary()?;
        if is_lvalue(&e) && (self.is_op("++") || self.is_op("--")) {
            let d = if self.is_op("++") { 1 } else { -1 };
            self.next();
            return Ok(Expr::Incr(false, d, Box::new(e)));
        }
        Ok(e)
    }

    fn starts_lvalue(&self) -> bool {
        matches!(self.peek(), Tok::Name(_)) || self.is_op("$")
    }

    fn primary_lvalue(&mut self) -> PResult<Expr> {
        if self.is_op("$") {
            self.next();
            let e = self.field_operand()?;
            return Ok(Expr::Field(Box::new(e)));
        }
        match self.next() {
            Tok::Name(n) => {
                if self.is_op("[") {
                    self.next();
                    let idx = self.expr_list()?;
                    self.expect_op("]")?;
                    Ok(Expr::Index(n, idx, Slot::new()))
                } else {
                    Ok(Expr::Var(n, Slot::new()))
                }
            }
            t => Err(format!("syntax error: expected variable near {}", t)),
        }
    }

    fn field_operand(&mut self) -> PResult<Expr> {
        // $ binds tighter than everything except grouping: $NF-1 is ($NF)-1, $i++ is ($i)++
        if self.is_op("++") || self.is_op("--") {
            let d = if self.is_op("++") { 1 } else { -1 };
            self.next();
            let e = self.primary_lvalue()?;
            return Ok(Expr::Incr(true, d, Box::new(e)));
        }
        if self.is_op("-") {
            self.next();
            let e = self.field_operand()?;
            return Ok(Expr::Neg(Box::new(e)));
        }
        self.primary()
    }

    fn primary(&mut self) -> PResult<Expr> {
        let t = self.next();
        match t {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Ere(r) => {
                self.regexes.push(r);
                Ok(Expr::Ere(self.regexes.len() - 1))
            }
            Tok::Op("$") => {
                let e = self.field_operand()?;
                Ok(Expr::Field(Box::new(e)))
            }
            Tok::Op("@") => {
                let target = match self.next() {
                    Tok::FuncName(n) => Expr::Var(n, Slot::new()),
                    Tok::Name(n) => {
                        if self.is_op("[") {
                            self.next();
                            let idx = self.expr_list()?;
                            self.expect_op("]")?;
                            Expr::Index(n, idx, Slot::new())
                        } else {
                            Expr::Var(n, Slot::new())
                        }
                    }
                    t => return Err(format!("syntax error: expected function variable after '@' near {}", t)),
                };
                self.expect_op("(")?;
                let mut args = vec![];
                self.skip_nl();
                if !self.is_op(")") {
                    let saved = std::mem::replace(&mut self.no_gt, 0);
                    let r = self.expr_list();
                    self.no_gt = saved;
                    args = r?;
                }
                self.skip_nl();
                self.expect_op(")")?;
                Ok(Expr::IndirectCall(Box::new(target), args))
            }
            Tok::Op("(") => {
                self.no_gt += 0;
                let saved_gt = std::mem::replace(&mut self.no_gt, 0);
                let saved_in = std::mem::replace(&mut self.no_in, 0);
                let r = self.expr_list();
                self.no_gt = saved_gt;
                self.no_in = saved_in;
                let v = r?;
                self.skip_nl();
                self.expect_op(")")?;
                if v.len() > 1 {
                    return Ok(Expr::Call("\u{0}list".into(), v, Slot::new()));
                }
                Ok(Expr::Group(Box::new(v.into_iter().next().unwrap())))
            }
            Tok::Op("-") => {
                let e = self.unary()?;
                Ok(Expr::Neg(Box::new(e)))
            }
            Tok::Op("+") => {
                let e = self.unary()?;
                Ok(Expr::Plus(Box::new(e)))
            }
            Tok::Op("!") => {
                let e = self.unary()?;
                Ok(Expr::Not(Box::new(e)))
            }
            Tok::Name(n) => {
                if self.is_op("[") {
                    self.next();
                    let idx = self.expr_list()?;
                    self.expect_op("]")?;
                    Ok(Expr::Index(n, idx, Slot::new()))
                } else {
                    Ok(Expr::Var(n, Slot::new()))
                }
            }
            Tok::FuncName(n) => {
                self.expect_op("(")?;
                let mut args = vec![];
                self.skip_nl();
                if !self.is_op(")") {
                    let saved = std::mem::replace(&mut self.no_gt, 0);
                    let r = self.expr_list();
                    self.no_gt = saved;
                    args = r?;
                }
                self.skip_nl();
                self.expect_op(")")?;
                Ok(Expr::Call(n, args, Slot::new()))
            }
            Tok::Builtin(n) => {
                if self.is_op("(") {
                    self.next();
                    let mut args = vec![];
                    self.skip_nl();
                    if !self.is_op(")") {
                        let saved = std::mem::replace(&mut self.no_gt, 0);
                        let r = self.expr_list();
                        self.no_gt = saved;
                        args = r?;
                    }
                    self.skip_nl();
                    self.expect_op(")")?;
                    Ok(Expr::Builtin(n, args))
                } else if n == "length" {
                    Ok(Expr::Builtin(n, vec![]))
                } else {
                    Err(format!("syntax error: {} needs (", n))
                }
            }
            Tok::Kw("getline") => {
                let var = if self.starts_lvalue() { Some(Box::new(self.primary_lvalue()?)) } else { None };
                if self.is_op("<") {
                    self.next();
                    let saved = self.no_gt;
                    self.no_gt = 1;
                    let src = self.primary();
                    self.no_gt = saved;
                    let src = src?;
                    return Ok(Expr::Getline(var, Some(Box::new(src)), false));
                }
                Ok(Expr::Getline(var, None, false))
            }
            t => Err(format!("syntax error near {}", t)),
        }
    }
}

pub(super) fn is_lvalue(e: &Expr) -> bool {
    matches!(e, Expr::Var(..) | Expr::Field(_) | Expr::Index(..))
}
