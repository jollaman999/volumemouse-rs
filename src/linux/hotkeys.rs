//! The global hotkeys in an X11 session, taken with grabs of their keys.

use std::time::{Duration, Instant};

use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, KeyButMask, ModMask};

use super::x11::X11;
use crate::config::Settings;
use crate::hotkey::{Held, Hotkey, Left, Registrar};
use crate::ui::keys::Slot;

const KEY_DOWN: Duration = Duration::from_millis(50);
const TAKEN: Duration = Duration::from_secs(5);
/// The settings window stopped asking for the hotkeys, as when it was ended
/// while a field waited.
const LENT: Duration = Duration::from_secs(2);
/// A key held down is told as let go and pressed again right then, in
/// milliseconds.
const REPEAT: u32 = 2;

/// A grab is for exactly these modifiers, so there is one for each state of
/// Caps Lock and Num Lock.
const LOCKS: [ModMask; 2] = [ModMask::LOCK, ModMask::M2];

/// The keycode and modifiers of a hotkey taken.
type Grab = (u8, u16);

#[derive(Default)]
pub struct Hotkeys {
    held: Held<{ Slot::ALL.len() }>,
    grabs: [Vec<Grab>; Slot::ALL.len()],
    /// When the key of each was last let go, in the X server's time.
    let_go: [Option<u32>; Slot::ALL.len()],
    /// Until when the settings window waits for a key: none is held then.
    lent: Option<Instant>,
    again: Option<Instant>,
}

impl Hotkeys {
    /// Holds the hotkeys in `settings`.
    pub fn follow(&mut self, x: &X11, settings: &Settings) {
        let mut settings = *settings;
        let wanted = Slot::ALL.map(|slot| slot.hotkey(&mut settings).filter(|_| self.lent.is_none()));
        let after = match self.held.sync(wanted, &mut Grabs { x, all: &mut self.grabs }) {
            Left::Nothing => None,
            Left::KeyDown => Some(KEY_DOWN),
            Left::Taken => Some(TAKEN),
        };
        self.again = after.map(|after| Instant::now() + after);
    }

    /// The keys moved to other keycodes: takes the hotkeys anew.
    pub fn moved(&mut self, x: &X11, settings: &Settings) {
        self.held.sync([None; Slot::ALL.len()], &mut Grabs { x, all: &mut self.grabs });
        self.follow(x, settings);
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.again.into_iter().chain(self.lent).min()
    }

    /// Does what it is time for.
    pub fn due(&mut self, x: &X11, settings: &Settings, now: Instant) {
        let ended = self.lent.take_if(|at| *at <= now).is_some();
        if ended || self.again.is_some_and(|at| at <= now) {
            self.follow(x, settings);
        }
    }

    /// The hotkeys another program has, by place in [`Slot::ALL`].
    pub fn taken(&self) -> [bool; Slot::ALL.len()] {
        self.held.taken()
    }

    /// Lets go of the hotkeys, or takes them back.
    pub fn lend(&mut self, on: bool, x: &X11, settings: &Settings) {
        self.lent = on.then(|| Instant::now() + LENT);
        self.follow(x, settings);
    }

    /// The function whose hotkey was pressed. Holding the key goes on
    /// changing the volume, and nothing else.
    pub fn pressed(&mut self, keycode: u8, state: KeyButMask, time: u32) -> Option<Slot> {
        let at = self.find(keycode, state)?;
        let repeated = self.let_go[at].take().is_some_and(|t| time.wrapping_sub(t) <= REPEAT);
        let slot = Slot::ALL[at];
        (!repeated || matches!(slot, Slot::Up | Slot::Down)).then_some(slot)
    }

    pub fn released(&mut self, keycode: u8, time: u32) {
        // The modifiers may be up already.
        for (grabs, let_go) in self.grabs.iter().zip(&mut self.let_go) {
            if grabs.iter().any(|&(code, _)| code == keycode) {
                *let_go = Some(time);
            }
        }
    }

    fn find(&self, keycode: u8, state: KeyButMask) -> Option<usize> {
        let locks = LOCKS.iter().fold(0, |all, &m| all | u16::from(m));
        let all = u16::from(ModMask::SHIFT | ModMask::CONTROL | ModMask::M1 | ModMask::M4) | locks;
        let state = u16::from(state) & all;
        self.grabs.iter().position(|grabs| grabs.contains(&(keycode, state)))
    }
}

struct Grabs<'a> {
    x: &'a X11,
    all: &'a mut [Vec<Grab>; Slot::ALL.len()],
}

impl Registrar for Grabs<'_> {
    fn is_down(&self, vk: u16) -> bool {
        let down = self.x.keys_down().unwrap_or_default();
        self.x.keycodes(vk).into_iter().any(|code| is_down(&down, code))
    }

    fn register(&mut self, id: usize, hotkey: Hotkey) -> bool {
        match grab(self.x, hotkey) {
            Some(grabs) => {
                self.all[id] = grabs;
                true
            }
            None => false,
        }
    }

    fn unregister(&mut self, id: usize) {
        ungrab(self.x, &std::mem::take(&mut self.all[id]));
    }
}

/// The bit of a keycode in what the X server tells of the keys.
pub fn is_down(keys: &[u8; 32], code: u8) -> bool {
    keys[usize::from(code / 8)] >> (code % 8) & 1 != 0
}

/// Whether another program holds the hotkey, found out by taking it for a
/// moment.
pub fn is_taken(x: &X11, hotkey: Hotkey) -> bool {
    grab(x, hotkey).map(|grabs| ungrab(x, &grabs)).is_none()
}

/// None when another program has the hotkey, or no key is for it.
fn grab(x: &X11, hotkey: Hotkey) -> Option<Vec<Grab>> {
    let code = *x.keycodes(hotkey.vk).first()?;
    let mut done = Vec::new();
    for modifiers in masks(hotkey) {
        let grab = x.conn.grab_key(true, x.root, modifiers.into(), code, GrabMode::ASYNC, GrabMode::ASYNC);
        if !grab.is_ok_and(|c| c.check().is_ok()) {
            ungrab(x, &done);
            return None;
        }
        done.push((code, modifiers));
    }
    Some(done)
}

fn ungrab(x: &X11, grabs: &[Grab]) {
    for &(code, modifiers) in grabs {
        if let Ok(done) = x.conn.ungrab_key(code, x.root, modifiers.into()) {
            let _ = done.check();
        }
    }
}

/// The modifiers of a hotkey with and without each of [`LOCKS`].
fn masks(hotkey: Hotkey) -> [u16; 4] {
    let modifiers = [
        (hotkey.ctrl, ModMask::CONTROL),
        (hotkey.alt, ModMask::M1),
        (hotkey.shift, ModMask::SHIFT),
        (hotkey.win, ModMask::M4),
    ];
    let base = modifiers.into_iter().filter(|(on, _)| *on).fold(0, |all, (_, m)| all | u16::from(m));
    let [caps, num] = LOCKS.map(u16::from);
    [base, base | caps, base | num, base | caps | num]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(slot: usize, hotkey: &str, code: u8) -> Hotkeys {
        let mut h = Hotkeys::default();
        h.grabs[slot] = masks(Hotkey::parse(hotkey).unwrap()).map(|m| (code, m)).to_vec();
        h
    }

    #[test]
    fn locks_do_not_matter() {
        let mut h = held(2, "Ctrl+Alt+M", 58);
        let ctrl_alt = KeyButMask::CONTROL | KeyButMask::MOD1;
        for more in [KeyButMask::default(), KeyButMask::LOCK, KeyButMask::MOD2, KeyButMask::BUTTON1] {
            assert_eq!(h.pressed(58, ctrl_alt | more, 0), Some(Slot::Mute));
        }
        assert_eq!(h.pressed(58, KeyButMask::CONTROL, 0), None);
        assert_eq!(h.pressed(58, ctrl_alt | KeyButMask::SHIFT, 0), None);
        assert_eq!(h.pressed(59, ctrl_alt, 0), None);
    }

    #[test]
    fn only_the_volume_repeats() {
        for (at, repeats) in [(0, Some(Slot::Up)), (2, None)] {
            let mut h = held(at, "F9", 75);
            assert_eq!(h.pressed(75, KeyButMask::default(), 100), Some(Slot::ALL[at]));
            h.released(75, 600);
            assert_eq!(h.pressed(75, KeyButMask::default(), 600), repeats);
            h.released(75, 640);
            assert_eq!(h.pressed(75, KeyButMask::default(), 700), Some(Slot::ALL[at]));
        }
    }

    #[test]
    fn key_bits() {
        let mut keys = [0; 32];
        keys[13] = 1 << 7;
        assert!(is_down(&keys, 111));
        assert!(!is_down(&keys, 110));
    }
}
