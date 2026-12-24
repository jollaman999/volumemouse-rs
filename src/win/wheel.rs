//! The wheel turned anywhere with the keys set for it held. Only a
//! WH_MOUSE_LL hook keeps such a turn from the program below, and every
//! mouse event waits for one. So there is none unless the user set keys, and
//! then only while just those are down, which Raw Input tells: the keyboard
//! is listened to that long only, too.
//!
//! What the hook keeps goes the way of [`speaker`]'s, which leaves such
//! turns to this one: each is counted once, whichever hook is asked first.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KillTimer, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
    WM_APP, WM_MOUSEWHEEL, WM_TIMER,
};

use super::{USAGE_PAGE_GENERIC, speaker};
use crate::hotkey::Modifiers;
use crate::ui::keys;

/// HID usage of a keyboard.
const USAGE_KEYBOARD: u16 = 0x06;

/// To the hook's thread: the keys may have changed.
const WM_LOOK: u32 = WM_APP;
/// The hook missed a turn: it is needed again.
const WM_RENEW: u32 = WM_APP + 1;
/// The hook kept a turn: see [`mask`].
const WM_MASK: u32 = WM_APP + 2;

/// The window's timer for [`HotWheel::look_again`].
pub const TIMER: usize = 6;
/// Raw Input may tell of a key before Windows counts it as down.
const AGAIN_MS: u32 = 15;
/// How often the hook's thread looks whether the keys still are down. Raw
/// Input does not tell of one let go on the lock screen.
const REST_MS: u32 = 500;

/// A key code no key has and no program answers.
const NO_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);

/// The keys wanted, see [`bits`], 0 for none.
static WANTED: AtomicU8 = AtomicU8::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);

fn bits(keys: Modifiers) -> u8 {
    let all = [keys.ctrl, keys.alt, keys.shift, keys.win].into_iter().enumerate();
    all.map(|(at, on)| u8::from(on) << at).sum()
}

/// Whether the keys wanted are down, and no other of these.
fn held() -> bool {
    let wanted = WANTED.load(Ordering::Relaxed);
    let down = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 };
    wanted != 0 && bits(keys::modifiers(down)) == wanted
}

/// Whether the hook is there now.
pub fn hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Whether a turn of the wheel is this hook's.
pub fn takes() -> bool {
    hooked() && held()
}

fn post(message: u32) {
    let _ = unsafe { PostThreadMessageW(THREAD.load(Ordering::Acquire), message, WPARAM(0), LPARAM(0)) };
}

/// Has the hook set again, when a turn did not come to it or too late.
pub fn renew() {
    post(WM_RENEW);
}

/// Presses a key that is none. Alt or Win let go right after it was pressed
/// opens a menu, and a turn of the wheel in between does not count.
pub fn mask() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: NO_KEY, dwFlags: flags, ..Default::default() } },
    };
    let keys = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
}

pub struct HotWheel {
    hwnd: HWND,
    /// Whether Raw Input tells `hwnd` of the keyboard.
    listens: bool,
    started: bool,
}

impl HotWheel {
    /// `hwnd` gets WM_INPUT and [`TIMER`].
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, listens: false, started: false }
    }

    /// Takes the wheel with these keys held, or not at all.
    pub fn follow(&mut self, wanted: Option<Modifiers>) {
        WANTED.store(wanted.map_or(0, bits), Ordering::Relaxed);
        if wanted.is_some() && !self.started {
            self.started = true;
            std::thread::spawn(hook_loop);
        }
        if wanted.is_some() != self.listens && listen(self.hwnd, wanted.is_some()) {
            self.listens = wanted.is_some();
        }
        self.look();
    }

    /// Raw Input told of a key.
    pub fn key(&self, vk: u16) {
        if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].contains(&VIRTUAL_KEY(vk)) {
            self.look();
            unsafe { SetTimer(Some(self.hwnd), TIMER, AGAIN_MS, None) };
        }
    }

    /// Called for [`TIMER`].
    pub fn look_again(&self) {
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER) };
        self.look();
    }

    /// Has the hook there just while the keys are down.
    pub fn look(&self) {
        if held() != hooked() {
            post(WM_LOOK);
        }
    }
}

/// Has Raw Input tell `hwnd` of the keyboard, or no longer. False when that
/// failed.
fn listen(hwnd: HWND, on: bool) -> bool {
    let (flags, target): (RAWINPUTDEVICE_FLAGS, HWND) =
        if on { (RIDEV_INPUTSINK, hwnd) } else { (RIDEV_REMOVE, HWND::default()) };
    let device = RAWINPUTDEVICE {
        usUsagePage: USAGE_PAGE_GENERIC,
        usUsage: USAGE_KEYBOARD,
        dwFlags: flags,
        hwndTarget: target,
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

thread_local! {
    static PATIENCE: Cell<u32> = const { Cell::new(0) };
    /// Whether [`mask`] was asked for since the keys went down.
    static MASKED: Cell<bool> = const { Cell::new(false) };
}

/// The hook's thread. Windows calls [`on_mouse`] from within GetMessageW.
fn hook_loop() {
    let mut msg = MSG::default();
    unsafe {
        // Makes the message queue, so that messages can be posted.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        // The keys may be down already.
        post(WM_LOOK);
        let mut hook: Option<(HHOOK, usize)> = None;
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_MASK => {
                    mask();
                    continue;
                }
                WM_LOOK | WM_RENEW | WM_TIMER => {}
                _ => continue,
            }
            let on = held();
            if !on {
                MASKED.set(false);
            }
            if let Some((h, timer)) = hook
                && (!on || msg.message == WM_RENEW)
            {
                let _ = UnhookWindowsHookEx(h);
                let _ = KillTimer(None, timer);
                HOOKED.store(false, Ordering::Release);
                hook = None;
            }
            if on && hook.is_none() {
                PATIENCE.set(speaker::patience());
                // Without a hook the wheel is left to the program below.
                if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0) {
                    hook = Some((h, SetTimer(None, 0, REST_MS, None)));
                    HOOKED.store(true, Ordering::Release);
                }
            }
        }
    }
}

/// Every mouse event waits for this while the hook is there.
unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if !held() {
            post(WM_LOOK);
        } else if wp.0 as u32 == WM_MOUSEWHEEL {
            let event = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
            if speaker::keep(event, PATIENCE.get()) {
                if !MASKED.replace(true) {
                    post(WM_MASK);
                }
                return LRESULT(1);
            }
            // Windows may take away a hook that was late.
            renew();
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
