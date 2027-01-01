use super::*;

pub(super) fn write_in_place(
    cwd: &Path,
    path: &Path,
    name: &str,
    suffix: &str,
    permissions: Option<std::fs::Permissions>,
    contents: &[u8],
) -> Result<(), String> {
    let parent = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    for _ in 0..64 {
        let temp = parent.join(format!(".sed-{}-{}.tmp", std::process::id(), crate::shell::random_alnum(10)));
        let mut file = match crate::shell::open_private_temp_file(&temp) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("couldn't write {}: {}", name, crate::shell::io_err_text(&e))),
        };
        let write = file.write_all(contents).and_then(|_| file.flush());
        drop(file);
        let result = write
            .map_err(|e| format!("couldn't write {}: {}", name, crate::shell::io_err_text(&e)))
            .and_then(|_| {
                #[cfg(unix)]
                if let Some(perms) = permissions {
                    std::fs::set_permissions(&temp, perms)
                        .map_err(|e| format!("couldn't set permissions for {}: {}", name, crate::shell::io_err_text(&e)))?;
                }
                #[cfg(not(unix))]
                let _ = permissions;

                let backup = if suffix.is_empty() {
                    None
                } else {
                    let backup_name = if suffix.contains('*') { suffix.replace('*', name) } else { format!("{}{}", name, suffix) };
                    let dest = path::resolve_checked(cwd, &backup_name)
                        .map_err(|e| format!("couldn't create backup {}: {}", backup_name, crate::shell::io_err_text(&e)))?;
                    if same_dir_entry(path, &dest) {
                        None
                    } else {
                        Some(StagedBackup::stage(path, &dest, name)?)
                    }
                };
                if let Err(e) = std::fs::rename(&temp, path) {
                    if let Some(backup) = backup {
                        backup.rollback();
                    }
                    return Err(format!("couldn't replace {}: {}", name, crate::shell::io_err_text(&e)));
                }
                if let Some(backup) = backup {
                    backup.commit();
                }
                Ok(())
            });
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        return result;
    }
    Err(format!("couldn't create temp file for {}", name))
}

#[inline]
pub(super) fn sed_err_code(e: &str) -> i32 {
    if e.starts_with("read error on ") {
        4
    } else if e.starts_with("can't read ") {
        2
    } else {
        1
    }
}

pub(super) fn sed_open_file(p: &std::path::Path) -> Result<File, (bool, String)> {
    match File::open(p) {
        Ok(f) => {
            #[cfg(not(windows))]
            if f.metadata().is_ok_and(|m| m.is_dir()) {
                return Err((true, format!("read error on {}: Is a directory", p.display())));
            }
            Ok(f)
        }
        Err(e) => {
            #[cfg(windows)]
            if e.kind() == std::io::ErrorKind::PermissionDenied && p.is_dir() {
                return Err((true, format!("read error on {}: Is a directory", p.display())));
            }
            Err((false, sed_cant_read(p, &e)))
        }
    }
}

#[cold]
#[inline(never)]
pub(super) fn sed_cant_read(p: &std::path::Path, e: &std::io::Error) -> String {
    format!("can't read {}: {}", p.display(), crate::shell::io_err_text(e))
}

pub(super) fn sed_dev_fd(path: &str) -> Option<usize> {
    match path {
        "/dev/stdin" => Some(0),
        "/dev/stdout" => Some(1),
        "/dev/stderr" => Some(2),
        _ => path.strip_prefix("/dev/fd/")?.parse::<usize>().ok(),
    }
}

pub(super) fn read_script_file(cwd: &PathBuf, f: &str, io: &Io) -> Result<String, String> {
    if let Some(fd_num) = if f == "-" { Some(0) } else { sed_dev_fd(f) } {
        if let Some(fd) = io.get_fd(fd_num) {
            let mut bytes = Vec::new();
            let mut r = &**fd;
            r.read_to_end(&mut bytes)
                .map_err(|e| format!("couldn't open file {}: {}", f, crate::shell::io_err_text(&e)))?;
            return Ok(crate::shell::encode_raw_vec(bytes));
        }
        if cfg!(windows) || fd_num <= 2 {
            return Err(format!("couldn't open file {}: Bad file descriptor", f));
        }
    }
    let p = path::resolve(cwd, f);
    std::fs::read(&p)
        .map(crate::shell::encode_raw_vec)
        .map_err(|e| format!("couldn't open file {}: {}", f, crate::shell::io_err_text(&e)))
}
