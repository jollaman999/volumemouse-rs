//! The global hotkeys in an X11 session, taken with grabs of their keys, and
//! the wheel turned with keys held, with grabs of its buttons on the root
//! window: those come before any on the windows in it, the panels' too. See
//! also [`Pointer`].

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    Allow, ButtonIndex, ButtonPressEvent, ConnectionExt as _, EventMask, GrabMode, KeyButMask, ModMask,
    Window,
};
use x11rb::rust_connection::RustConnection;

use super::panel::{WHEEL_DOWN, WHEEL_UP};
use super::x11::X11;
use crate::config::Settings;
use crate::hotkey::{Held, Hotkey, Left, Modifiers, Registrar};
use crate::ui::keys::Slot;
use crate::wheel::NOTCH;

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
    /// The keys the wheel is taken with.
    wheel: Option<Modifiers>,
    /// Whether another program has the wheel with those wanted.
    wheel_taken: bool,
    /// Until when the settings window waits for a key: none is held then.
    lent: Option<Instant>,
    again: Option<Instant>,
}

impl Hotkeys {
    /// Holds the hotkeys in `settings`.
    pub fn follow(&mut self, x: &X11, settings: &Settings) {
        let mut settings = *settings;
        let wanted = Slot::ALL.map(|slot| slot.hotkey(&mut settings).filter(|_| self.lent.is_none()));
        self.follow_wheel(x, settings.hot_wheel.filter(|_| self.lent.is_none()));
        let after = match self.held.sync(wanted, &mut Grabs { x, all: &mut self.grabs }) {
            Left::Nothing if self.wheel_taken => Some(TAKEN),
            Left::Nothing => None,
            Left::KeyDown => Some(KEY_DOWN),
            Left::Taken => Some(TAKEN),
        };
        self.again = after.map(|after| Instant::now() + after);
    }

    fn follow_wheel(&mut self, x: &X11, wanted: Option<Modifiers>) {
        if let Some(old) = self.wheel.take_if(|now| Some(*now) != wanted) {
            ungrab_wheel(x, old);
        }
        if self.wheel.is_none() {
            self.wheel = wanted.filter(|&keys| grab_wheel(x, keys));
        }
        self.wheel_taken = self.wheel != wanted;
        x.pointer.want(&x.conn, self.wheel.map_or(0, |keys| masks(keys)[0]));
    }

    /// The keyboard mapping was read again: takes the hotkeys anew if a key
    /// moved to another keycode. The X server tells of a mapping also as
    /// another keyboard is used, right before its first key: letting go of
    /// the hotkeys then would lose that press.
    pub fn moved(&mut self, x: &X11, settings: &Settings) {
        let mut wanted = *settings;
        let stayed = Slot::ALL.iter().zip(&self.grabs).all(|(slot, grabs)| {
            let code = slot.hotkey(&mut wanted).and_then(|hotkey| x.keycodes(hotkey.vk).first().copied());
            grabs.first().map(|&(code, _)| code) == code
        });
        if stayed {
            return;
        }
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

    /// Whether another program has the wheel with the keys wanted.
    pub fn wheel_taken(&self) -> bool {
        self.wheel_taken
    }

    /// How far the wheel turned with its keys held, in wheel units. None for
    /// what is not a turn taken here.
    pub fn turned(&self, x: &X11, event: &ButtonPressEvent) -> Option<i32> {
        (event.event == x.root).then(|| self.units(event.detail, event.state))?
    }

    fn units(&self, button: u8, state: KeyButMask) -> Option<i32> {
        self.wheel.filter(|&keys| masks(keys).contains(&modifiers(state)))?;
        match button {
            WHEEL_UP => Some(NOTCH),
            WHEEL_DOWN => Some(-NOTCH),
            _ => None,
        }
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
        let state = modifiers(state);
        self.grabs.iter().position(|grabs| grabs.contains(&(keycode, state)))
    }
}

/// The modifiers in `state` that a grab here goes by, with [`LOCKS`].
fn modifiers(state: KeyButMask) -> u16 {
    let locks = LOCKS.iter().fold(0, |all, &m| all | u16::from(m));
    u16::from(state) & (KEYS | locks)
}

/// Shift, Ctrl, Alt and Win.
const KEYS: u16 = 0x01 | 0x04 | 0x08 | 0x40;

/// Holds the whole pointer while the wheel's keys are held. The X server
/// tells programs that scroll smoothly of a turn before it makes the button
/// press of it that a grab waits for, so that alone would come too late.
/// What is no turn of the wheel goes on to where it was meant for.
///
/// Used on the thread that waits for the X server: the pointer stands still
/// until a press is answered, and the main thread may be busy.
#[derive(Default)]
pub struct Pointer {
    /// The modifiers the wheel is taken with, 0 for none. Locked until the
    /// X server was asked for what follows from it: the other thread could
    /// otherwise take the pointer after it was let go for good.
    wanted: Mutex<u16>,
}

impl Pointer {
    fn wanted(&self) -> MutexGuard<'_, u16> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the modifiers told of only as long as they matter.
    fn want(&self, conn: &RustConnection, keys: u16) {
        {
            let mut wanted = self.wanted();
            if *wanted == keys {
                return;
            }
            *wanted = keys;
            let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
        }
        let (state, none) = (xkb::EventType::STATE_NOTIFY, xkb::EventType::default());
        let (clear, all) = if keys == 0 { (state, none) } else { (none, state) };
        let (core, map) = (xkb::ID::USE_CORE_KBD.into(), xkb::MapPart::default());
        // Without it only programs that scroll smoothly get the first turn.
        if conn.xkb_use_extension(1, 0).is_ok_and(|c| c.reply().is_ok()) {
            let _ = conn.xkb_select_events(core, clear, all, map, map, &Default::default());
        }
        let _ = conn.flush();
    }

    pub fn heard(&self, conn: &RustConnection, root: Window, event: &Event) {
        let wanted = self.wanted();
        let now = x11rb::CURRENT_TIME;
        match event {
            Event::XkbStateNotify(e) if *wanted != 0 => {
                if u16::from(e.mods) & KEYS == *wanted {
                    let (mask, mode, none) = (EventMask::BUTTON_PRESS, GrabMode::SYNC, x11rb::NONE);
                    // Fails while a program has it, as during a drag.
                    let _ = conn.grab_pointer(false, root, mask, mode, GrabMode::ASYNC, none, none, now);
                    let _ = conn.allow_events(Allow::SYNC_POINTER, now);
                } else {
                    let _ = conn.ungrab_pointer(now);
                }
            }
            // Does nothing where the press did not stop the pointer.
            Event::ButtonPress(e) if e.event == root => {
                let turn = [WHEEL_UP, WHEEL_DOWN].contains(&e.detail);
                let _ = conn.allow_events(if turn { Allow::SYNC_POINTER } else { Allow::REPLAY_POINTER }, now);
            }
            _ => return,
        }
        let _ = conn.flush();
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
    for modifiers in masks(hotkey.modifiers()) {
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

/// Whether another program has the wheel with these keys, found out by
/// taking it for a moment.
pub fn wheel_is_taken(x: &X11, keys: Modifiers) -> bool {
    let free = grab_wheel(x, keys);
    if free {
        ungrab_wheel(x, keys);
    }
    !free
}

const WHEEL: [ButtonIndex; 2] = [ButtonIndex::M4, ButtonIndex::M5];

/// False when another program has it.
fn grab_wheel(x: &X11, keys: Modifiers) -> bool {
    let grab = |button, modifiers: u16| {
        let (mask, mode) = (EventMask::BUTTON_PRESS, GrabMode::ASYNC);
        let (none, modifiers) = (x11rb::NONE, modifiers.into());
        let grab = x.conn.grab_button(false, x.root, mask, mode, mode, none, none, button, modifiers);
        grab.is_ok_and(|c| c.check().is_ok())
    };
    let all = masks(keys).into_iter().all(|modifiers| WHEEL.into_iter().all(|b| grab(b, modifiers)));
    if !all {
        ungrab_wheel(x, keys);
    }
    all
}

/// Leaves alone what another program has.
fn ungrab_wheel(x: &X11, keys: Modifiers) {
    for modifiers in masks(keys) {
        for button in WHEEL {
            if let Ok(done) = x.conn.ungrab_button(button, x.root, modifiers.into()) {
                let _ = done.check();
            }
        }
    }
}

/// These modifiers with and without each of [`LOCKS`].
fn masks(keys: Modifiers) -> [u16; 4] {
    let modifiers = [
        (keys.ctrl, ModMask::CONTROL),
        (keys.alt, ModMask::M1),
        (keys.shift, ModMask::SHIFT),
        (keys.win, ModMask::M4),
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
        h.grabs[slot] = masks(Hotkey::parse(hotkey).unwrap().modifiers()).map(|m| (code, m)).to_vec();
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
    fn a_key_alone_is_not_the_one_with_others_held() {
        let mut h = held(0, "Up", 111);
        h.grabs[2] = masks(Modifiers::parse("Shift").unwrap()).map(|m| (111, m)).to_vec();
        assert_eq!(h.pressed(111, KeyButMask::MOD2, 0), Some(Slot::Up));
        assert_eq!(h.pressed(111, KeyButMask::SHIFT | KeyButMask::LOCK, 0), Some(Slot::Mute));
        assert_eq!(h.pressed(111, KeyButMask::CONTROL, 0), None);
    }

    #[test]
    fn the_wheel_is_taken_with_and_without_locks() {
        let ctrl_alt = u16::from(ModMask::CONTROL | ModMask::M1);
        let [caps, num] = LOCKS.map(u16::from);
        let masks = masks(Modifiers::parse("Ctrl+Alt").unwrap());
        assert_eq!(masks, [ctrl_alt, ctrl_alt | caps, ctrl_alt | num, ctrl_alt | caps | num]);
        let h = Hotkeys { wheel: Modifiers::parse("Ctrl+Alt"), ..Hotkeys::default() };
        let held = KeyButMask::CONTROL | KeyButMask::MOD1;
        for more in [KeyButMask::default(), KeyButMask::LOCK, KeyButMask::MOD2] {
            assert_eq!(h.units(WHEEL_UP, held | more), Some(NOTCH));
            assert_eq!(h.units(WHEEL_DOWN, held | more), Some(-NOTCH));
        }
        assert_eq!(h.units(1, held), None);
        assert_eq!(h.units(WHEEL_UP, held | KeyButMask::SHIFT), None);
        assert_eq!(h.units(WHEEL_UP, KeyButMask::CONTROL), None);
    }

    #[test]
    fn key_bits() {
        let mut keys = [0; 32];
        keys[13] = 1 << 7;
        assert!(is_down(&keys, 111));
        assert!(!is_down(&keys, 110));
    }
}
