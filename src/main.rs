#![cfg_attr(windows, windows_subsystem = "windows")]

mod layout;

#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod selection;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
fn main() {
    tray::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("LayoutFlip работает в Windows 10 и 11.");
}
