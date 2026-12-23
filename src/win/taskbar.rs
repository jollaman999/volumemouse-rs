//! Whether the cursor is over a taskbar. Reads only: the window under the
//! cursor and its class name.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint,
};
use windows::core::{HSTRING, PCWSTR};

/// The taskbar of the main monitor and those of the other monitors.
const CLASSES: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// The main monitor's taskbar, invalid while there is none, and the cursor
/// position.
pub fn main() -> (HWND, POINT) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        (FindWindowW(&HSTRING::from(CLASSES[0]), PCWSTR::null()).unwrap_or_default(), pt)
    }
}

/// The taskbar window under the cursor and the cursor position, or None
/// when the cursor is elsewhere (or unknown, as on the secure desktop).
pub fn under_cursor() -> Option<(HWND, POINT)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    let child = unsafe { WindowFromPoint(pt) };
    if child.is_invalid() {
        return None;
    }
    let root = unsafe { GetAncestor(child, GA_ROOT) };
    let root = if root.is_invalid() { child } else { root };
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(root, &mut name) };
    let name = String::from_utf16_lossy(&name[..len.max(0) as usize]);
    CLASSES.contains(&name.as_str()).then_some((root, pt))
}
