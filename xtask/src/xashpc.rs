//! Half-Life's port built for the PC, inside LegacySync (R620; the owner,
//! 2026-12-08: "build the PC engine version now, make it much faster ...
//! it needs to be built into LegacySync"): a recording's game played from
//! its demo into the video's frames at the PC's own speed.
//!
//! Iterate, don't imitate (rule 0). GoldSrc makes a demo's video with its
//! own renderer on the PC (`playdemo`, `startmovie`): the same play, not
//! the X51v's pictures. `rec-video` played the demo in the whole emulated
//! X51v (exact, 0.55 s a frame: a minute of play about 17 minutes; 15
//! emulators at once still stalled, os-0013). Ours: the X51v's own C (the
//! engine, ref_rp's emitter, our platform files, picolibc and our C++
//! runtime, the same sources and options) compiled for x86-64 instead of
//! the ARM, its frames' words fed by the device's own Rust feed into the
//! emulator's own 2700G model (`hw/display/intel-2700g.c` at the pinned
//! fork release, its tile accelerator and 3D core as a library): the same
//! words drawn by the same model, so the same pixels as the emulator's
//! video, at native speed with hardware floats in place of the ARM's
//! software ones (IEEE either way, rounded alike).
//!
//! The parts keep the X51v's licence lines (ADR-0039, docs/research/
//! half-life-licences.md): the engine with its renderer and our platform
//! files is one DLL (GPL-3.0-or-later), the game's client library another
//! (the SDK's licence, never linked into the engine), each with its own
//! copy of the C library and the port layer's thin face, which calls
//! LegacySync through a table it is given.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cc;

/// The 2700G model's file in our QEMU fork.
const MODEL_FILE: &str = "hw/display/intel-2700g.c";

/// The two pieces of the model the PC build takes, each from its first
/// line's text to the line before its end's: the tile accelerator's types,
/// and the 3D section (the core and the tile accelerator, to the device's
/// own register dispatch).
const MODEL_PIECES: [(&str, &str, &str); 2] = [
    (
        "mbx_ta_types.inc",
        "/* The tile accelerator's words a vertex at most",
        "struct Intel2700GState {",
    ),
    (
        "mbx_3d.inc",
        "/*\n * The MBX 3D core's direct path",
        "static bool i2700g_event_reg",
    ),
];

/// The fork's checkout (`RETROPANE_QEMU_SRC`, else beside this one).
fn fork(root: &Path) -> PathBuf {
    std::env::var_os("RETROPANE_QEMU_SRC")
        .map_or_else(|| root.join("..").join("retropane-qemu"), PathBuf::from)
}

/// The model's pieces at the pinned release ([`crate::emu::QEMU_RELEASE`]),
/// written into `dir`. The emulator's own release is built from that tag,
/// so the PC draws with the emulator's model, never a copy that drifts.
fn model_pieces(root: &Path, dir: &Path) -> Result<(), String> {
    let src = fork(root);
    let tag = crate::emu::QEMU_RELEASE;
    let out = Command::new("git")
        .arg("-C")
        .arg(&src)
        .args(["show", &format!("{tag}:{MODEL_FILE}")])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "the 2700G model at {tag} isn't in {} (RETROPANE_QEMU_SRC names the fork's checkout): {}",
            src.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8(out.stdout).map_err(|e| format!("{MODEL_FILE}: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (file, start, end) in MODEL_PIECES {
        let mut piece = model_piece(&text, start, end)
            .ok_or_else(|| format!("{MODEL_FILE} at {tag}: no piece from {start:?} to {end:?}"))?
            .to_string();
        for (from, to) in MODEL_FAST {
            if piece.contains(from) {
                if piece.matches(from).count() != 1 {
                    return Err(format!("{MODEL_FILE} at {tag}: {from:?} isn't there once"));
                }
                piece = piece.replacen(from, to, 1);
            } else if file == "mbx_3d.inc" {
                return Err(format!(
                    "{MODEL_FILE} at {tag}: {from:?} has changed: the PC's speed-up needs looking at again"
                ));
            }
        }
        let at = dir.join(file);
        std::fs::write(
            &at,
            format!("/* {MODEL_FILE} at {tag}, our QEMU fork */\n{piece}"),
        )
        .map_err(|e| format!("{}: {e}", at.display()))?;
    }
    Ok(())
}

/// The model's per-pixel loop, a pixel tested only inside its triangle's
/// bounds and one pixel more (R620). A pixel outside them fails the
/// inside test anyway (the triangle is the hull of its corners, and the
/// edge sums of floats' differences in doubles are exact to far below a
/// pixel), and a pixel that fails it changes nothing: the same picture,
/// fewer tests. A corner that isn't a finite number keeps the whole tile.
/// To go into the fork itself, the emulator faster too (R620's note).
const MODEL_FAST: [(&str, &str); 1] = [(
    "    for (py = 0; py < M3_TILE_H; py++) {\n        for (px = 0; px < M3_TILE_W; px++) {",
    "    int px0 = 0, px1 = M3_TILE_W, py0 = 0, py1 = M3_TILE_H;\n\
     \x20   if (isfinite(v[0].x) && isfinite(v[1].x) && isfinite(v[2].x) &&\n\
     \x20       isfinite(v[0].y) && isfinite(v[1].y) && isfinite(v[2].y)) {\n\
     \x20       double lx = fmin(fmin(v[0].x, v[1].x), v[2].x) - t->x - 1.5;\n\
     \x20       double hx = fmax(fmax(v[0].x, v[1].x), v[2].x) - t->x + 1.0;\n\
     \x20       double ly = fmin(fmin(v[0].y, v[1].y), v[2].y) - t->y - 1.5;\n\
     \x20       double hy = fmax(fmax(v[0].y, v[1].y), v[2].y) - t->y + 1.0;\n\
     \x20       px0 = lx <= 0 ? 0 : lx >= M3_TILE_W ? M3_TILE_W : (int)lx;\n\
     \x20       px1 = hx <= 0 ? 0 : hx >= M3_TILE_W ? M3_TILE_W : (int)ceil(hx);\n\
     \x20       py0 = ly <= 0 ? 0 : ly >= M3_TILE_H ? M3_TILE_H : (int)ly;\n\
     \x20       py1 = hy <= 0 ? 0 : hy >= M3_TILE_H ? M3_TILE_H : (int)ceil(hy);\n\
     \x20   }\n\
     \x20   for (py = py0; py < py1; py++) {\n        for (px = px0; px < px1; px++) {",
)];

/// `text` from the line `start` begins to the line `end` begins, once each.
fn model_piece<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let a = text.find(start)?;
    if text[a + 1..].contains(start) {
        return None;
    }
    let b = a + text[a..].find(end)?;
    Some(&text[a..b])
}

/// `cargo xtask xash-pc`: the PC's C library and C++ runtime, then the
/// port's parts, built for the PC.
///
/// # Errors
/// A download failed, or a file did not compile.
pub fn build(root: &Path) -> Result<(), String> {
    let tc = cc::toolchain(root)?;
    let libc = cc::libc_for(root, &tc, &cc::PC)?;
    cc::program(root, &tc, &libc, "rpcxx", &root.join("ports/libc"))?;
    let out = root.join("target").join("xash-pc");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    // The X51v's parts, as its build lists them, but the two a demo's
    // playing never loads: the server (a demo is the client's alone) and
    // the menu (no menu is drawn into a video).
    let mut lists: Vec<(&str, PathBuf)> = Vec::new();
    for mut part in crate::xash::parts(root, 0) {
        if matches!(part.name, "server" | "menu") {
            continue;
        }
        if part.name == "mpg123" {
            // The MP3 decoder's ARM routines are the ARM's: the generic C
            // ones here (a video's game is silent; R620 notes the sound).
            for f in &mut part.flags {
                if f == "-DOPT_ARM=1" {
                    *f = "-DOPT_GENERIC=1".into();
                }
            }
            part.sources
                .retain(|f| f.extension().is_none_or(|x| x != "S"));
        }
        // FreeVGUI's class-size checks are off on this build (our SDK
        // patch, `vgui.h`: no VGUI library of this layout exists to match).
        let t0 = std::time::Instant::now();
        let (list, n) = crate::xash::compile(root, &tc, &libc, &out, &part)?;
        eprintln!(
            "    xash-pc: {} built for the PC: {n} files in {:.0} s",
            part.name,
            t0.elapsed().as_secs_f32()
        );
        lists.push((part.name, at_list(&list)));
    }
    // The port-layer face every DLL carries (its own picolibc's calls
    // answered through LegacySync's table).
    // compiled as the engine is (its `_GNU_SOURCE` sets picolibc's
    // `struct stat` to the time-spec layout: one layout on both sides)
    let face = c_file(
        root,
        &tc,
        &libc,
        &out,
        &root.join("ports/xash/pc/face_pc.c"),
        &["-D_GNU_SOURCE=1"],
    )?;
    let list_of = |part: &str| {
        lists
            .iter()
            .find(|l| l.0 == part)
            .map(|l| l.1.clone())
            .ok_or_else(|| format!("xash-pc: the {part} part wasn't built"))
    };
    // As on the X51v (xash.rs `PLAN`, ADR-0039 rule 5): the file system
    // and the renderer inside the engine, each part's own names renamed
    // `rp_<part>_` so none meets the engine's, and the engine asking
    // them for their entry points by name from `rp_inner_libraries`.
    let mut engine = vec![face.clone(), list_of("engine")?];
    let mut libs = Vec::new();
    for (part, asked, exports) in INNER {
        let prefix = format!("rp_{part}_");
        let objs = renamed(
            &tc,
            &list_of(part)?,
            &out.join(format!("{part}-inner")),
            &prefix,
        )?;
        engine.push(objs);
        libs.push((asked, prefix, exports));
    }
    let table = out.join("inner_pc.c");
    write_if_changed(&table, &inner_c(&libs))?;
    engine.push(c_file(root, &tc, &libc, &out, &table, &[])?);
    let dlls = out.join("dll");
    std::fs::create_dir_all(&dlls).map_err(|e| format!("{}: {e}", dlls.display()))?;
    link_dll(&tc, &libc, &engine, &dlls.join("engine.dll"))?;
    // The client: its own module, as on the X51v.
    link_dll(
        &tc,
        &libc,
        &[face, list_of("client")?],
        &dlls.join("client.dll"),
    )?;
    // The 2700G model: the fork's tile accelerator and 3D core.
    let mdir = out.join("mbx");
    std::fs::create_dir_all(&mdir).map_err(|e| format!("{}: {e}", mdir.display()))?;
    model_pieces(root, &mdir)?;
    let inc = format!("-I{}", mdir.display());
    let mbx = c_file(
        root,
        &tc,
        &libc,
        &mdir,
        &root.join("ports/xash/pc/mbx_pc.c"),
        &[&inc],
    )?;
    link_dll(&tc, &libc, &[mbx], &dlls.join("rp-2700g.dll"))?;
    eprintln!("    xash-pc: the game's DLLs are in {}", dlls.display());
    Ok(())
}

/// The parts linked inside the engine, the names the engine asks for
/// them by, and the functions each gives it (the X51v's build finds the
/// same ones by their export marks: its `engine-inner.S`).
const INNER: [(&str, &str, &[&str]); 2] = [
    (
        "filesystem",
        "filesystem_stdio",
        &["CreateInterface", "GetFSAPI"],
    ),
    ("ref_soft", "ref_soft", &["GetRefAPI"]),
];

/// A response file's objects named as the linker reads them (`@list`).
fn at_list(list: &Path) -> PathBuf {
    PathBuf::from(format!("@{}", list.display()))
}

/// The objects of `list` (`@` and its response file) with every name
/// they define renamed `prefix` + name, refs among them too, into `dir`:
/// COFF has no partial link to hide a part's names behind, so each of its
/// objects is renamed alike. Returns them, as one response file.
fn renamed(tc: &cc::Toolchain, list: &Path, dir: &Path, prefix: &str) -> Result<PathBuf, String> {
    let rsp = list.to_string_lossy();
    let rsp = Path::new(rsp.trim_start_matches('@'));
    let text = std::fs::read_to_string(rsp).map_err(|e| format!("{}: {e}", rsp.display()))?;
    let objs: Vec<PathBuf> = text
        .split_whitespace()
        .map(|w| PathBuf::from(w.trim_matches('"')))
        .collect();
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let nm = Command::new(tc.tool("llvm-nm"))
        .args(["--defined-only", "--extern-only", "-j"])
        .args(&objs)
        .output()
        .map_err(|e| format!("llvm-nm: {e}"))?;
    if !nm.status.success() {
        return Err(format!("llvm-nm: {}", String::from_utf8_lossy(&nm.stderr)));
    }
    let mut names: Vec<String> = String::from_utf8_lossy(&nm.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.ends_with(':'))
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    let map = dir.join("renames.txt");
    let body: String = names.iter().map(|n| format!("{n} {prefix}{n}\n")).collect();
    std::fs::write(&map, body).map_err(|e| format!("{}: {e}", map.display()))?;
    let mut out_list = String::new();
    for (k, o) in objs.iter().enumerate() {
        let to = dir.join(format!("{k:04}.o"));
        let st = Command::new(tc.tool("llvm-objcopy"))
            .arg(format!("--redefine-syms={}", map.display()))
            .arg(o)
            .arg(&to)
            .status()
            .map_err(|e| format!("llvm-objcopy: {e}"))?;
        if !st.success() {
            return Err(format!("{}: not renamed", o.display()));
        }
        out_list.push_str(&format!(
            "\"{}\"\n",
            to.display().to_string().replace('\\', "/")
        ));
    }
    let rsp = dir.join("objects.rsp");
    std::fs::write(&rsp, out_list).map_err(|e| format!("{}: {e}", rsp.display()))?;
    Ok(at_list(&rsp))
}

/// `rp_inner_libraries` in C (lib_rp.c's layout, pointers the PC's
/// width), each part's exports sorted by name (its lookup is a binary
/// search).
fn inner_c(libs: &[(&str, String, &[&str])]) -> String {
    let mut s = String::from(
        "/* cargo xtask xash-pc: the libraries inside the engine (lib_rp.c) */\n\
         struct rp_export { const char *name; void *function; };\n\
         struct rp_inner { const char *name; const struct rp_export *exports; unsigned count; };\n",
    );
    for (i, (_, prefix, names)) in libs.iter().enumerate() {
        let mut names = names.to_vec();
        names.sort_unstable();
        for n in &names {
            s.push_str(&format!("extern char {prefix}{n}[];\n"));
        }
        s.push_str(&format!(
            "static const struct rp_export exports{i}[] = {{\n"
        ));
        for n in &names {
            s.push_str(&format!("\t{{ \"{n}\", {prefix}{n} }},\n"));
        }
        s.push_str("};\n");
    }
    s.push_str("const struct rp_inner rp_inner_libraries[] = {\n");
    for (i, (asked, _, names)) in libs.iter().enumerate() {
        s.push_str(&format!(
            "\t{{ \"{asked}\", exports{i}, {} }},\n",
            names.len()
        ));
    }
    s.push_str("\t{ 0, 0, 0 }\n};\n");
    s
}

/// Writes `text` to `path` unless it holds it already (a build's stamps).
fn write_if_changed(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(());
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// One C file of ours compiled for the PC into `out`.
fn c_file(
    root: &Path,
    tc: &cc::Toolchain,
    libc: &cc::Libc,
    out: &Path,
    src: &Path,
    more: &[&str],
) -> Result<PathBuf, String> {
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("c");
    let obj = out.join(format!("{stem}.o"));
    let st = Command::new(tc.tool("clang"))
        .args(&libc.target_flags)
        .args(&libc.include_flags)
        .arg(format!("-I{}", root.join("ports/include").display()))
        .arg(format!("-I{}", root.join("ports/xash/pc").display()))
        .args(more)
        .arg("-c")
        .arg(src)
        .arg("-o")
        .arg(&obj)
        .status()
        .map_err(|e| format!("clang: {e}"))?;
    if !st.success() {
        return Err(format!("{}: didn't compile for the PC", src.display()));
    }
    Ok(obj)
}

/// A DLL linked by lld's MinGW mode: every function exported (the engine
/// asks a module for its entry points by name), its entry the face's
/// `DllMainCRTStartup`, its own picolibc and C++ runtime inside.
fn link_dll(
    tc: &cc::Toolchain,
    libc: &cc::Libc,
    objs: &[PathBuf],
    dll: &Path,
) -> Result<(), String> {
    let mut c = Command::new(tc.tool("ld.lld"));
    c.args(["-m", "i386pep", "--shared", "--entry", "DllMainCRTStartup"])
        .args(["--export-all-symbols", "--gc-sections"])
        .arg("-o")
        .arg(dll)
        .args(objs)
        .arg(libc.lib_dir.join("librpcxx.a"))
        .arg(libc.lib_dir.join("libc.a"));
    if let Some(rt) = builtins(tc) {
        c.arg(rt);
    }
    let o = c.output().map_err(|e| format!("ld.lld: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let head: Vec<&str> = err.lines().take(40).collect();
        return Err(format!(
            "{}: didn't link:
{}",
            dll.display(),
            head.join(
                "
"
            )
        ));
    }
    Ok(())
}

/// Clang's own helper routines for x86-64, from the pinned toolchain.
fn builtins(tc: &cc::Toolchain) -> Option<PathBuf> {
    let lib = tc
        .tool("clang")
        .parent()?
        .parent()?
        .join("lib")
        .join("clang");
    std::fs::read_dir(lib).ok()?.flatten().find_map(|v| {
        let f = v.path().join("lib/windows/clang_rt.builtins-x86_64.lib");
        f.is_file().then_some(f)
    })
}
