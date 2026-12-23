//! The words the user sees, in English, Korean, Japanese or Simplified
//! Chinese after the display language of the OS. Pure data, tested
//! on any OS.

pub struct Text {
    /// Before the version number in the menu.
    pub version: &'static str,
    pub step: &'static str,
    pub osd: &'static str,
    pub keep_mute: &'static str,
    pub start: &'static str,
    pub exit: &'static str,
    /// The settings window's title and its menu item.
    pub settings: &'static str,
    /// The settings window's sections: this, `osd_window` and `hotkeys`.
    pub general: &'static str,
    pub osd_window: &'static str,
    pub hotkeys: &'static str,
    pub max_volume: &'static str,
    pub osd_style: &'static str,
    pub style_off: &'static str,
    pub style_horizontal: &'static str,
    pub style_vertical: &'static str,
    pub style_number: &'static str,
    pub osd_place: &'static str,
    pub place_taskbar: &'static str,
    pub place_bottom: &'static str,
    pub place_top: &'static str,
    pub place_center: &'static str,
    pub osd_size: &'static str,
    pub osd_time: &'static str,
    pub osd_color: &'static str,
    pub hot_up: &'static str,
    pub hot_down: &'static str,
    pub hot_mute: &'static str,
    pub hot_mic_mute: &'static str,
    pub hot_output: &'static str,
    /// Shown while a hotkey's field waits for a key.
    pub press_key: &'static str,
    pub clear: &'static str,
    pub hotkey_taken: &'static str,
    pub output_device: &'static str,
    pub microphone: &'static str,
    /// After the microphone's name.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub cannot_mute: &'static str,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub wheel_refused: &'static str,
    /// Shown on GNOME in place of running.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub use_extension: &'static str,
    /// Shown where the desktop gives programs no hotkeys.
    pub no_hotkeys: &'static str,
    pub defaults: &'static str,
}

const EN: Text = Text {
    version: "Version",
    step: "Volume step",
    osd: "Show the volume",
    keep_mute: "Keep muted",
    start: "Start at sign-in",
    exit: "Exit",
    settings: "Settings",
    general: "General",
    osd_window: "Volume window",
    hotkeys: "Hotkeys",
    max_volume: "Maximum volume",
    osd_style: "Style",
    style_off: "Off",
    style_horizontal: "Horizontal bar",
    style_vertical: "Vertical bar",
    style_number: "Number only",
    osd_place: "Position",
    place_taskbar: if cfg!(target_os = "macos") { "Next to the menu bar" } else if cfg!(target_os = "linux") { "Next to the panel" } else { "Next to the taskbar" },
    place_bottom: "Bottom center",
    place_top: "Top center",
    place_center: "Center of the screen",
    osd_size: "Size",
    osd_time: "Display time",
    osd_color: "Color",
    hot_up: "Volume up",
    hot_down: "Volume down",
    hot_mute: "Mute",
    hot_mic_mute: "Mute microphone",
    hot_output: "Next output device",
    press_key: "Press a key",
    clear: "Clear",
    hotkey_taken: "Another program uses this hotkey",
    output_device: "Output device",
    microphone: "Microphone",
    cannot_mute: "Can't be muted",
    wheel_refused: "The mouse wheel can't be read, so it won't change the volume. Hotkeys and the menu still work.",
    use_extension: "On GNOME, use the volumemouse-rs extension for GNOME Shell instead of this program.",
    no_hotkeys: "This desktop offers programs no hotkeys",
    defaults: "Restore defaults",
};

const KO: Text = Text {
    version: "버전",
    step: "볼륨 단계",
    osd: "바뀐 볼륨 보이기",
    keep_mute: "음소거 유지",
    start: "로그인 때 시작",
    exit: "끝내기",
    settings: "설정",
    general: "일반",
    osd_window: "볼륨 창",
    hotkeys: "단축키",
    max_volume: "최대 볼륨",
    osd_style: "모양",
    style_off: "끔",
    style_horizontal: "가로 막대",
    style_vertical: "세로 막대",
    style_number: "숫자만",
    osd_place: "위치",
    place_taskbar: if cfg!(target_os = "macos") { "메뉴 막대 옆" } else if cfg!(target_os = "linux") { "패널 옆" } else { "작업 표시줄 옆" },
    place_bottom: "화면 아래 가운데",
    place_top: "화면 위 가운데",
    place_center: "화면 한가운데",
    osd_size: "크기",
    osd_time: "표시 시간",
    osd_color: "색",
    hot_up: "볼륨 올리기",
    hot_down: "볼륨 내리기",
    hot_mute: "음소거",
    hot_mic_mute: "마이크 음소거",
    hot_output: "다음 출력 장치",
    press_key: "키를 누르세요",
    clear: "지우기",
    hotkey_taken: "다른 프로그램이 쓰는 단축키입니다",
    output_device: "출력 장치",
    microphone: "마이크",
    cannot_mute: "음소거할 수 없음",
    wheel_refused: "마우스 휠을 읽을 수 없어 휠로 볼륨을 바꿀 수 없습니다. 단축키와 메뉴는 쓸 수 있습니다.",
    use_extension: "GNOME 에서는 이 프로그램 대신 GNOME Shell 확장 volumemouse-rs 를 쓰세요.",
    no_hotkeys: "이 데스크톱에서는 프로그램이 단축키를 쓸 수 없습니다",
    defaults: "기본값으로",
};

const JA: Text = Text {
    version: "バージョン",
    step: "音量のステップ",
    osd: "変更した音量を表示",
    keep_mute: "ミュートを維持",
    start: "サインイン時に起動",
    exit: "終了",
    settings: "設定",
    general: "全般",
    osd_window: "音量ウィンドウ",
    hotkeys: "ショートカット キー",
    max_volume: "最大音量",
    osd_style: "スタイル",
    style_off: "オフ",
    style_horizontal: "横バー",
    style_vertical: "縦バー",
    style_number: "数字のみ",
    osd_place: "位置",
    place_taskbar: if cfg!(target_os = "macos") { "メニューバーの横" } else if cfg!(target_os = "linux") { "パネルの横" } else { "タスクバーの横" },
    place_bottom: "画面下部の中央",
    place_top: "画面上部の中央",
    place_center: "画面の中央",
    osd_size: "サイズ",
    osd_time: "表示時間",
    osd_color: "色",
    hot_up: "音量を上げる",
    hot_down: "音量を下げる",
    hot_mute: "ミュート",
    hot_mic_mute: "マイクをミュート",
    hot_output: "次の出力デバイス",
    press_key: "キーを押してください",
    clear: "クリア",
    hotkey_taken: "他のアプリが使用しているショートカット キーです",
    output_device: "出力デバイス",
    microphone: "マイク",
    cannot_mute: "ミュートできません",
    wheel_refused: "マウス ホイールを読み取れないため、ホイールで音量を変更できません。ショートカット キーとメニューは使えます。",
    use_extension: "GNOME では、このプログラムの代わりに GNOME Shell 拡張機能 volumemouse-rs を使ってください。",
    no_hotkeys: "このデスクトップではショートカット キーを使えません",
    defaults: "既定値に戻す",
};

const ZH_CN: Text = Text {
    version: "版本",
    step: "音量步长",
    osd: "显示调整后的音量",
    keep_mute: "保持静音",
    start: "登录时启动",
    exit: "退出",
    settings: "设置",
    general: "常规",
    osd_window: "音量窗口",
    hotkeys: "快捷键",
    max_volume: "最大音量",
    osd_style: "样式",
    style_off: "关闭",
    style_horizontal: "水平条",
    style_vertical: "垂直条",
    style_number: "仅数字",
    osd_place: "位置",
    place_taskbar: if cfg!(target_os = "macos") { "菜单栏旁边" } else if cfg!(target_os = "linux") { "面板旁边" } else { "任务栏旁边" },
    place_bottom: "屏幕底部居中",
    place_top: "屏幕顶部居中",
    place_center: "屏幕正中央",
    osd_size: "大小",
    osd_time: "显示时间",
    osd_color: "颜色",
    hot_up: "增大音量",
    hot_down: "减小音量",
    hot_mute: "静音",
    hot_mic_mute: "麦克风静音",
    hot_output: "下一个输出设备",
    press_key: "请按下按键",
    clear: "清除",
    hotkey_taken: "此快捷键已被其他程序使用",
    output_device: "输出设备",
    microphone: "麦克风",
    cannot_mute: "无法静音",
    wheel_refused: "无法读取鼠标滚轮，因此不能用滚轮调节音量。快捷键和菜单仍可使用。",
    use_extension: "在 GNOME 上，请使用 GNOME Shell 扩展 volumemouse-rs 代替本程序。",
    no_hotkeys: "此桌面不支持程序使用快捷键",
    defaults: "恢复默认值",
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
            // No `..`, so a new field does not compile until it is here.
            let Text {
                version, step, osd, keep_mute, start, exit, settings, general, osd_window,
                hotkeys, max_volume, osd_style, style_off, style_horizontal, style_vertical,
                style_number, osd_place, place_taskbar, place_bottom, place_top, place_center,
                osd_size, osd_time, osd_color, hot_up, hot_down, hot_mute, hot_mic_mute,
                hot_output, press_key, clear, hotkey_taken, output_device, microphone,
                cannot_mute, wheel_refused, use_extension, no_hotkeys, defaults,
            } = *t;
            for s in [
                version, step, osd, keep_mute, start, exit, settings, general, osd_window,
                hotkeys, max_volume, osd_style, style_off, style_horizontal, style_vertical,
                style_number, osd_place, place_taskbar, place_bottom, place_top, place_center,
                osd_size, osd_time, osd_color, hot_up, hot_down, hot_mute, hot_mic_mute,
                hot_output, press_key, clear, hotkey_taken, output_device, microphone,
                cannot_mute, wheel_refused, use_extension, no_hotkeys, defaults,
            ] {
                assert!(!s.is_empty());
            }
        }
    }
}
