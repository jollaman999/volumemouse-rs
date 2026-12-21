//! A small window that shows the volume for a moment after a change, just
//! off the taskbar near the cursor. It never takes focus and clicks go
//! through it.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRoundRectRgn,
    CreateSolidBrush, DEFAULT_CHARSET, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    DrawTextW, EndPaint, FF_DONTCARE, FW_SEMIBOLD, FillRect, GetMonitorInfoW, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DI_NORMAL, DefWindowProcW, DestroyIcon,
    DrawIconEx, GetClientRect, GetWindowRect, HICON, HWND_TOPMOST, IsWindowVisible, KillTimer, LR_DEFAULTCOLOR,
    LWA_ALPHA, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetTimer, SetWindowPos, ShowWindow, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};

use crate::icon;

/// How long the window stays after the last change.
const SHOW_MS: u32 = 1200;
const HIDE_TIMER: usize = 1;

/// Sizes at 96 DPI.
const WIDTH: i32 = 240;
const HEIGHT: i32 = 44;
const PAD: i32 = 14;
const ICON: i32 = 20;
const GAP: i32 = 12;
const TEXT: i32 = 44;
const TRACK: i32 = 4;
const RADIUS: i32 = 8;
const FONT: i32 = 15;
/// Room between the taskbar and the window.
const MARGIN: i32 = 8;

/// COLORREF is 0x00BBGGRR.
const BACKGROUND: COLORREF = COLORREF(0x0020_2020);
const TRACK_EMPTY: COLORREF = COLORREF(0x0050_5050);
const TRACK_FULL: COLORREF = COLORREF(0x00d4_7800);
const TRACK_MUTED: COLORREF = COLORREF(0x0080_8080);
const TEXT_COLOR: COLORREF = COLORREF(0x00ff_ffff);
const TEXT_MUTED: COLORREF = COLORREF(0x00a0_a0a0);

thread_local! {
    /// What the window shows: percent, muted, and the scale (DPI / 96)
    /// in hundredths.
    static SHOWN: Cell<(u32, bool, i32)> = const { Cell::new((0, false, 100)) };
    /// The speaker drawn in the window, and the size it was made for.
    static SPEAKER: Cell<(HICON, i32)> = const { Cell::new((HICON(std::ptr::null_mut()), 0)) };
}

pub struct Osd {
    hwnd: HWND,
}

impl Osd {
    pub fn new(instance: HINSTANCE) -> Result<Self> {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: w!("volumemouse-rs-osd"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                w!("volumemouse-rs-osd"),
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA)?;
            Ok(Self { hwnd })
        }
    }

    /// Shows `percent` next to `taskbar`, near `cursor`, for [`SHOW_MS`].
    /// While the window is up it stays where it is and only the number
    /// changes; it finds a new place when it shows again after hiding.
    pub fn show(&self, taskbar: HWND, cursor: POINT, percent: u32, muted: bool) {
        unsafe {
            if IsWindowVisible(self.hwnd).as_bool() {
                let (_, _, scale) = SHOWN.get();
                SHOWN.set((percent, muted, scale));
            } else {
                let dpi = match GetDpiForWindow(taskbar) {
                    0 => 96,
                    d => d as i32,
                };
                let px = |v: i32| v * dpi / 96;
                let (w, h) = (px(WIDTH), px(HEIGHT));
                let (x, y) = place(taskbar, cursor, w, h, px(MARGIN));
                SHOWN.set((percent, muted, dpi * 100 / 96));
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let r = px(RADIUS) * 2;
                SetWindowRgn(self.hwnd, Some(CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r)), true);
            }
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            SetTimer(Some(self.hwnd), HIDE_TIMER, SHOW_MS, None);
        }
    }
}

/// The top left of a `w` x `h` window beside the taskbar, on the side
/// away from the screen edge, centred on the cursor along the taskbar and
/// kept on the monitor.
fn place(taskbar: HWND, cursor: POINT, w: i32, h: i32, margin: i32) -> (i32, i32) {
    let mut bar = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetWindowRect(taskbar, &mut bar);
        let _ = GetMonitorInfoW(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    let m = info.rcMonitor;
    let horizontal = bar.right - bar.left >= bar.bottom - bar.top;
    let (x, y) = if horizontal {
        let x = cursor.x - w / 2;
        let at_top = bar.top - m.top < m.bottom - bar.bottom;
        (x, if at_top { bar.bottom + margin } else { bar.top - margin - h })
    } else {
        let y = cursor.y - h / 2;
        let at_left = bar.left - m.left < m.right - bar.right;
        (if at_left { bar.right + margin } else { bar.left - margin - w }, y)
    };
    (
        x.clamp(m.left, (m.right - w).max(m.left)),
        y.clamp(m.top, (m.bottom - h).max(m.top)),
    )
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == HIDE_TIMER => {
                let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                let _ = ShowWindow(hwnd, SW_HIDE);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let (percent, muted, scale) = SHOWN.get();
    let px = |v: i32| v * scale / 100;
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        fill(dc, &rc, BACKGROUND);

        let mid = (rc.top + rc.bottom) / 2;
        let size = px(ICON);
        let speaker = speaker_icon(size);
        if !speaker.is_invalid() {
            let _ = DrawIconEx(dc, px(PAD), mid - size / 2, speaker, size, size, 0, None, DI_NORMAL);
        }

        let left = px(PAD) + size + px(GAP);
        let right = rc.right - px(PAD) - px(TEXT) - px(GAP);
        let half = px(TRACK).max(2) / 2;
        let track = RECT { left, top: mid - half, right, bottom: mid + half };
        fill(dc, &track, TRACK_EMPTY);
        let full = RECT {
            right: left + (right - left) * percent.min(100) as i32 / 100,
            ..track
        };
        fill(dc, &full, if muted { TRACK_MUTED } else { TRACK_FULL });

        let font = CreateFontW(
            -px(FONT),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            FF_DONTCARE.0 as u32,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, if muted { TEXT_MUTED } else { TEXT_COLOR });
        let mut text: Vec<u16> = format!("{percent}%").encode_utf16().collect();
        let mut area = RECT {
            left: rc.right - px(PAD) - px(TEXT),
            right: rc.right - px(PAD),
            ..rc
        };
        DrawTextW(dc, &mut text, &mut area, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe fn fill(dc: windows::Win32::Graphics::Gdi::HDC, rc: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// The white speaker at `size`, made once per size.
fn speaker_icon(size: i32) -> HICON {
    let (icon, made) = SPEAKER.get();
    if made == size && !icon.is_invalid() {
        return icon;
    }
    let s = size.clamp(8, 256) as u32;
    let image = icon::icon_image(s, &icon::speaker(s, [0xff, 0xff, 0xff]));
    let new = unsafe {
        CreateIconFromResourceEx(&image, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR)
            .unwrap_or_default()
    };
    if !icon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
    SPEAKER.set((new, size));
    new
}
