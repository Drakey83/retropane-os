//! The drivers' test as a program of its own, in Calculator's file for one
//! run (docs/drivers/test-cards.md, run 2). On the PC this is an empty
//! program; the test itself is the library beside it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_hal_user::app::AppSlot;

    fn open(o: &mut rp_app::Opening) {
        if !o.fits() {
            return;
        }
        static SLOT: AppSlot<rp_drivertest::Test> = AppSlot::new();
        let light = o.system.light_level;
        o.program = SLOT
            .put_with(|| rp_drivertest::Test::with_light(light))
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
