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
//! And two of our own, kept in the repo (`services/devdb/lists`), for the
//! card's `RetroPane/usb/` (ADR-0033 R4): `usb.rpdb`, USB devices seen to
//! need another way in, and `keys.rpdb`, what each country's keyboards type.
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

/// The two lists' notices (`third_party/devdb`), carried to the card
/// beside the tables: SDL_GameControllerDB's zlib notice and Android's
/// Apache 2.0 licence.
pub const NOTICES: [&str; 2] = ["NOTICE.txt", "LICENSE-APACHE-2.0.txt"];

/// Files for the card: each one's path there and its bytes.
pub type CardFiles = Vec<(String, Vec<u8>)>;

/// The card's folder for the USB tables.
const USB_CARD: &str = "RetroPane/usb";

/// The two USB tables from the repo's own lists: (name, bytes).
pub fn usb_files(root: &Path) -> Result<[(&'static str, Vec<u8>); 2], String> {
    let read = |n: &str| {
        let p = root.join("services/devdb/lists").join(n);
        std::fs::read_to_string(&p).map_err(|e| format!("devdb: {}: {e}", p.display()))
    };
    Ok([
        ("usb.rpdb", rp_devdb::pack::usb(&read("usb.txt")?)?),
        ("keys.rpdb", rp_devdb::pack::keys(&read("keys.txt")?)?),
    ])
}

/// Both tables packed from the downloads and checked as the device reads
/// them: the card's files (`RetroPane/bt/<name>`, the tables and their
/// notices), and a line on each table. `None` when the downloads aren't
/// here (they're kept under `local/dl`, never in the repo).
pub fn card_files(root: &Path) -> Result<Option<(CardFiles, String)>, String> {
    if !root.join(PADS_IN).is_file() || !root.join(QUIRKS_IN).is_file() {
        return Ok(None);
    }
    let (pads, quirks, line) = pack(root)?;
    let mut files = vec![
        (format!("{CARD}/pads.rpdb"), pads),
        (format!("{CARD}/quirks.rpdb"), quirks),
    ];
    for n in NOTICES {
        let p = root.join("third_party/devdb").join(n);
        files.push((
            format!("{CARD}/{n}"),
            std::fs::read(&p).map_err(|e| format!("devdb: {}: {e}", p.display()))?,
        ));
    }
    Ok(Some((files, line)))
}

/// Packs both tables; with `put`, sends them to the card.
pub fn run(root: &Path, put: bool) -> Result<(), String> {
    let (pads, quirks, line) = pack(root)?;
    let dir = root.join(OUT);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, t) in [("pads.rpdb", &pads), ("quirks.rpdb", &quirks)] {
        let p = dir.join(name);
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let own = usb_files(root)?;
    for (name, t) in &own {
        let p = dir.join(name);
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    eprintln!("{line}");
    if put {
        for name in ["pads.rpdb", "quirks.rpdb"] {
            let local = dir.join(name);
            crate::usb::put(
                root,
                &local.to_string_lossy(),
                Some(&format!("{CARD}/{name}")),
            )?;
        }
        for (name, _) in &own {
            let local = dir.join(name);
            crate::usb::put(
                root,
                &local.to_string_lossy(),
                Some(&format!("{USB_CARD}/{name}")),
            )?;
        }
        for n in NOTICES {
            let local = root.join("third_party/devdb").join(n);
            crate::usb::put(root, &local.to_string_lossy(), Some(&format!("{CARD}/{n}")))?;
        }
    }
    Ok(())
}

/// Both tables from the downloads, each opened as the device opens it
/// before it is used; and their report lines.
fn pack(root: &Path) -> Result<(Vec<u8>, Vec<u8>, String), String> {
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
    let line = format!(
        "    pads.rpdb: {n_pads} controllers, {} B ({})
    quirks.rpdb: {n_quirks} entries, {} B ({})",
        pads.len(),
        pads_rep.line(),
        quirks.len(),
        quirks_rep.line()
    );
    Ok((pads, quirks, line))
}
