//! The Windows program: a hidden window that receives the mouse through
//! Raw Input, the tray icon's clicks and Explorer's restarts.
//!
//! Raw Input posts a copy of each mouse event to this window's queue and
//! does not wait for it, unlike a WH_MOUSE_LL hook, which Windows calls
//! before every other program sees the event. A wheel turn is therefore
//! not swallowed: the taskbar also gets it.

mod audio;
mod devices;
mod hotkeys;
mod osd;
mod settings;
mod taskbar;
mod tray;

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageTime, GetMessageW,
    MB_ICONERROR, MB_OK, MSG, MessageBoxW, PostQuitMessage, RI_MOUSE_WHEEL, RegisterClassW,
    RegisterWindowMessageW, TranslateMessage, WM_APP, WM_DESTROY, WM_HOTKEY, WM_INPUT, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::config::{OsdStyle, Settings};
use crate::outputs::{Output, Roles};
use crate::text::{self, Text};
use crate::ui::keys::Slot;
use crate::wheel::{self, Accum};

/// The text in the Windows display language.
pub fn text() -> &'static Text {
    text::for_langid(unsafe { GetUserDefaultUILanguage() })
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

const CLASS: PCWSTR = w!("volumemouse-rs");

/// HID usage page and usage of a mouse.
const USAGE_PAGE_GENERIC: u16 = 0x01;
const USAGE_MOUSE: u16 = 0x02;

struct App {
    hwnd: HWND,
    accum: Accum,
    audio: Option<audio::Audio>,
    settings: Settings,
    tray: tray::Tray,
    osd: osd::Osd,
    hotkeys: hotkeys::Hotkeys,
    roles: Roles,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// The stored settings changed and are still to be read.
    static STALE: Cell<bool> = const { Cell::new(false) };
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
        Some(r)
    })
}

fn show_error(e: impl std::fmt::Display) {
    let text = HSTRING::from(format!("volumemouse-rs: {e}"));
    unsafe { MessageBoxW(None, &text, w!("volumemouse-rs"), MB_OK | MB_ICONERROR) };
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

fn start() -> Result<()> {
    unsafe {
        // One copy per user session; a second start just leaves. The
        // handle stays open until the process ends.
        CreateMutexW(None, false, w!("Local\\volumemouse-rs"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            std::process::exit(0);
        }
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
            tray: tray::Tray::new(hwnd, WM_TRAY),
            osd: osd::Osd::new(instance)?,
            hotkeys: hotkeys::Hotkeys::new(hwnd),
            roles: Roles::default(),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.tray.add();
        app.hotkeys.follow(&app.settings);
        APP.with(|a| *a.borrow_mut() = Some(app));
    }
    Ok(())
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            if let Some(delta) = unsafe { wheel_delta(lp) } {
                with_app(|app| app.wheel(delta));
            }
            // Lets Windows free the input's data.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_TRAY => {
            let event = (lp.0 & 0xffff) as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_menu(hwnd);
            } else if event == WM_MBUTTONUP {
                with_app(|app| app.run(Slot::Mute));
            }
            LRESULT(0)
        }
        audio::WM_VOLUME => {
            let level = audio::Level {
                percent: wheel::percent(f32::from_bits(wp.0 as u32)),
                muted: lp.0 & 1 != 0,
            };
            let aside = lp.0 & 2 != 0;
            with_app(|app| {
                app.audio.as_ref().map(|a| {
                    if aside { a.heard_aside() } else { a.heard(level, message_time()) }
                })
            });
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
            // A theme change may turn the taskbar light or dark.
            with_app(|app| app.tray.refresh());
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            with_app(|app| app.tray.remove());
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            if with_app(|app| app.taskbar_created == msg) == Some(true) {
                with_app(|app| app.tray.add());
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

/// The wheel turn in a WM_INPUT, positive away from the user; None for
/// any other input.
unsafe fn wheel_delta(lp: LPARAM) -> Option<i32> {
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
    if got == u32::MAX || got == 0 || raw.header.dwType != RIM_TYPEMOUSE.0 {
        return None;
    }
    let buttons = unsafe { raw.data.mouse.Anonymous.Anonymous };
    if u32::from(buttons.usButtonFlags) & RI_MOUSE_WHEEL == 0 {
        return None;
    }
    Some(i32::from(buttons.usButtonData as i16))
}

impl App {
    fn reload(&mut self) {
        self.settings = settings::load();
        self.follow();
    }

    /// Has everything take on changed settings.
    fn follow(&mut self) {
        self.osd.follow(&self.settings);
        self.hotkeys.follow(&self.settings);
    }

    /// Does what a hotkey asks for.
    fn run(&mut self, slot: Slot) {
        let (settings, time) = (self.settings, message_time());
        let level = match slot {
            Slot::Up => self.change(|audio| audio.step(1, &settings, false, time)),
            Slot::Down => self.change(|audio| audio.step(-1, &settings, false, time)),
            Slot::Mute => self.change(|audio| audio.toggle_mute()),
            Slot::MicMute => {
                if let Ok(level) = devices::toggle_mic_mute() {
                    let t = text();
                    self.message(&if level.muted {
                        format!("{}: {}", t.microphone, t.hot_mute)
                    } else {
                        format!("{}: {}%", t.microphone, level.percent)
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
        let Some(level) = level else {
            return;
        };
        if settings.osd_style == OsdStyle::Off {
            self.osd.update(level.percent, level.muted);
        } else {
            let (bar, cursor) = taskbar::main();
            self.osd.show(&settings, bar, cursor, level.percent, level.muted);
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

    fn wheel(&mut self, delta: i32) {
        // Over the OSD the wheel works as it does over the taskbar.
        let place = taskbar::under_cursor();
        if place.is_none() && !self.osd.under_cursor() {
            self.accum.reset();
            return;
        }
        let notches = self.accum.feed(delta);
        if notches == 0 && place.is_none() {
            return;
        }
        let settings = self.settings;
        let (taskbar, time) = (place.is_some(), message_time());
        let level = self.change(|audio| audio.step(notches, &settings, taskbar, time));
        let Some(level) = level.filter(|_| notches != 0) else {
            return;
        };
        match place {
            Some((bar, cursor)) if self.settings.osd_style != OsdStyle::Off => {
                self.osd.show(&self.settings, bar, cursor, level.percent, level.muted);
            }
            _ => self.osd.update(level.percent, level.muted),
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

fn show_menu(hwnd: HWND) {
    let Some(now) = with_app(|app| app.settings) else {
        return;
    };
    // No borrow held here: the menu's modal loop dispatches WM_INPUT.
    let outputs = devices::outputs().unwrap_or_default();
    let Some(choice) = tray::menu(hwnd, now, settings::starts_at_sign_in(), &outputs) else {
        return;
    };
    match choice {
        tray::Choice::OpenPage => tray::open_page(),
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
