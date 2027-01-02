// ========================================================================= civil date math

/// Howard Hinnant's algorithm: days since 1970-01-01 -> (year, month 1..12, day 1..31).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

/// (year, month 1..12, day 1..31) -> days since 1970-01-01.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn day_of_year(y: i64, m: u32, d: u32) -> u32 {
    const OFF: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let mut doy = OFF[(m.saturating_sub(1) as usize).min(11)] + d;
    if m > 2 && is_leap(y) {
        doy += 1;
    }
    doy
}

/// 0 = Sunday .. 6 = Saturday
pub fn weekday_sun0(days: i64) -> u32 {
    let r = (days + 4).rem_euclid(7);
    r as u32
}

/// Nth weekday (1-based; e.g. 2nd Sunday = (2, 0)) of `(y, m)` as days since epoch.
fn nth_weekday_of_month(y: i64, m: u32, nth: u32, wd_sun0: u32) -> i64 {
    let first = days_from_civil(y, m, 1);
    let first_wd = weekday_sun0(first);
    let delta = (wd_sun0 + 7 - first_wd) % 7;
    first + delta as i64 + ((nth - 1) * 7) as i64
}

/// Last weekday (`wd_sun0`, 0=Sun) of `(y, m)` as days since epoch.
fn last_weekday_of_month(y: i64, m: u32, wd_sun0: u32) -> i64 {
    let next_first = if m == 12 {
        days_from_civil(y + 1, 1, 1)
    } else {
        days_from_civil(y, m + 1, 1)
    };
    let last = next_first - 1;
    let last_wd = weekday_sun0(last);
    let back = (last_wd + 7 - wd_sun0) % 7;
    last - back as i64
}

#[derive(Clone, Copy)]
enum DstRule {
    None,
    Us, // 2nd Sun Mar 02:00 local std -> 1st Sun Nov 02:00 local dst
    Eu, // last Sun Mar 01:00 UTC -> last Sun Oct 01:00 UTC
    Au, // 1st Sun Oct 02:00 local std -> 1st Sun Apr 03:00 local dst
    Nz, // last Sun Sep 02:00 local std -> 1st Sun Apr 03:00 local dst
}

fn is_dst_at(unix_secs: i64, std_off: i64, rule: DstRule) -> bool {
    let (y, _, _) = civil_from_days((unix_secs + std_off).div_euclid(86400));
    match rule {
        DstRule::None => false,
        DstRule::Us => {
            let start = nth_weekday_of_month(y, 3, 2, 0) * 86400 + 2 * 3600 - std_off;
            let end = nth_weekday_of_month(y, 11, 1, 0) * 86400 + 2 * 3600 - (std_off + 3600);
            unix_secs >= start && unix_secs < end
        }
        DstRule::Eu => {
            let start = last_weekday_of_month(y, 3, 0) * 86400 + 3600;
            let end = last_weekday_of_month(y, 10, 0) * 86400 + 3600;
            unix_secs >= start && unix_secs < end
        }
        DstRule::Au => {
            let start = nth_weekday_of_month(y, 10, 1, 0) * 86400 + 2 * 3600 - std_off;
            let end = nth_weekday_of_month(y, 4, 1, 0) * 86400 + 3 * 3600 - (std_off + 3600);
            unix_secs >= start || unix_secs < end
        }
        DstRule::Nz => {
            let start = last_weekday_of_month(y, 9, 0) * 86400 + 2 * 3600 - std_off;
            let end = nth_weekday_of_month(y, 4, 1, 0) * 86400 + 3 * 3600 - (std_off + 3600);
            unix_secs >= start || unix_secs < end
        }
    }
}

#[cfg(unix)]
fn lookup_zoneinfo(name: &str, unix_secs: i64) -> Option<(i64, String)> {
    if name.contains("..") || name.starts_with('/') {
        return None;
    }
    let bytes = std::fs::read(format!("/usr/share/zoneinfo/{}", name)).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
        return None;
    }
    let ver = bytes[4];
    let rd_u32 = |off: usize| -> Option<u32> {
        Some(u32::from_be_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let rd_i32 = |off: usize| -> Option<i32> {
        Some(i32::from_be_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let rd_i64 = |off: usize| -> Option<i64> {
        Some(i64::from_be_bytes(
            bytes.get(off..off + 8)?.try_into().ok()?,
        ))
    };
    let parse_block = |hdr: usize, v2: bool| -> Option<(i64, String)> {
        let ttisutcnt = rd_u32(hdr + 20)? as usize;
        let ttisstdcnt = rd_u32(hdr + 24)? as usize;
        let leapcnt = rd_u32(hdr + 28)? as usize;
        let timecnt = rd_u32(hdr + 32)? as usize;
        let typecnt = rd_u32(hdr + 36)? as usize;
        let charcnt = rd_u32(hdr + 40)? as usize;
        if typecnt == 0 {
            return None;
        }
        let ts_size = if v2 { 8 } else { 4 };
        let t_off = hdr + 44;
        let idx_off = t_off + timecnt * ts_size;
        let type_off = idx_off + timecnt;
        let abbr_off = type_off + typecnt * 6;
        let _end = abbr_off + charcnt + leapcnt * (ts_size + 4) + ttisstdcnt + ttisutcnt;
        if abbr_off + charcnt > bytes.len() {
            return None;
        }
        let mut chosen = 0usize;
        if timecnt > 0 {
            let mut found = None;
            for k in 0..timecnt {
                let ts = if v2 {
                    rd_i64(t_off + k * 8)?
                } else {
                    rd_i32(t_off + k * 4)? as i64
                };
                if ts <= unix_secs {
                    found = Some(k);
                } else {
                    break;
                }
            }
            if let Some(k) = found {
                chosen = *bytes.get(idx_off + k)? as usize;
            }
        }
        if chosen >= typecnt {
            chosen = 0;
        }
        let gmtoff = rd_i32(type_off + chosen * 6)? as i64;
        let a_idx = *bytes.get(type_off + chosen * 6 + 5)? as usize;
        let abbr_slice = bytes.get(abbr_off + a_idx..abbr_off + charcnt)?;
        let nul = abbr_slice
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(abbr_slice.len());
        let abbr = String::from_utf8_lossy(&abbr_slice[..nul]).into_owned();
        Some((gmtoff, abbr))
    };
    if ver == b'2' || ver == b'3' {
        let ttisutcnt = rd_u32(20)? as usize;
        let ttisstdcnt = rd_u32(24)? as usize;
        let leapcnt = rd_u32(28)? as usize;
        let timecnt = rd_u32(32)? as usize;
        let typecnt = rd_u32(36)? as usize;
        let charcnt = rd_u32(40)? as usize;
        let v2_hdr =
            44 + timecnt * 5 + typecnt * 6 + charcnt + leapcnt * 8 + ttisstdcnt + ttisutcnt;
        if bytes.get(v2_hdr..v2_hdr + 4) == Some(b"TZif") {
            if let Some(r) = parse_block(v2_hdr, true) {
                return Some(r);
            }
        }
    }
    parse_block(0, false)
}

fn lookup_iana_builtin(name: &str, unix_secs: i64) -> Option<(i64, String)> {
    // Handle Etc/GMT[+-]N (note IANA inverted sign: Etc/GMT-8 = +08:00, Etc/GMT+5 = -05:00)
    if let Some(rest) = name.strip_prefix("Etc/GMT") {
        if rest.is_empty() || rest == "+0" || rest == "-0" || rest == "0" {
            return Some((0, "GMT".into()));
        }
        if let Some(n_s) = rest.strip_prefix('+') {
            if let Ok(h) = n_s.parse::<i64>() {
                return Some((-h * 3600, format!("-{:02}", h)));
            }
        } else if let Some(n_s) = rest.strip_prefix('-') {
            if let Ok(h) = n_s.parse::<i64>() {
                return Some((h * 3600, format!("+{:02}", h)));
            }
        }
    }
    // (names, std_off_mins, std_abbr, dst_abbr, rule)
    const ZONES: &[(&[&str], i32, &str, &str, DstRule)] = &[
        (
            &[
                "UTC",
                "Etc/UTC",
                "Etc/Universal",
                "Etc/Zulu",
                "Universal",
                "Zulu",
                "Z",
            ],
            0,
            "UTC",
            "UTC",
            DstRule::None,
        ),
        (
            &["GMT", "Etc/GMT", "GMT0", "Etc/GMT0", "Greenwich"],
            0,
            "GMT",
            "GMT",
            DstRule::None,
        ),
        (
            &["Asia/Tokyo", "Japan", "JST"],
            540,
            "JST",
            "JST",
            DstRule::None,
        ),
        (
            &["Asia/Seoul", "ROK", "KST"],
            540,
            "KST",
            "KST",
            DstRule::None,
        ),
        (
            &[
                "Asia/Shanghai",
                "Asia/Chongqing",
                "Asia/Harbin",
                "Asia/Urumqi",
                "Asia/Macau",
                "PRC",
                "Asia/Taipei",
                "ROC",
            ],
            480,
            "CST",
            "CST",
            DstRule::None,
        ),
        (
            &["Asia/Hong_Kong", "Hongkong", "HKT"],
            480,
            "HKT",
            "HKT",
            DstRule::None,
        ),
        (
            &["Asia/Singapore", "Singapore", "SGT"],
            480,
            "+08",
            "+08",
            DstRule::None,
        ),
        (
            &[
                "Asia/Manila",
                "Asia/Kuala_Lumpur",
                "Asia/Makassar",
                "Asia/Brunei",
                "Australia/Perth",
            ],
            480,
            "+08",
            "+08",
            DstRule::None,
        ),
        (
            &[
                "Asia/Bangkok",
                "Asia/Ho_Chi_Minh",
                "Asia/Saigon",
                "Asia/Phnom_Penh",
                "Asia/Vientiane",
            ],
            420,
            "+07",
            "+07",
            DstRule::None,
        ),
        (
            &["Asia/Jakarta", "Asia/Pontianak", "WIB"],
            420,
            "WIB",
            "WIB",
            DstRule::None,
        ),
        (
            &["Asia/Kolkata", "Asia/Calcutta", "Asia/Colombo", "IST"],
            330,
            "IST",
            "IST",
            DstRule::None,
        ),
        (
            &["Asia/Kathmandu", "Asia/Katmandu"],
            345,
            "+0545",
            "+0545",
            DstRule::None,
        ),
        (
            &["Asia/Yangon", "Asia/Rangoon"],
            390,
            "+0630",
            "+0630",
            DstRule::None,
        ),
        (
            &["Asia/Dhaka", "Asia/Almaty", "Asia/Bishkek"],
            360,
            "+06",
            "+06",
            DstRule::None,
        ),
        (&["Asia/Karachi", "PKT"], 300, "PKT", "PKT", DstRule::None),
        (
            &["Asia/Tashkent", "Asia/Yekaterinburg"],
            300,
            "+05",
            "+05",
            DstRule::None,
        ),
        (&["Asia/Kabul"], 270, "+0430", "+0430", DstRule::None),
        (
            &["Asia/Dubai", "Asia/Muscat", "Asia/Baku", "Asia/Tbilisi"],
            240,
            "+04",
            "+04",
            DstRule::None,
        ),
        (
            &["Asia/Tehran", "Iran"],
            210,
            "+0330",
            "+0330",
            DstRule::None,
        ),
        (
            &["Europe/Moscow", "W-SU", "MSK"],
            180,
            "MSK",
            "MSK",
            DstRule::None,
        ),
        (
            &[
                "Asia/Riyadh",
                "Asia/Baghdad",
                "Asia/Qatar",
                "Asia/Kuwait",
                "Europe/Istanbul",
                "Turkey",
                "Africa/Nairobi",
            ],
            180,
            "+03",
            "+03",
            DstRule::None,
        ),
        (
            &["Africa/Johannesburg", "SAST"],
            120,
            "SAST",
            "SAST",
            DstRule::None,
        ),
        (
            &["Africa/Cairo", "Asia/Jerusalem", "Asia/Tel_Aviv"],
            120,
            "EET",
            "EET",
            DstRule::None,
        ),
        (&["Africa/Lagos", "WAT"], 60, "WAT", "WAT", DstRule::None),
        (
            &[
                "America/New_York",
                "US/Eastern",
                "America/Toronto",
                "America/Detroit",
                "America/Indiana/Indianapolis",
            ],
            -300,
            "EST",
            "EDT",
            DstRule::Us,
        ),
        (
            &["America/Chicago", "US/Central", "America/Winnipeg"],
            -360,
            "CST",
            "CDT",
            DstRule::Us,
        ),
        (
            &["America/Denver", "US/Mountain", "America/Edmonton"],
            -420,
            "MST",
            "MDT",
            DstRule::Us,
        ),
        (
            &["America/Los_Angeles", "US/Pacific", "America/Vancouver"],
            -480,
            "PST",
            "PDT",
            DstRule::Us,
        ),
        (
            &["America/Anchorage", "US/Alaska"],
            -540,
            "AKST",
            "AKDT",
            DstRule::Us,
        ),
        (
            &["America/Halifax", "Canada/Atlantic"],
            -240,
            "AST",
            "ADT",
            DstRule::Us,
        ),
        (
            &["America/St_Johns", "Canada/Newfoundland"],
            -210,
            "NST",
            "NDT",
            DstRule::Us,
        ),
        (
            &["America/Phoenix", "US/Arizona"],
            -420,
            "MST",
            "MST",
            DstRule::None,
        ),
        (
            &["Pacific/Honolulu", "US/Hawaii", "HST"],
            -600,
            "HST",
            "HST",
            DstRule::None,
        ),
        (&["America/Mexico_City"], -360, "CST", "CST", DstRule::None),
        (
            &["America/Bogota", "America/Lima", "America/Panama"],
            -300,
            "-05",
            "-05",
            DstRule::None,
        ),
        (&["America/Santiago"], -240, "-04", "-04", DstRule::None),
        (
            &[
                "America/Sao_Paulo",
                "America/Argentina/Buenos_Aires",
                "America/Montevideo",
            ],
            -180,
            "-03",
            "-03",
            DstRule::None,
        ),
        (
            &["Europe/London", "GB", "GB-Eire", "Europe/Belfast"],
            0,
            "GMT",
            "BST",
            DstRule::Eu,
        ),
        (&["Europe/Dublin", "Eire"], 0, "GMT", "IST", DstRule::Eu),
        (
            &["Europe/Lisbon", "Portugal", "Atlantic/Canary", "WET"],
            0,
            "WET",
            "WEST",
            DstRule::Eu,
        ),
        (
            &[
                "Europe/Paris",
                "Europe/Berlin",
                "Europe/Rome",
                "Europe/Madrid",
                "Europe/Amsterdam",
                "Europe/Brussels",
                "Europe/Vienna",
                "Europe/Zurich",
                "Europe/Stockholm",
                "Europe/Oslo",
                "Europe/Copenhagen",
                "Europe/Warsaw",
                "Europe/Prague",
                "Europe/Budapest",
                "Europe/Belgrade",
                "CET",
            ],
            60,
            "CET",
            "CEST",
            DstRule::Eu,
        ),
        (
            &[
                "Europe/Athens",
                "Europe/Helsinki",
                "Europe/Bucharest",
                "Europe/Sofia",
                "Europe/Kyiv",
                "Europe/Kiev",
                "Europe/Riga",
                "Europe/Tallinn",
                "Europe/Vilnius",
                "EET",
            ],
            120,
            "EET",
            "EEST",
            DstRule::Eu,
        ),
        (
            &[
                "Australia/Sydney",
                "Australia/Melbourne",
                "Australia/Hobart",
                "Australia/Canberra",
                "Australia/NSW",
            ],
            600,
            "AEST",
            "AEDT",
            DstRule::Au,
        ),
        (
            &["Australia/Brisbane", "Australia/Queensland", "AEST"],
            600,
            "AEST",
            "AEST",
            DstRule::None,
        ),
        (
            &["Australia/Adelaide", "Australia/South"],
            570,
            "ACST",
            "ACDT",
            DstRule::Au,
        ),
        (
            &["Australia/Darwin", "Australia/North"],
            570,
            "ACST",
            "ACST",
            DstRule::None,
        ),
        (
            &["Pacific/Auckland", "NZ"],
            720,
            "NZST",
            "NZDT",
            DstRule::Nz,
        ),
        // Fixed US abbreviations
        (&["EST"], -300, "EST", "EST", DstRule::None),
        (&["EDT"], -240, "EDT", "EDT", DstRule::None),
        (&["CDT"], -300, "CDT", "CDT", DstRule::None),
        (&["MST"], -420, "MST", "MST", DstRule::None),
        (&["MDT"], -360, "MDT", "MDT", DstRule::None),
        (&["PST"], -480, "PST", "PST", DstRule::None),
        (&["PDT"], -420, "PDT", "PDT", DstRule::None),
        (&["CEST"], 120, "CEST", "CEST", DstRule::None),
        (&["EEST"], 180, "EEST", "EEST", DstRule::None),
        (&["BST"], 60, "BST", "BST", DstRule::None),
        (&["AEDT"], 660, "AEDT", "AEDT", DstRule::None),
    ];
    for &(names, std_min, std_abbr, dst_abbr, rule) in ZONES {
        if names.iter().any(|&z| z.eq_ignore_ascii_case(name)) {
            let std_off = (std_min as i64) * 60;
            if is_dst_at(unix_secs, std_off, rule) {
                return Some((std_off + 3600, dst_abbr.into()));
            }
            return Some((std_off, std_abbr.into()));
        }
    }
    None
}

/// Parse POSIX TZ format: STD[+/-]HH[:MM[:SS]][DST...] (POSIX sign is WEST of UTC).
fn parse_posix_tz(t: &str, unix_secs: i64) -> Option<(i64, String)> {
    let bytes = t.as_bytes();
    let (name, rest) = if bytes.first() == Some(&b'<') {
        let end = t.find('>')?;
        (&t[1..end], &t[end + 1..])
    } else {
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i == 0 || i == bytes.len() {
            return None;
        }
        (&t[..i], &t[i..])
    };
    let (sign, num_start) = if let Some(r) = rest.strip_prefix('+') {
        (-1i64, r)
    } else if let Some(r) = rest.strip_prefix('-') {
        (1i64, r)
    } else {
        (-1i64, rest)
    };
    let nb = num_start.as_bytes();
    let mut k = 0;
    while k < nb.len() && (nb[k].is_ascii_digit() || nb[k] == b':') {
        k += 1;
    }
    if k == 0 {
        return None;
    }
    let mut parts = num_start[..k].split(':');
    let h = parts.next()?.parse::<i64>().ok()?;
    let m = parts
        .next()
        .and_then(|x| x.parse::<i64>().ok())
        .unwrap_or(0);
    let s = parts
        .next()
        .and_then(|x| x.parse::<i64>().ok())
        .unwrap_or(0);
    let std_off = sign * (h * 3600 + m * 60 + s);
    let tail = &num_start[k..];
    if !tail.is_empty() && tail.as_bytes()[0].is_ascii_alphabetic() {
        let mut d_end = 0;
        while d_end < tail.len() && tail.as_bytes()[d_end].is_ascii_alphabetic() {
            d_end += 1;
        }
        let dst_name = &tail[..d_end];
        if is_dst_at(unix_secs, std_off, DstRule::Us) {
            return Some((std_off + 3600, dst_name.to_string()));
        }
    }
    Some((std_off, name.to_string()))
}

/// Resolve TZ offset in seconds east of UTC, plus zone name, at `unix_secs`.
/// Returns `(offset_secs, zone_name, unknown_tz_warning)`.
pub fn resolve_tz_at(
    tz: Option<&str>,
    utc: bool,
    unix_secs: i64,
) -> (i64, String, Option<String>) {
    if utc {
        return (0, "UTC".into(), None);
    }
    let Some(raw) = tz else {
        let (o, n) = local_tz_offset_at(unix_secs);
        return (o, n, None);
    };
    let t = raw.trim().strip_prefix(':').unwrap_or(raw.trim());
    if t.is_empty() {
        return (0, "UTC".into(), None);
    }
    #[cfg(unix)]
    if let Some((o, n)) = lookup_zoneinfo(t, unix_secs) {
        return (o, n, None);
    }
    if let Some((o, n)) = lookup_iana_builtin(t, unix_secs) {
        return (o, n, None);
    }
    if let Some((o, n)) = parse_posix_tz(t, unix_secs) {
        return (o, n, None);
    }
    (0, "UTC".into(), Some(t.to_string()))
}

#[cfg(windows)]
fn local_tz_offset_at(unix_secs: i64) -> (i64, String) {
    #[repr(C)]
    #[allow(dead_code)]
    struct SystemTimeW {
        year: u16,
        month: u16,
        dow: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[repr(C)]
    #[allow(dead_code)]
    struct TzInfo {
        bias: i32,
        std_name: [u16; 32],
        std_date: SystemTimeW,
        std_bias: i32,
        dst_name: [u16; 32],
        dst_date: SystemTimeW,
        dst_bias: i32,
    }
    extern "system" {
        fn GetTimeZoneInformation(lp: *mut TzInfo) -> u32;
        fn GetTimeZoneInformationForYear(
            w_year: u16,
            pdtzi: *const std::ffi::c_void,
            ptzi: *mut TzInfo,
        ) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            lp_tzi: *const TzInfo,
            lp_utc: *const SystemTimeW,
            lp_local: *mut SystemTimeW,
        ) -> i32;
    }
    let fmt_name = |east: i64| -> String {
        if east == 0 {
            "UTC".into()
        } else {
            let s = if east >= 0 { '+' } else { '-' };
            let a = east.unsigned_abs();
            format!("UTC{}{:02}{:02}", s, a / 3600, (a % 3600) / 60)
        }
    };
    unsafe {
        let days = unix_secs.div_euclid(86400);
        let rem = unix_secs.rem_euclid(86400);
        let (y, m, d) = civil_from_days(days);
        if (1601..=9999).contains(&y) {
            let utc_st = SystemTimeW {
                year: y as u16,
                month: m as u16,
                dow: weekday_sun0(days) as u16,
                day: d as u16,
                hour: (rem / 3600) as u16,
                minute: ((rem % 3600) / 60) as u16,
                second: (rem % 60) as u16,
                ms: 0,
            };
            let mut tzi: TzInfo = std::mem::zeroed();
            let tzi_ptr =
                if GetTimeZoneInformationForYear(utc_st.year, std::ptr::null(), &mut tzi) != 0 {
                    &tzi as *const TzInfo
                } else {
                    std::ptr::null()
                };
            let mut local_st: SystemTimeW = std::mem::zeroed();
            if SystemTimeToTzSpecificLocalTime(tzi_ptr, &utc_st, &mut local_st) != 0 {
                let local_days = days_from_civil(
                    local_st.year as i64,
                    local_st.month as u32,
                    local_st.day as u32,
                );
                let local_epoch = local_days * 86400
                    + (local_st.hour as i64) * 3600
                    + (local_st.minute as i64) * 60
                    + (local_st.second as i64);
                let east = local_epoch - unix_secs;
                return (east, fmt_name(east));
            }
        }
        // Fallback outside Win32 SYSTEMTIME year range (1601..=9999) or API error
        let mut tzi: TzInfo = std::mem::zeroed();
        let kind = GetTimeZoneInformation(&mut tzi);
        let bias_min = match kind {
            2 => tzi.bias + tzi.dst_bias,
            1 => tzi.bias + tzi.std_bias,
            _ => tzi.bias,
        };
        // Windows bias is UTC = local + bias => offset east = -bias
        let east = -(bias_min as i64) * 60;
        (east, fmt_name(east))
    }
}

#[cfg(not(windows))]
fn local_tz_offset_at(unix_secs: i64) -> (i64, String) {
    unsafe {
        if let Some(t) = libc::time_t::try_from(unix_secs).ok() {
            let mut tm: libc::tm = std::mem::zeroed();
            if !libc::localtime_r(&t, &mut tm).is_null() {
                let off = tm.tm_gmtoff as i64;
                let name = if !tm.tm_zone.is_null() {
                    std::ffi::CStr::from_ptr(tm.tm_zone)
                        .to_string_lossy()
                        .into_owned()
                } else {
                    "UTC".into()
                };
                return (off, name);
            }
        }
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&now, &mut tm).is_null() {
            let off = tm.tm_gmtoff as i64;
            let name = if !tm.tm_zone.is_null() {
                std::ffi::CStr::from_ptr(tm.tm_zone)
                    .to_string_lossy()
                    .into_owned()
            } else {
                "UTC".into()
            };
            return (off, name);
        }
        (0, "UTC".into())
    }
}

#[inline(never)]
fn push_date_num(
    out: &mut String,
    val: i64,
    def_width: usize,
    explicit_width: Option<usize>,
    pad: Option<char>,
    default_pad: char,
) {
    use std::fmt::Write;
    let width = explicit_width.unwrap_or(def_width);
    let p = match pad {
        Some('-') => None,
        Some('_') => Some(' '),
        Some('0') => Some('0'),
        _ => Some(default_pad),
    };
    let _ = match p {
        None => write!(out, "{}", val),
        Some('0') => write!(out, "{:0width$}", val, width = width),
        Some(_) => write!(out, "{:width$}", val, width = width),
    };
}

pub fn format_date(
    fmt: &str,
    unix_secs: i64,
    nanos: u32,
    off: i64,
    tz_name: &str,
) -> String {
    const DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const DAYS_LONG: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const MON_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MON_LONG: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];

    let local = unix_secs + off;
    let days = local.div_euclid(86400);
    let rem = local.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let hour = (rem / 3600) as u32;
    let min = ((rem % 3600) / 60) as u32;
    let sec = (rem % 60) as u32;
    let wday = weekday_sun0(days);
    let doy = day_of_year(y, m, d);
    let mon0 = (wday + 6) % 7;
    let thu_days = days + (3 - mon0 as i64);
    let (iso_y, iso_m, iso_d) = civil_from_days(thu_days);
    let iso_week = (day_of_year(iso_y, iso_m, iso_d) - 1) / 7 + 1;

    let mut out = String::with_capacity(fmt.len() + 16);
    let cs: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '%' || i + 1 >= cs.len() {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        let spec_start = i;
        i += 1;
        let mut pad: Option<char> = None;
        let mut upper = false;
        let mut swap_case = false;
        while i < cs.len() && matches!(cs[i], '-' | '_' | '0' | '^' | '#') {
            match cs[i] {
                '^' => upper = true,
                '#' => swap_case = true,
                c => pad = Some(c),
            }
            i += 1;
        }
        let push_case = |out: &mut String, s: &str, up: bool, sw: bool| {
            if up {
                out.push_str(&s.to_ascii_uppercase());
            } else if sw {
                for ch in s.chars() {
                    if ch.is_ascii_uppercase() {
                        out.push(ch.to_ascii_lowercase());
                    } else if ch.is_ascii_lowercase() {
                        out.push(ch.to_ascii_uppercase());
                    } else {
                        out.push(ch);
                    }
                }
            } else {
                out.push_str(s);
            }
        };
        let mut explicit_width: Option<usize> = None;
        if i < cs.len() && cs[i].is_ascii_digit() {
            let mut w = 0usize;
            while i < cs.len() && cs[i].is_ascii_digit() {
                w = w
                    .saturating_mul(10)
                    .saturating_add((cs[i] as u8 - b'0') as usize);
                i += 1;
            }
            explicit_width = Some(w.min(1024));
        }
        if i >= cs.len() {
            for &ch in &cs[spec_start..] {
                out.push(ch);
            }
            break;
        }
        match cs[i] {
            '%' => out.push('%'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'Y' => push_date_num(&mut out, y, 4, explicit_width, pad, '0'),
            'y' => push_date_num(&mut out, y.rem_euclid(100), 2, explicit_width, pad, '0'),
            'G' => push_date_num(&mut out, iso_y, 4, explicit_width, pad, '0'),
            'g' => push_date_num(&mut out, iso_y.rem_euclid(100), 2, explicit_width, pad, '0'),
            'C' => push_date_num(&mut out, y.div_euclid(100), 2, explicit_width, pad, '0'),
            'm' => push_date_num(&mut out, m as i64, 2, explicit_width, pad, '0'),
            'd' => push_date_num(&mut out, d as i64, 2, explicit_width, pad, '0'),
            'e' => push_date_num(&mut out, d as i64, 2, explicit_width, pad, ' '),
            'H' => push_date_num(&mut out, hour as i64, 2, explicit_width, pad, '0'),
            'k' => push_date_num(&mut out, hour as i64, 2, explicit_width, pad, ' '),
            'I' => {
                let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                push_date_num(&mut out, h12 as i64, 2, explicit_width, pad, '0');
            }
            'l' => {
                let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                push_date_num(&mut out, h12 as i64, 2, explicit_width, pad, ' ');
            }
            'M' => push_date_num(&mut out, min as i64, 2, explicit_width, pad, '0'),
            'S' => push_date_num(&mut out, sec as i64, 2, explicit_width, pad, '0'),
            'N' => {
                let mut full = String::with_capacity(9);
                push_date_num(&mut full, nanos as i64, 9, None, None, '0');
                match explicit_width {
                    Some(w) if w > 0 && w < 9 => out.push_str(&full[..w]),
                    Some(w) if w > 9 => {
                        out.push_str(&full);
                        for _ in 9..w {
                            out.push('0');
                        }
                    }
                    _ => out.push_str(&full),
                }
            }
            's' => push_date_num(
                &mut out,
                unix_secs,
                1,
                explicit_width,
                pad,
                if explicit_width.is_some() || pad.is_some() {
                    '0'
                } else {
                    '-'
                },
            ),
            'p' => push_case(
                &mut out,
                if hour < 12 { "AM" } else { "PM" },
                upper,
                swap_case,
            ),
            'P' => push_case(
                &mut out,
                if hour < 12 { "am" } else { "pm" },
                upper,
                swap_case,
            ),
            'a' => push_case(&mut out, DAYS_SHORT[wday as usize], upper, swap_case),
            'A' => push_case(&mut out, DAYS_LONG[wday as usize], upper, swap_case),
            'b' | 'h' => push_case(&mut out, MON_SHORT[(m - 1) as usize], upper, swap_case),
            'B' => push_case(&mut out, MON_LONG[(m - 1) as usize], upper, swap_case),
            'q' => push_date_num(
                &mut out,
                ((m - 1) / 3 + 1) as i64,
                1,
                explicit_width,
                pad,
                '0',
            ),
            'w' => push_date_num(&mut out, wday as i64, 1, None, Some('-'), '0'),
            'u' => push_date_num(
                &mut out,
                (if wday == 0 { 7 } else { wday }) as i64,
                1,
                None,
                Some('-'),
                '0',
            ),
            'j' => push_date_num(&mut out, doy as i64, 3, explicit_width, pad, '0'),
            'F' => {
                use std::fmt::Write;
                let _ = write!(out, "{:04}-{:02}-{:02}", y, m, d);
            }
            'T' => {
                use std::fmt::Write;
                let _ = write!(out, "{:02}:{:02}:{:02}", hour, min, sec);
            }
            'R' => {
                use std::fmt::Write;
                let _ = write!(out, "{:02}:{:02}", hour, min);
            }
            'D' => {
                use std::fmt::Write;
                let _ = write!(out, "{:02}/{:02}/{:02}", m, d, y.rem_euclid(100));
            }
            'r' => {
                use std::fmt::Write;
                let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                let _ = write!(
                    out,
                    "{:02}:{:02}:{:02} {}",
                    h12,
                    min,
                    sec,
                    if hour < 12 { "AM" } else { "PM" }
                );
            }
            ':' => {
                use std::fmt::Write;
                let mut colons = 1usize;
                while i + colons < cs.len() && cs[i + colons] == ':' && colons < 3 {
                    colons += 1;
                }
                if i + colons < cs.len() && cs[i + colons] == 'z' {
                    let sign = if off >= 0 { '+' } else { '-' };
                    let a = off.unsigned_abs();
                    let hh = a / 3600;
                    let mm = (a % 3600) / 60;
                    let ss = a % 60;
                    match colons {
                        1 => {
                            let _ = write!(out, "{}{:02}:{:02}", sign, hh, mm);
                        }
                        2 => {
                            let _ = write!(out, "{}{:02}:{:02}:{:02}", sign, hh, mm, ss);
                        }
                        _ => {
                            if ss != 0 {
                                let _ = write!(out, "{}{:02}:{:02}:{:02}", sign, hh, mm, ss);
                            } else if mm != 0 {
                                let _ = write!(out, "{}{:02}:{:02}", sign, hh, mm);
                            } else {
                                let _ = write!(out, "{}{:02}", sign, hh);
                            }
                        }
                    }
                    i += colons;
                } else {
                    for &ch in &cs[spec_start..=i] {
                        out.push(ch);
                    }
                }
            }
            'z' => {
                use std::fmt::Write;
                let sign = if off >= 0 { '+' } else { '-' };
                let a = off.unsigned_abs();
                let _ = write!(out, "{}{:02}{:02}", sign, a / 3600, (a % 3600) / 60);
            }
            'Z' => push_case(&mut out, tz_name, upper, swap_case),
            'c' => {
                use std::fmt::Write;
                let _ = write!(
                    out,
                    "{} {} {:2} {:02}:{:02}:{:02} {:04}",
                    DAYS_SHORT[wday as usize],
                    MON_SHORT[(m - 1) as usize],
                    d,
                    hour,
                    min,
                    sec,
                    y
                );
            }
            'x' => {
                use std::fmt::Write;
                let _ = write!(out, "{:02}/{:02}/{:02}", m, d, y.rem_euclid(100));
            }
            'X' => {
                use std::fmt::Write;
                let _ = write!(out, "{:02}:{:02}:{:02}", hour, min, sec);
            }
            'U' => {
                let wk = (doy - 1 + 7 - wday) / 7;
                push_date_num(&mut out, wk as i64, 2, explicit_width, pad, '0');
            }
            'W' => {
                let wk = (doy - 1 + 7 - mon0) / 7;
                push_date_num(&mut out, wk as i64, 2, explicit_width, pad, '0');
            }
            'V' => push_date_num(&mut out, iso_week as i64, 2, explicit_width, pad, '0'),
            _ => {
                for &ch in &cs[spec_start..=i] {
                    out.push(ch);
                }
            }
        }
        i += 1;
    }
    out
}

/// Split a GNU `env -S` / `--split-string` argument into separate arguments.
pub fn split_env_string(
    s: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut sq = false;
    let mut dq = false;
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < cs.len() {
        let ch = cs[i];
        if sq {
            if ch == '\'' {
                sq = false;
                i += 1;
            } else if ch == '\\' && i + 1 < cs.len() && matches!(cs[i + 1], '\'' | '\\') {
                cur.push(cs[i + 1]);
                i += 2;
            } else {
                cur.push(ch);
                i += 1;
            }
            continue;
        }
        if !dq && ch.is_ascii_whitespace() {
            if in_word {
                out.push(std::mem::take(&mut cur));
                in_word = false;
            }
            i += 1;
            continue;
        }
        if !dq && !in_word && ch == '#' {
            break;
        }
        if !dq && ch == '\'' {
            sq = true;
            in_word = true;
            i += 1;
            continue;
        }
        if ch == '"' {
            dq = !dq;
            in_word = true;
            i += 1;
            continue;
        }
        if ch == '\\' {
            i += 1;
            let Some(&nx) = cs.get(i) else {
                return Err("invalid backslash at end of string in -S".into());
            };
            i += 1;
            match nx {
                'c' => break,
                '_' => {
                    cur.push(' ');
                    in_word = true;
                }
                'n' => {
                    cur.push('\n');
                    in_word = true;
                }
                'r' => {
                    cur.push('\r');
                    in_word = true;
                }
                't' => {
                    cur.push('\t');
                    in_word = true;
                }
                'f' => {
                    cur.push('\x0c');
                    in_word = true;
                }
                'v' => {
                    cur.push('\x0b');
                    in_word = true;
                }
                '\\' | '\'' | '"' | '$' | '#' => {
                    cur.push(nx);
                    in_word = true;
                }
                _ => return Err(format!("invalid sequence '\\{}' in -S", nx)),
            }
            continue;
        }
        if ch == '$' {
            if cs.get(i + 1) == Some(&'{') {
                let start = i + 2;
                let mut end = start;
                while end < cs.len() && cs[end] != '}' {
                    end += 1;
                }
                if end >= cs.len() {
                    return Err("unterminated ${VARNAME} in -S".into());
                }
                let var: String = cs[start..end].iter().collect();
                let valid = !var.is_empty()
                    && (var.as_bytes()[0].is_ascii_alphabetic() || var.as_bytes()[0] == b'_')
                    && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                if !valid {
                    return Err(format!(
                        "only ${{VARNAME}} expansion is supported, error at: ${{{}}}",
                        var
                    ));
                }
                if let Some(val) = lookup(&var) {
                    cur.push_str(&val);
                }
                in_word = true;
                i = end + 1;
                continue;
            }
            return Err("only ${VARNAME} expansion is supported".into());
        }
        cur.push(ch);
        in_word = true;
        i += 1;
    }
    if sq || dq {
        return Err("no terminating quote in -S string".into());
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}
