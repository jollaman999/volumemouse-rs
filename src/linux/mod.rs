//! The Linux program: a tray icon, the wheel over the panel in an X11
//! session and over the tray icon elsewhere, and the volume window.
//!
//! Everything is done on the main thread, which [`Event`]s come to from the
//! threads that wait for the X server, the sound server, the tray, the
//! Wayland compositor and the settings window.

mod app;
mod audio;
mod bus;
mod draw;
mod fonts;
mod hotkeys;
mod keys;
mod logic;
mod notice;
mod osd;
mod panel;
mod portal;
mod settings;
mod theme;
mod tray;
mod wayland;
mod x11;

use std::sync::mpsc::Sender;

pub use app::run;
pub use settings::window as open_settings;
pub use theme::follow as follow_theme;

use crate::config::Settings;
use crate::lang::{self, Lang};
use crate::text::{self, Text};
use crate::ui::keys::Slot;
use crate::update;

/// What the main thread is told.
pub enum Event {
    X11(x11rb::protocol::Event),
    /// The session the program shows in ended.
    Quit,
    /// Whether the desktop is dark, at the start and after each change.
    Dark(bool),
    /// Something changed at the sound server, or it went away.
    Audio,
    /// The wheel turned over the tray icon, 120 for a notch up.
    TrayWheel(i32),
    /// The middle button on the tray icon.
    TrayMiddle,
    Menu(tray::Choice),
    Osd(OsdEvent),
    Hotkey(Slot),
    /// Other hotkeys are in use now, or the desktop changed one.
    HotkeysChanged,
    /// The desktop portal answered whether it has hotkeys.
    Portal(Option<portal::Hotkeys>),
    /// A new version was found, or the one asked for is in place or not.
    Update(update::Event),
    /// The settings window asks; the answer goes back.
    Asked(settings::Request, Sender<String>),
}

/// What the user did on the volume window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdEvent {
    /// Set the volume to this percent.
    Set(u32),
    ToggleMute,
    /// The wheel turned, 120 for a notch up.
    Wheel(i32),
}

/// The language of the session.
fn system_language() -> Lang {
    let locale = lang::env_locale(|name| std::env::var(name).ok());
    lang::from_locale(&locale.unwrap_or_default())
}

/// The language chosen, or else that of the session. English when no font
/// has its letters, as in the settings window.
fn language(settings: &Settings) -> Lang {
    let lang = settings.language.unwrap_or_else(system_language);
    if fonts::lacks(lang) { Lang::En } else { lang }
}

/// The text in that language.
fn text(settings: &Settings) -> &'static Text {
    text::of(language(settings))
}
