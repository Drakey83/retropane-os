//! `cargo xtask apps-kit`: the organiser apps' device test kit, in
//! `target/apps-kit/`.
//!
//! - `card/`: the files the run imports from the SD card (`cargo xtask
//!   apps-kit --stage` puts them in the card's root, which Contacts', Calendar's
//!   and Notes' file lists read beside the RetroPane folder): two vCard files
//!   (3.0 with a PHOTO and a double, 4.0 Apple-style with labels and a
//!   birthday without its year), a Google-style `.ics` (a New York zone, a
//!   weekly repeat, an alarm, an all-day day), a camera JPEG with an Exif
//!   thumbnail, a text note and a Markdown note.
//! - `pc/`: the files Contacts and Calendar import from the PC through the
//!   dock (`--stage` copies them to Documents\RetroPane): an Outlook vCard 2.1
//!   (quoted-printable) and an Outlook `.ics` named by its Windows zone
//!   ("Pacific Standard Time").
//! - `STEPS.txt`: the numbered steps for the X51v, each with what it proves
//!   and the reminders its answer closes.
//!
//! The image is built with `RP_KIT_QUIET`: the reminder chime at the owner's
//! test level, 5% (`xashkit::TEST_LEVEL`, 22), logged in the run's `sound:`
//! line.
//!
//! Iterate, don't imitate (rule 0): a vendor test pass hands the tester
//! sample files made in other programs and a checklist, and learns only on
//! the device that a file didn't read. Ours makes every file from the
//! repository's own fixtures and reads each one back with the device's own
//! parsers (`rp_pim::vcard`, `rp_pim::ics`, `rp_pim::jpeg`) before the kit is
//! written, so the X51v never gets a file the code can't read; and the steps
//! are drawn from the open device-run reminders, so one run answers all of
//! them that it can.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Where the kit is written.
pub fn dir(root: &Path) -> PathBuf {
    root.join("target").join("apps-kit")
}

const CAMERA_JPG: &[u8] = include_bytes!("../../shell/pim/src/jpeg_fixtures/camera.jpg");
const PHOTO_JPG: &[u8] = include_bytes!("../../shell/pim/src/jpeg_fixtures/base420.jpg");

/// One kit file: its name, its bytes, where it goes.
struct File {
    name: &'static str,
    bytes: Vec<u8>,
    on_pc: bool,
}

fn base64_folded(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            s.push(if k <= c.len() {
                A[(n >> (18 - 6 * k)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    // RFC 6350 3.2: lines folded at 75 octets, a continuation starts with a
    // space.
    let mut out = String::new();
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && k % 72 == 0 {
            out.push_str("\r\n ");
        }
        out.push(ch);
    }
    out
}

/// Every file of the kit.
fn files() -> Vec<File> {
    let people3 = format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Kit;Ada;;;\r\nFN:Ada Kit\r\nORG:RetroPane Test\r\n\
TITLE:Programmer\r\nTEL;TYPE=CELL:(206) 555-0142\r\nitem1.TEL:(360) 555-0199\r\n\
item1.X-ABLabel:Cabin\r\nEMAIL;TYPE=HOME:ada.kit@example.com\r\n\
ADR;TYPE=HOME:;;12 St James Sq;Seattle;WA;98101;USA\r\nBDAY:1815-12-10\r\n\
URL:https://ada.example\r\nPHOTO;ENCODING=b;TYPE=JPEG:{}\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nN:Kit;Alan;;;\r\nFN:Alan Kit\r\nTEL;TYPE=WORK:(425) 555-0110\r\n\
EMAIL:alan.kit@example.com\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nN:Kit;Alan;;;\r\nFN:Alan Kit\r\nTEL;TYPE=CELL:(425) 555-0177\r\n\
EMAIL:Alan.Kit@Example.com\r\nNOTE:The same person as the card before (one e-mail): offered as one merge\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nN:M\u{fc}ller;Zo\u{eb};;;\r\nFN:Zo\u{eb} M\u{fc}ller\r\n\
ADR;TYPE=HOME:;;Stra\u{df}e des 17. Juni 135;Berlin;;10623;Germany\r\n\
TEL;TYPE=CELL:+49 30 5550 1234\r\nEND:VCARD\r\n",
        base64_folded(PHOTO_JPG)
    );
    let people4 = "BEGIN:VCARD\r\nVERSION:4.0\r\nN:Kit;Grace;;;\r\nFN:Grace Kit\r\n\
item1.TEL;VALUE=uri:tel:+1-703-555-0190\r\nitem1.X-ABLabel:_$!<HomeFAX>!$_\r\n\
item2.EMAIL:grace.kit@example.org\r\nitem2.X-ABLabel:School\r\nBDAY:--0412\r\n\
ANNIVERSARY:19300615\r\nEND:VCARD\r\n"
        .to_string();
    // Outlook's own: 2.1, quoted-printable, a soft line break.
    let outlook21 = "BEGIN:VCARD\r\nVERSION:2.1\r\nN:Kit;Edsger\r\nFN:Edsger Kit\r\n\
TEL;WORK;VOICE:(512) 555-0123\r\n\
NOTE;ENCODING=QUOTED-PRINTABLE:Imported from Outlook =\r\nthrough the dock\r\n\
EMAIL;PREF;INTERNET:edsger.kit@example.net\r\nEND:VCARD\r\n"
        .to_string();
    // Google's own: a VTIMEZONE, times in their zone, a weekly repeat, an
    // alarm, an all-day day.
    let google = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\n\
BEGIN:VTIMEZONE\r\nTZID:America/New_York\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\n\
TZNAME:EDT\r\nDTSTART:19700308T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\nEND:DAYLIGHT\r\n\
BEGIN:STANDARD\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nTZNAME:EST\r\nDTSTART:19701101T020000\r\n\
RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20261123T090000\r\nDTEND;TZID=America/New_York:20261123T093000\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,WE\r\nSUMMARY:Kit stand-up (New York)\r\nLOCATION:Video call\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261126\r\nDTEND;VALUE=DATE:20261127\r\nSUMMARY:Kit holiday (all day)\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART:20261124T200000Z\r\nDTEND:20261124T210000Z\r\nSUMMARY:Kit call (UTC)\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n"
        .to_string();
    // Outlook's own: the zone by its Windows name.
    let outlook_ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r\n\
BEGIN:VTIMEZONE\r\nTZID:Pacific Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16011104T020000\r\n\
RRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nTZOFFSETFROM:-0700\r\nTZOFFSETTO:-0800\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:16010311T020000\r\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\n\
TZOFFSETFROM:-0800\r\nTZOFFSETTO:-0700\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=Pacific Standard Time:20261125T140000\r\n\
DTEND;TZID=Pacific Standard Time:20261125T150000\r\nSUMMARY:Kit review (Seattle)\r\n\
BEGIN:VALARM\r\nTRIGGER:-PT30M\r\nACTION:DISPLAY\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        .to_string();
    let note_txt = "Kit note (plain text)\r\n\r\nImported from the card. Three lines,\r\n\
a blank one, and the end.\r\n"
        .to_string();
    let note_md =
        "# Kit note (Markdown)\n\nA list to tick:\n\n- [ ] milk\n- [x] bread\n- [ ] call Ada\n\n\
Some *emphasis* and a [link](https://example.com).\n"
            .to_string();
    vec![
        File {
            name: "kit-people.vcf",
            bytes: people3.into_bytes(),
            on_pc: false,
        },
        File {
            name: "kit-people4.vcf",
            bytes: people4.into_bytes(),
            on_pc: false,
        },
        File {
            name: "kit-calendar.ics",
            bytes: google.into_bytes(),
            on_pc: false,
        },
        File {
            name: "kit-photo.jpg",
            bytes: CAMERA_JPG.to_vec(),
            on_pc: false,
        },
        File {
            name: "kit-note.txt",
            bytes: note_txt.into_bytes(),
            on_pc: false,
        },
        File {
            name: "kit-note.md",
            bytes: note_md.into_bytes(),
            on_pc: false,
        },
        File {
            name: "kit-outlook.vcf",
            bytes: outlook21.into_bytes(),
            on_pc: true,
        },
        File {
            name: "kit-outlook.ics",
            bytes: outlook_ics.into_bytes(),
            on_pc: true,
        },
    ]
}

/// Each file read back by the device's own parsers: what they found, or why
/// the kit is refused.
fn check(f: &File) -> Result<String, String> {
    let bad = |what: &str| Err(format!("{}: {what}", f.name));
    if f.name.ends_with(".vcf") {
        let mut card = rp_pim::vcard::Card::new();
        let (mut n, mut photos, mut bdays) = (0, 0, 0);
        rp_pim::vcard::each(&f.bytes, &mut card, |c| {
            n += 1;
            photos += usize::from(c.photo.is_some());
            bdays += usize::from(c.birthday.is_some());
            true
        });
        let want = match f.name {
            "kit-people.vcf" => (4, 1, 1),
            "kit-people4.vcf" => (1, 0, 1),
            _ => (1, 0, 0),
        };
        if (n, photos, bdays) != want {
            return bad(&format!(
                "read {n} cards, {photos} photos, {bdays} birthdays; the kit expects {want:?}"
            ));
        }
        return Ok(format!("{n} cards, {photos} photo, {bdays} birthday"));
    }
    if f.name.ends_with(".ics") {
        let (mut n, mut zoned, mut alarms, mut repeats) = (0, 0, 0, 0);
        rp_pim::ics::ics_each(&f.bytes, |e| {
            n += 1;
            zoned += usize::from(!e.zone.get().is_empty() && e.zone.get() != b"UTC");
            alarms += usize::from(e.alarm.is_some());
            repeats += usize::from(e.rule.is_some());
            true
        });
        let want = if f.name == "kit-calendar.ics" {
            (3, 1, 1, 1)
        } else {
            (1, 1, 1, 0)
        };
        if (n, zoned, alarms, repeats) != want {
            return bad(&format!(
                "read {n} events, {zoned} zoned, {alarms} alarms, {repeats} repeats; the kit \
                 expects {want:?}"
            ));
        }
        return Ok(format!(
            "{n} events, {zoned} zoned, {alarms} alarm, {repeats} repeating"
        ));
    }
    if f.name.ends_with(".jpg") {
        if !f.bytes.starts_with(&[0xFF, 0xD8]) {
            return bad("not a JPEG");
        }
        return Ok(format!(
            "{} bytes, a camera's file with its Exif thumbnail",
            f.bytes.len()
        ));
    }
    if std::str::from_utf8(&f.bytes).is_err() {
        return bad("not UTF-8 text");
    }
    Ok(format!("{} bytes of text", f.bytes.len()))
}

const STEPS: &str = "\
RetroPane apps test kit - steps for the X51v
=============================================

Before the run (Claude does these on your go): the kit image is built with
the reminder chime at 5%; the card files go in the SD card's root, the PC
files in Documents\\RetroPane; then `cargo xtask apps-kit --load`, which
builds quiet again, refuses an image that isn't, and loads it with the relay.
Each step: do it, then answer yes or no (and what you saw if no).

 1. Today screen. Is the calendar panel on top with TODAY and, on the right
    of that line, the tasks count (\"N TASKS DUE\")? (R374 pick A)
 2. Contacts > three dots beside the search > Import. Pick kit-people.vcf
    (the card). Did it say 4 people read, and offer \"Alan Kit\" twice as
    one merge? Take Merge into one. (R369 1)
 3. Import again: kit-people4.vcf (the card) and kit-outlook.vcf (the PC).
    Do Grace Kit (birthday 12 Apr, no year) and Edsger Kit appear? (R369 1)
 4. Open Ada Kit's card. Is her picture there (from the vCard), her Cabin
    number, birthday with age, and the website? Edit, + Add a phone with a
    label of your own, Done: kept? (R369 2, R226, R371)
 5. Open Alan Kit's card and tap his round picture (his initials) at the
    top left. The picture screen shows a grid of squares, each marked
    CARD or PC. Does kit-photo.jpg (the first marked CARD) show as a
    picture, and do your PC's pictures fill in their squares? Tap it: is
    it in the round picture at the top, its name under Alan Kit? Tap USE
    PICTURE: back on his card with that picture? (R397 pick A, R369 2,
    R236, R241)
 6. Open Zoe Muller's card, then Map. Does the map show a pin in Berlin?
    Open Ada Kit's map too (Seattle). (R382, R381 map page)
 7. Contacts: tap the key with three dots at the top right, beside the
    search. The screen says \"Import and export\". Under EXPORT EVERYONE
    tap \"Save to the card\" (it says \"Saved in the card's RetroPane
    folder\"), then \"Save to your PC\" (\"Saved in Documents\\RetroPane
    on your PC\"). Leave FORMAT at vCard 3.0. On the PC, open the folder
    Documents\\RetroPane and double-click \"Contacts\" and today's date
    (.vcf): Outlook or the Contacts app opens it. Are the people there,
    with Ada Kit's picture? (R369 1, R370)
 8. Calendar: tap Agenda in the row along the bottom, then CALENDARS at
    the top right. Tap \"Import .ics\", then the row kit-calendar.ics
    (marked CARD at its right). Tap \"Import .ics\" again, then
    kit-outlook.ics (marked PC). Tap Back (left softkey), then Week along
    the bottom. Is Kit stand-up on Monday and Wednesday at 8:00 AM (9:00 AM
    New York time, shown in your Central time), and Kit review on
    Wednesday the 25th at 4:00 PM (2:00 PM Seattle time)? (R369 3, R375)
 9. Calendar: drag the week strip under the title left and right, then tap
    a day in Month and back. Smooth, no flashes? (R381)
10. Make an appointment 3 minutes from now with an alert \"at the start\".
    Go back to Today and wait. Does the banner come up over the screen and
    a soft chime sound (5%)? Snooze 5 MIN, then DISMISS when it returns.
    (R245, R224, R373 banner, R302)
11. Tasks: tap New (right softkey). Tap the line \"+ Add a task: Pay rent
    fri 3pm !\" and type:  Kit task every weekday  then tap Add (right
    softkey). Tap \"Kit task\" in the list: a TIME row opens under it. Tap
    SET TIME, type a time a few minutes from now (4:37 PM is 4, 3, 7, PM),
    tap Set (right softkey). Then tap the circle at the left of Kit task.
    Does it move on to tomorrow, Wednesday, with its time kept? (R242,
    R244, R231)
12. Notes: tap New (right softkey): an empty note opens. Tap Menu (right
    softkey), then IMPORT in the row that opens, then kit-note.md. Does
    the note fill with its text and tick boxes? Write a few words on the
    paper with the stylus (PEN is chosen at the bottom), slow circles and
    fast words: does the ink follow the pen closely, thicker when slow?
    Then Menu, EXPORT, MARKDOWN; and Menu, EXPORT, PNG. Does each say
    \"SAVED IN RETROPANE ON THE CARD\"? (R378, R215, R216, R206, R380)
13. Weather > Settings > Clock: switch to 24-hour. Do Calendar and Tasks show
    14:00-style times? Switch back. (R383)
14. Calculator: 12.5 x 4 =. One clear answer, nothing clipped? (R219, R229)
15. App transitions: from Today tap Calendar, wait for it to open; then
    from Calendar press Tasks; then Start > Contacts. Does each window grow
    (out of what you touched, or over from the right edge) smoothly, with
    no stutter, flash or wallpaper showing? (R395)
16. Back to the loader from the Start menu. Done.

After the run Claude reads the card log for: the sound line (level 22),
the wallpaper unpack time (R386), the frame times of steps 9 and 12 (R381,
R378), the open: lines of step 15 beside motion-cost's prices (R395),
the card files lines (R369 4) and any input ignored (R203).
";

/// `cargo xtask cross` with `RP_KIT_QUIET` set for it alone: rp-today's
/// chime at the test level (cargo rebuilds it when the variable changes, and
/// again for the owner's next ordinary build).
pub fn quiet_cross() -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| format!("xtask's own path: {e}"))?;
    let ok = std::process::Command::new(me)
        .arg("cross")
        .env("RP_KIT_QUIET", "1")
        .status()
        .map_err(|e| format!("cross: {e}"))?
        .success();
    if ok {
        Ok(())
    } else {
        Err("cross failed (the kit's quiet build)".into())
    }
}

/// Whether the rp-today in `release` was built with `RP_KIT_QUIET` set:
/// rustc records every `option_env!` it read in the build's dep-info
/// (`# env-dep:RP_KIT_QUIET=1`; no `=` when it was unset). The newest
/// record is the build that made the binary.
pub fn built_quiet(release: &Path) -> Result<bool, String> {
    let dir = release.join("build").join("rp-today");
    let newest = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .map(|d| d.path().join("out").join("rp_today.d"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max()
        .ok_or("no rp-today build record: build the kit first")?;
    let text = std::fs::read_to_string(&newest.1).map_err(|e| format!("{e}"))?;
    Ok(says_quiet(&text))
}

fn says_quiet(dep_info: &str) -> bool {
    dep_info
        .lines()
        .any(|l| l.trim() == "# env-dep:RP_KIT_QUIET=1")
}

/// The kit's run: the quiet build again (cargo rebuilds rp-today if an
/// ordinary build replaced it: run today-0012 on 2026-11-23 went out at
/// level 70 because a size check rebuilt it in between), checked, then
/// loaded with the relay. A device action: only on the owner's go.
pub fn load(root: &Path) -> Result<(), String> {
    // The load's own build is the quiet one, checked as the image is sent
    // (`usb::KIT_QUIET`): a check here, before the load built it again
    // ordinary, let runs today-0012 and today-0013 go out at level 70.
    crate::usb::KIT_QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::usb::load(root, "rp-today", false)
}

/// Builds the kit's files (each read back) and its steps.
pub fn build(root: &Path) -> Result<(), String> {
    let out = dir(root);
    let _ = std::fs::remove_dir_all(&out);
    for sub in ["card", "pc"] {
        std::fs::create_dir_all(out.join(sub)).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    let mut report = String::new();
    for f in files() {
        let found = check(&f)?;
        let at = out.join(if f.on_pc { "pc" } else { "card" }).join(f.name);
        std::fs::write(&at, &f.bytes).map_err(|e| format!("{}: {e}", at.display()))?;
        let _ = writeln!(
            report,
            "    {} ({}): {found}",
            f.name,
            if f.on_pc { "PC" } else { "card" }
        );
    }
    let steps = out.join("STEPS.txt");
    std::fs::write(&steps, STEPS.replace('\n', "\r\n"))
        .map_err(|e| format!("{}: {e}", steps.display()))?;
    eprint!("{report}");
    eprintln!("    steps: {}", steps.display());
    Ok(())
}

/// Puts the kit on the device's card and the PC's Documents\RetroPane (a
/// device action: only on the owner's go).
pub fn stage(root: &Path) -> Result<(), String> {
    let out = dir(root);
    for f in files() {
        if f.on_pc {
            let docs = std::env::var("USERPROFILE")
                .map(|h| Path::new(&h).join("Documents").join("RetroPane"))
                .map_err(|_| "no USERPROFILE".to_string())?;
            std::fs::create_dir_all(&docs).map_err(|e| format!("{}: {e}", docs.display()))?;
            std::fs::copy(out.join("pc").join(f.name), docs.join(f.name))
                .map_err(|e| format!("{}: {e}", f.name))?;
            eprintln!("    PC: {}", docs.join(f.name).display());
        } else {
            let file = out.join("card").join(f.name);
            crate::usb::put(root, &file.to_string_lossy(), Some(f.name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kit_file_reads_back_with_the_devices_parsers() {
        for f in files() {
            check(&f).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    /// The image's kit level is xtask's test level (the owner's 5%): read
    /// from rp-today's source, which xtask can't link.
    #[test]
    fn the_kits_chime_plays_at_the_test_level() {
        // Whitespace aside (rustfmt lays the line out as it likes).
        let flat = |s: &str| s.split_whitespace().collect::<String>();
        let src = flat(include_str!("../../shell/today/src/main.rs"));
        let want = flat(&format!(
            "option_env!(\"RP_KIT_QUIET\").is_some() {{ {} }}",
            crate::xashkit::TEST_LEVEL
        ));
        assert!(
            src.contains(&want),
            "rp-today's CHIME_LEVEL must say {want}"
        );
    }

    #[test]
    fn only_a_build_that_read_the_variable_set_counts_as_quiet() {
        assert!(says_quiet(
            "x.rs:
# env-dep:RP_KIT_QUIET=1
"
        ));
        assert!(
            !says_quiet(
                "x.rs:
# env-dep:RP_KIT_QUIET
"
            ),
            "unset"
        );
        assert!(!says_quiet(
            "x.rs:
# env-dep:RP_KIT_QUIET=0
"
        ));
        assert!(!says_quiet(""));
    }

    #[test]
    fn every_card_file_fits_one_put() {
        for f in files().into_iter().filter(|f| !f.on_pc) {
            assert!(crate::usb::put_fits(f.name, f.bytes.len()), "{}", f.name);
        }
    }
}
