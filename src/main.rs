//! Decides between the window and the terminal.

mod terminal;
mod tui;
#[cfg(feature = "window")]
mod window;

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = terminal::run(&args) {
        return code;
    }
    // Only files are left, or nothing at all.
    #[cfg(feature = "window")]
    if has_screen() {
        return window::run(&args);
    }
    terminal::without_window(&args)
}

#[cfg(feature = "window")]
fn has_screen() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}
