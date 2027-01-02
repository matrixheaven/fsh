use super::*;
use data_encoding::{HEXLOWER, HEXLOWER_PERMISSIVE, HEXUPPER};
use std::io::{Seek, SeekFrom};

fn number(s: &str) -> Result<u64> {
    Ok(if let Some(h) = s.strip_prefix("0x") {
        u64::from_str_radix(h, 16)?
    } else {
        s.parse()?
    })
}

fn reverse(
    reader: impl BufRead,
    plain: bool,
    base: i64,
    target: &str,
    out: &mut dyn Write,
) -> Result {
    // Validate every record before opening an existing target for patching.
    let mut patches: Vec<(u64, Vec<u8>)> = vec![];
    let mut raw = String::new();
    let mut end = 0;
    for (i, line) in reader.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if plain {
            raw.extend(line.split_ascii_whitespace());
            continue;
        }
        let err = || format!("invalid hex record at line {}", i + 1);
        let (addr, body) = line.split_once(':').ok_or_else(err)?;
        let at = u64::from_str_radix(addr.trim(), 16)?
            .checked_add_signed(base)
            .ok_or_else(err)?;
        let body = body.trim_start();
        let hex = body.split("  ").next().unwrap().replace(' ', "");
        let bytes = HEXLOWER_PERMISSIVE
            .decode(hex.as_bytes())
            .map_err(|_| err())?;
        if bytes.is_empty()
            || at
                .checked_add(bytes.len() as u64)
                .is_none_or(|x| x > i64::MAX as u64)
        {
            return Err(err().into());
        }
        if target == "-" && (at < end || at - end > 64 * 1024 * 1024) {
            return Err("non-sequential or large gap: use an output file".into());
        }
        end = at + bytes.len() as u64;
        patches.push((at, bytes));
    }
    if plain {
        if base != 0 {
            return Err("-r -p does not accept -s".into());
        }
        patches.push((0, HEXLOWER_PERMISSIVE.decode(raw.as_bytes())?));
    }
    if target == "-" {
        let mut pos = 0;
        for (at, b) in patches {
            io::copy(&mut io::repeat(0).take(at - pos), out)?;
            out.write_all(&b)?;
            pos = at + b.len() as u64
        }
    } else {
        let mut file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(target)?;
        for (at, b) in patches {
            file.seek(SeekFrom::Start(at))?;
            file.write_all(&b)?
        }
    }
    Ok(())
}

pub fn run(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-rpu] [-c N] [-g N] [-s OFFSET] [-l LEN] [-o N] [IN [OUT]]",
        tr(
            "十六进制转储。-p 纯十六进制，-u 大写，-c 每行字节，-g 分组（0 不分组）。\n  -s 起始位置（负值从文件末尾算），-l 长度，-o 显示偏移。\n  -r 严格还原，坏输入失败。按地址修补已有文件，保留尾部。-r -s 调整地址。",
            "Hex dump. -p plain, -u uppercase, -c bytes per line, -g group size (0 disables).\n  -s start (negative from file end), -l length, -o display offset.\n  -r strict reverse, reject malformed hex. Patch existing files without truncation. -r -s shifts addresses.",
        ), "-r -p data.hex data.bin",
    )? {
        return Ok(0);
    }
    let (mut rev, mut plain, mut upper) = (false, false, false);
    let mut cols = None;
    let mut group = 2;
    let mut start = 0i64;
    let mut len = u64::MAX;
    let mut offset = 0;
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            paths.extend(it);
            break;
        }
        if !a.starts_with('-') || a == "-" {
            paths.push(a);
            continue;
        }
        if a.len() > 1 && a[1..].chars().all(|c| "rpu".contains(c)) {
            rev |= a.contains('r');
            plain |= a.contains('p');
            upper |= a.contains('u');
            continue;
        }
        let key = a.chars().nth(1).unwrap();
        if !"cgslo".contains(key) {
            return Err(format!("unsupported: {a}").into());
        }
        let value = if a.len() == 2 {
            it.next().ok_or("missing argument")?
        } else {
            a[2..].to_owned()
        };
        match key {
            's' => {
                let n = i64::try_from(number(value.strip_prefix('-').unwrap_or(&value))?)?;
                start = if value.starts_with('-') { -n } else { n }
            }
            'c' => cols = Some(usize::try_from(number(&value)?)?),
            'g' => group = usize::try_from(number(&value)?)?,
            'l' => len = number(&value)?,
            _ => offset = number(&value)?,
        }
    }
    if paths.len() > 2 {
        return Err("too many files".into());
    }
    let src = paths.first().map_or("-", String::as_str);
    let dest = paths.get(1).map_or("-", String::as_str);
    if src != "-"
        && dest != "-"
        && fsh_runtime::files::same_file_id(src.as_ref(), dest.as_ref(), true, true)
    {
        return Err("same input and output".into());
    }
    if rev {
        if len != u64::MAX || offset != 0 {
            return Err("-r cannot use -l or -o".into());
        }
        reverse(input(src)?, plain, start, dest, out)?;
        return Ok(0);
    }
    let cols = cols.unwrap_or(if plain { 30 } else { 16 });
    if cols > 4096 || (!plain && cols == 0) {
        return Err("invalid column count".into());
    }
    if group == 0 {
        group = cols.max(1)
    }
    let (reader, at): (Box<dyn Read>, u64) = if src == "-" {
        let mut r = input(src)?;
        let skip = u64::try_from(start)?;
        io::copy(&mut r.by_ref().take(skip), &mut io::sink())?;
        (r, skip)
    } else {
        let mut f = File::open(src)?;
        let p = f.seek(if start < 0 {
            SeekFrom::End(start)
        } else {
            SeekFrom::Start(start as u64)
        })?;
        (Box::new(io::BufReader::new(f)), p)
    };
    let mut addr = at.checked_add(offset).ok_or("offset overflow")?;
    let mut file;
    let sink: &mut dyn Write = if dest == "-" {
        out
    } else {
        file = io::BufWriter::new(File::create(dest)?);
        &mut file
    };
    let mut reader = reader.take(len);
    let mut buf = Vec::new();
    let mut wrote = false;
    let enc = if upper { HEXUPPER } else { HEXLOWER };
    loop {
        buf.clear();
        reader
            .by_ref()
            .take(if cols == 0 { 8192 } else { cols as u64 })
            .read_to_end(&mut buf)?;
        if buf.is_empty() {
            break;
        }
        wrote = true;
        if plain {
            write!(sink, "{}", enc.encode(&buf))?;
            if cols != 0 {
                writeln!(sink)?
            }
            continue;
        }
        let mut hex = String::new();
        for chunk in buf.chunks(group) {
            if !hex.is_empty() {
                hex.push(' ')
            }
            enc.encode_append(chunk, &mut hex)
        }
        let ascii: String = buf
            .iter()
            .map(|&b| {
                if (32..127).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        writeln!(
            sink,
            "{addr:08x}: {hex:width$}  {ascii}",
            width = cols * 2 + (cols - 1) / group
        )?;
        addr = addr
            .checked_add(buf.len() as u64)
            .ok_or("offset overflow")?;
    }
    if cols == 0 && wrote {
        writeln!(sink)?
    }
    sink.flush()?;
    Ok(0)
}
