//! LegacySync starts on a Windows nothing was installed on (R1276).
//!
//! Rust's Windows programs need `VCRUNTIME140.dll`, which comes with
//! Visual C++'s redistributable, not with Windows: without it a program
//! ends with a missing file's box before its first line. That one library
//! is linked in here. The rest of C's runtime (`ucrtbase.dll`) is part of
//! Windows 10 and 11, kept up to date by them, and stays shared.
//!
//! Rule 0: the textbook ways are a setup file that installs Microsoft's
//! 25 MB redistributable (an administrator's yes, on every PC) or the whole
//! runtime linked in (`crt-static`, set for the whole workspace, xtask too).

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let of = |k: &str| std::env::var(k).unwrap_or_default();
    if of("CARGO_CFG_TARGET_ENV") != "msvc" || of("CARGO_CFG_TARGET_FEATURE").contains("crt-static")
    {
        return;
    }
    for arg in [
        "/NODEFAULTLIB:msvcrt.lib",
        "/NODEFAULTLIB:vcruntime.lib",
        "/NODEFAULTLIB:libucrt.lib",
        "/DEFAULTLIB:libcmt.lib",
        "/DEFAULTLIB:libvcruntime.lib",
        "/DEFAULTLIB:ucrt.lib",
    ] {
        println!("cargo::rustc-link-arg-bins={arg}");
    }
}
