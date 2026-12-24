//! Taking a hotkey from the keyboard and giving it to a function.

use crate::config::Settings;
use crate::hotkey::{Hotkey, Modifiers};
use crate::text::Text;

const VK_SHIFT: u16 = 0x10;
const VK_CTRL: u16 = 0x11;
const VK_ALT: u16 = 0x12;
const VK_ESC: u16 = 0x1b;
const VK_LEFT_WIN: u16 = 0x5b;
const VK_RIGHT_WIN: u16 = 0x5c;
/// Every keyboard code; below are the mouse buttons.
const CODES: std::ops::RangeInclusive<u16> = 0x08..=0xfe;

/// A function that can have a hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Up,
    Down,
    Mute,
    MicMute,
    Output,
}

/// Why a hotkey was not taken over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another function here has it.
    UsedBy(Slot, Hotkey),
    /// Another program holds it.
    Taken,
}

impl Slot {
    pub const ALL: [Self; 5] = [Self::Up, Self::Down, Self::Mute, Self::MicMute, Self::Output];

    pub fn name(self, t: &Text) -> &'static str {
        match self {
            Self::Up => t.hot_up,
            Self::Down => t.hot_down,
            Self::Mute => t.hot_mute,
            Self::MicMute => t.hot_mic_mute,
            Self::Output => t.hot_output,
        }
    }

    pub fn hotkey(self, s: &mut Settings) -> &mut Option<Hotkey> {
        match self {
            Self::Up => &mut s.hot_up,
            Self::Down => &mut s.hot_down,
            Self::Mute => &mut s.hot_mute,
            Self::MicMute => &mut s.hot_mic_mute,
            Self::Output => &mut s.hot_output,
        }
    }

    /// Sets the hotkey unless it is in use. Those set here are not asked
    /// about with `taken`: the running program may hold them itself.
    pub fn put(
        self,
        s: &mut Settings,
        hotkey: Hotkey,
        taken: impl Fn(Hotkey) -> bool,
    ) -> Result<(), Refused> {
        match Self::ALL.into_iter().find(|slot| *slot.hotkey(s) == Some(hotkey)) {
            Some(slot) if slot == self => Ok(()),
            Some(slot) => Err(Refused::UsedBy(slot, hotkey)),
            None if taken(hotkey) => Err(Refused::Taken),
            None => {
                *self.hotkey(s) = Some(hotkey);
                Ok(())
            }
        }
    }
}

/// The modifiers that are down.
pub fn modifiers(is_down: impl Fn(u16) -> bool) -> Modifiers {
    // Each is asked for: that may also forget what was pressed before.
    let [ctrl, alt, shift, left, right] =
        [VK_CTRL, VK_ALT, VK_SHIFT, VK_LEFT_WIN, VK_RIGHT_WIN].map(is_down);
    Modifiers { ctrl, alt, shift, win: left || right }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    Hotkey(Hotkey),
    Cancel,
}

/// The keys that were down at the last look. Asks the OS for the state of
/// the keys: a hotkey some program holds never arrives as a key event.
#[derive(Default)]
pub struct Keys {
    down: Option<Vec<u16>>,
}

impl Keys {
    /// What was pressed since the last look. The first look only notes the
    /// keys already down.
    pub fn pressed(&mut self, is_down: impl Fn(u16) -> bool) -> Option<Press> {
        let now: Vec<u16> = CODES.filter(|&vk| is_down(vk)).collect();
        let before = self.down.replace(now.clone())?;
        let on = |vk| now.contains(&vk);
        let mut fresh = now.iter().copied().filter(|vk| !before.contains(vk));
        if fresh.clone().any(|vk| vk == VK_ESC) {
            return Some(Press::Cancel);
        }
        fresh.find_map(|vk| {
            let Modifiers { ctrl, alt, shift, win } = modifiers(on);
            let hotkey = Hotkey { ctrl, alt, shift, win, vk };
            let valid = Hotkey::parse(&hotkey.to_string()) == Some(hotkey);
            valid.then_some(Press::Hotkey(hotkey))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(steps: &[&[u16]]) -> Option<Press> {
        let mut keys = Keys::default();
        steps.iter().fold(None, |found, down| found.or(keys.pressed(|vk| down.contains(&vk))))
    }

    fn hotkey(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap()
    }

    #[test]
    fn takes_a_combination() {
        let up = Some(Press::Hotkey(hotkey("Ctrl+Alt+Up")));
        assert_eq!(press(&[&[], &[VK_CTRL], &[VK_CTRL, VK_ALT], &[VK_CTRL, VK_ALT, 0x26]]), up);
        assert_eq!(press(&[&[], &[VK_CTRL, VK_ALT, 0x26]]), up);
        assert_eq!(press(&[&[], &[0x78]]), Some(Press::Hotkey(hotkey("F9"))));
        let win = Some(Press::Hotkey(hotkey("Shift+Win+M")));
        assert_eq!(press(&[&[], &[VK_RIGHT_WIN, VK_SHIFT, 0x4d]]), win);
    }

    #[test]
    fn waits_for_a_valid_one() {
        // Modifiers alone, keys without a name.
        for down in [&[VK_SHIFT][..], &[VK_CTRL, VK_ALT], &[0x0d], &[VK_CTRL, 0x0d]] {
            assert_eq!(press(&[&[], down]), None);
        }
        // Down before the field was clicked.
        assert_eq!(press(&[&[VK_CTRL, 0x41], &[VK_CTRL, 0x41]]), None);
    }

    #[test]
    fn takes_a_key_alone_or_with_shift() {
        for (down, text) in [
            (&[0x26][..], "Up"),
            (&[0x41], "A"),
            (&[0x20], "Space"),
            (&[VK_SHIFT, 0x41], "Shift+A"),
            (&[VK_SHIFT, 0x25], "Shift+Left"),
        ] {
            assert_eq!(press(&[&[], down]), Some(Press::Hotkey(hotkey(text))));
        }
        // Shift goes down first.
        assert_eq!(press(&[&[], &[VK_SHIFT], &[VK_SHIFT, 0x31]]), Some(Press::Hotkey(hotkey("Shift+1"))));
    }

    #[test]
    fn escape_cancels() {
        assert_eq!(press(&[&[], &[VK_ESC]]), Some(Press::Cancel));
        assert_eq!(press(&[&[], &[VK_SHIFT, VK_ESC]]), Some(Press::Cancel));
        assert_eq!(press(&[&[], &[VK_CTRL, VK_ESC]]), Some(Press::Cancel));
    }

    #[test]
    fn one_hotkey_for_one_function() {
        let mut s = Settings::default();
        let (a, b) = (hotkey("Ctrl+Alt+Up"), hotkey("F9"));
        assert_eq!(Slot::Up.put(&mut s, a, |_| false), Ok(()));
        assert_eq!(s.hot_up, Some(a));
        assert_eq!(Slot::Mute.put(&mut s, a, |_| false), Err(Refused::UsedBy(Slot::Up, a)));
        assert_eq!(Slot::Mute.put(&mut s, b, |_| true), Err(Refused::Taken));
        assert_eq!(s.hot_mute, None);
        // Its own again, which the running program holds.
        assert_eq!(Slot::Up.put(&mut s, a, |_| true), Ok(()));
        assert_eq!(s.hot_up, Some(a));
    }

    #[test]
    fn a_key_alone_is_another_hotkey_than_with_shift() {
        let mut s = Settings::default();
        assert_eq!(Slot::Up.put(&mut s, hotkey("Up"), |_| false), Ok(()));
        assert_eq!(Slot::Mute.put(&mut s, hotkey("Shift+Up"), |_| false), Ok(()));
        let used = Err(Refused::UsedBy(Slot::Up, hotkey("Up")));
        assert_eq!(Slot::Down.put(&mut s, hotkey("Up"), |_| false), used);
    }

    #[test]
    fn every_function_has_its_own_setting() {
        let mut s = Settings::default();
        for (slot, key) in Slot::ALL.into_iter().zip(["F1", "F2", "F3", "F4", "F5"]) {
            assert_eq!(slot.put(&mut s, hotkey(key), |_| false), Ok(()));
        }
        let set = [s.hot_up, s.hot_down, s.hot_mute, s.hot_mic_mute, s.hot_output];
        assert_eq!(set, ["F1", "F2", "F3", "F4", "F5"].map(Hotkey::parse));
    }
}
