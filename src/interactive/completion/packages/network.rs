//! One HTTPS hop per process. Never pass a redirect to curl before checking it.
use super::*;
use std::process::{Command, Stdio};
pub(super) fn repo(s: &str) -> bool {
    s.split_once('/').is_some_and(|(a, b)| {
        [a, b].iter().all(|x| {
            !x.is_empty()
                && x.len() <= 100
                && !x.starts_with('.')
                && !x.contains("..")
                && x.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    })
}
#[cfg(windows)]
fn curl() -> Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0; 32768];
    let n = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    } as usize;
    if n == 0 || n >= buf.len() {
        return Err("no System32".into());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])).join("curl.exe"))
}
#[cfg(not(windows))]
fn curl() -> Result<PathBuf> {
    Ok("/usr/bin/curl".into())
}
fn allowed(url: &str) -> bool {
    url.len() <= 8192
        && url.is_ascii()
        && !url.contains(['\\', '#'])
        && !url.bytes().any(|b| b <= 32 || b == 127)
        && url
            .strip_prefix("https://")
            .and_then(|s| s.split_once('/'))
            .is_some_and(|(host, _)| {
                url == SNAPSHOT_URL
                    || matches!(
                        host,
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
            })
}
pub(super) fn fetch(mut url: String, limit: usize, since: u64) -> Result<Option<String>> {
    let exe = curl()?;
    let transport_limit = limit.max(16384);
    for _ in 0..4 {
        if !allowed(&url) {
            return Err("refused redirect".into());
        }
        let mut command = Command::new(&exe);
        command
            .env_clear()
            .current_dir(exe.parent().unwrap())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .args([
                "-q",
                "--silent",
                "--globoff",
                "--proto",
                "=https",
                "--connect-timeout",
                "8",
                "--max-time",
                "25",
                "--max-filesize",
                &transport_limit.to_string(),
                "--write-out",
                "\n%{http_code} %{redirect_url}",
            ]);
        #[cfg(windows)]
        command.env("SystemRoot", exe.parent().unwrap().parent().unwrap());
        if since != 0 {
            command.args(["--time-cond", &http_date(since)]);
        }
        let mut child = command.arg(&url).spawn().map_err(io)?;
        let mut bytes = Vec::new();
        let result = child
            .stdout
            .take()
            .unwrap()
            .take((transport_limit + 8200) as u64)
            .read_to_end(&mut bytes);
        let status = child.wait().map_err(io)?;
        result.map_err(io)?;
        if bytes.len() >= transport_limit + 8200 || !status.success() {
            return Err(format!("download failed ({status})"));
        }
        let s = String::from_utf8(bytes).map_err(|_| "expected UTF-8")?;
        let (body, tail) = s.rsplit_once('\n').ok_or("missing HTTP status")?;
        let (code, next) = tail.split_once(' ').ok_or("invalid HTTP status")?;
        match code {
            "304" if since != 0 => return Ok(None),
            "301" | "302" | "303" | "307" | "308" => url = next.into(),
            "200" if body.len() <= limit => return Ok(Some(body.into())),
            _ => return Err(format!("HTTP {code} or size exceeded")),
        }
    }
    Err("too many redirects".into())
}
// IMF-fixdate for an If-Modified-Since request. Never let curl interpret a
// local filename as a date.
fn http_date(t: u64) -> String {
    let mut days = t / 86400;
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days % 7) as usize];
    let mut year = 1970;
    let leap = |y| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    while days >= 365 + leap(year) as u64 {
        days -= 365 + leap(year) as u64;
        year += 1;
    }
    let mut month = 0;
    for n in [
        31,
        28 + leap(year) as u64,
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if days < n {
            break;
        }
        days -= n;
        month += 1;
    }
    format!(
        "{weekday}, {:02} {} {year} {:02}:{:02}:{:02} GMT",
        days + 1,
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][month],
        t / 3600 % 24,
        t / 60 % 60,
        t % 60
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn destinations() {
        for u in [
            "http://github.com/a",
            "https://github.com@evil.com/a",
            "https://github.com.evil.com/a",
            "https://localhost/a",
            "https://github.com/a\\b",
        ] {
            assert!(!allowed(u))
        }
        assert!(allowed(
            "https://release-assets.githubusercontent.com/a?x=y"
        ));
        assert!(allowed(SNAPSHOT_URL));
        assert!(!allowed(
            "https://raw.githubusercontent.com/other/repo/main/catalog/distribution/current"
        ));
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }
}
