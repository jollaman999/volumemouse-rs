//! Settings kept in HKCU\Software\volumemouse-rs, and the sign-in start
//! as a value of HKCU\...\CurrentVersion\Run. Also what the settings
//! window needs from Windows.

use std::path::PathBuf;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, LPARAM, WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow,
    ShowWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::config::{Settings, Value};
use crate::hotkey::Hotkey;
use crate::text::Text;
use crate::ui::{self, Host};

const KEY: PCWSTR = w!("Software\\volumemouse-rs");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("volumemouse-rs");

pub fn load() -> Settings {
    Settings::read(
        |name| read_dword(KEY, PCWSTR(HSTRING::from(name).as_ptr())),
        |name| read_string(KEY, PCWSTR(HSTRING::from(name).as_ptr())),
    )
}

pub fn save(settings: &Settings) {
    for (name, value) in settings.values() {
        let name = HSTRING::from(name);
        let name = PCWSTR(name.as_ptr());
        match value {
            Value::Number(v) => write(KEY, name, REG_DWORD, &v.to_le_bytes()),
            Value::Text(t) => write_string(KEY, name, &t),
        }
    }
}

/// Whether the Run value starts this very exe.
pub fn starts_at_sign_in() -> bool {
    let Some(exe) = exe_command() else {
        return false;
    };
    read_string(RUN_KEY, RUN_VALUE).is_some_and(|v| v.eq_ignore_ascii_case(&exe))
}

pub fn set_start_at_sign_in(on: bool) {
    if on {
        if let Some(exe) = exe_command() {
            write_string(RUN_KEY, RUN_VALUE, &exe);
        }
    } else {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

/// This exe's path in quotes, as the Run value holds it.
fn exe_command() -> Option<String> {
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(None, &mut buf) } as usize;
    (len > 0 && len < buf.len()).then(|| format!("\"{}\"", String::from_utf16_lossy(&buf[..len])))
}

fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (r == ERROR_SUCCESS).then_some(v)
}

/// None when missing, not text or longer than any value kept here.
fn read_string(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..len]))
}

fn write_string(key: PCWSTR, name: PCWSTR, text: &str) {
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(key, name, REG_SZ, &bytes);
}

/// Writes a value, making the key when missing. A failure is dropped: the
/// setting then lasts until the stored ones are next read.
fn write(key: PCWSTR, name: PCWSTR, kind: REG_VALUE_TYPE, data: &[u8]) {
    let mut h = HKEY::default();
    unsafe {
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut h,
            None,
        );
        if r != ERROR_SUCCESS {
            return;
        }
        let _ = RegSetValueExW(h, name, None, kind, Some(data));
        let _ = RegCloseKey(h);
    }
}

/// Starts the settings window in a process of its own.
pub fn start_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

/// Shows the settings window until it is closed, or brings the one already
/// open to the front.
pub fn window() -> Result<(), String> {
    let first = unsafe {
        // Held until the process ends.
        let mutex = CreateMutexW(None, false, w!("Local\\volumemouse-rs-settings"));
        mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS
    };
    if first {
        return ui::run(&Windows);
    }
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), &HSTRING::from(ui::title(&Windows))) {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    Ok(())
}

/// How long the settings window waits for the running program.
const ANSWER_MS: u32 = 1000;

const LANG_CHINESE: u16 = 0x04;
const LANG_JAPANESE: u16 = 0x11;
const LANG_KOREAN: u16 = 0x12;

struct Windows;

impl Host for Windows {
    fn text(&self) -> &'static Text {
        super::text()
    }

    fn fonts(&self) -> Vec<PathBuf> {
        let names: &[&str] = match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
            LANG_KOREAN => &["malgun.ttf", "gulim.ttc"],
            LANG_JAPANESE => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
            LANG_CHINESE => &["msyh.ttc", "simsun.ttc"],
            _ => &["segoeui.ttf"],
        };
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let dir = PathBuf::from(windows).join("Fonts");
        names.iter().map(|name| dir.join(name)).collect()
    }

    fn load(&self) -> Settings {
        load()
    }

    fn save(&self, settings: &Settings) {
        save(settings);
        unsafe {
            if let Ok(hwnd) = FindWindowW(super::CLASS, PCWSTR::null()) {
                SendMessageTimeoutW(
                    hwnd,
                    super::WM_SETTINGS,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    ANSWER_MS,
                    None,
                );
            }
        }
    }

    fn starts_at_sign_in(&self) -> bool {
        starts_at_sign_in()
    }

    fn set_start_at_sign_in(&self, on: bool) {
        set_start_at_sign_in(on);
    }

    fn key_down(&self, vk: u16) -> bool {
        unsafe { GetAsyncKeyState(i32::from(vk)) != 0 }
    }

    /// Registers the hotkey for a moment to find out.
    fn hotkey_taken(&self, hotkey: Hotkey) -> bool {
        let modifiers = [
            (hotkey.ctrl, MOD_CONTROL),
            (hotkey.alt, MOD_ALT),
            (hotkey.shift, MOD_SHIFT),
            (hotkey.win, MOD_WIN),
        ];
        let modifiers = modifiers.into_iter().filter(|(on, _)| *on);
        let modifiers = modifiers.fold(MOD_NOREPEAT, |all, (_, one)| all | one);
        unsafe {
            let taken = RegisterHotKey(None, 1, modifiers, u32::from(hotkey.vk)).is_err();
            if !taken {
                let _ = UnregisterHotKey(None, 1);
            }
            taken
        }
    }
}

/// Whether the taskbar is light, from the theme setting. Missing (older
/// Windows) means a dark taskbar.
pub fn light_taskbar() -> bool {
    read_dword(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("SystemUsesLightTheme"),
    )
    .is_some_and(|v| v != 0)
}
