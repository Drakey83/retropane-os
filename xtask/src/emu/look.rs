//! The look check's emulator run (R185: emu-today-look).

#[allow(clippy::wildcard_imports)]
use super::*;

/// `cargo xtask emu-today-look`: R185's look check unattended (sheet
/// `docs/research/sheets/r185-look-check-unattended.md`): the image built
/// with the look check and the recording `cargo xtask look-replay` makes
/// for the default settings (Weather, then Appearance three times round
/// with every page after each), run in the emulator to the loader; passes
/// when no pass saw the wrong look, both looks were judged right on every
/// page, and few passes were unknown.
pub fn today_look(root: &Path) -> Result<(), String> {
    crate::lookcheck::recording(root, None, crate::lookcheck::RECORDING_EMU)?;
    let gap = crate::lookcheck::GAP_MS.to_string();
    let envs = [
        ("RP_TODAY_REPLAY", "1"),
        ("RP_TODAY_REPLAY_FILE", crate::lookcheck::RECORDING_EMU),
        ("RP_TODAY_REPLAY_GAP_MS", gap.as_str()),
        ("RP_TODAY_LOOK_CHECK", "1"),
    ];
    let bin = variant_image_envs(root, "rp-today", &envs)?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            // Guest time from instructions, 2 ns each (500 million a
            // second: the nearest power of two at or below the PXA270's
            // 624 MHz, one a cycle at best), so the frame budget measures
            // the work, not the PC's load (R171: host time read the same
            // still frame 20 ms idle and 68 ms beside a build).
            extra: &["-icount", "shift=1"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("today look: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("today look: didn't return cleanly:{log}"));
    }
    let kept = scratch(root, "today-look-log.txt")?;
    let _ = std::fs::write(&kept, log);
    crate::lookcheck::judge(log).map_err(|e| format!("today look: {e}"))?;
    let w = crate::lookcheck::frame_budget(log).map_err(|e| format!("today look: {e}"))?;
    eprintln!(
        "      frame budget (R171, guest time under -icount): the worst still frame {} us, the worst moving frame {} us (33,000 allowed each), the worst single whole-screen change over 33 ms {} us (45,000 allowed, the owner's rule of 2026-11-10)",
        w.still, w.moving, w.whole
    );
    eprintln!("    today look OK (log {})", kept.display());
    Ok(())
}

/// `cargo xtask emu-today-motion`: R777's motion replay (the X51v's
/// unattended drags, `motion-replay`'s recording) with the paging test's
/// small store (K10), run in the emulator to the loader. Its point is the
/// run coming back: an X51v run that hangs keeps its log on the card until
/// the owner resets it (os-0037-paging-3, 2026-12-15); here the log comes
/// back either way (the loader's, or the monitor's last lines). Passes when
/// the image returns cleanly; the log is kept for `motion` and
/// `smoke-grade`.
pub fn today_motion_replay(root: &Path) -> Result<(), String> {
    // its own file: the X51v's (`motion-replay`, MOTION_RECORDING) is made
    // from the owner's saved settings, and overwriting it sent the next
    // device run's taps to Calendar instead of Weather (os-0037-paging-5)
    let out = "target/motion-taps-emu.txt";
    crate::lookcheck::motion_recording(root, None, out)?;
    let envs = [
        ("RP_TODAY_REPLAY", "1"),
        ("RP_TODAY_REPLAY_FILE", out),
        ("RP_TODAY_REPLAY_GAP_MS", "12000"),
        ("RP_TODAY_PAGING_TEST", "1"),
    ];
    let bin = variant_image_envs(root, "rp-today", &envs)?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    // the apps' card (the eight programs, the icon pack, the clock) with
    // room for the frozen pictures' 16 MiB swap file: the replay opens
    // every program, and the paging test's card tier is used
    let (disk, _) = super::apps::card(&crate::arm_release(root), 64 << 20)?;
    let sd = scratch(root, "today-motion-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=1"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(2400),
        },
    );
    let kept = scratch(root, "today-motion-log.txt")?;
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::write(&kept, &e);
            return Err(format!(
                "today motion: {} (kept in {})",
                &e[e.len().saturating_sub(4000)..],
                kept.display()
            ));
        }
    };
    let _ = std::fs::write(&kept, &output);
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or_else(|| {
            format!(
                "today motion: never came back to the loader (kept in {})",
                kept.display()
            )
        })?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!(
            "today motion: didn't return cleanly (kept in {})",
            kept.display()
        ));
    }
    // O5 P5: with memory for a few programs, the ones left longest ago were
    // put away whole and came back where they were
    let of = |what: &str| {
        log.lines()
            .filter(|l| l.contains("room: ") && l.contains(what))
            .count()
    };
    let (away, back, lost) = (
        of(" put away in "),
        of(" brought back in ") - of(" not brought back in "),
        of(" not brought back in "),
    );
    eprintln!("    today motion: {away} programs put away, {back} brought back, {lost} lost");
    if away == 0 || back == 0 || lost > 0 {
        return Err(format!(
            "today motion: programs' memory didn't go and come back (kept in {})",
            kept.display()
        ));
    }
    eprintln!("    today motion OK (log {})", kept.display());
    Ok(())
}
