//! `cargo xtask os-build`: RetroPane as one build for the card
//! (docs/design/os-build.md, step O1), in `target/os/card/`, laid out as
//! the card holds it:
//!
//! - `RetroPane/os/os.bin`: the OS image (today `rp-today`, the kit's quiet
//!   build: the test level; later the kernel with the shell, O5).
//! - `<stem>A.PAK`, `B`,... in the root: what the OS reads from the card
//!   (the icon packs, the Weather settings, the five app programs), split
//!   as the image joins them (`crate::usb::parts`).
//! - Half-Life, when `cargo xtask xash-os` has built it (O4c-8): the
//!   runner's user build as `GMHLF*.PAK` (the desktop icon's Game Mode
//!   program) and `rp-xash/` with the modules linked for Game Mode's pool,
//!   the play command line and the game's prepared files.
//! - `RetroPane/os/manifest.txt`: every other file's SHA-256, size and
//!   path, the manifest's own format line first. The loader checks the OS
//!   image against it before starting it from the card (O2), and
//!   `--check <drive>` compares a card's copy with it file by file.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile shipped as one ROM image
//! from Platform Builder, checked once at the factory; Linux handheld
//! builds (Batocera and the like) are one card image written whole, so a
//! changed file means writing the card again. Ours is a folder of files
//! with a manifest of hashes: a new build copies only what changed, the
//! card is still a plain card the files share, and nothing on it is trusted
//! until its hash matches, on the PC (`--check`) and on the device (the
//! loader, O2), the class of fault behind the 2026-11-25 runs that played a
//! stale engine.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The manifest's first line: its format.
pub const MANIFEST_MAGIC: &str = "RPOS1";
const _: () = assert!(MANIFEST_MAGIC.len() == rp_loadproto::OS_MANIFEST_MAGIC.len());
/// The OS image's and the manifest's paths on the card: the loader's own
/// (one source for both sides).
pub use rp_loadproto::{OS_IMAGE, OS_MANIFEST as MANIFEST};

/// Where the build is laid out.
pub fn dir(root: &Path) -> PathBuf {
    root.join("target").join("os").join("card")
}

/// One manifest line's parts.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub sha256: String,
    pub size: u64,
    pub path: String,
}

/// The manifest for `files` (each a card path and its bytes), sorted by
/// path so two builds of the same files give the same manifest, the OS
/// image's line first: the loader needs only that line and reads only the
/// manifest's first `rp_loadproto::OS_MANIFEST_READ` bytes (the emulator
/// caught a 16,465 B manifest with the image's line past a 16 KiB read,
/// 2026-12-13), so the card can hold any number of files.
pub fn manifest(files: &[(String, Vec<u8>)]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .map(|(path, bytes)| {
            format!(
                "{} {} {path}",
                String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(bytes))),
                bytes.len()
            )
        })
        .collect();
    lines.sort_by(|a, b| {
        let (a, b) = (a.split(' ').nth(2), b.split(' ').nth(2));
        (a != Some(OS_IMAGE), a).cmp(&(b != Some(OS_IMAGE), b))
    });
    let mut out = format!("{MANIFEST_MAGIC}\n");
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    out
}

/// Reads a manifest: every line checked (a 64-digit lowercase hex hash, a
/// decimal size, a card path of plain parts with no `..`, no backslash and
/// no leading `/`), any bad line an error naming it.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut lines = text.lines();
    if lines.next() != Some(MANIFEST_MAGIC) {
        return Err(format!(
            "not a manifest (its first line isn't {MANIFEST_MAGIC})"
        ));
    }
    lines
        .enumerate()
        .map(|(n, l)| {
            let bad = || format!("manifest line {}: {l:?}", n + 2);
            let mut w = l.splitn(3, ' ');
            let (Some(h), Some(sz), Some(path)) = (w.next(), w.next(), w.next()) else {
                return Err(bad());
            };
            let hex = h.len() == 64
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            let size = sz.parse::<u64>().map_err(|_| bad())?;
            let path_ok = !path.is_empty()
                && !path.starts_with('/')
                && !path.contains('\\')
                && path
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != "..");
            if !hex || !path_ok {
                return Err(bad());
            }
            Ok(Entry {
                sha256: h.to_string(),
                size,
                path: path.to_string(),
            })
        })
        .collect()
}

/// R974: every module in Half-Life's card folder (`card`) is the one just
/// linked beside the runner (`linked`), byte for byte. `xash-os` links the
/// runner and its modules every time but makes the card folder only with
/// `RETROPANE_HL_FILES` set, so a run without it left yesterday's folder
/// beside today's runner; the kit packaged both, and the runner refused
/// engine.rpm ("built for another build of the runner": Kit
/// 1, today-0216).
fn same_modules(card: &Path, linked: &Path) -> Result<(), String> {
    let mut found = Vec::new();
    tree(card, "", &mut found)?;
    for (name, at) in found.iter().filter(|(n, _)| n.ends_with(".rpm")) {
        let fresh = linked.join(name);
        let Ok(want) = std::fs::read(&fresh) else {
            continue;
        };
        if std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))? != want {
            return Err(format!(
                "Half-Life's card folder holds a {name} from another build than its runner ({}): run `cargo xtask xash-os` with RETROPANE_HL_FILES set, so the two go on the card together",
                fresh.display()
            ));
        }
    }
    Ok(())
}

/// Every file of `dir`, with its path under it (`/`-separated).
fn tree(dir: &Path, under: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in rd {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e.file_name().to_string_lossy().into_owned();
        let path = if under.is_empty() {
            name
        } else {
            format!("{under}/{name}")
        };
        if e.path().is_dir() {
            tree(&e.path(), &path, out)?;
        } else {
            out.push((path, e.path()));
        }
    }
    Ok(())
}

/// Beside the runner's PE: what it was built from ([`runner_inputs`]).
pub const RUNNER_STAMP: &str = "rp-runner.pe.inputs";

/// What the Game Mode runner is built from, as one text (R545's class:
/// kits os-0008 and os-0009 packed a runner built on 2026-12-04, before
/// both fixes for the desktop shown before a game, because os-build packs
/// whatever `xash-os` last made): each workspace crate the runner uses
/// (cargo's own list, every target), `ports/` (the engine's sources and
/// patches) and the build's recipe, by git's tree of each, and a hash of
/// anything uncommitted in them.
pub fn runner_inputs(root: &Path) -> Result<String, String> {
    let run = |cmd: &str, args: &[&str]| -> Result<String, String> {
        let out = std::process::Command::new(cmd)
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|e| format!("{cmd}: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{cmd} {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let tree = run(
        "cargo",
        &[
            "tree",
            "-q",
            "-p",
            "rp-port-runner",
            "--features",
            "c,os",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--target",
            "all",
        ],
    )?;
    let mut paths: Vec<String> = tree
        .lines()
        .filter_map(|l| {
            let p = l.rsplit_once('(')?.1.strip_suffix(')')?;
            let rel = Path::new(p).strip_prefix(root).ok()?;
            Some(rel.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    if paths.is_empty() {
        return Err("cargo tree named none of the runner's crates".into());
    }
    paths.extend(
        [
            "ports",
            "Cargo.lock",
            "xtask/src/xash.rs",
            "xtask/src/xashkit.rs",
            "xtask/src/module.rs",
        ]
        .map(String::from),
    );
    paths.sort();
    paths.dedup();
    let mut key = String::new();
    for p in &paths {
        // a crate moved or added since HEAD (R787's lib/ move) has no tree
        // there yet: its files are in the diff below (staged), so the key
        // still changes with them
        let id = run("git", &["rev-parse", &format!("HEAD:{p}")])
            .unwrap_or_else(|_| "not in HEAD".into());
        key.push_str(&format!("{p} {}\n", id.trim()));
    }
    let mut args = vec!["diff", "HEAD", "--"];
    args.extend(paths.iter().map(String::as_str));
    let diff = run("git", &args)?;
    let h = diff.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    key.push_str(&format!("uncommitted {h:016x}\n"));
    Ok(key)
}

/// Builds the OS into [`dir`].
pub fn build(root: &Path) -> Result<(), String> {
    // No kit from code whose stacks haven't passed (R761): checked now
    // when this code's check hasn't run (a few minutes; it builds every
    // image with the compiler's frame sizes).
    if !crate::stacks::passed_here(root) {
        eprintln!(
            "    the stack check hasn't passed on this code: running it first (cargo xtask stacks)"
        );
        crate::stack_check().map_err(|e| format!("not packaged: the stack check failed: {e}"))?;
    }
    crate::appskit::quiet_cross()?;
    let release = crate::arm_release(root);
    if !crate::appskit::built_quiet(&release)? {
        return Err("rp-today isn't the quiet build: not packaged".into());
    }
    if crate::appskit::built_auto_game(&release)? {
        return Err(
            "rp-today holds the unattended game test (RP_TODAY_AUTO_GAME): not packaged".into(),
        );
    }
    let out = dir(root);
    let _ = std::fs::remove_dir_all(&out);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    // The OS image.
    let bin = root.join("target/os/rp-today.bin");
    std::fs::create_dir_all(root.join("target/os")).map_err(|e| e.to_string())?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    files.push((
        OS_IMAGE.to_string(),
        std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?,
    ));
    // What it reads from the card.
    for (pack, stem, _) in crate::usb::card_files(root)? {
        for (name, part) in crate::usb::parts(&stem, &pack) {
            files.push((name, part));
        }
    }
    // A short piece in every format the player reads (R768: kit os-0028,
    // the card held one MP3), staged where the library reads albums: our
    // own tones, nobody's music, made by FFmpeg when missing.
    match music_samples(root) {
        Ok(songs) => {
            eprintln!(
                "    {} test songs (every format) into {SAMPLES_DIR}",
                songs.len()
            );
            files.extend(songs);
        }
        Err(e) => eprintln!("    no test songs: {e}"),
    }
    // the notices of the device lists inside the OS (R670, R674)
    files.extend(crate::devdb::notices(root)?);
    // Half-Life, when built (`cargo xtask xash-os`, O4c-8): the runner's
    // user build as the desktop icon's game file, and its folder with the
    // modules linked for Game Mode's pool. Never the bare kit's folder: its
    // modules name the bare runner and Game Mode's would refuse them.
    let xash = root.join("target").join(crate::xash::OS_CARD);
    let pe = root
        .join("target")
        .join(crate::xash::OS_MODULES)
        .join(crate::xash::OS_RUNNER_PE);
    // A runner built from other code than this checkout's is made again
    // with its modules first (R545's class: never a stale game in a kit).
    if xash.join(crate::xashkit::FOLDER).is_dir() && pe.is_file() {
        let stamp = pe.with_file_name(RUNNER_STAMP);
        let now = runner_inputs(root)?;
        if std::fs::read_to_string(&stamp).ok().as_deref() != Some(now.as_str()) {
            eprintln!(
                "    Half-Life's runner was built from other code than this checkout's: building it and its modules again (xash-os)"
            );
            crate::xash_os().map_err(|e| format!("xash-os: {e}"))?;
            if std::fs::read_to_string(&stamp).ok().as_deref() != Some(now.as_str()) {
                return Err("xash-os ran but the runner's inputs still differ".into());
            }
        }
    }
    let mut hl = Vec::new();
    if xash.join(crate::xashkit::FOLDER).is_dir() && pe.is_file() {
        same_modules(
            &xash.join(crate::xashkit::FOLDER),
            pe.parent().unwrap_or(&xash),
        )?;
        tree(&xash, "", &mut hl)?;
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        let game = &rp_today::program::GAMES[0];
        let stem = String::from_utf8_lossy(&game.stem).into_owned();
        files.extend(crate::usb::parts(&stem, &bytes));
        // its title picture for the Games card, from the files (R682)
        if let (Some(at), Some(path)) = (crate::emu::hl_folder(), game.picture.last())
            && let Some(picture) = crate::hlprep::title(&at.join("valve"))?
        {
            files.push(((*path).to_string(), picture));
        }
    }
    for (path, at) in &hl {
        files.push((
            path.clone(),
            std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))?,
        ));
    }
    for (path, bytes) in &files {
        let at = out.join(path);
        if let Some(d) = at.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    let steps = root.join("target").join("os").join("STEPS.txt");
    std::fs::write(&steps, STEPS.replace('\n', "\r\n"))
        .map_err(|e| format!("{}: {e}", steps.display()))?;
    let m = manifest(&files);
    // Read back as the loader will: a manifest that doesn't parse is never written.
    let entries = parse(&m)?;
    let at = out.join(MANIFEST);
    std::fs::write(&at, &m).map_err(|e| format!("{}: {e}", at.display()))?;
    let total: u64 = entries.iter().map(|e| e.size).sum();
    eprintln!(
        "    the OS build: {} files, {total} bytes, in {}{}",
        entries.len(),
        out.display(),
        if hl.is_empty() {
            " (no Half-Life: run `cargo xtask xash-os` first, with RETROPANE_HL_FILES set)"
        } else {
            ""
        }
    );
    Ok(())
}

/// The steps for the OS build on the X51v: the happy path (os-build.md,
/// the six), the glass (SPB-7b/7c/7e, R497) and the ring's seven pages
/// (SPB-7f, R498), in the order the user would use them; Power held in the
/// game answers R481. Beside the card's files, never on the card. The same
/// walk `cargo xtask emu-happy` drives in the emulator, so a step that
/// fails here and passed there is a device fact.
pub const STEPS: &str = "\
RetroPane OS happy path - steps for the X51v
============================================

Before the run (Claude does these on your go): the OS build copied onto
the card and checked file by file; the dock's internet relay started on
the PC (cargo xtask net --wait); everything plays at 5%.
Each step: do it, then answer yes or no (and what you saw if no).

 1. Tap HaRET (the one thing the PC can't do in Windows Mobile). The
    loader starts RetroPane from the card by itself; Claude checks that
    in the log. Is Today showing?
 2. The glass: look at Today. Is the wallpaper soft and blurred behind
    the cards, with faint diagonal streaks of light in the glass? Open
    Start > Calendar: is its window glass over the dimmed wallpaper too?
    Press Home.
 3. The pages, by swipe: on Today put the stylus on the right side of
    the screen and drag it to the left. Does the Games page open (a
    Half-Life card with a Play key, the GAMES list)? Its softkeys say
    Today (left) and Applications (right).
 4. Every page: press the right softkey six times, looking at each page:
      Applications - icons for every program (FAVORITES, ALL PROGRAMS);
      Music, Videos - the card's own songs and videos listed (or \"No
        music on the card\" / \"No videos on the card\" if there are none);
      Pictures - small pictures of the card's JPEGs;
      Agenda - today's appointments and the tasks due;
      System - STATUS, LOOK, MOTION, GLASS, DESKTOP.
    Did each page show that? Press the right softkey once more (it says
    Today): are you back on Today?
 5. The other way: on Today drag the stylus from the left side to the
    right. Does System open? Press the D-pad left twice: does the page
    turn to Agenda? Drag the page itself left or right: does it turn?
    Press Home.
 6. Today's keys: tap Games on the row of keys at the bottom of Today
    (Games page?), Home; tap Media (Music page?), Home. Then Start >
    Programs: does Applications open? Tap Notes on it: does Notes open?
    Press Home.
 7. Switches on System (swipe right from Today): under LOOK tap Light,
    then Dark: does everything change look each time? Under GLASS tap
    Clear, then Dark, then Medium: does the glass behind the cards get
    lighter and darker? Leave it on Medium.
 8. Your own wallpaper: on the Pictures page tap a picture, then tap
    MAKE IT THE WALLPAPER. Press Home: is it Today's wallpaper? Then
    System > Wallpaper... : pick one of the ten, Done: does it change?
 9. Classic and back: System > DESKTOP > Classic. Does the Classic
    desktop come up with its icons? Open its Settings icon and choose
    Modern again (Themes & desktop): Today back?
10. All six apps: Start > Weather, Calendar, Contacts, Tasks, Notes,
    Calculator in turn, Home after each. Did each open?
11. Half-Life: swipe left to Games, press Play. Does Half-Life load to
    its menu (the frame rate in the corner)? Play a moment if you like.
    Then hold Power for 3 seconds: does the game close and Today come
    back as it was?
12. Back to the loader from the Start menu. Done.

After the run Claude reads the card log for: each program's `read in`
line and the pages' card questions (icons, the file lists, the
thumbnails), the frost's `wallpaper: ... up in` time against the last
kit's, `game: ... ended by Power held 3 s` (R481), Game Mode's way in and
out, and the frames' times.
";

/// Compares a card (a drive's root, e.g. `I:`) with the build's manifest,
/// file by file: missing, wrong size and wrong hash each named.
pub fn check(root: &Path, card: &Path) -> Result<(), String> {
    let m = std::fs::read_to_string(dir(root).join(MANIFEST))
        .map_err(|e| format!("no OS build ({e}): run `cargo xtask os-build`"))?;
    let mut bad = Vec::new();
    let entries = parse(&m)?;
    for e in &entries {
        let at = card.join(&e.path);
        match std::fs::read(&at) {
            Err(_) => bad.push(format!("missing: {}", e.path)),
            Ok(b) if b.len() as u64 != e.size => bad.push(format!(
                "wrong size: {} ({} bytes, {} built)",
                e.path,
                b.len(),
                e.size
            )),
            Ok(b) if rp_crypto::hex(&rp_crypto::Sha256::digest(&b)) != e.sha256.as_bytes() => {
                bad.push(format!("different bytes: {}", e.path));
            }
            Ok(_) => {}
        }
    }
    let boot = boot_files(&root.join("target/sdkit"), card, &crate::usb::KIT_FILES);
    if !boot.is_empty() {
        bad.extend(boot);
        bad.push(
            "the boot files are read only on the card: `cargo xtask install` writes them through the X51v's loader (USB, the loader up)"
                .into(),
        );
    }
    if bad.is_empty() {
        eprintln!(
            "    the card matches the OS build: {} files, and the boot files ({}) are this build's",
            entries.len(),
            crate::usb::KIT_FILES.len()
        );
        Ok(())
    } else {
        Err(format!(
            "the card differs from the OS build:\n    {}",
            bad.join("\n    ")
        ))
    }
}

/// The card takes a write, within `limit`: a one-byte file written and
/// removed on a thread, so a read-only card (left so by `drive ro`, or its
/// lock switch) or a reader that hangs fails the stage at once with what to
/// do, instead of a copy that waits forever (two stages hung so on
/// 2026-12-22).
///
/// # Errors
/// The write refused, or no answer within `limit`.
pub fn writable(card: &Path, limit: std::time::Duration) -> Result<(), String> {
    let probe = card.join("RPWCHK.TMP");
    let (tx, rx) = std::sync::mpsc::channel();
    let p = probe.clone();
    std::thread::spawn(move || {
        let r = std::fs::write(&p, b"w").and_then(|()| std::fs::remove_file(&p));
        let _ = tx.send(r);
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!(
            "the card ({}) refused a write ({e}): it is read-only or not there; run `cargo xtask drive rw` (or check the card's lock switch), then stage again",
            card.display()
        )),
        Err(_) => Err(format!(
            "the card ({}) did not answer a one-byte write in {} s: run `cargo xtask drive rw`, or reseat the card, then stage again",
            card.display(),
            limit.as_secs()
        )),
    }
}

/// Copies the build onto a card in the PC's reader (`card`, a drive's
/// root such as `I:`), every file of the manifest and the manifest, then
/// has Windows write the drive's cache out (a card pulled with the copy
/// still cached loses it: two of the climbs ran a stale engine,
/// 2026-11-25) and compares the card with the build ([`check`]). Only the
/// build's own paths are written; nothing else on the card is touched.
/// The X51v's loader checks the OS image against the manifest again
/// before it starts it (O2). `without`: what the last kit carried and this
/// one leaves out on purpose ([`lost`]).
///
/// # Errors
/// No build, a thing the last kit carried left out unsaid, a copy that
/// failed, the flush refused, or a file that differs.
pub fn stage(root: &Path, card: &Path, without: &[String]) -> Result<(), String> {
    if let Err(first) = writable(card, std::time::Duration::from_secs(20)) {
        // A card left read-only by the kit before (`drive ro`, the radio kit
        // of 2026-12-24 cost the user a stage): only a card that is there
        // and refuses a write is the loader's read-only drive, so the loader
        // is asked once to give it back writable, then checked again.
        if !first.contains("refused a write") {
            return Err(first);
        }
        eprintln!("    the card is read-only: asking the loader for it writable (drive rw)");
        crate::usb::command(root, "drive rw").map_err(|e| format!("{first}\n    drive rw: {e}"))?;
        writable(card, std::time::Duration::from_secs(20))?;
    }
    let built = dir(root);
    let m = std::fs::read_to_string(built.join(MANIFEST))
        .map_err(|e| format!("no OS build ({e}): run `cargo xtask os-build`"))?;
    let entries = parse(&m)?;
    // A kit carries the wallpaper pack (O3b): a build made where
    // `local/wallpapers` is missing has none, and Settings would offer the
    // built-in only (found 2026-12-07: this checkout's folder emptied, the
    // emulator's card with "0 wallpapers on the card"). A plain build (CI,
    // a fresh checkout) may lack it; a kit may not. The same for the icon
    // packs (`local/icons`, emptied at the same time: the build's card then
    // had no RPIC files and Today no weather icons).
    let (first, _) = crate::wallpacks::stems(0);
    for (stem, from) in [
        (first.as_str(), "local/wallpapers/c6"),
        ("RPIC0", "local/icons"),
    ] {
        if !entries.iter().any(|e| e.path.starts_with(stem)) {
            return Err(format!(
                "the OS build has no {stem}* files: `{from}` is missing or empty; restore it and run `cargo xtask os-build` again before staging a kit"
            ));
        }
    }
    // R1148: nothing the card's own kit has goes missing unsaid
    match std::fs::read_to_string(card.join(MANIFEST)) {
        Ok(m) => match parse(&m) {
            Ok(last) => {
                let gone = lost(&last, &entries, without);
                if !gone.is_empty() {
                    return Err(refusal(&gone));
                }
            }
            Err(e) => eprintln!("    the last kit's list doesn't read, nothing compared: {e}"),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("    no kit on the card yet: nothing to compare with");
        }
        Err(e) => return Err(format!("{}: {e}", card.join(MANIFEST).display())),
    }
    let mut bytes = 0u64;
    for path in entries.iter().map(|e| e.path.as_str()).chain([MANIFEST]) {
        let (from, to) = (built.join(path), card.join(path));
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        bytes += std::fs::copy(&from, &to).map_err(|e| format!("{path}: {e}"))?;
    }
    // The PC's time now (R564): the clock starts from it on the card's
    // start. Only a USB load wrote it before, so a kit staged here ran on
    // the last load's time carried by the real-time clock (run os-0009
    // showed Saturday, December 5 on Sunday the 6th).
    let utc_min = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 60) as i64);
    let time = rp_today::clock::card_time(utc_min, crate::usb::local_offset_minutes());
    for (name, part) in crate::usb::parts("RPTIM", &time) {
        let to = card.join(&name);
        std::fs::write(&to, &part).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    eprintln!("    the PC's time written (RPTIM): the clock starts from it");
    // R1055: the radio's lists on the card from the start, read here
    crate::radioseed::stage(card);
    let letter = card
        .to_string_lossy()
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .ok_or_else(|| format!("{}: not a drive", card.display()))?;
    // The PC's own card reader, never the Axim (no lock: devlock's test
    // names this one call), and no window over the work (2026-10-26).
    let mut ps = std::process::Command::new("powershell");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        ps.creation_flags(crate::usb::CREATE_NO_WINDOW);
    }
    let out = ps
        .args([
            "-NoProfile",
            "-Command",
            &format!("Write-VolumeCache -DriveLetter {letter}"),
        ])
        .output()
        .map_err(|e| format!("Write-VolumeCache: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Write-VolumeCache {letter}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    eprintln!(
        "    staged {} files, {} MiB, onto {}; the drive's cache written out",
        entries.len() + 1,
        bytes >> 20,
        card.display()
    );
    check(root, card)
}

/// R1091: the OS image the last `os-build` made, for `cargo xtask load kit`:
/// sent as it is, no second build while the user waits. Refused unless it is
/// the very image that build's manifest names (an `os-build` stopped halfway
/// leaves a newer image beside the older list).
///
/// # Errors
/// No build, or the two of different builds.
pub fn image(root: &Path) -> Result<PathBuf, String> {
    let again = "run `cargo xtask os-build --stage <card drive>` first";
    let list = dir(root).join(MANIFEST);
    let m = std::fs::read_to_string(&list)
        .map_err(|e| format!("no kit here ({}: {e}): {again}", list.display()))?;
    let bin = root.join("target/os/rp-today.bin");
    let bytes = std::fs::read(&bin).map_err(|e| format!("{}: {e}: {again}", bin.display()))?;
    let hex = rp_crypto::hex(&rp_crypto::Sha256::digest(&bytes));
    if parse(&m)?
        .iter()
        .any(|e| e.path == OS_IMAGE && e.sha256.as_bytes() == hex.as_slice())
    {
        Ok(bin)
    } else {
        Err(format!(
            "{} isn't the image in the kit's own list: {again}",
            bin.display()
        ))
    }
}

/// `--stage`'s words after the drive: each `--without <thing>`'s thing.
///
/// # Errors
/// Any other word (said before the long build, not after it).
pub fn without(words: &[String]) -> Result<Vec<String>, String> {
    words
        .chunks(2)
        .map(|w| match w {
            [f, t] if f == "--without" && !t.starts_with("--") => Ok(t.clone()),
            _ => Err(format!("os-build --stage: {w:?} isn't `--without <thing>`")),
        })
        .collect()
}

/// The thing a card file is part of: a folder's name, or the stem a pack's
/// parts share (`GMHLFA.PAK`, `GMHLFB.PAK`: `GMHLF`, [`crate::usb::parts`]).
fn thing(path: &str) -> &str {
    if let Some((folder, _)) = path.split_once('/') {
        return folder;
    }
    path.strip_suffix(".PAK")
        .and_then(|s| s.get(..s.len().checked_sub(1)?))
        .unwrap_or(path)
}

/// R1148: what the last kit's manifest (`last`) carried that this build
/// (`now`) has none of, less what `without` names.
///
/// Iterate: an installer's checklist is kept by hand and goes stale; ours
/// is the card's own manifest, so each kit is held to the one before it and
/// a thing newly added is guarded from its first kit on.
fn lost(last: &[Entry], now: &[Entry], without: &[String]) -> Vec<String> {
    let of = |e: &[Entry]| -> std::collections::BTreeSet<String> {
        e.iter().map(|e| thing(&e.path).to_string()).collect()
    };
    of(last)
        .difference(&of(now))
        .filter(|t| !without.contains(t))
        .cloned()
        .collect()
}

/// Why a kit that lost `gone` isn't staged, and what to do.
fn refusal(gone: &[String]) -> String {
    let game = String::from_utf8_lossy(&rp_today::program::GAMES[0].stem).into_owned();
    let mut s = format!(
        "this build has none of what the last kit on the card carried: {}; nothing was copied.",
        gone.join(", ")
    );
    if gone
        .iter()
        .any(|t| *t == game || t == crate::xashkit::FOLDER)
    {
        s.push_str(" Half-Life: run `cargo xtask xash-os` with RETROPANE_HL_FILES set.");
    }
    s.push_str(" To leave them out on purpose, add");
    for t in gone {
        let _ = write!(s, " --without {t}");
    }
    s
}

/// The card's boot files (HaRET, its script, the loader and the drive's
/// icons) unlike the SD kit's in `kit`, one line each. The OS starts from
/// the card only through a loader that knows it (O2), and a stage can't
/// write them (read only and system on the card): 2026-12-04's stage said
/// over a loader older than O2, which would have waited for the PC instead
/// of starting the OS.
fn boot_files(kit: &Path, card: &Path, files: &[(&str, &str)]) -> Vec<String> {
    files
        .iter()
        .filter_map(|(local, name)| {
            let Ok(want) = std::fs::read(kit.join(local)) else {
                return Some(format!("no SD kit file {local}: run `cargo xtask sdkit`"));
            };
            match std::fs::read(card.join(name)) {
                Err(_) => Some(format!("missing boot file: {name}")),
                Ok(b) if b != want => Some(format!("boot file not this build's: {name}")),
                Ok(_) => None,
            }
        })
        .collect()
}

/// Where the kit's test songs go on the card: an album folder the library
/// reads (`rp_today::cardfiles::MUSIC`).
const SAMPLES_DIR: &str = "Music/RetroPane Samples";

/// The test songs, one a format: (extension, FFmpeg's codec arguments).
const SAMPLES: [(&str, &[&str]); 6] = [
    ("mp3", &["-c:a", "libmp3lame", "-b:a", "192k"]),
    ("flac", &["-c:a", "flac"]),
    ("m4a", &["-c:a", "aac", "-b:a", "160k"]),
    ("ogg", &["-c:a", "libvorbis", "-q:a", "5"]),
    ("opus", &["-c:a", "libopus", "-b:a", "128k"]),
    ("wav", &["-c:a", "pcm_s16le"]),
];

/// The kit's test songs as card files, made into `target/music-samples-v2`
/// first when any is missing: 25 s of stepped tones (two voices a third
/// apart over a low A), tagged so the library groups them as one album.
/// Each half-second note rises and falls under a raised-cosine envelope
/// (zero at both ends): a note stepped with the wave mid-swing is a jump,
/// heard as a click every step (os-0030, 2026-12-13); the low A runs on
/// unbroken (one frequency). The folder's name carries the version, so a
/// kit never keeps old files.
fn music_samples(root: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let dir = root.join("target/music-samples-v2");
    let name = |k: usize, ext: &str| format!("0{} Test tones.{ext}", k + 1);
    let missing = SAMPLES
        .iter()
        .enumerate()
        .any(|(k, (ext, _))| !dir.join(name(k, ext)).is_file());
    if missing {
        let ffmpeg = ffmpeg().ok_or("FFmpeg not found (winget install Gyan.FFmpeg)")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let src = "aevalsrc=exprs='0.25*pow(sin(PI*mod(t*2\\,1))\\,2)*sin(2*PI*220*pow(2\\,(floor(mod(t*2\\,8))*2)/12)*t)+0.12*sin(2*PI*110*t)|0.25*pow(sin(PI*mod(t*2\\,1))\\,2)*sin(2*PI*220*pow(2\\,(floor(mod(t*2\\,8))*2+4)/12)*t)+0.12*sin(2*PI*110*t)':s=44100:d=25";
        for (k, (ext, codec)) in SAMPLES.iter().enumerate() {
            let out = dir.join(name(k, ext));
            let title = format!("title=Test tones ({})", ext.to_uppercase());
            let track = format!("track={}", k + 1);
            let ok = std::process::Command::new(&ffmpeg)
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    src,
                ])
                .args(*codec)
                .args(["-metadata", &title, "-metadata", "artist=RetroPane"])
                .args(["-metadata", "album=RetroPane Samples", "-metadata", &track])
                .arg(&out)
                .status()
                .map_err(|e| format!("ffmpeg: {e}"))?
                .success();
            if !ok {
                return Err(format!("ffmpeg could not make {}", out.display()));
            }
        }
    }
    SAMPLES
        .iter()
        .enumerate()
        .map(|(k, (ext, _))| {
            let n = name(k, ext);
            let bytes = std::fs::read(dir.join(&n)).map_err(|e| format!("{n}: {e}"))?;
            Ok((format!("{SAMPLES_DIR}/{n}"), bytes))
        })
        .collect()
}

/// FFmpeg: on the PATH, else winget's install.
fn ffmpeg() -> Option<std::path::PathBuf> {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some("ffmpeg".into());
    }
    let pkgs = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("Microsoft/WinGet/Packages");
    std::fs::read_dir(pkgs)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("Gyan.FFmpeg"))
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten())
        .map(|d| d.path().join("bin/ffmpeg.exe"))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_card_that_takes_a_write_passes_and_keeps_no_probe() {
        let d = std::env::temp_dir().join(format!("rpw-ok-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        super::writable(&d, std::time::Duration::from_secs(5)).unwrap();
        assert!(!d.join("RPWCHK.TMP").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_card_that_refuses_a_write_fails_at_once_saying_drive_rw() {
        let d = std::env::temp_dir()
            .join(format!("rpw-none-{}", std::process::id()))
            .join("gone");
        let e = super::writable(&d, std::time::Duration::from_secs(5)).unwrap_err();
        assert!(e.contains("drive rw"), "{e}");
    }

    use super::*;

    /// R974: a card folder whose engine.rpm isn't the one linked beside the
    /// runner is refused (Kit 1's "crash"); the same bytes pass, and a module
    /// the runner's folder doesn't hold isn't asked about.
    #[test]
    fn a_card_folder_from_another_build_than_its_runner_is_refused() {
        let at = std::env::temp_dir().join(format!("rp-osbuild-r972-{}", std::process::id()));
        let (card, linked) = (at.join("rp-xash"), at.join("modules"));
        for d in [&card, &linked] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(linked.join("engine.rpm"), b"today").unwrap();
        std::fs::write(card.join("engine.rpm"), b"today").unwrap();
        std::fs::write(card.join("args.txt"), b"-rpfps").unwrap();
        std::fs::write(card.join("other.rpm"), b"kept").unwrap();
        assert_eq!(same_modules(&card, &linked), Ok(()));
        std::fs::write(card.join("engine.rpm"), b"yesterday").unwrap();
        let why = same_modules(&card, &linked).unwrap_err();
        assert!(why.contains("engine.rpm from another build"), "{why}");
        let _ = std::fs::remove_dir_all(&at);
    }

    /// R545's class: the runner's fingerprint names its crates (cargo's
    /// list), `ports/` and the recipe, and is the same read twice.
    #[test]
    fn the_runner_s_inputs_name_its_crates_and_are_stable() {
        let root = crate::workspace_root();
        let a = runner_inputs(&root).expect("cargo and git");
        for p in [
            "drivers/draw ",
            "hal/x51v ",
            "ports/runner ",
            "ports ",
            "xtask/src/xash.rs ",
        ] {
            assert!(a.lines().any(|l| l.starts_with(p)), "{p}: {a}");
        }
        assert!(
            a.lines()
                .last()
                .is_some_and(|l| l.starts_with("uncommitted "))
        );
        assert_eq!(runner_inputs(&root).unwrap(), a);
    }

    /// The steps walk what the build holds: every page of the ring,
    /// every app of Start's, and the controls they name are the
    /// programs' own words (a renamed page or key fails here, not on the
    /// X51v).
    #[test]
    fn the_steps_name_every_page_and_app() {
        for page in rp_app_home::PAGES {
            assert!(STEPS.contains(page), "{page}");
        }
        for (name, _) in &rp_today::program::PROGRAMS[..6] {
            assert!(STEPS.contains(name), "{name}");
        }
        for word in [
            "MAKE IT THE WALLPAPER",
            "Wallpaper...",
            "LOOK",
            "GLASS",
            "DESKTOP",
            "Play",
        ] {
            assert!(STEPS.contains(word), "{word}");
        }
        assert!(
            STEPS.lines().all(|l| l.len() <= 76),
            "a line too long for the owner's screen"
        );
    }

    fn files() -> Vec<(String, Vec<u8>)> {
        vec![
            ("RetroPane/os/os.bin".into(), vec![1, 2, 3]),
            ("APCALA.PAK".into(), b"cal".to_vec()),
            ("APCALB.PAK".into(), Vec::new()),
        ]
    }

    #[test]
    fn a_manifest_reads_back_whole_and_sorted() {
        let m = manifest(&files());
        let e = parse(&m).unwrap();
        assert_eq!(e.len(), 3);
        // The image first (the loader reads only the manifest's start),
        // then by path.
        assert_eq!(e[0].path, "RetroPane/os/os.bin");
        assert_eq!(e[0].size, 3);
        assert_eq!(e[1].path, "APCALA.PAK");
        assert_eq!(
            e[2].sha256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "the empty part's SHA-256"
        );
        // The same files in another order: the same manifest.
        let mut f = files();
        f.reverse();
        assert_eq!(manifest(&f), m);
    }

    #[test]
    fn a_bad_manifest_line_is_refused_and_named() {
        let good = manifest(&files());
        assert!(parse("RPOS0\n").is_err(), "another format");
        let h = "a".repeat(64);
        for bad in [
            format!("{h} 3"),
            format!("{} 3 x", "A".repeat(64)),
            format!("{} 3 x", "a".repeat(63)),
            format!("{h} -3 x"),
            format!("{h} 3 ../x"),
            format!("{h} 3 /x"),
            format!("{h} 3 a\\b"),
            format!("{h} 3 a//b"),
            format!("{h} 3 a/./b"),
        ] {
            let e = parse(&format!("{good}{bad}\n")).unwrap_err();
            assert!(e.contains("line 5"), "{bad}: {e}");
        }
        assert_eq!(
            parse(&format!("{good}{h} 3 a/b c\n")).unwrap()[3].path,
            "a/b c"
        );
    }

    /// R1091: the kit's image is sent as it was made, and only while it is
    /// the one its list names.
    #[test]
    fn the_kits_image_is_the_one_its_list_names() {
        let root = std::env::temp_dir().join(format!("rp-kit-image-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(image(&root).unwrap_err().contains("no kit here"));
        let list = dir(&root).join(MANIFEST);
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(&list, manifest(&[(OS_IMAGE.into(), vec![1, 2, 3])])).unwrap();
        let bin = root.join("target/os/rp-today.bin");
        std::fs::write(&bin, [1, 2, 3]).unwrap();
        assert_eq!(image(&root).unwrap(), bin);
        std::fs::write(&bin, [1, 2, 4]).unwrap();
        assert!(image(&root).unwrap_err().contains("kit's own list"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R1148 (kit 20's first build had no Half-Life, and only its last line
    /// said so): a thing the card's kit has and the build hasn't is named; a
    /// pack in fewer parts, a changed folder and a thing named are not.
    #[test]
    fn a_kit_that_lost_something_the_last_one_had_is_named() {
        let kit = |paths: &[&str]| -> Vec<Entry> {
            let files: Vec<_> = paths.iter().map(|p| (p.to_string(), vec![1])).collect();
            parse(&manifest(&files)).unwrap()
        };
        let last = kit(&[
            OS_IMAGE,
            "GMHLFA.PAK",
            "GMHLFB.PAK",
            "GMHLFC.PAK",
            "rp-xash/engine.rpm",
            "RPIC0A.PAK",
        ]);
        let bare = kit(&[OS_IMAGE, "RPIC0A.PAK", "APVIDA.PAK"]);
        assert_eq!(lost(&last, &bare, &[]), ["GMHLF", "rp-xash"]);
        let why = refusal(&lost(&last, &bare, &[]));
        assert!(why.contains("xash-os"), "{why}");
        assert!(why.ends_with("--without GMHLF --without rp-xash"), "{why}");
        let named = ["GMHLF".to_string(), "rp-xash".to_string()];
        assert!(lost(&last, &bare, &named).is_empty());
        assert_eq!(lost(&last, &bare, &named[..1]), ["rp-xash"]);
        let words: Vec<String> = ["--without", "GMHLF", "--without", "rp-xash"]
            .map(String::from)
            .into();
        assert_eq!(without(&words).unwrap(), named);
        assert!(without(&words[..3]).is_err() && without(&words[1..2]).is_err());
        let whole = kit(&[OS_IMAGE, "GMHLFA.PAK", "rp-xash/new.rpm", "RPIC0A.PAK"]);
        assert!(lost(&last, &whole, &[]).is_empty());
    }

    #[test]
    fn a_boot_file_unlike_the_kit_s_is_named_and_a_matching_card_passes() {
        let at = std::env::temp_dir().join(format!("rp-osbuild-boot-{}", std::process::id()));
        let (kit, card) = (at.join("kit"), at.join("card"));
        std::fs::create_dir_all(kit.join("loader")).unwrap();
        std::fs::create_dir_all(&card).unwrap();
        let files = [
            ("loader/retropane.bin", "retropane.bin"),
            ("haret.exe", "haret.exe"),
        ];
        std::fs::write(kit.join("loader/retropane.bin"), b"new loader").unwrap();
        std::fs::write(kit.join("haret.exe"), b"haret").unwrap();
        std::fs::write(card.join("haret.exe"), b"haret").unwrap();
        // Missing, then older, then this build's.
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["missing boot file: retropane.bin"]
        );
        std::fs::write(card.join("retropane.bin"), b"old loader").unwrap();
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["boot file not this build's: retropane.bin"]
        );
        std::fs::write(card.join("retropane.bin"), b"new loader").unwrap();
        assert!(boot_files(&kit, &card, &files).is_empty());
        // A kit without the file is said, never passed.
        std::fs::remove_file(kit.join("haret.exe")).unwrap();
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["no SD kit file haret.exe: run `cargo xtask sdkit`"]
        );
        let _ = std::fs::remove_dir_all(&at);
    }
}
