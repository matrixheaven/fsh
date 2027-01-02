use super::*;
use crate::applets::{
    env_locale_cat,
    text::{display_width, ExpandTabs},
};
use fsh_runtime::locale::{is_c_locale_val, is_comma_decimal_locale};

fn compress(line: &[u8], tabs: &ExpandTabs, all: bool, c: bool, out: &mut dyn Write) -> Result {
    let mut i = 0;
    let mut col = 0u64;
    while i < line.len() {
        if matches!(line[i], b' ' | b'\t') {
            let mut start = col;
            let mut next = col.saturating_add(tabs.spaces_at(col));
            while i < line.len() && matches!(line[i], b' ' | b'\t') {
                if tabs.exhausted(col) {
                    out.write_all(&line[i..])?;
                    return Ok(());
                }
                let tab = line[i] == b'\t';
                col = if tab { next } else { col.saturating_add(1) };
                i += 1;
                if col == next {
                    let more = line.get(i).is_some_and(|b| matches!(b, b' ' | b'\t'));
                    out.write_all(if tab || col - start > 1 || more {
                        b"\t"
                    } else {
                        b" "
                    })?;
                    start = col;
                    next = col.saturating_add(tabs.spaces_at(col))
                }
            }
            for _ in start..col {
                out.write_all(b" ")?
            }
        } else if !all {
            out.write_all(&line[i..])?;
            break;
        } else {
            let b = line[i];
            let mut size = 1;
            if b == 8 {
                col = col.saturating_sub(1)
            } else if c || b.is_ascii() {
                col = col.saturating_add(1)
            } else {
                let n = b.leading_ones() as usize;
                let width = if (2..=4).contains(&n) {
                    line.get(i..i + n)
                        .and_then(|s| std::str::from_utf8(s).ok())
                        .and_then(|s| s.chars().next())
                        .map(|ch| {
                            size = n;
                            display_width(ch)
                        })
                        .unwrap_or(1)
                } else {
                    1
                };
                col = col.saturating_add(width)
            }
            out.write_all(&line[i..i + size])?;
            i += size
        }
    }
    Ok(())
}
pub(super) fn unexpand(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-a] [-t STOPS] [FILE]...", tr(
        "将行首空格压缩为制表符。\n  -a --all 处理整行，--first-only 只处理行首\n  -t --tabs 如 4 或 4,8,+4，默认每 8 列，显式指定时处理整行",
        "Convert leading blanks to tabs.\n  -a --all process whole lines, --first-only restrict to leading blanks\n  -t --tabs e.g. 4 or 4,8,+4 (default 8, specifying stops implies -a)"),"-t 4 source.txt")? {
        return Ok(0);
    }
    let mut spec = "8".to_owned();
    let mut all = false;
    let mut initial = false;
    let mut it = args.into_iter();
    let mut names = vec![];
    while let Some(a) = it.next() {
        if a == "--" {
            names.extend(it);
            break;
        }
        if let Some(v) = option(&a, "-t", "--tabs", &mut it)? {
            spec = v;
            all = true
        } else {
            match a.as_str() {
                "-a" | "--all" => all = true,
                "--first-only" => initial = true,
                s if s.starts_with('-') && s != "-" => {
                    return Err(format!("unsupported option {s}").into())
                }
                _ => names.push(a),
            }
        }
    }
    let tabs = ExpandTabs::for_unexpand(&spec).ok_or("invalid tab stops")?;
    let c = is_c_locale_val(env_locale_cat("LC_CTYPE").as_deref());
    let mut line = Vec::new();
    let mut rc = 0;
    for f in files(names) {
        let mut r = match input(&f) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("unexpand: {e}");
                rc = 1;
                continue;
            }
        };
        loop {
            line.clear();
            if r.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            compress(&line, &tabs, all && !initial, c, out)?
        }
    }
    Ok(rc)
}

const UNITS: &[u8] = b" KMGTPEZYRQ";
struct Format {
    from: String,
    to: String,
    round: String,
    invalid: String,
    fields: Vec<(usize, usize)>,
    delim: Option<char>,
    decimal: char,
}
impl Format {
    // Keep decimal input exact through scaling. Only round at the output boundary.
    fn convert(&self, s: &str) -> Option<String> {
        let neg = s.starts_with('-');
        let s = s
            .strip_prefix('-')
            .or_else(|| s.strip_prefix('+'))
            .unwrap_or(s);
        let end = s
            .find(|c: char| !c.is_ascii_digit() && c != self.decimal)
            .unwrap_or(s.len());
        let (number, unit) = s.split_at(end);
        let (whole, frac) = number.split_once(self.decimal).unwrap_or((number, ""));
        if !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut num = format!("{whole}{frac}").parse::<u128>().ok()?;
        let mut den = 10u128.checked_pow(frac.len().try_into().ok()?)?;
        if !unit.is_empty() {
            let binary = unit.ends_with('i');
            let p = unit.strip_suffix('i').unwrap_or(unit);
            if p.len() != 1 {
                return None;
            }
            let idx = UNITS.iter().position(|&b| b == p.as_bytes()[0])?;
            let base = match self.from.as_str() {
                "si" | "auto" if !binary => 1000u128,
                "iec" if !binary => 1024,
                "iec-i" | "auto" if binary => 1024,
                _ => return None,
            };
            num = num.checked_mul(base.pow(idx as u32))?;
        }
        if self.to == "none" && unit.is_empty() {
            return Some(format!("{}{number}", if neg { "-" } else { "" }));
        }
        let base = if self.to == "si" { 1000 } else { 1024 };
        let mut idx = 0;
        if self.to != "none" {
            while num / den >= base {
                den = den.checked_mul(base)?;
                idx += 1
            }
        }
        let mut tenths = self.to != "none" && num / den < 10;
        if tenths {
            num = num.checked_mul(10)?
        }
        let rem = num % den;
        let up = match self.round.as_str() {
            "up" => !neg,
            "down" => neg,
            "from-zero" => true,
            "towards-zero" => false,
            _ => rem >= den - rem,
        };
        let mut value = num / den + u128::from(rem != 0 && up);
        if tenths && value >= 100 {
            value /= 10;
            tenths = false
        }
        if tenths && idx == 0 {
            value = (value + 5) / 10;
            tenths = false;
        }
        if self.to != "none" && value >= base && !tenths {
            idx += 1;
            value = 10;
            tenths = true
        }
        let mut result = if neg && value != 0 {
            "-".to_string()
        } else {
            String::new()
        };
        if tenths {
            result.push_str(&format!("{}{}{}", value / 10, self.decimal, value % 10))
        } else {
            result.push_str(&value.to_string())
        }
        if idx > 0 {
            result.push(*UNITS.get(idx)? as char);
            if self.to == "iec-i" {
                result.push('i')
            }
        }
        Some(result)
    }
    fn line(&self, s: &str, out: &mut dyn Write, rc: &mut i32) -> Result {
        let mut result = String::new();
        let mut i = 0;
        let mut field = 1;
        loop {
            if self.delim.is_none() {
                let start = i;
                while matches!(s.as_bytes().get(i), Some(b' ' | b'\t')) {
                    i += 1
                }
                result.push_str(&s[start..i]);
                if i == s.len() {
                    break;
                }
            }
            let end = s[i..]
                .find(|c| self.delim.map_or(matches!(c, ' ' | '\t'), |d| c == d))
                .map_or(s.len(), |n| n + i);
            let token = &s[i..end];
            if !self.fields.iter().any(|&(a, b)| a <= field && field <= b) {
                result.push_str(token)
            } else if let Some(v) = self.convert(token) {
                result.push_str(&v)
            } else {
                let err = format!("invalid number: '{token}'");
                match self.invalid.as_str() {
                    "abort" => return Err(err.into()),
                    "fail" => {
                        eprintln!("numfmt: {err}");
                        *rc = 2
                    }
                    "warn" => eprintln!("numfmt: {err}"),
                    _ => (),
                }
                result.push_str(token)
            }
            if end == s.len() {
                break;
            }
            i = end;
            field += 1;
            if let Some(d) = self.delim {
                result.push(d);
                i += d.len_utf8()
            }
        }
        writeln!(out, "{result}")?;
        Ok(())
    }
}
pub(super) fn numfmt(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[OPTION]... [NUMBER]...", tr(
        "转换数值，默认处理每行第一列。\n  --from=auto|si|iec|iec-i 输入单位，--to=si|iec|iec-i 输出单位\n  --field=1,3-4 字段，-d --delimiter 分隔符\n  --round=up|down|nearest|from-zero|towards-zero 舍入\n  --invalid=abort|fail|warn|ignore 错行处理",
        "Convert numbers, defaulting to field 1 of each line.\n  --from=auto|si|iec|iec-i input, --to=si|iec|iec-i output\n  --field=1,3-4 fields, -d --delimiter separator\n  --round=up|down|nearest|from-zero|towards-zero rounding\n  --invalid=abort|fail|warn|ignore malformed number policy"),"--to=iec-i 1536")? {
        return Ok(0);
    }
    let mut f = Format {
        from: "none".into(),
        to: "none".into(),
        round: "from-zero".into(),
        invalid: "abort".into(),
        fields: vec![(1, 1)],
        delim: None,
        decimal: if is_comma_decimal_locale(env_locale_cat("LC_NUMERIC").as_deref()) {
            ','
        } else {
            '.'
        },
    };
    let mut it = args.into_iter();
    let mut nums = vec![];
    while let Some(a) = it.next() {
        if a == "--" {
            nums.extend(it);
            break;
        }
        if let Some(v) = option(&a, "", "--from", &mut it)? {
            f.from = v
        } else if let Some(v) = option(&a, "", "--to", &mut it)? {
            f.to = v
        } else if let Some(v) = option(&a, "", "--round", &mut it)? {
            f.round = v
        } else if let Some(v) = option(&a, "", "--invalid", &mut it)? {
            f.invalid = v
        } else if let Some(v) = option(&a, "-d", "--delimiter", &mut it)? {
            let mut chars = v.chars();
            f.delim = chars.next();
            if f.delim.is_none() || chars.next().is_some() {
                return Err("expected one delimiter".into());
            }
        } else if let Some(v) = option(&a, "", "--field", &mut it)? {
            f.fields.clear();
            for range in v.split(',') {
                let (a, b) = range.split_once('-').unwrap_or((range, range));
                let lo = if a.is_empty() { 1 } else { a.parse()? };
                let hi = if b.is_empty() { usize::MAX } else { b.parse()? };
                if range.is_empty() || range == "-" || lo == 0 || lo > hi {
                    return Err("invalid field range".into());
                }
                f.fields.push((lo, hi))
            }
        } else if a.starts_with('-') {
            return Err(format!("unsupported option {a}").into());
        } else {
            nums.push(a)
        }
    }
    if !matches!(f.from.as_str(), "none" | "si" | "iec" | "iec-i" | "auto")
        || !matches!(f.to.as_str(), "none" | "si" | "iec" | "iec-i")
        || !matches!(
            f.round.as_str(),
            "up" | "down" | "nearest" | "from-zero" | "towards-zero"
        )
        || !matches!(f.invalid.as_str(), "abort" | "fail" | "warn" | "ignore")
    {
        return Err("invalid mode".into());
    }
    let mut rc = 0;
    if nums.is_empty() {
        for line in io::stdin().lock().lines() {
            f.line(&line?, out, &mut rc)?
        }
    } else {
        for n in nums {
            f.line(&n, out, &mut rc)?
        }
    }
    Ok(rc)
}
