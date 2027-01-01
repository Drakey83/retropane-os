//! The loader's own checks and the images it runs on screen: boot timing, handover, CF detect, night light, display calibration, looks, screen measure, refresh, scene, crash reports, hangs and the run limit.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Boots the resident loader the way HaRET does (a raw binary away from its
/// home, so it must move itself), sends it the first-light image over the
/// serial port, and checks that image runs: relocation, the protocol, the
/// CRC check and the hand-off, end to end.
pub fn boot_loader(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let light = dir.join("rp-light.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-light"), &light)?;
    let payload = std::fs::read(&light).map_err(|e| format!("{}: {e}", light.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    if !output.contains("RPL OK") {
        return Err("loader: no `RPL OK` before the image started".into());
    }
    check_boot(&output, &["boot_loader_ready"])?;
    // The run log the loader sent after first light returned to it.
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("loader: no run log after the image returned")?;
    if !log.contains("all steps OK") || !log.contains(LIGHT_MARKER) {
        return Err(format!("loader: the run log is incomplete:{log}"));
    }
    eprint!("    run log as the PC receives it:{log}");
    eprintln!(
        "    loader OK: moved itself home, took a {} byte image over serial, CRC checked, \
         started it, and sent its run log back when it returned",
        payload.len()
    );
    Ok(())
}

/// What the emulated CPLD last had written to `latch`.
fn latch_value(mon: &mut crate::screen::Monitor, latch: &str) -> Result<u32, String> {
    let said = mon.query(&format!("qom-get /machine/peripheral/cpld {latch}"))?;
    said.lines()
        .find_map(|l| l.trim().parse().ok())
        .ok_or_else(|| format!("boardbit: {latch} read {said:?}"))
}

/// One of the emulated GPIO block's registers, read from outside.
fn gpio_word(mon: &mut crate::screen::Monitor, at: u32) -> Result<u32, String> {
    let said = mon.query(&format!("xp /1wx {:#x}", 0x40E0_0000 + at))?;
    said.split_once("0x")
        .and_then(|(_, h)| u32::from_str_radix(h.split_whitespace().next()?, 16).ok())
        .ok_or_else(|| format!("boardbit: GPIO {at:#x} read {said:?}"))
}

/// The SD slot's lines (GPIO32, 92, 109-112): outputs, functions, levels.
type SlotLines = ([bool; 6], [u32; 6], [bool; 6]);

fn slot_lines(mon: &mut crate::screen::Monitor) -> Result<SlotLines, String> {
    // each word asked once: a question takes some 50 ms
    let mut words = std::collections::BTreeMap::new();
    let mut word = |at: u32| -> Result<u32, String> {
        if let Some(&v) = words.get(&at) {
            return Ok(v);
        }
        let v = gpio_word(mon, at)?;
        words.insert(at, v);
        Ok(v)
    };
    let mut l: SlotLines = Default::default();
    for (i, pin) in [32u32, 92, 109, 110, 111, 112].into_iter().enumerate() {
        let bank = |low: u32| {
            if pin < 96 {
                low + pin / 32 * 4
            } else {
                low + 0x100
            }
        };
        l.0[i] = word(bank(0x0C))? >> (pin % 32) & 1 != 0;
        l.1[i] = word(0x54 + pin / 16 * 4)? >> (pin % 16 * 2) & 3;
        l.2[i] = word(bank(0))? >> (pin % 32) & 1 != 0;
    }
    Ok(l)
}

/// GPIO81 (the infrared part's shutdown) goes high, then low again.
fn watch_infrared(mon: &mut crate::screen::Monitor) -> Result<(), String> {
    for (want, what) in [(true, "never went high"), (false, "stayed high")] {
        let mut clock = GuestClock::start(mon, "boardbit")?;
        while (gpio_word(clock.mon, 0x08)? >> 17 & 1 != 0) != want {
            if clock.ms()? > 60_000 {
                return Err(format!("boardbit: GPIO81 {what}"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    eprintln!("    board bit: GPIO81 went high and low again");
    Ok(())
}

/// One board bit changed and put back (`rp-boardbit`, R740), the step in
/// `RP_BOARDBIT`, on Windows Mobile's own CPLD table and with an SD card in:
/// the emulated chip itself is watched from outside (the program's word
/// isn't taken for it), what it was about to do is on the card, and the
/// image is home by itself. With `RP_BOARDBIT_FAIL` too, a build that fails
/// on purpose: the bits come back all the same.
pub fn boot_loader_boardbit(root: &Path) -> Result<(), String> {
    let step = std::env::var("RP_BOARDBIT").unwrap_or_else(|_| "look".into());
    let fail = std::env::var("RP_BOARDBIT_FAIL").ok();
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    // (a build that fails on purpose never lies beside the real ones' names)
    let image = match &fail {
        None => dir.join(format!("rp-boardbit-{step}.bin")),
        Some(f) => dir.join(format!("never-load-boardbit-{step}-{f}.bin")),
    };
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-boardbit"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let mut input = rp_loadproto::control_frame("name boardbit");
    input.extend(rp_loadproto::frame(&payload));
    let sd = scratch(root, "sd-boardbit.img")?;
    cardlog_card(&sd, b"another file: must stay as it is", 0)?;
    // the register, its bits while changed, and as found
    let watched: Option<(&str, u32, u32, u32)> = match step.as_str() {
        "light-power" => Some(("latch-1a", 0x0008, 0x0008, 0x0006)),
        "light-low" => Some(("latch-10", 0x8F00, 0x8500, 0x1000)),
        "light-notice" => Some(("latch-10", 0x8F00, 0x8400, 0x1000)),
        "dock-port" => Some(("latch-14", 0x0004, 0x0004, 0x0008)),
        "sd-power" => Some(("latch-16", 0x0001, 0x0000, 0x0003)),
        _ => None,
    };
    let watch = || -> Result<(), String> {
        let mut mon = crate::screen::Monitor::connect(monitor_port())?;
        if step == "infrared" {
            return watch_infrared(&mut mon);
        }
        let Some((latch, mask, changed, found)) = watched else {
            return Ok(());
        };
        let lines = (step == "sd-power")
            .then(|| slot_lines(&mut mon))
            .transpose()?;
        let mut clock = GuestClock::start(&mut mon, "boardbit")?;
        while latch_value(clock.mon, latch)? & mask != changed {
            if clock.ms()? > 60_000 {
                return Err(format!("boardbit: {latch} never changed"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut clock = GuestClock::start(&mut mon, "boardbit")?;
        if lines.is_some() {
            // no power: every line a plain output, low
            let off = slot_lines(clock.mon)?;
            if off != ([true; 6], [0; 6], [false; 6]) {
                return Err(format!("boardbit: the slot off, its lines {off:?}"));
            }
        }
        let mut now = found;
        let mut took = 0;
        while took < 30_000 {
            now = latch_value(clock.mon, latch)?;
            took = clock.ms()?;
            if now == found {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if now != found {
            return Err(format!(
                "boardbit: {latch} left at {now:#06x}, found {found:#06x}"
            ));
        }
        if let Some(was) = lines {
            std::thread::sleep(Duration::from_millis(200));
            let back = slot_lines(&mut mon)?;
            if (back.0, back.1) != (was.0, was.1) || was.1 != [2, 1, 1, 1, 1, 1] {
                return Err(format!("boardbit: the lines were {was:?}, are {back:?}"));
            }
            eprintln!("    board bit: the slot's six lines low while it was off, then as found");
        }
        eprintln!(
            "    board bit: {latch} changed, back to {found:#06x} after {took} ms of its own time"
        );
        Ok(())
    };
    let mut args = wm_cpld_table_args();
    // the slot's lines outputs, as Windows Mobile left them on the X51v
    // (GPDR1-3, probe-2026-10-11.md); the emulator starts every pin an input
    // but the voltage's three and GPIO81 (38 and 81 share these words)
    for (at, bits) in [(0x10, 0x41u32), (0x14, 0x1002_0000), (0x10C, 0x1_E000)] {
        args.push("-device".into());
        args.push(format!(
            "loader,addr={:#x},data={bits:#x},data-len=4",
            0x40E0_0000u32 + at
        ));
    }
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&input, "RPL OK sha256")),
            during: Some(&watch),
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT,
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("boardbit: no run log after the image returned")?;
    // the emulated pin may not be the plain output Windows Mobile leaves:
    // refusing it is then the right answer
    let refused = step == "infrared" && log.contains("not the plain output at 0");
    let ok = format!("RETROPANE-BOARDBIT-OK {step}");
    let wants: &[&str] = match fail.as_deref() {
        _ if refused => &[],
        None if step == "look" => &["table: ", &ok],
        None => &["next: ", "put back:", &ok],
        Some("fault") => &["next: ", "put back:", "NOT DONE: a fault in the change"],
        Some("limit") => &["next: ", "FAULT RunLimit"],
        Some(_) => &["next: ", "PANIC", "asked for"],
    };
    let card = joined_card_log(&sd, &sd, "boardbit", 1).map_err(|e| format!("boardbit: {e}"))?;
    for want in wants {
        for (which, text) in [("run log", log), ("card's log", card.as_str())] {
            if !text.contains(want) {
                return Err(format!("boardbit: no {want:?} in the {which}:{text}"));
            }
        }
    }
    if fail.is_some() && log.contains(&ok) {
        return Err(format!("boardbit: failed on purpose, yet OK:{log}"));
    }
    eprintln!(
        "    board bit {step}{} OK{}: back at the loader:{log}",
        fail.map_or(String::new(), |f| format!(" ({f} on purpose)")),
        if refused { " (refused)" } else { "" }
    );
    Ok(())
}

/// Three registers read as found (`rp-asfound`, R740) under the loader:
/// each line is in the run log and the image is home by itself.
pub fn boot_loader_asfound(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-asfound.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-asfound"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("asfound: no run log after the image returned")?;
    for want in ["RTTR: ", "RCSR: ", "KPKDI", "ASFOUND-OK"] {
        if !log.contains(want) {
            return Err(format!("asfound: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!("    as found OK: three reads, back at the loader:{log}");
    Ok(())
}

/// Hand-over facts (items 72 and 77): `rp-handover` under the loader, with
/// Windows Mobile's CPLD shadow table in RAM as at HaRET's hand-off. The
/// loader adopts the table first (its start), so the image finds
/// RetroPane's table with Windows Mobile's bits in it; the hand-off record
/// shows no DMA left running (the loader stops its own) and the 2700G
/// handed out with no fixed wait.
pub fn boot_loader_handover(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-handover.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-handover"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let args = wm_cpld_table_args();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("handover: no run log after the image returned")?;
    for want in [
        "handoff: DMA running 00000000, stopped",
        "table @A8001320: 53435052",
        "shadow from RetroPane's table:",
        " 02=00FD",
        " 10=1000",
        " 12=000F",
        " 16=0003",
        " 18=0004",
        " 1C=000C",
        "HANDOVER-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("handover: no {want:?} in the run log:{log}"));
        }
    }
    eprint!("    run log:{log}");
    eprintln!(
        "    hand-over OK: no fixed wait for the 2700G; the CPLD shadow adopted from Windows Mobile's table by the loader, then shared with the image"
    );
    Ok(())
}

/// The CF detect diagnostic (`rp-cfdetect`) under the loader: it reads the
/// three detect signals as found, with the slot off through its 30 s watch,
/// and powered again, logs each, and returns with the slot powered. (The
/// emulator's slot is empty and its GPIO13 works unpowered, so this checks
/// the image's run, not the device's answer: docs/hw/emulator.md.)
pub fn boot_loader_cfdetect(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-cfdetect.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-cfdetect"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT + Duration::from_secs(40),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("cfdetect: no run log after the image returned")?;
    for want in [
        " ms as found: GPIO13 ",
        " ms slot off: GPIO13 ",
        "PULL THE CF CARD OUT NOW",
        "PUSH IT BACK IN NOW",
        " ms end, slot off: GPIO13 ",
        " ms powered 1 s: GPIO13 ",
        "CFDETECT-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("cfdetect: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!("    cf detect OK: every stage ran and was logged, back at the loader");
    Ok(())
}

/// Wi-Fi's first device step (`rp-wifiprobe`, R444) under the loader, both
/// ways Windows Mobile can hand over (the CPLD's shadow and latches as
/// `wm_cpld_table_args_wifi` puts them):
///
/// - Wi-Fi off (the X51v's measured hand-over, 2026-12-07): it logs the
///   power bits as found (the power-down's state), the socket-0 timings,
///   says it leaves the socket untouched, and returns.
/// - Wi-Fi on (the emulated CPLD's `wifi-on`, the fork's ACX100 model in
///   socket 0, R569 step 4): the window's first words, and the ID through
///   the address/data pair at `0x900` is the ACX100's, `0x8400104C`.
pub fn boot_loader_wifiprobe(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "wifi-on") {
        return Err(format!(
            "wifiprobe: the emulator has no ACX100 (the CPLD's `wifi-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-wifiprobe.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-wifiprobe"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    for wifi in [false, true] {
        let mut args = wm_cpld_table_args_wifi(wifi);
        if wifi {
            args.extend(["-global".to_string(), "x51v-cpld.wifi-on=true".to_string()]);
        }
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: None,
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                timeout: BOOT_TIMEOUT + Duration::from_secs(20),
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("wifiprobe: no run log after the image returned")?;
        let common = [
            "step 1 of 3: power as found",
            "  GPIO89 (reset) ",
            "step 2 of 3: socket 0 as found",
            "  MCMEM0 0x",
            "step 3 of 3: the chip",
            "WIFIPROBE-OK",
        ];
        let off = [
            "  power step 1: CPLD 0x02 bit 0x0040 set",
            "  power step 5: CPLD 0x10 bit 0x0008 clear",
            "Wi-Fi is off: the socket is not touched",
        ];
        let on = [
            "  power step 2: CPLD 0x1C bit 0x0001 set",
            "  power step 5: CPLD 0x10 bit 0x0008 set",
            // R649: low while the chip runs (the X51v with Wi-Fi on)
            "  GPIO89 (reset) 0",
            "  window +0x00: 0x",
            "  register 0x900 through the pair: 0x8400104C (the ACX100's ID",
        ];
        let way: &[&str] = if wifi { &on } else { &off };
        for want in common.iter().chain(way) {
            if !log.contains(want) {
                let name = if wifi { "on" } else { "off" };
                return Err(format!(
                    "wifiprobe (Wi-Fi {name}): no {want:?} in the run log:{log}"
                ));
            }
        }
    }
    eprintln!(
        "    wifi probe OK: read only, every step logged; Wi-Fi off: the power-down's bits, the socket untouched; Wi-Fi on: the ACX100's ID 0x8400104C through the pair; back at the loader both times"
    );
    Ok(())
}

/// Wi-Fi's second device step (`rp-wifistart`, R569) under the loader, on
/// the fork's ACX100 model (rp-v0.36.0): a FAT card holding a MAC firmware
/// file made here (the real one is the user's, never in the repository:
/// its size, 43,532 B, with a true checksum and length over seeded
/// bytes). Three runs:
///
/// - Wi-Fi handed over off: the chip is not touched.
/// - On, the file true: the ID, then the start: the download read back the
///   same and the firmware "up".
/// - On, one byte of the file flipped: refused whole before a byte reaches
///   the chip (the ID never asked).
pub fn boot_loader_wifistart(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "wifi-on") {
        return Err(format!(
            "wifistart: the emulator has no ACX100 (the CPLD's `wifi-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-wifistart.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-wifistart"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let (file, radio) = wifi_firmware();
    let mut torn = file.clone();
    torn[20_000] ^= 0x10;
    // (name, Wi-Fi on, the firmware, the lines wanted, over the air)
    type Run<'a> = (&'a str, bool, &'a [u8], &'a [&'a str], bool);
    let runs: [Run; 4] = [
        (
            "off",
            false,
            &file,
            &[
                "power bits not all set",
                "Wi-Fi is off: the chip is not touched",
            ],
            false,
        ),
        (
            "on",
            true,
            &file,
            &[
                "power bits all set, GPIO89 (reset) 0",
                "RetroPane/wifi/acx100_dl.bin: 43532 bytes, image 43524 bytes, checksum and length true",
                "  the ACX100's ID",
                "  firmware up: reset, 43524 bytes downloaded and read back the same",
                // the firmware's own words before the host lays the map
                // (R649: the X51v's chip, code to 0xAA00, pool to 0xFD44)
                "  code ends 0xAA00, queues 0x0-0x0, pool 0x0-0xFD44",
                "  radio up: 1968 bytes at 0xAA00, read back the same",
                // Windows Mobile's bring-up: WEP 1 KiB, the templates'
                // 0x260 bytes, the rings from 0xB060, the pool on 256
                "16 to send at 0xB060, 32 to receive at 0xB360, blocks from 0xDD40",
                "  map: 0 AA00 AA00 AE00 AE00 B060 B060 B9F0 BA00 FD44",
                // the level at the descriptor's +0x2C and the header's +6
                // (R648), each received frame chained in 256-byte blocks
                "  heard \"RetroPane-AP\" 02:52:50:00:00:01 listening on 6: channel 6, open, up to 11000 kbit/s, level 80 (-60 dBm, provisional); R648: header +4..+8 [00, 00, 50, 00], descriptor +2B 00 +2C 50",
                // the scan ends once the network is heard (R652), so no
                // probe is sent here (R662: the chained send's check)
                "  scan done: 1 networks ",
                // JOIN in Windows Mobile's layout, open authentication and
                // association answered by the model's access point
                "step 8 of 11: joining RetroPane-AP",
                "  joined RetroPane-AP on channel 6: association ID 1, 2 requests",
                "step 9 of 11: the keys and a sealed frame",
                "  open network: no keys, nothing sealed",
            ],
            false,
        ),
        (
            // the model's air to xtask's RetroPane-WPA2 (air.rs): WPA2's
            // whole join, the handshake by `rp_wlan` on both sides, then
            // CCMP each way and the group key
            "on, over the air",
            true,
            &file,
            &[
                "  heard \"RetroPane-WPA2\" 02:52:50:00:00:02 listening on 6: channel 6, WPA2, up to 11000 kbit/s, level 80 (-60 dBm, provisional)",
                "step 8 of 11: joining RetroPane-WPA2",
                "  joined RetroPane-WPA2 on channel 6: association ID 1, 2 requests",
                "step 9 of 11: the keys and a sealed frame",
                "  keys agreed in ",
                ", group key 1",
                "  sealed ping answered sealed, a group frame opened",
                // rp-net over the sealed link: DHCP with Rapid Commit (two
                // messages), the address announced, the gateway by ARP, a ping
                "step 10 of 11: an address and a ping",
                "  address 192.168.80.23/24 in ",
                " us (1 DHCP messages sent)",
                "  gateway 192.168.80.1 at 02:52:50:00:00:02",
                // R662: 600 bytes each way, chained across blocks
                "  ping to the gateway answered in ",
                // ADR-0041 S2: the power-save step through rp-wifi's link
                "  power save off: power block ",
                "pings answered 10 of 10",
                "  the link (rp-wifi): Stats { delivered: ",
            ],
            true,
        ),
        (
            "on, the file damaged",
            true,
            &torn,
            &["RetroPane/wifi/acx100_dl.bin: refused whole (BadImage), nothing sent"],
            false,
        ),
    ];
    for (name, wifi, firmware, wants, over_air) in runs {
        let sd = wifi_card(root, firmware, &radio, "wifistart-card.img")?;
        let mut args = wm_cpld_table_args_wifi(wifi);
        if wifi {
            args.extend(["-global".to_string(), "x51v-cpld.wifi-on=true".to_string()]);
        }
        // the access point listens before the emulator starts
        let ap = over_air.then(|| {
            args.extend(super::air::air_args());
            std::thread::spawn(|| super::air::wpa2_ap(Duration::from_secs(150)))
        });
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                // over the air the image goes on to R655's measures (about
                // a minute of pings, idles and bursts at real time)
                timeout: BOOT_TIMEOUT + Duration::from_secs(if over_air { 140 } else { 30 }),
            },
        );
        let seen = ap.map(|t| t.join().unwrap_or_default());
        // a run that never returned says what the access point saw (its
        // last lines are where the image stopped talking)
        let output = output.map_err(|e| match &seen {
            Some(s) => format!(
                "{e}
    RetroPane-WPA2 saw: {:?}",
                s.lines
            ),
            None => e,
        })?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("wifistart: no run log after the image returned")?;
        if let Some(seen) = &seen
            && !seen.done
        {
            return Err(format!(
                "wifistart ({name}): RetroPane-WPA2 never finished: {:?}{log}",
                seen.lines
            ));
        }
        // the handshake's first message resent means one was lost on the
        // way in (a real access point resends too): shown, not failed, so
        // a pattern across runs can be read
        if let Some(seen) = &seen {
            let ones = seen.lines.iter().filter(|l| *l == "message 1 sent").count();
            if ones > 1 {
                eprintln!(
                    "    note: RetroPane-WPA2 sent message 1 {ones} times: {:?}",
                    seen.lines
                );
            }
        }
        for want in wants.iter().chain(&["RETROPANE-WIFISTART-OK"]) {
            if !log.contains(want) {
                return Err(format!(
                    "wifistart (Wi-Fi {name}): no {want:?} in the run log:{log}"
                ));
            }
        }
        if name != "on" && !over_air && log.contains("the ACX100's ID") {
            return Err(format!(
                "wifistart (Wi-Fi {name}): the chip was asked:{log}"
            ));
        }
    }
    eprintln!(
        "    wifi start OK: Wi-Fi off, the chip untouched; on, the ACX100's ID, the MAC firmware started, the memory map read, the radio's firmware up, the rings laid, a scan hearing the modelled RetroPane-AP and a six-block probe sent along its chain, RetroPane-AP joined (JOIN, authentication, association); over the air, RetroPane-WPA2 joined, the 4-way handshake checked on both sides and frames sealed each way and by the group key, then an address by DHCP (Rapid Commit), the gateway by ARP and a 600-byte ping chained across receive blocks, all sealed, and the power-save step's pings through rp-wifi's link; a damaged file refused whole before the chip; back at the loader each time"
    );
    Ok(())
}

/// The two firmware files as the ROM holds them (checksum, length, image)
/// over seeded bytes, at their ROM sizes (43,532 B and 1,976 B): the real
/// ones are the user's, never in the repository.
pub(crate) fn wifi_firmware() -> (Vec<u8>, Vec<u8>) {
    // A firmware file as the ROM holds one: checksum, length, image.
    let body: Vec<u8> = (0..43_524u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let mut file = vec![0u8; 4];
    file.extend_from_slice(&(body.len() as u32).to_le_bytes());
    file.extend_from_slice(&body);
    let sum = file[4..]
        .iter()
        .fold(0u32, |s, &b| s.wrapping_add(u32::from(b)));
    file[..4].copy_from_slice(&sum.to_le_bytes());
    // The radio's, the same shape at its ROM size (1,976 B).
    let rbody: Vec<u8> = (0..1_968u32)
        .map(|i| (i.wrapping_mul(40_503) >> 8) as u8)
        .collect();
    let mut radio = vec![0u8; 4];
    radio.extend_from_slice(&(rbody.len() as u32).to_le_bytes());
    radio.extend_from_slice(&rbody);
    let rsum = radio[4..]
        .iter()
        .fold(0u32, |s, &b| s.wrapping_add(u32::from(b)));
    radio[..4].copy_from_slice(&rsum.to_le_bytes());
    (file, radio)
}

/// A FAT card holding the firmware files (`firmware` the MAC's), written
/// to the emulator's scratch as `name`.
fn wifi_card(root: &Path, firmware: &[u8], radio: &[u8], name: &str) -> Result<PathBuf, String> {
    let blank = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(Disk(blank), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("{name}: {}", e.name()))?;
    vol.put(
        "RetroPane/wifi/acx100_dl.bin",
        firmware,
        &mut vec![0u8; 64 * 1024],
    )
    .map_err(|e| format!("{name}: {}", e.name()))?;
    vol.put(
        "RetroPane/wifi/maxim_radio_dl.bin",
        radio,
        &mut vec![0u8; 64 * 1024],
    )
    .map_err(|e| format!("{name}: {}", e.name()))?;
    let sd = scratch(root, name)?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    Ok(sd)
}

/// The Wi-Fi service alone (`rp-wifinet`, ADR-0041 S3) under the loader:
/// `rp_wifi::radio::Radio` and `rp_wifi::session::Session` with no test
/// steps of their own. Two runs:
///
/// - Wi-Fi handed over off, over the air: our own power-up (R681) brings
///   the chip up, then everything the next run checks.
/// - On, over the air to xtask's RetroPane-WPA2 (air.rs): the chip up,
///   the network heard, WPA2 joined, keyed and addressed by the session,
///   the gateway by ARP, 10 pings of 600 bytes, then 10 s idle served from
///   the interrupt line with the ring never unread past R3's 100 ms.
pub fn boot_loader_wifinet(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "wifi-on") {
        return Err(format!(
            "wifinet: the emulator has no ACX100 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-wifinet.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-wifinet"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let (file, radio) = wifi_firmware();
    let sd = wifi_card(root, &file, &radio, "wifinet-card.img")?;
    // (name, Wi-Fi on, the lines wanted)
    let runs: [(&str, bool, &[&str]); 2] = [
        (
            "off, over the air",
            false,
            &[
                "  found off (GPIO89 1)",
                "  our power-down: off; our power-up: running in ",
                "the interrupt line taken",
                "  heard \"RetroPane-WPA2\" on channel 6, WPA2, level 80 (-60 dBm)",
                "  WPA2 (PSK): joined at ",
                "  pings answered 10 of 10",
                "chip errors 0; still up true",
            ],
        ),
        (
            "on, over the air",
            true,
            &[
                "  found powered and running (GPIO89 0)",
                "  our power-down: off; our power-up: running in ",
                "  no network file: the emulator's test networks",
                "  both firmwares checked whole",
                "the interrupt line taken",
                "  heard \"RetroPane-WPA2\" on channel 6, WPA2, level 80 (-60 dBm)",
                "  WPA2 (PSK): joined at ",
                "address 192.168.80.23 at ",
                "  gateway 192.168.80.1 at [02, 52, 50, 00, 00, 02]",
                "  pings answered 10 of 10",
                // ADR-0041 S3c: rp_net::stack over the session, a lookup
                // and a page from the gateway's server (air.rs)
                "  example.com is 192.168.80.1 (",
                "  the router's page: 47 bytes in ",
                "us, \"HTTP/1.0 200 OK\"",
                "(R3: under 100000)",
                "chip errors 0; still up true",
                // step 8 rejoins by WPA2 only on a WPA2/WPA3 network; the
                // emulator's is WPA2 alone (the X51v's mixed one checks it)
                "step 8 of 8: joined again by WPA2",
                "  the network takes one kind only: step 6 was it",
            ],
        ),
    ];
    for (name, wifi, wants) in runs {
        let mut args = wm_cpld_table_args_wifi(wifi);
        if wifi {
            args.extend(["-global".to_string(), "x51v-cpld.wifi-on=true".to_string()]);
        }
        args.extend(super::air::air_args());
        let ap = Some(std::thread::spawn(|| {
            // past the longest run (it ends when the emulator closes the air)
            super::air::wpa2_ap(Duration::from_secs(300))
        }));
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                // the generator isn't run here; the pings and the 10 s idle
                // at real time
                timeout: BOOT_TIMEOUT + Duration::from_secs(60),
            },
        );
        let seen = ap.map(|t| t.join().unwrap_or_default());
        let output = output.map_err(|e| match &seen {
            Some(s) => format!("(Wi-Fi {name}) {e}\n    RetroPane-WPA2 saw: {:?}", s.lines),
            None => format!("(Wi-Fi {name}) {e}"),
        })?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("wifinet: no run log after the image returned")?;
        for want in wants.iter().chain(&["RETROPANE-WIFINET-OK"]) {
            if !log.contains(want) {
                return Err(format!(
                    "wifinet (Wi-Fi {name}): no {want:?} in the run log (RetroPane-WPA2 saw {:?}):{log}",
                    seen.as_ref().map(|s| &s.lines)
                ));
            }
        }
    }
    eprintln!(
        "    wifi service OK: Wi-Fi off, our power-up brought the chip up and it joined; on, our power-down and power-up first, rp-wifi's Radio brought the chip up and heard RetroPane-WPA2, its Session joined, keyed and addressed it (DHCP), the gateway answered ARP and 10 pings of 600 bytes, rp_net's stack looked a name up and read the gateway's page over TCP, and 10 s idle was served from the chip's interrupt line with the ring never unread 100 ms; back at the loader each time"
    );
    Ok(())
}

/// Bluetooth's first device step (`rp-btstart`) under the loader, on the
/// fork's BRF6150 model (a chardev behind the BTUART, rp-v0.40.0): a FAT
/// card holding a script made here in TI's format (the real one is the
/// user's, never in the repository). Three runs:
///
/// - Bluetooth handed over off: the radio powered up by Dell's sequence
///   and down again at the end, as found (R670, 89079d0b: the test images
///   need no Windows Mobile switch).
/// - On, the script true: HCI's version names TIInit_3_3_48.bts, the
///   script checked whole and run answer by answer, the address read.
/// - On, the script cut short: refused whole before a byte is sent.
pub fn boot_loader_btstart(root: &Path) -> Result<(), String> {
    let cut_short = |name: &str| name.ends_with("cut short");
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "btstart: the emulator has no BRF6150 (the CPLD's `bt-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-btstart.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-btstart"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let script = ti_script();
    let cut = &script[..script.len() - 30];
    let runs: [(&str, bool, &[u8], &[&str]); 3] = [
        (
            "off",
            false,
            &script,
            &[
                "power bits and reset not all set",
                "  powered up by Dell's sequence: CPLD 0x16 bit 3, 0x10 bit 2",
                "set up: 2 commands answered as the script waits",
                "the radio's address 00:52:50:42:54:01",
                "the radio powered down again, as found",
            ],
        ),
        (
            "on",
            true,
            &script,
            &[
                "115200 baud, 8N1, flow control, FIFO on",
                "maker 13, subversion 0x0DB0: TIInit_3_3_48.bts",
                "RetroPane/bt/TIInit_3_3_48.bts:",
                "6 actions, checked whole",
                "set up: 2 commands answered as the script waits",
                "the radio's address 00:52:50:42:54:01",
                // rp-bt against the fork's three devices (rp-v0.43.0): each
                // listed as it answers, nearest first, names after; the
                // phone never answers its page
                // TI's sleep (rp-v0.44.0): the radio sleeps in the idle,
                // step 7's first command wakes it
                "idle 400 ms: the radio went to sleep (TI's HCILL), answered",
                "step 7 of 7: devices in range",
                "  1 listed at ",
                "  3 listed at ",
                ", signal measured",
                "  02:52:50:42:4B:01 class 002540 -45 dBm: \"RetroPane Keyboard\"
  02:52:50:53:48:02 class 200404 -62 dBm: \"RetroPane Headset\"
  02:52:50:48:50:03 class 5A020C -78 dBm: no name (no answer)",
            ],
        ),
        (
            "on, the script cut short",
            true,
            cut,
            &["refused whole", "nothing sent"],
        ),
    ];
    for (name, bt, file, wants) in runs {
        let sd = bt_card(root, file, "btstart-card.img")?;
        let mut args = super::wm_cpld_table_args_radios(false, bt);
        if bt {
            args.extend(["-global".to_string(), "x51v-cpld.bt-on=true".to_string()]);
        }
        args.extend(["-chardev", "x51v-brf6150,id=bt", "-serial", "chardev:bt"].map(String::from));
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                timeout: BOOT_TIMEOUT + Duration::from_secs(30),
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("btstart: no run log after the image returned")?;
        for want in wants.iter().chain(&["RETROPANE-BTSTART-OK"]) {
            if !log.contains(want) {
                return Err(format!(
                    "btstart (Bluetooth {name}): no {want:?} in the run log:{log}"
                ));
            }
        }
        // a script cut short is refused before a byte is sent; the radio
        // found off is powered up and runs it whole (R670)
        if cut_short(name) && log.contains("set up:") {
            return Err(format!("btstart (Bluetooth {name}): the script ran:{log}"));
        }
    }
    eprintln!(
        "    bt start OK: found off, the radio powered up, run whole and powered down again; on, HCI's version naming TI's script, the script checked whole and run answer by answer, the radio's address read, devices in range listed nearest first and named; a cut script refused whole; back at the loader each time"
    );
    Ok(())
}

/// A script in TI's format for the fork's BRF6150 (the real one is the
/// user's, never in the repository): a vendor command and its answer, the
/// serial change to 921,600 with flow control, a pause, HCI Reset and its
/// answer, and a comment.
pub(super) fn ti_script() -> Vec<u8> {
    let action = |kind: u16, d: &[u8]| {
        let mut a = kind.to_le_bytes().to_vec();
        a.extend_from_slice(&(d.len() as u16).to_le_bytes());
        a.extend_from_slice(d);
        a
    };
    let wait = |opcode: u16| {
        let ev = [4u8, 0x0E, 4, 1, opcode as u8, (opcode >> 8) as u8, 0];
        let mut d = 1000u32.to_le_bytes().to_vec();
        d.extend_from_slice(&(ev.len() as u32).to_le_bytes());
        d.extend_from_slice(&ev);
        d
    };
    let mut script = b"BTSB".to_vec();
    script.resize(32, 0);
    script.extend(action(1, &[1, 0x36, 0xFF, 4, 0x00, 0x10, 0x0E, 0x00]));
    script.extend(action(2, &wait(0xFF36)));
    let mut serial = 921_600u32.to_le_bytes().to_vec();
    serial.extend_from_slice(&1u32.to_le_bytes());
    script.extend(action(3, &serial));
    script.extend(action(4, &10u32.to_le_bytes()));
    script.extend(action(1, &[1, 0x03, 0x0C, 0]));
    script.extend(action(2, &wait(0x0C03)));
    script.extend(action(6, b"a comment, never sent"));
    script
}

/// A card holding `script` as TI's script, for the Bluetooth images.
fn bt_card(root: &Path, script: &[u8], name: &str) -> Result<PathBuf, String> {
    bt_card_of(root, script, name, SD_IMAGE_BYTES)
}

/// [`bt_card`] of `bytes` (a 60 s song needs 10.6 MB).
fn bt_card_of(root: &Path, script: &[u8], name: &str, bytes: usize) -> Result<PathBuf, String> {
    let blank = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (bytes / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(Disk(blank), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("{name}: {}", e.name()))?;
    vol.put(
        "RetroPane/bt/TIInit_3_3_48.bts",
        script,
        &mut vec![0u8; 64 * 1024],
    )
    .map_err(|e| format!("{name}: {}", e.name()))?;
    let sd = scratch(root, name)?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    Ok(sd)
}

/// `data` written to `path` on the card image `sd` (a song, a sealed
/// store).
pub(crate) fn card_put(sd: &Path, path: &str, data: &[u8], name: &str) -> Result<(), String> {
    let mut vol = rp_fat::AnyVolume::mount(
        Disk(std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?),
        rp_fat::format::PARTITION_START,
    )
    .map_err(|e| format!("{name}: {}", e.name()))?;
    vol.put(path, data, &mut vec![0u8; 64 * 1024])
        .map_err(|e| format!("{name}: {}", e.name()))?;
    std::fs::write(sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))
}

/// Bluetooth's keyboard and controller step (`rp-bthid`, ADR-0033 P-S3)
/// under the loader, on the fork's BRF6150 with its connections
/// (rp-v0.47.0). Two runs:
///
/// - The keyboard in range: found by its class, paired with a 16-digit PIN
///   from ADR-0029's generator (the model takes any 16 digits), the link
///   encrypted, both HID channels open in the boot protocol, "hi" typed and
///   Esc ending it, the stream measured.
/// - A controller in its place (the chardev's id `btpad`): paired with
///   "0000", its layout read from its SDP record (in ACL pieces), its
///   buttons and stick shown, the stream measured.
pub fn boot_loader_bthid(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "bthid: the emulator has no BRF6150 (the CPLD's `bt-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-bthid.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-bthid"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = bt_card(root, &ti_script(), "bthid-card.img")?;
    // the emulated controller's row (5250:4B01) is one of our own in the
    // image's list (`services/devdb/lists/pads.txt`)
    let runs: [(&str, &str, &[&str]); 2] = [
        (
            "keyboard",
            "bt",
            &[
                "  the radio's address 00:52:50:42:54:01",
                "  ACL: 8 buffers of 339 bytes",
                "  a keyboard: 02:52:50:42:4B:01 \"RetroPane Keyboard\" class 002540 -45 dBm",
                "  no known quirks (Android's list)",
                // ADR-0029's generator from the fork's 32 kHz ticks (R669:
                // sampled further apart when the emulator misses a tick)
                "both health tests passed",
                "  on the keyboard, type these 16 digits, then Enter, when it asks:",
                "  Pair somewhere private.",
                "  connected to 02:52:50:42:4B:01 (handle 0x010): authenticating",
                "  the link is authenticated and encrypted",
                "  channel 0x0011 open",
                "  the boot protocol asked for",
                "  channel 0x0013 open",
                "  typed: hi",
                "ended by Esc",
                // ADR-0033 R6: the bond sealed on the card for the OS
                "  the bond kept on the card, sealed (1 kept in RetroPane/bt/bonds.bin)",
                "-byte echoes: ",
                "  the link closed",
            ],
        ),
        (
            "controller",
            "btpad",
            &[
                "  ACL: 8 buffers of 339 bytes",
                "  a controller: 02:52:50:42:4B:01 \"RetroPane Controller\" class 002508 -45 dBm",
                "  no known quirks (Android's list)",
                "  a controller has no keys: its fixed PIN 0000 (the link is still encrypted)",
                // the fork's controller wants 1234 (rp-v0.51.0): 0000 refused,
                // the next fixed PIN paged afresh
                "  PIN 0000 refused by 02:52:50:42:4B:01: trying 1234, PIN 2 of 4",
                "  the link is authenticated and encrypted",
                "  channel 0x0001 open",
                "  its report descriptor: 46 bytes",
                "  the bond kept on the card, sealed (",
                "  its layout: ",
                // its Device ID record, and the controller list's map
                "  its Device ID: vendor 5250, product 4b01",
                "  channel 0x0011 open",
                "  channel 0x0013 open",
                "  in the controller list",
                // one named line an action (57654ac9), the list's name for
                // a game beneath each button
                "  left stick 128 128\n  Square\n    (a game sees: a)\n  left stick 255 128\n  left stick 128 128\n  Cross\n    (a game sees: b)",
                "-byte echoes: ",
                "  the link closed",
            ],
        ),
    ];
    for (name, id, wants) in runs {
        let mut args = super::wm_cpld_table_args_radios(false, true);
        args.extend(["-global".to_string(), "x51v-cpld.bt-on=true".to_string()]);
        args.extend([
            "-chardev".to_string(),
            format!("x51v-brf6150,id={id}"),
            "-serial".to_string(),
            format!("chardev:{id}"),
        ]);
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                // the generator (2 s on the X51v, ~33 s here: the
                // emulator's time is the PC's, so it samples every 16th
                // tick), the inquiry's 5 s, the controller's 10 s untouched
                // and the stream's 5 s
                timeout: BOOT_TIMEOUT + Duration::from_secs(150),
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("bthid: no run log after the image returned")?;
        for want in wants.iter().chain(&["RETROPANE-BTHID-OK"]) {
            if !log.contains(want) {
                return Err(format!("bthid ({name}): no {want:?} in the run log:{log}"));
            }
        }
    }
    eprintln!(
        "    bt hid OK: a keyboard found by its class, paired with a 16-digit random PIN, its link encrypted before HID's channels, the boot protocol answered and \"hi\" typed; a controller paired with its fixed PIN, its layout read from SDP in pieces and its buttons and stick read; the echo stream measured both times; back at the loader each time"
    );
    Ok(())
}

/// Bluetooth's power on its own (`rp-btpower`, R667) under the loader:
/// the fork's radio off at the hand-over (no `bt-on`), powered up by
/// Dell's sequence, set up and its address read, powered down and
/// silent, up once more, left off. The model follows the reset line
/// (CPLD `0x18` bit 0), not the two power stages: those are proven only on
/// the X51v (docs/hw/emulator.md).
pub fn boot_loader_btpower(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "btpower: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-btpower.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-btpower"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = bt_card(root, &ti_script(), "btpower-card.img")?;
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(["-chardev", "x51v-brf6150,id=bt", "-serial", "chardev:bt"].map(String::from));
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT + Duration::from_secs(40),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("btpower: no run log after the image returned")?;
    for want in [
        "  found off",
        "  powered up by Dell's sequence",
        "  set up: ",
        "  00:52:50:42:54:01",
        "  silent: no answer to HCI Reset",
        "  it answered HCI Reset again",
        "  left off, as found",
        "RETROPANE-BTPOWER-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("btpower: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!(
        "    bt power OK: the radio found off, powered up by Dell's sequence, set up and its address read, powered down and silent, up again, left off; back at the loader"
    );
    Ok(())
}

/// The power run nobody watches (`rp-power` with `RP_POWER_DOCKED`) under
/// the loader: every step reached, every check passed, back by itself. The
/// battery, the thermistor and the charger are not in the model, so their
/// numbers mean nothing here (docs/hw/emulator.md).
pub fn boot_loader_power(root: &Path) -> Result<(), String> {
    // The first sleeps (R740): needs the emulator that models PWRMODE 3 as
    // the X51v's (docs/hw/emulator.md); an older one only halts there.
    if std::env::var_os("RP_POWER_ONLY_STANDBY").is_some() {
        // (not asked for)
    } else if std::env::var_os("RETROPANE_QEMU_ANY").is_some() {
        power_run(
            root,
            &["RP_POWER_SLEEP", "RP_OWNER_PRESENT"],
            "RETROPANE-POWER-SLEEP: ",
            "2 steps",
        )?;
        if std::env::var_os("RP_POWER_ONLY_SLEEP").is_some() {
            return Ok(());
        }
    } else {
        eprintln!(
            "    NOT RUN: the sleep and its way back (the pinned emulator has no model of it)"
        );
    }
    if std::env::var_os("RP_POWER_ONLY_MORE").is_some() {
        return standby_more(root);
    }
    // The standby alone (`RP_POWER_ONLY_STANDBY`), for a visit that waits for
    // it; the whole check still runs before anything is joined.
    if std::env::var_os("RP_POWER_ONLY_STANDBY").is_some() {
        power_run(
            root,
            &["RP_POWER_STANDBY", "RP_OWNER_PRESENT"],
            "RETROPANE-POWER-STANDBY: ",
            "4 steps, 0 BAD",
        )?;
        standby_more(root)?;
        return standby_faults(root);
    }
    power_run(
        root,
        &["RP_POWER_DOCKED"],
        "RETROPANE-POWER-DOCKED: ",
        "5 steps",
    )?;
    // The standby run (R136, R372): the owner present on the device. The way
    // down to a voltage Intel gives for standby is walked for real, its order
    // read from the log; the model only idles where the X51v would stand by.
    power_run(
        root,
        &["RP_POWER_STANDBY", "RP_OWNER_PRESENT"],
        "RETROPANE-POWER-STANDBY: ",
        "4 steps, 0 BAD",
    )?;
    standby_more(root)?;
    // The battery run (R659), held for a second a state: the 2700G's memory
    // slept and woken, every part turned off and back on once here before
    // it goes to the X51v. As it goes there: without `RP_POWER_VOLTS`,
    // so no voltage pin is written.
    power_run(
        root,
        &["RP_POWER_QUICK"],
        "RETROPANE-POWER-PARTS: ",
        "14 states",
    )?;
    // The voltage run, apart from it: one run on the X51v, by approval of
    // 2026-12-25 to exactly this (docs/reminders.md R659).
    power_run(
        root,
        &["RP_POWER_QUICK", "RP_POWER_VOLTS"],
        "RETROPANE-POWER-PARTS: ",
        "15 states",
    )?;
    power_hang(root, false)?;
    // and stopped for good at the lowered voltage: up again before the clock
    power_hang(root, true)?;
    volts_faults(root)?;
    eprintln!(
        "    power OK: the battery run's parts off one after another and back, and stopped for good with the 2700G's memory asleep: woken by the way out, every figure before it kept; the docked run's steps with no clock changed, sleeps ended by the clock's alarm; a standby at the clock found refused before it was entered; back at the loader"
    );
    Ok(())
}

/// The two runs after the first good one (2026-12-28): what a standby draws,
/// and the power button's wake alone. Their quick builds: the model has no
/// battery and no button here, so the marks read 0 and the alarm ends both.
/// `RP_POWER_ONLY_MORE` takes these two alone.
fn standby_more(root: &Path) -> Result<(), String> {
    let common = ["RP_POWER_STANDBY", "RP_POWER_QUICK", "RP_OWNER_PRESENT"];
    let run = |env, marker, ran| {
        let mut envs = common.to_vec();
        envs.insert(1, env);
        power_run(root, &envs, marker, ran)
    };
    run(
        "RP_POWER_STANDBY_DRAW",
        "RETROPANE-POWER-DRAW: ",
        "2 asked, 0 BAD",
    )?;
    run(
        "RP_POWER_STANDBY_BUTTON",
        "RETROPANE-POWER-STANDBY: ",
        "1 steps, 0 BAD",
    )
}

/// The sleeping runs' SD card: one with room for the run's log
/// (`bt_card`'s has none, so nothing was ever written to it).
fn power_card(root: &Path) -> Result<PathBuf, String> {
    let sd = scratch(root, "power-card.img")?;
    super::cardlog_card(&sd, b"another file", 0)?;
    Ok(sd)
}

/// The standby run's ways out with the voltage low: a crash with pins that
/// work, then [`standby_stuck`] without and with a crash.
fn standby_faults(root: &Path) -> Result<(), String> {
    standby_crash(root, false)?;
    standby_crash(root, true)?;
    standby_stuck(root, false)?;
    standby_stuck(root, true)
}

/// A crash while the voltage is low, its pins working: raised before the
/// report is written anywhere (so before a card is), then home by itself.
/// Or (`dark`) with the panel off: lit again before its report.
fn standby_crash(root: &Path, dark: bool) -> Result<(), String> {
    let (forced, back) = if dark {
        (
            "FORCED while the panel is dark",
            "  the panel on again by the way out: true",
        )
    } else {
        (
            "FORCED while the voltage is low",
            "the voltage raised by the way out, code 1",
        )
    };
    let mut envs = vec![
        ("RP_POWER_STANDBY", "1"),
        ("RP_OWNER_PRESENT", "1"),
        ("RP_POWER_STANDBY_CRASH", "1"),
    ];
    if dark {
        envs.push(("RP_POWER_STANDBY_DARK", "1"));
    }
    let image = super::variant_image_envs(root, "rp-power", &envs)?;
    if std::env::var_os("RP_POWER_BUILD").is_some() {
        return Ok(());
    }
    let loader = super::raw_image(root, "rp-loader")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let args = super::draws::wm_board_args();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let sd = power_card(root)?;
    let hands = super::apps::Hands {
        root,
        wsl: matches!(super::emulator(root)?, super::Emulator::Wsl),
    };
    // (the report's page, to be looked at by eye: apps-standby-crash*.ppm)
    let look = || -> Result<(), String> {
        for _ in 0..600 {
            hands.hold(200)?;
            if super::game::ram_log(root, hands.wsl)?.contains(forced) {
                for k in 0..4 {
                    hands.hold(400)?;
                    let of = if dark { "dark" } else { "low" };
                    hands.dump_now(&format!("standby-crash-{of}-{k}"))?;
                }
                return Ok(());
            }
        }
        Err("standby crash: its report was never seen".into())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&rp_loadproto::frame(&payload), "RPL OK")),
            during: Some(&look),
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT + Duration::from_secs(120),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("standby crash: no run log")?;
    let volts = log.find("  next: Volts");
    let up = log.find(back);
    let said = log.find(forced);
    let on_card = std::fs::read(&sd)
        .map_err(|e| format!("{}: {e}", sd.display()))?
        .windows(12)
        .any(|w| w == b"FORCED while");
    if volts.is_none()
        || volts >= up
        || up >= said
        || log.contains("code 100, before the report")
        || log.contains("the image did not return")
        || !on_card
    {
        return Err(format!(
            "standby crash: not raised before its report, or none on the card ({on_card}):{log}"
        ));
    }
    eprintln!(
        "    power standby OK: {forced}: {}, then its report, on the card too, and home",
        back.trim()
    );
    Ok(())
}

/// The standby run with voltage pins that never come up again: it must say to
/// press reset and stay there, past every deadline (the run limit's 30 s among
/// them), with no reset, neither card written and the clock never over 208 MHz.
fn standby_stuck(root: &Path, crash: bool) -> Result<(), String> {
    const HELD: &str = "held: the pins 100, 208 MHz";
    let mut envs = vec![
        ("RP_POWER_STANDBY", "1"),
        ("RP_OWNER_PRESENT", "1"),
        ("RP_POWER_STANDBY_STUCK", "1"),
        ("RP_LOW_VOLTS_TEST", "1"),
    ];
    if crash {
        envs.push(("RP_POWER_STANDBY_CRASH", "1"));
    }
    let image = super::variant_image_envs(root, "rp-power", &envs)?;
    if std::env::var_os("RP_POWER_BUILD").is_some() {
        return Ok(());
    }
    let loader = super::raw_image(root, "rp-loader")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let args = super::draws::wm_board_args();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let sd = power_card(root)?;
    let hands = super::apps::Hands {
        root,
        wsl: matches!(super::emulator(root)?, super::Emulator::Wsl),
    };
    let card = || std::fs::read(&sd).map_err(|e| format!("{}: {e}", sd.display()));
    let held = |log: &str| log.lines().filter(|l| l.contains("held: ")).count();
    let watch = || -> Result<(), String> {
        let mut at_first = None;
        for _ in 0..1_200 {
            hands.hold(500)?;
            let log = super::game::ram_log(root, hands.wsl)?;
            if at_first.is_none() && held(&log) > 0 {
                at_first = Some(card()?);
            }
            // (seven lines, ten seconds apart: over a minute there)
            if held(&log) < 7 {
                continue;
            }
            let all = log
                .lines()
                .filter(|l| l.contains("held: "))
                .all(|l| l.contains(HELD));
            // (looked at by eye too: apps-standby-stuck*.ppm)
            hands.dump_now(if crash {
                "standby-stuck-crash"
            } else {
                "standby-stuck"
            })?;
            if !log.contains("PRESS RESET NOW.") || !all || super::crashed(&log) {
                return Err(format!("standby stuck: not held as it must be:{log}"));
            }
            return if at_first == Some(card()?) {
                Ok(())
            } else {
                Err("standby stuck: the card was written at the low voltage".into())
            };
        }
        Err("standby stuck: never seen to stay".into())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&rp_loadproto::frame(&payload), "RPL OK")),
            during: Some(&watch),
            then: None,
            timeout: BOOT_TIMEOUT + Duration::from_secs(300),
        },
    )?;
    eprintln!(
        "    power standby OK: pins that never come up again (a crash: {crash}): it says to press reset and stays, over a minute at 208 MHz, no reset, the card not written"
    );
    Ok(())
}

/// The battery run stopped for good at its seventh state, the 2700G's
/// memory asleep (`RP_POWER_HANG`): the run limit ends it, the way out wakes
/// the memory before the crash path reads the display, the six figures
/// before it are in the log, and the loader has the X51v again. (The model
/// reads the display block asleep without freezing, unlike the X51v: the
/// order is held by `memsleep`'s host tests.)
///
/// With `volts` it stops at the voltage run's last state instead, the
/// voltage lowered: the way out must raise it, read it back and only then
/// put the clock back, with all fourteen figures before it kept.
fn power_hang(root: &Path, volts: bool) -> Result<(), String> {
    let mut envs = vec![("RP_POWER_QUICK", "1"), ("RP_POWER_HANG", "1")];
    if volts {
        envs.push(("RP_POWER_VOLTS", "1"));
    }
    let want = if volts { 14 } else { 6 };
    let image = super::variant_image_envs(root, "rp-power", &envs)?;
    let loader = super::raw_image(root, "rp-loader")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let mut input = rp_loadproto::control_frame("limit 5");
    input.extend(rp_loadproto::frame(&payload));
    let args = super::wm_cpld_table_args();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: Some((&input, "RPL LOG")),
            during: None,
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT + Duration::from_secs(180),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("power: no run log after the hang")?;
    let figures = log.lines().filter(|l| l.contains(" mA (")).count();
    let raised = found_code(log).is_some_and(|c| {
        log.contains(&format!(
            "the voltage raised by the way out, code {c}, before the clock"
        ))
    });
    if figures != want
        || raised != volts
        // (the 2700G's memory is awake while the voltage is low)
        || log.contains("woken by the way out") == volts
        || !log.contains("RunLimit")
    {
        return Err(format!(
            "power: a hang (voltage lowered: {volts}) kept {figures} of {want} figures, or was not ended and put back:{log}"
        ));
    }
    Ok(())
}

/// The voltage run's bad ways (`RP_POWER_VOLTS_FAULTS`, one build; the run
/// limit's seconds name the fault). Two come back by themselves, the voltage
/// raised, nothing measured. Three must never come back: the voltage pins
/// never read raised, so only the model's hardware watchdog may end them,
/// with no crash report and no return, and the loader starts again after
/// its reset.
fn volts_faults(root: &Path) -> Result<(), String> {
    let image = super::variant_image_envs(
        root,
        "rp-power",
        &[
            ("RP_POWER_QUICK", "1"),
            ("RP_POWER_VOLTS", "1"),
            ("RP_POWER_VOLTS_FAULTS", "1"),
        ],
    )?;
    let loader = super::raw_image(root, "rp-loader")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let args = super::wm_cpld_table_args();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    for (limit, what, wants) in [
        (
            21,
            "the pins wrong going down",
            Some("BAD the voltage pins read 000, not 100"),
        ),
        (22, "never read back going up", None),
        (23, "never read back on the way out", None),
        (24, "a crash inside the way out", None),
        (
            25,
            "low past its limit",
            Some("BAD the voltage was low as long as it may be"),
        ),
    ] {
        let mut input = rp_loadproto::control_frame(&format!("limit {limit}"));
        input.extend(rp_loadproto::frame(&payload));
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: None,
                steps: &[],
                extra: &extra,
                input: Some((&input, "RPL LOG")),
                during: None,
                then: Some("RPL END"),
                timeout: BOOT_TIMEOUT + Duration::from_secs(120),
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or_else(|| format!("power volts, {what}: no run log"))?;
        let reset = log.contains("the image did not return: it hung and the device was reset");
        let back = log.contains("RETROPANE-POWER-PARTS: ");
        let report = super::crashed(log) || log.contains("a crash inside the way out");
        let ok = match wants {
            Some(w) => {
                back && !reset
                    && !report
                    && log.contains(w)
                    && log.contains("  nothing measured")
                    && raised_again(log)
            }
            // it got as far as the low voltage, and no further
            None => {
                reset
                    && !back
                    && !report
                    && log.contains("the voltage pins read 100 at 208 MHz")
                    && !log.contains(" again after ")
            }
        };
        if !ok {
            return Err(format!(
                "power volts, {what}: not ended as it must be:{log}"
            ));
        }
        eprintln!(
            "    power volts OK: {what}: {}",
            if wants.is_some() {
                "raised at once, nothing measured, back at the loader"
            } else {
                "no report and no return, the hardware watchdog reset it"
            }
        );
    }
    Ok(())
}

/// Dell's voltage code for the speed `log` says the run found (docs/hw/clocks.md's
/// table, written out here so a wrong table in the image can't agree with
/// itself): the one the voltage must be raised to again. The model starts at
/// 520 MHz, the X51v at 624.
fn found_code(log: &str) -> Option<&'static str> {
    let mhz = log.split(" MHz (208)").next()?.rsplit(' ').next()?;
    match mhz {
        "208" => Some("100"),
        "312" => Some("101"),
        "416" | "520" => Some("110"),
        "624" => Some("111"),
        _ => None,
    }
}

/// Whether the voltage was raised to that code again, and read back.
fn raised_again(log: &str) -> bool {
    found_code(log)
        .is_some_and(|c| log.contains(&format!("the voltage pins read {c} again after ")))
}

/// Whether the standby run went as ADR-0031 has it: one trip without the
/// standby that passed, then each trip's pin levels before its voltage and
/// its voltage before its standby.
fn standby_order(log: &str, standbys: usize) -> bool {
    let did: Vec<&str> = log
        .lines()
        .filter_map(|l| {
            l.strip_prefix("  next: ")
                .or_else(|| l.ends_with("without a standby: PASS").then_some("PASS"))
        })
        .map(|l| l.split('(').next().unwrap_or(l).trim_end())
        .collect();
    let trip = ["Levels", "Volts", "Asleep", "Awake", "Up"];
    let (first, rest) = did.split_at(did.len().min(4));
    first == ["Levels", "Volts", "Up", "PASS"]
        && rest.len() == standbys * trip.len()
        && rest.chunks(trip.len()).all(|t| t == trip)
}

/// One `rp-power` variant under the loader: its last line says `ran` (how
/// much of it ran), none bad, and the loader has the X51v again.
fn power_run(root: &Path, envs: &[&str], marker: &'static str, ran: &str) -> Result<(), String> {
    let envs: Vec<_> = envs.iter().map(|e| (*e, "1")).collect();
    let image = super::variant_image_envs(root, "rp-power", &envs)?;
    // (its image ahead of its turn at the emulator)
    if std::env::var_os("RP_POWER_BUILD").is_some() {
        return Ok(());
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let args = if envs.iter().any(|e| e.0 == "RP_POWER_STANDBY") {
        super::draws::wm_board_args()
    } else {
        super::wm_cpld_table_args()
    };
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    // The sleep starts the card again after each wake, and the standby's log
    // goes to one between its trips: both need one in, as on the X51v.
    let sleeps = envs
        .iter()
        .any(|e| matches!(e.0, "RP_POWER_SLEEP" | "RP_POWER_STANDBY"));
    let sd = sleeps.then(|| power_card(root)).transpose()?;
    // The one that asks something of whoever watches: both its pages kept, to
    // be read by eye before it goes out (apps-standby-button-*.ppm).
    let asks = envs.iter().any(|e| e.0 == "RP_POWER_STANDBY_BUTTON");
    let hands = super::apps::Hands {
        root,
        wsl: matches!(super::emulator(root)?, super::Emulator::Wsl),
    };
    let look = || -> Result<(), String> {
        for (page, line) in [("asks", "You have a minute."), ("done", "DONE.")] {
            let mut left = 600;
            while !super::game::ram_log(root, hands.wsl)?.contains(line) {
                left -= 1;
                if left == 0 {
                    return Err(format!("standby button: its page never said {line:?}"));
                }
                hands.hold(200)?;
            }
            hands.dump_now(&format!("standby-button-{page}"))?;
        }
        Ok(())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &extra,
            input: Some((&frame, if asks { "RPL OK" } else { marker })),
            during: if asks { Some(&look) } else { None },
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT + Duration::from_secs(180),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("power: no run log after the image returned")?;
    if std::env::var_os("RP_EMU_SHOW").is_some() {
        eprintln!("{log}");
    }
    // The model's clock ORs `RTSR`'s enables in and never clears one
    // (pxa2xx.c, `pxa2xx_rtc_write`): that check alone may fail here, and
    // must pass on the X51v.
    if envs.iter().any(|e| e.0 == "RP_OWNER_PRESENT") {
        let first = log
            .lines()
            .find(|l| l.starts_with("OWNER PRESENT") || l.starts_with("RetroPane battery"));
        if !first.is_some_and(|l| l.starts_with("OWNER PRESENT")) {
            return Err("power: a run the owner watches doesn't say so first".into());
        }
    }
    let bad = log
        .lines()
        .filter(|l| l.starts_with("  BAD ") && !l.contains("the alarm's enable put back"))
        .count();
    // the draw's run has two in its quick build, the power button's one
    let has = |n: &str| envs.iter().any(|e| e.0 == n);
    let standbys = match (has("RP_POWER_STANDBY_DRAW"), has("RP_POWER_STANDBY_BUTTON")) {
        (true, _) => 2,
        (_, true) => 1,
        _ => 4,
    };
    if has("RP_POWER_STANDBY") && !standby_order(log, standbys) {
        return Err(format!("power: standby's steps are out of order:{log}"));
    }
    let lowered = envs.iter().any(|e| e.0 == "RP_POWER_VOLTS");
    let read = log.contains("the voltage pins read 100 at 208 MHz") && raised_again(log);
    if lowered != read {
        return Err(format!("power: the voltage pins were not read back:{log}"));
    }
    // (the full sleep's line; the standby writes its log on the card instead,
    // between each two)
    let card = match (sleeps, envs.iter().any(|e| e.0 == "RP_POWER_STANDBY")) {
        (false, _) => true,
        (true, false) => log.matches("  the card answers again, ").count() == 2,
        (true, true) => log.contains(" sector writes before this line, 0 refused"),
    };
    if super::crashed(log) || bad != 0 || !card || !log.contains(&format!("{marker}{ran}, ")) {
        return Err(format!("power: a check failed or it crashed:{log}"));
    }
    Ok(())
}

/// Both radios alone (`rp-radios`, the night of 2026-12-24) under the
/// loader: both off at the hand-over, the network in the sealed store as
/// the Wireless app keeps it (a made device key, a fixed nonce: a test
/// card), RetroPane-WPA2 over the air and the fork's BRF6150. The image must
/// open the store, join five times, carry the association on through three
/// chip restarts, join again after the silent access point, power
/// Bluetooth up beside it, and leave both radios off. No network's name may
/// be in its log. What the fork's models don't do is only required to be
/// said, not to work: the chip's own restart, the radio's loopback, and a
/// frame nobody acknowledged (its ACX100 finishes every send as
/// acknowledged, so the silent access point is never given up here; the
/// session's host tests cover that, and the X51v is to show it).
pub fn boot_loader_radios(root: &Path) -> Result<(), String> {
    radios_run(root, false)
}

/// The same card and air with `rp-radios` built for the idle draw alone
/// (`RP_RADIOS_IDLE`, R1151): every state set, measured and pinged, the
/// link kept through all of them, the radio off after. The model's battery
/// line gives no true current: the figures are the X51v's to give.
pub fn boot_loader_radios_idle(root: &Path) -> Result<(), String> {
    radios_run(root, true)
}

fn radios_run(root: &Path, idle: bool) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "radios: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-radios.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let image = if idle {
        super::variant_image_envs(root, "rp-radios", &[("RP_RADIOS_IDLE", "emu")])?
    } else {
        crate::sdkit::raw_binary(&release.join("rp-radios"), &image)?;
        image
    };
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let (file, radio) = wifi_firmware();
    let sd = wifi_card(root, &file, &radio, "radios-card.img")?;
    card_put(
        &sd,
        "RetroPane/bt/TIInit_3_3_48.bts",
        &ti_script(),
        "radios",
    )?;
    let key = [0x5Au8; rp_bt::bonds::KEY];
    let mut store = rp_wifi_x51v::saved::Store::new();
    store.put(
        rp_wifi_x51v::saved::Net::new(b"RetroPane-WPA2", b"retropane-test")
            .ok_or("radios: the test network refused")?,
    );
    let mut sealed = [0u8; rp_wifi_x51v::saved::FILE];
    store.seal(&key, &[7; 12], &mut sealed);
    card_put(&sd, rp_bt::bonds::KEY_PATH, &key, "radios")?;
    card_put(&sd, rp_wifi_x51v::saved::PATH, &sealed, "radios")?;
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(["-chardev", "x51v-brf6150,id=bt", "-serial", "chardev:bt"].map(String::from));
    args.extend(super::air::air_args());
    let ap = std::thread::spawn(|| super::air::wpa2_ap(Duration::from_secs(400)));
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT + Duration::from_secs(400),
        },
    );
    let seen = ap.join().unwrap_or_default();
    let output =
        output.map_err(|e| format!("radios: {e}\n    the access point: {:?}", seen.lines))?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("radios: no run log after the image returned")?;
    std::fs::write(dir.join("radios-log.txt"), log).map_err(|e| format!("radios: {e}"))?;
    let wants: &[&str] = if idle {
        &[
            "  the light as found: ",
            "  draw, Wi-Fi off: ",
            "  draw, awake, all beacons read, as kit 20: ",
            "  draw, awake: ",
            "  awake: pings answered 10 of 10",
            "  draw, every beacon, all read: ",
            "  draw, every beacon, as Dell's: ",
            "  draw, every 5th beacon: ",
            "  draw, every 10th beacon: ",
            "  draw, every beacon again: ",
            "  every beacon again: pings answered 10 of 10",
            "  draw, Wi-Fi off again: ",
            "  Wi-Fi left off",
            "RETROPANE-RADIOS-OK",
        ]
    } else {
        &[
            "  found: Wi-Fi off, Bluetooth off",
            "  saved networks: 1 in the sealed store",
            "both health tests passed",
            "  scan 3: ",
            "the address asked for",
            "  3: the ring unread 400 ms",
            "  on channel 1 (Ok(())): ended ",
            "  every 5th beacon (Ok(())): idle ",
            "  up and set up in ",
            "  round 1: up true; device 1: whole Some(",
            "  whole searches heard ",
            "  receive faults 0",
            "  started 90 ms after its reset: up after Some(",
            "  search 3: asked true, status Some(0)",
            "  Bluetooth off again, as found",
            "  Wi-Fi off again, as found",
            "RETROPANE-RADIOS-OK",
        ]
    };
    for want in wants {
        if !log.contains(want) {
            return Err(format!(
                "radios: no {want:?} in the run log (the access point saw {:?}):{log}",
                seen.lines
            ));
        }
    }
    for never in ["RetroPane-WPA2", "retropane-test", "NOT up", "NO END"] {
        if log.contains(never) {
            return Err(format!("radios: {never:?} is in the run log:{log}"));
        }
    }
    eprintln!(
        "    radios OK: the network from the sealed store, five joins, three restarts of the chip carried on, joined again after its channel was left (a silent access point itself can't be shown here), power save three ways, Bluetooth up beside it and searching; both radios left off, no name in the log (radios-log.txt)"
    );
    Ok(())
}

/// The model's bonded keyboard's link key (`BRF_BOND_KEY` in the fork's
/// `char-x51v-brf6150.c`, rp-v0.48.0).
const BOND_KEY: [u8; 16] = *b"RetroPaneBondKey";
/// Its address as HCI carries it (the model's device 0).
const BOND_ADDR: [u8; 6] = [0x01, 0x4B, 0x42, 0x50, 0x52, 0x02];

/// The OS's Bluetooth input (ADR-0033 P-S3 in the OS, R667) under the
/// loader: rp-today on the card the X51v's has, plus TI's script and a
/// keyboard's bond sealed by `rp_bt::bonds` (a made device key, a fixed
/// nonce: a test card), the fork's radio off at the hand-over and its
/// keyboard already bonded (chardev id `btbond`, rp-v0.48.0). The OS must
/// open the store, power the radio up by Dell's sequence, set it up and
/// turn page scan on (never inquiry scan); the keyboard pages it, is
/// accepted, authenticated with the kept key and encrypted, opens HID's
/// channels itself, and types the Windows key, Down 24 times and Enter:
/// the shell's Start menu, its last entry, "Back to loader". The image
/// comes back with the radio powered down. Keys reaching the shell from a
/// bonded keyboard, end to end, with no pairing and no prompt.
pub fn boot_loader_today_bt(root: &Path) -> Result<(), String> {
    today_bt(root, Bonded::Keyboard)
}

/// Who is bonded with the OS in [`today_bt`]'s runs.
#[derive(Clone, Copy, PartialEq)]
enum Bonded {
    Keyboard,
    Pad,
    /// The controller and a headset at once.
    Both,
}

/// A headset and a controller at once (R804, R812; kit os-0038), the fork's
/// radio with two links (chardev id `bthspad`). Once page scan is on the
/// bonded headset calls in while the OS is calling it (the OS's own page
/// then fails, "connection already exists"), opens its own AVDTP channel
/// and refuses the OS's, as the A50 did; the OS must follow it to an open
/// stream. The controller calls 5 s later and drives the Start menu to Back
/// to loader, the headset connected all the while.
pub fn boot_loader_today_two_links(root: &Path) -> Result<(), String> {
    today_bt(root, Bonded::Both)
}

/// The OS's controller list (R670) under the loader: as
/// [`boot_loader_today_bt`], the bond a controller's (kind, report
/// descriptor and its Device ID 5250:4B01, a version 3 store). Its row is
/// one of our own in the OS's list (`services/devdb/lists/pads.txt`: button
/// 3 Start, button 1 A). The fork's bonded controller (chardev id `btpadbond`, rp-v0.52.0)
/// reconnects and presses button 3, pushes its stick down 24 times and
/// presses button 1: in the PS4's order those are Back and nothing, so the
/// OS reaches "Back to loader" only through the list's map.
pub fn boot_loader_today_btpad(root: &Path) -> Result<(), String> {
    today_bt(root, Bonded::Pad)
}

/// [`boot_loader_today_bt`]'s run with the bonded keyboard, or (`pad`) the
/// bonded controller.
fn today_bt(root: &Path, who: Bonded) -> Result<(), String> {
    let (pad, both) = (who != Bonded::Keyboard, who == Bonded::Both);
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "today-bt: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = today_bt_card(root, &release, who)?;
    let id = match who {
        Bonded::Keyboard => "btbond",
        Bonded::Pad => "btpadbond",
        Bonded::Both => "bthspad",
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend([
        "-chardev".to_string(),
        format!("x51v-brf6150,id={id}"),
        "-serial".to_string(),
        format!("chardev:{id}"),
    ]);
    // the radio's own log: what its devices did
    let radio = scratch(root, &format!("{id}-radio.log"))?;
    let _ = std::fs::remove_file(&radio);
    let path = match super::emulator(root)? {
        super::Emulator::Wsl => super::to_wsl_path(&radio),
        super::Emulator::Native(_) => radio.display().to_string(),
    };
    args.extend(["-d".into(), "unimp".into(), "-D".into(), path]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            // (the whole run: 303 s with five other emulators on the PC,
            // 2026-12-25; one stopped at 311 s, its menu still moving)
            timeout: BOOT_TIMEOUT + Duration::from_secs(900),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("today-bt: no run log after the image returned (the keyboard's keys never reached Back to loader?)")?;
    for want in [
        "  powered up by Dell's sequence",
        "  set up: ",
        if both {
            "  connectable to 2 bonded devices, not discoverable"
        } else {
            "  connectable to 1 bonded devices, not discoverable"
        },
        "bluetooth: up in ",
        "bluetooth: Connected(",
        if pad {
            "Controller) at "
        } else {
            "Keyboard) at "
        },
        // the controller's map from the OS's list, by its bond's IDs
        if pad {
            "bluetooth: controller 5250:4b01 in the list"
        } else {
            "reports read; powered down"
        },
        "reports read; powered down",
    ] {
        if !log.contains(want) {
            return Err(format!("today-bt: no {want:?} in the run log:{log}"));
        }
    }
    if both {
        two_links(log).map_err(|e| format!("today two links: {e}:{log}"))?;
        // the case itself: both calling at once, or the run proves nothing
        let heard = std::fs::read_to_string(&radio).unwrap_or_default();
        if !heard.contains("calls the host, which is calling it") {
            return Err(format!(
                "today two links: the two calls never crossed ({})",
                radio.display()
            ));
        }
    }
    let reports = log
        .split("bluetooth: ")
        .filter_map(|l| l.split_once(" reports read")?.0.trim().parse::<u32>().ok())
        .next()
        .unwrap_or(0);
    // the Windows key (or Start), 24 Downs and Enter (or A), each pressed
    // and let go: 52 sent, the last (let go) after the OS left on the press
    if reports != 51 {
        return Err(format!(
            "today-bt: {reports} reports read, 51 expected (52 sent, Enter's release after the OS left):{log}"
        ));
    }
    if both {
        eprintln!(
            "    today two links OK: the bonded headset called in while the OS called it, led its own channel to an open stream and stayed; the controller joined beside it and drove the Start menu to Back to loader ({reports} reports)"
        );
    } else if pad {
        eprintln!(
            "    today btpad OK: the OS opened its sealed version 3 bond, the bonded controller reconnected, its map found in the controller list by its Device ID, and its list buttons (Start, A; Back and nothing in the PS4's order) drove the Start menu to Back to loader ({reports} reports); powered down"
        );
    } else {
        eprintln!(
            "    today bt OK: the OS opened its sealed bond, powered the radio up by Dell's sequence, connectable only; the bonded keyboard reconnected, encrypted, opened HID's channels and drove the Start menu to Back to loader ({reports} reports); powered down"
        );
    }
    Ok(())
}

/// The run log's order of a headset and a controller at once: the stream
/// open, then the controller connected, then nothing ended before the radio
/// went down.
fn two_links(log: &str) -> Result<(), String> {
    let at = |what: &str| log.find(what).ok_or(format!("no {what:?}"));
    let stream = at("bluetooth: Streaming(")?;
    let pad = log
        .match_indices("bluetooth: Connected(")
        .find(|(i, _)| {
            log[*i..]
                .lines()
                .next()
                .is_some_and(|l| l.contains("Controller"))
        })
        .ok_or("the controller never connected")?
        .0;
    let down = at("reports read; powered down")?;
    if pad < stream {
        return Err("the controller came before the headset's stream".into());
    }
    for end in ["bluetooth: SinkOver(", "bluetooth: Gone("] {
        if let Some(i) = log.find(end)
            && i < down
        {
            let line = log[i..].lines().next().unwrap_or("");
            return Err(format!("a link ended: {line}"));
        }
    }
    Ok(())
}

#[test]
fn two_links_wants_both_at_once() {
    let ok = "bluetooth: Connected(a, Audio) at 1\nbluetooth: Streaming(a) at 2\nbluetooth: Connected(b, Controller) at 6\nbluetooth: 51 reports read; powered down";
    assert_eq!(two_links(ok), Ok(()));
    let gone = ok.replace("bluetooth: 51", "bluetooth: Gone(a) at 7\nbluetooth: 51");
    assert!(two_links(&gone).is_err());
    assert!(two_links(&ok.replace("Streaming", "SinkOver")).is_err());
    assert!(two_links(&ok.replace("Controller", "Keyboard")).is_err());
}

/// The model's controller's report descriptor (fork `brf_pad_desc`): report
/// 1, X and Y of 8 bits, 14 buttons, 2 bits of padding.
const PAD_DESC: [u8; 46] = [
    0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF,
    0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0x05, 0x09, 0x19, 0x01, 0x29, 0x0E, 0x15, 0x00, 0x25,
    0x01, 0x75, 0x01, 0x95, 0x0E, 0x81, 0x02, 0x75, 0x01, 0x95, 0x02, 0x81, 0x03, 0xC0,
];

/// The OS's card (`today_card`) with TI's script and one sealed bond
/// under a made device key: the model's keyboard, or (`pad`) its
/// controller with its descriptor and IDs.
fn today_bt_card(root: &Path, release: &Path, who: Bonded) -> Result<PathBuf, String> {
    let pad = who != Bonded::Keyboard;
    let base = super::today::today_card(root, release)?.ok_or("today-bt: no OS card")?;
    let bytes = std::fs::read(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let mut vol =
        rp_fat::AnyVolume::mount(super::card::Disk(bytes), rp_fat::format::PARTITION_START)
            .map_err(|e| format!("today-bt: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    let key = [0x5Au8; rp_bt::bonds::KEY];
    let mut store = rp_bt::bonds::Store::new();
    let mut bond = rp_bt::bonds::Bond::new(
        BOND_ADDR,
        BOND_KEY,
        if pad {
            rp_bt::bonds::Kind::Controller
        } else {
            rp_bt::bonds::Kind::Keyboard
        },
    );
    if pad {
        if !bond.set_descriptor(&PAD_DESC) {
            return Err("today-btpad: the descriptor wasn't kept".into());
        }
        bond.ids = Some((0x5250, 0x4B01));
    }
    store.add(bond);
    if who == Bonded::Both {
        // the model's headset (no quirks in the OS's list: it has absolute
        // volume, as the A50)
        store.add(rp_bt::bonds::Bond::new(
            [0x02, 0x48, 0x53, 0x50, 0x52, 0x02],
            BOND_KEY,
            rp_bt::bonds::Kind::Audio,
        ));
    }
    let mut sealed = [0u8; rp_bt::bonds::FILE];
    store.seal(&key, &[7; rp_bt::bonds::NONCE], &mut sealed);
    let files = [
        ("RetroPane/bt/TIInit_3_3_48.bts", ti_script()),
        (rp_bt::bonds::KEY_PATH, key.to_vec()),
        (rp_bt::bonds::PATH, sealed.to_vec()),
    ];
    for (path, data) in files {
        vol.put(path, &data, &mut work)
            .map_err(|e| format!("today-bt: {path}: {}", e.name()))?;
    }
    let sd = scratch(root, "today-bt-card.img")?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    Ok(sd)
}

/// Bluetooth's sound step (`rp-bta2dp`, ADR-0033 P-S4) under the loader,
/// on the fork's BRF6150 with its headset as an A2DP sink (rp-v0.46.0):
/// the headset found by its class, paired with "0000", the link encrypted,
/// its AudioSink record read for AVDTP's PSM, SBC agreed with a bitpool
/// range, the media channel opened and the chime streamed for 10 s (the
/// model checks every SBC frame's sync and length), the stream closed.
pub fn boot_loader_bta2dp(root: &Path) -> Result<(), String> {
    bta2dp_run(root, false)
}

/// [`boot_loader_bta2dp`] with a 60 s song on the card (a made one: a
/// left and right tone a third apart, sweeping): the test as it runs on
/// the X51v, the chime and the song at bitpool 33 until the link has
/// run clear two pieces, then the headset's 42, the chime; every line
/// kept while it plays and shown after.
pub fn boot_loader_bta2dp_song(root: &Path) -> Result<(), String> {
    bta2dp_run(root, true)
}

/// A made song, `secs` long: 16-bit little-endian stereo at 44.1 kHz.
fn made_song(secs: u32) -> Vec<u8> {
    let n = secs * 44_100;
    let mut out = Vec::with_capacity(n as usize * 4);
    for i in 0..n {
        let t = f64::from(i) / 44_100.0;
        let f = 330.0 + 110.0 * (t / 8.0).sin();
        let l = (0.2 * (2.0 * std::f64::consts::PI * f * t).sin() * 32_767.0) as i16;
        let r = (0.2 * (2.0 * std::f64::consts::PI * f * 1.25 * t).sin() * 32_767.0) as i16;
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&r.to_le_bytes());
    }
    out
}

fn bta2dp_run(root: &Path, song: bool) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "bta2dp: the emulator has no BRF6150 (the CPLD's `bt-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-bta2dp.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-bta2dp"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = if song {
        bt_card_of(root, &ti_script(), "bta2dp-song-card.img", 32 * 1024 * 1024)?
    } else {
        bt_card(root, &ti_script(), "bta2dp-card.img")?
    };
    if song {
        // 60 s, as the owner's (the image refuses a longer one)
        card_put(&sd, "RetroPane/bt/song.pcm", &made_song(60), "bta2dp")?;
    }
    let step11 = if song {
        "step 11 of 11: the link's settings and its saved channel map first, then the chime and 60 s of the song at one level"
    } else {
        "step 11 of 11: a chime for 10 seconds at 5% volume"
    };
    let song_wants: &[&str] = if song {
        &[
            "  1: the chime at 5%",
            "  2: the song, 0-4 s",
            "  9: the song, 28-32 s",
            "  the link's settings confirmed in ",
            "  this headset's learned level: ",
            "  the level learned: played at ",
            "  16: the song, 56-60 s",
            "  17: the chime at 5%",
            "  the link: best ",
            "  this side's longest stall while playing: ",
        ]
    } else {
        &[]
    };
    let wants: &[&str] = &[
        "  the radio's address 00:52:50:42:54:01",
        "  a headset: 02:52:50:53:48:02 \"RetroPane Headset\" class 200404 -62 dBm",
        "  known quirks (Android's list): no absolute volume; no HF indicators;",
        // the headset misses its first page, as the A50 did (bta2dp-0023,
        // fork rp-v0.51.0): paged again, not given up on
        "  no answer from 02:52:50:53:48:02 (reason 0x04): paging again, try 2 of 10; keep it in pairing mode",
        "  connected to 02:52:50:53:48:02 (handle 0x010): authenticating",
        "  the link is authenticated and encrypted",
        "  an audio sink, AVDTP on PSM 0x0019",
        "  channel 0x0019 open",
        "  SBC agreed: rate and mode 0x21, blocks and bands 0x16, bitpool 2-53",
        "  streaming",
        step11,
        " s played: ",
        "  the encoder took ",
        "  the link closed",
    ];
    let mut args = super::wm_cpld_table_args_radios(false, true);
    args.extend(["-global".to_string(), "x51v-cpld.bt-on=true".to_string()]);
    args.extend(["-chardev", "x51v-brf6150,id=bt", "-serial", "chardev:bt"].map(String::from));
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            // the inquiry's 5 s and the chime's 10 s, or the song's 68 s
            timeout: BOOT_TIMEOUT + Duration::from_secs(if song { 180 } else { 90 }),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("bta2dp: no run log after the image returned")?;
    for want in wants
        .iter()
        .chain(song_wants)
        .chain(&["RETROPANE-BTA2DP-OK"])
    {
        if !log.contains(want) {
            return Err(format!("bta2dp: no {want:?} in the run log:{log}"));
        }
    }
    if log.contains("lines past the room") || log.contains(" ms skipped") {
        return Err(format!("bta2dp: lines lost or music skipped:{log}"));
    }
    if log.contains("stopped early") {
        return Err(format!("bta2dp: the stream stopped early:{log}"));
    }
    for line in log.lines().filter(|l| {
        l.contains("SBC agreed")
            || l.contains(" s played: ")
            || l.contains("the encoder took")
            || l.contains("the link: best")
            || l.contains("longest stall")
    }) {
        eprintln!("    {}", line.trim());
    }
    eprintln!(
        "    bt a2dp OK: a headset found by its class, paired with its fixed PIN, the link encrypted, its sink found over SDP, SBC agreed with a bitpool range over AVDTP, the chime streamed for 10 s and the stream closed; back at the loader"
    );
    Ok(())
}

/// Bluetooth's call audio step (`rp-bthfp`, ADR-0033 P-S5) under the
/// loader, on the fork's headset as a hands-free unit (rp-v0.49.0): paired
/// with "0000", its Handsfree record read for RFCOMM channel 1, RFCOMM's
/// session and channel opened with credits, the service level connection
/// made by rp-bt's gateway (the headset's AT script, then its volume and
/// battery), an eSCO voice link made, 30 s of the 1 kHz tone at 5% sent
/// as HCI voice packets while the model's microphone answers each packet
/// with a 440 Hz tone at twice the RMS it just heard: so the image's
/// measured microphone level (about 1,638) proves its own tone arrived at
/// its level, both ways at 8,000 samples a second.
pub fn boot_loader_bthfp(root: &Path) -> Result<(), String> {
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "bthfp: the emulator has no BRF6150 (the CPLD's `bt-on`, fork release {QEMU_RELEASE} and later)"
        ));
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-bthfp.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-bthfp"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = bt_card(root, &ti_script(), "bthfp-card.img")?;
    let hf_wants: &[&str] = &[
        "  a headset: 02:52:50:53:48:02 \"RetroPane Headset\" class 200404 -62 dBm",
        "  known quirks (Android's list): no absolute volume; no HF indicators;",
        // the headset misses its first page, as the A50 did (bta2dp-0023,
        // fork rp-v0.51.0): paged again, not given up on
        "  no answer from 02:52:50:53:48:02 (reason 0x04): paging again, try 2 of 10; keep it in pairing mode",
        "  the link is authenticated and encrypted",
        "  its hands-free service on RFCOMM channel 1",
        "  RFCOMM's session open",
        "  RFCOMM channel 1 open",
        "  the service level connection is up",
        "  its speaker volume set to 9 of 15",
        "  an eSCO link, handle 0x020, air coding CVSD",
        "step 12 of 12: call 1 of 2: 15 seconds of a 1 kHz tone at 5% volume",
        "step 12 of 12: call 2 of 2: 15 seconds of a 1 kHz tone at 5% volume",
        "  the headset's battery: ",
        "  radio events in the call:",
        "  the link closed",
    ];
    // the Headset profile only (fork rp-v0.51.0's `bthsp`): no hands-free
    // record, so the headset service is asked; no service level
    // connection; its button (AT+CKPD=200) answered
    let hs_wants: &[&str] = &[
        "  a headset: 02:52:50:53:48:02 \"RetroPane Headset\" class 200404 -62 dBm",
        "  known quirks (Android's list): no absolute volume; no HF indicators;",
        "  no hands-free service: its headset service asked",
        "  its headset service on RFCOMM channel 1",
        "  RFCOMM channel 1 open",
        "  an eSCO link, handle 0x020, air coding CVSD",
        "  its button pressed",
        "step 12 of 12: call 1 of 2: 15 seconds of a 1 kHz tone at 5% volume",
        "  the link closed",
    ];
    for (name, id, wants) in [
        ("hands-free", "bt", hf_wants),
        ("headset only", "bthsp", hs_wants),
    ] {
        let mut args = super::wm_cpld_table_args_radios(false, true);
        args.extend(["-global".to_string(), "x51v-cpld.bt-on=true".to_string()]);
        args.extend([
            "-chardev".to_string(),
            format!("x51v-brf6150,id={id}"),
            "-serial".to_string(),
            format!("chardev:{id}"),
        ]);
        // RP_EMU_UNIMP=<file>: the emulator's own log kept (its radio's counts:
        // the voice packets the headset heard and answered), to tell which
        // side lost a packet
        if let Ok(file) = std::env::var("RP_EMU_UNIMP") {
            args.extend([
                "-d".to_string(),
                "unimp".to_string(),
                "-D".to_string(),
                file,
            ]);
        }
        let extra: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: Some((&frame, "RPL END")),
                during: None,
                then: None,
                // the inquiry's 5 s and the call's 30 s
                timeout: BOOT_TIMEOUT + Duration::from_secs(150),
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or("bthfp: no run log after the image returned")?;
        for want in wants.iter().chain(&["RETROPANE-BTHFP-OK"]) {
            if !log.contains(want) {
                return Err(format!("bthfp ({name}): no {want:?} in the run log:{log}"));
            }
        }
        // both ways at the voice's rate, and the microphone at the level the
        // model's rule gives back for a 5% tone that arrived whole
        let number_after = |key: &str| -> Option<u32> {
            let at = log.find(key)? + key.len();
            log[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        };
        let sent = number_after("voice packets (").unwrap_or(0);
        // "..., heard <packets> (<samples> samples a second)"
        let heard = log.find("), heard ").and_then(|at| {
            let rest = &log[at + 2..];
            let open = rest.find('(')? + 1;
            rest[open..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .ok()
        });
        let rms = number_after("the microphone: RMS ").unwrap_or(0);
        if !(7_600..=8_400).contains(&sent) || !heard.is_some_and(|h| (7_600..=8_400).contains(&h))
        {
            return Err(format!(
                "bthfp ({name}): voice not at 8,000 samples a second each way (sent {sent}, heard {heard:?}):{log}"
            ));
        }
        if !(1_474..=1_802).contains(&rms) {
            return Err(format!(
                "bthfp ({name}): the microphone's RMS {rms} isn't the model's 2 x the tone's (about 1,638):{log}"
            ));
        }
        for line in log.lines().filter(|l| {
            l.contains("voice packets")
                || l.contains("the microphone:")
                || l.contains("battery")
                || l.contains("radio events")
        }) {
            eprintln!("    {name}: {}", line.trim());
        }
    }
    eprintln!(
        "    bt hfp OK: a hands-free headset paired (paged again after a missed page), its hands-free service found over SDP, RFCOMM and the service level connection made by the gateway; a headset with the Headset profile only found by its headset service, its button answered; each time an eSCO voice link carried over HCI both ways at 8,000 samples a second, the microphone at the level the tone arrived at; back at the loader"
    );
    Ok(())
}

/// The night-light experiment (item 76) under the loader: every step runs
/// and the channel is put back. The emulator's 2700G applies the graphics
/// gamma table at scan-out (Windows Mobile's grey ramp at reset, gamma off
/// as on a cold display: the image switches it on), so the picture steps
/// run: the screen's grey ramp is seen at full, 1/2 and 1/4 through the
/// table, pixel for pixel as RetroPane's reference (`scanout::gamma` of
/// `scale_gamma`).
pub fn boot_loader_nightlight(root: &Path) -> Result<(), String> {
    use rp_drv_mbx_display::scanout::{WM_GAMMA, gamma, scale_gamma};
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-nightlight.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-nightlight"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let shot = scratch(root, "nightlight-screen.ppm")?;
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    // The image's ramp: grey bar `i` (of 16, 30 pixels wide) from y = 400,
    // in RGB565, then through the table scaled to `picture`/256.
    let bar = |i: u32, picture: u32| {
        let g8 = i * 255 / 15;
        let (r, g) = (((g8 >> 3) << 3) as u8, ((g8 >> 2) << 2) as u8);
        let t = scale_gamma(&WM_GAMMA, picture);
        (gamma(&t, r, 16), gamma(&t, g, 8), gamma(&t, r, 0))
    };
    let pictures = [256, 128, 64, 32];
    let check = || -> Result<(), String> {
        let mut seen = [false; 4];
        let mut last = None;
        let until = Instant::now() + Duration::from_secs(120);
        while !seen.iter().all(|s| *s) {
            if Instant::now() > until {
                return Err(format!(
                    "nightlight: picture steps not all seen through the gamma table (full, 1/2, 1/4, 1/8: {seen:?}); last bars 15 and 8: {last:?}, want {:?}",
                    pictures.map(|p| (bar(15, p), bar(8, p)))
                ));
            }
            let _ = std::fs::remove_file(&shot);
            let mut mon = crate::screen::Monitor::connect(monitor_port())?;
            mon.screendump(&guest, &shot)?;
            let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
            if img.width >= 480 && img.height >= 640 {
                let px = |x: u32, y: u32| {
                    let o = ((y * img.width + x) * 3) as usize;
                    (img.rgb[o], img.rgb[o + 1], img.rgb[o + 2])
                };
                let got = (px(15 * 30 + 15, 520), px(8 * 30 + 15, 520));
                for (k, p) in pictures.iter().enumerate() {
                    if got == (bar(15, *p), bar(8, *p)) {
                        seen[k] = true;
                    }
                }
                last = Some(got);
            }
            poll_pause(Duration::from_millis(500));
        }
        Ok(())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: Some(&check),
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("nightlight: no run log after the image returned")?;
    for want in [
        "gamma: off, switched on for the steps",
        "step 4: 1/432, picture 1/2",
        "step 5: 1/432, picture 1/4",
        "step 8: 108/216 (WM): whine?",
        "NIGHTLIGHT-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("nightlight: no {want:?} in the run log:{log}"));
        }
    }
    if log.contains("skipped") {
        return Err(format!("nightlight: a step was skipped:{log}"));
    }
    eprintln!(
        "    night light OK: every step ran; the picture steps dimmed the screen through Windows Mobile's gamma table (full, 1/2, 1/4, 1/8), pixel for pixel as the reference"
    );
    Ok(())
}

/// The display calibration test image (docs/design/display-calibration.md)
/// under the loader, as the guided test it is: its picture is pixel-exact
/// below the caption through each gamma table and saturation its steps
/// set (the emulator's 2700G applies the table at scan-out, Windows
/// Mobile's grey ramp at reset). Step 1 right (Black 26); down to step 2,
/// where every other dial is back at 25 (the original), right (White 26);
/// down to step 6, right (Sat 26: the picture redrawn); down to step 7,
/// the starting look, right (the next look); centre (the original); Home
/// puts everything back.
pub fn boot_loader_display_cal(root: &Path) -> Result<(), String> {
    use rp_display_cal::{
        CAPTION_H, Dials, H, PRESET_START, PRESETS, W, look_table, pixel_sat, table,
    };
    use rp_drv_mbx_display::scanout::{GAMMA_ENTRIES, WM_GAMMA, gamma};
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-display-cal.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-display-cal"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let shot = scratch(root, "display-cal-screen.ppm")?;
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    // The picture below the caption at saturation `sat`, through `t`.
    let want = |t: &[u32; GAMMA_ENTRIES], sat: u32| -> Vec<u8> {
        let mut v = Vec::with_capacity((W * (H - CAPTION_H) * 3) as usize);
        for y in CAPTION_H..H {
            for x in 0..W {
                let (r, g, b) = pixel_sat(x, y, sat);
                v.extend_from_slice(&[gamma(t, r, 16), gamma(t, g, 8), gamma(t, b, 0)]);
            }
        }
        v
    };
    let until_table = |name: &str, t: &[u32; GAMMA_ENTRIES], sat: u32| -> Result<(), String> {
        let want = want(t, sat);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let _ = std::fs::remove_file(&shot);
            let mut mon = crate::screen::Monitor::connect(monitor_port())?;
            mon.screendump(&guest, &shot)?;
            let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
            let mut differ = usize::MAX;
            if img.width >= W && img.height >= H {
                let mut got = Vec::with_capacity(want.len());
                for y in CAPTION_H..H {
                    let o = ((y * img.width) * 3) as usize;
                    got.extend_from_slice(&img.rgb[o..o + (W * 3) as usize]);
                }
                differ = got
                    .chunks(3)
                    .zip(want.chunks(3))
                    .filter(|(a, b)| a != b)
                    .count();
                if differ == 0 {
                    return Ok(());
                }
            }
            if Instant::now() > deadline {
                let _ = std::fs::copy(&shot, scratch(root, &format!("display-cal-{name}.ppm"))?);
                return Err(format!(
                    "display-cal: the {name} screen differs from the reference in {differ} pixels (target/emulator/display-cal-{name}.ppm)"
                ));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    };
    let until = |name: &str, d: Dials| until_table(name, &table(d, &WM_GAMMA), d.sat);
    let check = || -> Result<(), String> {
        let key = |k: &str| -> Result<(), String> {
            // Held 200 ms (under the repeat delay), answered before the
            // connection closes.
            crate::screen::Monitor::connect(monitor_port())?.query(&format!("sendkey {k} 200"))?;
            std::thread::sleep(Duration::from_millis(150));
            Ok(())
        };
        let up = |i: usize| Dials::STOCK.moved(i, 1);
        until("original", Dials::STOCK)?;
        key("right")?;
        until("black-26", up(0))?;
        key("down")?;
        until("step-2-reset", Dials::STOCK)?;
        key("right")?;
        until("white-26", up(1))?;
        for _ in 0..4 {
            key("down")?;
        }
        until("step-6-reset", Dials::STOCK)?;
        key("right")?;
        until("sat-26", up(5))?;
        key("down")?;
        until("look-start", PRESETS[PRESET_START].1)?;
        key("right")?;
        until("look-next", PRESETS[PRESET_START + 1].1)?;
        // The first measured look: its own table, the picture as drawn.
        key("right")?;
        until_table(
            "look-measured",
            &look_table(PRESETS.len(), &WM_GAMMA),
            Dials::STOCK.sat,
        )?;
        key("ret")?;
        until("compare-original", Dials::STOCK)?;
        key("f4")
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: Some(&check),
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("display-cal: no run log after the image returned")?;
    for want in [
        "gamma: off, switched on",
        "step 1 Black: 26",
        "step 2 White: 26",
        "step 6 Sat: 26",
        "done (Home) after 12 changes; picks: Black 26 White 26 Mid 25 Warm 25 Bright 25 Sat 26",
        "last look: Measured full",
        "DISPLAY-CAL-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("display-cal: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!(
        "    display-cal OK: the guided steps pixel-exact (Black 26, the reset on the next step, White 26, Sat 26 redrawn, two looks and a measured one, the original); Home put back and returned"
    );
    Ok(())
}

/// The C6 looks test under the loader (`rp-looks`), twice: with no card
/// (the built-in photos) and with a card whose `rp-looks` folder holds two
/// photos stored out of name order and a file of the wrong size (ignored).
/// Each time every page pixel-exact below the caption, the strength dial
/// applied in the picture and dithered, driven by keys: 2.00, 2.25 on both
/// photos and the chart, 1.00, the original by compare, the ramps; Home
/// puts everything back.
pub fn boot_loader_looks(root: &Path) -> Result<(), String> {
    looks_run(root, None)?;
    let card = looks_card(&scratch(root, "looks-card.img")?)?;
    looks_run(root, Some(&card))
}

/// A card image with `rp-looks/b.yuv` (the Milky Way), `rp-looks/a.yuv`
/// (the pier), written in that order, and `rp-looks/short.yuv` (too small).
pub(crate) fn looks_card(path: &Path) -> Result<PathBuf, String> {
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_looks::{PHOTOS, YUV_BYTES, unpack};
    struct Mem(Vec<u8>);
    impl BlockDevice for Mem {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }
    let mut photos = [vec![0u8; YUV_BYTES], vec![0u8; YUV_BYTES]];
    for (p, out) in PHOTOS.iter().zip(photos.iter_mut()) {
        unpack(p, out).map_err(|e| format!("looks: a photo did not unpack: {e:?}"))?;
    }
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut disk = Mem(img);
    {
        let mut vol = rp_fat::Volume::mount(&mut disk, rp_fat::format::PARTITION_START)
            .map_err(|e| format!("looks card: mount: {}", e.name()))?;
        let mut scratch = vec![0u8; 64 * 1024];
        vol.mkdir("rp-looks", &mut scratch)
            .map_err(|e| format!("looks card: mkdir: {}", e.name()))?;
        for (name, data) in [
            ("rp-looks/b.yuv", &photos[1][..]),
            ("rp-looks/a.yuv", &photos[0][..]),
            ("rp-looks/short.yuv", &photos[0][..1000]),
        ] {
            vol.put(name, data, &mut scratch)
                .map_err(|e| format!("looks card: {name}: {}", e.name()))?;
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, &disk.0).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// One run of the looks test, with `card` in the SD slot or none.
pub(crate) fn looks_run(root: &Path, card: Option<&Path>) -> Result<(), String> {
    use rp_drv_mbx_display::scanout::{GAMMA_ENTRIES, WM_GAMMA, gamma};
    use rp_looks::{
        CAPTION_H, H, PHOTOS, Page, START, W, YUV_BYTES, dial_table, page_pixel, shown, straight,
        unpack,
    };
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-looks.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-looks"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let shot = scratch(root, "looks-screen.ppm")?;
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    let mut photos = [vec![0u8; YUV_BYTES], vec![0u8; YUV_BYTES]];
    for (p, out) in PHOTOS.iter().zip(photos.iter_mut()) {
        unpack(p, out).map_err(|e| format!("looks: a photo did not unpack: {e:?}"))?;
    }
    // Page `page` below the caption: `t` applied in the picture and
    // dithered, then the straight hardware table.
    let st = straight();
    // No card in the emulator: the built-in photos, then the chart and
    // the ramps.
    let want = |page: usize, t: &[u32; GAMMA_ENTRIES]| -> Vec<u8> {
        let (kind, photo): (Page, &[u8]) = match page {
            0 | 1 => (Page::Photo, &photos[page]),
            2 => (Page::Chart, &photos[0]),
            _ => (Page::Ramps, &photos[0]),
        };
        let mut v = Vec::with_capacity((W * (H - CAPTION_H) * 3) as usize);
        for y in CAPTION_H..H {
            for x in 0..W {
                let (r, g, b) = shown(t, page_pixel(kind, photo, x, y), x, y);
                v.extend_from_slice(&[gamma(&st, r, 16), gamma(&st, g, 8), gamma(&st, b, 0)]);
            }
        }
        v
    };
    // `step` None: the original.
    let until = |name: &str, page: usize, step: Option<usize>| -> Result<(), String> {
        let t = step.map_or(WM_GAMMA, |s| dial_table(s, &WM_GAMMA));
        let want = want(page, &t);
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let _ = std::fs::remove_file(&shot);
            let mut mon = crate::screen::Monitor::connect(monitor_port())?;
            mon.screendump(&guest, &shot)?;
            let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
            let mut differ = usize::MAX;
            if img.width >= W && img.height >= H {
                let mut got = Vec::with_capacity(want.len());
                for y in CAPTION_H..H {
                    let o = ((y * img.width) * 3) as usize;
                    got.extend_from_slice(&img.rgb[o..o + (W * 3) as usize]);
                }
                differ = got
                    .chunks(3)
                    .zip(want.chunks(3))
                    .filter(|(a, b)| a != b)
                    .count();
                if differ == 0 {
                    return Ok(());
                }
            }
            if Instant::now() > deadline {
                let _ = std::fs::copy(&shot, scratch(root, &format!("looks-{name}.ppm"))?);
                return Err(format!(
                    "looks: the {name} screen differs from the reference in {differ} pixels (target/emulator/looks-{name}.ppm)"
                ));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    };
    let check = || -> Result<(), String> {
        let key = |k: &str| -> Result<(), String> {
            crate::screen::Monitor::connect(monitor_port())?.query(&format!("sendkey {k} 200"))?;
            std::thread::sleep(Duration::from_millis(150));
            Ok(())
        };
        until("strength-2-pier", 0, Some(START))?;
        key("right")?;
        until("strength-2.25-pier", 0, Some(START + 1))?;
        key("down")?;
        until("strength-2.25-milkyway", 1, Some(START + 1))?;
        key("down")?;
        until("strength-2.25-chart", 2, Some(START + 1))?;
        for _ in 0..5 {
            key("left")?;
        }
        until("strength-1-chart", 2, Some(0))?;
        key("ret")?;
        until("compare-original-chart", 2, None)?;
        key("down")?;
        until("original-ramps", 3, None)?;
        key("f4")
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: card,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: Some(&check),
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("looks: no run log after the image returned")?;
    let source = if card.is_some() {
        "2 photos from the card"
    } else {
        "2 photos from the image"
    };
    if !log.contains(source) {
        return Err(format!("looks: no {source:?} in the run log:{log}"));
    }
    for want in [
        "page drawn in",
        "1.00 full (showing the original), Colour chart",
        "done (Home) after 10 changes",
        "last: 1.00, Ramps",
        "LOOKS-OK",
    ] {
        if !log.contains(want) {
            return Err(format!("looks: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!(
        "    looks OK ({}): both photos in name order, the chart and the ramps pixel-exact, the strength dial applied in the picture and dithered (2.00, 2.25, 1.00, original); Home put back and returned",
        if card.is_some() {
            "photos from the card's rp-looks folder, the wrong-sized file ignored"
        } else {
            "no card: the built-in photos"
        }
    );
    Ok(())
}

/// The screen measurement image under the loader, driven by a measurement
/// program written into it (C6, `rp_screen_measure::program`) as `cargo
/// xtask measure --profile` does: grey 128 through the straight table shows
/// exactly 128, then through a halving table exactly 64, each step within
/// 300 ms of plan, everything put back. Then the same image with a damaged
/// program: refused (checksum), nothing shown, returned. The built-in
/// schedule is the same code path (its steps are host-tested).
pub fn boot_loader_screen_measure(root: &Path) -> Result<(), String> {
    use rp_screen_measure::program::{PROGRAM_BYTES, Step, StepLight, encode};
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-screen-measure.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-screen-measure"), &image)?;
    let plain = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let room = crate::profile::find_room(&plain)?;
    let lead = 3_000;
    let steps = [
        Step {
            rgb: (128, 128, 128),
            table: 0,
            light: StepLight::Counts(432),
            ms: 4_000,
        },
        Step {
            rgb: (128, 128, 128),
            table: 1,
            light: StepLight::Found,
            ms: 4_000,
        },
        Step {
            rgb: (255, 255, 255),
            table: 0,
            light: StepLight::Counts(0),
            ms: 1_000,
        },
    ];
    let half: [u32; 17] = core::array::from_fn(|i| (((16 * i as u32).min(255)) / 2) * 0x01_0101);
    let mut payload = plain.clone();
    encode(
        &steps,
        &[half],
        lead,
        &mut payload[room..room + PROGRAM_BYTES],
    )
    .map_err(|e| format!("screen-measure program: {}", e.name()))?;
    let starts: Vec<u32> = (0..steps.len())
        .map(|i| lead + steps[..i].iter().map(|s| s.ms).sum::<u32>())
        .collect();
    let shot = scratch(root, "screen-measure.ppm")?;
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    // The schedule in the guest's time (it shows each patch for its time
    // by its own clock; a busy PC slows it).
    let screen_is = |grey: u8,
                     from_ms: u32,
                     to_ms: u32,
                     t0: &mut GuestClock<'_>|
     -> Result<(), String> {
        while t0.ms()? < u64::from(from_ms) + 800 {
            poll_pause(Duration::from_millis(50));
        }
        let mut seen = None;
        while t0.ms()? < u64::from(to_ms) {
            let _ = std::fs::remove_file(&shot);
            t0.mon.screendump(&guest, &shot)?;
            let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
            let want = [grey; 3];
            if img
                .rgb
                .chunks(3)
                .take((img.width * 640) as usize)
                .all(|c| c == want)
            {
                return Ok(());
            }
            seen = Some(img.rgb.get(..3).map(<[u8]>::to_vec));
            poll_pause(Duration::from_millis(300));
        }
        Err(format!(
            "screen-measure: grey {grey} never showed on screen between {from_ms} and {to_ms} ms (first pixel {seen:?})"
        ))
    };
    let check = || -> Result<(), String> {
        let mut mon = crate::screen::Monitor::connect(monitor_port())?;
        let mut t0 = GuestClock::start(&mut mon, "screen-measure")?;
        screen_is(128, starts[0], starts[1], &mut t0)?;
        screen_is(64, starts[1], starts[2], &mut t0)
    };
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: Some(&check),
            then: Some("RPL END"),
            timeout: Duration::from_secs(120),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("screen-measure: no run log after the image returned")?;
    for (i, planned) in starts.iter().enumerate() {
        let head = format!("step {i} at ");
        let at = log
            .lines()
            .find_map(|l| l.trim().strip_prefix(&head))
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse::<u32>().ok())
            .ok_or_else(|| format!("screen-measure: no {head:?} in the run log:{log}"))?;
        if at.abs_diff(*planned) > 300 {
            return Err(format!(
                "screen-measure: step {i} started at {at} ms, planned {planned}"
            ));
        }
    }
    for want in ["3 steps, program", "all patches shown", "SCREEN-MEASURE-OK"] {
        if !log.contains(want) {
            return Err(format!("screen-measure: no {want:?} in the run log:{log}"));
        }
    }

    // Damaged: one byte of the steps changed after the checksum was made.
    let mut bad = payload;
    bad[room + 20 + 68 + 1] ^= 0x40;
    let frame = rp_loadproto::frame(&bad);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(60),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("screen-measure: no run log after the damaged program")?;
    for want in ["program refused: checksum", "SCREEN-MEASURE-OK"] {
        if !log.contains(want) {
            return Err(format!(
                "screen-measure (damaged program): no {want:?} in the run log:{log}"
            ));
        }
    }
    if log.contains("step 0 at") {
        return Err(format!(
            "screen-measure: a damaged program's step was shown:{log}"
        ));
    }
    eprintln!(
        "    screen-measure OK: a program's steps on schedule (each within 300 ms), grey 128 exact through the straight table and 64 through a halving one, a damaged program refused, put back and returned"
    );
    Ok(())
}

/// The refresh-rate test (display calibration C3) under the loader. The
/// loader has already moved the display PLL to 60 Hz (`0xFC5`, as on the
/// device), so the image must refuse to switch and only measure: the
/// emulated frame follows the PLL (rp-v0.29.0, docs/hw/emulator.md), and
/// the counted rate must come out within 1 Hz of 60.36 Hz, twice (at the
/// start, then after D-pad centre); Home puts everything back.
pub fn boot_loader_refresh(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let image = dir.join("rp-refresh.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-refresh"), &image)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    // The gate's P17 ladder variant walks by itself: no keys.
    let ladder = std::env::var_os("RP_REFRESH_LADDER").is_some();
    let check = || -> Result<(), String> {
        let key = |k: &str| -> Result<(), String> {
            crate::screen::Monitor::connect(monitor_port())?.query(&format!("sendkey {k} 200"))?;
            Ok(())
        };
        if ladder {
            return Ok(());
        }
        // The first measurement (2 s), then a switch press and its 2 s.
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            5000,
            "refresh",
        )?;
        key("ret")?;
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            5000,
            "refresh",
        )?;
        key("f4")
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: Some(&check),
            then: Some("RPL END"),
            timeout: Duration::from_secs(300),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("refresh: no run log after the image returned")?;
    if ladder {
        return refresh_ladder_log(log);
    }
    for want in ["no switch, measuring only", "done (Home)", "REFRESH-OK"] {
        if !log.contains(want) {
            return Err(format!("refresh: no {want:?} in the run log:{log}"));
        }
    }
    let rates: Vec<u32> = log
        .lines()
        .filter_map(|l| l.split("clock: ").nth(1))
        .filter_map(|r| r.split(' ').next()?.parse().ok())
        .collect();
    // The fork models the line time from DISPPLL (rp-v0.29.0): the
    // loader's Display::adopt has already moved the panel to 0xFC5, so the
    // image finds it, refuses to switch, and counts ~60.36 Hz, as the X51v
    // measured at 0xFC5 (60.0-60.5 Hz, display calibration C3). The
    // switching path itself (from exactly 0xEC5) isn't reachable here: the
    // loader always switches first, on the device too.
    if rates.len() != 2 || rates.iter().any(|r| r.abs_diff(6036) > 100) {
        return Err(format!(
            "refresh: want two rates within 1 Hz of 60.36 Hz (0xFC5), got {rates:?} (centi-Hz):{log}"
        ));
    }
    eprintln!(
        "    refresh OK: no PLL switch without Windows Mobile's value; frames counted at {:?} centi-Hz (60 Hz, as the loader leaves it); Home put back and returned",
        rates
    );
    Ok(())
}

/// `rp-scene` (R110) under the loader: the graphics service drives a 3D
/// scene beside a 2D bar through three phases (Windows Mobile's clock, the
/// 149.50 / 2 step, the checkerboard by the copy fallback), back to back
/// and one-off. The emulator models no `DSIG` (the references read 0, so
/// no refresh is judged torn): this checks the shape, every frame through
/// the service with nothing refused, recovered or stalled, the clock step
/// and its put-back. The device run judges the refreshes.
pub fn boot_loader_scene(root: &Path, divide1: bool) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let image = if divide1 {
        // R121's device check: three more phases at 143.00 / 1.
        variant_image_build(root, "rp-scene", &[("RP_SCENE_DIVIDE1", "1")])?
    } else {
        let image = dir.join("rp-scene.bin");
        crate::sdkit::raw_binary(&release.join("rp-scene"), &image)?;
        image
    };
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL OK")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("scene: no run log after the image returned")?;
    scene_log(log, divide1)?;
    for l in log
        .lines()
        .filter(|l| l.starts_with('P') || l.contains("clock to"))
    {
        eprintln!("      {l}");
    }
    if divide1 {
        eprintln!(
            "    scene OK (divide 1): five phases, 1,000 frames through the graphics service, nothing refused, recovered or stalled; the cures on every screen-1 render held on (P5, P6) or left to the clock (P8), none held off (P7); the clock stepped to 149.50 / 2, then 143.00 / 1, and put back"
        );
    } else {
        eprintln!(
            "    scene OK: three phases, 600 frames through the graphics service, nothing refused, recovered or stalled; the clock stepped to 149.50 / 2 and put back"
        );
    }
    Ok(())
}

/// Judges `rp-scene`'s run log (see [`boot_loader_scene`]); `divide1`:
/// the variant's phases P5-P7 at 143.00 / 1 too.
pub(crate) fn scene_log(log: &str, divide1: bool) -> Result<(), String> {
    let d1: &[&str] = if divide1 {
        &[
            "clock to 143.00 / 1: Some(",
            "P7 done; underrun flag",
            "P8 done; underrun flag",
        ]
    } else {
        &[]
    };
    for &want in [
        "RETROPANE-SCENE-OK (failed 0, recovered 0)",
        "clock to 149.50 / 2: Some(",
        "put back: Some(",
    ]
    .iter()
    .chain(d1)
    {
        if !log.contains(want) {
            return Err(format!("scene: no {want:?} in the run log:{log}"));
        }
    }
    // The divide-1 phases' references against P3's: the same, but for
    // row 544 (band 34) alone, the fork's known write one row past a 3D
    // area (docs/hw/emulator.md "Known emulator issues"; the X51v doesn't,
    // scene-0002), which varies with the clock in the emulator.
    if divide1 {
        for p in [5, 6, 7, 8] {
            let want = format!("P{p} references against the last phase's (below the label): ");
            let line = log
                .lines()
                .find(|l| l.starts_with(&want))
                .ok_or_else(|| format!("scene: no {want:?} line:{log}"))?;
            let verdict = &line[want.len()..];
            if !verdict.starts_with("the same;")
                && verdict != "DIFFERENT; bands that differ 0400000000"
            {
                return Err(format!(
                    "scene: P{p}'s references differ beyond row 544: {line:?}"
                ));
            }
        }
    }
    for what in ["back to back", "one-off"] {
        let want = format!("P4 2D flips (no scene) {what}: 60 frames;");
        let line = log
            .lines()
            .find(|l| l.starts_with(&want))
            .ok_or_else(|| format!("scene: no {want:?} line:{log}"))?;
        if !line.contains("failed 0;") {
            return Err(format!("scene: P4 {what}: {line:?}"));
        }
    }
    let phases: &[usize] = if divide1 {
        &[3, 5, 6, 7, 8]
    } else {
        &[1, 2, 3]
    };
    for &p in phases {
        for (what, n) in [("back to back", 150), ("one-off", 50)] {
            let line = log
                .lines()
                .find(|l| {
                    l.starts_with(&format!("P{p} ")) && l.contains(&format!("{what}: {n} frames"))
                })
                .ok_or_else(|| format!("scene: no P{p} {what} line:{log}"))?;
            for want in [
                "copy stalls 0;",
                "failed 0, recovered 0;",
                "2D engine stalls 0",
            ] {
                if !line.contains(want) {
                    return Err(format!("scene: P{p} {what}: no {want:?} in {line:?}"));
                }
            }
            // The divide-1 cures on screen-1 renders: none at divide 2 or
            // held off (P7), all when held on (P5, P6) or left to the
            // clock at 143.00 / 1 (P8, the shipped rule).
            let (one, cured) = scene_screen1(line)
                .ok_or_else(|| format!("scene: P{p} {what}: no screen-1 counts in {line:?}"))?;
            let want_cured = match p {
                5 | 6 | 8 => one,
                _ => 0,
            };
            if cured != want_cured || (p == 8 && one == 0) {
                return Err(format!(
                    "scene: P{p} {what}: {cured} of {one} renders into screen 1 with the cures, want {want_cured}: {line:?}"
                ));
            }
        }
    }
    Ok(())
}

/// A phase line's renders into screen 1 and how many took the divide-1
/// cures (`screen1 N (with the cures M)`).
pub(crate) fn scene_screen1(line: &str) -> Option<(u32, u32)> {
    let rest = line.split(" screen1 ").nth(1)?;
    let one = rest.split(' ').next()?.parse().ok()?;
    let cured = rest
        .split("(with the cures ")
        .nth(1)?
        .split(')')
        .next()?
        .parse()
        .ok()?;
    Some((one, cured))
}

/// Judges `rp-refresh`'s P17 ladder log: every step of `rp_refresh::LADDER`
/// measured three times within 1 Hz of the rate its pixel clock gives (the
/// fork models the line time from `DISPPLL`, rp-v0.29.0), no fault bits,
/// and the PLL put back as found (the loader's 60 Hz, `0xFC5`).
pub(crate) fn refresh_ladder_log(log: &str) -> Result<(), String> {
    let steps: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("ladder ") && l.contains("DISPPLL"))
        .collect();
    if steps.len() != 4 {
        return Err(format!(
            "refresh ladder: want 4 steps, got {}:{log}",
            steps.len()
        ));
    }
    for l in &steps {
        let expect: u32 = l
            .split("(expect ")
            .nth(1)
            .and_then(|r| r.split(' ').next()?.parse().ok())
            .ok_or_else(|| format!("refresh ladder: no expected rate in {l:?}"))?;
        let rates: Vec<u32> = l
            .split("us: ")
            .nth(1)
            .map(|r| {
                r.split(' ')
                    .take(3)
                    .filter_map(|n| n.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        if rates.len() != 3 || rates.iter().any(|r| r.abs_diff(expect) > 100) {
            return Err(format!(
                "refresh ladder: want 3 rates within 1 Hz of {expect}, got {rates:?} in {l:?}"
            ));
        }
        if !l.contains("locked true") || !l.ends_with("faults 00000000") {
            return Err(format!("refresh ladder: unlocked or faults in {l:?}"));
        }
    }
    for want in ["done (ladder); DISPPLL back to FC5", "REFRESH-OK"] {
        if !log.contains(want) {
            return Err(format!("refresh ladder: no {want:?} in the run log:{log}"));
        }
    }
    eprintln!(
        "    refresh ladder OK: 4 steps, each within 1 Hz of its pixel clock's rate, PLL put back"
    );
    Ok(())
}

/// The crash path: the loader starts an image that panics on purpose; the
/// panic must come back to the loader (no watchdog reset), reach the PC as
/// a crash report, and be kept on the card as `crashlog.txt`.
pub fn boot_loader_crash(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let crash = dir.join("rp-crash.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-crash"), &crash)?;
    let payload = std::fs::read(&crash).map_err(|e| format!("{}: {e}", crash.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let image = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: 32 * 1024,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let sd = scratch(root, "sd-crash.img")?;
    std::fs::write(&sd, &image).map_err(|e| format!("{}: {e}", sd.display()))?;
    // First the image's own crash box, on the plane actually on screen:
    // rp-crash moved it to offset 0 (where Windows Mobile leaves it), so a
    // box drawn at the conventional 0x60000 never shows. Then, once the
    // loader is back, its crash screen: a red band at the top of its log
    // area (below the 96-pixel status lines) and the log's end.
    let shot = scratch(root, "crash-screen.ppm")?;
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    let screen = || -> Result<crate::screen::Image, String> {
        let _ = std::fs::remove_file(&shot);
        let mut mon = crate::screen::Monitor::connect(monitor_port())?;
        mon.screendump(&guest, &shot)?;
        let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
        if img.width < 480 || img.height < 640 {
            return Err(format!("crash screen: {} x {}", img.width, img.height));
        }
        Ok(img)
    };
    let px = |img: &crate::screen::Image, x: u32, y: u32| {
        let o = ((y * img.width + x) * 3) as usize;
        (img.rgb[o], img.rgb[o + 1], img.rgb[o + 2])
    };
    // White as the screendump quantises RGB565 (about 248, 252, 248).
    let white = |(r, g, b): (u8, u8, u8)| r > 230 && g > 230 && b > 230;
    // Polls (the image holds its box for 3 s) until `seen` or `limit`.
    let poll = |limit: Duration,
                seen: &dyn Fn(&crate::screen::Image) -> Result<(), String>|
     -> Result<(), String> {
        let until = Instant::now() + limit;
        loop {
            let last = screen().and_then(|img| seen(&img));
            if last.is_ok() || Instant::now() > until {
                return last;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let image_box = |img: &crate::screen::Image| -> Result<(), String> {
        // The box: the bottom 64 lines, dark red (0xA800) with white text.
        let (r, g, b) = px(img, 470, 600);
        let text = (576..640).any(|y| (0..480).any(|x| white(px(img, x, y))));
        if (150..190).contains(&r) && g < 40 && b < 40 && text {
            Ok(())
        } else {
            Err(format!(
                "crash screen: the image's crash box isn't on the plane on screen (pixel {r},{g},{b}, text {text})"
            ))
        }
    };
    let loader_screen = |img: &crate::screen::Image| -> Result<(), String> {
        let (r, g, b) = px(img, 470, 96 + 4);
        if r < 200 || g > 40 || b > 40 {
            return Err(format!("crash screen: no red band (pixel {r},{g},{b})"));
        }
        // Text in the band (white) and below it (the log, light grey).
        let band = (0..480).any(|x| white(px(img, x, 96 + 10)));
        let text = (96 + 50..96 + 320)
            .any(|y| (0..480).any(|x| px(img, x, y).0 > 200 && px(img, x, y).1 > 200));
        if !band || !text {
            return Err(format!("crash screen: band text {band}, log text {text}"));
        }
        Ok(())
    };
    let check_screen = || -> Result<(), String> {
        poll(Duration::from_secs(5), &image_box)?;
        poll(Duration::from_secs(8), &loader_screen)?;
        // The run log goes out with the crash screen: let it arrive.
        Ok(())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            // The image's own panic line, printed just before it draws its
            // box: the checks start while the box is up.
            input: Some((&frame, "PANIC deliberate test panic")),
            during: Some(&check_screen),
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT,
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("crash: no run log after the image crashed")?;
    if !log.contains("PANIC deliberate test panic") || !log.contains("[the image crashed") {
        return Err(format!("crash: the run log doesn't report the crash:{log}"));
    }
    if log.contains("did not return") {
        return Err("crash: went through a watchdog reset instead of back to the loader".into());
    }
    let saved = card_file(&sd, "crashlog.txt")?;
    if !String::from_utf8_lossy(&saved).contains("PANIC deliberate test panic") {
        return Err("crash: crashlog.txt on the card doesn't hold the report".into());
    }
    // The chain's end can't rest on what the starter left in r11 (the
    // emulator's loader happens to leave 0; the X51v's may not): `_start`
    // must clear it right before `rp_main`, read from the image.
    if !crate::symbols::start_clears_fp(&release.join("rp-crash"))? {
        return Err(
            "crash: rp-crash's _start doesn't clear r11 right before rp_main (frame-pointer build)"
                .into(),
        );
    }
    check_chain(
        root,
        &release.join("rp-crash"),
        log,
        "the panic",
        None,
        (MAIN, false),
    )?;
    if !String::from_utf8_lossy(&saved).contains("CHAIN ") {
        return Err("crash: crashlog.txt on the card doesn't hold the backtrace".into());
    }
    eprintln!(
        "    crash path OK: the image's crash box showed on the plane on screen (offset 0, as WM          leaves it); the panic came back to the loader, reached the PC and the card, and is on          the screen"
    );
    crash_kinds(root, &loader)
}

/// `rp-crash`'s `main`, as `cargo xtask symbols` names it.
pub(crate) const MAIN: &str = "rp_crash::image::main";
/// The function that calls `main` (`rp_image::entry!`'s).
pub(crate) const INTO_MAIN: &str = "rp_crash::image::__rp_image_main";

/// A frame-pointer image's backtrace in its run log (ADR-0001,
/// hal/pxa27x/src/backtrace.rs): one `CHAIN` line that reaches where the
/// image began (`start`), its last call `_start`'s (the chain unbroken to
/// the bottom), and the function `want.0` in it: its first call if
/// `want.1`, else any call or where it faulted (`at`). The addresses are
/// read through `cargo xtask symbols` on `elf`, the image as built.
pub(crate) fn check_chain(
    root: &Path,
    elf: &Path,
    log: &str,
    what: &str,
    at: Option<u32>,
    want: (&str, bool),
) -> Result<(), String> {
    let chains: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("CHAIN "))
        .collect();
    let [chain] = chains[..] else {
        return Err(format!(
            "crash {what}: want one CHAIN line in the run log, found {}:{log}",
            chains.len()
        ));
    };
    let calls: Vec<String> = chain
        .split_whitespace()
        .skip(1)
        .take_while(|w| w.starts_with("0x"))
        .map(str::to_string)
        .collect();
    let end = chain
        .split_whitespace()
        .skip(1 + calls.len())
        .collect::<Vec<_>>()
        .join(" ");
    if end != "start" || calls.is_empty() {
        return Err(format!(
            "crash {what}: the chain doesn't reach the start: `{chain}`"
        ));
    }
    let elf_arg = elf.display().to_string();
    let named = crate::symbols::symbols(root, &elf_arg, &calls)?;
    // A `symbols` line's function, without its offset.
    let function = |l: &str| -> String {
        let f = l.split_whitespace().nth(1).unwrap_or("");
        f.split_once('+').map_or(f, |(name, _)| name).to_string()
    };
    if named.last().map(|l| function(l)).as_deref() != Some("_start") {
        return Err(format!(
            "crash {what}: the chain's last call isn't _start's:\n{}",
            named.join("\n")
        ));
    }
    let (name, first) = want;
    let mut seen = named.clone();
    if first {
        seen.truncate(1);
    } else if let Some(at) = at {
        seen.extend(crate::symbols::symbols(
            root,
            &elf_arg,
            &[format!("{at:#x}")],
        )?);
    }
    if !seen.iter().any(|l| function(l) == name) {
        return Err(format!(
            "crash {what}: want {name} {}:\n{}",
            if first {
                "as the chain's first call"
            } else {
                "in the chain or where it faulted"
            },
            named.join("\n")
        ));
    }
    eprintln!(
        "    backtrace OK ({what}): {} calls back to _start, {name} {}",
        calls.len(),
        if first { "first" } else { "among them" }
    );
    for l in &named {
        eprintln!("        {l}");
    }
    Ok(())
}

/// Each fault kind through rp-image's crash path (quality audit C38):
/// `rp-crash` built to fault by a data abort, a prefetch abort, an
/// undefined instruction, a system call with no handler and the run limit.
/// Each must come back to the loader marked as a crash (never "did not
/// return", the watchdog's report of a hang, nor a clean return), with its
/// fault line in the run log and on the card, the SPSR of the mode it came
/// from (C44, C61) and its backtrace back to `_start` (ADR-0001).
pub(crate) fn crash_kinds(root: &Path, loader: &Path) -> Result<(), String> {
    for (switch, line, want) in [
        ("RP_CRASH_DATA", "FAULT DataAbort at ", (MAIN, false)),
        // `main` jumped to an unmapped address: the fault's address says
        // nothing, the chain's first call is the call into `main`.
        (
            "RP_CRASH_PREFETCH",
            "FAULT PrefetchAbort at ",
            (INTO_MAIN, true),
        ),
        ("RP_CRASH_UNDEFINED", "FAULT Undefined at ", (MAIN, false)),
        ("RP_CRASH_SWI", "FAULT Swi at ", (MAIN, false)),
        // Interrupted in `spin`: its caller first.
        ("RP_CRASH_RUN_LIMIT", "FAULT RunLimit at ", (MAIN, true)),
        // R790: an LDRD 4 off its 8-byte boundary, the PXA27x's alignment
        // fault (kit os-0031's every Pages and Music open; the emulator
        // let it through before rp-v0.54.0). As the data abort: `main`
        // in the chain, or where it faulted.
        ("RP_CRASH_LDRD", "FAULT DataAbort at ", (MAIN, false)),
        // Started with another timer channel waiting on the run limit's
        // line (the X51v, 2026-12-26): it must go on to its own crash.
        ("RP_CRASH_LEFTOVER", "FAULT Undefined at ", (MAIN, false)),
    ] {
        let image = variant_image(root, "rp-crash", (switch, "1"))?;
        let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
        let frame = rp_loadproto::frame(&payload);
        let card = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 32 * 1024,
            sectors_per_cluster: 8,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let sd = scratch(
            root,
            &format!("sd-crash-{}.img", switch.to_ascii_lowercase()),
        )?;
        std::fs::write(&sd, &card).map_err(|e| format!("{}: {e}", sd.display()))?;
        let output = boot(
            root,
            &Boot {
                image: loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &[],
                // The fault line, on the serial port first.
                input: Some((&frame, line)),
                during: None,
                then: Some("RPL END"),
                timeout: BOOT_TIMEOUT,
            },
        )?;
        let log = output
            .rsplit_once("RPL LOG")
            .map(|(_, l)| l)
            .ok_or_else(|| format!("crash {switch}: no run log after the image faulted"))?;
        if !log.contains(line) || !log.contains("[the image crashed") {
            return Err(format!(
                "crash {switch}: the run log doesn't report the fault as a crash:{log}"
            ));
        }
        if log.contains("did not return") {
            return Err(format!(
                "crash {switch}: went through a watchdog reset instead of back to the loader"
            ));
        }
        if switch == "RP_CRASH_LEFTOVER"
            && !(log.contains("left waiting: channel 5 matched true")
                && log.contains("found waiting and cleared: FIQ 80, timer matched 20"))
        {
            return Err(format!(
                "crash {switch}: the interrupt left waiting was not found and cleared:{log}"
            ));
        }
        // R694: before its own crash, each fault kind inside a guarded
        // call came back as a fault, and the image went on.
        let guard = "guarded calls (R694): data abort caught true, prefetch abort caught true \
                     (PrefetchAbort at 0x80000000), undefined caught true (Undefined), a clean \
                     call returned true, the caller's values kept true";
        if !log.contains(guard) {
            return Err(format!(
                "crash {switch}: a fault in a guarded call did not come back as one (R694):{log}"
            ));
        }
        // R847: what a faulted call held is free, a call inside another
        // comes back by itself, and a panic ends the call, not the image.
        let holds = "guarded holds (R847): free after a fault true, a call inside another its \
                     own true, a panic caught true (Panic), free after it true";
        let Some((caught, crash)) = log
            .split_once(holds)
            .filter(|(before, _)| before.contains("PANIC a guarded call's test panic"))
        else {
            return Err(format!(
                "crash {switch}: a guarded call's holds, nesting or panic went wrong (R847):{log}"
            ));
        };
        // The caught panic says its own calls, one line of them; the
        // image's crash, after it, says its own below.
        let elf = image.with_extension("elf");
        let caught_as = format!("{switch}, its caught panic");
        check_chain(root, &elf, caught, &caught_as, None, (MAIN, false))?;
        // The SPSR names the mode the fault came from (quality audit C44:
        // the abort entries reported 0, on the X51v): an image runs in SVC
        // or SYS mode.
        let spsr = log
            .split(line)
            .nth(1)
            .and_then(|rest| rest.split(" spsr 0x").nth(1))
            .and_then(|v| u32::from_str_radix(v.get(..8)?, 16).ok())
            .ok_or_else(|| format!("crash {switch}: no SPSR in the fault line:{log}"))?;
        if !matches!(spsr & 0x1F, 0x13 | 0x1F) {
            return Err(format!(
                "crash {switch}: the fault line's SPSR 0x{spsr:08x} names no mode an image runs in"
            ));
        }
        let saved = card_file(&sd, "crashlog.txt")?;
        if !String::from_utf8_lossy(&saved).contains(line) {
            return Err(format!(
                "crash {switch}: crashlog.txt on the card doesn't hold the fault"
            ));
        }
        let at = log
            .split(line)
            .nth(1)
            .and_then(|rest| u32::from_str_radix(rest.strip_prefix("0x")?.get(..8)?, 16).ok());
        check_chain(root, &elf, crash, switch, at, want)?;
        eprintln!(
            "    crash path OK: `{}` came back to the loader as a crash",
            line.trim_end()
        );
    }
    crash_board(root, loader)
}

/// The kinds of board state the loader keeps that the emulator models
/// (all six: the CPLD, PWM0 and the 2700G's registers hold what's
/// written). Quality audit C39.
pub(crate) const BOARD_KINDS: [&str; 6] = [
    "amplifier",
    "codec/USB bits",
    "backlight",
    "gamma",
    "MBXCLK",
    "M24CLK",
];

/// Quality audit C39 (option B): `rp-crash` built with `RP_CRASH_BOARD`
/// changes every kind of board state the loader keeps, then panics. The
/// loader, recording the board at its first start, must put each kind back
/// on the return and read it back as recorded.
pub(crate) fn crash_board(root: &Path, loader: &Path) -> Result<(), String> {
    crash_board_with(root, loader, &[("RP_CRASH_BOARD", "1")], &BOARD_KINDS)?;
    // The unattended device runs' two images: a panic, and a spin with
    // interrupts off that only the run limit's FIQ ends.
    let docked = &BOARD_KINDS[2..];
    let on = ("RP_CRASH_BOARD_DOCKED", "1");
    crash_board_with(root, loader, &[on], docked)?;
    crash_board_with(root, loader, &[on, ("RP_CRASH_RUN_LIMIT", "1")], docked)?;
    crash_dead_timer(root, loader)?;
    loader_without_tick(root)
}

/// C126: a loader the timer's interrupt never reaches still closes a
/// crashed run's log, says so in it, and its loop still runs seconds later.
fn loader_without_tick(root: &Path) -> Result<(), String> {
    let loader = super::variant_image_envs(root, "rp-loader", &[("RP_LOADER_LOSE_TICK", "1")])?;
    let image = raw_image(root, "rp-crash")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    // Long past the 50 ms after which its loop would sleep on the tick.
    let quiet = || {
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            4000,
            "loader without its tick",
        )
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RPL END")),
            during: Some(&quiet),
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )
    .map_err(|e| format!("loader without its tick: {e}"))?;
    let (_, log) = output
        .rsplit_once("RPL LOG")
        .ok_or_else(|| format!("loader without its tick: no run log:{output}"))?;
    for want in ["the timer's interrupt does not come", "[the image crashed"] {
        if !log.contains(want) {
            return Err(format!("loader without its tick: no `{want}`:{log}"));
        }
    }
    let ready = log
        .split_once("RPL END")
        .map_or(0, |(_, after)| after.matches(LOADER_MARKER).count());
    if ready < 2 {
        return Err(format!(
            "loader without its tick: {ready} READY lines in the 4 s after the log: its loop stopped:{log}"
        ));
    }
    eprintln!("    loader without its tick OK: closed the log, said so, {ready} READY lines after");
    Ok(())
}

/// C126: a crash gets home with the OS timer standing still in the image
/// (every timed wait on the crash path must end without it).
fn crash_dead_timer(root: &Path, loader: &Path) -> Result<(), String> {
    let image = super::variant_image_envs(root, "rp-crash", &[("RP_CRASH_DEAD_TIMER", "1")])?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RETROPANE-CRASH-TEST")),
            during: None,
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT,
        },
    )
    .map_err(|e| format!("crash with a dead timer: {e}"))?;
    for want in ["the timer stands still: true", "[the image crashed"] {
        if !output.contains(want) {
            return Err(format!("crash with a dead timer: no `{want}`:{output}"));
        }
    }
    eprintln!("    crash with a dead timer OK: back at the loader");
    Ok(())
}

/// [`crash_board`] on its own (`emu-crash` runs it with the rest).
pub fn boot_loader_crash_board(root: &Path) -> Result<(), String> {
    let loader = raw_image(root, "rp-loader")?;
    crash_board(root, &loader)
}

/// [`crash_board`] for one build: `kinds` must be put back, no other.
fn crash_board_with(
    root: &Path,
    loader: &Path,
    envs: &[(&str, &str)],
    kinds: &[&str],
) -> Result<(), String> {
    let image = super::variant_image_envs(root, "rp-crash", envs)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let output = boot(
        root,
        &Boot {
            image: loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&frame, "RETROPANE-CRASH-TEST")),
            during: None,
            then: Some("RPL END"),
            timeout: BOOT_TIMEOUT,
        },
    )?;
    if !output.contains("board: recorded as Windows Mobile left it") {
        return Err(format!(
            "crash board: the loader's first start didn't record the board:{output}"
        ));
    }
    let line = output
        .lines()
        .find(|l| l.contains("board: put back"))
        .ok_or_else(|| format!("crash board: nothing put back on the return:{output}"))?;
    for kind in BOARD_KINDS {
        if line.contains(&format!(" {kind};")) != kinds.contains(&kind) {
            return Err(format!(
                "crash board: `{kind}` put back, or not, against {kinds:?}: {line}"
            ));
        }
    }
    if !line.ends_with("read back: as recorded") {
        return Err(format!("crash board: not as recorded after: {line}"));
    }
    eprintln!("    crash board OK: {line}");
    Ok(())
}

/// Sends the loader an image that hangs with interrupts off (one `b .`
/// instruction, MMU and IRQs off), which the soft run limit can't reach,
/// and checks the backstop: the hardware watchdog resets the machine, the
/// loader starts again and reports that the run didn't return. The emulator
/// restarts the loader itself; on the device Windows Mobile's StartUp
/// folder does (docs: SD kit README, loader/). A 1 s limit keeps the
/// backstop at 31 s. The image starts the cycle counter first (`PMNC` bit 0,
/// as rp-noise leaves it): emulator releases before rp-v0.14.0 aborted on
/// the reset with the counter running instead of rebooting as the device does.
pub fn boot_loader_hang(root: &Path) -> Result<(), String> {
    let loader = raw_image(root, "rp-loader")?;
    let mut hang = rp_loadproto::control_frame("limit 1");
    // mov r0, #1; mcr p14, 0, r0, c0, c1, 0 (PMNC: count); b .
    let words = [0xE3A0_0001u32, 0xEE00_0E11, 0xEAFF_FFFE];
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    hang.extend(rp_loadproto::frame(&code));
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&hang, "did not return")),
            during: None,
            then: None,
            timeout: Duration::from_secs(120),
        },
    )?;
    if !output.contains("RPL OK") {
        return Err("watchdog: the hanging image was never started".into());
    }
    eprintln!("    watchdog OK: a hung image reset the device and the loader reported it");
    Ok(())
}

/// The card's loader after an image returns, with no PC program on its
/// port: it keeps the watchdog (armed by the run) fed however long it waits.
/// Its link patience (90 s, then a reset) is for a loader started as an
/// image only; on 2026-10-17 it fired after an rp-today run whose USB never
/// came back, and the Axim landed on Dell's factory prompt. The emulated PC
/// enumerates the loader but no program opens its port (the USB chardev has
/// no client), so the link is never proven, as on that day. A loader that
/// stopped feeding would reset within 90 + 30 s of the return; this waits
/// 150 s and wants no start after the one the return makes.
pub fn boot_loader_keeps_feeding(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    keep-fed: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let light = dir.join("rp-light.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-light"), &light)?;
    let payload = std::fs::read(&light).map_err(|e| format!("{}: {e}", light.display()))?;
    let input = rp_loadproto::frame(&payload);
    let args = usb_args(4);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let wait = || -> Result<(), String> {
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            150000,
            "keeps-feeding",
        )?;
        Ok(())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: Some((&input, "RPL END")),
            during: Some(&wait),
            then: None,
            timeout: Duration::from_secs(400),
        },
    )?;
    // Kept for reading: what the loader printed while it waited.
    let _ = std::fs::write(dir.join("keepfed.txt"), &output);
    // Ready once at the first boot, once after the image returned; a third
    // is a reset.
    let starts = output.matches("BENCH boot_loader_ready").count();
    if starts != 2 {
        return Err(format!(
            "keep-fed: the loader started {starts} times (2 wanted: a watchdog reset after the image returned?):{output}"
        ));
    }
    eprintln!(
        "    keep-fed OK: after the image returned, the loader kept the watchdog fed for 150 s with no PC program on its port"
    );
    Ok(())
}

/// The soft run limit (overnight item 55): an image that runs forever with
/// interrupts on and never checks in must come back to the loader with a
/// crash report saying so, with no reset (on the X51v a reset lands on
/// Dell's factory-restore prompt). A 2 s limit keeps the test short.
pub fn boot_loader_run_limit(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let hang = dir.join("rp-hang.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-hang"), &hang)?;
    let payload = std::fs::read(&hang).map_err(|e| format!("{}: {e}", hang.display()))?;
    let mut input = rp_loadproto::control_frame("limit 2");
    input.extend(rp_loadproto::frame(&payload));
    let started = Instant::now();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&input, "RPL END")),
            during: None,
            then: None,
            timeout: Duration::from_secs(60),
        },
    )?;
    let took = started.elapsed();
    if !output.contains("RPL OK limit 2 s") {
        return Err("run limit: the loader didn't take `limit 2`".into());
    }
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("run limit: no run log after the image came back")?;
    if !log.contains("RETROPANE-HANG-TEST") || !log.contains("FAULT RunLimit") {
        return Err(format!("run limit: the run log doesn't report it:{log}"));
    }
    // The interrupted code's mode in the report (quality audit C61: the
    // FIQ entry kept none, every run-limit report said spsr 0): rp-hang
    // spins in SVC mode.
    let spsr = log
        .split("FAULT RunLimit at ")
        .nth(1)
        .and_then(|rest| rest.split(" spsr 0x").nth(1))
        .and_then(|v| u32::from_str_radix(v.get(..8)?, 16).ok())
        .ok_or_else(|| format!("run limit: no SPSR in the fault line:{log}"))?;
    if spsr & 0x1F != 0x13 {
        return Err(format!(
            "run limit: the fault line's SPSR 0x{spsr:08x} isn't SVC mode, where rp-hang spins"
        ));
    }
    // Where it was stuck (2026-11-14: every run-limit report said
    // `at 0x00000000`): the interrupted instruction, in the image.
    let at = log
        .split("FAULT RunLimit at 0x")
        .nth(1)
        .and_then(|v| u32::from_str_radix(v.get(..8)?, 16).ok())
        .ok_or_else(|| format!("run limit: no address in the fault line:{log}"))?;
    if at == 0 {
        return Err(format!("run limit: the fault line names no address:{log}"));
    }
    // rp-hang is built may-omit (ADR-0001): no chain walked; its report
    // lists the calls its stack shows instead (os-slim F4: `CALLS`).
    if !log.contains("CALLS") || log.contains("CHAIN ") {
        return Err(format!(
            "run limit: a may-omit image's report must list `CALLS` and walk no chain:{log}"
        ));
    }
    if log.contains("did not return") {
        return Err("run limit: went through a reset instead of back to the loader".into());
    }
    eprintln!(
        "    run limit OK: a program that never checked in came back to the loader after its 2 s limit, with a report and no reset ({} s in all)",
        took.as_secs()
    );
    Ok(())
}

/// A FAT card image at `path` holding `files` (card paths, their folders
/// made as needed).
pub(crate) fn files_card(path: &Path, files: &[(&str, &[u8])]) -> Result<(), String> {
    use rp_hal_api::{BlockDevice, BlockError};
    struct Mem(Vec<u8>);
    impl BlockDevice for Mem {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut disk = Mem(img);
    {
        let mut vol = rp_fat::Volume::mount(&mut disk, rp_fat::format::PARTITION_START)
            .map_err(|e| format!("card: mount: {}", e.name()))?;
        let mut scratch = vec![0u8; 64 * 1024];
        let mut made: Vec<String> = Vec::new();
        for (name, data) in files {
            let mut dir = String::new();
            let parts: Vec<&str> = name.split('/').collect();
            for p in &parts[..parts.len() - 1] {
                if !dir.is_empty() {
                    dir.push('/');
                }
                dir.push_str(p);
                if !made.contains(&dir) {
                    vol.mkdir(&dir, &mut scratch)
                        .map_err(|e| format!("card: mkdir {dir}: {}", e.name()))?;
                    made.push(dir.clone());
                }
            }
            vol.put(name, data, &mut scratch)
                .map_err(|e| format!("card: {name}: {}", e.name()))?;
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, &disk.0).map_err(|e| format!("{}: {e}", path.display()))
}

/// The OS build started from the card (docs/design/os-build.md O2), three
/// runs with no PC tool unless said: (1) a card with an OS build (a small
/// image standing in for the OS: `rp-light`, so the check runs in seconds)
/// whose image matches its manifest: checked, the countdown, started with
/// no PC, and it runs; (2) the same card with one byte of the image changed:
/// refused, never started; (3) the good card with the PC sending an image
/// during the countdown: the loader stays and runs the PC's.
pub fn boot_loader_os(root: &Path) -> Result<(), String> {
    use rp_loadproto::{OS_IMAGE, OS_MANIFEST};
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let light = dir.join("rp-light.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-light"), &light)?;
    let os = std::fs::read(&light).map_err(|e| format!("{}: {e}", light.display()))?;
    // A manifest as long as a full kit's and more (300 more files, ~26 KB,
    // past the loader's 16 KiB read): the image's line first, so the card
    // still starts (the emulator caught a 16,465 B one refused whole,
    // 2026-12-13).
    let mut listed = vec![(OS_IMAGE.to_string(), os.clone())];
    listed.extend((0..300).map(|n| {
        (
            format!("Music/RetroPane Samples/listed-{n:03}.mp3"),
            Vec::new(),
        )
    }));
    let manifest = crate::osbuild::manifest(&listed);
    assert!(
        manifest.len() > rp_loadproto::OS_MANIFEST_READ,
        "the check's manifest is long"
    );
    let good = scratch(root, "os-card.img")?;
    files_card(
        &good,
        &[(OS_IMAGE, &os), (OS_MANIFEST, manifest.as_bytes())],
    )?;
    let mut broken = os.clone();
    let mid = broken.len() / 2;
    broken[mid] ^= 0x01;
    let bad = scratch(root, "os-card-bad.img")?;
    files_card(
        &bad,
        &[(OS_IMAGE, &broken), (OS_MANIFEST, manifest.as_bytes())],
    )?;
    let run = |card: &Path, marker: &str, input: Option<(&[u8], &str)>, then: Option<&str>| {
        boot(
            root,
            &Boot {
                image: &loader,
                marker,
                screenshot: None,
                sd_image: Some(card),
                steps: &[],
                extra: &[],
                input,
                during: None,
                then,
                timeout: BOOT_TIMEOUT,
            },
        )
    };
    // (1) Started from the card, with no PC.
    let out = run(
        &good,
        "OS: starting from the card",
        None,
        Some(LIGHT_MARKER),
    )?;
    if !out.contains(&format!(
        "OS build on the card: {} bytes, checked",
        os.len()
    )) {
        return Err(format!("os: no check line before the start:\n{out}"));
    }
    // (2) A copy that differs: refused.
    let out = run(&bad, "os.bin differs from its manifest", None, None)?;
    if out.contains("OS: starting from the card") {
        return Err(format!("os: a damaged copy was started:\n{out}"));
    }
    // (3) The PC speaks first: the loader stays and runs what it sends.
    let frame = rp_loadproto::frame(&os);
    let out = run(&good, LOADER_MARKER, Some((&frame, "RPL END")), None)?;
    if !out.contains("OS: the PC sent a command") || out.contains("OS: starting from the card") {
        return Err(format!("os: the PC's load did not keep the loader:\n{out}"));
    }
    // (4) Stray bytes during the countdown (line noise, a port probe; the
    // X51v stayed in the loader on one, 2026-12-05): ignored, the card
    // start goes on.
    let out = run(
        &good,
        LOADER_MARKER,
        Some((b"AT\r\n\x00\xffR P", "OS: starting from the card")),
        Some(LIGHT_MARKER),
    )?;
    if out.contains("OS: the PC sent a command") {
        return Err(format!("os: stray bytes kept the loader:\n{out}"));
    }
    // (5) R694: an OS that crashes (a test image that takes a data abort) is
    // started again from the card with nobody there, three times, then
    // left at the crash screen, not in a loop.
    let crash = super::variant_image(root, "rp-crash", ("RP_CRASH_DATA", "1"))?;
    let os = std::fs::read(&crash).map_err(|e| format!("{}: {e}", crash.display()))?;
    let manifest = crate::osbuild::manifest(&[(OS_IMAGE.to_string(), os.clone())]);
    let crashes = scratch(root, "os-card-crash.img")?;
    files_card(
        &crashes,
        &[(OS_IMAGE, &os), (OS_MANIFEST, manifest.as_bytes())],
    )?;
    let out = run(
        &crashes,
        "OS: starting from the card",
        None,
        // (the fourth crash's report is on the serial line before the loader
        // is back and says READY)
        Some("OS: it crashed, nothing is started again"),
    )?;
    let starts = out.matches("OS: starting from the card").count();
    let again = out.matches("OS: it crashed, starting it again").count();
    if starts != 4 || again != 3 {
        return Err(format!(
            "os: an OS that crashes was started {starts} times and said to be started again {again} times, not 4 and 3 (R694):\n{out}"
        ));
    }
    eprintln!(
        "    os OK: the card's OS checked against its manifest ({} bytes) and started with no PC; a copy one byte off refused; a PC load during the countdown kept the loader; stray bytes did not",
        os.len()
    );
    Ok(())
}

#[cfg(test)]
mod voltage_check {
    use super::{found_code, raised_again};

    fn log(mhz: u32, code: &str) -> String {
        format!(
            "  CKEN 01801c41 (00d91aa3); {mhz} MHz (208); Wi-Fi\n  the voltage pins read {code} again after 1506 ms, then the clock\n"
        )
    }

    /// Only the code of the speed found passes, at the model's speed and the
    /// X51v's; no speed in the log, no pass.
    #[test]
    fn only_the_right_code_passes() {
        for (mhz, right) in [(520, "110"), (624, "111")] {
            for n in 0..8 {
                let code = format!("{n:03b}");
                assert_eq!(
                    raised_again(&log(mhz, &code)),
                    code == right,
                    "{mhz} {code}"
                );
            }
        }
        assert_eq!(found_code("no speed here"), None);
        assert!(!raised_again(&log(91, "110")));
    }
}

#[cfg(test)]
mod standby_tests {
    use super::standby_order;

    const FIRST: &str = "  next: Levels\n  next: Volts\n  next: Up\n  ok  the way down and up without a standby: PASS\n";

    fn log(trip: &str) -> String {
        format!("{FIRST}{}", trip.repeat(4))
    }

    #[test]
    fn the_order_is_asked_for_and_a_swapped_one_fails() {
        let right = "  next: Levels\n  next: Volts\n  next: Asleep(3)\n  next: Awake\n  next: Up\n";
        assert!(standby_order(&log(right), 4));
        let voltage_first =
            "  next: Volts\n  next: Levels\n  next: Asleep(3)\n  next: Awake\n  next: Up\n";
        assert!(!standby_order(&log(voltage_first), 4));
        let up_asleep =
            "  next: Levels\n  next: Asleep(3)\n  next: Volts\n  next: Awake\n  next: Up\n";
        assert!(!standby_order(&log(up_asleep), 4));
        assert!(!standby_order(&log(right).replace("PASS", "BAD"), 4));
        assert!(!standby_order("", 4));
    }
}
