//! Windows 11's own speaker icon. Windows changes the volume and takes
//! the mute off for a wheel turn over it, and only a WH_MOUSE_LL hook
//! can keep the turn from it. The hook is there only while the cursor is
//! on the taskbar on or right next to the icon; everywhere else the wheel
//! comes through Raw Input.
//!
//! One thread looks for the icon with UI Automation, which waits for
//! Explorer, and another one holds the hook. Where there is no such icon,
//! as on Windows 10, there is never a hook.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::SystemInformation::{GetTickCount, OSVERSIONINFOW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, HWINEVENTHOOK, IUIAutomation, IUIAutomationElement, SetWinEventHook,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_NamePropertyId, UnhookWinEvent,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CallNextHookEx, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_SYSTEM_FOREGROUND, GetMessageW, GetWindowRect, GetWindowThreadProcessId, HC_ACTION, HHOOK,
    KillTimer, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostMessageW,
    PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_MOUSEWHEEL, WM_TIMER, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{Result, w};

use super::{taskbar, wheel};
use crate::turn::{self, Area, Asked, Measurer, Place, Places, Sight, Unseen, Went};

/// Posted when the hook saw the wheel turn: [`seen`] has it.
pub const WM_WHEEL: u32 = WM_APP + 4;

/// To the hook's thread: the cursor came near the icon, with the time in
/// wParam and the position in lParam, or left it.
const WM_ENTER: u32 = WM_APP;
const WM_LEAVE: u32 = WM_APP + 1;
/// Windows took the hook away: it is needed again.
const WM_RENEW: u32 = WM_APP + 2;

/// How far from the icon the hook is there already, at 96 dpi, so that it
/// is in place when a moving cursor gets to the icon.
const MARGIN: i32 = 24;

/// The first Windows 11. The icon of those before leaves the wheel alone.
const WINDOWS_11: u32 = 22000;

/// How often to ask whether the icon moved while the mouse is in use over a
/// taskbar, as it does when icons next to it come and go.
const ASK_EVERY: Duration = Duration::from_millis(100);
/// The same away from the icon.
const ASK_FAR_EVERY: Duration = Duration::from_millis(500);
/// How often to measure again at once when the taskbar slid meanwhile.
const MEASURE_TRIES: u32 = 4;

/// A taskbar is there before its icons are, and those of other monitors
/// come later.
const RETRY_EVERY: Duration = Duration::from_millis(500);
const RETRIES: u32 = 20;
/// The same while the cursor brings out a taskbar that hides, which has no
/// icons until it is there. See [`turn::quick_left`].
const QUICK_EVERY: Duration = Duration::from_millis(100);

/// See [`patience`].
const PATIENCE_MS: u32 = 300;
const MAX_PATIENCE_MS: u32 = 1000;

/// How long after a mouse event to look where the cursor is.
const CHECK_MS: u32 = 15;
/// How often to do so while the cursor cannot be read though the session is
/// not locked.
const LOCKED_MS: u32 = 1000;
/// How often the hook's thread looks whether the cursor still is near the
/// icon and the icon where it was. Every mouse event tells it sooner.
const REST_MS: u32 = 1000;

/// The window's timers for [`Speaker::look_at_cursor`]: one that is set,
/// and one only posted.
pub const TIMER: usize = 1;
pub const LOOK: usize = 4;

/// The characters of Windows' icon font the icon is drawn with: muted and
/// 0 to 3 waves. For when its name does not have the device's.
const GLYPHS: [char; 5] = ['\u{e74f}', '\u{e992}', '\u{e993}', '\u{e994}', '\u{e995}'];

/// A taskbar and the speaker icon on it, measured from the taskbar's
/// corner so that it also holds while the taskbar slides in and out.
#[derive(Clone, Copy, PartialEq)]
struct Bar {
    hwnd: isize,
    icon: Option<Area>,
    margin: i32,
}

static BARS: Mutex<Vec<Bar>> = Mutex::new(Vec::new());
static PLACES: Mutex<Places> = Mutex::new(Places::new());

/// A taskbar and the element that is the icon on it.
#[derive(Clone, PartialEq)]
struct Button(isize, IUIAutomationElement);

// SAFETY: it is only used on threads of the multithreaded apartment.
unsafe impl Send for Button {}

static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());
/// The seconds from one search for the icon to the next while the mouse is
/// in use over a taskbar. An icon that is gone is told of when measured.
static LOOK_S: AtomicU32 = AtomicU32::new(1);
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The time of the last event the hook saw.
static LAST_SEEN: AtomicU32 = AtomicU32::new(0);
/// The window that gets [`WM_WHEEL`].
static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);

fn bars() -> MutexGuard<'static, Vec<Bar>> {
    BARS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn places() -> MutexGuard<'static, Places> {
    PLACES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps where an icon was that is now at `icon` or gone.
fn keep_place(bar: &Bar, icon: Option<Area>) {
    if let Some(old) = bar.icon.filter(|_| bar.icon != icon) {
        places().left(bar.hwnd, old, unsafe { GetTickCount() });
    }
}

fn known_buttons() -> MutexGuard<'static, Vec<Button>> {
    BUTTONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn window(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

fn area(r: RECT) -> Area {
    Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// A wheel turn the hook saw.
#[derive(Clone, Copy)]
pub struct Seen {
    pub time: u32,
    pub delta: i32,
    pub pt: POINT,
    /// Whether a program made it.
    pub made: bool,
    pub went: Went,
    /// When the hook told of it.
    since: u32,
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

/// The turns the hook saw since the last call.
pub fn seen() -> Vec<Seen> {
    std::mem::take(&mut *SEEN.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Tells the window of a turn. False when it cannot be told.
fn tell(turn: Seen) -> bool {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner).push(turn);
    let hwnd = window(NOTIFY.load(Ordering::Relaxed));
    let told = unsafe { PostMessageW(Some(hwnd), WM_WHEEL, WPARAM(0), LPARAM(0)) }.is_ok();
    if !told {
        SEEN.lock().unwrap_or_else(PoisonError::into_inner).retain(|t| t.time != turn.time);
    }
    told
}

/// Keeps a turn that [`super::wheel`]'s hook saw. False when that is too late,
/// or nobody would count it.
pub fn keep(event: &MSLLHOOKSTRUCT, patience: u32) -> bool {
    let made = event.flags & LLMHF_INJECTED != 0;
    let now = unsafe { GetTickCount() };
    // A program may give its events any time.
    let time = if made { now } else { event.time };
    if now.wrapping_sub(time) >= patience || stuck(now) {
        return false;
    }
    let delta = i32::from((event.mouseData >> 16) as i16);
    let turn = Seen { time: event.time, delta, pt: event.pt, made, went: Went::Taken, since: now };
    let told = tell(turn);
    if told {
        // The hook here may not get to see it.
        saw(made, time);
    }
    told
}

/// Whether the window does not take the turns it is told of.
fn stuck(now: u32) -> bool {
    let first = SEEN.lock().unwrap_or_else(PoisonError::into_inner).first().map(|t| t.since);
    turn::stuck(first, now)
}

/// A point in a message, x in the low half.
pub fn point(packed: u32) -> POINT {
    POINT { x: i32::from(packed as i16), y: i32::from((packed >> 16) as i16) }
}

fn packed(pt: POINT) -> LPARAM {
    LPARAM((pt.x as u16 as u32 | (pt.y as u16 as u32) << 16) as isize)
}

/// The monitor nearest to the point.
pub fn monitor(pt: POINT) -> Option<Area> {
    monitor_area(unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) })
}

fn monitor_area(monitor: HMONITOR) -> Option<Area> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then(|| area(info.rcMonitor))
}

impl Bar {
    fn area(&self) -> Option<Area> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(window(self.hwnd), &mut r).ok()? };
        Some(area(r))
    }

    /// Whether `pt` is on or next to the icon with the taskbar at `at`.
    fn near(&self, at: Area, pt: POINT) -> bool {
        self.icon.is_some_and(|i| turn::near(at, i, self.margin, pt.x, pt.y))
    }
}

/// Where `pt` is, and on which taskbar. Another window may be on top.
fn place(pt: POINT) -> Option<(Place, Bar)> {
    let on = |bar: &Bar| Some((turn::place(bar.area()?, bar.icon, pt.x, pt.y), *bar));
    bars().iter().filter_map(on).find(|(p, _)| *p != Place::Elsewhere)
}

/// Whether `pt` is where the icon is, also with another window on top.
pub fn covers(pt: POINT) -> bool {
    place(pt).is_some_and(|(p, _)| p == Place::Icon)
}

/// Whether `pt` is where the icon was not long ago.
fn covered(pt: POINT) -> bool {
    let now = unsafe { GetTickCount() };
    bars().iter().any(|bar| {
        let on = |at, icon| turn::place(at, Some(icon), pt.x, pt.y) == Place::Icon;
        bar.area().is_some_and(|at| places().of(bar.hwnd, now).any(|icon| on(at, icon)))
    })
}

/// Whether the hook has to be there with the cursor at `pt`.
pub fn near(pt: POINT) -> bool {
    let bar = bars().iter().find(|b| b.area().is_some_and(|a| b.near(a, pt))).copied();
    bar.is_some_and(|b| taskbar::at(pt) == Some(window(b.hwnd)))
}

fn monitor_of(bar: HWND) -> Option<Area> {
    monitor_area(unsafe { MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) })
}

/// Whether all of the taskbar is on the screen. Explorer tells of no icons
/// on one that is hidden.
fn shown(bar: HWND) -> bool {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(bar, &mut r) }.is_err() {
        return true;
    }
    monitor_of(bar).is_none_or(|m| area(r).moved_into(m) == area(r))
}

/// Whether `pt` is near the icon once the taskbar is there and on top.
fn may_become_near(pt: POINT) -> bool {
    bars().iter().any(|bar| {
        let (Some(now), Some(monitor)) = (bar.area(), monitor_of(window(bar.hwnd))) else {
            return false;
        };
        bar.near(now, pt) || bar.near(now.moved_into(monitor), pt)
    })
}

/// Whether the hook is there now.
pub fn hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Has the hook set again, when an event did not come to it or too late.
pub fn renew() {
    let _ = unsafe { PostThreadMessageW(HOOK_THREAD.load(Ordering::Acquire), WM_RENEW, WPARAM(0), LPARAM(0)) };
}

/// Has the window look at the cursor again.
fn look_again() {
    let hwnd = window(NOTIFY.load(Ordering::Relaxed));
    let _ = unsafe { PostMessageW(Some(hwnd), WM_TIMER, WPARAM(LOOK), LPARAM(0)) };
}

/// What the finder's thread is asked for.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    /// To look for it.
    Find,
    /// To look for it on taskbars that may still be starting.
    Starting,
}

pub struct Speaker {
    hwnd: HWND,
    /// Whether this Windows' icon takes the wheel.
    needed: bool,
    finder: Sender<Ask>,
    measurer: Sender<Asked>,
    looked: Cell<Instant>,
    asked: Cell<Instant>,
    unseen: Cell<Unseen>,
    cover: RefCell<Option<Cover>>,
    locked: Cell<bool>,
}

impl Speaker {
    /// `hwnd` gets [`WM_WHEEL`] and the timers.
    pub fn new(hwnd: HWND) -> Self {
        NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
        let (finder, asked) = channel();
        let (measurer, measure) = channel();
        let needed = build() >= WINDOWS_11;
        if needed {
            let (find, ask) = (finder.clone(), measurer.clone());
            std::thread::spawn(move || find_loop(asked));
            std::thread::spawn(move || measure_loop(measure, find));
            std::thread::spawn(move || hook_loop(ask));
            let _ = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };
        }
        let now = Instant::now();
        let speaker = Self {
            hwnd,
            needed,
            finder,
            measurer,
            looked: Cell::new(now),
            asked: Cell::new(now),
            unseen: Cell::default(),
            cover: RefCell::new(None),
            locked: Cell::new(false),
        };
        speaker.taskbars_changed();
        speaker
    }

    /// A taskbar started, or may have moved or come with a monitor.
    pub fn taskbars_changed(&self) {
        LOOK_S.store(1, Ordering::Relaxed);
        let _ = self.finder.send(Ask::Starting);
    }

    /// Called for WM_WTSSESSION_CHANGE.
    pub fn session_changed(&self, change: u32) {
        match change {
            WTS_SESSION_LOCK => self.locked.set(true),
            WTS_SESSION_UNLOCK => {
                self.locked.set(false);
                look_soon(self.hwnd);
            }
            _ => {}
        }
    }

    /// Called for every mouse event: the cursor is at `pt` after it, as far
    /// as Raw Input tells. A look at the cursor soon after makes up for what
    /// it does not.
    ///
    /// An event `made` by a program may have any time.
    pub fn mouse(&self, pt: POINT, time: u32, made: bool) {
        if !self.needed {
            return;
        }
        let time = if made { unsafe { GetTickCount() } } else { time };
        let mut unseen = self.unseen.take();
        if hooked() {
            if !made && unseen.event(time, LAST_SEEN.load(Ordering::Acquire)) {
                renew();
            }
            self.unseen.set(unseen);
        }
        if self.looked.get().elapsed() >= Duration::from_secs(LOOK_S.load(Ordering::Relaxed).into())
            && let Some((_, bar)) = place(pt)
            && taskbar::at(pt) == Some(window(bar.hwnd))
        {
            self.looked.set(Instant::now());
            LOOK_S.store(turn::look_later(LOOK_S.load(Ordering::Relaxed)), Ordering::Relaxed);
            let _ = self.finder.send(Ask::Find);
        }
        self.watch(pt, time);
        look_soon(self.hwnd);
    }

    /// Called for [`TIMER`] and [`LOOK`].
    pub fn look_at_cursor(&self, timer: usize, time: u32) {
        if timer == TIMER {
            stop_timer(self.hwnd);
        }
        let cursor = taskbar::cursor();
        let Some(pt) = cursor else {
            // Windows tells when the session is unlocked, but not when
            // another secure desktop goes.
            if !self.locked.get() {
                set_timer(self.hwnd, LOCKED_MS);
            }
            return;
        };
        self.watch(pt, time);
        let cover = (!near(pt) && may_become_near(pt)).then(|| taskbar::root(pt));
        let mut now = self.cover.borrow_mut();
        if now.as_ref().map(|c| c.hwnd) != cover {
            // The old one's events end first.
            *now = None;
            *now = cover.map(Cover::new);
            // It may have closed before its events were listened to.
            if cover.is_some_and(|c| near(pt) || taskbar::root(pt) != c) {
                look_soon(self.hwnd);
            }
        }
    }

    /// Asks for the hook when `pt` is near the icon.
    fn watch(&self, pt: POINT, time: u32) {
        let Some((_, bar)) = place(pt) else {
            return;
        };
        if taskbar::at(pt) != Some(window(bar.hwnd)) {
            return;
        }
        let near = near(pt);
        if self.asked.get().elapsed() >= if near { ASK_EVERY } else { ASK_FAR_EVERY } {
            self.asked.set(Instant::now());
            let _ = self.measurer.send(None);
        }
        if !hooked() && near {
            let thread = HOOK_THREAD.load(Ordering::Acquire);
            let _ = unsafe { PostThreadMessageW(thread, WM_ENTER, WPARAM(time as usize), packed(pt)) };
        }
    }
}

/// Whether [`TIMER`] is set.
static TIMER_SET: AtomicBool = AtomicBool::new(false);

fn set_timer(hwnd: HWND, ms: u32) {
    TIMER_SET.store(true, Ordering::Relaxed);
    unsafe { SetTimer(Some(hwnd), TIMER, ms, None) };
}

fn stop_timer(hwnd: HWND) {
    TIMER_SET.store(false, Ordering::Relaxed);
    let _ = unsafe { KillTimer(Some(hwnd), TIMER) };
}

fn look_soon(hwnd: HWND) {
    if !TIMER_SET.load(Ordering::Relaxed) {
        set_timer(hwnd, CHECK_MS);
    }
}

/// A window over the icon with the cursor there, or the edge where the
/// taskbar is hidden. Windows tells when either changes, so that nothing
/// has to ask as long as it lasts, such as during a film.
struct Cover {
    hwnd: HWND,
    events: Vec<HWINEVENTHOOK>,
}

impl Cover {
    fn new(hwnd: HWND) -> Self {
        let listen = |first, last, process, thread| unsafe {
            SetWinEventHook(first, last, None, Some(on_change), process, thread, WINEVENT_OUTOFCONTEXT)
        };
        let mut events = vec![listen(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0)];
        let windows = std::iter::once(hwnd).chain(bars().iter().map(|b| window(b.hwnd))).collect::<Vec<_>>();
        let mut threads = Vec::new();
        for hwnd in windows {
            let mut process = 0;
            let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
            if thread != 0 && !threads.contains(&thread) {
                threads.push(thread);
                events.push(listen(EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, process, thread));
            }
        }
        COVER.store(hwnd.0 as isize, Ordering::Relaxed);
        Self { hwnd, events }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        for event in &self.events {
            let _ = unsafe { UnhookWinEvent(*event) };
        }
    }
}

/// The window of the [`Cover`].
static COVER: AtomicIsize = AtomicIsize::new(0);

/// Called on the window's thread, while it waits for messages.
unsafe extern "system" fn on_change(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    let raw = hwnd.0 as isize;
    let ours = || {
        object == OBJID_WINDOW.0
            && child == CHILDID_SELF as i32
            && (raw == COVER.load(Ordering::Relaxed) || bars().iter().any(|b| b.hwnd == raw))
    };
    if event == EVENT_SYSTEM_FOREGROUND || ours() {
        look_soon(window(NOTIFY.load(Ordering::Relaxed)));
    }
}

/// The build of this Windows, whatever it tells old programs.
fn build() -> u32 {
    let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    let _ = unsafe { RtlGetVersion(&mut version) };
    version.dwBuildNumber
}

/// Keeps [`BARS`] up to date.
fn find_loop(asked: Receiver<Ask>) {
    let Ok(finder) = (unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        Finder::new()
    }) else {
        return;
    };
    let mut tries = 0;
    let mut quick = 0;
    loop {
        let first = if tries == 0 {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            asked.recv_timeout(if quick > 0 { QUICK_EVERY } else { RETRY_EVERY })
        };
        let (first, again) = match first {
            Ok(ask) => (ask, false),
            Err(RecvTimeoutError::Timeout) => (Ask::Find, true),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let asks: Vec<Ask> = std::iter::once(first).chain(asked.try_iter()).collect();
        if asks.contains(&Ask::Starting) {
            tries = RETRIES;
        }
        let bars = taskbar::all();
        let old = known_buttons().clone();
        let mut buttons = Vec::new();
        // The taskbars that did not answer, or not for now.
        let mut silent = Vec::new();
        let mut hidden = false;
        for hwnd in &bars {
            let raw = hwnd.0 as isize;
            let shown = shown(*hwnd);
            match finder.find(*hwnd) {
                Ok(Some(button)) => buttons.push(Button(raw, button)),
                Ok(None) if shown => {}
                _ => {
                    silent.push(raw);
                    hidden |= !shown && known(*hwnd).is_none();
                    buttons.extend(old.iter().filter(|b| b.0 == raw).cloned());
                }
            }
        }
        // Finding takes long, so the icons are measured only after it.
        let mut found = Vec::new();
        for hwnd in bars {
            let raw = hwnd.0 as isize;
            let icon = match buttons.iter().find(|b| b.0 == raw).map(|b| measure(hwnd, &b.1)) {
                Some(Ok(icon)) => icon.or(known(hwnd)),
                Some(Err(_)) => {
                    silent.push(raw);
                    None
                }
                None if silent.contains(&raw) => known(hwnd),
                None => None,
            };
            let margin = MARGIN * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 / 96;
            found.push(Bar { hwnd: raw, icon, margin });
        }
        let failed = !silent.is_empty();
        if failed {
            LOOK_S.store(1, Ordering::Relaxed);
        }
        quick = turn::quick_left(quick, hidden, !again);
        tries = turn::searches_left(tries, !buttons.is_empty(), failed, !again);
        *known_buttons() = buttons;
        store(found);
    }
}

/// Measures the known icons again whenever asked. Finding them takes much
/// longer, and an icon may move meanwhile.
fn measure_loop(asked: Receiver<Asked>, finder: Sender<Ask>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    turn::answer(&asked, || {
        let buttons = known_buttons().clone();
        let mut measured = Vec::new();
        let mut moved = false;
        for button in &buttons {
            let Ok(icon) = measure(window(button.0), &button.1) else {
                known_buttons().retain(|b| b != button);
                LOOK_S.store(1, Ordering::Relaxed);
                let _ = finder.send(Ask::Find);
                continue;
            };
            // Not when another was found meanwhile.
            if icon.is_some() && known_buttons().contains(button) {
                measured.push(button.0);
                for bar in bars().iter_mut().filter(|b| b.hwnd == button.0 && b.icon != icon) {
                    keep_place(bar, icon);
                    bar.icon = icon;
                    moved = true;
                }
            }
        }
        if moved {
            // The icon may have come to where the cursor is.
            look_again();
        }
        bars().iter().all(|b| b.icon.is_none() || measured.contains(&b.hwnd))
    });
}

fn store(found: Vec<Bar>) {
    let mut bars = bars();
    if *bars != found {
        for bar in bars.iter() {
            keep_place(bar, found.iter().find(|b| b.hwnd == bar.hwnd).and_then(|b| b.icon));
        }
        *bars = found;
        drop(bars);
        // The icon may have come to where the cursor is.
        look_again();
    }
}

/// Where the icon was when last found on `bar`.
fn known(bar: HWND) -> Option<Area> {
    bars().iter().find(|b| b.hwnd == bar.0 as isize)?.icon
}

/// The button's area, measured from the taskbar's corner. None while the
/// taskbar slides.
fn measure(bar: HWND, button: &IUIAutomationElement) -> Result<Option<Area>> {
    let corner = || {
        let mut r = RECT::default();
        unsafe { GetWindowRect(bar, &mut r) }.map(|_| area(r))
    };
    for _ in 0..MEASURE_TRIES {
        let before = corner()?;
        let r = unsafe { button.CurrentBoundingRectangle()? };
        if r.right <= r.left {
            return Err(windows::core::Error::empty());
        }
        if let Some(icon) = turn::on_bar(before, area(r), corner()?) {
            return Ok(Some(icon));
        }
    }
    Ok(None)
}

struct Finder {
    automation: IUIAutomation,
    devices: IMMDeviceEnumerator,
}

impl Finder {
    /// Needs COM initialised on this thread.
    fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                automation: CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)?,
                devices: CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?,
            })
        }
    }

    /// The name of the default output device. The icon's name has it in
    /// every language.
    fn device(&self) -> Result<String> {
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let value = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?;
            let raw = PropVariantToStringAlloc(&value)?;
            let name = String::from_utf16_lossy(raw.as_wide());
            CoTaskMemFree(Some(raw.0 as *const _));
            Ok(name)
        }
    }

    /// The speaker icon's button on `bar`. Takes some 25 ms.
    fn find(&self, bar: HWND) -> Result<Option<IUIAutomationElement>> {
        let device = self.device().ok().filter(|d| !d.is_empty());
        let by_name = device.map(|d| self.named(bar, "SystemTrayIcon", |name| name.contains(&d)));
        if let Some(Ok(Some(button))) = by_name {
            return Ok(Some(button));
        }
        let Some(glyph) = self.named(bar, "InnerTextBlock", |name| name.starts_with(GLYPHS))? else {
            return Ok(None);
        };
        Ok(Some(unsafe { self.automation.RawViewWalker()?.GetParentElement(&glyph)? }))
    }

    /// The first element on `bar` with this AutomationId and a fitting name.
    fn named(&self, bar: HWND, id: &str, fits: impl Fn(&str) -> bool) -> Result<Option<IUIAutomationElement>> {
        unsafe {
            let ids = self.automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &id.into())?;
            let request = self.automation.CreateCacheRequest()?;
            request.SetTreeFilter(&self.automation.RawViewCondition()?)?;
            request.AddProperty(UIA_NamePropertyId)?;
            let found =
                self.automation.ElementFromHandle(bar)?.FindAllBuildCache(TreeScope_Descendants, &ids, &request)?;
            for i in 0..found.Length()? {
                let element = found.GetElement(i)?;
                if fits(&String::from_utf16_lossy(&element.CachedName()?)) {
                    return Ok(Some(element));
                }
            }
            Ok(None)
        }
    }
}

/// How long Windows waits for a hook, in milliseconds. It gives an event
/// that takes longer to the program below, whatever the hook answers.
pub fn patience() -> u32 {
    let mut ms = 0u32;
    let mut size = size_of::<u32>() as u32;
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\Desktop"),
            w!("LowLevelHooksTimeout"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut ms).cast()),
            Some(&mut size),
        )
    };
    if ms == 0 { PATIENCE_MS } else { ms.min(MAX_PATIENCE_MS) }
}

/// The hook's thread. Windows calls [`on_mouse`] from within GetMessageW.
fn hook_loop(measurer: Sender<Asked>) {
    MEASURER.set(Some(Measurer::new(measurer)));
    let mut msg = MSG::default();
    unsafe {
        // Makes the message queue, so that messages can be posted.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        HOOK_THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let mut hook: Option<(HHOOK, usize)> = None;
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let left = msg.message == WM_LEAVE;
            let on = match msg.message {
                WM_LEAVE => near(LAST.get()),
                // Raw Input may tell late of an event before the one the
                // hook saw leaving.
                WM_ENTER if LEFT.get().is_some_and(|t| turn::before_leaving(msg.wParam.0 as u32, t)) => false,
                WM_ENTER => near(point(msg.lParam.0 as u32)),
                WM_RENEW | WM_TIMER => taskbar::cursor().is_some_and(near),
                _ => continue,
            };
            if let Some((h, timer)) = hook
                && (!on || msg.message == WM_RENEW)
            {
                let _ = UnhookWindowsHookEx(h);
                let _ = KillTimer(None, timer);
                HOOKED.store(false, Ordering::Release);
                hook = None;
                // On leaving, the cursor may not have moved yet.
                if !on && !left {
                    look_again();
                }
            } else if hook.is_some() && msg.message == WM_TIMER {
                // The icon may move away from a cursor that does not.
                look_again();
            }
            if on && hook.is_none() {
                PATIENCE.set(patience());
                // Without a hook the wheel over the icon is left to Windows.
                if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0) {
                    hook = Some((h, SetTimer(None, 0, REST_MS, None)));
                    HOOKED.store(true, Ordering::Release);
                }
            }
        }
    }
}

thread_local! {
    /// Where the last mouse event was that the hook saw.
    static LAST: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) };
    /// When the hook last saw an event away from the icon.
    static LEFT: Cell<Option<u32>> = const { Cell::new(None) };
    static MEASURER: RefCell<Option<Measurer>> = const { RefCell::new(None) };
    static PATIENCE: Cell<u32> = const { Cell::new(PATIENCE_MS) };
}

/// Raw Input's word of an event a program made is not looked for in
/// [`LAST_SEEN`].
fn saw(made: bool, time: u32) {
    if !made {
        LAST_SEEN.store(time, Ordering::Release);
    }
}

/// Every mouse event waits for this while the hook is there.
unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let pt = event.pt;
        LAST.set(pt);
        let made = event.flags & LLMHF_INJECTED != 0;
        let now = unsafe { GetTickCount() };
        // A program may give its events any time.
        let time = if made { now } else { event.time };
        // Those of the other hook are kept there.
        let turned = wp.0 as u32 == WM_MOUSEWHEEL && !wheel::takes();
        // The icons move when one comes or goes beside them.
        let wait = (turned && near(pt)).then(|| turn::measure_wait(now.wrapping_sub(time), PATIENCE.get()));
        let measured = wait.flatten().is_some_and(|wait| {
            MEASURER.with_borrow_mut(|m| m.as_mut().is_some_and(|m| m.measured(wait)))
        });
        let now = unsafe { GetTickCount() };
        let near = near(pt);
        if !near {
            LEFT.set(Some(time));
            let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_LEAVE, WPARAM(0), LPARAM(0)) };
        }
        let late = now.wrapping_sub(time) >= PATIENCE.get();
        if late {
            // Windows may take away a hook that was.
            renew();
        }
        if turned {
            let went = Sight { near, icon: covers(pt), measured, was: covered(pt), late: late || stuck(now) }.went();
            let delta = i32::from((event.mouseData >> 16) as i16);
            if tell(Seen { time: event.time, delta, pt, made, went, since: now }) && went == Went::Kept {
                saw(made, time);
                return LRESULT(1);
            }
        }
        saw(made, time);
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
