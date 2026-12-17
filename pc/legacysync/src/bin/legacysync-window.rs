//! LegacySync's window, and its ball by the clock (R786). `--hidden`: the
//! ball alone, as Windows starts it at sign-in.
#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let hidden = std::env::args().any(|a| a == "--hidden");
    match rp_legacysync::window::run(hidden) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            rp_legacysync::window::tell_owner(&why);
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
