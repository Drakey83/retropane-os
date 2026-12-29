//! LegacySync: the Windows companion that does ActiveSync's jobs for
//! RetroPane (ADR-0028).
//!
//! This first part stands in for ActiveSync's Application Manager
//! (`CeAppMgr.exe`): old Pocket PC `setup.exe` installers hand it an INI,
//! it checks the INI's CABs, chooses the one for the X51v and stages it
//! with a readable install plan. Sending it to the device waits for the
//! LegacySync session on the USB link (docs/legacysync/device-link.md).
//!
//! Its second job is the screen recorder's (R554, `capture`): a recording
//! made on the X51v replayed through the same renderers and made a video.
//!
//! Interfaces it presents are documented in
//! docs/legacysync/activesync-interfaces.md (facts from the discs and PC;
//! no Microsoft code).

// No unsafe code but the game player's DLL face (`game`'s Windows
// part, R620): its one allowance, each block's reason written beside it.
#![deny(unsafe_code)]

pub mod capture;
pub mod desk;
pub mod dock;
pub mod explorer;
pub mod game;
pub mod google;
pub mod ini;
pub mod leftovers;
pub mod levels;
pub mod oldgame;
pub mod radio;
pub mod random;
pub mod recordings;
pub mod registration;
pub mod screen;
pub mod select;
pub mod spotify;
pub mod stage;
#[cfg(windows)]
pub mod stream;
pub mod sync;
#[cfg(windows)]
pub mod tiles;
#[cfg(windows)]
pub mod window;
