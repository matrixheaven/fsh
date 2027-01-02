use super::*;
use unicode_width::UnicodeWidthStr;

// Preserve SGR bytes, but count only visible text. Expand tabs relative to each cell.

fn cell(s: &str) -> (String, usize) {
    let mut text = String::new();
    let mut width = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let n = rest.find(['\x1b', '\t']).unwrap_or(rest.len());
        let (plain, tail) = rest.split_at(n);
        text.push_str(plain);
        width += plain.width();
        rest = tail;
        if rest.is_empty() {
            break;
        }
        if rest.starts_with('\t') {
            let pad = 8 - width % 8;
            text.extend(std::iter::repeat_n(' ', pad));
            width += pad;
            rest = &rest[1..];
            continue;
        }
        if let Some(seq) = rest.strip_prefix("\x1b[") {
            let len = seq
                .bytes()
                .take_while(|c| c.is_ascii_digit() || matches!(c, b';' | b':'))
                .count();
            if seq[len..].starts_with('m') {
                text.push_str(&rest[..len + 3]);
                rest = &rest[len + 3..];
                continue;
            }
        }
        text.push('\x1b');
        rest = &rest[1..];
    }
    (text, width)
}

fn columns() -> usize {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::*;
        let mut info = std::mem::zeroed::<CONSOLE_SCREEN_BUFFER_INFO>();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) != 0 {
            return (info.srWindow.Right - info.srWindow.Left + 1) as usize;
        }
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(80)
}

pub fn run(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-t] [-s SEP] [-o SEP] [-c WIDTH] [FILE...]",
        tr(
            "按列排列 UTF-8 行。-c 设置屏幕宽度，过窄时单列显示。\n  -t 表格，-s 指定分隔字符并保留空列，-o 指定输出分隔符。表格不截断。",
            "Arrange UTF-8 lines down columns. -c sets width, falling back to one column.\n  -t table, -s separator characters (keep empty cells), -o output delimiter. Tables never truncate.",
        ), "-t -s , data.csv",
    )? {
        return Ok(0);
    }
    let mut table = false;
    let mut sep = None;
    let mut delim = "  ".to_owned();
    let mut limit = columns();
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            paths.extend(it);
            break;
        }
        if a == "-t" || a == "--table" {
            table = true
        } else if let Some(v) = option(&a, "-s", "--separator", &mut it)? {
            sep = Some(v)
        } else if let Some(v) = option(&a, "-o", "--output-separator", &mut it)? {
            delim = v
        } else if let Some(v) = option(&a, "-c", "--output-width", &mut it)? {
            limit = v.parse()?;
            if limit == 0 {
                return Err("invalid width".into());
            }
        } else if a != "-" && a.starts_with('-') {
            return Err(format!("unsupported: {a}").into());
        } else {
            paths.push(a)
        }
    }
    let mut rows = vec![];
    let mut widths: Vec<usize> = vec![];
    for path in files(paths) {
        for line in input(&path)?.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let fields: Vec<_> = if !table {
                vec![cell(&line)]
            } else if let Some(s) = &sep {
                line.split(|c: char| s.contains(c)).map(cell).collect()
            } else {
                line.split_whitespace().map(cell).collect()
            };
            widths.resize(widths.len().max(fields.len()), 0);
            for (w, f) in widths.iter_mut().zip(&fields) {
                *w = (*w).max(f.1)
            }
            rows.push(fields)
        }
    }
    if table {
        for row in rows {
            for (i, (value, w)) in row.iter().enumerate() {
                write!(out, "{value}")?;
                if i + 1 < row.len() {
                    write!(out, "{:pad$}{delim}", "", pad = widths[i] - w)?
                }
            }
            writeln!(out)?
        }
    } else if !rows.is_empty() {
        let stride = (widths[0] / 8 + 1) * 8;
        let height = rows.len().div_ceil((limit / stride).max(1));
        for r in 0..height {
            for i in (r..rows.len()).step_by(height) {
                let (s, w) = &rows[i][0];
                write!(out, "{s}")?;
                if i + height < rows.len() {
                    for _ in w / 8..stride / 8 {
                        write!(out, "\t")?
                    }
                }
            }
            writeln!(out)?
        }
    }
    Ok(0)
}
