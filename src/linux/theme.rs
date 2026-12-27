//! Light or dark, as the desktop has it, for the settings window and the
//! volume window. The window system does not tell, so the desktop portal is asked. Where that has
//! no answer or no preference, as in Xfce, the GTK theme's name tells.

use std::sync::{Arc, Mutex};

use eframe::egui;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window,
};
use zbus::connection::Builder;
use zbus::proxy::{self, CacheProperties, Proxy};
use zbus::{OwnedVariant, Variant};

use super::bus::{self, block_on};
use super::x11::{Result, X11};
use super::{logic, settings};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const COLOR_SCHEME: &str = "color-scheme";

/// Draws `ctx` light or dark as the desktop is, now and after each change.
pub fn follow(ctx: &egui::Context) {
    let ctx = ctx.clone();
    watch(move |dark| {
        let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
        // For a window that is told of none, as winit's are.
        ctx.options_mut(|o| o.fallback_theme = theme);
        ctx.request_repaint();
    });
}

/// Calls `tell` with whether the desktop is dark, once before it returns and
/// from other threads after each change. They sleep in between.
pub fn watch(tell: impl Fn(bool) + Send + Sync + 'static) {
    let desktop = Arc::new(Desktop { tell, known: Mutex::default() });
    let x = if settings::is_wayland() { None } else { XSettings::connect().ok() };
    // Before the first frame, which would be in the wrong colors otherwise.
    desktop.set_gtk(x.as_ref().and_then(XSettings::theme));
    if let Some(x) = x {
        let desktop = desktop.clone();
        std::thread::spawn(move || {
            let _ = x.watch(|name| desktop.set_gtk(Some(name)));
        });
    }
    std::thread::spawn(move || watch_portal(|scheme| desktop.set_scheme(scheme)));
}

/// What the desktop told so far.
#[derive(Default)]
struct Known {
    scheme: Option<u32>,
    gtk_dark: bool,
}

struct Desktop<T> {
    tell: T,
    known: Mutex<Known>,
}

impl<T: Fn(bool)> Desktop<T> {
    /// `name` is the theme as the settings daemon has it.
    fn set_gtk(&self, name: Option<String>) {
        let ini = settings::config_dir().map(|dir| dir.join("gtk-3.0/settings.ini"));
        let ini = ini.and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
        let forced = std::env::var("GTK_THEME").ok();
        self.set(|known| known.gtk_dark = gtk_is_dark(forced.as_deref(), name.as_deref(), &ini));
    }

    fn set_scheme(&self, scheme: Option<u32>) {
        self.set(|known| known.scheme = scheme);
    }

    fn set(&self, change: impl FnOnce(&mut Known)) {
        // Held on, so that two changes at once end with the later one.
        let mut known = self.known.lock().unwrap();
        change(&mut known);
        (self.tell)(is_dark(known.scheme, known.gtk_dark));
    }
}

/// Whether the desktop is dark, for the portal's color-scheme: 1 is dark, 2
/// light, and 0 no preference.
fn is_dark(scheme: Option<u32>, gtk_dark: bool) -> bool {
    match scheme {
        Some(1) => true,
        Some(2) => false,
        _ => gtk_dark,
    }
}

/// Whether GTK programs are dark, by GTK_THEME, the theme's name from the
/// settings daemon and GTK's settings.ini.
fn gtk_is_dark(forced: Option<&str>, daemon: Option<&str>, ini: &str) -> bool {
    if let Some(name) = forced.filter(|name| !name.is_empty()) {
        return is_dark_name(name);
    }
    let get = |name: &str| logic::entries(ini).find(|(n, _)| *n == name).map(|(_, v)| v);
    let prefers = get("gtk-application-prefer-dark-theme")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    prefers || daemon.or(get("gtk-theme-name")).is_some_and(is_dark_name)
}

/// Whether a theme is a dark one, as Adwaita-dark, Mint-Y-Dark-Aqua and
/// Adwaita:dark. Arc-Darker has light windows.
fn is_dark_name(name: &str) -> bool {
    name.split(['-', '_', ':', ' ']).any(|part| part.eq_ignore_ascii_case("dark"))
}

/// Calls `tell` with the portal's color-scheme now and after each change.
/// Without a portal that is no preference, until one tells of a change.
fn watch_portal(tell: impl Fn(Option<u32>)) -> zbus::Result<()> {
    let bus = bus::open(Builder::session())?;
    let portal = proxy::Builder::new(&bus)
        .destination(PORTAL)
        .path(PATH)
        .interface(SETTINGS)
        .cache_properties(CacheProperties::No);
    let portal: Proxy = block_on(portal.build())?;
    let changes = bus::Each(block_on(portal.receive_signal("SettingChanged"))?);
    // Older portals have only Read.
    let read = |method: &str| block_on(portal.call(method, &(APPEARANCE, COLOR_SCHEME)));
    let now: OwnedVariant =
        read("ReadOne").or_else(|_| read("Read")).unwrap_or_else(|_| OwnedVariant::from(0u32));
    tell(number(&now));
    for change in changes {
        let body = change.body();
        let Ok((namespace, key, value)) = body.deserialize::<(String, String, OwnedVariant)>() else {
            continue;
        };
        if namespace == APPEARANCE && key == COLOR_SCHEME {
            tell(number(&value));
        }
    }
    Ok(())
}

/// The number in `value`; Read wraps it once more.
fn number(value: &Variant) -> Option<u32> {
    match value {
        Variant::U32(n) => Some(*n),
        Variant::Variant(inner) => number(inner),
        _ => None,
    }
}

/// The settings daemon of an X11 session, which GTK takes its theme from.
struct XSettings {
    x: X11,
    /// The selection the daemon's window owns, and the property on it.
    selection: Atom,
    property: Atom,
}

impl XSettings {
    fn connect() -> Result<Self> {
        let x = X11::connect()?;
        let atom = |name: &str| -> Result<Atom> {
            Ok(x.conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let selection = atom(&format!("_XSETTINGS_S{}", x.screen))?;
        let property = atom("_XSETTINGS_SETTINGS")?;
        Ok(Self { x, selection, property })
    }

    /// Calls `tell` with the theme's name now and after each change.
    fn watch(&self, tell: impl Fn(String)) -> Result<()> {
        // A daemon that starts says so on the root window.
        self.listen(self.x.root, EventMask::STRUCTURE_NOTIFY)?;
        loop {
            // It may be gone by now; the next one is told of.
            let mask = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
            let _ = self.daemon().and_then(|window| self.listen(window, mask));
            if let Some(name) = self.theme() {
                tell(name);
            }
            self.x.conn.wait_for_event()?;
            while self.x.conn.poll_for_event()?.is_some() {}
        }
    }

    fn listen(&self, window: Window, mask: EventMask) -> Result<()> {
        let aux = ChangeWindowAttributesAux::new().event_mask(mask);
        self.x.conn.change_window_attributes(window, &aux)?.check()?;
        Ok(())
    }

    fn daemon(&self) -> Result<Window> {
        match self.x.conn.get_selection_owner(self.selection)?.reply()?.owner {
            x11rb::NONE => Err("no settings daemon".into()),
            window => Ok(window),
        }
    }

    fn theme(&self) -> Option<String> {
        let window = self.daemon().ok()?;
        let any = AtomEnum::ANY;
        let reply = self.x.conn.get_property(false, window, self.property, any, 0, 1 << 18);
        text_setting(&reply.ok()?.reply().ok()?.value, "Net/ThemeName")
    }
}

/// A text of the daemon's settings. Each is a kind, the length of its name,
/// the name, a serial number and the value, in the daemon's byte order.
fn text_setting(data: &[u8], wanted: &str) -> Option<String> {
    const NUMBER: u8 = 0;
    const TEXT: u8 = 1;
    const COLOR: u8 = 2;
    fn take<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        let (taken, left) = rest.split_at_checked(len)?;
        *rest = left;
        Some(taken)
    }
    let big = *data.first()? == 1;
    let long = |rest: &mut &[u8]| {
        let bytes = take(rest, 4)?.try_into().ok()?;
        Some(if big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) })
    };
    // Texts are filled up to four bytes.
    fn padded<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        take(rest, len.checked_next_multiple_of(4)?)?.get(..len)
    }
    let mut rest = data;
    take(&mut rest, 8)?;
    for _ in 0..long(&mut rest)? {
        let head = take(&mut rest, 4)?;
        let len = [head[2], head[3]];
        let len = if big { u16::from_be_bytes(len) } else { u16::from_le_bytes(len) };
        let name = padded(&mut rest, len.into())?;
        long(&mut rest)?;
        match head[0] {
            NUMBER => _ = take(&mut rest, 4)?,
            TEXT => {
                let len = long(&mut rest)?;
                let text = padded(&mut rest, len as usize)?;
                if name == wanted.as_bytes() {
                    return Some(String::from_utf8_lossy(text).into_owned());
                }
            }
            COLOR => _ = take(&mut rest, 8)?,
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_comes_before_gtk() {
        for (scheme, gtk_dark, wanted) in [
            (Some(1), false, true),
            (Some(2), true, false),
            (Some(0), false, false),
            (Some(0), true, true),
            (None, false, false),
            (None, true, true),
        ] {
            assert_eq!(is_dark(scheme, gtk_dark), wanted, "{scheme:?} {gtk_dark}");
        }
    }

    #[test]
    fn dark_names() {
        for name in ["Adwaita-dark", "Greybird-dark", "Arc-Dark", "Mint-Y-Dark-Aqua", "Adwaita:dark"] {
            assert!(is_dark_name(name), "{name}");
        }
        for name in ["", "Adwaita", "Greybird", "Arc-Darker", "Darkness"] {
            assert!(!is_dark_name(name), "{name}");
        }
    }

    #[test]
    fn gtk_settings() {
        let ini = "[Settings]\ngtk-theme-name = Adwaita-dark\n";
        assert!(gtk_is_dark(None, None, ini));
        assert!(!gtk_is_dark(None, Some("Greybird"), ini));
        assert!(!gtk_is_dark(Some("Adwaita"), Some("Greybird-dark"), ini));
        assert!(gtk_is_dark(Some(""), Some("Greybird-dark"), ""));
        assert!(gtk_is_dark(None, Some("Greybird"), "gtk-application-prefer-dark-theme=1\n"));
        assert!(!gtk_is_dark(None, None, "gtk-application-prefer-dark-theme=0\n"));
    }

    /// The daemon's settings: a number, a color and the theme.
    fn daemon(big: bool) -> Vec<u8> {
        let long = |n: u32| if big { n.to_be_bytes() } else { n.to_le_bytes() };
        let short = |n: u16| if big { n.to_be_bytes() } else { n.to_le_bytes() };
        let text = |s: &str| {
            let mut bytes = s.as_bytes().to_vec();
            bytes.resize(s.len().next_multiple_of(4), 0);
            bytes
        };
        let mut data = vec![u8::from(big), 0, 0, 0];
        data.extend(long(7));
        data.extend(long(3));
        let theme = [&long(13)[..], &text("Greybird-dark")].concat();
        let values = [
            (0, "Xft/DPI", long(98304).to_vec()),
            (2, "Some/Color", vec![0xff; 8]),
            (1, "Net/ThemeName", theme),
        ];
        for (kind, name, value) in values {
            data.extend([kind, 0]);
            data.extend(short(name.len() as u16));
            data.extend(text(name));
            data.extend(long(1));
            data.extend(value);
        }
        data
    }

    #[test]
    fn the_daemons_theme() {
        for big in [false, true] {
            let data = daemon(big);
            assert_eq!(text_setting(&data, "Net/ThemeName").as_deref(), Some("Greybird-dark"));
            assert_eq!(text_setting(&data, "Xft/DPI"), None);
            // Cut short anywhere, it is no text and no crash.
            for len in 0..data.len() {
                assert_eq!(text_setting(&data[..len], "Net/ThemeName"), None, "{len}");
            }
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(number(&Variant::from(1u32)), Some(1));
        assert_eq!(number(&Variant::Variant(Box::new(Variant::from(2u32)))), Some(2));
        assert_eq!(number(&Variant::from("dark")), None);
    }
}
