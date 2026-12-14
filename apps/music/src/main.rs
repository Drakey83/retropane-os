//! The full-screen Music app as its own program (R763, the owner, kit
//! os-0028: "the music app is not launching into our agreed apon full
//! screen app design"; "also the setting menu, and not transparent
//! background"): a PE user image the shell loads when the Music page's
//! record is tapped, so it opens as every app opens (in depth, the owner's
//! pick "4"), in the opaque window, with the apps' menu.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Media Player was one
//! program with its library and its Now Playing, and the Today screen's
//! plug-in a second copy of the player's state; Android's and iOS's
//! players are an app and a widget over one media session. Ours: one
//! crate, two programs: the page's widget and this app are the same code
//! over the OS's one player and queue, so nothing is said twice and
//! neither can drift from the other. On the PC this is an empty program;
//! the app is the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the app's state made in the program's own `.bss`,
    /// whole on Now Playing, unless the shell's shapes differ from this
    /// program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_app_home::Pages> = AppSlot::new();
        let (system, intent) = (o.system, o.intent);
        o.program = SLOT
            .put_in(|m| {
                let a = rp_app_music::make_in(m, system);
                // Settings' YOUR APPS: straight to its settings page.
                if intent == rp_app::INTENT_SETTINGS {
                    a.show_settings();
                }
                a
            })
            .map(|p| p as &mut dyn rp_app::Program);
    }

    rp_hal_user::app_entry!(rp_app::Opening, open);
}

#[cfg(not(target_os = "none"))]
fn main() {}
