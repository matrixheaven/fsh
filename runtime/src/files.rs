#[cfg(unix)]
use std::fs;
#[cfg(windows)]
use std::fs::OpenOptions;
use std::{fs::File, path::Path};
/// Return `(dev/volume, ino/file_index, nlink)` for `p` (`follow` = follow symlinks).
pub fn file_id_nlink(p: &Path, follow: bool) -> Option<(u64, u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = if follow {
            fs::metadata(p)
        } else {
            fs::symlink_metadata(p)
        }
        .ok()?;
        Some((m.dev(), m.ino(), m.nlink()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let flags = FILE_FLAG_BACKUP_SEMANTICS
            | if follow {
                0
            } else {
                FILE_FLAG_OPEN_REPARSE_POINT
            };
        let file = OpenOptions::new()
            .access_mode(0)
            .custom_flags(flags)
            .open(p)
            .ok()?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        if ok == 0 {
            return None;
        }
        let idx = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
        Some((
            info.dwVolumeSerialNumber as u64,
            idx,
            info.nNumberOfLinks as u64,
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (p, follow);
        None
    }
}

pub fn same_file_id(a: &Path, b: &Path, follow_a: bool, follow_b: bool) -> bool {
    match (file_id_nlink(a, follow_a), file_id_nlink(b, follow_b)) {
        (Some((d1, i1, _)), Some((d2, i2, _))) => d1 == d2 && i1 == i2,
        _ => false,
    }
}
pub fn file_id_of_file(f: &File) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = f.metadata().ok()?;
        Some((m.dev(), m.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) };
        if ok == 0 {
            return None;
        }
        let idx = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
        Some((info.dwVolumeSerialNumber as u64, idx))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = f;
        None
    }
}
