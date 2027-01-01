//! `cargo xtask emu-files` (R1352, ADR-0045): File Explorer on the image in
//! the emulator, both cards in, by the stylus and the D-pad: folders gone
//! into and out of, sorted, picked, two panes, a file opened in each app
//! that takes one, the CF card pulled under it. Once by day and once by
//! night, so in both looks.
//!
//! Built with `RP_FILE_WRITES=1` it runs the changes instead: a folder copied
//! to the CF card, one moved, one made, one deleted, and both card images read
//! afterwards.
//!
//! With `RP_FILES_DESK=1` it starts on Classic's desktop instead: a file held
//! in File Explorer and sent there, its icon tapped, then deleted (rule 20).
//!
//! Its screens are kept to be looked at (`target/emu-files`); what the run
//! itself holds to is the image's own log: each folder read, each file at
//! its app, nothing crashed. How fast it is only the X51v says.

use super::apps::{Hands, NOON, card_parts};
use super::game::ram_log;
use super::happy::{at_rest, card, song_long, tap, until};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_draw::Rect;
use rp_shell::{Input, Key, Shell};

/// The list's row `i` on the page (One list), at its name.
const fn row(i: u16) -> Rect {
    Rect::new(120, 185 + 32 * i, 100, 32)
}

/// Its check box.
const fn check_box(i: u16) -> Rect {
    Rect::new(20, 185 + 32 * i, 24, 32)
}

/// A place's key along the top (1 SD, 2 CF: the two that have files yet).
fn place(k: usize) -> Rect {
    rp_app_files::place_key(2, k - 1)
}

/// The foot's tab `k` (One list, Two panes, Search).
fn tab(k: usize) -> Rect {
    rp_app::kit::foot_tab(3, k)
}

/// The page's places, for the walk made of them (`cargo xtask files-replay`).
pub const fn files_row(i: u16) -> Rect {
    row(i)
}
/// A row's check box.
pub const fn files_box(i: u16) -> Rect {
    check_box(i)
}
/// A place's key.
pub fn files_place(k: usize) -> Rect {
    place(k)
}
/// A key under the list.
pub fn files_tool(n: usize, k: usize) -> Rect {
    tool(n, k)
}

/// The folder the walk changes, on the card.
const TEST: &str = "0 RP test";

/// What the walk's folder `1 from` has: small files, an empty one, one of
/// 3 MB that spans many clusters, a folder in it.
fn test_files() -> Vec<(String, Vec<u8>)> {
    let mut x = 0x2545_F491u32;
    let mut some = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    };
    let mut all: Vec<_> = (0..20)
        .map(|i| (format!("item {i:02}.bin"), some(997 * i)))
        .collect();
    all.push(("large.bin".into(), some(3_000_017)));
    all.push(("inner/list.txt".into(), LIST.to_vec()));
    all
}

/// `cargo xtask files-replay`: the walk's folder, made under `target` to be
/// put on the card; the installer (`RP_FILES_CAB`) in it.
pub fn files_test_folder(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join("target").join("files-test").join(TEST);
    let e = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir.join("1 from/inner")).map_err(e)?;
    std::fs::create_dir_all(dir.join("2 to")).map_err(e)?;
    for (name, data) in test_files() {
        std::fs::write(dir.join("1 from").join(name), data).map_err(e)?;
    }
    let cab = installer().ok_or("files-replay: an installer is needed (RP_FILES_CAB)")?;
    std::fs::copy(&cab, dir.join("a program.cab")).map_err(e)?;
    Ok(dir)
}

/// `cargo xtask emu-files-walk <image>`: the very image the X51v is to have,
/// its walk played in the emulator first, and the card read after it.
pub fn files_walk(root: &Path, image: Option<&str>) -> Result<(), String> {
    let image = image.ok_or("emu-files-walk <image.bin>")?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    let payload = std::fs::read(image).map_err(|e| format!("{image}: {e}"))?;
    let sd = scratch(root, "files-walk-card.img")?;
    card(root, &sd, &[])?;
    let put = |to: &Path, path: &str, data: &[u8]| super::loader::card_put(to, path, data, "files");
    for (name, data) in test_files() {
        put(&sd, &format!("{TEST}/1 from/{name}"), &data)?;
    }
    put(&sd, &format!("{TEST}/2 to/here.txt"), LIST)?;
    let cab = installer().ok_or("emu-files-walk: an installer is needed (RP_FILES_CAB)")?;
    let cab = std::fs::read(&cab).map_err(|e| format!("{}: {e}", cab.display()))?;
    put(&sd, &format!("{TEST}/a program.cab"), &cab)?;
    let out = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(900),
        },
    )?;
    let log = out.rsplit_once("RPL LOG").map_or(&out[..], |(_, l)| l);
    std::fs::write(scratch(root, "files-walk-runlog.txt")?, log).map_err(|e| e.to_string())?;
    for l in log.lines().filter(|l| l.contains("files: ")) {
        eprintln!("    files: {}", l.trim());
    }
    if crashed(log) {
        return Err("files: the image crashed".into());
    }
    let data = std::fs::read(&sd).map_err(|e| e.to_string())?;
    let mut vol =
        rp_fat::AnyVolume::mount(super::card::Disk(data), rp_fat::format::PARTITION_START)
            .map_err(|e| format!("card image: {}", e.name()))?;
    let mut read = |name: &str| {
        let mut out = Vec::new();
        vol.read_range(name, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
            out.extend_from_slice(b);
        })
        .is_ok()
        .then_some(out)
    };
    for (name, data) in test_files() {
        if read(&format!("{TEST}/as/1 from/{name}")).as_ref() != Some(&data) {
            return Err(format!(
                "files: {name} isn't where it was moved, or not whole"
            ));
        }
        for gone in ["1 from", "2 to/1 from"] {
            if read(&format!("{TEST}/{gone}/{name}")).is_some() {
                return Err(format!("files: {name} is still in {gone}"));
            }
        }
    }
    for (name, n) in installed(&sd)? {
        eprintln!("    files: installed: {name}, {n} bytes");
    }
    eprintln!("    files: the walk left the card as it should be (emulator)");
    Ok(())
}

const LIST: &[u8] = b"Milk\r\nTea\r\n- [ ] Bread\r\n";
const PEOPLE: &[u8] = b"BEGIN:VCARD\r\nVERSION:2.1\r\nN:Example;Ada\r\nFN:Ada Example\r\nTEL;CELL:555-0100\r\nEND:VCARD\r\n";
const DATES: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:one\r\nSUMMARY:Picnic\r\nDTSTART:20240106T120000\r\nDTEND:20240106T130000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// A key under the list: `k` of `n`.
fn tool(n: usize, k: usize) -> Rect {
    rp_app::kit::chip(Rect::new(rp_app::MARGIN, 512, rp_app::WIDE, 36), n, k)
}

/// Whether the build may change a card (`RP_FILE_WRITES=1`, never a kit's):
/// the run is then the changes', and the cards are read after it.
fn writes() -> bool {
    std::env::var_os("RP_FILE_WRITES").is_some()
}

/// A program's installer to try (`RP_FILES_CAB`, a real one on this PC): the
/// run is then its own: tapped, installed, installed over, stopped half way,
/// and its program tapped. The card is read after it.
fn installer() -> Option<PathBuf> {
    std::env::var_os("RP_FILES_CAB").map(PathBuf::from)
}

/// The files under `Program Files` on the SD card, and their bytes.
fn installed(sd: &Path) -> Result<Vec<(String, u64)>, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol =
        rp_fat::AnyVolume::mount(super::card::Disk(data), rp_fat::format::PARTITION_START)
            .map_err(|e| format!("card image: {}", e.name()))?;
    let (mut folders, mut files) = (vec!["Program Files".to_string()], Vec::new());
    while let Some(dir) = folders.pop() {
        vol.for_each_found(&dir, &mut |name, folder, at| {
            let path = format!("{dir}/{}", String::from_utf8_lossy(name));
            if folder {
                folders.push(path);
            } else {
                files.push((path, at.size));
            }
        })
        .map_err(|e| format!("{dir}: {}", e.name()))?;
    }
    files.sort();
    Ok(files)
}

/// What the changes left on the two cards, read off their images.
fn changed(sd: &Path, cf: &Path) -> Result<(), String> {
    let has = |card: &Path, name: &str| -> Result<Option<Vec<u8>>, String> {
        let data = std::fs::read(card).map_err(|e| format!("{}: {e}", card.display()))?;
        let mut vol =
            rp_fat::AnyVolume::mount(super::card::Disk(data), rp_fat::format::PARTITION_START)
                .map_err(|e| format!("card image: {}", e.name()))?;
        let mut out = Vec::new();
        let r = vol.read_range(name, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
            out.extend_from_slice(b);
        });
        Ok(r.is_ok().then_some(out))
    };
    let mut want = vec![
        (cf, "0 Tests/list.txt".to_string(), Some(LIST.to_vec())),
        (cf, "0 Tests/people.vcf".into(), Some(PEOPLE.to_vec())),
        (cf, "1 More/Trips/plan.txt".into(), Some(LIST.to_vec())),
        (sd, "1 More/Trips/plan.txt".into(), Some(LIST.to_vec())),
        (sd, "0 Tests/list.txt".into(), None),
        (cf, "Backup/old list.txt".into(), None),
    ];
    for i in 0..60 {
        let name = format!("1 More/item {i:02}.txt");
        want.push((cf, name, Some(vec![b'x'; 10 * i])));
    }
    for (card, name, is) in want {
        if has(card, &name)? != is {
            return Err(format!(
                "files: {name} is not on {} as it should be",
                card.display()
            ));
        }
    }
    eprintln!("    files: both cards hold what the changes should have left");
    Ok(())
}

/// Whether the walk is the desktop's.
fn desk() -> bool {
    std::env::var_os("RP_FILES_DESK").is_some()
}

/// Card image `sd` set to Classic's desktop.
fn on_classic(sd: &Path) -> Result<(), String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let (mut disk, start) = (super::card::Disk(data), rp_fat::format::PARTITION_START);
    let (mut kept, _) = rp_today::syscard::open(&mut disk, start, &mut [0u8; 4096], 0)
        .map_err(|e| format!("files: the card's settings file: {e}"))?;
    let sys = rp_app::system::System {
        desktop: rp_app::system::Desktop::Classic,
        ..rp_app::system::System::DEFAULT
    };
    rp_today::syscard::save(&mut disk, &mut kept, &sys, &rp_today::syscard::Desk::NONE)
        .map_err(|e| format!("files: the card's settings: {e}"))?;
    std::fs::write(sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))
}

/// The run in one look.
fn look(root: &Path, loader: &Path, night: bool) -> Result<(), String> {
    let look = if night { "dark" } else { "light" };
    let sd = scratch(root, "files-card.img")?;
    card(root, &sd, &[])?;
    let put = |to: &Path, path: &str, data: &[u8]| super::loader::card_put(to, path, data, "files");
    if night {
        for (name, part) in card_parts("RPTIM", &rp_today::clock::card_time(NOON + 11 * 60, 0)) {
            put(&sd, &name, &part)?;
        }
    }
    // (rows 0 and 1 of the card's root)
    let song = song_long("Tones", 1, &[], 4);
    for (path, data) in [
        ("0 Tests/dates.ics", DATES),
        ("0 Tests/film.avi", super::videos::AVI),
        ("0 Tests/list.txt", LIST),
        ("0 Tests/people.vcf", PEOPLE),
        ("0 Tests/picture.jpg", b"no picture"),
        ("0 Tests/song.mp3", b"no song"),
        ("1 More/Trips/plan.txt", LIST),
        ("Music/tone.mp3", &song[..]),
    ] {
        put(&sd, path, data)?;
    }
    if let Some(cab) = installer() {
        let b = std::fs::read(&cab).map_err(|e| format!("{}: {e}", cab.display()))?;
        put(&sd, "0 Tests/a program.cab", &b)?;
        // (what runs it once it is installed and opened)
        let pe = crate::arm_release(root).join("rp-ce.pe");
        let pe = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        let stem = rp_today::program::OLD_STEM;
        for (name, part) in card_parts(&String::from_utf8_lossy(&stem), &pe) {
            put(&sd, &name, &part)?;
        }
    }
    for i in 0..60 {
        put(&sd, &format!("1 More/item {i:02}.txt"), &vec![b'x'; 10 * i])?;
    }
    if desk() {
        on_classic(&sd)?;
    }
    let cf = scratch(root, "files-cf.img")?;
    super::card::cardlog_card(&cf, b"the CF card", 0)?;
    put(&cf, "Backup/old list.txt", LIST)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let shots = root.join("target").join("emu-files");
    std::fs::create_dir_all(&shots).map_err(|e| e.to_string())?;
    let shot = |name: &str| -> Result<(), String> {
        let rgb = hands.dump(name)?;
        let png = crate::ui_preview::png_rgb(rp_today::W as u32, rp_today::H as u32, &rgb);
        std::fs::write(shots.join(format!("{look}-{name}.png")), png).map_err(|e| e.to_string())
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, "files-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let q = &mut qmp;
        // `r` tapped, the screen kept as `name` when it has come to rest.
        let tapped = |q: &mut crate::screen::Qmp, r: Rect, name: &str| -> Result<(), String> {
            hands.play(q, &tap(r))?;
            hands.hold(1500)?;
            shot(name)
        };
        let key = |q: &mut crate::screen::Qmp, k: Key, name: &str| -> Result<(), String> {
            hands.play(q, &[Input::Key(k)])?;
            hands.hold(700)?;
            shot(name)
        };
        let has = |what: &str| until(&hands, 30, what, &|l| l.contains(what)).map(|_| ());
        let open = |q: &mut crate::screen::Qmp| -> Result<(), String> {
            hands.play(q, &tap(rp_shell::START))?;
            hands.hold(500)?;
            hands.play(q, &tap(Shell::menu_entry(Shell::menu_row("File Explorer"))))?;
            hands.hold(3000)
        };
        let back = Rect::new(0, rp_today::H as u16 - 40, 160, 40);
        if desk() {
            // (the first icon's place: the weather and the music over it)
            let first = Rect::new(0, 36 + 3 * 94, 120, 94);
            let held = |q: &mut crate::screen::Qmp, r: Rect, name: &str| -> Result<(), String> {
                let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
                hands.play(q, &[Input::PenDown { x, y }])?;
                hands.hold(900)?;
                hands.play(q, &[Input::PenUp { x, y }])?;
                hands.hold(900)?;
                shot(name)
            };
            let deleted = |q: &mut crate::screen::Qmp, name: &str| -> Result<(), String> {
                held(q, first, &format!("{name}-menu"))?;
                hands.play(q, &[Input::Key(Key::Down); 4])?;
                hands.hold(500)?;
                key(q, Key::Enter, name)
            };
            deleted(q, "80-calendar")?;
            // (Edit Today, Add icons, From File Explorer)
            tapped(
                q,
                Rect::new(320, rp_today::H as u16 - 40, 160, 40),
                "81-edit",
            )?;
            key(q, Key::Enter, "81-add")?;
            key(q, Key::Enter, "81-files")?;
            has("files: a folder of card 0")?;
            hands.hold(2000)?;
            tapped(q, row(0), "82-tests")?;
            held(q, row(2), "83-held")?;
            key(q, Key::Enter, "84-sent")?;
            has("desktop: 1 things sent to it")?;
            hands.hold(1500)?;
            shot("84-said")?;
            hands.play(q, &[Input::Key(Key::Home)])?;
            hands.hold(3000)?;
            shot("85-icon")?;
            tapped(q, first, "86-opened")?;
            has("files: handed to Notes")?;
            hands.hold(3000)?;
            shot("86-notes")?;
            hands.play(q, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            deleted(q, "87-deleted")?;
            has("desktop: 0 things sent to it")?;
            hands.hold(1500)?;
            return shot("88-end");
        }
        open(q)?;
        has("program: File Explorer read in")?;
        has("files: a folder of card 0")?;
        shot("01-sd")?;
        if installer().is_some() {
            let go = rp_app_install::GO;
            let tests = |q: &mut crate::screen::Qmp| -> Result<(), String> {
                tapped(q, place(1), "70-root")?;
                tapped(q, row(0), "71-tests")
            };
            tests(q)?;
            let done = |n: usize| {
                let line = "files: an install: done";
                until(&hands, 60, line, &|l| l.matches(line).count() == n).map(|_| ())
            };
            for (name, n) in [
                ("stopped", 0),
                ("installed", 1),
                ("over", 2),
                ("removed", 0),
                ("opened", 3),
            ] {
                tapped(q, row(0), &format!("72-{name}-asked"))?;
                has("files: handed to Installer")?;
                hands.hold(4000)?;
                shot(&format!("73-{name}-ready"))?;
                // (stopped first, while nothing of it is there: all it had
                // put on the card is taken off again, and the next one finds
                // the place empty)
                if name == "stopped" {
                    hands.play(q, &tap(go))?;
                    hands.hold(600)?;
                    hands.play(q, &tap(go))?;
                    has("files: an install: taken back")?;
                    hands.hold(1500)?;
                    shot("76-stopped")?;
                } else if name == "removed" {
                    // (the shell's own question: kept first, then DELETE)
                    tapped(q, rp_app_install::REMOVE, "78-question")?;
                    key(q, Key::Enter, "78-kept")?;
                    tapped(q, rp_app_install::REMOVE, "78-question-again")?;
                    hands.hold(1500)?;
                    hands.play(q, &tap(rp_shell::delete_ask::key(0)))?;
                    has("files: an install: removed")?;
                    hands.hold(1500)?;
                    shot("79-removed")?;
                } else {
                    // (there already: the page says so before it is tapped, so
                    // one tap installs over it; a second one is Stop)
                    tapped(q, go, &format!("74-{name}-1"))?;
                    done(n)?;
                    hands.hold(1500)?;
                    shot(&format!("75-{name}-done"))?;
                }
                if name == "opened" {
                    // Open: the program itself, on the glass
                    hands.play(q, &tap(go))?;
                    // (what the program itself says is not in the log read here
                    // while Game Mode holds the RAM: its picture is the proof)
                    has("game: the old program Program Files/")?;
                    hands.hold(12_000)?;
                    return shot("77-opened");
                }
                hands.play(q, &[Input::Key(Key::Home)])?;
                hands.hold(1500)?;
                open(q)?;
                tests(q)?;
            }
            hands.play(q, &[Input::Key(Key::Home)])?;
            return hands.hold(1500);
        }
        if writes() {
            let ends = |what: &str| {
                let line = format!("files: a {what} ended: done");
                until(&hands, 240, &line, &|l| l.contains(&line)).map(|_| ())
            };
            tapped(q, check_box(1), "50-ticked")?;
            tapped(q, tool(5, 0), "51-carried")?;
            tapped(q, place(2), "52-cf")?;
            tapped(q, tool(2, 0), "53-copying")?;
            ends("copy")?;
            hands.hold(1500)?;
            shot("54-copied")?;
            tapped(q, place(1), "55-sd")?;
            tapped(q, check_box(0), "56-ticked")?;
            tapped(q, tool(5, 1), "57-carried")?;
            tapped(q, place(2), "58-cf")?;
            tapped(q, tool(2, 0), "59-moving")?;
            ends("move")?;
            hands.hold(1500)?;
            shot("60-moved")?;
            // (its keys: a, s, DONE)
            tapped(q, tool(5, 4), "61-new")?;
            tapped(q, Rect::new(30, 500, 10, 16), "62-a")?;
            tapped(q, Rect::new(78, 500, 10, 16), "63-s")?;
            tapped(q, Rect::new(410, 566, 20, 16), "64-made")?;
            ends("new folder")?;
            // (Backup, after 0 Tests and 1 More; "as" comes first of all but
            // the numbers)
            tapped(q, check_box(3), "65-ticked")?;
            tapped(q, tool(5, 3), "66-asked")?;
            // (the shell's own question: kept by the middle key, then DELETE)
            ends("count")?;
            hands.hold(1500)?;
            shot("66-question")?;
            key(q, Key::Enter, "66-kept")?;
            tapped(q, check_box(3), "66-ticked-again")?;
            tapped(q, tool(5, 3), "66-asked-again")?;
            hands.hold(3000)?;
            tapped(q, rp_shell::delete_ask::key(0), "67-deleting")?;
            ends("delete")?;
            hands.hold(1500)?;
            shot("68-deleted")?;
            hands.play(q, &[Input::Key(Key::Home)])?;
            return hands.hold(1500);
        }
        tapped(q, place(2), "02-cf")?;
        has("files: a folder of card 1")?;
        tapped(q, place(1), "05-sd-again")?;
        tapped(q, row(1), "06-folder")?;
        tapped(q, Rect::new(400, 160, 6, 20), "07-by-size")?;
        tapped(q, check_box(2), "08-picked")?;
        tapped(q, check_box(2), "09-let-go")?;
        tapped(q, back, "10-up")?;
        // The D-pad alone: down to the first folder, in, down, and out.
        for (k, n) in [
            (Key::Down, "11-down"),
            (Key::Down, "12-down"),
            (Key::Down, "13-down"),
            (Key::Down, "14-down"),
            (Key::Enter, "15-enter"),
        ] {
            key(q, k, n)?;
        }
        tapped(q, tab(1), "16-two-panes")?;
        tapped(q, tab(2), "17-search")?;
        tapped(q, tab(0), "18-one-list")?;
        // Each app's file: the app closed by Home, File Explorer again from
        // the card's root.
        for (i, app) in [
            (3, "Notes"),
            (4, "Contacts"),
            (1, "Calendar"),
            (2, "Videos"),
        ] {
            hands.play(q, &[Input::Key(Key::Home)])?;
            hands.hold(1500)?;
            open(q)?;
            tapped(q, place(1), "20-root")?;
            tapped(q, row(0), "21-tests")?;
            tapped(q, row(i - 1), &format!("22-{app}-soon"))?;
            has(&format!("files: handed to {app}"))?;
            has(&format!("program: {app} read in"))?;
            hands.hold(3000)?;
            shot(&format!("23-{app}"))?;
        }
        has("files: the film tapped is number Some(")?;
        // Back: File Explorer where it was.
        tapped(q, back, "24-back")?;
        hands.play(q, &[Input::Key(Key::Home)])?;
        hands.hold(1500)?;
        open(q)?;
        tapped(q, place(1), "25-root")?;
        tapped(q, row(0), "26-tests")?;
        tapped(q, row(4), "27-no-app")?;
        tapped(q, row(5), "28-not-in-music")?;
        has("files: handed to Music, its number None")?;
        tapped(q, back, "29-root")?;
        tapped(q, row(2), "30-music")?;
        tapped(q, row(0), "31-a-song")?;
        has("files: handed to Music, its number Some(")?;
        has("program: Music read in")?;
        hands.hold(3000)?;
        shot("32-music-app")?;
        // The CF card pulled with its folder up.
        hands.play(q, &[Input::Key(Key::Home)])?;
        hands.hold(1500)?;
        open(q)?;
        tapped(q, place(2), "33-cf")?;
        super::cards_lifted::switch("cfslot", true)?;
        has("CF slot: the card out")?;
        hands.hold(1500)?;
        shot("34-cf-out")?;
        super::cards_lifted::switch("cfslot", false)?;
        hands.hold(4000)?;
        shot("35-cf-back")?;
        hands.play(q, &[Input::Key(Key::Home)])?;
        hands.hold(1500)
    };
    let run = || -> Result<(), String> {
        let done = walk();
        if let Ok(l) = ram_log(root, hands.wsl) {
            *log.borrow_mut() = l;
        }
        done
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(["-icount", "shift=0"].map(String::from));
    args.extend([
        "-drive".to_string(),
        super::card::drive_arg(root, "ide", &cf)?,
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = boot(
        root,
        &Boot {
            image: loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    );
    let log = log.into_inner();
    let kept = emu_dir(root)?.join(format!("files-{look}-runlog.txt"));
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in log.lines().filter(|l| l.contains("files: ")) {
        eprintln!("    files: {}", l.trim());
    }
    if crashed(&log) {
        return Err(format!("files: the image crashed ({})", kept.display()));
    }
    ran.map_err(|e| format!("{e}\n(the log: {})", kept.display()))?;
    if installer().is_some() {
        for (path, n) in installed(&sd)? {
            eprintln!("    files: {n:>9} {path}");
        }
    }
    if writes() {
        changed(&sd, &cf)?;
    }
    eprintln!(
        "    files OK, {look} ({}, {})",
        shots.display(),
        kept.display()
    );
    Ok(())
}

/// The check, in both looks (`RP_FILES_LOOK=light` or `dark`: that one).
pub fn files(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let only = std::env::var("RP_FILES_LOOK").ok();
    for (name, night) in [("light", false), ("dark", true)] {
        if only.as_deref().is_none_or(|o| o == name) {
            look(root, &loader, night)?;
        }
    }
    Ok(())
}
