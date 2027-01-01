use super::*;
use data_encoding::BASE32;
pub(super) fn base32(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-di] [-w COLS] [FILE]", tr(
        "按 RFC 4648 编码，默认从标准输入读取。\n  -d --decode 解码，-i --ignore-garbage 解码时忽略杂字符\n  -w --wrap 每行字符数，默认 76，0 不折行",
        "Encode RFC 4648 data from FILE or stdin.\n  -d --decode decode, -i --ignore-garbage skip non-alphabet bytes\n  -w --wrap columns per line, default 76, zero disables wrapping"),"-w 0 file.bin")? {
        return Ok(0);
    }
    let (mut decode, mut ignore, mut width) = (false, false, 76usize);
    let mut it = args.into_iter();
    let mut names = vec![];
    while let Some(a) = it.next() {
        if a == "--" {
            names.extend(it);
            break;
        }
        if let Some(v) = option(&a, "-w", "--wrap", &mut it)? {
            width = v.parse()?
        } else {
            match a.as_str() {
                "-d" | "--decode" => decode = true,
                "-i" | "--ignore-garbage" => ignore = true,
                "-di" | "-id" => {
                    decode = true;
                    ignore = true
                }
                s if s.starts_with('-') && s != "-" => {
                    return Err(format!("unsupported option {a}").into())
                }
                _ => names.push(a),
            }
        }
    }
    if names.len() > 1 {
        return Err("extra operand".into());
    }
    let mut r = input(&files(names)[0])?;
    if decode {
        let mut spec = BASE32.specification();
        spec.check_trailing_bits = false;
        let decoder = spec.encoding()?;
        let mut block = [0; 8];
        let mut n = 0;
        let mut bytes = [0; 5];
        for b in r.bytes() {
            let b = b?;
            if b == b'\n' || ignore && !(b.is_ascii_uppercase() || matches!(b, b'2'..=b'7' | b'='))
            {
                continue;
            }
            block[n] = b;
            n += 1;
            if n == 8 {
                match decoder.decode_mut(&block, &mut bytes) {
                    Ok(count) => out.write_all(&bytes[..count])?,
                    Err(_) => {
                        // GNU emits complete bytes preceding a malformed padding sequence.
                        let valid = block
                            .iter()
                            .take_while(|b| b.is_ascii_uppercase() || matches!(**b, b'2'..=b'7'))
                            .count();
                        block[valid..].fill(b'A');
                        decoder
                            .decode_mut(&block, &mut bytes)
                            .map_err(|_| "invalid input")?;
                        out.write_all(&bytes[..valid * 5 / 8])?;
                        return Err("invalid input".into());
                    }
                }
                n = 0;
            }
        }
        if n != 0 {
            return Err("invalid input".into());
        }
    } else {
        let mut buf = vec![0; 5 * 16384];
        let mut col = 0;
        loop {
            let mut n = 0;
            while n < buf.len() {
                let len = r.read(&mut buf[n..])?;
                if len == 0 {
                    break;
                }
                n += len
            }
            let encoded = BASE32.encode(&buf[..n]);
            let mut s = encoded.as_bytes();
            while !s.is_empty() {
                let take = if width == 0 {
                    s.len()
                } else {
                    s.len().min(width - col)
                };
                out.write_all(&s[..take])?;
                s = &s[take..];
                if width != 0 {
                    col += take;
                    if col == width {
                        out.write_all(b"\n")?;
                        col = 0
                    }
                }
            }
            if n < buf.len() {
                break;
            }
        }
        if col > 0 {
            out.write_all(b"\n")?
        }
    }
    Ok(0)
}

// POSIX cksum appends the length, least significant byte first.
const TABLE: [u32; 256] = {
    let mut tab = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut x = (i as u32) << 24;
        let mut j = 0;
        while j < 8 {
            x = if x >> 31 != 0 {
                (x << 1) ^ 0x04c11db7
            } else {
                x << 1
            };
            j += 1
        }
        tab[i] = x;
        i += 1;
    }
    tab
};
fn crc(mut r: Box<dyn BufRead>) -> Result<(u32, u64)> {
    let mut sum = 0u32;
    let mut len = 0u64;
    let mut update = |b: u8| sum = (sum << 8) ^ TABLE[((sum >> 24) as u8 ^ b) as usize];
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        for &b in buf {
            update(b)
        }
        let n = buf.len();
        len += n as u64;
        r.consume(n)
    }
    let mut n = len;
    while n > 0 {
        update(n as u8);
        n >>= 8
    }
    Ok((!sum, len))
}
pub(super) fn cksum(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args,
        out,
        name,
        "[-a crc] [FILE]...",
        tr(
            "输出 POSIX CRC、字节数和文件名。-a --algorithm 仅支持 crc。",
            "Print POSIX CRC, byte count and file name. -a --algorithm supports crc only.",
        ),
        "a.bin b.bin",
    )? {
        return Ok(0);
    }
    let mut names = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            names.extend(it);
            break;
        }
        if let Some(v) = option(&a, "-a", "--algorithm", &mut it)? {
            if v != "crc" {
                return Err("only crc is supported".into());
            }
        } else if a.starts_with('-') && a != "-" {
            return Err(format!("unsupported option {a}").into());
        } else {
            names.push(a)
        }
    }
    let explicit = !names.is_empty();
    let mut rc = 0;
    for file in files(names) {
        match input(&file).and_then(crc) {
            Ok((sum, len)) => {
                write!(out, "{sum} {len}")?;
                if explicit {
                    write!(out, " {file}")?
                }
                writeln!(out)?
            }
            Err(e) => {
                eprintln!("cksum: {e}");
                rc = 1
            }
        }
    }
    Ok(rc)
}
