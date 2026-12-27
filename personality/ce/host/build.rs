//! Links the host as a user process image (`hal/user/user.x`) at the start
//! of Game Mode's large region, above the program it loads (ADR-0043 rule
//! 1), keeping its relocations for `cargo xtask` to package.

fn main() {
    println!("cargo:rerun-if-changed=../../../hal/user/user.x");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../../hal/user/user.x");
        println!("cargo:rustc-link-arg-bins=--defsym=__rp_image_base=0x78000000");
        println!("cargo:rustc-link-arg-bins=--emit-relocs");
    }
}
