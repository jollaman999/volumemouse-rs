//! What the macOS program works out. Pure logic, tested on any OS.

use std::collections::VecDeque;

use crate::wheel::NOTCH;

/// How far a trackpad scrolls for one notch, in points.
const NOTCH_POINTS: f64 = 20.0;

/// A scroll of `delta` as wheel units, positive with the wheel turned or
/// the fingers moved away from the user. `precise` deltas, of a trackpad,
/// are in points. Others are of a wheel, whose size macOS speeds up:
/// `notches` has how far it turned. `inverted` with natural scrolling.
pub fn wheel_units(delta: f64, notches: f64, precise: bool, inverted: bool) -> i32 {
    let delta = if inverted { -delta } else { delta };
    let notches = if precise {
        delta / NOTCH_POINTS
    } else if delta == 0.0 {
        0.0
    } else {
        notches * delta.signum()
    };
    (notches * f64::from(NOTCH)).round() as i32
}

/// The most notches taken to be hidden in one event.
const HIDDEN: u32 = 8;

/// Finds the notches in wheel events. macOS puts several events into one
/// when they come fast, most of all as the wheel starts to turn: the delta is
/// that of all of them, the rest that of the first.
#[derive(Default)]
pub struct Merged {
    /// How many scroll events the system had seen at the last one here.
    seen: Option<u32>,
}

impl Merged {
    /// The notches of an event: `raw` as the wheel told them, or one where
    /// macOS does not tell, and one for each event put into it. `count` is
    /// how many the system has seen; to be called for every scroll event.
    pub fn notches(&mut self, count: u32, delta: f64, accelerated: f64, raw: f64) -> f64 {
        let seen = self.seen.replace(count).unwrap_or(count);
        let more = count.wrapping_sub(seen).saturating_sub(1);
        let raw = if raw == 0.0 { 1.0 } else { raw.abs() };
        // The slowest turn has a delta of 0.1 whatever its acceleration.
        if delta.abs() > accelerated.abs() + 0.11 {
            raw + f64::from(more.min(HIDDEN))
        } else {
            raw
        }
    }
}

/// The subtype of the system events that the volume keys come as.
pub const MEDIA_KEYS: i16 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    /// Volume up or down.
    Volume,
    Mute,
}

/// The volume key that the data of such an event says was pressed: the key
/// in the upper half, below it 10 for down and 11 for up.
pub fn volume_key(data: isize) -> Option<Key> {
    let (key, state) = (data >> 16 & 0xffff, data >> 8 & 0xff);
    match key {
        0 | 1 if state == 10 => Some(Key::Volume),
        7 if state == 10 => Some(Key::Mute),
        _ => None,
    }
}

/// How many times a hotkey repeats at most when macOS does not tell whether
/// its key is down: from 0 to 100 in steps of 2.
const REPEATS: u32 = 50;

/// Whether a hotkey held down goes on repeating, should its release never
/// be told.
pub struct Repeat {
    /// Whether the key and its modifiers were seen down when pressed. If
    /// not, macOS does not tell.
    seen: [bool; 2],
    left: u32,
}

impl Repeat {
    /// `down` says of the key and of its modifiers whether they are.
    pub fn new(down: [bool; 2]) -> Self {
        Self { seen: down, left: REPEATS }
    }

    pub fn goes_on(&mut self, down: [bool; 2]) -> bool {
        let up = self.seen.iter().zip(down).any(|(&seen, now)| seen && !now);
        if !self.seen[0] {
            if self.left == 0 {
                return false;
            }
            self.left -= 1;
        }
        !up
    }
}

/// Shift, Ctrl, Alt and the left Win key.
const MODIFIERS: [u16; 4] = [0x10, 0x11, 0x12, 0x5b];

/// The keys pressed for a hotkey, each with the modifiers it came with: they
/// may be up again by the time the window looks.
#[derive(Default)]
pub struct Typed {
    presses: VecDeque<(u16, [bool; 4])>,
    /// The press shown to the look under way.
    shown: Option<(u16, [bool; 4])>,
    /// The key that look asked for last.
    asked: Option<u16>,
}

impl Typed {
    pub fn press(&mut self, code: u16, modifiers: [bool; 4]) {
        self.presses.push_back((code, modifiers));
    }

    /// Whether `vk`, with the key code `code`, is down. A look asks for the
    /// keys in rising order and sees one press; the next look sees none, or
    /// a key pressed twice would seem held.
    pub fn is_down(&mut self, vk: u16, code: Option<u16>) -> bool {
        if self.asked.replace(vk).is_none_or(|last| vk <= last) {
            self.shown = match self.shown {
                Some(_) => None,
                None => self.presses.pop_front(),
            };
        }
        self.shown.is_some_and(|(pressed, modifiers)| {
            match MODIFIERS.iter().position(|&m| m == vk) {
                Some(at) => modifiers[at],
                None => code == Some(pressed),
            }
        })
    }
}

/// The hotkeys not taken as text such as "01000", as the running program
/// tells the settings window of them.
pub fn flags_text<const N: usize>(flags: [bool; N]) -> String {
    flags.map(|on| if on { '1' } else { '0' }).iter().collect()
}

/// Reads [`flags_text`]; None for any other text.
pub fn flags<const N: usize>(text: &str) -> Option<[bool; N]> {
    let flags = text.chars().map(|c| match c {
        '0' => Some(false),
        '1' => Some(true),
        _ => None,
    });
    flags.collect::<Option<Vec<bool>>>()?.try_into().ok()
}

/// The Windows LANGID that [`crate::text::for_langid`] takes for a
/// language tag such as "ko-KR".
pub fn langid(tag: &str) -> u16 {
    match tag.split(['-', '_']).next() {
        Some("ko") => 0x0412,
        Some("ja") => 0x0411,
        Some("zh") => 0x0804,
        _ => 0x0409,
    }
}

/// The launch agent that starts `exe` at login.
pub fn agent(id: &str, exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{id}</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{id}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheel::Accum;

    #[test]
    fn a_wheel_event_is_a_notch() {
        assert_eq!(wheel_units(0.1, 1.0, false, false), NOTCH);
        assert_eq!(wheel_units(-12.5, 1.0, false, false), -NOTCH);
        assert_eq!(wheel_units(3.0, 1.0, false, true), -NOTCH);
        assert_eq!(wheel_units(-18.6, 4.0, false, true), 4 * NOTCH);
        assert_eq!(wheel_units(0.0, 1.0, false, false), 0);
        assert_eq!(wheel_units(-0.0, 1.0, false, true), 0);
        // A trackpad's points stay points.
        assert_eq!(wheel_units(20.0, 4.0, true, false), NOTCH);
    }

    #[test]
    fn notches_macos_put_together_all_count() {
        let mut m = Merged::default();
        // Nothing is known of those before the start.
        assert_eq!(m.notches(640, 5.0, 0.0017, 1.0), 1.0);
        // As seen with a wheel turned faster and faster.
        assert_eq!(m.notches(641, -0.1, 0.0017, 1.0), 1.0);
        assert_eq!(m.notches(643, -6.92, 0.73, 1.0), 2.0);
        assert_eq!(m.notches(644, -7.37, 7.37, 1.0), 1.0);
        assert_eq!(m.notches(645, -12.5, 12.5, 18.0), 18.0);
        assert_eq!(m.notches(648, 19.7, -0.74, -1.0), 3.0);
        // Not told, as for events made by a program.
        assert_eq!(m.notches(648, 5.0, 0.0, 0.0), 1.0);
        // Seen by the system but never here, as behind the login window.
        assert_eq!(m.notches(700, 0.5, 0.5, 1.0), 1.0);
        assert_eq!(m.notches(900, 5.0, 0.5, 1.0), 9.0);
        // The count starts over.
        assert_eq!(m.notches(u32::MAX, 0.5, 0.5, 1.0), 1.0);
        assert_eq!(m.notches(1, 5.0, 0.5, 1.0), 2.0);
    }

    #[test]
    fn trackpad_points_add_up() {
        assert_eq!(wheel_units(20.0, 0.0, true, false), NOTCH);
        assert_eq!(wheel_units(-1.0, 0.0, true, true), 6);
        let mut a = Accum::default();
        let notches: i32 = (0..60).map(|_| a.feed(wheel_units(1.0, 0.0, true, false))).sum();
        assert_eq!(notches, 3);
    }

    #[test]
    fn volume_keys() {
        // Up, down and mute pressed, and up held.
        for (data, key) in [
            (0x0a00, Key::Volume),
            (0x1_0a00, Key::Volume),
            (0x7_0a00, Key::Mute),
            (0x0a01, Key::Volume),
        ] {
            assert_eq!(volume_key(data), Some(key), "{data:x}");
        }
        // Up and mute released, and play pressed.
        for data in [0x0b00, 0x7_0b00, 0x10_0a00] {
            assert_eq!(volume_key(data), None, "{data:x}");
        }
    }

    #[test]
    fn a_held_hotkey_repeats_until_a_key_is_up() {
        for up in [[false, true], [true, false], [false, false]] {
            let mut r = Repeat::new([true, true]);
            assert!((0..1000).all(|_| r.goes_on([true, true])));
            assert!(!r.goes_on(up), "{up:?}");
        }
        // Without modifiers macOS tells of.
        let mut r = Repeat::new([true, false]);
        assert!((0..1000).all(|_| r.goes_on([true, false])));
        assert!(!r.goes_on([false, false]));
    }

    #[test]
    fn a_hotkey_whose_key_is_not_told_of_stops_by_itself() {
        let mut r = Repeat::new([false, true]);
        assert_eq!((0..1000).take_while(|_| r.goes_on([false, true])).count(), 50);
        let mut r = Repeat::new([false, true]);
        assert!(r.goes_on([false, true]));
        assert!(!r.goes_on([false, false]));
    }

    /// The keys down at one look; key codes are the keys here.
    fn look(t: &mut Typed) -> Vec<u16> {
        (0x08..=0xfe).filter(|&vk| t.is_down(vk, Some(vk))).collect()
    }

    #[test]
    fn a_key_keeps_the_modifiers_it_was_pressed_with() {
        let mut t = Typed::default();
        assert_eq!(look(&mut t), []);
        t.press(0x55, [false, true, true, false]);
        t.press(0x55, [true, false, false, true]);
        assert_eq!(look(&mut t), [0x11, 0x12, 0x55]);
        assert_eq!(look(&mut t), []);
        assert_eq!(look(&mut t), [0x10, 0x55, 0x5b]);
        assert_eq!(look(&mut t), []);
        assert_eq!(look(&mut t), []);
    }

    #[test]
    fn flags_read_back() {
        let some = [false, true, false, false, true];
        assert_eq!(flags_text(some), "01001");
        assert_eq!(flags("01001"), Some(some));
        for text in ["", "0100", "010010", "01002"] {
            assert_eq!(flags::<5>(text), None, "{text}");
        }
    }

    #[test]
    fn languages() {
        let exit = |tag| crate::text::for_langid(langid(tag)).exit;
        assert_eq!(exit("ko-KR"), "끝내기");
        assert_eq!(exit("ja"), "終了");
        assert_eq!(exit("zh-Hant-TW"), "退出");
        assert_eq!(exit("en-KR"), "Exit");
        assert_eq!(exit("kok-IN"), "Exit");
    }

    #[test]
    fn agent_names_the_program() {
        let plist = agent("a.b", "/Applications/A & B.app/Contents/MacOS/a");
        assert!(plist.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/a</string>"));
        assert_eq!(plist.matches("<string>a.b</string>").count(), 2);
    }
}
