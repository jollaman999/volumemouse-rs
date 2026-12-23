//! Settings kept in HKCU\Software\volumemouse-rs, and the sign-in start
//! as a value of HKCU\...\CurrentVersion\Run.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::config::{Settings, Value};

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
/// setting then lasts until exit only.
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

/// Whether the taskbar is light, from the theme setting. Missing (older
/// Windows) means a dark taskbar.
pub fn light_taskbar() -> bool {
    read_dword(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("SystemUsesLightTheme"),
    )
    .is_some_and(|v| v != 0)
}
