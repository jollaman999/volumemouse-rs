//! The settings, the same on every OS, and how they turn into named values
//! a store can keep. Pure logic, tested on any OS.

use std::ops::RangeInclusive;

use crate::hotkey::Hotkey;
use crate::lang::Lang;

/// The steps the menu offers, in percent.
pub const STEPS: [u32; 4] = [1, 2, 5, 10];

pub const STEP_RANGE: RangeInclusive<u32> = 1..=20;
pub const MAX_VOLUME_RANGE: RangeInclusive<u32> = 10..=100;
pub const OSD_SIZE_RANGE: RangeInclusive<u32> = 75..=200;
pub const OSD_MS_RANGE: RangeInclusive<u32> = 500..=5000;
/// The choices of hours between two looks for a new version.
pub const UPDATE_HOURS: [u32; 5] = [1, 6, 12, 24, 168];
const COLOR_RANGE: RangeInclusive<u32> = 0..=0xff_ffff;

/// What the OSD draws. The numbers are the stored ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdStyle {
    Off = 0,
    Horizontal = 1,
    Vertical = 2,
    Number = 3,
}

impl OsdStyle {
    pub const ALL: [Self; 4] = [Self::Off, Self::Horizontal, Self::Vertical, Self::Number];
}

/// Where the OSD shows. The numbers are the stored ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdPlace {
    /// Next to the taskbar, near the cursor.
    Taskbar = 0,
    Bottom = 1,
    Top = 2,
    Center = 3,
}

impl OsdPlace {
    pub const ALL: [Self; 4] = [Self::Taskbar, Self::Bottom, Self::Top, Self::Center];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Percent per wheel notch.
    pub step: u32,
    /// Whether raising the volume leaves the user's mute on.
    pub keep_mute: bool,
    /// The highest percent this program raises the volume to.
    pub max_volume: u32,
    pub osd_style: OsdStyle,
    /// The style when last not off, for the menu to bring back. Set with
    /// `osd_style` by [`Settings::set_osd_style`].
    pub osd_last: OsdStyle,
    pub osd_place: OsdPlace,
    /// Percent of the normal size.
    pub osd_size: u32,
    /// How long the OSD stays, in milliseconds.
    pub osd_ms: u32,
    /// The bar's color, 0xRRGGBB.
    pub osd_color: u32,
    pub hot_up: Option<Hotkey>,
    pub hot_down: Option<Hotkey>,
    pub hot_mute: Option<Hotkey>,
    pub hot_mic_mute: Option<Hotkey>,
    pub hot_output: Option<Hotkey>,
    /// None for the language of the OS.
    pub language: Option<Lang>,
    /// Whether to look for new versions without being asked.
    pub update_check: bool,
    /// One of [`UPDATE_HOURS`].
    pub update_hours: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            step: 2,
            keep_mute: true,
            max_volume: 100,
            osd_style: OsdStyle::Horizontal,
            osd_last: OsdStyle::Horizontal,
            osd_place: OsdPlace::Taskbar,
            osd_size: 100,
            osd_ms: 1200,
            osd_color: 0x0078d4,
            hot_up: None,
            hot_down: None,
            hot_mute: None,
            hot_mic_mute: None,
            hot_output: None,
            language: None,
            update_check: true,
            update_hours: 6,
        }
    }
}

/// A value as a store keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Number(u32),
    Text(String),
}

impl Settings {
    /// Builds the settings from a store's values by name. One that is
    /// missing or out of range gets its default.
    pub fn read(
        number: impl Fn(&str) -> Option<u32>,
        text: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let default = Self::default();
        let within = |name: &str, range: RangeInclusive<u32>, default: u32| {
            number(name).filter(|v| range.contains(v)).unwrap_or(default)
        };
        let hotkey = |name: &str| text(name).and_then(|t| Hotkey::parse(&t));
        let osd_style = match number("OsdStyle") {
            Some(v) => OsdStyle::ALL.get(v as usize).copied().unwrap_or(default.osd_style),
            // Up to 0.2.0 there was only Osd, on or off.
            None if number("Osd") == Some(0) => OsdStyle::Off,
            None => default.osd_style,
        };
        let osd_last = if osd_style == OsdStyle::Off {
            number("OsdLast")
                .and_then(|v| OsdStyle::ALL.get(v as usize).copied())
                .filter(|&style| style != OsdStyle::Off)
                .unwrap_or(default.osd_last)
        } else {
            osd_style
        };
        Self {
            step: within("Step", STEP_RANGE, default.step),
            keep_mute: within("KeepMute", 0..=1, u32::from(default.keep_mute)) != 0,
            max_volume: within("MaxVolume", MAX_VOLUME_RANGE, default.max_volume),
            osd_style,
            osd_last,
            osd_place: number("OsdPlace")
                .and_then(|v| OsdPlace::ALL.get(v as usize).copied())
                .unwrap_or(default.osd_place),
            osd_size: within("OsdSize", OSD_SIZE_RANGE, default.osd_size),
            osd_ms: within("OsdMs", OSD_MS_RANGE, default.osd_ms),
            osd_color: within("OsdColor", COLOR_RANGE, default.osd_color),
            hot_up: hotkey("HotUp"),
            hot_down: hotkey("HotDown"),
            hot_mute: hotkey("HotMute"),
            hot_mic_mute: hotkey("HotMicMute"),
            hot_output: hotkey("HotOutput"),
            language: text("Language").and_then(|t| Lang::from_code(&t)),
            update_check: within("UpdateCheck", 0..=1, u32::from(default.update_check)) != 0,
            update_hours: number("UpdateHours")
                .filter(|hours| UPDATE_HOURS.contains(hours))
                .unwrap_or(default.update_hours),
        }
    }

    /// Every setting by name, for a store to keep.
    pub fn values(&self) -> [(&'static str, Value); 17] {
        let hotkey = |h: Option<Hotkey>| Value::Text(h.map(|h| h.to_string()).unwrap_or_default());
        [
            ("Step", Value::Number(self.step)),
            ("KeepMute", Value::Number(u32::from(self.keep_mute))),
            ("MaxVolume", Value::Number(self.max_volume)),
            ("OsdStyle", Value::Number(self.osd_style as u32)),
            ("OsdLast", Value::Number(self.osd_last as u32)),
            ("OsdPlace", Value::Number(self.osd_place as u32)),
            ("OsdSize", Value::Number(self.osd_size)),
            ("OsdMs", Value::Number(self.osd_ms)),
            ("OsdColor", Value::Number(self.osd_color)),
            ("HotUp", hotkey(self.hot_up)),
            ("HotDown", hotkey(self.hot_down)),
            ("HotMute", hotkey(self.hot_mute)),
            ("HotMicMute", hotkey(self.hot_mic_mute)),
            ("HotOutput", hotkey(self.hot_output)),
            ("Language", Value::Text(self.language.map_or("", Lang::code).to_string())),
            ("UpdateCheck", Value::Number(u32::from(self.update_check))),
            ("UpdateHours", Value::Number(self.update_hours)),
        ]
    }

    pub fn set_osd_style(&mut self, style: OsdStyle) {
        if style != OsdStyle::Off {
            self.osd_last = style;
        }
        self.osd_style = style;
    }

    /// Off when shown, back to the style last shown when off.
    pub fn toggle_osd(&mut self) {
        self.set_osd_style(if self.osd_style == OsdStyle::Off { self.osd_last } else { OsdStyle::Off });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(values: &[(&str, Value)]) -> Settings {
        let get = |name: &str| values.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone());
        Settings::read(
            |name| match get(name) {
                Some(Value::Number(n)) => Some(n),
                _ => None,
            },
            |name| match get(name) {
                Some(Value::Text(t)) => Some(t),
                _ => None,
            },
        )
    }

    fn read_number(name: &str, v: u32) -> Settings {
        read(&[(name, Value::Number(v))])
    }

    #[test]
    fn empty_store_gives_the_defaults() {
        let s = read(&[]);
        assert_eq!(s, Settings::default());
        assert_eq!((s.step, s.keep_mute, s.max_volume), (2, true, 100));
        assert_eq!((s.osd_style, s.osd_place), (OsdStyle::Horizontal, OsdPlace::Taskbar));
        assert_eq!((s.osd_size, s.osd_ms, s.osd_color), (100, 1200, 0x0078d4));
        assert_eq!(s.hot_up, None);
        assert_eq!((s.update_check, s.update_hours), (true, 6));
    }

    #[test]
    fn round_trip() {
        let s = Settings {
            step: 7,
            keep_mute: false,
            max_volume: 60,
            osd_style: OsdStyle::Number,
            osd_last: OsdStyle::Number,
            osd_place: OsdPlace::Center,
            osd_size: 150,
            osd_ms: 3000,
            osd_color: 0xff8000,
            hot_up: Hotkey::parse("Ctrl+Alt+Up"),
            hot_down: Hotkey::parse("Ctrl+Alt+Down"),
            hot_mute: Hotkey::parse("F9"),
            hot_mic_mute: Hotkey::parse("Shift+Win+M"),
            hot_output: Hotkey::parse("Ctrl+]"),
            language: Some(Lang::ZhTw),
            update_check: false,
            update_hours: 168,
        };
        assert!(s.hot_up.is_some() && s.hot_down.is_some() && s.hot_mute.is_some());
        assert!(s.hot_mic_mute.is_some() && s.hot_output.is_some());
        assert_eq!(read(&s.values()), s);
        assert_eq!(read(&Settings::default().values()), Settings::default());
        for (style, place) in OsdStyle::ALL.into_iter().zip(OsdPlace::ALL) {
            let mut s = Settings { osd_place: place, ..Settings::default() };
            s.set_osd_style(style);
            assert_eq!(read(&s.values()), s);
        }
    }

    #[test]
    fn stored_names_and_numbers() {
        let s = Settings { hot_up: Hotkey::parse("Ctrl+Alt+Up"), ..Settings::default() };
        let values = s.values();
        assert_eq!(values[3], ("OsdStyle", Value::Number(1)));
        assert_eq!(values[4], ("OsdLast", Value::Number(1)));
        assert_eq!(values[9], ("HotUp", Value::Text("Ctrl+Alt+Up".into())));
        assert_eq!(values[10], ("HotDown", Value::Text(String::new())));
        assert_eq!(read_number("OsdStyle", 2).osd_style, OsdStyle::Vertical);
        assert_eq!(read_number("OsdPlace", 1).osd_place, OsdPlace::Bottom);
        assert_eq!(read_number("OsdPlace", 2).osd_place, OsdPlace::Top);
    }

    #[test]
    fn range_ends() {
        let cases: [(&str, u32, u32, u32, fn(&Settings) -> u32); 5] = [
            ("Step", 1, 20, 2, |s| s.step),
            ("MaxVolume", 10, 100, 100, |s| s.max_volume),
            ("OsdSize", 75, 200, 100, |s| s.osd_size),
            ("OsdMs", 500, 5000, 1200, |s| s.osd_ms),
            ("OsdColor", 0, 0xff_ffff, 0x0078d4, |s| s.osd_color),
        ];
        for (name, min, max, default, get) in cases {
            assert_eq!(get(&read_number(name, min)), min, "{name}");
            assert_eq!(get(&read_number(name, max)), max, "{name}");
            assert_eq!(get(&read_number(name, max + 1)), default, "{name}");
            assert_eq!(get(&read_number(name, u32::MAX)), default, "{name}");
            if min > 0 {
                assert_eq!(get(&read_number(name, min - 1)), default, "{name}");
            }
        }
        assert_eq!(read_number("OsdStyle", 4).osd_style, OsdStyle::Horizontal);
        assert_eq!(read_number("OsdPlace", 4).osd_place, OsdPlace::Taskbar);
        assert!(!read_number("KeepMute", 0).keep_mute);
        assert!(read_number("KeepMute", 2).keep_mute);
    }

    #[test]
    fn menu_steps_are_kept() {
        for step in STEPS {
            assert_eq!(read_number("Step", step).step, step);
        }
    }

    #[test]
    fn update_hours_are_among_the_choices() {
        for hours in UPDATE_HOURS {
            assert_eq!(read_number("UpdateHours", hours).update_hours, hours);
        }
        for hours in [0, 2, 169, u32::MAX] {
            assert_eq!(read_number("UpdateHours", hours).update_hours, 6);
        }
        assert!(!read_number("UpdateCheck", 0).update_check);
        assert!(read_number("UpdateCheck", 2).update_check);
    }

    #[test]
    fn bad_hotkey_is_none() {
        let s = read(&[("HotUp", Value::Text("Ctrl+Nope".into())), ("HotMute", Value::Number(3))]);
        assert_eq!((s.hot_up, s.hot_mute), (None, None));
    }

    #[test]
    fn unknown_language_is_the_system_s() {
        for lang in Lang::ALL {
            let s = Settings { language: Some(lang), ..Settings::default() };
            assert_eq!(read(&s.values()), s);
        }
        for value in [Value::Text("it".into()), Value::Text(String::new()), Value::Number(1)] {
            assert_eq!(read(&[("Language", value)]).language, None);
        }
    }

    #[test]
    fn old_osd_value() {
        assert_eq!(read_number("Osd", 0).osd_style, OsdStyle::Off);
        assert_eq!(read_number("Osd", 1).osd_style, OsdStyle::Horizontal);
        let both = read(&[("Osd", Value::Number(0)), ("OsdStyle", Value::Number(2))]);
        assert_eq!(both.osd_style, OsdStyle::Vertical);
    }

    #[test]
    fn toggle_goes_back_to_the_last_style() {
        let mut s = read_number("Osd", 0);
        s.toggle_osd();
        assert_eq!(s.osd_style, OsdStyle::Horizontal);
        s.set_osd_style(OsdStyle::Vertical);
        s.toggle_osd();
        assert_eq!(s.osd_style, OsdStyle::Off);
        // Also after a restart.
        let mut s = read(&s.values());
        assert_eq!((s.osd_style, s.osd_last), (OsdStyle::Off, OsdStyle::Vertical));
        s.toggle_osd();
        assert_eq!(s.osd_style, OsdStyle::Vertical);
    }

    #[test]
    fn last_style_is_never_off() {
        for (stored, last) in [(0, OsdStyle::Horizontal), (3, OsdStyle::Number), (4, OsdStyle::Horizontal)] {
            let s = read(&[("OsdStyle", Value::Number(0)), ("OsdLast", Value::Number(stored))]);
            assert_eq!(s.osd_last, last);
        }
        let s = read(&[("OsdStyle", Value::Number(2)), ("OsdLast", Value::Number(3))]);
        assert_eq!(s.osd_last, OsdStyle::Vertical);
    }
}
