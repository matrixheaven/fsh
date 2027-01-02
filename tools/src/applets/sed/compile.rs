use super::*;

// ===================================================================== sed AST & parser

pub(super) enum Addr {
    Line(usize),
    Last,
    Step(usize, usize), // first~step
    Regex(Option<SedRegex>), // None = // (reuse last regex)
}

pub(super) struct AddrSpec {
    pub(super) start: Option<Addr>,
    pub(super) end: Option<AddrEnd>,
    pub(super) negate: bool,
    pub(super) in_range: bool,
    pub(super) start_line: usize,
}

pub(super) enum AddrEnd {
    Addr(Addr),
    RelLines(usize),   // +N
    MultStep(usize),   // ~N
}

pub(super) enum SubstRepl {
    Lit(Vec<u8>),
    Group(usize), // 0 = &, 1..9 = \1..\9
    Case(char),   // u, U, l, L, E
}

pub(super) struct SubstCmd {
    pub(super) re: Option<SedRegex>, // None = reuse last regex
    pub(super) repl: Vec<SubstRepl>,
    pub(super) simple_repl: Option<Vec<u8>>, // fast path when no groups/case transforms
    pub(super) global: bool,
    pub(super) nth: usize, // 0 = default (1st unless global), >=1 = specific occurrence
    pub(super) print: bool,
    pub(super) exec: bool,
    pub(super) wfile: Option<String>,
}

pub(super) struct TransMap {
    pub(super) ascii_lut: Option<[u8; 256]>,
    pub(super) pairs: Vec<(char, char)>,
}

impl TransMap {
    pub(super) fn new(pairs: Vec<(char, char)>) -> Self {
        let ascii_lut = if pairs.iter().all(|(f, t)| (*f as u32) < 0x80 && (*t as u32) < 0x80) {
            let mut lut = [0u8; 256];
            for (i, slot) in lut.iter_mut().enumerate() {
                *slot = i as u8;
            }
            // Last mapping wins on duplicate source characters, matching GNU sed.
            for &(f, t) in pairs.iter() {
                lut[f as usize] = t as u8;
            }
            Some(lut)
        } else {
            None
        };
        Self { ascii_lut, pairs }
    }
}

pub(super) enum Action {
    Subst(SubstCmd),
    Delete,
    DeleteFirst,
    Print,
    PrintFirst,
    Append(Option<Vec<u8>>),
    Insert(Option<Vec<u8>>),
    Change(Option<Vec<u8>>),
    Quit(i32, bool /* print_pattern */),
    LineNum,
    Filename,
    Trans(TransMap),
    Next,
    NextAppend,
    HoldCopy,
    HoldAppend,
    GetCopy,
    GetAppend,
    Exchange,
    Branch(Option<String>),
    BranchIf(Option<String>, bool /* on_subst */),
    Label(String),
    WriteFile(String),
    WriteFirst(String),
    ReadFile(String),
    ReadLine(String),
    Exec(Option<String>),
    List(Option<usize>),
    Zap,
    Block(Vec<Cmd>),
    Nop,
}

pub(super) struct Cmd {
    pub(super) addr: AddrSpec,
    pub(super) action: Action,
}

pub(super) fn reset_cmds(cmds: &mut [Cmd]) {
    for c in cmds {
        c.addr.in_range = matches!(c.addr.start, Some(Addr::Line(0)));
        c.addr.start_line = 0;
        if let Action::Block(sub) = &mut c.action {
            reset_cmds(sub);
        }
    }
}

fn has_unicode_posix_class(ere: &str) -> bool {
    const CLS: [&str; 8] = [
        "[:alpha:]", "[:alnum:]", "[:lower:]", "[:upper:]",
        "[:space:]", "[:graph:]", "[:print:]", "[:cntrl:]",
    ];
    ere.contains("[:") && CLS.iter().any(|c| ere.contains(c))
}

fn compile_sed_regex(pat: &str, ere: bool, icase: bool, multiline: bool, c_locale: bool) -> Result<SedRegex, String> {
    if pat.is_empty() {
        return Err("empty".into());
    }
    let expanded = unescape_sed_regex(pat);
    let e = if ere { expanded } else { bre_to_ere(&expanded) };
    if has_backref(&e) {
        let br = BrParser::parse(&e, icase, multiline, false).map_err(|err| format!("invalid regex '{}': {}", pat, err))?;
        return Ok(SedRegex::Backref(Arc::new(br)));
    }
    let r = crate::applets::grep::rewrite_raw_tunnel_in_regex(&ere_to_rust(&e));
    let posix_alts = if e.contains('|') {
        crate::applets::grep::expand_posix_alts_caps(&e, 16).and_then(|(total_caps, alts)| {
            let mut v = Vec::with_capacity(alts.len());
            for (a, map) in alts {
                let ar = crate::applets::grep::rewrite_raw_tunnel_in_regex(&ere_to_rust(&a));
                let fr = FastRegex::new(ar, icase, multiline).ok()?;
                if fr.utf8.captures_len() != map.len() {
                    return None;
                }
                v.push((fr, map));
            }
            Some((total_caps, v))
        })
    } else {
        None
    };
    let fast = FastRegex::new_with_alts(r, icase, multiline, posix_alts)
        .map_err(|err| format!("invalid regex '{}': {}", pat, err))?;
    if !c_locale && has_unicode_posix_class(&e) {
        if let Ok(br) = BrParser::parse(&e, icase, multiline, false) {
            return Ok(SedRegex::UnicodeCls(Arc::new(fast), Arc::new(br)));
        }
    }
    Ok(SedRegex::Fast(Arc::new(fast)))
}

/// Decode a GNU sed character escape starting at `chars[i]` (the character immediately after `\`).
/// On match, advances `*i` past the escape and returns the decoded byte.
fn decode_sed_char_escape(chars: &[char], i: &mut usize) -> Option<u8> {
    let esc = *chars.get(*i)?;
    match esc {
        'a' => { *i += 1; Some(0x07) }
        'f' => { *i += 1; Some(0x0c) }
        'n' => { *i += 1; Some(b'\n') }
        'r' => { *i += 1; Some(b'\r') }
        't' => { *i += 1; Some(b'\t') }
        'v' => { *i += 1; Some(0x0b) }
        'x' => {
            *i += 1;
            let mut val = 0u32;
            let mut digits = 0usize;
            while digits < 2 && *i < chars.len() {
                if let Some(d) = chars[*i].to_digit(16) {
                    val = (val << 4) | d;
                    *i += 1;
                    digits += 1;
                } else {
                    break;
                }
            }
            Some(if digits > 0 { val as u8 } else { b'x' })
        }
        'o' => {
            *i += 1;
            let mut val = 0u32;
            let mut digits = 0usize;
            while digits < 3 && *i < chars.len() {
                if let Some(d) = chars[*i].to_digit(8) {
                    val = (val << 3) | d;
                    *i += 1;
                    digits += 1;
                } else {
                    break;
                }
            }
            Some(if digits > 0 { (val & 0xff) as u8 } else { b'o' })
        }
        'd' => {
            *i += 1;
            let mut val = 0u32;
            let mut digits = 0usize;
            while digits < 3 && *i < chars.len() {
                if let Some(d) = chars[*i].to_digit(10) {
                    val = val * 10 + d;
                    *i += 1;
                    digits += 1;
                } else {
                    break;
                }
            }
            Some(if digits > 0 { (val & 0xff) as u8 } else { b'd' })
        }
        'c' => {
            *i += 1;
            if let Some(&ch) = chars.get(*i) {
                *i += 1;
                Some((ch as u32 as u8).to_ascii_uppercase() ^ 0x40)
            } else {
                Some(b'c')
            }
        }
        _ => None,
    }
}

fn unescape_sed_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            if chars[i + 1] == '\\' {
                out.push('\\');
                out.push('\\');
                i += 2;
                continue;
            }
            let mut j = i + 1;
            if let Some(b) = decode_sed_char_escape(&chars, &mut j) {
                if b == b'\\' {
                    out.push('\\');
                    out.push('\\');
                } else if b >= 0x80 {
                    // Tunnel raw non-ASCII bytes through PUA so `rewrite_raw_tunnel_in_regex`
                    // turns them into exact `(?-u:\xHH)` byte matches.
                    out.push(char::from_u32(crate::shell::RAW_BYTE_BASE + b as u32).unwrap());
                } else {
                    out.push(b as char);
                }
                i = j;
                continue;
            }
            out.push('\\');
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn parse_delimited_plain(chars: &[char], pos: &mut usize, delim: char) -> Result<String, String> {
    let mut out = String::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == delim {
            *pos += 1;
            return Ok(out);
        }
        if c == '\\' && *pos + 1 < chars.len() {
            let nxt = chars[*pos + 1];
            if nxt == delim {
                out.push(delim);
            } else {
                out.push('\\');
                out.push(nxt);
            }
            *pos += 2;
            continue;
        }
        out.push(c);
        *pos += 1;
    }
    Err(format!("unterminated delimiter '{}'", delim))
}

fn parse_delimited(chars: &[char], pos: &mut usize, delim: char) -> Result<String, String> {
    let mut out = String::new();
    let mut in_bracket = false;
    while *pos < chars.len() {
        let c = chars[*pos];
        if !in_bracket && c == delim {
            *pos += 1;
            return Ok(out);
        }
        if c == '\\' && *pos + 1 < chars.len() {
            let nxt = chars[*pos + 1];
            if in_bracket {
                // Inside `[...]`, GNU sed does not escape `]` or the delimiter with `\`;
                // only pair `\\` so `[a\\]` closes cleanly at `]` and `[\\t]` stays literal.
                if nxt == ']' {
                    out.push('\\');
                    *pos += 1;
                    continue;
                }
                out.push('\\');
                out.push(nxt);
                *pos += 2;
                continue;
            }
            if nxt == delim {
                out.push(delim);
            } else {
                out.push('\\');
                out.push(nxt);
            }
            *pos += 2;
            continue;
        }
        if c == '[' && !in_bracket {
            in_bracket = true;
            out.push(c);
            *pos += 1;
            if *pos < chars.len() && chars[*pos] == '^' {
                out.push(chars[*pos]);
                *pos += 1;
            }
            if *pos < chars.len() && chars[*pos] == ']' {
                out.push(']');
                *pos += 1;
            }
            continue;
        }
        if in_bracket {
            if c == '[' && *pos + 1 < chars.len() && matches!(chars[*pos + 1], ':' | '.' | '=') {
                let kind = chars[*pos + 1];
                out.push('[');
                out.push(kind);
                *pos += 2;
                while *pos < chars.len() {
                    let cc = chars[*pos];
                    out.push(cc);
                    *pos += 1;
                    if cc == kind && *pos < chars.len() && chars[*pos] == ']' {
                        out.push(']');
                        *pos += 1;
                        break;
                    }
                }
                continue;
            }
            if c == ']' {
                in_bracket = false;
            }
        }
        out.push(c);
        *pos += 1;
    }
    Err(format!("unterminated delimiter '{}'", delim))
}

fn parse_repl(chars: &[char], pos: &mut usize, delim: char) -> Result<(Vec<SubstRepl>, Option<Vec<u8>>), String> {
    let mut parts: Vec<SubstRepl> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut simple = true;
    let mut cbuf = [0u8; 4];
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == delim {
            *pos += 1;
            if !cur.is_empty() {
                parts.push(SubstRepl::Lit(cur));
            }
            let simple_repl = if simple {
                let mut v = Vec::new();
                for p in &parts {
                    if let SubstRepl::Lit(l) = p {
                        v.extend_from_slice(l);
                    }
                }
                Some(v)
            } else {
                None
            };
            return Ok((parts, simple_repl));
        }
        if c == '&' {
            if !cur.is_empty() {
                parts.push(SubstRepl::Lit(std::mem::take(&mut cur)));
            }
            parts.push(SubstRepl::Group(0));
            simple = false;
            *pos += 1;
            continue;
        }
        if c == '\\' && *pos + 1 < chars.len() {
            let n = chars[*pos + 1];
            match n {
                '0'..='9' => {
                    *pos += 2;
                    if !cur.is_empty() {
                        parts.push(SubstRepl::Lit(std::mem::take(&mut cur)));
                    }
                    parts.push(SubstRepl::Group((n as u8 - b'0') as usize));
                    simple = false;
                }
                'u' | 'U' | 'l' | 'L' | 'E' => {
                    *pos += 2;
                    if !cur.is_empty() {
                        parts.push(SubstRepl::Lit(std::mem::take(&mut cur)));
                    }
                    parts.push(SubstRepl::Case(n));
                    simple = false;
                }
                _ => {
                    let mut j = *pos + 1;
                    if let Some(b) = decode_sed_char_escape(chars, &mut j) {
                        cur.push(b);
                        *pos = j;
                    } else if n == crate::shell::RAW_BYTE_ESC
                        && *pos + 2 < chars.len()
                        && (0x10FF7F..=0x10FFFF).contains(&(chars[*pos + 2] as u32))
                    {
                        cur.extend_from_slice(chars[*pos + 2].encode_utf8(&mut cbuf).as_bytes());
                        *pos += 3;
                    } else if (0x10FF80..=0x10FFFF).contains(&(n as u32)) {
                        cur.push((n as u32 - crate::shell::RAW_BYTE_BASE) as u8);
                        *pos += 2;
                    } else {
                        *pos += 2;
                        cur.extend_from_slice(n.encode_utf8(&mut cbuf).as_bytes());
                    }
                }
            }
            continue;
        }
        if c == crate::shell::RAW_BYTE_ESC
            && *pos + 1 < chars.len()
            && (0x10FF7F..=0x10FFFF).contains(&(chars[*pos + 1] as u32))
        {
            cur.extend_from_slice(chars[*pos + 1].encode_utf8(&mut cbuf).as_bytes());
            *pos += 2;
        } else if (0x10FF80..=0x10FFFF).contains(&(c as u32)) {
            cur.push((c as u32 - crate::shell::RAW_BYTE_BASE) as u8);
            *pos += 1;
        } else {
            cur.extend_from_slice(c.encode_utf8(&mut cbuf).as_bytes());
            *pos += 1;
        }
    }
    Err("unterminated `s' command".into())
}

fn parse_addr(chars: &[char], pos: &mut usize, ere: bool, c_locale: bool) -> Result<Option<Addr>, String> {
    skip_spaces(chars, pos);
    if *pos >= chars.len() {
        return Ok(None);
    }
    let c = chars[*pos];
    if c == '$' {
        *pos += 1;
        return Ok(Some(Addr::Last));
    }
    if c.is_ascii_digit() {
        let start = *pos;
        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
            *pos += 1;
        }
        let n: usize = chars[start..*pos].iter().collect::<String>().parse().unwrap_or(0);
        if *pos < chars.len() && chars[*pos] == '~' {
            *pos += 1;
            let s2 = *pos;
            while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                *pos += 1;
            }
            let step: usize = chars[s2..*pos].iter().collect::<String>().parse().unwrap_or(0);
            return Ok(Some(if step == 0 { Addr::Line(n) } else { Addr::Step(n, step) }));
        }
        return Ok(Some(Addr::Line(n)));
    }
    if c == '/' || (c == '\\' && *pos + 1 < chars.len()) {
        let delim = if c == '\\' {
            *pos += 1;
            let d = chars[*pos];
            *pos += 1;
            d
        } else {
            *pos += 1;
            '/'
        };
        let pat = parse_delimited(chars, pos, delim)?;
        let mut icase = false;
        let mut multiline = false;
        // GNU sed regex address flags are uppercase I and M only (lowercase i is the insert command).
        while *pos < chars.len() {
            match chars[*pos] {
                'I' => { icase = true; *pos += 1; }
                'M' => { multiline = true; *pos += 1; }
                _ => break,
            }
        }
        let re = if pat.is_empty() {
            None
        } else {
            Some(compile_sed_regex(&pat, ere, icase, multiline, c_locale)?)
        };
        return Ok(Some(Addr::Regex(re)));
    }
    Ok(None)
}

fn skip_spaces(chars: &[char], pos: &mut usize) {
    while *pos < chars.len() && matches!(chars[*pos], ' ' | '\t') {
        *pos += 1;
    }
}

fn skip_sep(chars: &[char], pos: &mut usize) {
    while *pos < chars.len() && matches!(chars[*pos], ' ' | '\t' | ';' | '\n' | '\r') {
        *pos += 1;
    }
}

fn read_text_arg(chars: &[char], pos: &mut usize) -> Option<Vec<u8>> {
    skip_spaces(chars, pos);
    let mut had_bs = false;
    let mut had_nl_after_bs = false;
    if *pos < chars.len() && chars[*pos] == '\\' {
        had_bs = true;
        *pos += 1;
        if *pos < chars.len() && chars[*pos] == '\r' {
            *pos += 1;
        }
        if *pos < chars.len() && chars[*pos] == '\n' {
            had_nl_after_bs = true;
            *pos += 1;
        }
    }
    if *pos >= chars.len() && had_bs && !had_nl_after_bs {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut cbuf = [0u8; 4];
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == '\n' {
            *pos += 1;
            break;
        }
        if c == '\r' && *pos + 1 < chars.len() && chars[*pos + 1] == '\n' {
            *pos += 2;
            break;
        }
        if c == '\\' {
            if *pos + 1 >= chars.len() {
                *pos += 1;
                break;
            }
            let n = chars[*pos + 1];
            if n == '\n' {
                out.push(b'\n');
                *pos += 2;
                continue;
            }
            if n == '\r' && *pos + 2 < chars.len() && chars[*pos + 2] == '\n' {
                out.push(b'\n');
                *pos += 3;
                continue;
            }
            let mut j = *pos + 1;
            if let Some(b) = decode_sed_char_escape(chars, &mut j) {
                out.push(b);
                *pos = j;
                continue;
            }
            if n == crate::shell::RAW_BYTE_ESC
                && *pos + 2 < chars.len()
                && (0x10FF7F..=0x10FFFF).contains(&(chars[*pos + 2] as u32))
            {
                out.extend_from_slice(chars[*pos + 2].encode_utf8(&mut cbuf).as_bytes());
                *pos += 3;
                continue;
            }
            if (0x10FF80..=0x10FFFF).contains(&(n as u32)) {
                out.push((n as u32 - crate::shell::RAW_BYTE_BASE) as u8);
                *pos += 2;
                continue;
            }
            out.extend_from_slice(n.encode_utf8(&mut cbuf).as_bytes());
            *pos += 2;
            continue;
        }
        if c == crate::shell::RAW_BYTE_ESC
            && *pos + 1 < chars.len()
            && (0x10FF7F..=0x10FFFF).contains(&(chars[*pos + 1] as u32))
        {
            out.extend_from_slice(chars[*pos + 1].encode_utf8(&mut cbuf).as_bytes());
            *pos += 2;
        } else if (0x10FF80..=0x10FFFF).contains(&(c as u32)) {
            out.push((c as u32 - crate::shell::RAW_BYTE_BASE) as u8);
            *pos += 1;
        } else {
            out.extend_from_slice(c.encode_utf8(&mut cbuf).as_bytes());
            *pos += 1;
        }
    }
    Some(out)
}

fn read_word_arg(chars: &[char], pos: &mut usize) -> String {
    skip_spaces(chars, pos);
    let mut s = String::new();
    while *pos < chars.len() && !matches!(chars[*pos], '\n' | '\r' | ';' | '}') {
        s.push(chars[*pos]);
        *pos += 1;
    }
    s.trim_end().to_string()
}

fn read_filename_arg(chars: &[char], pos: &mut usize) -> String {
    skip_spaces(chars, pos);
    let mut s = String::new();
    while *pos < chars.len() && !matches!(chars[*pos], '\n' | '\r') {
        s.push(chars[*pos]);
        *pos += 1;
    }
    s.trim_end_matches(|c| c == ' ' || c == '\t').to_string()
}

fn read_exec_arg(chars: &[char], pos: &mut usize) -> Option<String> {
    skip_spaces(chars, pos);
    if *pos >= chars.len() || matches!(chars[*pos], '\n' | '\r' | ';' | '}') {
        return None;
    }
    let mut s = String::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == '\n' {
            *pos += 1;
            break;
        }
        if c == '\r' && *pos + 1 < chars.len() && chars[*pos + 1] == '\n' {
            *pos += 2;
            break;
        }
        if c == '\\' && *pos + 1 < chars.len() {
            if chars[*pos + 1] == '\n' {
                s.push('\n');
                *pos += 2;
                continue;
            }
            if chars[*pos + 1] == '\r' && *pos + 2 < chars.len() && chars[*pos + 2] == '\n' {
                s.push('\n');
                *pos += 3;
                continue;
            }
        }
        s.push(c);
        *pos += 1;
    }
    let t = s.trim_end().to_string();
    if t.is_empty() { None } else { Some(t) }
}

pub(super) fn parse_cmds(chars: &[char], pos: &mut usize, ere: bool, c_locale: bool, in_block: bool, depth: usize) -> Result<Vec<Cmd>, String> {
    if depth >= 128 {
        return Err("too many nested `{' blocks".into());
    }
    let mut cmds = Vec::new();
    loop {
        skip_sep(chars, pos);
        if *pos >= chars.len() {
            if in_block {
                return Err("unmatched `{'".into());
            }
            break;
        }
        if chars[*pos] == '#' {
            while *pos < chars.len() && chars[*pos] != '\n' {
                *pos += 1;
            }
            continue;
        }
        if chars[*pos] == '}' {
            if in_block {
                *pos += 1;
                break;
            } else {
                return Err("unexpected `}'".into());
            }
        }
        let start = parse_addr(chars, pos, ere, c_locale)?;
        skip_spaces(chars, pos);
        let end = if start.is_some() && *pos < chars.len() && chars[*pos] == ',' {
            *pos += 1;
            skip_spaces(chars, pos);
            if *pos < chars.len() && chars[*pos] == '+' {
                *pos += 1;
                let s = *pos;
                while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                    *pos += 1;
                }
                let n: usize = chars[s..*pos].iter().collect::<String>().parse().unwrap_or(0);
                Some(AddrEnd::RelLines(n))
            } else if *pos < chars.len() && chars[*pos] == '~' {
                *pos += 1;
                let s = *pos;
                while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                    *pos += 1;
                }
                let n: usize = chars[s..*pos].iter().collect::<String>().parse().unwrap_or(1);
                Some(AddrEnd::MultStep(n))
            } else {
                Some(AddrEnd::Addr(parse_addr(chars, pos, ere, c_locale)?.ok_or("missing second address")?))
            }
        } else {
            None
        };
        skip_spaces(chars, pos);
        let mut negate = false;
        if *pos < chars.len() && chars[*pos] == '!' {
            negate = true;
            *pos += 1;
            skip_spaces(chars, pos);
            if *pos < chars.len() && chars[*pos] == '!' {
                return Err("multiple `!'s".into());
            }
        }
        if *pos >= chars.len() {
            return Err("missing command".into());
        }
        // GNU's 0,/re/ is already active before line one. Once closed it
        // cannot reopen: no actual input line has the address zero.
        let in_range = matches!(start, Some(Addr::Line(0)));
        if in_range && !matches!(end, Some(AddrEnd::Addr(Addr::Regex(_)))) {
            return Err("invalid usage of line address 0".into());
        }
        let cmd_ch = chars[*pos];
        *pos += 1;
        let action = match cmd_ch {
            '{' => Action::Block(parse_cmds(chars, pos, ere, c_locale, true, depth + 1)?),
            'd' => Action::Delete,
            'D' => Action::DeleteFirst,
            'p' => Action::Print,
            'P' => Action::PrintFirst,
            'n' => Action::Next,
            'N' => Action::NextAppend,
            'h' => Action::HoldCopy,
            'H' => Action::HoldAppend,
            'g' => Action::GetCopy,
            'G' => Action::GetAppend,
            'x' => Action::Exchange,
            '=' => Action::LineNum,
            'F' => Action::Filename,
            'l' => {
                while *pos < chars.len() && matches!(chars[*pos], ' ' | '\t') {
                    *pos += 1;
                }
                let start_num = *pos;
                while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                    *pos += 1;
                }
                let width = if *pos > start_num {
                    chars[start_num..*pos].iter().collect::<String>().parse::<usize>().ok()
                } else {
                    None
                };
                Action::List(width)
            }
            'z' => Action::Zap,
            'v' => {
                let ver = read_word_arg(chars, pos);
                if !ver.is_empty() {
                    let cur: [u64; 3] = [4, 9, 0];
                    let mut parts = [0u64; 3];
                    for (idx, p) in ver.split('.').take(3).enumerate() {
                        let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if !digits.is_empty() {
                            parts[idx] = digits.parse::<u64>().unwrap_or(u64::MAX);
                        }
                    }
                    if parts > cur {
                        return Err(format!("expected newer version of sed ({})", ver));
                    }
                }
                Action::Nop
            }
            'q' | 'Q' => {
                if end.is_some() {
                    return Err("command only uses one address".into());
                }
                let arg = read_word_arg(chars, pos);
                let code = if arg.is_empty() { 0 } else { arg.parse::<i32>().unwrap_or(0) };
                Action::Quit(code, cmd_ch == 'q')
            }
            'a' => Action::Append(read_text_arg(chars, pos)),
            'i' => Action::Insert(read_text_arg(chars, pos)),
            'c' => Action::Change(read_text_arg(chars, pos)),
            ':' => Action::Label(read_word_arg(chars, pos)),
            'b' => {
                let l = read_word_arg(chars, pos);
                Action::Branch(if l.is_empty() { None } else { Some(l) })
            }
            't' | 'T' => {
                let l = read_word_arg(chars, pos);
                Action::BranchIf(if l.is_empty() { None } else { Some(l) }, cmd_ch == 't')
            }
            'w' => Action::WriteFile(read_filename_arg(chars, pos)),
            'W' => Action::WriteFirst(read_filename_arg(chars, pos)),
            'r' => Action::ReadFile(read_filename_arg(chars, pos)),
            'R' => Action::ReadLine(read_filename_arg(chars, pos)),
            'e' => Action::Exec(read_exec_arg(chars, pos)),
            'y' => {
                if *pos >= chars.len() {
                    return Err("unterminated `y' command".into());
                }
                let delim = chars[*pos];
                if matches!(delim, '\n' | '\r' | '\\') {
                    return Err("delimiter character is not a single-byte character".into());
                }
                *pos += 1;
                let from = parse_delimited_plain(chars, pos, delim)?;
                let to = parse_delimited_plain(chars, pos, delim)?;
                let fc: Vec<char> = unescape_y(&from);
                let tc: Vec<char> = unescape_y(&to);
                if fc.len() != tc.len() {
                    return Err("transform strings are not the same length".into());
                }
                Action::Trans(TransMap::new(fc.into_iter().zip(tc).collect()))
            }
            's' => {
                if *pos >= chars.len() {
                    return Err("unterminated `s' command".into());
                }
                let delim = chars[*pos];
                if matches!(delim, '\n' | '\r' | '\\') {
                    return Err("delimiter character is not a single-byte character".into());
                }
                *pos += 1;
                let pat = parse_delimited(chars, pos, delim)?;
                let (repl, simple_repl) = parse_repl(chars, pos, delim)?;
                let (mut global, mut print, mut exec, mut icase, mut multiline, mut nth) = (false, false, false, false, false, 0usize);
                let mut saw_num = false;
                let mut in_num = false;
                let mut wfile = None;
                while *pos < chars.len() && !matches!(chars[*pos], ';' | '\n' | '\r' | '}' | '#') {
                    let fc = chars[*pos];
                    *pos += 1;
                    match fc {
                        'g' => {
                            if global {
                                return Err("multiple `g' options to `s' command".into());
                            }
                            global = true;
                            in_num = false;
                        }
                        'p' => {
                            if print {
                                return Err("multiple `p' options to `s' command".into());
                            }
                            print = true;
                            in_num = false;
                        }
                        'i' | 'I' => {
                            icase = true;
                            in_num = false;
                        }
                        'm' | 'M' => {
                            multiline = true;
                            in_num = false;
                        }
                        '0'..='9' => {
                            if saw_num && !in_num {
                                return Err("multiple number options to `s' command".into());
                            }
                            saw_num = true;
                            in_num = true;
                            nth = nth.saturating_mul(10).saturating_add((fc as u8 - b'0') as usize);
                        }
                        'e' => {
                            exec = true;
                            in_num = false;
                        }
                        'w' => {
                            let f = read_filename_arg(chars, pos);
                            if !f.is_empty() {
                                wfile = Some(f);
                            }
                            break;
                        }
                        ' ' | '\t' => {
                            in_num = false;
                        }
                        _ => return Err(format!("unknown option to `s': '{}'", fc)),
                    }
                }
                if saw_num && nth == 0 {
                    return Err("number option to `s' command may not be zero".into());
                }
                let re = if pat.is_empty() {
                    None
                } else {
                    let compiled = compile_sed_regex(&pat, ere, icase, multiline, c_locale)?;
                    validate_subst_backrefs(&repl, &compiled)?;
                    Some(compiled)
                };
                Action::Subst(SubstCmd { re, repl, simple_repl, global, nth, print, exec, wfile })
            }
            ';' | '\n' | '\r' => Action::Nop,
            other => return Err(format!("unknown command: `{}'", other)),
        };
        cmds.push(Cmd {
            addr: AddrSpec { start, end, negate, in_range, start_line: 0 },
            action,
        });
    }
    Ok(cmds)
}

fn unescape_y(s: &str) -> Vec<char> {
    let mut out = Vec::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\\' && i + 1 < cs.len() {
            let mut j = i + 1;
            if let Some(b) = decode_sed_char_escape(&cs, &mut j) {
                out.push(b as char);
                i = j;
            } else if cs[i + 1] == crate::shell::RAW_BYTE_ESC
                && i + 2 < cs.len()
                && (0x10FF7F..=0x10FFFF).contains(&(cs[i + 2] as u32))
            {
                out.push(cs[i + 2]);
                i += 3;
            } else {
                out.push(cs[i + 1]);
                i += 2;
            }
        } else if cs[i] == crate::shell::RAW_BYTE_ESC
            && i + 1 < cs.len()
            && (0x10FF7F..=0x10FFFF).contains(&(cs[i + 1] as u32))
        {
            out.push(cs[i + 1]);
            i += 2;
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}
