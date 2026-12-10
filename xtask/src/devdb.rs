//! `cargo xtask devdb`: the device database's two tables packed from the
//! lists downloaded into `local/dl/` (the owner's yes, 2026-12-10), for the
//! card's `RetroPane/bt/`:
//!
//! - `pads.rpdb`: SDL_GameControllerDB's Windows rows (zlib licence), each
//!   controller's buttons and axes by its vendor and product, the map a
//!   game's buttons are read through ([`rp_devdb::Pad`]).
//! - `quirks.rpdb`: Android's interop database's classic Bluetooth
//!   sections (Apache 2.0), devices known to need a work-around, by
//!   address, name, IDs or maker ([`rp_devdb::quirk`]).
//!
//! The downloads stay under `local/` (never committed); the packed tables
//! go to `local/devdb/`, and `--put` copies both to the card through the
//! loader (`cargo xtask put`).

use std::path::Path;

/// Where the downloads are kept, and the card's names for the tables.
const PADS_IN: &str = "local/dl/sdl-gcdb/gamecontrollerdb.txt";
const QUIRKS_IN: &str = "local/dl/aosp-interop/interop_database.conf";
const OUT: &str = "local/devdb";
const CARD: &str = "RetroPane/bt";

/// Packs both tables; with `put`, sends them to the card.
pub fn run(root: &Path, put: bool) -> Result<(), String> {
    let read = |p: &str| {
        std::fs::read_to_string(root.join(p)).map_err(|e| {
            format!("devdb: {p}: {e} (the downloads are kept under local/dl, not in the repo)")
        })
    };
    let (pads, pads_rep) = rp_devdb::pack::pads(&read(PADS_IN)?);
    let (quirks, quirks_rep) = rp_devdb::pack::quirks(&read(QUIRKS_IN)?);
    // every table checked as the device will read it before it's written
    let check = |t: &[u8], kind: u8, rec: usize, name: &str| -> Result<u32, String> {
        let mut read = |at: u32, buf: &mut [u8]| {
            let at = at as usize;
            match t.get(at..at + buf.len()) {
                Some(b) => {
                    buf.copy_from_slice(b);
                    true
                }
                None => false,
            }
        };
        rp_devdb::Table::open(&mut read, t.len() as u32, kind, rec)
            .map(|t| t.count)
            .map_err(|e| format!("devdb: the packed {name} won't open: {e:?}"))
    };
    let n_pads = check(&pads, rp_devdb::KIND_PADS, rp_devdb::PAD_RECORD, "pads")?;
    let n_quirks = check(
        &quirks,
        rp_devdb::KIND_QUIRKS,
        rp_devdb::QUIRK_RECORD,
        "quirks",
    )?;
    let dir = root.join(OUT);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, t) in [("pads.rpdb", &pads), ("quirks.rpdb", &quirks)] {
        let p = dir.join(name);
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    eprintln!(
        "    pads.rpdb: {n_pads} controllers, {} B ({})",
        pads.len(),
        pads_rep.line()
    );
    eprintln!(
        "    quirks.rpdb: {n_quirks} entries, {} B ({})",
        quirks.len(),
        quirks_rep.line()
    );
    if put {
        for name in ["pads.rpdb", "quirks.rpdb"] {
            let local = dir.join(name);
            crate::usb::put(
                root,
                &local.to_string_lossy(),
                Some(&format!("{CARD}/{name}")),
            )?;
        }
    }
    Ok(())
}
