//! Hotkeys as text such as "Ctrl+Alt+Up". Pure logic, tested on any OS.

use std::fmt;

/// The Windows key's name; the same key is Command on a Mac.
const WIN: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Win" };

/// Keys by name with their Windows virtual-key codes. Letters, digits and
/// F keys are worked out instead. The punctuation is where a US keyboard
/// has it.
const KEYS: [(&str, u16); 22] = [
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2d),
    ("Delete", 0x2e),
    (";", 0xba),
    ("=", 0xbb),
    (",", 0xbc),
    ("-", 0xbd),
    (".", 0xbe),
    ("/", 0xbf),
    ("`", 0xc0),
    ("[", 0xdb),
    ("\\", 0xdc),
    ("]", 0xdd),
    ("'", 0xde),
];

const VK_F1: u16 = 0x70;
const VK_F24: u16 = 0x87;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// The Windows virtual-key code, which names the key on every OS.
    pub vk: u16,
}

impl Hotkey {
    /// Reads modifiers in any order and then one key, in any case. None for
    /// anything else, and for a key other than an F key without Ctrl, Alt or
    /// Win: that would take typing or selecting from every program.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let vk = key_code(parts.pop()?)?;
        let mut h = Self { ctrl: false, alt: false, shift: false, win: false, vk };
        for part in parts {
            let on = match part.to_ascii_lowercase().as_str() {
                "ctrl" => &mut h.ctrl,
                "alt" => &mut h.alt,
                "shift" => &mut h.shift,
                "win" | "cmd" => &mut h.win,
                _ => return None,
            };
            if std::mem::replace(on, true) {
                return None;
            }
        }
        let modified = h.ctrl || h.alt || h.win;
        (modified || (VK_F1..=VK_F24).contains(&vk)).then_some(h)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let modifiers =
            [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, WIN)];
        for (_, name) in modifiers.into_iter().filter(|(on, _)| *on) {
            write!(f, "{name}+")?;
        }
        f.write_str(&key_name(self.vk))
    }
}

/// The virtual-key code of a key's name.
fn key_code(name: &str) -> Option<u16> {
    if let &[c] = name.as_bytes()
        && c.is_ascii_alphanumeric()
    {
        return Some(u16::from(c.to_ascii_uppercase()));
    }
    if let Some((_, vk)) = KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(*vk);
    }
    (VK_F1..=VK_F24).find(|&vk| key_name(vk).eq_ignore_ascii_case(name))
}

/// The name of a virtual-key code, empty for one no name gives.
fn key_name(vk: u16) -> String {
    match vk {
        VK_F1..=VK_F24 => format!("F{}", vk - VK_F1 + 1),
        0x30..=0x39 | 0x41..=0x5a => char::from(vk as u8).to_string(),
        _ => KEYS.iter().find(|(_, v)| *v == vk).map_or("", |(n, _)| n).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(text: &str) -> Option<String> {
        Hotkey::parse(text).map(|h| h.to_string())
    }

    #[test]
    fn parses() {
        let up = Hotkey { ctrl: true, alt: true, shift: false, win: false, vk: 0x26 };
        assert_eq!(Hotkey::parse("Ctrl+Alt+Up"), Some(up));
        assert_eq!(Hotkey::parse(" alt + CTRL + up "), Some(up));
        let m = Hotkey { ctrl: false, alt: false, shift: true, win: true, vk: 0x4d };
        assert_eq!(Hotkey::parse("Win+Shift+m"), Some(m));
        assert_eq!(Hotkey::parse("Cmd+Shift+M"), Some(m));
        let f9 = Hotkey { ctrl: false, alt: false, shift: false, win: false, vk: 0x78 };
        assert_eq!(Hotkey::parse("F9"), Some(f9));
    }

    #[test]
    fn prints_in_one_order() {
        assert_eq!(printed("shift+alt+ctrl+pageup").as_deref(), Some("Ctrl+Alt+Shift+PageUp"));
        assert_eq!(printed("f24").as_deref(), Some("F24"));
        assert_eq!(printed("Win+/"), Some(format!("{WIN}+/")));
    }

    #[test]
    fn rejects() {
        for text in [
            "", " ", "+", "A", "5", "Up", "Space", ";", "Ctrl", "Ctrl+", "+A", "Ctrl++", "Ctrl+Alt",
            "Ctrl+Ctrl+A", "Win+Cmd+A", "A+Ctrl", "Ctrl+A+B", "Ctrl+F0", "Ctrl+F25", "Ctrl+F01",
            "Shift+A", "Shift+1", "Shift+Left", "Shift+Space", "Ctrl+Nope",
            "Hyper+A", "Ctrl-A", "Ctrl+\u{ac00}",
        ] {
            assert_eq!(Hotkey::parse(text), None, "{text:?}");
        }
        assert_eq!(printed("Shift+F5").as_deref(), Some("Shift+F5"));
    }

    #[test]
    fn virtual_key_codes() {
        for (name, vk) in [
            ("A", 0x41), ("z", 0x5a), ("0", 0x30), ("9", 0x39), ("F1", 0x70), ("F24", 0x87),
            ("Left", 0x25), ("Right", 0x27), ("Down", 0x28), ("Home", 0x24), ("End", 0x23),
            ("PageDown", 0x22), ("Insert", 0x2d), ("Delete", 0x2e), ("Space", 0x20), ("-", 0xbd),
        ] {
            assert_eq!(key_code(name), Some(vk), "{name}");
        }
    }

    #[test]
    fn every_key_round_trips() {
        let codes = (0x30..=0x39).chain(0x41..=0x5a).chain(VK_F1..=VK_F24);
        let mut count = 0;
        for vk in codes.chain(KEYS.map(|(_, vk)| vk)) {
            let h = Hotkey { ctrl: true, alt: false, shift: false, win: true, vk };
            assert_eq!(Hotkey::parse(&h.to_string()), Some(h));
            count += 1;
        }
        assert_eq!(count, 10 + 26 + 24 + 22);
    }
}
