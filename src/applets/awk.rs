//! A self-written `awk` (r4): the POSIX language plus the gawk bits agents use
//! (`length(arr)`, `tolower`, `-v`, regex FS/RS, `printf %c`, `ENVIRON`, `getline` forms,
//! `print > file`, `| getline`, `system`, `close`). Runs in-process on the shell's thread
//! (see fast.rs) or as an applet process. Strings are UTF-8 and counted in characters
//! (like gawk in a UTF-8 locale).
use crate::shell::Io;
use regex::Regex;
use crate::shell::HashMap; // FxHash: variable and array lookups are the hot path (was SipHash)
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::cell::RefCell;

enum AwkRd {
    File(std::io::BufReader<super::pipe_text::Lines>),
    Mem(std::io::Cursor<Vec<u8>>),
}

impl std::io::Read for AwkRd {
    #[inline]
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            AwkRd::File(r) => r.read(buf),
            AwkRd::Mem(c) => c.read(buf),
        }
    }
}

impl std::io::BufRead for AwkRd {
    #[inline]
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        match self {
            AwkRd::File(r) => r.fill_buf(),
            AwkRd::Mem(c) => c.fill_buf(),
        }
    }
    #[inline]
    fn consume(&mut self, amt: usize) {
        match self {
            AwkRd::File(r) => r.consume(amt),
            AwkRd::Mem(c) => c.consume(amt),
        }
    }
}

enum AwkOut<'a> {
    File(std::io::BufWriter<&'a std::fs::File>),
    Mem(Vec<u8>),
}

impl std::io::Write for AwkOut<'_> {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            AwkOut::File(w) => w.write(buf),
            AwkOut::Mem(v) => {
                v.extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }
    #[inline]
    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        match self {
            AwkOut::File(w) => w.write_all(buf),
            AwkOut::Mem(v) => {
                v.extend_from_slice(buf);
                Ok(())
            }
        }
    }
    #[inline]
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            AwkOut::File(w) => w.flush(),
            AwkOut::Mem(_) => Ok(()),
        }
    }
}

#[derive(Clone, Copy)]
enum PrintfPart {
    Lit(usize, usize),
    Pct,
    Str,
    Int { conv: u8, flags: u8, width: Option<usize>, prec: Option<usize> },
    Float { flags: u8, width: Option<usize>, prec: usize },
}

fn compile_printf_simple(fmt: &str) -> Option<Vec<PrintfPart>> {
    const F_MINUS: u8 = 1;
    const F_PLUS: u8 = 2;
    const F_SPACE: u8 = 4;
    const F_HASH: u8 = 8;
    const F_ZERO: u8 = 16;
    let fb = fmt.as_bytes();
    let mut parts = Vec::with_capacity(8);
    let mut i = 0usize;
    while i < fb.len() {
        let Some(rel) = memchr::memchr(b'%', &fb[i..]) else {
            parts.push(PrintfPart::Lit(i, fb.len()));
            break;
        };
        if rel > 0 {
            parts.push(PrintfPart::Lit(i, i + rel));
            i += rel;
        }
        let mut j = i + 1;
        if j >= fb.len() {
            return None;
        }
        if fb[j] == b'%' {
            parts.push(PrintfPart::Pct);
            i = j + 1;
            continue;
        }
        if fb[j] == b's' {
            parts.push(PrintfPart::Str);
            i = j + 1;
            continue;
        }
        let mut flags = 0u8;
        while j < fb.len() {
            match fb[j] {
                b'-' => flags |= F_MINUS,
                b'+' => flags |= F_PLUS,
                b' ' => flags |= F_SPACE,
                b'#' => flags |= F_HASH,
                b'0' => flags |= F_ZERO,
                b'\'' => {}
                _ => break,
            }
            j += 1;
        }
        let ws = j;
        let mut wval = 0usize;
        while j < fb.len() && fb[j].is_ascii_digit() {
            wval = wval.saturating_mul(10).saturating_add((fb[j] - b'0') as usize);
            j += 1;
        }
        let width = if j > ws { Some(wval.min(1024 * 1024)) } else { None };
        let mut prec: Option<usize> = None;
        if j < fb.len() && fb[j] == b'.' {
            j += 1;
            let ps = j;
            let mut pval = 0usize;
            while j < fb.len() && fb[j].is_ascii_digit() {
                pval = pval.saturating_mul(10).saturating_add((fb[j] - b'0') as usize);
                j += 1;
            }
            prec = Some(if j == ps { 0 } else { pval.min(1024 * 1024) });
        }
        if j >= fb.len() || !matches!(fb[j], b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'f' | b'F') {
            return None;
        }
        let conv = fb[j];
        i = j + 1;
        if matches!(conv, b'f' | b'F') {
            parts.push(PrintfPart::Float { flags, width, prec: prec.unwrap_or(6).min(1024) });
        } else {
            parts.push(PrintfPart::Int { conv, flags, width, prec });
        }
    }
    Some(parts)
}

#[inline]
fn expr_is_pure_leaf(e: &Expr) -> bool {
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Var(..) => true,
        Expr::Field(fe) => matches!(**fe, Expr::Num(_) | Expr::Var(..)),
        _ => false,
    }
}

struct AwkInput {
    rd: AwkRd,
    pending: String,
    pos: usize,
    eof: bool,
}

impl AwkInput {
    fn new(f: std::fs::File, cap: usize) -> Self { Self::open(f, cap, false) }
    fn open(f: std::fs::File, cap: usize, lf: bool) -> Self {
        let f = super::pipe_text::Lines::new(f, lf);
        Self {
            rd: AwkRd::File(std::io::BufReader::with_capacity(cap, f)),
            pending: String::new(),
            pos: 0,
            eof: false,
        }
    }
    fn from_bytes(bytes: Vec<u8>) -> Self {
        Self {
            rd: AwkRd::Mem(std::io::Cursor::new(bytes)),
            pending: String::new(),
            pos: 0,
            eof: false,
        }
    }
}

enum InStream {
    File(AwkInput),
    Cmd(crate::proc::Child, AwkInput),
}

struct Frame {
    func: Rc<Func>,
    cells: Vec<Cell>,
}

impl Frame {
    #[inline]
    fn get_mut(&mut self, name: &str) -> Option<&mut Cell> {
        let i = self.func.param_index(name)?;
        self.cells.get_mut(i)
    }
}

struct Interp<'a> {
    prog: &'a Program,
    regs: Vec<Rc<AwkRegex>>,
    dyn_re: crate::applets::grep::BoundedReCache<Rc<AwkRegex>>,
    globals: Globals,
    sp: Specials,
    frames: Vec<Frame>,
    frame_pool: Vec<Vec<Cell>>,
    fields: Vec<String>, // fields[0] = $0
    fields_valid: bool,
    record_valid: bool,
    /// Incremental zero-copy byte spans into `fields[0]` for single-byte `FS` when `!fields_valid`.
    field_spans: Vec<(u32, u32)>,
    span_cursor: usize,
    span_fs: Option<u8>,
    span_done: bool,
    csv: bool,
    field_mode: u8, // 0 = FS, 1 = FPAT, 2 = FIELDWIDTHS
    nf: usize,
    out: Option<AwkOut<'a>>,
    mem_stdin: Option<Vec<u8>>,
    outs: Vec<(String, OutStream)>,
    ins: Vec<(String, InStream)>,
    io: &'a Io,
    cwd: std::path::PathBuf,
    env_override: Option<Vec<(String, String)>>,
    // main input
    argv_idx: usize,
    any_file_opened: bool,
    stdin_fallback_done: bool,
    cur: Option<AwkInput>,
    file_active: bool,
    rec_buf: Vec<u8>,
    fmt_buf: String,
    fmt_args: Vec<Val>,
    fmt_cache: Option<(String, Option<Vec<PrintfPart>>)>,
    sub_buf: String,
    fpat_cache: Option<(String, bool, Rc<AwkRegex>, Option<(u8, u8, bool)>)>,
    fs_cache: Option<(String, bool, Rc<AwkRegex>, Option<(Box<[bool; 256]>, bool)>)>,
    patsplit_cache: Option<(String, bool, Rc<AwkRegex>, Option<(Box<[bool; 256]>, bool)>)>,
    fw_cache: Option<(String, Vec<(usize, Option<usize>)>)>,
    rs_cache: Option<(String, bool, Rc<Regex>)>,
    /// Active `for (k in arr)` hint: `(var_raw_slot, frame_depth, arr_ptr, entries_idx)`.
    forin_hint: Option<(u32, usize, usize, usize)>,
    range_on: Vec<bool>,
    rand_seed: f64,
    rng: u64,
    exiting: Option<i32>,
    open_err: bool,
    broken: bool,
}

fn special_scalar(name: &str) -> bool {
    matches!(name, "NF" | "NR" | "FNR" | "FS" | "FPAT" | "FIELDWIDTHS" | "IGNORECASE" | "OFS" | "ORS" | "RS" | "RT" | "SUBSEP" | "RSTART" | "RLENGTH" | "FILENAME" | "ERRNO" | "CONVFMT" | "OFMT")
}

impl<'a> Interp<'a> {
    #[inline]
    fn invalidate_fields(&mut self) {
        self.fields_valid = false;
        self.field_spans.clear();
        self.span_cursor = 0;
        self.span_done = false;
    }

    #[inline]
    fn on_special_raw_write(&mut self, raw: u32) {
        if raw <= self.sp.rs as u32 {
            self.on_special_raw_write_cold(raw as usize);
        }
    }

    #[cold]
    #[inline(never)]
    fn csv_warning(&self, i: usize) {
        if self.csv && [self.sp.fs, self.sp.rs, self.sp.fieldwidths, self.sp.fpat].contains(&i) {
            self.io.err("awk: warning: assignment to field or record separator has no effect when using --csv\n");
        }
    }

    fn on_special_raw_write_cold(&mut self, i: usize) {
        self.csv_warning(i);
        if i == self.sp.ofs && !self.record_valid {
            self.rebuild_record();
        } else if i == self.sp.rs {
            self.span_fs = None;
        } else if i == self.sp.fs || i == self.sp.fpat || i == self.sp.fieldwidths {
            if !self.fields_valid && !self.fields.is_empty() {
                self.split_fields();
            }
            self.field_mode = if i == self.sp.fs { 0 } else if i == self.sp.fpat { 1 } else { 2 };
            self.span_fs = None;
        }
    }

    fn flush_out_buf(&mut self) -> std::io::Result<()> {
        if let Some(w) = self.out.as_mut() { w.flush() } else { Ok(()) }
    }

    fn write_out_pair(&mut self, s: &str, ors: &str) -> std::io::Result<()> {
        if let Some(w) = self.out.as_mut() {
            write_awk_str(w, s)?;
            write_awk_str(w, ors)?;
        }
        Ok(())
    }

    fn err(&self, msg: &str) {
        self.io.errf(format_args!("awk: {}\n", msg));
    }

    fn get_var(&mut self, name: &str) -> Val {
        if name == "NF" {
            self.split_fields();
            return Val::Num(self.nf as f64);
        }
        if let Some(f) = self.frames.last_mut() {
            if let Some(c) = f.get_mut(name) {
                return match c {
                    Cell::Untyped => {
                        *c = Cell::Scalar(Val::Uninit);
                        Val::Uninit
                    }
                    Cell::Scalar(v) => v.clone(),
                    Cell::Array(_) => Val::Uninit,
                };
            }
        }
        let i = self.globals.slot_of(name);
        match &mut self.globals.vals[i] {
            Cell::Untyped => {
                self.globals.vals[i] = Cell::Scalar(Val::Uninit);
                Val::Uninit
            }
            Cell::Scalar(v) => v.clone(),
            Cell::Array(_) => Val::Uninit,
        }
    }

    /// Resolve an AST `Slot` once: local param (with `LOCAL_BIT`) if inside a function with
    /// that parameter, else its global `Globals::vals` index.
    #[inline]
    fn resolve_slot(&mut self, name: &str, slot: &Slot) -> u32 {
        let c = slot.0.get();
        if c != u32::MAX {
            return c;
        }
        let v = if let Some(fr) = self.frames.last() {
            if let Some(pi) = fr.func.param_index(name) {
                LOCAL_BIT | (pi as u32)
            } else {
                self.globals.slot_of(name) as u32
            }
        } else {
            self.globals.slot_of(name) as u32
        };
        slot.0.set(v);
        v
    }

    #[inline]
    fn cell_at(&self, raw: u32) -> &Cell {
        if (raw & LOCAL_BIT) != 0 {
            &self.frames.last().unwrap().cells[(raw & !LOCAL_BIT) as usize]
        } else {
            &self.globals.vals[raw as usize]
        }
    }

    #[inline]
    fn cell_at_mut(&mut self, raw: u32) -> &mut Cell {
        if (raw & LOCAL_BIT) != 0 {
            &mut self.frames.last_mut().unwrap().cells[(raw & !LOCAL_BIT) as usize]
        } else {
            &mut self.globals.vals[raw as usize]
        }
    }

    /// a Var node: cached local parameter slot or global slot in O(1)
    #[inline]
    fn get_var_at(&mut self, name: &str, slot: &Slot) -> EResult<Val> {
        if name == "NF" {
            let n = self.count_nf();
            return Ok(Val::Num(n as f64));
        }
        let raw = self.resolve_slot(name, slot);
        let c = self.cell_at_mut(raw);
        match c {
            Cell::Untyped => {
                *c = Cell::Scalar(Val::Uninit);
                Ok(Val::Uninit)
            }
            Cell::Scalar(v) => Ok(v.clone()),
            Cell::Array(_) => Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", name))),
        }
    }

    #[inline]
    fn set_var_at(&mut self, name: &str, slot: &Slot, v: Val) -> EResult<()> {
        if name == "NF" {
            self.set_var(name, v);
            return Ok(());
        }
        let raw = self.resolve_slot(name, slot);
        if matches!(self.cell_at(raw), Cell::Array(_)) {
            return Err(Ctl::Err(format!("fatal: attempt to use array `{}' in a scalar context", name)));
        }
        if (raw & LOCAL_BIT) != 0 {
            self.frames.last_mut().unwrap().cells[(raw & !LOCAL_BIT) as usize] = Cell::Scalar(v);
            return Ok(());
        }
        let i = raw as usize;
        self.csv_warning(i);
        if i == self.sp.ofs && !self.record_valid {
            self.rebuild_record();
        }
        if i == self.sp.rs {
            self.span_fs = None;
        }
        if i == self.sp.fs || i == self.sp.fpat || i == self.sp.fieldwidths {
            // Mutating FS/FPAT/FIELDWIDTHS mid-record only affects subsequent records (gawk).
            if !self.fields_valid && !self.fields.is_empty() {
                self.split_fields();
            }
            self.field_mode = if i == self.sp.fs { 0 } else if i == self.sp.fpat { 1 } else { 2 };
            self.span_fs = None;
        }
        self.globals.vals[i] = Cell::Scalar(v);
        Ok(())
    }

    #[inline]
    fn get_array_at(&mut self, name: &str, slot: &Slot) -> EResult<Arr> {
        let raw = self.resolve_slot(name, slot);
        let c = self.cell_at_mut(raw);
        match c {
            Cell::Array(a) => Ok(a.clone()),
            Cell::Untyped => {
                let a: Arr = Rc::new(RefCell::new(OrdMap::default()));
                *c = Cell::Array(a.clone());
                Ok(a)
            }
            Cell::Scalar(_) => Err(Ctl::Err(format!("fatal: attempt to use scalar `{}' as an array", name))),
        }
    }

    /// a special variable's string value by its fixed slot (FS, RS, OFS, ORS per record)
    fn sget_slot(&self, i: usize) -> Rc<String> {
        match &self.globals.vals[i] {
            Cell::Scalar(Val::Str(s)) | Cell::Scalar(Val::StrNum(s, _)) => s.clone(),
            Cell::Untyped | Cell::Scalar(Val::Uninit) | Cell::Array(_) => Rc::new(String::new()),
            Cell::Scalar(v) => {
                let cf = self.convfmt();
                Rc::new(str_of(v, &cf))
            }
        }
    }

    /// CONVFMT, shared (no copy per use)
    fn convfmt(&self) -> Rc<String> {
        self.fmt_slot(self.sp.convfmt)
    }

    fn ofmt(&self) -> Rc<String> {
        self.fmt_slot(self.sp.ofmt)
    }

    fn fmt_slot(&self, i: usize) -> Rc<String> {
        match self.globals.vals.get(i) {
            Some(Cell::Scalar(Val::Str(s))) | Some(Cell::Scalar(Val::StrNum(s, _))) => s.clone(),
            Some(Cell::Scalar(v)) => Rc::new(str_of(v, "%.6g")),
            _ => Rc::new("%.6g".to_string()),
        }
    }

    fn set_var(&mut self, name: &str, v: Val) {
        if self.csv && matches!(name, "FS" | "RS" | "FPAT" | "FIELDWIDTHS") {
            self.io.errf(format_args!("awk: warning: assignment to {name} has no effect when using --csv\n"));
        }
        if name == "NF" {
            self.split_fields();
            let raw = num_of(&v);
            let n = if raw.is_finite() && raw > 0.0 {
                (raw as usize).min(1_000_000)
            } else {
                0
            };
            self.fields.resize(n + 1, String::new());
            self.nf = n;
            self.rebuild_record();
            return;
        }
        if let Some(f) = self.frames.last_mut() {
            if let Some(c) = f.get_mut(name) {
                *c = Cell::Scalar(v);
                return;
            }
        }
        if name == "OFS" && !self.record_valid {
            self.rebuild_record();
        }
        if name == "RS" {
            self.span_fs = None;
        }
        if matches!(name, "FS" | "FPAT" | "FIELDWIDTHS") {
            if !self.fields_valid && !self.fields.is_empty() {
                self.split_fields();
            }
            self.field_mode = match name {
                "FS" => 0,
                "FPAT" => 1,
                _ => 2,
            };
            self.span_fs = None;
        }
        if let Some(c) = self.globals.get_mut(name) {
            *c = Cell::Scalar(v);
            return;
        }
        self.globals.insert(name.to_string(), Cell::Scalar(v));
    }

    fn get_array(&mut self, name: &str) -> EResult<Arr> {
        if let Some(f) = self.frames.last_mut() {
            if let Some(c) = f.get_mut(name) {
                return match c {
                    Cell::Array(a) => Ok(a.clone()),
                    Cell::Untyped => {
                        let a: Arr = Rc::new(RefCell::new(OrdMap::default()));
                        *c = Cell::Array(a.clone());
                        Ok(a)
                    }
                    Cell::Scalar(_) => Err(Ctl::Err(format!("fatal: attempt to use scalar `{}' as an array", name))),
                };
            }
        }
        match self.globals.get(name) {
            Some(Cell::Array(a)) => Ok(a.clone()),
            None | Some(Cell::Untyped) => {
                let a: Arr = Rc::new(RefCell::new(OrdMap::default()));
                self.globals.insert(name.to_string(), Cell::Array(a.clone()));
                Ok(a)
            }
            Some(Cell::Scalar(_)) => Err(Ctl::Err(format!("fatal: attempt to use scalar `{}' as an array", name))),
        }
    }

    #[inline]
    fn icase(&self) -> bool {
        match self.globals.vals.get(self.sp.ignorecase) {
            Some(Cell::Scalar(v)) => truthy(v),
            _ => false,
        }
    }

    fn regex(&mut self, src: &str) -> Result<Rc<AwkRegex>, Ctl> {
        let ic = self.icase();
        if let Some(r) = self.dyn_re.get(src, ic) {
            return Ok(r);
        }
        let r = Rc::new(compile_awk_re(src, ic).map_err(Ctl::Err)?);
        self.dyn_re.insert(src, ic, r.clone());
        Ok(r)
    }

    fn eval_match(&mut self, neg: bool, a: &Expr, b: &Expr) -> EResult<bool> {
        if let Expr::Ere(i) = b {
            let pat_s = self.prog.regexes[*i].as_str();
            let ic = self.icase();
            if let Some(sr) = crate::applets::grep::parse_simple_re(pat_s) {
                let m = self.with_expr_str(a, |hay| sr.is_match(hay, ic))?;
                if let Some(hit) = m {
                    return Ok(hit != neg);
                }
            }
            let re = self.reg_at(*i)?;
            let matched = self.with_expr_str(a, |hay| re.is_match(hay))?;
            return Ok(matched != neg);
        }
        let x = self.eval(a)?;
        let htmp;
        let hay = match &x {
            Val::Uninit => "",
            Val::Str(s) | Val::StrNum(s, _) => s.as_str(),
            Val::Num(n) => {
                let cf = self.convfmt();
                htmp = fmt_num(*n, &cf);
                htmp.as_str()
            }
        };
        let bv = self.eval(b)?;
        let ptmp;
        let pat = match &bv {
            Val::Uninit => "",
            Val::Str(s) | Val::StrNum(s, _) => s.as_str(),
            Val::Num(n) => {
                let cf = self.convfmt();
                ptmp = fmt_num(*n, &cf);
                ptmp.as_str()
            }
        };
        let ic = self.icase();
        let matched = if let Some(sr) = crate::applets::grep::parse_simple_re(pat) {
            if let Some(m) = sr.is_match(hay, ic) {
                m
            } else {
                self.regex(pat)?.is_match(hay)
            }
        } else {
            self.regex(pat)?.is_match(hay)
        };
        Ok(matched != neg)
    }

    #[inline]
    fn ere_matches_record(&mut self, i: usize) -> EResult<bool> {
        self.ensure_record();
        let pat_s = self.prog.regexes[i].as_str();
        let ic = self.icase();
        if let Some(sr) = crate::applets::grep::parse_simple_re(pat_s) {
            if let Some(hit) = sr.is_match(&self.fields[0], ic) {
                return Ok(hit);
            }
        }
        let r = self.reg_at(i)?;
        Ok(r.is_match(&self.fields[0]))
    }

    fn reg_at(&mut self, i: usize) -> EResult<Rc<AwkRegex>> {
        if !self.icase() {
            return Ok(self.regs[i].clone());
        }
        let src = self.prog.regexes[i].as_str();
        self.regex(src)
    }

    fn re_of(&mut self, e: &Expr) -> EResult<Rc<AwkRegex>> {
        if let Expr::Ere(i) = e {
            return self.reg_at(*i);
        }
        let v = self.eval(e)?;
        let cf = self.convfmt();
        let s = str_of(&v, &cf);
        self.regex(&s)
    }

    // ---------------------------------------------------------------- fields

    /// Read next main-loop record straight into `self.fields[0]` with zero per-record
    /// heap allocations for single-byte `RS` (the 99.9% case).
    fn read_main_into_record(&mut self) -> EResult<bool> {
        if self.csv {
            let Some(rec) = self.read_main_record()? else { return Ok(false); };
            self.set_record(rec);
            return Ok(true);
        }
        loop {
            if self.cur.is_none() {
                if !self.open_next_file()? {
                    return Ok(false);
                }
            }
            let rs_fast = match &self.globals.vals[self.sp.rs] {
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.len() == 1 => Some(Some(s.as_bytes()[0])),
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.is_empty() => Some(None),
                _ => None,
            };
            if let Some(rs_mode) = rs_fast {
                let has_pending = {
                    let inp = self.cur.as_ref().unwrap();
                    inp.pos < inp.pending.len()
                };
                if !has_pending {
                    match rs_mode {
                        Some(d) => {
                            let rd = &mut self.cur.as_mut().unwrap().rd;
                            let fast = match rd.fill_buf() {
                                Ok([]) => {
                                    self.cur = None;
                                    continue;
                                }
                                Ok(avail) => {
                                    if let Some(rel) = memchr::memchr(d, avail) {
                                        Self::put_rec_bytes(&mut self.fields, &avail[..rel]);
                                        rd.consume(rel + 1);
                                        Some(true)
                                    } else {
                                        None
                                    }
                                }
                                Err(_) => {
                                    self.cur = None;
                                    continue;
                                }
                            };
                            let got_delim = match fast {
                                Some(gd) => gd,
                                None => {
                                    self.rec_buf.clear();
                                    let rd = &mut self.cur.as_mut().unwrap().rd;
                                    match rd.read_until(d, &mut self.rec_buf) {
                                        Ok(0) | Err(_) => {
                                            self.cur = None;
                                            continue;
                                        }
                                        Ok(_) => {}
                                    }
                                    let gd = self.rec_buf.last() == Some(&d);
                                    if gd {
                                        self.rec_buf.pop();
                                    }
                                    Self::put_rec_bytes(&mut self.fields, &self.rec_buf);
                                    gd
                                }
                            };
                            let rt_matches = match &self.globals.vals[self.sp.rt] {
                                Cell::Scalar(Val::Str(r)) => {
                                    if got_delim {
                                        r.as_bytes() == [d]
                                    } else {
                                        r.is_empty()
                                    }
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
                            self.invalidate_fields();
                            self.record_valid = true;
                            return Ok(true);
                        }
                        None => {
                            let rd = &mut self.cur.as_mut().unwrap().rd;
                            match read_para_into_buf(rd, &mut self.rec_buf) {
                                Some(nls) => {
                                    Self::put_rec_bytes(&mut self.fields, &self.rec_buf);
                                    self.set_rt_newlines(nls);
                                    self.invalidate_fields();
                                    self.record_valid = true;
                                    return Ok(true);
                                }
                                None => {
                                    self.cur = None;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            let Some(rec) = self.read_main_record()? else {
                return Ok(false);
            };
            self.set_record(rec);
            return Ok(true);
        }
    }

    fn read_main_record(&mut self) -> EResult<Option<String>> {
        loop {
            if self.cur.is_none() {
                if !self.open_next_file()? {
                    return Ok(None);
                }
            }
            let rs = self.sget_slot(self.sp.rs);
            let rs_re = if rs.len() > 1 {
                let ic = self.icase();
                self.get_cached_rs(&rs, ic)
            } else {
                None
            };
            let inp = self.cur.as_mut().unwrap();
            match if self.csv { csv_record(inp)? } else { read_record_stream(inp, &rs, rs_re.as_deref()) } {
                Some((r, rt)) => {
                    self.globals.vals[self.sp.rt] = Cell::Scalar(val_str(rt));
                    return Ok(Some(r));
                }
                None => {
                    self.cur = None;
                }
            }
        }
    }

    fn run_endfile(&mut self) -> EResult<()> {
        let prog = self.prog;
        for b in &prog.endfile {
            match self.exec(b) {
                Ok(()) | Err(Ctl::Next) | Err(Ctl::NextFile) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Open the next input operand from live `ARGV[1..ARGC]` (handling `ARGV[i]=""`, `delete ARGV[i]`,
    /// dynamic `ARGC` updates, `var=value`, `BEGINFILE`, and `ENDFILE`).
    fn open_next_file(&mut self) -> EResult<bool> {
        if self.file_active {
            self.file_active = false;
            self.run_endfile()?;
        }
        let prog = self.prog;
        loop {
            let argc = num_of(&self.get_var("ARGC"));
            let argc = if argc.is_finite() && argc > 0.0 { (argc as usize).min(1_000_000) } else { 0 };
            let (fname, opened, mem_in, err_text, cur_argind) = if self.argv_idx >= argc {
                if !self.any_file_opened && !self.stdin_fallback_done {
                    // no non-empty file operands were opened: read stdin once, advancing argv_idx
                    // like gawk so runtime ARGV[k]/ARGC additions after stdin EOF are still visited.
                    self.stdin_fallback_done = true;
                    self.argv_idx += 1;
                    if let Some(mb) = self.mem_stdin.take() {
                        ("-".to_string(), None, Some(mb), None, None)
                    } else {
                        let opened = self.io.fds[0].as_ref().and_then(|f| f.try_clone().ok());
                        if opened.is_none() {
                            return Ok(false);
                        }
                        ("-".to_string(), opened, None, None, None)
                    }
                } else {
                    return Ok(false);
                }
            } else {
                let idx = self.argv_idx;
                self.argv_idx += 1;
                let cf = self.convfmt();
                let key = num_key_rc(idx);
                let f_opt: Option<String> = match self.globals.get("ARGV") {
                    Some(Cell::Array(arr)) => arr.borrow().get_val(&key).map(|v| str_of(&v, &cf)),
                    _ => None,
                };
                let Some(f) = f_opt else { continue; };
                if f.is_empty() {
                    continue;
                }
                if is_assign_operand(&f) {
                    let (k, v) = f.split_once('=').unwrap();
                    let v = unescape(v);
                    self.set_var(k, strnum(&v));
                    continue;
                }
                self.any_file_opened = true;
                if f == "-" || awk_dev_fd(&f) == Some(0) {
                    if let Some(mb) = self.mem_stdin.take() {
                        (f, None, Some(mb), None, Some(idx))
                    } else {
                        let opened = self.io.fds[0].as_ref().and_then(|fd| fd.try_clone().ok());
                        if opened.is_none() {
                            continue;
                        }
                        (f, opened, None, None, Some(idx))
                    }
                } else if let Some(fd_num) = awk_dev_fd(&f) {
                    if let Some(fd) = self.io.get_fd(fd_num) {
                        match fd.try_clone() {
                            Ok(h) => (f, Some(h), None, None, Some(idx)),
                            Err(e) => (f, None, None, Some(crate::shell::io_err_text(&e)), Some(idx)),
                        }
                    } else if cfg!(windows) || fd_num <= 2 {
                        (f, None, None, Some("Bad file descriptor".to_string()), Some(idx))
                    } else {
                        match std::fs::File::open(crate::path::resolve(&self.cwd, &f)) {
                            Ok(h) => (f, Some(h), None, None, Some(idx)),
                            Err(e) => (f, None, None, Some(crate::shell::io_err_text(&e)), Some(idx)),
                        }
                    }
                } else {
                    match std::fs::File::open(crate::path::resolve(&self.cwd, &f)) {
                        Ok(h) => (f, Some(h), None, None, Some(idx)),
                        Err(e) => (f, None, None, Some(crate::shell::io_err_text(&e)), Some(idx)),
                    }
                }
            };
            self.globals.insert("FNR".into(), Cell::Scalar(Val::Num(0.0)));
            self.globals.insert("FILENAME".into(), Cell::Scalar(val_str_ref(&fname)));
            if let Some(ai) = cur_argind {
                self.globals.insert("ARGIND".into(), Cell::Scalar(Val::Num(ai as f64)));
            }
            self.globals.insert(
                "ERRNO".into(),
                Cell::Scalar(val_str_ref(err_text.as_deref().unwrap_or(""))),
            );
            if !prog.beginfile.is_empty() {
                let mut skip = false;
                for b in &prog.beginfile {
                    match self.exec(b) {
                        Ok(()) => {}
                        Err(Ctl::NextFile) => {
                            skip = true;
                            break;
                        }
                        Err(Ctl::Exit(c)) => return Err(Ctl::Exit(c)),
                        Err(Ctl::Err(e)) => return Err(Ctl::Err(e)),
                        Err(_) => {}
                    }
                }
                if skip {
                    if err_text.is_none() {
                        self.run_endfile()?;
                    }
                    continue;
                }
            }
            if let Some(mb) = mem_in {
                self.cur = Some(AwkInput::from_bytes(mb));
                self.file_active = true;
                return Ok(true);
            }
            if let Some(h) = opened {
                let lf = cfg!(windows) && self.sget_slot(self.sp.rs).as_str() == "\n";
                self.cur = Some(AwkInput::open(h, 256 * 1024, lf));
                self.file_active = true;
                return Ok(true);
            }
            if let Some(et) = err_text {
                return Err(Ctl::Err(format!("fatal: cannot open file `{}' for reading: {}", fname, et)));
            }
        }
    }

    #[inline(never)]
    fn try_fast_sub_print(&mut self) -> Option<i32> {
        let prog = self.prog;
        if !prog.end.is_empty()
            || !prog.beginfile.is_empty()
            || !prog.endfile.is_empty()
            || prog.rules.len() != 1
        {
            return None;
        }
        let (Pattern::All, Some(Stmt::Block(stmts))) = &prog.rules[0] else {
            return None;
        };
        if self.sget_slot(self.sp.rs).as_str() != "\n"
            || self.sget_slot(self.sp.ors).as_str() != "\n"
            || self.icase()
        {
            return None;
        }
        enum FastSubPlan {
            Lit {
                lit: Vec<u8>,
                repl: Vec<u8>,
                global: bool,
            },
            AsciiClassPlus {
                lut: [bool; 256],
                repl: Vec<u8>,
                global: bool,
            },
            Case {
                upper: bool,
            },
        }
        let plan = if stmts.len() == 1 {
            let Stmt::Print(pargs, None) = &stmts[0] else {
                return None;
            };
            if pargs.len() != 1 {
                return None;
            }
            let Expr::Builtin(cname, cargs) = &pargs[0] else {
                return None;
            };
            let upper = match cname.as_str() {
                "tolower" => false,
                "toupper" => true,
                _ => return None,
            };
            if cargs.len() != 1
                || !matches!(&cargs[0], Expr::Field(fe) if matches!(**fe, Expr::Num(k) if k == 0.0))
            {
                return None;
            }
            Some(FastSubPlan::Case { upper })
        } else if stmts.len() == 2 {
            let Stmt::Expr(Expr::Builtin(bname, args)) = &stmts[0] else {
                return None;
            };
            let global = match bname.as_str() {
                "gsub" => true,
                "sub" => false,
                _ => return None,
            };
            match args.len() {
                2 => {}
                3 => match &args[2] {
                    Expr::Field(fe) if matches!(**fe, Expr::Num(k) if k == 0.0) => {}
                    _ => return None,
                },
                _ => return None,
            }
            let Stmt::Print(pargs, None) = &stmts[1] else {
                return None;
            };
            if !(pargs.is_empty()
                || (pargs.len() == 1 && matches!(&pargs[0], Expr::Field(fe) if matches!(**fe, Expr::Num(k) if k == 0.0))))
            {
                return None;
            }
            let Expr::Str(repl_s) = &args[1] else {
                return None;
            };
            let pat_str: &str = match &args[0] {
                Expr::Ere(idx) => prog.regexes[*idx].as_str(),
                Expr::Str(s) => s.as_str(),
                _ => return None,
            };
            if let Some(crate::applets::grep::SimpleRe::Contains(lit)) =
                crate::applets::grep::parse_simple_re(pat_str)
            {
                if !lit.is_empty() && lit.is_ascii() && !lit.as_bytes().contains(&b'\n') {
                    let mut exp = String::with_capacity(repl_s.len());
                    if repl_s.as_bytes().iter().any(|&b| b == b'&' || b == b'\\') {
                        push_awk_repl(&mut exp, repl_s, lit);
                    } else {
                        exp.push_str(repl_s);
                    }
                    Some(FastSubPlan::Lit {
                        lit: lit.as_bytes().to_vec(),
                        repl: exp.into_bytes(),
                        global,
                    })
                } else {
                    None
                }
            } else if !repl_s.as_bytes().iter().any(|&b| b == b'&' || b == b'\\') {
                let re = match &args[0] {
                    Expr::Ere(idx) => self.reg_at(*idx).ok()?,
                    Expr::Str(s) => self.regex(s).ok()?,
                    _ => return None,
                };
                match &re.ascii_class_plus {
                    Some((lut, false)) if !lut[b'\n' as usize] => Some(FastSubPlan::AsciiClassPlus {
                        lut: **lut,
                        repl: repl_s.as_bytes().to_vec(),
                        global,
                    }),
                    _ => None,
                }
            } else {
                None
            }
        } else {
            None
        }?;

        let finder_owned = match &plan {
            FastSubPlan::Lit { lit, .. } => Some(memchr::memmem::Finder::new(lit).into_owned()),
            FastSubPlan::AsciiClassPlus { .. } | FastSubPlan::Case { .. } => None,
        };
        let mut out_buf: Vec<u8> = Vec::with_capacity(256 * 1024);

        let transform_block = |block: &[u8], out_buf: &mut Vec<u8>| match &plan {
            FastSubPlan::Case { upper } => {
                if block.is_ascii() {
                    let old_len = out_buf.len();
                    out_buf.extend_from_slice(block);
                    if *upper {
                        out_buf[old_len..].make_ascii_uppercase();
                    } else {
                        out_buf[old_len..].make_ascii_lowercase();
                    }
                } else if let Ok(s) = std::str::from_utf8(block) {
                    if *upper {
                        out_buf.extend_from_slice(s.to_uppercase().as_bytes());
                    } else {
                        out_buf.extend_from_slice(s.to_lowercase().as_bytes());
                    }
                } else {
                    let old_len = out_buf.len();
                    out_buf.extend_from_slice(block);
                    if *upper {
                        out_buf[old_len..].make_ascii_uppercase();
                    } else {
                        out_buf[old_len..].make_ascii_lowercase();
                    }
                }
            }
            FastSubPlan::Lit { lit, repl, global: true } => {
                let finder = finder_owned.as_ref().unwrap();
                let mut last = 0usize;
                for pos in finder.find_iter(block) {
                    out_buf.extend_from_slice(&block[last..pos]);
                    out_buf.extend_from_slice(repl);
                    last = pos + lit.len();
                }
                out_buf.extend_from_slice(&block[last..]);
            }
            FastSubPlan::Lit { lit, repl, global: false } => {
                let finder = finder_owned.as_ref().unwrap();
                let mut pos = 0usize;
                for nl in memchr::memchr_iter(b'\n', block) {
                    let line = &block[pos..nl];
                    if let Some(m) = finder.find(line) {
                        out_buf.extend_from_slice(&line[..m]);
                        out_buf.extend_from_slice(repl);
                        out_buf.extend_from_slice(&line[m + lit.len()..]);
                    } else {
                        out_buf.extend_from_slice(line);
                    }
                    out_buf.push(b'\n');
                    pos = nl + 1;
                }
                if pos < block.len() {
                    let line = &block[pos..];
                    if let Some(m) = finder.find(line) {
                        out_buf.extend_from_slice(&line[..m]);
                        out_buf.extend_from_slice(repl);
                        out_buf.extend_from_slice(&line[m + lit.len()..]);
                    } else {
                        out_buf.extend_from_slice(line);
                    }
                }
            }
            FastSubPlan::AsciiClassPlus { lut, repl, global: true } => {
                let mut i = 0usize;
                let mut last = 0usize;
                let len = block.len();
                while i < len {
                    if lut[block[i] as usize] {
                        out_buf.extend_from_slice(&block[last..i]);
                        out_buf.extend_from_slice(repl);
                        i += 1;
                        while i < len && lut[block[i] as usize] {
                            i += 1;
                        }
                        last = i;
                    } else {
                        i += 1;
                    }
                }
                out_buf.extend_from_slice(&block[last..]);
            }
            FastSubPlan::AsciiClassPlus { lut, repl, global: false } => {
                let mut pos = 0usize;
                for nl in memchr::memchr_iter(b'\n', block) {
                    let line = &block[pos..nl];
                    let mut i = 0usize;
                    while i < line.len() && !lut[line[i] as usize] {
                        i += 1;
                    }
                    if i < line.len() {
                        out_buf.extend_from_slice(&line[..i]);
                        out_buf.extend_from_slice(repl);
                        i += 1;
                        while i < line.len() && lut[line[i] as usize] {
                            i += 1;
                        }
                        out_buf.extend_from_slice(&line[i..]);
                    } else {
                        out_buf.extend_from_slice(line);
                    }
                    out_buf.push(b'\n');
                    pos = nl + 1;
                }
                if pos < block.len() {
                    let line = &block[pos..];
                    let mut i = 0usize;
                    while i < line.len() && !lut[line[i] as usize] {
                        i += 1;
                    }
                    if i < line.len() {
                        out_buf.extend_from_slice(&line[..i]);
                        out_buf.extend_from_slice(repl);
                        i += 1;
                        while i < line.len() && lut[line[i] as usize] {
                            i += 1;
                        }
                        out_buf.extend_from_slice(&line[i..]);
                    } else {
                        out_buf.extend_from_slice(line);
                    }
                }
            }
        };

        loop {
            if self.cur.is_none() {
                match self.open_next_file() {
                    Ok(true) => {}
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
                // An interleaved ARGV assignment may have changed RS/ORS/IGNORECASE:
                // flush what we have and seamlessly hand `self.cur` to the general loop.
                if self.sget_slot(self.sp.rs).as_str() != "\n"
                    || self.sget_slot(self.sp.ors).as_str() != "\n"
                    || self.icase()
                {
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
                                let end = last_nl + 1;
                                transform_block(&avail[..end], &mut out_buf);
                                Some(end)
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
                        transform_block(line, &mut out_buf);
                        out_buf.push(b'\n');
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

    fn run(&mut self) -> i32 {
        let prog = self.prog;
        let mut code = 0;
        let mut exited = false;
        for b in &prog.begin {
            match self.exec(b) {
                Ok(()) => {}
                Err(Ctl::Exit(c)) => {
                    code = c;
                    exited = true;
                    break;
                }
                Err(Ctl::Err(e)) => {
                    self.err(&e);
                    return 2;
                }
                Err(_) => {}
            }
        }
        if !exited && !self.csv {
            if let Some(fc) = self.try_fast_sub_print() {
                return fc;
            }
            if let Some(fc) = self.try_fast_field_emit() {
                return fc;
            }
            if let Some(fc) = self.try_fast_dedup() {
                return fc;
            }
            if let Some(fc) = self.try_fast_hash_join() {
                return fc;
            }
        }
        let mut fast_agg_done = false;
        if !exited && !self.csv {
            match self.try_fast_scalar_agg() {
                Ok(true) => fast_agg_done = true,
                Ok(false) => {}
                Err(rc) => return rc,
            }
        }
        if !exited && !self.csv && !fast_agg_done {
            match self.try_fast_group_agg() {
                Ok(true) => fast_agg_done = true,
                Ok(false) => {}
                Err(rc) => return rc,
            }
        }
        if !exited && !fast_agg_done && (!prog.rules.is_empty() || !prog.end.is_empty() || !prog.beginfile.is_empty() || !prog.endfile.is_empty()) {
            let chunk_filter: Option<(memchr::memmem::Finder<'_>, &[u8], u8)> = if !self.csv && prog.rules.len() == 1
                && prog.beginfile.is_empty()
                && prog.endfile.is_empty()
                && !stmts_use_record(&prog.end)
            {
                let pat_str: Option<&str> = match &prog.rules[0].0 {
                    Pattern::Expr(Expr::Ere(idx)) => Some(prog.regexes[*idx].as_str()),
                    Pattern::Expr(Expr::Match(false, lhs, rhs))
                        if matches!(&**lhs, Expr::Field(fe) if matches!(&**fe, Expr::Num(k) if *k == 0.0)) =>
                    {
                        match &**rhs {
                            Expr::Ere(idx) => Some(prog.regexes[*idx].as_str()),
                            Expr::Str(s) => Some(s.as_str()),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                pat_str.and_then(|ps| {
                    use crate::applets::grep::SimpleRe;
                    let (lit, mode) = match crate::applets::grep::parse_simple_re(ps)? {
                        SimpleRe::Contains(l) => (l, 0u8),
                        SimpleRe::Prefix(l) => (l, 1u8),
                        SimpleRe::Suffix(l) => (l, 2u8),
                        SimpleRe::Exact(l) => (l, 3u8),
                    };
                    if lit.is_empty() || lit.contains('\n') || crate::shell::has_raw_tunnel(lit) {
                        return None;
                    }
                    let nb = lit.as_bytes();
                    Some((memchr::memmem::Finder::new(nb), nb, mode))
                })
            } else {
                None
            };
            'records: loop {
                let prefiltered = if let Some((ref finder, needle, mode)) = chunk_filter {
                    match self.read_main_into_record_filtered(finder, needle, mode) {
                        Ok(Some(hit)) => hit,
                        Ok(None) => break 'records,
                        Err(Ctl::Exit(c)) => {
                            code = c;
                            exited = true;
                            break 'records;
                        }
                        Err(Ctl::Err(e)) => {
                            self.err(&e);
                            let _ = self.flush_out_buf();
                            return 2;
                        }
                        Err(_) => break 'records,
                    }
                } else {
                    match self.read_main_into_record() {
                        Ok(true) => false,
                        Ok(false) => break 'records,
                        Err(Ctl::Exit(c)) => {
                            code = c;
                            exited = true;
                            break 'records;
                        }
                        Err(Ctl::Err(e)) => {
                            self.err(&e);
                            let _ = self.flush_out_buf();
                            return 2;
                        }
                        Err(_) => break 'records,
                    }
                };
                self.bump_nr();
                for (ri, (pat, act)) in prog.rules.iter().enumerate() {
                    let fire = if prefiltered && ri == 0 {
                        Ok(true)
                    } else {
                        match pat {
                            Pattern::All => Ok(true),
                            Pattern::Expr(e) => self.eval_cond(e),
                            Pattern::Range(a, b) => {
                                if self.range_on[ri] {
                                    match self.eval_cond(b) {
                                        Ok(hit) => {
                                            if hit {
                                                self.range_on[ri] = false;
                                            }
                                            Ok(true)
                                        }
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    match self.eval_cond(a) {
                                        Ok(true) => match self.eval_cond(b) {
                                            Ok(hit) => {
                                                self.range_on[ri] = !hit;
                                                Ok(true)
                                            }
                                            Err(e) => Err(e),
                                        },
                                        Ok(false) => Ok(false),
                                        Err(e) => Err(e),
                                    }
                                }
                            }
                        }
                    };
                    let r = match fire {
                        Ok(true) => match act {
                            Some(a) => self.exec(a),
                            None => {
                                self.ensure_record();
                                let ors = self.sget_slot(self.sp.ors);
                                if let Some(w) = self.out.as_mut() {
                                    if write_awk_str(w, &self.fields[0]).is_err() || write_awk_str(w, &ors).is_err() {
                                        self.broken = true;
                                        Err(Ctl::Exit(141))
                                    } else {
                                        Ok(())
                                    }
                                } else {
                                    Ok(())
                                }
                            }
                        },
                        Ok(false) => Ok(()),
                        Err(e) => Err(e),
                    };
                    match r {
                        Ok(()) => {}
                        Err(Ctl::Next) => continue 'records,
                        Err(Ctl::NextFile) => {
                            self.cur = None;
                            continue 'records;
                        }
                        Err(Ctl::Exit(c)) => {
                            code = c;
                            exited = true;
                            break 'records;
                        }
                        Err(Ctl::Err(e)) => {
                            self.err(&e);
                            let _ = self.flush_out_buf();
                            return 2;
                        }
                        Err(_) => {}
                    }
                }
            }
        }
        if code == 0 && self.open_err {
            code = 2;
        }
        if !(exited && self.broken) {
            self.exiting = Some(code);
            for b in &prog.end {
                match self.exec(b) {
                    Ok(()) => {}
                    Err(Ctl::Exit(c)) => {
                        code = c;
                        break;
                    }
                    Err(Ctl::Err(e)) => {
                        self.err(&e);
                        code = 2;
                        break;
                    }
                    Err(_) => {}
                }
            }
        }
        if self.flush_out_buf().is_err() && code == 0 {
            code = 141;
        }
        for (_, o) in self.outs.drain(..) {
            match o {
                OutStream::File(mut f) => {
                    let _ = f.flush();
                }
                OutStream::Cmd(mut c, writer) => {
                    drop(writer);
                    let pid = c.id();
                    let _ = c.wait();
                    crate::proc::unregister(pid);
                }
            }
        }
        for (_, i) in self.ins.drain(..) {
            if let InStream::Cmd(mut c, rd) = i {
                drop(rd);
                let pid = c.id();
                let _ = c.wait();
                crate::proc::unregister(pid);
            }
        }
        if code == 0 {
            if let Some(e) = self.exiting {
                if e == 2 {
                    return 2;
                }
            }
        }
        code
    }
}

fn stmts_use_record(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_uses_record)
}

fn stmt_uses_record(s: &Stmt) -> bool {
    match s {
        Stmt::Expr(e) => expr_uses_record(e),
        Stmt::Print(args, dest) => {
            args.is_empty()
                || args.iter().any(expr_uses_record)
                || dest.as_ref().is_some_and(|(_, e)| expr_uses_record(e))
        }
        Stmt::Printf(args, dest) => {
            args.iter().any(expr_uses_record)
                || dest.as_ref().is_some_and(|(_, e)| expr_uses_record(e))
        }
        Stmt::If(c, a, b) => {
            expr_uses_record(c)
                || stmt_uses_record(a)
                || b.as_deref().is_some_and(stmt_uses_record)
        }
        Stmt::While(c, b) | Stmt::Do(b, c) => expr_uses_record(c) || stmt_uses_record(b),
        Stmt::For(i, c, p, b) => {
            i.as_deref().is_some_and(stmt_uses_record)
                || c.as_ref().is_some_and(expr_uses_record)
                || p.as_deref().is_some_and(stmt_uses_record)
                || stmt_uses_record(b)
        }
        Stmt::ForIn(_, _, b) => stmt_uses_record(b),
        Stmt::Switch(e, cases) => {
            expr_uses_record(e)
                || cases.iter().any(|(_, body)| stmts_use_record(body))
        }
        Stmt::Block(v) => stmts_use_record(v),
        Stmt::Exit(e) | Stmt::Return(e) => e.as_ref().is_some_and(expr_uses_record),
        Stmt::Delete(_, idx) => idx.as_ref().is_some_and(|v| v.iter().any(expr_uses_record)),
        Stmt::Next | Stmt::NextFile | Stmt::Break | Stmt::Continue => false,
    }
}

fn expr_uses_record(e: &Expr) -> bool {
    match e {
        Expr::Num(_) | Expr::Str(_) => false,
        Expr::Ere(_) | Expr::Field(_) | Expr::Call(..) | Expr::IndirectCall(..) | Expr::Getline(..) => true,
        Expr::Var(n, _) => matches!(n.as_str(), "NF" | "RT" | "RSTART" | "RLENGTH"),
        Expr::Index(_, idx, _) | Expr::In(idx, _) => idx.iter().any(expr_uses_record),
        Expr::Assign(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b)
        | Expr::Bin(_, a, b)
        | Expr::Cmp(_, a, b)
        | Expr::Concat(a, b)
        | Expr::Match(_, a, b) => expr_uses_record(a) || expr_uses_record(b),
        Expr::Cond(c, a, b) => expr_uses_record(c) || expr_uses_record(a) || expr_uses_record(b),
        Expr::Not(a) | Expr::Neg(a) | Expr::Plus(a) | Expr::Incr(_, _, a) | Expr::Group(a) => expr_uses_record(a),
        Expr::Builtin(name, args) => {
            if (name == "length" && args.is_empty())
                || ((name == "sub" || name == "gsub") && args.len() < 3)
                || (name == "gensub" && args.len() < 4)
            {
                return true;
            }
            args.iter().any(expr_uses_record)
        }
    }
}

enum FastFieldRe<'a> {
    Exact(&'a [u8]),
    Prefix(&'a [u8]),
    Suffix(&'a [u8]),
    Contains(memchr::memmem::Finder<'static>),
    BytesRe(regex::bytes::Regex),
}

impl<'a> FastFieldRe<'a> {
    fn compile(pat_str: &'a str) -> Option<Self> {
        if pat_str.is_ascii() && !pat_str.contains('\n') && !pat_str.contains('\r') {
            if let Some(sr) = crate::applets::grep::parse_simple_re(pat_str) {
                use crate::applets::grep::SimpleRe;
                return Some(match sr {
                    SimpleRe::Exact(lit) => FastFieldRe::Exact(lit.as_bytes()),
                    SimpleRe::Prefix(lit) => FastFieldRe::Prefix(lit.as_bytes()),
                    SimpleRe::Suffix(lit) => FastFieldRe::Suffix(lit.as_bytes()),
                    SimpleRe::Contains(lit) => {
                        FastFieldRe::Contains(memchr::memmem::Finder::new(lit.as_bytes()).into_owned())
                    }
                });
            }
        }
        let conv = awk_ere_to_rust(pat_str);
        if crate::shell::has_raw_tunnel(&conv) || conv.contains("(?") {
            return None;
        }
        let bre = regex::bytes::RegexBuilder::new(&conv)
            .unicode(true)
            .build()
            .ok()?;
        Some(FastFieldRe::BytesRe(bre))
    }

    #[inline(always)]
    fn is_match(&self, fb: &[u8]) -> bool {
        match self {
            FastFieldRe::Exact(lit) => fb == *lit,
            FastFieldRe::Prefix(lit) => fb.starts_with(lit),
            FastFieldRe::Suffix(lit) => fb.ends_with(lit),
            FastFieldRe::Contains(finder) => finder.find(fb).is_some(),
            FastFieldRe::BytesRe(bre) => {
                if fb.is_ascii() {
                    bre.is_match(fb)
                } else if let Ok(s) = std::str::from_utf8(fb) {
                    if !crate::shell::has_raw_tunnel(s) {
                        bre.is_match(fb)
                    } else {
                        let enc = bytes_to_awk_str(fb);
                        bre.is_match(enc.as_bytes())
                    }
                } else {
                    let enc = bytes_to_awk_str(fb);
                    bre.is_match(enc.as_bytes())
                }
            }
        }
    }
}

#[inline]
fn unwrap_grp(mut e: &Expr) -> &Expr {
    while let Expr::Group(inner) = e {
        e = inner;
    }
    e
}

#[inline]
fn parse_num_lit(e: &Expr) -> Option<f64> {
    match unwrap_grp(e) {
        Expr::Num(y) => Some(*y),
        Expr::Neg(inner) => match unwrap_grp(inner) {
            Expr::Num(y) => Some(-*y),
            _ => None,
        },
        Expr::Plus(inner) => match unwrap_grp(inner) {
            Expr::Num(y) => Some(*y),
            _ => None,
        },
        _ => None,
    }
}

fn parse_field_regex_cond<'a>(
    e: &'a Expr,
    regexes: &'a [String],
) -> Option<(usize, FastFieldRe<'a>, bool)> {
    let mut cur = unwrap_grp(e);
    let mut neg = false;
    while let Expr::Not(inner) = cur {
        neg = !neg;
        cur = unwrap_grp(inner);
    }
    match cur {
        Expr::Ere(ei) => {
            let re = FastFieldRe::compile(regexes[*ei].as_str())?;
            Some((0, re, neg))
        }
        Expr::Match(mneg, lhs, rhs) => {
            let ki = match unwrap_grp(lhs) {
                Expr::Field(fe) => match **fe {
                    Expr::Num(kf) => {
                        let k = kf as usize;
                        if kf >= 0.0 && k <= 16 && (k as f64) == kf {
                            k
                        } else {
                            return None;
                        }
                    }
                    _ => return None,
                },
                _ => return None,
            };
            // Do not unwrap `Expr::Group` on rhs: `$2 ~ (/pat/)` evaluates `/pat/` against `$0` first in AWK.
            let pat_str = match &**rhs {
                Expr::Ere(ei) => regexes[*ei].as_str(),
                Expr::Str(s) => s.as_str(),
                _ => return None,
            };
            let re = FastFieldRe::compile(pat_str)?;
            Some((ki, re, neg ^ *mneg))
        }
        _ => None,
    }
}

enum FastRuleCond<'a> {
    Always,
    StrEq(usize, &'a [u8], bool),                   // (field_idx_0based, lit, negate)
    NumCmp(usize, &'static str, f64, String, bool), // (field_idx_0based, op, y, y_str, swap)
    NrCmp(&'static str, f64, bool, bool),           // (op, y, swap, is_fnr)
    FieldRegex(usize, FastFieldRe<'a>, bool),       // (field_idx 0=$0..=16, re, negate)
}

impl<'a> FastRuleCond<'a> {
    #[inline(always)]
    fn cond_k(&self) -> usize {
        match self {
            FastRuleCond::Always | FastRuleCond::NrCmp(..) => 0,
            FastRuleCond::StrEq(fi, ..) | FastRuleCond::NumCmp(fi, ..) => *fi + 1,
            FastRuleCond::FieldRegex(ki, ..) => *ki,
        }
    }

    #[inline(always)]
    fn matches(&self, line: &[u8], spans: &[(usize, usize); 16], count: usize, nr: u64, fnr: u64) -> bool {
        match self {
            FastRuleCond::Always => true,
            FastRuleCond::NrCmp(op, y, swap, is_fnr) => {
                let x = if *is_fnr { fnr as f64 } else { nr as f64 };
                if *swap { cmp_num(op, *y, x) } else { cmp_num(op, x, *y) }
            }
            FastRuleCond::StrEq(fi, lit, neg) => {
                let fb = if *fi < count {
                    let (s, e) = spans[*fi];
                    &line[s..e]
                } else {
                    b""
                };
                (fb == *lit) != *neg
            }
            FastRuleCond::NumCmp(fi, op, y, y_str, swap) => {
                let fb = if *fi < count {
                    let (s, e) = spans[*fi];
                    &line[s..e]
                } else {
                    b""
                };
                eval_fast_num_cmp(fb, op, *y, y_str.as_str(), *swap)
            }
            FastRuleCond::FieldRegex(ki, re, neg) => {
                let fb = if *ki == 0 {
                    line
                } else if *ki <= count {
                    let (s, e) = spans[*ki - 1];
                    &line[s..e]
                } else {
                    b""
                };
                re.is_match(fb) != *neg
            }
        }
    }

    fn block_prefilter(&self) -> Option<(memchr::memmem::Finder<'_>, bool)> {
        match self {
            FastRuleCond::FieldRegex(ki, re, false) => match re {
                FastFieldRe::Contains(finder) if !finder.needle().is_empty() => {
                    Some((memchr::memmem::Finder::new(finder.needle()), *ki == 0))
                }
                FastFieldRe::Exact(lit) | FastFieldRe::Prefix(lit) | FastFieldRe::Suffix(lit)
                    if !lit.is_empty() =>
                {
                    let lit_s: &[u8] = *lit;
                    Some((memchr::memmem::Finder::new(lit_s), false))
                }
                _ => None,
            },
            FastRuleCond::StrEq(_, lit, false) if !lit.is_empty() && !lit.contains(&b'\n') => {
                let lit_s: &[u8] = *lit;
                Some((memchr::memmem::Finder::new(lit_s), false))
            }
            _ => None,
        }
    }
}

fn parse_fast_rule_cond<'a>(
    pat: &'a Pattern,
    regexes: &'a [String],
    convfmt: &str,
) -> Option<FastRuleCond<'a>> {
    let parse_cmp_field = |e: &Expr| -> Option<usize> {
        let Expr::Field(fe) = unwrap_grp(e) else { return None };
        let Expr::Num(kf) = **fe else { return None };
        let ki = kf as usize;
        if kf >= 1.0 && ki <= 16 && (ki as f64) == kf {
            Some(ki)
        } else {
            None
        }
    };
    match pat {
        Pattern::All => Some(FastRuleCond::Always),
        Pattern::Expr(pe) => match unwrap_grp(pe) {
            Expr::Cmp(op, a, b) => {
                let ua = unwrap_grp(a);
                let ub = unwrap_grp(b);
                if let (Expr::Var(v, _), Some(y)) = (ua, parse_num_lit(ub)) {
                    if v == "NR" || v == "FNR" {
                        Some(FastRuleCond::NrCmp(op, y, false, v == "FNR"))
                    } else {
                        None
                    }
                } else if let (Some(y), Expr::Var(v, _)) = (parse_num_lit(ua), ub) {
                    if v == "NR" || v == "FNR" {
                        Some(FastRuleCond::NrCmp(op, y, true, v == "FNR"))
                    } else {
                        None
                    }
                } else {
                    match (parse_cmp_field(ua), ub, parse_cmp_field(ub), ua) {
                        (Some(ki), Expr::Str(lit), _, _)
                            if (*op == "==" || *op == "!=")
                                && looks_numeric(lit).is_none()
                                && !crate::shell::has_raw_tunnel(lit) =>
                        {
                            Some(FastRuleCond::StrEq(ki - 1, lit.as_bytes(), *op == "!="))
                        }
                        (_, _, Some(ki), Expr::Str(lit))
                            if (*op == "==" || *op == "!=")
                                && looks_numeric(lit).is_none()
                                && !crate::shell::has_raw_tunnel(lit) =>
                        {
                            Some(FastRuleCond::StrEq(ki - 1, lit.as_bytes(), *op == "!="))
                        }
                        (Some(ki), _, _, _) => {
                            let y = parse_num_lit(ub)?;
                            Some(FastRuleCond::NumCmp(ki - 1, op, y, fmt_num(y, convfmt), false))
                        }
                        (_, _, Some(ki), _) => {
                            let y = parse_num_lit(ua)?;
                            Some(FastRuleCond::NumCmp(ki - 1, op, y, fmt_num(y, convfmt), true))
                        }
                        _ => None,
                    }
                }
            }
            _ => {
                let (ki, re, neg) = parse_field_regex_cond(pe, regexes)?;
                Some(FastRuleCond::FieldRegex(ki, re, neg))
            }
        },
        _ => None,
    }
}

mod syntax;
use syntax::*;
mod values;
use values::*;
mod format;
use format::*;
mod regex_engine;
use regex_engine::*;
mod arrays;
use arrays::*;
mod fields;
mod eval;
mod execute;
mod fast;
mod aggregate;
mod records;
use records::*;
mod functions;
use functions::*;
mod cli;
pub(crate) use cli::*;
