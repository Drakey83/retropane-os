//! `cargo xtask emu-apps`: the organiser's app programs (version 2,
//! docs/design/app-scope.md) on the image in the emulator.
//!
//! The card holds what `cargo xtask load` puts on the X51v's: the icon pack, the clock file,
//! and the eight programs as PE files (`APCAL`..., rp_today:program:PROGRAMS). The image is
//! driven through Start to each app in turn (Settings by its row, the ring's pages by Programs,
//! which opens them on Applications: R538): it reads the program's file, lays it out relocated
//! in its program slot, calls its entry and hosts it; each app's first screen is compared
//! pixel-exact with the PC's model, which opens the same program from its library
//! ([`model_program`]). Home between apps releases the one open. The run log must name each
//! program read and loaded.
//!
//! The card's clock is the previews' (noon, Monday 1 January 2024).

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::{Input, Key, Shell};
use rp_today::organiser;

/// The previews' clock in local minutes from 1970: 12:00 on Monday
/// 1 January 2024 (19,723 days). Every walk-through card's (apps, game,
/// happy): a run started at the PC's or the build's time crossed Auto's
/// night line mid-run in the evening and its look switch dropped the
/// faces a check waited on (emu-happy 2026-12-07, built 6:02 PM, dark at
/// 120,000 ms).
pub(crate) const NOON: i64 = 19_723 * 24 * 60 + 12 * 60;
/// How long a tap is held and the pause after it, in the image's time.
const HOLD_MS: u32 = 150;
const GAP_MS: u32 = 250;

/// The programs' crates, in `rp_today::program::PROGRAMS`' order.
const CRATES: [&str; rp_today::program::PROGRAMS.len()] = [
    "rp-app-calendar",
    "rp-app-contacts",
    "rp-app-tasks",
    "rp-app-notes",
    "rp-app-calculator",
    "rp-app-settings",
    "rp-app-home",
    "rp-app-wireless",
    // The full-screen Music app (R763).
    "rp-app-music",
    // The films on the cards (R1111).
    "rp-app-videos",
    // The PC and what syncs with it (R940).
    "rp-app-legacysync",
    // The cards' folders and files (R1352).
    "rp-app-files",
    "rp-app-install",
];
/// Modern's Start menu row (`shell/core` MENU) that opens each of
/// `rp_today::program::PROGRAMS`: the five organiser apps, Settings, and
/// Programs for the ring's pages (it opens them on Applications; they
/// have no row of their own).
/// Wireless has no row: it opens from Settings' Wi-Fi row, which
/// emu-happy taps (`happy.rs`).
const MENU_ROWS: [&str; 7] = [
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    "Calculator",
    "Settings",
    "Programs",
];

/// The card's size (a power of two, as QEMU wants). It was 8 MiB, then 16,
/// and both filled up: on 2026-12-28 no cluster of 3,828 was free after the
/// run (the log's 32 files 8 MiB, the apps 4, the organizer 2, Today's
/// pictures 1.3) and Notes' export was "the card is full", rightly.
const CARD_BYTES: usize = 64 * 1024 * 1024;

/// A card file's parts as the image reads them (`<stem>A.PAK`,..., and
/// an empty one after the last).
pub(crate) fn card_parts(stem: &str, data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = data
        .chunks(rp_today::PACK_PART)
        .enumerate()
        .map(|(p, c)| {
            (
                format!("{stem}{}.PAK", (b'A' + p as u8) as char),
                c.to_vec(),
            )
        })
        .collect();
    out.push((
        format!("{stem}{}.PAK", (b'A' + out.len() as u8) as char),
        Vec::new(),
    ));
    out
}

/// The card: the default icon pack, the clock, the eight programs and the
/// organiser's files (an empty store), `bytes` long (`emu-rec`'s is
/// bigger: it records onto it). Where its partition starts.
pub(crate) fn card(release: &Path, bytes: usize) -> Result<(Disk, u32), String> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let pack = today_output(release, "rp-icons0.pak").unwrap_or_default();
    if !pack.is_empty() {
        files.extend(card_parts("RPIC0", &pack));
    }
    files.extend(card_parts("RPTIM", &rp_today::clock::card_time(NOON, 0)));
    for (krate, (_, stem)) in CRATES.iter().zip(rp_today::program::PROGRAMS) {
        let pe = release.join(format!("{krate}.pe"));
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        files.extend(card_parts(&String::from_utf8_lossy(&stem), &bytes));
    }
    let entries: Vec<rp_fat::format::Entry> = files
        .iter()
        .map(|(name, data)| rp_fat::format::Entry { name, data })
        .collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (bytes / 512) as u32,
        sectors_per_cluster: 8,
        files: &entries,
        blocked_clusters: &[],
        ballast: 0,
    });
    let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
    let mut disk = Disk(img);
    organiser::find(&mut disk, start, &mut vec![0u8; 32 * 1024])
        .map_err(|e| format!("apps: the card's organiser files: {e}"))?;
    Ok((disk, start))
}

/// Pixels of an app's screen that differ, the title bar's clock left out
/// (the image's minutes pass).
fn app_differ(got: &[u8], want: &[u8]) -> usize {
    glass_differ(got, want, &[])
}

/// [`app_differ`] for a screen whose list the image's 3D core composes
/// with Aero glass in it (R536): under the lit backdrop's `pieces` the
/// image's pixel may be a step of RGB565 from the model's (the model
/// draws the list by the 2D engine; the same lit backdrop under the same
/// glass, blended and dithered by the other engine: the host test of the
/// two finds a pixel in ten a step apart, never more), and anything at a
/// corner's cut (`Piece::slack`, quality audit C110). Every other pixel
/// exactly, as before.
fn glass_differ(got: &[u8], want: &[u8], pieces: &[rp_graphics::compose::Piece]) -> usize {
    got.chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| {
            let (x, y) = ((i % rp_today::W) as u16, (i / rp_today::W) as u16);
            if a == b || rp_shell::TITLE_CLOCK.contains_point(x, y) {
                return false;
            }
            let slack = pieces
                .iter()
                .map(|p| p.slack(i32::from(x), i32::from(y)))
                .max()
                .unwrap_or(0);
            let step =
                a[0].abs_diff(b[0]) <= 8 && a[1].abs_diff(b[1]) <= 4 && a[2].abs_diff(b[2]) <= 8;
            !(slack == 2 || slack == 1 && step)
        })
        .count()
}

/// A new note's ink panel (Notes: the paper's x + 8, its first line's
/// y - 18; `rp_app::kit::INK_PIC` in size).
const INK_PANEL: rp_draw::Rect =
    rp_draw::Rect::new(16, 106, rp_app::kit::INK_PIC.0, rp_app::kit::INK_PIC.1);

/// Ink drawn through the emulator's touch screen lands a pixel or two from
/// the model's exact points (the real filter and calibration), so the ink
/// panel is compared by how much ink it holds (within a tenth), the rest
/// of the screen pixel for pixel ([`app_differ`]).
fn ink_differ(got: &[u8], want: &[u8]) -> usize {
    let ink = |px: &[u8]| {
        px.chunks(3)
            .enumerate()
            .filter(|(i, c)| {
                let (x, y) = ((i % rp_today::W) as u16, (i / rp_today::W) as u16);
                INK_PANEL.contains_point(x, y)
                    && u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]) < 300
            })
            .count()
    };
    let (g, w) = (ink(got), ink(want));
    let off = if g.abs_diff(w) * 10 > w.max(1) {
        g.abs_diff(w).max(1)
    } else {
        0
    };
    let outside = got
        .chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| {
            let (x, y) = ((i % rp_today::W) as u16, (i / rp_today::W) as u16);
            a != b && !rp_shell::TITLE_CLOCK.contains_point(x, y) && !INK_PANEL.contains_point(x, y)
        })
        .count();
    // No ink at all on either side proves nothing.
    outside + off + usize::from(w == 0)
}

/// What a run needs to tap the image and look at its screen.
pub(crate) struct Hands<'a> {
    pub(crate) root: &'a Path,
    pub(crate) wsl: bool,
}

impl Hands<'_> {
    pub(crate) fn dump(&self, name: &str) -> Result<Vec<u8>, String> {
        let shot = scratch(self.root, &format!("apps-{name}.ppm"))?;
        let guest = if self.wsl {
            to_wsl_path(&shot)
        } else {
            shot.display().to_string()
        };
        let _ = std::fs::remove_file(&shot);
        if self.wsl {
            self.dump_by_memory(&guest)?;
        } else {
            crate::screen::Monitor::connect(monitor_port())?.screendump(&guest, &shot)?;
        }
        let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
        Ok(img.rgb)
    }

    /// The screen into WSL's memory, then copied to `guest` once QEMU has
    /// let go of it. QEMU stands still while it writes a screen: 193 to
    /// 335 ms onto the Windows drive, 1 ms into memory. In 5 of a walk's
    /// 100 dumps the image's clock jumped by that long; the one jump inside
    /// a movement (249 ms) was its longest wait (248.5 ms), and the close
    /// was graded 24.5 fps for it (2026-12-26).
    fn dump_by_memory(&self, guest: &str) -> Result<(), String> {
        let mem = format!("/dev/shm/rp-dump-{}.ppm", monitor_port());
        let answer = crate::screen::Monitor::connect(monitor_port())?
            .query(&format!("screendump {mem} mbx2700g"))?;
        if !answer.trim().is_empty() {
            return Err(format!("QEMU screendump {mem}: {}", answer.trim()));
        }
        // (the pace the walks were made at: a dump took this long to settle)
        poll_pause(Duration::from_millis(200));
        let moved = std::process::Command::new("wsl.exe")
            .args(["-e", "mv", "-f", &mem, guest])
            .status()
            .map_err(|e| format!("wsl.exe: {e}"))?;
        if !moved.success() {
            return Err(format!("{mem} not moved to {guest}: {moved}"));
        }
        Ok(())
    }

    /// The screen as [`Self::dump`] reads it, with no settling wait
    /// (R620): QEMU's monitor answers `screendump` once the file is
    /// written, so the file is read as soon as it parses whole at the
    /// screen's size, tried again every 2 ms only while it doesn't (the
    /// general dump waits 200 ms for the file to stop growing, which a
    /// demo's 2,000 frames paid every frame).
    pub(crate) fn dump_now(&self, name: &str) -> Result<Vec<u8>, String> {
        let shot = scratch(self.root, &format!("apps-{name}.ppm"))?;
        let guest = if self.wsl {
            to_wsl_path(&shot)
        } else {
            shot.display().to_string()
        };
        let _ = std::fs::remove_file(&shot);
        let answer = crate::screen::Monitor::connect(monitor_port())?
            .query(&format!("screendump {guest} mbx2700g"))?;
        if !answer.trim().is_empty() {
            return Err(format!("QEMU screendump {guest}: {}", answer.trim()));
        }
        let want = rp_today::W * rp_today::H * 3;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(b) = std::fs::read(&shot)
                && let Ok(img) = crate::screen::parse_ppm(&b)
                && img.rgb.len() == want
            {
                return Ok(img.rgb);
            }
            if Instant::now() > deadline {
                return Err(format!("no whole screenshot at {}", shot.display()));
            }
            poll_pause(Duration::from_millis(2));
        }
    }

    pub(crate) fn hold(&self, ms: u32) -> Result<(), String> {
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            ms,
            "apps",
        )
    }

    /// A button pressed and let go, until the screen answers it, held in
    /// the PC's time (an idle image's clock moves only when it wakes).
    ///
    /// Pressed again only once the image has had both 4 s of the PC's time
    /// and 2 s of its own with no answer on the screen (R646, 2026-12-10:
    /// under load a press the image answered after the PC's 4 s was
    /// pressed a second time, and a second Calendar press turned
    /// Calendar's view; a slow image's time runs behind the PC's, so the
    /// PC's clock alone can't say the press went unseen).
    pub(crate) fn press_key(&self, qmp: &mut crate::screen::Qmp, code: &str) -> Result<(), String> {
        let before = self.dump("key")?;
        for _ in 0..4 {
            // (down for the image's own 120 ms: timed by a busy PC, one press
            // lasted past 500 ms of it, and the D-pad repeated, 2026-12-26)
            qmp.tap_key(code, 120)?;
            // The image's clock read over a connection of its own each
            // time: the monitor takes one client at a time, and the
            // screenshots need it between reads.
            let guest = || -> Result<u32, String> {
                let mut mon = crate::screen::Monitor::connect(monitor_port())?;
                super::audio::GuestClock::start(&mut mon, "apps: a button").map(|c| c.last)
            };
            let t0 = guest()?;
            let pc = Instant::now() + Duration::from_secs(4);
            loop {
                poll_pause(Duration::from_millis(150));
                if self.dump("key")? != before {
                    return self.hold(GAP_MS);
                }
                // 2 s of the image's own time: 6,500,000 ticks of OSCR0
                // (3.25 MHz), past its wrap
                if Instant::now() >= pc && guest()?.wrapping_sub(t0) >= 6_500_000 {
                    break;
                }
            }
        }
        Err(format!("apps: no answer on screen to the {code} button"))
    }

    /// The inputs as the stylus and the buttons.
    pub(crate) fn play(&self, qmp: &mut crate::screen::Qmp, steps: &[Input]) -> Result<(), String> {
        for step in steps {
            match *step {
                Input::PenDown { x, y } | Input::PenMove { x, y } => {
                    touch(qmp, &Action::TouchDown(x, y))?;
                    self.hold(HOLD_MS)?;
                }
                Input::PenUp { .. } => {
                    touch(qmp, &Action::TouchUp)?;
                    self.hold(GAP_MS)?;
                }
                Input::Key(Key::Home) => self.press_key(qmp, "f4")?,
                // The program buttons (docs/hw/keypad.md's emulator keys).
                Input::Key(Key::Calendar) => self.press_key(qmp, "f1")?,
                Input::Key(Key::Contacts) => self.press_key(qmp, "f2")?,
                Input::Key(Key::Record) => self.press_key(qmp, "f5")?,
                Input::Key(Key::Wireless) => self.press_key(qmp, "f6")?,
                // The D-pad (the loader's checks press the same names).
                Input::Key(Key::Left) => self.press_key(qmp, "left")?,
                Input::Key(Key::Right) => self.press_key(qmp, "right")?,
                Input::Key(Key::Up) => self.press_key(qmp, "up")?,
                Input::Key(Key::Down) => self.press_key(qmp, "down")?,
                Input::Key(Key::Enter) => self.press_key(qmp, "ret")?,
                _ => return Err(format!("apps: an input the check can't play: {step:?}")),
            }
        }
        Ok(())
    }

    /// `steps[from..to]` played as [`Self::play`] does, the screen kept
    /// after each tap (`target/emulator/apps-trail-NN.ppm`, NN the step
    /// after it) so a checkpoint that fails shows which tap went astray.
    /// Never waited on: the model can't foresee what the image does by
    /// itself between taps (a save's "Saved" where the model still says
    /// "Saving...", the 2026-12-01 try). Found needed 2026-12-01: step 12
    /// ended on Notes' About screen once in the full suite and never
    /// again (alone, and with every core busy), with nothing in the log.
    fn walk(
        &self,
        qmp: &mut crate::screen::Qmp,
        steps: &[Input],
        from: usize,
        to: usize,
    ) -> Result<(), String> {
        for i in from..to {
            self.play(qmp, &steps[i..=i])?;
            if matches!(steps[i], Input::PenUp { .. }) {
                self.dump(&format!("trail-{:02}", i + 1))?;
            }
        }
        Ok(())
    }

    /// Polls the screen until it is `want` by `differ`.
    fn until(
        &self,
        name: &str,
        want: &[u8],
        differ: &dyn Fn(&[u8], &[u8]) -> usize,
    ) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            poll_pause(Duration::from_millis(300));
            let n = differ(&self.dump(name)?, want);
            if n == 0 {
                return Ok(());
            }
            if Instant::now() > deadline {
                let mut ppm = format!("P6\n{} {}\n255\n", rp_today::W, rp_today::H).into_bytes();
                ppm.extend_from_slice(want);
                let _ = std::fs::write(scratch(self.root, &format!("apps-{name}-want.ppm"))?, ppm);
                return Err(format!(
                    "apps: the {name} screen differs from the model in {n} pixels (target/emulator/apps-{name}.ppm, expected apps-{name}-want.ppm)"
                ));
            }
        }
    }
}

pub(crate) fn tap(r: rp_draw::Rect) -> [Input; 2] {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    [Input::PenDown { x, y }, Input::PenUp { x, y }]
}

/// The files Notes exported on the image (Markdown, then the ink as SVG)
/// read off the card: the Markdown names the ink's file, the SVG holds the
/// stroke written.
fn notes_exported(sd: &Path) -> Result<(), String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut read = |name: &str| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        vol.read_range(name, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
            out.extend_from_slice(b)
        })
        .map_err(|e| format!("notes export: {name} on the card: {}", e.name()))?;
        Ok(out)
    };
    let md = read("RetroPane/Note.md")?;
    if md != b"![Ink 1](Note-1.svg)\n" {
        return Err(format!(
            "notes export: Note.md is {:?}",
            String::from_utf8_lossy(&md)
        ));
    }
    let svg = String::from_utf8(read("RetroPane/Note-1.svg")?).map_err(|e| e.to_string())?;
    if !(svg.starts_with("<?xml") && svg.contains("<path") && svg.trim_end().ends_with("</svg>")) {
        return Err(format!("notes export: Note-1.svg is {svg}"));
    }
    eprintln!(
        "    notes export: Note.md ({} B) and Note-1.svg ({} B) on the card",
        md.len(),
        svg.len()
    );
    Ok(())
}

/// The file Tasks exported on the image (R506), found in the card's
/// RetroPane folder by its name (`Tasks YYYY-MM-DD.ics`, the image's day)
/// and read by the device's own parser: a whole calendar of to-dos.
fn tasks_exported(sd: &Path) -> Result<(), String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut name = None;
    vol.list("RetroPane", &mut |n, dir, _| {
        let n = String::from_utf8_lossy(n).into_owned();
        if !dir && n.starts_with("Tasks ") && n.ends_with(".ics") {
            name = Some(n);
        }
    })
    .map_err(|e| format!("tasks export: the card's RetroPane folder: {}", e.name()))?;
    let name = name.ok_or("tasks export: no `Tasks <day>.ics` in the card's RetroPane folder")?;
    let mut out = Vec::new();
    vol.read_range(
        &format!("RetroPane/{name}"),
        0,
        u64::MAX,
        &mut [0u8; 4096],
        &mut |b| out.extend_from_slice(b),
    )
    .map_err(|e| format!("tasks export: {name}: {}", e.name()))?;
    let text = String::from_utf8_lossy(&out);
    if !(text.starts_with("BEGIN:VCALENDAR") && text.ends_with("END:VCALENDAR\r\n")) {
        return Err(format!(
            "tasks export: {name} is not a whole calendar: {text}"
        ));
    }
    let mut n = 0;
    rp_pim::todo::each(&out, 0, |_| {
        n += 1;
        true
    });
    eprintln!(
        "    tasks export: {name} ({} B, {n} to-dos) on the card, read back by Tasks",
        out.len()
    );
    Ok(())
}

/// `cargo xtask emu-apps`.
pub fn apps(root: &Path) -> Result<(), String> {
    // The apps' lists are composed by the 3D core into the RGB565 screen
    // (R414, target `0x650` 9: run P2's dither). An emulator whose 3D core
    // writes only layouts 1, 3 and 6 (before rp-v0.35.0) put them out as
    // 32-bit pixels: 108,000 wrong pixels on kit11 (2026-11-25). Said
    // plainly here rather than as a picture mismatch.
    if !device_has(root, "intel-2700g", "mbx-3d-writeout") {
        return Err(format!(
            "apps: the emulator's 3D core lacks mbx-3d-writeout (every 0x650 target layout and its dither, from rp-v0.35.0): the 3D-composed lists can't be checked on it (pinned {QEMU_RELEASE})"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    // (The emulator's own build: it logs 300 pen samples, not 8,000. 2,231
    // filled the run's log, and what this check reads at its end, Tasks'
    // import and the stack's depth, was dropped, 2026-12-26.)
    let bin = super::variant_image_envs(root, "rp-today", &[("RP_TODAY_FILM_TWIN", "1")])?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let wall = today_wallpaper(&release)?;
    let map = today_map(&release);
    PREVIEW_CLOCK.with(|c| c.set(None));
    let (disk, _) = card(&release, CARD_BYTES)?;
    let sd = scratch(root, "apps-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    // R194: this exact run (the images, the card, the wallpaper and map,
    // and xtask itself, which draws the references) passed before? Then
    // it is not booted again.
    let (exe, map_bytes) = (super::memo::host_exe()?, map.clone().unwrap_or_default());
    let Some(memo) = super::memo::run(
        root,
        "apps",
        &[&loader, &bin, &sd],
        &[&exe, &wall, &map_bytes],
    )?
    else {
        return Ok(());
    };
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    // Each program: Start, its row, then Home. Every one the check's end
    // asks the log for is opened here (R538: Settings and the pages were
    // asked for and never opened).
    let mut steps: Vec<Input> = Vec::new();
    let mut at: Vec<(String, usize)> = Vec::new();
    for (row, (name, _)) in MENU_ROWS.iter().zip(rp_today::program::PROGRAMS) {
        steps.extend(tap(rp_shell::START));
        steps.extend(tap(Shell::menu_entry(Shell::menu_row(row))));
        at.push((name.to_ascii_lowercase(), steps.len()));
        steps.push(Input::Key(Key::Home));
    }
    // What testing showed on the X51v, 2026-11-14, each checked against
    // the model: the Record button opens a new note, and a stroke stays
    // after the pen lifts; the Calendar button from inside Notes;
    // Calendar's Week tab answers the stylus; the Start menu over an
    // app; the Contacts button.
    steps.push(Input::Key(Key::Record));
    at.push(("notes-new".into(), steps.len()));
    steps.push(Input::PenDown { x: 100, y: 200 });
    for k in 1..=5u16 {
        steps.push(Input::PenMove {
            x: 100 + k * 40,
            y: 200 + (k % 2) * 20,
        });
    }
    steps.push(Input::PenUp { x: 300, y: 220 });
    at.push(("notes-ink".into(), steps.len()));
    // Group D (notes-rule0.md, Export): the note written as Markdown,
    // then its ink as SVG, through the image's own file step on the card
    // (rp_today::cardfiles, CARDPUT); the files are read off the card after the run.
    // (The note's actions are the kit's three-dot menu since R412: Export
    // there opens the strip's formats.)
    // The strip's five formats (TEXT, MARKDOWN, SVG, PNG, RTF since RTF
    // joined them; tapped as four, "SVG" landed on PNG, 2026-12-17).
    for format in [1, 2] {
        steps.extend(tap(rp_app::menu::MORE));
        steps.extend(tap(rp_app::menu::Menu::row(6, 3)));
        steps.extend(tap(rp_app_notes::menu_key(format, 5)));
    }
    // Back to Notes' home before leaving it (R779 M5b: a program left is
    // kept warm and a plain opening carries on where it was, here the
    // inked note; whether it is kept depends on what it saw, which the
    // PC's model and the image may not share, so kit step 12's "Notes,
    // New" found the note on one and the home's New on the other, os-0033's
    // emu-apps). From its home both open on the home, warm or fresh.
    steps.extend(tap(rp_draw::Rect::new(0, rp_today::H as u16 - 40, 160, 40)));
    steps.push(Input::Key(Key::Calendar));
    at.push(("calendar-button".into(), steps.len()));
    // Calendar's views along the foot: Week is the fourth of five.
    steps.extend(tap(rp_app::kit::foot_tab(5, 3)));
    at.push(("calendar-week".into(), steps.len()));
    steps.extend(tap(rp_shell::START));
    at.push(("menu-over-app".into(), steps.len()));
    steps.extend(tap(rp_shell::START));
    steps.push(Input::Key(Key::Contacts));
    at.push(("contacts-button".into(), steps.len()));
    // The apps kit's steps 7, 8, 11 and 12 walked as their text says,
    // each tap named as its screen labels it (R400: the user could not
    // follow them on the X51v in run today-0014): the screens they lead
    // to, checked against the model like every screen here.
    let right_softkey =
        rp_draw::Rect::new(rp_today::W as u16 - 160, rp_today::H as u16 - 40, 160, 40);
    // 7: the three dots beside the search (the kit's menu, R412), then
    // "Export everyone": the import and export screen.
    steps.extend(tap(rp_app::menu::MORE));
    steps.extend(tap(rp_app::menu::Menu::row(4, 1)));
    at.push(("kit7-import-and-export".into(), steps.len()));
    steps.push(Input::Key(Key::Home));
    // 8: Calendar, Agenda along the bottom, the three dots, Calendars.
    steps.push(Input::Key(Key::Calendar));
    steps.extend(tap(rp_app::kit::foot_tab(5, 1)));
    steps.extend(tap(rp_app::menu::MORE));
    steps.extend(tap(rp_app::menu::Menu::row(3, 0)));
    at.push(("kit8-calendars".into(), steps.len()));
    steps.push(Input::Key(Key::Home));
    // 11: Tasks, New, the add line (its keyboard up).
    steps.extend(tap(rp_shell::START));
    steps.extend(tap(Shell::menu_entry(Shell::menu_row("Tasks"))));
    steps.extend(tap(right_softkey));
    steps.extend(tap(rp_app_tasks::ADD_LINE));
    at.push(("kit11-add-line".into(), steps.len()));
    // Back to Tasks' home before leaving it, as Notes' steps do (R779
    // M5b: kept warm, a plain opening carries on in this list, and R506's
    // walk below starts from the home's menu; os-0033's emu-apps found no
    // export asked).
    steps.extend(tap(rp_draw::Rect::new(0, rp_today::H as u16 - 40, 160, 40)));
    at.push(("kit11-back".into(), steps.len()));
    steps.push(Input::Key(Key::Home));
    // 12: Notes, New, Menu: the row with IMPORT and EXPORT.
    steps.extend(tap(rp_shell::START));
    steps.extend(tap(Shell::menu_entry(Shell::menu_row("Notes"))));
    steps.extend(tap(right_softkey));
    // 12: in the new note, the three dots and Export: the strip's formats.
    steps.extend(tap(rp_app::menu::MORE));
    steps.extend(tap(rp_app::menu::Menu::row(6, 3)));
    at.push(("kit12-menu".into(), steps.len()));
    steps.push(Input::Key(Key::Home));
    // R506: Tasks writes every task to the card through the apps' file
    // list, then reads that file back from the card's list (nothing
    // doubled); the file is read off the card after the run and the
    // import's run-log line is asked for. The D-pad's Down after the read
    // is the event the program's line rides on (Program::log).
    let left_softkey = rp_draw::Rect::new(0, rp_today::H as u16 - 40, 160, 40);
    steps.extend(tap(rp_shell::START));
    steps.extend(tap(Shell::menu_entry(Shell::menu_row("Tasks"))));
    steps.extend(tap(rp_app::menu::MORE));
    steps.extend(tap(rp_app::menu::Menu::row(4, 3)));
    steps.extend(tap(rp_app::files::TO_CARD));
    steps.extend(tap(left_softkey));
    steps.extend(tap(rp_app::menu::MORE));
    steps.extend(tap(rp_app::menu::Menu::row(4, 2)));
    // The list's rows come with the card's answer: the tap on the first
    // waits for it (the run log's `CARDFILES ics -> done`), or it lands on
    // a list not drawn yet and nothing is read (the first runs, 2026-12-09).
    let listed_at = steps.len();
    steps.extend(tap(rp_app::files::row(0)));
    steps.push(Input::Key(Key::Down));
    steps.push(Input::Key(Key::Home));
    let prepare = |s: &mut Shell| {
        s.give_pics(preview_pics());
        s.use_programs(true);
        empty_organiser(s);
        // The apps card holds Settings, so the image keeps Start's tools
        // in its Screen & region (One Settings, R586:
        // `rp_today`'s `start_tools(!settings_here)`): GitHub CI on
        // c7de9a83, the model's Start still listing them, 58,079 pixels.
        s.start_tools(false);
    };
    super::today::GLASS.lock().unwrap().clear();
    let all = today_screens(&wall, map.as_deref(), &steps, true, None, &prepare);
    let glass = std::mem::take(&mut *super::today::GLASS.lock().unwrap());
    // `RP_APPS_SHOTS=1`: each checked screen as a PNG (the model's, which
    // the emulator's must equal), to read a walk by eye (R400).
    if std::env::var("RP_APPS_SHOTS").is_ok_and(|v| v == "1") {
        let out = root.join("target").join("emu-apps-shots");
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        for (name, k) in &at {
            let png = crate::ui_preview::png_rgb(rp_today::W as u32, rp_today::H as u32, &all[*k]);
            let f = out.join(format!("{name}.png"));
            std::fs::write(&f, png).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        eprintln!("    apps: the checked screens in {}", out.display());
    }
    // The first screen that differs, kept while the run still goes back
    // to the loader, so its log (what the image said about each program)
    // comes back with the failure.
    let failed: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let run = || -> Result<(), String> {
        hands.until("today", &all[0], &today_differ)?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let mut from = 0;
        for (name, k) in &at {
            hands.walk(&mut qmp, &steps, from, *k)?;
            let pieces = glass.get(*k).map_or(&[][..], |p| &p[..]);
            let with_glass = |g: &[u8], w: &[u8]| glass_differ(g, w, pieces);
            let differ: &dyn Fn(&[u8], &[u8]) -> usize = if name == "notes-ink" {
                &ink_differ
            } else if pieces.is_empty() {
                &app_differ
            } else {
                &with_glass
            };
            if let Err(e) = hands.until(name, &all[*k], differ) {
                *failed.borrow_mut() = Some(format!(
                    "{e}; the screen after each tap of its walk: target/emulator/apps-trail-{:02}..{:02}.ppm",
                    from + 1,
                    k
                ));
                break;
            }
            from = *k;
        }
        if failed.borrow().is_none() {
            let split = listed_at.max(from);
            hands.play(&mut qmp, &steps[from..split])?;
            let mut listed = false;
            for _ in 0..60 {
                if super::game::ram_log(hands.root, hands.wsl)?.contains("CARDFILES ics -> done") {
                    listed = true;
                    break;
                }
                hands.hold(1000)?;
            }
            if !listed {
                *failed.borrow_mut() =
                    Some("apps: Tasks' import list never had the card's answer (`CARDFILES ics`) in 60 s".into());
            } else {
                hands.hold(500)?;
                hands.play(&mut qmp, &steps[split..])?;
            }
        }
        if failed.borrow().is_none()
            && let Err(e) = hands.until("today-again", &all[steps.len()], &today_differ)
        {
            *failed.borrow_mut() = Some(e);
        }
        // Back to the loader through Start. Home first only after a
        // failure (an app may be up): on Today, Home lifts the carousel
        // (2026-12-05), and Start is not there over it.
        if failed.borrow().is_some() {
            hands.press_key(&mut qmp, "f4").ok();
            hands.hold(1000)?;
        }
        let entries = Shell::menu_entries(true, false);
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(1000)?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(entries - 1)))?;
        hands.hold(3000)
    };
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
            during: Some(&run),
            then: Some("RPL END"),
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("apps: the image never came back to the loader")?;
    // The run's log kept (target/emulator/apps-runlog.txt) and its
    // movements graded (R562: every run read is graded on motion, every
    // time; R571: the emulator's engines and CPU take no time, so a
    // movement under its target here is a wait in the pacing, not work).
    let kept = dir.join("apps-runlog.txt");
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    eprint!("{}", crate::motion::verdict_emulated(log).0);
    if crashed(log) || log.contains("did not return") {
        return Err(format!("apps: the image didn't return cleanly:{log}"));
    }
    for l in log.lines().filter(|l| l.contains("program:")) {
        eprintln!("    {}", l.trim());
    }
    // The 3D compose's counts, the last line (one comes each time a list
    // frame goes by 2D instead).
    if let Some(l) = log.lines().rfind(|l| l.contains("3d list:")) {
        eprintln!("    {}", l.trim());
    }
    if let Some(e) = failed.borrow().clone() {
        return Err(e);
    }
    // The lists' 3D compose (R414) must have composed frames here, or the
    // pixel checks above said nothing about it (a list always gone by 2D
    // passes them too). Not for a build with the 2D lists asked for.
    if std::env::var_os("RP_TODAY_LIST_2D").is_none() {
        let composed = log
            .lines()
            .filter_map(|l| l.split("3d list: ").nth(1))
            .filter_map(|r| r.split(' ').next()?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        if composed == 0 {
            return Err(format!(
                "apps: no list frame was composed by the 3D core (no `3d list:` line with frames):{log}"
            ));
        }
        // Never for room (R559, run os-0009: Contacts' list went by the 2D
        // path for room, ~15 fps, and this check passed on one composed
        // frame): a refusal for room (`Why::Memory`, 7, or since R581 one
        // naming its check, 10 to 19) fails the run. 20 and 21 (`Why::Depth`,
        // `Why::Cold`: an opening, rows not drawn yet) are chosen, not room.
        let room = |l: &str| {
            l.split("(last Some(")
                .nth(1)
                .and_then(|r| r.split(')').next()?.parse::<usize>().ok())
                .is_some_and(|w| w == 7 || (10..=19).contains(&w))
        };
        if let Some(l) = log.lines().find(|l| l.contains("3d list:") && room(l)) {
            return Err(format!(
                "apps: a moving list went by the 2D path for want of room: {}{log}",
                l.trim()
            ));
        }
        // Nor for any reason but the ones an opening and a list at rest
        // have, each frame counted, not only each line's last.
        if let Some(why) = super::lists::by_2d_unasked(log) {
            return Err(format!("apps: a list went by the 2D path: {why}{log}"));
        }
    }
    // What is read below is written last: a log that dropped it says
    // nothing, and is no pass.
    if log.contains("[run log full") {
        return Err(format!("apps: the run's log is full, its end lost:{log}"));
    }
    // (With the image's log: why it refused a file is said there.)
    notes_exported(&sd).map_err(|e| format!("{e}:{log}"))?;
    tasks_exported(&sd).map_err(|e| format!("{e}:{log}"))?;
    if !log.contains("program: Tasks: import: done") {
        return Err(format!(
            "apps: Tasks never said its import was done (R506: the card's file read back):{log}"
        ));
    }
    // The stack's depth is required, not only checked when present: a run
    // whose image never reported it proves nothing about the programs'
    // stack (the overflow of 2026-11-14 was found here).
    let (used, size) = check_stack(log)?
        .ok_or_else(|| format!("apps: the image never reported its stack depth:{log}"))?;
    eprintln!(
        "    stack: deepest {used} of {size} bytes ({}%)",
        used * 100 / size.max(1)
    );
    for (name, _) in &rp_today::program::PROGRAMS[..MENU_ROWS.len()] {
        // (its first line may be the read ahead on the press, R779 M1:
        // the load's own line follows it)
        let named = |l: &&str| l.contains("program:") && l.contains(&format!(" {name} "));
        if !log.lines().any(|l| named(&l)) {
            return Err(format!("apps: the log never names {name}:{log}"));
        }
        let line = log
            .lines()
            .filter(named)
            .find(|l| l.contains("loaded in"))
            .ok_or_else(|| format!("apps: {name} was named but never loaded"))?;
        eprintln!("    {}", line.trim());
    }
    eprintln!(
        "    apps OK: the seven programs with a Start row read from the card, loaded, hosted, pixel-exact (Wireless: emu-happy, from Settings)"
    );
    memo.passed();
    Ok(())
}
