//! Changes the system volume when the mouse wheel turns over the Windows
//! taskbar or the macOS menu bar. Reads the wheel through Raw Input, so no
//! global hook sits in the input path of other programs, except while the
//! cursor is on or right next to Windows' own speaker icon, and on macOS
//! through event monitors.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod hotkey;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod icon;
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac;
mod osd_layout;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod outputs;
mod text;
#[cfg(any(windows, test))]
mod turn;
#[cfg(any(windows, target_os = "macos", test))]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod ui;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod wheel;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    if std::env::args().any(|arg| arg == "--settings") {
        win::open_settings();
    } else {
        win::run();
    }
    #[cfg(target_os = "macos")]
    if std::env::args().any(|arg| arg == "--settings") {
        mac::open_settings();
    } else {
        mac::run();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    eprintln!("volumemouse-rs runs on Windows and macOS only");
}
