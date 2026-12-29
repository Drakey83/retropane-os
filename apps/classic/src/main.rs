//! The Classic desktop as its own program (classic-desktop.md C1: each
//! desktop its own program, so Classic's code costs no RAM while Modern is
//! up): a PE user image the shell loads into the desktop's slot when
//! Classic is chosen and keeps there while it is home. On the PC this is
//! an empty program; the desktop itself is the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the desktop made in its own `.bss` and handed
    /// back as the home, unless the shell's shapes differ from this
    /// program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_app_classic::Classic> = AppSlot::new();
        let system = o.system;
        o.desktop = SLOT
            .put_in(|slot| rp_app_classic::Classic::new_in(slot, system))
            .map(|d| d as &mut dyn rp_app::desktop::Home);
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
