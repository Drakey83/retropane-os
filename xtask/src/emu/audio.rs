//! The audio checks: rp-tone, the audio sleep and restart, rp-audio-s1 and -s2, their recordings judged.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Audio: `rp-tone` under the loader over USB (WM8750 over I2C, I2S fed by
/// a DMA ring): 440 Hz for 500 ms to the speaker, then, with the headphones
/// plugged in while it waits, 1000 Hz for 50 ms to them. The emulator records
/// to a wav file, and the first tone's pitch is measured from its zero
/// crossings.
pub fn boot_loader_tone(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    tone: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = raw_image(root, "rp-tone")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let wav = scratch(root, "tone.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let port = monitor_port();
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        // Headphones in while the image waits for the jack (after its
        // first tone): the second tone goes to them.
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            4000,
            "tone",
        )?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        // An emulator with the audio wiring as measured under Windows
        // Mobile (rp-v0.23.0, `codec-power`: the codec answers only while
        // CPLD 0x1C bit 1 powers it, the jack on GPIO83 high when plugged in)
        // checks the jack too; an older one modelled the jack on GPIO96,
        // which the image no longer reads, and only the first tone is
        // checked there.
        let wired = mon.query("qom-get /machine codec-power")?.contains("true");
        mon.query("qom-set /machine/peripheral/jack pressed true")?;
        let log = usb_read_until(&mut s, "RPL END", 40)?;
        let mut wants = vec![
            "probe standard, as run 2",
            "tone 440 Hz 1000 ms (48000 frames",
            "tone 660 Hz 1000 ms (48000 frames",
            "tone 880 Hz 1000 ms (48000 frames",
            "by DMA",
            "to speaker",
            "codec at 0x1a",
            "speaker amplifier on (CPLD 14 bit 1)",
            "codec power put back off",
            "TONE-OK",
        ];
        // A release with the measured I2S restart rule (rp-v0.24.0) drops
        // the switch-on straight after a stop, as the X51v does.
        if mon.query("qom-get /machine i2s-restart")?.contains("true") {
            wants.push("I2S switched on again at once after a stop: taken false");
        }
        if wired {
            wants.extend([
                "headphones out (GPIO83 0; GPIO96 1)",
                "headphones in (GPIO83 1)",
                "speaker amplifier off (headphones)",
                "PLUG IN THE HEADPHONES NOW (30 s)",
                "to headphones",
            ]);
        } else {
            eprintln!(
                "    tone: this emulator's jack is the old GPIO96 model (before rp-v0.23.0): the jack part is skipped"
            );
        }
        for want in wants {
            if !log.contains(want) {
                return Err(format!("tone: no {want:?} in the run log:{log}"));
            }
        }
        if let Some(line) = log.lines().find(|l| l.starts_with("tone 440")) {
            eprintln!("    rp-tone: {}", line.trim());
        }
        // Let the backend write out what it has.
        guest_hold(&mut mon, 500, "tone")?;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(90),
        },
    )?;
    let (found, seconds) = first_notes(&wav, &[440.0, 660.0, 880.0], "tone")?;
    eprintln!(
        "    tone OK: WM8750 found on I2C, three notes through I2S, recorded at {:.1}, {:.1} and {:.1} Hz over {seconds:.3} s",
        found[0], found[1], found[2]
    );
    Ok(())
}

/// The codec's sleep (ADR-0032 R5, S1b): `rp-audio-s1` built with
/// `RP_AUDIO_SLEEP`. After a note the codec sleeps within the quiet time
/// with I2S still running; a sound with no wake first wakes it from sleep
/// (VMID and the amplifier: ~150 ms); three taps on the screen wake it as
/// the stylus lands, so each click starts right at the lift.
pub fn boot_loader_audio_sleep(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    audio sleep: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image(root, "rp-audio-s1", ("RP_AUDIO_SLEEP", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let port = monitor_port();
    let args: Vec<String> = usb_args(2).into();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        mon.query("qom-set /machine/peripheral/jack pressed false")?;
        let mut qmp = crate::screen::Qmp::connect(port + 1)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        // Three taps, each held 4 s (the image waits up to 30 s for each,
        // so a slow emulator still finds the stylus down), 12 s apart.
        let centre = (0x4000, 0x4000);
        guest_hold(&mut mon, 20000, "audio-sleep")?;
        for _ in 0..3 {
            qmp.touch(Some(centre))?;
            guest_hold(&mut mon, 4000, "audio-sleep")?;
            qmp.touch(None)?;
            guest_hold(&mut mon, 8000, "audio-sleep")?;
        }
        let log = usb_read_until(&mut s, "RPL END", 60)?;
        for want in [
            "SLEEP TEST: HEADPHONES OUT",
            "TEST 1:",
            "TEST 2: A NOTE WITH NO TOUCH FIRST",
            "TEST 5:",
            "DONE: DID YOU HEAR 2 NOTES AND 3 CLICKS?",
            "board bits put back as found",
            "AUDIO-S1-OK",
        ] {
            if !log.contains(want) {
                return Err(format!("audio sleep: no {want:?} in the run log:{log}"));
            }
        }
        let asleep = log.matches("codec asleep").count();
        let running = log.matches("I2S still running: true").count();
        if asleep != 5 || running != 5 {
            return Err(format!(
                "audio sleep: {asleep} sleeps, {running} with I2S running (wanted 5 and 5):{log}"
            ));
        }
        let woke = log.matches("(from sleep: true)").count();
        if woke != 4 {
            return Err(format!(
                "audio sleep: {woke} wakes from sleep (wanted 4: the alarm-style note and three taps):{log}"
            ));
        }
        // Each click starts right at the lift: the codec was already up.
        for l in log.lines().filter(|l| l.contains("the click started")) {
            let ms: u32 = l
                .split("started ")
                .nth(1)
                .and_then(|r| r.split(' ').next())
                .and_then(|n| n.parse().ok())
                .ok_or(format!("audio sleep: unreadable click line {l:?}"))?;
            if ms > 30 {
                return Err(format!(
                    "audio sleep: a click started {ms} ms after the lift:{log}"
                ));
            }
        }
        if log.contains("didn't sleep") || log.contains("no tap in 30 s") {
            return Err(format!("audio sleep: a step didn't happen:{log}"));
        }
        if let Some(l) = log.lines().find(|l| l.contains("the chip woke in")) {
            eprintln!("    audio sleep: {}", l.trim());
        }
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(150),
        },
    )?;
    eprintln!(
        "    audio sleep OK: five sleeps with I2S running, four wakes from sleep, every click at the lift"
    );
    Ok(())
}

/// `rp-tone` with `RP_TONE_WAKE` (R1151): the codec put to sleep and woken
/// eight ways, a note after each. Here every wake must find the codec and play
/// its note; whether a wake pops is the to hear.
pub fn boot_loader_tone_wake(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    tone wake: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    // R1151: the two values copied from Dell; what they come to is the
    // device's to say. The emulator has no microphone (docs/hw/emulator.md):
    // every boost is asked, and the run must say that nothing was recorded.
    let boosts = |log: &str| {
        log.lines()
            .filter(|l| l.starts_with("boost +") && l.ends_with("NOT HEARD, set false"))
            .count()
    };
    tone_variant(root, "RP_TONE_COPIED", &|log| {
        let asked = log
            .lines()
            .filter(|l| l.contains(" us before the first word: 3 of 3 answered at once"))
            .count();
        if asked != 4 || boosts(log) != 4 || !log.contains("SOUND CHECKS DONE") {
            return Err(format!(
                "tone copied: {asked} waits and {} boosts of 4 each:{log}",
                boosts(log)
            ));
        }
        Ok(())
    })?;
    // The microphone alone, as the next X51v run asks it.
    tone_variant(root, "RP_TONE_MIC", &|log| {
        if boosts(log) != 4
            || !log.contains("TONE-MIC: FAIL - 0 of 4 boosts recorded whole, the note heard at 0")
            || !log.contains("SOUND CHECKS DONE")
        {
            return Err(format!("tone mic: {} boosts of 4:{log}", boosts(log)));
        }
        Ok(())
    })?;
    tone_variant(root, "RP_TONE_WAKE", &|log| {
        let up = log
            .lines()
            .filter(|l| l.starts_with("wake ") && l.ends_with("asleep true up true"))
            .count();
        let notes = log
            .lines()
            .filter(|l| l.starts_with("tone 660 Hz 300 ms (14400 frames"))
            .count();
        if up != 8 || notes != 8 || !log.contains("WAKES DONE") {
            return Err(format!(
                "tone wake: {up} wakes and {notes} notes of 8 each:{log}"
            ));
        }
        Ok(())
    })
}

fn tone_variant(
    root: &Path,
    flag: &str,
    judge: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image_with(root, "rp-tone", (flag, "1"), Some(("RP_TONE_LEVEL", "5")))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let wav = scratch(root, "tone-wake.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let said = std::cell::RefCell::new(String::new());
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        let log = usb_read_until(&mut s, "RPL END", 180)?;
        judge(&log)?;
        *said.borrow_mut() = log;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(240),
        },
    )?;
    eprintln!("    {flag} OK; run log:{}", said.borrow());
    Ok(())
}

/// ADR-0032 A6's device bench (`rp-tone` built with `RP_TONE_DMA_RESTART`):
/// the audio DMA channel stops at its chain's STOP link while I2S runs,
/// stays stopped 0-1,000 ms, and is restarted as option B would restart
/// it. Here every try must stop at the chain's end, move again, finish and
/// leave I2S on; the timings are the device's to measure (the emulator's
/// DMA restarts in no time), so none is checked. The codec is off, so the
/// link must drain on its own clock as on the X51v (`i2s-free-run`,
/// rp-v0.27.0+); an older emulator never moves the DMA, and is skipped.
pub fn boot_loader_dma_restart(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    dma restart: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image(root, "rp-tone", ("RP_TONE_DMA_RESTART", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    // The model's I2S drains its FIFO only into an audio backend (without
    // one the DMA moves a burst and waits): a recording nobody checks.
    let wav = scratch(root, "dma-restart.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let port = monitor_port();
    let skipped = std::cell::Cell::new(false);
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        if !mon.query("qom-get /machine i2s-free-run")?.contains("true") {
            skipped.set(true);
            return Ok(());
        }
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        let log = usb_read_until(&mut s, "RPL END", 90)?;
        for want in [
            "restart: I2S at 44.1 kHz",
            "restart: 15 tries",
            "RETROPANE-TONE-OK",
        ] {
            if !log.contains(want) {
                return Err(format!("dma restart: no {want:?} in the run log:{log}"));
            }
        }
        let tries = log.lines().filter(|l| l.contains(" try ")).count();
        let moved = log
            .lines()
            .filter(|l| l.contains(" try ") && l.contains("I2S on true; finished Some(true)"))
            .count();
        let chain_end = log
            .lines()
            .filter(|l| l.contains(" try ") && l.contains("stopped at byte 131072,"))
            .count();
        if tries != 15 || moved != 15 || chain_end != 15 {
            return Err(format!(
                "dma restart: {tries} tries, {moved} moved and finished with I2S on, {chain_end} stopped at the chain's end (wanted 15 each):{log}"
            ));
        }
        if log.contains("NO MOVE") || log.contains("never stopped") || log.contains("refused") {
            return Err(format!("dma restart: a try failed:{log}"));
        }
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(150),
        },
    )?;
    if skipped.get() {
        eprintln!(
            "    dma restart: skipped (this emulator's I2S drains only into a powered codec: before rp-v0.28.0)"
        );
        return Ok(());
    }
    eprintln!(
        "    dma restart OK: 15 stops at the chain's end with I2S running, every restart moved and finished"
    );
    Ok(())
}

/// Audio service step S1 (ADR-0032, `rp-audio-s1`): audio up at 44.1 kHz
/// through the service, three notes to the speaker (pitch checked in the
/// recording: a codec set to another rate than I2S would shift it), the
/// headphones plugged in while up (re-routed by the edge latch), down and
/// straight back up (the restart guard waits, then a note plays: the
/// emulator drops an early switch-on as the X51v does), the headphones
/// pulled while down (no edge: the jack line is low with the codec off, as
/// measured; the next power-up reads it), the board bits put back.
pub fn boot_loader_audio_s1(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    audio S1: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = raw_image(root, "rp-audio-s1")?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let wav = scratch(root, "audio-s1.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let port = monitor_port();
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        // The audio wiring (rp-v0.23.0+), the I2S restart rule (rp-v0.24.0+)
        // and the jack line waiting for VMID (rp-v0.25.0+): what this check is about.
        for prop in ["codec-power", "i2s-restart", "jack-vmid"] {
            if !mon
                .query(&format!("qom-get /machine {prop}"))?
                .contains("true")
            {
                return Err(format!(
                    "audio S1: this emulator lacks the {prop} model (pin rp-v0.25.0 or later)"
                ));
            }
        }
        // The steps: headphones in at the start, out at step 2. At step 4
        // the check leaves them out (the user puts them back): the model
        // records only the speaker's voice, and the recording keeps only
        // the last power-up's sound, so the last note must go to the
        // speaker to be checked.
        mon.query("qom-set /machine/peripheral/jack pressed true")?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        guest_hold(&mut mon, 7000, "audio-s1")?;
        mon.query("qom-set /machine/peripheral/jack pressed false")?;
        let log = usb_read_until(&mut s, "RPL END", 60)?;
        for want in [
            "RetroPane audio S1 (44.1 kHz",
            "STEP 1: HEADPHONES IN",
            "up (first): codec at 0x1a, to headphones, waited 0 ms",
            "note 440 Hz: 44100 frames",
            "note 880 Hz: 44100 frames",
            "STEP 2: PULL THE HEADPHONES OUT NOW",
            "jack: rerouted to speaker (edge latch, debounced)",
            "board: speaker amplifier on",
            "STEP 3: LEAVE THEM OUT",
            "up (straight after down): codec at 0x1a, to speaker",
            "STEP 4: PUT THE HEADPHONES BACK IN NOW",
            "while down: a jack edge came: false",
            "up (after the change while down): codec at 0x1a, to speaker",
            "board: speaker amplifier off",
            "DONE: 6 NOTES IN ALL",
            "board bits put back as found",
            "AUDIO-S1-OK",
        ] {
            if !log.contains(want) {
                return Err(format!("audio S1: no {want:?} in the run log:{log}"));
            }
        }
        // The guard waited (most of 700 ms: down takes a few) and the note
        // after it played.
        let waited = log
            .lines()
            .find(|l| l.starts_with("up (straight after down)"))
            .and_then(|l| l.split("waited ").nth(1))
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse::<u32>().ok())
            .ok_or("audio S1: no guard wait in the log")?;
        if !(500..=700).contains(&waited) {
            return Err(format!("audio S1: the restart guard waited {waited} ms"));
        }
        let played = log.matches("frames in").count();
        if played != 6 {
            return Err(format!("audio S1: {played} notes played, wanted 6:{log}"));
        }
        if log.contains("failed") || log.contains("stream ") {
            return Err(format!("audio S1: a step failed:{log}"));
        }
        guest_hold(&mut mon, 500, "audio-s1")?;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(120),
        },
    )?;
    // Each power-up re-opens the emulator codec's voice, and its wav
    // backend starts the file again: the recording holds the last session,
    // its one note (880 Hz). Its pitch proves both sides at 44.1 kHz (a
    // codec left at 48 kHz would play it ~9% sharp).
    let (found, seconds) = first_notes(&wav, &[880.0], "audio S1")?;
    eprintln!(
        "    audio S1 OK: three power-ups at 44.1 kHz through the service, the last note recorded at {:.1} Hz over {seconds:.3} s; jack re-routed while up, the restart guard waited, no jack change seen for our own power-down",
        found[0]
    );
    Ok(())
}

/// A PC that stays silent after a plug-in (quality audit B1, docs/hw/udc.md
/// "unplugged, but nobody came"): the emulated host ignores the loader's
/// first plug-in (`pxa27x-udc.ignore-plugs=1`, rp-v0.26.0+). The loader's
/// retry (`pxa-udc` `unplug::Patience`: no bus reset for 10 s, unplug and
/// present again) must get it configured and talking; without the retry it
/// waits forever (an emulator mutant).
pub fn boot_loader_silent_pc(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) || !device_has(root, "pxa27x-udc", "ignore-plugs") {
        eprintln!(
            "    silent PC: skipped (this emulator's USB host can't stay silent: rp-v0.26.0)"
        );
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let mut args: Vec<String> = usb_args(15).into();
    args.extend(["-global".into(), "pxa27x-udc.ignore-plugs=1".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        // The first plug-in passes in silence; the retry comes after 10 s
        // of the loader's time without a bus reset.
        let mut s = usb_connect(15)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 90)?;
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
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(150),
        },
    )?;
    let _ = output;
    eprintln!("    silent PC OK: the first plug-in ignored, the loader's retry got it configured");
    Ok(())
}

/// ADR-0032 A6, audit E3 (`rp-audio-s2` built with `RP_AUDIO_E3`): the
/// ring that stops at the end of the mixed sound. A: a rising scale (a
/// semitone every 100 ms), the mixer stalled 400 ms after 1 s: the
/// recording must hold the scale, one gap of silence, and the scale
/// carrying on, its notes never going down (a replay of the ring's last
/// quarter second would), none missing. B: the scale again with five wakes
/// held back until the engine is inside the end's piece (the race): the
/// notes in order with no gap. The log: the stall late once and stopped,
/// five races forced, nothing failed. The headphones are out (the model
/// records the speaker's voice).
pub fn boot_loader_audio_e3(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    audio E3: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image(root, "rp-audio-s2", ("RP_AUDIO_E3", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let wav = scratch(root, "audio-e3.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let port = monitor_port();
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        mon.query("qom-set /machine/peripheral/jack pressed false")?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 15)?;
        let log = usb_read_until(&mut s, "RPL END", 150)?;
        for want in [
            "E3 TEST A",
            "E3A RESULT",
            "E3A RING",
            "E3 TEST B",
            "E3B RESULT",
            "E3B RING",
            "E3 ALL",
            "E3 DONE",
            "board bits put back as found",
            "AUDIO-S2-OK",
        ] {
            if !log.contains(want) {
                return Err(format!("audio E3: no {want:?} in the run log:{log}"));
            }
        }
        let line = |key: &str| -> Result<&str, String> {
            log.lines()
                .find(|l| l.contains(key))
                .ok_or(format!("audio E3: no {key:?} line"))
        };
        let after = |l: &str, key: &str| -> Result<u64, String> {
            l.split(key)
                .nth(1)
                .and_then(|r| r.trim_start().split([' ', ',']).next())
                .and_then(|n| n.parse().ok())
                .ok_or(format!("audio E3: no {key:?} in {l:?}"))
        };
        let a = line("E3A RING")?;
        if after(a, "late")? != 1 || after(a, "stops")? < 1 || after(a, "restarts")? < 1 {
            return Err(format!(
                "audio E3: the stall wasn't one late wake with the engine stopped and started again: {a:?}"
            ));
        }
        let b = line("E3B RING")?;
        if after(b, "forced")? != 5 || after(b, "late")? != 0 {
            return Err(format!("audio E3: five races not forced cleanly: {b:?}"));
        }
        // No stream heard dry, in either part (A6 run 2: the scale ran dry
        // once after the stall; a dry stretch is now counted only when it
        // plays).
        for part in ["E3A RESULT", "E3B RESULT"] {
            let l = line(part)?;
            if after(l, "dry")? != 0 {
                return Err(format!("audio E3: a stream ran dry: {l:?}"));
            }
        }
        let all = line("E3 ALL")?;
        if after(a, "failed")? != 0 || after(b, "failed")? != 0 || after(all, "failed")? != 0 {
            return Err(format!("audio E3: the ring's end failed to move:{log}"));
        }
        // The engine stood stopped through the rest of the stall: 400 ms
        // less the mix it had (245 ms) and its piece's silence.
        let stall = line("  stall:")?;
        if after(stall, "end, stopped")? < 100 {
            return Err(format!(
                "audio E3: the engine stopped under 100 ms: {stall:?}"
            ));
        }
        if !line("  stall:")?.contains("had stopped") {
            return Err(format!(
                "audio E3: the engine still played at the stall's end (longer than the mix and its piece): {:?}",
                line("  stall:")?
            ));
        }
        for l in log.lines().filter(|l| {
            l.contains("E3A") || l.contains("E3B") || l.contains("stall:") || l.contains("race ")
        }) {
            eprintln!("    audio E3: {}", l.trim());
        }
        guest_hold(&mut mon, 500, "audio-e3")?;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(240),
        },
    )?;
    let found = e3_recording(&wav)?;
    eprintln!("    audio E3 OK: {found}");
    Ok(())
}

/// The scale `rp-audio-s2`'s E3 run plays (a semitone every 100 ms).
pub(crate) const E3_SCALE: [f64; 24] = [
    440.0, 466.0, 494.0, 523.0, 554.0, 587.0, 622.0, 659.0, 698.0, 740.0, 784.0, 831.0, 880.0,
    932.0, 988.0, 1047.0, 1109.0, 1175.0, 1245.0, 1319.0, 1397.0, 1480.0, 1568.0, 1661.0,
];

/// The pitch of `x` from its first and last zero crossings, each placed
/// between its two samples (a fraction of a sample): accurate to well
/// under 1 Hz over 20 ms, where counting crossings resolves only 50 Hz
/// (coarser than a semitone).
pub(crate) fn fine_pitch(x: &[i16], rate: u32) -> f64 {
    let at: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, p)| (p[0] < 0) != (p[1] < 0))
        .map(|(i, p)| {
            let (a, b) = (f64::from(p[0]), f64::from(p[1]));
            i as f64 + a / (a - b)
        })
        .collect();
    match (at.first(), at.last()) {
        (Some(f), Some(l)) if at.len() > 2 && l > f => {
            (at.len() - 1) as f64 / 2.0 / ((l - f) / f64::from(rate))
        }
        _ => 0.0,
    }
}

/// `emu-audio-e3`'s rule that a scale never goes down (quality audit
/// C22). A window raises the highest note only when the next window is the
/// same note: a window across a join (or a note's quiet onset after
/// silence) can read as any pitch, and one read too high made every window
/// of the true note after it "below" (C22's "note 1 after 3/4" at part B's
/// first window, 2026-10-22). Two windows in a row below the highest
/// confirmed note are a replay (a lap of the ring is a quarter second of
/// earlier notes, a dozen windows).
#[derive(Default)]
pub(crate) struct Rising {
    /// The highest note seen in two windows in a row.
    pub(crate) high: usize,
    /// The window before, if it was a note.
    pub(crate) prev: Option<usize>,
    /// Windows in a row below `high` by more than one note.
    pub(crate) below: usize,
}

impl Rising {
    /// A window holding note `n`: `Some(high)` if it is a replay.
    pub(crate) fn note(&mut self, n: usize) -> Option<usize> {
        self.below = if n + 1 < self.high { self.below + 1 } else { 0 };
        if self.below >= 2 {
            return Some(self.high);
        }
        if self.prev == Some(n) {
            self.high = self.high.max(n);
        }
        self.prev = Some(n);
        None
    }

    /// A window that is quiet or no note of the scale.
    pub(crate) fn other(&mut self) {
        self.prev = None;
    }
}

/// `emu-audio-e3`'s recording: 20 ms windows, each silent, a note of the
/// scale (its pitch within 2.5%, by [`fine_pitch`]), or neither (a join
/// between notes). The two scales (A, B) are the two runs of notes split
/// by the long pause; in each the notes never go down and all 24 are
/// there (one window out of order is a join, where a stop's cleared
/// frames skew the pitch: a replay of the old looping ring would be a
/// quarter second of earlier notes); B has no gap over 20 ms. A's stall
/// gap: the fork's I2S sends nothing while its FIFO is empty (the stopped
/// DMA), so the recording closes it up (docs/hw/emulator.md); the log's
/// "stopped N ms" holds it instead. Should the model send silence there,
/// A's one gap must be at least 100 ms.
pub(crate) fn e3_recording(wav: &Path) -> Result<String, String> {
    let (x, rate) = wav_left(wav, "audio E3")?;
    let w = rate as usize / 50;
    #[derive(Clone, Copy, PartialEq)]
    enum Win {
        Quiet,
        Note(usize),
        Other,
    }
    let wins: Vec<Win> = x
        .chunks_exact(w)
        .map(|c| {
            if rms(c) < 200.0 {
                return Win::Quiet;
            }
            let hz = fine_pitch(c, rate);
            E3_SCALE
                .iter()
                .position(|&n| (hz - n).abs() < n * 0.025)
                .map_or(Win::Other, Win::Note)
        })
        .collect();
    // Runs of notes, split where at least 600 ms is quiet (the pauses).
    let mut parts: Vec<Vec<(usize, Win)>> = Vec::new();
    let mut quiet = usize::MAX;
    for (k, &v) in wins.iter().enumerate() {
        match v {
            Win::Quiet => quiet = quiet.saturating_add(1),
            _ => {
                if quiet >= 30 {
                    parts.push(Vec::new());
                }
                quiet = 0;
            }
        }
        if let Some(p) = parts.last_mut() {
            p.push((k, v));
        }
    }
    for p in &mut parts {
        while p.last().is_some_and(|&(_, v)| v == Win::Quiet) {
            p.pop();
        }
    }
    let parts: Vec<_> = parts.into_iter().filter(|p| p.len() > 25).collect();
    if parts.len() != 2 {
        return Err(format!(
            "audio E3: the recording holds {} scales, wanted 2 (A, B)",
            parts.len()
        ));
    }
    let mut said = Vec::new();
    // In windows: A's gap at least 100 ms, B's at most 20 ms.
    for (name, p, gap_min, gap_max) in [("A", &parts[0], 5, usize::MAX), ("B", &parts[1], 0, 1)] {
        let mut rising = Rising::default();
        let mut seen = [0usize; 24];
        let (mut run, mut gaps, mut longest) = (0usize, 0usize, 0usize);
        for &(k, v) in p {
            match v {
                Win::Note(n) => {
                    if let Some(high) = rising.note(n) {
                        return Err(format!(
                            "audio E3: in {name} the scale went down at {:.2} s (note {} after {}): a replay",
                            k as f64 / 50.0,
                            n + 1,
                            high + 1
                        ));
                    }
                    seen[n] += 1;
                }
                Win::Quiet => {
                    rising.other();
                    run += 1;
                    continue;
                }
                Win::Other => rising.other(),
            }
            if run > 1 {
                gaps += usize::from(run >= gap_min.max(2));
            }
            longest = longest.max(run);
            run = 0;
        }
        let missing: Vec<usize> = (0..24).filter(|&n| seen[n] < 2).map(|n| n + 1).collect();
        if !missing.is_empty() {
            return Err(format!(
                "audio E3: in {name} notes {missing:?} are missing or short"
            ));
        }
        if name == "A" && (gaps > 1 || (gaps == 1 && longest < gap_min)) {
            return Err(format!(
                "audio E3: A holds {gaps} gaps of silence (the longest {} ms), wanted one of at least 100 ms",
                longest * 20
            ));
        }
        if longest > gap_max {
            return Err(format!(
                "audio E3: B has a gap of {} ms (the race must leave none)",
                longest * 20
            ));
        }
        said.push(format!(
            "{name} all 24 notes rising, longest silence {} ms",
            longest * 20
        ));
    }
    Ok(said.join("; "))
}

/// Audio service step S2 (ADR-0032, `rp-audio-s2`): the mixer on the
/// emulated X51v, the headphones out the whole run (the model records the
/// speaker's voice). The two notes of test 1 come from a 22.05 kHz and a
/// 48 kHz stream, the second placed to start where the first ends: both
/// must be recorded at 880 Hz, back to back (a wrong conversion ratio shifts
/// the pitch). Three taps through QMP each get a click within 10 ms; the
/// tune alone sleeps long (few wakes a second), with clicks the interval is
/// short; no wake is late and no stream runs dry anywhere; the limiter
/// works on the overload (6A) and not at half volume (6B); the board bits
/// are put back.
/// The output level `emu-audio-s2` builds the image at: 19, 29 dB down on
/// the codec's audio taper (`rp_drv_wm8750`'s `TAPER_DB`), the attenuation
/// level 60 gave on the linear-in-dB curve the check's thresholds were set
/// for (the recording's 2,000 loudness line between the full parts and the
/// quieter tunes under the clicks, 6A's peak without a flat top). The check
/// tests the mixer, not the codec's curve; at 60 on the taper (-9 dB) the
/// quiet tunes swallowed the clicks and the loud parts would clip.
const S2_LEVEL: &str = "19";

pub fn boot_loader_audio_s2(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    audio S2: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    // The clicks the log says were played (taps and timed ones), for the
    // recording's check.
    let clicks_seen = std::cell::RefCell::new(0usize);
    let loader = raw_image(root, "rp-loader")?;
    // The mixer's check at the codec attenuation its levels were set for
    // (S2_LEVEL): broken unseen from 24f27fc3 (2026-11-16, the codec's
    // audio taper) to 2026-12-01, found by the suite's timed run and a
    // bisect.
    let image = variant_image(root, "rp-audio-s2", ("RP_AUDIO_LEVEL", S2_LEVEL))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let wav = scratch(root, "audio-s2.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let port = monitor_port();
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
        // Guest time from instructions, as today-sound's: on the host's
        // clock a busy PC's stalls (up to 1.4 s) read as the mixer's late
        // wakes, before and after a change alike (2026-12-25). 4 ns an
        // instruction, slower than the X51v: at 1 ns this image, which
        // polls and never sleeps, ran 45 times slower than real time.
        "-icount".into(),
        "shift=2,sleep=off".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        mon.query("qom-set /machine/peripheral/jack pressed false")?;
        // The link at SADIV's measured rate (rp-v0.26.0+): checked when the
        // model is there.
        let rates = mon.query("qom-get /machine i2s-rates")?.contains("true");
        let mut qmp = crate::screen::Qmp::connect(port + 1)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 60)?;
        // Test 2 waits up to 30 s for each tap from ~8 s into the run.
        let centre = (0x4000, 0x4000);
        guest_hold(&mut mon, 12000, "audio-s2")?;
        for _ in 0..3 {
            qmp.touch(Some(centre))?;
            guest_hold(&mut mon, 2000, "audio-s2")?;
            qmp.touch(None)?;
            guest_hold(&mut mon, 3000, "audio-s2")?;
        }
        let log = usb_read_until(&mut s, "RPL END", 1400)?;
        for want in [
            "RetroPane audio S2: the mixer (44.1 kHz",
            "TEST 1: TWO NOTES",
            "TEST 1 RESULT",
            "TEST 2: TAP THE SCREEN",
            "TEST 2 RESULT",
            "TEST 3 RESULT",
            "TEST 4 RESULT",
            "5A 22 kHz RESULT",
            "5B 11 kHz RESULT",
            "5C 48 kHz RESULT",
            "TEST 6: PULL THE HEADPHONES OUT NOW",
            "sound to the speaker",
            "6A RESULT",
            "6B RESULT",
            "7A RESULT",
            "7B RESULT",
            "DONE: TELL ME TESTS 1-7",
            "board bits put back as found",
            "AUDIO-S2-OK",
        ] {
            if !log.contains(want) {
                return Err(format!("audio S2: no {want:?} in the run log:{log}"));
            }
        }
        // The second note got the start it asked for, to the frame.
        let placed = log
            .lines()
            .find(|l| l.contains("second asked for"))
            .ok_or("audio S2: no placement line")?;
        let asked = placed
            .split("asked for ")
            .nth(1)
            .and_then(|r| r.split(' ').next())
            .ok_or(format!("audio S2: unreadable {placed:?}"))?;
        if !placed.contains(&format!("got Some({asked})")) {
            return Err(format!(
                "audio S2: the second note didn't start where asked: {placed:?}"
            ));
        }
        // A number after `key` in `line` (`12.3`, `4`).
        let num = |line: &str, key: &str| -> Result<f64, String> {
            line.split(key)
                .next()
                .and_then(|l| l.rsplit(' ').next())
                .and_then(|n| n.trim_end_matches('%').parse().ok())
                .ok_or(format!("audio S2: no {key:?} in {line:?}"))
        };
        let after = |line: &str, key: &str| -> Result<f64, String> {
            line.split(key)
                .nth(1)
                .and_then(|r| r.trim_start().split([' ', ',']).next())
                .and_then(|n| n.parse().ok())
                .ok_or(format!("audio S2: no {key:?} in {line:?}"))
        };
        let result = |name: &str| -> Result<&str, String> {
            log.lines()
                .find(|l| l.starts_with(&format!("{name} RESULT")))
                .ok_or(format!("audio S2: no {name} result"))
        };
        for name in [
            "TEST 1",
            "TEST 2",
            "TEST 3",
            "TEST 4",
            "5A 22 kHz",
            "5B 11 kHz",
            "5C 48 kHz",
            "6A",
            "6B",
            "7A",
            "7B",
        ] {
            let l = result(name)?;
            if after(l, "late")? != 0.0 || after(l, "dry")? != 0.0 {
                return Err(format!("audio S2: a late wake or a stream run dry: {l:?}"));
            }
        }
        let taps: Vec<&str> = log
            .lines()
            .filter(|l| l.contains("after the pen landed"))
            .collect();
        if taps.len() != 3 {
            return Err(format!(
                "audio S2: {} taps clicked, wanted 3:{log}",
                taps.len()
            ));
        }
        for l in &taps {
            let ms = after(l, "first sample")?;
            if ms > 10.0 {
                return Err(format!("audio S2: a tap's click {ms} ms late: {l:?}"));
            }
        }
        let clicks = log
            .lines()
            .find(|l| l.contains(" clicks: first sample"))
            .ok_or("audio S2: no click summary")?;
        let worst = num(clicks, " ms at worst")?;
        *clicks_seen.borrow_mut() = clicks
            .trim()
            .split(' ')
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .ok_or(format!("audio S2: unreadable {clicks:?}"))?
            + taps.len();
        if worst > 10.0 {
            return Err(format!("audio S2: a click {worst} ms late: {clicks:?}"));
        }
        let alone = num(result("TEST 3")?, " wakes/s")?;
        let busy = num(result("TEST 4")?, " wakes/s")?;
        if alone > 12.0 || busy < 40.0 {
            return Err(format!(
                "audio S2: {alone} wakes/s with the tune alone (at most 12), {busy} with clicks (at least 40)"
            ));
        }
        if after(result("6A")?, "limited")? == 0.0 {
            return Err("audio S2: the overload in 6A wasn't limited".into());
        }
        let half = result("6B")?;
        if after(half, "limited")? != 0.0 || after(half, "clipped")? != 0.0 {
            return Err(format!(
                "audio S2: half volume was limited or clipped: {half:?}"
            ));
        }
        // Test 2's 16 s: the DMA's rate against the guest's OS timer. With
        // the model it's the X51v's measured 44,317; the emulator's pacing
        // keeps it within 0.3%.
        let dma = after(result("TEST 2")?, "DMA at")?;
        if rates && !(44_190.0..=44_450.0).contains(&dma) {
            return Err(format!(
                "audio S2: the link ran at {dma} frames/s in test 2 (the X51v's 44,317, within 0.3%)"
            ));
        }
        if !rates {
            eprintln!(
                "    audio S2: the link's rate not checked (the emulator lacks i2s-rates: rp-v0.26.0)"
            );
        }
        if !log.contains(" 0 late, 0 dry, 0 clipped") || !log.contains(" failed 0") {
            return Err(format!(
                "audio S2: a late wake, a stream run dry, a clip or a ring end that failed over the whole run:{log}"
            ));
        }
        for l in log.lines().filter(|l| {
            l.contains("RESULT") || l.contains("after the pen") || l.contains(" clicks:")
        }) {
            eprintln!("    audio S2: {}", l.trim());
        }
        guest_hold(&mut mon, 500, "audio-s2")?;
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(1500),
        },
    )?;
    let clicks_played = clicks_seen.into_inner();
    // Test 1's notes, the first sound of the run: 880 Hz from 22.05 kHz,
    // then 880 Hz from 48 kHz.
    let (found, seconds) = first_notes(&wav, &[880.0, 880.0], "audio S2")?;
    // The rest of the recording (one power-up: it holds the whole run).
    let rest = s2_recording(&wav, clicks_played)?;
    eprintln!(
        "    audio S2 OK: the two-rate notes recorded at {:.1} and {:.1} Hz over {seconds:.3} s, back to back; {rest}; taps and clicks within 10 ms; long sleeps with music alone; nothing late or dry",
        found[0], found[1]
    );
    Ok(())
}

/// The tone `rp-port-hello`'s C program plays through the port layer
/// (ports/hello/c/hello.c: 880 Hz for a second, from a 22.05 kHz stream):
/// the recording must hold exactly one stretch of sound, a second long,
/// at that pitch all the way through (20 ms windows: a wrong conversion
/// ratio shifts it, a late wake or a dry queue leaves a hole or a click).
/// Its pitch and length.
pub(crate) fn c_tone(wav: &Path) -> Result<(f64, f64), String> {
    let (x, rate) = wav_left(wav, "C hello")?;
    c_tone_in(&x, rate)
}

/// [`c_tone`] on the samples.
pub(crate) fn c_tone_in(x: &[i16], rate: u32) -> Result<(f64, f64), String> {
    const HZ: f64 = 880.0;
    // A hole of 5 ms ends a stretch.
    let found = stretches(x, rate as usize / 200);
    let [sound] = found.as_slice() else {
        return Err(format!(
            "C hello: the recording holds {} stretches of sound, wanted the one tone (a hole of 5 ms or more splits it)",
            found.len()
        ));
    };
    let seconds = sound.len() as f64 / f64::from(rate);
    // The link's clock is within half a percent of 44.1 kHz (SADIV's
    // measured rate), and the last few dozen frames wait in the converter.
    if !(0.97..=1.02).contains(&seconds) {
        return Err(format!(
            "C hello: the tone lasted {seconds:.3} s, wanted 1 s"
        ));
    }
    let tone = &x[sound.clone()];
    let w = rate as usize / 50;
    for (k, c) in tone.chunks_exact(w).enumerate() {
        let hz = fine_pitch(c, rate);
        if (hz - HZ).abs() > HZ * 0.015 {
            return Err(format!(
                "C hello: {hz:.1} Hz at {:.2} s into the tone, wanted {HZ} Hz",
                k as f64 / 50.0
            ));
        }
    }
    Ok((fine_pitch(tone, rate), seconds))
}

/// A wav's left channel and its rate.
pub(crate) fn wav_left(wav: &Path, what: &str) -> Result<(Vec<i16>, u32), String> {
    let data = std::fs::read(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
    if data.len() < 44 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!("{what}: the emulator wrote no wav"));
    }
    let rate = u32::from_le_bytes([data[24], data[25], data[26], data[27]]);
    let channels = usize::from(u16::from_le_bytes([data[22], data[23]]));
    let left = data[44..]
        .chunks_exact(2 * channels)
        .map(|f| i16::from_le_bytes([f[0], f[1]]))
        .collect();
    Ok((left, rate))
}

/// The stretches of sound in `x` (loud samples with less than `gap`
/// samples of quiet inside), as ranges.
pub(crate) fn stretches(x: &[i16], gap: usize) -> Vec<std::ops::Range<usize>> {
    let loud = |s: i16| s.unsigned_abs() > 2000;
    let mut out = Vec::new();
    let mut start = None;
    let mut last = 0;
    for (k, &s) in x.iter().enumerate() {
        if loud(s) {
            if start.is_none() {
                start = Some(k);
            }
            last = k;
        } else if let Some(st) = start
            && k - last > gap
        {
            out.push(st..last + 1);
            start = None;
        }
    }
    if let Some(st) = start {
        out.push(st..last + 1);
    }
    out
}

/// The pitch of `x` by zero crossings.
pub(crate) fn pitch(x: &[i16], rate: u32) -> f64 {
    let crossings = x.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
    crossings as f64 / 2.0 / (x.len() as f64 / f64::from(rate))
}

pub(crate) fn rms(x: &[i16]) -> f64 {
    (x.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// `emu-audio-s2`'s recording past test 1 (quality audit C13): nine long
/// stretches of sound (tests 1, 3, 5A-5C, 6A, 6B, 7A, 7B; the quieter tunes
/// under tests 2 and 4 fall below the threshold) and one short one per
/// click the log says was played (`clicks`). The tune (659, 784, 880, 988 Hz... a
/// quarter second each) from 22.05, 11.025 and 48 kHz (5A-5C) at its
/// pitch, note by note; 6A (two loud parts, the limiter) with no flat tops
/// and no louder than 6B (the same at half volume) by more than the
/// limiter's headroom; 7A (the speaker filter on) quieter than 7B on the
/// low tune's first note (330 Hz, where the filter cuts about 2 dB) and the
/// same on its last (659 Hz).
pub(crate) fn s2_recording(wav: &Path, clicks: usize) -> Result<String, String> {
    let (x, rate) = wav_left(wav, "audio S2")?;
    let all = stretches(&x, rate as usize / 10);
    let (parts, short): (Vec<_>, Vec<_>) = all
        .iter()
        .cloned()
        .partition(|r| r.len() > rate as usize / 2);
    if parts.len() != 9 || short.len() != clicks {
        let secs: Vec<String> = all
            .iter()
            .map(|r| format!("{:.2}", r.len() as f64 / f64::from(rate)))
            .collect();
        return Err(format!(
            "audio S2: the recording has {} long stretches (wanted 9) and {} clicks (the log played {clicks}); seconds: {}",
            parts.len(),
            short.len(),
            secs.join(", ")
        ));
    }
    let note = rate as usize / 4;
    // The middle 60% of note `k` of a stretch.
    let at = |r: &std::ops::Range<usize>, k: usize| {
        let s = r.start + k * note;
        &x[s + note / 5..s + note * 4 / 5]
    };
    const TUNE: [f64; 8] = [659.0, 784.0, 880.0, 988.0, 1175.0, 988.0, 880.0, 784.0];
    for (name, r) in [("5A", &parts[2]), ("5B", &parts[3]), ("5C", &parts[4])] {
        for (k, &want) in TUNE.iter().enumerate() {
            let hz = pitch(at(r, k), rate);
            if (hz - want).abs() > want * 0.02 {
                return Err(format!(
                    "audio S2: {name} note {} recorded at {hz:.1} Hz, wanted {want} Hz",
                    k + 1
                ));
            }
        }
    }
    // 6A: limited, not clipped: no runs of equal samples at its peak.
    let (a, b) = (&x[parts[5].clone()], &x[parts[6].clone()]);
    let peak = |v: &[i16]| v.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let (pa, pb) = (peak(a), peak(b));
    let flat = a
        .windows(3)
        .filter(|w| w[0] == w[1] && w[1] == w[2] && w[0].unsigned_abs() >= pa - pa / 64)
        .count();
    if flat > 0 || f64::from(pa) > f64::from(pb) * 1.15 {
        return Err(format!(
            "audio S2: 6A peaks {pa} against 6B's {pb}, {flat} flat tops (clipped)"
        ));
    }
    // 7A against 7B: the filter's cut at 330 Hz, nothing at 659 Hz.
    let (fa, fb) = (&parts[7], &parts[8]);
    let low = 20.0 * (rms(at(fa, 0)) / rms(at(fb, 0))).log10();
    let high = 20.0 * (rms(at(fa, 5)) / rms(at(fb, 5))).log10();
    if !(-3.5..=-1.0).contains(&low) || high.abs() > 0.8 {
        return Err(format!(
            "audio S2: the speaker filter took {low:.1} dB at 330 Hz and {high:.1} dB at 659 Hz (wanted about -2.3 and 0)"
        ));
    }
    Ok(format!(
        "{clicks} clicks recorded; the tune at pitch from 22.05, 11.025 and 48 kHz; 6A limited without a flat top (peak {pa}, 6B {pb}); the speaker filter {low:.1} dB at 330 Hz, {high:.1} dB at 659 Hz"
    ))
}

/// The pause between two looks of a wait loop (a screen, a register, a
/// log polled until it shows what's waited for): never a wait by itself
/// (quality audit C2's guard counts sleeps outside this).
pub(crate) fn poll_pause(d: Duration) {
    std::thread::sleep(d);
}

/// Waits until the guest's own clock (OSCR0, 3.25 MHz, read through `mon`,
/// the check's monitor connection: QEMU's monitor takes one client at a
/// time, so a hold never opens its own while the check holds one) has
/// moved `ms` on: "let the image run this long" in
/// its time, not the PC's (a busy PC slows the guest; quality audit C2).
/// An error, naming `what`, if the guest's clock stops for a minute.
pub(crate) fn guest_hold(
    mon: &mut crate::screen::Monitor,
    ms: u32,
    what: &str,
) -> Result<(), String> {
    let mut clock = GuestClock::start(mon, what)?;
    // A tenth of the hold, 5 to 100 ms: a read costs about a millisecond
    // now (screen.rs, the query drain), so a 150 ms tap overshoots by
    // 15 ms at most, never into the shell's tap-and-hold.
    let step = u64::from(ms / 10).clamp(5, 100);
    // A guest clock that crawls (moves, so `ms` never calls it stopped)
    // held the wait forever: R686, emu-game --headset silent 28 minutes
    // until the emulator's kill. Capped in the PC's time at 30 times the
    // hold, a minute at least: a loaded host's emulator runs a few times
    // slower than real time, never thirty.
    let cap =
        Instant::now() + Duration::from_millis(u64::from(ms) * 30).max(Duration::from_secs(60));
    loop {
        let done = clock.ms()?;
        if done >= u64::from(ms) {
            return Ok(());
        }
        if Instant::now() > cap {
            return Err(format!(
                "{what}: the guest's clock crawled: {done} of {ms} ms in {} s of the PC's time",
                Duration::from_millis(u64::from(ms) * 30)
                    .max(Duration::from_secs(60))
                    .as_secs()
            ));
        }
        poll_pause(Duration::from_millis(step));
    }
}

/// The guest's time since [`GuestClock::start`], from its OS timer (OSCR0,
/// 3.25 MHz, read through the monitor), past the counter's wrap.
pub(crate) struct GuestClock<'m> {
    pub(crate) mon: &'m mut crate::screen::Monitor,
    pub(crate) what: String,
    pub(crate) last: u32,
    pub(crate) ticks: u64,
    pub(crate) stuck: Instant,
}

impl<'m> GuestClock<'m> {
    pub(crate) fn start(mon: &'m mut crate::screen::Monitor, what: &str) -> Result<Self, String> {
        let mut c = Self {
            mon,
            what: what.to_string(),
            last: 0,
            ticks: 0,
            // A guest whose clock hasn't moved by then has stopped (a hung
            // emulator, not slow guest work).
            stuck: Instant::now() + Duration::from_secs(60),
        };
        c.last = c.oscr()?;
        Ok(c)
    }

    pub(crate) fn oscr(&mut self) -> Result<u32, String> {
        // A busy emulator sometimes misses one answer: asked again before
        // it counts (a stopped guest is caught by `ms`'s minute).
        let mut tries = 0;
        let out = loop {
            match self.mon.query("xp /1wx 0x40a00010") {
                Ok(o) => break o,
                Err(e) if tries >= 3 => return Err(e),
                Err(_) => tries += 1,
            }
        };
        let hex = out
            .rsplit("0x")
            .next()
            .map(|h| h.trim().trim_end_matches(|c: char| !c.is_ascii_hexdigit()))
            .unwrap_or("");
        u32::from_str_radix(hex, 16).map_err(|_| format!("{}: OSCR0 read: {out}", self.what))
    }

    /// Milliseconds of guest time so far; an error if the guest's clock
    /// hasn't moved for a minute.
    pub(crate) fn ms(&mut self) -> Result<u64, String> {
        let now = self.oscr()?;
        let step = now.wrapping_sub(self.last);
        if step > 0 {
            self.stuck = Instant::now() + Duration::from_secs(60);
        } else if Instant::now() > self.stuck {
            return Err(format!("{}: the guest's clock stopped", self.what));
        }
        self.ticks += u64::from(step);
        self.last = now;
        Ok(self.ticks / 3_250)
    }
}

/// The first stretch of sound in an emulator recording (`wav`): `want`'s
/// notes back to back, a second each. Their measured frequencies (within
/// 4% of `want`, else an error naming `what`) and the stretch's length.
pub(crate) fn first_notes(wav: &Path, want: &[f64], what: &str) -> Result<(Vec<f64>, f64), String> {
    let data = std::fs::read(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
    if data.len() < 44 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!("{what}: the emulator wrote no wav"));
    }
    let rate = u32::from_le_bytes([data[24], data[25], data[26], data[27]]);
    let channels = usize::from(u16::from_le_bytes([data[22], data[23]]));
    let left: Vec<i16> = data[44..]
        .chunks_exact(2 * channels)
        .map(|f| i16::from_le_bytes([f[0], f[1]]))
        .collect();
    // The notes: the stretch between the first and last loud samples.
    let loud = |s: &i16| s.unsigned_abs() > 2000;
    let Some(start) = left.iter().position(loud) else {
        return Err(format!("{what}: the recording is silent"));
    };
    // They end at the first tenth of a second of quiet (later sounds come
    // seconds after).
    let gap = (rate / 10) as usize;
    let mut end = start;
    let mut quiet = 0;
    for (k, s) in left.iter().enumerate().skip(start) {
        if loud(s) {
            end = k;
            quiet = 0;
        } else {
            quiet += 1;
            if quiet > gap {
                break;
            }
        }
    }
    let tones = &left[start..=end];
    let seconds = tones.len() as f64 / f64::from(rate);
    let n = want.len() as f64;
    if !((n - 0.2)..=(n + 0.4)).contains(&seconds) {
        return Err(format!(
            "{what}: recorded {seconds:.3} s of sound (wanted {} notes of 1 s)",
            want.len()
        ));
    }
    // Each note, its middle 80% (away from the joins).
    let part_len = tones.len() / want.len();
    let mut found = Vec::new();
    for (k, &w) in want.iter().enumerate() {
        let part = &tones[k * part_len + part_len / 10..(k + 1) * part_len - part_len / 10];
        let crossings = part.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
        let hz = crossings as f64 / 2.0 / (part.len() as f64 / f64::from(rate));
        if (hz - w).abs() > w * 0.04 {
            return Err(format!(
                "{what}: note {} recorded at {hz:.1} Hz, wanted {w} Hz",
                k + 1
            ));
        }
        found.push(hz);
    }
    Ok((found, seconds))
}

#[cfg(test)]
mod c_tone_tests {
    use super::c_tone_in;

    /// Silence, `secs` of a sine at `hz`, silence, at 44.1 kHz.
    fn recording(hz: f64, secs: f64) -> Vec<i16> {
        let n = (44_100.0 * secs) as usize;
        let tone = (0..n)
            .map(|i| (12_000.0 * (std::f64::consts::TAU * hz * i as f64 / 44_100.0).sin()) as i16);
        let quiet = std::iter::repeat_n(0i16, 22_050);
        quiet.clone().chain(tone).chain(quiet).collect()
    }

    #[test]
    fn the_c_program_s_tone_is_one_second_at_its_pitch_with_no_hole() {
        let (hz, seconds) = c_tone_in(&recording(880.0, 1.0), 44_100).expect("the tone");
        assert!((hz - 880.0).abs() < 1.0 && (seconds - 1.0).abs() < 0.01);
        // The link half a percent fast (SADIV's measured rate) still passes.
        assert!(c_tone_in(&recording(884.3, 0.995), 44_100).is_ok());
        // A wrong conversion ratio (22.05 kHz played as 24 kHz): refused.
        let err = c_tone_in(&recording(957.8, 1.0), 44_100).expect_err("sharp");
        assert!(err.contains("wanted 880 Hz"), "{err}");
        // Short (a queue that ran dry and was dropped), and long.
        assert!(c_tone_in(&recording(880.0, 0.9), 44_100).is_err());
        assert!(c_tone_in(&recording(880.0, 1.1), 44_100).is_err());
        // A hole of 10 ms (a late wake): two stretches, refused.
        let mut holed = recording(880.0, 1.0);
        holed[40_000..40_441].fill(0);
        let err = c_tone_in(&holed, 44_100).expect_err("a hole");
        assert!(err.contains("2 stretches"), "{err}");
        // Nothing recorded.
        assert!(c_tone_in(&[0; 44_100], 44_100).is_err());
    }
}

/// R779 M1b-2's proof (docs/design/multitasking.md): the OS (rp-today
/// built with `RP_TODAY_SOUND_TEST`) plays a made song from the card's
/// Music folder and holds its loop 2 s in the middle, as os-0030's longest
/// steps (an app opened, a song's details read) held it for up to 836 ms
/// against a 743 ms ring. The song is a chirp rising 400 to 1200 Hz over 20
/// s, so its pitch is its clock: the recording of the speaker must rise
/// the whole way with no quiet stretch (a ring lapped replays sound of
/// 743 ms earlier, which reads lower; a dry part reads as silence), and the
/// song's line must say the sound thread refilled parts. Run again built
/// with `RP_TODAY_SOUND_THREAD=0`, the same recording must show the fault,
/// so the check is shown to catch it.
pub fn boot_loader_today_sound(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    today sound: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let with = today_sound_run(root, true, false)?;
    let without = today_sound_run(root, false, false)?;
    match (&with, &without) {
        (Ok(a), Err(b)) => {
            eprintln!("    today sound OK: with the thread {a}; without it, the fault shown: {b}");
            Ok(())
        }
        (Err(a), _) => Err(format!("today sound: with the thread: {a}")),
        (Ok(_), Ok(b)) => Err(format!(
            "today sound: without the thread the recording was clean too ({b}): the check doesn't show the fault"
        )),
    }
}

/// `emu-today-sound cost` (R1339): the build that counts what a song costs
/// the processor (`RP_SOUND_COST`), run through with a plain song: its three
/// stretches and its figure told, none of them `BAD`. The emulator's figure
/// is no figure of the X51v's; the song goes to `target/hands-off/` for the
/// card, the same bytes.
///
/// Iterate: a textbook check of a timing test holds its number to a range,
/// which on an emulator means nothing; ours holds it to having happened as
/// it says, silence silent and the song sounding.
pub fn boot_loader_sound_cost(root: &Path) -> Result<(), String> {
    let name = "sound cost";
    if !has_usb_model(root) {
        return Err(format!("{name}: this emulator has no USB controller model"));
    }
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image(root, "rp-today", ("RP_SOUND_COST", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let release = crate::arm_release(root);
    let sd = super::today::today_card(root, &release)?.ok_or(format!("{name}: no card image"))?;
    // (10 s of it are played; 40 s left the check's 8 MB card no room)
    let song = plain_wav(16);
    let keep = root.join("target/hands-off");
    std::fs::create_dir_all(&keep)
        .and_then(|()| std::fs::write(keep.join("rp-cost.wav"), &song))
        .map_err(|e| format!("{name}: {e}"))?;
    super::loader::card_put(&sd, "Music/Sound test/rp-cost.wav", &song, name)?;
    let pe = release.join("rp-decode.pe");
    let decoders = std::fs::read(&pe).map_err(|e| format!("{name}: {}: {e}", pe.display()))?;
    for (part, data) in super::apps::card_parts(crate::usb::DECODERS, &decoders) {
        super::loader::card_put(&sd, &part, &data, name)?;
    }
    let mut args: Vec<String> = usb_args(2).into();
    args.extend(["-icount".into(), "shift=0,sleep=off".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let log = std::cell::RefCell::new(String::new());
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 240)?;
        *log.borrow_mut() = usb_read_until(&mut s, "RPL END", 800)?;
        Ok(())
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
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(1500),
        },
    )?;
    let log = log.into_inner();
    let kept = scratch(root, "sound-cost.log")?;
    let _ = std::fs::write(&kept, &log);
    let said: Vec<&str> = log.lines().filter(|l| l.contains("sound cost:")).collect();
    let figure = log.lines().find(|l| l.contains("BENCH sound_cpu_whole"));
    let three = [": silence: ", ": the song: ", ": silence again: "];
    if let Some(l) = said.iter().find(|l| l.contains("BAD")) {
        return Err(format!("{name}: {l}: {said:?}"));
    }
    match figure {
        Some(f) if three.iter().all(|w| said.iter().any(|l| l.contains(w))) => {
            eprintln!("    {name} OK: {said:?}; {f}");
            Ok(())
        }
        _ => Err(format!(
            "{name}: not all of it told: {said:?} ({})",
            kept.display()
        )),
    }
}

/// `secs` of a plain 44.1 kHz stereo song: the chirp left, half as loud
/// right.
fn plain_wav(secs: u32) -> Vec<u8> {
    let x = chirp_samples(secs as usize * 44_100);
    let bytes = (x.len() * 4) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(44_100u32.to_le_bytes());
    out.extend((44_100u32 * 4).to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for s in x {
        out.extend(s.to_le_bytes());
        out.extend((s / 2).to_le_bytes());
    }
    out
}

/// R779 M1b-3: [`boot_loader_today_sound`] to a Bluetooth headset. The
/// image pairs the emulator's headset by itself (the radio on, a search,
/// the fixed PINs), streams the chirp to it and holds its loop 2 s; with
/// the sound thread the stream never falls behind its lead (the thread
/// sent the blocks from the song cache), built without it the stream falls
/// the hold's 2 s behind.
pub fn boot_loader_today_hs_sound(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    today headset sound: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    if !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err("today headset sound: the emulator has no BRF6150 (the CPLD's `bt-on`)".into());
    }
    let with = today_sound_run(root, true, true)?;
    let without = today_sound_run(root, false, true)?;
    match (&with, &without) {
        (Ok(a), Err(b)) => {
            eprintln!(
                "    today headset sound OK: with the thread {a}; without it, the fault shown: {b}"
            );
            Ok(())
        }
        (Err(a), _) => Err(format!("today headset sound: with the thread: {a}")),
        (Ok(_), Ok(b)) => Err(format!(
            "today headset sound: without the thread the stream kept up too ({b}): the check doesn't show the fault"
        )),
    }
}

/// The chirp's left channel (both channels the same): 400 Hz rising
/// 40 Hz a second, half scale, `n` samples at 44.1 kHz.
fn chirp_samples(n: usize) -> Vec<i16> {
    (0..n)
        .map(|i| {
            let t = i as f64 / 44_100.0;
            // f(t) = 400 + 40 t Hz: the phase is its integral
            let ph = 2.0 * std::f64::consts::PI * (400.0 * t + 20.0 * t * t);
            (0.5 * ph.sin() * 32_767.0) as i16
        })
        .collect()
}

/// Bits written most significant first (FLAC's order).
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u64, bits: u32) {
        for k in (0..bits).rev() {
            self.acc = self.acc << 1 | (v >> k & 1);
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                (self.acc, self.n) = (0, 0);
            }
        }
    }

    fn align(&mut self) {
        while self.n != 0 {
            self.put(0, 1);
        }
    }
}

/// FLAC's CRC-8 (x^8 + x^2 + x + 1) and CRC-16 (x^16 + x^15 + x^2 + 1).
fn flac_crc(b: &[u8], bits: u32, poly: u32) -> u32 {
    let top = 1u32 << (bits - 1);
    let mask = (1u64 << bits) as u32 - 1;
    let mut c = 0u32;
    for &x in b {
        c ^= u32::from(x) << (bits - 8);
        for _ in 0..8 {
            c = if c & top != 0 {
                (c << 1) ^ poly
            } else {
                c << 1
            } & mask;
        }
    }
    c
}

/// The chirp as a FLAC file (R779 M1b-2's check: a compressed song, as the
/// song cache is sized for; a WAV is ten times an MP3's bytes a second and
/// the 256 KB cache held only 1.5 s of it). 4,096-sample frames, left and
/// side: the left by fixed order-2 prediction with one Rice partition, the
/// side (both channels equal) one constant 0. Read back by the
/// player's decoder in a test.
fn chirp_flac(secs: u32) -> Vec<u8> {
    const BLOCK: usize = 4096;
    let n = (secs as usize * 44_100) / BLOCK * BLOCK;
    let x = chirp_samples(n);
    let mut out = b"fLaC".to_vec();
    // STREAMINFO, the last metadata block
    out.extend_from_slice(&[0x80, 0, 0, 34]);
    let mut si = Bits {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    si.put(BLOCK as u64, 16);
    si.put(BLOCK as u64, 16);
    si.put(0, 24);
    si.put(0, 24);
    si.put(44_100, 20);
    si.put(1, 3); // two channels
    si.put(15, 5); // 16 bits
    si.put(n as u64, 36);
    si.put(0, 64);
    si.put(0, 64); // no MD5
    out.extend_from_slice(&si.out);
    for (fno, blk) in x.as_chunks::<BLOCK>().0.iter().enumerate() {
        let mut f = Bits {
            out: Vec::new(),
            acc: 0,
            n: 0,
        };
        f.put(0xFFF8, 16); // sync, fixed blocks
        f.put(0b1100, 4); // 4096 samples
        f.put(0b1001, 4); // 44.1 kHz
        f.put(0b1000, 4); // left and side
        f.put(0b100, 3); // 16 bits
        f.put(0, 1);
        // the frame number, UTF-8 coded
        let v = fno as u32;
        if v < 0x80 {
            f.put(u64::from(v), 8);
        } else {
            assert!(v < 0x800);
            f.put(u64::from(0xC0 | v >> 6), 8);
            f.put(u64::from(0x80 | (v & 0x3F)), 8);
        }
        let crc8 = flac_crc(&f.out, 8, 0x07);
        f.put(u64::from(crc8), 8);
        // left: fixed, order 2
        f.put(0, 1);
        f.put(0b001010, 6);
        f.put(0, 1);
        f.put(u64::from(blk[0] as u16), 16);
        f.put(u64::from(blk[1] as u16), 16);
        let res: Vec<i32> = (2..BLOCK)
            .map(|i| i32::from(blk[i]) - 2 * i32::from(blk[i - 1]) + i32::from(blk[i - 2]))
            .collect();
        let zig = |r: i32| ((r << 1) ^ (r >> 31)) as u32;
        let mean = res.iter().map(|&r| u64::from(zig(r))).sum::<u64>() / res.len() as u64;
        let k = (64 - mean.max(1).leading_zeros()).saturating_sub(1).min(14);
        f.put(0, 2); // Rice, 4-bit parameters
        f.put(0, 4); // one partition
        f.put(u64::from(k), 4);
        for &r in &res {
            let u = zig(r);
            for _ in 0..u >> k {
                f.put(0, 1);
            }
            f.put(1, 1);
            f.put(u64::from(u & ((1 << k) - 1)), k);
        }
        // side: constant 0 at 17 bits
        f.put(0, 1);
        f.put(0, 6);
        f.put(0, 1);
        f.put(0, 17);
        f.align();
        let crc16 = flac_crc(&f.out, 16, 0x8005);
        f.put(u64::from(crc16), 16);
        out.extend_from_slice(&f.out);
    }
    out
}

/// One run: `Ok(summary)` when the recording rises unbroken and (with the
/// thread) the thread refilled; `Err(what)` for the fault found. The outer
/// `Err` is a run that didn't happen (no log, no recording).
/// The sets of the headset's volume in the radio's log: at least one, and
/// no more than a few. A headset rounds a set to its own level and reports
/// that; taken as a turn of its wheel, each answer drew another set
/// (os-0038: 499 in 20 s, the radio flooded and the music garbled).
fn volume_sets(log: &str) -> Result<usize, String> {
    match log.matches("the headset's volume set to").count() {
        0 => Err("the headset's volume was never set".into()),
        n @ 1..=3 => Ok(n),
        n => Err(format!(
            "the headset's volume was set {n} times: its own answers echoed back"
        )),
    }
}

#[test]
fn a_volume_echo_is_caught() {
    let one = "x51v-brf6150: the headset's volume set to 64, taken as 56 (1 sets)\n";
    assert_eq!(volume_sets(one), Ok(1));
    assert!(volume_sets("").is_err());
    assert!(volume_sets(&one.repeat(9)).is_err());
}

fn today_sound_run(root: &Path, thread: bool, hs: bool) -> Result<Result<String, String>, String> {
    let name = match (hs, thread) {
        (false, true) => "today sound",
        (false, false) => "today sound (no thread)",
        (true, true) => "today headset sound",
        (true, false) => "today headset sound (no thread)",
    };
    let loader = raw_image(root, "rp-loader")?;
    let test = ("RP_TODAY_SOUND_TEST", if hs { "2" } else { "1" });
    let image = if thread {
        variant_image(root, "rp-today", test)?
    } else {
        variant_image_with(root, "rp-today", test, Some(("RP_TODAY_SOUND_THREAD", "0")))?
    };
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let release = crate::arm_release(root);
    let sd = super::today::today_card(root, &release)?.ok_or(format!("{name}: no card image"))?;
    super::loader::card_put(&sd, "Music/Sound test/chirp.flac", &chirp_flac(20), name)?;
    // M4's load during play: Music's program file on the card, in its
    // parts as the image reads them (the device's card has every program)
    let pe = release.join("rp-app-music.pe");
    let music = std::fs::read(&pe).map_err(|e| format!("{name}: {}: {e}", pe.display()))?;
    for (part, data) in super::apps::card_parts("APMUS", &music) {
        super::loader::card_put(&sd, &part, &data, name)?;
    }
    // the decoders' program (os-slim F5): the song plays through it
    let pe = release.join("rp-decode.pe");
    let decoders = std::fs::read(&pe).map_err(|e| format!("{name}: {}: {e}", pe.display()))?;
    for (part, data) in super::apps::card_parts(crate::usb::DECODERS, &decoders) {
        super::loader::card_put(&sd, &part, &data, name)?;
    }
    if hs {
        super::loader::card_put(
            &sd,
            "RetroPane/bt/TIInit_3_3_48.bts",
            &super::loader::ti_script(),
            name,
        )?;
        // (no quirks: the headset has absolute volume, as the A50; R812)
    }
    let tag = format!(
        "today-{}sound{}",
        if hs { "hs-" } else { "" },
        if thread { "" } else { "-nothread" }
    );
    let wav = scratch(root, &format!("{tag}.wav"))?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let radio = scratch(root, &format!("{tag}-radio.log"))?;
    let _ = std::fs::remove_file(&radio);
    let port = monitor_port();
    let mut args: Vec<String> = usb_args(2).into();
    args.extend([
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
        // guest time from instructions, as the Today checks (a busy host
        // pushed the guest past the loader's run limit); and asleep, time
        // jumps to the next timer instead of following the host's clock
        // (R793: with sleep on, a busy PC woke the guest late from each
        // of the loop's sleeps and the headset's lead measured 40, 151 and
        // 177 ms on the same image)
        "-icount".into(),
        "shift=0,sleep=off".into(),
    ]);
    if hs {
        // the radio off at the hand-over, as btsound's
        args.extend(super::wm_cpld_table_args_radios(false, false));
        args.extend(
            [
                "-chardev",
                "x51v-brf6150,id=bthsvol",
                "-serial",
                "chardev:bthsvol",
            ]
            .map(String::from),
        );
        // the radio's own log: how often its volume was set
        let path = match emulator(root)? {
            Emulator::Wsl => to_wsl_path(&radio),
            Emulator::Native(_) => radio.display().to_string(),
        };
        args.extend(["-d".into(), "unimp".into(), "-D".into(), path]);
    }
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let log = std::cell::RefCell::new(String::new());
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        // the headphones out: the model records the speaker's voice
        mon.query("qom-set /machine/peripheral/jack pressed false")?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        // 2.2 MB over the emulated USB
        usb_read_line(&mut s, "RPL OK sha256 ", 240)?;
        *log.borrow_mut() = usb_read_until(&mut s, "RPL END", 240)?;
        guest_hold(&mut mon, 500, "today-sound")?;
        Ok(())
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
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(900),
        },
    )?;
    let log = log.into_inner();
    let keep = scratch(root, &format!("{tag}.log"))?;
    let _ = std::fs::write(&keep, &log);
    if hs {
        volume_sets(&std::fs::read_to_string(&radio).unwrap_or_default())
            .map_err(|e| format!("{name}: {e} ({})", radio.display()))?;
    }
    for want in [
        "sound test: song 0 started at",
        "sound test: the loop held 2000 ms",
        "sound test: done at",
    ] {
        if !log.contains(want) {
            return Err(format!(
                "{name}: no {want:?} in the run log ({})",
                keep.display()
            ));
        }
    }
    // M4 (R765): an app's whole file read off the card during play
    let load = log
        .lines()
        .find(|l| l.starts_with("sound test: the program's file during play"))
        .unwrap_or("(none)");
    eprintln!("    {name}: {load}");
    // (the whole file's bytes in; its end is seen a step later, at the
    // empty next part)
    let read: usize = load
        .split("during play: ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    // (with the shell's threads only: without them nothing reads in the
    // loop's sleeps by design, a program's file read whole at its open)
    if thread && !load.contains("Some(Read(") && read < music.len() {
        return Err(format!(
            "{name}: the program's file wasn't read whole during play: {load} ({})",
            keep.display()
        ));
    }
    if log
        .lines()
        .any(|l| l.contains("sound test: song 0 started at") && !l.ends_with("Ok(())"))
    {
        return Err(format!(
            "{name}: the song didn't start ({})",
            keep.display()
        ));
    }
    let line = log
        .lines()
        .find(|l| l.contains("stopped by the sound test"))
        .ok_or(format!("{name}: no song line ({})", keep.display()))?
        .to_string();
    let count = |key: &str| -> u64 {
        line.split(key)
            .next()
            .and_then(|h| h.rsplit([' ', ',']).find(|w| !w.is_empty()))
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };
    let rescued = count(" parts refilled by the sound thread");
    let lapped = count(" looks after its ring had lapped");
    let thread_line = log
        .lines()
        .find(|l| l.starts_with("sound: its thread") || l.starts_with("sound: no thread"));
    eprintln!("    {name}: {}", thread_line.unwrap_or("(no thread line)"));
    eprintln!("    {name}: {line}");
    for l in log.lines().filter(|l| {
        l.starts_with("sound test: done")
            || l.starts_with("sound test: interrupts")
            || l.starts_with("sound test: headset")
            || l.starts_with("sound test: storage")
            || l.contains("ring lapped")
    }) {
        eprintln!("    {name}: {l}");
    }
    if hs {
        // the stream's own measure: how far behind real time its blocks
        // went (the headset plays what it holds, its lead, then skips)
        let behind = count(" ms behind at most");
        let sent = count(" headset blocks sent by it");
        let streamed = log.contains("sound test: headset step 4");
        if streamed {
            let cuts = log
                .lines()
                .find_map(|l| l.split_once("'s cuts at the headset: "))
                .ok_or(format!("{name}: no line of its cuts ({})", keep.display()))?
                .1;
            eprintln!("    {name}: cuts: {cuts}");
            hs_cuts(cuts, thread).map_err(|e| format!("{name}: {e} ({})", keep.display()))?;
        }
        return Ok(if !streamed {
            Err(format!("no headset stream ({})", keep.display()))
        } else if behind < 150 && thread && sent == 0 {
            Err(format!(
                "{behind} ms behind at most but the thread sent nothing"
            ))
        } else if behind < 150 {
            Ok(format!(
                "{behind} ms behind at most, {sent} blocks sent by the thread"
            ))
        } else {
            Err(format!(
                "{behind} ms behind at most ({sent} blocks sent by the thread)"
            ))
        });
    }
    // R779 M2: with the threads, the song's reads done by storage's worker
    // in the loop's sleeps
    let idle = count(" of the card reads in the loop's sleeps");
    if thread && idle == 0 {
        return Ok(Err(format!(
            "storage's worker read none of the song ({})",
            keep.display()
        )));
    }
    let (x, rate) = wav_left(&wav, name)?;
    let parts = sounds(&x, rate);
    let heard = match parts[..] {
        [song, alone, over] => {
            let chime = chime_heard(alone, over, rate, &log)
                .map_err(|e| format!("{name}: {e} ({})", keep.display()))?;
            eprintln!("    {name}: {chime}");
            today_sound_recording(song, rate)
        }
        _ => {
            let ms: Vec<_> = parts
                .iter()
                .map(|p| p.len() as u64 * 1000 / u64::from(rate))
                .collect();
            return Err(format!(
                "{name}: {} sounds recorded ({ms:?} ms), not the song, the chime and the song under it ({})",
                parts.len(),
                keep.display()
            ));
        }
    };
    Ok(match heard {
        Ok(found) if thread && rescued == 0 => {
            Err(format!("clean ({found}) but the thread refilled nothing"))
        }
        // the card log's lap count held to the recording, both ways
        Ok(found) if thread && lapped > 0 => {
            Err(format!("clean ({found}) but the log counts {lapped} laps"))
        }
        Err(e) if !thread && lapped == 0 => Err(format!("{e}, but the log counted no lap")),
        Ok(found) => Ok(format!(
            "{found}, {rescued} parts refilled by the thread, {idle} song reads in the loop's sleeps"
        )),
        Err(e) => Err(e),
    })
}

/// The song's own count of its cuts at the headset (`rp_audio::cuts`), held
/// to what the run did (R850): with the sound thread none; without it the
/// loop's 2 s hold, counted once, as sent by nobody and never as the
/// radio's fault (which lowered the quality for nothing, today-0248).
fn hs_cuts(line: &str, thread: bool) -> Result<(), String> {
    let after = |key: &str| -> Option<u32> {
        let rest = line.split_once(key)?.1;
        rest.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    };
    let (Some(air), Some(sound), Some(away)) = (
        after("the air "),
        after("no sound ready "),
        after("nobody sent "),
    ) else {
        return Err(format!("its cuts can't be read: {line}"));
    };
    match (thread, air, sound, away) {
        (true, 0, 0, 0) | (false, 0, 0, 1) => Ok(()),
        (true, ..) => Err(format!("cuts with the sound thread: {line}")),
        (false, ..) => Err(format!(
            "the loop's hold wasn't counted as one cut that nobody sent for: {line}"
        )),
    }
}

#[test]
fn hs_cuts_reads_the_songs_own_line() {
    use rp_player::pace::Cuts;
    let of = |n, longest_ms| {
        Cuts {
            n,
            longest_ms,
            start_ms: 12,
        }
        .to_string()
    };
    assert_eq!(hs_cuts(&of([0; 3], [0; 3]), true), Ok(()));
    assert_eq!(hs_cuts(&of([0, 0, 1], [0, 0, 1_800]), false), Ok(()));
    // a cut with the thread, the hold missed, and the radio blamed for it
    assert!(hs_cuts(&of([0, 0, 1], [0, 0, 60]), true).is_err());
    assert!(hs_cuts(&of([0; 3], [0; 3]), false).is_err());
    assert!(hs_cuts(&of([1, 0, 0], [1_800, 0, 0]), false).is_err());
    assert!(hs_cuts("nothing", true).is_err());
}

/// The test's recording in its three sounds: the song, the chime alone, the
/// song with the chime over it. The emulator records nothing while nothing
/// plays, so they stand end to end: the chime begins where its first note
/// (2,093 Hz) does, and ends where the song's low start comes back.
fn sounds(x: &[i16], rate: u32) -> Vec<&[i16]> {
    let w = rate as usize / 50;
    let all: Vec<&[i16]> = x.chunks_exact(w).collect();
    let bell = all.iter().position(|c| holds(c, rate, 2_093.0) > 400.0);
    let song = bell.and_then(|a| {
        (a + 25..all.len()).find(|&k| rms(all[k]) > 1.0 && fine_pitch(all[k], rate) < 600.0)
    });
    match (bell, song) {
        (Some(a), Some(b)) => vec![&x[..a * w], &x[a * w..b * w], &x[b * w..]],
        _ => vec![x],
    }
}

/// How strongly `x` holds `hz` (Goertzel, per sample).
fn holds(x: &[i16], rate: u32, hz: f64) -> f64 {
    let c = 2.0 * (std::f64::consts::TAU * hz / f64::from(rate)).cos();
    let (mut a, mut b) = (0.0, 0.0);
    for &v in x {
        (a, b) = (f64::from(v) + c * a - b, a);
    }
    (a * a + b * b - c * a * b).max(0.0).sqrt() / x.len() as f64
}

/// R819: the chime (Morning bells, 1,080 ms, its first note 2,093 Hz) heard
/// whole on the quiet speaker, and over the song, which plays on.
fn chime_heard(alone: &[i16], over: &[i16], rate: u32, log: &str) -> Result<String, String> {
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("sound: tone 1 "))
        .collect();
    let played = |l: &&str| l.contains(" played from ");
    if lines.len() != 2
        || !lines.iter().all(played)
        || lines[0].contains("over the song")
        || !lines[1].contains("over the song")
    {
        return Err(format!("the chime's lines: {lines:?}"));
    }
    let ms = alone.len() as u64 * 1000 / u64::from(rate);
    if !(900..=1_200).contains(&ms) {
        return Err(format!("the chime alone lasted {ms} ms of 1,080"));
    }
    let w = rate as usize / 50;
    let first = fine_pitch(&alone[2 * w..4 * w], rate);
    if (first - 2_093.0).abs() > 25.0 {
        return Err(format!("the chime began at {first:.0} Hz, not 2,093"));
    }
    let level: Vec<f64> = over
        .chunks_exact(w)
        .map(|c| holds(c, rate, 2_093.0))
        .collect();
    let before = level[..50].iter().copied().fold(0.0, f64::max);
    let bell = level.iter().copied().fold(0.0, f64::max);
    let loud: Vec<f64> = over.chunks_exact(w).map(rms).collect();
    let mean = loud.iter().sum::<f64>() / loud.len() as f64;
    let gaps = loud.iter().filter(|&&r| r < mean * 0.1).count();
    if bell < before * 5.0 {
        return Err(format!(
            "no chime over the song ({bell:.0} against {before:.0} before it)"
        ));
    }
    if gaps > 2 {
        return Err(format!(
            "the song broke under the chime ({gaps} quiet windows)"
        ));
    }
    Ok(format!(
        "the chime whole alone ({ms} ms) and over the song ({})",
        lines[1]
    ))
}

/// The chirp's recording: from its first sound to its last, 20 ms windows
/// whose pitch must never fall more than 20 Hz below the highest yet (two
/// windows in a row), with no quiet stretch over 40 ms.
fn today_sound_recording(x: &[i16], rate: u32) -> Result<String, String> {
    let w = rate as usize / 50;
    let levels: Vec<f64> = x.chunks_exact(w).map(rms).collect();
    let mut loud: Vec<f64> = levels.iter().copied().filter(|&r| r > 1.0).collect();
    if loud.len() < 50 {
        return Err("no sound recorded".into());
    }
    loud.sort_by(f64::total_cmp);
    let quiet_below = loud[loud.len() / 2] * 0.1;
    let first = levels.iter().position(|&r| r > quiet_below).unwrap_or(0);
    let last = levels.iter().rposition(|&r| r > quiet_below).unwrap_or(0);
    let (mut high, mut below, mut quiet, mut worst_quiet, mut falls) =
        (0.0f64, 0, 0usize, 0usize, 0);
    let mut prev: Option<f64> = None;
    for (k, c) in x.chunks_exact(w).enumerate().take(last + 1).skip(first) {
        if levels[k] < quiet_below {
            quiet += 1;
            worst_quiet = worst_quiet.max(quiet);
            prev = None;
            continue;
        }
        quiet = 0;
        let hz = fine_pitch(c, rate);
        below = if hz + 20.0 < high { below + 1 } else { 0 };
        if below == 2 {
            falls += 1;
        }
        // the highest only from two windows that agree (a window across a
        // join reads as any pitch)
        if let Some(p) = prev
            && (p - hz).abs() < 10.0
        {
            high = high.max(hz);
        }
        prev = Some(hz);
    }
    let secs = (last - first) as f64 / 50.0;
    let summary = format!(
        "{secs:.1} s recorded, rising to {high:.0} Hz, longest quiet {} ms",
        worst_quiet * 20
    );
    if falls > 0 {
        return Err(format!(
            "{summary}: the pitch fell back {falls} times (sound replayed from the ring)"
        ));
    }
    if worst_quiet * 20 > 40 {
        return Err(format!("{summary}: a quiet stretch (the speaker ran dry)"));
    }
    Ok(summary)
}

#[cfg(test)]
mod chirp_tests {
    /// The sound check's FLAC reads back through the player's own decoder
    /// sample for sample (both channels the chirp), every frame's CRCs good.
    #[test]
    fn the_chirp_flac_decodes_to_the_chirp() {
        let file = super::chirp_flac(2);
        let want = super::chirp_samples(2 * 44_100 / 4096 * 4096);
        let (info, last) = rp_flac::info(&file).expect("STREAMINFO");
        assert!(last);
        assert_eq!((info.rate, info.channels, info.bits), (44_100, 2, 16));
        let mut d = Box::new(rp_flac::Decoder::new());
        d.start(info);
        let mut block: Box<rp_flac::Block> = vec![[0i32; rp_flac::MAX_BLOCK]; rp_flac::MAX_CH]
            .into_boxed_slice()
            .try_into()
            .unwrap();
        let (mut at, mut got) = (rp_flac::HEAD, Vec::new());
        while at < file.len() {
            match d.frame(&mut block, &file[at..]) {
                rp_flac::Frame::Ok { len, samples } => {
                    let (l, r) = (d.samples(&block, 0), d.samples(&block, 1));
                    assert_eq!(&l[..samples], &r[..samples], "channels differ");
                    got.extend(l[..samples].iter().map(|&v| v as i16));
                    at += len;
                }
                other => panic!("frame at {at}: {other:?}"),
            }
        }
        assert_eq!(got, want);
        // compressed: well under the WAV's 4 bytes a frame
        assert!(file.len() < want.len() * 4 / 2, "{} bytes", file.len());
    }
}
