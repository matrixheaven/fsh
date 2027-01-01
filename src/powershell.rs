//! Implicit .ps1 launch only. An explicit invocation of pwsh is never retried.
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn script(cmd: &Command) -> bool {
    Path::new(cmd.get_program())
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("ps1"))
}

// Only allow a Desktop fallback for a bounded, readable script without an
// ambiguous interpreter directive. PowerShell itself enforces syntax and policy.
fn desktop_allowed(path: &Path) -> bool {
    const MAX: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    if std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .is_err()
        || bytes.len() as u64 > MAX
    {
        return false;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.starts_with("#!") || text.contains('\0') {
        return false;
    }
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("#requires") {
            continue;
        }
        let mut args = lower.split_ascii_whitespace();
        if args.next() != Some("#requires")
            || args.next() != Some("-version")
            || !matches!(
                args.next(),
                Some("2" | "2.0" | "3" | "3.0" | "4" | "4.0" | "5" | "5.0" | "5.1")
            )
            || args.next().is_some()
        {
            return false;
        }
    }
    true
}

pub fn launch<T>(
    cmd: &Command,
    mut start: impl FnMut(&mut Command, &mut bool) -> io::Result<T>,
) -> io::Result<T> {
    let script = Path::new(cmd.get_program());
    let cwd = cmd.get_current_dir().unwrap_or(Path::new("."));
    let var = |key: &str| {
        cmd.get_envs()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .and_then(|(_, v)| v)
    };
    let pinned = var("FLASH_SH_PWSH");
    let mut failed = Vec::new();
    let mut attempt = |exe: PathBuf| -> io::Result<Option<T>> {
        let mut ps = Command::new(&exe);
        ps.current_dir(cwd)
            .env_clear()
            .envs(cmd.get_envs().filter_map(|(k, v)| Some((k, v?))));
        ps.args(["-NoProfile", "-File"])
            .arg(script)
            .args(cmd.get_args());
        let mut failed_create = false;
        match start(&mut ps, &mut failed_create) {
            Ok(child) => Ok(Some(child)),
            Err(e) => {
                // Never retry access/policy denials, failures after creation, or a script's exit.
                let message = format!("{}: {e}", exe.display());
                if pinned.is_none()
                    && failed_create
                    && matches!(e.raw_os_error(), Some(2 | 3 | 193 | 216 | 1920))
                {
                    failed.push(message);
                    return Ok(None);
                }
                Err(io::Error::other(format!(
                    "PowerShell launch failed for {message}. Check the interpreter and policy."
                )))
            }
        }
    };
    if let Some(pin) = pinned {
        let exe = PathBuf::from(crate::path::to_native(&pin.to_string_lossy()));
        if !exe.is_absolute()
            || !exe
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            return Err(io::Error::other(
                "FLASH_SH_PWSH requires an absolute .exe path",
            ));
        }
        return attempt(exe)?.ok_or_else(|| io::Error::other("PowerShell interpreter unavailable"));
    }
    let path = var("PATH").unwrap_or_default().to_string_lossy();
    let dirs = crate::shell::split_path_list(&path);
    for name in ["pwsh.exe", "powershell.exe"] {
        for dir in dirs.iter().filter(|dir| !dir.is_empty()) {
            let exe = crate::path::resolve(cwd, dir).join(name);
            // Do not follow an App Execution Alias just to decide whether to try it.
            match exe.symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) if e.raw_os_error() == Some(1920) => (),
                Err(e) => {
                    return Err(io::Error::other(format!(
                        "PowerShell lookup failed for {}: {e}",
                        exe.display()
                    )))
                }
                Ok(m) if m.is_dir() => continue,
                Ok(_) => (),
            }
            if name == "powershell.exe" && !desktop_allowed(script) {
                return Err(io::Error::other(format!(
                    "PowerShell 7 required or script requirements unclear. No fallback to {}. Check pwsh.exe on PATH. {}",
                    exe.display(), failed.join(", ")
                )));
            }
            if let Some(child) = attempt(exe)? {
                return Ok(child);
            }
        }
    }
    Err(io::Error::other(format!(
        "PowerShell 7 (pwsh.exe) or compatible powershell.exe unavailable on PATH. Check PATH or set FLASH_SH_PWSH. {}",
        failed.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_only_failed_creation() {
        let root = std::env::temp_dir().join(format!("ps-plan-{}", std::process::id()));
        let alias = root.join("WindowsApps");
        std::fs::create_dir_all(&alias).unwrap();
        for path in [
            alias.join("pwsh.exe"),
            root.join("pwsh.exe"),
            root.join("powershell.exe"),
            root.join("a.ps1"),
        ] {
            std::fs::write(path, "").unwrap();
        }
        let mut cmd = Command::new(root.join("a.ps1"));
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", std::env::join_paths([&alias, &root]).unwrap());
        for (error, create, attempts) in [
            (1920, true, 2),
            (1920, false, 1),
            (5, true, 1),
            (1260, true, 1),
        ] {
            let mut calls = 0;
            let result = launch(&cmd, |c, failed| {
                calls += 1;
                if calls == 1 {
                    assert_eq!(c.get_program(), alias.join("pwsh.exe"));
                    *failed = create;
                    return Err(io::Error::from_raw_os_error(error));
                }
                assert_eq!(c.get_program(), root.join("pwsh.exe"));
                Ok(127)
            });
            assert_eq!(calls, attempts);
            assert_eq!(result.ok(), (attempts == 2).then_some(127));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
