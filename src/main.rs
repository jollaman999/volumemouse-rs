//! Changes the system volume when the mouse wheel turns over the Windows
//! taskbar. Reads the wheel through Raw Input, so no global hook sits in
//! the input path of other programs.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod hotkey;
mod icon;
mod osd_layout;
#[allow(dead_code)]
mod text;
mod watch;
mod wheel;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    eprintln!("volumemouse-rs runs on Windows only");
}
