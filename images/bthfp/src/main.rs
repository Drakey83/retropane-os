//! Bluetooth's call audio step (ADR-0033 P-S5, docs/hw/bluetooth.md): the
//! BRF6150 set up as `rp-btstart` proved (`rp-bt-x51v`), a headset found
//! by its Class of Device and paired with its fixed PIN (the link
//! authenticated and encrypted before any channel), its hands-free service
//! (or, failing that, its headset service) found over SDP, RFCOMM opened
//! and the service level connection made with rp-bt's audio gateway, then
//! a voice link carried over HCI: a 1 kHz tone played to its speaker for
//! 30 seconds at 5% (the owner's test volume) while its microphone's level
//! is measured, and every radio event in the call counted and timed.
//!
//! Rule 0 (`rp_bt::sco`, `rp_bt::hfp`):
//! - Dell's call path is analog (the radio's PCM port, a voice codec, the
//!   WM8750) and never reaches software; ours carries the voice as HCI
//!   packets, 64 kbit/s on a 921,600 baud link, so the audio service can
//!   clean, level and mix it like any stream.
//! - Windows Mobile 5's stack asks for plain SCO; ours asks for eSCO's
//!   retransmitting packets first and falls back to SCO only if refused.
//! - A user on Dell's ROM reported a quiet click every 20-30 seconds in a
//!   headset; the 30-second call logs each radio event's time beside the
//!   microphone's level, so a periodic event on that period shows.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-BTHFP-OK";

/// The test tone's level: 5% of full scale (the owner's rule).
pub const LEVEL: i16 = (32_767 * 5 / 100) as i16;

/// The test tone's pitch.
pub const TONE_HZ: u32 = 1_000;

/// Samples a voice packet carries (48 bytes: within the BRF6150's SCO
/// buffer and HV3's 30-byte air slots joined, 3 ms of voice).
pub const PACKET_SAMPLES: usize = 24;

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt::allow::psm;
    use rp_bt::conn::{self, Note};
    use rp_bt::hfp::{self, Ag};
    use rp_bt::rfcomm::{Got, Mux};
    use rp_bt::sco::{self, Level, Link, Tone};
    use rp_bt::{l2cap, sdp};
    use rp_bt_x51v::host::{FRAME, Host, Polled};
    use rp_bt_x51v::{Uart, bring_up, us_since};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::{LEVEL, MARKER, PACKET_SAMPLES, TONE_HZ};

    rp_image::entry!(main);

    /// Steps shown on the screen.
    const STEPS: u32 = 12;
    /// How many inquiries look for a headset (5.12 s each).
    /// Looks (about 10 s each): up to 2 minutes for the device to be put
    /// in pairing mode.
    const LOOKS: u32 = 12;
    /// The test's own device, picked by its name (the owner's, R670):
    /// nothing else is paired.
    const NAMED: &[&str] = &["A50"];
    /// How long pairing may take.
    const PAIR_MS: u64 = 60_000;
    /// How long each stage before the call may take.
    const STAGE_MS: u64 = 30_000;
    /// How long the call lasts.
    const TALK_MS: u64 = 15_000;
    /// A headset's fixed PIN.
    const HEADSET_PIN: &[u8; 4] = b"0000";
    /// Events timed in the call (the click's period shows in their times).
    const TIMED: usize = 24;

    /// Where the call is.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Stage {
        /// The headset's SDP records being read.
        Describing,
        /// RFCOMM and its channel opening.
        Opening,
        /// The service level connection being made (hands-free only).
        Connecting,
        /// The voice link asked for.
        Voice,
        /// The call.
        Talking,
        /// Over: the link gone, or a refusal.
        Over,
    }

    /// The image's state, in a `static`.
    struct State {
        host: Host,
        frame: [u8; FRAME],
        stage: Stage,
        /// SDP: its channel, the lists as they come, its transaction, the
        /// service asked for.
        sdp: Option<u16>,
        lists: [u8; FRAME],
        have: usize,
        tid: u16,
        asking: u16,
        /// RFCOMM: its L2CAP channel, the headset's server channel,
        /// whether it is the headset profile (no service level
        /// connection), the session.
        rf: Option<u16>,
        channel: u8,
        hsp: bool,
        mux: Mux<'static>,
        ag: Ag,
        battery: Option<u8>,
        /// The voice link, or why it was refused.
        voice: Option<Link>,
        refused: Option<u8>,
        /// The microphone's level, the packets each way, the events in the
        /// call by code, and the first ones' times.
        mic: Level,
        heard: u32,
        sent: u32,
        events: [u16; 64],
        timed: [(u32, u8); TIMED],
        n_timed: usize,
        t_call: u32,
    }

    impl State {
        const fn new() -> Self {
            Self {
                host: Host::new(),
                frame: [0; FRAME],
                stage: Stage::Describing,
                sdp: None,
                lists: [0; FRAME],
                have: 0,
                tid: 0,
                asking: sdp::uuid::HANDSFREE,
                rf: None,
                channel: 0,
                hsp: false,
                mux: Mux::new(true, &[]),
                ag: Ag::new(),
                battery: None,
                voice: None,
                refused: None,
                mic: Level::ZERO,
                heard: 0,
                sent: 0,
                events: [0; 64],
                timed: [(0, 0); TIMED],
                n_timed: 0,
                t_call: 0,
            }
        }
    }

    static STATE: rt::Global<State> = rt::Global::new(State::new());

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let mut out = Tee(&mut con);
        let _ = writeln!(out, "RetroPane Bluetooth calls");
        let Some(mut port) = bring_up(&mut out, STEPS) else {
            finish()
        };
        voice_to_host(&mut out, &mut port);
        STATE.with(|s| run(&mut out, &mut port, s));
        port.leave_as_found(&mut out);
        finish()
    }

    /// The call's voice to the host over HCI, not the radio's PCM pins
    /// (the X51v, bthfp-0001, 2026-12-10: TI's script points it at the
    /// pins, which feed Dell's TLV320AIC1110 voice codec, and no voice
    /// came over HCI). TI's `HCI_VS_Write_SCO_Configuration` (0xFE10:
    /// connection type 1 HCI, the TX buffer 120 bytes, its latency 720,
    /// bad-CRC packets passed on), documented for TI's later CC256x, not
    /// the BRF6150: a radio that doesn't know it refuses it and changes
    /// nothing; its answer is logged either way. Sent before any link, so
    /// no other packet is on the line.
    fn voice_to_host(out: &mut dyn Write, port: &mut Uart) {
        let mut buf = [0u8; 260];
        let r = rp_bt_x51v::ask_with(port, 0xFE10, &[0x01, 0x78, 0xD0, 0x02, 0x01], &mut buf);
        let _ = writeln!(
            out,
            "  the voice path to the host (TI's 0xFE10): {}",
            match r {
                Ok(_) => "taken",
                Err(_) => "refused",
            }
        );
        if let Err(e) = r {
            let _ = writeln!(out, "    {e:?}");
        }
    }

    /// Waits while the stage is `stage`, serving the radio, up to `ms`.
    fn wait_out(out: &mut dyn Write, port: &mut Uart, s: &mut State, stage: Stage, ms: u64) {
        let t0 = rt::ticks();
        while s.stage == stage && us_since(t0) / 1000 < ms {
            serve(out, port, s, 50);
        }
    }

    /// Steps 6 to 12.
    #[inline(never)]
    fn run(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        // 6. The radio's address and buffers.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's address and buffers");
        if !s.host.start(out, port) {
            return;
        }

        // 7. A headset in range.
        let _ = writeln!(out, "step 7 of {STEPS}: a headset in range");
        let _ = writeln!(out, "  put the headset in Bluetooth pairing mode now");
        let pick = |class: u32| {
            rp_bt::bonds::Kind::of_class(class)
                .filter(|k| *k == rp_bt::bonds::Kind::Audio)
                .map(|_| ())
        };
        let label = |(): ()| "headset";
        let Some(found) = Host::find(out, port, LOOKS, &pick, &label, NAMED) else {
            return;
        };

        // 8. Pairing.
        let _ = writeln!(
            out,
            "step 8 of {STEPS}: pairing (a headset's fixed PIN {}; the link is still encrypted)",
            core::str::from_utf8(HEADSET_PIN).unwrap_or("?")
        );
        // the device's known quirks (Android's interop list, on the card);
        // one that mustn't be guessed at gets 0000 alone
        let q = rp_bt_x51v::host::quirks(out, port, &found, None);
        if q & rp_bt_x51v::quirk::NO_HF_INDICATORS != 0 {
            s.ag.without_indicators();
        }
        let pins: &[&[u8]] = if q & rp_bt_x51v::quirk::NO_AUTO_PAIRING != 0 {
            &rp_bt_x51v::FIXED_PINS[..1]
        } else {
            &rp_bt_x51v::FIXED_PINS
        };
        if !s.host.pair(out, port, &found, pins, PAIR_MS, &mut s.frame) {
            return;
        }

        // 9. Its hands-free (or headset) service.
        let _ = writeln!(out, "step 9 of {STEPS}: its hands-free service");
        s.stage = Stage::Describing;
        match s.host.open_first(port, psm::SDP) {
            Ok(c) => s.sdp = Some(c),
            Err(e) => {
                let _ = writeln!(out, "  SDP's channel: {e:?}");
                return;
            }
        }
        wait_out(out, port, s, Stage::Describing, STAGE_MS);
        if s.stage != Stage::Opening {
            let _ = writeln!(out, "  no hands-free or headset service found");
            s.host.disconnect(out, port);
            return;
        }

        // 10. RFCOMM and the service level connection.
        let _ = writeln!(
            out,
            "step 10 of {STEPS}: RFCOMM channel {} and the {} connection",
            s.channel,
            if s.hsp {
                "headset profile's"
            } else {
                "service level"
            }
        );
        match s.host.open_first(port, psm::RFCOMM) {
            Ok(c) => s.rf = Some(c),
            Err(e) => {
                let _ = writeln!(out, "  RFCOMM's channel: {e:?}");
                s.host.disconnect(out, port);
                return;
            }
        }
        wait_out(out, port, s, Stage::Opening, STAGE_MS);
        wait_out(out, port, s, Stage::Connecting, STAGE_MS);
        if s.stage != Stage::Voice {
            let _ = writeln!(out, "  the connection wasn't made ({:?})", s.stage);
            s.host.disconnect(out, port);
            return;
        }
        if let Some(f) = s.ag.hf_features() {
            let _ = writeln!(out, "  connected; the headset's features {f:#06x}");
        }

        // 11-12. Two calls back to back, 15 s each: eSCO, then plain SCO.
        // The A50 sent no voice to the host over eSCO (bthfp-0004,
        // 2026-12-10); some TI radios route only SCO to HCI, so each link
        // type is measured on its own and the owner hears both.
        let Some(acl) = s.host.handle() else { return };
        for (n, esco) in [(1u32, true), (2, false)] {
            let _ = writeln!(
                out,
                "step 11 of {STEPS}: voice link {n} of 2: {} (16-bit PCM, CVSD on air)",
                if esco { "eSCO" } else { "plain SCO" }
            );
            s.voice = None;
            s.refused = None;
            s.stage = Stage::Voice;
            if esco {
                s.host.command(port, sco::op::SETUP, &sco::setup(acl));
            } else {
                s.host.command(port, sco::op::ADD_SCO, &sco::add_sco(acl));
            }
            wait_out(out, port, s, Stage::Voice, STAGE_MS / 3);
            let Some(link) = s.voice else {
                let _ = writeln!(out, "  refused ({:#04x})", s.refused.unwrap_or(0));
                continue;
            };
            let _ = writeln!(
                out,
                "  {} link, handle {:#05x}, air coding {}",
                if link.esco { "an eSCO" } else { "an SCO" },
                link.handle,
                match link.air {
                    2 => "CVSD",
                    0 => "u-law",
                    1 => "A-law",
                    3 => "transparent",
                    _ => "unknown",
                }
            );
            let _ = writeln!(
                out,
                "step 12 of {STEPS}: call {n} of 2: 15 seconds of a 1 kHz tone at 5% volume; talk"
            );
            s.sent = 0;
            s.heard = 0;
            s.mic = Level::ZERO;
            talk(out, port, s, link);
            report(out, s);
            let h = link.handle.to_le_bytes();
            s.host
                .command(port, conn::op::DISCONNECT, &[h[0], h[1], 0x13]);
            let t = rt::ticks();
            while us_since(t) < 1_500_000 {
                serve(out, port, s, 20);
            }
            if s.stage == Stage::Over {
                break;
            }
        }
        s.host.disconnect(out, port);
    }

    /// The call: the tone sent at the voice's own rate (8,000 samples a
    /// second) in 24-sample packets, the microphone's packets measured,
    /// the radio served between.
    #[inline(never)]
    fn talk(out: &mut dyn Write, port: &mut Uart, s: &mut State, link: Link) {
        let mut tone = Tone::new(TONE_HZ, LEVEL);
        let mut pcm = [0i16; PACKET_SAMPLES];
        let mut pkt = [0u8; 3 + 2 * PACKET_SAMPLES];
        let mut made = 0u64;
        s.stage = Stage::Talking;
        s.events = [0; 64];
        s.n_timed = 0;
        s.t_call = rt::ticks();
        let t0 = s.t_call;
        while us_since(t0) / 1000 < TALK_MS && s.stage == Stage::Talking {
            let due = us_since(t0) * u64::from(sco::RATE) / 1_000_000;
            while made + PACKET_SAMPLES as u64 <= due {
                for p in &mut pcm {
                    *p = tone.sample();
                }
                let (n, _) = sco::packet(link.handle, &pcm, &mut pkt);
                s.host.send_voice(port, &pkt[..n]);
                s.sent += 1;
                made += PACKET_SAMPLES as u64;
            }
            serve(out, port, s, 1);
        }
    }

    /// What the call did.
    #[inline(never)]
    fn report(out: &mut dyn Write, s: &State) {
        let secs = (TALK_MS / 1000) as u32;
        let _ = writeln!(
            out,
            "  sent {} voice packets ({} samples a second), heard {} ({} samples a second)",
            s.sent,
            s.sent * PACKET_SAMPLES as u32 / secs,
            s.heard,
            s.mic.samples / secs
        );
        let _ = writeln!(
            out,
            "  the microphone: RMS {}, peak {} (of 32,767)",
            s.mic.rms(),
            s.mic.peak
        );
        if s.heard == 0 {
            // the link was made but no voice came over HCI: the radio keeps
            // it on its PCM port (TI's script's 0xFE08 sets the voice path,
            // its fields undocumented): the run's answer to P-S0's question
            let _ = writeln!(
                out,
                "  no voice over HCI: the radio routes the call to its PCM port (TI's 0xFE08), not to the host"
            );
        }
        if let Some(b) = s.battery {
            let _ = writeln!(out, "  the headset's battery: {b}%");
        }
        let _ = write!(out, "  radio events in the call:");
        for (code, n) in s.events.iter().enumerate() {
            if *n > 0 {
                let _ = write!(out, " {code:#04x} x{n}");
            }
        }
        let _ = writeln!(out);
        let _ = write!(out, "  besides completed packets, at (ms):");
        for (ms, code) in &s.timed[..s.n_timed] {
            let _ = write!(out, " {ms}:{code:#04x}");
        }
        let _ = writeln!(out);
    }

    /// One packet from the radio served.
    fn serve(out: &mut dyn Write, port: &mut Uart, s: &mut State, ms: u32) {
        let Some(got) = s.host.poll(port, ms, &mut s.frame) else {
            return;
        };
        on_polled(out, port, s, &got);
    }

    fn on_polled(out: &mut dyn Write, port: &mut Uart, s: &mut State, got: &Polled) {
        if got.voice {
            if let Some((_, data)) = s.host.voice().and_then(sco::read) {
                s.mic.add(data);
                s.heard += 1;
            }
            return;
        }
        // the event copied out of the host (its 17-byte parameters at most
        // matter here)
        let mut ev = [0u8; 20];
        let mut code = None;
        if let Some(e) = s.host.last_event() {
            let p = e.get(3..).unwrap_or(&[]);
            let n = p.len().min(ev.len());
            ev[..n].copy_from_slice(&p[..n]);
            code = e.get(1).map(|c| (*c, n));
        }
        if let Some((c, n)) = code {
            on_event(s, c, &ev[..n]);
        }
        for note in got.notes.iter().flatten() {
            if let Note::Gone(handle, why) = *note {
                let _ = writeln!(
                    out,
                    "  the link went (handle {handle:#05x}, reason {why:#04x})"
                );
                // a voice link ending (ours, between the two calls) leaves
                // the ACL link up; only the ACL link's end is the end
                if s.host.handle() == Some(handle) || s.host.handle().is_none() {
                    s.stage = Stage::Over;
                }
            }
        }
        for note in got.channels.iter().flatten() {
            on_channel(out, port, s, *note);
        }
        let Some((cid, len)) = got.data else { return };
        if Some(cid) == s.sdp {
            sdp_piece(out, port, s, len);
        } else if Some(cid) == s.rf {
            on_rfcomm(out, port, s, len);
        }
    }

    /// An HCI event: the voice link's answers, and (in the call) every
    /// event counted and the uncommon ones timed.
    fn on_event(s: &mut State, code: u8, p: &[u8]) {
        if s.stage == Stage::Talking {
            if let Some(n) = s.events.get_mut(usize::from(code)) {
                *n = n.saturating_add(1);
            }
            // 0x13: Number Of Completed Packets, the routine one
            if code != 0x13 && s.n_timed < TIMED {
                s.timed[s.n_timed] = ((us_since(s.t_call) / 1000) as u32, code);
                s.n_timed += 1;
            }
            return;
        }
        if s.stage != Stage::Voice {
            return;
        }
        match code {
            sco::ev::SYNC_COMPLETE => match sco::complete(p) {
                Some(Ok(l)) => s.voice = Some(l),
                Some(Err(e)) => s.refused = Some(e),
                None => {}
            },
            // Connection Complete for Add SCO's link (link type 0)
            0x03 if p.len() >= 11 && p[9] == 0 => {
                if p[0] == 0 {
                    s.voice = Some(Link {
                        handle: u16::from_le_bytes([p[1], p[2]]) & 0x0FFF,
                        esco: false,
                        air: 2,
                    });
                } else {
                    s.refused = Some(p[0]);
                }
            }
            // Command Status refusing the set-up
            0x0F if p.len() >= 4 && p[0] != 0 => {
                let op = u16::from_le_bytes([p[2], p[3]]);
                if op == sco::op::SETUP || op == sco::op::ADD_SCO {
                    s.refused = Some(p[0]);
                }
            }
            _ => {}
        }
        // the wait in `run` ends: the call, or SCO's fallback, or none
        if s.voice.is_some() || s.refused.is_some() {
            s.stage = Stage::Connecting;
        }
    }

    fn on_channel(out: &mut dyn Write, port: &mut Uart, s: &mut State, note: l2cap::Note) {
        match note {
            l2cap::Note::Opened { cid, psm, mtu } => {
                let _ = writeln!(
                    out,
                    "  channel {psm:#06x} open (ours {cid:#06x}, its MTU {mtu})"
                );
                if Some(cid) == s.sdp {
                    s.have = 0;
                    ask_sdp(port, s, &[]);
                } else if Some(cid) == s.rf {
                    let State { host, mux, .. } = s;
                    mux.start(&mut |b| host.send_on(port, cid, b));
                }
            }
            l2cap::Note::Closed { cid } => {
                let _ = writeln!(out, "  channel {cid:#06x} closed");
                if Some(cid) == s.rf {
                    s.stage = Stage::Over;
                }
            }
            l2cap::Note::Refused { psm, result } => {
                let _ = writeln!(out, "  channel {psm:#06x} refused: {result:#06x}");
                s.stage = Stage::Over;
            }
        }
    }

    /// An RFCOMM frame: the session opened, the headset's channel asked
    /// for and opened, then its AT commands answered by the gateway.
    #[inline(never)]
    fn on_rfcomm(out: &mut dyn Write, port: &mut Uart, s: &mut State, len: usize) {
        let Some(rf) = s.rf else { return };
        let mut line = [0u8; 128];
        let mut n = 0;
        let got = {
            let State {
                host, mux, frame, ..
            } = s;
            match mux.input(&frame[..len], &mut |b| host.send_on(port, rf, b)) {
                Got::Data(ch, d) => {
                    n = d.len().min(line.len());
                    line[..n].copy_from_slice(&d[..n]);
                    Some(Got::Data(ch, &[]))
                }
                g => Some(g),
            }
        };
        match got {
            Some(Got::MuxOpen) => {
                let _ = writeln!(out, "  RFCOMM's session open");
                let State { host, mux, .. } = s;
                let ch = s.channel;
                if let Err(e) = mux.connect(ch, &mut |b| host.send_on(port, rf, b)) {
                    let _ = writeln!(out, "  channel {ch}: {e:?}");
                    s.stage = Stage::Over;
                }
            }
            Some(Got::Open(ch)) => {
                let _ = writeln!(out, "  RFCOMM channel {ch} open");
                // the headset profile has no service level connection:
                // its channel open is the connection
                s.stage = if s.hsp {
                    Stage::Voice
                } else {
                    Stage::Connecting
                };
            }
            Some(Got::Data(ch, _)) => {
                let mut notes = [hfp::Note::Nothing; 4];
                let mut k = 0;
                {
                    let State { host, mux, ag, .. } = s;
                    ag.input(
                        &line[..n],
                        &mut |b| {
                            let _ = mux.write(ch, b, &mut |f| host.send_on(port, rf, f));
                        },
                        &mut |note| {
                            if let Some(slot) = notes.get_mut(k) {
                                *slot = note;
                                k += 1;
                            }
                        },
                    );
                }
                for note in &notes[..k] {
                    match *note {
                        hfp::Note::Connected => {
                            let _ = writeln!(out, "  the service level connection is up");
                            if s.stage == Stage::Connecting {
                                s.stage = Stage::Voice;
                            }
                        }
                        hfp::Note::Battery(b) => s.battery = Some(b),
                        hfp::Note::Speaker(v) => {
                            let _ = writeln!(out, "  its speaker volume set to {v} of 15");
                        }
                        hfp::Note::Mic(v) => {
                            let _ = writeln!(out, "  its microphone gain set to {v} of 15");
                        }
                        hfp::Note::Button => {
                            let _ = writeln!(out, "  its button pressed");
                        }
                        hfp::Note::Nothing => {}
                    }
                }
            }
            Some(Got::Refused(ch) | Got::Closed(ch)) => {
                let _ = writeln!(out, "  RFCOMM channel {ch} refused or closed");
                s.stage = Stage::Over;
            }
            Some(Got::MuxClosed | Got::Broken) => {
                let _ = writeln!(out, "  RFCOMM's session ended");
                s.stage = Stage::Over;
            }
            _ => {}
        }
    }

    /// Asks the headset's SDP server for the service asked.
    #[inline(never)]
    fn ask_sdp(port: &mut Uart, s: &mut State, cont: &[u8]) {
        let Some(c) = s.sdp else { return };
        s.tid = s.tid.wrapping_add(1);
        let mut req = [0u8; 40];
        if let Ok(n) = sdp::request(s.tid, s.asking, 600, cont, &mut req) {
            s.host.send_on(port, c, &req[..n]);
        }
    }

    /// One SDP answer: kept, the next asked for, or the record read for
    /// its RFCOMM channel (hands-free first, the headset profile next).
    #[inline(never)]
    fn sdp_piece(out: &mut dyn Write, port: &mut Uart, s: &mut State, len: usize) {
        let mut cont = [0u8; 17];
        let cn = match sdp::response(&s.frame[..len], s.tid) {
            Ok((piece, c)) if piece.len() <= s.lists.len() - s.have && c.len() <= cont.len() => {
                s.lists[s.have..s.have + piece.len()].copy_from_slice(piece);
                s.have += piece.len();
                cont[..c.len()].copy_from_slice(c);
                c.len()
            }
            other => {
                let _ = writeln!(out, "  SDP: {:?}", other.map(|_| ()));
                s.stage = Stage::Over;
                return;
            }
        };
        if cn > 0 {
            ask_sdp(port, s, &cont[..cn]);
            return;
        }
        let found = sdp::records(&s.lists[..s.have]).find_map(sdp::rfcomm_channel);
        match found {
            Some(ch) => {
                let _ = writeln!(
                    out,
                    "  its {} service on RFCOMM channel {ch}",
                    if s.hsp { "headset" } else { "hands-free" }
                );
                s.channel = ch;
                if let Some(c) = s.sdp.take() {
                    s.host.close(port, c);
                }
                s.stage = Stage::Opening;
            }
            None if !s.hsp => {
                let _ = writeln!(out, "  no hands-free service: its headset service asked");
                s.hsp = true;
                s.asking = sdp::uuid::HEADSET;
                s.have = 0;
                ask_sdp(port, s, &[]);
            }
            None => {
                if let Some(c) = s.sdp.take() {
                    s.host.close(port, c);
                }
                s.stage = Stage::Over;
            }
        }
    }

    fn finish() -> ! {
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }

    /// Writes to the screen and the run log.
    struct Tee<'a, 'b>(&'a mut Console<'b>);

    impl Write for Tee<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let _ = self.0.write_str(s);
            devices::log_write(s.as_bytes());
            Ok(())
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::{LEVEL, PACKET_SAMPLES};

    #[test]
    fn the_tone_is_five_percent_and_a_packet_three_milliseconds() {
        assert_eq!(LEVEL, 1_638);
        assert_eq!(PACKET_SAMPLES * 1000 / 8_000, 3);
    }
}
