//! `cargo xtask emu-today-cards`: the OS's cards lifted out of their slots
//! while it runs, and others put in (R740, R1168,
//! `shell/today/src/image/switches.rs`).
//!
//! 1. The SD card's lock tab, seen.
//! 2. The SD card out and in: the same one goes on. Out again and in as
//!    another card (its volume's serial number changed): not one byte of it
//!    is written though the log has lines waiting. In as itself again: it
//!    goes on, and the waiting lines reach it.
//! 3. The CompactFlash card, which the log is written to as well: out, and
//!    from then on not one byte of what is in that slot is written.
//!
//! 1 and 2 need the fork's `sdtab` and `sdout` switches (retropane-qemu,
//! branch `r740-switches`): an emulator without them runs 3 alone and says
//! so.

use super::apps::Hands;
use super::happy::{at_rest, card, until};
#[allow(clippy::wildcard_imports)]
use super::*;

/// Moves the switch named `id`.
pub(super) fn switch(id: &str, on: bool) -> Result<(), String> {
    let said = crate::screen::Monitor::connect(monitor_port())?
        .query(&format!("qom-set /machine/peripheral/{id} pressed {on}"))?;
    if said.trim().is_empty() {
        Ok(())
    } else {
        Err(format!("cards: {id}: {}", said.trim()))
    }
}

/// How often `what` is in the run log once it has come `n` times.
fn seen_times(hands: &Hands, what: &str, n: usize) -> Result<String, String> {
    until(hands, 30, &format!("{what:?} the {n}. time"), &|l| {
        l.matches(what).count() >= n
    })
}

/// Where the volume's serial number begins in the card's image `sd`.
fn serial_at(sd: &Path) -> Result<usize, String> {
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let start = img
        .get(454..458)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes) as usize
        * 512;
    let boot = img.get(start..start + 512).ok_or("cards: no volume")?;
    Ok(start
        + if &boot[3..8] == b"EXFAT" {
            100
        } else if &boot[82..87] == b"FAT32" {
            67
        } else {
            39
        })
}

/// One byte of the card in the emulator's slot, its image `sd`, set, and
/// read back from the image: `qemu-io` answers on the emulator's own output,
/// never on the monitor (2026-12-25).
fn poke(sd: &Path, at: usize, byte: u8) -> Result<(), String> {
    let said = crate::screen::Monitor::connect(monitor_port())?
        .query(&format!("qemu-io sd0 \"write -P {byte} {at} 1\""))?;
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    if img.get(at) == Some(&byte) {
        Ok(())
    } else {
        Err(format!(
            "cards: the card's byte at {at} isn't {byte:#04x} in its image: {said:?}"
        ))
    }
}

/// A start with no card touched says no card moved: `log` up to here.
///
/// # Errors
/// The lines that say one did, or that a slot isn't watched.
pub(super) fn none_moved(log: &str) -> Result<(), String> {
    let wrong: Vec<&str> = log
        .lines()
        .filter(|l| {
            ["SD slot: the card", "CF slot: the card", "can't be watched"]
                .iter()
                .any(|w| l.contains(w))
        })
        .collect();
    if !log.contains("RETROPANE-TODAY-UP") {
        return Err("cards: the start's log holds no start: it would prove nothing".into());
    }
    if wrong.is_empty() {
        eprintln!("    a start with no card touched: no card reported moved");
        Ok(())
    } else {
        Err(format!(
            "cards: no card was touched, yet the log says:\n{}",
            wrong.join("\n")
        ))
    }
}

/// The first sector where two readings of a card differ.
fn differs(a: &[u8], b: &[u8]) -> Option<usize> {
    if a == b {
        return None;
    }
    Some(
        a.iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()))
            / 512,
    )
}

/// Lines for the log, which wants the cards: a button first, since Today at
/// rest keeps its lines in SDRAM (`cardsink::gather`).
fn lines(hands: &Hands) -> Result<(), String> {
    woken(hands)?;
    for on in [true, false, true, false] {
        switch("sdtab", on)?;
        hands.hold(1000)?;
    }
    Ok(())
}

/// A program button, and its program's own again: Today is awake.
fn woken(hands: &Hands) -> Result<(), String> {
    let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
    hands.press_key(&mut qmp, "f1")?;
    hands.press_key(&mut qmp, "f2")
}

/// The SD card lifted, changed for another, and back.
fn lifted(hands: &Hands, sd: &Path) -> Result<(), String> {
    let on = "SD slot: the card is the same, and goes on";
    let read = || std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()));
    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 1)?;
    switch("sdout", false)?;
    seen_times(hands, on, 1)?;
    hands.hold(2000)?;

    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 2)?;
    hands.hold(1000)?;
    let at = serial_at(sd)?;
    let ours = read()?[at];
    poke(sd, at, ours ^ 0x55)?;
    let before = read()?;
    switch("sdout", false)?;
    seen_times(hands, "SD slot: the card another card", 1)?;
    // lines for the log, which wants the card
    lines(hands)?;
    hands.hold(3000)?;
    let after = read()?;
    if let Some(k) = (0..before.len()).find(|&k| before[k] != after[k]) {
        return Err(format!(
            "cards: another card was written, sector {}",
            k / 512
        ));
    }

    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 3)?;
    poke(sd, at, ours)?;
    let before = read()?;
    switch("sdout", false)?;
    seen_times(hands, on, 2)?;
    woken(hands)?;
    hands.hold(5000)?;
    if read()? == before {
        return Err("cards: the card is back and the log never went on in it".into());
    }
    Ok(())
}

/// The CompactFlash card pulled and pushed back in. The system's log goes to
/// the card it was installed on by its own writer (R563), the SD card here, so
/// the CF card is written only as it starts: then this shows that a running
/// system writes nothing there, card in or out (R1501: not a system on the CF
/// card, whose log is there).
fn cf_pulled(hands: &Hands, cf: &Path, say: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    let read = || std::fs::read(cf).map_err(|e| format!("{}: {e}", cf.display()));
    let before = read()?;
    say()?;
    hands.hold(3000)?;
    let logs = differs(&before, &read()?).is_some();
    eprintln!(
        "    the CF card: {}",
        if logs {
            "the log is written to it"
        } else {
            "in, and nothing written to it by the running system"
        }
    );
    switch("cfslot", true)?;
    seen_times(hands, "CF slot: the card out", 1)?;
    hands.hold(1000)?;
    let before = read()?;
    switch("cfslot", false)?;
    say()?;
    hands.hold(5000)?;
    differs(&before, &read()?).map_or(Ok(()), |k| {
        Err(format!(
            "cards: the CF slot was written after its card left, sector {k}"
        ))
    })
}

/// `emu-today-cards`.
pub fn cards_lifted(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "lifted-card.img")?;
    card(root, &sd, &[])?;
    let cf = scratch(root, "lifted-cf.img")?;
    super::card::cardlog_card(&cf, b"the CF card", 0)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let left_out = std::cell::Cell::new(false);
    let run = || -> Result<(), String> {
        at_rest(&hands, "lifted-today")?;
        none_moved(&super::game::ram_log(root, hands.wsl)?)?;
        let has = device_has_runtime(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            "/machine/peripheral/sdout",
            "pressed",
        );
        if !has {
            left_out.set(true);
            // (the program buttons' lines are the log's then)
            return cf_pulled(&hands, &cf, &|| woken(&hands));
        }
        switch("sdtab", true)?;
        seen_times(&hands, "SD slot: the lock tab locked", 1)?;
        switch("sdtab", false)?;
        seen_times(&hands, "SD slot: the lock tab open", 1)?;
        cf_pulled(&hands, &cf, &|| lines(&hands))?;
        lifted(&hands, &sd)
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(["-icount", "shift=0"].map(String::from));
    args.extend([
        "-drive".to_string(),
        super::card::drive_arg(root, "ide", &cf)?,
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(900),
        },
    )?;
    if left_out.get() {
        eprintln!(
            "    cards OK: a pulled CF card's slot never written after; NOT RUN: the SD card lifted and changed, and its lock tab (this emulator can't)"
        );
    } else {
        eprintln!(
            "    cards OK: the lock tab, the SD card lifted and back, another card left unwritten, a pulled CF card's slot never written after"
        );
    }
    Ok(())
}
