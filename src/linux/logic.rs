//! What the Linux program works out. Pure logic, tested on any OS.

use std::time::Duration;

use crate::ui::keys::Slot;
use crate::wheel::NOTCH;

/// Whether XDG_CURRENT_DESKTOP names GNOME with its own shell.
pub fn is_gnome_shell(desktop: &str) -> bool {
    let has = |name: &str| desktop.split(':').any(|d| d.eq_ignore_ascii_case(name));
    has("GNOME") && !["Budgie", "GNOME-Flashback", "Unity"].into_iter().any(has)
}

/// Whether the desktop's shell draws the panels into a window over the whole
/// screen, instead of having one for each.
pub fn draws_panels(desktop: &str) -> bool {
    let cinnamon = |d: &str| ["X-Cinnamon", "Cinnamon"].iter().any(|c| d.eq_ignore_ascii_case(c));
    desktop.split(':').any(cinnamon)
}

/// Whether the session is a Wayland one, where DISPLAY is Xwayland's.
pub fn is_wayland(session: Option<&str>, wayland_display: Option<&str>) -> bool {
    session != Some("x11") && wayland_display.is_some_and(|d| !d.is_empty())
}

/// The percent after `notches` steps of `step` from `now`. Up ends at 100,
/// and a volume above that, as Linux can have, is not raised.
pub fn stepped(now: u32, notches: i32, step: u32) -> u32 {
    let to = i64::from(now) + i64::from(notches) * i64::from(step);
    to.clamp(0, i64::from(now.max(100))) as u32
}

/// What a desktop's panel counts the scroll of a tray icon in, which the
/// protocol leaves open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollUnit {
    /// Wheel units, up above 0. A touchpad sends small ones.
    Wheel,
    /// Notches, down above 0: waybar and swaybar.
    Notch,
    Unknown,
}

/// Whether XDG_CURRENT_DESKTOP names one of `names`.
fn is_one(desktop: &str, names: &[&str]) -> bool {
    desktop.split(':').any(|d| names.iter().any(|n| d.eq_ignore_ascii_case(n)))
}

/// Whether the left button opens the menu of a tray icon that says it has
/// nothing but one. In these it does nothing then.
pub fn left_opens_menu(desktop: &str) -> bool {
    !is_one(desktop, &["X-Cinnamon", "Cinnamon", "MATE"])
}

impl ScrollUnit {
    /// The unit by XDG_CURRENT_DESKTOP.
    pub fn of(desktop: &str) -> Self {
        let has = |names: &[&str]| is_one(desktop, names);
        if has(&["KDE", "LXQt"]) {
            Self::Wheel
        } else if has(&["sway", "Hyprland", "river", "niri", "labwc", "Wayfire", "wlroots"]) {
            Self::Notch
        } else {
            Self::Unknown
        }
    }

    /// `delta` as wheel units, up above 0. In doubt it is the smaller move.
    pub fn units(self, delta: i32) -> i32 {
        let notch = -delta.signum() * NOTCH;
        match self {
            Self::Wheel => delta,
            // Another panel than the desktop's usual one, with a wheel.
            _ if delta % NOTCH == 0 => delta,
            Self::Notch => notch,
            Self::Unknown if matches!(delta, -1 | 1) => notch,
            Self::Unknown => delta,
        }
    }
}

/// Handling an event for this long kept the others waiting.
const STALL: Duration = Duration::from_millis(250);

/// Which waiting events came while the program was busy. A wheel turned
/// then, without anything to see, is not to change the volume all at once
/// afterwards.
#[derive(Default)]
pub struct Backlog {
    old: usize,
}

impl Backlog {
    /// Handling an event took `took`, and `waiting` are there now.
    pub fn handled(&mut self, took: Duration, waiting: usize) {
        if took >= STALL {
            self.old = waiting;
        }
    }

    /// Whether the event taken next is such a one.
    pub fn next_is_old(&mut self) -> bool {
        let old = self.old > 0;
        self.old = self.old.saturating_sub(1);
        old
    }
}

/// The values of a settings file by name, one "name=value" a line.
pub fn entries(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.trim(), value.trim()))
}

/// The argument of a program that takes the place of the one before it, in
/// the same process. The children it has from that one follow.
pub const REPLACE: &str = "--replace";

/// These children, None for a program that takes no place.
pub fn replaces(args: impl IntoIterator<Item = String>) -> Option<Vec<i32>> {
    let mut args = args.into_iter().skip_while(|arg| arg != REPLACE);
    args.next()?;
    // Zero and less mean more than one process.
    Some(args.filter_map(|arg| arg.parse().ok()).filter(|pid| *pid > 0).collect())
}

/// Such a file with the value of `name` being `value`.
pub fn with_entry(file: &str, name: &str, value: &str) -> String {
    let others = entries(file).filter(|(n, _)| *n != name);
    others.chain([(name, value)]).map(|(n, v)| format!("{n}={v}\n")).collect()
}

/// `path` as an argument in the Exec line of a .desktop file.
pub fn exec_argument(path: &str) -> String {
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            // The line's own escaping doubles the backslash of the quoting.
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// The file that starts `exe` at login.
pub fn autostart(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=volumemouse-rs\nIcon=volumemouse-rs\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_argument(exe)
    )
}

/// Whether such a file starts `exe` and is not turned off.
pub fn autostarts(file: &str, exe: &str) -> bool {
    let get = |name: &str| entries(file).find(|(n, _)| *n == name).map(|(_, v)| v);
    get("Exec") == Some(&exec_argument(exe))
        && get("Hidden") != Some("true")
        && get("X-GNOME-Autostart-enabled") != Some("false")
}

const HOTKEYS: usize = Slot::ALL.len();

/// The hotkeys as the running program tells the settings window of them,
/// each by place in [`Slot::ALL`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyState {
    /// Whether the desktop has hotkeys for programs.
    pub works: bool,
    /// Those something else has.
    pub taken: [bool; HOTKEYS],
    /// Whether something else has the wheel with the keys set for it.
    pub wheel_taken: bool,
    /// The keys as the desktop has them, where it lets the user change them.
    pub there: [Option<String>; HOTKEYS],
}

impl Default for HotkeyState {
    fn default() -> Self {
        Self { works: true, taken: Default::default(), wheel_taken: false, there: Default::default() }
    }
}

impl HotkeyState {
    /// One line: whether they work, those taken, whether the wheel is and the
    /// keys, between tabs.
    pub fn print(&self) -> String {
        let bit = |on: bool| if on { '1' } else { '0' };
        let taken: String = self.taken.map(bit).iter().collect();
        let mut line = format!("{}\t{taken}\t{}", bit(self.works), bit(self.wheel_taken));
        for keys in &self.there {
            let keys = keys.as_deref().unwrap_or_default();
            line.push('\t');
            line.extend(keys.chars().map(|c| if c.is_control() { ' ' } else { c }));
        }
        line
    }

    /// Reads [`HotkeyState::print`]; None for any other text.
    pub fn parse(line: &str) -> Option<Self> {
        let bit = |c| match c {
            '0' => Some(false),
            '1' => Some(true),
            _ => None,
        };
        let mut parts = line.split('\t');
        let works = parts.next()?.parse().ok().and_then(bit)?;
        let taken = parts.next()?.chars().map(bit).collect::<Option<Vec<bool>>>()?;
        let wheel_taken = parts.next()?.parse().ok().and_then(bit)?;
        let there: Vec<_> = parts.map(|p| Some(p.to_string()).filter(|p| !p.is_empty())).collect();
        Some(Self { works, taken: taken.try_into().ok()?, wheel_taken, there: there.try_into().ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops() {
        for gnome in ["GNOME", "ubuntu:GNOME", "GNOME-Classic:GNOME", "pop:GNOME"] {
            assert!(is_gnome_shell(gnome), "{gnome}");
        }
        for other in ["", "XFCE", "KDE", "X-Cinnamon", "MATE", "sway", "Budgie:GNOME", "GNOME-Flashback:GNOME"] {
            assert!(!is_gnome_shell(other), "{other}");
        }
        assert!(draws_panels("X-Cinnamon") && draws_panels("Cinnamon"));
        assert!(!draws_panels("") && !draws_panels("XFCE") && !draws_panels("MATE"));
        assert!(is_wayland(Some("wayland"), Some("wayland-0")));
        assert!(is_wayland(None, Some("wayland-1")));
        assert!(is_wayland(Some("tty"), Some("wayland-1")));
        assert!(!is_wayland(Some("x11"), Some("wayland-0")));
        assert!(!is_wayland(Some("wayland"), None));
        assert!(!is_wayland(None, Some("")));
    }

    #[test]
    fn steps() {
        assert_eq!(stepped(50, 1, 2), 52);
        assert_eq!(stepped(50, -3, 5), 35);
        assert_eq!(stepped(99, 1, 2), 100);
        assert_eq!(stepped(1, -1, 2), 0);
        // Set above 100 elsewhere.
        assert_eq!(stepped(130, 1, 2), 130);
        assert_eq!(stepped(130, -1, 2), 128);
        assert_eq!(stepped(101, -1, 2), 99);
    }

    #[test]
    fn left_button() {
        for desktop in ["KDE", "XFCE", "sway", "", "ubuntu:GNOME"] {
            assert!(left_opens_menu(desktop), "{desktop}");
        }
        for desktop in ["X-Cinnamon", "MATE"] {
            assert!(!left_opens_menu(desktop), "{desktop}");
        }
    }

    #[test]
    fn scrolls() {
        use ScrollUnit::{Notch, Unknown, Wheel};
        for (desktop, unit) in [
            ("KDE", Wheel),
            ("LXQt", Wheel),
            ("sway", Notch),
            ("labwc:wlroots", Notch),
            ("X-Cinnamon", Unknown),
            ("", Unknown),
        ] {
            assert_eq!(ScrollUnit::of(desktop), unit, "{desktop}");
        }
        for unit in [Wheel, Notch, Unknown] {
            for delta in [0, 120, -120, -240] {
                assert_eq!(unit.units(delta), delta, "{unit:?}");
            }
        }
        // A touchpad's small moves are no notches.
        for delta in [1, -3, 15] {
            assert_eq!(Wheel.units(delta), delta);
        }
        assert_eq!([-1, 1, 3, -15].map(|d| Notch.units(d)), [120, -120, -120, 120]);
        assert_eq!([-1, 1, 3, -15].map(|d| Unknown.units(d)), [120, -120, 3, -15]);
    }

    #[test]
    fn events_from_a_stall_are_old() {
        let mut backlog = Backlog::default();
        backlog.handled(Duration::from_millis(20), 5);
        assert!(!backlog.next_is_old());
        backlog.handled(Duration::from_millis(500), 2);
        assert!(backlog.next_is_old());
        // Quick again, which makes the last one no newer.
        backlog.handled(Duration::from_millis(1), 4);
        assert!(backlog.next_is_old());
        assert!(!backlog.next_is_old());
    }

    #[test]
    fn settings_file() {
        let read: Vec<_> = entries("Step=5\n\n# HotUp\nHotUp = Ctrl+=\nHotDown=\n").collect();
        assert_eq!(read, [("Step", "5"), ("HotUp", "Ctrl+="), ("HotDown", "")]);
    }

    #[test]
    fn a_program_that_replaces_one() {
        let replaces = |args: &str| replaces(args.split(' ').map(str::to_string));
        assert_eq!(replaces("volumemouse-rs"), None);
        assert_eq!(replaces("volumemouse-rs 12"), None);
        assert_eq!(replaces("volumemouse-rs --replace"), Some(vec![]));
        assert_eq!(replaces("volumemouse-rs --replace 12 345"), Some(vec![12, 345]));
        assert_eq!(replaces("volumemouse-rs --replace -1 0 x 4294967295 7"), Some(vec![7]));
    }

    #[test]
    fn an_entry_is_put_in() {
        assert_eq!(with_entry("", "A", "1"), "A=1\n");
        assert_eq!(with_entry("A=1\nB=2\n", "A", "3"), "B=2\nA=3\n");
        assert_eq!(with_entry("A=1\nA=2\n", "B", "3"), "A=1\nA=2\nB=3\n");
    }

    #[test]
    fn autostart_file() {
        let exe = "/opt/a b/$x%1/volumemouse-rs";
        let file = autostart(exe);
        assert!(file.contains("\nExec=\"/opt/a b/\\\\$x%%1/volumemouse-rs\"\n"), "{file}");
        assert!(autostarts(&file, exe));
        assert!(!autostarts(&file, "/usr/bin/volumemouse-rs"));
        assert!(!autostarts(&format!("{file}Hidden=true\n"), exe));
        assert!(!autostarts(&file.replace("enabled=true", "enabled=false"), exe));
        assert!(!autostarts("", exe));
    }

    #[test]
    fn hotkeys_read_back() {
        let there = [None, Some("Ctrl+Alt+Up".to_string()), None, None, Some("Meta+O".to_string())];
        let some = HotkeyState { works: true, taken: [false, true, false, false, true], wheel_taken: true, there };
        assert_eq!(some.print(), "1\t01001\t1\t\tCtrl+Alt+Up\t\t\tMeta+O");
        for state in [some, HotkeyState::default(), HotkeyState { works: false, ..HotkeyState::default() }] {
            assert_eq!(HotkeyState::parse(&state.print()), Some(state));
        }
        for text in [
            "", "1", "1\t01001", "1\t01001\t0", "1\t0100\t0\t\t\t\t\t", "2\t00000\t0\t\t\t\t\t",
            "1\t00000\t2\t\t\t\t\t", "1\t00000\t0\t\t\t\t\t\t",
        ] {
            assert_eq!(HotkeyState::parse(text), None, "{text:?}");
        }
    }
}
