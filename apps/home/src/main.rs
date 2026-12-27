//! The ring's pages as their own program (docs/design/spb-pages.md
//! SPB-7f): a PE user image the shell loads when a page beside Today is
//! opened and releases when Today is back (docs/design/app-scope.md,
//! `rp_hal_user::app`). On the PC this is an empty program; the pages
//! are the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the pages' state made in the program's own
    /// `.bss`, on the page the opening names, unless the shell's shapes
    /// differ from this program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_app_home::Pages> = AppSlot::new();
        let (system, intent) = (o.system, o.intent);
        // Made in its slot, a field at a time (made whole and moved it
        // took a 7,240 B frame here).
        o.program = SLOT
            .put_in(|m| rp_app_home::Pages::opened_in(m, system, intent))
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
