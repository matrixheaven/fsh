use super::*;
const SAMPLE: usize = 65536;
type Kind = (&'static str, &'static str, &'static str);
const DATA: Kind = ("data", "application/octet-stream", "binary");

fn printable(c: char) -> bool {
    !c.is_control() || matches!(c, '\r' | '\n' | '\t' | '\x0c' | '\x08')
}

fn identify(b: &[u8], more: bool) -> Kind {
    if b.is_empty() {
        return ("empty", "inode/x-empty", "binary");
    }
    for &(sig, label, mime) in &[
        (&b"\x89PNG\r\n\x1a\n"[..], "PNG image data", "image/png"),
        (b"\xff\xd8\xff", "JPEG image data", "image/jpeg"),
        (b"GIF87a", "GIF image data", "image/gif"),
        (b"GIF89a", "GIF image data", "image/gif"),
        (b"\x1f\x8b\x08", "gzip compressed data", "application/gzip"),
        (b"PK\x03\x04", "Zip archive data", "application/zip"),
        (b"PK\x05\x06", "Zip archive data", "application/zip"),
        (b"\xfd7zXZ\0", "XZ compressed data", "application/x-xz"),
        (
            b"7z\xbc\xaf\x27\x1c",
            "7-zip archive data",
            "application/x-7z-compressed",
        ),
        (
            b"\x28\xb5\x2f\xfd",
            "Zstandard compressed data",
            "application/zstd",
        ),
        (b"%PDF-", "PDF document", "application/pdf"),
    ] {
        if b.starts_with(sig) {
            return (label, mime, "binary");
        }
    }
    if b.starts_with(b"BZh") && matches!(b.get(3), Some(b'1'..=b'9')) {
        return ("bzip2 compressed data", "application/x-bzip2", "binary");
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return ("Web/P image", "image/webp", "binary");
    }
    if b.starts_with(b"BM") && b.len() >= 26 && b[6..10] == [0; 4] {
        return ("PC bitmap", "image/bmp", "binary");
    }
    if b.get(257..263) == Some(b"ustar\0") || b.get(257..263) == Some(b"ustar ") {
        return ("POSIX tar archive", "application/x-tar", "binary");
    }
    if b.starts_with(b"MZ") && b.len() >= 64 {
        let off = u32::from_le_bytes(b[60..64].try_into().unwrap()) as usize;
        if off >= 64 && off <= b.len() - 26 && b[off..].starts_with(b"PE\0\0") {
            let label = match &b[off + 24..off + 26] {
                [11, 1] => "PE32 executable",
                [11, 2] => "PE32+ executable",
                _ => return DATA,
            };
            return (
                label,
                "application/vnd.microsoft.portable-executable",
                "binary",
            );
        }
    }
    if b.starts_with(b"\xff\xfe") || b.starts_with(b"\xfe\xff") {
        let le = b[0] == 255;
        if b.len() % 2 != 0 {
            return DATA;
        }
        let mut units = b[2..].chunks_exact(2).map(|p| {
            if le {
                u16::from_le_bytes([p[0], p[1]])
            } else {
                u16::from_be_bytes([p[0], p[1]])
            }
        });
        if more && matches!(units.clone().next_back(), Some(0xd800..=0xdbff)) {
            units.next_back();
        }
        if !char::decode_utf16(units).all(|v| v.is_ok_and(printable)) {
            return DATA;
        }
        return if le {
            (
                "Unicode text, UTF-16, little-endian",
                "text/plain",
                "utf-16le",
            )
        } else {
            ("Unicode text, UTF-16, big-endian", "text/plain", "utf-16be")
        };
    }
    let text = match std::str::from_utf8(b) {
        Ok(s) => s,
        _ => return DATA,
    };
    if !text.chars().all(printable) {
        DATA
    } else if text.is_ascii() {
        ("ASCII text", "text/plain", "us-ascii")
    } else if b.starts_with(b"\xef\xbb\xbf") {
        ("Unicode text, UTF-8 (with BOM) text", "text/plain", "utf-8")
    } else {
        ("Unicode text, UTF-8 text", "text/plain", "utf-8")
    }
}

fn probe(path: &str) -> Result<Kind> {
    if path != "-" && std::path::Path::new(path).is_dir() {
        return Ok(("directory", "inode/directory", "binary"));
    }
    let mut b = vec![];
    // Keep a short lookahead to validate a UTF-8 sequence crossing the sample boundary.
    input(path)?.take(SAMPLE as u64 + 4).read_to_end(&mut b)?;
    let mut end = b.len().min(SAMPLE);
    if end == SAMPLE && !b.starts_with(b"\xff\xfe") && !b.starts_with(b"\xfe\xff") {
        while end < b.len() && end < SAMPLE + 3 && b[end] & 0xc0 == 0x80 {
            end += 1;
        }
    }
    Ok(identify(&b[..end], b.len() > end))
}

pub fn run(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args, out, name, "[-b] [-i | --mime-type | --mime-encoding] FILE...",
        tr(
            "按前 64 KiB 的内容判断文件，- 读取标准输入。未知类型返回 data。\n  -b 省略名称，-i 显示 MIME 和编码，--mime-type 仅类型，--mime-encoding 仅编码。没有外部规则库，不验证完整性。",
            "Inspect the first 64 KiB. Use - for stdin. Unknown content returns data.\n  -b omit names, -i MIME and charset, --mime-type type only, --mime-encoding charset only. No magic database or integrity check.",
        ), "-b --mime-type image.bin",
    )? {
        return Ok(0);
    }
    let (mut brief, mut mime, mut enc) = (false, false, false);
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--" => {
                paths.extend(it);
                break;
            }
            "-b" | "--brief" => brief = true,
            "-i" | "--mime" => {
                mime = true;
                enc = true
            }
            "-bi" | "-ib" => {
                mime = true;
                enc = true;
                brief = true
            }
            "--mime-type" => mime = true,
            "--mime-encoding" => enc = true,
            _ if a.starts_with('-') && a != "-" => return Err(format!("unsupported: {a}").into()),
            _ => paths.push(a),
        }
    }
    if paths.is_empty() {
        return Err("missing file (use - for stdin)".into());
    }
    let mut rc = 0;
    for path in paths {
        match probe(&path) {
            Ok((label, kind, charset)) => {
                if !brief {
                    write!(out, "{}: ", if path == "-" { "/dev/stdin" } else { &path })?
                }
                if mime && enc {
                    writeln!(out, "{kind}; charset={charset}")?
                } else {
                    writeln!(
                        out,
                        "{}",
                        if mime {
                            kind
                        } else if enc {
                            charset
                        } else {
                            label
                        }
                    )?
                }
            }
            Err(e) => {
                eprintln!("file: {path}: {e}");
                rc = 1
            }
        }
    }
    Ok(rc)
}
