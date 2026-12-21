//! The words the user sees, in Korean on a Korean Windows and in English
//! elsewhere.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

pub struct Text {
    pub tip: &'static str,
    pub step: &'static str,
    pub osd: &'static str,
    pub start: &'static str,
    pub exit: &'static str,
}

const KO: Text = Text {
    tip: "volumemouse: 작업표시줄 위에서 휠로 볼륨 조절",
    step: "볼륨 단계",
    osd: "바뀐 볼륨 보이기",
    start: "로그인 때 시작",
    exit: "끝내기",
};

const EN: Text = Text {
    tip: "volumemouse: the wheel over the taskbar sets the volume",
    step: "Volume step",
    osd: "Show the volume",
    start: "Start at sign-in",
    exit: "Exit",
};

/// LANG_KOREAN, the primary language of a LANGID.
const LANG_KOREAN: u16 = 0x12;

pub fn get() -> &'static Text {
    if unsafe { GetUserDefaultUILanguage() } & 0x3ff == LANG_KOREAN {
        &KO
    } else {
        &EN
    }
}
