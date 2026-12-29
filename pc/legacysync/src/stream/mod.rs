//! The hub's streams to the X51v (docs/design/legacysync-hub.md): Spotify's
//! sound from Soloist (step H3) as AAC frames, each timed for the X51v's
//! receive path (`rp-bt`'s `sink::Receiver`).

pub mod aac;
pub mod home;
pub mod link;
pub mod loopback;
pub mod near;
pub mod outputs;
pub mod process;
pub mod raw;
pub use crate::random;
pub mod serve;
pub mod tee;

/// Whether this program is LegacySync itself, whose files on this PC a
/// stream may add to ([`files`]).
static KEEPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The server runs in a test's program (`xtask emu-radio`): what it streams
/// is no part of this PC's log or its kept sound, which a recording's video
/// takes its music from (R898).
pub fn keep_nothing() {
    KEEPS.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// `%LOCALAPPDATA%`, where a stream's log and kept sound go; `None` in a
/// test.
fn files() -> Option<std::path::PathBuf> {
    if cfg!(test) || !KEEPS.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(Into::into)
}
