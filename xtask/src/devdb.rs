//! `cargo xtask devdb`: the device databases packed for the inside of the
//! OS (ADR-0033; the owner, 2026-12-25: every list in ROM), into
//! `services/devdb/data/`, committed so any checkout builds the same image:
//!
//! - `pads.bin`: SDL_GameControllerDB's Windows rows (zlib licence) and our
//!   own (`lists/pads.txt`), each controller's buttons and axes by its
//!   vendor and product ([`rp_devdb::find_pad`]).
//! - `quirks.bin`: Android's interop database's classic Bluetooth sections
//!   (Apache 2.0), devices known to need a work-around ([`rp_devdb::quirk`]).
//! - `usb.bin` and `keys.bin`, from our own lists (`services/devdb/lists`):
//!   USB devices seen to need another way in, and what each country's
//!   keyboards type.
//!
//! The first two need the downloads (`local/dl/`, the owner's yes,
//! 2026-12-10), which stay out of the repo; without them they are left as
//! committed. Their notices are in `third_party/devdb` and on the card.

use std::path::Path;

/// Where the downloads are kept.
const PADS_IN: &str = "local/dl/sdl-gcdb/gamecontrollerdb.txt";
const QUIRKS_IN: &str = "local/dl/aosp-interop/interop_database.conf";
const OUT: &str = "services/devdb/data";

/// The two lists' notices (`third_party/devdb`): SDL_GameControllerDB's zlib
/// notice and Android's Apache 2.0 licence.
const NOTICES: [&str; 2] = ["NOTICE.txt", "LICENSE-APACHE-2.0.txt"];

/// Files for the card: each one's path there and its bytes.
pub type CardFiles = Vec<(String, Vec<u8>)>;

/// The notices for the card's `RetroPane/bt`, for people to read (the OS
/// doesn't).
pub fn notices(root: &Path) -> Result<CardFiles, String> {
    let read = |n: &str| {
        let p = root.join("third_party/devdb").join(n);
        let b = std::fs::read(&p).map_err(|e| format!("devdb: {}: {e}", p.display()))?;
        Ok((format!("RetroPane/bt/{n}"), b))
    };
    NOTICES.into_iter().map(read).collect()
}

/// Packs every list whose text is here.
pub fn run(root: &Path) -> Result<(), String> {
    let list = |n: &str| {
        let p = root.join("services/devdb/lists").join(n);
        std::fs::read_to_string(&p).map_err(|e| format!("devdb: {}: {e}", p.display()))
    };
    let write = |name: &str, t: &[u8], kept: &str| {
        let p = root.join(OUT).join(name);
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))?;
        eprintln!("    {name}: {} B{kept}", t.len());
        Ok::<(), String>(())
    };
    write("usb.bin", &rp_devdb::pack::usb(&list("usb.txt")?)?, "")?;
    write("keys.bin", &rp_devdb::pack::keys(&list("keys.txt")?)?, "")?;
    // the downloads are the main checkout's
    let git = std::fs::read_to_string(root.join(".git")).unwrap_or_default();
    let main = crate::localart::main_checkout(&git).unwrap_or_else(|| root.into());
    let down = |n: &str| std::fs::read_to_string(main.join(n));
    let (Ok(pads), Ok(quirks)) = (down(PADS_IN), down(QUIRKS_IN)) else {
        eprintln!(
            "    pads.bin, quirks.bin: left as committed ({PADS_IN} and {QUIRKS_IN} aren't here)"
        );
        return Ok(());
    };
    // our rows first: the first row for a controller wins
    let (t, rep) = rp_devdb::pack::pads(&(list("pads.txt")? + &pads));
    write("pads.bin", &t, &format!(" ({})", rep.line()))?;
    let (t, rep) = rp_devdb::pack::quirks(&quirks);
    write("quirks.bin", &t, &format!(" ({})", rep.line()))
}
