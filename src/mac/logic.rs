//! What the macOS program works out. Pure logic, tested on any OS.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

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
/// How long after the last turn of the wheel, in seconds, an event may still
/// have others put into it. After more, the system may have seen scrolls that
/// never came here, as behind the login window.
const TURNING: f64 = 0.3;
/// How long after that turn an event may still be one counted ahead, in seconds.
const QUEUED: f64 = 2.0;

/// A scroll event as macOS tells of it.
pub struct Scroll {
    /// How many scroll events the system has seen by now. Those still to come
    /// here are among them.
    pub count: u32,
    /// When it happened, in seconds.
    pub at: f64,
    pub delta: f64,
    /// Of a trackpad.
    pub precise: bool,
    /// The delta of the first event put into this one.
    pub accelerated: f64,
    /// How far the wheel turned in that one, 0 where macOS does not tell.
    pub raw: f64,
}

/// Finds the notches in wheel events. macOS puts several events into one
/// when they come fast, most of all as the wheel starts to turn. Counts too
/// few rather than too many where it cannot be sure.
#[derive(Default)]
pub struct Merged {
    /// The system's count at the last event here, and when that happened.
    last: Option<(u32, f64)>,
    /// Events the system has seen since and that are not counted yet: still
    /// to come here, or put into the next one.
    owed: u32,
    /// Events counted as put into another one. They may only have been
    /// waiting, and then still come.
    ahead: u32,
    /// When something else than the wheel last scrolled.
    other: Option<f64>,
}

impl Merged {
    /// The notches of an event: as the wheel told them, or one, and one for
    /// each event put into it. To be called for every scroll event.
    pub fn notches(&mut self, s: &Scroll) -> f64 {
        let (count, at) = self.last.replace((s.count, s.at)).unwrap_or((s.count, f64::MIN));
        // It never goes back but to start over.
        let new = Some(s.count.wrapping_sub(count)).filter(|&n| n <= u32::MAX / 2).unwrap_or(1);
        if s.precise || s.delta == 0.0 {
            // Those of a trackpad and sideways ones say nothing of the wheel.
            self.owed = 0;
            self.other = Some(s.at);
            return 0.0;
        }
        let since = s.at - at;
        self.owed = if since > TURNING { new.min(1) } else { self.owed.saturating_add(new) };
        if since > QUEUED {
            self.ahead = 0;
        }
        let raw = if s.raw == 0.0 { 1.0 } else { s.raw.abs() };
        if self.owed == 0 && self.ahead > 0 {
            self.ahead -= 1;
            return (raw - 1.0).max(0.0);
        }
        self.owed = self.owed.saturating_sub(1);
        // The slowest turn has a delta of 0.1 whatever its acceleration.
        if s.delta.abs() <= s.accelerated.abs() + 0.11 {
            return raw;
        }
        let owed = std::mem::take(&mut self.owed);
        if self.other.is_some_and(|other| s.at - other <= TURNING) {
            return raw;
        }
        let hidden = owed.min(HIDDEN);
        self.ahead = self.ahead.saturating_add(hidden);
        raw + f64::from(hidden)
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

/// The new version as the menu offers it.
#[derive(Clone, Debug, PartialEq)]
pub enum Update<R> {
    None,
    Ready(R),
    Installing(R),
}

impl<R: Clone> Update<R> {
    pub fn found(&mut self, release: R) {
        *self = match self {
            Self::Installing(_) => Self::Installing(release),
            _ => Self::Ready(release),
        };
    }

    /// The version to install now, None while that goes on already.
    pub fn begin(&mut self) -> Option<R> {
        let Self::Ready(release) = self else {
            return None;
        };
        let release = release.clone();
        *self = Self::Installing(release.clone());
        Some(release)
    }

    /// Offers it again.
    pub fn failed(&mut self) {
        if let Self::Installing(release) = self {
            *self = Self::Ready(release.clone());
        }
    }
}

/// Tries `done` until it is true, at least once and for as long as `limit`.
/// Whether it came true.
pub fn within(limit: Duration, pause: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(pause);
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

    /// The notches of events of a wheel, each with the system's count, when
    /// it came and whether others were put into it.
    fn notches(m: &mut Merged, events: &[(u32, f64, bool)]) -> Vec<f64> {
        let scroll = |&(count, at, merged)| Scroll {
            count,
            at,
            delta: if merged { -6.9 } else { -0.7 },
            precise: false,
            accelerated: 0.7,
            raw: 1.0,
        };
        events.iter().map(|e| m.notches(&scroll(e))).collect()
    }

    #[test]
    fn notches_macos_put_together_all_count() {
        let mut m = Merged::default();
        // As seen with a wheel turned faster and faster.
        let events = [(641, 0.0, false), (643, 0.04, true), (644, 0.05, false), (647, 0.06, true)];
        assert_eq!(notches(&mut m, &events), [1.0, 2.0, 1.0, 3.0]);
        let of = |count, delta, accelerated, raw| Scroll {
            count,
            at: 0.07,
            delta,
            precise: false,
            accelerated,
            raw,
        };
        assert_eq!(m.notches(&of(648, -12.5, 12.5, 18.0)), 18.0);
        assert_eq!(m.notches(&of(650, 19.7, -0.74, -2.0)), 3.0);
        // The slowest turn is no sign of others.
        assert_eq!(m.notches(&of(652, 0.1, 0.0017, 0.0)), 1.0);
    }

    #[test]
    fn events_still_waiting_count_once() {
        // Two put into one with three more waiting behind it.
        let mut m = Merged::default();
        let events = [
            (10, 0.0, false),
            (15, 0.04, true),
            (15, 0.05, false),
            (15, 0.06, false),
            (15, 0.07, false),
        ];
        assert_eq!(notches(&mut m, &events), [1.0, 5.0, 0.0, 0.0, 0.0]);
        // Seen by the system while those waited.
        let mut m = Merged::default();
        let events = [
            (10, 0.0, false),
            (13, 0.04, true),
            (14, 0.05, false),
            (14, 0.06, false),
            (15, 0.07, false),
        ];
        assert_eq!(notches(&mut m, &events).iter().sum::<f64>(), 6.0);
        // Waiting behind one alone, the next holding two.
        let mut m = Merged::default();
        let events = [(10, 0.0, false), (14, 0.04, false), (14, 0.05, true), (14, 0.06, false)];
        assert_eq!(notches(&mut m, &events).iter().sum::<f64>(), 5.0);
        // None waits: later turns count as ever.
        assert_eq!(notches(&mut m, &[(15, 0.2, false), (16, 0.5, false)]), [1.0, 1.0]);
    }

    #[test]
    fn never_more_notches_than_events_the_system_saw() {
        // Every way to put six events into some, handled as late as can be.
        for cuts in 0..32u32 {
            for late in 0..6 {
                let mut m = Merged::default();
                let mut events = vec![(100, 0.0, false)];
                let mut size = 0;
                for i in 0..6 {
                    size += 1;
                    if i == 5 || cuts >> i & 1 == 1 {
                        let count = 100 + (i + 1 + late).min(6);
                        events.push((count, 0.01 * f64::from(i + 1), size > 1));
                        size = 0;
                    }
                }
                let counted = notches(&mut m, &events).iter().sum::<f64>();
                assert!(counted <= 7.0, "{events:?}: {counted}");
                if late == 0 {
                    assert_eq!(counted, 7.0, "{events:?}");
                }
            }
        }
    }

    #[test]
    fn scrolls_that_never_came_here_do_not_count() {
        let mut m = Merged::default();
        // Nothing is known of those before the start.
        assert_eq!(notches(&mut m, &[(640, 0.0, true)]), [1.0]);
        // Behind the login window.
        assert_eq!(notches(&mut m, &[(700, 60.0, true), (702, 60.04, true)]), [1.0, 2.0]);
        assert_eq!(notches(&mut m, &[(710, 61.0, false), (711, 61.02, true)]), [1.0, 1.0]);
        // The count starts over.
        assert_eq!(notches(&mut m, &[(3, 61.04, true)]), [1.0]);
    }

    #[test]
    fn a_trackpad_adds_no_notches_to_the_wheel() {
        let mut m = Merged::default();
        assert_eq!(notches(&mut m, &[(10, 0.0, false)]), [1.0]);
        // Its events are put together too, and go on by themselves.
        for (count, at) in [(20, 0.02), (30, 0.04)] {
            let s = Scroll { count, at, delta: 3.0, precise: true, accelerated: 0.0, raw: 0.0 };
            assert_eq!(m.notches(&s), 0.0);
        }
        assert_eq!(notches(&mut m, &[(31, 0.05, true), (38, 0.06, true)]), [1.0, 1.0]);
        // Some time after its last one the wheel is alone again.
        assert_eq!(notches(&mut m, &[(39, 0.3, false), (41, 0.35, true)]), [1.0, 2.0]);
    }

    #[test]
    fn events_the_system_does_not_count_are_notches() {
        let mut m = Merged::default();
        let events = [(10, 0.0, false), (10, 0.1, true), (10, 0.2, false)];
        assert_eq!(notches(&mut m, &events), [1.0, 1.0, 1.0]);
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
        assert!(look(&mut t).is_empty());
        t.press(0x55, [false, true, true, false]);
        t.press(0x55, [true, false, false, true]);
        assert_eq!(look(&mut t), [0x11, 0x12, 0x55]);
        assert!(look(&mut t).is_empty());
        assert_eq!(look(&mut t), [0x10, 0x55, 0x5b]);
        assert!(look(&mut t).is_empty());
        assert!(look(&mut t).is_empty());
    }

    #[test]
    fn an_update_is_installed_once_at_a_time() {
        let mut u = Update::None;
        assert_eq!(u.begin(), None);
        u.found("0.3.1");
        u.found("0.3.2");
        assert_eq!(u.begin(), Some("0.3.2"));
        assert_eq!(u.begin(), None);
        u.found("0.3.3");
        assert_eq!(u, Update::Installing("0.3.3"));
        u.failed();
        assert_eq!(u.begin(), Some("0.3.3"));
    }

    #[test]
    fn waits_only_as_long_as_told() {
        let mut tries = 0;
        let mut third = || {
            tries += 1;
            tries == 3
        };
        assert!(!within(Duration::ZERO, Duration::ZERO, &mut third));
        assert!(within(Duration::from_secs(60), Duration::ZERO, &mut third));
        assert_eq!(tries, 3);
        assert!(!within(Duration::from_millis(5), Duration::from_millis(1), || false));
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
    fn agent_names_the_program() {
        let plist = agent("a.b", "/Applications/A & B.app/Contents/MacOS/a");
        assert!(plist.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/a</string>"));
        assert_eq!(plist.matches("<string>a.b</string>").count(), 2);
    }
}
