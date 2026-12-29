//! LegacySync's programs start on a Windows nothing was installed on
//! (R1276, `build.rs`).
#![cfg(all(windows, target_env = "msvc"))]

#[test]
fn no_program_needs_visual_c_s_redistributable() {
    for exe in [
        env!("CARGO_BIN_EXE_legacysync"),
        env!("CARGO_BIN_EXE_legacysync-window"),
        env!("CARGO_BIN_EXE_ceappmgr"),
    ] {
        let file = std::fs::read(exe).unwrap().to_ascii_lowercase();
        for dll in [&b"vcruntime140"[..], b"msvcp140"] {
            let needs = file.windows(dll.len()).any(|w| w == dll);
            assert!(!needs, "{exe} needs {}", String::from_utf8_lossy(dll));
        }
    }
    // It runs, and ends by itself, with the library linked in.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_legacysync"))
        .output()
        .unwrap();
    assert!(out.status.code().is_some_and(|c| (1..=2).contains(&c)));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"));
}
