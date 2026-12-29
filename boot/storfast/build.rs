//! Links the image with the shared `boot/link.x` when building for the X51v.

fn main() {
    println!("cargo:rerun-if-changed=../link.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../link.x");
        // 18 KiB: its CF erase test is 12,400 bytes deep, over the stack
        // rule's 75% of the default 16 KiB (2026-12-28; a test image).
        println!("cargo:rustc-link-arg-bins=--defsym=__stack_size=18432");
    }
}
