//! The Windows program: a hidden window that receives the mouse through
//! Raw Input, the tray icon's clicks and Explorer's restarts.
//!
//! Raw Input posts a copy of each mouse event to this window's queue and
//! does not wait for it, unlike a WH_MOUSE_LL hook, which Windows calls
//! before every other program sees the event. A wheel turn is therefore
//! not swallowed: the taskbar also gets it. Only Windows' own speaker
//! icon does something with it, and there [`speaker`] has a hook. [`wheel`]
//! has one while the keys are held that the user set for the wheel.

mod audio;
mod devices;
mod hotkeys;
mod osd;
mod settings;
mod speaker;
mod taskbar;
mod tray;
mod updates;
mod wheel;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, MOUSE_VIRTUAL_DESKTOP, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTHEADER, RAWMOUSE, RID_INPUT, RIDEV_INPUTSINK, RIM_TYPEKEYBOARD,
    RIM_TYPEMOUSE,
    RegisterRawInputDevices,
};
use windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessagePos, GetMessageTime,
    GetMessageW, GetSystemMetrics, KillTimer, MB_ICONERROR, MB_OK, MSG, MessageBoxW, PostMessageW,
    PostQuitMessage, RI_MOUSE_WHEEL, RegisterClassW, RegisterWindowMessageW, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
    SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetTimer, TranslateMessage,
    WM_APP, WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY, WM_INPUT, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::config::{OsdStyle, Settings};
use crate::outputs::{Output, Roles};
use crate::text::{self, Text};
use crate::turn::{Turn, Turns, Went};
use crate::ui::keys::Slot;
use crate::update::RELEASES_PAGE;
use crate::wheel::Accum;

/// The text in the language chosen, or else that of Windows.
pub fn text(settings: &Settings) -> &'static Text {
    text::of(settings.language.unwrap_or_else(settings::system_language))
}

/// The tray icon's callback message.
const WM_TRAY: u32 = WM_APP + 1;
/// The settings window stored new settings. Answered once they are in use,
/// or at once when the app is in use further up the stack.
const WM_SETTINGS: u32 = WM_APP + 3;
/// A field of the settings window waits for a hotkey (wParam 1) or no
/// longer does (0).
const WM_LEND: u32 = WM_APP + 5;
/// Asks for the hotkeys another program has, as [`hotkeys::Hotkeys::taken`]
/// gives them.
const WM_MISSING: u32 = WM_APP + 6;
/// The settings window put a new version in this program's place.
const WM_REPLACED: u32 = WM_APP + 8;

/// The argument that has a new version wait for the old one to end.
const REPLACE: &str = "--replace";
const REPLACE_WAIT: Duration = Duration::from_secs(10);

/// For [`App::turns_due`].
const TURN_TIMER: usize = 5;
/// How often to look for turns whose wait is over while there are any.
const TURN_EVERY_MS: u32 = 50;

const CLASS: PCWSTR = w!("volumemouse-rs");

/// HID usage page and usage of a mouse.
const USAGE_PAGE_GENERIC: u16 = 0x01;
const USAGE_MOUSE: u16 = 0x02;

struct App {
    hwnd: HWND,
    accum: Accum,
    audio: Option<audio::Audio>,
    settings: Settings,
    speaker: speaker::Speaker,
    turns: Turns,
    turn_timer: bool,
    tray: tray::Tray,
    osd: osd::Osd,
    hotkeys: hotkeys::Hotkeys,
    roles: Roles,
    updates: updates::Updates,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// The stored settings changed and are still to be read.
    static STALE: Cell<bool> = const { Cell::new(false) };
    /// Whether there was news of a new version while the app was in use.
    static LATE: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on the app unless it is already in use further up the stack
/// (a modal loop dispatching a message), when the message is dropped.
/// Settings that changed meanwhile are read once `f` is done.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let mut app = a.try_borrow_mut().ok()?;
        let app = app.as_mut()?;
        let r = f(app);
        while STALE.take() {
            app.reload();
        }
        if LATE.take() {
            let _ = unsafe { PostMessageW(Some(app.hwnd), updates::WM_UPDATE, WPARAM(0), LPARAM(0)) };
        }
        Some(r)
    })
}

fn show_error(e: impl std::fmt::Display) {
    let text = HSTRING::from(format!("volumemouse-rs: {e}"));
    unsafe { MessageBoxW(None, &text, w!("volumemouse-rs"), MB_OK | MB_ICONERROR) };
}

/// Has libraries that are loaded by name come from Windows' own folder, not
/// from the program's, the current one or one of PATH, where others may have
/// put some. To be called first. What the program is linked with is loaded
/// before it.
pub fn load_from_system() {
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

/// The settings window alone, in a process of its own.
pub fn open_settings() {
    if let Err(e) = settings::window() {
        show_error(e);
    }
}

pub fn run() {
    if let Err(e) = start() {
        show_error(e);
        return;
    }
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Whether no other copy runs in this user session. If so, none can start
/// until this process ends, which closes the handle.
fn only_one() -> Result<bool> {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\volumemouse-rs"))?;
        let first = GetLastError() != ERROR_ALREADY_EXISTS;
        if !first {
            CloseHandle(mutex)?;
        }
        Ok(first)
    }
}

fn start() -> Result<()> {
    unsafe {
        // One copy per user session; a second start just leaves, unless it
        // is there to replace the first.
        let replaces = std::env::args().any(|arg| arg == REPLACE);
        let until = Instant::now() + if replaces { REPLACE_WAIT } else { Duration::ZERO };
        while !only_one()? {
            if Instant::now() >= until {
                std::process::exit(0);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        crate::update::clean_old();
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;

        let instance = GetModuleHandleW(PCWSTR::null())?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        // A hidden top-level window, not a message-only one: those miss
        // broadcasts such as TaskbarCreated and WM_SETTINGCHANGE.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("volumemouse-rs"),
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

        let device = RAWINPUTDEVICE {
            usUsagePage: USAGE_PAGE_GENERIC,
            usUsage: USAGE_MOUSE,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32)?;

        let settings = settings::load();
        let mut app = App {
            hwnd,
            accum: Accum::default(),
            audio: audio::Audio::new(hwnd).ok(),
            settings,
            speaker: speaker::Speaker::new(hwnd),
            turns: Turns::default(),
            turn_timer: false,
            tray: tray::Tray::new(hwnd, WM_TRAY),
            osd: osd::Osd::new(instance)?,
            hotkeys: hotkeys::Hotkeys::new(hwnd),
            roles: Roles::default(),
            updates: updates::Updates::new(hwnd),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.tray.add();
        app.hotkeys.follow(&app.settings);
        if replaces {
            app.message(text(&app.settings).updated);
        }
        APP.with(|a| *a.borrow_mut() = Some(app));
    }
    Ok(())
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            match unsafe { raw_input(lp) } {
                Some(Raw::Mouse(event)) => {
                    with_app(|app| app.mouse(event));
                }
                Some(Raw::Key(vk)) => {
                    with_app(|app| app.hotkeys.wheel.key(vk));
                }
                None => {}
            }
            // Lets Windows free the input's data.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        speaker::WM_WHEEL => {
            with_app(|app| app.seen());
            LRESULT(0)
        }
        WM_TRAY => {
            let event = (lp.0 & 0xffff) as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_menu(hwnd);
            } else if event == WM_MBUTTONUP {
                with_app(|app| app.run(Slot::Mute));
            } else if event == NIN_BALLOONUSERCLICK {
                let at = speaker::point(unsafe { GetMessagePos() });
                if with_app(|app| app.tray.is_at(at)) == Some(true) {
                    show_menu(hwnd);
                } else {
                    with_app(|app| {
                        if app.updates.clicked() {
                            app.message(text(&app.settings).updating);
                        }
                    });
                }
            }
            LRESULT(0)
        }
        updates::WM_UPDATE | WM_REPLACED => {
            if msg == WM_REPLACED {
                updates::replaced();
            }
            match with_app(|app| app.updates.heard(&app.tray, text(&app.settings))) {
                Some(true) => restart(hwnd),
                Some(false) => {}
                None => LATE.set(true),
            }
            LRESULT(0)
        }
        audio::WM_VOLUME => {
            let (muted, aside, ours) = (lp.0 & 1 != 0, lp.0 & 2 != 0, lp.0 & 4 != 0);
            with_app(|app| {
                app.audio.as_ref().map(|a| if aside { a.heard_aside() } else { a.heard(muted, ours) })
            });
            LRESULT(0)
        }
        WM_TIMER if [speaker::TIMER, speaker::LOOK].contains(&wp.0) => {
            with_app(|app| app.speaker.look_at_cursor(wp.0, message_time()));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == wheel::TIMER => {
            with_app(|app| app.hotkeys.wheel.look_again());
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TURN_TIMER => {
            with_app(|app| app.turns_due());
            LRESULT(0)
        }
        WM_SETTINGS => {
            STALE.set(true);
            with_app(|_| ());
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(&slot) = Slot::ALL.get(wp.0) {
                with_app(|app| app.run(slot));
            }
            LRESULT(0)
        }
        WM_LEND => {
            with_app(|app| app.hotkeys.lend(wp.0 != 0, &app.settings));
            LRESULT(0)
        }
        WM_MISSING => {
            let taken = with_app(|app| app.hotkeys.taken());
            LRESULT(taken.unwrap_or(0) as isize)
        }
        WM_TIMER if wp.0 == hotkeys::LENT_TIMER => {
            with_app(|app| app.hotkeys.lend(false, &app.settings));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == hotkeys::KEY_TIMER => {
            with_app(|app| app.hotkeys.follow(&app.settings));
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // A theme change may turn the taskbar light or dark, and other
            // settings put one on every monitor.
            with_app(|app| {
                app.tray.refresh();
                app.speaker.taskbars_changed();
            });
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_WTSSESSION_CHANGE => {
            with_app(|app| app.speaker.session_changed(wp.0 as u32));
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            with_app(|app| app.speaker.taskbars_changed());
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            with_app(|app| app.tray.remove());
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            if with_app(|app| app.taskbar_created == msg) == Some(true) {
                with_app(|app| {
                    app.tray.add();
                    app.speaker.taskbars_changed();
                });
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
    }
}

/// When the message now handled was posted, in milliseconds.
fn message_time() -> u32 {
    unsafe { GetMessageTime() as u32 }
}

/// A mouse event from Raw Input.
struct Mouse {
    /// Where the cursor was before it, and is after it.
    was: POINT,
    pt: POINT,
    /// Whether `pt` is only close: a relative movement, for which Raw Input
    /// does not know the pointer speed.
    about: bool,
    /// Whether it came from no device, as when a program made it.
    made: bool,
    /// The wheel turn if it is one, positive away from the user.
    turn: Option<i32>,
}

/// Where a mouse event left the cursor that was at `was` before it, and
/// whether that is only close.
fn moved(was: POINT, mouse: &RAWMOUSE) -> (POINT, bool) {
    let (x, y) = (mouse.lLastX, mouse.lLastY);
    let absolute = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0;
    let to = if absolute {
        let [left, top, width, height] = if mouse.usFlags.0 & MOUSE_VIRTUAL_DESKTOP.0 != 0 {
            [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN]
                .map(|m| unsafe { GetSystemMetrics(m) })
        } else {
            [0, 0, unsafe { GetSystemMetrics(SM_CXSCREEN) }, unsafe { GetSystemMetrics(SM_CYSCREEN) }]
        };
        let scale = |v: i32, size: i32| (i64::from(v) * i64::from(size) / 65536) as i32;
        POINT { x: left + scale(x, width), y: top + scale(y, height) }
    } else {
        POINT { x: was.x + x, y: was.y + y }
    };
    let pt = speaker::monitor(to).map_or(was, |m| {
        let (x, y) = m.nearest(to.x, to.y);
        POINT { x, y }
    });
    (pt, !absolute && (x, y) != (0, 0))
}

enum Raw {
    Mouse(Mouse),
    /// The virtual-key code of a key pressed, held or let go.
    Key(u16),
}

/// What a WM_INPUT tells of, None for other input.
unsafe fn raw_input(lp: LPARAM) -> Option<Raw> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(
            HRAWINPUT(lp.0 as _),
            RID_INPUT,
            Some((&mut raw as *mut RAWINPUT).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if got == u32::MAX || got == 0 {
        return None;
    }
    if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
        return Some(Raw::Key(unsafe { raw.data.keyboard }.VKey));
    }
    if raw.header.dwType != RIM_TYPEMOUSE.0 {
        return None;
    }
    let mouse = unsafe { raw.data.mouse };
    let buttons = unsafe { mouse.Anonymous.Anonymous };
    let turned = u32::from(buttons.usButtonFlags) & RI_MOUSE_WHEEL != 0;
    // The message is posted before the cursor moves, and one event may
    // both move it and turn the wheel there.
    let was = speaker::point(unsafe { GetMessagePos() });
    let (pt, about) = moved(was, &mouse);
    let made = raw.header.hDevice.is_invalid();
    let turn = turned.then(|| i32::from(buttons.usButtonData as i16));
    Some(Raw::Mouse(Mouse { was, pt, about, made, turn }))
}

impl App {
    fn reload(&mut self) {
        self.settings = settings::load();
        self.follow();
        self.updates.settings_changed();
    }

    /// Has everything take on changed settings.
    fn follow(&mut self) {
        self.osd.follow(&self.settings);
        self.hotkeys.follow(&self.settings);
    }

    /// Does what a hotkey asks for.
    fn run(&mut self, slot: Slot) {
        let settings = self.settings;
        let level = match slot {
            Slot::Up => self.change(|audio| audio.step(1, &settings)),
            Slot::Down => self.change(|audio| audio.step(-1, &settings)),
            Slot::Mute => self.change(|audio| audio.toggle_mute()),
            Slot::MicMute => {
                if let Ok(level) = devices::toggle_mic_mute() {
                    let t = text(&settings);
                    self.message(&if level.muted {
                        t.pair(t.microphone, t.hot_mute)
                    } else {
                        t.pair(t.microphone, format_args!("{}%", level.percent))
                    });
                }
                return;
            }
            Slot::Output => {
                let outputs = devices::outputs();
                if let Some(next) = outputs.as_ref().ok().and_then(|o| o.next()) {
                    self.switch(next);
                }
                return;
            }
        };
        if let Some(level) = level {
            self.show(level);
        }
    }

    /// Shows a level that did not change over a taskbar.
    fn show(&mut self, level: audio::Level) {
        if self.settings.osd_style == OsdStyle::Off {
            self.osd.update(level.percent, level.muted);
        } else {
            let (bar, cursor) = taskbar::main();
            self.osd.show(&self.settings, bar, cursor, level.percent, level.muted);
        }
    }

    /// Makes `output` the default one and shows its name if that worked.
    fn switch(&mut self, output: &Output) {
        if devices::set_default(&output.id, &mut self.roles) {
            self.message(&output.name);
        }
    }

    fn message(&self, text: &str) {
        let (bar, cursor) = taskbar::main();
        self.osd.message(&self.settings, bar, cursor, text);
    }

    /// Raw Input told of a mouse event. A turn the hook may see too waits
    /// for what the hook tells.
    fn mouse(&mut self, event: Mouse) {
        let (time, pt) = (message_time(), event.pt);
        self.turns.cursor_was(event.was.x, event.was.y);
        self.speaker.mouse(pt, time, event.made);
        let Some(delta) = event.turn else {
            return;
        };
        self.hotkeys.wheel.look();
        let hooked = speaker::hooked();
        let wait = hooked || wheel::hooked() || event.about || speaker::near(pt);
        let at = (!event.about).then_some((pt.x, pt.y));
        let turn = Turn { time, delta, at, hooked, made: event.made };
        if self.turns.raw(turn, unsafe { GetTickCount() }, wait) && !wait {
            self.decide(&turn, pt);
        }
        self.wait_for_turns();
    }

    /// Counts a turn at `pt` that the hook did not tell of, or does not.
    fn decide(&mut self, turn: &Turn, pt: POINT) {
        let count = self.passed_counts(pt);
        self.turns.settle(turn, count);
        if count {
            self.wheel(turn.delta, pt, false);
        }
    }

    /// Whether a turn at `pt` counts that the hook did not keep. One on the
    /// icon went to Windows, or to a window on top of it.
    fn passed_counts(&self, pt: POINT) -> bool {
        !speaker::covers(pt) || self.osd.is_at(pt)
    }

    /// A hook saw the wheel turn.
    fn seen(&mut self) {
        for turn in speaker::seen() {
            let counts = match turn.went {
                Went::Kept | Went::Beside | Went::Taken => true,
                Went::ToIcon => false,
                Went::On => self.passed_counts(turn.pt),
            };
            let at = Some((turn.pt.x, turn.pt.y));
            let told = Turn { time: turn.time, delta: turn.delta, at, hooked: true, made: turn.made };
            if !self.turns.hook(told, unsafe { GetTickCount() }, counts) {
                continue;
            }
            if turn.went == Went::Taken {
                self.turned_with_keys(turn.delta);
            } else {
                self.wheel(turn.delta, turn.pt, turn.went == Went::Kept);
            }
        }
        self.wait_for_turns();
    }

    /// Has the turns the hook did not tell of in time.
    fn turns_due(&mut self) {
        if let Some(pt) = taskbar::cursor() {
            self.turns.cursor_was(pt.x, pt.y);
        }
        let point = |turn: &Turn| turn.at.map_or(POINT::default(), |(x, y)| POINT { x, y });
        while let Some(turn) = self.turns.due(unsafe { GetTickCount() }) {
            self.decide(&turn, point(&turn));
            if turn.hooked {
                speaker::renew();
            }
            if wheel::hooked() {
                wheel::renew();
            }
        }
        self.wait_for_turns();
    }

    fn wait_for_turns(&mut self) {
        let waiting = self.turns.waiting();
        if std::mem::replace(&mut self.turn_timer, waiting) == waiting {
            return;
        }
        unsafe {
            if waiting {
                SetTimer(Some(self.hwnd), TURN_TIMER, TURN_EVERY_MS, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TURN_TIMER);
            }
        }
    }

    /// The wheel turned with the cursor at `pt`. `kept` when the hook kept
    /// the turn from Windows: it counts whatever is there by now.
    fn wheel(&mut self, delta: i32, pt: POINT, kept: bool) {
        let bar = taskbar::at(pt).or_else(|| kept.then(|| taskbar::main().0));
        // Over the OSD the wheel works as it does over the taskbar.
        if bar.is_none() && !self.osd.is_at(pt) {
            self.accum.reset();
            return;
        }
        let notches = self.accum.feed(delta);
        if notches == 0 {
            return;
        }
        let settings = self.settings;
        let Some(level) = self.change(|audio| audio.step(notches, &settings)) else {
            return;
        };
        match bar {
            Some(bar) if self.settings.osd_style != OsdStyle::Off => {
                self.osd.show(&self.settings, bar, pt, level.percent, level.muted);
            }
            _ => self.osd.update(level.percent, level.muted),
        }
    }

    /// The wheel turned anywhere with the keys set for it held.
    fn turned_with_keys(&mut self, delta: i32) {
        let (notches, settings) = (self.accum.feed(delta), self.settings);
        if notches != 0
            && let Some(level) = self.change(|audio| audio.step(notches, &settings))
        {
            self.show(level);
        }
    }

    /// Runs `f` on the audio device, None when there is none or it fails.
    fn change(&mut self, f: impl FnOnce(&audio::Audio) -> Result<audio::Level>) -> Option<audio::Level> {
        if self.audio.is_none() {
            self.audio = audio::Audio::new(self.hwnd).ok();
        }
        f(self.audio.as_ref()?).ok()
    }
}

/// A click or drag on the OSD, called from its window procedure.
fn osd_action(action: osd::Action) {
    with_app(|app| {
        let settings = app.settings;
        let level = app.change(|audio| match action {
            osd::Action::Set(percent) => audio.set(percent, &settings),
            osd::Action::ToggleMute => audio.toggle_mute(),
        });
        if let Some(level) = level {
            app.osd.update(level.percent, level.muted);
        }
    });
}

/// Ends this program and has the new version in its place go on. The icon
/// goes with the window.
fn restart(hwnd: HWND) {
    match settings::start_replacement() {
        Ok(()) => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        Err(e) => {
            with_app(|app| app.updates.not_started(&app.tray, text(&app.settings), &e));
        }
    }
}

fn show_menu(hwnd: HWND) {
    let Some((now, new)) = with_app(|app| (app.settings, app.updates.menu())) else {
        return;
    };
    // No borrow held here: the menu's modal loop dispatches WM_INPUT.
    let outputs = devices::outputs().unwrap_or_default();
    let Some(choice) = tray::menu(hwnd, now, settings::starts_at_sign_in(), &outputs, &new) else {
        return;
    };
    match choice {
        tray::Choice::OpenPage => tray::open_page(tray::PROJECT_PAGE),
        tray::Choice::Update => {
            with_app(|app| {
                if app.updates.install() {
                    app.message(text(&app.settings).updating);
                }
            });
        }
        tray::Choice::OpenDownloads => tray::open_page(RELEASES_PAGE),
        tray::Choice::OpenSettings => settings::start_window(),
        tray::Choice::Step(step) => update(|app| app.settings.step = step),
        tray::Choice::Output(i) => {
            if let Some(output) = outputs.list.get(i) {
                with_app(|app| app.switch(output));
            }
        }
        tray::Choice::ToggleOsd => update(|app| app.settings.toggle_osd()),
        tray::Choice::ToggleKeepMute => update(|app| app.settings.keep_mute = !app.settings.keep_mute),
        tray::Choice::ToggleStart => settings::set_start_at_sign_in(!settings::starts_at_sign_in()),
        tray::Choice::Exit => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
}

/// Changes the settings as they are stored now, not as last read here.
fn update(change: impl FnOnce(&mut App)) {
    with_app(|app| {
        app.settings = settings::load();
        change(app);
        settings::save(&app.settings);
        app.follow();
    });
}
