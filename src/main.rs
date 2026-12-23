//! Changes the system volume when the mouse wheel turns over the Windows
//! taskbar. Reads the wheel through Raw Input, so no global hook sits in
//! the input path of other programs, except while the cursor is on or
//! right next to Windows' own speaker icon.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod hotkey;
mod icon;
mod osd_layout;
mod outputs;
mod text;
mod turn;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod ui;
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
    #[cfg(not(windows))]
    eprintln!("volumemouse-rs runs on Windows only");
}
