//! Windows virtual-key codes as the keys of an X keyboard. Pure logic,
//! tested on any OS.

use eframe::egui::Key;

const VK_SHIFT: u16 = 0x10;
const VK_CTRL: u16 = 0x11;
const VK_ALT: u16 = 0x12;
const VK_ESC: u16 = 0x1b;
const VK_LEFT_WIN: u16 = 0x5b;
const VK_RIGHT_WIN: u16 = 0x5c;

/// The keysym of the key Up, and its keycode on every keyboard whose
/// keycodes are the kernel's plus 8.
const UP: (u32, u8) = (0xff52, 111);

/// Keys whose name stands on them in every layout: code and keysyms.
const NAMED: [(u16, &[u32]); 17] = [
    (VK_SHIFT, &[0xffe1, 0xffe2]),
    (VK_CTRL, &[0xffe3, 0xffe4]),
    // Meta is Alt with Shift held.
    (VK_ALT, &[0xffe9, 0xffea, 0xffe7]),
    (VK_ESC, &[0xff1b]),
    (0x20, &[0x20]),
    (0x21, &[0xff55]),
    (0x22, &[0xff56]),
    (0x23, &[0xff57]),
    (0x24, &[0xff50]),
    (0x25, &[0xff51]),
    (0x26, &[UP.0]),
    (0x27, &[0xff53]),
    (0x28, &[0xff54]),
    (0x2d, &[0xff63]),
    (0x2e, &[0xffff]),
    (VK_LEFT_WIN, &[0xffeb]),
    (VK_RIGHT_WIN, &[0xffec]),
];

/// Keys that go by their place on a US keyboard: code, keycode and the
/// keysym there.
const PLACED: [(u16, u8, u32); 21] = [
    (0x31, 10, 0x31),
    (0x32, 11, 0x32),
    (0x33, 12, 0x33),
    (0x34, 13, 0x34),
    (0x35, 14, 0x35),
    (0x36, 15, 0x36),
    (0x37, 16, 0x37),
    (0x38, 17, 0x38),
    (0x39, 18, 0x39),
    (0x30, 19, 0x30),
    (0xbd, 20, 0x2d),
    (0xbb, 21, 0x3d),
    (0xdb, 34, 0x5b),
    (0xdd, 35, 0x5d),
    (0xba, 47, 0x3b),
    (0xde, 48, 0x27),
    (0xc0, 49, 0x60),
    (0xdc, 51, 0x5c),
    (0xbc, 59, 0x2c),
    (0xbe, 60, 0x2e),
    (0xbf, 61, 0x2f),
];

/// The keycodes of the letters A to Z on a US keyboard, for a layout
/// without Latin letters.
const LETTERS: [u8; 26] = [
    38, 56, 54, 40, 26, 41, 42, 43, 31, 44, 45, 46, 58, 57, 32, 33, 24, 27, 39, 28, 30, 55, 25, 53,
    29, 52,
];

/// The keyboard mapping of the X server.
#[derive(Default)]
pub struct Keymap {
    pub first: u8,
    /// Keysyms of each keycode.
    pub per_code: usize,
    pub keysyms: Vec<u32>,
}

impl Keymap {
    /// The keycodes of a virtual-key code, best first.
    pub fn codes(&self, vk: u16) -> Vec<u8> {
        let kernel = self.with(UP.0).contains(&UP.1);
        if let Some((_, code, keysym)) = PLACED.iter().find(|(v, ..)| *v == vk) {
            return if kernel { vec![*code] } else { self.with(*keysym) };
        }
        match vk {
            0x41..=0x5a => {
                let codes = self.with(u32::from(vk) + 0x20);
                if codes.is_empty() && kernel {
                    vec![LETTERS[usize::from(vk) - 0x41]]
                } else {
                    codes
                }
            }
            // F1 to F24.
            0x70..=0x87 => self.with(0xffbe + u32::from(vk) - 0x70),
            _ => {
                let named = NAMED.iter().find(|(v, _)| *v == vk);
                named.map_or(&[][..], |(_, k)| k).iter().flat_map(|&k| self.with(k)).collect()
            }
        }
    }

    /// The keycodes with `keysym`, those that need no other key first.
    fn with(&self, keysym: u32) -> Vec<u8> {
        let mut found: Vec<(usize, u8)> = self
            .keysyms
            .chunks(self.per_code.max(1))
            .enumerate()
            .filter_map(|(i, all)| {
                let at = all.iter().position(|&k| k == keysym)?;
                Some((at, self.first.checked_add(i.try_into().ok()?)?))
            })
            .collect();
        found.sort();
        found.into_iter().map(|(_, code)| code).collect()
    }
}

/// The virtual-key code of a key the settings window is told of, where the
/// keyboard cannot be asked. `physical` is the key in its place.
pub fn from_egui(logical: Key, physical: Option<Key>) -> Option<u16> {
    let named = |key: Key| {
        Some(match key {
            Key::ShiftLeft | Key::ShiftRight => VK_SHIFT,
            Key::ControlLeft | Key::ControlRight => VK_CTRL,
            Key::AltLeft | Key::AltRight => VK_ALT,
            Key::SuperLeft => VK_LEFT_WIN,
            Key::SuperRight => VK_RIGHT_WIN,
            Key::Escape => VK_ESC,
            Key::Space => 0x20,
            Key::PageUp => 0x21,
            Key::PageDown => 0x22,
            Key::End => 0x23,
            Key::Home => 0x24,
            Key::ArrowLeft => 0x25,
            Key::ArrowUp => 0x26,
            Key::ArrowRight => 0x27,
            Key::ArrowDown => 0x28,
            Key::Insert => 0x2d,
            Key::Delete => 0x2e,
            _ => return None,
        })
    };
    let placed = |key: Key| {
        Some(match key {
            Key::Semicolon => 0xba,
            Key::Equals => 0xbb,
            Key::Comma => 0xbc,
            Key::Minus => 0xbd,
            Key::Period => 0xbe,
            Key::Slash => 0xbf,
            Key::Backtick => 0xc0,
            Key::OpenBracket => 0xdb,
            Key::Backslash => 0xdc,
            Key::CloseBracket => 0xdd,
            Key::Quote => 0xde,
            _ => return None,
        })
    };
    // The names of letters, digits and F keys are their Windows names.
    let lettered = |key: Key| match key.name().as_bytes() {
        &[c] if c.is_ascii_uppercase() || c.is_ascii_digit() => Some(u16::from(c)),
        [b'F', n @ ..] => {
            let n: u16 = std::str::from_utf8(n).ok()?.parse().ok()?;
            (1..=24).contains(&n).then_some(0x6f + n)
        }
        _ => None,
    };
    let digit = |key: Key| lettered(key).filter(|vk| (0x30..=0x39).contains(vk));
    named(logical)
        .or_else(|| physical.and_then(|key| placed(key).or_else(|| digit(key))))
        .or_else(|| lettered(logical))
        .or_else(|| placed(logical))
        .or_else(|| physical.and_then(|key| named(key).or_else(|| lettered(key))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keyboard with the kernel's keycodes: (keycode, keysyms).
    fn keymap(keys: &[(u8, [u32; 4])]) -> Keymap {
        let mut keysyms = vec![0; 248 * 4];
        for (code, syms) in keys.iter().chain([&(UP.1, [UP.0, 0, 0, 0])]) {
            let at = usize::from(code - 8) * 4;
            keysyms[at..at + 4].copy_from_slice(syms);
        }
        Keymap { first: 8, per_code: 4, keysyms }
    }

    #[test]
    fn letters_follow_the_layout() {
        let us = keymap(&[(38, [0x61, 0x41, 0, 0]), (24, [0x71, 0x51, 0, 0])]);
        assert_eq!(us.codes(0x41), [38]);
        let french = keymap(&[(24, [0x61, 0x41, 0, 0]), (38, [0x71, 0x51, 0, 0])]);
        assert_eq!(french.codes(0x41), [24]);
        // Cyrillic alone: by place.
        let russian = keymap(&[(38, [0x6c6, 0x6e6, 0, 0])]);
        assert_eq!(russian.codes(0x41), [38]);
        // A second layout has it.
        let both = keymap(&[(38, [0x6c6, 0x6e6, 0x61, 0x41])]);
        assert_eq!(both.codes(0x41), [38]);
    }

    #[test]
    fn digits_and_punctuation_go_by_place() {
        let french = keymap(&[(10, [0x26, 0x31, 0, 0]), (15, [0x2d, 0x36, 0, 0])]);
        assert_eq!(french.codes(0x31), [10]);
        assert_eq!(french.codes(0xbd), [20]);
        // Another numbering of the keys.
        let other = Keymap { first: 8, per_code: 1, keysyms: vec![0x31, 0x2d, UP.0] };
        assert_eq!(other.codes(0x31), [8]);
        assert_eq!(other.codes(0xbd), [9]);
        assert_eq!(other.codes(0x26), [10]);
        assert_eq!(other.codes(0x41), []);
    }

    #[test]
    fn named_keys() {
        let k = keymap(&[(50, [0xffe1, 0, 0, 0]), (62, [0xffe2, 0, 0, 0]), (75, [0xffc6, 0, 0, 0])]);
        assert_eq!(k.codes(VK_SHIFT), [50, 62]);
        assert_eq!(k.codes(0x78), [75]);
        assert_eq!(k.codes(0x26), [111]);
        assert_eq!(k.codes(0x0d), []);
        assert_eq!(Keymap::default().codes(0x26), []);
    }

    #[test]
    fn every_hotkey_key_has_a_window_key() {
        use crate::hotkey::Hotkey;
        for key in Key::ALL {
            let Some(vk) = from_egui(*key, Some(*key)) else {
                continue;
            };
            let h = Hotkey { ctrl: true, alt: false, shift: false, win: false, vk };
            let modifier = matches!(vk, 0x10..=0x12 | 0x1b | 0x5b | 0x5c);
            assert_eq!(Hotkey::parse(&h.to_string()).is_some(), !modifier, "{key:?}");
        }
        assert_eq!(from_egui(Key::A, Some(Key::Q)), Some(0x41));
        assert_eq!(from_egui(Key::Exclamationmark, Some(Key::Num1)), Some(0x31));
        assert_eq!(from_egui(Key::Colon, Some(Key::Semicolon)), Some(0xba));
        assert_eq!(from_egui(Key::F9, None), Some(0x78));
        assert_eq!(from_egui(Key::Enter, Some(Key::Enter)), None);
    }
}
