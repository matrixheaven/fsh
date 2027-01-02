#![allow(dead_code)]
//! Dispatch by executable name. No PATH registration or installation happens here.
mod applets;
mod builtins;
mod fast;
mod jobs;
mod messages;
mod path;
mod pattern;
#[cfg(windows)]
mod powershell;
mod proc;
mod shell;
#[cfg(windows)]
mod stream;
mod timeout;
mod umask;

// Nested find/xargs commands run through the matching shell, never this hard link.
fn shell_program() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    let bin = exe.parent().ok_or(std::io::ErrorKind::NotFound)?;
    let root = if bin
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
    {
        bin.parent().ok_or(std::io::ErrorKind::NotFound)?
    } else {
        bin
    };
    Ok(root.join(if cfg!(windows) { "fsh.exe" } else { "fsh" }))
}

pub fn dispatch() {
    #[cfg(windows)]
    {
        let mask = std::env::var(umask::INHERITED_MASK).ok();
        std::env::remove_var(umask::INHERITED_MASK);
        if let Some(mask) = mask
            .and_then(|s| u32::from_str_radix(&s, 8).ok())
            .filter(|&m| m <= 0o777)
        {
            umask::set_process_umask(mask);
        }
    }
    proc::hide_own_console_if_noninteractive();
    let encoded = std::env::var_os("FLASH_SH_ENCODED").is_some();
    std::env::remove_var("FLASH_SH_ENCODED");
    shell::INHERITED_ENCODED.store(encoded, std::sync::atomic::Ordering::Relaxed);
    let mut args = std::env::args_os();
    let argv0 = args.next().unwrap_or_default();
    let name = std::path::Path::new(&argv0)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if !applets::installed_name(&name) {
        eprintln!("Run a selected command from bin, e.g. awk --help");
        std::process::exit(2);
    }
    proc::applet_init();
    let mut argv = vec![name];
    argv.extend(args.map(|s| shell::encode_os_str(&s, encoded)));
    let code = applets::run(argv);
    shell::flush_out();
    std::process::exit(code);
}

mod extra;
pub use applets::patch::run as patch;
pub use applets::packed::modern::{zst,lz4,brotli_cmd};
pub use applets::archive::run as archive;
pub use applets::packed::{xz, bz, zcat};
pub use extra::launch;
pub use extra::{checks, column, file, iconv, system, text, truncate, xxd};
