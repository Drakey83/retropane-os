//! `cargo xtask mutants [--emu]`: the mutants each test suite must kill
//! (docs/testing.md).
//!
//! A mutant is one deliberate bug: a line of real code changed to what a
//! plausible mistake would leave. Each names the tests that must catch it.
//! The runner applies one at a time, runs those tests, expects them to fail
//! (the mutant is *killed*), and puts the file back. A mutant that survives
//! means a test that doesn't test what it claims: the run fails.
//!
//! Safety: a file is only mutated if git says it has no changes (so a crash
//! mid-run can always be undone with `git checkout`), the original is put
//! back by a guard even if a step errors, and each mutant's text must occur
//! exactly once (a stale entry is reported, never guessed at).

use std::path::{Path, PathBuf};
use std::process::Command;

/// How a mutant is checked.
pub enum Check {
    /// `cargo test` with these arguments must fail.
    Host(&'static [&'static str]),
    /// This emulator check (after a cross build) must fail. Slow: only with
    /// `--emu`.
    Emu(fn(&Path) -> Result<(), String>),
}

/// One deliberate bug.
pub struct Mutant {
    /// What it breaks, in a few words.
    pub name: &'static str,
    /// The file, from the workspace root.
    pub file: &'static str,
    /// The exact original text (must occur once).
    pub from: &'static str,
    /// What the mistake leaves instead.
    pub to: &'static str,
    /// The tests that must kill it.
    pub check: Check,
}

/// `Display::on_screen` ignoring the registers: the mistake the crash
/// boxes made before (drawn where nothing shows on the device).
const CRASH_BOX_FROM: &str = "        self.scanned_out(vram_size)\n            .unwrap_or(Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565))";
const CRASH_BOX_TO: &str =
    "        let _ = vram_size;\n        Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565)";

/// The list. Every security or crash-safety rule with a test gets a mutant
/// here, so the test is known to bite.
pub const MUTANTS: &[Mutant] = &[
    Mutant {
        name: "mixer: wakes only when the mix is about to run out",
        file: "services/audio/src/mixer.rs",
        from: "            .min(ahead_ms.saturating_sub(low_water))
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_low_water_mark_feeds_a_decoder_slow_to_refill",
        ]),
    },
    Mutant {
        name: "C99: another client reads the layer's pixels",
        file: "services/graphics/src/layer.rs",
        from: "        if owner != c.0 || !inside {",
        to: "        if !inside {",
        check: Check::Host(&[
            "-p",
            "rp-graphics",
            "a_client_reads_back_only_its_own_pixels_unless_granted",
        ]),
    },
    Mutant {
        name: "C97: an unkept rain frame asked again for ever",
        file: "shell/core/src/weather_net.rs",
        from: "        } else {
            self.radar_lost |= 1 << f;
        }
        if self.radar_tile.is_none() && self.radar_map {",
        to: "        }
        if self.radar_tile.is_none() && self.radar_map {",
        check: Check::Host(&[
            "-p",
            "rp-shell",
            "a_rain_frame_that_cannot_be_kept_is_asked_once_then_said_unavailable",
        ]),
    },
    Mutant {
        name: "C98: exFAT's staged commit skips the free check",
        file: "kernel/fat/src/exfat.rs",
        from: "            if self.scan(st.first_cluster, st.clusters, scratch)?.0 != Some(st.first_cluster) {",
        to: "            if false {",
        check: Check::Host(&["-p", "rp-fat", "an_exfat_staged_file_is_linked_only_at_the_commit"]),
    },
    Mutant {
        name: "divide-1 cures: taken at divide 2 too",
        file: "drivers/mbx-display/src/clock.rs",
        from: "        self.div == 1 && self.speed.khz() > CURES_ABOVE_KHZ",
        to: "        self.div <= 2 && self.speed.khz() > CURES_ABOVE_KHZ",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "the_cures_are_wanted_only_at_divide_1_above_74_75",
        ]),
    },
    Mutant {
        name: "divide-1 cures: the service ignores the clock",
        file: "services/graphics/src/lib.rs",
        from: "            Cures::ByClock => rp_drv_mbx_display::clock::Rung::now(&mut self.two_d.parts().0.regs)
                .needs_sdram_cures(),",
        to: "            Cures::ByClock => false,",
        check: Check::Host(&[
            "-p",
            "rp-graphics",
            "the_divide_1_cures_follow_the_clock_for_screen_1_renders",
        ]),
    },
    Mutant {
        name: "R185 look check's eyes: the page layer never seen over the screen",
        file: "drivers/mbx-display/src/layers.rs",
        from: "    let over_graphics = SCADR_BLEND_POS.extract(vscadr) > SCADR_BLEND_POS.extract(gscadr);",
        to: "    let over_graphics = false;",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "shown_at_rebuilds_the_planes_from_the_registers",
        ]),
    },
    Mutant {
        name: "gpubench GC2Q: the climb up to the memory's failing 156 MHz",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const ABOVE_PLL: [(u32, u32); 4] = [(41, 4), (43, 4), (45, 4), (23, 2)];",
        to: "pub const ABOVE_PLL: [(u32, u32); 4] = [(41, 4), (43, 4), (45, 4), (12, 1)];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2q_climbs_from_133_25_to_149_50_below_the_memorys_failure",
        ]),
    },
    Mutant {
        name: "gpubench GC2Q: FT2's kind left out of the climb",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const ABOVE_SCENES: [Scene; 6] = [\n    Scene::Kind(0),\n    Scene::Kind(1),\n    Scene::Kind(FT2),",
        to: "pub const ABOVE_SCENES: [Scene; 6] = [\n    Scene::Kind(0),\n    Scene::Kind(1),\n    Scene::Kind(0),",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2q_climbs_from_133_25_to_149_50_below_the_memorys_failure",
        ]),
    },
    Mutant {
        name: "gpubench GC2T: a looser timing wraps its field instead of refusing",
        file: "boot/gpubench/src/gc2.rs",
        from: "        if v > 0xF {\n            return None;\n        }\n        out |= v << TIM_SHIFTS[i];",
        to: "        out |= (v & 0xF) << TIM_SHIFTS[i];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2t_loosens_one_field_at_a_time_from_the_rated_timing",
        ]),
    },
    Mutant {
        name: "gpubench GC2T: write recovery left out of the climb",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const TIM_CLIMB: [usize; 3] = [0, 1, 6];",
        to: "pub const TIM_CLIMB: [usize; 3] = [0, 3, 6];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2t_loosens_one_field_at_a_time_from_the_rated_timing",
        ]),
    },
    Mutant {
        name: "gpubench GC2U: the busy layer drawn opaque (hiding the scene)",
        file: "boot/gpubench/src/gc2.rs",
        from: "            slots[2] = Some(flat(BUSY_LAYER, true));",
        to: "            slots[2] = Some(flat(BUSY_LAYER, false));",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2u_busy_tiles_add_one_blended_layer_over_the_same_scene",
        ]),
    },
    Mutant {
        name: "gpubench GC2U: busy tiles on FT2 placed from the screen's corner",
        file: "boot/gpubench/src/gc2.rs",
        from: "        Scene::Kind(FT2) | Scene::Busy(false) => patch_corner(0),",
        to: "        Scene::Kind(FT2) => patch_corner(0),\n        Scene::Busy(false) => (0, 0),",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2u_busy_tiles_add_one_blended_layer_over_the_same_scene",
        ]),
    },
    Mutant {
        name: "gpubench GC2V: the half-texel way not moved",
        file: "boot/gpubench/src/gc2.rs",
        from: "            let d = UV_ONE / 64;",
        to: "            let d = 0;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2v_moves_one_thing_at_a_time_from_ft2",
        ]),
    },
    Mutant {
        name: "gpubench GC2V: the hidden layer drawn over the scene",
        file: "boot/gpubench/src/gc2.rs",
        from: "            (bg, [Some(flat(HIDDEN_LAYER, false)), slots[0], slots[1]])",
        to: "            (bg, [slots[0], slots[1], Some(flat(HIDDEN_LAYER, false))])",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2v_hidden_layer_lies_under_the_whole_scene",
        ]),
    },
    Mutant {
        name: "gpubench GC2Y: the cure leaves textures at texel corners",
        file: "boot/gpubench/src/gc2.rs",
        from: "                let half = UV_ONE / (2 * (8 << tex.code));",
        to: "                let half = 0;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2y_cures_every_scene_with_both_of_gc2vs_cures",
        ]),
    },
    Mutant {
        name: "gpubench GC2Y: the cure without the hidden layer",
        file: "boot/gpubench/src/gc2.rs",
        from: "            Some(flat(HIDDEN_LAYER, false)),
            centre(slots[0]),
            centre(slots[1]),
",
        to: "            centre(slots[0]),
            centre(slots[1]),
            None,
",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2y_cures_every_scene_with_both_of_gc2vs_cures",
        ]),
    },
    Mutant {
        name: "gpubench GC2Z: the clamped-only shifts move wrapping textures too",
        file: "boot/gpubench/src/gc2.rs",
        from: "    if matches!(how, TexFix::ClampUv | TexFix::ClampV) && !clamped {",
        to: "    if matches!(how, TexFix::ClampUv) && !clamped {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2z_fixes_shift_only_what_they_name_and_layer_in_order",
        ]),
    },
    Mutant {
        name: "gpubench GC2Z: one hidden layer whatever the fix asks",
        file: "boot/gpubench/src/gc2.rs",
        from: "    for _ in 0..fx.hidden {",
        to: "    for _ in 0..fx.hidden.min(1) {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2z_fixes_shift_only_what_they_name_and_layer_in_order",
        ]),
    },
    Mutant {
        name: "gpubench GC2AA: the no-layer way given a hidden layer",
        file: "boot/gpubench/src/gc2.rs",
        from: "    fix(TexFix::ClampV, 0, false),\n    // Run GC2AC",
        to: "    fix(TexFix::ClampV, 1, false),\n    // Run GC2AC",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2aa_tries_the_free_cures_and_soaks_every_kind",
        ]),
    },
    Mutant {
        name: "gpubench GC2AA: the control preferred first",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const FREE_PREFER: [usize; 4] = [1, 2, 3, 0];",
        to: "pub const FREE_PREFER: [usize; 4] = [0, 1, 2, 3];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2aa_tries_the_free_cures_and_soaks_every_kind",
        ]),
    },
    Mutant {
        name: "gpubench GC2AB: the climb past the memory's failing 156 MHz",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const LASTPIX_PLL: [(u32, u32); 2] = [(47, 4), (23, 2)];",
        to: "pub const LASTPIX_PLL: [(u32, u32); 2] = [(12, 1), (23, 2)];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2ab_ranks_the_hidden_layers_on_the_light_kinds_reversed",
        ]),
    },
    Mutant {
        name: "scaler filter: the designed table picked from the wrong end (half size's for every scale)",
        file: "drivers/mbx-display/src/filter.rs",
        from: "            designed::DESIGNED\n                .iter()\n                .rev()",
        to: "            designed::DESIGNED\n                .iter()",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "designed_picks_never_filtering_less_than_the_scale_needs",
        ]),
    },
    Mutant {
        name: "mved: the YUY2 destination stride back in 4-byte units (the X51v's first run)",
        file: "drivers/mved/src/lib.rs",
        from: "    let dst_field = job.dst_stride / 8;",
        to: "    let dst_field = job.dst_stride / 4;",
        check: Check::Host(&[
            "-p",
            "rp-drv-mved",
            "the_yuy2_job_writes_the_found_fields_start_last",
        ]),
    },
    Mutant {
        name: "scaler filter: weights 64 times too big (the bug found building it)",
        file: "drivers/mbx-display/src/filter.rs",
        from: "let q = 2 * i128::from(ONE) * raw[k];",
        to: "let q = 128 * i128::from(ONE) * raw[k];",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "fitted_sets_sum_to_one_at_every_phase_at_every_scale",
        ]),
    },
    Mutant {
        name: "scaler filter: the remainder not put back, phases off by a rounding",
        file: "drivers/mbx-display/src/filter.rs",
        from: "out_b[fix] = (i128::from(out_b[fix]) + left / mult(fix)) as i8;",
        to: "out_b[fix] = (i128::from(out_b[fix])) as i8;",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "fitted_sets_sum_to_one_at_every_phase_at_every_scale",
        ]),
    },
    Mutant {
        name: "scaler filter: Linux's set swapped for another when the plane scales",
        file: "drivers/mbx-display/src/layers.rs",
        from: "ScalerFilter::Mbxfb => SCALER_FILTER,",
        to: "ScalerFilter::Mbxfb => Filter::NEAREST.words(),",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "the_scaler_filter_loads_only_when_the_plane_scales_and_before_it_does",
        ]),
    },
    Mutant {
        name: "gpubench GC2AD: the night soak's second cure is the ring again",
        file: "boot/gpubench/src/gc2.rs",
        from: "        s[n + 1] = Scene::Fix(b, 2);",
        to: "        s[n + 1] = Scene::Fix(b, 7);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2ad_soaks_every_kind_alternating_the_ring_and_one_full_layer_reversed",
        ]),
    },
    Mutant {
        name: "gpubench GC2AD: the both-cures way is one full layer again",
        file: "boot/gpubench/src/gc2.rs",
        from: "            s[n] = Scene::Fix(b, 8);",
        to: "            s[n] = Scene::Fix(b, 2);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2ad_soaks_every_kind_alternating_the_ring_and_one_full_layer_reversed",
        ]),
    },
    Mutant {
        name: "gpubench GC2AC: the ring fixes draw no ring",
        file: "boot/gpubench/src/gc2.rs",
        from: "    if fx.ring {
        for d in slots.iter().flatten() {",
        to: "    if fx.ring && fx.busy {
        for d in slots.iter().flatten() {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2z_fixes_shift_only_what_they_name_and_layer_in_order",
        ]),
    },
    Mutant {
        name: "gpubench GC2AC: the ring reaches half a tile, not the corner's tiles",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const RING_REACH: i32 = 16;",
        to: "pub const RING_REACH: i32 = 4;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2ac_ring_covers_the_textured_edges_once_and_stays_hidden",
        ]),
    },
    Mutant {
        name: "hal-mem: the one-pass check misses the last word",
        file: "hal/mem/src/lib.rs",
        from: "        differ += u32::from(v != w);",
        to: "        differ += u32::from(v != w && i + 1 < want.len());",
        check: Check::Host(&[
            "-p",
            "rp-hal-mem",
            "read_compare_reads_every_word_and_counts_the_differing_ones",
        ]),
    },
    Mutant {
        name: "hal-mem: the one-pass check reads past the run",
        file: "hal/mem/src/lib.rs",
        from: "    let src = buf.get(offset..offset.checked_add(bytes)?)?;",
        to: "    let src = buf.get(offset..)?;",
        check: Check::Host(&[
            "-p",
            "rp-hal-mem",
            "read_compare_reads_every_word_and_counts_the_differing_ones",
        ]),
    },
    Mutant {
        name: "gpubench GC2P: the mirror only in the new orders",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const FAST_ALL_ORDERS: [usize; 5] = [0, 3, 4, 10, 11];",
        to: "pub const FAST_ALL_ORDERS: [usize; 5] = [0, 3, 4, 9, 11];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2p_keeps_the_scenes_that_went_wrong_and_every_order_where_it_matters",
        ]),
    },
    Mutant {
        name: "mbx3d-render: columns reversed reads each row from the left",
        file: "drivers/mbx3d-render/src/tiles.rs",
        from: "            .flat_map(move |y| (0..cols).rev().map(move |x| y * cols + x))",
        to: "            .flat_map(move |y| (0..cols).map(move |x| y * cols + x))",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "columns_reversed_keeps_rows_top_down_and_reads_each_from_the_right",
        ]),
    },
    Mutant {
        name: "gpubench GC2O: the mirror's corner left where the original's was",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const MIRRORED_QUAD: (i32, i32, i32, i32) = (37, 45, 400, 560);",
        to: "pub const MIRRORED_QUAD: (i32, i32, i32, i32) = (43, 45, 400, 560);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2o_runs_every_scene_in_the_new_orders_and_the_first_ten_in_all_three",
        ]),
    },
    Mutant {
        name: "gpubench GC2O: the first ten scenes without columns reversed",
        file: "boot/gpubench/src/gc2.rs",
        from: "        w[n + 2] = (s, COLUMNS_REVERSED);",
        to: "        w[n + 2] = (s, REVERSED);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2o_runs_every_scene_in_the_new_orders_and_the_first_ten_in_all_three",
        ]),
    },
    Mutant {
        name: "gpubench GC2L: the second target a whole number of rows on",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const SWEEP_AT_OFFSET: u32 = 0x8000;",
        to: "pub const SWEEP_AT_OFFSET: u32 = 0x7800;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2l_sweeps_the_corner_over_rows_and_tiles_and_moves_the_target",
        ]),
    },
    Mutant {
        name: "gpubench GC2L: option C's arm off the screen's 0x0",
        file: "boot/gpubench/src/gc2.rs",
        from: "    w[2].at = SWEEP_AT_SCREEN;",
        to: "    w[2].at = INSIDE_AT;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2l_sweeps_the_corner_over_rows_and_tiles_and_moves_the_target",
        ]),
    },
    Mutant {
        name: "gpubench GC2L: no arm with the tiles reversed",
        file: "boot/gpubench/src/gc2.rs",
        from: "    w[3].reverse = true;",
        to: "    w[3].reverse = false;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2l_sweeps_the_corner_over_rows_and_tiles_and_moves_the_target",
        ]),
    },
    Mutant {
        name: "mbx3d-render: the reversed tiles in row order after all",
        file: "drivers/mbx3d-render/src/tiles.rs",
        from: "                let b = 31 - w.leading_zeros() as usize;",
        to: "                let b = w.trailing_zeros() as usize;",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "the_reverse_order_is_every_tile_once_descending",
        ]),
    },
    Mutant {
        name: "gpubench GC2L: the row sweep one row short",
        file: "boot/gpubench/src/gc2.rs",
        from: "            quad: (43, 45, 400, 547 + r as i32),",
        to: "            quad: (43, 45, 400, 546 + r as i32),",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2l_sweeps_the_corner_over_rows_and_tiles_and_moves_the_target",
        ]),
    },
    Mutant {
        name: "gpubench GC2L: the tile sweep's corner at the tile's start",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const SWEEP_IN_TILE: (i32, i32) = (3, 13);",
        to: "pub const SWEEP_IN_TILE: (i32, i32) = (0, 0);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2l_sweeps_the_corner_over_rows_and_tiles_and_moves_the_target",
        ]),
    },
    Mutant {
        name: "gpubench GC2K: the shift on a tile seam",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const PATCH_SHIFT: (i32, i32) = (3, 5);",
        to: "pub const PATCH_SHIFT: (i32, i32) = (8, 16);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2k_ways_move_the_quad_off_the_seams_and_tell_the_two_places_apart",
        ]),
    },
    Mutant {
        name: "gpubench GC2K: a pixel placed against FT2's corner, not its way's",
        file: "boot/gpubench/src/gc2.rs",
        from: "    let (rx, ry) = (x - cx + fx, y - cy + fy);",
        to: "    let (rx, ry) = (x - fx + fx, y - fy + fy);\n    let _ = (cx, cy);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2k_ways_move_the_quad_off_the_seams_and_tell_the_two_places_apart",
        ]),
    },
    Mutant {
        name: "gpubench GC2K: the shifted way's quad left in place",
        file: "boot/gpubench/src/gc2.rs",
        from: "        1 => (x + PATCH_SHIFT.0, y + PATCH_SHIFT.1, w, h),",
        to: "        1 => (x, y, w, h),",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2k_ways_move_the_quad_off_the_seams_and_tell_the_two_places_apart",
        ]),
    },
    Mutant {
        name: "gpubench GC2J: FT2's inside texture right at the target's end",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const TEX_INSIDE: u32 = INSIDE_AT + 2 * W * H + 0x1000;",
        to: "pub const TEX_INSIDE: u32 = INSIDE_AT + 2 * W * H;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2j_puts_ft2s_texture_inside_after_the_target_and_soaks_every_inside_kind",
        ]),
    },
    Mutant {
        name: "gpubench GC2J: the soak without FT2's inside twin",
        file: "boot/gpubench/src/gc2.rs",
        from: "    (FT2, true),
",
        to: "    (FT2, false),
",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2j_puts_ft2s_texture_inside_after_the_target_and_soaks_every_inside_kind",
        ]),
    },
    Mutant {
        name: "gpubench GC2I: every kind inside, the 32-bit ones too",
        file: "boot/gpubench/src/gc2.rs",
        from: "    if fits_inside(k) { INSIDE_AT } else { outside }",
        to: "    let _ = outside;
    INSIDE_AT",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2i_puts_every_16_bit_kind_inside_and_keeps_the_32_bit_ones_out",
        ]),
    },
    Mutant {
        name: "gpubench GC2I: the targets over the label's band",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const INSIDE_AT: u32 = LABEL_BAND;",
        to: "pub const INSIDE_AT: u32 = 0;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2i_puts_every_16_bit_kind_inside_and_keeps_the_32_bit_ones_out",
        ]),
    },
    Mutant {
        name: "gpubench GC2I: the safe region stretched past G19's first wrong end",
        file: "boot/gpubench/src/gc2.rs",
        from: "pub const SAFE_END: u32 = 0xA_E000;",
        to: "pub const SAFE_END: u32 = 0x14_0000;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "gc2i_puts_every_16_bit_kind_inside_and_keeps_the_32_bit_ones_out",
        ]),
    },
    Mutant {
        name: "gpubench G21: the sentinel a word the scenes draw",
        file: "boot/gpubench/src/g21.rs",
        from: "pub const SENTINEL: u32 = 0x5A5A_5A5A;",
        to: "pub const SENTINEL: u32 = 0x2146_2146;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "every_kind_draws_the_same_on_the_screen_as_off_it",
        ]),
    },
    Mutant {
        name: "glesfeat G21: the moved target loses 0x65C's other bits",
        file: "boot/glesfeat/src/main.rs",
        from: "    v & !TARGET_ADDR | (to as u32 & TARGET_ADDR)",
        to: "    to as u32 & TARGET_ADDR",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "the_target_moves_with_its_other_bits_kept",
        ]),
    },
    Mutant {
        name: "glesfeat G21: the safe region's last right end left out",
        file: "boot/glesfeat/src/main.rs",
        from: "        Some(end) => end <= SAFE_END,",
        to: "        Some(end) => end < SAFE_END,",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "the_safe_region_is_g19s_last_right_end",
        ]),
    },
    Mutant {
        name: "glesfeat G21: the safe region stretched to G19's first wrong end",
        file: "boot/glesfeat/src/main.rs",
        from: "pub const SAFE_END: usize = 0xA_E000;",
        to: "pub const SAFE_END: usize = 0xB_6000;",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "the_safe_region_is_g19s_last_right_end",
        ]),
    },
    Mutant {
        name: "glesfeat G21: way 1 (A) never copies onto the screen",
        file: "boot/glesfeat/src/main.rs",
        from: "    (false, false, true),
    (true, false, false),",
        to: "    (false, false, false),
    (true, false, false),",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "a_copies_from_off_screen_and_c_draws_on_it",
        ]),
    },
    Mutant {
        name: "gpubench G21: a word's place a row off",
        file: "boot/gpubench/src/g21.rs",
        from: "first[nf] = ((2 * k as u32) % W, (2 * k as u32) / W, x, y);",
        to: "first[nf] = ((2 * k as u32) % W, (2 * k as u32) / W + 1, x, y);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "diff_counts_every_word_and_places_the_first_four",
        ]),
    },
    Mutant {
        name: "gpubench G21: the last word never compared",
        file: "boot/gpubench/src/g21.rs",
        from: "    for k in 0..WORDS {",
        to: "    for k in 0..WORDS - 1 {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "diff_counts_every_word_and_places_the_first_four",
        ]),
    },
    Mutant {
        name: "gpubench G21: an unfinished render's zero taken as the fastest",
        file: "boot/gpubench/src/g21.rs",
        from: "        self.render_min = if finished == 1 {",
        to: "        self.render_min = if self.renders == 1 {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_tally_keeps_times_misses_and_copies_apart",
        ]),
    },
    Mutant {
        name: "gpubench G21: a copy that didn't finish counted exact",
        file: "boot/gpubench/src/g21.rs",
        from: "self.copies_off += u32::from(!done || words > 0);",
        to: "self.copies_off += u32::from(words > 0);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_tally_keeps_times_misses_and_copies_apart",
        ]),
    },
    Mutant {
        name: "gpubench G21: C's target off the screen (the place never tested)",
        file: "boot/gpubench/src/g21.rs",
        from: "        matches!(self, Self::Inside | Self::InsidePaused)",
        to: "        matches!(self, Self::InsidePaused)",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_reference_is_off_screen_and_paused_and_only_a_copies",
        ]),
    },
    Mutant {
        name: "g7: the RGB565 synthetic frame at ARGB8888's stride",
        file: "xtask/src/g7.rs",
        from: "    let bytes = if rgb565 { 2 } else { 4 };",
        to: "    let bytes = 4;",
        check: Check::Host(&[
            "-p",
            "xtask",
            "the_rgb565_synthetic_frame_differs_only_in_its_target_format",
        ]),
    },
    Mutant {
        name: "glesfeat G8: the quiet wait shorter than a render",
        file: "boot/glesfeat/src/main.rs",
        from: "pub const QUIET_US: u32 = 60_000;",
        to: "pub const QUIET_US: u32 = 10_000;",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "the_quiet_wait_outlasts_every_render_seen",
        ]),
    },
    Mutant {
        name: "glesfeat G7: a frame's parameter memory one page short",
        file: "boot/glesfeat/src/main.rs",
        from: "        pm_size: (last - first + 2) << 12,",
        to: "        pm_size: (last - first + 1) << 12,",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "dells_layout_is_read_from_his_registers",
        ]),
    },
    Mutant {
        name: "CF tune: the old timing not put back when the final check fails",
        file: "drivers/cf/src/lib.rs",
        from: "        socket.write(was);
        self.dead = false;
        let read",
        to: "        self.dead = false;
        let read",
        check: Check::Host(&["-p", "rp-drv-cf", "the_final_check_refuses"]),
    },
    Mutant {
        name: "CF tune: a card that hung below its limit left dead (the search gives up)",
        file: "drivers/cf/src/lib.rs",
        from: "                self.dead = false;
                if self.fingerprint() != Ok(reference) {",
        to: "                if self.fingerprint() != Ok(reference) {",
        check: Check::Host(&["-p", "rp-drv-cf", "hangs_below_its_limit"]),
    },
    Mutant {
        name: "CF tune: no margin over the measured limit",
        file: "drivers/cf/src/timing.rs",
        from: "pub const MARGIN_TENTHS: u32 = 15;",
        to: "pub const MARGIN_TENTHS: u32 = 10;",
        check: Check::Host(&["-p", "rp-drv-cf", "timing::tests"]),
    },
    Mutant {
        name: "CF timing: a slow card's speed code read as faster (250 ns as 200)",
        file: "drivers/cf/src/timing.rs",
        from: "        1 => 250,",
        to: "        1 => 200,",
        check: Check::Host(&["-p", "rp-drv-cf", "every_speed_code_and_bad_input"]),
    },
    Mutant {
        name: "V7: the Windows Mobile chase built with RetroPane's own jumps",
        file: "boot/suite/src/lib.rs",
        from: "        let next = (((i + 4099) % LINES) * 8) as u32;",
        to: "        let next = (((i + LINES * 5 / 8 + 1) % LINES) * 8) as u32;",
        check: Check::Host(&["-p", "rp-bench-suite", "the_chase_is_wmbenchs"]),
    },
    Mutant {
        name: "scaler: the filter never loaded (P9's flat picture)",
        file: "drivers/mbx-display/src/lib.rs",
        from: "    if video.scales(scale) {",
        to: "    if false {",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "the_scaler_filter_loads_only_when_the_plane_scales",
        ]),
    },
    Mutant {
        name: "scaler: a plane scaled only vertically taken as 1:1",
        file: "drivers/mbx-display/src/layers.rs",
        from: "            || (scale.out_h != 0 && scale.out_h != self.height)",
        to: "            || false",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "scales_only_when_a_size_differs",
        ]),
    },
    Mutant {
        name: "eol: a mixed-endings working copy let through",
        file: "xtask/src/eol.rs",
        from: "is(\"w/crlf\") || is(\"w/mixed\")",
        to: "is(\"w/crlf\")",
        check: Check::Host(&[
            "-p",
            "xtask",
            "crlf_and_mixed_files_are_named_with_their_whole_paths",
        ]),
    },
    Mutant {
        name: "eol: the index's endings judged instead of the working copy's",
        file: "xtask/src/eol.rs",
        from: "is(\"w/crlf\") || is(\"w/mixed\")",
        to: "is(\"i/crlf\") || is(\"w/mixed\")",
        check: Check::Host(&["-p", "xtask", "eol::tests"]),
    },
    Mutant {
        name: "g7-frame: an object's next page left out (an object across a page cut short)",
        file: "xtask/src/g7.rs",
        from: "            page(o + PAGE, &mut pages);",
        to: "            let _ = o;",
        check: Check::Host(&[
            "-p",
            "xtask",
            "every_page_the_render_reads_and_nothing_it_never_does",
        ]),
    },
    Mutant {
        name: "G7 frame file: a register in the start's place let through",
        file: "boot/glesfeat/src/frame.rs",
        from: "pub const NEVER: [usize; 5] = [0x080, 0x12C, 0x134, 0x680, 0x800];",
        to: "pub const NEVER: [usize; 4] = [0x080, 0x12C, 0x134, 0x800];",
        check: Check::Host(&["-p", "rp-glesfeat", "every_broken_file_is_refused"]),
    },
    Mutant {
        name: "glesfeat G6: Dell's parameter memory 1 MiB, not his 8",
        file: "boot/glesfeat/src/main.rs",
        from: "    pm_size: 0x0080_0000,
",
        to: "    pm_size: 0x0010_0000,
",
        check: Check::Host(&["-p", "rp-glesfeat", "dells_places_are_the_probes_reading"]),
    },
    Mutant {
        name: "glesfeat G6: way 2's TA buffers left inside Dell's parameter memory",
        file: "boot/glesfeat/src/main.rs",
        from: "    tail: 0x00CA_0000,
",
        to: "    tail: 0x00A0_0000,
",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "no_buffer_overlaps_another_or_the_images_own",
        ]),
    },
    Mutant {
        name: "glesfeat G5: NINTPW off Dell's rule by one cycle",
        file: "boot/glesfeat/src/main.rs",
        from: "    29_000 / (100_000_000 / khz)
",
        to: "    29_000 / (100_000_000 / khz) + 1
",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "nintpw_is_dells_rule_at_both_clocks_read",
        ]),
    },
    Mutant {
        name: "glesfeat G5: an item's value not the one Dell left (0x6d0)",
        file: "boot/glesfeat/src/main.rs",
        from: "    (\"0x6d0\", DellItem::Mbx(0x6D0, 1)),",
        to: "    (\"0x6d0\", DellItem::Mbx(0x6D0, 0)),",
        check: Check::Host(&[
            "-p",
            "rp-glesfeat",
            "the_items_are_dells_words_but_the_targets",
        ]),
    },
    Mutant {
        name: "glesfeat G5: the halving keeps a part it could drop",
        file: "boot/glesfeat/src/main.rs",
        from: "            if right(t) {
                s = t;",
        to: "            if right(t) && false {
                s = t;",
        check: Check::Host(&["-p", "rp-glesfeat", "narrow_finds_one_item_anywhere"]),
    },
    Mutant {
        name: "I2C: address-only writes let through (the X51v's controller can't finish them)",
        file: "drivers/pxa-i2c/src/lib.rs",
        from: "        if last == 0 {
            return Err(I2cError::Unsupported);
        }
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-i2c",
            "an_address_only_write_is_refused_without_touching_the_bus",
        ]),
    },
    Mutant {
        name: "I2C: STOP sent with START on a one-byte write",
        file: "drivers/pxa-i2c/src/lib.rs",
        from: "        if let Err(e) = self.send(addr << 1, ICR_START) {",
        to: "        if let Err(e) = self.send(addr << 1, ICR_START | ICR_STOP) {",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-i2c",
            "no_write_ever_puts_start_and_stop_on_one_byte",
        ]),
    },
    Mutant {
        name: "I2C: a controller left busy after the stop isn't reset (SCL held low)",
        file: "drivers/pxa-i2c/src/lib.rs",
        from: "        if self.regs.read32(reg::ISR) & ISR_UB != 0 {
            self.reset();
        }
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-i2c",
            "a_controller_still_busy_after_the_stop_is_reset",
        ]),
    },
    Mutant {
        name: "renderer: the depth mode written into the alpha-test bits again (2026-10-15's mistake)",
        file: "drivers/mbx3d-render/src/lib.rs",
        from: "        None => m3::ISP_ALWAYS,
",
        to: "        None => d.depth.map_or(m3::ISP_ALWAYS, |dp| (dp.mode & 7) << 29),
",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "--features",
            "model",
            "the_depth_mode_never_reaches_the_alpha_bits",
        ]),
    },
    Mutant {
        name: "xtask: two emulator runs given the same ports",
        file: "xtask/src/devlock.rs",
        from: "        if file.try_lock().is_ok() && (start..start + len).all(is_free) {
",
        to: "        if (start..start + len).all(is_free) {
",
        check: Check::Host(&[
            "-p",
            "xtask",
            "concurrent_emulator_runs_get_their_own_ports",
        ]),
    },
    Mutant {
        name: "xtask: a port script run without the Axim lock (two runs overlapped)",
        file: "xtask/src/usb.rs",
        from: "    crate::devlock::ensure_held()?;
",
        to: "",
        check: Check::Host(&["-p", "xtask", "only_usb_powershell_reaches_the_device"]),
    },
    Mutant {
        name: "xtask: a busy Axim lock taken as free",
        file: "xtask/src/devlock.rs",
        from: "            Err(std::fs::TryLockError::WouldBlock) => {}
",
        to: "            Err(std::fs::TryLockError::WouldBlock) => break,
",
        check: Check::Host(&["-p", "xtask", "second_caller_waits_until_the_first_is_done"]),
    },
    // (Removed 2026-10-19: "today: an idle sleep past the run limit". Its
    // mutant took out the run-limit cap on the idle wait, but that wait has
    // since been capped at 50 ms too (the pen line looked at every 50 ms),
    // so either bound alone keeps the image checking in: the mutant could
    // no longer fail. The rule stands, held twice over.)
    Mutant {
        name: "shell: a notice shown without marking its area (never redrawn)",
        file: "shell/core/src/lib.rs",
        from: "        self.notice = Some((what, self.now.wrapping_add(NOTICE_MS)));
        self.dirty(self.notice_area());",
        to: "        self.notice = Some((what, self.now.wrapping_add(NOTICE_MS)));",
        check: Check::Host(&["-p", "rp-shell", "incremental_frames_match_full_redraws"]),
    },
    Mutant {
        name: "renderer: commands drawn without clipping to the dirty rectangle",
        file: "drivers/gfx/src/render.rs",
        from: "            Cmd::Fill { r, color } => self.layer.fill(rect(r).intersect(&clip), color),",
        to: "            Cmd::Fill { r, color } => self.layer.fill(rect(r), color),",
        check: Check::Host(&[
            "-p",
            "rp-gfx",
            "nothing_outside_the_dirty_rectangles_changes",
        ]),
    },
    Mutant {
        name: "display: adopt keeps a left-over video plane over the screen",
        file: "drivers/mbx-display/src/lib.rs",
        from: "        if let Some(p) = self.scanned_out(vram_size) {\n            layers::solo(&mut self.regs);\n",
        to: "        if let Some(p) = self.scanned_out(vram_size) {\n",
        check: Check::Host(&["-p", "rp-drv-mbx-display", "adopt_keeps_wm_plane"]),
    },
    Mutant {
        name: "crash box drawn at 0x60000, not on the plane on screen (off screen on the device)",
        file: "drivers/mbx-display/src/lib.rs",
        from: CRASH_BOX_FROM,
        to: CRASH_BOX_TO,
        check: Check::Host(&["-p", "rp-drv-mbx-display", "wm_plane_at_offset_0"]),
    },
    Mutant {
        name: "crash box drawn at 0x60000 (emulator: rp-crash's box on WM's plane)",
        file: "drivers/mbx-display/src/lib.rs",
        from: CRASH_BOX_FROM,
        to: CRASH_BOX_TO,
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "display reference: per-pixel alpha read inverted",
        file: "drivers/mbx-display/src/scanout.rs",
        from: "                    3 => s.a,",
        to: "                    3 => 255 - s.a,",
        check: Check::Host(&["-p", "rp-drv-mbx-display", "every_stage_shows"]),
    },
    Mutant {
        name: "region list: a middle split skips its reservation",
        file: "kernel/mm/src/space.rs",
        from: "                // A hole in the middle: one more region, reserved first.\n                self.list.reserve(rp, 1)?;\n",
        to: "",
        check: Check::Host(&["-p", "rp-kernel-mm", "region_operations"]),
    },
    Mutant {
        name: "region list: protect skips its reservation",
        file: "kernel/mm/src/space.rs",
        from: "        self.list.reserve(rp, 2)?;\n        self.split_at(rp, start)?;",
        to: "        self.split_at(rp, start)?;",
        check: Check::Host(&["-p", "rp-kernel-mm", "region_operations"]),
    },
    Mutant {
        name: "region list: freed pages not wiped",
        file: "kernel/mm/src/space.rs",
        from: "        self.mem.zero(page);\n        let f = self.mem.phys_frame(page);",
        to: "        let f = self.mem.phys_frame(page);",
        check: Check::Host(&["-p", "rp-kernel-mm", "region_pages_are_wiped"]),
    },
    Mutant {
        name: "pin limit not checked on map",
        file: "kernel/mm/src/space.rs",
        from: "u64::from(r.len) > u64::from(self.pin_limit)",
        to: "u64::from(r.len) > u64::MAX",
        check: Check::Host(&["-p", "rp-kernel-mm", "pinning_is_limited"]),
    },
    Mutant {
        name: "frame allocator accepts a double free",
        file: "kernel/mm/src/frames.rs",
        from: "        if t & USED == 0 {\n            return Err(Error::NotAllocated);",
        to: "        if false {\n            return Err(Error::NotAllocated);",
        check: Check::Host(&["-p", "rp-kernel-mm", "frames::"]),
    },
    Mutant {
        name: "IPC grant can add rights the granter lacks",
        file: "kernel/ipc/src/lib.rs",
        from: "if !e.rights().contains(Rights::GRANT) || !e.rights().contains(rights) {",
        to: "if !e.rights().contains(Rights::GRANT) {",
        check: Check::Host(&["-p", "rp-kernel-ipc"]),
    },
    Mutant {
        name: "LZ4 accepts a match reaching before the output",
        file: "lib/lz4/src/lib.rs",
        from: "        if offset == 0 || offset > o {",
        to: "        if offset == 0 {",
        check: Check::Host(&["-p", "rp-lz4"]),
    },
    Mutant {
        name: "constant-time compare ignores length",
        file: "lib/crypto/src/lib.rs",
        from: "    if a.len() != b.len() {\n        return false;\n    }\n    let diff",
        to: "    let diff",
        check: Check::Host(&["-p", "rp-crypto", "tags_compare_whole"]),
    },
    Mutant {
        name: "pixel blend weights the destination wrong",
        file: "drivers/gfx/src/lib.rs",
        from: "    unspread((spread(src) * a + spread(dst) * (32 - a)) >> 5)",
        to: "    unspread((spread(src) * a + spread(dst) * (31 - a)) >> 5)",
        check: Check::Host(&["-p", "rp-gfx", "the_one_multiply"]),
    },
    Mutant {
        name: "dirty rectangles not widened to whole words",
        file: "drivers/gfx/src/dirty.rs",
        from: "    let x0 = r.x & !1;",
        to: "    let x0 = r.x;",
        check: Check::Host(&["-p", "rp-gfx", "dirty"]),
    },
    Mutant {
        name: "tick re-armed without checking the counter hasn't passed it (a 22-minute freeze)",
        file: "hal/pxa27x/src/soc.rs",
        from: "        self.arm1(next, period);",
        to: "        self.0.write32(ost_reg::OSMR1, next);",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "a_late_tick"]),
    },
    Mutant {
        name: "soft run limit not routed to FIQ (IRQs-off hangs reset the device)",
        file: "hal/pxa27x/src/rt.rs",
        from: "    i.route_fiq(crate::soc::irq::OST_4_11, !jitter_on());",
        to: "    i.route_fiq(crate::soc::irq::OST_4_11, false);",
        check: Check::Emu(crate::emu::boot_loader_run_limit),
    },
    Mutant {
        name: "R43: the CF detect read once a second (a quick swap missed, the card back only after a failed read)",
        file: "boot/loader/src/main.rs",
        from: "    const CF_DETECT_TICKS: u32 = TICK_1S / 20;",
        to: "    const CF_DETECT_TICKS: u32 = TICK_1S;",
        check: Check::Emu(crate::emu::boot_loader_cf),
    },
    Mutant {
        name: "R22: a card the run took vouched for (the PC keeps a stale view: the noise-ri.bin loss)",
        file: "boot/loader/src/main.rs",
        from: "                let why = if state.taken & (1 << unit) != 0 {",
        to: "                let why = if false {",
        check: Check::Emu(crate::emu::boot_loader_cardlog),
    },
    Mutant {
        name: "ADR-0037: a control reply that fills its request ends with a zero-length packet (it answers the next request)",
        file: "drivers/pxa-udc/src/lib.rs",
        from: "        } else if end == self.ep0_len && end >= self.ep0_want {",
        to: "        } else if false {",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "a_reply_that_fills_the_request_ends_without_a_zero_length_packet",
        ]),
    },
    Mutant {
        name: "ADR-0037: a boot file's entry not protected by place (MTP lists it writable)",
        file: "kernel/fat/src/guard.rs",
        from: "                .any(|f| f.entry_lba == lba && f.entry_offset == offset),",
        to: "                .any(|f| f.entry_lba == lba && f.entry_offset == offset + 32),",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "every_format_names_its_protected_entries_by_place",
        ]),
    },
    Mutant {
        name: "ADR-0037: a write in progress listed (the PC sees a half file's temporary entry)",
        file: "kernel/fat/src/node.rs",
        from: "            if e[11] & 0x08 != 0 || e[0] == b'.' || is_temp(&short).is_some() {",
        to: "            if e[11] & 0x08 != 0 || e[0] == b'.' {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "a_reserved_file_is_invisible_until_committed",
        ]),
    },
    Mutant {
        name: "ADR-0037: a committed file's temporary entry left (two entries share its clusters)",
        file: "kernel/fat/src/node.rs",
        from: "        self.kill_temp(r.temp)?;
        Ok(loc)",
        to: "        Ok(loc)",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "a_reserved_file_is_invisible_until_committed",
        ]),
    },
    Mutant {
        name: "ADR-0037: recovery frees a file a cut left named (its data lost)",
        file: "kernel/fat/src/node.rs",
        from: "            if !keep && self.valid_cluster(first) {",
        to: "            if self.valid_cluster(first) {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "a_power_cut_mid_commit_keeps_a_named_file_or_frees_an_unnamed_one",
        ]),
    },
    Mutant {
        name: "ADR-0037: names compared with their case (Cafe and CAFE both made: Windows can't tell them apart)",
        file: "kernel/fat/src/node.rs",
        from: "            .all(|(&x, &y)| x == y || upcase(x) == upcase(y))",
        to: "            .all(|(&x, &y)| x == y)",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "names_are_taken_whatever_their_case",
        ]),
    },
    Mutant {
        name: "ADR-0037: a folder moved into its own child (its tree cut off)",
        file: "kernel/fat/src/node.rs",
        from: "            if c == top {
                return Ok(true);",
        to: "            if c == top && c == 0 {
                return Ok(true);",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "moves_rewrite_the_entry_and_folders_follow",
        ]),
    },
    Mutant {
        name: "ADR-0037: exFAT's name hash over the name as typed (Windows' lookups miss the file)",
        file: "kernel/fat/src/node_ex.rs",
        from: "        st[4..6].copy_from_slice(&hash16(&up[..name.len()]).to_le_bytes());",
        to: "        st[4..6].copy_from_slice(&hash16(name).to_le_bytes());",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "--features",
            "std",
            "exfat_name_hashes_are_over_the_up_cased_name",
        ]),
    },
    Mutant {
        name: "ADR-0037: file bytes written off a sector (the card refuses: Windows' copy fails)",
        file: "drivers/usb-mtp/src/lib.rs",
        from: "            self.len / SECTOR * SECTOR",
        to: "            self.len",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "explorer_on_a_real_card_copies_reads_renames_moves_and_deletes",
        ]),
    },
    Mutant {
        name: "ADR-0037: Microsoft's descriptors in the drive layout (a revision Windows recorded without them)",
        file: "drivers/pxa-udc/src/usb.rs",
        from: "                (3, 0xEE) if mtp => {",
        to: "                (3, 0xEE) => {",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "the_drive_layout_offers_none_of_microsofts_descriptors",
        ]),
    },
    Mutant {
        name: "ADR-0037: the compatible ID on the serial port's interface (Windows binds MTP to the wrong one)",
        file: "drivers/pxa-udc/src/usb.rs",
        from: "    MTP_INTERFACE as u8, // first interface",
        to: "    0, // first interface",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "microsofts_descriptors_are_well_formed",
        ]),
    },
    Mutant {
        name: "ADR-0037: a boot file announced writable over MTP (Windows tries, then fails)",
        file: "drivers/usb-mtp/src/lib.rs",
        from: "    if e.protected || e.long_name {
        0x0001",
        to: "    if e.long_name {
        0x0001",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "object_info_carries_the_name_size_parent_and_protection",
        ]),
    },
    Mutant {
        name: "ADR-0037: a reservation kept when the session ends (an unplugged copy leaves its space taken)",
        file: "drivers/usb-mtp/src/lib.rs",
        from: "        if let Some(p) = self.pending.take() {
            dev.abandon(p.s, p.loc);
        }
        self.session = 0;",
        to: "        self.pending = None;
        self.session = 0;",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "a_cancelled_or_unplugged_copy_leaves_nothing",
        ]),
    },
    Mutant {
        name: "ADR-0037: a short transfer committed (a half file takes its name)",
        file: "drivers/usb-mtp/src/lib.rs",
        from: "                } else if !complete || self.obj_written != p.size {",
        to: "                } else if !complete {",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "a_short_transfer_is_incomplete_and_kept_for_a_retry",
        ]),
    },
    Mutant {
        name: "ADR-0037: a deleted object's handle left alive (MTP 3.4.1: never reused)",
        file: "drivers/usb-mtp/src/handles.rs",
        from: "        {
            self.unindex(k);
            self.slots[k].store = DEAD;
        }",
        to: "        {
            self.unindex(k);
        }",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "the_handle_index_survives_deletes_and_moves",
        ]),
    },
    Mutant {
        name: "ADR-0037: walks stop below the second level (a whole-store listing misses deep files)",
        file: "drivers/usb-mtp/src/lib.rs",
        from: "                        Some((h, loc, level)) if w.depth > 1 => {",
        to: "                        Some((h, loc, level)) if w.depth > 2 => {",
        check: Check::Host(&[
            "-p",
            "rp-usb-mtp",
            "property_lists_of_any_depth_come_in_one_operation",
        ]),
    },
    Mutant {
        name: "R22: a vouch that doesn't keep the host's view",
        file: "drivers/usb-msc/src/lib.rs",
        from: "        if let Some(u) = self.units.get_mut(lun) {
            u.vouched = true;",
        to: "        if let Some(u) = self.units.get_mut(lun) {
            let _ = u;",
        check: Check::Host(&["-p", "rp-usb-msc", "a_vouched_unit_keeps_the_hosts_view"]),
    },
    Mutant {
        name: "CF slot never powered on (the card reads nothing, as on the device)",
        file: "boot/loader/src/main.rs",
        from: "        cpld.set_cf_power(true, &mut BusyWait);",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_cf),
    },
    Mutant {
        name: "CPLD shadow not seeded from Windows Mobile's table (a CF reset darkens the screen)",
        file: "drivers/cpld/src/handover.rs",
        from: "        Ok(v) => (v, Source::Adopted),",
        to: "        Ok(_) => ([0; REGS], Source::Adopted),",
        check: Check::Host(&[
            "-p",
            "rp-drv-cpld",
            "bits_windows_mobile_left_on_survive_our_writes",
        ]),
    },
    Mutant {
        name: "the loader's CPLD shadow not seeded from Windows Mobile's table in RAM",
        file: "drivers/cpld/src/handover.rs",
        from: "        Ok(v) => (v, Source::Adopted),",
        to: "        Ok(_) => (DEFAULTS, Source::Adopted),",
        check: Check::Emu(crate::emu::boot_loader_cf_alone),
    },
    Mutant {
        name: "CPLD defaults without the backlight enable (no table: a CF reset darkens the screen)",
        file: "drivers/cpld/src/handover.rs",
        from: "    v[reg::CTL18 / 2] = crate::BACKLIGHT_ENABLE;",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-cpld",
            "defaults_keep_the_backlight_through_a_cf_reset",
        ]),
    },
    Mutant {
        name: "CPLD shadow changes not written through to the shared table (the next program loses them)",
        file: "drivers/cpld/src/handover.rs",
        from: "        *self.words = encode(&self.values);",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-cpld",
            "adopting_takes_the_table_over_and_writes_changes_through",
        ]),
    },
    Mutant {
        name: "medium change reported as a unit attention only (Windows keeps its stale view)",
        file: "drivers/usb-msc/src/lib.rs",
        from: "                u.attention = false;\n                u.away = Some(None);",
        to: "                u.attention = true;",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_device_side_change_takes_the_medium_away",
        ]),
    },
    Mutant {
        name: "driver host's device window mapped a page off (the PWM unreachable)",
        file: "boot/kernel/src/main.rs",
        from: "                        start: base + rp_hal_user::Device::Pwm0.va() as u32,",
        to: "                        start: base + rp_hal_user::Device::Pwm0.va() as u32 + 0x1000,",
        check: Check::Emu(crate::emu::boot_kernel),
    },
    Mutant {
        name: "a restarted host's blocked thread resumes its old context",
        file: "boot/kernel/src/main.rs",
        from: "            if take_reentry(me) {",
        to: "            if false && take_reentry(me) {",
        check: Check::Emu(crate::emu::boot_kernel),
    },
    Mutant {
        name: "any process may wait for the driver host's interrupt",
        file: "boot/kernel/src/main.rs",
        from: "        if from != DISPLAY_SLOT || f.arg(0) != 0 || IPC",
        to: "        if f.arg(0) != 0 || IPC",
        check: Check::Emu(crate::emu::boot_kernel),
    },
    Mutant {
        name: "rp-threads records no thread switches (the trace over USB shows none)",
        file: "boot/threads/src/main.rs",
        from: "            trace_at(now, Kind::Switch, u32::from(cur.0), u32::from(next.0));",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_trace),
    },
    Mutant {
        name: "card check's cluster bitmap too small for a full-size card (fine on test cards)",
        file: "boot/loader/src/main.rs",
        from: "card_check(&mut *lun, seen, scratch, &mut status);",
        to: "card_check(&mut *lun, &mut seen[..64 * 1024], scratch, &mut status);",
        check: Check::Emu(crate::emu::boot_loader_full_size),
    },
    Mutant {
        name: "a medium change keeps the blocks read ahead (stale data served)",
        file: "drivers/usb-msc/src/lib.rs",
        from: "    fn change_now(&mut self, lun: usize) {\n        self.ahead = None;",
        to: "    fn change_now(&mut self, lun: usize) {",
        check: Check::Host(&["-p", "rp-usb-msc", "a_medium_change_drops_the_read_ahead"]),
    },
    Mutant {
        name: "a unit without overlap reads after one with it leaves the front on the second half (the PC saw the CF drive as zeros)",
        file: "drivers/usb-msc/src/lib.rs",
        from: "                if !overlap {
                    self.front = 0;
                }
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_unit_without_overlap_sends_what_it_read",
        ]),
    },
    Mutant {
        name: "a host's view from before the drive started is trusted (its old root directory written back)",
        file: "drivers/usb-msc/src/lib.rs",
        from: "        if !unit.vouched && matches!(op, 0x00 | 0x25 | 0x28 | 0x2A | 0x2F | 0x35) {",
        to: "        if false {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_view_from_before_the_drive_started_is_sent_away_first",
        ]),
    },
    Mutant {
        name: "a host's view from before the loader's restart writes over an image's file (emulator)",
        file: "drivers/usb-msc/src/lib.rs",
        from: "        if !unit.vouched && matches!(op, 0x00 | 0x25 | 0x28 | 0x2A | 0x2F | 0x35) {",
        to: "        if false {",
        check: Check::Emu(crate::emu::boot_loader_stale_view_alone),
    },
    Mutant {
        name: "a write uses the blocks read ahead instead of dropping them",
        file: "drivers/usb-msc/src/lib.rs",
        from: "        if !write\n            && let Some((unit, first, n)) = ahead",
        to: "        if let Some((unit, first, n)) = ahead",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "read_ahead_serves_the_next_read_and_a_write_drops_it",
        ]),
    },
    // (Removed 2026-10-19: "CF card not attached on insertion". Since the
    // retry of an inserted card left idle (once per insertion, within a
    // second; 2026-10-15) it is attached either way, so the mutant could no
    // longer fail. Held twice over.)
    Mutant {
        name: "CF card in at start-up attached only after the drive is offered (the PC's \"USB Drive\" with no size)",
        file: "boot/loader/src/main.rs",
        from: "        if cf_in {\n            cf_attach(&mut *cf, &mut gpio, cpld.as_mut(), false);\n        }\n",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_cf),
    },
    Mutant {
        name: "a medium arriving where the host saw none is kept away for seconds",
        file: "drivers/usb-msc/src/lib.rs",
        from: "            if u.shown || u.away.is_some() {",
        to: "            if true {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_medium_arriving_where_the_host_saw_none_is_offered_at_once",
        ]),
    },
    Mutant {
        name: "CF card detected by GPIO13 again (it sticks at no card after a removal: a re-inserted card is never seen)",
        file: "boot/loader/src/main.rs",
        from: "            Some(c) => c.cf_present(),",
        to: "            Some(_) => !gpio.read(CF_DETECT),",
        check: Check::Emu(crate::emu::boot_loader_cf_alone),
    },
    Mutant {
        name: "CF slot power-cycled at start-up although it was found powered (0.4 s of every boot)",
        file: "boot/loader/src/main.rs",
        from: "if cpld.cf_powered() && gpio.read(CF_READY) {",
        to: "if false && cpld.cf_powered() && gpio.read(CF_READY) {",
        check: Check::Emu(crate::emu::boot_loader_cf_alone),
    },
    Mutant {
        name: "CF slot left powered after the card is removed",
        file: "boot/loader/src/main.rs",
        from: "            cpld.set_cf_power(false, &mut BusyWait);\n            self.powered = false;",
        to: "            self.powered = false;",
        check: Check::Emu(crate::emu::boot_loader_cf),
    },
    Mutant {
        name: "cab: a DEFLATE match reaching before the window is followed",
        file: "personality/ce/cab/src/inflate.rs",
        from: "            if distance > *pos || *pos + len > end {",
        to: "            if *pos + len > end {",
        check: Check::Host(&[
            "-p",
            "rp-cab",
            "a_match_into_the_history_works_and_before_it_fails",
        ]),
    },
    Mutant {
        name: "cab: data block checksums ignored",
        file: "personality/ce/cab/src/lib.rs",
        from: "            if csum != 0 && checksum(&h[4..8], checksum(data, 0)) != csum {",
        to: "            if csum != 0 && checksum(&h[4..8], checksum(data, 0)) != csum && false {",
        check: Check::Host(&["-p", "rp-cab", "a_changed_byte_fails_the_checksum"]),
    },
    Mutant {
        name: "cab: a file running past its folder's end accepted short",
        file: "personality/ce/cab/src/lib.rs",
        from: "        if done < end {
            Err(Error::Truncated)
        } else {
            Ok(())
        }",
        to: "        Ok(())",
        check: Check::Host(&["-p", "rp-cab", "a_file_past_its_folder_end_is_truncated"]),
    },
    Mutant {
        name: "ce-setup: `..` accepted in an install path",
        file: "personality/ce/setup/src/lib.rs",
        from: "        let dots = names && (piece == b\".\" || piece == b\"..\");",
        to: "        let dots = false;",
        check: Check::Host(&[
            "-p",
            "rp-ce-setup",
            "bad_references_and_paths_are_refused_up_front",
        ]),
    },
    Mutant {
        name: "ce-setup: a script accepted before its whole plan is checked",
        file: "personality/ce/setup/src/lib.rs",
        from: "        script.plan(|_| Ok(()))?;\n        Ok(script)",
        to: "        Ok(script)",
        check: Check::Host(&[
            "-p",
            "rp-ce-setup",
            "bad_references_and_paths_are_refused_up_front",
        ]),
    },
    Mutant {
        name: "ce-setup: a DOCTYPE in _setup.xml skipped instead of refused",
        file: "personality/ce/setup/src/xml.rs",
        from: "                // DOCTYPE, ENTITY, CDATA: refused.\n                return Err(Error::BadXml);",
        to: "                self.i = self.find(at + 2, b\">\")? + 1;",
        check: Check::Host(&[
            "-p",
            "rp-ce-setup",
            "setup_xml_outside_the_subset_is_refused",
        ]),
    },
    Mutant {
        name: "pxa-udc: a full OUT packet sized by the byte count (lost when it reads short)",
        file: "drivers/pxa-udc/src/lib.rs",
        from: "        let count = if csr & reg::SP == 0 {",
        to: "        let count = if false {",
        check: Check::Host(&["-p", "rp-drv-pxa-udc", "a_lagging_byte_count_loses_no_data"]),
    },
    Mutant {
        name: "pxa-udc: the CPU takes OUT packets meant for the DMA controller",
        file: "drivers/pxa-udc/src/lib.rs",
        from: "        if self.dma[SLOT_OUT] {\n            return;\n        }\n",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "an_endpoint_under_dma_is_left_to_the_dma_controller",
        ]),
    },
    Mutant {
        name: "usb-msc: a reset leaves the abandoned command's DMA running",
        file: "drivers/usb-msc/src/lib.rs",
        from: "        if self.phase == Phase::Command && (self.send_dma || self.recv_dma.is_some()) {",
        to: "        if false {",
        check: Check::Host(&["-p", "rp-usb-msc", "a_reset_aborts_the_transfer_in_flight"]),
    },
    Mutant {
        name: "usbbench: a bench folder holding someone else's files used anyway",
        file: "xtask/src/usbbench.rs",
        from: "                if e.file_name() != BENCH_FILE {",
        to: "                if false {",
        check: Check::Host(&["-p", "xtask", "the_bench_folder_keeps_off_other_files"]),
    },
    Mutant {
        name: "night light: the picture steps leave the gamma table at full (the picture never dims)",
        file: "boot/nightlight/src/main.rs",
        from: "                let t = scale_gamma(&table, step.picture);",
        to: "                let t = scale_gamma(&table, 256);",
        check: Check::Emu(crate::emu::boot_loader_nightlight),
    },
    Mutant {
        name: "display cal: a dial change never reaches the gamma table (every setting looks like the original)",
        file: "boot/display-cal/src/main.rs",
        from: "                    table(d, &found)\n                };",
        to: "                    found\n                };",
        check: Check::Emu(crate::emu::boot_loader_display_cal),
    },
    Mutant {
        name: "tone: the codec's I2C gate (GPIO82) never opens: the codec is never found (the first device run)",
        file: "boot/tone/src/main.rs",
        from: "            self.0.write(I2C_GATE, open);",
        to: "            self.0.write(I2C_GATE, false);",
        check: Check::Emu(crate::emu::boot_loader_tone),
    },
    Mutant {
        name: "looks: the strength dial never reaches the picture (every strength shows the original)",
        file: "boot/looks/src/main.rs",
        from: "                draw(fb, kind, photo, &t, 0..H);",
        to: "                draw(fb, kind, photo, &found, 0..H);",
        check: Check::Emu(crate::emu::boot_loader_looks),
    },
    Mutant {
        name: "screen measure: a program's table change never reaches the gamma table",
        file: "boot/screen-measure/src/main.rs",
        from: "                    if s.table != table {",
        to: "                    if false && s.table != table {",
        check: Check::Emu(crate::emu::boot_loader_screen_measure),
    },
    Mutant {
        name: "screen measure: a damaged program is shown anyway",
        file: "boot/screen-measure/src/program.rs",
        from: "        if fnv1a(&room[HEADER..end]) != u32_at(room, 16) {",
        to: "        if false && fnv1a(&room[HEADER..end]) != u32_at(room, 16) {",
        check: Check::Host(&["-p", "rp-screen-measure", "the_device_refuses_damage"]),
    },
    Mutant {
        name: "loader: a new loader sent as an image is reported as a hang (crashlog.txt overwritten)",
        file: "boot/loader/src/main.rs",
        from: "                        devices::log_mark_handover();",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_usb_alone),
    },
    Mutant {
        name: "shared OS timer line never dispatched (a claimed channel 5-11 interrupt fires forever)",
        file: "hal/pxa27x/src/rt.rs",
        from: "        pending & !(1 << crate::soc::irq::OST1 | 1 << crate::soc::irq::PMU | mine | sampled);",
        to: "        pending
        & !(1 << crate::soc::irq::OST1 | 1 << crate::soc::irq::PMU | mine | sampled | 1 << crate::soc::irq::OST_4_11);",
        check: Check::Emu(crate::emu::boot_loader_noise),
    },
    Mutant {
        name: "audio: the I2S restart guard skipped (a switch-on within 645 ms is dropped)",
        file: "services/audio/src/lib.rs",
        from: "        RESTART_GUARD_MS.saturating_sub(self.board.now_ms().wrapping_sub(at))",
        to: "        RESTART_GUARD_MS.saturating_sub(self.board.now_ms().wrapping_sub(at)) * 0",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "up_soon_after_down_waits_out_the_guard_and_is_taken",
        ]),
    },
    Mutant {
        name: "audio: a jack edge while down forgotten (the next power-up wouldn't know)",
        file: "services/audio/src/lib.rs",
        from: "            self.jack_dirty |= edge && !ours;",
        to: "            let _ = edge && !ours;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_jack_edge_while_down_powers_nothing_and_is_read_at_the_next_up",
        ]),
    },
    Mutant {
        name: "audio: going down leaves the speaker amplifier on",
        file: "services/audio/src/lib.rs",
        from: "        self.amp_off();
        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        if self.listening",
        to: "        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        if self.listening",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_route_failing_after_the_amplifier_takes_it_back_off",
        ]),
    },
    Mutant {
        name: "audio: to headphones, the amplifier off before the speaker pair is muted",
        file: "services/audio/src/lib.rs",
        from: "        if to == Output::Speaker {\n            self.amp_on();\n        }\n        // a headset",
        to: "        if to == Output::Speaker {\n            self.amp_on();\n        } else {\n            self.amp_off();\n        }\n        // a headset",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_jack_edge_while_up_reroutes_after_the_debounce",
        ]),
    },
    Mutant {
        name: "audio: the jack edge no longer debounced",
        file: "services/audio/src/lib.rs",
        from: "        if now.wrapping_sub(since) < JACK_DEBOUNCE_MS {",
        to: "        if now.wrapping_sub(since) < 0 {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_jack_edge_while_up_reroutes_after_the_debounce",
        ]),
    },
    Mutant {
        name: "GPIO: taking one pin's edge clears every latched edge",
        file: "drivers/pxa-gpio/src/lib.rs",
        from: "        self.regs.write32(off, bit);\n        true",
        to: "        self.regs.write32(off, u32::MAX);\n        true",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-gpio",
            "an_edge_is_taken_once_and_cleared_alone",
        ]),
    },
    Mutant {
        name: "WM8750: the reference switched off before the outputs",
        file: "drivers/wm8750/src/lib.rs",
        from: "        step(self.set(reg::PWR2, 0));\n        step(self.set(reg::PWR1, 0));",
        to: "        step(self.set(reg::PWR1, 0));\n        step(self.set(reg::PWR2, 0));",
        check: Check::Host(&[
            "-p",
            "rp-drv-wm8750",
            "power_down_mutes_then_outputs_then_the_reference",
        ]),
    },
    Mutant {
        name: "WM8750: the set-up moves VMID to playback without waiting for it to charge",
        file: "drivers/wm8750/src/lib.rs",
        from: "        wait_us(VMID_CHARGE_US);
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_jack_is_read_only_once_the_set_up_has_settled",
        ]),
    },
    Mutant {
        name: "audio: the jack line falling with our own power-down taken as a jack change",
        file: "services/audio/src/lib.rs",
        from: "        // the emulator's model, 2026-10-18.)
        let _ = self.board.take_jack_edge();
",
        to: "        // the emulator's model, 2026-10-18.)
",
        check: Check::Host(&["-p", "rp-audio", "our_own_power_down_is_not_a_jack_change"]),
    },
    Mutant {
        name: "WM8750: VMID started on the slow 50k divider (S1 run 1: the jack read 'out' with headphones in)",
        file: "drivers/wm8750/src/lib.rs",
        from: "const PWR1_FAST_START: u16 = 0x1C0;",
        to: "const PWR1_FAST_START: u16 = 0x0C0;",
        check: Check::Emu(crate::emu::boot_loader_audio_s1),
    },
    Mutant {
        name: "crash path: the crash flag never set (a crash reads as a clean return, C38)",
        file: "hal/x51v/src/devices.rs",
        from: "log_word(2).write_volatile(log_word(2).read_volatile() | 4)",
        to: "log_word(2).write_volatile(log_word(2).read_volatile() | 0)",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "crash path: images start without it (a fault spins into the watchdog, C38)",
        file: "boot/image/src/lib.rs",
        from: "            $crate::install();\n",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "crash path: a crash inside the report reports again (loops, C38)",
        file: "boot/image/src/lib.rs",
        from: "            screen: false,\n            report: false,",
        to: "            screen: false,\n            report: true,",
        check: Check::Host(&[
            "-p",
            "rp-image",
            "a_crash_inside_the_crash_path_still_reports",
        ]),
    },
    Mutant {
        name: "lint: a hand-rolled crash path accepted (C38)",
        file: "xtask/src/policy.rs",
        from: "CRASH_PATH_MARKS.iter().find(|m| line.contains(*m))",
        to: "CRASH_PATH_MARKS.iter().find(|m| line.contains(*m) && line.is_empty())",
        check: Check::Host(&[
            "-p",
            "xtask",
            "a_crash_path_of_its_own_is_refused_outside_the_homes",
        ]),
    },
    Mutant {
        name: "lint: an inherited: tag without its source accepted (D1)",
        file: "xtask/src/policy.rs",
        from: "if !item.trim().is_empty() && !source.trim().is_empty() =>",
        to: "if !item.trim().is_empty() =>",
        check: Check::Host(&[
            "-p",
            "xtask",
            "inherited_tags_are_counted_and_malformed_ones_refused",
        ]),
    },
    Mutant {
        name: "audio: the codec's sleep switches I2S off too (the 645 ms trap on every wake)",
        file: "services/audio/src/lib.rs",
        from: "        self.board.pins_down();
        self.board.codec_power(false);
        // The jack line falls with the supply: our edge",
        to: "        self.link.stop();
        self.board.pins_down();
        self.board.codec_power(false);
        // The jack line falls with the supply: our edge",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_codec_sleeps_after_the_quiet_time_and_the_link_keeps_running",
        ]),
    },
    Mutant {
        name: "audio: the codec sleeps before the quiet time is up",
        file: "services/audio/src/lib.rs",
        from: "        ms.wrapping_sub(self.since) >= SLEEP_AFTER_MS",
        to: "        ms.wrapping_sub(self.since) >= SLEEP_AFTER_MS / 2",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_codec_sleeps_after_the_quiet_time_and_the_link_keeps_running",
        ]),
    },
    Mutant {
        name: "apps: what an app says of itself kept past a call that changed it (O5)",
        file: "apps/api/src/guard.rs",
        from: "        self.face.set(out.face().filter(|_| ok));",
        to: "        if self.face.get().is_none() {
            self.face.set(out.face().filter(|_| ok));
        }",
        check: Check::Host(&[
            "-p",
            "rp-app",
            "standing_answers_come_back_with_every_call_and_cost_none",
        ]),
    },
    Mutant {
        name: "apps: one with nothing to say never asked again, whatever happens to it (O5)",
        file: "apps/api/src/guard.rs",
        from: "        self.quiet.set([0; 2]);",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-app",
            "an_app_with_nothing_to_say_is_left_alone_until_something_happens",
        ]),
    },
    Mutant {
        name: "audio: a touch's wake doesn't restart the quiet time",
        file: "services/audio/src/lib.rs",
        from: "        let now = self.board.now_ms();
        self.quiet.over(now);
",
        to: "        let now = self.board.now_ms();
",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_wake_or_a_sound_restarts_the_quiet_time",
        ]),
    },
    Mutant {
        name: "audio: the codec's sleep leaves the speaker amplifier on",
        file: "services/audio/src/lib.rs",
        from: "        self.amp_off();
        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        self.board.pins_down();",
        to: "        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        self.board.pins_down();",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_codec_sleeps_after_the_quiet_time_and_the_link_keeps_running",
        ]),
    },
    Mutant {
        name: "audio: the jack line falling with the codec's sleep taken as a jack change",
        file: "services/audio/src/lib.rs",
        from: "        // The jack line falls with the supply: our edge, not a jack change.
        let _ = self.board.take_jack_edge();
",
        to: "",
        check: Check::Host(&["-p", "rp-audio", "our_own_sleep_is_not_a_jack_change"]),
    }, // Audio S2, the mixer (ADR-0032 R2-R4).
    Mutant {
        name: "mixer: a rewrite starts at the DMA position, not past the margin",
        file: "services/audio/src/mixer.rs",
        from: "let floor = align_up(self.hw + MARGIN, SNAP);",
        to: "let floor = align_up(self.hw, SNAP);",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_click_starts_within_the_margin_while_music_is_mixed_far_ahead",
        ]),
    },
    Mutant {
        name: "mixer: a rewrite doesn't put the chain's state back (limiter, filter, dither jump)",
        file: "services/audio/src/mixer.rs",
        from: "        self.state = chain::State::load(st);",
        to: "        let _ = chain::State::load(st);",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_rewrite_sounds_exactly_as_if_the_sound_had_been_known_all_along",
        ]),
    },
    Mutant {
        name: "mixer: rings sized without the DMA ring's lead (condition 4)",
        file: "services/audio/src/mixer.rs",
        from: "let out = RING_FRAMES + MARGIN + SNAP;",
        to: "let out = MARGIN + SNAP;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "rings_are_sized_for_the_longest_lead_and_a_smaller_one_is_refused",
        ]),
    },
    Mutant {
        name: "mixer: a commit larger than the room taken (writes over unplayed sound)",
        file: "services/audio/src/mixer.rs",
        from: "if frames > s.cap - (s.write - s.release) {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-audio", "a_program_can_only_spoil_its_own_stream"]),
    },
    Mutant {
        name: "mixer: a stale stream handle reaches the slot's next owner",
        file: "services/audio/src/mixer.rs",
        from: "            .get_mut(usize::from(id.slot))?\n            .as_mut()\n            .filter(|s| s.generation == id.generation)",
        to: "            .get_mut(usize::from(id.slot))?\n            .as_mut()",
        check: Check::Host(&["-p", "rp-audio", "a_program_can_only_spoil_its_own_stream"]),
    },
    Mutant {
        name: "mixer: the next wake timed from before the mixing, not after it",
        file: "services/audio/src/mixer.rs",
        from: "let ahead_ms = to_ms(self.mixed_to.saturating_sub(now + MARGIN));",
        to: "let ahead_ms = to_ms(self.mixed_to.saturating_sub(self.hw + MARGIN));",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_wake_that_takes_time_to_mix_still_wakes_again_in_time",
        ]),
    },
    Mutant {
        name: "mixer: mixes past where a stream's data ends (it runs dry at every long wake)",
        file: "services/audio/src/mixer.rs",
        from: "let target = align_down((self.hw + lead).min(data), BLOCK as u64)",
        to: "let target = align_down((self.hw + lead).min(data.max(u64::MAX)), BLOCK as u64)",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_ring_of_exactly_the_rule_never_runs_dry_across_interval_switches",
        ]),
    },
    Mutant {
        name: "mixer: a music player topping up in small writes taken as interactive (condition 13)",
        file: "services/audio/src/mixer.rs",
        from: "&& close && queued <= SHORT_QUEUE_MS",
        to: "&& close",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_player_trickling_small_writes_over_a_deep_queue_is_not_interactive",
        ]),
    },
    Mutant {
        name: "mixer: the short interval ends when a click's stream closes (no hold)",
        file: "services/audio/src/mixer.rs",
        from: ".is_some_and(|t| now_ms.wrapping_sub(t) < HOLD_MS);",
        to: ".is_some_and(|_| false);",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_short_interval_holds_after_a_click_stream_has_closed",
        ]),
    },
    Mutant {
        name: "mixer: the engine moving before the first wake counted late (streams re-anchored)",
        file: "services/audio/src/mixer.rs",
        from: "if core::mem::take(&mut self.starting) {",
        to: "if core::mem::take(&mut self.starting) && false {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_engine_moving_before_the_first_wake_is_not_a_late_wake",
        ]),
    },
    Mutant {
        name: "chain: the limiter aims at full scale (a growing peak reaches the backstop)",
        file: "services/audio/src/chain.rs",
        from: "((i64::from(TARGET) << 16) / peak) as i32",
        to: "((i64::from(CEIL) << 16) / peak) as i32",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "two_notes_beating_into_an_overload_are_held_without_clipping",
        ]),
    },
    Mutant {
        name: "chain: -32768 taken for an overload (bit-exact sound limited)",
        file: "services/audio/src/chain.rs",
        from: "m.max(if s < 0 { -(s + 256) } else { s })",
        to: "m.max(s.abs())",
        check: Check::Host(&["-p", "rp-audio", "negative_full_scale_is_not_an_overload"]),
    },
    Mutant {
        name: "chain: the release rounds down and stalls short of unity (never bit-exact again)",
        file: "services/audio/src/chain.rs",
        from: "* i64::from(RELEASE) + 0xFFFF) >> 16) as i32;",
        to: "* i64::from(RELEASE)) >> 16) as i32;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "an_overload_is_ridden_down_within_a_block_and_released_in_about_100_ms",
        ]),
    },
    Mutant {
        name: "chain: no hold before the release (a low note's next peak clips)",
        file: "services/audio/src/chain.rs",
        from: "        } else if self.hold > 0 {\n            self.hold -= 1;\n            from\n",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_low_note_overloaded_is_held_between_its_peaks",
        ]),
    },
    Mutant {
        name: "chain: dither on every sample (a lone 44.1 kHz stream not bit-exact, silence hisses)",
        file: "services/audio/src/chain.rs",
        // R360's fused pass (`dither_fast`, what `State::run` uses).
        from: "let t = if s & 0xFF == 0 {",
        to: "let t = if false {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_16_bit_signal_at_unity_comes_out_bit_exact",
        ]),
    },
    Mutant {
        name: "chain: the old way dithers every sample (the fused pass no longer matches it)",
        file: "services/audio/src/chain.rs",
        // `State::dither`, what `run_reference` (`-rpsndchain0`) uses.
        from: "if s & 0xFF == 0 {\n                return (s >> 8) as i16;",
        to: "if false {\n                return (s >> 8) as i16;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_fused_pass_is_the_old_way_exactly",
        ]),
    },
    Mutant {
        name: "chain: the speaker's filter on the headphones too",
        file: "services/audio/src/chain.rs",
        from: "        if speaker {\n            return self.run_speaker(",
        to: "        if true {\n            return self.run_speaker(",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_speaker_filter_cuts_the_bass_and_keeps_the_rest",
        ]),
    },
    Mutant {
        name: "roles: an old program's media paused on unplug (it can't be: muted instead, A2)",
        file: "services/audio/src/role.rs",
        from: "Role::Media if legacy => Unplug::Mute,",
        to: "Role::Media if legacy => Unplug::Pause,",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "unplugging_pauses_media_mutes_old_media_and_moves_the_rest",
        ]),
    },
    Mutant {
        name: "mixer: the block path taken across a volume ramp (a step instead of the ramp)",
        file: "services/audio/src/mixer.rs",
        from: "if !(at + RAMP <= b || at + 1 >= end) {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_block_path_gives_exactly_what_the_frame_path_gives",
        ]),
    },
    Mutant {
        name: "mixer: the block path reads before the ring's oldest frame",
        file: "services/audio/src/mixer.rs",
        from: "if i0 < self.write.saturating_sub(self.cap) + left {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_block_path_gives_exactly_what_the_frame_path_gives",
        ]),
    },
    Mutant {
        name: "resampler: downsampling's scale left out of the coefficients (sums overflow 32 bits)",
        file: "services/audio/src/resample.rs",
        from: "    if r.gain == 32_768 {
        c
    } else {
        ((c as i64 * r.gain) >> 15) as i32
    }",
        to: "    c",
        check: Check::Host(&["-p", "rp-audio", "the_sum_fits_32_bits"]),
    },
    Mutant {
        name: "resampler: whole-number steps read the wrong table points (the stride's start)",
        file: "services/audio/src/resample.rs",
        from: "            ((OUT - phase) * p / OUT) as usize,
        ))",
        to: "            ((OUT - phase) * p / OUT) as usize + 1,
        ))",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_48k_table_and_the_strides_are_the_computed_coefficients",
        ]),
    },
    Mutant {
        name: "mixer: a whole-number step's left wing not reversed in its row (C6 rows)",
        file: "services/audio/src/mixer.rs",
        from: "r[taps - 1 - k] = if p < POINTS { WING[p] } else { 0 };",
        to: "r[k] = if p < POINTS { WING[p] } else { 0 };",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_block_path_gives_exactly_what_the_frame_path_gives",
        ]),
    },
    Mutant {
        name: "mixer: a worked-out left wing not reversed in its row (C6 rows)",
        file: "services/audio/src/mixer.rs",
        from: "general.0[taps - 1 - k] = l[k] as i16;",
        to: "general.0[k] = l[k] as i16;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_block_path_gives_exactly_what_the_frame_path_gives",
        ]),
    },
    Mutant {
        name: "MBX clock: restore writes an enable of 0 (the clocks off, unguarded: C43)",
        file: "drivers/mbx-display/src/clock.rs",
        from: "if mbxclk & 3 == 0 { mbxclk | 1 } else { mbxclk }",
        to: "mbxclk",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "restore_never_leaves_the_clocks_off",
        ]),
    },
    Mutant {
        name: "resampler: 48 kHz's right wing read from the wrong row",
        file: "services/audio/src/resample.rs",
        from: "let right = wing_coefs(&r, ((147 - k) as u32 * 300) * PHASES as u32);",
        to: "let right = wing_coefs(&r, (k as u32 * 300) * PHASES as u32);",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_block_path_gives_exactly_what_the_frame_path_gives",
        ]),
    },
    Mutant {
        name: "resampler: 48 kHz not scaled down (6% loud, overshoot)",
        file: "services/audio/src/resample.rs",
        from: "OUT as i64 * 32_768 / rate as i64",
        to: "32_768",
        check: Check::Host(&["-p", "rp-audio", "a_sine_converts_cleanly_from_every_rate"]),
    },
    // Quality audit C5 (2026-10-19): guards of the parsers that read
    // untrusted input, each with the test that must catch it.
    Mutant {
        name: "loadproto: a frame larger than the buffer stored anyway",
        file: "boot/loadproto/src/lib.rs",
        from: "if self.len > dest.len() {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-loadproto",
            "too_big_is_refused_before_any_byte_is_stored",
        ]),
    },
    Mutant {
        name: "loadproto: a damaged payload taken (the CRC not compared)",
        file: "boot/loadproto/src/lib.rs",
        from: "if crc32(&dest[..f.len]) == rx.expected_crc() {",
        to: "if true {",
        check: Check::Host(&["-p", "rp-loadproto", "a_damaged_payload_is_refused"]),
    },
    Mutant {
        name: "loadproto: a file name longer than its frame taken",
        file: "boot/loadproto/src/lib.rs",
        from: "if n == 0 || n > NAME_MAX || 1 + n > self.len {",
        to: "if n == 0 || n > NAME_MAX {",
        check: Check::Host(&[
            "-p",
            "rp-loadproto",
            "a_file_frame_with_a_bad_name_is_refused_by_the_split",
        ]),
    },
    Mutant {
        name: "loadproto: base64 data after its padding taken",
        file: "boot/loadproto/src/b64.rs",
        from: "if pad > 0 && c != b'=' {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-loadproto", "rubbish_is_refused_not_misread"]),
    },
    Mutant {
        name: "loadproto: base64 decoded past the end of its buffer",
        file: "boot/loadproto/src/b64.rs",
        from: "if o + bytes > out.len() {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-loadproto", "rubbish_is_refused_not_misread"]),
    },
    Mutant {
        name: "pe: more sections than the table holds taken",
        file: "kernel/pe/src/lib.rs",
        from: "if count > MAX_SECTIONS {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-kernel-pe", "mutated_images_never_panic"]),
    },
    Mutant {
        name: "pe: a signature's place in the file held to the view",
        file: "kernel/pe/src/lib.rs",
        from: "if d.size != 0 && i != dir::SECURITY {",
        to: "if d.size != 0 {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-pe",
            "a_signed_image_is_not_refused_for_where_its_signature_lies",
        ]),
    },
    Mutant {
        name: "pe: sections out of order or overlapping taken",
        file: "kernel/pe/src/lib.rs",
        from: "if s.rva < prev_end || end > view_end {",
        to: "if end > view_end {",
        check: Check::Host(&["-p", "rp-kernel-pe", "rejects_malformed_images"]),
    },
    Mutant {
        name: "mm: a frame allocator larger than a stored entry can name taken",
        file: "kernel/mm/src/frames.rs",
        from: "assert!(N <= MAX_FRAMES, \"frame numbers must fit a stored entry\");",
        to: "assert!(N < u16::MAX as usize, \"frame numbers must fit a stored entry\");",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "more_frames_than_a_stored_entry_names_are_refused",
        ]),
    },
    Mutant {
        name: "mm: a mapping narrower than its region never widened",
        file: "kernel/mm/src/space.rs",
        from: "self.tables.protect(self.mem, self.mmu, page, PAGE, ap);",
        to: "let _ = ap;",
        check: Check::Host(&["-p", "rp-kernel-mm", "protect_upgrades_take_the_next_write"]),
    },
    Mutant {
        name: "mm: reclaim judges a private page's owner by its permissions",
        file: "kernel/mm/src/space.rs",
        from: "Backing::File { shared, .. } => !shared && !self.cache.holds(phys),
                Backing::Phys { .. } => continue,",
        to: "Backing::File { shared, .. } => !shared && false,
                Backing::Phys { .. } => continue,",
        check: Check::Host(&["-p", "rp-kernel-mm", "a_private_copy_survives_a_downgrade"]),
    },
    Mutant {
        name: "mm: a chosen frame taken from the wrong half of its free block",
        file: "kernel/mm/src/frames.rs",
        from: "            if f >= head + half {",
        to: "            if f > head + half {",
        check: Check::Host(&["-p", "rp-kernel-mm", "a_chosen_free_frame_is_taken_alone"]),
    },
    Mutant {
        name: "mm: a parked store's list followed off the parked frames",
        file: "kernel/mm/src/zpool.rs",
        from: "if !from.set.contains(f) || steps > from.counts[0] {",
        to: "if steps > from.counts[0] {",
        check: Check::Host(&["-p", "rp-kernel-mm", "a_parked_list_that_does_not_hold_together"]),
    },
    Mutant {
        name: "mm: a parked store comes back with its links not moved",
        file: "kernel/mm/src/zpool.rs",
        from: "moves.map(usize::from(v) - 1) as u16 + 1",
        to: "v",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "frames_taken_meanwhile"]),
    },
    Mutant {
        name: "gamemode: a run read back with the wrong hash accepted",
        file: "kernel/gamemode/src/tier.rs",
        from: "            if !ok {",
        to: "            if false {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_damaged_run_is_read_again"]),
    },
    Mutant {
        name: "gamemode: a run's hash not seeded with its place",
        file: "kernel/gamemode/src/tier.rs",
        from: ".fold(run, |h, &f|",
        to: ".fold(0, |h, &f|",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_run_hash_sees_order_place"]),
    },
    Mutant {
        name: "gamemode: a frame that moved read back into its old place",
        file: "kernel/gamemode/src/tier.rs",
        from: "*f = moves.map(usize::from(*f)) as u16;",
        to: "let _ = f;",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "frames_taken_meanwhile"]),
    },
    Mutant {
        name: "gamemode: a game's DMA flag the kernel refuses passed",
        file: "kernel/gamemode/src/dma.rs",
        from: "if d.cmd & dcmd::REFUSED != 0 || len == 0 || !(src.moves || dst.moves) {",
        to: "if len == 0 || !(src.moves || dst.moves) {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "refused_flags_lengths_and_counts"]),
    },
    Mutant {
        name: "gamemode: a game's DMA descriptor of no length passed",
        file: "kernel/gamemode/src/dma.rs",
        from: "if d.cmd & dcmd::REFUSED != 0 || len == 0 || !(src.moves || dst.moves) {",
        to: "if d.cmd & dcmd::REFUSED != 0 || !(src.moves || dst.moves) {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "refused_flags_lengths_and_counts"]),
    },
    Mutant {
        name: "gamemode: a game's pages taken as physically contiguous",
        file: "kernel/gamemode/src/dma.rs",
        from: "        if next != start.wrapping_add(n) {",
        to: "        if false {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_descriptor_splits_where_its_pages_are_not_contiguous"]),
    },
    Mutant {
        name: "gamemode: a game's DMA target checked as a source",
        file: "kernel/gamemode/src/dma.rs",
        from: "        moves: d.cmd & dcmd::INC_TRG != 0,
        write: true,",
        to: "        moves: d.cmd & dcmd::INC_TRG != 0,
        write: false,",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "memory_not_the_games_or_read_only_is_refused"]),
    },
    Mutant {
        name: "gamemode: a game's chain written before every descriptor is checked",
        file: "kernel/gamemode/src/dma.rs",
        from: "        total += pieces(m, i as u8, d, &mut |_| {})?;",
        to: "        total += 1;",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_refusal_anywhere_writes_nothing"]),
    },
    Mutant {
        name: "gamemode: a game's FIFO address at its window's last bytes",
        file: "kernel/gamemode/src/dma.rs",
        from: "Some((pa, room)) if room >= 4 => Ok(pa),",
        to: "Some((pa, _)) => Ok(pa),",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_device_side_must_be_a_granted_window"]),
    },
    Mutant {
        name: "gamemode: the kernel's chain linked one descriptor short",
        file: "kernel/gamemode/src/dma.rs",
        from: "out_phys + 16 * (k as u32 + 1)",
        to: "out_phys + 16 * k as u32",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_chain_is_linked_in_order_and_ends_with_stop"]),
    },
    Mutant {
        name: "gamemode: a game's cache discard checked as a read",
        file: "kernel/gamemode/src/dma.rs",
        from: "    let write = op != CacheOp::Clean;",
        to: "    let write = false;",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "cache_calls_cover_only_the_games_memory"]),
    },
    Mutant {
        name: "gamemode: a game's cache call of any length",
        file: "kernel/gamemode/src/dma.rs",
        from: "    if len == 0 || len > CACHE_MOST {",
        to: "    if len == 0 {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "cache_calls_cover_only_the_games_memory"]),
    },
    Mutant {
        name: "gamemode: the kernel's chain overrun unchecked",
        file: "kernel/gamemode/src/dma.rs",
        from: "        if total > MAX_OUT {",
        to: "        if false {",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_chain_that_splits_past_the_kernels_room_is_refused"]),
    },
    Mutant {
        name: "mm: write-allocate's X bit not written on a section",
        file: "kernel/mm/src/arm.rs",
        from: "            Cache::WriteAllocate => SECTION_X | self.cb(),",
        to: "            Cache::WriteAllocate => self.cb(),",
        check: Check::Host(&["-p", "rp-kernel-mm", "write_allocate_sets_the_x_bit_on_sections_only"]),
    },
    Mutant {
        name: "mm: a section's X bit read as write-allocate whatever its C and B",
        file: "kernel/mm/src/arm.rs",
        from: "            Cache::WriteBack if d & SECTION_X != 0 => Cache::WriteAllocate,",
        to: "            _ if d & SECTION_X != 0 => Cache::WriteAllocate,",
        check: Check::Host(&["-p", "rp-kernel-mm", "x_without_c_and_b_is_not_write_allocate"]),
    },
    Mutant {
        name: "mm: sections switched to a policy that isn't write-back",
        file: "kernel/mm/src/pagetable.rs",
        from: "        if !cache.write_back() {
            return None;
        }
        let mut changed = 0;
        let end",
        to: "        let mut changed = 0;
        let end",
        check: Check::Host(&["-p", "rp-kernel-mm", "sections_and_pages_switch_between_the_write_back_policies_only"]),
    },
    Mutant {
        name: "mm: a device section switched to write-allocate",
        file: "kernel/mm/src/pagetable.rs",
        from: "            } = arm::l1_decode(mem.l1()[idx])
                && attrs.cache.write_back()",
        to: "            } = arm::l1_decode(mem.l1()[idx])",
        check: Check::Host(&["-p", "rp-kernel-mm", "sections_and_pages_switch_between_the_write_back_policies_only"]),
    },
    Mutant {
        name: "mm: a device page switched to write-allocate",
        file: "kernel/mm/src/pagetable.rs",
        from: "            if let L2::Small { phys, attrs } = arm::l2_decode(t[i])
                && attrs.cache.write_back()",
        to: "            if let L2::Small { phys, attrs } = arm::l2_decode(t[i])",
        check: Check::Host(&["-p", "rp-kernel-mm", "sections_and_pages_switch_between_the_write_back_policies_only"]),
    },
    Mutant {
        name: "gamemode: a clock profile faster than the session's allowed",
        file: "kernel/gamemode/src/clock.rs",
        from: "        Some(c) if c.core_khz() > found_khz => None,",
        to: "        Some(c) if c.core_khz() > found_khz + 1_000 => None,",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "never_faster_than_the_session_ran"]),
    },
    Mutant {
        name: "gamemode: CS3's RRR read with RBUFF's bit",
        file: "kernel/gamemode/src/clock.rs",
        from: "(msc1 >> 28) & 0x7)",
        to: "(msc1 >> 28) & 0xF)",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "cs3_fields_read_back_from_msc1"]),
    },
    Mutant {
        name: "gamemode: a profile drain written past the game's buffer",
        file: "kernel/gamemode/src/profile.rs",
        from: "        let n = if bytes < room { bytes } else { room };",
        to: "        let n = bytes;",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "drains_follow_each_other_and_the_rest_is_counted"]),
    },
    Mutant {
        name: "gamemode: an unaligned profile buffer taken",
        file: "kernel/gamemode/src/profile.rs",
        from: "        if !va.is_multiple_of(4) || len == 0",
        to: "        if len == 0",
        check: Check::Host(&["-p", "rp-kernel-gamemode", "a_buffer_is_whole_samples_in_the_address_space"]),
    },
    Mutant {
        name: "mode: the watchdog asks a millisecond late",
        file: "kernel/mode/src/lib.rs",
        from: "if !*asking && now.wrapping_sub(*last) >= *deadline {",
        to: "if !*asking && now.wrapping_sub(*last) > *deadline {",
        check: Check::Host(&["-p", "rp-mode", "the_watchdog_asks_once"]),
    },
    Mutant {
        name: "mode: a host acts on a superseded grant",
        file: "kernel/mode/src/lib.rs",
        from: "(Some(h), Some(t)) => h == t && h.slot == slot,",
        to: "(Some(h), Some(_)) => h.slot == slot,",
        check: Check::Host(&["-p", "rp-mode", "grants_alone"]),
    },
    Mutant {
        name: "mode: the way out leaves the game's slot running",
        file: "kernel/mode/src/lib.rs",
        from: "        steps.end(slot);
",
        to: "",
        check: Check::Host(&["-p", "rp-mode", "every_ending_takes_the_one_way_out"]),
    },
    Mutant {
        name: "mm: the freeze judges a private page's owner by its permissions",
        file: "kernel/mm/src/space.rs",
        from: "Backing::File { shared, .. } => !shared && !self.cache.holds(phys),
            Backing::Phys { .. } => return Ok(()),",
        to: "Backing::File { shared, .. } => !shared && false,
            Backing::Phys { .. } => return Ok(()),",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "freeze_keeps_or_lets_go_page_cache_pages_and_compresses_a_zero_private_copy",
        ]),
    },
    Mutant {
        name: "mm: unmap releases a process's private copy to the cache",
        file: "kernel/mm/src/space.rs",
        from: "            if cache.holds(phys) {
                cache.release(phys);",
        to: "            if true {
                cache.release(phys);",
        check: Check::Host(&["-p", "rp-kernel-mm", "a_private_copy_survives_a_downgrade"]),
    },
    Mutant {
        name: "clocks: the running point decoded from CCCR twice",
        file: "hal/pxa27x/src/clocks.rs",
        from: "Point::decode(self.cccr, self.ccsr, self.clkcfg)",
        to: "Point::decode(self.cccr, self.cccr, self.clkcfg)",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "the_point_is_the_running_one_when_cccr_and_ccsr_disagree",
        ]),
    },
    Mutant {
        name: "sdcard: blocks past the card's end taken",
        file: "drivers/sdcard/src/lib.rs",
        from: ".is_some_and(|end| end <= self.blocks);",
        to: ".is_some_and(|end| end <= u32::MAX);",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "blocks_past_the_end_are_refused_without_a_command",
        ]),
    },
    Mutant {
        name: "sdcard: a single-block write past the end taken",
        file: "drivers/sdcard/src/lib.rs",
        from: "    pub fn write(&mut self, lba: u32, buf: &[u8; BLOCK]) -> Result<(), Error> {
        self.may_write(lba, 1)?;",
        to: "    pub fn write(&mut self, lba: u32, buf: &[u8; BLOCK]) -> Result<(), Error> {",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "blocks_past_the_end_are_refused_without_a_command",
        ]),
    },
    Mutant {
        name: "sdcard: a locked card written",
        file: "drivers/sdcard/src/lib.rs",
        from: "        if self.read_only {
            return Err(Error::ReadOnly);
        }
        self.on_card(lba, count)",
        to: "        self.on_card(lba, count)",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "a_read_only_card_is_read_and_never_written",
        ]),
    },
    Mutant {
        name: "cardback: another card's place taken for this one's",
        file: "shell/today/src/cardback.rs",
        from: "    } else if lba >> VISIT == visit {",
        to: "    } else if lba >> VISIT <= visit {",
        check: Check::Host(&["-p", "rp-today", "--lib", "cardback::"]),
    },
    Mutant {
        name: "ontime: the old word left standing after a start",
        file: "shell/today/src/ontime.rs",
        from: "        let due = !self.begun
            || self.used",
        to: "        let due = self.used",
        check: Check::Host(&["-p", "rp-today", "--lib", "ontime::"]),
    },
    Mutant {
        name: "sdcard: a multi-block write past the end taken",
        file: "drivers/sdcard/src/lib.rs",
        from: "        assert_eq!(buf.len() % BLOCK, 0, \"not a whole number of blocks\");
        self.may_write(lba, buf.len() / BLOCK)?;
        if buf.len() > BLOCK && self.host.can_write_multiple() {",
        to: "        assert_eq!(buf.len() % BLOCK, 0, \"not a whole number of blocks\");
        if buf.len() > BLOCK && self.host.can_write_multiple() {",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "blocks_past_the_end_are_refused_without_a_command",
        ]),
    },
    Mutant {
        name: "card log: an SD write past the card's end taken",
        file: "hal/x51v/src/cardwrite.rs",
        from: "if lba >= card.blocks {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "sd_refusals_and_timeouts_are_false_never_a_hang",
        ]),
    },
    Mutant {
        name: "pe: an image larger than a process slot taken",
        file: "kernel/pe/src/lib.rs",
        from: "|| self.image_size > MAX_IMAGE",
        to: "|| false",
        check: Check::Host(&[
            "-p",
            "rp-kernel-pe",
            "hostile_sizes_and_rvas_are_errors_not_panics",
        ]),
    },
    Mutant {
        name: "pe: page protection asked past the image",
        file: "kernel/pe/src/lib.rs",
        from: "            return None; // past the image: unmapped",
        to: "            // past the image: unmapped",
        check: Check::Host(&[
            "-p",
            "rp-kernel-pe",
            "hostile_sizes_and_rvas_are_errors_not_panics",
        ]),
    },
    Mutant {
        name: "pe: an import table RVA summed unchecked",
        file: "kernel/pe/src/lib.rs",
        from: "    base.checked_add(off)
        .ok_or(FillError::Image(Error::BadLayout))",
        to: "    Ok(base + off)",
        check: Check::Host(&[
            "-p",
            "rp-kernel-pe",
            "hostile_sizes_and_rvas_are_errors_not_panics",
        ]),
    },
    Mutant {
        name: "pe: an export name index past the table taken",
        file: "kernel/pe/src/lib.rs",
        from: "        if i >= self.names {
            return Err(FillError::Image(Error::BadLayout));",
        to: "        if false {
            return Err(FillError::Image(Error::BadLayout));",
        check: Check::Host(&["-p", "rp-kernel-pe", "mutated_images_never_panic"]),
    },
    Mutant {
        name: "fat: a FAT bigger than FAT32 needs taken",
        file: "kernel/fat/src/lib.rs",
        from: "|| fat_sectors > MAX_FAT_SECTORS",
        to: "|| false",
        check: Check::Host(&["-p", "rp-fat", "hostile_multi_terabyte_geometry_is_refused"]),
    },
    Mutant {
        name: "fat: more clusters than a FAT32 entry names taken",
        file: "kernel/fat/src/lib.rs",
        from: "|| clusters > MAX_CLUSTERS",
        to: "|| false",
        check: Check::Host(&["-p", "rp-fat", "hostile_multi_terabyte_geometry_is_refused"]),
    },
    Mutant {
        name: "fat: a directory walked past FAT32's limit",
        file: "kernel/fat/src/lib.rs",
        from: "                // too): damaged.
                Some(c) if visited < self.dir_clusters_max() => cluster = c,",
        to: "                // too): damaged.
                Some(c) if visited <= self.clusters => cluster = c,",
        check: Check::Host(&["-p", "rp-fat", "a_directory_past_fat32s_limit_is_corrupt"]),
    },
    Mutant {
        name: "fat: a full-size directory grown past the limit",
        file: "kernel/fat/src/lib.rs",
        from: "None if visited >= self.dir_clusters_max() => return Err(Error::NoRoom),",
        to: "None if false => return Err(Error::NoRoom),",
        check: Check::Host(&["-p", "rp-fat", "a_directory_past_fat32s_limit_is_corrupt"]),
    },
    Mutant {
        name: "fat guard: a host write wrapped past the last block",
        file: "kernel/fat/src/guard.rs",
        from: "&& lba
                    .checked_add(i)",
        to: "&& Some(lba.wrapping_add(i))",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "a_write_wrapping_past_the_last_block_is_refused",
        ]),
    },
    Mutant {
        name: "ipc: a thread's call depth kept past its exit",
        file: "kernel/ipc/src/lib.rs",
        from: ".map_or(0, |d| usize::from(core::mem::take(d)))",
        to: ".map_or(0, |d| usize::from(*d))",
        check: Check::Host(&[
            "-p",
            "rp-kernel-ipc",
            "a_thread_number_reused_starts_outside_any_call",
        ]),
    },
    Mutant {
        name: "mbx-render: a frame missing commands shown",
        file: "drivers/mbx-render/src/lib.rs",
        from: "if self.pending_dropped {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_full_fifo_drops_the_frame_without_calling_it_a_hang",
        ]),
    },
    Mutant {
        name: "mbx-render: a full glyph memory drops every atlas (R172)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "        if let Some(o) = self.oldest_atlas(Some(slot)) {",
        to: "        if let Some(o) = self.oldest_atlas(Some(slot)).filter(|_| false) {",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_look_switch_uploads_only_its_new_atlases",
        ]),
    },
    Mutant {
        name: "mbx-render: one pair given up for room though it held no letter past ASCII (R1128)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "        while past.is_some() && self.more",
        to: "        if past.is_some() && self.more",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "letters_past_ascii_draw_as_the_cpu_draws_them_past_their_table_too",
        ]),
    },
    Mutant {
        name: "mbx-render: a letter past ASCII taken from another color's (R1128)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "usize::from(m.slot) == slot + 1 && u16::from(m.idx) == i",
        to: "u16::from(m.idx) == i",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "letters_past_ascii_draw_as_the_cpu_draws_them_past_their_table_too",
        ]),
    },
    Mutant {
        name: "letters: an accent drawn without its plain letter (R1128)",
        file: "drivers/draw/src/letters.rs",
        from: "for g in [base, &self.own] {",
        to: "for g in [&self.own, &self.own] {",
        check: Check::Host(&[
            "-p",
            "rp-draw",
            "an_accented_letter_is_its_plain_one_with_its_accent",
        ]),
    },
    Mutant {
        name: "letters: a letter cut short read past its end (R1128)",
        file: "drivers/draw/src/letters.rs",
        from: "            _ => return (0, k),",
        to: "            _ => return (0, n),",
        check: Check::Host(&[
            "-p",
            "rp-draw",
            "characters_read_as_utf_8_and_any_bytes_end",
        ]),
    },
    Mutant {
        name: "mbx-render: a full picture cache empties whole, not the oldest picture (ruling 2026-11-10)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "            if let Some((_, k)) = oldest {",
        to: "            if let Some((_, k)) = oldest.filter(|_| false) {",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_full_picture_cache_evicts_the_oldest_picture_not_the_whole_cache",
        ]),
    },
    Mutant {
        name: "shell: data that may show anywhere marks the whole screen again (R191)",
        file: "shell/core/src/lib.rs",
        from: "    pub(crate) fn restate(&mut self) {
        self.restated = true;",
        to: "    pub(crate) fn restate(&mut self) {
        self.dirty(Rect::new(0, 0, W, H));",
        check: Check::Host(&[
            "-p",
            "rp-shell",
            "data_that_shows_little_or_nowhere_marks_only_that",
        ]),
    },
    Mutant {
        name: "draw: a command added between the matched ends left unmarked (R191)",
        file: "drivers/draw/src/changes.rs",
        from: "    for k in &new[head..new.len() - tail] {
        mark(area(k));",
        to: "    for k in &new[head..new.len() - tail] {
        let _ = k;",
        check: Check::Host(&[
            "-p",
            "rp-draw",
            "a_command_added_or_taken_away_marks_only_its_area",
        ]),
    },
    Mutant {
        name: "2D renderer: a return started from the kept screen without copying it in (R191, ruling 2026-11-12)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "        if seeded {
            self.copy_as(narrow(dst), narrow(self.l.kept), SCREEN);",
        to: "        if seeded {
            let _ = dst;",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_return_started_from_the_kept_screen_matches_a_whole_redraw",
        ]),
    },
    Mutant {
        name: "2D renderer: a kept screen used over a changed wallpaper (R191, ruling 2026-11-12)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "            g == self.wall_gen || id.is_some_and(|id| self.wall_id == Some(id))",
        to: "            let _ = (g, id);
            true",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_kept_screen_is_refused_after_the_wallpaper_changes_and_a_late_refusal_draws_whole",
        ]),
    },
    Mutant {
        name: "shell: a return to Today marks nothing that changed while away (R191, ruling 2026-11-12)",
        file: "shell/core/src/lib.rs",
        from: "                    rp_draw::changes::changed_areas(&kept[..m * k], &now[..n * k], |r| {
                        f.damage(r);
                    });",
        to: "                    let _ = (kept, m, n);",
        check: Check::Host(&[
            "-p",
            "rp-shell",
            "today_kept_and_back_marks_only_where_today_changed",
        ]),
    },
    Mutant {
        name: "game path: a step down by pixel count, not the game's measured times (R90, ADR-0038 G2)",
        file: "services/graphics/src/route.rs",
        from: ".find(|&r| self.allowed(r) && self.times[r as usize].is_none_or(|t| t < now));",
        to: ".find(|&r| self.allowed(r) && (now > 0 || self.times[r as usize].is_some()));",
        check: Check::Host(&[
            "-p",
            "rp-graphics",
            "the_ranking_is_by_measured_time_not_by_pixels",
        ]),
    },
    Mutant {
        name: "temperature guard: no hysteresis, back up as soon as the reading leaves the trip (R76)",
        file: "drivers/mbx-display/src/heat.rs",
        from: "            Some(v) if v >= self.clear => false,",
        to: "            Some(v) if v > self.trip => false,",
        check: Check::Host(&[
            "-p",
            "rp-drv-mbx-display",
            "it_steps_down_at_the_trip_and_up_only_past_the_band",
        ]),
    },
    Mutant {
        name: "2D renderer: the commands under a panel's body drawn again (R191 Start menu, ruling (b) 2026-11-12)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "    let Some((p, _, clears)) = best else {",
        to: "    let Some((p, _, clears)) = best.filter(|_| false) else {",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_panel_opened_over_the_screen_draws_nothing_under_its_body",
        ]),
    },
    Mutant {
        name: "2D renderer: last frame's damage brought forward whole where this frame's covers most of it (R414)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                match Pieces::one(r).less(&rects[..n]) {",
        to: "                match Pieces::one(r).less(&rects[..n]).filter(|_| false) {",
        check: Check::Host(&["-p", "rp-mbx-render", "a_dragged_list_copies_only_what_it_must"]),
    },
    Mutant {
        name: "2D renderer: the background copied under fills that write over it (R414)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                [r.intersect(&within), Rect::default(), Rect::default()]",
        to: "                [Rect::default(), Rect::default(), Rect::default()]",
        check: Check::Host(&["-p", "rp-mbx-render", "a_dragged_list_copies_only_what_it_must"]),
    },
    Mutant {
        name: "2D renderer: fills drawn whole under the fills that write over them (R414, Notes' paper)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "    let all = less(&|_| true).filter(|p| fill || p.n == 0);",
        to: "    let all = less(&|_| true).filter(|p| fill && p.n == 0);",
        check: Check::Host(&["-p", "rp-mbx-render", "opaque_paper_is_drawn_once_not_once_a_fill"]),
    },
    Mutant {
        name: "2D renderer: pieces sharing an edge never joined, a column of cards splits the background past its pieces (R414)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                    out.merge();",
        to: "                    let _ = &out;",
        check: Check::Host(&["-p", "rp-mbx-render", "opaque_paper_is_drawn_once_not_once_a_fill"]),
    },
    Mutant {
        name: "2D renderer: moving glass hoisted at first sight, the background rebuilt every frame (R414)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                    self.glass_seen[..self.glass_n].contains(&key)",
        to: "                    true",
        check: Check::Host(&["-p", "rp-mbx-render", "a_dragged_list_copies_only_what_it_must"]),
    },
    Mutant {
        name: "2D renderer: nothing drawn through a panel's corners (R191 Start menu, ruling (b) 2026-11-12)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                    Some((p, pieces)) if i < *p => pieces.all(),",
        to: "                    Some((p, pieces)) if i < *p => &pieces.all()[..0],",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_panel_opened_over_the_screen_draws_nothing_under_its_body",
        ]),
    },
    Mutant {
        name: "graphics: the flip back to screen 0 before 3D work skipped (C71 R-B, R190)",
        file: "services/graphics/src/lib.rs",
        from: "        let flipped = self.two_d.front() != safe;
        if flipped {",
        to: "        let flipped = self.two_d.front() != safe;
        if false && flipped {",
        check: Check::Host(&[
            "-p",
            "rp-graphics",
            "a_scene_after_an_idle_frame_on_screen_1_flips_back_to_screen_0",
        ]),
    },
    Mutant {
        name: "vram-map: screen 0 back outside the safe region, where the scan-out spoils 3D (C71)",
        file: "drivers/vram-map/src/lib.rs",
        from: "    r(\"screen 0\", 0, SCREEN_BYTES, 0x1000),",
        to: "    r(\"screen 0\", 0x9D_6000, SCREEN_BYTES, 0x1000),",
        check: Check::Host(&["-p", "rp-vram-map", "screen_0_alone_in_the_safe_region"]),
    },
    Mutant {
        name: "FAT write: clusters merged into one command across a gap (R463)",
        file: "kernel/fat/src/node.rs",
        from: "                        Some(c) if c == last + 1 => c,",
        to: "                        Some(c) => c,",
        check: Check::Host(&["-p", "rp-fat", "a_fragmented_card_still_reserves_and_reads_back"]),
    },
    Mutant {
        name: "exFAT write: clusters merged into one command across a gap (R463)",
        file: "kernel/fat/src/node_ex.rs",
        from: "                        Some(c) if c == last + 1 => c,",
        to: "                        Some(c) => c,",
        check: Check::Host(&["-p", "rp-fat", "a_fragmented_card_still_reserves_and_reads_back"]),
    },
    Mutant {
        name: "exFAT read: clusters merged into one command across a gap (R463)",
        file: "kernel/fat/src/exfat.rs",
        from: "                        Some(c) if c == cluster + 1 => c,",
        to: "                        Some(c) => c,",
        check: Check::Host(&["-p", "rp-fat", "a_fragmented_card_still_reserves_and_reads_back"]),
    },
    Mutant {
        name: "exFAT read: a cluster a command again (R463)",
        file: "kernel/fat/src/exfat.rs",
        from: "            while (run + 1) * cb <= max && pos + run * cb < end {",
        to: "            while false && (run + 1) * cb <= max && pos + run * cb < end {",
        check: Check::Host(&["-p", "rp-fat", "a_contiguous_write_is_one_card_command"]),
    },
    Mutant {
        name: "staged upload: a failed DMA send is not redone by the CPU (T2)",
        file: "drivers/vram-map/src/staged.rs",
        from: "            self.mem.store(at, &self.staging[k * h..k * h + n]);",
        to: "",
        check: Check::Host(&["-p", "rp-vram-map", "staged::"]),
    },
    Mutant {
        name: "staged upload: the CPU refills the half still in flight (T2)",
        file: "drivers/vram-map/src/staged.rs",
        from: "            self.fill = 1 - k;\n",
        to: "",
        check: Check::Host(&["-p", "rp-vram-map", "staged::"]),
    },
    Mutant {
        name: "staged upload: a word in flight read from memory it hasn't reached (T2)",
        file: "drivers/vram-map/src/staged.rs",
        from: "            return Some(self.half(1 - self.fill)[i]);",
        to: "            return self.mem.load(at);",
        check: Check::Host(&["-p", "rp-vram-map", "staged::"]),
    },
    Mutant {
        name: "staging memory: long stores never staged, the CPU alone (R465)",
        file: "drivers/vram-map/src/staged.rs",
        from: "        if words.len() >= SEND_MIN_WORDS && self.stage.is_some() {",
        to: "        if false {",
        check: Check::Host(&["-p", "rp-vram-map", "staging_mem"]),
    },
    Mutant {
        name: "staging memory: the shortest staged store left to the CPU (R465)",
        file: "drivers/vram-map/src/staged.rs",
        from: "        if words.len() >= SEND_MIN_WORDS && self.stage.is_some() {",
        to: "        if words.len() > SEND_MIN_WORDS && self.stage.is_some() {",
        check: Check::Host(&["-p", "rp-vram-map", "staging_mem"]),
    },
    Mutant {
        name: "draw: damage under a later rectangle kept, drawn twice (R172)",
        file: "drivers/draw/src/lib.rs",
        from: "        if d.intersect(r) == d || (touching(&d, r) && waste(&d, r) <= area(&d.intersect(r))) {
",
        to: "        if false && (d.intersect(r) == d || (touching(&d, r) && waste(&d, r) <= area(&d.intersect(r)))) {
",
        check: Check::Host(&[
            "-p",
            "rp-draw",
            "dirty_rectangles_never_list_a_pixel_twice_where_avoidable",
        ]),
    },
    Mutant {
        name: "mbx-render: the frame's atlases not marked before drawing (R172)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "        self.mark_atlases(frame);
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_look_switch_uploads_only_its_new_atlases",
        ]),
    },
    Mutant {
        name: "mbx-render: a dropped frame's half-made background kept",
        file: "drivers/mbx-render/src/lib.rs",
        from: "            // made again, the next two frames drawn whole.
            self.bg_hash = None;",
        to: "            // made again, the next two frames drawn whole.",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_full_fifo_drops_the_frame_without_calling_it_a_hang",
        ]),
    },
    Mutant {
        name: "mbx-render: a full FIFO not counted apart from hangs",
        file: "drivers/mbx-render/src/lib.rs",
        from: "        self.fifo_full += 1;
",
        to: "
",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "a_full_fifo_drops_the_frame_without_calling_it_a_hang",
        ]),
    },
    Mutant {
        name: "mbx-render: the 2D dither not the 3D core's (thresholds rounded down)",
        file: "drivers/mbx-render/src/lib.rs",
        from: "    let rb = 8 - (t * 8).div_ceil(16);",
        to: "    let rb = 8 - (t * 8) / 16;",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "the_pattern_then_truncation_is_the_3d_cores_dither",
        ]),
    },
    Mutant {
        name: "mbx-render: the work picture never converted into the screen",
        file: "drivers/mbx-render/src/lib.rs",
        from: "            self.convert(dst, clip);\n",
        to: "",
        check: Check::Host(&["-p", "rp-mbx-render", "every_command_matches_the_reference"]),
    },
    Mutant {
        name: "mbx-render: the dither added to the 16-bit screen, not the work picture",
        file: "drivers/mbx-render/src/lib.rs",
        from: "                self.dither_rect(work, clip);",
        to: "                self.dither_rect(dst, clip);",
        check: Check::Host(&[
            "-p",
            "rp-mbx-render",
            "the_screen_is_the_work_picture_dithered_as_the_3d_core_would",
        ]),
    },
    Mutant {
        name: "mbx-render: the 16-bit wallpaper's green narrowed wrong",
        file: "drivers/mbx-render/src/lib.rs",
        from: "    ((p >> 8) & 0xF800 | (p >> 5) & 0x07E0 | (p >> 3) & 0x001F) as u16",
        to: "    ((p >> 8) & 0xF800 | (p >> 6) & 0x07E0 | (p >> 3) & 0x001F) as u16",
        check: Check::Host(&[
            "-p",
            "rp-today",
            "the_16_bit_wallpaper_is_rgb565_and_keeps_the_average",
        ]),
    },
    Mutant {
        name: "graphics: the 3D area rendered undithered into the 16-bit screen",
        file: "drivers/mbx3d-render/src/lib.rs",
        from: "            format: PixelFormat::Rgb565Dithered,\n        }\n    }",
        to: "            format: PixelFormat::Rgb565,\n        }\n    }",
        check: Check::Host(&[
            "-p",
            "rp-graphics",
            "the_scene_owns_its_area_and_nothing_half_drawn_reaches_the_screen",
        ]),
    },
    Mutant {
        name: "vram-map: a test image's measured address moved",
        file: "drivers/vram-map/src/lib.rs",
        from: "        r(\"screen 1\", 0x0034_0000, SCREEN_BYTES, 0x1000),",
        to: "        r(\"screen 1\", 0x0035_0000, SCREEN_BYTES, 0x1000),",
        check: Check::Host(&["-p", "rp-vram-map", "the_test_images_map_is_frozen"]),
    },
    Mutant {
        name: "loader: every start taken for the first (the board never put back, C39)",
        file: "hal/x51v/src/devices.rs",
        from: "    unsafe { core::ptr::addr_of_mut!(LOADER_FRESH).replace(false) }",
        to: "    unsafe { core::ptr::addr_of_mut!(LOADER_FRESH).replace(false) };
    true",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "board: a gamma change not seen (left as the image set it, C39)",
        file: "hal/x51v/src/board.rs",
        from: "        if (self.gsctrl ^ now.gsctrl) & GSCTRL_GAMMA != 0 || self.gamma != now.gamma {",
        to: "        if (self.gsctrl ^ now.gsctrl) & GSCTRL_GAMMA != 0 {",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "only_the_kept_bits_count_and_each_kind_is_named",
        ]),
    },
    Mutant {
        name: "pe: an image for another CPU taken (x86)",
        file: "kernel/pe/src/lib.rs",
        from: "if u16_at(headers, opt)? != 0x10B || !matches!(machine, MACHINE_ARM | MACHINE_THUMB) {",
        to: "if u16_at(headers, opt)? != 0x10B {",
        check: Check::Host(&["-p", "rp-kernel-pe", "rejects_malformed_images"]),
    },
    Mutant {
        name: "lz4: a match before the start of the output taken (the slow path)",
        file: "lib/lz4/src/lib.rs",
        from: "if offset == 0 || offset > o {",
        to: "if offset == 0 {",
        check: Check::Host(&["-p", "rp-lz4", "rejects_hostile_blocks"]),
    },
    Mutant {
        name: "lz4: a match before the start of the output taken (the fast path)",
        file: "lib/lz4/src/lib.rs",
        from: "if offset == 0 || offset > o2 {",
        to: "if offset == 0 {",
        check: Check::Host(&["-p", "rp-lz4", "hostile_input_never_panics"]),
    },
    Mutant {
        name: "lz4: a match running past the output's end taken",
        file: "lib/lz4/src/lib.rs",
        from: "        if end > dst.len() {\n            return Err(Error::Overflow);\n        }\n        copy_match",
        to: "        copy_match",
        check: Check::Host(&["-p", "rp-lz4", "rejects_hostile_blocks"]),
    },
    Mutant {
        name: "lz4: the fast path's room check short of its largest sequence",
        file: "lib/lz4/src/lib.rs",
        from: "o + 14 + 18 <= dst.len()",
        to: "o + 14 <= dst.len()",
        check: Check::Host(&["-p", "rp-lz4", "hostile_input_never_panics"]),
    },
    Mutant {
        name: "ipc: a handle granted with rights its holder doesn't have",
        file: "kernel/ipc/src/lib.rs",
        from: "if !e.rights().contains(Rights::GRANT) || !e.rights().contains(rights) {",
        to: "if !e.rights().contains(Rights::GRANT) {",
        check: Check::Host(&["-p", "rp-kernel-ipc", "rights_never_grow"]),
    },
    Mutant {
        name: "ipc: a call through a handle without the CALL right",
        file: "kernel/ipc/src/lib.rs",
        from: "        if !e.rights().contains(Rights::CALL) {
            return Err(Error::NoRight);
        }
",
        to: "",
        check: Check::Host(&["-p", "rp-kernel-ipc", "rights_never_grow"]),
    },
    Mutant {
        name: "ipc: an old handle reaches the port that took its place (no generation check)",
        file: "kernel/ipc/src/lib.rs",
        from: "if p.generation != e.generation() {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-ipc",
            "an_exited_server_closes_its_ports_and_reuse_cant_be_reached_by_old_handles",
        ]),
    },
    Mutant {
        name: "ipc: calls nest without bound",
        file: "kernel/ipc/src/lib.rs",
        from: "if d >= MAX_DEPTH {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-kernel-ipc", "nesting_is_bounded_and_unwinds"]),
    },
    Mutant {
        name: "ipc: a handle table grows past its quota of pages",
        file: "kernel/ipc/src/lib.rs",
        from: "if p >= HANDLE_PAGES {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-kernel-ipc", "tables_are_bounded"]),
    },
    Mutant {
        name: "fat guard: the MBR written with a new partition table",
        file: "kernel/fat/src/guard.rs",
        from: "return lba == 0 && s[PARTITIONS] == self.partitions;",
        to: "return lba == 0;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "a_format_or_a_new_partition_table_is_refused",
        ]),
    },
    Mutant {
        name: "fat guard: the boot sector reformatted (its geometry not compared)",
        file: "kernel/fat/src/guard.rs",
        from: "return s[geo] == g.geometry[..g.geometry_len];",
        to: "return true;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "a_format_or_a_new_partition_table_is_refused",
        ]),
    },
    Mutant {
        name: "fat guard: a boot file's chain relinked",
        file: "kernel/fat/src/guard.rs",
        from: "if end { v >= EOC_MIN } else { v == want }",
        to: "if end { v >= EOC_MIN } else { true }",
        check: Check::Host(&["-p", "rp-fat", "a_boot_files_chain_cannot_be_relinked"]),
    },
    Mutant {
        name: "fat guard: a boot file's chain end moved",
        file: "kernel/fat/src/guard.rs",
        from: "if end { v >= EOC_MIN } else { v == want }",
        to: "if end { true } else { v == want }",
        check: Check::Host(&["-p", "rp-fat", "a_boot_files_chain_end_cannot_be_moved"]),
    },
    Mutant {
        name: "fat guard: a boot file's data written over",
        file: "kernel/fat/src/guard.rs",
        from: "/ self.sectors_per_cluster + 2;
            if files.iter().any(|f| holds(&f.extents[..f.runs], cluster)) {",
        to: "/ self.sectors_per_cluster + 2;
            if false {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "a_protected_sector_inside_a_long_write_is_caught",
        ]),
    },
    Mutant {
        name: "fat guard: a boot file renamed (its directory entry's name not compared)",
        file: "kernel/fat/src/guard.rs",
        from: "e[..11] == f.name_attr[..11]",
        to: "true",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "boot_files_cannot_be_deleted_replaced_or_renamed",
        ]),
    },
    Mutant {
        name: "fat guard: half a FAT12 entry not judged",
        file: "kernel/fat/src/guard.rs",
        from: "v & vm == raw & vm",
        to: "true",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "fat12_a_write_covering_half_a_protected_entry_is_judged_on_that_half",
        ]),
    },
    Mutant {
        name: "fat guard: a FAT12 entry starting in the sector before skipped",
        file: "kernel/fat/src/guard.rs",
        from: "FatKind::Fat12 => self.fat.first_at(lo).saturating_sub(1),",
        to: "FatKind::Fat12 => self.fat.first_at(lo),",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "fat12_a_write_covering_half_a_protected_entry_is_judged_on_that_half",
        ]),
    },
    Mutant {
        name: "fat guard: FAT12/16's fixed root taken for reserved sectors",
        file: "kernel/fat/src/guard.rs",
        from: "if lba < self.root_lba {",
        to: "if lba < self.data_start {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "fat16_the_fixed_root_keeps_boot_entries_and_takes_new_ones",
        ]),
    },
    Mutant {
        name: "fat guard: a FAT16 chain end moved",
        file: "kernel/fat/src/guard.rs",
        from: "if end { v >= 0xFFF8 } else { v == want }",
        to: "if end { true } else { v == want }",
        check: Check::Host(&["-p", "rp-fat", "every_fat_width_keeps_a_boot_files_chain"]),
    },
    Mutant {
        name: "fat guard: a FAT16 chain relinked",
        file: "kernel/fat/src/guard.rs",
        from: "if end { v >= 0xFFF8 } else { v == want }",
        to: "if end { v >= 0xFFF8 } else { true }",
        check: Check::Host(&["-p", "rp-fat", "every_fat_width_keeps_a_boot_files_chain"]),
    },
    Mutant {
        name: "fat guard: a whole FAT12 entry relinked",
        file: "kernel/fat/src/guard.rs",
        from: "if end { v >= 0xFF8 } else { v == want }",
        to: "if end { v >= 0xFF8 } else { true }",
        check: Check::Host(&["-p", "rp-fat", "every_fat_width_keeps_a_boot_files_chain"]),
    },
    Mutant {
        name: "exfat guard: the boot sector's layout not compared",
        file: "kernel/fat/src/guard.rs",
        from: ".filter(|i| !EX_VOLATILE.contains(i))",
        to: ".filter(|_| false)",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "exfat_flags_and_timestamps_pass_names_bitmap_and_boot_region_do_not",
        ]),
    },
    Mutant {
        name: "exfat guard: a chained boot file's end moved",
        file: "kernel/fat/src/guard.rs",
        from: "Some(FAT_MASK) => le32(s, i as usize * 4) == 0xFFFF_FFFF,",
        to: "Some(FAT_MASK) => true,",
        check: Check::Host(&["-p", "rp-fat", "exfat_a_chained_boot_file_keeps_its_links"]),
    },
    Mutant {
        name: "exfat guard: a boot file's bitmap bits cleared",
        file: "kernel/fat/src/guard.rs",
        from: "s[(bit / 8) as usize] & 1 << (bit % 8) != 0",
        to: "true",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "exfat_flags_and_timestamps_pass_names_bitmap_and_boot_region_do_not",
        ]),
    },
    Mutant {
        name: "exfat guard: a boot file's data written over",
        file: "kernel/fat/src/guard.rs",
        from: ">> self.cluster_shift) + 2;
            if files.iter().any(|f| holds(&f.extents[..f.runs], cluster)) {",
        to: ">> self.cluster_shift) + 2;
            if false {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "every_format_protects_a_scattered_boot_file_run_by_run",
        ]),
    },
    Mutant {
        name: "exfat guard: a boot file's file entry deleted",
        file: "kernel/fat/src/guard.rs",
        from: "e[0] == was[0] && e[1] == was[1] && (now == real || now == ex_shown(real))",
        to: "true",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "exfat_flags_and_timestamps_pass_names_bitmap_and_boot_region_do_not",
        ]),
    },
    Mutant {
        name: "exfat guard: a name longer than one entry let through",
        file: "kernel/fat/src/exfat.rs",
        from: "if at.count > EX_SET {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "an_exfat_boot_file_with_a_long_name_gives_no_guard",
        ]),
    },
    Mutant {
        name: "mkfs: the old boot sector left mountable",
        file: "kernel/fat/src/mkfs.rs",
        from: "zero(dev, old, 1, s)?;",
        to: "let _ = old;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "a_cut_format_leaves_no_mountable_volume_until_the_last_write",
        ]),
    },
    Mutant {
        name: "fat: end marks read as links on a narrow FAT",
        file: "kernel/fat/src/lib.rs",
        from: "if v >= m - 7 {",
        to: "if v >= m - 1 {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "end_and_bad_marks_read_alike_on_every_fat_width",
        ]),
    },
    Mutant {
        name: "fat: FAT12's last count taken as FAT16's first",
        file: "kernel/fat/src/lib.rs",
        from: "} else if clusters < FAT12_LIMIT {",
        to: "} else if clusters <= FAT12_LIMIT {",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "the_fat_type_at_the_cluster_count_edges_is_what_mount_decides",
        ]),
    },
    Mutant {
        name: "mkfs: the up-case table's runs moved",
        file: "kernel/fat/src/mkfs.rs",
        from: "const UPCASE_RUNS: [(u32, u32); 4] = [(1415, 6134),",
        to: "const UPCASE_RUNS: [(u32, u32); 4] = [(1416, 6133),",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "the_up_case_table_is_the_specifications_byte_for_byte",
        ]),
    },
    Mutant {
        name: "fat: a straddling FAT12 entry's low half not written",
        file: "kernel/fat/src/lib.rs",
        from: "self.fat_buf[SECTOR - 1] = w[0];",
        to: "let _ = w[0];",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "fat12_entries_straddling_a_sector_keep_their_neighbours",
        ]),
    },
    Mutant {
        name: "msc: a medium change cuts off the transfer under way",
        file: "drivers/usb-msc/src/lib.rs",
        from: "if self.phase != Phase::Command {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_medium_change_mid_transfer_waits_for_the_command_to_end",
        ]),
    },
    Mutant {
        name: "msc: blocks served without the unit's view",
        file: "drivers/usb-msc/src/lib.rs",
        from: "lun.view(lba, &mut self.buf[at..at + n * BLOCK]);",
        to: "let _ = at;",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "every_block_served_passes_through_the_units_view",
        ]),
    },
    Mutant {
        name: "fat guard: the PC not shown the boot files hidden",
        file: "kernel/fat/src/guard.rs",
        from: "s[f.entry_offset + 11] = shown(f.name_attr[11]);",
        to: "let _ = f;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "the_pc_sees_boot_files_hidden_and_the_card_keeps_them_as_they_are",
        ]),
    },
    Mutant {
        name: "fat guard: the PC's shown attributes written to the card",
        file: "kernel/fat/src/guard.rs",
        from: "s[f.entry_offset + 11] = f.name_attr[11];",
        to: "let _ = f;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "the_pc_sees_boot_files_hidden_and_the_card_keeps_them_as_they_are",
        ]),
    },
    Mutant {
        name: "exfat guard: the PC's shown attributes written to the card",
        file: "kernel/fat/src/guard.rs",
        from: "f.set_attrs(&mut s[o..o + 32], f.real_attrs());",
        to: "let _ = (f, o);",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "the_pc_sees_boot_files_hidden_and_the_card_keeps_them_as_they_are",
        ]),
    },
    Mutant {
        name: "mm: a frame range added over frames already owned",
        file: "kernel/mm/src/frames.rs",
        from: "if (start..end).any(|f| self.owns(f)) {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "add_range_rejects_overlap_and_overflow",
        ]),
    },
    Mutant {
        name: "mm: a frame freed twice (or one it never handed out)",
        file: "kernel/mm/src/frames.rs",
        from: "        if t & USED == 0 {
            return Err(Error::NotAllocated);
        }
",
        to: "",
        check: Check::Host(&["-p", "rp-kernel-mm", "rejects_double_and_interior_frees"]),
    },
    Mutant {
        name: "mm: a small page mapped over an existing mapping",
        file: "kernel/mm/src/pagetable.rs",
        from: "if t[i] != 0 {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-kernel-mm", "never_overwrites_a_mapping"]),
    },
    Mutant {
        name: "mm: a section mapped over an existing mapping",
        file: "kernel/mm/src/pagetable.rs",
        from: "if *l1 != 0 {",
        to: "if false {",
        check: Check::Host(&["-p", "rp-kernel-mm", "sections_for_the_kernel_direct_map"]),
    },
    Mutant {
        name: "mm: a large page mapped over existing small pages",
        file: "kernel/mm/src/pagetable.rs",
        from: "if t[first..first + 16].iter().any(|&e| e != 0) {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "a_large_page_never_lands_on_small_pages",
        ]),
    },
    Mutant {
        name: "mm: a process given the kernel's or the shared domain",
        file: "kernel/mm/src/domains.rs",
        from: "for c in FIRST..=self.last {",
        to: "for c in 0..=self.last {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "reserved_domains_never_go_to_processes",
        ]),
    },
    Mutant {
        name: "mm: a process given a driver host's domain (O5 P6)",
        file: "kernel/mm/src/domains.rs",
        from: "for c in FIRST..=self.last {",
        to: "for c in FIRST..=LAST {",
        check: Check::Host(&[
            "-p",
            "rp-kernel-mm",
            "processes_stay_below_the_hosts_domains",
        ]),
    },
    Mutant {
        name: "usb-msc: a read or write past the card's end (or wrapping) let through",
        file: "drivers/usb-msc/src/lib.rs",
        from: "if lba.checked_add(count).is_none_or(|end| end > blocks) {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "out_of_range_and_wrapping_requests_never_touch_the_card",
        ]),
    },
    Mutant {
        name: "usb-msc: a transfer the host asked for differently (length, direction) carried out",
        file: "drivers/usb-msc/src/lib.rs",
        from: "if u64::from(self.host_len) != bytes || (count > 0 && self.host_in == write) {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "a_mismatched_transfer_is_refused_without_card_access",
        ]),
    },
    Mutant {
        name: "usb-msc: a write to a write-protected unit carried out",
        file: "drivers/usb-msc/src/lib.rs",
        from: "if write && read_only {",
        to: "if false {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "write_protection_is_honoured_and_reported",
        ]),
    },
    Mutant {
        name: "usb-msc: a command block without its signature (or the wrong length) taken",
        file: "drivers/usb-msc/src/lib.rs",
        from: "if n != CBW_LEN || u32::from_le_bytes([c[0], c[1], c[2], c[3]]) != CBW_SIGNATURE {",
        to: "if n != CBW_LEN {",
        check: Check::Host(&[
            "-p",
            "rp-usb-msc",
            "malformed_cbws_are_ignored_and_the_next_command_works",
        ]),
    },
    Mutant {
        name: "cf: a transfer past the card's end sent to it",
        file: "drivers/cf/src/lib.rs",
        from: "Some(end) if end <= self.sectors => Ok(n),",
        to: "Some(_) => Ok(n),",
        check: Check::Host(&[
            "-p",
            "rp-drv-cf",
            "transfers_past_the_end_are_refused_before_the_card_sees_them",
        ]),
    },
    Mutant {
        name: "cf: a card still in reset accessed (its READY line not waited for)",
        file: "drivers/cf/src/lib.rs",
        from: "        if lines.ready() {
            return Ok(ResetSeen {",
        to: "        if true {
            return Ok(ResetSeen {",
        check: Check::Host(&[
            "-p",
            "rp-drv-cf",
            "a_card_that_never_comes_out_of_reset_is_never_accessed",
        ]),
    },
    Mutant {
        name: "xtask: the emulator's clean-up ends another run's emulator (a port prefix)",
        file: "xtask/src/emu/mod.rs",
        from: "'qemu-system-arm .*-monitor tcp:127.0.0.1:{monitor_port}[,]'",
        to: "'qemu-system-arm .*-monitor tcp:127.0.0.1:{monitor_port}'",
        check: Check::Host(&["-p", "xtask", "cleanup_ends_only_this_runs_processes"]),
    },
    Mutant {
        name: "xtask: the emulator's clean-up leaves an emulator that ignores SIGTERM (C15)",
        file: "xtask/src/emu/mod.rs",
        from: "pkill -KILL -f {mine}; {wait}; ",
        to: "",
        check: Check::Host(&["-p", "xtask", "cleanup_ends_only_this_runs_processes"]),
    },
    Mutant {
        name: "xtask: an emulator check without its own recorder plays sound on the PC",
        file: "xtask/src/emu/mod.rs",
        from: "    if !extra.contains(&\"-audiodev\") {",
        to: "    if false {",
        check: Check::Host(&["-p", "xtask", "the_emulator_never_plays_sound_out_loud"]),
    },
    Mutant {
        name: "xtask serve: an unknown path answered with a kit file",
        file: "xtask/src/serve.rs",
        from: ".map_or(Route::NotFound, |f| Route::File(f))",
        to: ".map_or(Route::File(FILES[0]), |f| Route::File(f))",
        check: Check::Host(&["-p", "xtask", "only_the_kit_files_are_served"]),
    },
    Mutant {
        name: "fat: a FAT12/16 volume (a fixed root directory) taken for FAT32",
        file: "kernel/fat/src/lib.rs",
        from: "let fat32 = root_entries == 0 && fat16_size == 0;",
        to: "let fat32 = true;",
        check: Check::Host(&[
            "-p",
            "rp-fat",
            "every_format_mounts_writes_and_checks_clean",
        ]),
    },
    Mutant {
        name: "fat: a new name ending in a dot taken (Windows can't open it)",
        file: "kernel/fat/src/lib.rs",
        from: "        || name.ends_with(b\".\")
",
        to: "",
        check: Check::Host(&["-p", "rp-fat", "refuses_names_fat_does_not_allow"]),
    },
    Mutant {
        name: "cab: an over-subscribed Huffman code taken (its codes overlap)",
        file: "personality/ce/cab/src/inflate.rs",
        from: "            if left < 0 {",
        to: "            if false {",
        check: Check::Host(&["-p", "rp-cab", "over_subscribed_code_is_refused"]),
    },
    Mutant {
        name: "cab: a literal written past the output limit",
        file: "personality/ce/cab/src/inflate.rs",
        from: "            if *pos >= end {",
        to: "            if *pos >= window.len() {",
        check: Check::Host(&["-p", "rp-cab", "output_limit_is_enforced"]),
    },
    Mutant {
        name: "udc: a configured device (or a PC still retrying) unplugged",
        file: "drivers/pxa-udc/src/unplug.rs",
        from: "        if configured || resets != self.resets {",
        to: "        if resets != self.resets {",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "a_pc_that_talks_or_a_configured_device_is_never_unplugged",
        ]),
    },
    Mutant {
        name: "udc: the host controller run without our communication area (it writes memory there)",
        file: "drivers/pxa-udc/src/unplug.rs",
        from: "    uhc.write32(HCCA, core::ptr::addr_of!(hcca) as usize as u32);",
        to: "    let _ = &hcca;",
        check: Check::Host(&[
            "-p",
            "rp-drv-pxa-udc",
            "the_host_controller_never_runs_without_our_communication_area",
        ]),
    },
    Mutant {
        name: "legacysync: a cab name with `..` (outside the INI's folder) used on the PC",
        file: "pc/legacysync/src/stage.rs",
        from: "            .any(|p| p.is_empty() || *p == \".\" || *p == \"..\")",
        to: "            .any(|p| p.is_empty() || *p == \".\")",
        check: Check::Host(&[
            "-p",
            "rp-legacysync",
            "cab_names_escaping_the_ini_folder_are_refused",
        ]),
    },
    Mutant {
        name: "usb host: taken in an image that doesn't allow it",
        file: "drivers/pxa-uhc/src/port.rs",
        from: "            Side::Host if !self.allowed => Answer::Off,\n",
        to: "",
        check: Check::Host(&["-p", "rp-drv-pxa-uhc", "host_mode_is_off_unless_allowed"]),
    },
    Mutant {
        name: "usb host: taken from a busy PC without asking",
        file: "drivers/pxa-uhc/src/port.rs",
        from: "link == Link::Busy && !confirmed",
        to: "false && link == Link::Busy && !confirmed",
        check: Check::Host(&["-p", "rp-drv-pxa-uhc", "host_mode_is_off_unless_allowed"]),
    },
    Mutant {
        name: "usb host: the transceiver taken while the device controller drives it",
        file: "drivers/pxa-uhc/src/port.rs",
        from: "    udc.write32(UDCCR, cr & UDCCR_WRITABLE & !UDE);",
        to: "    udc.write32(UDCCR, cr & UDCCR_WRITABLE);",
        check: Check::Host(&["-p", "rp-drv-pxa-uhc", "the_connector_changes_hands"]),
    },
    Mutant {
        name: "usb host: a media key's report lets go of the keys held",
        file: "services/hid/src/lib.rs",
        from: "    if !says(page::KEYS) {",
        to: "    if false && !says(page::KEYS) {",
        check: Check::Host(&["-p", "rp-usbhost", "media_keys_in_another_report"]),
    },
    Mutant {
        name: "udc: no retry for a PC silent after the plug-in (the loader waits forever)",
        file: "drivers/pxa-udc/src/unplug.rs",
        from: "        self.wait_ms = (self.wait_ms * 2).min(Self::MAX_MS);
        true",
        to: "        self.wait_ms = (self.wait_ms * 2).min(Self::MAX_MS);
        false",
        check: Check::Emu(crate::emu::boot_loader_silent_pc),
    },
    Mutant {
        name: "today: GPIO24 driven as the touch chip's select while still SSP1's frame (every tap reads 0, as on the X51v)",
        file: "shell/today/src/main.rs",
        from: "        gpio.borrow_mut().set_function(TS_CS, 0);",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_today),
    },
    Mutant {
        name: "today replay: the recorder left on (a card write every replayed sample: C58, C59)",
        file: "shell/today/src/image/recorder.rs",
        from: "    if (!REPLAY || REPLAY_RECORD)",
        to: "    if (true || REPLAY_RECORD)",
        check: Check::Emu(crate::emu::today_replay),
    },
    Mutant {
        name: "today replay: a lift with no line in the recording not replayed (two touches run together)",
        file: "shell/today/build.rs",
        from: "                if pressed {\n                    push(0, 0, 0, 0);\n                }",
        to: "",
        check: Check::Host(&["-p", "rp-today", "replay::"]),
    },
    Mutant {
        name: "today replay: pauses between touches taken as part of a touch",
        file: "shell/today/build.rs",
        from: "const REPLAY_LIFT_MS: u32 = 100;",
        to: "const REPLAY_LIFT_MS: u32 = 400;",
        check: Check::Host(&["-p", "rp-today", "replay::"]),
    },
    Mutant {
        name: "tsc2046: conversions made with the pen up (a sample's work on every idle look)",
        file: "drivers/tsc2046/src/lib.rs",
        from: "        if !self.pen_down() {\n            return None;\n        }\n        let (t, trace) = self.convert_traced();",
        to: "        let (t, trace) = self.convert_traced();",
        check: Check::Host(&["-p", "rp-drv-tsc2046", "convert_traced"]),
    },
    Mutant {
        name: "sdcard: a card echoing the wrong CMD8 check pattern taken as v2",
        file: "drivers/sdcard/src/lib.rs",
        from: "Ok(r) if r[0] & 0xFFF == CMD8_ARG => true,",
        to: "Ok(_r) => true,",
        check: Check::Host(&["-p", "rp-drv-sdcard", "bad_cmd8_echo_is_rejected"]),
    },
    Mutant {
        name: "dma chain: a chunk longer than a descriptor's length field taken",
        file: "hal/pxa27x/src/dmachain.rs",
        from: "            || self.chunk > 0x1FFF
",
        to: "",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "invalid_shapes_are_refused"]),
    },
    Mutant {
        name: "dma chain: a destination step other than the chunk (or 0) taken",
        file: "hal/pxa27x/src/dmachain.rs",
        from: "            || (self.dst_step != 0 && self.dst_step != self.chunk)
",
        to: "",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "invalid_shapes_are_refused"]),
    },
    Mutant {
        name: "dma snapshot: a DDADR that moved during the reads taken as it was (quality audit C17)",
        file: "hal/pxa27x/src/dmachain.rs",
        from: "        if again == ddadr {",
        to: "        if true {",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_descriptor_loaded_between_the_reads_is_read_again",
        ]),
    },
    Mutant {
        name: "dma snapshot: a running channel's DDADR not read again (quality audit C17)",
        file: "hal/pxa27x/src/dmachain.rs",
        from: "        if stopped || tries == SNAPSHOT_TRIES {",
        to: "        if true {",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_descriptor_loaded_between_the_reads_is_read_again",
        ]),
    },
    Mutant {
        name: "clocks: restore leaves a CCCR request armed when no relock is needed (quality audit C42)",
        file: "hal/pxa27x/src/clocks.rs",
        from: "        ask(p);
",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_clocks),
    },
    Mutant {
        name: "crash path: an abort's SPSR not kept for the report (quality audit C44)",
        file: "hal/pxa27x/src/rt.rs",
        from: "    str     r2, [r3]                    @ the undefined entry kept them)
",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "SD card: a read of the last block leaves its OUT_OF_RANGE for the next read (quality audit C46)",
        file: "drivers/sdcard/src/lib.rs",
        from: "        if lba.saturating_add(count) != self.blocks {",
        to: "        if true {",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "a_read_ending_on_the_last_block_leaves_no_error_for_the_next",
        ]),
    },
    Mutant {
        name: "SD card: the status collected after the last block not checked (quality audit C46)",
        file: "drivers/sdcard/src/lib.rs",
        from: "            check(status & !OUT_OF_RANGE)?;",
        to: "            let _ = status;",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "another_error_after_the_last_block_still_fails",
        ]),
    },
    Mutant {
        name: "SD card: one CMD13 straight after a last-block read, too early for the X51v's card (quality audit C46, guard run version 3)",
        file: "drivers/sdcard/src/lib.rs",
        from: "        for poll in 1..=END_POLLS {",
        to: "        for poll in 1..=1 {",
        check: Check::Host(&[
            "-p",
            "rp-drv-sdcard",
            "a_read_ending_on_the_last_block_leaves_no_error_for_the_next",
        ]),
    },
    // The audio ring's end (ADR-0032 A6, dmaring).
    Mutant {
        name: "ring: old STOP cleared before the new one is set (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "        eng.link(k as usize, self.link(k) | STOP);\n        if let Some(j) = self.end {\n            eng.link(j as usize, self.link(j));\n        }",
        to: "        if let Some(j) = self.end {\n            eng.link(j as usize, self.link(j));\n        }\n        eng.link(k as usize, self.link(k) | STOP);",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "every_frame_played_is_the_one_written_for_its_time_or_silence",
        ]),
    },
    Mutant {
        name: "ring: the race not waited for (left to stop short) (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "            Look::Stopping(c) if c == k => return RingEnd::Running,",
        to: "            Look::Stopping(_) => return RingEnd::Running,",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "dmaring"]),
    },
    Mutant {
        name: "ring: an engine stopped just after the new end started again (a lap) (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "        if r == if k + 1 == self.pieces { 0 } else { k + 1 } {",
        to: "        if false {",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "dmaring"]),
    },
    Mutant {
        name: "ring: the ring's end read as past it (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "        if at == self.len {\n            Some(0)\n        } else if at < self.len {",
        to: "        if at < self.len {",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "dmaring"]),
    },
    Mutant {
        name: "ring: an end in the engine's own piece taken (goes round) (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "            Look::Moving(c) if c == k => {",
        to: "            Look::Moving(c) if c == k && false => {",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "dmaring"]),
    },
    Mutant {
        name: "ring: a stop mid-piece taken as a stop at a piece's end (ADR-0032 A6)",
        file: "hal/pxa27x/src/dmaring.rs",
        from: "            if !at.is_multiple_of(self.piece) {\n                return Look::Bad;\n            }\n            return Look::Stopped(at / self.piece);",
        to: "            return Look::Stopped(at / self.piece);",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "dmaring"]),
    },
    // The mixer's end of the ring (ADR-0032 A6 step 2, audit E3/E4).
    Mutant {
        name: "mixer: the end's rule dropped (lead < ring - one piece), the old cap back (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "            .min(self.max_end())\n",
        to: "            .min(self.hw + RING_FRAMES - MARGIN)\n",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_ring_cut_in_larger_pieces_still_keeps_the_end_s_rule",
        ]),
    },
    Mutant {
        name: "mixer: the rest of the end's piece not cleared (audit E4) (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "        self.clear(from, to, dma);\n        self.set_end(dma, from);",
        to: "        let _ = to;\n        self.set_end(dma, from);",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_shortening_rewrite_then_a_stall_plays_no_stale_tail",
        ]),
    },
    Mutant {
        name: "mixer: after a stop the sound carries on past the margin, not where the engine stopped (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "            self.mixed_to = if self.ended {\n                self.piece_end(at)\n            } else {\n                floor\n            };",
        to: "            self.mixed_to = floor;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_stall_longer_than_the_ring_is_silence_never_a_replay",
        ]),
    },
    Mutant {
        name: "mixer: the ring loops until the first wake's end (an engine faster than the mixer laps it) (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "        self.set_end(dma, align_up(self.hw + MARGIN, self.piece));\n",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_ring_started_with_sound_waiting_has_its_end_from_the_start",
        ]),
    },
    Mutant {
        name: "mixer: the end's piece not kept past the engine by the margin (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "            if align_down(self.mixed_to, self.piece) >= now + MARGIN || next > self.max_end() {",
        to: "            if true {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_shortening_rewrite_on_a_slow_cpu_keeps_the_end_ahead_of_the_engine",
        ]),
    },
    // The end moving during a long mix (ADR-0032 A6).
    Mutant {
        name: "mixer: the end moved only after the whole mix (the race waits for a long mix) (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "if self.ended && rem(b, self.piece) == 0 && b > self.piece_end(self.end_frame) {",
        to: "if false && rem(b, self.piece) == 0 && b > self.piece_end(self.end_frame) {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "the_race_on_a_slow_cpu_costs_about_two_pieces_mixing_not_the_whole_mix",
        ]),
    },
    // The end moved mid-mix only to a stopped engine (ADR-0032 A6).
    Mutant {
        name: "mixer: the end moved under a playing engine with every piece mixed (the mixer tied to the engine) (ADR-0032 A6)",
        file: "services/audio/src/mixer.rs",
        from: "let early = !dma.stopped() && self.before_end(dma);",
        to: "let early = !dma.stopped();",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_restart_does_not_tie_the_mixer_to_the_engine",
        ]),
    },
    // C19: the end moved early under a playing engine still before it.
    Mutant {
        name: "mixer: the end never moved under a playing engine (a long mix on a slow CPU outruns the ring) (quality audit C19)",
        file: "services/audio/src/mixer.rs",
        from: "let early = !dma.stopped() && self.before_end(dma);",
        to: "let early = false;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_wake_that_takes_time_to_mix_still_wakes_again_in_time",
        ]),
    },
    // After a stall: the write pattern and the dry count (ADR-0032 A6 run 2).
    Mutant {
        name: "mixer: a refill growing its queue counted as a game's small writes (music taken for interactive after a stall) (ADR-0032 A6 run 2)",
        file: "services/audio/src/mixer.rs",
        from: "        let level = queued <= s.last_queued_ms + ms / 2;\n",
        to: "        let level = true;\n",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "after_a_stall_music_stays_music_and_carries_on_in_one_gap",
        ]),
    },
    Mutant {
        name: "mixer: a dry stretch counted when mixed, not when played (a refilled stretch reported dry) (ADR-0032 A6 run 2)",
        file: "services/audio/src/mixer.rs",
        from: "            if !s.dry_seen && s.starved_at.is_some_and(|at| at < hw) {",
        to: "            if !s.dry_seen && s.starved_at.is_some() {",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "after_a_stall_music_stays_music_and_carries_on_in_one_gap",
        ]),
    },
    Mutant {
        name: "mixer: a stream that really runs dry never counted (ADR-0032 A6 run 2)",
        file: "services/audio/src/mixer.rs",
        from: "                s.dry_seen = true;\n                self.stats.starved += 1;",
        to: "                s.dry_seen = true;",
        check: Check::Host(&[
            "-p",
            "rp-audio",
            "a_stream_that_runs_dry_carries_on_where_it_stopped",
        ]),
    },
    Mutant {
        name: "card log: a line written while the card still programs (C59: the busy card not left alone)",
        file: "hal/x51v/src/cardlog.rs",
        from: "        if !poll(state, io) {\n            break;\n        }",
        to: "        let _ = poll(state, io);",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "lines_logged_while_the_card_programs_go_on_with_the_next_write",
        ]),
    },
    Mutant {
        name: "card log: the loader's waited-for writes left pending (the program waits 6 s for nothing)",
        file: "hal/x51v/src/cardlog.rs",
        from: "            if io.defers() {",
        to: "            if true {",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "a_writer_that_waits_leaves_nothing_for_the_next_to_wait_for",
        ]),
    },
    Mutant {
        name: "card log: a sector that failed to program counted as on the card (C59: no rewind)",
        file: "hal/x51v/src/cardlog.rs",
        from: "        state.synced = k * SECTOR as u32;",
        to: "        let _ = k;",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "a_sector_that_fails_to_program_is_written_again_on_the_other_card",
        ]),
    },
    Mutant {
        name: "card log: a card the program took is written anyway (two drivers on one controller)",
        file: "hal/x51v/src/cardlog.rs",
        from: "state.off & (0x101 << unit) == 0 && !io.free(unit) {",
        to: "state.off & (0x101 << unit) == 0 && false {",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "an_sd_test_moves_the_log_to_the_cf_card_and_the_halves_join",
        ]),
    },
    Mutant {
        name: "card log: after a reset any card in the slot is written (a swapped card's files overwritten)",
        file: "hal/x51v/src/cardlog.rs",
        from: "held > 0 && held <= n && on_card[..held] == stream[..held]",
        to: "true",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "after_a_reset_a_swapped_card_is_never_written",
        ]),
    },
    Mutant {
        name: "card log: a name from the PC with a path in it reaches the card",
        file: "hal/x51v/src/cardlog.rs",
        from: "|| *b == b'-' || *b == b'_')",
        to: "|| *b == b'-' || *b == b'_' || *b == b'/' || *b == b'.')",
        check: Check::Host(&["-p", "rp-hal-x51v", "names_numbers_and_paths"]),
    },
    Mutant {
        name: "card log: the CF card's part left out of the joined log",
        file: "hal/x51v/src/cardlog.rs",
        from: "at(sd, i) | at(cf, i)",
        to: "at(sd, i)",
        check: Check::Host(&[
            "-p",
            "rp-hal-x51v",
            "an_sd_test_moves_the_log_to_the_cf_card_and_the_halves_join",
        ]),
    },
    Mutant {
        name: "card log: programs' lines never reach the card (the run log's hook gone)",
        file: "hal/x51v/src/devices.rs",
        from: "        crate::cardsink::after_write(data);\n",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_cardlog),
    },
    Mutant {
        name: "backtrace: a frame record equal to the one before let through (a loop)",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "if below.is_some_and(|b| fp <= b) {",
        to: "if below.is_some_and(|b| fp < b) {",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_chain_corrupt_mid_way_keeps_what_came_before",
        ]),
    },
    Mutant {
        name: "backtrace: a misaligned frame pointer read",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "        if !fp.is_multiple_of(4) {\n            break End::Broken(Broken::NotAligned, fp);\n        }\n",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_chain_corrupt_mid_way_keeps_what_came_before",
        ]),
    },
    Mutant {
        name: "backtrace: a record half outside RAM read",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "ram.end.saturating_sub(8) < fp",
        to: "ram.end.saturating_sub(4) < fp",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_record_at_the_edge_of_ram_is_read_whole_or_not_at_all",
        ]),
    },
    Mutant {
        name: "backtrace: a record below RAM read",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "if fp < ram.start || ram.end",
        to: "if ram.end",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_record_at_the_edge_of_ram_is_read_whole_or_not_at_all",
        ]),
    },
    Mutant {
        name: "backtrace: return addresses listed instead of the calls",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "chain.calls[chain.len] = ret.wrapping_sub(4);",
        to: "chain.calls[chain.len] = ret;",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_valid_chain_lists_every_call_to_the_start",
        ]),
    },
    Mutant {
        name: "backtrace: a chain longer than the limit not called cut",
        file: "hal/pxa27x/src/backtrace.rs",
        from: "        End::Cut => w.write_str(\" cut\"),",
        to: "        End::Cut => w.write_str(\" start\"),",
        check: Check::Host(&["-p", "rp-hal-pxa27x", "a_long_chain_is_cut_at_the_limit"]),
    },
    Mutant {
        name: "lz4: a kept table's candidate taken without checking it lies before the position",
        file: "lib/lz4/src/lib.rs",
        from: "if cand < i && i - cand <= 0xFFFF && read32(src, cand) == v {",
        to: "if i.wrapping_sub(cand) <= 0xFFFF && read32(src, cand) == v {",
        check: Check::Host(&[
            "-p",
            "rp-lz4",
            "a_kept_table_gives_valid_blocks_whatever_it_holds",
        ]),
    },
    Mutant {
        name: "lz4: the hash back on the 32-bit multiplier (the XScale's long multiply)",
        file: "lib/lz4/src/lib.rs",
        from: "    None => 0x04F1_BBCD,",
        to: "    None => 0x9E37_79B1,",
        check: Check::Host(&[
            "-p",
            "rp-lz4",
            "the_hash_multiplier_takes_the_short_multiply",
        ]),
    },
    Mutant {
        name: "R847: a faulted unit gives back what it held before it began too",
        file: "kernel/sched/src/lib.rs",
        from: "let mut since = self.holds() & !before;",
        to: "let mut since = self.holds();",
        check: Check::Host(&[
            "-p",
            "rp-kernel-sched",
            "a_faulted_unit_gives_back_what_it_took_and_no_more",
        ]),
    },
    Mutant {
        name: "R847: a hold left by a faulted call still counts as held",
        file: "hal/pxa27x/src/held.rs",
        from: "mark == OUTSIDE || self.calls[(mark >> 1 & 0xF) as usize] == mark",
        to: "mark != 0",
        check: Check::Host(&[
            "-p",
            "rp-hal-pxa27x",
            "a_hold_is_nobody_s_once_its_call_ends",
        ]),
    },
    Mutant {
        name: "lz4: the compress loop inlined back into its caller's 8 KiB frame",
        file: "lib/lz4/src/lib.rs",
        from: "#[inline(never)]
fn compress_k<const K: u32>(",
        to: "fn compress_k<const K: u32>(",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "C61: the FIQ entry keeps no SPSR (run-limit reports say spsr 0)",
        file: "hal/pxa27x/src/rt.rs",
        from: "    mrs     r9, spsr
    ldr     r8, =rp_fault_spsr
    str     r9, [r8]
",
        to: "",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "C61: the SWI entry keeps no SPSR",
        file: "hal/pxa27x/src/rt.rs",
        from: "    str     r0, [r1]
    mov     r0, #2
",
        to: "    mov     r0, #2
",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "backtrace: _start leaves r11 as found (the chain runs on into the loader's)",
        file: "hal/pxa27x/src/rt.rs",
        from: "        \"    mov     r11, #0\"",
        to: "        \"\"",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "backtrace: the FIQ entry keeps no r11 (a run limit's chain lost)",
        file: "hal/pxa27x/src/rt.rs",
        from: "        \"    ldr     r8, =rp_fault_fp\\n    stmia   r8, {{r11}}^\\n    nop\"",
        to: "        \"\"",
        check: Check::Emu(crate::emu::boot_loader_crash),
    },
    Mutant {
        name: "GC2 rule 5: a clean start leaves the core and the shadow as they were",
        file: "drivers/mbx3d-render/src/lib.rs",
        from: "    pub fn start_clean(&mut self) {
        self.ready = false;
    }",
        to: "    pub fn start_clean(&mut self) {}",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "--features",
            "model",
            "a_clean_start_resets_the_core_and_writes_every_register_again",
        ]),
    },
    Mutant {
        name: "GC2 rule 7: any big drop called wrapped, not only from a channel's top",
        file: "boot/gpubench/src/gc2.rs",
        from: "            d if w >= max - 1 && -d > max / 2 => wrapped = true,",
        to: "            d if -d > max / 2 => wrapped = true,",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "a_wrong_pixel_is_described_channel_by_channel",
        ]),
    },
    Mutant {
        name: "GC2 rule 7: one channel up and another down called +1",
        file: "boot/gpubench/src/gc2.rs",
        from: "    } else if other || (up && down) {",
        to: "    } else if other {",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "a_wrong_pixel_is_described_channel_by_channel",
        ]),
    },
    Mutant {
        name: "GC2 rule 7: a 16-bit word's second pixel never looked at",
        file: "boot/gpubench/src/gc2.rs",
        from: "        let per = if f.bytes() == 4 { 1 } else { 2 };",
        to: "        let per = 1;",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "a_tally_places_and_counts_every_wrong_pixel",
        ]),
    },
    Mutant {
        name: "GC2 rule 7: a wrong pixel placed by its column, not its row",
        file: "boot/gpubench/src/gc2.rs",
        from: "            self.bands |= 1 << (u32::from(y) / BAND_ROWS);",
        to: "            self.bands |= 1 << (u32::from(x) / BAND_ROWS);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "a_tally_places_and_counts_every_wrong_pixel",
        ]),
    },
    Mutant {
        name: "GC2 rule 1: the device's hash not the one the model table was made with",
        file: "boot/gpubench/src/gc2.rs",
        from: "    (h ^ w).wrapping_mul(0x0100_0193)",
        to: "    (h ^ w).wrapping_mul(0x0100_0197)",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_model_table_is_what_the_model_renders",
        ]),
    },
    Mutant {
        name: "GC2 idea (c): the RGB565 cap left at white",
        file: "boot/gpubench/src/gc2.rs",
        from: "const CORNERS_565_CAPPED: [u32; 4] = [BLACK, 0xFFF7_FBF7, BLUE, 0xFFF7_E000];",
        to: "const CORNERS_565_CAPPED: [u32; 4] = [BLACK, 0xFFFF_FBF7, BLUE, 0xFFF7_E000];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_capped_scenes_keep_every_channel_below_its_top",
        ]),
    },
    Mutant {
        name: "GC2D (d): the plane's fourth corner not the others' sum less the first",
        file: "boot/gpubench/src/gc2.rs",
        from: "const PLANE: [u32; 4] = [0xFF00_0000, 0xFFF0_0000, 0xFF00_E0F0, 0xFFF0_E0F0];",
        to: "const PLANE: [u32; 4] = [0xFF00_0000, 0xFFF0_0000, 0xFF00_E0F0, 0xFFF0_E0E0];",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_plane_is_one_plane_and_its_texture_holds_its_corners",
        ]),
    },
    Mutant {
        name: "GC2D (d): the plane's texture drawn nearest, not bilinear",
        file: "boot/gpubench/src/gc2.rs",
        from: "        linear: true,
        ..texture(0, format::ARGB8888, address::CLAMP)",
        to: "        linear: false,
        ..texture(0, format::ARGB8888, address::CLAMP)",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_plane_is_one_plane_and_its_texture_holds_its_corners",
        ]),
    },
    Mutant {
        name: "GC2D (d): the coordinates run past texel 1's centre",
        file: "boot/gpubench/src/gc2.rs",
        from: "            let (a, b) = (UV_ONE / 16, 3 * UV_ONE / 16);",
        to: "            let (a, b) = (UV_ONE / 16, 5 * UV_ONE / 16);",
        check: Check::Host(&[
            "-p",
            "rp-gpubench",
            "the_model_table_is_what_the_model_renders",
        ]),
    },
    Mutant {
        name: "the video scaler: driven past 2:1 down (gate P9)",
        file: "drivers/mbx-display/src/layers.rs",
        from: "src <= out * MAX_DOWN && out <= src * MAX_UP,",
        to: "src <= out * 4 && out <= src * MAX_UP,",
        check: Check::Host(&["-p", "rp-drv-mbx-display", "scale_edges"]),
    },
    Mutant {
        name: "the video scaler: a scaled direction left bypassed (gate P9)",
        file: "drivers/mbx-display/src/layers.rs",
        from: "        if ow == w {
            spoctrl |= SPOCTRL_H_BYPASS;",
        to: "        if ow != 0 {
            spoctrl |= SPOCTRL_H_BYPASS;",
        check: Check::Host(&["-p", "rp-drv-mbx-display", "scaled_registers_follow_mbxfb"]),
    },
    Mutant {
        name: "the refresh ladder walks from a PLL it can't put back (gate P17)",
        file: "boot/refresh/src/lib.rs",
        from: "    found == WM_DISPPLL || found == FAST_DISPPLL",
        to: "    found != 0",
        check: Check::Host(&[
            "-p",
            "rp-refresh",
            "the_ladder_starts_only_from_a_value_it_can_put_back",
        ]),
    },
    Mutant {
        name: "the refresh ladder past the panel's rated pixel clock (gate P17)",
        file: "boot/refresh/src/lib.rs",
        from: "pll(31, 4, 2), pll(32, 4, 2)];",
        to: "pll(31, 4, 2), pll(33, 4, 2)];",
        check: Check::Host(&[
            "-p",
            "rp-refresh",
            "the_ladder_stays_in_the_panels_range_and_the_plls",
        ]),
    },
    Mutant {
        name: "a 2D copy down over itself left top-down: the row overlap ignored (C72)",
        file: "drivers/blit2d/src/lib.rs",
        from: "        && y0 < sy.saturating_add(y1.saturating_sub(y0))
}",
        to: "
}",
        check: Check::Host(&[
            "-p",
            "rp-drv-blit2d",
            "a_copy_down_over_itself_goes_bottom_up_and_no_other",
        ]),
    },
    Mutant {
        name: "a 2D copy down over itself left top-down: another stride taken as the same surface (C72)",
        file: "drivers/blit2d/src/lib.rs",
        from: "        && dst_stride == src_stride
",
        to: "",
        check: Check::Host(&[
            "-p",
            "rp-drv-blit2d",
            "a_copy_down_over_itself_goes_bottom_up_and_no_other",
        ]),
    },
    Mutant {
        name: "the 3D price: a textured quad back to run 2's 1 us at 1:1 (C20)",
        file: "drivers/mbx3d-render/src/lib.rs",
        from: "        Some(r) if r < 24 => 21,",
        to: "        Some(r) if r < 24 => 4,",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "--features",
            "model",
            "the_prediction_fits_the_gates_limits_run",
        ]),
    },
    Mutant {
        name: "the 3D price: texels a pixel read across one axis only (C20)",
        file: "drivers/mbx3d-render/src/lib.rs",
        from: "    u32::try_from(a.max(b)).ok()",
        to: "    u32::try_from(a).ok()",
        check: Check::Host(&[
            "-p",
            "rp-mbx3d-render",
            "--features",
            "model",
            "texels_a_pixel_follow_the_quads_size_and_its_textures_span",
        ]),
    },
];
/// Puts a file back when dropped.
struct Restore {
    path: PathBuf,
    original: String,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if let Err(e) = std::fs::write(&self.path, &self.original) {
            eprintln!(
                "    !! could not restore {}: {e}; run `git checkout -- {}`",
                self.path.display(),
                self.path.display()
            );
        }
    }
}

fn unchanged_in_git(root: &Path, file: &str) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(["status", "--porcelain", "--", file])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.stdout.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{file} has uncommitted changes: commit or stash them first"
        ))
    }
}

/// Runs `cargo test <args>`: whether it passed, and how many tests ran.
fn host_tests(root: &Path, args: &[&str]) -> Result<(bool, u32), String> {
    let out = Command::new("cargo")
        .current_dir(root)
        .arg("test")
        .args(args)
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    outcome(out.status.success(), &stdout, &stderr)
}

/// Whether the tests passed, and how many ran; an error if the code didn't
/// build (a mutant that doesn't compile kills nothing: its text needs
/// fixing, found 2026-10-19 when one had gone stale that way). One
/// exception (R192): a build stopped only by compile-time guards (`const {
/// assert!(..) }`, rustc's E0080) is the guard killing the mutant, as a
/// failed test would: counted as one test that failed.
fn outcome(success: bool, stdout: &str, stderr: &str) -> Result<(bool, u32), String> {
    let codes: Vec<&str> = stderr
        .match_indices("error[E")
        .map(|(at, _)| stderr[at + 6..].split(']').next().unwrap_or(""))
        .collect();
    if !codes.is_empty() && codes.iter().all(|c| *c == "E0080") {
        return Ok((false, 1));
    }
    if stderr.contains("could not compile") || !codes.is_empty() {
        return Err("the code doesn't build".into());
    }
    let ran = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("test result: "))
        .filter_map(|l| l.split(". ").nth(1)?.split(' ').next()?.parse::<u32>().ok())
        .sum();
    Ok((success, ran))
}

#[test]
fn a_mutant_that_does_not_build_is_not_a_kill() {
    let failed = "test result: FAILED. 3 passed; 1 failed; 0 ignored";
    assert_eq!(outcome(false, failed, ""), Ok((false, 3)));
    assert!(
        outcome(
            false,
            "",
            "error[E0308]: mismatched types
error: could not compile `x`"
        )
        .is_err()
    );
    assert_eq!(
        outcome(true, "test result: ok. 2 passed; 0 failed", ""),
        Ok((true, 2))
    );
    // R192: a compile-time guard (`const { assert!(..) }`) that fires is a
    // kill; mixed with any other error, the mutant still doesn't build.
    let guard = "error[E0080]: evaluation panicked: assertion failed: QUIET_US >= 2 * 19_940
error: could not compile `x`";
    assert_eq!(outcome(false, "", guard), Ok((false, 1)));
    let mixed = "error[E0080]: evaluation panicked
error[E0308]: mismatched types
error: could not compile `x`";
    assert!(outcome(false, "", mixed).is_err());
    assert!(outcome(false, "", "error: could not compile `x`").is_err());
}

/// Runs every host mutant, and the emulator ones with `emu`.
pub fn run(root: &Path, emu: bool) -> Result<(), String> {
    let mut survived = Vec::new();
    let mut ran = 0;
    // `RETROPANE_MUTANT=<text>`: only the mutants whose name holds it (a
    // change's own mutants, without the whole list's hour).
    let only = std::env::var("RETROPANE_MUTANT").ok();
    for m in MUTANTS {
        if only.as_deref().is_some_and(|t| !m.name.contains(t)) {
            continue;
        }
        if matches!(m.check, Check::Emu(_)) && !emu {
            eprintln!("    skipped (needs --emu): {}", m.name);
            continue;
        }
        unchanged_in_git(root, m.file)?;
        let path = root.join(m.file);
        // The check must pass on the real code and actually run tests, or a
        // "kill" means nothing (a filter matching no test name, a suite
        // already failing).
        if let Check::Host(args) = m.check {
            match host_tests(root, args)? {
                (true, n) if n > 0 => {}
                (true, _) => return Err(format!("`{}`: its check runs no tests", m.name)),
                (false, _) => {
                    return Err(format!("`{}`: its check fails without the mutant", m.name));
                }
            }
        }
        let original = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", m.file))?;
        if original.matches(m.from).count() != 1 {
            return Err(format!(
                "stale mutant `{}`: its text isn't in {} exactly once",
                m.name, m.file
            ));
        }
        let guard = Restore {
            path: path.clone(),
            original: original.clone(),
        };
        std::fs::write(&path, original.replacen(m.from, m.to, 1))
            .map_err(|e| format!("{}: {e}", m.file))?;
        let killed = match m.check {
            Check::Host(args) => {
                !host_tests(root, args)
                    .map_err(|e| format!("mutant `{}`: {e} (fix its text)", m.name))?
                    .0
            }
            Check::Emu(f) => crate::cross().is_err() || f(root).is_err(),
        };
        drop(guard);
        if matches!(m.check, Check::Emu(_)) {
            // Never leave images built from a mutant in `target/`, where
            // `cargo xtask load` could find them: rebuild from the real code.
            crate::cross().map_err(|e| format!("rebuilding after `{}`: {e}", m.name))?;
        }
        ran += 1;
        if killed {
            eprintln!("    killed: {}", m.name);
        } else {
            eprintln!("    SURVIVED: {}", m.name);
            survived.push(m.name);
        }
    }
    if survived.is_empty() {
        eprintln!("    all {ran} mutants killed");
        Ok(())
    } else {
        Err(format!(
            "{} mutant(s) survived: {}",
            survived.len(),
            survived.join("; ")
        ))
    }
}

#[test]
fn every_mutant_still_matches_the_code_once() {
    // A refactor that moves the text makes the mutant stale: caught here, in
    // ordinary `cargo test`, not only when someone runs the mutants.
    // Every stale one named at once (2026-10-25: a push found three, one
    // run each).
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let stale: Vec<String> = MUTANTS
        .iter()
        .filter_map(|m| {
            let text = std::fs::read_to_string(root.join(m.file)).unwrap();
            match text.matches(m.from).count() {
                1 => None,
                n => Some(format!("{} ({n} matches in {})", m.name, m.file)),
            }
        })
        .collect();
    assert!(stale.is_empty(), "stale mutants: {}", stale.join("; "));
    for m in MUTANTS {
        assert_ne!(m.from, m.to, "{}", m.name);
    }
}
