//! Links the image with the shared `boot/link.x` when building for the X51v
//! (a loader test image like boot's, placed in `services/` because it
//! is the Wi-Fi service's first image, beside `rp-wifistart`).

fn main() {
    println!("cargo:rerun-if-changed=../../boot/link.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../boot/link.x");
        // 20 KiB, as Bluetooth's own images (a test image's stack ratchets
        // freely): the loopback under the run with a Wi-Fi session still
        // served beside it, 14.7 KB deep, over the stack rule's 75% of the
        // default 16 KiB (11.3 KB of it used on the X51v, 2026-12-25).
        println!("cargo:rustc-link-arg-bins=--defsym=__stack_size=20480");
    }
}
