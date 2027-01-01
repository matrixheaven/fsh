//! Human-facing messages only. Protocol tokens and command names are locale-independent.

fn chinese(locale: Option<&str>) -> bool {
    if let Some(tag) = locale {
        return tag
            .split(['-', '_', '.', '@'])
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("zh"));
    }
    #[cfg(windows)]
    {
        // PRIMARYLANGID strips the sublanguage (e.g. Taiwan or mainland China).
        let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        id & 0x3ff == 0x04
    }
    #[cfg(not(windows))]
    false
}

pub fn zh() -> bool {
    static STARTUP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STARTUP.get_or_init(|| chinese(crate::applets::env_locale_cat("LC_MESSAGES").as_deref()))
}

pub fn tr<'a>(cn: &'a str, en: &'a str) -> &'a str {
    if zh() {
        cn
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_tags() {
        for tag in ["zh", "zh_CN.UTF-8", "zh-Hant-TW", "ZH_hk"] {
            assert!(super::chinese(Some(tag)));
        }
        for tag in ["en-US", "POSIX", "C.UTF-8", "fr_FR", "ja", "zhx"] {
            assert!(!super::chinese(Some(tag)));
        }
    }
}
