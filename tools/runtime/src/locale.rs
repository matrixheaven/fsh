#[cfg(unix)]
use std::cmp::Ordering;
pub fn is_c_locale_val(v: Option<&str>) -> bool {
    matches!(v, Some("C" | "POSIX"))
}

pub fn is_comma_decimal_locale(loc: Option<&str>) -> bool {
    let Some(s) = loc else { return false };
    let low = s.to_ascii_lowercase();
    let lang = low.split(['_', '.', '@']).next().unwrap_or("");
    matches!(
        lang,
        "de" | "fr"
            | "es"
            | "it"
            | "pt"
            | "nl"
            | "pl"
            | "ru"
            | "sv"
            | "da"
            | "fi"
            | "nb"
            | "nn"
            | "no"
            | "cs"
            | "sk"
            | "hu"
            | "ro"
            | "bg"
            | "uk"
            | "tr"
            | "el"
            | "vi"
            | "id"
            | "hr"
            | "sr"
            | "sl"
            | "et"
            | "lv"
            | "lt"
            | "ca"
            | "eu"
            | "gl"
            | "is"
    )
}

#[cfg(unix)]
extern "C" {
    fn strcoll_l(
        s1: *const libc::c_char,
        s2: *const libc::c_char,
        locale: libc::locale_t,
    ) -> libc::c_int;
}

#[cfg(unix)]
pub struct CollateLocale(libc::locale_t);

#[cfg(unix)]
impl CollateLocale {
    pub fn new(name: Option<&str>) -> Option<Self> {
        let s = name?;
        let c = std::ffi::CString::new(s).ok()?;
        let loc =
            unsafe { libc::newlocale(libc::LC_COLLATE_MASK, c.as_ptr(), std::ptr::null_mut()) };
        if loc.is_null() {
            None
        } else {
            Some(Self(loc))
        }
    }

    pub fn cmp_bytes(&self, a: &[u8], b: &[u8]) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        // Handle embedded NUL bytes by comparing NUL-free segments with strcoll_l.
        let mut pa = 0usize;
        let mut pb = 0usize;
        loop {
            let ea = memchr::memchr(0, &a[pa..]).map_or(a.len(), |r| pa + r);
            let eb = memchr::memchr(0, &b[pb..]).map_or(b.len(), |r| pb + r);
            let mut ca = Vec::with_capacity(ea - pa + 1);
            ca.extend_from_slice(&a[pa..ea]);
            ca.push(0);
            let mut cb = Vec::with_capacity(eb - pb + 1);
            cb.extend_from_slice(&b[pb..eb]);
            cb.push(0);
            let r = unsafe {
                strcoll_l(
                    ca.as_ptr() as *const libc::c_char,
                    cb.as_ptr() as *const libc::c_char,
                    self.0,
                )
            };
            if r < 0 {
                return Ordering::Less;
            }
            if r > 0 {
                return Ordering::Greater;
            }
            let na = ea < a.len();
            let nb = eb < b.len();
            if !na && !nb {
                return Ordering::Equal;
            }
            if !na {
                return Ordering::Less;
            }
            if !nb {
                return Ordering::Greater;
            }
            pa = ea + 1;
            pb = eb + 1;
        }
    }
}

#[cfg(unix)]
impl Drop for CollateLocale {
    fn drop(&mut self) {
        unsafe {
            libc::freelocale(self.0);
        }
    }
}
