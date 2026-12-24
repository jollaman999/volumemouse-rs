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
    /// anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let vk = key_code(parts.pop()?.trim())?;
        let Modifiers { ctrl, alt, shift, win } = Modifiers::read(&parts)?;
        Some(Self { ctrl, alt, shift, win, vk })
    }

    pub fn modifiers(&self) -> Modifiers {
        Modifiers { ctrl: self.ctrl, alt: self.alt, shift: self.shift, win: self.win }
    }

    /// Whether it takes typing or selecting from every other program: a key
    /// other than an F key, alone or with just Shift.
    pub fn takes_typing(&self) -> bool {
        !(self.ctrl || self.alt || self.win || (VK_F1..=VK_F24).contains(&self.vk))
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for name in self.modifiers().names() {
            write!(f, "{name}+")?;
        }
        f.write_str(&key_name(self.vk))
    }
}

/// The keys held for a hotkey, or for the wheel to turn the volume wherever
/// the cursor is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Modifiers {
    /// Reads at least one of them, as "Ctrl+Alt". None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        Self::read(&text.split('+').collect::<Vec<_>>()).filter(Self::any)
    }

    fn read(names: &[&str]) -> Option<Self> {
        let mut all = Self::default();
        for name in names {
            let on = match name.trim().to_ascii_lowercase().as_str() {
                "ctrl" => &mut all.ctrl,
                "alt" => &mut all.alt,
                "shift" => &mut all.shift,
                "win" | "cmd" => &mut all.win,
                _ => return None,
            };
            if std::mem::replace(on, true) {
                return None;
            }
        }
        Some(all)
    }

    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    fn names(self) -> impl Iterator<Item = &'static str> {
        let all = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, WIN)];
        all.into_iter().filter(|(on, _)| *on).map(|(_, name)| name)
    }
}

impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.names().collect::<Vec<_>>().join("+"))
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

/// What takes hotkeys from the OS, each under its place in the list.
pub trait Registrar {
    fn is_down(&self, vk: u16) -> bool;
    /// False when something else has the hotkey.
    fn register(&mut self, id: usize, hotkey: Hotkey) -> bool;
    fn unregister(&mut self, id: usize);
}

/// What is still to be done after [`Held::sync`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Nothing,
    /// A hotkey whose key is down has to wait: call again soon.
    KeyDown,
    /// Something else has a hotkey: call again now and then.
    Taken,
}

/// The hotkeys taken from the OS now.
#[derive(Debug)]
pub struct Held<const N: usize> {
    now: [Option<Hotkey>; N],
    taken: [bool; N],
}

impl<const N: usize> Default for Held<N> {
    fn default() -> Self {
        Self { now: [None; N], taken: [false; N] }
    }
}

impl<const N: usize> Held<N> {
    /// Changes what is held to `wanted`. A hotkey whose key is down has to
    /// wait, or holding the key just set would already run it.
    pub fn sync(&mut self, wanted: [Option<Hotkey>; N], os: &mut impl Registrar) -> Left {
        // All let go first: two functions may have swapped theirs.
        for (id, held) in self.now.iter_mut().enumerate() {
            if held.is_some() && *held != wanted[id] {
                os.unregister(id);
                *held = None;
            }
        }
        let mut waits = false;
        self.taken = [false; N];
        for (id, held) in self.now.iter_mut().enumerate() {
            let Some(hotkey) = wanted[id].filter(|_| held.is_none()) else {
                continue;
            };
            if os.is_down(hotkey.vk) {
                waits = true;
            } else if os.register(id, hotkey) {
                *held = Some(hotkey);
            } else {
                self.taken[id] = true;
            }
        }
        if waits {
            Left::KeyDown
        } else if self.taken.contains(&true) {
            Left::Taken
        } else {
            Left::Nothing
        }
    }

    /// Which of the wanted hotkeys something else has.
    pub fn taken(&self) -> [bool; N] {
        self.taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The OS: what is registered, held by another program and down.
    #[derive(Default)]
    struct Fake {
        ours: Vec<(usize, Hotkey)>,
        others: Vec<Hotkey>,
        down: Vec<u16>,
        calls: u32,
    }

    impl Registrar for Fake {
        fn is_down(&self, vk: u16) -> bool {
            self.down.contains(&vk)
        }
        fn register(&mut self, id: usize, hotkey: Hotkey) -> bool {
            self.calls += 1;
            let free = !self.others.contains(&hotkey) && self.ours.iter().all(|(_, h)| *h != hotkey);
            if free {
                self.ours.push((id, hotkey));
            }
            free
        }
        fn unregister(&mut self, id: usize) {
            self.calls += 1;
            self.ours.retain(|(i, _)| *i != id);
        }
    }

    #[test]
    fn only_changed_hotkeys_are_touched() {
        let [a, b, c] = ["F1", "F2", "F3"].map(Hotkey::parse);
        let (mut os, mut held) = (Fake::default(), Held::<3>::default());
        assert_eq!(held.sync([a, b, None], &mut os), Left::Nothing);
        assert_eq!(os.ours, [(0, a.unwrap()), (1, b.unwrap())]);
        held.sync([a, b, None], &mut os);
        assert_eq!(os.calls, 2);
        held.sync([a, c, None], &mut os);
        assert_eq!((os.calls, &os.ours[..]), (4, &[(0, a.unwrap()), (1, c.unwrap())][..]));
        // Swapped.
        held.sync([c, a, None], &mut os);
        assert_eq!(os.ours, [(0, c.unwrap()), (1, a.unwrap())]);
        held.sync([None; 3], &mut os);
        assert_eq!(os.ours, []);
    }

    #[test]
    fn a_hotkey_of_another_program_is_tried_again() {
        let a = Hotkey::parse("Ctrl+K");
        let (mut os, mut held) = (Fake::default(), Held::<1>::default());
        os.others.push(a.unwrap());
        assert_eq!(held.sync([a], &mut os), Left::Taken);
        assert_eq!((held.now, held.taken()), ([None], [true]));
        os.others.clear();
        assert_eq!(held.sync([a], &mut os), Left::Nothing);
        assert_eq!((held.now, held.taken()), ([a], [false]));
        // One no longer wanted is not missed.
        os.others.push(Hotkey::parse("F9").unwrap());
        assert_eq!(held.sync([Hotkey::parse("F9")], &mut os), Left::Taken);
        assert_eq!(held.sync([None], &mut os), Left::Nothing);
        assert_eq!(held.taken(), [false]);
    }

    #[test]
    fn a_key_still_down_waits() {
        let [a, b] = ["Ctrl+Alt+Up", "F2"].map(Hotkey::parse);
        let (mut os, mut held) = (Fake::default(), Held::<2>::default());
        os.down.push(a.unwrap().vk);
        assert_eq!(held.sync([a, b], &mut os), Left::KeyDown);
        assert_eq!(os.ours, [(1, b.unwrap())]);
        os.down.clear();
        assert_eq!(held.sync([a, b], &mut os), Left::Nothing);
        assert_eq!(held.now, [a, b]);
        // One already held stays while its key is down.
        os.down.push(a.unwrap().vk);
        assert_eq!(held.sync([a, b], &mut os), Left::Nothing);
        assert_eq!(held.now, [a, b]);
    }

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
            "", " ", "+", "Esc", "Enter", "Shift", "Shift+", "Ctrl", "Ctrl+", "+A", "Ctrl++", "Ctrl+Alt",
            "Ctrl+Ctrl+A", "Win+Cmd+A", "A+Ctrl", "Ctrl+A+B", "Ctrl+F0", "Ctrl+F25", "Ctrl+F01",
            "Shift+Shift+A", "Ctrl+Nope", "Ctrl+Esc",
            "Hyper+A", "Ctrl-A", "Ctrl+\u{ac00}",
        ] {
            assert_eq!(Hotkey::parse(text), None, "{text:?}");
        }
        assert_eq!(printed("Shift+F5").as_deref(), Some("Shift+F5"));
    }

    #[test]
    fn a_key_alone_or_with_shift() {
        for (text, vk, shift) in [
            ("A", 0x41, false), ("5", 0x35, false), ("Up", 0x26, false), ("Space", 0x20, false),
            (";", 0xba, false), ("Shift+A", 0x41, true), ("Shift+1", 0x31, true),
            ("Shift+Left", 0x25, true), ("Shift+Space", 0x20, true),
        ] {
            let hotkey = Hotkey { ctrl: false, alt: false, shift, win: false, vk };
            assert_eq!(Hotkey::parse(text), Some(hotkey));
            assert_eq!(hotkey.to_string(), text);
            assert!(hotkey.takes_typing(), "{text}");
        }
        for text in ["F9", "Shift+F9", "F24", "Ctrl+A", "Alt+Up", "Win+Shift+1", "Ctrl+Alt+Up"] {
            assert!(!Hotkey::parse(text).unwrap().takes_typing(), "{text}");
        }
    }

    #[test]
    fn modifiers_alone() {
        for bits in 1..16 {
            let on = |bit: u32| bits >> bit & 1 != 0;
            let all = Modifiers { ctrl: on(0), alt: on(1), shift: on(2), win: on(3) };
            assert_eq!(Modifiers::parse(&all.to_string()), Some(all));
        }
        let ctrl_alt = Modifiers { ctrl: true, alt: true, ..Modifiers::default() };
        assert_eq!(Modifiers::parse(" alt + CTRL"), Some(ctrl_alt));
        assert_eq!(ctrl_alt.to_string(), "Ctrl+Alt");
        assert_eq!(Modifiers::parse("Win"), Modifiers::parse("cmd"));
        for text in ["", " ", "+", "A", "Ctrl+", "+Ctrl", "Ctrl+Ctrl", "Win+Cmd", "Ctrl+A", "Ctrl+Up"] {
            assert_eq!(Modifiers::parse(text), None, "{text:?}");
        }
        assert!(!Modifiers::default().any());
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
