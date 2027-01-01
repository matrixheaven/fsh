use crate::{applets, path, proc};
pub type HashMap<K, V> = std::collections::HashMap<K, V, rustc_hash::FxBuildHasher>;
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(windows)]
pub use crate::stream::Stream;
#[cfg(not(windows))]
pub type Stream = File;
pub type Fd = Arc<Stream>;

fn share(file: File) -> Fd {
    Arc::new(file.into())
}

pub static INHERITED_ENCODED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub static RNG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The file descriptors a command sees (0..9 inline, >=10 in `extra`). Cloning shares the underlying files.
#[derive(Clone, Default)]
pub struct Io {
    pub fds: [Option<Fd>; 10],
    pub extra: Option<Box<Vec<(usize, Fd)>>>,
}

/// Escape prefix for literal Unicode scalars in `U+10FF7F..=U+10FFFF` inside shell strings so
/// they never collide with the `U+10FF80..=U+10FFFF` raw-byte sentinels (`0x80..=0xFF`).
pub const RAW_BYTE_ESC: char = '\u{10FF7F}';

/// Base code point for raw non-UTF-8 byte sentinels (`RAW_BYTE_BASE + b` for `b in 0x80..=0xFF`).
pub const RAW_BYTE_BASE: u32 = 0x10FF00;

/// Returns `true` iff `s` contains `RAW_BYTE_ESC` (`U+10FF7F`) or any raw-byte sentinel
/// (`U+10FF80..=U+10FFFF`). Fast-paths strings without the UTF-8 lead byte `0xF4`.
#[inline]
pub fn has_raw_tunnel(s: &str) -> bool {
    memchr::memchr(0xF4, s.as_bytes()).is_some()
        && s.chars()
            .any(|c| (0x10FF7F..=0x10FFFF).contains(&(c as u32)))
}

/// Returns `true` iff `s` contains at least one **unescaped** `U+10FF80..=U+10FFFF` sentinel
/// (i.e. at least one genuine non-UTF-8 raw byte). Returns `false` if every `U+10FF7F..=U+10FFFF`
/// character is preceded by `RAW_BYTE_ESC`.
pub fn has_raw_bytes(s: &str) -> bool {
    if memchr::memchr(0xF4, s.as_bytes()).is_none() {
        return false;
    }
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == RAW_BYTE_ESC {
            if let Some(nx) = it.next() {
                if (0x10FF7F..=0x10FFFF).contains(&(nx as u32)) {
                    continue;
                }
            }
        } else if (0x10FF80..=0x10FFFF).contains(&(c as u32)) {
            return true;
        }
    }
    false
}

#[inline]
fn push_escaped_utf8(out: &mut String, s: &str) {
    if !has_raw_tunnel(s) {
        out.push_str(s);
        return;
    }
    for c in s.chars() {
        if (0x10FF7F..=0x10FFFF).contains(&(c as u32)) {
            out.push(RAW_BYTE_ESC);
        }
        out.push(c);
    }
}

/// Encode arbitrary raw bytes into a Rust String losslessly and reversibly (zero `unsafe`):
/// - Valid UTF-8 chunks pass through untouched, except literal scalars in `U+10FF7F..=U+10FFFF`
///   are escaped with a leading `RAW_BYTE_ESC` (`U+10FF7F`).
/// - Invalid UTF-8 bytes `b` (`0x80..=0xFF`) are mapped to unescaped `U+10FF80..=U+10FFFF`.
pub fn encode_raw_bytes(bytes: &[u8]) -> String {
    if memchr::memchr(0xF4, bytes).is_none() {
        if let Ok(s) = std::str::from_utf8(bytes) {
            return s.to_string();
        }
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        if !has_raw_tunnel(s) {
            return s.to_string();
        }
        let mut out = String::with_capacity(bytes.len() + 8);
        push_escaped_utf8(&mut out, s);
        return out;
    }
    let mut out = String::with_capacity(bytes.len() + 8);
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                push_escaped_utf8(&mut out, s);
                break;
            }
            Err(e) => {
                let valid = e.valid_up_to();
                if valid > 0 {
                    push_escaped_utf8(&mut out, std::str::from_utf8(&rest[..valid]).unwrap());
                }
                let bad_len = e.error_len().unwrap_or(rest.len() - valid);
                for &b in &rest[valid..valid + bad_len] {
                    if b >= 0x80 {
                        out.push(char::from_u32(RAW_BYTE_BASE + b as u32).unwrap_or('\u{FFFD}'));
                    } else {
                        out.push(b as char);
                    }
                }
                rest = &rest[valid + bad_len..];
            }
        }
    }
    out
}

/// Zero-copy `Vec<u8> -> String` variant of `encode_raw_bytes` when `buf` is valid UTF-8 with no `0xF4`.
#[inline]
pub fn encode_raw_vec(buf: Vec<u8>) -> String {
    if memchr::memchr(0xF4, &buf).is_none() {
        String::from_utf8(buf).unwrap_or_else(|e| encode_raw_bytes(e.as_bytes()))
    } else {
        encode_raw_bytes(&buf)
    }
}

/// Zero-copy `&[u8] -> Cow<'_, str>` variant of `encode_raw_bytes` for valid UTF-8 with no raw tunnel.
#[inline]
pub fn encode_raw_cow(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) if !has_raw_tunnel(s) => std::borrow::Cow::Borrowed(s),
        _ => std::borrow::Cow::Owned(encode_raw_bytes(bytes)),
    }
}

/// Restore any unescaped `U+10FF80..=U+10FFFF` raw-byte sentinels back to `0x80..=0xFF`, and
/// unescape `RAW_BYTE_ESC + c` (`c in U+10FF7F..=U+10FFFF`) back to literal UTF-8 bytes of `c`.
/// Zero-copy fast path when no raw-tunnel code points are present.
pub fn decode_raw_bytes(s: &str) -> std::borrow::Cow<'_, [u8]> {
    if !has_raw_tunnel(s) {
        return std::borrow::Cow::Borrowed(s.as_bytes());
    }
    let mut out = Vec::with_capacity(s.len());
    let mut tmp = [0u8; 4];
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == RAW_BYTE_ESC {
            if let Some(nx) = it.next() {
                if (0x10FF7F..=0x10FFFF).contains(&(nx as u32)) {
                    out.extend_from_slice(nx.encode_utf8(&mut tmp).as_bytes());
                } else {
                    out.extend_from_slice(RAW_BYTE_ESC.encode_utf8(&mut tmp).as_bytes());
                    out.extend_from_slice(nx.encode_utf8(&mut tmp).as_bytes());
                }
            } else {
                out.extend_from_slice(RAW_BYTE_ESC.encode_utf8(&mut tmp).as_bytes());
            }
        } else {
            let u = c as u32;
            if (0x10FF80..=0x10FFFF).contains(&u) {
                out.push((u - RAW_BYTE_BASE) as u8);
            } else {
                out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Count logical characters in an encoded shell string, treating each escaped `RAW_BYTE_ESC + c`
/// (`c in U+10FF7F..=U+10FFFF`) as a single character.
#[inline]
pub fn logical_char_count(s: &str) -> usize {
    if s.is_ascii() {
        return s.len();
    }
    if !has_raw_tunnel(s) {
        return s.chars().count();
    }
    let mut n = 0usize;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == RAW_BYTE_ESC {
            if let Some(nx) = it.next() {
                if (0x10FF7F..=0x10FFFF).contains(&(nx as u32)) {
                    n += 1;
                    continue;
                }
                n += 2;
                continue;
            }
        }
        n += 1;
    }
    n
}

/// Slice `[start .. start + take)` logical characters from an encoded shell string without ever
/// splitting an escaped `RAW_BYTE_ESC + c` pair.
pub fn logical_char_slice(s: &str, start: usize, take: usize) -> String {
    if take == 0 {
        return String::new();
    }
    if !has_raw_tunnel(s) {
        return s.chars().skip(start).take(take).collect();
    }
    let mut out = String::new();
    let mut idx = 0usize;
    let mut taken = 0usize;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if taken >= take {
            break;
        }
        if c == RAW_BYTE_ESC {
            if let Some(nx) = it.next() {
                if (0x10FF7F..=0x10FFFF).contains(&(nx as u32)) {
                    if idx >= start {
                        out.push(RAW_BYTE_ESC);
                        out.push(nx);
                        taken += 1;
                    }
                    idx += 1;
                    continue;
                }
                if idx >= start {
                    out.push(RAW_BYTE_ESC);
                    taken += 1;
                }
                idx += 1;
                if taken < take {
                    if idx >= start {
                        out.push(nx);
                        taken += 1;
                    }
                    idx += 1;
                }
                continue;
            }
        }
        if idx >= start {
            out.push(c);
            taken += 1;
        }
        idx += 1;
    }
    out
}

/// Encode an `OsStr` from the OS boundary (CLI args / OS env) into shell representation when
/// `already_encoded` is `false`; preserve it verbatim when inherited from a parent `flash-sh`.
pub fn encode_os_str(os: &std::ffi::OsStr, already_encoded: bool) -> String {
    if already_encoded {
        return os.to_string_lossy().into_owned();
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        encode_raw_bytes(os.as_bytes())
    }
    #[cfg(not(unix))]
    {
        let s = os.to_string_lossy();
        if has_raw_tunnel(&s) {
            encode_raw_bytes(s.as_bytes())
        } else {
            s.into_owned()
        }
    }
}

impl Io {
    pub fn from_std() -> Io {
        let mut io = Io::default();
        io.fds[0] = dup_std(0).map(share);
        io.fds[1] = dup_std(1).map(share);
        io.fds[2] = dup_std(2).map(share);
        io
    }

    pub fn adopt_inherited_extra_fds(&mut self, spec: Option<&str>) {
        #[cfg(windows)]
        {
            let Some(spec) = spec else { return };
            use std::os::windows::io::{FromRawHandle, RawHandle};
            use windows_sys::Win32::Foundation::{
                CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE,
            };
            use windows_sys::Win32::System::Console::{
                GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
            };
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            let cur = unsafe { GetCurrentProcess() };
            let std_raw = [
                unsafe { GetStdHandle(STD_INPUT_HANDLE) },
                unsafe { GetStdHandle(STD_OUTPUT_HANDLE) },
                unsafe { GetStdHandle(STD_ERROR_HANDLE) },
            ];
            let mut to_close: Vec<HANDLE> = Vec::new();
            for entry in spec.split(',') {
                let Some((fd_s, h_s)) = entry.split_once(':') else {
                    continue;
                };
                let Ok(fd_num) = fd_s.parse::<usize>() else {
                    continue;
                };
                let Ok(raw_val) = h_s.parse::<usize>() else {
                    continue;
                };
                if !(1024..1088).contains(&fd_num) || raw_val == 0 {
                    continue;
                }
                let raw_h = raw_val as HANDLE;
                if raw_h.is_null() || raw_h == INVALID_HANDLE_VALUE {
                    continue;
                }
                let mut dup: HANDLE = std::ptr::null_mut();
                let ok = unsafe {
                    DuplicateHandle(cur, raw_h, cur, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS)
                };
                if ok != 0 && !dup.is_null() && dup != INVALID_HANDLE_VALUE {
                    let f = unsafe { File::from_raw_handle(dup as RawHandle) };
                    self.set_fd(fd_num, Some(share(f)));
                }
                if !std_raw.contains(&raw_h) && !to_close.contains(&raw_h) {
                    to_close.push(raw_h);
                }
            }
            for h in to_close {
                unsafe { CloseHandle(h) };
            }
        }
        #[cfg(unix)]
        {
            for fd in 3..10i32 {
                let fl = unsafe { libc::fcntl(fd, libc::F_GETFD) };
                if fl >= 0 && (fl & libc::FD_CLOEXEC) == 0 {
                    if let Some(f) = dup_std(fd) {
                        self.set_fd(fd as usize, Some(share(f)));
                    }
                }
            }
            if let Some(spec) = spec {
                for entry in spec.split(',') {
                    let Ok(fd) = entry.parse::<i32>() else {
                        continue;
                    };
                    if fd >= 10 && fd <= 1023 {
                        let fl = unsafe { libc::fcntl(fd, libc::F_GETFD) };
                        if fl >= 0 && (fl & libc::FD_CLOEXEC) == 0 {
                            if let Some(f) = dup_std(fd) {
                                self.set_fd(fd as usize, Some(share(f)));
                            }
                        }
                    }
                }
            }
        }
    }
    #[inline(always)]
    pub fn get_fd(&self, n: usize) -> Option<&Fd> {
        if n < 10 {
            self.fds[n].as_ref()
        } else {
            self.get_extra_fd(n)
        }
    }
    #[cold]
    #[inline(never)]
    fn get_extra_fd(&self, n: usize) -> Option<&Fd> {
        self.extra
            .as_deref()?
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, f)| f)
    }
    #[inline(always)]
    pub fn set_fd(&mut self, n: usize, f: Option<Fd>) {
        if n < 10 {
            self.fds[n] = f;
        } else {
            self.set_extra_fd(n, f);
        }
    }
    #[cold]
    #[inline(never)]
    fn set_extra_fd(&mut self, n: usize, f: Option<Fd>) {
        match f {
            Some(file) => {
                let v = self.extra.get_or_insert_with(|| Box::new(Vec::new()));
                if let Some((_, slot)) = v.iter_mut().find(|(k, _)| *k == n) {
                    *slot = file;
                } else {
                    v.push((n, file));
                }
            }
            None => {
                if let Some(v) = self.extra.as_deref_mut() {
                    v.retain(|(k, _)| *k != n);
                }
            }
        }
    }
    pub fn alloc_fd(&self) -> usize {
        let mut n = 10;
        while self.get_fd(n).is_some() {
            n += 1;
        }
        n
    }
    pub fn write(&self, fd: usize, data: &[u8]) -> bool {
        match self.get_fd(fd) {
            Some(f) if fd == 2 => {
                flush_out();
                write_raw(f, data)
            }
            Some(f) => buffered_write(f, data),
            None => false,
        }
    }
    pub fn out(&self, s: &str) -> bool {
        self.write(1, &decode_raw_bytes(s))
    }
    #[inline(never)]
    pub fn outf(&self, args: std::fmt::Arguments<'_>) -> bool {
        let mut s = String::new();
        let _ = std::fmt::write(&mut s, args);
        self.out(&s)
    }
    #[cold]
    #[inline(never)]
    pub fn err(&self, s: &str) {
        self.write(2, &decode_raw_bytes(s));
    }
    #[cold]
    #[inline(never)]
    pub fn errf(&self, args: std::fmt::Arguments<'_>) {
        let mut s = String::new();
        let _ = std::fmt::write(&mut s, args);
        self.err(&s);
    }
}

// ------------------------------------------------------------------ output buffering (r4)
//
// Builtins (echo, printf, ...) used to make one write() system call per call. Writes to a *pipe*
// are now collected per thread, up to 16 KiB or 50 ms, and flushed before anything that could
// observe the order: starting a process, an in-process applet, a pipeline, $(...), read, wait,
// and the end of the thread / script. Regular files and consoles are still written directly,
// so `echo x > f; [ -s f ]` and interactive output behave exactly as before.

const OUTBUF_MAX: usize = 16 * 1024;
const OUTBUF_AGE: std::time::Duration = std::time::Duration::from_millis(50);

#[derive(Default)]
struct OutBuf {
    fd: Option<Fd>,
    data: Vec<u8>,
    since: Option<std::time::Instant>,
    /// last "is this a pipe?" answer; the Weak keeps the allocation (and so the address) unique
    kind: Option<(std::sync::Weak<Stream>, bool)>,
}

impl OutBuf {
    fn flush(&mut self) -> bool {
        let ok = match self.fd.take() {
            Some(f) if !self.data.is_empty() => write_raw(&f, &self.data),
            _ => true,
        };
        self.data.clear();
        self.since = None;
        ok
    }
}

thread_local! {
    static OUTBUF: std::cell::RefCell<OutBuf> = std::cell::RefCell::new(OutBuf::default());
    /// set when a write hit a closed pipe: the command list stops with status 141 (SIGPIPE)
    pub static PIPE_BROKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn outbuf_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASH_SH_NO_OUTBUF").is_none())
}

fn write_raw(f: &Fd, data: &[u8]) -> bool {
    match (&**f).write_all(data) {
        Ok(()) => true,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::BrokenPipe || e.raw_os_error() == Some(232) {
                PIPE_BROKEN.with(|b| b.set(true));
            }
            false
        }
    }
}

#[cfg(unix)]
pub(crate) fn is_pipe(f: &File) -> bool {
    use std::os::unix::fs::FileTypeExt;
    f.metadata()
        .map(|m| m.file_type().is_fifo() || m.file_type().is_socket())
        .unwrap_or(false)
}

#[cfg(windows)]
pub(crate) fn is_pipe(f: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    unsafe {
        windows_sys::Win32::Storage::FileSystem::GetFileType(f.as_raw_handle() as _) == 3
        /* FILE_TYPE_PIPE */
    }
}

fn buffered_write(f: &Fd, data: &[u8]) -> bool {
    if !outbuf_enabled() {
        return write_raw(f, data);
    }
    OUTBUF.with(|b| {
        let mut b = b.borrow_mut();
        let same = b.fd.as_ref().is_some_and(|g| Arc::ptr_eq(g, f));
        if !same {
            if !b.flush() {
                return false;
            }
            let pipe = match &b.kind {
                Some((w, k)) if std::sync::Weak::ptr_eq(w, &Arc::downgrade(f)) => *k,
                _ => {
                    let k = is_pipe(f);
                    b.kind = Some((Arc::downgrade(f), k));
                    k
                }
            };
            if !pipe || data.len() >= OUTBUF_MAX {
                return write_raw(f, data);
            }
            b.fd = Some(f.clone());
            b.since = Some(std::time::Instant::now());
        }
        b.data.extend_from_slice(data);
        if b.data.len() >= OUTBUF_MAX || b.since.is_some_and(|t| t.elapsed() >= OUTBUF_AGE) {
            return b.flush();
        }
        true
    })
}

/// Write out this thread's buffered builtin output (see above).
pub fn flush_out() {
    OUTBUF.with(|b| {
        if let Ok(mut b) = b.try_borrow_mut() {
            b.flush();
        }
    });
}

#[cfg(unix)]
fn dup_std(n: i32) -> Option<File> {
    use std::os::fd::BorrowedFd;
    if n < 0 || unsafe { libc::fcntl(n, libc::F_GETFD) } < 0 {
        return None;
    }
    let b = unsafe { BorrowedFd::borrow_raw(n) };
    b.try_clone_to_owned().ok().map(File::from)
}

#[cfg(windows)]
fn dup_std(n: i32) -> Option<File> {
    use std::os::windows::io::AsHandle;
    let h = match n {
        0 => std::io::stdin().as_handle().try_clone_to_owned(),
        1 => std::io::stdout().as_handle().try_clone_to_owned(),
        _ => std::io::stderr().as_handle().try_clone_to_owned(),
    };
    h.ok().map(File::from)
}

pub fn make_pipe() -> std::io::Result<(File, File)> {
    make_pipe_sized(256 * 1024)
}

pub fn make_pipe_sized(win_buf: u32) -> std::io::Result<(File, File)> {
    #[cfg(unix)]
    {
        let _ = win_buf;
        use std::os::fd::OwnedFd;
        let (r, w) = std::io::pipe()?;
        Ok((File::from(OwnedFd::from(r)), File::from(OwnedFd::from(w))))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{FromRawHandle, RawHandle};
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::Pipes::CreatePipe;
        let mut r: HANDLE = std::ptr::null_mut();
        let mut w: HANDLE = std::ptr::null_mut();
        let ok = unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), win_buf) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        unsafe {
            Ok((
                File::from_raw_handle(r as RawHandle),
                File::from_raw_handle(w as RawHandle),
            ))
        }
    }
}
pub enum Resolved {
    Path(PathBuf),
    /// `sh` / `bash`: this flash-sh itself, started again (see `self_shell`)
    SelfShell,
    NotFound,
}
pub(crate) fn self_shell(name: &str) -> bool {
    self_shell_with(name, std::env::var("FLASH_SH_SELF_SH").ok().as_deref())
}

fn self_shell_with(name: &str, setting: Option<&str>) -> bool {
    if path::IS_WIN && name == "fsh" {
        return true;
    }
    if name != "sh" && name != "bash" {
        return false;
    }
    match setting {
        Some("0") => false,
        Some("1") => true,
        _ => path::IS_WIN,
    }
}

// Standalone commands have one inherited process environment and no shell state.
pub struct Shell {
    pub cwd: PathBuf,
}
impl Shell {
    pub fn new() -> Self {
        Self {
            cwd: std::env::current_dir().unwrap_or_default(),
        }
    }
    pub fn get_str(&self, key: &str) -> Option<String> {
        std::env::var_os(key).map(|v| {
            encode_os_str(
                &v,
                INHERITED_ENCODED.load(std::sync::atomic::Ordering::Relaxed),
            )
        })
    }
    pub fn resolve_command(&self, name: &str) -> Resolved {
        self.resolve_for_command(name, None, &[], false)
    }

    fn lookup_var(&self, key: &str, temps: &[(String, String)], clear_env: bool) -> Option<String> {
        temp_var(temps, key)
            .map(str::to_owned)
            .or_else(|| (!clear_env).then(|| self.get_str(key)).flatten())
    }

    fn resolve_for_command(
        &self,
        name: &str,
        path_override: Option<&str>,
        temps: &[(String, String)],
        clear_env: bool,
    ) -> Resolved {
        self.lookup_command(name, path_override, temps, clear_env, &mut false)
    }

    fn lookup_command(
        &self,
        name: &str,
        path_override: Option<&str>,
        temps: &[(String, String)],
        clear_env: bool,
        _update: &mut bool,
    ) -> Resolved {
        let name_dec = path::decode_path(name);
        let has_sep = path::is_explicit(&name_dec);
        let lookup_ext = || {
            if path::IS_WIN {
                self.lookup_var("PATHEXT", temps, clear_env)
            } else {
                None
            }
        };
        let lookup_name: &str = if has_sep {
            let p = path::resolve(&self.cwd, name);
            if let Some(f) = find_exe(&p, exe_extensions(lookup_ext().as_deref())) {
                return Resolved::Path(f);
            }
            if plain_script(&p) {
                return Resolved::Path(p);
            }
            if let Some(cmd) = win_unix_bin_cmd(&name_dec) {
                cmd
            } else {
                return Resolved::NotFound;
            }
        } else {
            name
        };
        let self_setting = matches!(lookup_name, "sh" | "bash")
            .then(|| self.lookup_var("FLASH_SH_SELF_SH", temps, clear_env))
            .flatten();
        if self_shell_with(lookup_name, self_setting.as_deref()) {
            return Resolved::SelfShell;
        }
        let owned_path;
        let pathv: &str = match path_override {
            Some(p) => p,
            None => {
                owned_path = self
                    .lookup_var("PATH", temps, clear_env)
                    .unwrap_or_default();
                &owned_path
            }
        };
        let ext = lookup_ext();
        let exts = exe_extensions(ext.as_deref());
        for dir in split_path_list(pathv) {
            if dir.is_empty() {
                continue;
            }
            let d = path::resolve(&self.cwd, &dir);
            if let Some(f) = find_exe(&path::join_raw(&d, lookup_name), exts) {
                return Resolved::Path(f);
            }
        }
        if !clear_env
            && matches!(lookup_name, "sh" | "bash")
            && self_setting.as_deref() != Some("0")
        {
            return Resolved::SelfShell;
        }
        Resolved::NotFound
    }
    pub fn build_self_or_command(
        &self,
        argv: &[String],
        temps: &[(String, String)],
    ) -> Result<std::process::Command, (i32, String)> {
        if argv.len() > 3
            && argv[0] == "bash"
            && argv[1] == "-c"
            && argv[2] == "\"$@\""
            && argv[3] == "flash-sh"
        {
            return self.build_resolved(argv, temps, Resolved::SelfShell);
        }
        self.build_command(argv, temps)
    }

    pub fn build_command(
        &self,
        argv: &[String],
        temps: &[(String, String)],
    ) -> Result<std::process::Command, (i32, String)> {
        self.build_resolved(
            argv,
            temps,
            self.resolve_for_command(&argv[0], temp_path(temps), temps, false),
        )
    }

    #[cfg(windows)]
    pub fn build_env_command(
        &self,
        argv: &[String],
        env: &[(String, String)],
    ) -> Result<std::process::Command, (i32, String)> {
        let resolved =
            self.resolve_for_command(&argv[0], Some(temp_path(env).unwrap_or("")), env, true);
        let mut cmd = self.build_resolved_opts(argv, env, resolved, true, None)?;
        if !env.iter().any(|(k, _)| k.eq_ignore_ascii_case("HOME")) {
            cmd.env("FLASH_SH_NO_HOME", "1");
        }
        Ok(cmd)
    }

    fn build_resolved(
        &self,
        argv: &[String],
        temps: &[(String, String)],
        resolved: Resolved,
    ) -> Result<std::process::Command, (i32, String)> {
        self.build_resolved_opts(argv, temps, resolved, false, None)
    }

    fn build_resolved_opts(
        &self,
        argv: &[String],
        temps: &[(String, String)],
        resolved: Resolved,
        clear_env: bool,
        arg0_override: Option<&str>,
    ) -> Result<std::process::Command, (i32, String)> {
        let name = &argv[0];
        let mut is_self_shell = matches!(resolved, Resolved::SelfShell);
        let eff_var = |key: &str| -> Option<String> {
            temps
                .iter()
                .rev()
                .find(|(k, _)| {
                    if path::IS_WIN {
                        k.eq_ignore_ascii_case(key)
                    } else {
                        k == key
                    }
                })
                .map(|(_, v)| v.clone())
                .or_else(|| if clear_env { None } else { self.get_str(key) })
        };
        let no_pathconv =
            path::IS_WIN && path::is_no_pathconv(eff_var("MSYS_NO_PATHCONV").as_deref());
        let arg_conv_excl = if path::IS_WIN {
            eff_var("MSYS2_ARG_CONV_EXCL")
        } else {
            None
        };
        let mut msys = false;
        let mut cmd = match resolved {
            Resolved::NotFound => {
                let name_dec = path::decode_path(name);
                let has_sep = path::is_explicit(&name_dec);
                if has_sep {
                    let full = path::resolve(&self.cwd, name);
                    if full.is_dir() {
                        return Err((126, format!("{}: Is a directory", name)));
                    }
                    if full.is_file() {
                        return Err((126, format!("{}: Permission denied", name)));
                    }
                    return Err((127, format!("{}: No such file or directory", name)));
                }
                return Err((127, format!("{}: command not found", name)));
            }
            Resolved::SelfShell => {
                // the script / -c text and its arguments go through untouched: flash-sh reads
                // POSIX and native paths itself
                let exe = self_exe().map_err(|e| (126, e))?;
                let mut c = std::process::Command::new(exe);
                c.args(&argv[1..]);
                c
            }
            Resolved::Path(p) => {
                let mut c = if path::IS_WIN {
                    let (command, own_script) = native_command(&p, self, temps, clear_env)
                        .map_err(|e| (126, format!("{name}: {e}")))?;
                    let exe = std::path::Path::new(command.get_program());
                    is_self_shell =
                        own_script || self_exe().is_ok_and(|me| same_command_path(&me, exe));
                    msys = !is_self_shell && path::msys_program(exe);
                    command
                } else {
                    std::process::Command::new(&p)
                };
                if is_self_shell || msys {
                    c.args(&argv[1..]);
                } else {
                    for x in &argv[1..] {
                        let conv =
                            path::convert_arg_with_env(x, no_pathconv, arg_conv_excl.as_deref());
                        if !has_raw_tunnel(&conv) {
                            c.arg(conv);
                        } else {
                            #[cfg(unix)]
                            {
                                use std::os::unix::ffi::OsStrExt;
                                let dec = decode_raw_bytes(&conv);
                                c.arg(std::ffi::OsStr::from_bytes(&dec));
                            }
                            #[cfg(not(unix))]
                            {
                                let dec = decode_raw_bytes(&conv);
                                if let Ok(s) = std::str::from_utf8(&dec) {
                                    c.arg(s);
                                } else {
                                    c.arg(conv);
                                }
                            }
                        }
                    }
                }
                c
            }
        };
        #[cfg(unix)]
        if let Some(a0) = arg0_override {
            use std::os::unix::process::CommandExt;
            cmd.arg0(a0);
        }
        #[cfg(not(unix))]
        let _ = arg0_override;
        cmd.current_dir(&self.cwd);
        crate::umask::apply_to_command(&mut cmd);
        cmd.env_clear();
        let pass_encoded_env = is_self_shell;
        let apply_env = |cmd: &mut std::process::Command, k: &str, v: &str| {
            if pass_encoded_env || (msys && !k.eq_ignore_ascii_case("PATH") && !has_raw_tunnel(v)) {
                cmd.env(k, v);
                return;
            }
            if !has_raw_tunnel(v) {
                let val =
                    path::convert_env_val_with_env(k, v, no_pathconv, arg_conv_excl.as_deref());
                cmd.env(k, val);
                return;
            }
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                let dec = decode_raw_bytes(v);
                cmd.env(k, std::ffi::OsStr::from_bytes(&dec));
            }
            #[cfg(not(unix))]
            {
                let dec = decode_raw_bytes(v);
                if let Ok(s) = std::str::from_utf8(&dec) {
                    cmd.env(k, s);
                } else {
                    cmd.env(k, v);
                }
            }
        };
        if !clear_env {
            for (k, v) in std::env::vars_os() {
                apply_env(
                    &mut cmd,
                    &k.to_string_lossy(),
                    &encode_os_str(
                        &v,
                        INHERITED_ENCODED.load(std::sync::atomic::Ordering::Relaxed),
                    ),
                );
            }
        }
        for (k, v) in temps {
            apply_env(&mut cmd, k, v);
        }
        if is_self_shell {
            cmd.env_remove("FLASH_SH_APPLET");
            cmd.env("FLASH_SH_ENCODED", "1");
        } else {
            cmd.env_remove("FLASH_SH_APPLET");
            cmd.env_remove("FLASH_SH_ENCODED");
        }
        Ok(cmd)
    }
}
pub(crate) fn spawn_piped(
    cmd: &mut std::process::Command,
    io: &Io,
    fd: usize,
) -> std::io::Result<(proc::Child, File)> {
    let (read, write) = make_pipe()?;
    let (child_end, parent_end) = if fd == 0 {
        (read, write)
    } else {
        (write, read)
    };
    let mut streams = io.clone();
    streams.fds[fd] = Some(share(child_end));
    let child = spawn_with_io(cmd, &streams, proc::CommandKind::External)?;
    Ok((child, parent_end))
}

pub(crate) fn spawn_with_io(
    cmd: &mut std::process::Command,
    io: &Io,
    kind: proc::CommandKind,
) -> std::io::Result<proc::Child> {
    spawn_with_io_keep(cmd, io, kind, None)
}

pub(crate) fn spawn_with_io_keep(
    cmd: &mut std::process::Command,
    io: &Io,
    kind: proc::CommandKind,
    keep_desc: Option<bool>,
) -> std::io::Result<proc::Child> {
    // the child (and whatever it leaves running) can read these: settle `read`'s window first
    // and never defer its hand-back on them again

    flush_out();
    proc::configure(cmd);
    #[cfg(windows)]
    let c = proc::spawn(cmd, io, kind, keep_desc)?;
    #[cfg(not(windows))]
    let c = {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::Stdio;
        let _ = (kind, keep_desc);
        let mk = |f: &Option<Fd>| -> std::io::Result<Stdio> {
            match f {
                Some(f) => Ok(Stdio::from(f.try_clone()?)),
                None => Ok(Stdio::null()),
            }
        };
        cmd.stdin(mk(&io.fds[0])?)
            .stdout(mk(&io.fds[1])?)
            .stderr(mk(&io.fds[2])?);
        let mut keep_extra: Vec<(i32, File)> = Vec::new();
        for fd_num in 3..10usize {
            if let Some(f) = io.fds[fd_num].as_deref() {
                keep_extra.push((fd_num as i32, f.try_clone()?));
            }
        }
        if let Some(extra) = io.extra.as_deref() {
            for (fd_num, f) in extra {
                if *fd_num >= 3 && *fd_num <= 1023 {
                    keep_extra.push((*fd_num as i32, f.try_clone()?));
                }
            }
        }
        if !keep_extra.is_empty() {
            let high_fds: Vec<String> = keep_extra
                .iter()
                .filter(|(t, _)| *t >= 10)
                .map(|(t, _)| t.to_string())
                .collect();
            if !high_fds.is_empty() {
                cmd.env("FLASH_SH_EXTRA_FDS", high_fds.join(","));
            }
            let mut pair_buf = [(0i32, 0i32); 64];
            let pair_len = keep_extra.len().min(pair_buf.len());
            for (slot, (t, f)) in pair_buf.iter_mut().zip(keep_extra.iter()).take(pair_len) {
                *slot = (*t, f.as_raw_fd());
            }
            unsafe {
                cmd.pre_exec(move || {
                    // Stack-only (async-signal-safe, zero heap allocation after fork).
                    let mut work = pair_buf;
                    let n = pair_len;
                    let mut max_fd = 3i32;
                    for &(t, s) in &work[..n] {
                        if t >= max_fd {
                            max_fd = t + 1;
                        }
                        if s >= max_fd {
                            max_fd = s + 1;
                        }
                    }
                    // Relocate any source fd that matches another pair's target fd so cycles
                    // (e.g. 3<->4) and chains never clobber an uncopied source.
                    for i in 0..n {
                        let target = work[i].0;
                        for j in 0..n {
                            if j != i && work[j].1 == target {
                                let moved = libc::fcntl(work[j].1, libc::F_DUPFD_CLOEXEC, max_fd);
                                if moved < 0 {
                                    return Err(std::io::Error::last_os_error());
                                }
                                work[j].1 = moved;
                                max_fd = moved + 1;
                            }
                        }
                    }
                    for &(target, src) in &work[..n] {
                        if src != target {
                            if libc::dup2(src, target) < 0 {
                                return Err(std::io::Error::last_os_error());
                            }
                        }
                        let fl = libc::fcntl(target, libc::F_GETFD);
                        if fl >= 0 {
                            let _ = libc::fcntl(target, libc::F_SETFD, fl & !libc::FD_CLOEXEC);
                        }
                    }
                    Ok(())
                });
            }
        }
        let child = cmd.spawn()?;
        drop(keep_extra);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        child
    };
    proc::register(&c);
    Ok(c)
}

/// On Windows, when a script invokes `/bin/<cmd>`, `/usr/bin/<cmd>`, or `/usr/local/bin/<cmd>`
/// and no physical executable exists there, extract `<cmd>` so POSIX standard utilities resolve
/// cleanly without requiring Git Bash / MSYS2.
pub(crate) fn win_unix_bin_cmd(name: &str) -> Option<&str> {
    if !path::IS_WIN {
        return None;
    }
    for prefix in ["/bin/", "/usr/bin/", "/usr/local/bin/"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if !rest.is_empty() && !rest.contains(['/', '\\']) {
                return Some(rest);
            }
        }
    }
    None
}
fn self_exe() -> Result<PathBuf, String> {
    static EXE: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();
    EXE.get_or_init(|| crate::shell_program().map_err(|e| e.to_string()))
        .clone()
}

pub fn io_err_text(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".into(),
        std::io::ErrorKind::PermissionDenied => "Permission denied".into(),
        std::io::ErrorKind::IsADirectory => "Is a directory".into(),
        _ => {
            let s = e.to_string();
            match s.find(" (os error") {
                Some(i) => s[..i].to_string(),
                None => s,
            }
        }
    }
}

pub fn split_path_list(v: &str) -> Vec<String> {
    if path::IS_WIN {
        split_windows_path_list(v)
    } else {
        v.split(':').map(str::to_owned).collect()
    }
}

pub(crate) fn split_windows_path_list(v: &str) -> Vec<String> {
    let mut out = vec![];
    for piece in v.split(';') {
        let piece = piece
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(piece);
        let bytes = piece.as_bytes();
        let mut start = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            let drive = i == start + 1 && bytes[start].is_ascii_alphabetic();
            if byte == b':' && !drive {
                out.push(piece[start..i].to_owned());
                start = i + 1;
            }
        }
        out.push(piece[start..].to_owned());
    }
    out
}

fn exe_extensions(value: Option<&str>) -> &str {
    value.unwrap_or(".COM;.EXE;.BAT;.CMD")
}

fn temp_var<'a>(temps: &'a [(String, String)], key: &str) -> Option<&'a str> {
    temps
        .iter()
        .rev()
        .find(|(k, _)| {
            if path::IS_WIN {
                k.eq_ignore_ascii_case(key)
            } else {
                k == key
            }
        })
        .map(|(_, v)| v.as_str())
}

fn temp_path(temps: &[(String, String)]) -> Option<&str> {
    temp_var(temps, "PATH")
}

fn same_command_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b || (path::IS_WIN && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}

fn find_exe_variant(p: &std::path::Path, sh: &Shell) -> Option<PathBuf> {
    let ext = if path::IS_WIN {
        sh.get_str("PATHEXT")
    } else {
        None
    };
    find_exe(p, exe_extensions(ext.as_deref()))
}

/// Find one executable per PATH entry. A full filename works independently of PATHEXT.
pub(crate) fn find_exe(p: &std::path::Path, extensions: &str) -> Option<PathBuf> {
    if !path::IS_WIN {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let m = p.metadata().ok()?;
        #[cfg(unix)]
        if m.permissions().mode() & 0o111 == 0 {
            return None;
        }
        return m.is_file().then(|| p.to_path_buf());
    }
    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
        if (native_extension(ext)
            || extension_list(extensions).any(|e| e[1..].eq_ignore_ascii_case(ext)))
            && p.is_file()
        {
            return Some(p.to_path_buf());
        }
    }
    for e in extension_list(extensions) {
        let mut s = p.as_os_str().to_owned();
        s.push(e);
        let c = PathBuf::from(s);
        if c.is_file() {
            return Some(c);
        }
    }
    if p.is_file() && shebang_line(p).is_some() {
        return Some(p.to_path_buf());
    }
    None
}

pub(crate) fn extension_list(list: &str) -> impl Iterator<Item = &str> {
    list.split(';')
        .map(str::trim)
        .filter(|s| s.len() > 1 && s.starts_with('.') && !s.contains(['/', '\\', ':']))
}

fn native_extension(ext: &str) -> bool {
    ["exe", "com", "bat", "cmd", "ps1"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(ext))
}

pub fn script_text(bytes: Vec<u8>) -> Result<String, &'static str> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let err = "invalid UTF-16 script";
        if bytes.len() % 2 != 0 {
            return Err(err);
        }
        let little = bytes[0] == 0xff;
        let words = bytes[2..].chunks_exact(2).map(|w| {
            if little {
                u16::from_le_bytes([w[0], w[1]])
            } else {
                u16::from_be_bytes([w[0], w[1]])
            }
        });
        let text: String = char::decode_utf16(words)
            .collect::<Result<_, _>>()
            .map_err(|_| err)?;
        if text.contains('\0') {
            return Err(err);
        }
        Ok(encode_raw_vec(text.into_bytes()))
    } else {
        let mut text = encode_raw_vec(bytes);
        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
        Ok(text)
    }
}

// Only explicitly addressed extensionless files and shell scripts qualify.
// Never turn arbitrary data on PATH into a command.
fn plain_script(p: &std::path::Path) -> bool {
    if !path::IS_WIN
        || p.extension().is_some_and(|e| {
            !["sh", "bash", "fsh"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
        || !p.is_file()
    {
        return false;
    }
    let Ok(file) = File::open(p) else {
        return false;
    };
    // Bound speculative reads of unknown binaries before falling back.
    let mut bytes = Vec::new();
    if file
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > 16 * 1024 * 1024
    {
        return false;
    }
    if bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7fELF") || bytes.starts_with(b"PK\x03\x04")
    {
        return false;
    }
    let Ok(text) = script_text(bytes) else {
        return false;
    };
    !has_raw_bytes(&text) && !text.contains('\0') && !text.trim().is_empty()
}

fn shebang_line(p: &std::path::Path) -> Option<String> {
    let mut buf = [0; 1024];
    let n = File::open(p).ok()?.read(&mut buf).ok()?;
    let bytes = &buf[..n];
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let line = bytes.strip_prefix(b"#!")?.split(|&b| b == b'\n').next()?;
    if n == buf.len() && !bytes.contains(&b'\n') {
        return None;
    }
    Some(std::str::from_utf8(line).ok()?.trim().to_owned())
}

fn native_command(
    p: &std::path::Path,
    sh: &Shell,
    temps: &[(String, String)],
    clear_env: bool,
) -> Result<(std::process::Command, bool), String> {
    use std::process::Command;

    if p.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| native_extension(ext) && !ext.eq_ignore_ascii_case("ps1"))
    {
        return Ok((Command::new(p), false));
    }
    let pathv = sh.lookup_var("PATH", temps, clear_env).unwrap_or_default();
    let extensions = sh.lookup_var("PATHEXT", temps, clear_env);
    let exts = exe_extensions(extensions.as_deref());
    let find = |name| find_on_path(&sh.cwd, &pathv, name, exts).next();
    let is_ps1 = |p: &std::path::Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1"));
    let mut own_script = false;
    let mut cmd;
    if is_ps1(p) {
        // Defer interpreter selection until the effective child environment is complete.
        cmd = Command::new(p);
    } else if !p
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(native_extension)
    {
        if let Some(line) = shebang_line(p) {
            let bad = || format!("invalid shebang in {}", p.display());
            let (program, argument) = line
                .split_once(char::is_whitespace)
                .map_or((line.as_str(), ""), |(p, a)| (p, a.trim()));
            let mut program = program.to_owned();
            let mut args = Vec::new();
            if program == "env" || win_unix_bin_cmd(&program) == Some("env") {
                if let Some(split) = argument
                    .strip_prefix("-S ")
                    .or_else(|| argument.strip_prefix("-S\t"))
                {
                    args = applets::sys_ops::split_env_string(split, &|k| {
                        sh.lookup_var(k, temps, clear_env)
                    })?;
                } else if !argument.is_empty() && !argument.contains(char::is_whitespace) {
                    args.push(argument.to_owned());
                }
                if args.first().is_none_or(|a| a.starts_with('-')) {
                    return Err(bad());
                }
                program = args.remove(0);
            } else if !argument.is_empty() {
                args.push(argument.to_owned());
            }
            if program.is_empty() {
                return Err(bad());
            }
            let basename = program.rsplit(['/', '\\']).next().unwrap_or_default();
            let setting = sh.lookup_var("FLASH_SH_SELF_SH", temps, clear_env);
            let explicit_unix_shell =
                win_unix_bin_cmd(&program).is_some() && matches!(basename, "sh" | "bash");
            own_script = (self_shell_with(basename, setting.as_deref())
                && (!path::is_explicit(&program)
                    || explicit_unix_shell
                    || (basename == "fsh" && win_unix_bin_cmd(&program).is_some())))
                || basename == "flash-sh" && !path::is_explicit(&program);
            let interp = if own_script {
                self_exe()?
            } else {
                let found = if path::is_explicit(&program) {
                    let literal = find_exe(&path::resolve(&sh.cwd, &program), exts);
                    if win_unix_bin_cmd(&program).is_some() {
                        literal.or_else(|| find(basename))
                    } else {
                        literal
                    }
                } else {
                    find(&program)
                };
                found.ok_or_else(|| format!("shebang interpreter {program} not found"))?
            };
            // Script-to-script chains are not supported. Do not pass the script as a native executable.
            if !own_script && (is_ps1(&interp) || shebang_line(&interp).is_some()) {
                return Err(format!("shebang interpreter {program} is a script"));
            }
            cmd = Command::new(interp);
            cmd.args(args).arg(p);
        } else if plain_script(p) {
            cmd = Command::new(self_exe()?);
            cmd.arg(p);
            own_script = true;
        } else {
            cmd = Command::new(p);
        }
    } else {
        cmd = Command::new(p);
    }
    Ok((cmd, own_script))
}

pub(crate) fn find_on_path<'a>(
    cwd: &'a std::path::Path,
    pathv: &str,
    name: &'a str,
    extensions: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    split_path_list(pathv)
        .into_iter()
        .filter(|d| !path::IS_WIN || !d.is_empty())
        .filter_map(move |d| {
            let dir = if d.is_empty() {
                cwd.to_path_buf()
            } else {
                path::resolve(cwd, &d)
            };
            find_exe(&path::join_raw(&dir, name), extensions)
        })
}

pub fn dev_special_enabled() -> bool {
    path::IS_WIN || std::env::var_os("FLASH_SH_FAKE_DEV").is_some()
}

/// Some(true) = random bytes, Some(false) = zeros.
pub fn dev_kind(s: &str) -> Option<bool> {
    match s {
        "/dev/zero" => Some(false),
        "/dev/urandom" | "/dev/random" => Some(true),
        _ => None,
    }
}

/// A pipe whose other end a thread keeps filling (zeros or OS random bytes) until the reader closes it.
pub fn dev_pipe(random: bool) -> Option<Fd> {
    let (r, mut w) = make_pipe().ok()?;
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if random && !fill_random(&mut buf) {
                return;
            }
            if w.write_all(&buf).is_err() {
                return;
            }
        }
    });
    Some(share(r))
}

/// Fill buf from the operating system's CSPRNG.
pub(crate) fn fill_random(buf: &mut [u8]) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            ) == 0
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(buf))
            .is_ok()
    }
}

/// Generate `len` cryptographically random ASCII alphanumeric characters (falling back to
/// timestamp/PID mixing only if the OS CSPRNG is unavailable).
pub(crate) fn random_alnum(len: usize) -> String {
    const ALPH: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut raw = vec![0u8; len.max(1)];
    let ok = fill_random(&mut raw);
    let mut out = String::with_capacity(len);
    if ok {
        for &b in &raw[..len] {
            out.push(ALPH[(b as usize) % ALPH.len()] as char);
        }
        return out;
    }
    let mut state: u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        ^ ((std::process::id() as u64) << 32)
        ^ (&len as *const usize as u64);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push(ALPH[(state as usize) % ALPH.len()] as char);
    }
    out
}

/// Atomically create a new private file (`O_CREAT | O_EXCL`, mode `0600` on Unix).
pub(crate) fn open_private_temp_file(path: &std::path::Path) -> std::io::Result<File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Atomically create a new private directory (mode `0700` on Unix).
pub(crate) fn create_private_temp_dir(path: &std::path::Path) -> std::io::Result<()> {
    #[allow(unused_mut)]
    let mut db = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        db.mode(0o700);
    }
    db.create(path)
}
