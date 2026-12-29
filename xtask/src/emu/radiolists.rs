//! `cargo xtask emu-radio-lists` (R1121): the installed set's station list
//! read by the X51v's own code in the emulator: three pages and nine
//! searches, each beside the same search in the card's catalog, each one's
//! time in the log. The directory's whole answer is read from the file
//! `RP_SEED_BODY` names, so a run needs no network and repeats exactly.
//!
//! Iterate: the textbook times a search on the PC and scales it. This is
//! the image's own code, its card reads and its stack, with both ways timed
//! in one run; the emulator's times are for telling the two apart, and the
//! X51v's own come from the same image.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The run (the module's words).
pub fn radio_lists(root: &Path) -> Result<(), String> {
    if std::env::var_os("RP_TODAY_RADIO_TIME").is_none() {
        return Err("radio lists: set RP_TODAY_RADIO_TIME=1, for the image is the test's".into());
    }
    let from = std::env::var("RP_SEED_BODY")
        .map_err(|_| "radio lists: RP_SEED_BODY names no answer of the directory".to_string())?;
    let body = std::fs::read(&from).map_err(|e| format!("{from}: {e}"))?;
    let (packed, _) = crate::radiorom::pack(20_812, &body)?;
    let catalog = crate::radioseed::catalog_of(20_812, &body)?;
    drop(body);
    eprintln!(
        "    radio lists: {} B packed, the card's catalog {} B",
        packed.len(),
        catalog.len()
    );
    let files = [
        (rp_player::radiorom::PATH, packed),
        (rp_player::radiodir::CATALOG, catalog),
    ];
    let (log, kept) = super::linkspeed::watched(root, "radio-lists", &files, None, 60, &|t| {
        t.contains("radio: the lists timed")
    })?;
    for l in log
        .lines()
        .filter(|l| l.contains("R1121") || l.contains("R1055"))
    {
        eprintln!("    {}", l.trim());
    }
    // (every one of the twelve has what it asks for on a page)
    let timed = log.lines().filter(|l| l.contains("radio: timed ")).count();
    let none = log
        .lines()
        .find(|l| l.contains("radio: timed ") && l.contains("None"));
    if timed != 12 || none.is_some() {
        return Err(format!("radio lists: {timed} of 12 timed; empty: {none:?}"));
    }
    eprintln!("    radio lists OK ({})", kept.display());
    Ok(())
}
