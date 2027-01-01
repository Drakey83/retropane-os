//! `cargo xtask emu-drivertest` (R1151): run 2's touch and button parts
//! (`images/drivertest`) in Calculator's place on the image, done as the user
//! will do them, before the user is asked to: each part's screen, its figure
//! in the run log, the way back to Today.
//!
//! The figures here are the emulator's and say nothing of the X51v. A drag
//! moves only as fast as the PC can ask, so the drag may end in NOT QUITE;
//! then GO ON is what is checked.

use super::apps::{Hands, card_parts, tap};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_draw::Rect;
use rp_shell::{Input, Shell};

/// The program's crosses, in turn.
const AT: [(u16, u16); 5] = [(48, 64), (432, 64), (48, 576), (432, 576), (240, 320)];

/// The row of the list's third place, the speeds ("Speeds" in the test's
/// `BEGIN`).
const CARDS_ROW: u16 = 304;

/// The check; `build`: its images only, so the emulator isn't held while
/// they compile.
pub fn drivertest(root: &Path, build: bool) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    // The build that records 300 pen samples, not 8,000: with the SD card the
    // OS's own and no CF card, nothing empties the log here, and the first
    // four crosses' samples filled it (2026-12-25).
    // The rest as the drivers' visit has it. With `RP_DRIVERTEST_BATTERY` the
    // battery's run is in it too (R659): the 2700G's memory asleep and the
    // lower voltage have a card of their own.
    let battery = std::env::var_os("RP_DRIVERTEST_BATTERY").is_some();
    let mut envs = vec![("RP_TODAY_DRIVERS", "1")];
    if battery {
        envs.extend([
            ("RP_DRAW_RUN", "1"),
            ("RP_LOW_VOLTS", "1"),
            ("RP_STILL_SLEEP", "1"),
        ]);
    }
    // `RP_DRIVERTEST_ALONE`: the night's run, opened by itself, every part
    // that wants a hand left out, home by itself. Nothing is touched here.
    // `RP_DRIVERTEST_ORDER`: the SD write order's run instead (R1344), with
    // nobody there either: `both` orders, for a spare card alone (it is marked
    // so here), or the `new` one.
    let order = std::env::var("RP_DRIVERTEST_ORDER").ok();
    let both = match order.as_deref() {
        None | Some("new") => false,
        // (the failing round over again, the slow way first)
        Some("over") => false,
        // (the sound mixer timed, then the SD card's rounds: R1339, R1494)
        Some("mixer") => false,
        // (the CF card read each way, nothing written: R1159)
        Some("cf") => false,
        Some("both") => true,
        Some(o) => {
            return Err(format!(
                "RP_DRIVERTEST_ORDER={o}: both, new, over, mixer or cf"
            ));
        }
    };
    let over = order.as_deref() == Some("over");
    let mixer = order.as_deref() == Some("mixer");
    let cf_reads = order.as_deref() == Some("cf");
    // `RP_DRIVERTEST_UNMARKED`: the card not marked: nothing may be written.
    let unmarked = std::env::var_os("RP_DRIVERTEST_UNMARKED").is_some();
    let order = order.is_some();
    if order {
        let which = match (over, both) {
            _ if mixer => "mixer",
            _ if cf_reads => "cf",
            (true, _) => "over",
            (_, true) => "both",
            _ => "new",
        };
        envs.push(("RP_DRIVERTEST_ORDER", which));
    }
    let alone = order || std::env::var_os("RP_DRIVERTEST_ALONE").is_some();
    if alone {
        envs.push(("RP_TODAY_AUTO_APP", "4"));
    } else {
        // The film chip's stand-in (21 KB), for the film part with somebody
        // there: the X51v has the chip itself, and nobody opens a film alone.
        envs.push(("RP_TODAY_FILM_TWIN", "1"));
    }
    // `RP_DRIVERTEST_CARDS=<image>`: the cards' part alone, of an image built
    // before (the very bytes that go to the X51v), begun by a tap on the list.
    let cards = std::env::var_os("RP_DRIVERTEST_CARDS").map(PathBuf::from);
    let image = match &cards {
        Some(image) => root.join(image),
        None => variant_image_envs(root, "rp-today", &envs)?,
    };
    if build {
        crate::usb::driver_test(root)?;
        return Ok(());
    }
    // `RP_DRIVERTEST_NEW`: the last key alone ("New speeds"), with a CF card
    // of known bytes in: nothing may be written to it.
    let new = std::env::var_os("RP_DRIVERTEST_NEW").is_some() || cf_reads;
    let cf = scratch(root, "drivertest-cf.img")?;
    let mut x = 0x9E37_79B9u32;
    let noise: Vec<u8> = (0..if new { 6u32 << 20 } else { 0 })
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    if new {
        let data = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 64 * 1024,
            sectors_per_cluster: 8,
            files: &[rp_fat::format::Entry {
                name: "noise.bin",
                data: &noise,
            }],
            blocked_clusters: &[],
            ballast: 0,
        });
        std::fs::write(&cf, data).map_err(|e| format!("{}: {e}", cf.display()))?;
    }
    let cf_was = if new { std::fs::read(&cf).ok() } else { None };
    let cf_drive = drive_arg(root, "ide", &cf)?;
    let extra = ["-icount", "shift=0", "-drive", &cf_drive];
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (disk, _) = super::apps::card(&release, 64 * 1024 * 1024)?;
    let sd = scratch(root, "drivertest-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let (pe, stem) = crate::usb::driver_test(root)?;
    for (part, data) in card_parts(&stem, &pe) {
        super::loader::card_put(&sd, &part, &data, "drivertest")?;
    }
    if both && !unmarked {
        super::loader::card_put(
            &sd,
            "SPARE.TXT",
            b"nothing on this card is wanted\r\n",
            "drivertest",
        )?;
    }
    lined_up(&sd)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let shots = root.join("target").join("emu-drivertest");
    std::fs::create_dir_all(&shots).map_err(|e| e.to_string())?;
    let failed: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let log = || super::game::ram_log(hands.root, hands.wsl);
    let logged = |what: &str| -> Result<bool, String> {
        for _ in 0..20 {
            if log()?.contains(what) {
                return Ok(true);
            }
            hands.hold(500)?;
        }
        Ok(false)
    };
    let need = |what: &str| -> Result<(), String> {
        if logged(what)? {
            Ok(())
        } else {
            Err(format!("drivertest: {what:?} never in the run log"))
        }
    };
    let walk = |qmp: &mut crate::screen::Qmp| -> Result<(), String> {
        let shot = |name: &str| -> Result<(), String> {
            let png = crate::ui_preview::png_rgb(
                rp_today::W as u32,
                rp_today::H as u32,
                &hands.dump(name)?,
            );
            std::fs::write(shots.join(format!("{name}.png")), png).map_err(|e| e.to_string())
        };
        // Every part's page is another: a screen that stays the same isn't the
        // test's, whatever its words in the log say.
        let last = std::cell::RefCell::new(Vec::new());
        let new_page = || -> Result<(), String> {
            let now = hands.dump("page")?;
            let was = last.replace(now.clone());
            let off = now
                .chunks(3)
                .zip(was.chunks(3))
                .filter(|(a, b)| a != b)
                .count();
            if !was.is_empty() && off < 1_000 {
                return Err(format!(
                    "drivertest: the test isn't on the screen ({off} pixels changed since the part before)"
                ));
            }
            Ok(())
        };
        let press = |qmp: &mut crate::screen::Qmp, x, y, ms| -> Result<(), String> {
            touch(qmp, &Action::TouchDown(x, y))?;
            hands.hold(ms)?;
            touch(qmp, &Action::TouchUp)?;
            hands.hold(500)
        };
        let begin = |qmp: &mut crate::screen::Qmp, n: u32| -> Result<(), String> {
            new_page()?;
            shot(&format!("part-{n}"))?;
            press(qmp, 240, 560, 200)?;
            need(&format!("part {n}, try 1"))
        };
        if cards.is_some() {
            for _ in 0..240 {
                if log()?.contains("auto: opens app 4") {
                    break;
                }
                hands.hold(1_000)?;
            }
            hands.hold(2_000)?;
            // (the list's third: `Test`'s own places)
            press(qmp, 124, CARDS_ROW, 200)?;
            need("begun at")?;
            for _ in 0..120 {
                if log()?.contains("files CF: no card") {
                    break;
                }
                hands.hold(2_000)?;
            }
            let l = log()?;
            for line in l.lines().filter(|l| l.contains("group: SD")) {
                println!("{line}");
            }
            for area in [
                "proof",
                "rp-group-b.tmp",
                "on an erase block",
                "half a block off",
            ] {
                let good = format!("group: SD {area} compared: 4194304 bytes, 0 differ");
                let n = l.lines().filter(|l| l.contains(&good)).count();
                if n != 3 {
                    return Err(format!("drivertest: {good:?} {n} times, not 3"));
                }
            }
            all_by_dma(&l)?;
            return if ["READ BACK WRONG", "still there", "REFUSED"]
                .iter()
                .any(|w| l.contains(w))
            {
                Err("drivertest: the card's part went wrong".into())
            } else {
                Ok(())
            };
        }
        if over {
            wait_replay(&log)?;
            return shot("over-done");
        }
        if mixer {
            // (R1339: six rounds, then the SD card's three; the figures here are
            // the PC's, only that each round is timed clean is checked)
            for _ in 0..120 {
                if log()?.contains("rounds done") {
                    break;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
            need("rounds done")?;
            let l = log()?;
            for line in l.lines().filter(|l| l.contains("group: ")) {
                println!("{line}");
            }
            let n = |w: &str| l.lines().filter(|l| l.contains(w)).count();
            let got = (
                n("group: mixer ") - n("group: mixer by stage"),
                n("group: mixer by stage"),
            );
            if got != (6, 1)
                || n("group: code fetch: ") != 1
                || n("not timed") + n("mixer left out") + n("READ BACK WRONG") + n("REFUSED") != 0
            {
                return Err(format!(
                    "drivertest: the mixer's run gave {got:?} rounds whole, by stage"
                ));
            }
            if n("group: SD write 4096 KiB: ") == 0
                || n("group: SD read 4096 KiB: ") != n(" KB/s, 0 bytes differ")
            {
                return Err("drivertest: the SD card's rounds not read back right".into());
            }
            return shot("mixer-done");
        }
        if cf_reads {
            for _ in 0..120 {
                if log()?.contains("rounds done") {
                    break;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
            need("rounds done")?;
            let l = log()?;
            let cf: Vec<&str> = l.lines().filter(|l| l.contains("group: CF")).collect();
            for l in &cf {
                println!("{l}");
            }
            let n = |w: &str| cf.iter().filter(|l| l.contains(w)).count();
            let got = (
                n("by 16-bit port"),
                n("again, the card reads the same"),
                n("NOT "),
            );
            if got != (6, 3, 0) {
                return Err(format!(
                    "drivertest: the CF card's ways gave {got:?}, not 6 by the port, 3 back, none wrong"
                ));
            }
            return shot("cf-done");
        }
        if order {
            // Four of its 31 rounds, both turns' orders twice: every byte
            // moved here costs the PC far more than the guest's clock says,
            // so it is watched by its log and not by that clock. The way to
            // the end is the unmarked card's run, which has all 31.
            const ROUNDS: usize = 4;
            let over = format!("group: SD order round {ROUNDS} over");
            let mut seen = (0, std::time::Instant::now());
            for _ in 0..720 {
                let l = log()?;
                let n = l.lines().filter(|l| l.contains("group: SD order")).count();
                if l.contains("rounds done") || l.contains(&over) {
                    break;
                }
                if n != seen.0 {
                    seen = (n, std::time::Instant::now());
                } else if seen.1.elapsed() > Duration::from_secs(600) {
                    shot("order-stands-still")?;
                    return Err(format!(
                        "drivertest: the order's run stands still, {n} lines"
                    ));
                }
                std::thread::sleep(Duration::from_secs(5));
            }
            let l = log()?;
            let l = l.split_inclusive(&over).next().unwrap_or_default();
            let lines = |w: &str| l.lines().filter(|l| l.contains(w)).count();
            for line in l.lines().filter(|l| l.contains("group: SD order pass 1")) {
                println!("{line}");
            }
            if both && unmarked {
                return if lines("isn't marked as spare, nothing written") == 1
                    && lines("group: SD order pass") == 0
                    && lines("its own file made") == 0
                {
                    shot("order-refused")
                } else {
                    Err("drivertest: a card not marked as spare was not left alone".into())
                };
            }
            let clean = ": 128 by DMA, 0 refused, 0 told at the stop, 0 failed, 0 bytes wrong,";
            let got = (
                lines(&format!(" OLD{clean}")),
                lines(&format!(" NEW{clean}")),
                lines("untouched part compared: 4194304 bytes, 0 differ"),
            );
            if got != (if both { 8 } else { 0 }, 8, ROUNDS) {
                return Err(format!(
                    "drivertest: the order's run gave {got:?} clean old, new, untouched"
                ));
            }
            for bad in [
                "never answered",
                "READ BACK WRONG",
                "still there",
                "REFUSED",
            ] {
                if l.contains(bad) {
                    return Err(format!("drivertest: {bad:?} in the run log"));
                }
            }
            return shot("order-done");
        }
        if alone {
            // (its longest quiet part is under two minutes of the X51v's
            // time: ten here with no line of its own, and it stands still)
            let (mut lines, mut still) = (0, std::time::Instant::now());
            for _ in 0..480 {
                let l = log()?;
                if l.contains("no film named clip") {
                    break;
                }
                let own = |l: &&str| l.contains("program: Drivers") || l.contains("group: ");
                let n = l.lines().filter(own).count();
                if n != lines {
                    (lines, still) = (n, std::time::Instant::now());
                } else if still.elapsed() > Duration::from_secs(600) {
                    shot("alone-stands-still")?;
                    return Err(format!(
                        "drivertest: stands still, its last line {:?}",
                        l.lines().rfind(own).unwrap_or("none")
                    ));
                }
                busy(hands.hold(5_000))?;
            }
            for what in [
                "auto: opens app 4",
                "the long sound asked",
                "sound: tone 6 at ",
                "light done",
                "group: 3D small triangles: ",
                "group: 3D textured",
                "group: mixer left out",
                "group: thread switch",
                "group: SD order round 14 over",
                "group: SD transfers by DMA",
                "group: SD proof compared: 4194304 bytes, 0 differ",
                "group: SD rp-group-b.tmp compared: 4194304 bytes, 0 differ",
                "group: SD on an erase block compared: 4194304 bytes, 0 differ",
                "group: SD half a block off compared: 4194304 bytes, 0 differ",
                "group: SD commands of 192 KiB",
                "bytes compared, 0 wrong in ",
                "group: SD files write runs",
                "group: SD commands compared: 3932160 bytes, 0 differ",
                "group: SD its own file made: ",
                " by the FIFO, fell back 0 times",
                " by DMA (allowed), ",
                "place, on an erase block",
                "place, half a block off",
                "wi-fi done",
                "battery left out: nobody there",
                "part 8 left out: nobody there",
                "no film named clip",
            ] {
                need(what)?;
            }
            let l = log()?;
            // The long sound really was long: a beep in its place would have
            // no gaps either.
            let long = l
                .lines()
                .find(|l| l.contains("sound: tone 6 at "))
                .and_then(|l| {
                    l.split(" asked for, ")
                        .nth(1)?
                        .split(' ')
                        .next()?
                        .parse()
                        .ok()
                })
                .unwrap_or(0u32);
            if !(19_500..22_000).contains(&long) {
                return Err(format!("drivertest: the 20 s sound lasted {long} ms"));
            }
            for l in l.lines().filter(|l| l.contains("sound: the chip ran dry")) {
                println!("{l}");
            }
            for line in l.lines().filter(|l| l.contains("group: ")) {
                println!("{line}");
            }
            for bad in [
                "never answered",
                "light done, back at 0%",
                "not timed",
                "small triangles: no figure",
                "the picture WRONG",
                "STALLED",
                "READ BACK WRONG",
                "still there",
                "REFUSED",
            ] {
                if l.contains(bad) {
                    return Err(format!("drivertest: {bad:?} in the run log"));
                }
            }
            if !l.contains(", 0 bytes differ") {
                return Err("drivertest: the card's file didn't read back the same".into());
            }
            rounds_right(&l)?;
            return shot("alone-done");
        }
        hands.hold(3000)?;
        new_page()?;
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Calculator"))))?;
        hands.hold(3000)?;
        shot("list")?;
        if new {
            press(qmp, 350, 568, 200)?;
            need("begun at New speeds")?;
            for _ in 0..60 {
                if log()?.contains("rounds done") {
                    break;
                }
                busy(hands.hold(5_000))?;
            }
            need("rounds done")?;
            shot("new-speeds-cf")?;
            let l = log()?;
            for l in l.lines().filter(|l| l.contains("group: ")) {
                println!("{}", l.trim());
            }
            for (what, times) in [
                ("group: 2700G bus at Windows Mobile's timing: 0 of ", 3),
                ("group: 2700G bus at ours timing: 0 of ", 3),
                ("group: CF reading by 16-bit port", 6),
                ("again, the card reads the same", 3),
            ] {
                let n = l.lines().filter(|l| l.contains(what)).count();
                if n != times {
                    return Err(format!("drivertest: {what:?} {n} times, not {times}"));
                }
            }
            for bad in ["NOT ", "nothing changed", "never answered"] {
                if l.lines().any(|l| l.contains("group: ") && l.contains(bad)) {
                    return Err(format!("drivertest: {bad:?} in the run log"));
                }
            }
            return press(qmp, 240, 560, 200);
        }
        // by itself: the sounds and the light, about a minute and a half, then
        // the speeds
        hands.hold(30_000)?;
        shot("hands-off")?;
        hands.hold(80_000)?;
        need("sound 8 while on")?;
        need("light done")?;
        // then the engines and the cards timed (the SD card alone is in here)
        shot("speeds")?;
        for _ in 0..120 {
            if log()?.contains("wi-fi done") {
                break;
            }
            busy(hands.hold(5_000))?;
        }
        rounds_right(&log()?)?;
        for what in [
            "group: board chip read",
            "group: screen refresh",
            "group: 2D fill",
            "group: 2D copy",
            "group: 3D ",
            "group: SD write 4096 KiB",
            "group: SD read 4096 KiB",
            "group: files CF: no card",
            "rounds done",
            // (the emulator has no Wi-Fi: said, and passed)
            "group: wi-fi: no address in 60 s, not measured",
        ] {
            need(what)?;
        }
        for bad in [
            "never answered",
            "READ BACK WRONG",
            "STALLED",
            "still there",
        ] {
            if log()?.contains(bad) {
                return Err(format!("drivertest: {bad:?} in the run log"));
            }
        }
        if !log()?.contains(", 0 bytes differ") {
            return Err("drivertest: the card's file didn't read back the same".into());
        }
        // on each card and each file's place on it (ADR-0036 decision 6)
        for what in ["place, on an erase block", "place, half a block off"] {
            need(what)?;
        }
        // the battery's run, if in: this X51v never leaves its dock, so the
        // run gives up after its three minutes and the test goes on
        shot("battery")?;
        press(qmp, 240, 560, 200)?;
        need("battery begun")?;
        hands.hold(4_000)?;
        shot("two-moves")?;
        if battery {
            hands.hold(200_000)?;
            need("draw: begun, the lower voltage not allowed")?;
            need("battery run over")?;
        } else {
            need("no battery run in this build")?;
        }
        shot("radio")?;
        hands.hold(163_000)?;
        need("bluetooth done")?;
        hands.hold(107_000)?;
        need("wi-fi idle done")?;
        begin(qmp, 1)?;
        for k in 0..10 {
            let (x, y) = AT[k % 5];
            if k == 3 {
                shot("cross")?;
            }
            press(qmp, x, y, 500)?;
        }
        // The shell takes one line of a program's an event, and a part's end
        // says two or three: each figure is looked for a part later, when
        // touches have come after it.
        begin(qmp, 2)?;
        for &(x, y) in &AT[..3] {
            touch(qmp, &Action::TouchDown(x, y))?;
            hands.hold(3000)?;
            shot("hold")?;
            hands.hold(4000)?;
            shot("lift")?;
            touch(qmp, &Action::TouchUp)?;
            hands.hold(500)?;
        }
        need("BENCH touch_miss")?;
        begin(qmp, 3)?;
        for i in 0..400u16 {
            touch(qmp, &Action::TouchDown(140 + (i % 20) * 10, 300))?;
            hands.hold(10)?;
            if i % 40 == 39 && log()?.contains("touch_rate_counts") {
                break;
            }
        }
        touch(qmp, &Action::TouchUp)?;
        hands.hold(500)?;
        // the line waits for the next event the program is given
        press(qmp, 240, 300, 200)?;
        need("touch_rate_counts")?;
        need("BENCH touch_wander")?;
        if log()?.contains("part 3, try 1: no figure") {
            shot("not-quite")?;
            hands.play(qmp, &tap(Rect::new(252, 508, 204, 84)))?;
            need("part 3 left out")?;
        }
        for (n, want) in [(4, 20), (5, 40)] {
            // (the touch above may have begun part 4 already)
            if !log()?.contains(&format!("part {n}, try 1")) {
                begin(qmp, n)?;
            }
            for i in 0..want {
                if i == 7 {
                    shot(&format!("presses-{n}"))?;
                }
                qmp.key("ret", true)?;
                hands.hold(90)?;
                qmp.key("ret", false)?;
                hands.hold(if n == 4 { 600 } else { 90 })?;
            }
            hands.hold(1500)?;
        }
        begin(qmp, 6)?;
        shot("hold-switch")?;
        press(qmp, 240, 560, 200)?;
        need("BENCH hold_presses 0")?;
        for (n, ms) in [(7, 41_000), (8, 25_000)] {
            begin(qmp, n)?;
            shot(&format!("asked-{n}"))?;
            hands.hold(ms)?;
            need(&format!("part {n} done"))?;
        }
        shot("film")?;
        // (no film on this card)
        hands.hold(33_000)?;
        need("no film named clip")?;
        shot("done")?;
        press(qmp, 240, 560, 200)?;
        need("button_slow program 20, other keys 0")?;
        need("button_fast program 40, other keys 0")?;
        hands.hold(1500)?;
        shot("today")?;
        // opened again: the list waits, and its last key asks for the bus
        // timings no other part runs
        if log()?.contains("group: 2700G bus") || log()?.contains("group: CF reading") {
            return Err("drivertest: the new speeds ran without their own tap".into());
        }
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Calculator"))))?;
        hands.hold(18_000)?;
        shot("list-again")?;
        press(qmp, 350, 568, 200)?;
        need("begun at New speeds")?;
        hands.hold(20_000)?;
        shot("new-speeds")?;
        let l = log()?;
        for (what, times) in [
            ("group: 2700G bus at Windows Mobile's timing: 0 of ", 3),
            ("group: 2700G bus at ours timing: 0 of ", 3),
            ("rounds done", 2),
        ] {
            let n = l.lines().filter(|l| l.contains(what)).count();
            if n != times {
                return Err(format!("drivertest: {what:?} {n} times, not {times}"));
            }
        }
        for bad in ["NOT RIGHT", "NOT THE SAME", "nothing changed"] {
            if l.contains(bad) {
                return Err(format!("drivertest: {bad:?} in the run log"));
            }
        }
        press(qmp, 240, 560, 200)?;
        hands.hold(1500)
    };
    // Both orders: over once its rounds are checked. The way home from the
    // middle of a round's writes took the guest's clock past the wait for a
    // tap (2026-12-28); the new order's run and the unmarked card's go home.
    let stays = both && !unmarked;
    let run = || -> Result<(), String> {
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        if let Err(e) = walk(&mut qmp) {
            *failed.borrow_mut() = Some(e);
            hands.press_key(&mut qmp, "f4").ok();
        }
        if stays {
            let kept = scratch(root, "drivertest-runlog.txt")?;
            let l = log()?;
            std::fs::write(&kept, &l).map_err(|e| format!("{}: {e}", kept.display()))?;
            return if crashed(&l) {
                Err(format!("drivertest: not a clean run ({})", kept.display()))
            } else {
                Ok(())
            };
        }
        hands.hold(1500)?;
        let entries = Shell::menu_entries(true, false);
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(1000)?;
        let back: [Input; 2] = tap(Shell::menu_entry(entries - 1));
        hands.play(&mut qmp, &back)?;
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
            extra: &extra[..if new { 4 } else { 2 }],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: (!stays).then_some("RPL END"),
            timeout: Duration::from_secs(5000),
        },
    )?;
    if stays {
        return failed.borrow().clone().map_or(Ok(()), Err);
    }
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("drivertest: the image never came back to the loader")?;
    let kept = scratch(root, "drivertest-runlog.txt")?;
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in log.lines().filter(|l| {
        [
            "program: Drivers",
            "edge to its press",
            "sound: tone",
            "group: ",
        ]
        .iter()
        .any(|w| l.contains(w))
    }) {
        eprintln!("    {}", l.trim());
    }
    if let Some(e) = failed.borrow().clone() {
        return Err(format!("{e} ({}, {})", kept.display(), shots.display()));
    }
    // (the loader keeps its run log on this card too: the file is judged)
    if let Some(was) = cf_was {
        let now = std::fs::read(&cf).map_err(|e| format!("{}: {e}", cf.display()))?;
        let at = was
            .windows(16)
            .position(|w| *w == noise[..16])
            .ok_or("drivertest: the CF card's file isn't on it")?;
        if now.get(at..at + noise.len()) != Some(&noise[..]) {
            return Err("drivertest: the CF card's file was written to".into());
        }
    }
    if crashed(log) || log.contains("did not return") {
        return Err(format!("drivertest: not a clean run ({})", kept.display()));
    }
    eprintln!(
        "    drivertest OK: every part done and left ({})",
        shots.display()
    );
    Ok(())
}

/// The card image at `sd` laid out as real cards are: its partition moved so
/// that its files' first sector is a multiple of 4 MB. The one the checks
/// format has its clusters off every erase block, and the test's part on one
/// never ran (2026-12-28).
fn lined_up(sd: &Path) -> Result<(), String> {
    const S: usize = 512;
    const ERASE: usize = 8192;
    let e = |e: std::io::Error| format!("{}: {e}", sd.display());
    let mut old = std::fs::read(sd).map_err(e)?;
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let start = word(&old, 454) as usize;
    let boot = &old[start * S..(start + 1) * S];
    let reserved = usize::from(u16::from_le_bytes([boot[14], boot[15]]));
    let files = reserved + usize::from(boot[16]) * word(boot, 36) as usize;
    let to = (start + files).next_multiple_of(ERASE) - files;
    let volume = old.split_off(start * S);
    old.resize(to * S, 0);
    old[454..458].copy_from_slice(&(to as u32).to_le_bytes());
    old.extend_from_slice(&volume);
    old.resize(old.len().next_power_of_two(), 0);
    std::fs::write(sd, old).map_err(e)
}

/// A look between two polls of the log: the guest's clock at a crawl is no
/// fault there. An instruction is a nanosecond of its time (`-icount
/// shift=0`), so a test that keeps the processor busy runs about 30 times
/// slower than the PC, which is just where `guest_hold`'s limit lies: the
/// SD order's rounds failed on it twice, 4,987 and 4,975 of 5,000 ms, with
/// every byte right (2026-12-28). A clock that stops is still a fault.
fn busy(held: Result<(), String>) -> Result<(), String> {
    match held {
        Err(e) if e.contains("the guest's clock crawled") => Ok(()),
        r => r,
    }
}

/// What both runs prove of the timed rounds: the SD write order's 28 passes
/// clean and the old order never run, the small triangles timed three
/// times, and the card's own rounds written by DMA.
fn rounds_right(l: &str) -> Result<(), String> {
    let clean = " NEW: 128 by DMA, 0 refused, 0 told at the stop, 0 failed, 0 bytes wrong,";
    let passes = l.lines().filter(|l| l.contains(clean)).count();
    if passes != 28 || l.contains(" OLD: ") {
        return Err(format!(
            "drivertest: {passes} of 28 clean passes of the SD write order, or the old order ran"
        ));
    }
    let small = "group: 3D small triangles: ";
    if l.lines().filter(|l| l.contains(small)).count() != 3 {
        return Err("drivertest: the small triangles were not timed three times".into());
    }
    all_by_dma(l)
}

/// Whether every write run of each round of the card went by DMA but those
/// that made the test's own file, which go the OS's own way.
fn all_by_dma(log: &str) -> Result<(), String> {
    let count = |l: &str, before: &str, after: &str| -> Option<u32> {
        let l = l.split_once(before)?.1;
        l.split_once(after)?.0.trim().parse().ok()
    };
    let mut made = None;
    let mut rounds = 0;
    for l in log.lines() {
        if let Some(n) = count(l, "SD its own file made: ", " write runs") {
            made = Some(n);
        } else if let Some(n) = count(l, "by DMA (allowed), ", " by the FIFO")
            && l.contains("group: SD write runs")
        {
            if made.take() != Some(n) || count(l, "write runs: ", " by DMA").unwrap_or(0) == 0 {
                return Err(format!("drivertest: writes not by DMA: {}", l.trim()));
            }
            rounds += 1;
        }
    }
    if rounds == 3 {
        Ok(())
    } else {
        Err(format!("drivertest: {rounds} rounds of the SD card, not 3"))
    }
}

/// R1344's failing round over again: watched by its log until it is over,
/// then [`replay`]'s judgement.
fn wait_replay(log: &dyn Fn() -> Result<String, String>) -> Result<(), String> {
    let mut seen = (0, std::time::Instant::now());
    let l = loop {
        let l = log()?;
        if l.contains("rounds done") {
            break l;
        }
        let n = l.lines().filter(|l| l.contains("group: SD over")).count();
        if n != seen.0 {
            seen = (n, std::time::Instant::now());
        } else if seen.1.elapsed() > Duration::from_secs(300) {
            return Err(format!("drivertest: the replay stands still, {n} lines"));
        }
        std::thread::sleep(Duration::from_secs(3));
    };
    for line in l.lines().filter(|l| {
        l.contains("SD over write runs")
            || l.contains("SD over round")
            || l.contains("LOST")
            || l.contains("writes of [")
            || l.contains("before pass")
            || l.contains("sent again")
            || l.contains("lost nothing in")
            || l.contains("the card: maker")
            || l.contains("all rounds")
            || l.contains("old way lost")
    }) {
        println!("{line}");
    }
    replay(&l)
}

/// What its log says where no write is ever lost: twenty-six rounds of two
/// passes or eight, none lost but the one command left out on purpose, which is
/// seen, holds the pass before's words and is right after one more try.
fn replay(l: &str) -> Result<(), String> {
    let lines = |w: &str| l.lines().filter(|l| l.contains(w)).count();
    let got = (
        lines(": LOST 0x0, 0 bytes differ of 3932160, after one more try 0x0, then 0x0"),
        lines(
            "LeftOut pass 537: LOST 0x100000, 65536 bytes differ of 3932160, after one more try 0x0, then 0x0",
        ),
        lines("piece 20 at sector"),
        lines("it holds pass Some(536)'s"),
        lines("SD over write runs: 0 by DMA (not allowed)")
            + 100 * lines(" by DMA (allowed), 2 by the FIFO, fell back 0 times"),
        lines(": done true, "),
        lines(": lost nothing in 3 of 3"),
        lines("the card: maker 0x"),
        lines("the old way lost in 0 of 3: A ROUND THAT LOST NOTHING PROVES LITTLE"),
    );
    if got != (177, 1, 1, 1, 323, 43, 7, 1, 1) {
        return Err(format!("drivertest: the rounds gave {got:?}"));
    }
    for bad in ["READ BACK WRONG", "still there", "REFUSED", "stopped"] {
        if l.lines().any(|l| l.contains("group: ") && l.contains(bad)) {
            return Err(format!("drivertest: {bad:?} in the run log"));
        }
    }
    Ok(())
}
