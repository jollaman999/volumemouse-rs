//! A small window that shows the volume for a moment after a change, in
//! the shape and place of the settings. A click or drag on the bar sets
//! the volume, a click on the speaker mutes or unmutes. It never takes
//! focus and stays while the cursor is on it.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRoundRectRgn,
    CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FF_DONTCARE, FW_SEMIBOLD,
    FillRect, GetMonitorInfoW, HDC, HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DI_NORMAL, DefWindowProcW, DestroyIcon,
    DrawIconEx, FindWindowExW, GetCursorPos, GetForegroundWindow, GetWindowRect,
    GetWindowThreadProcessId, HICON, HWND_TOPMOST, IDC_ARROW,
    IsWindowVisible, KillTimer, LR_DEFAULTCOLOR, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE,
    RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetTimer, SetWindowPos, ShowWindow, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
};
use windows::core::{PCWSTR, Result, w};

use super::taskbar;
use crate::config::{OsdPlace, OsdStyle, Settings};
use crate::icon;
use crate::osd_layout::{Content, Hit, Layout, Rect, Shape, Spot, is_bar_of, work_beside};

/// In windows-rs only behind the feature of the common controls.
const WM_MOUSELEAVE: u32 = 0x02a3;

const HIDE_TIMER: usize = 1;
const RAISE_TIMER: usize = 2;
/// How often the window looks for a tooltip to go over while it is up, in ms.
const RAISE_EVERY: u32 = 50;

/// COLORREF is 0x00BBGGRR.
const BACKGROUND: COLORREF = COLORREF(0x0020_2020);
const TRACK_EMPTY: COLORREF = COLORREF(0x0050_5050);
const TRACK_MUTED: COLORREF = COLORREF(0x0080_8080);
const TEXT_COLOR: COLORREF = COLORREF(0x00ff_ffff);
const TEXT_MUTED: COLORREF = COLORREF(0x00a0_a0a0);

/// What the window is drawn and placed by.
#[derive(Clone, Copy)]
struct Look {
    settings: Settings,
    taskbar: HWND,
    cursor: POINT,
}

/// The window as it is up.
#[derive(Clone)]
struct Shown {
    content: Content,
    layout: Layout,
    look: Look,
    /// The look to take on when the drag ends.
    next: Option<Look>,
}

thread_local! {
    /// None until the window first shows. Never borrowed during a Windows
    /// call that may come back into the window procedure.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// The speaker drawn in the window, and the size and mute it was made
    /// for.
    static SPEAKER: Cell<(HICON, i32, bool)> =
        const { Cell::new((HICON(std::ptr::null_mut()), 0, false)) };
    /// Whether the bar is being dragged, with the mouse captured.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// The foreground window when the window was last shown.
    static FOREGROUND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

fn shown() -> Option<Shown> {
    SHOWN.with(|s| s.borrow().clone())
}

/// What the user did on the window.
pub enum Action {
    /// Set the volume to this percent.
    Set(u32),
    ToggleMute,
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
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("volumemouse-rs-osd"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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

    /// Shows `percent` for the time in `settings`, next to `taskbar` near
    /// `cursor` or where else they say. While the window is up it stays
    /// where it is and only the number changes; it finds a new place when
    /// its shape, size or place in the settings changes or it shows again
    /// after hiding. New settings wait for the end of a drag.
    pub fn show(&self, settings: &Settings, taskbar: HWND, cursor: POINT, percent: u32, muted: bool) {
        let settings = *settings;
        self.put(Look { settings, taskbar, cursor }, Content::Level { percent, muted });
        self.keep_on_top();
    }

    /// Shows a short text in place of the volume, in every style.
    pub fn message(&self, settings: &Settings, taskbar: HWND, cursor: POINT, text: &str) {
        let settings = *settings;
        self.put(Look { settings, taskbar, cursor }, Content::Message(text.to_string()));
        self.keep_on_top();
    }

    /// Keeps the window over the tooltip of a tray icon, which comes later,
    /// until it hides or a menu opens.
    fn keep_on_top(&self) {
        if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            FOREGROUND.set(unsafe { GetForegroundWindow() });
            unsafe { SetTimer(Some(self.hwnd), RAISE_TIMER, RAISE_EVERY, None) };
            raise(self.hwnd);
        }
    }

    /// Changes what the window shows and restarts its time, if it is up.
    pub fn update(&self, percent: u32, muted: bool) {
        if let Some(s) = shown() {
            if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
                self.put(s.next.unwrap_or(s.look), Content::Level { percent, muted });
            }
        }
    }

    /// Takes on changed settings if the window is up, after a drag if there
    /// is one. Hides the volume when they turn it off.
    pub fn follow(&self, settings: &Settings) {
        let Some(s) = shown().filter(|_| unsafe { IsWindowVisible(self.hwnd) }.as_bool()) else {
            return;
        };
        let look = Look { settings: *settings, ..s.next.unwrap_or(s.look) };
        if DRAGGING.get() {
            SHOWN.set(Some(Shown { next: Some(look), ..s }));
        } else if settings.osd_style == OsdStyle::Off && matches!(s.content, Content::Level { .. }) {
            hide(self.hwnd);
        } else {
            self.put(look, s.content);
        }
    }

    fn put(&self, look: Look, content: Content) {
        let up = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        let old = shown().filter(|_| up);
        let shape = Shape::of(look.settings.osd_style, &content);
        match (old, shape) {
            (Some(old), _) if DRAGGING.get() && matches!(content, Content::Level { .. }) => {
                SHOWN.set(Some(Shown { content, next: Some(look), ..old }));
            }
            // A message stays up when the style shows no volume.
            (Some(_), None) => {}
            (None, None) => return,
            (Some(old), Some(shape)) if shape == old.layout.shape && same_place(&old.look, &look) => {
                let look = Look { settings: look.settings, ..old.look };
                SHOWN.set(Some(Shown { content, look, next: None, ..old }));
            }
            (_, Some(shape)) => {
                let (layout, at) = lay_out(&look, shape);
                SHOWN.set(Some(Shown { content, layout, look, next: None }));
                self.move_to(&layout, at);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        restart_timer(self.hwnd);
    }

    /// Takes on what came during the drag that just ended.
    fn drag_ended(&self) {
        match shown() {
            Some(Shown { next: Some(next), .. }) => self.follow(&next.settings),
            _ => restart_timer(self.hwnd),
        }
    }

    fn move_to(&self, layout: &Layout, (x, y): (i32, i32)) {
        let (w, h, r) = (layout.width, layout.height, layout.radius() * 2);
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if menu_open() {
            flags |= SWP_NOZORDER;
        }
        unsafe {
            if DRAGGING.get() {
                let _ = ReleaseCapture();
            }
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, flags);
            SetWindowRgn(self.hwnd, Some(CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r)), true);
        }
    }

    /// Whether the window is what is at `pt`; false while it is hidden.
    pub fn is_at(&self, pt: POINT) -> bool {
        unsafe { WindowFromPoint(pt) == self.hwnd }
    }
}

/// Whether the settings of both put a window of one shape at one place in
/// one size.
fn same_place(a: &Look, b: &Look) -> bool {
    (a.settings.osd_place, a.settings.osd_size) == (b.settings.osd_place, b.settings.osd_size)
}

fn hide(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), HIDE_TIMER);
        let _ = KillTimer(Some(hwnd), RAISE_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Puts the window over a tooltip of the taskbar, if there is one. Ends the
/// timer for that when a menu is open.
fn raise(hwnd: HWND) {
    if menu_may_be_open() || menu_open() {
        let _ = unsafe { KillTimer(Some(hwnd), RAISE_TIMER) };
    } else if tooltip_up() {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }
}

/// Whether Explorer, which has the taskbar, shows a tooltip. In Windows 11
/// this is also true of a menu of the taskbar.
fn tooltip_up() -> bool {
    let process = |hwnd: HWND| {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut id)) };
        id
    };
    let explorer = process(taskbar::main().0);
    visible(w!("Xaml_WindowedPopupClass"))
        .chain(visible(w!("tooltips_class32")))
        .any(|tip| process(tip) == explorer)
}

/// Whether a menu is open. Those of the Windows 11 taskbar are told from its
/// tooltips by the focus they take.
fn menu_open() -> bool {
    let thread = |hwnd: HWND| unsafe { GetWindowThreadProcessId(hwnd, None) };
    let focused = thread(unsafe { GetForegroundWindow() });
    visible(w!("#32768")).next().is_some()
        || visible(w!("Xaml_WindowedPopupClass")).any(|popup| thread(popup) == focused)
}

/// The visible top-level windows of a class.
fn visible(class: PCWSTR) -> impl Iterator<Item = HWND> {
    let mut last = None;
    std::iter::from_fn(move || {
        last = Some(unsafe { FindWindowExW(None, last, class, None) }.ok()?);
        last
    })
    .filter(|&hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// Whether the user may have opened a menu since the window was last shown.
/// To Windows 11 a tray icon's menu and its tooltip are windows of one kind.
fn menu_may_be_open() -> bool {
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    down(VK_LBUTTON.0) || down(VK_RBUTTON.0) || unsafe { GetForegroundWindow() } != FOREGROUND.get()
}

/// Hides the window once its time passes from now.
fn restart_timer(hwnd: HWND) {
    if let Some(s) = shown() {
        unsafe { SetTimer(Some(hwnd), HIDE_TIMER, s.look.settings.osd_ms, None) };
    }
}

/// Whether the cursor is on the window; false while it is hidden.
fn under_cursor(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == hwnd }
}

/// The window's layout in `shape` and its top left on the screen.
fn lay_out(look: &Look, shape: Shape) -> (Layout, (i32, i32)) {
    let Look { settings, taskbar, cursor } = *look;
    // Without Explorer there is no taskbar.
    let place = if taskbar.is_invalid() { OsdPlace::Bottom } else { settings.osd_place };
    let (bar, bar_monitor) = bar_once_up(taskbar, cursor);
    let info = monitor_info(cursor);
    let (mut work, monitor) = (rect(info.rcWork), rect(info.rcMonitor));
    let at_cursor = taskbar::at(cursor).map(window_rect);
    let mut bars = taskbar::all().into_iter().map(window_rect);
    if let Some(over) = at_cursor.or_else(|| bars.find(|&bar| is_bar_of(bar, monitor))) {
        work = work_beside(work, over.moved_into(monitor), monitor, place);
    }
    let spot = Spot { bar, bar_monitor, cursor: (cursor.x, cursor.y), work };
    let dpi = if place == OsdPlace::Taskbar {
        unsafe { GetDpiForWindow(taskbar) }
    } else {
        monitor_dpi(cursor)
    };
    let dpi = if dpi == 0 { 96 } else { dpi };
    let scale = spot.fit(place, shape, (dpi * settings.osd_size / 96) as i32);
    let layout = Layout::new(shape, scale);
    (layout, spot.place(place, &layout))
}

/// Where `taskbar` is, or comes up when it hides itself, and its monitor.
fn bar_once_up(taskbar: HWND, cursor: POINT) -> (Rect, Rect) {
    let bar = window_rect(taskbar);
    // While hidden it may be mostly on the next monitor.
    let on_bar = if taskbar == taskbar::main().0 {
        POINT::default()
    } else {
        POINT {
            x: cursor.x.min(bar.right - 1).max(bar.left),
            y: cursor.y.min(bar.bottom - 1).max(bar.top),
        }
    };
    let monitor = rect(monitor_info(on_bar).rcMonitor);
    (bar.moved_into(monitor), monitor)
}

fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    rect(r)
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

fn monitor_info(at: POINT) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info
}

/// The DPI of the monitor at a point, 0 when unknown.
fn monitor_dpi(at: POINT) -> u32 {
    let (mut x, mut y) = (0, 0);
    unsafe {
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                press(hwnd, mouse_at(lp));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                // Asks for one WM_MOUSELEAVE.
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                if DRAGGING.get() {
                    drag(mouse_at(lp));
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if DRAGGING.get() {
                    // Sends WM_CAPTURECHANGED, which ends the drag.
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                DRAGGING.set(false);
                Osd { hwnd }.drag_ended();
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                restart_timer(hwnd);
                LRESULT(0)
            }
            // In use: the timer keeps running and looks again.
            WM_TIMER if wp.0 == HIDE_TIMER && (DRAGGING.get() || under_cursor(hwnd)) => LRESULT(0),
            WM_TIMER if wp.0 == HIDE_TIMER => {
                hide(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == RAISE_TIMER => {
                raise(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// The x and y of a mouse message, negative left of and above the window.
fn mouse_at(lp: LPARAM) -> (i32, i32) {
    (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16))
}

/// The button went down at (x, y).
fn press(hwnd: HWND, (x, y): (i32, i32)) {
    let Some(s) = shown() else {
        return;
    };
    match s.layout.hit(x, y) {
        Hit::Mute => super::osd_action(Action::ToggleMute),
        Hit::Bar => {
            unsafe { SetCapture(hwnd) };
            DRAGGING.set(true);
            super::osd_action(Action::Set(s.layout.percent_at(x, y)));
        }
        Hit::Nothing => {}
    }
}

/// The mouse moved to (x, y) with the bar held.
fn drag((x, y): (i32, i32)) {
    let Some(s) = shown() else {
        return;
    };
    let to = s.layout.percent_at(x, y);
    if !matches!(s.content, Content::Level { percent, .. } if percent == to) {
        super::osd_action(Action::Set(to));
    }
}

unsafe fn paint(hwnd: HWND) {
    let s = shown();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        if let Some(s) = s {
            draw(dc, &s);
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe fn draw(dc: HDC, s: &Shown) {
    let l = &s.layout;
    unsafe {
        fill(dc, Rect::new(0, 0, l.width, l.height), BACKGROUND);
        let (text, muted) = match &s.content {
            Content::Level { percent, muted } => {
                draw_level(dc, s, *percent, *muted);
                (format!("{percent}%"), *muted)
            }
            Content::Message(text) => (text.clone(), false),
        };

        let font = CreateFontW(
            -l.font(),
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
        let align = match l.shape {
            Shape::Horizontal | Shape::Number => DT_RIGHT,
            Shape::Vertical => DT_CENTER,
            Shape::Message => DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        };
        let mut text: Vec<u16> = text.encode_utf16().collect();
        let mut area = win_rect(l.text);
        DrawTextW(dc, &mut text, &mut area, align | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}

/// The speaker and the bar, where the shape has them.
unsafe fn draw_level(dc: HDC, s: &Shown, percent: u32, muted: bool) {
    unsafe {
        if let Some(r) = s.layout.speaker {
            let size = r.width();
            let speaker = speaker_icon(size, muted);
            if !speaker.is_invalid() {
                let _ = DrawIconEx(dc, r.left, r.top, speaker, size, size, 0, None, DI_NORMAL);
            }
        }
        if let (Some(track), Some(full)) = (s.layout.track, s.layout.filled(percent)) {
            fill(dc, track, TRACK_EMPTY);
            fill(dc, full, if muted { TRACK_MUTED } else { colorref(s.look.settings.osd_color) });
        }
    }
}

/// 0xRRGGBB as a COLORREF.
fn colorref(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16 & 0xff))
}

fn win_rect(r: Rect) -> RECT {
    RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

unsafe fn fill(dc: HDC, rc: Rect, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &win_rect(rc), brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// The white speaker at `size`, crossed out when muted, kept until either
/// changes.
fn speaker_icon(size: i32, muted: bool) -> HICON {
    let (icon, made, made_muted) = SPEAKER.get();
    if made == size && made_muted == muted && !icon.is_invalid() {
        return icon;
    }
    let s = size.clamp(8, 256) as u32;
    let white = [0xff, 0xff, 0xff];
    let rgba = if muted {
        icon::speaker_muted(s, white)
    } else {
        icon::speaker(s, white)
    };
    let image = icon::icon_image(s, &rgba);
    let new = unsafe {
        CreateIconFromResourceEx(&image, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR)
            .unwrap_or_default()
    };
    if !icon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
    SPEAKER.set((new, size, muted));
    new
}
