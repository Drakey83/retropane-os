//! Links the image with the shared `boot/link.x` when building for the X51v
//! (a loader test image like boot's, placed in `services/` because it
//! drives Bluetooth's System-layer host (its power over it), `rp-bt`: DESIGN.md §3.1's layers).

fn main() {
    println!("cargo:rerun-if-changed=../../boot/link.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../boot/link.x");
    }
}
