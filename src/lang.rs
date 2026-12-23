//! The languages the program talks in, and the one of the OS. Pure logic,
//! tested on any OS.

/// A language there is a [`crate::text::Text`] for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ko,
    Ja,
    ZhCn,
    ZhTw,
    De,
    Fr,
    Es,
}

impl Lang {
    pub const ALL: [Self; 8] = [
        Self::En,
        Self::Ko,
        Self::Ja,
        Self::ZhCn,
        Self::ZhTw,
        Self::De,
        Self::Fr,
        Self::Es,
    ];

    /// The stored name.
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ko => "ko",
            Self::Ja => "ja",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::De => "de",
            Self::Fr => "fr",
            Self::Es => "es",
        }
    }

    /// The language's name in itself.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ko => "한국어",
            Self::Ja => "日本語",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::De => "Deutsch",
            Self::Fr => "Français",
            Self::Es => "Español",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code().eq_ignore_ascii_case(code.trim()))
    }

    /// Whether egui's own fonts lack its letters.
    pub fn needs_font(self) -> bool {
        matches!(self, Self::Ko | Self::Ja | Self::ZhCn | Self::ZhTw)
    }
}

/// The language of a locale such as "ko_KR.UTF-8" or "zh-Hant-TW". Chinese
/// is Traditional in Taiwan, Hong Kong and Macau and Simplified elsewhere;
/// a language without a translation gets English.
#[cfg_attr(windows, allow(dead_code))]
pub fn from_locale(locale: &str) -> Lang {
    let name = locale.split(['.', '@']).next().unwrap_or_default().to_ascii_lowercase();
    let mut parts = name.split(['_', '-']);
    match parts.next() {
        Some("ko") => Lang::Ko,
        Some("ja") => Lang::Ja,
        Some("zh") if parts.any(|p| ["tw", "hk", "mo", "hant"].contains(&p)) => Lang::ZhTw,
        Some("zh") => Lang::ZhCn,
        Some("de") => Lang::De,
        Some("fr") => Lang::Fr,
        Some("es") => Lang::Es,
        _ => Lang::En,
    }
}

/// The locale of the messages, None when the environment names none but C.
#[cfg_attr(windows, allow(dead_code))]
pub fn env_locale(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(var).find(|value| {
        let name = value.split(['.', '@']).next().unwrap_or_default();
        !["", "C", "POSIX"].contains(&name)
    })
}

/// The language of a LANGID as `GetUserDefaultUILanguage` gives it: the
/// language in the low 10 bits, the region above.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn from_langid(langid: u16) -> Lang {
    match (langid & 0x3ff, langid >> 10) {
        (0x12, _) => Lang::Ko,
        (0x11, _) => Lang::Ja,
        // Taiwan, Hong Kong, Macau, and Traditional without a region.
        (0x04, 0x01 | 0x03 | 0x05 | 0x1f) => Lang::ZhTw,
        (0x04, _) => Lang::ZhCn,
        (0x07, _) => Lang::De,
        (0x0c, _) => Lang::Fr,
        (0x0a, _) => Lang::Es,
        _ => Lang::En,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_read_back() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("ZH-tw"), Some(Lang::ZhTw));
        for other in ["", "it", "zh", "system"] {
            assert_eq!(Lang::from_code(other), None, "{other}");
        }
    }

    #[test]
    fn locales() {
        for (locale, lang) in [
            ("ko_KR.UTF-8", Lang::Ko),
            ("ko-KR", Lang::Ko),
            ("ja", Lang::Ja),
            ("zh_CN.UTF-8", Lang::ZhCn),
            ("zh-Hans-SG", Lang::ZhCn),
            ("zh", Lang::ZhCn),
            ("zh_TW", Lang::ZhTw),
            ("zh_HK.UTF-8", Lang::ZhTw),
            ("zh-Hant-MO", Lang::ZhTw),
            ("de-AT", Lang::De),
            ("fr_FR@euro", Lang::Fr),
            ("es_MX.UTF-8", Lang::Es),
            ("en-KR", Lang::En),
            ("it_IT.UTF-8", Lang::En),
            ("kok_IN", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(from_locale(locale), lang, "{locale}");
        }
    }

    #[test]
    fn environment() {
        let locale = |vars: &[(&str, &str)]| {
            env_locale(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()))
        };
        assert_eq!(locale(&[]), None);
        assert_eq!(locale(&[("LANG", "C.UTF-8")]), None);
        assert_eq!(locale(&[("LANG", "ko_KR.UTF-8")]).as_deref(), Some("ko_KR.UTF-8"));
        let both = [("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "ja_JP.UTF-8")];
        assert_eq!(locale(&both).as_deref(), Some("ja_JP.UTF-8"));
        assert_eq!(locale(&[("LC_ALL", "C"), ("LANG", "de_DE")]).as_deref(), Some("de_DE"));
        assert_eq!(locale(&[("LC_ALL", ""), ("LANG", "fr_FR")]).as_deref(), Some("fr_FR"));
        // Only the locale itself counts.
        assert_eq!(locale(&[("LANG", "en_US"), ("LANGUAGE", "ko")]).as_deref(), Some("en_US"));
    }

    #[test]
    fn langids() {
        for (langid, lang) in [
            (0x0412, Lang::Ko),
            (0x0411, Lang::Ja),
            (0x0804, Lang::ZhCn),
            (0x1004, Lang::ZhCn), // zh-SG
            (0x0404, Lang::ZhTw),
            (0x0c04, Lang::ZhTw), // zh-HK
            (0x1404, Lang::ZhTw), // zh-MO
            (0x7c04, Lang::ZhTw), // zh-Hant
            (0x0407, Lang::De),
            (0x0c07, Lang::De), // de-AT
            (0x0c0c, Lang::Fr), // fr-CA
            (0x0c0a, Lang::Es), // es-ES
            (0x080a, Lang::Es), // es-MX
            (0x0409, Lang::En),
            (0x0410, Lang::En), // it-IT
        ] {
            assert_eq!(from_langid(langid), lang, "{langid:#06x}");
        }
    }
}
