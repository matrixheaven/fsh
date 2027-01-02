//! Separate entry points let LTO drop algorithms not used by this payload.
use crate::messages::tr;
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
mod codec;
mod column;
mod file;
mod format;
mod iconv;
mod split;
mod xxd;
pub use column::run as column;
pub use file::run as file;
pub use iconv::run as iconv;
pub use xxd::run as xxd;
#[cfg(windows)]
mod system;
#[cfg(windows)]
pub use system::run as system;
#[cfg(not(windows))]
pub fn system(_: &str, _: Vec<String>, _: &mut dyn Write) -> Result<i32> {
    Err("Windows only".into())
}

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
type Entry = fn(&str, Vec<String>, &mut dyn Write) -> Result<i32>;

pub fn launch(entry: Entry) {
    crate::proc::hide_own_console_if_noninteractive();
    #[cfg(windows)]
    if std::env::var_os("FLASH_SH_BACKGROUND_CONSOLE").is_none() {
        unsafe {
            windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
        }
    }
    let mut it = std::env::args_os();
    let name = PathBuf::from(it.next().unwrap_or_default())
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let args = it.map(|s| s.to_string_lossy().into_owned()).collect();
    let mut out = io::BufWriter::new(io::stdout().lock());
    let result = entry(&name, args, &mut out);
    let rc = out.flush().map_err(Into::into).and(result);
    std::process::exit(match rc {
        Ok(code) => code,
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::Interrupted) =>
        {
            130
        }
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            if matches!(
                name.as_str(),
                "xz" | "unxz" | "xzcat" | "lzma" | "unlzma" | "lzcat"
                    | "bzip2" | "bunzip2" | "bzcat" | "zcat" | "zstd" | "unzstd" | "zstdcat" | "lz4" | "brotli"
            ) {
                eprintln!("{name}: {e}");
            }
            141
        }
        Err(e) => {
            eprintln!("{name}: {e}");
            if name == "numfmt" {
                2
            } else {
                1
            }
        }
    })
}

pub(crate) fn help(
    args: &[String],
    out: &mut dyn Write,
    name: &str,
    usage: &str,
    details: &str,
    example: &str,
) -> Result<bool> {
    let short = !matches!(name, "df" | "free");
    if !args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--help" || short && s == "-h")
    {
        return Ok(false);
    }
    writeln!(
        out,
        "Usage: {name} {usage}\n{details}\n  {}--help  {}\n{}  {name} {example}\n{}",
        if short { "-h, " } else { "" },
        tr("显示帮助", "Show help"),
        tr("示例", "Examples"),
        tr(
            "退出码  0 成功，非零表示失败。",
            "Exit status  0 on success, nonzero on failure."
        )
    )?;
    Ok(true)
}

pub(crate) fn input(s: &str) -> Result<Box<dyn BufRead>> {
    Ok(if s == "-" {
        Box::new(io::stdin().lock())
    } else {
        Box::new(io::BufReader::with_capacity(
            65536,
            File::open(s).map_err(|e| format!("{s}: {e}"))?,
        ))
    })
}
pub(crate) fn files(mut names: Vec<String>) -> Vec<String> {
    if names.is_empty() {
        names.push("-".into())
    }
    names
}
fn option(
    a: &str,
    short: &str,
    long: &str,
    it: &mut std::vec::IntoIter<String>,
) -> Result<Option<String>> {
    if a == long || a == short && !short.is_empty() {
        return Ok(Some(
            it.next().ok_or_else(|| format!("{a}: missing argument"))?,
        ));
    }
    Ok(a.strip_prefix(long)
        .and_then(|s| s.strip_prefix('='))
        .or_else(|| {
            if short.is_empty() {
                None
            } else {
                a.strip_prefix(short)
            }
        })
        .map(String::from))
}

pub fn checks(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    use crate::applets::sums::{run, Algo};
    match name {
        "base32" => codec::base32(name, args, out),
        "cksum" => codec::cksum(name, args, out),
        "sha1sum" | "sha512sum" => {
            if help(&args,out,name,"[OPTION]... [FILE]...",tr(
                "计算文件摘要或检查清单。SHA-1 仅用于旧清单。\n  -c --check 检查清单，-w --warn 报告坏行，--strict 将坏行视为失败\n  --quiet 隐藏成功项，--status 静默，--ignore-missing 跳过缺失文件\n  -b --binary 二进制标记，-t --text 文本标记（均按原字节计算）\n  --tag BSD 格式，-z --zero 以 NUL 结尾",
                "Hash files or verify a list. Use SHA-1 only for legacy lists.\n  -c --check verify, -w --warn report malformed lines, --strict fail on them\n  --quiet hide OK, --status silent, --ignore-missing skip missing files\n  -b --binary or -t --text select the marker (both hash raw bytes)\n  --tag BSD format, -z --zero NUL terminator"),"-c checksums.txt")? {return Ok(0)}
            Ok(run(
                if name == "sha1sum" {
                    Algo::SHA1
                } else {
                    Algo::SHA512
                },
                args,
                &crate::shell::Io::from_std(),
                std::env::current_dir()?,
            ))
        }
        _ => Err("select base32, cksum, sha1sum or sha512sum".into()),
    }
}
pub fn text(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    match name {
        "numfmt" => format::numfmt(name, args, out),
        "unexpand" => format::unexpand(name, args, out),
        "csplit" => split::csplit(name, args, out),
        _ => Err("select numfmt, unexpand or csplit".into()),
    }
}
pub use split::truncate;
