//! The macOS program: an icon in the menu bar, and the wheel over the menu
//! bar.
//!
//! The wheel comes through NSEvent's monitors, which get a copy of each
//! event and need no permission for the mouse. An event tap would need the
//! user to allow Input Monitoring or Accessibility. So the wheel turned with
//! the keys set for it held also scrolls what is below.

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod audio;
#[cfg(target_os = "macos")]
mod bar;
#[cfg(target_os = "macos")]
mod hotkeys;
#[cfg(test)]
mod icns;
mod keys;
mod logic;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod osd;
#[cfg(target_os = "macos")]
mod settings;
#[cfg(target_os = "macos")]
mod updater;
mod volume;

#[cfg(target_os = "macos")]
pub use app::run;
#[cfg(target_os = "macos")]
pub use settings::window as open_settings;

/// The program's name to macOS, also the name its settings are kept by.
#[cfg(target_os = "macos")]
const ID: &str = "io.github.jollaman999.volumemouse-rs";
