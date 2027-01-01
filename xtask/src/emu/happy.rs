//! `cargo xtask emu-happy`: the OS's happy path in the emulator
//! (docs/design/os-build.md O7), the run the kit repeats on the X51v.
//!
//! The card is the OS build (`cargo xtask os-build`, the card file for
//! file), and the emulator starts the loader with no PC: the loader
//! checks the card's OS against its manifest, counts down and starts
//! it. Then, by the stylus as a user would, each step waited for by the
//! run log's own line and its screen kept
//! (`target/emulator/apps-happy-*.ppm`):
//!
//! 0. The ring's pages beside Today (spb-pages.md SPB-7f, SPB-3e): a swipe
//!    left opens the carousel on Games (`carousel: opened`), Enter opens
//!    it, the right softkey through all seven to Today (each page's face
//!    taken as it is left), a swipe right opens the carousel on System
//!    with all eight faces, Enter, the D-pad past its left side to Agenda, Start >
//!    Programs to Applications and its Notes tile (`program: Pages read
//!    in`, `program: <page>: on <page>`).
//! 1. Modern's home at rest; the six apps opened from Start one by one
//!    (`program: <name> read in`), Home after each but Settings.
//! 2. Settings' Wallpaper, the fourth tile, Done (`wallpaper:`).
//! 3. Settings' home (one Settings, the pick A 2026-12-07: the heroes
//!    on it), Classic (`system: changed: desktop 1`, `desktop: Classic
//!    loaded`).
//! 4. Classic's Half-Life icon: Game Mode in and out (`game: Game Mode
//!    out`), the desktop after it the desktop before it, pixel for pixel
//!    (but the bar's clock). The game is the runner with the user's
//!    `valve` when the build has it and the files are here (the play
//!    line, no end, but from the first map in software: the emulator's TA
//!    can't finish Half-Life's 2700G frames, R490; 45 s in, past the
//!    loader's 30 s run limit, then Power held 3 s), else the G7a probe
//!    stands in, said so.
//! 5. Classic's Settings icon, its home's Modern hero (`system: changed:
//!    desktop 0`), Home: Modern's home again.
//!
//! Settings' controls are tapped where its PC model (the same program,
//! [`rp_app_settings::Settings::spot`]) drew them, so the taps follow the
//! layout as it is.

use super::apps::{Hands, card_parts};
use super::game::{CORNER_PX, below_bar_differ, classic_icon, ram_log, same_screen_differ};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::Program as _;
use rp_app_settings::{Hit, Settings};
use rp_shell::{Input, Key, Shell};

/// How many times program `name` opened in `log`: read from the card
/// ("read in") or carried on from warm (R779 M5b: "back warm").
fn opened(log: &str, name: &str) -> usize {
    log.matches(&format!("program: {name} read in")).count()
        + log.matches(&format!("program: {name} back warm")).count()
}

/// The day the model's Settings is opened on (its pages don't depend on it).
const TODAY: i32 = 19_723;
/// The wallpaper tile picked: the pack's third picture.
const TILE: u8 = 3;
/// Modern's Start menu rows of the six programs (`shell/core` MENU).
const MENU_ROWS: [&str; 6] = [
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    "Calculator",
    "Settings",
];
/// What the run says the game is when it is the real one.
const RUNNER: &str = "the runner";
/// The probe's end (seconds on its clock): the stand-in when the game's
/// files aren't on the PC.
const LIMIT: u32 = 900;
/// The real game plays the line (its menu, no end) this long before Power
/// is held: past the loader's 30 s run limit, which ended the OS on the
/// X51v on 2026-12-04 while the watcher couldn't run.
const IN_GAME: u32 = 45;
/// The tap at `r`'s middle.
pub(super) fn tap(r: rp_draw::Rect) -> [Input; 2] {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    [Input::PenDown { x, y }, Input::PenUp { x, y }]
}

/// The tap at a point.
pub(super) fn tap_at((x, y): (u16, u16)) -> [Input; 2] {
    [Input::PenDown { x, y }, Input::PenUp { x, y }]
}

/// Settings as the image hosts it, on the PC: tapped where it drew.
struct Model {
    app: Box<Settings>,
    cx: rp_app::Ctx<'static, 'static>,
}

impl Model {
    fn new(sys: rp_app::system::System) -> Self {
        let mut m = Self {
            app: Box::new(Settings::new(TODAY, sys)),
            cx: crate::app_mockups::mock_ctx(),
        };
        m.draw();
        m
    }

    fn draw(&mut self) {
        let mut f = Box::new(rp_draw::Frame::new());
        self.app.draw(&mut f, &self.cx);
    }

    /// `h`'s tap, played on the model too.
    fn tap(&mut self, h: Hit) -> Result<Vec<Input>, String> {
        // Below the fold (One Settings' home is longer than the screen):
        // the D-pad down until it is drawn whole, as a user would, the same
        // keys to the emulator.
        let mut ins = Vec::new();
        for _ in 0..40 {
            if self.app.spot(h).is_some_and(|r| r.h >= 24) {
                break;
            }
            self.app
                .event(rp_app::Event::Key(rp_app::Key::Down), &self.cx);
            self.draw();
            ins.push(Input::Key(Key::Down));
        }
        let r = self
            .app
            .spot(h)
            .ok_or_else(|| format!("happy: Settings drew no {h:?}"))?;
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        self.app.event(rp_app::Event::PenDown { x, y }, &self.cx);
        self.app.event(rp_app::Event::PenUp { x, y }, &self.cx);
        self.draw();
        ins.extend(tap(r));
        Ok(ins)
    }

    /// The right soft key ("Done" on a picker), on the model. Back is on
    /// every app's left soft key and the one main action on the right
    /// since e736e8b3 (R865): the walk's left key was the picker's Back,
    /// which put the old wallpaper back (R964).
    fn done(&mut self) -> [Input; 2] {
        self.app
            .event(rp_app::Event::Key(rp_app::Key::SoftRight), &self.cx);
        self.draw();
        tap(SOFT_RIGHT)
    }
}

/// The card: the OS build's files, and the game: the runner's (the build's
/// own, with the user's `valve` and the emulator's end on its line) when
/// both are here, else the probe as Half-Life's file, written to `sd`.
/// What the game is.
pub(super) fn card(
    root: &Path,
    sd: &Path,
    more: &[(&str, Vec<u8>)],
) -> Result<&'static str, String> {
    let built = crate::osbuild::dir(root);
    let mut files = Vec::new();
    files_under(&built, "", &mut files);
    let stem = String::from_utf8_lossy(&rp_today::program::GAMES[0].stem).into_owned();
    let valve = super::hl_folder().map(|g| {
        let mut v = Vec::new();
        files_under(&g.join("valve"), "Ports/valve/", &mut v);
        v
    });
    let runner = files.iter().any(|f| f.0.starts_with(&stem))
        && files.iter().any(|f| f.0 == "rp-xash/args.txt");
    let (game, valve) = match valve {
        Some(v) if runner && !v.is_empty() => (RUNNER, v),
        _ => {
            files.retain(|f| !f.0.starts_with(&stem) && !f.0.starts_with("rp-xash/"));
            (
                "the probe (no runner build or no game files here)",
                Vec::new(),
            )
        }
    };
    let bytes: u64 = files
        .iter()
        .chain(&valve)
        .map(|f| std::fs::metadata(&f.1).map_or(0, |m| m.len()))
        .sum();
    let n = (files.len() + valve.len()) as u64;
    let size = (bytes + n * 4096 + (64 << 20)).next_power_of_two();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: u32::try_from(size / 512).map_err(|e| e.to_string())?,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(Disk(img), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("happy: the card: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    let mut put = |name: &str, data: &[u8]| {
        vol.put(name, data, &mut work)
            .map_err(|e| format!("happy: {name} onto the card: {}", e.name()))
    };
    // The play line (no end: the user leaves by Power), from the first
    // map, drawn by the 2700G as on the X51v (`+rp_emit 2`): the TA model
    // finishes its frames since the primitive word's bit 21 was modelled
    // (rp-v0.38.0; R490, the software renderer stood in until then).
    for (name, path) in files.iter().chain(&valve) {
        let mut data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if name == "rp-xash/args.txt" {
            let play = String::from_utf8_lossy(&data).trim().to_string();
            let emu = crate::xashkit::os_args(&format!("+map {}", crate::xashkit::MAP));
            if crate::xashkit::os_args("") != play {
                return Err(format!(
                    "happy: the card's play line isn't os_args': {play}"
                ));
            }
            data = emu.into_bytes();
        }
        put(name, &data)?;
    }
    if valve.is_empty() {
        // (the probe stands in for the game: its folder there, as the Games
        // card looks for it)
        put("Ports/valve/probe.txt", b"the probe game")?;
    }
    for (name, data) in more {
        put(name, data)?;
    }
    // The clock at noon, as every walk-through card's (`apps::NOON`):
    // without a time file the build's minute started it, and a build made
    // at 6:02 PM went dark two minutes in, mid-check.
    for (name, part) in card_parts("RPTIM", &rp_today::clock::card_time(super::apps::NOON, 0)) {
        put(&name, &part)?;
    }
    if valve.is_empty() {
        let probe = crate::arm_release(root).join("rp-game-probe.pe");
        let pe = std::fs::read(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
        for (name, part) in card_parts(&stem, &pe) {
            put(&name, &part)?;
        }
    }
    std::fs::write(sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    Ok(game)
}

/// The Wireless app as the OS shows it, played beside the emulator (as
/// [`Model`] is Settings): where each target is drawn.
pub(super) struct Radio {
    app: Box<rp_app_wireless::Wireless>,
    cx: rp_app::Ctx<'static, 'static>,
}

impl Radio {
    /// Opened from Settings' Bluetooth row: its Bluetooth page, the radio
    /// off (nothing bonded on the card).
    fn new() -> Self {
        let mut app = Box::new(rp_app_wireless::Wireless::new(
            rp_app_wireless::Layout::Tabs,
            false,
            false,
        ));
        app.show_tab(rp_app_wireless::Radio::Bluetooth);
        app.radio_note(rp_app::radio::Note::Radios {
            wifi: false,
            bt: false,
        });
        let mut m = Self {
            app,
            cx: crate::app_mockups::mock_ctx(),
        };
        m.draw();
        m
    }

    fn draw(&mut self) {
        let mut f = Box::new(rp_draw::Frame::new());
        self.app.draw(&mut f, &self.cx);
    }

    /// The radios' word, given to the model as the OS gives it.
    fn note(&mut self, n: rp_app::radio::Note) {
        self.app.radio_note(n);
        self.draw();
    }

    /// `h`'s tap, played on the model too.
    fn tap(&mut self, h: rp_app_wireless::Hit) -> Result<Vec<Input>, String> {
        // Below the fold or under the more-below key: the D-pad down until
        // it shows, as a user would, the same keys to the emulator.
        let mut ins = Vec::new();
        for _ in 0..40 {
            if self.app.spot(h).is_some_and(|r| r.h >= 24) {
                break;
            }
            self.app
                .event(rp_app::Event::Key(rp_app::Key::Down), &self.cx);
            self.draw();
            ins.push(Input::Key(Key::Down));
        }
        let r = self
            .app
            .spot(h)
            .ok_or_else(|| format!("btpair: Wireless drew no {h:?}"))?;
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        self.app.event(rp_app::Event::PenDown { x, y }, &self.cx);
        self.app.event(rp_app::Event::PenUp { x, y }, &self.cx);
        self.draw();
        ins.extend(tap(r));
        Ok(ins)
    }
}

/// The devices the run log names (`bluetooth: found <id> <kind> "<name>"`),
/// last word for each.
fn found_in(log: &str) -> Vec<(u8, rp_app::radio::Kind, String)> {
    use rp_app::radio::Kind as K;
    let mut out: Vec<(u8, K, String)> = Vec::new();
    for l in log.lines() {
        let Some(rest) = l.strip_prefix("bluetooth: found ") else {
            continue;
        };
        let mut parts = rest.splitn(3, ' ');
        let (Some(id), Some(kind), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(id) = id.parse::<u8>() else { continue };
        let kind = match kind {
            "Some(Keyboard)" => K::Keyboard,
            "Some(Mouse)" => K::Mouse,
            "Some(Controller)" => K::Controller,
            "Some(Audio)" => K::Headset,
            _ => K::Other,
        };
        let name = name.trim_matches('"').to_string();
        // (a name come later keeps its row's place, as the app does)
        match out.iter_mut().find(|d| d.0 == id) {
            Some(d) => (d.1, d.2) = (kind, name),
            None => out.push((id, kind, name)),
        }
    }
    out
}

/// R667's pairing inside the OS, end to end in the emulator: the OS card
/// with TI's script and nothing bonded (no device key either), the fork's
/// radio off at the hand-over with its made-up devices in pairing mode.
/// Settings' Bluetooth row opens Wireless; Find devices switches the radio
/// on (Dell's power-up, TI's script) and searches; the keyboard found is
/// tapped, the notice passed: the OS seeds ADR-0029's generator, the app
/// shows the PIN it drew and asks the OS to pair; the keyboard (any 16
/// digits, as the fork's) pairs, the OS makes the device key, seals the
/// bond with its name and keeps it on the card, and opens HID's channels.
/// The card's store is opened afterwards with the card's own key. Then
/// Bluetooth is switched off, and the card started again: it stays off.
pub fn btpair(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "btpair: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    crate::osbuild::build(root)?;
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let sd = scratch(root, "btpair-card.img")?;
    card(
        root,
        &sd,
        &[("RetroPane/bt/TIInit_3_3_48.bts", super::loader::ti_script())],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        at_rest(&hands, "btpair-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // Settings, then its Bluetooth row: Wireless on its Bluetooth page.
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(
            &mut qmp,
            &tap(Shell::menu_entry(Shell::menu_row("Settings"))),
        )?;
        let line = "program: Settings read in";
        *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
        at_rest(&hands, "btpair-settings")?;
        let mut m = Model::new(rp_app::system::System {
            wallpapers: 10,
            ..rp_app::system::System::DEFAULT
        });
        hands.play(
            &mut qmp,
            &m.tap(Hit::Applet(rp_app_settings::BLUETOOTH_APPLET))?,
        )?;
        let line = "program: Wireless read in";
        *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
        at_rest(&hands, "btpair-wireless")?;
        // The switch: the radio on (Dell's power-up, TI's script); then
        // Find devices: the search and its end.
        let mut w = Radio::new();
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Switch(
                rp_app_wireless::Radio::Bluetooth,
            ))?,
        )?;
        *seen.borrow_mut() = until(&hands, 90, "the radio up", &|l| {
            l.contains("bluetooth: up in ") || l.contains("bluetooth: not started")
        })?;
        w.note(rp_app::radio::Note::Radios {
            wifi: false,
            bt: true,
        });
        at_rest(&hands, "btpair-on")?;
        // the app searches by itself once the radio is up (9e7a3ac1): a
        // tap where Pair was would land on a found device and stop it
        if !searching(&hands)? {
            hands.play(&mut qmp, &w.tap(rp_app_wireless::Hit::Pair)?)?;
        }
        *seen.borrow_mut() = until(&hands, 90, "the search's end", &|l| {
            l.contains("bluetooth: SearchDone") || l.contains("bluetooth: SearchFailed")
        })?;
        if !seen.borrow().contains("bluetooth: up in ") {
            return Err("btpair: the radio never came up for the search".into());
        }
        for (id, kind, name) in found_in(&seen.borrow()) {
            let mut n = [0u8; 32];
            let len = name.len().min(32);
            n[..len].copy_from_slice(&name.as_bytes()[..len]);
            w.note(rp_app::radio::Note::Found {
                id,
                name: n,
                len: len as u8,
                kind,
                paired: false,
                connected: false,
            });
        }
        w.note(rp_app::radio::Note::SearchDone);
        let i = (0..rp_app_wireless::DEVS as u8)
            .find(|&i| {
                w.app
                    .dev(i)
                    .is_some_and(|d| d.kind == rp_app_wireless::Kind::Keyboard)
            })
            .ok_or_else(|| format!("btpair: no keyboard found:\n{}", seen.borrow()))?;
        at_rest(&hands, "btpair-found")?;
        // The keyboard: the notice, the generator's bytes, Continue.
        hands.play(&mut qmp, &w.tap(rp_app_wireless::Hit::Dev(i))?)?;
        *seen.borrow_mut() = until(&hands, 60, "the generator", &|l| {
            l.contains("bluetooth: the generator ")
        })?;
        if !seen.borrow().contains("bluetooth: the generator seeded") {
            return Err(format!("btpair: the generator refused:\n{}", seen.borrow()));
        }
        w.note(rp_app::radio::Note::Random([0x5A; 32]));
        at_rest(&hands, "btpair-notice")?;
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::PairKey(
                rp_app_wireless::PairKey::Continue,
            ))?,
        )?;
        *seen.borrow_mut() = until(&hands, 120, "the bond kept", &|l| {
            l.contains("kept on the card, sealed")
                || l.contains("bluetooth: PairFailed")
                || l.contains("NOT kept")
        })?;
        at_rest(&hands, "btpair-paired")?;
        // Its page left by Done, back to the switch and the devices.
        w.note(rp_app::radio::Note::Paired);
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::PairKey(
                rp_app_wireless::PairKey::Done,
            ))?,
        )?;
        at_rest(&hands, "btpair-done")?;
        // Switched off again, with a device paired: kept on the card (R1430).
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Switch(
                rp_app_wireless::Radio::Bluetooth,
            ))?,
        )?;
        *seen.borrow_mut() = until(&hands, 60, "the switch kept", &|l| {
            l.contains("bluetooth: switched off by the owner, kept ")
        })?;
        Ok(())
    };
    // The same card started again: a device is paired, and the radio stays
    // off, as it was left, well past the time it came up in before.
    let again = || -> Result<(), String> {
        at_rest(&hands, "btpair-again")?;
        hands.hold(20_000)?;
        *seen.borrow_mut() = super::game::ram_log(root, hands.wsl)?;
        Ok(())
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(
        [
            "-chardev",
            "x51v-brf6150,id=bt",
            "-serial",
            "chardev:bt",
            "-icount",
            "shift=0",
        ]
        .map(String::from),
    );
    // `RP_EMU_NO_ICOUNT=1`: the guest on its own thread, QEMU's monitor
    // alive however busy the guest is (a stall then shows its registers)
    if std::env::var_os("RP_EMU_NO_ICOUNT").is_some() {
        args.retain(|a| a != "-icount" && a != "shift=0");
    }
    // `RP_EMU_ASM=<file>`: QEMU's log for a frozen run: by default every
    // block the guest runs, logged once as it is translated (the log's end
    // is the code that was new when it froze); `RP_EMU_D` other `-d` flags
    // (`int`: every exception entry, an interrupt storm's signature)
    if let Ok(file) = std::env::var("RP_EMU_ASM") {
        let flags = std::env::var("RP_EMU_D").unwrap_or_else(|_| "in_asm,nochain".into());
        args.extend(["-d".into(), flags, "-D".into(), file]);
    }
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let start = |during: &dyn Fn() -> Result<(), String>| {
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
                during: Some(during),
                then: None,
                timeout: Duration::from_secs(1800),
            },
        )
    };
    start(&run).map_err(|e| format!("{e}\nbtpair: the run log so far:\n{}", seen.borrow()))?;
    let log = seen.borrow().clone();
    std::fs::write(emu_dir(root)?.join("btpair-runlog.txt"), &log)
        .map_err(|e| format!("btpair: the run log: {e}"))?;
    for want in [
        "bluetooth: no device key: nothing paired, the radio left off",
        "bluetooth: asked Power(true)",
        "bluetooth: asked Search",
        "  powered up by Dell's sequence",
        "bluetooth: asked Random",
        "bluetooth: asked Pair",
        "bluetooth: Paired(",
        "kept on the card, sealed",
        "bluetooth: switched off by the owner, kept true",
    ] {
        if !log.contains(want) {
            return Err(format!("btpair: no {want:?} in the run log:\n{log}"));
        }
    }
    // The card: the device key made and one sealed bond, a keyboard, its
    // name kept, opened with the card's own key.
    let bytes = std::fs::read(&sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol =
        rp_fat::AnyVolume::mount(super::card::Disk(bytes), rp_fat::format::PARTITION_START)
            .map_err(|e| format!("btpair: the card after: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    let mut read = |path: &str| -> Result<Vec<u8>, String> {
        let mut v = Vec::new();
        vol.read_range(path, 0, u64::MAX, &mut work, &mut |c| {
            v.extend_from_slice(c)
        })
        .map_err(|e| format!("btpair: {path} on the card: {}", e.name()))?;
        Ok(v)
    };
    let key: [u8; rp_bt::bonds::KEY] = read(rp_bt::bonds::KEY_PATH)?
        .try_into()
        .map_err(|_| "btpair: the device key isn't 32 bytes".to_string())?;
    let file = read(rp_bt::bonds::PATH)?;
    let store = rp_bt::bonds::Store::open(&key, &file)
        .map_err(|e| format!("btpair: the card's store refused: {e:?}"))?;
    let bonds: Vec<_> = store.iter().collect();
    let left = read(rp_today::btswitch::PATH)?;
    if left != [0] {
        return Err(format!("btpair: the switch kept as {left:?}, not off"));
    }
    start(&again).map_err(|e| format!("{e}\nbtpair: started again:\n{}", seen.borrow()))?;
    let log = seen.borrow().clone();
    std::fs::write(emu_dir(root)?.join("btpair-again-runlog.txt"), &log)
        .map_err(|e| format!("btpair: the second run log: {e}"))?;
    if !log.contains("bluetooth: off at start, as the owner left it")
        || log.contains("bluetooth: up in ")
        || log.contains("bluetooth: asked Power(true)")
    {
        return Err(format!(
            "btpair: switched off, then started again, the radio did not stay off:\n{log}"
        ));
    }
    eprintln!("    btpair: switched off with a device paired, it stayed off over a restart");
    match bonds[..] {
        [b] if b.kind == rp_bt::bonds::Kind::Keyboard && !b.name().is_empty() => {
            eprintln!(
                "    btpair OK: Wireless found the keyboard, the OS seeded the generator, paired with the app's PIN, made the device key and kept the bond sealed with its name \"{}\"",
                String::from_utf8_lossy(b.name())
            );
            Ok(())
        }
        _ => Err(format!("btpair: the card's store holds {bonds:?}")),
    }
}

/// Start's Settings row on Today's desktop: the shell's own menu.
pub(super) fn today_settings() -> rp_draw::Rect {
    Shell::menu_entry(Shell::menu_row("Settings"))
}

/// Start's Settings row on the Classic desktop (a game card starts on
/// it): Classic's own Start menu, drawn on the PC as the image draws it
/// at rest (2026-12-11: `emu-game --headset` tapped the shell's row there
/// and opened another app).
pub(super) fn classic_settings() -> Result<rp_draw::Rect, String> {
    use rp_app::desktop::Home;
    let mut c = Box::new(rp_app_classic::Classic::new(rp_app::system::System {
        motion: rp_app::system::Motion::None,
        ..rp_app::system::System::DEFAULT
    }));
    let cx = crate::app_mockups::mock_ctx();
    c.start_opened();
    let mut f = Box::new(rp_draw::Frame::new());
    c.start_draw(&mut f, &cx);
    c.settings_row()
        .ok_or_else(|| "game: Classic's Start drew no Settings row".to_string())
}

/// The headset paired from the Wireless page and its test chime played
/// (`emu-today-btsound`'s steps, shared with `emu-game --xash --headset`):
/// Start, Settings, Bluetooth, the switch, Pair, the headset, Continue,
/// Done, its TEST. The run log so far in `seen`. `settings`: where
/// Start's Settings row is on the card's desktop ([`today_settings`] or
/// Whether the Wireless app started its own search once Bluetooth came up
/// (it does since 9e7a3ac1: "Find says it's looking"), from the log seen
/// so far and what comes in the next few seconds.
fn searching(hands: &Hands) -> Result<bool, String> {
    Ok(until(hands, 8, "the app's own search", &|l| {
        l.contains("bluetooth: asked Search")
    })
    .is_ok())
}

/// [`classic_settings`]).
pub(super) fn pair_and_chime(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    seen: &std::cell::RefCell<String>,
    settings: rp_draw::Rect,
) -> Result<Radio, String> {
    hands.play(qmp, &tap(rp_shell::START))?;
    hands.play(qmp, &tap(settings))?;
    let line = "program: Settings read in";
    *seen.borrow_mut() = until(hands, 60, line, &|l| l.contains(line))?;
    at_rest(hands, "btsound-settings")?;
    let mut m = Model::new(rp_app::system::System {
        wallpapers: 10,
        ..rp_app::system::System::DEFAULT
    });
    hands.play(qmp, &m.tap(Hit::Applet(rp_app_settings::BLUETOOTH_APPLET))?)?;
    let line = "program: Wireless read in";
    *seen.borrow_mut() = until(hands, 60, line, &|l| l.contains(line))?;
    at_rest(hands, "btsound-wireless")?;
    let mut w = Radio::new();
    hands.play(
        qmp,
        &w.tap(rp_app_wireless::Hit::Switch(
            rp_app_wireless::Radio::Bluetooth,
        ))?,
    )?;
    *seen.borrow_mut() = until(hands, 90, "the radio up", &|l| {
        l.contains("bluetooth: up in ") || l.contains("bluetooth: not started")
    })?;
    w.note(rp_app::radio::Note::Radios {
        wifi: false,
        bt: true,
    });
    at_rest(hands, "btsound-on")?;
    // the app's own search, as above: Pair tapped only when none started
    if !searching(hands)? {
        hands.play(qmp, &w.tap(rp_app_wireless::Hit::Pair)?)?;
    }
    *seen.borrow_mut() = until(hands, 90, "the search's end", &|l| {
        l.contains("bluetooth: SearchDone") || l.contains("bluetooth: SearchFailed")
    })?;
    let mut headset = String::new();
    for (id, kind, name) in found_in(&seen.borrow()) {
        let mut n = [0u8; 32];
        let len = name.len().min(32);
        n[..len].copy_from_slice(&name.as_bytes()[..len]);
        if kind == rp_app::radio::Kind::Headset {
            headset.clone_from(&name);
        }
        w.note(rp_app::radio::Note::Found {
            id,
            name: n,
            len: len as u8,
            kind,
            paired: false,
            connected: false,
        });
    }
    w.note(rp_app::radio::Note::SearchDone);
    let i = (0..rp_app_wireless::DEVS as u8)
        .find(|&i| {
            w.app
                .dev(i)
                .is_some_and(|d| d.kind == rp_app_wireless::Kind::Headset)
        })
        .ok_or_else(|| format!("btsound: no headset found:\n{}", seen.borrow()))?;
    at_rest(hands, "btsound-found")?;
    // the headset: tapped, it pairs at once on the fixed PINs (R725: no
    // Continue to press); Continue only if the app still offers one
    hands.play(qmp, &w.tap(rp_app_wireless::Hit::Dev(i))?)?;
    at_rest(hands, "btsound-notice")?;
    let go = rp_app_wireless::Hit::PairKey(rp_app_wireless::PairKey::Continue);
    if w.app.spot(go).is_some() {
        hands.play(qmp, &w.tap(go)?)?;
    }
    *seen.borrow_mut() = until(hands, 180, "the headset's stream", &|l| {
        l.contains("bluetooth: Streaming(")
            || l.contains("bluetooth: SinkOver(")
            || l.contains("bluetooth: PairFailed")
    })?;
    if !seen.borrow().contains("bluetooth: Streaming(") {
        return Err(format!("btsound: no stream:\n{}", seen.borrow()));
    }
    // the app as the OS told it: paired, then connected (its bond is
    // the first, 0x80)
    w.note(rp_app::radio::Note::Paired);
    at_rest(hands, "btsound-paired")?;
    // the result page's Done, if the app still shows one: back to the
    // list (a headset's pairing now goes straight back, R725)
    let done = rp_app_wireless::Hit::PairKey(rp_app_wireless::PairKey::Done);
    if w.app.spot(done).is_some() {
        hands.play(qmp, &w.tap(done)?)?;
    }
    at_rest(hands, "btsound-list")?;
    let mut n = [0u8; 32];
    let len = headset.len().min(32);
    n[..len].copy_from_slice(&headset.as_bytes()[..len]);
    w.note(rp_app::radio::Note::Found {
        id: 0x80,
        name: n,
        len: len as u8,
        kind: rp_app::radio::Kind::Headset,
        paired: true,
        connected: true,
    });
    let i = (0..rp_app_wireless::DEVS as u8)
        .find(|&i| w.app.dev(i).is_some_and(|d| d.connected))
        .ok_or("btsound: the model has no connected headset")?;
    // its row opened: TEST is one of the keys under it
    hands.play(qmp, &w.tap(rp_app_wireless::Hit::Dev(i))?)?;
    at_rest(hands, "btsound-opened")?;
    hands.play(qmp, &w.tap(rp_app_wireless::Hit::DevTest(i))?)?;
    *seen.borrow_mut() = until(hands, 60, "the test chime", &|l| {
        l.contains("bluetooth: chime sent, ") || l.contains("bluetooth: no headset streaming")
    })?;
    at_rest(hands, "btsound-tested")?;
    Ok(w)
}

/// R804, the evening with os-0038: the headset just paired and played to,
/// DISCONNECTed, CONNECTed, forgotten while connected, found by the app's
/// own look right after, and paired again to its stream.
fn forget_and_pair_again(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    seen: &std::cell::RefCell<String>,
    mut w: Radio,
) -> Result<(), String> {
    use rp_app_wireless::Hit as W;
    let count = |l: &str, what: &str| l.matches(what).count();
    let row = (0..rp_app_wireless::DEVS as u8)
        .find(|&i| w.app.dev(i).is_some_and(|d| d.connected))
        .ok_or("btsound: the model lost its headset")?;
    let d = *w.app.dev(row).ok_or("btsound: no row")?;
    let note = |id, paired, connected| rp_app::radio::Note::Found {
        id,
        name: d.name,
        len: d.len,
        kind: rp_app::radio::Kind::Headset,
        paired,
        connected,
    };
    // let go, and called again
    let streams = count(&seen.borrow(), "bluetooth: Streaming(");
    hands.play(qmp, &w.tap(W::DevLink(row))?)?;
    *seen.borrow_mut() = until(hands, 60, "the headset let go", &|l| {
        l.contains("bluetooth: disconnect 0x80: let go true") && l.contains("bluetooth: SinkOver(")
    })?;
    w.note(note(0x80, true, false));
    at_rest(hands, "btsound-let-go")?;
    hands.play(qmp, &w.tap(W::DevLink(row))?)?;
    *seen.borrow_mut() = until(hands, 120, "the headset called again", &|l| {
        count(l, "bluetooth: Streaming(") > streams
    })?;
    w.note(note(0x80, true, true));
    at_rest(hands, "btsound-again")?;
    // forgotten while connected: FORGET twice, its row still open
    for h in [W::DevForget(row), W::DevForget(row)] {
        hands.play(qmp, &w.tap(h)?)?;
        at_rest(hands, "btsound-forget")?;
    }
    let looks = count(&seen.borrow(), "bluetooth: asked Search");
    *seen.borrow_mut() = until(hands, 60, "the bond forgotten", &|l| {
        // (sealed a moment after the tap, off its frame: 6169c92e)
        l.contains("bluetooth: a bond forgotten (let go first)")
            && l.contains("bluetooth: 0 bonds kept on the card, sealed")
    })?;
    w.note(rp_app::radio::Note::Forgot);
    // the app's own look right after finds it
    *seen.borrow_mut() = until(hands, 120, "the headset found again", &|l| {
        count(l, "bluetooth: asked Search") > looks
            && l.rfind("bluetooth: SearchDone") > l.rfind("bluetooth: a bond forgotten")
    })?;
    let log = seen.borrow().clone();
    let after = &log[log.rfind("bluetooth: a bond forgotten").unwrap_or(0)..];
    for (id, kind, name) in found_in(after) {
        let mut n = [0u8; 32];
        let len = name.len().min(32);
        n[..len].copy_from_slice(&name.as_bytes()[..len]);
        w.note(rp_app::radio::Note::Found {
            id,
            name: n,
            len: len as u8,
            kind,
            paired: false,
            connected: false,
        });
    }
    w.note(rp_app::radio::Note::SearchDone);
    let row = (0..rp_app_wireless::DEVS as u8)
        .find(|&i| {
            w.app.dev(i).is_some_and(|d| {
                d.kind == rp_app_wireless::Kind::Headset && !d.paired && !d.name().is_empty()
            })
        })
        .ok_or_else(|| format!("btsound: forgotten, never found again by name:\n{after}"))?;
    at_rest(hands, "btsound-found-again")?;
    let streams = count(&log, "bluetooth: Streaming(");
    hands.play(qmp, &w.tap(W::Dev(row))?)?;
    *seen.borrow_mut() = until(hands, 180, "the stream after pairing again", &|l| {
        count(l, "bluetooth: Streaming(") > streams || count(l, "bluetooth: PairFailed") > 0
    })?;
    if count(&seen.borrow(), "bluetooth: Streaming(") <= streams {
        return Err("btsound: paired again, no stream".into());
    }
    at_rest(hands, "btsound-paired-again")?;
    Ok(())
}

/// M6: the OS's sound in a headset, end to end in the emulator: the OS
/// card with TI's script, nothing bonded, the
/// fork's radio off at the hand-over. Wireless switches the radio on and
/// searches; the fork's headset is tapped and paired (its notice, then the
/// fixed PINs); the OS's Bluetooth service takes it as a headset, not a HID
/// device: its sink found by SDP, the stream agreed by AVDTP and started,
/// never blocking the loop. The app is told it is connected and shows its
/// test row; TEST sends the chime to it as its frames come due.
pub fn btsound(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "btsound: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    crate::osbuild::build(root)?;
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let sd = scratch(root, "btsound-card.img")?;
    card(
        root,
        &sd,
        &[("RetroPane/bt/TIInit_3_3_48.bts", super::loader::ti_script())],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        at_rest(&hands, "btsound-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let w = pair_and_chime(&hands, &mut qmp, &seen, today_settings())?;
        forget_and_pair_again(&hands, &mut qmp, &seen, w)?;
        Ok(())
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(
        [
            "-chardev",
            "x51v-brf6150,id=bt",
            "-serial",
            "chardev:bt",
            "-icount",
            "shift=0",
        ]
        .map(String::from),
    );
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
            timeout: Duration::from_secs(1800),
        },
    )
    .map_err(|e| format!("{e}\nbtsound: the run log so far:\n{}", seen.borrow()))?;
    let log = seen.borrow().clone();
    std::fs::write(emu_dir(root)?.join("btsound-runlog.txt"), &log)
        .map_err(|e| format!("btsound: the run log: {e}"))?;
    for want in [
        "bluetooth: asked Pair",
        "bluetooth: Paired(",
        "bluetooth: the device's known quirks ",
        "bluetooth: Streaming(",
        "bluetooth: asked TestSound",
        "bluetooth: chime sent, ",
    ] {
        if !log.contains(want) {
            return Err(format!("btsound: no {want:?} in the run log:\n{log}"));
        }
    }
    if log.contains("HID") && log.contains("interrupt channel") {
        return Err(format!(
            "btsound: the headset was taken as a HID device:\n{log}"
        ));
    }
    eprintln!(
        "    btsound OK: Wireless paired the headset, the OS's Bluetooth service found its sink, agreed and started the stream without blocking, told the app it is connected, and TEST sent the chime to it"
    );
    Ok(())
}

/// A headset that drops and comes back while the Music app stays open: its
/// deck names where the sound goes, so the headset's name must give way to
/// SPEAKER and come back, with nothing else touched. The Wireless button
/// switches Bluetooth off, then round its cycle to on again (over Music, as
/// a user would); the OS calls its headset by itself as the radio comes up.
pub fn music_headset(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "music-headset: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "music-headset-card.img")?;
    let art = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
    card(
        root,
        &sd,
        &[
            ("RetroPane/bt/TIInit_3_3_48.bts", super::loader::ti_script()),
            ("Music/A1.mp3", song_with("Blue Hour", 1, art)),
            ("Music/A2.mp3", song_with("Blue Hour", 2, art)),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let screens: std::cell::RefCell<Vec<Vec<u8>>> = std::cell::RefCell::new(Vec::new());
    let run = || -> Result<(), String> {
        at_rest(&hands, "music-headset-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        pair_and_chime(&hands, &mut qmp, &seen, today_settings())?;
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        hands.hold(2000)?;
        music_opened(&hands, &mut qmp)?;
        let keep = |name: &str| -> Result<(), String> {
            // (the button's card and the radio's words gone first)
            hands.hold(6000)?;
            screens
                .borrow_mut()
                .push(at_rest(&hands, &format!("music-headset-{name}"))?);
            Ok(())
        };
        keep("on")?;
        let streams = |l: &str| l.matches("bluetooth: Streaming(").count();
        let before = streams(&seen.borrow());
        hands.play(&mut qmp, &[Input::Key(Key::Wireless)])?;
        let line = "bluetooth: powered down";
        *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
        keep("off")?;
        // both off: Wi-Fi first, then Bluetooth (the button's cycle)
        for _ in 0..2 {
            hands.play(&mut qmp, &[Input::Key(Key::Wireless)])?;
        }
        *seen.borrow_mut() = until(&hands, 120, "the headset's stream again", &|l| {
            streams(l) > before
        })?;
        keep("again")
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(
        [
            "-chardev",
            "x51v-brf6150,id=bt",
            "-serial",
            "chardev:bt",
            "-icount",
            "shift=0",
        ]
        .map(String::from),
    );
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let booted = boot(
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
            timeout: Duration::from_secs(1800),
        },
    );
    let kept = dir.join("music-headset-runlog.txt");
    let _ = std::fs::write(&kept, &*seen.borrow());
    booted.map_err(|e| format!("{e}\nmusic-headset: the run log: {}", kept.display()))?;
    let screens = screens.into_inner();
    let [on, off, again] = &screens[..] else {
        return Err("music-headset: a screen is missing".into());
    };
    let dropped = differ_box(on, off).ok_or_else(|| {
        "music-headset: the headset gone, Music's screen the same: the old name kept".to_string()
    })?;
    // the output's name alone, on the deck's right edge
    if dropped.h > 40 || dropped.w > 200 {
        return Err(format!(
            "music-headset: more than the output's name changed: {dropped:?} (target/emulator/apps-music-headset-*.ppm)"
        ));
    }
    if let Some(r) = differ_box(on, again) {
        return Err(format!(
            "music-headset: the headset back, Music's screen unlike before in {r:?} (target/emulator/apps-music-headset-*.ppm)"
        ));
    }
    eprintln!(
        "    music-headset OK: with Music open the headset's name left as it dropped ({dropped:?}, nothing else changed) and came back as the OS called it again"
    );
    Ok(())
}

/// The area under the title bar two screens differ in; `None`: the same.
/// (More than 40 levels: words. A pane's corners come out 32 darker when it is
/// drawn again, R1500.)
fn differ_box(a: &[u8], b: &[u8]) -> Option<rp_draw::Rect> {
    let w = rp_today::W;
    let mut at: Option<(usize, usize, usize, usize)> = None;
    for i in 36 * w..a.len().min(b.len()) / 3 {
        if (0..3).any(|c| a[i * 3 + c].abs_diff(b[i * 3 + c]) > 40) {
            let (x, y) = (i % w, i / w);
            let (x0, y0, x1, y1) = at.unwrap_or((x, y, x, y));
            at = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
        }
    }
    at.map(|(x0, y0, x1, y1)| {
        rp_draw::Rect::new(
            x0 as u16,
            y0 as u16,
            (x1 - x0 + 1) as u16,
            (y1 - y0 + 1) as u16,
        )
    })
}

/// R681: the OS's own Wi-Fi, end to end in the emulator: the OS card
/// with both firmware files (made-up, at the ROM's sizes) and a network
/// file naming the emulator's test network (its test passphrase, never
/// anyone's), Wi-Fi handed over off. Settings' Wi-Fi row opens Wireless;
/// its switch: the OS powers the chip by its own sequence, brings it up,
/// scans channels 1-11 from its loop, then joins RetroPane-WPA2 (xtask's
/// access point, air.rs) by WPA2 once the generator is seeded, and gets
/// its address by DHCP; then Bluetooth on beside it, whose search goes in
/// slices (R673) with Wi-Fi still joined after; Wi-Fi's switch again powers
/// it down.
pub fn wifijoin(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "wifi-on") {
        return Err(format!(
            "wifijoin: the emulator has no ACX100 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    crate::osbuild::build(root)?;
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let sd = scratch(root, "wifijoin-card.img")?;
    let (mac, radio) = super::loader::wifi_firmware();
    card(
        root,
        &sd,
        &[
            ("RetroPane/wifi/acx100_dl.bin", mac),
            ("RetroPane/wifi/maxim_radio_dl.bin", radio),
            (
                "RetroPane/wifi/network.txt",
                b"RetroPane-WPA2\r\nretropane-test\r\n".to_vec(),
            ),
            ("RetroPane/bt/TIInit_3_3_48.bts", super::loader::ti_script()),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        at_rest(&hands, "wifijoin-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(
            &mut qmp,
            &tap(Shell::menu_entry(Shell::menu_row("Settings"))),
        )?;
        let line = "program: Settings read in";
        *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
        at_rest(&hands, "wifijoin-settings")?;
        let mut m = Model::new(rp_app::system::System {
            wallpapers: 10,
            ..rp_app::system::System::DEFAULT
        });
        hands.play(&mut qmp, &m.tap(Hit::Applet(rp_app_settings::WIFI_APPLET))?)?;
        let line = "program: Wireless read in";
        *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
        at_rest(&hands, "wifijoin-wireless")?;
        let mut w = Radio::new();
        w.app.show_tab(rp_app_wireless::Radio::WiFi);
        w.draw();
        // the access point on the air from now (the OS took minutes to
        // get here)
        let ap = std::thread::spawn(|| super::air::wpa2_ap(Duration::from_secs(480)));
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Switch(rp_app_wireless::Radio::WiFi))?,
        )?;
        *seen.borrow_mut() = until(&hands, 180, "the address", &|l| {
            l.contains("wi-fi: up: ")
                || l.contains("wi-fi: not up")
                || l.contains("wi-fi: not joined")
                || l.contains("wi-fi: the chip stopped")
                || l.contains("Wi-Fi stays off")
        })?;
        at_rest(&hands, "wifijoin-joined")?;
        // R1151: joined and still, the radio dozes (kit 20's never did, and
        // no test asked)
        *seen.borrow_mut() = until(&hands, 60, "the radio dozing while still", &|l| {
            l.contains("wi-fi: power save true") || l.contains("wi-fi: kept awake ")
        })?;
        // Bluetooth beside it: its own page's search
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Chip(
                rp_app_wireless::Radio::Bluetooth,
            ))?,
        )?;
        at_rest(&hands, "wifijoin-bluetooth")?;
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Switch(
                rp_app_wireless::Radio::Bluetooth,
            ))?,
        )?;
        *seen.borrow_mut() = until(&hands, 180, "the search beside Wi-Fi", &|l| {
            l.contains("bluetooth: SearchDone")
                || l.contains("bluetooth: SearchFailed")
                || l.contains("bluetooth: not started")
        })?;
        w.note(rp_app::radio::Note::Radios {
            wifi: true,
            bt: true,
        });
        at_rest(&hands, "wifijoin-searched")?;
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Chip(rp_app_wireless::Radio::WiFi))?,
        )?;
        at_rest(&hands, "wifijoin-back")?;
        // the switch off: left and powered down
        hands.play(
            &mut qmp,
            &w.tap(rp_app_wireless::Hit::Switch(rp_app_wireless::Radio::WiFi))?,
        )?;
        *seen.borrow_mut() = until(&hands, 60, "powered down", &|l| {
            l.contains("wi-fi: powered down")
        })?;
        let saw = ap.join().unwrap_or_default();
        seen.borrow_mut()
            .push_str(&format!("\n(RetroPane-WPA2 saw {:?})", saw.lines));
        Ok(())
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(super::air::air_args());
    args.extend(
        [
            "-chardev",
            "x51v-brf6150,id=bt",
            "-serial",
            "chardev:bt",
            "-icount",
            "shift=0",
        ]
        .map(String::from),
    );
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
            timeout: Duration::from_secs(1800),
        },
    )
    .map_err(|e| format!("{e}\nwifijoin: the run log so far:\n{}", seen.borrow()))?;
    let log = seen.borrow().clone();
    std::fs::write(emu_dir(root)?.join("wifijoin-runlog.txt"), &log)
        .map_err(|e| format!("wifijoin: the run log: {e}"))?;
    for want in [
        "wi-fi: asked WifiPower(true)",
        "wi-fi: the saved network \"RetroPane-WPA2\", a passphrase of 14 characters",
        // (the power-up's line since de61ec8c: "wi-fi: powered in N us
        // (stepped, loop held N us), files N us, chip up N us")
        ", chip up ",
        "wi-fi: a scan heard ",
        "the saved network heard: joining its strongest",
        "wi-fi: joining \"RetroPane-WPA2\" on channel 6 by WPA2 (PSK)",
        "wi-fi: up: ",
        "address 192.168.80.23",
        "wi-fi: power save true, waking every 1 beacons: Ok(())",
        "bluetooth: found ",
        "bluetooth: the search beside Wi-Fi: ",
        "bluetooth: SearchDone",
        "wi-fi: asked WifiPower(false)",
        "wi-fi: left",
        "wi-fi: powered down",
    ] {
        if !log.contains(want) {
            return Err(format!("wifijoin: no {want:?} in the run log:\n{log}"));
        }
    }
    if log.contains("retropane-test") {
        return Err("wifijoin: the passphrase reached the run log".into());
    }
    eprintln!(
        "    wifijoin OK: Settings' Wi-Fi row opened Wireless; its switch powered the chip by the OS's own sequence and brought it up, the OS scanned channels 1-11 from its loop, joined RetroPane-WPA2 by WPA2 and got 192.168.80.23 by DHCP; Bluetooth beside it searched in slices; the switch off left and powered down; the passphrase never logged"
    );
    Ok(())
}

/// Polls the run log (from the guest's RAM) until `done` says so, for up
/// to `secs`; the log.
pub(super) fn until(
    hands: &Hands,
    secs: u32,
    what: &str,
    done: &dyn Fn(&str) -> bool,
) -> Result<String, String> {
    for _ in 0..secs {
        let log = ram_log(hands.root, hands.wsl)?;
        if done(&log) {
            return Ok(log);
        }
        // A full log never brings the line: said at once, not after the
        // wait (`ram_log`'s marker).
        // A full log never brings the line: said at once, not after the
        // wait (`ram_log`'s marker).
        if log.contains("[run log full") {
            return Err(format!(
                "happy: {what}: the run log filled first (its 64 KiB):
{log}"
            ));
        }
        hands.hold(1000)?;
    }
    let log = ram_log(hands.root, hands.wsl)?;
    Err(format!("happy: {what} never came ({secs} s):\n{log}"))
}

/// The screen still below the bar for three looks a second apart.
pub(super) fn at_rest(hands: &Hands, name: &str) -> Result<Vec<u8>, String> {
    let mut before = hands.dump(name)?;
    let mut still = 0;
    for _ in 0..120 {
        hands.hold(1000)?;
        let now = hands.dump(name)?;
        still = if below_bar_differ(&now, &before) == 0 && now.iter().any(|&b| b != 0) {
            still + 1
        } else {
            0
        };
        before = now;
        if still >= 3 {
            return Ok(before);
        }
    }
    Err(format!("happy: the {name} screen never came to rest"))
}

/// System's three instruments in a screen dump (RGB): each has its white
/// face where the picked look puts it. Kit 22 went out with none of them:
/// this very run had saved the page without them and passed. A
/// face counts 8,000 pixels and more, a missing one none at all.
fn gauges_drawn(px: &[u8]) -> Result<(), String> {
    for (left, name) in [(25, "first"), (172, "second"), (320, "third")] {
        let white = px
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                let (x, y) = (i % rp_today::W, i / rp_today::W);
                (left..left + 134).contains(&x)
                    && (150..270).contains(&y)
                    && p.iter().min() >= Some(&200)
                    && p.iter()
                        .max()
                        .zip(p.iter().min())
                        .is_some_and(|(a, b)| a - b <= 12)
            })
            .count();
        if white < 4000 {
            return Err(format!(
                "happy: System's {name} instrument is missing ({white} pixels of its face)"
            ));
        }
    }
    Ok(())
}

/// The carousel floor's glow in a screen dump (RGB, a row `rp_today::W`
/// pixels): the floor at the sides below the cards (rows 480-595, x under
/// 110 or past 370, where no card or reflection reaches), the pixels where
/// blue leads. (The whole lower half counted the front card's reflection:
/// Games' plain cyan card read as twice the glow of Today's face.)
fn blue_glow(px: &[u8]) -> usize {
    px.chunks(3)
        .enumerate()
        .filter(|(i, p)| {
            let (x, y) = (i % rp_today::W, i / rp_today::W);
            (480..596).contains(&y)
                && !(110..370).contains(&x)
                && p.len() == 3
                && p[2] >= 40
                && u16::from(p[2]) >= u16::from(p[0]) + 25
        })
        .count()
}

/// A stroke across the screen at row `y`, from `x0` to `x1`.
pub(super) fn swipe(y: u16, x0: u16, x1: u16) -> [Input; 4] {
    let mid = (x0 + x1) / 2;
    [
        Input::PenDown { x: x0, y },
        Input::PenMove { x: mid, y },
        Input::PenMove { x: x1, y },
        Input::PenUp { x: x1, y },
    ]
}

/// The right softkey's tap.
const SOFT_RIGHT: rp_draw::Rect = rp_draw::Rect::new(320, rp_today::H as u16 - 40, 160, 40);
/// The bottom bar's left softkey.
const SOFT_LEFT: rp_draw::Rect = rp_draw::Rect::new(0, rp_today::H as u16 - 40, 160, 40);
/// The carousel's orb in the bar's middle (`rp_shell`'s `ORB`).
const ORB: rp_draw::Rect = rp_draw::Rect::new(220, rp_today::H as u16 - 40, 40, 40);

/// The ring's seven pages beside Today, as the owner walks them: a swipe
/// left on Today opens the carousel on Games, Enter opens it, the right
/// softkey through every page to System and on to Today (each page's face
/// taken as it is left), a swipe right opens the carousel on System with
/// all eight faces, Enter opens it, the D-pad
/// past System's left side to Agenda, then Start > Programs to
/// Applications and its Notes tile; each turn waited for by the
/// program's own line (`program: <page>: on <page>`).
fn ring(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    seen: &std::cell::RefCell<String>,
) -> Result<usize, String> {
    use rp_app_home::{APPLICATIONS, PAGES, Pages};
    let count = |log: &str, s: &str| log.matches(s).count();
    let pages = |log: &str| opened(log, "Pages");
    let carousels = |log: &str| count(log, "carousel: opened");
    let n0 = pages(&seen.borrow());
    // Every page's face drawn behind Today while it was still, before the
    // ring first lifts (R504, the run os-0007): each of the seven, none
    // left plain.
    let behind = |l: &str| {
        (1..=PAGES.len())
            .filter(|k| l.contains(&format!("carousel: card {k}'s face drawn behind Today")))
            .count()
    };
    *seen.borrow_mut() = until(hands, 120, "every page's face drawn behind Today", &|l| {
        behind(l) == PAGES.len()
    })?;
    // (one read back here is an older kit's: this card has none of ours yet)
    if seen.borrow().contains("'s face from the card (") {
        return Err("happy: a card an older kit drew was shown (R1230)".into());
    }
    if seen.borrow().contains("not all answered") {
        return Err(
            "happy: a page behind Today was drawn before its card questions were answered".into(),
        );
    }
    // The swipe opens the carousel with Games in the glow
    // (2026-12-05), Today's face taken, and every page's already
    // there; Enter swoops into Games.
    let c0 = carousels(&seen.borrow());
    hands.play(qmp, &swipe(470, 400, 140))?;
    *seen.borrow_mut() = until(hands, 60, "the carousel from a swipe", &|l| {
        carousels(l) > c0
    })?;
    if !seen.borrow().contains("carousel: card 0's face taken") {
        return Err("happy: the carousel opened without Today's face".into());
    }
    if !seen
        .borrow()
        .contains("carousel: opened, 8 of 8 cards with their faces")
    {
        return Err("happy: the carousel's first opening lacks a page's face".into());
    }
    let glow = blue_glow(&at_rest(hands, "happy-carousel-games")?);
    hands.play(qmp, &[Input::Key(Key::Enter)])?;
    *seen.borrow_mut() = until(hands, 60, "Games from the carousel", &|l| pages(l) > n0)?;
    at_rest(hands, "happy-ring-games")?;
    for page in &PAGES[1..] {
        let line = format!(": on {page}");
        let before = count(&seen.borrow(), &line);
        hands.play(qmp, &tap(SOFT_RIGHT))?;
        *seen.borrow_mut() = until(hands, 60, &line, &|l| count(l, &line) > before)?;
        let px = at_rest(hands, &format!("happy-ring-{}", page.to_ascii_lowercase()))?;
        if *page == "System" {
            gauges_drawn(&px)?;
        }
    }
    // Past System: Today.
    hands.play(qmp, &tap(SOFT_RIGHT))?;
    at_rest(hands, "happy-ring-today")?;
    // Every page left has left its face: the carousel again, right to
    // left this time, all eight cards with theirs and System in the glow.
    let n1 = pages(&seen.borrow());
    let c1 = carousels(&seen.borrow());
    hands.play(qmp, &swipe(470, 140, 400))?;
    *seen.borrow_mut() = until(hands, 60, "the carousel from a swipe right", &|l| {
        carousels(l) > c1
    })?;
    if !seen
        .borrow()
        .contains("carousel: opened, 8 of 8 cards with their faces")
    {
        return Err("happy: the carousel's second opening lacks a page's face".into());
    }
    at_rest(hands, "happy-carousel-system")?;
    hands.play(qmp, &[Input::Key(Key::Enter)])?;
    *seen.borrow_mut() = until(hands, 60, "System from the carousel", &|l| pages(l) > n1)?;
    at_rest(hands, "happy-ring-system-again")?;
    // The D-pad: the first press puts the glow on System's first key, the
    // next finds nothing left of it and turns to Agenda.
    let line = ": on Agenda";
    let before = count(&seen.borrow(), line);
    hands.play(qmp, &[Input::Key(Key::Left), Input::Key(Key::Left)])?;
    *seen.borrow_mut() = until(hands, 60, "Agenda by the D-pad", &|l| {
        count(l, line) > before
    })?;
    at_rest(hands, "happy-ring-agenda-dpad")?;
    // The orb in the bar's middle (2026-12-05): tapped on Agenda, the
    // ring lifts with Agenda in front; Open swoops back in.
    let c2 = carousels(&seen.borrow());
    hands.play(qmp, &tap(ORB))?;
    *seen.borrow_mut() = until(hands, 60, "the carousel from the orb", &|l| {
        carousels(l) > c2
    })?;
    let over = at_rest(hands, "happy-carousel-orb")?;
    // R577 (2026-12-06): a stroke up, held still and let go, brings the
    // ring nearer and it rests there (the ruling 2026-12-07, "A"); the
    // D-pad's Down steps it back to the overview, the same picture to the
    // pixel.
    hands.play(
        qmp,
        &[
            Input::PenDown { x: 240, y: 500 },
            Input::PenMove { x: 240, y: 470 },
            Input::PenMove { x: 240, y: 440 },
            Input::PenMove { x: 240, y: 410 },
        ],
    )?;
    hands.hold(300)?;
    hands.play(qmp, &[Input::PenUp { x: 240, y: 410 }])?;
    let near = at_rest(hands, "happy-carousel-nearer")?;
    let moved = below_bar_differ(&near, &over);
    if moved < 5_000 {
        return Err(format!(
            "happy: a stroke up in the carousel changed {moved} pixels (not brought nearer)"
        ));
    }
    // A press at the overview changes nothing (and the hands wait for the
    // screen to answer every press): Down only until it is back, a quarter
    // of the way a press, at most four.
    let mut off = usize::MAX;
    for _ in 0..4 {
        hands.play(qmp, &[Input::Key(Key::Down)])?;
        let back = at_rest(hands, "happy-carousel-further")?;
        off = below_bar_differ(&back, &over);
        if off == 0 {
            break;
        }
    }
    if off != 0 {
        return Err(format!(
            "happy: the D-pad's Down left the carousel {off} pixels off the overview"
        ));
    }
    eprintln!("    carousel: a stroke up brought it nearer ({moved} pixels), Down sent it back");
    // (A page opened logs its read-in; ": on" lines are page turns.)
    let n4 = pages(&seen.borrow());
    hands.play(qmp, &tap(SOFT_LEFT))?;
    *seen.borrow_mut() = until(hands, 60, "Agenda by Open", &|l| pages(l) > n4)?;
    at_rest(hands, "happy-ring-agenda-open")?;
    hands.play(qmp, &[Input::Key(Key::Home)])?;
    // Start > Programs: Applications; its Notes tile where the PC's
    // model of the same program drew it.
    let n2 = pages(&seen.borrow());
    hands.play(qmp, &tap(rp_shell::START))?;
    hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row(PROGRAMS_ROW))))?;
    *seen.borrow_mut() = until(hands, 60, "Applications from Start", &|l| pages(l) > n2)?;
    at_rest(hands, "happy-ring-applications-start")?;
    let cx = crate::app_mockups::mock_ctx();
    let mut m = Pages::opened(
        rp_app::system::System::DEFAULT,
        rp_app::INTENT_PAGE + APPLICATIONS,
    );
    m.draw(&mut rp_draw::Frame::new(), &cx);
    let notes = m
        .spot(rp_app_home::Hit::Program(4))
        .ok_or("happy: Applications drew no Notes tile")?;
    let n3 = opened(&seen.borrow(), "Notes");
    hands.play(qmp, &tap(notes))?;
    *seen.borrow_mut() = until(hands, 60, "Notes from Applications", &|l| {
        opened(l, "Notes") > n3
    })?;
    at_rest(hands, "happy-ring-notes")?;
    hands.play(qmp, &[Input::Key(Key::Home)])?;
    at_rest(hands, "happy-ring-home")?;
    glass(hands, qmp, seen)?;
    Ok(glow)
}

/// The glass sliders reach every card (R560; run os-0011, the user: the
/// faces kept the glass they were taken with). From Today, Start >
/// Programs to Applications, the right softkey on to System, its All
/// settings key (One Settings' shortcut, R586; below the screen since the
/// page was made fuller, bd7f83e2: reached by the D-pad, counted on the
/// page drawn here, the scroll's own way with no fling to differ) to
/// Settings' home, its Transparency slider tapped near its right end; the
/// carousel marks its faces stale (`carousel: the glass changed`) and,
/// back on Today, takes them again behind it.
fn glass(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    seen: &std::cell::RefCell<String>,
) -> Result<(), String> {
    use rp_app_home::{APPLICATIONS, Pages, SYSTEM};
    let count = |log: &str, s: &str| log.matches(s).count();
    let line = ": on System";
    let before = count(&seen.borrow(), line);
    hands.play(qmp, &tap(rp_shell::START))?;
    hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row(PROGRAMS_ROW))))?;
    hands.hold(2000)?;
    for _ in APPLICATIONS..SYSTEM {
        hands.play(qmp, &tap(SOFT_RIGHT))?;
        hands.hold(1500)?;
    }
    *seen.borrow_mut() = until(hands, 60, "System for the glass", &|l| {
        count(l, line) > before
    })?;
    let cx = crate::app_mockups::mock_ctx();
    let mut m = Pages::opened(
        rp_app::system::System::DEFAULT,
        rp_app::INTENT_PAGE + SYSTEM,
    );
    m.draw(&mut rp_draw::Frame::new(), &cx);
    let mut downs = Vec::new();
    while m.focus() != Some(rp_app_home::Hit::Screen(0)) {
        if downs.len() == 24 {
            return Err("happy: System's D-pad never reached its Brightness key".into());
        }
        m.event(rp_app::Event::Key(rp_app::Key::Down), &cx);
        m.draw(&mut rp_draw::Frame::new(), &cx);
        downs.push(Input::Key(Key::Down));
    }
    let before = opened(&seen.borrow(), "Settings");
    for d in downs {
        hands.play(qmp, &[d])?;
        hands.hold(150)?;
    }
    hands.play(qmp, &[Input::Key(Key::Enter)])?;
    *seen.borrow_mut() = until(hands, 60, "Settings from System", &|l| {
        opened(l, "Settings") > before
    })?;
    at_rest(hands, "happy-system-settings")?;
    let s = Model::new(rp_app::system::System {
        wallpapers: 10,
        ..rp_app::system::System::DEFAULT
    });
    let row = s
        .app
        .spot(Hit::Glass(1))
        .ok_or("happy: Settings' home drew no Transparency slider")?;
    let changed = "carousel: the glass changed";
    let c0 = count(&seen.borrow(), changed);
    let taken = |l: &str| count(l, "face drawn behind Today");
    let t0 = taken(&seen.borrow());
    hands.play(qmp, &tap_at((row.x + row.w - row.w / 8, row.y + row.h / 2)))?;
    *seen.borrow_mut() = until(hands, 30, "the faces marked by the glass", &|l| {
        count(l, changed) > c0
    })?;
    at_rest(hands, "happy-system-glass")?;
    hands.play(qmp, &[Input::Key(Key::Home)])?;
    *seen.borrow_mut() = until(hands, 120, "a face taken again in the new glass", &|l| {
        taken(l) > t0
    })?;
    at_rest(hands, "happy-glass-home")?;
    Ok(())
}

/// The Music app opened from the Music page's record (R763, kit os-0029):
/// its screen at rest, then Home back to Today.
fn music_app(hands: &Hands, qmp: &mut crate::screen::Qmp, name: &str) -> Result<Vec<u8>, String> {
    music_opened(hands, qmp)?;
    let px = at_rest(hands, name)?;
    hands.play(qmp, &[Input::Key(Key::Home)])?;
    hands.hold(2000)?;
    Ok(px)
}

/// The full-screen Music app opened from Today, by its page's record.
pub(super) fn music_opened(hands: &Hands, qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    for (at, rest) in music_taps()?.into_iter().zip([0, 2000, 2500, 3000]) {
        hands.play(qmp, &tap_at(at))?;
        if rest > 0 {
            hands.hold(rest)?;
        }
    }
    Ok(())
}

/// The taps from Today to the Music app: Start, Programs, the pages' Music,
/// its record.
pub(super) fn music_taps() -> Result<[(u16, u16); 4], String> {
    use rp_app_home::{MUSIC, Pages};
    let mid = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    // The record: the plain card's cover and the black-glass deck's sleeve
    // share this point (whichever the card's art gives the page).
    let cx = crate::app_mockups::mock_ctx();
    let mut m = Pages::opened(rp_app::system::System::DEFAULT, rp_app::INTENT_PAGE + MUSIC);
    m.draw(&mut rp_draw::Frame::new(), &cx);
    let r = m
        .spot(rp_app_home::Hit::Music(rp_app_home::Target::Full))
        .ok_or("happy: the Music page drew no record")?;
    Ok([
        mid(rp_shell::START),
        mid(Shell::menu_entry(Shell::menu_row(PROGRAMS_ROW))),
        mid(SOFT_RIGHT),
        (r.x + 24, r.y + 24),
    ])
}

/// The pixels (below the status bar) two screens differ in, of all.
fn differ_share(a: &[u8], b: &[u8]) -> (usize, usize) {
    let row = rp_today::W * 3;
    let from = 36 * row;
    let (a, b) = (&a[from.min(a.len())..], &b[from.min(b.len())..]);
    let n = a.len().min(b.len()) / 3;
    let d = (0..n)
        .filter(|&i| (0..3).any(|c| a[i * 3 + c].abs_diff(b[i * 3 + c]) > 24))
        .count();
    (d, n)
}

/// Modern's Start menu row of Programs (`shell/core` MENU).
const PROGRAMS_ROW: &str = "Programs";

/// A song of `album` with `jpeg` in its tag (ID3v2.3), a tone its sound.
fn song_with(album: &str, track: usize, jpeg: &[u8]) -> Vec<u8> {
    song_long(album, track, jpeg, 1)
}

/// [`song_with`], its tone (3 s) `times` over.
pub(super) fn song_long(album: &str, track: usize, jpeg: &[u8], times: usize) -> Vec<u8> {
    song_by(&format!("{album} {track}"), "Northwind", album, jpeg, times)
}

/// The same, its title and artist given.
pub(super) fn song_by(
    title: &str,
    artist: &str,
    album: &str,
    jpeg: &[u8],
    times: usize,
) -> Vec<u8> {
    let mut tag = Vec::new();
    let mut frame = |id: &[u8; 4], body: &[u8]| {
        tag.extend_from_slice(id);
        tag.extend_from_slice(&(body.len() as u32).to_be_bytes());
        tag.extend_from_slice(&[0, 0]);
        tag.extend_from_slice(body);
    };
    let words = |w: &str| [&[0u8], w.as_bytes()].concat();
    frame(b"TIT2", &words(title));
    frame(b"TPE1", &words(artist));
    frame(b"TALB", &words(album));
    frame(b"APIC", &[b"\0image/jpeg\0\x03\0", jpeg].concat());
    let n = tag.len();
    let mut out = b"ID3\x03\0\0".to_vec();
    out.extend([21, 14, 7, 0].map(|s| (n >> s) as u8 & 0x7F));
    out.extend_from_slice(&tag);
    for _ in 0..times {
        out.extend_from_slice(include_bytes!("../../../lib/mp3/data/tone-48k.mp3"));
    }
    out
}

/// R1067 (2026-12-24): the OS started twice on one card of songs with
/// covers, Music's page drawn behind Today and the Music app opened each
/// time. The first start reads each cover, decodes it and keeps it; the
/// second reads no cover's JPEG at all, and shows the same screen.
pub fn covers(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "covers-card.img")?;
    let arts: [&[u8]; 2] = [
        include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg"),
        include_bytes!("../../../shell/pim/src/jpeg_fixtures/base444.jpg"),
    ];
    let songs: Vec<(&str, Vec<u8>)> = vec![
        ("Music/A1.mp3", song_with("Blue Hour", 1, arts[0])),
        ("Music/A2.mp3", song_with("Blue Hour", 2, arts[0])),
        ("Music/B1.mp3", song_with("Harbor", 1, arts[1])),
        ("Music/B2.mp3", song_with("Harbor", 2, arts[1])),
    ];
    card(root, &sd, &songs)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let start = |name: &str| -> Result<(String, Vec<u8>), String> {
        let got = std::cell::RefCell::new((String::new(), Vec::new()));
        let run = || -> Result<(), String> {
            at_rest(&hands, &format!("covers-{name}-today"))?;
            let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
            let px = music_app(&hands, &mut qmp, &format!("covers-{name}-music"))?;
            *got.borrow_mut() = (ram_log(root, hands.wsl)?, px);
            Ok(())
        };
        boot(
            root,
            &Boot {
                image: &loader,
                marker: "OS: starting from the card",
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &["-icount", "shift=0"],
                input: None,
                during: Some(&run),
                then: None,
                timeout: Duration::from_secs(900),
            },
        )?;
        let (log, px) = got.into_inner();
        let kept = dir.join(format!("covers-{name}-runlog.txt"));
        std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
        if crashed(&log) {
            return Err(format!("covers: the image crashed:{log}"));
        }
        Ok((log, px))
    };
    let count = |log: &str, what: &str| {
        log.lines()
            .filter(|l| l.contains(what) && l.contains(" asked"))
            .count()
    };
    let (log, first) = start("first")?;
    let (read, kept) = (count(&log, "CARDCOVER"), count(&log, "CARDARTPUT"));
    if read == 0
        || kept == 0
        || log
            .lines()
            .any(|l| l.contains("CARDARTPUT") && l.contains("->") && !l.contains("-> done"))
    {
        return Err(format!(
            "covers: the first start read {read} covers and kept {kept} (each to be kept):\n{log}"
        ));
    }
    let (log, again) = start("again")?;
    let (asked, reread) = (count(&log, "CARDART "), count(&log, "CARDCOVER"));
    if asked == 0 || reread > 0 {
        return Err(format!(
            "covers: the second start asked {asked} kept covers and read {reread} again (none may be):\n{log}"
        ));
    }
    let (d, n) = differ_share(&first, &again);
    if d * 100 > n {
        return Err(format!(
            "covers: Music from the kept covers unlike its first showing: {d} of {n} pixels (target/emulator/apps-covers-*.ppm)"
        ));
    }
    eprintln!(
        "    covers OK: the first start read and decoded {read} covers and kept {kept}; the second asked {asked} and read none again; Music's screen the same but {d} of {n} pixels"
    );
    Ok(())
}

pub fn happy(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let sd = scratch(root, "happy-card.img")?;
    let game = card(root, &sd, &[])?;
    // The ring's cards as an older kit left them (`RP_FACES_KEPT`, a
    // RPSYS/FACES.RPF on the PC): `ring` wants each drawn again (R1230).
    if let Some(kept) = std::env::var_os("RP_FACES_KEPT") {
        let kept = std::fs::read(&kept).map_err(|e| format!("happy: the kept cards: {e}"))?;
        super::loader::card_put(&sd, "RPSYS/FACES.RPF", &kept, "happy")?;
    }
    eprintln!("    happy: Half-Life's file is {game}");
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let count = |log: &str, s: &str| log.matches(s).count();
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        at_rest(&hands, "happy-modern")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // 0. The ring's pages (spb-pages.md SPB-7f).
        // (The glow's blue pixels at its first opening.)
        let glow0 = ring(&hands, &mut qmp, &seen)?;
        // 0b. The Music app on the first wallpaper (its second look after
        // the wallpaper's change, step 5b).
        let music0 = music_app(&hands, &mut qmp, "happy-music-app")?;
        // 1. The six apps from Start.
        for (n, (name, _)) in rp_today::program::PROGRAMS[..MENU_ROWS.len()]
            .iter()
            .enumerate()
        {
            hands.play(&mut qmp, &tap(rp_shell::START))?;
            hands.play(
                &mut qmp,
                &tap(Shell::menu_entry(Shell::menu_row(MENU_ROWS[n]))),
            )?;
            let line = format!("program: {name} read in");
            *seen.borrow_mut() = until(&hands, 60, &line, &|l| l.contains(&line))?;
            at_rest(&hands, &format!("happy-app-{}", name.to_ascii_lowercase()))?;
            if *name != "Settings" {
                hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            }
        }
        // 1b. Wireless, from Settings' Wi-Fi row (it has no Start row,
        // docs/design/wireless.md), then Settings again for step 2.
        {
            let mut m = Model::new(rp_app::system::System {
                wallpapers: 10,
                ..rp_app::system::System::DEFAULT
            });
            hands.play(&mut qmp, &m.tap(Hit::Applet(rp_app_settings::WIFI_APPLET))?)?;
            let line = "program: Wireless read in";
            *seen.borrow_mut() = until(&hands, 60, line, &|l| l.contains(line))?;
            at_rest(&hands, "happy-app-wireless")?;
            let settings = opened(&seen.borrow(), "Settings");
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.play(&mut qmp, &tap(rp_shell::START))?;
            hands.play(
                &mut qmp,
                &tap(Shell::menu_entry(Shell::menu_row("Settings"))),
            )?;
            *seen.borrow_mut() = until(&hands, 60, "Settings again", &|l| {
                opened(l, "Settings") > settings
            })?;
            at_rest(&hands, "happy-settings-again")?;
        }
        // 2. The wallpaper: Settings' Wallpaper, a tile, Done.
        let mut sys = rp_app::system::System {
            wallpapers: 10,
            ..rp_app::system::System::DEFAULT
        };
        let mut m = Model::new(sys);
        let walls = count(&seen.borrow(), "wallpaper: ");
        hands.play(&mut qmp, &m.tap(Hit::Applet(0))?)?;
        at_rest(&hands, "happy-wallpapers")?;
        hands.play(&mut qmp, &m.tap(Hit::Tile(TILE))?)?;
        hands.dump("happy-tile")?;
        hands.play(&mut qmp, &m.done())?;
        hands.dump("happy-done")?;
        let asked: Vec<_> = core::iter::from_fn(|| m.app.change()).collect();
        if asked
            != [rp_app::system::Change::Wallpaper(
                rp_app::system::Wallpaper::Pack(TILE - 1),
            )]
        {
            return Err(format!(
                "happy: the model's Settings asked {asked:?} for tile {TILE}"
            ));
        }
        *seen.borrow_mut() = until(&hands, 60, "the wallpaper's change", &|l| {
            count(l, "wallpaper: ") > walls
        })?;
        sys.wallpaper = rp_app::system::Wallpaper::Pack(TILE - 1);
        // Settings back on its list once the wallpaper is shown (a real
        // pack's picture takes ~0.2 s to put up; the stand-in took none,
        // and a tap before then landed on the Wallpaper page).
        at_rest(&hands, "happy-wallpaper-shown")?;
        // 3. Classic, from Settings' home (Done left it there).
        hands.play(&mut qmp, &m.tap(Hit::Desktop(1))?)?;
        *seen.borrow_mut() = until(&hands, 60, "Classic", &|l| {
            l.contains("system: changed: desktop 1") && l.contains("desktop: Classic loaded")
        })?;
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        let before = at_rest(&hands, "happy-classic")?;
        // 4. Half-Life and back.
        hands.play(&mut qmp, &tap_at(classic_icon("Half-Life")?))?;
        // (a press that started nothing is said in two minutes)
        until(&hands, 120, "Game Mode's start", &|l| {
            l.contains("game: Half-Life read")
        })?;
        if game == RUNNER {
            // In the game past the run limit, still in; then Power held 3 s,
            // the way out.
            until(&hands, 600, "the map playing", &|l| {
                l.contains("rp-step: 4/5")
            })?;
            for _ in 0..IN_GAME {
                hands.hold(1000)?;
                let log = ram_log(root, hands.wsl)?;
                if log.contains("game: Game Mode out") || crashed(&log) {
                    return Err(format!(
                        "happy: the game ended before Power was held:
{log}"
                    ));
                }
                *seen.borrow_mut() = log;
            }
            hands.dump("happy-game")?;
            // Power held 3 s. The monitor serves one client: each press is
            // its own connection, closed before the hold reads the clock
            // through it.
            let power = |on: bool| {
                crate::screen::Monitor::connect(monitor_port())?
                    .query(&format!("qom-set /machine/peripheral/power pressed {on}"))
                    .map(drop)
            };
            power(true)?;
            hands.hold(3500)?;
            power(false)?;
        }
        *seen.borrow_mut() = until(&hands, LIMIT + 300, "Game Mode's way out", &|l| {
            l.contains("game: Game Mode out")
        })?;
        let after = at_rest(&hands, "happy-classic-after")?;
        // The same screen, by either path (`same_screen_differ`).
        let (far, step) = same_screen_differ(&after, &before);
        if far > CORNER_PX {
            return Err(format!(
                "happy: Classic after the game differs from before it in {far} pixels below the bar ({step} more one RGB565 step apart) (target/emulator/apps-happy-classic.ppm, apps-happy-classic-after.ppm)"
            ));
        }
        // 5. Back to Modern from Classic's Settings icon.
        let before = opened(&seen.borrow(), "Settings");
        hands.play(&mut qmp, &tap_at(classic_icon("Settings")?))?;
        *seen.borrow_mut() = until(&hands, 60, "Settings from Classic", &|l| {
            opened(l, "Settings") > before
        })?;
        sys.desktop = rp_app::system::Desktop::Classic;
        let mut m = Model::new(sys);
        hands.play(&mut qmp, &m.tap(Hit::Desktop(0))?)?;
        *seen.borrow_mut() = until(&hands, 60, "Modern", &|l| {
            l.contains("system: changed: desktop 0")
        })?;
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        at_rest(&hands, "happy-modern-again")?;
        // 5b. The Music app again, over the new wallpaper: a full-screen
        // app shows none (R201, R763), so its screen is as it was. The
        // wallpaper through it would change most of its pixels; its own
        // content (a song's time, the library read) only a few.
        let music1 = music_app(&hands, &mut qmp, "happy-music-app-again")?;
        let (d, n) = differ_share(&music0, &music1);
        if d * 4 > n {
            return Err(format!(
                "happy: the Music app's screen changed with the wallpaper in {d} of {n} pixels: the wallpaper shows through (target/emulator/apps-happy-music-app.ppm, apps-happy-music-app-again.ppm)"
            ));
        }
        eprintln!(
            "    happy: the Music app the same over two wallpapers but {d} of {n} pixels (its own content): no wallpaper through it"
        );
        // Home on Today lifts the ring (run, 2026-12-05), and after
        // Half-Life and Classic its floor's glow is still there (the run).
        // The tour outgrows the RAM's 64 KiB log by here (the emulator's
        // card log stops at the OS's taking of the card, R583): with the
        // log full, the glow below is the proof the ring opened.
        let c = count(&seen.borrow(), "carousel: opened");
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        match until(&hands, 60, "the carousel by Home", &|l| {
            count(l, "carousel: opened") > c
        }) {
            Ok(log) => *seen.borrow_mut() = log,
            Err(e) if e.contains("the run log filled first") => {
                eprintln!(
                    "    happy: the run log full before the carousel by Home: its glow checked"
                );
            }
            Err(e) => return Err(e),
        }
        let glow = blue_glow(&at_rest(&hands, "happy-carousel-after-classic")?);
        if glow * 2 < glow0 {
            return Err(format!(
                "happy: the carousel's glow after Half-Life and Classic: {glow} blue pixels, {glow0} at the first opening"
            ));
        }
        eprintln!(
            "    happy: the carousel's glow {glow} blue pixels after Classic ({glow0} at first)"
        );
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        *seen.borrow_mut() = ram_log(root, hands.wsl)?;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(u64::from(LIMIT) + 2400),
        },
    )
    .map_err(|e| format!("{e}\nhappy: the run log so far:\n{}", seen.borrow()))?;
    let log = seen.borrow().clone();
    // The run's log kept (target/emulator/happy-runlog.txt) and its
    // movements graded (R562, R571: as `emu-apps`).
    let kept = emu_dir(root)?.join("happy-runlog.txt");
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    eprint!("{}", crate::motion::verdict_emulated(&log).0);
    if crashed(&log) {
        return Err(format!("happy: the image crashed:{log}"));
    }
    let ended = if game == RUNNER {
        "game: Half-Life ended by Power held 3 s"
    } else {
        "game: Half-Life ended: report 0x0 "
    };
    if !log.contains(ended) {
        return Err(format!("happy: no `{ended}` in the run log:{log}"));
    }
    // The 3D-composed lists read back right (R471's check, R489).
    if let Some(l) = log
        .lines()
        .find(|l| l.contains("tiles unlike the reference;"))
    {
        return Err(format!("happy: a composed list unlike its reference: {l}"));
    }
    if game == RUNNER {
        for bad in ["[run log full", "out of memory", "Xash Error"] {
            if log.contains(bad) {
                return Err(format!("happy: `{bad}` in the run log:{log}"));
            }
        }
        for want in [XASH_BANNER, "rp-note: frame rate:|"] {
            if !log.contains(want) {
                return Err(format!("happy: no `{want}` in the run log:{log}"));
            }
        }
        if let Some(l) = log.lines().rfind(|l| l.contains("rp-note: frame rate:|")) {
            eprintln!("    {}", l.trim());
        }
    }
    for l in log.lines().filter(|l| {
        [
            "program:",
            "wallpaper:",
            "system: changed",
            "desktop:",
            "game: Half-Life",
            "game: Game Mode out",
        ]
        .iter()
        .any(|w| l.contains(w))
    }) {
        eprintln!("    {}", l.trim());
    }
    eprintln!(
        "    happy OK: the OS from the card with no PC; the carousel by swipe both ways (its faces taken, Enter swooping in) and by the orb on Agenda (Open back in), the ring's seven pages by softkeys, the D-pad and Start (Notes from Applications); six apps opened; a wallpaper picked; Classic, Half-Life ({game}) in Game Mode (the play line, past the run limit, left by Power held 3 s for the runner) and back with the desktop as it was (every pixel within one RGB565 step, the two paths' rounding); Modern again (screens: target/emulator/apps-happy-*.ppm)"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::gauges_drawn;

    /// Three faces pass, and any one of them missing fails.
    #[test]
    fn a_missing_instrument_fails_the_walk() {
        let page = |faces: &[usize]| {
            let mut px = vec![90u8; rp_today::W * rp_today::H * 3];
            for left in faces {
                for y in 160..260 {
                    let at = (y * rp_today::W + left + 10) * 3;
                    px[at..at + 110 * 3].fill(230);
                }
            }
            px
        };
        assert!(gauges_drawn(&page(&[25, 172, 320])).is_ok());
        for two in [[172, 320], [25, 320], [25, 172]] {
            assert!(gauges_drawn(&page(&two)).is_err());
        }
        assert!(gauges_drawn(&page(&[])).is_err());
    }
}
