//! Whether a point is over a taskbar. Reads only: the window there and
//! its class name.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

/// The taskbar of the main monitor and those of the other monitors.
const CLASSES: [PCWSTR; 2] = [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")];

/// The main monitor's taskbar, invalid while there is none, and the cursor
/// position.
pub fn main() -> (HWND, POINT) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        (FindWindowW(CLASSES[0], None).unwrap_or_default(), pt)
    }
}

/// The cursor position, None when unknown, as on the secure desktop.
pub fn cursor() -> Option<POINT> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    Some(pt)
}

/// The window at `pt` without parents, invalid when there is none.
pub fn root(pt: POINT) -> HWND {
    let child = unsafe { WindowFromPoint(pt) };
    if child.is_invalid() {
        return child;
    }
    let root = unsafe { GetAncestor(child, GA_ROOT) };
    if root.is_invalid() { child } else { root }
}

/// The taskbar window at `pt`, or None when another window is there.
pub fn at(pt: POINT) -> Option<HWND> {
    let root = root(pt);
    if root.is_invalid() {
        return None;
    }
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(root, &mut name) };
    let name = &name[..len.max(0) as usize];
    CLASSES.iter().any(|c| unsafe { c.as_wide() } == name).then_some(root)
}

/// Every taskbar window.
pub fn all() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in CLASSES {
        let mut last = None;
        while let Ok(hwnd) = unsafe { FindWindowExW(None, last, class, None) } {
            found.push(hwnd);
            last = Some(hwnd);
        }
    }
    found
}
