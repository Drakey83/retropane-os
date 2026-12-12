//! LegacySync's watcher with no window (R735): started at sign-in by
//! `legacysync install`, it runs `legacysync watch` beside it with no
//! console, its words kept in `legacysync.log` in the videos' folder, so
//! the owner's recordings become videos whenever the X51v's card comes,
//! with nothing to type. One at a time: a second start finds the first's
//! lock and leaves.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let Some(home) = std::env::var_os("USERPROFILE") else {
        return ExitCode::FAILURE;
    };
    let to = PathBuf::from(home).join("Videos").join("RetroPane");
    if std::fs::create_dir_all(&to).is_err() {
        return ExitCode::FAILURE;
    }
    // one watcher: the lock file opened for create-new; a stale one (a
    // watcher that ended without removing it) is older than this sign-in's
    // start, so it is taken over when its owner is gone
    let lock = to.join("legacysync-watch.lock");
    let pid = std::process::id();
    if let Ok(old) = std::fs::read_to_string(&lock)
        && running(old.trim())
    {
        return ExitCode::SUCCESS;
    }
    let _ = std::fs::write(&lock, pid.to_string());
    let Ok(exe) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let cli = exe.with_file_name("legacysync.exe");
    let Ok(log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(to.join("legacysync.log"))
    else {
        return ExitCode::FAILURE;
    };
    let mut cmd = Command::new(cli);
    cmd.arg("watch")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: the console program runs with no window
        cmd.creation_flags(0x0800_0000);
    }
    let ok = cmd.status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&lock);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Whether process `pid` is running (Windows' own tasklist, no window).
fn running(pid: &str) -> bool {
    if pid.parse::<u32>().is_err() {
        return false;
    }
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(pid))
}
