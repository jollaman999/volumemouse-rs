//! What the Linux program works out. Pure logic, tested on any OS.

use crate::ui::keys::Slot;
use crate::wheel::NOTCH;

/// The locale of the messages, from the environment as gettext reads it.
pub fn locale(var: impl Fn(&str) -> Option<String>) -> String {
    let set = |name: &str| var(name).filter(|v| !v.is_empty());
    let locale = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).unwrap_or_default();
    if matches!(locale.as_str(), "" | "C" | "POSIX") {
        return locale;
    }
    // LANGUAGE lists languages, best first.
    let first = set("LANGUAGE").and_then(|l| l.split(':').next().map(str::to_string));
    first.filter(|l| !l.is_empty()).unwrap_or(locale)
}

/// The Windows LANGID that [`crate::text::for_langid`] takes for a locale
/// such as "ko_KR.UTF-8".
pub fn langid(locale: &str) -> u16 {
    match locale.split(['_', '-', '.', '@']).next() {
        Some("ko") => 0x0412,
        Some("ja") => 0x0411,
        Some("zh") => 0x0804,
        _ => 0x0409,
    }
}

/// Whether XDG_CURRENT_DESKTOP names GNOME with its own shell.
pub fn is_gnome_shell(desktop: &str) -> bool {
    let has = |name: &str| desktop.split(':').any(|d| d.eq_ignore_ascii_case(name));
    has("GNOME") && !["Budgie", "GNOME-Flashback", "Unity"].into_iter().any(has)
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

/// The scroll of a tray icon as wheel units, up above 0. Qt's panels send
/// wheel units; others a small number for a notch, down above 0.
pub fn scroll_units(delta: i32) -> i32 {
    /// Below a touchpad's smallest movement in wheel units.
    const SMALL: i32 = 10;
    if delta.abs() <= SMALL { -delta.signum() * NOTCH } else { delta }
}

/// The values of a settings file by name, one "name=value" a line.
pub fn entries(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.trim(), value.trim()))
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
    /// The keys as the desktop has them, where it lets the user change them.
    pub there: [Option<String>; HOTKEYS],
}

impl Default for HotkeyState {
    fn default() -> Self {
        Self { works: true, taken: Default::default(), there: Default::default() }
    }
}

impl HotkeyState {
    /// One line: whether they work, those taken and the keys, between tabs.
    pub fn print(&self) -> String {
        let bit = |on: bool| if on { '1' } else { '0' };
        let taken: String = self.taken.map(bit).iter().collect();
        let mut line = format!("{}\t{taken}", bit(self.works));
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
        let there: Vec<_> = parts.map(|p| Some(p.to_string()).filter(|p| !p.is_empty())).collect();
        Some(Self { works, taken: taken.try_into().ok()?, there: there.try_into().ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locale_of(vars: &[(&str, &str)]) -> String {
        locale(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()))
    }

    #[test]
    fn languages() {
        assert_eq!(locale_of(&[]), "");
        assert_eq!(locale_of(&[("LANG", "ko_KR.UTF-8")]), "ko_KR.UTF-8");
        assert_eq!(locale_of(&[("LANG", "ko_KR.UTF-8"), ("LC_ALL", "C")]), "C");
        assert_eq!(locale_of(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "ja_JP.UTF-8")]), "ja_JP.UTF-8");
        assert_eq!(locale_of(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "zh_CN:en")]), "zh_CN");
        assert_eq!(locale_of(&[("LANG", "C"), ("LANGUAGE", "ko")]), "C");
        let exit = |locale| crate::text::for_langid(langid(locale)).exit;
        assert_eq!(exit("ko_KR.UTF-8"), "끝내기");
        assert_eq!(exit("ja"), "終了");
        assert_eq!(exit("zh_TW.UTF-8"), "退出");
        assert_eq!(exit("en_US.UTF-8"), "Exit");
        assert_eq!(exit("kok_IN"), "Exit");
        assert_eq!(exit("C.UTF-8"), "Exit");
    }

    #[test]
    fn desktops() {
        for gnome in ["GNOME", "ubuntu:GNOME", "GNOME-Classic:GNOME", "pop:GNOME"] {
            assert!(is_gnome_shell(gnome), "{gnome}");
        }
        for other in ["", "XFCE", "KDE", "X-Cinnamon", "MATE", "sway", "Budgie:GNOME", "GNOME-Flashback:GNOME"] {
            assert!(!is_gnome_shell(other), "{other}");
        }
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
    fn scrolls() {
        for (delta, units) in [(120, 120), (-120, -120), (-1, 120), (1, -120), (3, -120), (0, 0), (15, 15), (-240, -240)] {
            assert_eq!(scroll_units(delta), units);
        }
    }

    #[test]
    fn settings_file() {
        let read: Vec<_> = entries("Step=5\n\n# HotUp\nHotUp = Ctrl+=\nHotDown=\n").collect();
        assert_eq!(read, [("Step", "5"), ("HotUp", "Ctrl+="), ("HotDown", "")]);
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
        let some = HotkeyState { works: true, taken: [false, true, false, false, true], there };
        assert_eq!(some.print(), "1\t01001\t\tCtrl+Alt+Up\t\t\tMeta+O");
        for state in [some, HotkeyState::default(), HotkeyState { works: false, ..HotkeyState::default() }] {
            assert_eq!(HotkeyState::parse(&state.print()), Some(state));
        }
        for text in ["", "1", "1\t01001", "1\t0100\t\t\t\t\t", "2\t00000\t\t\t\t\t", "1\t00000\t\t\t\t\t\t"] {
            assert_eq!(HotkeyState::parse(text), None, "{text:?}");
        }
    }
}
