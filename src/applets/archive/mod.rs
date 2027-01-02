//! Optional archive payload. No shell dispatch and no child processes.
use super::{gzip, metadata};
use crate::{
    extra::{help, input},
    messages::tr,
};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};
mod formats;
mod tree;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
static CANCEL: AtomicBool = AtomicBool::new(false);
fn check() -> io::Result<()> {
    if CANCEL.load(Ordering::Relaxed) {
        Err(io::Error::other("cancelled"))
    } else {
        Ok(())
    }
}
#[cfg(windows)]
unsafe extern "system" fn cancel(event: u32) -> i32 {
    if event > 1 {
        return 0;
    }
    CANCEL.store(true, Ordering::Relaxed);
    1
}
#[cfg(unix)]
extern "C" fn cancel(_: libc::c_int) {
    CANCEL.store(true, Ordering::Relaxed)
}
fn transfer(r: &mut dyn Read, w: &mut dyn Write, limit: u64) -> io::Result<u64> {
    let mut buf = [0; 65536];
    let mut n = 0;
    loop {
        check()?;
        let got = r.read(&mut buf)?;
        if got == 0 {
            return Ok(n);
        }
        n += got as u64;
        if n > limit {
            return Err(io::Error::other("archive size limit exceeded"));
        }
        w.write_all(&buf[..got])?;
    }
}
#[derive(Clone, Copy)]
enum Policy {
    Ask,
    Skip,
    Fail,
    Replace,
}
struct Options {
    op: char,
    file: String,
    dir: PathBuf,
    codec: char,
    policy: Policy,
    inputs: Vec<String>,
    recursive: bool,
}
fn parse(cmd: &str, args: Vec<String>) -> Result<Options> {
    let mut o = Options {
        op: match cmd {
            "zip" => 'c',
            "unzip" => 'x',
            _ => '-',
        },
        file: String::new(),
        dir: ".".into(),
        codec: '-',
        policy: if cmd == "unzip" {
            Policy::Ask
        } else {
            Policy::Fail
        },
        inputs: vec![],
        recursive: cmd != "zip",
    };
    let mut it = args.into_iter();
    if cmd == "7z" {
        o.op = match it.next().as_deref() {
            Some("a") => 'c',
            Some("x") => 'x',
            Some("t") => 't',
            Some("l") => 'l',
            _ => return Err("expected a/l/t/x; passwords and volumes unsupported".into()),
        }
    }
    let mut flags = true;
    while let Some(s) = it.next() {
        if flags && s == "--" {
            flags = false;
            continue;
        }
        if flags && s.starts_with('-') && s != "-" {
            match (cmd, s.as_str()) {
                ("tar", "-C") | ("unzip", "-d") => {
                    o.dir = it.next().ok_or("directory required")?.into()
                }
                ("tar", "--zstd") if o.codec == '-' => o.codec = 's',
                ("tar", _) => {
                    for f in s[1..].chars() {
                        match f {
                            'c' | 'x' | 't' if o.op == '-' => o.op = if f == 't' { 'l' } else { f },
                            'z' | 'j' | 'J' if o.codec == '-' => o.codec = f,
                            'f' if o.file.is_empty() => {
                                o.file = it.next().ok_or("missing archive")?
                            }
                            _ => return Err("unsupported tar flag".into()),
                        }
                    }
                }
                ("zip", "-r") => o.recursive = true,
                ("unzip", "-l") => o.op = 'l',
                ("unzip", "-t") => o.op = 't',
                ("unzip", "-o") => o.policy = Policy::Replace,
                ("unzip", "-n") => o.policy = Policy::Skip,
                ("7z", v) if v.starts_with("-o") && v.len() > 2 => o.dir = v[2..].into(),
                _ => {
                    return Err(
                        "unsupported option; encryption, passwords and volumes unsupported".into(),
                    )
                }
            }
        } else if cmd != "tar" && o.file.is_empty() {
            o.file = s
        } else {
            o.inputs.push(s)
        }
    }
    if o.op == '-' || o.file.is_empty() || ((o.op == 'c') == o.inputs.is_empty()) {
        return Err("invalid operands; see --help".into());
    }
    if o.file.ends_with(".001") || o.file.ends_with(".z01") {
        return Err("split archive unsupported".into());
    }
    if cmd == "tar" && o.op == 'c' && o.codec == '-' {
        o.codec = match Path::new(&o.file).extension().and_then(|v| v.to_str()) {
            Some("zst" | "tzst") => 's',
            Some("gz" | "tgz") => 'z',
            Some("xz" | "txz") => 'J',
            Some("bz2" | "tbz2") => 'j',
            _ => '-',
        };
    }
    Ok(o)
}
struct Source {
    path: PathBuf,
    name: String,
    meta: fs::Metadata,
}
fn collect(o: &Options, n: &mut tree::Names, v: &mut Vec<Source>, name: &str) -> Result {
    let raw = name.replace('\\', "/");
    if raw.starts_with('/')
        || raw
            .split('/')
            .any(|x| x != "." && !x.is_empty() && !gzip::safe_base(x))
    {
        return Err("expected relative input under working directory".into());
    }
    let mut path = o.dir.clone();
    for part in raw.split('/').filter(|s| !s.is_empty() && *s != ".") {
        path.push(part);
        tree::inspect(&path)?;
    }
    let meta = tree::inspect(&path)?.ok_or("missing input")?;
    let dir = meta.is_dir();
    if !dir && !meta.is_file() {
        return Err("unsupported input type".into());
    }
    let name = n.add(name, dir, if dir { 0 } else { meta.len() })?;
    if !name.is_empty() {
        v.push(Source {
            path: path.clone(),
            name: name.clone(),
            meta,
        })
    }
    if dir {
        if !o.recursive {
            return Err("use zip -r for directories".into());
        }
        for child in fs::read_dir(path)? {
            let child = child?
                .file_name()
                .into_string()
                .map_err(|_| "non UTF-8 name")?;
            collect(
                o,
                n,
                v,
                &if name.is_empty() {
                    child
                } else {
                    format!("{name}/{child}")
                },
            )?;
        }
    }
    Ok(())
}
pub fn run(cmd: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let (usage, description, example) = match cmd {
        "tar" => (
            "[--zstd] -[ctx][zJj]f ARCHIVE [-C DIR] [PATH ...]",
            tr(
                "创建、列出或解包。- 表示标准流，z/J/j 对应 gzip/xz/bzip2，--zstd 或 .tar.zst 使用 Zstandard。仅恢复指向包内先前普通文件的硬链接，拒绝覆盖。",
                "Create/list/extract. Use - for streams, z/J/j for gzip/xz/bzip2, --zstd or .tar.zst for Zstandard. Only hard links to earlier regular members. No overwrite.",
            ),
            "-cf app.tar.gz -C src .",
        ),
        "zip" => (
            "[-r] ARCHIVE [PATH ...]",
            tr(
                "新建 ZIP，-r 递归。拒绝更新、加密和分卷。",
                "Create a new ZIP. -r recurses. No updates, encryption or volumes.",
            ),
            "-r files.zip src",
        ),
        "unzip" => (
            "[-l|-t] [-o|-n] ARCHIVE [-d DIR]",
            tr(
                "列出、测试或解包。-o 覆盖，-n 跳过。仅存储和 Deflate，拒绝加密和分卷。",
                "List, test or extract. -o replaces, -n skips. Store/Deflate only. No encryption or volumes.",
            ),
            "files.zip -d out",
        ),
        _ => (
            "a|l|t|x ARCHIVE [-oDIR] [PATH ...]",
            tr(
                "新建、列出、测试或解包 7z。不支持口令、分卷、更新或覆盖。",
                "Create, list, test or extract 7z. No passwords, volumes, updates or overwrite.",
            ),
            "x files.7z -oout",
        ),
 };
    if help(&args, out, cmd, usage, description, example)? {
        return Ok(0);
    }
    if !matches!(cmd, "tar" | "zip" | "unzip" | "7z") {
        return Err("use tar, zip, unzip or 7z".into());
    }
    let o = parse(cmd, args)?;
    #[cfg(windows)]
    if unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(cancel), 1) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGINT, cancel as *const () as libc::sighandler_t);
    }
    let result = execute(cmd, o, out);
    if CANCEL.load(Ordering::Relaxed) && result.is_err() {
        eprintln!("{cmd}: {}", tr("操作已取消", "cancelled"));
        return Ok(130);
    }
    result
}

fn execute(cmd: &str, o: Options, out: &mut dyn Write) -> Result<i32> {
    if o.op == 'c' {
        let mut sources = vec![];
        let mut names = tree::Names::default();
        for name in &o.inputs {
            collect(&o, &mut names, &mut sources, name)?
        }
        let dst = std::path::absolute(&o.file)?;
        if o.file != "-" && tree::inspect(&dst)?.is_some() {
            return Err("archive already exists; updates unsupported".into());
        }
        let mut tmp = if o.file == "-" {
            tempfile::NamedTempFile::new()?
        } else {
            tempfile::NamedTempFile::new_in(dst.parent().ok_or("invalid destination")?)?
        };
        formats::create(cmd, &o, &sources, tmp.as_file_mut())?;
        check()?;
        if tmp.as_file().metadata()?.len() > formats::INPUT {
            return Err("archive too large".into());
        }
        if o.file == "-" {
            tmp.rewind()?;
            transfer(&mut tmp, out, formats::INPUT)?;
        } else {
            tmp.persist_noclobber(dst)?;
        }
    } else {
        let mut src = if o.file == "-" {
            let mut f = tempfile::tempfile()?;
            transfer(&mut input("-")?, &mut f, formats::INPUT)?;
            f.rewind()?;
            f
        } else {
            File::open(&o.file)?
        };
        if src.metadata()?.len() > formats::INPUT {
            return Err("archive input too large".into());
        }
        let mut tree = tree::Tree::new(&o)?;
        formats::read(cmd, &o, &mut src, &mut tree, out)?;
        tree.finish()?;
    }
    Ok(0)
}
