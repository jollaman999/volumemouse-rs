//! Changes the system volume when the mouse wheel turns over the Windows
//! taskbar. Reads the wheel through Raw Input, so no global hook sits in
//! the input path of other programs.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod icon;
mod wheel;

fn main() {
    eprintln!("volumemouse runs on Windows only");
}
