//! Links the image with the shared `boot/link.x` when building for the X51v
//! (a loader test image like boot's, placed in `services/` because it
//! drives Bluetooth's System-layer host (the headset profiles and their voice link over it), `rp-bt`: DESIGN.md §3.1's layers).

fn main() {
    println!("cargo:rerun-if-changed=../../boot/link.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../boot/link.x");
        // 20 KiB (Claude's call, the owner's delegation 2026-11-30: a test
        // image's stack ratchets freely): TI's script read under the
        // bring-up and the FAT mount, 13.3 KB deep, over the stack rule's
        // 75% of the default 16 KiB.
        println!("cargo:rustc-link-arg-bins=--defsym=__stack_size=20480");
    }
}
