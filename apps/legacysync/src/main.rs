//! LegacySync's app as its own program (R940): a PE user image the shell
//! loads when it is opened, as every app is.
//!
//! Iterate, don't imitate (rule 0): see the library beside it; on the PC
//! this is an empty program, the app is the library.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the app's state made in the program's own `.bss`,
    /// unless the shell's shapes differ from this program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_app_legacysync::LegacySync> = AppSlot::new();
        let intent = o.intent;
        o.program = SLOT
            .put_with(|| {
                let mut a = rp_app_legacysync::LegacySync::new();
                // Settings' YOUR APPS: straight to its settings page.
                if intent == rp_app::INTENT_SETTINGS {
                    a.show_settings();
                }
                a
            })
            .map(|p| p as &mut dyn rp_app::Program);
    }

    rp_hal_user::app_entry!(
        rp_app::Opening,
        open,
        rp_app::call::Call<'_, '_, '_, '_>,
        rp_app::call::answer
    );
}

#[cfg(not(target_os = "none"))]
fn main() {}
