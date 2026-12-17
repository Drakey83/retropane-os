//! Wireless as its own program: a PE user image the shell loads when it
//! opens and releases when it is left (docs/design/app-scope.md,
//! `rp_hal_user::app`). On the PC this is an empty program; the app itself
//! is the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the app's state made in its own `.bss`, handed
    /// back, unless the shell's shapes differ from this program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        let intent = o.intent;
        static SLOT: AppSlot<rp_app_wireless::Wireless> = AppSlot::new();
        o.program = SLOT
            .put_with(|| {
                // The owner's pick (B, two chips, 2026-12-08); Settings'
                // Bluetooth row opens it on its Bluetooth page.
                let mut w =
                    rp_app_wireless::Wireless::new(rp_app_wireless::Layout::Tabs, false, false);
                if intent == rp_app::INTENT_BLUETOOTH {
                    w.show_tab(rp_app_wireless::Radio::Bluetooth);
                }
                w.opened();
                w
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
