use super::{err_io, err_msg, err_path_msg, fs_ops};
use crate::{path, shell::Io};
use std::fmt::Write as _;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

fn file_kind(m: &Metadata) -> &'static str {
    let ft = m.file_type();
    if ft.is_symlink() {
        return "symbolic link";
    }
    if ft.is_dir() {
        return "directory";
    }
    if ft.is_file() {
        return if m.len() == 0 {
            "regular empty file"
        } else {
            "regular file"
        };
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if ft.is_block_device() {
            return "block special file";
        }
        if ft.is_char_device() {
            return "character special file";
        }
        if ft.is_fifo() {
            return "fifo";
        }
        if ft.is_socket() {
            return "socket";
        }
    }
    "unknown"
}

fn mode(m: &Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o7777
    }
    #[cfg(not(unix))]
    {
        // Attribute projection only. Directory read-only does not limit child writes.
        if m.is_dir() || m.is_symlink() {
            0o777
        } else if m.permissions().readonly() {
            0o444
        } else {
            0o666
        }
    }
}

pub fn stat(args: &[String], io: &Io, cwd: &Path, tz: Option<&str>) -> i32 {
    let mut format = "%n: %F
Size: %s	Links: %h	Mode: %a
Modify: %Y";
    let mut follow = false;
    let mut files = Vec::new();
    let mut done = false;
    let mut iter = args.iter().map(String::as_str);
    while let Some(a) = iter.next() {
        match a {
            "--" if !done => done = true,
            "-L" | "--dereference" if !done => follow = true,
            "--help" if !done => {
                return if io.out(
                    "Usage: stat [-L] [-c FORMAT] FILE...
Formats: %n path, %s bytes, %F kind, %Y mtime, %h hard links, %a mode, %% percent.
On Windows %a projects the read-only attribute; it does not report ACLs.
",
                ) {
                    0
                } else {
                    141
                };
            }
            "-c" | "--format" if !done => match iter.next() {
                Some(f) => format = f,
                None => {
                    err_msg(io, "stat", "missing format");
                    return 1;
                }
            },
            a if !done && a.starts_with("--format=") => format = &a[9..],
            a if !done && a.starts_with("-c") => format = &a[2..],
            a if !done && a.starts_with('-') && a != "-" => {
                super::err_unrec_opt(io, "stat", a);
                return 1;
            }
            _ => files.push(a),
        }
    }
    if files.is_empty() {
        err_msg(io, "stat", "missing file operand");
        return 1;
    }
    let mut status = 0;
    for name in files {
        let result = path::resolve_checked(cwd, name).and_then(|p| {
            let m = if follow {
                fs::metadata(&p)?
            } else {
                fs::symlink_metadata(&p)?
            };
            let mut out = String::new();
            let mut chars = format.chars();
            while let Some(c) = chars.next() {
                if c != '%' {
                    out.push(c);
                    continue;
                }
                match chars.next() {
                    Some('n') => out.push_str(name),
                    Some('s') => {
                        let _ = write!(out, "{}", m.len());
                    }
                    Some('F') => out.push_str(file_kind(&m)),
                    Some(c @ ('Y' | 'y' | 'X' | 'x' | 'W' | 'w')) => {
                        let t = match c {
                            'Y' | 'y' => m.modified()?,
                            'X' | 'x' => m.accessed()?,
                            _ => match m.created() {
                                Ok(t) => t,
                                Err(_) => {
                                    out.push(if c == 'W' { '0' } else { '-' });
                                    continue;
                                }
                            },
                        };
                        let (secs, ns) = fs_ops::systime_to_epoch(t);
                        if c.is_ascii_uppercase() {
                            let _ = write!(out, "{secs}");
                        } else {
                            let (off, zone, _) = super::sys_ops::resolve_tz_at(tz, false, secs);
                            out.push_str(&super::sys_ops::format_date(
                                "%Y-%m-%d %H:%M:%S.%N %z",
                                secs,
                                ns,
                                off,
                                &zone,
                            ));
                        }
                    }
                    Some(c @ ('U' | 'G' | 'u' | 'g')) => {
                        out.push_str(&identity(&p, &m, follow, c)?)
                    }
                    Some('i') => {
                        let (_, id, _) = fs_ops::file_id_nlink(&p, follow)
                            .ok_or_else(|| io::Error::other("file ID unavailable"))?;
                        let _ = write!(out, "{id}");
                    }
                    Some('h') => {
                        #[cfg(unix)]
                        let n = std::os::unix::fs::MetadataExt::nlink(&m);
                        #[cfg(not(unix))]
                        let n = fs_ops::file_id_nlink(&p, follow)
                            .map(|(_, _, n)| n)
                            .ok_or_else(|| io::Error::other("link count unavailable"))?;
                        let _ = write!(out, "{n}");
                    }
                    Some('a') => {
                        let _ = write!(out, "{:o}", mode(&m));
                    }
                    Some('%') => out.push('%'),
                    other => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("unsupported format %{}", other.unwrap_or('%')),
                        ))
                    }
                }
            }
            out.push('\n');
            Ok(out)
        });
        match result {
            Ok(out) => {
                if !io.out(&out) {
                    return 141;
                }
            }
            Err(e) => {
                err_io(io, "stat", name, &e);
                status = 1;
            }
        }
    }
    status
}

fn octal(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return None;
    }
    u32::from_str_radix(s, 8).ok().filter(|&m| m <= 0o7777)
}

#[cfg(windows)]
fn identity(p: &Path, _: &Metadata, follow: bool, c: char) -> io::Result<String> {
    use std::{
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            LookupAccountSidW, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        },
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL,
        },
    };
    if c.is_ascii_lowercase() {
        return Err(io::Error::other(
            "Unix numeric IDs unavailable on Windows; use %U or %G",
        ));
    }
    let flags = FILE_FLAG_BACKUP_SEMANTICS
        | if follow {
            0
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
    let file = File::options()
        .access_mode(READ_CONTROL)
        .custom_flags(flags)
        .open(p)?;
    let (mut owner, mut group, mut desc) = (null_mut(), null_mut(), null_mut());
    // Both SIDs are borrowed from the descriptor until LocalFree.
    unsafe {
        let rc = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
            &mut owner,
            &mut group,
            null_mut(),
            null_mut(),
            &mut desc,
        );
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        let sid = if c == 'U' { owner } else { group };
        let (mut name, mut domain) = ([0u16; 512], [0u16; 512]);
        let (mut n, mut d, mut kind) = (512, 512, 0);
        let ok = !sid.is_null()
            && LookupAccountSidW(
                null(),
                sid,
                name.as_mut_ptr(),
                &mut n,
                domain.as_mut_ptr(),
                &mut d,
                &mut kind,
            ) != 0;
        LocalFree(desc);
        Ok(if ok {
            String::from_utf16_lossy(&name[..n as usize])
        } else {
            "UNKNOWN".into()
        })
    }
}

#[cfg(unix)]
fn identity(_: &Path, m: &Metadata, _: bool, c: char) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let mut buf = vec![0u8; 16384];
    let mut result = std::ptr::null();
    unsafe {
        match c {
            'u' => return Ok(m.uid().to_string()),
            'g' => return Ok(m.gid().to_string()),
            'U' => {
                let mut pw = std::mem::zeroed::<libc::passwd>();
                let mut ptr = std::ptr::null_mut();
                if libc::getpwuid_r(
                    m.uid(),
                    &mut pw,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    &mut ptr,
                ) == 0
                    && !ptr.is_null()
                {
                    result = pw.pw_name;
                }
            }
            _ => {
                let mut gr = std::mem::zeroed::<libc::group>();
                let mut ptr = std::ptr::null_mut();
                if libc::getgrgid_r(
                    m.gid(),
                    &mut gr,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    &mut ptr,
                ) == 0
                    && !ptr.is_null()
                {
                    result = gr.gr_name;
                }
            }
        }
        Ok(if result.is_null() {
            "UNKNOWN".into()
        } else {
            std::ffi::CStr::from_ptr(result)
                .to_string_lossy()
                .into_owned()
        })
    }
}

pub(super) fn is_reparse(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    m.is_symlink()
}

fn temp_name(parent: &Path) -> PathBuf {
    parent.join(format!(".fsh-{}", crate::shell::random_alnum(16)))
}

#[cfg(windows)]
fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(windows)]
mod acl {
    use std::ffi::c_void;
    use std::io;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    type Get = unsafe extern "system" fn(*const u16, u32, *mut c_void, u32, *mut u32) -> i32;
    type Control = unsafe extern "system" fn(*mut c_void, *mut u16, *mut u32) -> i32;
    type Set = unsafe extern "system" fn(*const u16, u32, *mut c_void) -> i32;

    pub struct Api {
        pub get: Get,
        pub control: Control,
        pub set: Set,
    }

    pub fn api() -> io::Result<&'static Api> {
        static API: OnceLock<Result<Api, i32>> = OnceLock::new();
        API.get_or_init(|| {
            let dll: Vec<u16> = "advapi32.dll".encode_utf16().chain([0]).collect();
            // Load only from System32. Keep the reference for the process lifetime so
            // cached pointers remain valid across pipelines and background jobs.
            let h = unsafe {
                LoadLibraryExW(
                    dll.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            let last_error = || io::Error::last_os_error().raw_os_error().unwrap_or(1);
            if h.is_null() {
                return Err(last_error());
            }
            let get = unsafe { GetProcAddress(h, c"GetFileSecurityW".as_ptr().cast()) }
                .ok_or_else(last_error)?;
            let control =
                unsafe { GetProcAddress(h, c"GetSecurityDescriptorControl".as_ptr().cast()) }
                    .ok_or_else(last_error)?;
            let set = unsafe { GetProcAddress(h, c"SetFileSecurityW".as_ptr().cast()) }
                .ok_or_else(last_error)?;
            // Signatures match the corresponding Advapi32 exports.
            Ok(unsafe {
                Api {
                    get: std::mem::transmute::<_, Get>(get),
                    control: std::mem::transmute::<_, Control>(control),
                    set: std::mem::transmute::<_, Set>(set),
                }
            })
        })
        .as_ref()
        .map_err(|&e| io::Error::from_raw_os_error(e))
    }
}

#[cfg(windows)]
pub(super) fn stage_with_destination_dacl(stage: &Path, dest: &Path) -> io::Result<()> {
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, SE_DACL_PROTECTED,
    };
    let api = acl::api()?;
    let dest = wide_path(dest);
    let mut needed = 0;
    let dacl = DACL_SECURITY_INFORMATION;
    unsafe { (api.get)(dest.as_ptr(), dacl, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    // The buffer must be aligned for SECURITY_DESCRIPTOR.
    let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    let descriptor = buffer.as_mut_ptr().cast();
    if unsafe { (api.get)(dest.as_ptr(), dacl, descriptor, needed, &mut needed) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let (mut control, mut revision) = (0, 0);
    if unsafe { (api.control)(descriptor, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let flags = dacl
        | if control & SE_DACL_PROTECTED != 0 {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            0
        };
    let stage = wide_path(stage);
    if unsafe { (api.set)(stage.as_ptr(), flags, descriptor) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) struct StagedFile(pub(super) PathBuf);

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl StagedFile {
    pub(super) fn create(parent: &Path) -> io::Result<(Self, File)> {
        Self::create_with(parent, |p| crate::shell::open_private_temp_file(p))
    }

    pub(super) fn create_with(
        parent: &Path,
        open: impl Fn(&Path) -> io::Result<File>,
    ) -> io::Result<(Self, File)> {
        for _ in 0..128 {
            let name = temp_name(parent);
            match open(&name) {
                Ok(file) => return Ok((Self(name), file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("could not allocate a staging file"))
    }
}

#[cfg(windows)]
pub(super) fn commit(stage: &Path, dest: &Path, existed: bool) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, ReplaceFileW};
    let src_w = wide_path(stage);
    let dst_w = wide_path(dest);
    if !existed {
        // An unexpected new destination must not be overwritten with inherited ACLs.
        return if unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
    }
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    let backup_dir = loop {
        let p = temp_name(parent);
        match fs::create_dir(&p) {
            Ok(()) => break p,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let original = backup_dir.join("original");
    let backup_w = wide_path(&original);
    // Preserve the original DACL and streams. Never request IGNORE_ACL_ERRORS.
    let ok = unsafe {
        ReplaceFileW(
            dst_w.as_ptr(),
            src_w.as_ptr(),
            backup_w.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    let result = if ok != 0 {
        fs::remove_file(&original).map_err(|e| {
            io::Error::other(format!(
                "replacement installed; could not remove backup {}: {e}",
                original.display()
            ))
        })
    } else {
        let error = io::Error::last_os_error();
        // ReplaceFileW can move the original to the backup before a failing rename.
        if fs::symlink_metadata(&original).is_ok()
            && unsafe { MoveFileExW(backup_w.as_ptr(), dst_w.as_ptr(), 0) } == 0
        {
            return Err(io::Error::other(format!(
                "{error}; original retained at {}",
                original.display()
            )));
        }
        Err(error)
    };
    let _ = fs::remove_dir(backup_dir);
    result
}

#[cfg(not(windows))]
pub(super) fn commit(stage: &Path, dest: &Path, existed: bool) -> io::Result<()> {
    if !existed {
        return fs::hard_link(stage, dest);
    }
    fs::rename(stage, dest)
}

fn install_file(src: &Path, dest: &Path, bits: u32) -> io::Result<()> {
    if !fs::metadata(src)?.is_file() {
        return Err(io::Error::other("source must be a regular file"));
    }
    let existing = match fs::symlink_metadata(dest) {
        Ok(m) if m.is_file() && !is_reparse(&m) => {
            if fs_ops::same_file_id(src, dest, true, false) {
                return Err(io::Error::other("source and destination are the same file"));
            }
            #[cfg(windows)]
            if m.permissions().readonly() {
                return Err(io::Error::other("destination is read-only"));
            }
            true
        }
        Ok(_) => {
            return Err(io::Error::other(
                "destination must be a regular non-reparse file",
            ))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| io::Error::other("missing destination parent"))?;
    // Pass absolute verbatim names to Win32, including on systems without long-path opt-in.
    #[cfg(windows)]
    let canonical_parent = fs::canonicalize(parent)?;
    #[cfg(windows)]
    let (parent, dest_buf) = (
        canonical_parent.as_path(),
        canonical_parent.join(
            dest.file_name()
                .ok_or_else(|| io::Error::other("missing destination name"))?,
        ),
    );
    #[cfg(windows)]
    let dest = dest_buf.as_path();
    let mut input = File::open(src)?;
    let (stage, mut output) = StagedFile::create(parent)?;
    // A replacement can be private even if its parent directory is widely readable.
    // Apply the existing DACL to the empty staging file before copying any data.
    #[cfg(windows)]
    if existing {
        stage_with_destination_dacl(&stage.0, dest)?;
    }
    io::copy(&mut input, &mut output)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        output.set_permissions(fs::Permissions::from_mode(bits))?;
    }
    #[cfg(not(unix))]
    let _ = bits;
    output.sync_all()?;
    drop(output);
    drop(input);
    commit(&stage.0, dest, existing)
}

pub fn install(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut parents = false;
    let mut folders = false;
    let mut mode_arg = None;
    let mut done = false;
    let mut files = Vec::new();
    let mut iter = args.iter().map(String::as_str);
    while let Some(a) = iter.next() {
        match a {
            "--" if !done => done = true,
            "-D" => parents = true,
            "-dD" | "-Dd" => {
                parents = true;
                folders = true;
            }
            "-d" | "--directory" if !done => folders = true,
            "-m" | "--mode" if !done => match iter.next() {
                Some(v) => mode_arg = Some(v),
                None => {
                    err_msg(io, "install", "missing mode");
                    return 1;
                }
            },
            a if !done && a.starts_with("--mode=") => mode_arg = Some(&a[7..]),
            a if !done && a.starts_with("-m") => mode_arg = Some(&a[2..]),
            "--help" if !done => {
                return if io.out(
                    "Usage: install [-m OCTAL] SOURCE DEST
       install [-m OCTAL] -d DIRECTORY...
Windows inherits or preserves the destination DACL and rejects explicit Unix modes.
",
                ) {
                    0
                } else {
                    141
                };
            }
            a if !done && a.starts_with('-') && a != "-" => {
                super::err_unrec_opt(io, "install", a);
                return 1;
            }
            _ => files.push(a),
        }
    }
    let bits = if let Some(arg) = mode_arg {
        if path::IS_WIN {
            err_msg(
                io,
                "install",
                "cannot enforce a Unix mode on Windows; configure the destination DACL separately",
            );
            return 1;
        }
        let Some(bits) = octal(arg) else {
            err_msg(io, "install", "invalid octal mode");
            return 1;
        };
        bits
    } else {
        0o755
    };
    if folders && !files.is_empty() {
        let mut status = 0;
        for name in files {
            let res = path::resolve_checked(cwd, name).and_then(|p| {
                if fs::symlink_metadata(&p).is_ok_and(|m| is_reparse(&m)) {
                    return Err(io::Error::other(
                        "destination is a reparse point or symbolic link",
                    ));
                }
                fs::create_dir_all(&p)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(p, fs::Permissions::from_mode(bits))?;
                }
                Ok(())
            });
            if let Err(e) = res {
                err_io(io, "install", name, &e);
                status = 1;
            }
        }
        return status;
    }
    if files.len() < 2 || folders {
        err_msg(io, "install", "expected SOURCE... DEST or -d DIRECTORY...");
        return 1;
    }
    let dest = files.pop().unwrap();
    let mut status = 0;
    for src in &files {
        let result = path::resolve_checked(cwd, src).and_then(|from| {
            let mut to = path::resolve_checked(cwd, dest)?;
            if fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir() && !is_reparse(&m)) {
                to.push(
                    from.file_name()
                        .ok_or_else(|| io::Error::other("invalid source name"))?,
                );
            } else if files.len() > 1 {
                return Err(io::Error::other("multiple sources require a directory"));
            }
            let to = path::win_verbatim_if_trailing(to);
            if parents {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
            }
            install_file(&from, &to, bits)
        });
        if let Err(e) = result {
            err_path_msg(io, "install", dest, &crate::shell::io_err_text(&e));
            status = 1;
        }
    }
    status
}
