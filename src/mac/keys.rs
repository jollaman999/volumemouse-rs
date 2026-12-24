//! Hotkeys as macOS numbers them. Pure logic, tested on any OS.

use crate::hotkey::Hotkey;

/// The modifiers as Carbon has them.
const COMMAND: u32 = 0x100;
const SHIFT: u32 = 0x200;
const OPTION: u32 = 0x800;
const CONTROL: u32 = 0x1000;
const MODIFIERS: u32 = COMMAND | SHIFT | OPTION | CONTROL;
/// The Globe key. Also told of each key that a small keyboard has only
/// together with it, such as an arrow or an F key.
const FN: u32 = 0x20000;

/// Windows virtual-key codes with the key codes of a Mac (kVK_ in Carbon's
/// Events.h), which stand for a place on the keyboard. A Mac has no Insert;
/// its place has Help. F21 to F24 are missing.
const CODES: [(u16, u16); 78] = [
    (0x41, 0x00), // A
    (0x42, 0x0b),
    (0x43, 0x08),
    (0x44, 0x02),
    (0x45, 0x0e),
    (0x46, 0x03),
    (0x47, 0x05),
    (0x48, 0x04),
    (0x49, 0x22),
    (0x4a, 0x26),
    (0x4b, 0x28),
    (0x4c, 0x25),
    (0x4d, 0x2e),
    (0x4e, 0x2d),
    (0x4f, 0x1f),
    (0x50, 0x23),
    (0x51, 0x0c),
    (0x52, 0x0f),
    (0x53, 0x01),
    (0x54, 0x11),
    (0x55, 0x20),
    (0x56, 0x09),
    (0x57, 0x0d),
    (0x58, 0x07),
    (0x59, 0x10),
    (0x5a, 0x06), // Z
    (0x30, 0x1d), // 0
    (0x31, 0x12),
    (0x32, 0x13),
    (0x33, 0x14),
    (0x34, 0x15),
    (0x35, 0x17),
    (0x36, 0x16),
    (0x37, 0x1a),
    (0x38, 0x1c),
    (0x39, 0x19), // 9
    (0x70, 0x7a), // F1
    (0x71, 0x78),
    (0x72, 0x63),
    (0x73, 0x76),
    (0x74, 0x60),
    (0x75, 0x61),
    (0x76, 0x62),
    (0x77, 0x64),
    (0x78, 0x65),
    (0x79, 0x6d),
    (0x7a, 0x67),
    (0x7b, 0x6f),
    (0x7c, 0x69),
    (0x7d, 0x6b),
    (0x7e, 0x71),
    (0x7f, 0x6a),
    (0x80, 0x40),
    (0x81, 0x4f),
    (0x82, 0x50),
    (0x83, 0x5a), // F20
    (0x20, 0x31), // Space
    (0x21, 0x74), // PageUp
    (0x22, 0x79), // PageDown
    (0x23, 0x77), // End
    (0x24, 0x73), // Home
    (0x25, 0x7b), // Left
    (0x26, 0x7e), // Up
    (0x27, 0x7c), // Right
    (0x28, 0x7d), // Down
    (0x2d, 0x72), // Insert
    (0x2e, 0x75), // Delete
    (0xba, 0x29), // ;
    (0xbb, 0x18), // =
    (0xbc, 0x2b), // ,
    (0xbd, 0x1b), // -
    (0xbe, 0x2f), // .
    (0xbf, 0x2c), // /
    (0xc0, 0x32), // `
    (0xdb, 0x21), // [
    (0xdc, 0x2a), // \
    (0xdd, 0x1e), // ]
    (0xde, 0x27), // '
];

/// The Mac's key code for a Windows virtual-key code.
pub fn key_code(vk: u16) -> Option<u16> {
    CODES.iter().find(|(v, _)| *v == vk).map(|(_, code)| *code)
}

/// The key code and Carbon modifiers of a hotkey, None for a key a Mac
/// does not have.
pub fn carbon(hotkey: Hotkey) -> Option<(u32, u32)> {
    let modifiers = [
        (hotkey.ctrl, CONTROL),
        (hotkey.alt, OPTION),
        (hotkey.shift, SHIFT),
        (hotkey.win, COMMAND),
    ];
    let modifiers = modifiers.into_iter().filter(|(on, _)| *on).map(|(_, m)| m).sum();
    Some((u32::from(key_code(hotkey.vk)?), modifiers))
}

/// The key code and Carbon modifiers a shortcut of macOS takes from the
/// hotkeys, None for one that needs the Globe key, which no hotkey has.
pub fn symbolic(code: u32, modifiers: u32) -> Option<(u32, u32)> {
    let held = modifiers & MODIFIERS;
    let globe = modifiers & FN != 0
        && match CODES.iter().find(|(_, c)| u32::from(*c) == code) {
            // An arrow alone or with Option is never a shortcut of macOS,
            // F11 alone is.
            Some((0x25..=0x28, _)) => held & !OPTION == 0,
            Some((0x21..=0x24 | 0x2d | 0x2e | 0x70..=0x87, _)) => false,
            _ => true,
        };
    (!globe).then_some((code, held))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(text: &str) -> Option<(u32, u32)> {
        carbon(Hotkey::parse(text).unwrap())
    }

    #[test]
    fn hotkeys() {
        assert_eq!(code("Ctrl+Alt+Up"), Some((126, 0x1800)));
        assert_eq!(code("Cmd+Shift+M"), Some((46, 0x300)));
        assert_eq!(code("F9"), Some((101, 0)));
        assert_eq!(code("F20"), Some((90, 0)));
        assert_eq!(code("Ctrl+]"), Some((30, 0x1000)));
        assert_eq!(code("Alt+0"), Some((29, 0x800)));
    }

    /// As macOS 15 and 26 list them.
    #[test]
    fn shortcuts_of_the_system() {
        // Globe with an arrow, Alt+Left, A, Shift+A and Ctrl+F.
        let globe =
            [(0x7e, 0x20000), (0x7b, 0x20000), (0x7b, 0x20800), (0, 0x20000), (0, 0x20200), (3, 0x21000)];
        for (code, modifiers) in globe {
            assert_eq!(symbolic(code, modifiers), None);
        }
        assert_eq!(symbolic(0x7e, 0x21000), code("Ctrl+Up"));
        assert_eq!(symbolic(0x7b, 0x21200), code("Ctrl+Shift+Left"));
        assert_eq!(symbolic(0x67, 0x20000), code("F11"));
        assert_eq!(symbolic(0x76, 0x21000), code("Ctrl+F4"));
        assert_eq!(symbolic(0x31, 0x100), code("Cmd+Space"));
    }

    #[test]
    fn only_f21_to_f24_are_missing() {
        let all = (0x08..=0xfe).filter(|&vk| {
            let h = Hotkey { ctrl: true, alt: false, shift: false, win: false, vk };
            Hotkey::parse(&h.to_string()) == Some(h)
        });
        let missing: Vec<u16> = all.filter(|&vk| key_code(vk).is_none()).collect();
        assert_eq!(missing, [0x84, 0x85, 0x86, 0x87]);
    }

    #[test]
    fn no_code_twice() {
        for pick in [|c: &(u16, u16)| c.0, |c: &(u16, u16)| c.1] {
            let mut codes: Vec<u16> = CODES.iter().map(pick).collect();
            codes.sort_unstable();
            codes.dedup();
            assert_eq!(codes.len(), CODES.len());
        }
    }
}
