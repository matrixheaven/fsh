use super::*;
use encoding_rs::GBK;

#[derive(Clone, Copy)]
enum Charset {
    Utf8,
    Le,
    Be,
    Gbk,
}

fn charset(label: &str) -> Result<Charset> {
    match label.to_ascii_uppercase().as_str() {
        "UTF-8" | "UTF8" => Ok(Charset::Utf8),
        "UTF-16LE" | "UTF16LE" => Ok(Charset::Le),
        "UTF-16BE" | "UTF16BE" => Ok(Charset::Be),
        "GBK" | "CP936" | "WINDOWS-936" => Ok(Charset::Gbk),
        _ => Err(format!("unsupported encoding: {label} (use -l)").into()),
    }
}
// Read one scalar, including any continuation bytes crossing a buffer boundary.
// Offsets always count source bytes, even for errors in the output charset.

fn convert(reader: impl BufRead, from: Charset, to: Charset, out: &mut dyn Write) -> Result {
    use Charset::*;
    let mut encoder = GBK.new_encoder();
    let mut decoder = GBK.new_decoder_without_bom_handling();
    let mut bytes = reader.bytes();
    let mut pos = 0u64;
    while let Some(first) = bytes.next() {
        let b = first?;
        let start = pos;
        pos += 1;
        let mut next = || -> Result<u8> {
            let byte = bytes
                .next()
                .ok_or_else(|| format!("incomplete sequence at byte {start}"))??;
            pos += 1;
            Ok(byte)
        };
        let bad = || format!("invalid sequence at byte {start}");
        let ch = match from {
            Utf8 if b < 128 => b as char,
            Utf8 => {
                let n = match b {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => return Err(bad().into()),
                };
                let mut buf = [b; 4];
                for item in &mut buf[1..n] {
                    *item = next()?;
                    if *item & 192 != 128 {
                        return Err(bad().into());
                    }
                }
                std::str::from_utf8(&buf[..n])
                    .map_err(|_| bad())?
                    .chars()
                    .next()
                    .unwrap()
            }
            Le | Be => {
                let unit = |a, b| {
                    if matches!(from, Le) {
                        u16::from_le_bytes([a, b])
                    } else {
                        u16::from_be_bytes([a, b])
                    }
                };
                let hi = unit(b, next()?);
                let value = if (0xd800..=0xdbff).contains(&hi) {
                    let lo = unit(next()?, next()?);
                    if !(0xdc00..=0xdfff).contains(&lo) {
                        return Err(bad().into());
                    }
                    0x10000 + ((hi as u32 - 0xd800) << 10) + (lo as u32 - 0xdc00)
                } else {
                    hi as u32
                };
                char::from_u32(value).ok_or_else(bad)?
            }
            Gbk if b < 128 => b as char,
            Gbk => {
                let mut buf = [b, 0];
                let n = match b {
                    128 => 1,
                    129..=254 => {
                        buf[1] = next()?;
                        if !matches!(buf[1],0x40..=0x7e|0x80..=0xfe) {
                            return Err(bad().into());
                        }
                        2
                    }
                    _ => return Err(bad().into()),
                };
                let mut decoded = [0u8; 8];
                let (status, read, written) =
                    decoder.decode_to_utf8_without_replacement(&buf[..n], &mut decoded, false);
                if !matches!(status, encoding_rs::DecoderResult::InputEmpty) || read != n {
                    return Err(bad().into());
                }
                std::str::from_utf8(&decoded[..written])?
                    .chars()
                    .next()
                    .ok_or_else(bad)?
            }
        };
        let mut buf = [0; 4];
        match to {
            Utf8 => out.write_all(ch.encode_utf8(&mut buf).as_bytes())?,
            Le | Be => {
                for u in ch.encode_utf16(&mut [0; 2]) {
                    let pair = if matches!(to, Le) {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    };
                    out.write_all(&pair)?
                }
            }
            Gbk if ch.is_ascii() => out.write_all(&[ch as u8])?,
            Gbk => {
                let mut encoded = [0u8; 8];
                let (status, read, written) = encoder.encode_from_utf8_without_replacement(
                    ch.encode_utf8(&mut buf),
                    &mut encoded,
                    false,
                );
                if !matches!(status, encoding_rs::EncoderResult::InputEmpty)
                    || read != ch.len_utf8()
                {
                    return Err(format!(
                        "U+{:04X} not representable in GBK at byte {start}",
                        ch as u32
                    )
                    .into());
                }
                out.write_all(&encoded[..written])?
            }
        }
    }
    Ok(())
}

pub fn run(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-f FROM] [-t TO] [-l] [FILE...]",
        tr(
            "严格转码。-f 输入编码，-t 输出编码，默认 UTF-8。-l 列出别名。\n  UTF-8、UTF-16LE、UTF-16BE、GBK。保留 BOM，不自动添加。错误报告从 0 开始的字节位置，已输出前缀保留。不支持 -c、//IGNORE。",
            "Strict conversion. -f source, -t destination, default UTF-8. -l lists aliases.\n  UTF-8, UTF-16LE, UTF-16BE, GBK. Preserve BOM, never add one. Errors report zero-based byte offsets and may leave a valid prefix. No -c or //IGNORE.",
        ), "-f GBK -t UTF-8 input.txt",
    )? {
        return Ok(0);
    }
    let (mut from, mut to) = (Charset::Utf8, Charset::Utf8);
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            paths.extend(it);
            break;
        }
        if a == "-l" || a == "--list" {
            writeln!(
                out,
                "UTF-8 UTF8\nUTF-16LE UTF16LE\nUTF-16BE UTF16BE\nGBK CP936 WINDOWS-936"
            )?;
            return Ok(0);
        }
        if let Some(v) = option(&a, "-f", "--from-code", &mut it)? {
            from = charset(&v)?
        } else if let Some(v) = option(&a, "-t", "--to-code", &mut it)? {
            to = charset(&v)?
        } else if a.starts_with('-') && a != "-" {
            return Err(format!("unsupported: {a}").into());
        } else {
            paths.push(a)
        }
    }
    for path in files(paths) {
        convert(input(&path)?, from, to, out).map_err(|e| {
            if e.is::<io::Error>() {
                e
            } else {
                format!("{path}: {e}").into()
            }
        })?
    }
    Ok(0)
}
