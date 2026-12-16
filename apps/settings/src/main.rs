//! Settings as its own program (the owner, 2026-11-14: every app its own
//! program): a PE user image the shell loads when Settings opens and
//! releases when it is left (docs/design/app-scope.md,
//! `rp_hal_user::app`). On the PC this is an empty program; the app itself
//! is the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    /// The shell's call: the app's state made in its own `.bss` (its
    /// thumbnail scratch is ~70 KB: made in place, never on the stack),
    /// handed back, unless the shell's shapes differ from this program's.
    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_app_settings::Settings> = AppSlot::new();
        let (today, system, intent) = (o.today, o.system, o.intent);
        o.program = SLOT
            .put_in(|m| rp_app_settings::Settings::new_in(m, today, system, intent))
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
