#[cfg(unix)]
use libc::{SIGCONT as CONT, SIGSTOP as STOP, SIGTSTP as TSTP, SIGTTIN as TTIN, SIGTTOU as TTOU};
#[cfg(windows)]
const CONT: i32 = 18;
#[cfg(windows)]
const STOP: i32 = 19;
#[cfg(windows)]
const TSTP: i32 = 20;
#[cfg(windows)]
const TTIN: i32 = 21;
#[cfg(windows)]
const TTOU: i32 = 22;

pub(crate) fn is_stop_or_continue(sig: i32) -> bool {
    [CONT, STOP, TSTP, TTIN, TTOU].contains(&sig)
}

pub const SIGNALS: &[(i32, &str)] = &[
    (1, "HUP"),
    (2, "INT"),
    (3, "QUIT"),
    (4, "ILL"),
    (5, "TRAP"),
    (6, "ABRT"),
    (7, "BUS"),
    (8, "FPE"),
    (9, "KILL"),
    (10, "USR1"),
    (11, "SEGV"),
    (12, "USR2"),
    (13, "PIPE"),
    (14, "ALRM"),
    (15, "TERM"),
    (16, "STKFLT"),
    (17, "CHLD"),
    (CONT, "CONT"),
    (STOP, "STOP"),
    (TSTP, "TSTP"),
    (TTIN, "TTIN"),
    (TTOU, "TTOU"),
    (23, "URG"),
    (24, "XCPU"),
    (25, "XFSZ"),
    (26, "VTALRM"),
    (27, "PROF"),
    (28, "WINCH"),
    (29, "IO"),
    (30, "PWR"),
    (31, "SYS"),
];

pub fn sig_num(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return if (0..=64).contains(&n) { Some(n) } else { None };
    }
    let u = s.to_ascii_uppercase();
    let u = u.strip_prefix("SIG").unwrap_or(&u);
    if u == "EXIT" {
        return Some(0);
    }
    SIGNALS.iter().find(|(_, n)| *n == u).map(|(k, _)| *k)
}

pub fn sig_name(n: i32) -> Option<&'static str> {
    SIGNALS.iter().find(|(k, _)| *k == n).map(|(_, s)| *s)
}
