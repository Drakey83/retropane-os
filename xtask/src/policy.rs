//! Architecture policy checks (DESIGN.md §3.1), as pure functions so they can
//! be unit-tested without running cargo.

/// Architectural layer of a crate. A crate may depend only on crates in the
/// same or a lower layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// `hal/*`: the only layer allowed to touch hardware.
    Hal = 0,
    /// `kernel/`, `drivers/*`, `boot/*`.
    Core = 1,
    /// `services/*`, `gwes/`.
    System = 2,
    /// `personality/*`: the CE compatibility layer.
    Personality = 3,
    /// `shell/`, `apps/*`.
    Apps = 4,
}

/// Where a crate lives in the architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Part of the OS, in a layer.
    Os(Layer),
    /// Host-side programs (`xtask`, `tools/*`, `pc/*`): never a dependency
    /// of OS crates.
    Host,
}

/// Classifies a crate by its directory relative to the workspace root, using
/// `/` separators (e.g. `hal/api`, `drivers/touch`).
#[must_use]
pub fn placement(rel_dir: &str) -> Option<Placement> {
    let top = rel_dir.split('/').next()?;
    Some(match top {
        "hal" => Placement::Os(Layer::Hal),
        // `lib`: the shared libraries (decoders, inflate, lz4, crypto; R787)
        "kernel" | "lib" | "drivers" | "boot" => Placement::Os(Layer::Core),
        "services" | "gwes" => Placement::Os(Layer::System),
        "personality" => Placement::Os(Layer::Personality),
        // `ports`: the port layer and the C programs over it (games).
        // `images`: device images built on the services (their bring-up
        // steps, S1-S5): they may use any layer and nothing uses them (R787)
        "shell" | "apps" | "ports" | "images" => Placement::Os(Layer::Apps),
        // `pc`: the PC companions users run (LegacySync, ADR-0028).
        "xtask" | "tools" | "pc" => Placement::Host,
        _ => return None,
    })
}

/// Kind of dependency edge, as reported by `cargo metadata`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepKind {
    /// `[dependencies]`.
    Normal,
    /// `[build-dependencies]`.
    Build,
    /// `[dev-dependencies]`: tests only, exempt from layering.
    Dev,
}

/// The crate that may only ever be a dev-dependency.
pub const MOCK_CRATE: &str = "rp-hal-mock";

/// Checks one dependency edge. Returns a human-readable violation, if any.
#[must_use]
pub fn check_edge(from: (&str, Placement), to: (&str, Placement), kind: DepKind) -> Option<String> {
    let (from_name, from_place) = from;
    let (to_name, to_place) = to;
    if kind == DepKind::Dev {
        return None;
    }
    match (from_place, to_place) {
        (Placement::Host, _) => None,
        (Placement::Os(_), Placement::Host) => {
            Some(format!("{from_name} depends on host-only crate {to_name}"))
        }
        (Placement::Os(_), Placement::Os(_)) if to_name == MOCK_CRATE => Some(format!(
            "{from_name} uses {MOCK_CRATE} outside [dev-dependencies]"
        )),
        (Placement::Os(a), Placement::Os(b)) if b > a => Some(format!(
            "{from_name} ({a:?}) depends upward on {to_name} ({b:?})"
        )),
        _ => None,
    }
}

/// Checks a crate root's `unsafe` policy: outside the HAL, crates must
/// `#![forbid(unsafe_code)]`.
#[must_use]
pub fn check_unsafe_policy(name: &str, place: Placement, lib_source: &str) -> Option<String> {
    match place {
        Placement::Os(Layer::Hal) | Placement::Host => None,
        Placement::Os(_) if lib_source.contains("#![forbid(unsafe_code)]") => None,
        Placement::Os(_) => Some(format!(
            "{name} is outside the HAL but lacks #![forbid(unsafe_code)]"
        )),
    }
}

/// Checks one tracked file for merge-conflict markers left in by a bad
/// resolution (2026-10-17: a doc was committed with them mid-merge). A
/// line starting with seven `<` or seven `>` and a space is a marker.
#[must_use]
pub fn check_conflict_markers(path: &str, text: &str) -> Option<String> {
    let line = text
        .lines()
        .position(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> "))?;
    Some(format!(
        "{path}:{}: a merge-conflict marker was committed",
        line + 1
    ))
}

/// Where a crash path may be written (quality audit C38): `rp-image`, which
/// every image's crashes go through; the loader, which receives them; and
/// the HAL, which defines the hooks (and user programs' own, `hal/user`);
/// and `ports/xash/pc/`, never an image: the X51v's own `sin` and `cos`
/// built for the PC as a static library inside the PC game's Windows DLLs
/// (K13: the PC's tapes replay exactly on the X51v), where `no_std` needs
/// a panic handler of its own and rp-image's crash path doesn't exist.
pub const CRASH_PATH_HOMES: &[&str] = &["boot/image/", "boot/loader/", "hal/", "ports/xash/pc/"];

/// What only those homes may write: a hand-rolled fault handler, panic
/// handler or fault-handler install, the crash flag's return, or the
/// runtime's bare entry (which starts an image without the crash path).
pub const CRASH_PATH_MARKS: &[&str] = &[
    "fn on_fault(",
    "#[panic_handler]",
    "set_fault_handler(",
    "crash_return(",
    "rp_hal_pxa27x::entry!(",
];

/// Checks one Rust source for a crash path of its own (quality audit C38:
/// 36 hand-rolled copies, 8 of which reported a crash as a hang or a clean
/// finish). Comments are skipped; xtask (which names the marks) and the
/// homes are allowed.
#[must_use]
pub fn check_crash_path(path: &str, text: &str) -> Vec<String> {
    if !path.ends_with(".rs")
        || path.starts_with("xtask/")
        || CRASH_PATH_HOMES.iter().any(|h| path.starts_with(h))
    {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        if let Some(m) = CRASH_PATH_MARKS.iter().find(|m| line.contains(*m)) {
            found.push(format!(
                "{path}:{}: `{m}`: images crash through rp-image (rp_image::entry!, crash, fail, on_crash), never a path of their own (quality audit C38)",
                i + 1
            ));
        } else if line.contains("take_mbx") && !line.contains("rp_image::take_mbx") {
            found.push(format!(
                "{path}:{}: `take_mbx`: images take the display through rp_image::take_mbx, which turns the crash box on (quality audit C38)",
                i + 1
            ));
        }
    }
    found
}

/// Where the 2D commands' unchecked builders may be called: the driver
/// itself and the image that measures the engine's own response to
/// rectangles the checked ones refuse (quality audit C47).
pub const UNCHECKED_2D_HOMES: &[&str] = &["drivers/blit2d/", "boot/mbx/"];

/// Calls of `blit_unchecked` / `copy_unchecked` outside
/// [`UNCHECKED_2D_HOMES`]: drawing goes through the checked commands.
#[must_use]
pub fn check_unchecked_2d(path: &str, text: &str) -> Vec<String> {
    if !path.ends_with(".rs")
        || path.starts_with("xtask/")
        || UNCHECKED_2D_HOMES.iter().any(|h| path.starts_with(h))
    {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
        .filter(|(_, l)| l.contains("blit_unchecked") || l.contains("copy_unchecked"))
        .map(|(i, _)| {
            format!(
                "{path}:{}: an unchecked 2D command: draw through fill/blit/copy, which refuse rectangles the engine can't draw (quality audit C47); the unchecked ones are for rp-mbx's measurements",
                i + 1
            )
        })
        .collect()
}

/// The one file that writes `MBXCLK` (quality audit C43): the MBX clocks
/// go off only through `clock::stop`, whose guard holds the register bus
/// (one MBX register read with them off hung the X51v's bus, run FS).
pub const MBXCLK_HOME: &str = "drivers/mbx-display/src/clock.rs";

/// `MBXCLK` written outside [`MBXCLK_HOME`]: everything else goes through
/// `clock::stop` (off, guarded) or `clock::restore` (a kept value, never
/// off).
#[must_use]
pub fn check_mbxclk_writes(path: &str, text: &str) -> Vec<String> {
    if !path.ends_with(".rs") || path.starts_with("xtask/") || path == MBXCLK_HOME {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
        .filter(|(_, l)| l.contains("write32(") && l.contains("MBXCLK"))
        .map(|(i, _)| {
            format!(
                "{path}:{}: MBXCLK written directly: use rp_drv_mbx_display::clock::stop (the clocks off, guarded) or clock::restore (a kept value) (quality audit C43: an MBX register touched with the clocks off hangs the bus)",
                i + 1
            )
        })
        .collect()
}

/// The files a program may name glass art in: the kit's panel, the `Ctx`
/// look that carries the setting's art (R509), and the sheet an app's
/// drawing goes to the shell on (O5), which takes the look's art alone: its
/// own test `what_isn_t_the_shell_s_is_refused` holds it to that.
const GLASS_HOMES: [&str; 3] = [
    "apps/api/src/kit.rs",
    "apps/api/src/lib.rs",
    "apps/api/src/sheet.rs",
];

/// A program (an app, a desktop, every one written later) drawing glass
/// that isn't the setting's: a `Cmd::Panel` or a `PanelArt` of its own
/// outside the kit. Every program's glass is `kit::panel` with
/// `cx.look`'s art, which the shell fills from the glass setting in both
/// looks and both desktops (`Shell::program_look`), so the setting reaches
/// every app, now and later (the owner, run os-0007, 2026-12-05: "make sure
/// that glass setting work on all app ... even the ones that ... havent
/// even been made yet, universally").
pub fn check_program_glass(path: &str, text: &str) -> Vec<String> {
    // Tests build a `Ctx` with art of their own (no setting to follow).
    let test = path.ends_with("tests.rs") || path.contains("/tests/");
    if !path.starts_with("apps/") || !path.ends_with(".rs") || test || GLASS_HOMES.contains(&path) {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
        .filter(|(_, l)| l.contains("Cmd::Panel") || l.contains("PanelArt"))
        .map(|(i, _)| {
            format!(
                "{path}:{}: a program's own glass: draw panels with rp_app::kit::panel (cx.look's art follows the glass setting in every look, R509)",
                i + 1
            )
        })
        .collect()
}

/// A `#[path]` inside an inline module (indented, as rustfmt lays it out)
/// that climbs with `..`: the module's folder (`src/<module>/`) needn't
/// exist, and Windows resolves `<module>/..` while Linux can't. GitHub's
/// CI failed on six of these from 2026-10-24 to 2026-11-10 while the
/// Windows checks passed; name the module's folder instead
/// (`#[path = "."]` on the inline module).
pub fn check_climbing_paths(path: &str, text: &str) -> Vec<String> {
    // xtask's own tests name the pattern.
    if !path.ends_with(".rs") || path.starts_with("xtask/") {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with([' ', '\t']))
        .filter(|(_, l)| {
            let t = l.trim_start();
            t.starts_with("#[path") && t.contains("\"..") 
        })
        .map(|(i, _)| {
            format!(
                "{path}:{}: a #[path] inside an inline module climbs with `..` through a folder that may not exist (Linux fails where Windows passes; GitHub CI 2026-10-24 to 2026-11-10): put #[path = \".\"] on the inline module and name the file",
                i + 1
            )
        })
        .collect()
}

/// The marker of a value copied from Windows Mobile, Dell or another
/// original (docs/quality-audit.md D1): `// inherited: <audit item>,
/// <source>`.
pub const INHERITED: &str = "// inherited:";

/// One tagged copied value: its file, line and audit item.
#[derive(Debug, PartialEq, Eq)]
pub struct Inherited {
    /// The file.
    pub path: String,
    /// Its line, from 1.
    pub line: usize,
    /// The audit item it belongs to (before the comma).
    pub item: String,
}

/// Sheets written before the run-report rule (the owner's list of
/// 2026-11-06, item 2): their run claims may cite `local/` logs alone.
/// Every other sheet that names a `local/` run log must also point at a
/// committed report in `docs/reports/runs/`.
pub const RUN_REPORT_EXEMPT: &[&str] = &[
    "c2-cpu-overclock-test1.md",
    "night-2026-11-01-optimizations.md",
    "r110-2d-into-the-shown-screen.md",
    "r110-service-device-run.md",
    "r113-flip-timing.md",
    "r115-flip-without-waiting.md",
    "r115-no-flip-2d.md",
    "r116-use-the-on-die-memory.md",
    "r117-divide1-sdram-render.md",
    "r118-flat-frame-sdram.md",
    "r120-speed-switch.md",
    "r132-dock-internet.md",
    "r134-reveal-tears.md",
    "r176-panel-cost.md",
    "r184-radar-map-looks.md",
    "r20-proof-run.md",
    "r20-screen1-address.md",
    "r20-startup-copy-timing.md",
    "r23-on-die-target.md",
    "r23-safe-region-edge.md",
    "today-image-room.md",
    "weather-drag-speed.md",
    "weather-frame-speed.md",
    "weather-gpu-movement.md",
];

/// A sheet (`docs/research/sheets/*.md`) that names a device-run log in
/// `local/` without pointing at a committed report (`reports/runs/`): a
/// claim no reviewer can check from the repository.
#[must_use]
pub fn check_run_reports(path: &str, text: &str) -> Option<String> {
    let name = path.strip_prefix("docs/research/sheets/")?;
    if !name.ends_with(".md") || RUN_REPORT_EXEMPT.contains(&name) {
        return None;
    }
    let cites_local = text.match_indices("local/").any(|(i, _)| {
        let rest = &text[i..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '`' || c == ')')
            .unwrap_or(rest.len());
        rest[..end].ends_with(".txt")
    });
    (cites_local && !text.contains("reports/runs/")).then(|| {
        format!(
            "{path}: names a device-run log in local/ but no committed report: add one to docs/reports/runs/ and link it (docs/reports/runs/README.md)"
        )
    })
}

/// The `inherited:` tags in `text`, and a violation for each malformed one
/// (an empty audit item or no source after the comma).
#[must_use]
pub fn inherited_tags(path: &str, text: &str) -> (Vec<Inherited>, Vec<String>) {
    let mut tags = Vec::new();
    let mut bad = Vec::new();
    for (k, l) in text.lines().enumerate() {
        let Some(at) = l.find(INHERITED) else {
            continue;
        };
        let rest = l[at + INHERITED.len()..].trim();
        match rest.split_once(',') {
            Some((item, source)) if !item.trim().is_empty() && !source.trim().is_empty() => {
                tags.push(Inherited {
                    path: path.into(),
                    line: k + 1,
                    item: item.trim().into(),
                });
            }
            _ => bad.push(format!(
                "{path}:{}: an `inherited:` tag needs `<audit item>, <source>`",
                k + 1
            )),
        }
    }
    (tags, bad)
}

/// The checklist of copied values (`docs/research/inherited-values.md`).
pub const INHERITED_LIST: &str = "docs/research/inherited-values.md";

/// The checklist's group A rows (copied, never measured: `| A<n> | ...`)
/// held against the code's tags (R9): each row has a tag naming it
/// (`iv-A<n>` in the tag's item), unless its status says `no value in
/// code`; each `iv-` tag names a row that is there. The list and the code
/// can't drift apart.
#[must_use]
pub fn check_inherited_rows(list: &str, tags: &[Inherited]) -> Vec<String> {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for l in list.lines() {
        let mut cells = l.split('|').map(str::trim);
        let (Some(""), Some(id)) = (cells.next(), cells.next()) else {
            continue;
        };
        if !(id.len() > 1 && id.starts_with('A') && id[1..].bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let tag = format!("iv-{id}");
        let needs_code = !l.contains("no value in code");
        if needs_code
            && !tags
                .iter()
                .any(|t| t.item.split_whitespace().any(|w| w == tag))
        {
            bad.push(format!(
                "{INHERITED_LIST}: row {id} has no `// inherited: {tag}, <source>` tag in the code"
            ));
        }
        rows.push(tag);
    }
    for t in tags {
        for w in t.item.split_whitespace().filter(|w| w.starts_with("iv-")) {
            if !rows.iter().any(|r| r == w) {
                bad.push(format!(
                    "{}:{}: `{w}` names no row of {INHERITED_LIST}",
                    t.path, t.line
                ));
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sheet_citing_a_local_run_log_needs_a_committed_report() {
        let p = "docs/research/sheets/r999-new.md";
        let bad = "Run 1 (`local/rp-today-run-x.txt`): 0 wrong.";
        assert!(check_run_reports(p, bad).is_some());
        let good = "Run 1 (`local/rp-today-run-x.txt`, report docs/reports/runs/x.md): 0 wrong.";
        assert_eq!(check_run_reports(p, good), None);
        // No run log named: nothing to point at.
        assert_eq!(check_run_reports(p, "the local/maps cache"), None);
        // Sheets written before the rule, and files elsewhere, are left alone.
        assert_eq!(
            check_run_reports("docs/research/sheets/r120-speed-switch.md", bad),
            None
        );
        assert_eq!(check_run_reports("docs/hw/2700g.md", bad), None);
    }

    #[test]
    fn unchecked_2d_commands_only_in_their_homes() {
        let bad = "let (w, n) = cmd::copy_unchecked(f, d, s, o, r, 0);";
        assert_eq!(
            check_unchecked_2d("drivers/mbx-render/src/lib.rs", bad).len(),
            1
        );
        assert_eq!(
            check_unchecked_2d("boot/gpubench/src/main.rs", "cmd::blit_unchecked(").len(),
            1
        );
        assert!(check_unchecked_2d("boot/mbx/src/main.rs", bad).is_empty());
        assert!(check_unchecked_2d("drivers/blit2d/src/lib.rs", bad).is_empty());
        assert!(
            check_unchecked_2d(
                "boot/gpubench/src/main.rs",
                "// copy_unchecked is for rp-mbx"
            )
            .is_empty()
        );
    }

    #[test]
    fn inherited_tags_are_counted_and_malformed_ones_refused() {
        let src = format!(
            "const A: u32 = 1;
{INHERITED} imitation-audit Audio, Dell wavedev.dll (1 ms)
const B: u32 = 2;
    {INHERITED} imitation-audit Clocks,
{INHERITED}  , no item
"
        );
        let (tags, bad) = inherited_tags("a.rs", &src);
        assert_eq!(
            tags,
            [Inherited {
                path: "a.rs".into(),
                line: 2,
                item: "imitation-audit Audio".into(),
            }]
        );
        assert_eq!(bad.len(), 2);
        assert!(bad[0].starts_with("a.rs:4:"));
        assert!(bad[1].starts_with("a.rs:5:"));
    }

    #[test]
    fn every_checklist_row_has_a_tag_and_every_tag_a_row() {
        let list = "| # | Value |\n|---|---|\n| A1 | MSC0 | no value in code |\n| A2 | CS3 | open |\n| A3 | MSC2 | open |\n";
        let tag = |line, item: &str| Inherited {
            path: "a.rs".into(),
            line,
            item: item.into(),
        };
        let tags = [tag(1, "iv-A2 R3"), tag(2, "iv-A9"), tag(3, "C70")];
        let bad = check_inherited_rows(list, &tags);
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad[0].contains("row A3 has no"), "{bad:?}");
        assert!(bad[1].starts_with("a.rs:2: `iv-A9`"), "{bad:?}");
        let tags = [tag(1, "iv-A2"), tag(2, "iv-A3 R8")];
        assert!(check_inherited_rows(list, &tags).is_empty());
        // A row's id is the whole word: iv-A2 doesn't stand in for iv-A20.
        let list20 = "| A20 | x | open |\n";
        assert_eq!(check_inherited_rows(list20, &[tag(1, "iv-A2")]).len(), 2);
    }

    const HAL: Placement = Placement::Os(Layer::Hal);
    const CORE: Placement = Placement::Os(Layer::Core);
    const APPS: Placement = Placement::Os(Layer::Apps);

    #[test]
    fn conflict_markers_are_caught_and_lookalikes_are_not() {
        // Built at run time, so this file itself holds no markers.
        let (open, close) = ("<".repeat(7), ">".repeat(7));
        let bad = format!("a\n{open} HEAD\nours\n=======\ntheirs\n{close} 1234 (x)\n");
        assert_eq!(
            check_conflict_markers("docs/perf.md", &bad).as_deref(),
            Some("docs/perf.md:2: a merge-conflict marker was committed")
        );
        // Setext headings, arrows and quoted text are fine.
        let fine = format!("Title\n=======\n> quote\n>>> not a marker\n{open}no space\n");
        assert_eq!(check_conflict_markers("README.md", &fine), None);
    }

    #[test]
    fn a_crash_path_of_its_own_is_refused_outside_the_homes() {
        for m in CRASH_PATH_MARKS {
            let text = format!("mod image {{\n    {m}x)\n}}\n");
            let found = check_crash_path("boot/new/src/main.rs", &text);
            assert_eq!(found.len(), 1, "{m}");
            assert!(
                found[0].starts_with("boot/new/src/main.rs:2: "),
                "{}",
                found[0]
            );
            // The same line is fine in the homes, xtask and other files.
            for ok in [
                "boot/image/src/image.rs",
                "boot/loader/src/main.rs",
                "hal/pxa27x/src/rt.rs",
                "xtask/src/policy.rs",
                "docs/quality-audit.md",
            ] {
                assert!(check_crash_path(ok, &text).is_empty(), "{ok}: {m}");
            }
        }
        // Comments that name them are fine; the shared entry is too.
        let fine = "// no fn on_fault( here\n    /// #[panic_handler] lives in rp-image\nrp_image::entry!(main);\n";
        assert!(check_crash_path("services/x/src/main.rs", fine).is_empty());
        // The display only through rp-image (its crash box), in any spelling.
        for bad in [
            "let d = devices::take_mbx();",
            "let d = rp_hal_x51v::devices::take_mbx();",
            "use rp_hal_x51v::devices::{self, take_mbx};",
        ] {
            assert_eq!(
                check_crash_path("boot/new/src/main.rs", bad).len(),
                1,
                "{bad}"
            );
        }
        assert!(
            check_crash_path("boot/new/src/main.rs", "let d = rp_image::take_mbx();").is_empty()
        );
    }

    #[test]
    fn classifies_directories() {
        assert_eq!(placement("hal/api"), Some(HAL));
        assert_eq!(placement("drivers/touch"), Some(CORE));
        assert_eq!(
            placement("personality/ce/coredll"),
            Some(Placement::Os(Layer::Personality))
        );
        assert_eq!(placement("ports/sys"), Some(APPS));
        assert_eq!(placement("tools/romdump"), Some(Placement::Host));
        assert_eq!(placement("pc/legacysync"), Some(Placement::Host));
        assert_eq!(placement("random"), None);
    }

    #[test]
    fn downward_and_sideways_edges_are_fine() {
        assert_eq!(
            check_edge(("app", APPS), ("hal", HAL), DepKind::Normal),
            None
        );
        assert_eq!(
            check_edge(("drv", CORE), ("kern", CORE), DepKind::Normal),
            None
        );
    }

    #[test]
    fn upward_edges_are_rejected() {
        let v = check_edge(("drv", CORE), ("app", APPS), DepKind::Normal);
        assert!(v.unwrap().contains("upward"));
    }

    #[test]
    fn mock_only_as_dev_dependency() {
        assert!(check_edge(("drv", CORE), (MOCK_CRATE, HAL), DepKind::Normal).is_some());
        assert!(check_edge(("drv", CORE), (MOCK_CRATE, HAL), DepKind::Build).is_some());
        assert!(check_edge(("drv", CORE), (MOCK_CRATE, HAL), DepKind::Dev).is_none());
    }

    #[test]
    fn os_crates_never_depend_on_host_tools() {
        assert!(check_edge(("hal", HAL), ("xtask", Placement::Host), DepKind::Normal).is_some());
        assert!(check_edge(("xtask", Placement::Host), ("hal", HAL), DepKind::Normal).is_none());
    }

    #[test]
    fn unsafe_policy() {
        assert!(check_unsafe_policy("hal", HAL, "").is_none());
        assert!(check_unsafe_policy("drv", CORE, "#![no_std]").is_some());
        assert!(check_unsafe_policy("drv", CORE, "#![forbid(unsafe_code)]").is_none());
        assert!(check_unsafe_policy("xtask", Placement::Host, "").is_none());
    }

    #[test]
    fn an_inline_modules_path_never_climbs_through_its_folder() {
        let bad = "mod image {
    #[path = \"../busx.rs\"]
    mod busx;
}
";
        assert_eq!(check_climbing_paths("boot/x/src/main.rs", bad).len(), 1);
        let good = "#[path = \".\"]
mod image {
    #[path = \"busx.rs\"]
    mod busx;
}
";
        assert!(check_climbing_paths("boot/x/src/main.rs", good).is_empty());
        // A top-level one is relative to the file's own folder: allowed.
        let top = "#[path = \"../../boot/glesfeat/src/frame.rs\"]
mod frame;
";
        assert!(check_climbing_paths("xtask/src/g7.rs", top).is_empty());
    }

    #[test]
    fn programs_draw_glass_only_through_the_kit() {
        let own = "        f.push(Cmd::Panel { r, art: &MY_GLASS });";
        assert_eq!(check_program_glass("apps/notes/src/lib.rs", own).len(), 1);
        assert_eq!(
            check_program_glass("apps/future/src/lib.rs", "static G: PanelArt = x;").len(),
            1
        );
        assert!(check_program_glass("apps/api/src/kit.rs", own).is_empty());
        assert!(check_program_glass("apps/api/src/sheet.rs", own).is_empty());
        // the sheet's alone: an app's file of the same name is still held
        assert_eq!(check_program_glass("apps/notes/src/sheet.rs", own).len(), 1);
        assert!(check_program_glass("apps/notes/src/lib.rs", "kit::panel(f, cx, r);").is_empty());
        assert!(check_program_glass("apps/notes/src/lib.rs", "// a Cmd::Panel").is_empty());
        assert!(check_program_glass("shell/core/src/panel.rs", own).is_empty());
        assert!(check_program_glass("apps/notes/src/tests.rs", own).is_empty());
    }

    #[test]
    fn mbxclk_is_written_only_by_the_clock_module() {
        let bad = "        regs.write32(MBXCLK, 0x4);";
        assert_eq!(
            check_mbxclk_writes("boot/gpubench/src/main.rs", bad).len(),
            1
        );
        assert_eq!(check_mbxclk_writes("hal/x51v/src/board.rs", bad).len(), 1);
        assert!(check_mbxclk_writes(MBXCLK_HOME, bad).is_empty());
        assert!(
            check_mbxclk_writes("boot/gpubench/src/main.rs", "// regs.write32(MBXCLK, 0)")
                .is_empty()
        );
        assert!(
            check_mbxclk_writes("boot/x/src/main.rs", "clock::restore(&mut regs, v);").is_empty()
        );
        assert!(
            check_mbxclk_writes("boot/x/src/main.rs", "let v = regs.read32(MBXCLK);").is_empty()
        );
    }
}
