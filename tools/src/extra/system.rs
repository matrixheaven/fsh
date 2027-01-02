//! Read-only Windows snapshots. No shell state or external commands.
use super::{help, option, tr, Result};
use std::{
    io::{self, Write},
    mem::size_of,
    time::Duration,
};
use windows_sys::Win32::{Foundation::*, System::ProcessStatus::*};

pub fn run(name: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    match name {
        "ps" => ps(args, out),
        "df" => df(args, out),
        "free" => free(args, out),
        _ => Err("select ps, df or free".into()),
    }
}

fn clean(s: &str) -> String {
    s.replace(char::is_control, "?")
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn command_line(h: HANDLE) -> Option<String> {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    // One UNICODE_STRING followed by at most 65535 bytes of UTF-16.
    let mut buf = vec![0usize; (65536 + size_of::<UNICODE_STRING>()) / size_of::<usize>()];
    let cap = std::mem::size_of_val(&buf[..]);
    let mut n = 0;
    unsafe {
        if NtQueryInformationProcess(
            h,
            ProcessCommandLineInformation,
            buf.as_mut_ptr().cast(),
            cap as u32,
            &mut n,
        ) < 0
        {
            return None;
        }
        let len = n as usize;
        if !(size_of::<UNICODE_STRING>()..=cap).contains(&len) {
            return None;
        }
        let s = &*buf.as_ptr().cast::<UNICODE_STRING>();
        let offset = (s.Buffer as usize).checked_sub(buf.as_ptr() as usize)?;
        let size = s.Length as usize;
        if offset % 2 != 0
            || size % 2 != 0
            || offset < size_of::<UNICODE_STRING>()
            || offset.checked_add(size)? > len
        {
            return None;
        }
        let data = std::slice::from_raw_parts(buf.as_ptr().cast::<u16>().add(offset / 2), size / 2);
        Some(clean(&String::from_utf16_lossy(data)))
    }
}

fn process_details(pid: u32, before: u64, args: bool) -> Option<(String, String)> {
    use windows_sys::Win32::System::{Threading::*, Time::FileTimeToSystemTime};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let h = Handle(h);
        let mut created = FILETIME::default();
        let mut end = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let mut t = SYSTEMTIME::default();
        if GetProcessTimes(h.0, &mut created, &mut end, &mut kernel, &mut user) == 0
            || ticks(created) > before
            || FileTimeToSystemTime(&created, &mut t) == 0
        {
            return None;
        }
        let start = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        Some((
            start,
            if args {
                command_line(h.0).unwrap_or_else(|| "?".into())
            } else {
                String::new()
            },
        ))
    }
}

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

fn ps(args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    use windows_sys::Win32::System::{
        Diagnostics::ToolHelp::*, SystemInformation::GetSystemTimeAsFileTime,
    };
    let details = tr(
        concat!(
            "列出 Windows 进程。当前 Shell 作业请用 jobs。-e 或 -A 显示全部（默认）。\n",
            "  -p, --pid 按进程筛选，--ppid 按父进程筛选，两者同时满足。\n",
            "  -f 显示启动时间及命令行，-o, --format 选择 pid,ppid,start,comm,args。\n",
            "  start 为 UTC，无法读取时显示 ?。--no-headers 隐藏表头。无匹配返回 1。"
        ),
        concat!(
            "Windows processes. Use jobs for shell jobs. -e or -A lists all (default).\n",
            "  -p, --pid filter by PID, --ppid by parent (both must match).\n",
            "  -f include start and command line. -o, --format select pid,ppid,start,comm,args.\n",
            "  start is UTC. Unavailable fields show ?. --no-headers hides headings. No match exits 1."
        ),
    );
    if help(
        &args,
        out,
        "ps",
        "[-e|-A] [-f] [-p PID,...] [--ppid PID,...] [-o FIELD,...] [--no-headers]",
        details,
        "-p 1234 -o pid,ppid,start,args",
    )? {
        return Ok(0);
    }
    let mut pids = Vec::<u32>::new();
    let mut parents = Vec::<u32>::new();
    let mut fields = "pid,ppid,comm".to_string();
    let mut headers = true;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-e" | "-A" => (),
            "-f" | "-ef" | "-Af" => fields = "pid,ppid,start,args".into(),
            "--no-headers" => headers = false,
            _ => {
                if let Some(v) = option(&a, "-p", "--pid", &mut it)? {
                    for n in v.split(',') {
                        pids.push(n.parse()?)
                    }
                } else if let Some(v) = option(&a, "", "--ppid", &mut it)? {
                    for n in v.split(',') {
                        parents.push(n.parse()?)
                    }
                } else if let Some(v) = option(&a, "-o", "--format", &mut it)? {
                    fields = v
                } else {
                    return Err(format!("unsupported option: {a}").into());
                }
            }
        }
    }
    let cols: Vec<_> = fields.split(',').collect();
    if !cols
        .iter()
        .all(|c| matches!(*c, "pid" | "ppid" | "comm" | "args" | "start"))
    {
        return Err(format!("invalid fields: {fields}").into());
    }
    let args = cols.contains(&"args");
    let extra = args || cols.contains(&"start");
    let mut before = FILETIME::default();
    let mut row = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { GetSystemTimeAsFileTime(&mut before) };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let snap = Handle(snap);
    if headers {
        writeln!(out, "{}", cols.join("\t").to_ascii_uppercase())?
    }
    let mut empty = true;
    let mut ok = unsafe { Process32FirstW(snap.0, &mut row) };
    while ok != 0 {
        let (pid, ppid) = (row.th32ProcessID, row.th32ParentProcessID);
        if (pids.is_empty() || pids.contains(&pid))
            && (parents.is_empty() || parents.contains(&ppid))
        {
            empty = false;
            let info = if extra {
                process_details(pid, ticks(before), args)
            } else {
                None
            };
            let comm = clean(&String::from_utf16_lossy(
                row.szExeFile.split(|c| *c == 0).next().unwrap(),
            ));
            for (i, c) in cols.iter().enumerate() {
                if i > 0 {
                    write!(out, "\t")?
                }
                match *c {
                    "pid" => write!(out, "{pid}")?,
                    "ppid" => write!(out, "{ppid}")?,
                    "comm" => write!(out, "{comm}")?,
                    "start" => write!(out, "{}", info.as_ref().map_or("?", |v| v.0.as_str()))?,
                    _ => write!(out, "{}", info.as_ref().map_or("?", |v| v.1.as_str()))?,
                }
            }
            writeln!(out)?;
        }
        ok = unsafe { Process32NextW(snap.0, &mut row) };
    }
    if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
        return Err(io::Error::last_os_error().into());
    }
    Ok(empty as i32)
}

#[derive(Copy, Clone)]
struct Unit(u32);
impl Unit {
    fn format(self, n: u64) -> String {
        if self.0 != u32::MAX {
            return (n >> (10 * self.0)).to_string();
        }
        let mut v = n as f64;
        let mut suffix = "B";
        for s in ["Ki", "Mi", "Gi", "Ti", "Pi", "Ei"] {
            if v < 1024.0 {
                break;
            }
            v /= 1024.0;
            suffix = s;
        }
        format!("{v:.1}{suffix}")
    }
    fn label(self) -> &'static str {
        match self.0 {
            0 => "B",
            1 => "KiB",
            2 => "MiB",
            3 => "GiB",
            _ => "Human",
        }
    }
    fn parse(a: &str) -> Option<Self> {
        Some(Self(match a {
            "-b" | "--bytes" => 0,
            "-k" | "--kibi" => 1,
            "-m" | "--mebi" => 2,
            "-g" | "--gibi" => 3,
            "-h" | "--human-readable" | "--human" => u32::MAX,
            _ => return None,
        }))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Disk {
    root: String,
    total: u64,
    available: u64,
    volume_free: u64,
}
impl Disk {
    fn line(&self, unit: Unit) -> String {
        let used = self.total.saturating_sub(self.available);
        let pct = if self.total == 0 {
            "-".into()
        } else {
            format!("{}%", (used as u128 * 100).div_ceil(self.total as u128))
        };
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            unit.format(self.total),
            unit.format(used),
            unit.format(self.available),
            unit.format(self.volume_free),
            pct,
            clean(&self.root)
        )
    }
}

fn disk(path: &str, local_only: bool) -> io::Result<Option<Disk>> {
    use windows_sys::Win32::{Storage::FileSystem::*, System::WindowsProgramming::DRIVE_FIXED};
    let mut path = path.replace('/', "\\");
    if path.len() == 2 && path.as_bytes()[0].is_ascii_alphabetic() && path.ends_with(':') {
        path.push('\\')
    }
    let arg = wide(&path);
    if local_only && unsafe { GetDriveTypeW(arg.as_ptr()) } != DRIVE_FIXED {
        return Ok(None);
    }
    let full = std::path::absolute(&path)?;
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = full.as_os_str().encode_wide().chain([0]).collect();
    let mut root = vec![0u16; 32768];
    let (mut available, mut total, mut volume_free) = (0, 0, 0);
    unsafe {
        if GetFileAttributesW(name.as_ptr()) == INVALID_FILE_ATTRIBUTES {
            let err = io::Error::last_os_error();
            // Windows may reject attributes on a UNC share root. Query the root directly.
            if path.starts_with(r"\\") && path.trim_matches('\\').split('\\').count() == 2 {
                root = wide(&format!("{}\\", path.trim_end_matches('\\')));
            } else {
                return Err(err);
            }
        } else if GetVolumePathNameW(name.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0 {
            return Err(io::Error::last_os_error());
        }
        if GetDiskFreeSpaceExW(root.as_ptr(), &mut available, &mut total, &mut volume_free) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(Some(Disk {
        root: String::from_utf16_lossy(root.split(|x| *x == 0).next().unwrap()),
        total,
        available,
        volume_free,
    }))
}

fn df(args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    use std::sync::mpsc;
    let details = tr(
        concat!(
            "默认只查本机固定盘符。可指定文件、挂载目录、移动盘或 UNC 路径。每 26 个路径限时 3 秒。\n",
            "  -b 字节，-k KiB（默认），-m MiB，-g GiB，-h 自动单位。\n",
            "  长选项 --bytes --kibi --mebi --gibi --human（或 --human-readable）。\n",
            "  Size、Used、Avail 按当前用户配额计算，VolumeFree 是卷剩余空间。"
        ),
        concat!(
            "Defaults to local fixed drives. Accepts files, mounts, removable drives and UNC paths. 3 second timeout per 26 paths.\n",
            "  -b bytes, -k KiB (default), -m MiB, -g GiB, -h human readable.\n",
            "  Long forms: --bytes --kibi --mebi --gibi --human (or --human-readable).\n",
            "  Size, Used and Avail reflect caller quotas. VolumeFree is free space on the volume."
        ),
    );
    if help(
        &args,
        out,
        "df",
        "[-b|-k|-m|-g|-h] [--] [PATH ...]",
        details,
        "-h C: .",
    )? {
        return Ok(0);
    }
    let mut unit = Unit(1);
    let mut paths = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            paths.extend(it);
            break;
        }
        if let Some(u) = Unit::parse(&a) {
            unit = u
        } else if a.starts_with('-') {
            return Err(format!("unsupported option: {a}").into());
        } else {
            paths.push(a)
        }
    }
    let auto = paths.is_empty();
    if auto {
        let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        if mask == 0 {
            return Err(io::Error::last_os_error().into());
        }
        for i in 0..26 {
            if mask & (1 << i) != 0 {
                paths.push(format!("{}:\\", (b'A' + i) as char))
            }
        }
    }
    writeln!(
        out,
        "Size({})\tUsed\tAvail\tVolumeFree\tUse%\tMounted on",
        unit.label()
    )?;
    let mut failed = false;
    // Keep disconnected media off the main thread and bound concurrency.
    for batch in paths.chunks(26) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut pending = vec![];
        for path in batch {
            let (tx, rx) = mpsc::channel();
            let p = path.clone();
            std::thread::Builder::new().spawn(move || {
                let _ = tx.send(disk(&p, auto));
            })?;
            pending.push((path, rx));
        }
        for (path, rx) in pending {
            match rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
            {
                Ok(Some(d)) => writeln!(out, "{}", d.line(unit))?,
                Ok(None) => (),
                Err(e) => {
                    eprintln!("df: {}: {e}", clean(path));
                    failed = true;
                }
            }
        }
    }
    Ok(failed as i32)
}

// SystemMemoryListInformation (80) starts with ZeroPageCount and
// FreePageCount. Reject unexpected native layouts instead of reporting
// standby pages or the Linux "free" approximation.
fn idle_pages() -> Option<usize> {
    use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
    let mut pages = [0usize; 22];
    let capacity = std::mem::size_of_val(&pages) as u32;
    let mut returned = 0;
    let status =
        unsafe { NtQuerySystemInformation(80, pages.as_mut_ptr().cast(), capacity, &mut returned) };
    if status < 0 || returned != capacity {
        return None;
    }
    pages[0].checked_add(pages[1])
}

fn free(args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let details = tr(
        concat!(
            "查看 Windows 内存。-b 字节，-k KiB（默认），-m MiB，-g GiB，-h 自动单位。\n",
            "  长选项 --bytes --kibi --mebi --gibi --human（或 --human-readable）。\n",
            "  -s, --seconds 每隔指定秒数采样，范围 0.001 到 86400 秒。-c, --count 限制次数（默认间隔 1 秒）。\n",
            "  Used = Total - Available。Free 仅含空闲和已清零页，页列表不可读时为 N/A。\n",
            "  Commit 是提交量，Limit 是提交上限。无 Linux shared、buff/cache 和 Swap 等价字段。"
        ),
        concat!(
            "Windows memory. -b bytes, -k KiB (default), -m MiB, -g GiB, -h human readable.\n",
            "  Long forms: --bytes --kibi --mebi --gibi --human (or --human-readable).\n",
            "  -s, --seconds repeat every 0.001 to 86400 seconds. -c, --count limit samples (default interval 1 second).\n",
            "  Used = Total - Available. Free counts free and zero pages only, N/A when unavailable.\n",
            "  Commit and Limit are committed bytes and commit limit. No Linux shared, buff/cache or Swap equivalents."
        ),
    );
    if help(
        &args,
        out,
        "free",
        "[-b|-k|-m|-g|-h] [-s SEC] [-c COUNT]",
        details,
        "-h -s 0.5 -c 3",
    )? {
        return Ok(0);
    }
    let mut it = args.into_iter();
    let mut unit = Unit(1);
    let mut count = None;
    let mut delay = None;
    while let Some(a) = it.next() {
        if let Some(u) = Unit::parse(&a) {
            unit = u
        } else if let Some(v) = option(&a, "-s", "--seconds", &mut it)? {
            let n = v.parse::<f64>()?;
            if !(0.001..=86400.0).contains(&n) {
                return Err("interval must be 0.001..86400 seconds".into());
            }
            delay = Some(Duration::from_secs_f64(n));
        } else if let Some(v) = option(&a, "-c", "--count", &mut it)? {
            let n = v.parse::<u64>()?;
            if n == 0 {
                return Err("count must be positive".into());
            }
            count = Some(n);
        } else {
            return Err(format!("unsupported option: {a}").into());
        }
    }
    let mut left = count.unwrap_or(if delay.is_some() { u64::MAX } else { 1 });
    writeln!(
        out,
        "Total({})\tUsed\tFree\tAvailable\tCommit\tLimit",
        unit.label()
    )?;
    loop {
        let mut info = PERFORMANCE_INFORMATION::default();
        if unsafe { K32GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
            == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let show = |pages: usize| unit.format((pages as u64) * (info.PageSize as u64));
        let free = idle_pages()
            .filter(|n| *n <= info.PhysicalTotal)
            .map(show)
            .unwrap_or_else(|| "N/A".into());
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}",
            show(info.PhysicalTotal),
            show(info.PhysicalTotal.saturating_sub(info.PhysicalAvailable)),
            free,
            show(info.PhysicalAvailable),
            show(info.CommitTotal),
            show(info.CommitLimit)
        )?;
        out.flush()?;
        left -= 1;
        if left == 0 {
            break;
        }
        std::thread::sleep(delay.unwrap_or(Duration::from_secs(1)));
    }
    Ok(0)
}

#[test]
fn quota_and_volume_are_independent() {
    let d = Disk {
        root: "X:\\".into(),
        total: 100,
        available: 20,
        volume_free: 500,
    };
    assert_eq!(d.line(Unit(0)), "100\t80\t20\t500\t80%\tX:\\");
}
