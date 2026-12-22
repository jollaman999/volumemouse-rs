//! Settings kept in HKCU\Software\volumemouse-rs, and the sign-in start
//! as a value of HKCU\...\CurrentVersion\Run.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const KEY: PCWSTR = w!("Software\\volumemouse-rs");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("volumemouse-rs");

/// The steps the menu offers, in percent.
pub const STEPS: [u32; 4] = [1, 2, 5, 10];
const DEFAULT_STEP: u32 = 2;

#[derive(Clone, Copy)]
pub struct Settings {
    /// Percent per wheel notch.
    pub step: u32,
    /// Whether to show the volume after a change.
    pub osd: bool,
    /// Whether raising the volume leaves the user's mute on.
    pub keep_mute: bool,
}

impl Settings {
    pub fn load() -> Self {
        let step = read_dword(KEY, w!("Step"))
            .filter(|s| STEPS.contains(s))
            .unwrap_or(DEFAULT_STEP);
        let osd = read_dword(KEY, w!("Osd")).is_none_or(|v| v != 0);
        let keep_mute = read_dword(KEY, w!("KeepMute")).is_none_or(|v| v != 0);
        Self { step, osd, keep_mute }
    }

    pub fn save(&self) {
        write(KEY, w!("Step"), REG_DWORD, &self.step.to_le_bytes());
        write(KEY, w!("Osd"), REG_DWORD, &u32::from(self.osd).to_le_bytes());
        write(KEY, w!("KeepMute"), REG_DWORD, &u32::from(self.keep_mute).to_le_bytes());
    }
}

/// Whether the Run value starts this very exe.
pub fn starts_at_sign_in() -> bool {
    let Some(exe) = exe_command() else {
        return false;
    };
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return false;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(&exe)
}

pub fn set_start_at_sign_in(on: bool) {
    if on {
        if let Some(exe) = exe_command() {
            let wide: Vec<u16> = exe.encode_utf16().chain([0]).collect();
            let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
            write(RUN_KEY, RUN_VALUE, REG_SZ, &bytes);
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
