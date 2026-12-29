//! Settings kept in HKCU\Software\volumemouse-rs, and the sign-in start
//! as a value of HKCU\...\CurrentVersion\Run. Also what the settings
//! window needs from Windows.

use std::cell::Cell;
use std::path::PathBuf;

use eframe::egui::{Pos2, Rect, pos2};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, LPARAM, POINT, RECT,
    WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, UnregisterHotKey, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, IsIconic, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG,
    SW_RESTORE, SendMessageTimeoutW, SendMessageW, SetForegroundWindow, ShowWindow, WM_NCACTIVATE,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use super::{hotkeys, tray, wheel};
use crate::config::{Settings, Value};
use crate::hotkey::Hotkey;
use crate::lang::{self, Lang};
use crate::ui::{self, FontFile, Host};
use crate::update::{self, Store};

const KEY: PCWSTR = w!("Software\\volumemouse-rs");
const UPDATE_LOOKED: PCWSTR = w!("UpdateLooked");
const UPDATE_TOLD: PCWSTR = w!("UpdateTold");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("volumemouse-rs");

/// Opens the key once for all values: the window asks twice a second, and
/// opening it takes far longer than reading one.
pub fn load() -> Settings {
    let mut key = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, KEY, None, KEY_QUERY_VALUE, &mut key) };
    if opened != ERROR_SUCCESS {
        return Settings::read(|_| None, |_| None);
    }
    let settings = Settings::read(
        |name| read_dword(key, PCWSTR::null(), PCWSTR(HSTRING::from(name).as_ptr())),
        |name| read_string(key, PCWSTR::null(), PCWSTR(HSTRING::from(name).as_ptr())),
    );
    unsafe {
        let _ = RegCloseKey(key);
    }
    settings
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

/// What the search for new versions keeps, next to the settings.
pub struct Stored;

impl Store for Stored {
    fn settings(&self) -> Settings {
        load()
    }

    fn looked(&self) -> Option<u64> {
        read_string(HKEY_CURRENT_USER, KEY, UPDATE_LOOKED)?.parse().ok()
    }

    fn set_looked(&self, unix_seconds: u64) {
        write_string(KEY, UPDATE_LOOKED, &unix_seconds.to_string());
    }

    fn told(&self) -> Option<String> {
        read_string(HKEY_CURRENT_USER, KEY, UPDATE_TOLD)
    }

    fn set_told(&self, version: &str) {
        write_string(KEY, UPDATE_TOLD, version);
    }
}

/// The Windows display language.
pub fn system_language() -> Lang {
    lang::from_langid(unsafe { GetUserDefaultUILanguage() })
}

/// Whether the Run value starts this very exe.
pub fn starts_at_sign_in() -> bool {
    let Some(exe) = exe_command() else {
        return false;
    };
    read_string(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE).is_some_and(|v| v.eq_ignore_ascii_case(&exe))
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
    update::locate().ok().map(|exe| format!("\"{}\"", exe.display()))
}

fn read_dword(parent: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            parent,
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
fn read_string(parent: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            parent,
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

/// Starts the exe that is now where this one was started from. It waits for
/// this program to end, see [`super::REPLACE`].
pub fn start_replacement() -> Result<(), String> {
    let exe = update::locate().map_err(|e| e.to_string())?;
    let started = std::process::Command::new(exe).arg(super::REPLACE).spawn();
    started.map(|_| ()).map_err(|e| e.to_string())
}

/// Starts the settings window in a process of its own.
pub fn start_window() {
    if let Ok(exe) = update::locate() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

/// Shows the settings window until it is closed, or brings the one already
/// open to the front.
pub fn window() -> Result<(), String> {
    let (mutex, first) = unsafe {
        // Held until the window is closed.
        let mutex = CreateMutexW(None, false, w!("Local\\volumemouse-rs-settings"));
        let first = mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS;
        (mutex, first)
    };
    if first {
        if ui::run(&Windows { mutex: Cell::new(mutex.ok()) })? {
            let exe = update::locate().map_err(|e| e.to_string())?;
            let started = std::process::Command::new(exe).args(["--settings", ui::UPDATED]).spawn();
            started.map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), &HSTRING::from(ui::title(&Windows::default()))) {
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

/// Sends a message to the running program and waits for its answer, 0
/// without one.
fn tell(message: u32, wp: usize) -> usize {
    let mut answer = 0;
    unsafe {
        if let Ok(hwnd) = FindWindowW(super::CLASS, PCWSTR::null()) {
            SendMessageTimeoutW(
                hwnd,
                message,
                WPARAM(wp),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                ANSWER_MS,
                Some(&mut answer),
            );
        }
    }
    answer
}

#[derive(Default)]
struct Windows {
    /// Has no other window open.
    mutex: Cell<Option<HANDLE>>,
}

impl Host for Windows {
    fn state(&self) -> Option<fn() -> String> {
        Some(|| {
            let missing = tell(super::WM_MISSING, 0);
            format!("{:?}", (load(), starts_at_sign_in(), missing, light_taskbar(), rooms()))
        })
    }

    fn state_has_room(&self) -> bool {
        true
    }

    fn system_language(&self) -> Lang {
        system_language()
    }

    fn fonts(&self, lang: Lang) -> Vec<FontFile> {
        let names: &[&str] = match lang {
            Lang::Ko => &["malgun.ttf", "gulim.ttc"],
            Lang::Ja => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
            Lang::ZhCn => &["msyh.ttc", "simsun.ttc"],
            Lang::ZhTw => &["msjh.ttc", "mingliu.ttc"],
            Lang::En | Lang::De | Lang::Fr | Lang::Es => &["segoeui.ttf"],
        };
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let dir = PathBuf::from(windows).join("Fonts");
        names.iter().map(|name| FontFile { path: dir.join(name), index: 0 }).collect()
    }

    fn load(&self) -> Settings {
        load()
    }

    fn save(&self, settings: &Settings) {
        save(settings);
        tell(super::WM_SETTINGS, 0);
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

    fn room(&self, monitor: Rect, _: Pos2) -> Option<Rect> {
        let center = monitor.center();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let center = POINT { x: center.x as i32, y: center.y as i32 };
            GetMonitorInfoW(MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST), &mut info).ok().ok()?;
        }
        let r = info.rcWork;
        Some(Rect::from_min_max(pos2(r.left as f32, r.top as f32), pos2(r.right as f32, r.bottom as f32)))
    }

    fn button_down(&self) -> bool {
        [VK_LBUTTON, VK_RBUTTON].iter().any(|vk| unsafe { GetAsyncKeyState(vk.0.into()) } < 0)
    }

    /// Registers the hotkey for a moment to find out.
    fn hotkey_taken(&self, hotkey: Hotkey) -> bool {
        unsafe {
            let taken = hotkeys::register(None, 1, hotkey, false).is_err();
            if !taken {
                let _ = UnregisterHotKey(None, 1);
            }
            taken
        }
    }

    /// The volume window goes by the taskbar, not by the apps' theme.
    fn system_osd_dark(&self) -> Option<bool> {
        Some(!light_taskbar())
    }

    /// The title bar of a window in the background keeps its old colors
    /// until it was drawn as that of the active one.
    fn themed(&self) -> bool {
        unsafe {
            let title = HSTRING::from(ui::title(self));
            let Ok(hwnd) = FindWindowW(PCWSTR::null(), &title) else {
                return true;
            };
            if !IsWindowVisible(hwnd).as_bool() {
                return false;
            }
            if GetForegroundWindow() != hwnd {
                SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), None);
                SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(0)), None);
            }
            true
        }
    }

    fn wheel_set(&self) {
        wheel::mask();
    }

    fn hotkeys_missing(&self) -> [bool; 5] {
        let bits = tell(super::WM_MISSING, 0);
        std::array::from_fn(|id| bits >> id & 1 != 0)
    }

    fn lend_hotkeys(&self, on: bool) {
        tell(super::WM_LEND, usize::from(on));
    }

    fn restart_running(&self) {
        unsafe {
            if let Ok(hwnd) = FindWindowW(super::CLASS, PCWSTR::null()) {
                let _ = PostMessageW(Some(hwnd), super::WM_REPLACED, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn open_page(&self, url: &str) {
        tray::open_page(url);
    }

    fn closed(&self) {
        if let Some(mutex) = self.mutex.take() {
            let _ = unsafe { CloseHandle(mutex) };
        }
    }
}

/// What taskbars leave of each monitor.
fn rooms() -> Vec<RECT> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, rooms: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                (*(rooms.0 as *mut Vec<RECT>)).push(info.rcWork);
            }
        }
        true.into()
    }
    let mut rooms: Vec<RECT> = Vec::new();
    let to = LPARAM(&raw mut rooms as isize);
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), to) };
    rooms
}

/// Whether the taskbar is light, from the theme setting. Missing (older
/// Windows) means a dark taskbar.
pub fn light_taskbar() -> bool {
    read_dword(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("SystemUsesLightTheme"),
    )
    .is_some_and(|v| v != 0)
}
