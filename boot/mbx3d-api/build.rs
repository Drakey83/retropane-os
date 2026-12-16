//! Links the image with the shared `boot/link.x` when building for the X51v.

fn main() {
    println!("cargo:rerun-if-changed=../link.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../link.x");
        // 20 KiB of stack (the default 16): each step makes its renderer in
        // its own frame, and R817's kept tile lists took the deepest to
        // 12.8 KB, 78% (the stack rule's limit is 75).
        println!("cargo:rustc-link-arg-bins=--defsym=__stack_size=20480");
    }
}
