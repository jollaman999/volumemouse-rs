//! Changes the system volume when the mouse wheel turns over the Windows
//! taskbar, the macOS menu bar or the panel of a Linux desktop. Reads the wheel through Raw Input, so no
//! global hook sits in the input path of other programs, except while the
//! cursor is on or right next to Windows' own speaker icon, and on macOS
//! through event monitors.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod hotkey;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod icon;
mod lang;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac;
mod osd_colors;
mod osd_layout;
#[cfg(any(windows, test))]
mod osd_pixels;
#[cfg_attr(any(target_os = "linux", target_os = "macos"), allow(dead_code))]
mod outputs;
mod text;
#[cfg(any(windows, test))]
mod turn;
mod ui;
mod update;
#[cfg_attr(any(target_os = "linux", target_os = "macos"), allow(dead_code))]
mod wheel;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::load_from_system();
    #[cfg(windows)]
    if std::env::args().any(|arg| arg == "--settings") {
        win::open_settings();
    } else {
        win::run();
    }
    #[cfg(windows)]
    update::settle();
    #[cfg(target_os = "macos")]
    if std::env::args().any(|arg| arg == "--settings") {
        mac::open_settings();
    } else {
        mac::run();
    }
    #[cfg(target_os = "linux")]
    if std::env::args().any(|arg| arg == "--settings") {
        linux::open_settings();
    } else {
        linux::run();
    }
}
