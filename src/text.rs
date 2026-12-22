//! The words the user sees, in English, Korean, Japanese or Simplified
//! Chinese after the Windows display language. Pure data, tested on any OS.

pub struct Text {
    /// Before the version number in the menu.
    pub version: &'static str,
    pub step: &'static str,
    pub osd: &'static str,
    pub keep_mute: &'static str,
    pub start: &'static str,
    pub exit: &'static str,
}

const EN: Text = Text {
    version: "Version",
    step: "Volume step",
    osd: "Show the volume",
    keep_mute: "Keep muted",
    start: "Start at sign-in",
    exit: "Exit",
};

const KO: Text = Text {
    version: "버전",
    step: "볼륨 단계",
    osd: "바뀐 볼륨 보이기",
    keep_mute: "음소거 유지",
    start: "로그인 때 시작",
    exit: "끝내기",
};

const JA: Text = Text {
    version: "バージョン",
    step: "音量のステップ",
    osd: "変更した音量を表示",
    keep_mute: "ミュートを維持",
    start: "サインイン時に起動",
    exit: "終了",
};

const ZH_CN: Text = Text {
    version: "版本",
    step: "音量步长",
    osd: "显示调整后的音量",
    keep_mute: "保持静音",
    start: "登录时启动",
    exit: "退出",
};

/// Primary languages of a Windows LANGID.
const LANG_CHINESE: u16 = 0x04;
const LANG_JAPANESE: u16 = 0x11;
const LANG_KOREAN: u16 = 0x12;

/// The text for a LANGID as `GetUserDefaultUILanguage` gives it. Every
/// Chinese, Traditional too, gets Simplified Chinese; any other language
/// English.
pub fn for_langid(langid: u16) -> &'static Text {
    match langid & 0x3ff {
        LANG_KOREAN => &KO,
        LANG_JAPANESE => &JA,
        LANG_CHINESE => &ZH_CN,
        _ => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        assert_eq!(for_langid(0x0412).exit, KO.exit); // ko-KR
        assert_eq!(for_langid(0x0411).exit, JA.exit); // ja-JP
        assert_eq!(for_langid(0x0804).exit, ZH_CN.exit); // zh-CN
        assert_eq!(for_langid(0x0404).exit, ZH_CN.exit); // zh-TW
        assert_eq!(for_langid(0x0409).exit, EN.exit); // en-US
        assert_eq!(for_langid(0x0407).exit, EN.exit); // de-DE
    }

    #[test]
    fn every_text_is_set() {
        for t in [&EN, &KO, &JA, &ZH_CN] {
            for s in [t.version, t.step, t.osd, t.keep_mute, t.start, t.exit] {
                assert!(!s.is_empty());
            }
        }
    }
}
