// The words the user sees, in English, Korean, Japanese or Simplified
// Chinese after the session's language. The same words as in src/text.rs,
// except placeTopBar.

import GLib from 'gi://GLib';

const EN = {
    version: 'Version',
    step: 'Volume step',
    osd: 'Show the volume',
    keepMute: 'Keep muted',
    settings: 'Settings',
    general: 'General',
    osdWindow: 'Volume window',
    hotkeys: 'Hotkeys',
    maxVolume: 'Maximum volume',
    osdStyle: 'Style',
    styleOff: 'Off',
    styleHorizontal: 'Horizontal bar',
    styleVertical: 'Vertical bar',
    styleNumber: 'Number only',
    osdPlace: 'Position',
    placeTopBar: 'Under the top bar',
    placeBottom: 'Bottom center',
    placeTop: 'Top center',
    placeCenter: 'Center of the screen',
    osdSize: 'Size',
    osdTime: 'Display time',
    osdColor: 'Color',
    hotUp: 'Volume up',
    hotDown: 'Volume down',
    hotMute: 'Mute',
    hotMicMute: 'Mute microphone',
    hotOutput: 'Next output device',
    pressKey: 'Press a key',
    clear: 'Clear',
    hotkeyTaken: 'Another program uses this hotkey',
    outputDevice: 'Output device',
    microphone: 'Microphone',
    defaults: 'Restore defaults',
};

const KO = {
    version: '버전',
    step: '볼륨 단계',
    osd: '바뀐 볼륨 보이기',
    keepMute: '음소거 유지',
    settings: '설정',
    general: '일반',
    osdWindow: '볼륨 창',
    hotkeys: '단축키',
    maxVolume: '최대 볼륨',
    osdStyle: '모양',
    styleOff: '끔',
    styleHorizontal: '가로 막대',
    styleVertical: '세로 막대',
    styleNumber: '숫자만',
    osdPlace: '위치',
    placeTopBar: '상단 바 아래',
    placeBottom: '화면 아래 가운데',
    placeTop: '화면 위 가운데',
    placeCenter: '화면 한가운데',
    osdSize: '크기',
    osdTime: '표시 시간',
    osdColor: '색',
    hotUp: '볼륨 올리기',
    hotDown: '볼륨 내리기',
    hotMute: '음소거',
    hotMicMute: '마이크 음소거',
    hotOutput: '다음 출력 장치',
    pressKey: '키를 누르세요',
    clear: '지우기',
    hotkeyTaken: '다른 프로그램이 쓰는 단축키입니다',
    outputDevice: '출력 장치',
    microphone: '마이크',
    defaults: '기본값으로',
};

const JA = {
    version: 'バージョン',
    step: '音量のステップ',
    osd: '変更した音量を表示',
    keepMute: 'ミュートを維持',
    settings: '設定',
    general: '全般',
    osdWindow: '音量ウィンドウ',
    hotkeys: 'ショートカット キー',
    maxVolume: '最大音量',
    osdStyle: 'スタイル',
    styleOff: 'オフ',
    styleHorizontal: '横バー',
    styleVertical: '縦バー',
    styleNumber: '数字のみ',
    osdPlace: '位置',
    placeTopBar: 'トップバーの下',
    placeBottom: '画面下部の中央',
    placeTop: '画面上部の中央',
    placeCenter: '画面の中央',
    osdSize: 'サイズ',
    osdTime: '表示時間',
    osdColor: '色',
    hotUp: '音量を上げる',
    hotDown: '音量を下げる',
    hotMute: 'ミュート',
    hotMicMute: 'マイクをミュート',
    hotOutput: '次の出力デバイス',
    pressKey: 'キーを押してください',
    clear: 'クリア',
    hotkeyTaken: '他のアプリが使用しているショートカット キーです',
    outputDevice: '出力デバイス',
    microphone: 'マイク',
    defaults: '既定値に戻す',
};

const ZH_CN = {
    version: '版本',
    step: '音量步长',
    osd: '显示调整后的音量',
    keepMute: '保持静音',
    settings: '设置',
    general: '常规',
    osdWindow: '音量窗口',
    hotkeys: '快捷键',
    maxVolume: '最大音量',
    osdStyle: '样式',
    styleOff: '关闭',
    styleHorizontal: '水平条',
    styleVertical: '垂直条',
    styleNumber: '仅数字',
    osdPlace: '位置',
    placeTopBar: '顶栏下方',
    placeBottom: '屏幕底部居中',
    placeTop: '屏幕顶部居中',
    placeCenter: '屏幕正中央',
    osdSize: '大小',
    osdTime: '显示时间',
    osdColor: '颜色',
    hotUp: '增大音量',
    hotDown: '减小音量',
    hotMute: '静音',
    hotMicMute: '麦克风静音',
    hotOutput: '下一个输出设备',
    pressKey: '请按下按键',
    clear: '清除',
    hotkeyTaken: '此快捷键已被其他程序使用',
    outputDevice: '输出设备',
    microphone: '麦克风',
    defaults: '恢复默认值',
};

/**
 * The text for a list of language names as GLib gives it, first choice
 * first. Every Chinese, Traditional too, gets Simplified Chinese; any other
 * language English.
 */
export function forLanguages(names) {
    for (const name of names) {
        switch (name.split(/[_.@]/)[0]) {
        case 'ko':
            return KO;
        case 'ja':
            return JA;
        case 'zh':
            return ZH_CN;
        case 'en':
        case 'C':
            return EN;
        }
    }
    return EN;
}

/** The text in the session's language. */
export function text() {
    return forLanguages(GLib.get_language_names());
}

export const ALL = {EN, KO, JA, ZH_CN};
