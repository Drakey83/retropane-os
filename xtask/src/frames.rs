//! Stack frames of 4 KiB or more (ADR-0001 "Why, and what was fixed"):
//! an ARM load reaches 4,095 bytes from its base, so a function whose frame
//! is that big reaches its locals beyond it from `sp` with extra adds and
//! a stall each time. With frame pointers off, `r11` no longer covers the
//! far side: LZ4's text compress lost 6.2% this way (its 8 KiB hash table
//! in the loop's frame). `cargo xtask cross` lists every such frame in every
//! image and fails on one not in [`REVIEWED`], so a new one is looked at.

use std::path::Path;
use std::process::Command;

/// Functions allowed a frame of 4 KiB or more, each reviewed: run once or
/// for setup, not a hot loop (2026-10-22). `<image>: <function>`.
pub const REVIEWED: &[&str] = &[
    // The film engine's opening of a film (R1111, 2026-12-25, Claude's call,
    // the owner's delegation 2026-11-30): once a film, no loop in it, on the
    // program's own 24 KiB stack; the parsed file and the player are made
    // there and moved into their place.
    "rp-film-program: <rp_video::call::Program>::open",
    // An app's opening (2026-12-17, Claude's call, the owner's delegation
    // 2026-11-30): `rp_app_entry` makes the app's state once a fresh
    // opening, on the shell's 40 KiB stack (shell/today/build.rs), and its
    // frame is gone before the app's first event. Windows Mobile's parity
    // rows grew the state past the line (Wireless 5,728 B, made whole and
    // moved; Contacts 5,160 B and Calendar 4,304 B, made a field at a time,
    // their arrays' temporaries kept apart). Building each field straight
    // into the slot takes them back under it: R833.
    "rp-app-wireless: rp_app_entry",
    "rp-app-contacts: rp_app_entry",
    "rp-app-calendar: rp_app_entry",
    // The radio's two connections made once at the start (R1051, 2026-12-24,
    // Claude's call, the owner's delegation 2026-11-30): each in a frame of
    // its own, so the station's (17 KB) and the side's (5 KB) are never on
    // the stack together and never under the loop (inlined into the image's
    // main they took rp-today's deepest path to 78%; apart, 62%); run once,
    // before the Wi-Fi's first pass.
    "rp-today: rp_today::osradio::make_radio",
    "rp-today: rp_today::osradio::make_side",
    // The benchmark that calls `rp_lz4::compress`: the 8 KiB table lives
    // here on purpose, out of the loop's frame.
    "rp-probe: rp_bench_suite::target::lz4::{closure#0}",
    "rp-bench: rp_bench_suite::target::lz4::{closure#0}",
    "rp-probe: rp_bench_suite::target::frames",
    "rp-bench: rp_bench_suite::target::frames",
    // TLS's hello (R642): core's stable sort keeps a 4 KiB work area in its
    // frame, and rustls sorts the server's key shares (two or three) with it
    // once a connection, on TLS's program's own 24 KB stack (its room's,
    // shell/today/src/image/held.rs; os-slim F6), never the shell's. Not
    // ours to rewrite.
    "rp-tls-program: core::slice::sort::stable::driftsort_main::<rustls::msgs::handshake::KeyShareEntry, <[rustls::msgs::handshake::KeyShareEntry]>::sort_by_key<core::option::Option<usize>, <rustls::client::tls13::KeyShares>::entries::{closure#0}>::{closure#0}, alloc::vec::Vec<rustls::msgs::handshake::KeyShareEntry>>",
    // The 3D renderer's set-up benchmark (R88): renderers (~5 KiB each)
    // made and held here; the timed frames run in the renderer's own
    // functions through `&mut self`, in their own small frames.
    "rp-bench: rp_bench_suite::render3d::one",
    "rp-bench: rp_bench_suite::render3d::button",
    "rp-probe: rp_probe::image::main",
    // The audio S2 test image (measured 2026-12-09: 4,120 B): main holds
    // the test rig, whose mixer (3,240 B at sp+328, grown past the line
    // by the bass and treble tone's filter state, ADR-0032 S6) lives for
    // the whole run; the mixing runs in `Mixer::mix`, `tick` and
    // `writable`, each its own function with its own small frame.
    "rp-audio-s2: rp_audio_s2::image::main",
    "rp-bench: rp_bench::image::main",
    "rp-mbx3d-api: rp_mbx3d_api::image::s1",
    "rp-mbx3d-api: rp_mbx3d_api::image::s2",
    "rp-mbx3d-api: rp_mbx3d_api::image::s3",
    "rp-mbx3d-api: rp_mbx3d_api::image::s4",
    "rp-mbx3d-api: rp_mbx3d_api::image::s5",
    "rp-mbx3d-api: rp_mbx3d_api::image::s6_s7",
    "rp-mbx3d-api: rp_mbx3d_api::image::s9",
    "rp-gpubench: rp_gpubench::image::g1",
    "rp-gpubench: rp_gpubench::image::g2",
    "rp-gpubench: rp_gpubench::image::g3",
    "rp-gpubench: rp_gpubench::image::g4a",
    "rp-gpubench: rp_gpubench::image::w2",
    "rp-gpubench: rp_gpubench::image::w3",
    // The game runs' set-up, in the GC2DX variant's build (R189, 2026-11-09;
    // other variants inline them away): the mesh and its texture copies
    // built once a render and the content map once a run, outside the
    // render the run times (its time is the 3D core's, polled).
    "rp-gpubench: rp_gpubench::image::gc2_set_mesh",
    "rp-gpubench: rp_gpubench::image::content_map2",
    "rp-gpubench: rp_gpubench::image::gc2_games",
    // The half-size routes' mesh set-up (GC2CA's, used by R101, R102 and
    // R108's route runs; first built since this review on 2026-11-12, the
    // owner's remaining list item 3): `mesh_frame_in`'s slots built once a
    // render, before it, outside the render the runs time (the 3D core's,
    // polled), as `gc2_set_mesh` above.
    "rp-gpubench: rp_gpubench::image::gc2ca_set_mesh",
    // GC2CP's set-up in R102's builds (the same day): a route's renderer
    // taken or made (`gc2cp_take`, `gc2cp_conv_new`) before each frame, and
    // the per-clock loop over ways and frames (`gc2cp_clock`), which only
    // calls the functions that time the frames (the times are taken inside
    // `gc2cp_plain` and `gc2cp_inflight`, not across this frame).
    "rp-gpubench: rp_gpubench::image::gc2cp_take",
    "rp-gpubench: rp_gpubench::image::gc2cp_clock",
    "rp-gpubench: rp_gpubench::image::gc2cp_conv_new",
    // `gc2cp_conv_release` gives the conversion renderer back (set-up);
    // `gc2cp_inflight` is way (e)'s frame loop (route 2, two in flight): its
    // locals are touched a few times a frame against 2-5 ms frames, the
    // lists written and the core polled in the renderer's own functions,
    // so a stall a local is under 0.01% of the time it measures.
    "rp-gpubench: rp_gpubench::image::gc2cp_conv_release",
    "rp-gpubench: rp_gpubench::image::gc2cp_inflight",
    // Run E's E2 (first built for the X51v 2026-12-02, R465): the 8-bit
    // layer's texels written and a renderer (~5 KiB) made here, set-up;
    // the timed frames run in `full` and the renderer's own functions.
    "rp-gpubench: rp_gpubench::image::e2_draw",
    // rp-wifistart's power-save step (ADR-0041 S2, 2026-12-09): the
    // link layer (`rp_wifi::Link`, its two CCMP keys ~1 KiB) and a frame
    // buffer live here for the step; its loop waits on the chip (5 ms naps,
    // PC Card bus cycles of ~1 us each), so a stall a local is far below
    // 0.01% of a pass.
    "rp-wifistart: rp_wifistart::image::ps_step::<rp_hal_pxa27x::Mmio, rp_wifistart::image::Tee>",
    // rp-wifinet's steps (ADR-0041 S3, 2026-12-09): the session (SAE's
    // and the handshake's state), the network heard and the radio live
    // here for the run, each step's code once; the serving loop is
    // `serve_until`, never inlined, in its own frame.
    "rp-wifinet: rp_wifinet::image::run",
    // its session made into its static slot once (Session::start inlined
    // there); the frame is gone before the ring is served.
    "rp-wifinet: <rp_hal_pxa27x::global::Slot<rp_wifi::session::Session>>::put_with::<rp_wifinet::image::run::{closure#10}>",
    "rp-cftime: rp_cftime::image::run",
    "rp-storfast: rp_storfast::image::run",
    "rp-noise: rp_noise::image::main",
    "rp-looks: rp_looks::image::read_photo",
    "rp-looks: rp_looks::image::main",
    // The loader's guard, rebuilt at a card change or after a write the
    // loader made, and the format: set-up, not a loop; the Guard and the
    // volume are made on the stack and moved. Found by `cargo xtask stacks`
    // (2026-10-31: the Thumb image's frames were invisible to the check
    // below); to be made in place on the loader's next device run (R149).
    "rp-loader: <rp_loader::image::CfLun>::refresh_guard",
    "rp-loader: <rp_loader::image::Lun>::refresh_guard",
    "rp-loader: <rp_fat::exfat::ExVolume<rp_loader::image::Fed>>::guard",
    "rp-loader: rp_fat::mkfs::write::<rp_loader::image::Fed>",
    "rp-loader: <core::option::Option<&mut [u32]>>::and_then::<&mut rp_loader::image::mtp::Tables, <rp_loader::image::mtp::Tables>::new>",
];

/// Hot loops kept out of their callers' big frames by `#[inline(never)]`:
/// each must stay a function of its own in the image named, or the loop is
/// back in the caller's frame (reviewed above for its setup, not the loop).
pub const APART: &[(&str, &str)] = &[("rp-probe", "rp_lz4::compress_k")];

/// The functions in `disassembly` (`llvm-objdump -d -C`) that make a frame
/// of 4 KiB or more (`sub sp, sp, #N`, N >= 4096): (function, bytes).
pub fn big_frames(disassembly: &str) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    let mut function = String::new();
    for line in disassembly.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_suffix(">:").and_then(|l| l.split_once(" <")) {
            function = name.1.to_string();
            continue;
        }
        let Some(rest) = t.split_once("sub\tsp, sp, #").map(|(_, r)| r) else {
            continue;
        };
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = n.parse::<u32>()
            && n >= 4096
            && !out.iter().any(|(f, _)| *f == function)
        {
            out.push((function.clone(), n));
        }
    }
    out
}

/// Checks every image in `release`: a frame of 4 KiB or more outside
/// [`REVIEWED`] fails.
pub fn check(release: &Path, images: &[&str]) -> Result<(), String> {
    let mut objdump = crate::sdkit::objcopy();
    objdump.set_file_name(if cfg!(windows) {
        "llvm-objdump.exe"
    } else {
        "llvm-objdump"
    });
    let mut new = Vec::new();
    for image in images {
        let elf = release.join(image);
        if !elf.is_file() {
            continue;
        }
        let out = Command::new(&objdump)
            .args(["-d", "-C", "--no-show-raw-insn"])
            .arg(&elf)
            .output()
            .map_err(|e| format!("llvm-objdump: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for (_, function) in APART.iter().filter(|(i, _)| i == image) {
            if !text.contains(&format!(" <{function}")) {
                new.push(format!(
                    "{image}: {function} is no longer a function of its own (inlined into a big frame)"
                ));
            }
        }
        for (function, bytes) in big_frames(&text) {
            let entry = format!("{image}: {function}");
            if !REVIEWED.contains(&entry.as_str()) {
                new.push(format!("{entry} ({bytes} B)"));
            }
        }
    }
    if new.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "stack frames of 4 KiB or more, not reviewed (xtask/src/frames.rs: a hot loop in such a \
             frame pays two adds and a stall a local; keep big arrays out of the loop's frame, or \
             review and list it):\n  {}",
            new.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_big_frame_once_by_function() {
        let dis = "\
a801ce94 <rp_lz4::compress_k::<82951117>>:
a801ce94:      \tpush\t{r4, r5, lr}
a801ce98:      \tsub\tsp, sp, #44
a800d000 <rp_bench_suite::target::lz4::{closure#0}>:
a800d004:      \tsub\tsp, sp, #4096
a800d008:      \tsub\tsp, sp, #8192
a800e000 <small>:
a800e004:      \tsub\tsp, sp, #4095
";
        assert_eq!(
            big_frames(dis),
            [("rp_bench_suite::target::lz4::{closure#0}".to_string(), 4096)]
        );
    }

    #[test]
    fn a_frame_of_exactly_4_kib_counts() {
        let dis = "a <f>:\n  b:\tsub\tsp, sp, #4096\n";
        assert_eq!(big_frames(dis), [("f".to_string(), 4096)]);
        assert!(big_frames("a <f>:\n  b:\tsub\tsp, sp, #4095\n").is_empty());
    }
}
