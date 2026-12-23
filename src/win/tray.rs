//! The notification-area icon and its menu.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, ShellExecuteW, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu,
    GetCursorPos, GetSystemMetrics, HICON, HMENU, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MENU_ITEM_FLAGS, PostMessageW, SM_CXSMICON, SetForegroundWindow,
    SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::settings;
use super::text;
use crate::config;
use crate::icon;
use crate::outputs::Outputs;

/// What a menu choice asks for.
pub enum Choice {
    OpenPage,
    Update,
    OpenDownloads,
    OpenSettings,
    Step(u32),
    /// The output device at this place in the list.
    Output(usize),
    ToggleOsd,
    ToggleKeepMute,
    ToggleStart,
    Exit,
}

/// What the menu has of a new version.
pub struct Update {
    pub version: Option<String>,
    pub installing: bool,
    /// Whether the last try to install it failed.
    pub failed: bool,
}

/// The tooltip, the same in every language.
const TIP: &str = "volumemouse-rs";

const ID_VERSION: u32 = 1;
const ID_SETTINGS: u32 = 2;
const ID_UPDATE: u32 = 3;
const ID_DOWNLOADS: u32 = 4;
const ID_STEP: u32 = 100;
const ID_OSD: u32 = 200;
const ID_START: u32 = 201;
const ID_KEEP_MUTE: u32 = 202;
const ID_EXIT: u32 = 299;
/// The first output device, up to the end of the ids.
const ID_OUTPUT: u32 = 300;

pub struct Tray {
    hwnd: HWND,
    message: u32,
    icon: HICON,
}

impl Tray {
    /// Not shown until [`Tray::add`]. `message` comes back to `hwnd` on a
    /// click.
    pub fn new(hwnd: HWND, message: u32) -> Self {
        Self {
            hwnd,
            message,
            icon: make_icon(),
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: self.message,
            hIcon: self.icon,
            ..Default::default()
        };
        fill(&mut d.szTip, TIP);
        d
    }

    /// Puts the icon in the notification area: at start and again when
    /// Explorer restarts. Fails while there is no taskbar yet; the
    /// TaskbarCreated message then comes once there is.
    pub fn add(&self) {
        let d = self.data();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    /// Whether `p`, a point on the screen, is on the icon.
    pub fn is_at(&self, p: POINT) -> bool {
        let d = self.data();
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: d.hWnd,
            uID: d.uID,
            ..Default::default()
        };
        unsafe { Shell_NotifyIconGetRect(&id) }.is_ok_and(|r| {
            (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
        })
    }

    /// Shows a notification. A click on it comes as NIN_BALLOONUSERCLICK, and
    /// so does, on Windows 10, any click on the icon while it is shown.
    pub fn notify(&self, title: &str, text: &str, warning: bool) {
        let mut d = self.data();
        d.uFlags |= NIF_INFO;
        d.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        fill(&mut d.szInfoTitle, title);
        fill(&mut d.szInfo, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    /// Redraws the icon for the current theme.
    pub fn refresh(&mut self) {
        let old = self.icon;
        self.icon = make_icon();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data());
            if !old.is_invalid() {
                let _ = DestroyIcon(old);
            }
        }
    }

    pub fn remove(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
        }
    }
}

/// Puts as much of `text` as fits into a field of zeros, which keeps a zero
/// at its end.
fn fill(field: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let end = at + c.len_utf16();
        if end >= field.len() {
            break;
        }
        c.encode_utf16(&mut field[at..end]);
        at = end;
    }
}

/// Shows the menu at the cursor and waits for a choice. Runs a modal loop
/// that dispatches messages, so callers must hold no borrow of the app.
pub fn menu(
    hwnd: HWND,
    now: config::Settings,
    starts: bool,
    outputs: &Outputs,
    update: &Update,
) -> Option<Choice> {
    let t = text(&now);
    let check = |on: bool| if on { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let version = format!("{} {}", t.version, env!("CARGO_PKG_VERSION"));
        let _ = AppendMenuW(menu, MF_STRING, ID_VERSION as usize, &HSTRING::from(version));
        if update.installing {
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_UPDATE as usize, &HSTRING::from(t.updating));
        } else if let Some(version) = &update.version {
            let _ = AppendMenuW(menu, MF_STRING, ID_UPDATE as usize, &HSTRING::from(t.update_to(version)));
        }
        if update.failed {
            let _ = AppendMenuW(menu, MF_STRING, ID_DOWNLOADS as usize, &HSTRING::from(t.open_downloads));
        }
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS as usize, &HSTRING::from(t.settings));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let steps = CreatePopupMenu().ok()?;
        for s in config::STEPS {
            let _ = AppendMenuW(
                steps,
                MF_STRING | check(s == now.step),
                (ID_STEP + s) as usize,
                &HSTRING::from(format!("{s}%")),
            );
        }
        let _ = AppendMenuW(menu, MF_POPUP, steps.0 as usize, &HSTRING::from(t.step));
        let devices = CreatePopupMenu().ok()?;
        for (i, device) in outputs.list.iter().enumerate() {
            let current = outputs.current.as_ref() == Some(&device.id);
            let _ = AppendMenuW(
                devices,
                MF_STRING | check(current),
                ID_OUTPUT as usize + i,
                &HSTRING::from(device.name.replace('&', "&&")),
            );
        }
        let any = if outputs.list.is_empty() { MF_GRAYED } else { MENU_ITEM_FLAGS(0) };
        let _ = AppendMenuW(
            menu,
            MF_POPUP | any,
            devices.0 as usize,
            &HSTRING::from(t.output_device),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING | check(now.osd_style != config::OsdStyle::Off),
            ID_OSD as usize,
            &HSTRING::from(t.osd),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING | check(now.keep_mute),
            ID_KEEP_MUTE as usize,
            &HSTRING::from(t.keep_mute),
        );
        let _ = AppendMenuW(menu, MF_STRING | check(starts), ID_START as usize, &HSTRING::from(t.start));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT as usize, &HSTRING::from(t.exit));
        let id = track(hwnd, menu);
        let _ = DestroyMenu(menu);
        match id {
            ID_VERSION => Some(Choice::OpenPage),
            ID_UPDATE => Some(Choice::Update),
            ID_DOWNLOADS => Some(Choice::OpenDownloads),
            ID_SETTINGS => Some(Choice::OpenSettings),
            ID_OSD => Some(Choice::ToggleOsd),
            ID_KEEP_MUTE => Some(Choice::ToggleKeepMute),
            ID_START => Some(Choice::ToggleStart),
            ID_EXIT => Some(Choice::Exit),
            id if id >= ID_OUTPUT => Some(Choice::Output((id - ID_OUTPUT) as usize)),
            id if id > ID_STEP && config::STEPS.contains(&(id - ID_STEP)) => {
                Some(Choice::Step(id - ID_STEP))
            }
            _ => None,
        }
    }
}

/// The page of the project.
pub const PROJECT_PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// Opens a page in the default browser.
pub fn open_page(url: &str) {
    let url = HSTRING::from(url);
    unsafe {
        ShellExecuteW(None, w!("open"), &url, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// The documented way for a notification-area menu: bring the owner to the
/// front so the menu closes on a click elsewhere, then post a no-op after.
unsafe fn track(hwnd: HWND, menu: HMENU) -> u32 {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        id.0 as u32
    }
}

/// The speaker at the small-icon size, white on a dark taskbar and near
/// black on a light one.
fn make_icon() -> HICON {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 256) as u32;
    let rgb = if settings::light_taskbar() {
        [0x1f, 0x1f, 0x1f]
    } else {
        [0xff, 0xff, 0xff]
    };
    let image = icon::icon_image(size, &icon::speaker(size, rgb));
    unsafe {
        CreateIconFromResourceEx(&image, true, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_filled_up_to_its_last_zero() {
        let mut field = [0; 4];
        fill(&mut field, "abcdef");
        assert_eq!(field, [97, 98, 99, 0]);
        let mut field = [0; 4];
        fill(&mut field, "ab\u{1f50a}");
        assert_eq!(field, [97, 98, 0, 0]);
    }
}
