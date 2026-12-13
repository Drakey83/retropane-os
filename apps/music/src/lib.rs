//! The full-screen Music app (R763): the pages' Music app made whole, its
//! own program in the shell's window. The program beside this library
//! (`main.rs`) makes it in its `.bss`; the app's code is the pages'
//! crate's (`rp_app_home::Pages::music_in`), so the Music page's widget and
//! this app never drift apart.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::system::System;
use rp_app_home::Pages;

/// The Music app made in `slot` (the program's own memory), on Now Playing.
pub fn make_in(slot: &mut core::mem::MaybeUninit<Pages>, system: System) -> &mut Pages {
    Pages::music_in(slot, system)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use rp_app::Program as _;
    use std::boxed::Box;

    /// The program's app is a full-screen app: its own window, never the
    /// wallpaper (R201), titled Music.
    #[test]
    fn the_program_opens_a_full_screen_app() {
        let mut slot = Box::new(core::mem::MaybeUninit::uninit());
        let p = super::make_in(&mut slot, rp_app::system::System::DEFAULT);
        assert!(!p.over_wallpaper());
        assert_eq!(p.title(), "Music");
    }
}
