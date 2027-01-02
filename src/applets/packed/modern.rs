//! Independently linked stream codecs sharing the checked file transaction.
use super::*;
use std::io::Read;

fn zstandard(o: &Options, src: &mut dyn BufRead, dst: &mut dyn Write) -> Result {
    if o.decode {
        if src.fill_buf()?.is_empty() {
            return Err("empty Zstandard input".into());
        }
        let mut decoder = zstd::stream::read::Decoder::with_dictionary(src, &o.dictionary)?;
        decoder.window_log_max(o.limit.ilog2() + 10)?;
        io::copy(&mut decoder, dst)?;
    } else {
        let mut encoder =
            zstd::stream::Encoder::with_dictionary(dst, o.level as i32, &o.dictionary)?;
        encoder.include_checksum(o.checksum)?;
        if let Some(log) = o.window {
            encoder.window_log(log)?;
        }
        io::copy(src, &mut encoder)?;
        encoder.finish()?;
    }
    Ok(())
}

fn lz4_frame(o: &Options, src: &mut dyn BufRead, dst: &mut dyn Write) -> Result {
    use lz4_flex::frame::{BlockSize, FrameDecoder, FrameEncoder, FrameInfo};
    if o.decode {
        loop {
            // Each decoder stops at its end marker. Check every subsequent header
            // without assuming a pipe will deliver four bytes in a single read.
            let mut magic = [0; 4];
            src.read_exact(&mut magic)?;
            if magic != [4, 34, 77, 24] {
                return Err("expected a standard LZ4 frame (not a raw block)".into());
            }
            let mut frame = FrameDecoder::new(magic.as_slice().chain(&mut *src));
            io::copy(&mut frame, dst)?;
            if src.fill_buf()?.is_empty() {
                break;
            }
        }
    } else {
        let info = FrameInfo::new()
            .block_size(BlockSize::Max256KB)
            .content_checksum(o.checksum);
        let mut encoder = FrameEncoder::with_frame_info(info, dst);
        io::copy(src, &mut encoder)?;
        encoder.finish().map_err(io::Error::from)?;
    }
    Ok(())
}

fn br(o: &Options, mut src: &mut dyn BufRead, mut dst: &mut dyn Write) -> Result {
    use brotli::{BrotliResult::*, BrotliState, HeapAlloc};
    if !o.decode {
        let params = brotli::enc::BrotliEncoderParams {
            quality: o.level as i32,
            lgwin: o.window.unwrap_or(22) as i32,
            ..Default::default()
        };
        brotli::BrotliCompress(&mut src, &mut dst, &params)?;
        return Ok(());
    }
    // Strict RFC 7932 windows only. Stop at exactly one complete stream,
    // including when the last read ends on an output-buffer boundary.
    let mut state = BrotliState::new_strict(
        HeapAlloc::default(),
        HeapAlloc::default(),
        HeapAlloc::default(),
    );
    let mut buf = [0; 65536];
    let mut total = 0;
    let mut drain = false;
    loop {
        let data = if drain { &[][..] } else { src.fill_buf()? };
        let mut left = data.len();
        let (mut consumed, mut written, mut space) = (0, 0, buf.len());
        let result = brotli::BrotliDecompressStream(
            &mut left,
            &mut consumed,
            data,
            &mut space,
            &mut written,
            &mut buf,
            &mut total,
            &mut state,
        );
        if !drain {
            src.consume(consumed)
        }
        dst.write_all(&buf[..written])?;
        match result {
            ResultSuccess if src.fill_buf()?.is_empty() => return Ok(()),
            ResultSuccess => return Err("trailing data after Brotli stream".into()),
            ResultFailure => return Err("invalid Brotli stream".into()),
            NeedsMoreInput if !drain && consumed == 0 => {
                return Err("truncated Brotli stream".into())
            }
            NeedsMoreInput => drain = false,
            NeedsMoreOutput => drain = true,
        }
    }
}

fn number(s: &str, min: u32, max: u32) -> Result<u32> {
    let v = s.parse::<u32>()?;
    if !(min..=max).contains(&v) {
        return Err(format!("expected {min}..{max}").into());
    }
    Ok(v)
}

fn command(
    name: &str,
    args: Vec<String>,
    out: &mut dyn Write,
    suffix: &'static str,
    filter: Filter,
    details: &str,
) -> Result<i32> {
    let mut o = Options::new(name, suffix);
    let z = suffix == ".zst";
    let b = suffix == ".br";
    o.keep = true;
    o.level = if z { 3 } else { 5 };
    let mode = match name {
        "unzstd" => tr("默认解压。", "Decode by default."),
        "zstdcat" => tr("仅解压到标准输出。", "Decode to stdout only."),
        _ => tr("默认压缩。", "Compress by default."),
    };
    let common = tr(
        "  -d --decompress 解压，-t --test 验证，-c --stdout 写标准输出，- 读取标准输入。\n  默认保留输入（-k），-f 覆盖普通文件。管道报错前可能已有输出。",
        "  -d --decompress, -t --test validate, -c --stdout, - reads stdin.\n  Keep input by default (-k). -f replaces regular files. Pipes can emit a prefix before failure.",
    );
    if help(
        &args,
        out,
        name,
        "[OPTION...] [FILE...]",
        &format!("{suffix} · {mode}\n{common}\n{details}"),
        &format!("-dc data{suffix} > data"),
    )? {
        return Ok(0);
    }
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            paths.extend(it);
            break;
        }
        if a == "-" || !a.starts_with('-') {
            paths.push(a);
            continue;
        }
        let mut value = |key: &str| -> Result<String> {
            if a == key {
                return it.next().ok_or("missing option value".into());
            }
            let tail = &a[key.len()..];
            Ok(tail.strip_prefix('=').unwrap_or(tail).into())
        };
        match a.as_str() {
            "-D" if z => {
                let mut data = vec![];
                File::open(value("-D")?)?
                    .take((8 << 20) + 1)
                    .read_to_end(&mut data)?;
                if data.is_empty() || data.len() > 8 << 20 {
                    return Err("dictionary must be 1 byte to 8 MiB".into());
                }
                o.dictionary = data.into();
            }
            "-T1" | "--single-thread" if z => {}
            s if z && (s.starts_with("-T") || s.starts_with("--threads")) => {
                return Err("only one thread supported (-T1)".into())
            }
            s if z && (s.starts_with("-M") || s.starts_with("--memory=")) => {
                o.limit = memory(&value(if s.starts_with("-M") {
                    "-M"
                } else {
                    "--memory"
                })?)?;
                if o.limit > 128 * 1024 || !o.limit.is_power_of_two() {
                    return Err("expected a power of two up to 128MiB".into());
                }
            }
            s if z && s.starts_with("--long=") => {
                o.window = Some(number(&value("--long")?, 10, 27)?)
            }
            "--check" if !b => o.checksum = true,
            "--no-check" if !b => o.checksum = false,
            s if b && (s.starts_with("-q") || s.starts_with("--quality=")) => {
                o.level = number(
                    &value(if s.starts_with("-q") {
                        "-q"
                    } else {
                        "--quality"
                    })?,
                    0,
                    11,
                )?
            }
            s if b && (s.starts_with("-w") || s.starts_with("--lgwin=")) => {
                o.window = Some(number(
                    &value(if s.starts_with("-w") { "-w" } else { "--lgwin" })?,
                    10,
                    24,
                )?)
            }
            "--keep" | "-k" => {}
            "--stdout" => o.stdout = true,
            "--test" => {
                o.test = true;
                o.decode = true
            }
            "--decompress" => o.decode = true,
            "--force" => o.force = true,
            s if z && s[1..].bytes().all(|v| v.is_ascii_digit()) => {
                o.level = number(&s[1..], 1, 19)?
            }
            _ => {
                let mut digit = false;
                for flag in a[1..].chars() {
                    match flag {
                        'c' => o.stdout = true,
                        'd' => o.decode = true,
                        't' => {
                            o.test = true;
                            o.decode = true
                        }
                        'k' => {}
                        'f' => o.force = true,
                        '0'..='9' if (b || z && flag != '0') && !digit => {
                            o.level = flag as u32 - '0' as u32;
                            digit = true
                        }
                        _ => return Err(format!("unsupported: {a}").into()),
                    }
                }
            }
        }
    }
    execute(name, paths, o, out, filter)
}

pub fn zst(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if !matches!(name, "zstd" | "unzstd" | "zstdcat") {
        return Err("select zstd, unzstd or zstdcat".into());
    }
    let details = tr(
        "  -1 至 -19（默认 3），-D 字典文件（最多 8 MiB），-T1 单线程。\n  --long=N 窗口指数 10–27，-M128MiB 解码窗口上限。支持拼接帧，--[no-]check 控制写入校验和。",
        "  -1 to -19 (default 3), -D DICT (up to 8 MiB), -T1 only.\n  --long=N window log 10–27, -M128MiB decode window limit. Concatenated frames, --[no-]check on write.",
    );
    command(name, args, out, ".zst", zstandard, details)
}
pub fn lz4(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let details = tr(
        "  标准帧，可拼接。--check（默认）或 --no-check 写入时控制内容校验。不支持原始块、旧帧、字典或等级。",
        "  Standard frames including concatenation. --check (default) or --no-check on write. No raw blocks, legacy, dictionaries or levels.",
    );
    command(name, args, out, ".lz4", lz4_frame, details)
}
pub fn brotli_cmd(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let details = tr(
        "  -q N / --quality=N 等级 0–11（默认 5），-w N / --lgwin=N 窗口指数 10–24（默认 22）。单流，无校验和。",
        "  -q N / --quality=N 0–11 (default 5), -w N / --lgwin=N 10–24 (default 22). One stream, no checksum.",
    );
    command(name, args, out, ".br", br, details)
}
