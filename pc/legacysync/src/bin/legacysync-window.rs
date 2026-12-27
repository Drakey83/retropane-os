//! LegacySync's window, and its ball by the clock (R786). `--hidden`: the
//! ball alone, as Windows starts it at sign-in.
#![windows_subsystem = "windows"]

use std::process::ExitCode;

/// What the window does said into `%LOCALAPPDATA%\RetroPane\LegacySync\window.log`
/// (2026-12-19: a recording being made a video for minutes said nothing
/// anywhere, the window having no console: its lines went nowhere). The
/// file is begun again past 1 MB, the last one kept as `window.old.log`.
#[cfg(windows)]
fn log_to_file() {
    use std::os::windows::io::IntoRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetStdHandle(which: u32, handle: *mut core::ffi::c_void) -> i32;
    }
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| {
        std::path::PathBuf::from(d)
            .join("RetroPane")
            .join("LegacySync")
    }) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("window.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&file, dir.join("window.old.log"));
    }
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
    else {
        return;
    };
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let _ = std::io::Write::write_all(
        &mut f,
        format!(
            "legacysync: the window started (unix time {secs}), version {}\n",
            env!("CARGO_PKG_VERSION")
        )
        .as_bytes(),
    );
    // STD_ERROR_HANDLE; the handle stays open for the program's life
    // SAFETY: a file handle this program owns from here on.
    unsafe {
        SetStdHandle(-12i32 as u32, f.into_raw_handle());
    }
}

#[cfg(windows)]
fn main() -> ExitCode {
    log_to_file();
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
