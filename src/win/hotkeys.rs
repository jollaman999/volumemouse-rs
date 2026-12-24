//! The global hotkeys, taken with RegisterHotKey. Windows posts WM_HOTKEY
//! with the place of the function in [`Slot::ALL`] as wParam.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::Result;

use super::wheel::HotWheel;
use crate::config::Settings;
use crate::hotkey::{Held, Hotkey, Left, Registrar};
use crate::ui::keys::Slot;

/// Runs while a hotkey is still to be taken.
pub const KEY_TIMER: usize = 2;
const KEY_DOWN_MS: u32 = 50;
const TAKEN_MS: u32 = 5000;
/// Runs out when the settings window stopped asking for the hotkeys, as
/// when it was ended while a field waited.
pub const LENT_TIMER: usize = 3;
const LENT_MS: u32 = 2000;

pub struct Hotkeys {
    hwnd: HWND,
    held: Held<{ Slot::ALL.len() }>,
    /// Whether the settings window waits for a key: none is held then.
    lent: bool,
    pub wheel: HotWheel,
}

impl Hotkeys {
    /// `hwnd` gets WM_HOTKEY and the timers.
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, held: Held::default(), lent: false, wheel: HotWheel::new(hwnd) }
    }

    /// Holds the hotkeys in `settings`. Called again for [`KEY_TIMER`].
    pub fn follow(&mut self, settings: &Settings) {
        let mut settings = *settings;
        let wanted = Slot::ALL.map(|slot| slot.hotkey(&mut settings).filter(|_| !self.lent));
        let ms = match self.held.sync(wanted, &mut Windows(self.hwnd)) {
            Left::Nothing => None,
            Left::KeyDown => Some(KEY_DOWN_MS),
            Left::Taken => Some(TAKEN_MS),
        };
        self.timer(KEY_TIMER, ms);
        self.wheel.follow(settings.hot_wheel.filter(|_| !self.lent));
    }

    /// The hotkeys another program has, a bit for each place in
    /// [`Slot::ALL`].
    pub fn taken(&self) -> usize {
        let bits = self.held.taken().into_iter().enumerate();
        bits.map(|(id, taken)| usize::from(taken) << id).sum()
    }

    /// Lets go of the hotkeys, or takes them back. Called for
    /// [`LENT_TIMER`] to take them back.
    pub fn lend(&mut self, on: bool, settings: &Settings) {
        self.lent = on;
        self.timer(LENT_TIMER, on.then_some(LENT_MS));
        self.follow(settings);
    }

    fn timer(&self, id: usize, ms: Option<u32>) {
        unsafe {
            match ms {
                Some(ms) => {
                    SetTimer(Some(self.hwnd), id, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
            }
        }
    }
}

struct Windows(HWND);

impl Registrar for Windows {
    fn is_down(&self, vk: u16) -> bool {
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }

    fn register(&mut self, id: usize, hotkey: Hotkey) -> bool {
        // Holding the key goes on changing the volume, and nothing else.
        let repeats = matches!(Slot::ALL[id], Slot::Up | Slot::Down);
        unsafe { register(Some(self.0), id as i32, hotkey, repeats).is_ok() }
    }

    fn unregister(&mut self, id: usize) {
        let _ = unsafe { UnregisterHotKey(Some(self.0), id as i32) };
    }
}

pub unsafe fn register(hwnd: Option<HWND>, id: i32, hotkey: Hotkey, repeats: bool) -> Result<()> {
    let modifiers = [
        (hotkey.ctrl, MOD_CONTROL),
        (hotkey.alt, MOD_ALT),
        (hotkey.shift, MOD_SHIFT),
        (hotkey.win, MOD_WIN),
        (!repeats, MOD_NOREPEAT),
    ];
    let modifiers = modifiers.into_iter().filter(|(on, _)| *on);
    let modifiers = modifiers.fold(Default::default(), |all, (_, one)| all | one);
    unsafe { RegisterHotKey(hwnd, id, modifiers, u32::from(hotkey.vk)) }
}
