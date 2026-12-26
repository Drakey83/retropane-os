//! `cargo xtask emu-today-usb`: a USB keyboard and a USB mouse work Today
//! in the emulator (ADR-0033 R4), on the fork's OHCI (QEMU's own, at the
//! PXA27x's place) behind a hub.
//!
//! The image is a variant: a normal one never takes the USB connector. With
//! no finger on the screen and no button pressed, the mouse opens Start,
//! the keyboard opens Tasks, the mouse opens its add line, the keyboard
//! types a task (capitals, a shifted sign, a letter rubbed out) and Enter
//! adds it. The keyboard is then pulled out with a letter held, plugged in
//! again, and drives Start to Back to loader. The task is then read from
//! the card image: what was typed went the whole way, or the check fails.
//! Beside them sits a card reader, which the OS has no use for: it must be
//! named and left alone.

use super::apps::{Hands, card};
use super::happy::{at_rest, until};
#[allow(clippy::wildcard_imports)]
use super::*;
use crate::screen::Qmp;
use serde_json::json;

/// The task typed. The card holds it nowhere before the run. (Nothing Tasks
/// reads as more than text: `#7` is a tag, and leaves the title.)
const TASK: &str = "Oil USB hinge (B)";

/// The key (QEMU's name) and whether Shift goes with it, for the
/// characters of [`TASK`] on a US keyboard.
fn key_of(c: char) -> Option<(String, bool)> {
    Some(match c {
        ' ' => ("spc".into(), false),
        '(' => ("9".into(), true),
        ')' => ("0".into(), true),
        'a'..='z' | '0'..='9' => (c.to_string(), false),
        'A'..='Z' => (c.to_ascii_lowercase().to_string(), true),
        _ => return None,
    })
}

#[test]
fn the_task_can_be_typed() {
    assert!(TASK.chars().all(|c| key_of(c).is_some()));
    assert_eq!(key_of('('), Some(("9".into(), true)));
}

/// Longer than the keyboard's report interval (10 ms) and the loop's pass.
const KEY_MS: u32 = 60;

fn press(hands: &Hands, qmp: &mut Qmp, code: &str) -> Result<(), String> {
    qmp.key(code, true)?;
    hands.hold(KEY_MS)?;
    qmp.key(code, false)?;
    hands.hold(KEY_MS)
}

fn write_out(hands: &Hands, qmp: &mut Qmp, text: &str) -> Result<(), String> {
    for c in text.chars() {
        let (code, shift) = key_of(c).ok_or(format!("today-usb: no key for {c:?}"))?;
        if shift {
            qmp.key("shift", true)?;
            hands.hold(KEY_MS)?;
        }
        press(hands, qmp, &code)?;
        if shift {
            qmp.key("shift", false)?;
            hands.hold(KEY_MS)?;
        }
    }
    Ok(())
}

fn slide(hands: &Hands, qmp: &mut Qmp, dx: i32, dy: i32) -> Result<(), String> {
    qmp.execute(&json!({
        "execute": "input-send-event",
        "arguments": { "events": [
            { "type": "rel", "data": { "axis": "x", "value": dx } },
            { "type": "rel", "data": { "axis": "y", "value": dy } },
        ] }
    }))?;
    hands.hold(KEY_MS)
}

/// The pointer to `(x, y)`: into the top left corner, then out by counts.
/// From 28 counts a report on, the shell moves two pixels a count
/// (`shell/core/src/pointer.rs`), so where it lands is known.
fn point_at(hands: &Hands, qmp: &mut Qmp, x: u16, y: u16) -> Result<(), String> {
    for _ in 0..6 {
        slide(hands, qmp, -100, -100)?;
    }
    let (dx, dy) = (i32::from(x) / 2, i32::from(y) / 2);
    let far = dx.max(dy);
    if !(28..=127).contains(&far) {
        return Err(format!("today-usb: ({x}, {y}) isn't one report away"));
    }
    slide(hands, qmp, dx, dy)
}

fn click(hands: &Hands, qmp: &mut Qmp) -> Result<(), String> {
    for down in [true, false] {
        qmp.execute(&json!({
            "execute": "input-send-event",
            "arguments": { "events": [
                { "type": "btn", "data": { "down": down, "button": "left" } }
            ] }
        }))?;
        hands.hold(KEY_MS)?;
    }
    Ok(())
}

/// How many devices of this kind the log says joined.
fn joined(log: &str, kind: &str) -> usize {
    log.lines()
        .filter(|l| l.contains("usb host: ") && l.contains(" joined at ") && l.ends_with(kind))
        .count()
}

/// See the module.
pub fn boot_loader_today_usb(root: &Path) -> Result<(), String> {
    const HUB: &str = "usb-hub,bus=usb-bus.0,port=2,id=hub";
    const KEYS: &str = "usb-kbd,bus=usb-bus.0,port=2.1,id=keys";
    const MOUSE: &str = "usb-mouse,bus=usb-bus.0,port=2.2,id=mouse";
    const READER: &str = "usb-ccid,bus=usb-bus.0,port=2.3,id=reader";
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image_envs(root, "rp-today", &[("RP_TODAY_USB_HOST", "1")])?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (disk, _) = card(&release, SD_IMAGE_BYTES)?;
    if holds(&disk.0, TASK) {
        return Err("today-usb: the card holds the task before it is typed".into());
    }
    let sd = scratch(root, "today-usb-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let run = || -> Result<(), String> {
        let mut qmp = Qmp::connect(monitor_port() + 1)?;
        until(&hands, 60, "the USB devices", &|l| {
            joined(l, ": Hub") == 1
                && joined(l, ": Input") == 2
                && l.contains("usb host: ")
                && l.contains("no use for it")
        })?;
        at_rest(&hands, "usb-today")?;
        // Start by the mouse (the title bar's corner is Start's), Tasks by
        // the keyboard's arrows and Enter
        for _ in 0..6 {
            slide(&hands, &mut qmp, -100, -100)?;
        }
        click(&hands, &mut qmp)?;
        at_rest(&hands, "usb-start")?;
        for _ in 0..=rp_shell::Shell::menu_row("Tasks") {
            press(&hands, &mut qmp, "down")?;
        }
        press(&hands, &mut qmp, "ret")?;
        until(&hands, 60, "Tasks", &|l| {
            l.contains("program: Tasks read in")
        })?;
        at_rest(&hands, "usb-tasks")?;
        // its list, the add line under the mouse
        press(&hands, &mut qmp, "ret")?;
        at_rest(&hands, "usb-list")?;
        let line = rp_app_tasks::ADD_LINE;
        point_at(&hands, &mut qmp, line.x + line.w / 2, line.y + line.h / 2)?;
        click(&hands, &mut qmp)?;
        at_rest(&hands, "usb-line")?;
        write_out(&hands, &mut qmp, TASK)?;
        write_out(&hands, &mut qmp, "x")?;
        press(&hands, &mut qmp, "backspace")?;
        at_rest(&hands, "usb-typed")?;
        press(&hands, &mut qmp, "ret")?;
        at_rest(&hands, "usb-added")?;
        // pulled out with a key held: let go of, never repeating on
        qmp.key("down", true)?;
        hands.hold(KEY_MS)?;
        qmp.execute(&json!({ "execute": "device_del", "arguments": { "id": "keys" } }))?;
        until(&hands, 20, "the keyboard gone", &|l| {
            l.lines()
                .any(|l| l.contains("usb host: ") && l.contains(" left at "))
        })?;
        at_rest(&hands, "usb-pulled")?;
        qmp.execute(&json!({
            "execute": "device_add",
            "arguments": { "driver": "usb-kbd", "bus": "usb-bus.0", "port": "2.1", "id": "again" }
        }))?;
        until(&hands, 20, "the keyboard again", &|l| {
            joined(l, ": Input") == 3
        })?;
        // Back to loader, Start's last row
        press(&hands, &mut qmp, "meta_l")?;
        at_rest(&hands, "usb-menu")?;
        for _ in 0..24 {
            press(&hands, &mut qmp, "down")?;
        }
        press(&hands, &mut qmp, "ret")
    };
    let out = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[
                "-icount", "shift=0", "-device", HUB, "-device", KEYS, "-device", MOUSE, "-device",
                READER,
            ],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: Some("RPL END"),
            // (the upload over the serial line is most of it, as emu-apps)
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("today-usb: the image never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("today-usb: the image didn't return cleanly:{log}"));
    }
    for l in log.lines().filter(|l| l.contains("usb host: ")) {
        eprintln!("    {}", l.trim());
    }
    if !log.contains("usb host: stopped, ") {
        return Err(format!(
            "today-usb: the connector was never given back before the loader:{log}"
        ));
    }
    // never what is typed (a password may be)
    if log.contains(TASK) {
        return Err("today-usb: the run log holds the typed text".into());
    }
    let after = std::fs::read(&sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    if !holds(&after, TASK) {
        return Err(format!(
            "today-usb: the card has no task {TASK:?} (the screens: target/emulator/apps-usb-*.ppm):{log}"
        ));
    }
    eprintln!(
        "    today usb OK: behind a hub, a USB mouse opened Start and Tasks' add line, a USB keyboard typed {TASK:?} and it is on the card; pulled out with a key held and plugged in again, the keyboard drove Start to Back to loader"
    );
    Ok(())
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}
