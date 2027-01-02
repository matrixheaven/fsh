//! Stream filters with independent dispatch for each optional image.
use super::{gzip, metadata};
use crate::{
    extra::{files, help, input},
    messages::tr,
};
use fsh_runtime::files::{file_id_nlink, file_id_of_file};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, IsTerminal, Seek, Write},
    path::Path,
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
pub mod modern;
type Filter = fn(&Options, &mut dyn BufRead, &mut dyn Write) -> Result;

#[derive(Clone)]
struct Options {
    suffix: &'static str,
    decode: bool,
    stdout: bool,
    test: bool,
    keep: bool,
    force: bool,
    level: u32,
    limit: u32,
    dictionary: std::sync::Arc<[u8]>,
    checksum: bool,
    window: Option<u32>,
}
impl Options {
    fn new(name: &str, suffix: &'static str) -> Self {
        Self {
            suffix,
            decode: name.starts_with("un") || name.starts_with("bun") || name.ends_with("cat"),
            stdout: name.ends_with("cat"),
            test: false,
            keep: false,
            force: false,
            level: if suffix == ".bz2" { 9 } else { 6 },
            limit: 128 * 1024,
            dictionary: Default::default(),
            checksum: true,
            window: None,
        }
    }
}

fn lz(o: &Options, src: &mut dyn BufRead, dst: &mut dyn Write) -> Result {
    use lzma_rust2::{LzmaOptions, LzmaReader, LzmaWriter, XzOptions, XzReader, XzWriter};
    let legacy = o.suffix == ".lzma";
    if o.decode {
        if legacy {
            let mut reader = LzmaReader::new_mem_limit(&mut *src, o.limit, None)?;
            reader.set_relaxed_end_condition(false);
            io::copy(&mut reader, dst)?;
            // The decoder may have read past the end marker into the next stream.
            let (tail, buffered) = reader.into_parts();
            if !buffered.is_empty() || !tail.fill_buf()?.is_empty() {
                return Err("trailing data after single LZMA stream".into());
            }
        } else {
            io::copy(&mut XzReader::new_mem_limit(src, true, o.limit), dst)?;
        }
    } else {
        let options = LzmaOptions::with_preset(o.level);
        if options.get_memory_usage() > o.limit {
            return Err(
                "encoder exceeds memory limit, lower the preset or raise --memlimit".into(),
            );
        }
        if legacy {
            let mut writer = LzmaWriter::new_use_header(dst, &options, None)?;
            io::copy(src, &mut writer)?;
            writer.finish()?;
        } else {
            let mut writer = XzWriter::new(dst, XzOptions::with_preset(o.level))?;
            io::copy(src, &mut writer)?;
            writer.finish()?;
        }
    }
    Ok(())
}

fn bzip(o: &Options, src: &mut dyn BufRead, dst: &mut dyn Write) -> Result {
    if o.decode {
        if src.fill_buf()?.is_empty() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "empty bzip2 input").into());
        }
        io::copy(&mut bzip2::bufread::MultiBzDecoder::new(src), dst)?;
    } else {
        let mut writer = bzip2::write::BzEncoder::new(dst, bzip2::Compression::new(o.level));
        io::copy(src, &mut writer)?;
        writer.finish()?;
    }
    Ok(())
}

pub fn xz(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let suffix = match name {
        "xz" | "unxz" | "xzcat" => ".xz",
        "lzma" | "unlzma" | "lzcat" => ".lzma",
        _ => return Err("select xz or lzma".into()),
    };
    run(name, args, out, suffix, lz)
}

pub fn bz(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if !matches!(name, "bzip2" | "bunzip2" | "bzcat") {
        return Err("select bzip2".into());
    }
    run(name, args, out, ".bz2", bzip)
}

pub fn zcat(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(
        &args,
        out,
        name,
        "[FILE...]",
        tr(
            "逐个解压 gzip 文件的所有成员到标准输出，保留源文件。- 读取标准输入。不支持其他格式。",
            "Stream all gzip members to stdout, keeping files. Use - for stdin. Other formats are unsupported.",
        ),
        "a.gz b.gz > combined",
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
        if a.starts_with('-') && a != "-" {
            return Err(format!("unsupported: {a}").into());
        }
        paths.push(a)
    }
    for p in files(paths) {
        let mut decoder = flate2::bufread::MultiGzDecoder::new(input(&p)?);
        io::copy(&mut decoder, out)?;
    }
    Ok(0)
}

fn memory(arg: &str) -> Result<u32> {
    let i = arg.find(|c: char| !c.is_ascii_digit()).unwrap_or(arg.len());
    let scale = match &arg[i..] {
        "" | "B" => 1,
        "K" | "KiB" => 1024,
        "M" | "MiB" => 1048576,
        "G" | "GiB" => 1073741824,
        _ => return Err("expected bytes, KiB, MiB or GiB".into()),
    };
    let bytes = arg[..i]
        .parse::<u64>()?
        .checked_mul(scale)
        .ok_or("memory limit overflow")?;
    if !(1024..=1073741824).contains(&bytes) {
        return Err("memory limit must be 1 KiB to 1 GiB".into());
    }
    Ok((bytes / 1024) as u32)
}

fn run(
    name: &str,
    args: Vec<String>,
    out: &mut dyn Write,
    suffix: &'static str,
    filter: Filter,
) -> Result<i32> {
    let mut o = Options::new(name, suffix);
    let bz = suffix == ".bz2";
    let mode = if o.stdout {
        tr("仅解压到标准输出", "decode to stdout only")
    } else if o.decode {
        tr("默认解压", "decompress by default")
    } else {
        tr("默认压缩", "compress by default")
    };
    let details = format!("{suffix} · {mode}\n{}\n{}",
        tr(
            "  -d --decompress 解压，-z --compress 压缩，-t --test 检查（不写文件）\n  -c --stdout 输出到管道，-k --keep 保留源文件，-f --force 覆盖普通文件。\n  文件模式成功后默认删除源文件。管道报错前可能已有输出。cat 别名禁止压缩。",
            "  -d --decompress, -z --compress, -t --test validate only\n  -c --stdout, -k --keep input, -f --force replace regular files.\n  File mode removes input after success. Pipes may contain a prefix on failure. Cat aliases never compress."),
        if bz {tr("  -1 到 -9 设置块大小（100 到 900 kB）。支持拼接。数据损坏退出 2。","  -1 to -9 select 100 to 900 kB blocks. Concatenation supported. Corrupt data exits 2.")}
        else {tr("  -0 到 -9 设置等级。-M / --memlimit=128MiB 限制编解码估算内存，最高 1GiB。XZ 支持拼接，旧 LZMA 仅单流且无校验和。","  -0 to -9 preset. -M / --memlimit=128MiB limits estimated codec memory, max 1GiB. XZ supports concatenation. Legacy LZMA is single-stream without checksums.")});
    if help(
        &args,
        out,
        name,
        "[OPTION...] [FILE...]",
        &details,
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
        if !bz && (a == "-M" || a == "--memlimit") {
            o.limit = memory(&it.next().ok_or("missing memory limit")?)?;
            continue;
        }
        if let Some(v) = a
            .strip_prefix("--memlimit=")
            .or_else(|| a.strip_prefix("-M"))
        {
            if bz {
                return Err("unsupported memory limit".into());
            }
            o.limit = memory(v)?;
            continue;
        }
        let opts = match a.as_str() {
            "--stdout" => "c",
            "--keep" => "k",
            "--force" => "f",
            "--decompress" => "d",
            "--compress" => "z",
            "--test" => "t",
            _ => &a[1..],
        };
        for c in opts.chars() {
            match c {
                'c' => o.stdout = true,
                'k' => o.keep = true,
                'f' => o.force = true,
                't' => {
                    o.test = true;
                    o.decode = true
                }
                'd' => o.decode = true,
                'z' if !name.ends_with("cat") && !o.test => o.decode = false,
                '0'..='9' if !bz || c != '0' => o.level = c as u32 - '0' as u32,
                _ => return Err(format!("unsupported: {a}").into()),
            }
        }
    }
    execute(name, paths, o, out, filter)
}

fn execute(
    name: &str,
    paths: Vec<String>,
    o: Options,
    out: &mut dyn Write,
    filter: Filter,
) -> Result<i32> {
    let bz = o.suffix == ".bz2";
    let mut rc = 0;
    for p in files(paths) {
        if let Err(e) = process(&o, &p, out, filter) {
            if e.downcast_ref::<io::Error>().is_some_and(|e| {
                matches!(
                    e.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::Interrupted
                )
            }) {
                return Err(e);
            }
            eprintln!("{name}: {p}: {e}");
            rc = rc.max(
                if bz
                    && o.decode
                    && e.downcast_ref::<io::Error>().is_some_and(|e| {
                        matches!(
                            e.kind(),
                            io::ErrorKind::InvalidData
                                | io::ErrorKind::UnexpectedEof
                                | io::ErrorKind::InvalidInput
                        )
                    })
                {
                    2
                } else {
                    1
                },
            );
        }
    }
    Ok(rc)
}
// Compare the complete staged stream to the source without holding it in memory.
// Legacy LZMA has no checksum, so merely decoding it is insufficient.
struct Compare<'a>(&'a mut dyn BufRead);
impl Write for Compare<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let buf = self.0.fill_buf()?;
        let n = buf.len().min(bytes.len());
        if n == 0 && !bytes.is_empty() || buf[..n] != bytes[..n] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "compressed stream differs from input",
            ));
        }
        self.0.consume(n);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn process(o: &Options, p: &str, out: &mut dyn Write, filter: Filter) -> Result {
    if o.test || o.stdout || p == "-" {
        if !o.test && !o.decode && !o.force && io::stdout().is_terminal() {
            return Err("refusing compressed output to terminal".into());
        }
        let mut r = input(p)?;
        return if o.test {
            filter(o, &mut r, &mut io::sink())
        } else {
            filter(o, &mut r, out)
        };
    }
    let path = Path::new(p);
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid file name")?;
    let name = if o.decode {
        base.strip_suffix(o.suffix)
            .ok_or("unexpected suffix")?
            .to_string()
    } else {
        if base.ends_with(o.suffix) {
            return Err("already compressed".into());
        }
        format!("{base}{}", o.suffix)
    };
    if !gzip::safe_base(&name) || !gzip::safe_base(base) {
        return Err("unsafe file name".into());
    }
    let parent = fs::canonicalize(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    let source = parent.join(base);
    let dest = parent.join(name);
    let identity = |path: &Path| -> Result<_> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() || metadata::is_reparse(&meta) {
            return Err("expected regular file without links".into());
        }
        let (dev, ino, n) = file_id_nlink(path, false).ok_or("cannot identify file")?;
        if n != 1 {
            return Err("refusing hard-linked file".into());
        }
        Ok(((dev, ino), meta.len(), meta.modified()?))
    };
    let original = identity(&source)?;
    let previous = match fs::symlink_metadata(&dest) {
        Ok(_) if !o.force => return Err("destination exists (use -f)".into()),
        Ok(_) => {
            let old = identity(&dest)?;
            if old.0 == original.0 {
                return Err("same file".into());
            }
            Some(old)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let f = File::open(&source)?;
    if file_id_of_file(&f) != Some(original.0) {
        return Err("source changed".into());
    }
    let (stage, mut file) = gzip::prepare(&parent, &dest, previous.is_some(), false)?;
    let mut reader = BufReader::with_capacity(65536, f);
    {
        let mut writer = BufWriter::with_capacity(65536, &mut file);
        filter(o, &mut reader, &mut writer)?;
        writer.flush()?;
    }
    if !o.decode {
        file.rewind()?;
        let mut check = o.clone();
        check.decode = true;
        reader.rewind()?;
        filter(
            &check,
            &mut BufReader::new(&mut file),
            &mut Compare(&mut reader),
        )?;
        if !reader.fill_buf()?.is_empty() {
            return Err("short compressed stream".into());
        }
    }
    file.set_modified(original.2)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(
            reader.get_ref().metadata()?.permissions().mode() & 0o777,
        ))?;
    }
    file.sync_all()?;
    drop(reader);
    if identity(&source)? != original {
        return Err("source changed".into());
    }
    if let Some(old) = previous {
        if identity(&dest)? != old {
            return Err("destination changed".into());
        }
    }
    gzip::publish(stage, file, &dest, previous.is_some())?;
    if !o.keep {
        if identity(&source)? != original {
            return Err("source changed; kept".into());
        }
        fs::remove_file(source)?
    }
    Ok(())
}

#[test]
fn staged_failure_preserves_both_files() {
    fn fail(_: &Options, _: &mut dyn BufRead, out: &mut dyn Write) -> Result {
        out.write_all(&[0; 70000])?;
        Err(io::Error::from(io::ErrorKind::StorageFull).into())
    }
    let dir = std::env::temp_dir().join(crate::shell::random_alnum(16));
    fs::create_dir(&dir).unwrap();
    for suffix in [".xz", ".lzma", ".bz2", ".zst", ".lz4", ".br"] {
        let mut o = Options::new("test", suffix);
        o.force = true;
        let src = dir.join("source");
        let dst = dir.join(format!("source{suffix}"));
        fs::write(&src, b"input").unwrap();
        fs::write(&dst, b"old").unwrap();
        let err = process(&o, src.to_str().unwrap(), &mut io::sink(), fail).unwrap_err();
        assert_eq!(
            err.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::StorageFull
        );
        assert_eq!(fs::read(&src).unwrap(), b"input");
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_file(src).unwrap();
        fs::remove_file(dst).unwrap();
    }
    fs::remove_dir(dir).unwrap()
}
