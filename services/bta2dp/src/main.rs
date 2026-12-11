//! Bluetooth's sound step (ADR-0033 P-S4, docs/hw/bluetooth.md): the
//! BRF6150 set up as `rp-btstart` proved (`rp-bt-x51v`), then a headset
//! found by its Class of Device, paired with its fixed PIN, its link
//! authenticated and encrypted before any channel opens, its A2DP sink
//! found in its SDP record, SBC agreed over AVDTP (a bitpool range, not one
//! value), the media channel opened and a quiet chime (5% of full scale,
//! the owner's test volume) streamed for 10 seconds; what the stream did
//! (packets, rate, the bitpool's range as the radio's queue steered it,
//! the encoder's share of the processor) is reported.
//!
//! Rule 0 (rp-bt's `avdtp` and `a2dp`, `rp-sbc`):
//! - Windows Mobile's and Widcomm's sources agree one bitpool for the whole
//!   stream, so a busy air breaks the sound up or the bitpool stays low all
//!   the time; ours agrees a range and steps the bitpool down while the
//!   radio's queue grows and back up once it clears, frame by frame.
//! - Their packets carry a fixed number of frames; ours fill each packet to
//!   the headset's channel size (fewer headers on a 1.2 radio's air).
//! - Their link is unencrypted unless the headset asks; ours is always
//!   authenticated and encrypted before a channel opens.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-BTA2DP-OK";

/// Whether a Class of Device is something to play to: major class 4
/// (audio/video) with a minor class of headset (1), hands-free (2),
/// loudspeaker (5), headphones (6), portable audio (7), car audio (8) or
/// hi-fi (10).
#[must_use]
pub const fn is_audio_sink(class: u32) -> bool {
    (class >> 8) & 0x1F == 4 && matches!((class >> 2) & 0x3F, 1 | 2 | 5 | 6 | 7 | 8 | 10)
}

/// A headset's PIN: it has no keys, so it answers legacy pairing with its
/// fixed one, "0000" on nearly every headset.
pub const HEADSET_PIN: &[u8; 4] = b"0000";

/// The test's level: 5% of full scale (the owner's rule, every device
/// test at 5%).
pub const LEVEL: i32 = 32_767 * 5 / 100;

/// A song's level on a headset: 30% (the owner 2026-12-10: "the level can
/// be higher then 5% as its on a headset"; the headset's own volume is the
/// control). The speaker keeps the 5% rule.
pub const SONG_LEVEL: i32 = 32_767 * 30 / 100;

/// One sample of a sine at `phase` (a whole turn is 2^32), in Q15: a
/// parabola per half turn (about 3% harmonics, plenty for a test chime and
/// no table).
#[must_use]
pub const fn sine(phase: u32) -> i32 {
    let x = (phase >> 17) as i64; // 0..32767 a turn
    let half = x & 0x3FFF;
    let y = (half * (16_384 - half)) >> 11;
    let y = if y > 32_767 { 32_767 } else { y };
    if x >= 16_384 { -(y as i32) } else { y as i32 }
}

/// The chime's notes (C5, E5, G5, C6) as phase steps a sample at 44.1 kHz.
pub const NOTES: [u32; 4] = [
    (523.25 * 4_294_967_296.0 / 44_100.0) as u32,
    (659.26 * 4_294_967_296.0 / 44_100.0) as u32,
    (783.99 * 4_294_967_296.0 / 44_100.0) as u32,
    (1046.5 * 4_294_967_296.0 / 44_100.0) as u32,
];

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt::a2dp::{BUSY_WINDOW_MS, HOST_STALL_MS, Stream};
    use rp_bt::allow::psm;
    use rp_bt::avdtp::{Note as Av, Sbc, Source};
    use rp_bt::avrcp::{Note as Rc, Remote};
    use rp_bt::conn::Note;
    use rp_bt::{l2cap, sdp};
    use rp_bt_x51v::host::{FRAME, Host, Polled};
    use rp_bt_x51v::{Uart, bring_up, us_since};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::{HEADSET_PIN, LEVEL, MARKER, NOTES, SONG_LEVEL, is_audio_sink, sine};

    rp_image::entry!(main);

    /// Steps shown on the screen.
    const STEPS: u32 = 11;
    /// How many inquiries look for a headset (5.12 s each).
    /// Looks (about 10 s each): up to 2 minutes for the device to be put
    /// in pairing mode.
    const LOOKS: u32 = 12;
    /// The test's own device, picked by its name (the owner's, R670):
    /// nothing else is paired.
    const NAMED: &[&str] = &["A50"];
    /// How long pairing may take.
    const PAIR_MS: u64 = 60_000;
    /// How long finding the sink and agreeing the stream may take.
    const AGREE_MS: u64 = 30_000;
    /// How long the chime plays.
    const PLAY_MS: u64 = 10_000;
    /// Each note's length.
    const NOTE_SAMPLES: u32 = 44_100 / 2;
    /// Samples (stereo pairs) made at a time.
    const CHUNK: usize = 128;
    /// A song to play instead of the chime (the owner's ask 2026-12-10:
    /// "listen to a song on this test to know for sure"): 44.1 kHz 16-bit
    /// stereo PCM, little-endian, no header, made on the PC from his own
    /// MP3 by ffmpeg and copied to the card; the test's own folder.
    const SONG: &str = "RetroPane/bt/song.pcm";
    /// The longest song played: 60 s (10.6 MB).
    const SONG_MS: u64 = 60_000;
    /// The chime's bitpool while the headset sets up (its AVRCP and SDP
    /// share the link: bta2dp-0027's chime waited 31% on the radio at 33):
    /// Android's level for a basic-rate (non-EDR) headset, 229 kbps
    /// (`A2DP_SBC_NON_EDR_MAX_RATE`); 33 is 225 kbps here, headers counted.
    /// bta2dp-0027 played the whole song at 33, clean ("sounds great!").
    const CHIME_BITPOOL: u8 = 33;
    /// The headset's own level once its link has settled: the A50's, 42
    /// (272 kbps), measured by bta2dp-0029: from 16 s after it connected
    /// it carried 42 to the end with sends waiting 0-8% and no lag (the
    /// link's best 310 kbps), while in its first 16 s even 38 (252 kbps)
    /// fell 304 ms behind (delivered 232-255, waits 55-62%: the cut-out
    /// the owner heard "at the beginning"). The OS learns each headset's
    /// level and keeps it with its bond (the roadmap's M2).
    const HEADSET_BITPOOL: u8 = 42;
    /// Pieces in a row the link must run clear at the safe level before
    /// the headset's level: sends waiting under [`CLEAR_WAIT_PCT`] of the
    /// piece and never [`CLEAR_LAG_MS`] behind. One step, once a
    /// connection (a phone's first burst; Android never steps at all and
    /// stays at 229 kbps).
    const SETTLE_PIECES: u32 = 2;
    const CLEAR_WAIT_PCT: u64 = 5;
    const CLEAR_LAG_MS: u64 = 50;
    /// Behind real time by this much at the headset's level, back to the
    /// safe level before the 300 ms skip (PipeWire's step down on a backed
    /// up socket, judged by the music's own lag, never by this side's
    /// pauses); back up after [`SETTLE_PIECES`] clear pieces again.
    const BACK_OFF_MS: u64 = 100;
    /// The link warmed before the music: silence sent at the headset's
    /// level, judged each [`WARM_WINDOW`] samples (2 s), until
    /// [`SETTLE_PIECES`] windows in a row ran clear; then the music starts
    /// at the headset's level from its first note. bta2dp-0027 to -0030:
    /// the A50's link carried 167-255 kbps for its first 8-16 s (sends
    /// waiting 55-72% on a radio buffer), then 270-310 at 0-8%; run 30's
    /// chime cut out even at 33 (1,558 ms skipped). Silence costs the
    /// link the same bytes (SBC's frames are one size at a bitpool), so it
    /// measures the link exactly, where a gap can't be heard. The OS warms
    /// a headset's link as it connects (the owner: "start out playing in
    /// high quality and stay there").
    const WARM_WINDOW: u32 = 2 * 44_100;
    /// The warm-up's limit (30 s): past it the music starts at the safe
    /// level and steps up once clear.
    const WARM_MAX: u32 = 30 * 44_100;
    /// Each labelled piece with a song: 4 s.
    const PIECE: u32 = 4 * 44_100;
    /// Samples sent ahead of real time (100 ms).
    const LEAD: u32 = 44_100 / 10;
    /// What each piece is, as the screen names it.
    /// Pieces with a song: the chime, the song in 4 s pieces (up to 60 s),
    /// the chime (the owner: "the sound is played for such a short amount
    /// of time i can barely judge it").
    const PIECES: usize = 1 + 15 + 1;

    /// Piece `n`'s name, as the screen shows it.
    fn piece_name(out: &mut dyn Write, n: usize, song_pieces: usize) {
        if n == 0 || n > song_pieces {
            let _ = writeln!(out, "  {}: the chime at 5%", n + 1);
        } else {
            let _ = writeln!(out, "  {}: the song, {}-{} s", n + 1, (n - 1) * 4, n * 4);
        }
    }

    /// Where the stream is.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Stage {
        /// The headset's SDP record being read.
        Describing,
        /// AVDTP agreeing the stream.
        Agreeing,
        /// Streaming.
        Streaming,
        /// Over: the link gone, or a refusal.
        Over,
    }

    /// The image's state, in a `static`.
    struct State {
        host: Host,
        frame: [u8; FRAME],
        source: Source,
        stream: Option<Stream>,
        stage: Stage,
        /// This host's CIDs for SDP, AVDTP's signalling and its media.
        sdp: Option<u16>,
        /// The headset's SDP channel to us (it looks this host up before
        /// it agrees a stream: the A50, bta2dp-0003) and its MTU.
        asked: Option<(u16, u16)>,
        sig: Option<u16>,
        media: Option<u16>,
        /// The sink's PSM (from its record), the media channel's MTU, the
        /// agreed settings.
        avdtp: u16,
        mtu: u16,
        sbc: Option<Sbc>,
        /// SDP's attribute lists as they come, and its transaction.
        lists: [u8; FRAME],
        have: usize,
        tid: u16,
        /// The stream's random identifier (RTP's SSRC).
        ssrc: u32,
        /// The song read from the card (its bytes: 16-bit little-endian
        /// stereo), if one is there.
        song: Option<&'static [u8]>,
        /// Every media packet sent, each after its 2-byte length, written to
        /// the card at the end (`RetroPane/bt/sent.bin`): the packets the
        /// A50 refused to play (bta2dp-0006, -0007) judged on the PC.
        dump: Option<&'static mut [u8]>,
        dumped: usize,
        /// The song as ffmpeg's SBC encoder made it (`RetroPane/bt/ff.sbc`,
        /// plain stereo): a reference encoder's frames sent in place of
        /// ours, and the next one's place.
        ff: Option<&'static [u8]>,
        ff_at: usize,
        /// The headset's AVRCP channel (AVCTP), when it opens one, and
        /// this side's AVRCP (target: "playing"; controller: its volume).
        avctp: Option<u16>,
        remote: Remote,
        /// The headset's known quirks (`rp_bt_x51v::quirk`).
        quirks: u32,
        /// One chunk of samples on its way to the encoder (here, not in
        /// the play loop's frame).
        pcm: [i16; 2 * CHUNK],
        /// The headset's address (the role switch names it).
        peer: [u8; 6],
        /// The link's commands waiting their turn (the radio takes one at a
        /// time), and the one it is answering.
        cmds: [(u16, [u8; 7], u8); 8],
        cmds_len: usize,
        waiting: Option<u16>,
    }

    impl State {
        const fn new() -> Self {
            Self {
                host: Host::new(),
                frame: [0; FRAME],
                source: Source::new(),
                stream: None,
                stage: Stage::Describing,
                sdp: None,
                asked: None,
                sig: None,
                media: None,
                avdtp: 0,
                mtu: 0,
                sbc: None,
                lists: [0; FRAME],
                have: 0,
                tid: 0,
                ssrc: 0,
                song: None,
                dump: None,
                dumped: 0,
                ff: None,
                ff_at: 0,
                avctp: None,
                remote: Remote::new(),
                quirks: 0,
                pcm: [0; 2 * CHUNK],
                peer: [0; 6],
                cmds: [(0, [0; 7], 0); 8],
                cmds_len: 0,
                waiting: None,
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
        let _ = writeln!(out, "RetroPane Bluetooth sound");
        let Some(mut port) = bring_up(&mut out, STEPS) else {
            finish()
        };
        STATE.with(|s| {
            (s.song, s.dump, s.ff) = song(&mut out, &mut port);
            run(&mut out, &mut port, s);
        });
        port.leave_as_found(&mut out);
        finish()
    }

    /// The song on the card, read whole into the RAM pool (48 MiB, unused
    /// by a test image): its samples, or `None` (the chime plays).
    #[inline(never)]
    fn song(
        out: &mut dyn Write,
        port: &mut Uart,
    ) -> (
        Option<&'static [u8]>,
        Option<&'static mut [u8]>,
        Option<&'static [u8]>,
    ) {
        use rp_bt::bonds::Keep;
        let Some(pool) = devices::take_ram_pool_bytes() else {
            return (None, None, None);
        };
        // the song's room, 4 MiB for the packets sent, 4 MiB for ffmpeg's
        let (pool, rest) = pool.split_at_mut(16 * 1024 * 1024);
        let (dump, rest) = rest.split_at_mut(4 * 1024 * 1024);
        let dump = Some(dump);
        let ffroom = rest.get_mut(..4 * 1024 * 1024);
        let room = (SONG_MS as usize * 44_100 / 1000 * 4).min(pool.len());
        let Some(mut card) = port.card() else {
            return (None, dump, None);
        };
        let ff = ffroom.and_then(|room| {
            let n = card.read("RetroPane/bt/ff.sbc", room)?;
            let room: &'static [u8] = room;
            room.get(..n)
        });
        let t0 = rt::ticks();
        let Some(len) = card.read(SONG, &mut pool[..room]) else {
            let _ = writeln!(
                out,
                "  no song on the card (or longer than 60 s): the chime"
            );
            return (None, dump, ff);
        };
        let ms = us_since(t0) / 1000;
        let _ = writeln!(
            out,
            "  the song read: {} s of music, {} KB in {ms} ms",
            len / 4 / 44_100,
            len / 1024
        );
        if let Some(f) = ff {
            let _ = writeln!(out, "  ffmpeg's frames read: {} KB", f.len() / 1024);
        }
        let pool: &'static [u8] = pool;
        (pool.get(..len & !3), dump, ff)
    }

    /// Steps 6 to 11.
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
        let pick = |class: u32| is_audio_sink(class).then_some(());
        let label = |(): ()| "headset";
        let Some(found) = Host::find(out, port, LOOKS, &pick, &label, NAMED) else {
            return;
        };
        // RTP's SSRC need only differ from other streams': the cycle
        // counter and the headset's address
        s.ssrc = rt::ticks()
            ^ u32::from_le_bytes([found.addr[0], found.addr[1], found.addr[2], found.addr[3]]);
        s.peer = found.addr;

        // 8. Pairing.
        let _ = writeln!(
            out,
            "step 8 of {STEPS}: pairing (a headset's fixed PIN {}; the link is still encrypted)",
            core::str::from_utf8(HEADSET_PIN).unwrap_or("?")
        );
        // the device's known quirks (Android's interop list, on the card);
        // one that mustn't be guessed at gets 0000 alone
        let q = rp_bt_x51v::host::quirks(out, port, &found, None);
        s.quirks = q;
        let pins: &[&[u8]] = if q & rp_bt_x51v::quirk::NO_AUTO_PAIRING != 0 {
            &rp_bt_x51v::FIXED_PINS[..1]
        } else {
            &rp_bt_x51v::FIXED_PINS
        };
        if !s.host.pair(out, port, &found, pins, PAIR_MS, &mut s.frame) {
            return;
        }

        // 9. Its sink, from SDP.
        let _ = writeln!(out, "step 9 of {STEPS}: its A2DP sink");
        s.stage = Stage::Describing;
        match s.host.open(port, psm::SDP) {
            Ok(c) => s.sdp = Some(c),
            Err(e) => {
                let _ = writeln!(out, "  SDP's channel: {e:?}");
                return;
            }
        }
        let t0 = rt::ticks();
        while s.stage == Stage::Describing && us_since(t0) / 1000 < AGREE_MS {
            serve(out, port, s, 50);
        }
        if s.stage != Stage::Agreeing {
            let _ = writeln!(out, "  no sink found");
            s.host.disconnect(out, port);
            return;
        }

        // 10. The stream agreed (AVDTP).
        let _ = writeln!(
            out,
            "step 10 of {STEPS}: the stream agreed (AVDTP on PSM {:#06x})",
            s.avdtp
        );
        match s.host.open(port, s.avdtp) {
            Ok(c) => s.sig = Some(c),
            Err(e) => {
                let _ = writeln!(out, "  AVDTP's channel: {e:?}");
                s.host.disconnect(out, port);
                return;
            }
        }
        let t1 = rt::ticks();
        while s.stage == Stage::Agreeing && us_since(t1) / 1000 < AGREE_MS {
            serve(out, port, s, 50);
        }
        if s.stage != Stage::Streaming {
            let _ = writeln!(out, "  the stream wasn't agreed");
            s.host.disconnect(out, port);
            return;
        }

        // 11. The chime, or the owner's song.
        match s.song {
            Some(song) => {
                let _ = writeln!(
                    out,
                    "step 11 of {STEPS}: the link warmed with silence, then the chime and {} s of the song at bitpool {HEADSET_BITPOOL}",
                    (song.len() / 4 / PIECE as usize).min(PIECES - 2) * 4
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "step 11 of {STEPS}: a chime for 10 seconds at 5% volume (C, E, G, high C)"
                );
            }
        }
        play(out, port, s);
        let State {
            host, source, sig, ..
        } = s;
        if let Some(c) = *sig {
            source.close(&mut |b| host.send_on(port, c, b));
            let t2 = rt::ticks();
            while us_since(t2) < 300_000 {
                serve(out, port, s, 20);
            }
        }
        s.host.disconnect(out, port);
    }

    /// The stream made for the agreed settings, sized to the radio's
    /// pieces, SCMS-T where agreed (its 4 KB built here, not in the play
    /// loop's frame).
    #[inline(never)]
    fn start_stream(s: &mut State, sbc: &Sbc, piece: usize) {
        let scms_t = s.source.scms_t();
        s.stream = Stream::new(sbc, s.mtu, s.ssrc).map(|st| {
            let st = st.with_piece(piece);
            if scms_t { st.with_scms_t() } else { st }
        });
    }

    /// One chunk encoded and its packets sent (the encoder's frame kept
    /// out of the play loop's, under the 4 KiB review line).
    #[inline(never)]
    fn push(st: &mut Stream, pcm: &[i16], theirs: Option<&[u8]>, send: &mut dyn FnMut(&[u8])) {
        match theirs {
            Some(frame) => st.push_encoded(frame, send),
            None => st.push(pcm, send),
        }
    }

    /// One packet from the radio served.
    #[inline(never)]
    fn serve(out: &mut dyn Write, port: &mut Uart, s: &mut State, ms: u32) -> u16 {
        let Some(got) = s.host.poll(port, ms, &mut s.frame) else {
            return 0;
        };
        on_polled(out, port, s, &got);
        got.completed
    }

    fn on_polled(out: &mut dyn Write, port: &mut Uart, s: &mut State, got: &Polled) {
        on_link_event(out, port, s);
        for note in got.notes.iter().flatten() {
            if let Note::Gone(handle, why) = *note {
                let _ = writeln!(
                    out,
                    "  the link went (handle {handle:#05x}, reason {why:#04x})"
                );
                s.stage = Stage::Over;
            }
        }
        for note in got.channels.iter().flatten() {
            on_channel(out, port, s, *note);
        }
        let Some((cid, len)) = got.data else { return };
        if let Some((c, mtu)) = s.asked
            && c == cid
        {
            // its lookup of us: our audio source's record (R11), nothing
            // else
            let mut rsp = [0u8; 300];
            let _ = write!(out, "  its lookup asked:");
            for b in &s.frame[..len.min(14)] {
                let _ = write!(out, " {b:02X}");
            }
            let _ = writeln!(out);
            match sdp::serve(&s.frame[..len], &sdp::SOUND, mtu, &mut rsp) {
                Ok(n) => {
                    s.host.send_on(port, c, &rsp[..n]);
                    let _ = writeln!(
                        out,
                        "  it looked us up (SDP {:#04x}): answered, {n} bytes",
                        s.frame[0]
                    );
                }
                Err(e) => {
                    let _ = writeln!(out, "  its lookup of us: {e:?}, not answered");
                }
            }
        } else if Some(cid) == s.sdp {
            sdp_piece(out, port, s, len);
        } else if Some(cid) == s.sig {
            let State {
                host,
                source,
                frame,
                sig,
                ..
            } = s;
            let c = sig.unwrap_or(0);
            // everything the headset says on AVDTP, shown (its capabilities
            // among it)
            let _ = write!(out, "  AVDTP said:");
            for b in &frame[..len.min(14)] {
                let _ = write!(out, " {b:02X}");
            }
            let _ = writeln!(out);
            let note = source.input(&frame[..len], &mut |b| host.send_on(port, c, b));
            on_avdtp(out, port, s, note);
        } else if Some(cid) == s.avctp {
            let n = len.min(14);
            let _ = write!(out, "  AVRCP said:");
            for b in &s.frame[..n] {
                let _ = write!(out, " {b:02X}");
            }
            let _ = writeln!(out);
            let State {
                host,
                remote,
                frame,
                ..
            } = s;
            let note = remote.input(&frame[..len], &mut |b| host.send_on(port, cid, b));
            match note {
                Rc::AbsoluteVolume => {
                    remote.set_volume(0x40, &mut |b| host.send_on(port, cid, b));
                    let _ = writeln!(out, "  AVRCP: it keeps the volume; set to 50%");
                }
                Rc::Nothing => {}
                other => {
                    let _ = writeln!(out, "  AVRCP: {other:?}");
                }
            }
        } else {
            let _ = writeln!(
                out,
                "  {len} bytes on channel {cid:#06x}, not ours: dropped"
            );
        }
    }

    /// HCI's link commands used while music plays.
    const CHANGE_PACKET_TYPE: u16 = 0x040F;
    const ROLE_DISCOVERY: u16 = 0x0809;
    const SWITCH_ROLE: u16 = 0x080B;
    const WRITE_LINK_POLICY: u16 = 0x080D;
    const WRITE_FLUSH_TIMEOUT: u16 = 0x0C28;
    const READ_AFH_ASSESSMENT: u16 = 0x0C48;
    const WRITE_AFH_ASSESSMENT: u16 = 0x0C49;
    const READ_LINK_QUALITY: u16 = 0x1403;
    const READ_RSSI: u16 = 0x1405;
    const READ_AFH_MAP: u16 = 0x1406;
    /// A media packet the radio could not deliver in this long (slots of
    /// 0.625 ms: 150 ms) is dropped, not resent while newer music waits:
    /// the A50 holds 200 ms (its delay report, bta2dp-0015), so a packet
    /// later than this plays late anyway.
    const FLUSH_SLOTS: u16 = 240;

    /// Rule 0 for the link (bta2dp-0016: the A50 got 198 of the 328 kbps
    /// sent; Windows Mobile on the same X51v and A50 was choppy too). The
    /// stack's link controls as Widcomm has them (BTM_SetLinkPolicy,
    /// BTM_SwitchRole, L2CA_FlushChannel in BtCoreIf.dll) and Bluedroid
    /// uses for A2DP, plus what neither does: the radio's own channel
    /// assessment turned on where it is off, so adaptive hopping steers
    /// around the A50's base station and Wi-Fi beside it, and every
    /// setting's answer shown.
    #[inline(never)]
    fn link_setup(port: &mut Uart, s: &mut State) {
        let Some(h) = s.host.handle() else { return };
        let [a, b] = h.to_le_bytes();
        // role switch allowed; no hold, sniff or park while music plays
        queue(port, s, WRITE_LINK_POLICY, &[a, b, 1, 0]);
        // every ACL packet type, the 5-slot DH5 above all (answered by
        // its event: the types the link now uses)
        let [t0, t1] = rp_bt::conn::PACKET_TYPES.to_le_bytes();
        queue(port, s, CHANGE_PACKET_TYPE, &[a, b, t0, t1]);
        queue(port, s, ROLE_DISCOVERY, &[a, b]);
        // no flush timeout: a dropped packet is a hole the listener hears
        // (bta2dp-0021 cut in and out); the bitpool's steering keeps the
        // link under its limit instead
        queue(port, s, READ_AFH_ASSESSMENT, &[]);
        queue(port, s, READ_AFH_MAP, &[a, b]);
        link_quality(port, s);
    }

    /// The link's signal and quality, asked (each piece).
    #[inline(never)]
    fn link_quality(port: &mut Uart, s: &mut State) {
        let Some(h) = s.host.handle() else { return };
        let [a, b] = h.to_le_bytes();
        queue(port, s, READ_RSSI, &[a, b]);
        queue(port, s, READ_LINK_QUALITY, &[a, b]);
        // the hopping map each piece: whether the A50's slow first 15 s
        // (bta2dp-0029, -0030) end as adaptive hopping drops the busy
        // channels (its map starts with all 79)
        queue(port, s, READ_AFH_MAP, &[a, b]);
    }

    /// A link command queued, sent at once if none is waiting.
    #[inline(never)]
    fn queue(port: &mut Uart, s: &mut State, op: u16, params: &[u8]) {
        if s.cmds_len < s.cmds.len() {
            let mut p = [0u8; 7];
            let n = params.len().min(7);
            p[..n].copy_from_slice(&params[..n]);
            s.cmds[s.cmds_len] = (op, p, n as u8);
            s.cmds_len += 1;
        }
        pump(port, s);
    }

    /// The next queued command sent, if the radio is free.
    #[inline(never)]
    fn pump(port: &mut Uart, s: &mut State) {
        if s.waiting.is_some() || s.cmds_len == 0 {
            return;
        }
        let (op, p, n) = s.cmds[0];
        s.cmds.copy_within(1..s.cmds_len, 0);
        s.cmds_len -= 1;
        s.waiting = Some(op);
        s.host.command(port, op, &p[..usize::from(n)]);
    }

    /// The radio's answers about the link, each shown.
    #[inline(never)]
    fn on_link_event(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        let mut e = [0u8; 24];
        let n = match s.host.last_event() {
            Some(ev) if ev.len() >= 3 => {
                let n = ev.len().min(e.len());
                e[..n].copy_from_slice(&ev[..n]);
                n
            }
            _ => return,
        };
        let (code, p) = (e[1], &e[3..n]);
        match code {
            // the link's power-save mode as the headset or radio sets it
            0x14 if p.len() >= 6 => {
                let mode = match p[3] {
                    0 => "active",
                    1 => "hold",
                    2 => "sniff",
                    3 => "park",
                    _ => "?",
                };
                let slots = u16::from_le_bytes([p[4], p[5]]);
                let _ = writeln!(
                    out,
                    "  link: now {mode} (status {}, every {} ms)",
                    p[0],
                    u32::from(slots) * 5 / 8
                );
            }
            0x0E if p.len() >= 4 => {
                let op = u16::from_le_bytes([p[1], p[2]]);
                if Some(op) != s.waiting {
                    return;
                }
                s.waiting = None;
                link_answer(out, port, s, op, p[3], &p[4..]);
                pump(port, s);
            }
            0x0F if p.len() >= 4 => {
                let op = u16::from_le_bytes([p[2], p[3]]);
                if Some(op) != s.waiting {
                    return;
                }
                s.waiting = None;
                if p[0] != 0 {
                    let _ = writeln!(out, "  link: command {op:#06x} refused ({:#04x})", p[0]);
                }
                pump(port, s);
            }
            0x12 if p.len() >= 8 => {
                let _ = writeln!(
                    out,
                    "  link: role {} ({:#04x})",
                    if p[7] == 0 {
                        "now the X51v's (master)"
                    } else {
                        "the headset's"
                    },
                    p[0]
                );
            }
            0x14 if p.len() >= 6 => {
                let mode = ["active", "hold", "sniff", "park"];
                let _ = writeln!(
                    out,
                    "  link: mode {}, interval {} slots",
                    mode.get(usize::from(p[3])).unwrap_or(&"?"),
                    u16::from_le_bytes([p[4], p[5]])
                );
            }
            0x1D if p.len() >= 5 => {
                let t = u16::from_le_bytes([p[3], p[4]]);
                let _ = writeln!(
                    out,
                    "  link: packet types {t:#06x} ({:#04x}){}",
                    p[0],
                    if t & 0x8000 != 0 {
                        ", 5-slot DH5 allowed"
                    } else {
                        ", no DH5"
                    }
                );
            }
            0x1B if p.len() >= 3 => {
                let _ = writeln!(out, "  link: packets of up to {} slots allowed", p[2]);
            }
            _ => {}
        }
    }

    /// One link command's answer.
    #[inline(never)]
    fn link_answer(out: &mut dyn Write, port: &mut Uart, s: &mut State, op: u16, st: u8, r: &[u8]) {
        if st != 0 {
            let _ = writeln!(out, "  link: command {op:#06x} refused ({st:#04x})");
            return;
        }
        match op {
            WRITE_LINK_POLICY => {
                let _ = writeln!(out, "  link: no power-save pauses while music plays");
            }
            ROLE_DISCOVERY if r.len() >= 3 => {
                if r[2] == 0 {
                    let _ = writeln!(out, "  link: the X51v leads it (master)");
                } else {
                    let _ = writeln!(out, "  link: the headset leads it; asking to switch");
                    let mut q = [0u8; 7];
                    q[..6].copy_from_slice(&s.peer);
                    queue(port, s, SWITCH_ROLE, &q);
                }
            }
            WRITE_FLUSH_TIMEOUT => {
                let _ = writeln!(
                    out,
                    "  link: a packet not delivered in {} ms is dropped, not resent",
                    u32::from(FLUSH_SLOTS) * 5 / 8
                );
            }
            READ_AFH_ASSESSMENT if !r.is_empty() => {
                if r[0] == 0 {
                    let _ = writeln!(
                        out,
                        "  link: the radio's channel checks were off: turning on"
                    );
                    queue(port, s, WRITE_AFH_ASSESSMENT, &[1]);
                } else {
                    let _ = writeln!(out, "  link: the radio checks its channels");
                }
            }
            WRITE_AFH_ASSESSMENT => {
                let _ = writeln!(out, "  link: channel checks on");
            }
            READ_AFH_MAP if r.len() >= 13 => {
                let used: u32 = r[3..13].iter().map(|b| b.count_ones()).sum();
                let _ = writeln!(
                    out,
                    "  link: hopping {} ({used} of 79 channels in use)",
                    if r[2] == 1 {
                        "around busy channels"
                    } else {
                        "on every channel"
                    }
                );
            }
            READ_RSSI if r.len() >= 3 => {
                let _ = writeln!(out, "    signal {} (0 = ideal)", r[2] as i8);
            }
            READ_LINK_QUALITY if r.len() >= 3 => {
                let _ = writeln!(out, "    link quality {} of 255", r[2]);
            }
            _ => {}
        }
    }

    /// What AVDTP's answer meant.
    fn on_avdtp(out: &mut dyn Write, port: &mut Uart, s: &mut State, note: Av) {
        match note {
            Av::Configured(c) => {
                let _ = writeln!(
                    out,
                    "  SBC agreed: rate and mode {:#04x}, blocks and bands {:#04x}, bitpool {}-{}",
                    c.freq_mode, c.blocks_bands, c.min, c.max
                );
                s.sbc = Some(c);
            }
            Av::MediaChannel => match s.host.open(port, s.avdtp) {
                Ok(c) => s.media = Some(c),
                Err(e) => {
                    let _ = writeln!(out, "  the media channel: {e:?}");
                    s.stage = Stage::Over;
                }
            },
            Av::Streaming => {
                let _ = writeln!(out, "  streaming");
                s.stage = Stage::Streaming;
                s.remote.playing(true);
                link_setup(port, s);
            }
            Av::Suspended => {
                let _ = writeln!(out, "  the headset paused the stream");
            }
            Av::Closed | Av::Failed => {
                let _ = writeln!(out, "  the stream ended ({note:?})");
                s.stage = Stage::Over;
            }
            Av::Nothing => {}
        }
    }

    /// A channel's note: AVDTP's signalling open begins the agreement; the
    /// media channel open starts the stream.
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
                    return;
                }
                if psm == psm::SDP {
                    s.asked = Some((cid, mtu));
                    return;
                }
                if psm == psm::AVCTP {
                    // the A50 opens AVRCP ~2 s into the stream, says nothing
                    // and the sound stops (bta2dp-0006 to -0011); a phone's
                    // first words there set the headset's volume (AVRCP 1.4
                    // SetAbsoluteVolume, 50%)
                    // a phone answers there as Android's and Widcomm's stack
                    // do (one Broadcom family): "playing", the events it
                    // can report, its volume where the headset keeps it
                    s.avctp = Some(cid);
                    s.remote = Remote::new();
                    if s.quirks & rp_bt_x51v::quirk::NO_ABSOLUTE_VOLUME != 0 {
                        // its volume kept ours: the PCM scaled
                        s.remote.refuse_absolute();
                    }
                    s.remote.playing(s.stage == Stage::Streaming);
                    let State { host, remote, .. } = s;
                    remote.begin(&mut |b| host.send_on(port, cid, b));
                    let _ = writeln!(out, "  AVRCP: playing; asked what it can report");
                    return;
                }
                let State { host, source, .. } = s;
                if Some(cid) == s.sig {
                    source.begin(&mut |b| host.send_on(port, cid, b));
                } else if Some(cid) == s.media {
                    s.mtu = mtu;
                    if let Some(c) = s.sig {
                        source.start(&mut |b| host.send_on(port, c, b));
                    }
                }
            }
            l2cap::Note::Closed { cid } => {
                let _ = writeln!(out, "  channel {cid:#06x} closed");
                if s.asked.is_some_and(|(c, _)| c == cid) {
                    s.asked = None;
                }
                if Some(cid) == s.sig || Some(cid) == s.media {
                    s.stage = Stage::Over;
                }
            }
            l2cap::Note::Refused { psm, result } => {
                let _ = writeln!(out, "  channel {psm:#06x} refused: {result:#06x}");
                s.stage = Stage::Over;
            }
        }
    }

    /// Asks the headset's SDP server for its audio sink record.
    #[inline(never)]
    fn ask_sdp(port: &mut Uart, s: &mut State, cont: &[u8]) {
        let Some(c) = s.sdp else { return };
        s.tid = s.tid.wrapping_add(1);
        let mut req = [0u8; 40];
        if let Ok(n) = sdp::request(s.tid, sdp::uuid::AUDIO_SINK, 600, cont, &mut req) {
            s.host.send_on(port, c, &req[..n]);
        }
    }

    /// One SDP answer: kept, the next asked for, or the record read for
    /// AVDTP's PSM and the channel closed.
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
        let found = sdp::records(&s.lists[..s.have]).find_map(sdp::psm);
        if let Some(c) = s.sdp.take() {
            s.host.close(port, c);
        }
        match found {
            Some(p) if p == psm::AVDTP => {
                let _ = writeln!(out, "  an audio sink, AVDTP on PSM {p:#06x}");
                s.avdtp = p;
                s.stage = Stage::Agreeing;
            }
            Some(p) => {
                let _ = writeln!(out, "  its sink names PSM {p:#06x}, not AVDTP's: refused");
                s.stage = Stage::Over;
            }
            None => {
                let _ = writeln!(out, "  no audio sink in its records");
                s.stage = Stage::Over;
            }
        }
    }

    /// Lines kept while music plays (6 KiB: a 60 s song's are about 4), shown when it ends: a line
    /// printed as it came scrolls the screen, about 148 ms (R652, Wi-Fi's
    /// image), and bta2dp-0026 fell up to 346 ms behind at every piece's
    /// start, where it printed 3 or 4. Past the room, lines are counted.
    struct Held;

    const HELD_BYTES: usize = 6 * 1024;

    static HELD: rt::Global<([u8; HELD_BYTES], usize, u32)> =
        rt::Global::new(([0; HELD_BYTES], 0, 0));

    impl Write for Held {
        fn write_str(&mut self, t: &str) -> core::fmt::Result {
            HELD.with(|(buf, len, lost)| match buf.get_mut(*len..*len + t.len()) {
                Some(to) => {
                    to.copy_from_slice(t.as_bytes());
                    *len += t.len();
                }
                None => *lost += 1,
            });
            Ok(())
        }
    }

    impl Held {
        /// The kept lines out to `out`, a line at a time, and emptied.
        fn emit(out: &mut dyn Write) {
            HELD.with(|(buf, len, lost)| {
                for line in buf[..*len].split_inclusive(|&b| b == b'\n') {
                    let _ = out.write_str(core::str::from_utf8(line).unwrap_or("?\n"));
                    rt::check_in();
                }
                if *lost > 0 {
                    let _ = writeln!(out, "  ({lost} lines past the room for them)");
                }
                (*len, *lost) = (0, 0);
            });
        }
    }

    /// Step 11: the chime made at real time (44,100 stereo samples a
    /// second), encoded, packed and sent; the radio served between chunks.
    #[inline(never)]
    fn play(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        let (Some(sbc), Some(media)) = (s.sbc, s.media) else {
            let _ = writeln!(out, "  nothing agreed to play");
            return;
        };
        let piece = s.host.acl_max;
        start_stream(s, &sbc, piece);
        let _ = writeln!(
            out,
            "  packets sized to fill whole {piece}-byte radio pieces"
        );
        if s.source.scms_t() {
            let _ = writeln!(out, "  SCMS-T content protection on (it offered it)");
        }
        if s.stream.is_none() {
            let _ = writeln!(out, "  rp-sbc can't encode the agreed settings");
            return;
        }
        let (mut made, mut phase) = (0u32, 0u32);
        // the warm-up: on until the link runs clear; `base` the sample
        // the music starts at
        let (mut warming, mut base) = (true, 0u32);
        let (mut warm_clear, mut warm_lag, mut warm_from) = (0u32, 0u64, 0u32);
        let (mut warm_t, mut warm_wait) = (0u64, 0u64);
        let (mut packets, mut bytes) = (0u32, 0u64);
        let (mut push_us, mut send_us) = (0u64, 0u64);
        let (mut low, mut high) = (u8::MAX, 0u8);
        let mut behind_max = 0u64;
        let t0 = rt::ticks();
        let song = s.song;
        // the song's whole 4 s pieces, at most 15 (60 s)
        let song_pieces = song.map_or(0, |p| (p.len() / 4 / PIECE as usize).min(PIECES - 2));
        let play_ms = song.map_or(PLAY_MS, |_| {
            // the chime, the song's whole 4 s pieces, the chime
            (song_pieces as u64 + 2) * u64::from(PIECE) * 1000 / 44_100
        });
        let mut named = usize::MAX;
        let mut skipped = 0u32;
        let (mut window_t, mut window_wait, mut window_sent, mut window_busy) =
            (0u32, s.host.wait_us, s.host.delivered, s.host.busy_us());
        if let Some(st) = s.stream.as_mut() {
            let (lo, hi) = st.range();
            st.set_bitpool(HEADSET_BITPOOL.clamp(lo, hi));
        }
        warm_wait = s.host.wait_us;
        let _ = writeln!(
            out,
            "  the link warmed: silence at bitpool {HEADSET_BITPOOL} until it runs clear"
        );
        let mut piece_wait = s.host.wait_us;
        // the step to the headset's level: pieces run clear, and whether
        // it is on; the piece's longest lag
        let (mut clear, mut up, mut piece_lag) = (0u32, false, 0u64);
        let mut piece_delivered = s.host.delivered;
        let (mut piece_bytes, mut piece_t, mut piece_low, mut piece_high) =
            (0u64, 0u64, u8::MAX, 0u8);
        // The card log held while music plays: a sector written mid-song
        // stalled the stream up to 137 ms at each piece's start (bta2dp-0024,
        // -0025: the quality cut for this side's own pause, then a gap). The
        // lines wait in the run log and go out when the music ends.
        rp_hal_x51v::cardsink::hold(true);
        // and every line kept, the screen too (see [`Held`])
        let shown: &mut dyn Write = out;
        let mut held = Held;
        let out: &mut dyn Write = &mut held;
        // the loop's longest gap between passes: this side's own stalls
        let (mut last_pass, mut stall_max, mut window_stall) = (rt::ticks(), 0u64, 0u64);
        let mut stalled_windows = 0u32;
        // the link measured each half second (the bitpool doesn't move)
        let (mut link_best, mut busy_sum, mut windows) = (0u32, 0u64, 0u64);
        while (warming || us_since(t0) / 1000 < play_ms + u64::from(base) * 1000 / 44_100)
            && s.stage == Stage::Streaming
        {
            let gap = us_since(last_pass);
            stall_max = stall_max.max(gap);
            window_stall = window_stall.max(gap);
            last_pass = rt::ticks();
            // samples due by now
            // 100 ms ahead of real time from the start: a cushion in the
            // headset's 200 ms for the set-up messages that stall the
            // first moments (bta2dp-0019: the first chime choppy), as a
            // phone's first burst gives
            let due = (us_since(t0) * 44_100 / 1_000_000) as u32 + LEAD;
            let now_ms = (us_since(t0) / 1000) as u32;
            if made + CHUNK as u32 > due {
                // ahead of real time: the radio's packets served while
                // the next chunk isn't due
                let _ = serve(out, port, s, 1);
                continue;
            }
            // the head start is not lag
            let behind_ms = u64::from(due.saturating_sub(LEAD + made)) * 1000 / 44_100;
            behind_max = behind_max.max(behind_ms * 1000);
            piece_lag = piece_lag.max(behind_ms);
            warm_lag = warm_lag.max(behind_ms);
            // the safety net: falling behind at the headset's level, back
            // to the safe one before a skip
            if up && behind_ms > BACK_OFF_MS {
                up = false;
                clear = 0;
                if let Some(st) = s.stream.as_mut() {
                    let (lo, hi) = st.range();
                    st.set_bitpool(CHIME_BITPOOL.clamp(lo, hi));
                }
                let _ = writeln!(
                    out,
                    "  bitpool {CHIME_BITPOOL} from here: {behind_ms} ms behind at {HEADSET_BITPOOL}"
                );
            }
            // rate control each half second (rp_bt::a2dp::Rate, BBR's
            // way): the link's delivered rate, the share of the window
            // sends waited for a radio buffer, the lag
            if now_ms.wrapping_sub(window_t) >= BUSY_WINDOW_MS {
                let w = u64::from(now_ms - window_t).max(1);
                let pct = ((s.host.wait_us - window_wait) / w / 10) as u32;
                // the link's rate while the radio had pieces to send (a
                // pause of ours leaves it idle: not a slow link; bta2dp-0024)
                let busy = (s.host.busy_us() - window_busy).max(1);
                let bps = ((s.host.delivered - window_sent) * 8 * 1_000_000 / busy) as u32;
                // a window this side stalled in measures this side (its
                // radio reports unread meanwhile), not the link: no decision
                // (bta2dp-0026: each stall read as a slow link, cut to 5-9)
                let stalled = window_stall > u64::from(HOST_STALL_MS) * 1000;
                stalled_windows += u32::from(stalled);
                window_stall = 0;
                // the bitpool stays fixed (Android's way): the windows only
                // measured, the link's best kept for the log
                if !stalled {
                    link_best = link_best.max(bps);
                    busy_sum += u64::from(pct);
                    windows += 1;
                }
                (window_t, window_wait, window_sent, window_busy) =
                    (now_ms, s.host.wait_us, s.host.delivered, s.host.busy_us());
            }
            // past what a headset holds, skip ahead rather than play ever
            // later (counted and shown): the radio stalled
            if behind_ms > 300 {
                // to real time, as the PC's simulation does; the head
                // start refills as the stream runs
                let skip = due.saturating_sub(LEAD + made) / CHUNK as u32 * CHUNK as u32;
                made += skip;
                skipped += skip;
                continue;
            }
            // the warm-up judged each window: clear twice in a row, the
            // music at the headset's level from its first note
            if warming && made - warm_from >= WARM_WINDOW {
                let now = us_since(t0);
                let wait_pct = (s.host.wait_us - warm_wait) * 100 / (now - warm_t).max(1);
                let ok = wait_pct < CLEAR_WAIT_PCT && warm_lag < CLEAR_LAG_MS;
                warm_clear = if ok { warm_clear + 1 } else { 0 };
                let _ = writeln!(
                    out,
                    "    warming {} s: sends waited {wait_pct}%, {warm_lag} ms behind{}",
                    now / 1_000_000,
                    if ok { ": clear" } else { "" }
                );
                (warm_from, warm_t, warm_wait, warm_lag) = (made, now, s.host.wait_us, 0);
                if warm_clear >= SETTLE_PIECES || made >= WARM_MAX {
                    warming = false;
                    base = made;
                    up = warm_clear >= SETTLE_PIECES;
                    if up {
                        let _ = writeln!(
                            out,
                            "  the link ran clear after {} s: the music at {HEADSET_BITPOOL} from its first note",
                            now / 1_000_000
                        );
                    } else if let Some(st) = s.stream.as_mut() {
                        let (lo, hi) = st.range();
                        st.set_bitpool(CHIME_BITPOOL.clamp(lo, hi));
                        let _ = writeln!(
                            out,
                            "  the link not clear in {} s: the music at {CHIME_BITPOOL}, stepping up when clear",
                            now / 1_000_000
                        );
                    }
                }
            }
            if song.is_some() && !warming {
                let piece = ((made - base) / PIECE) as usize;
                if piece != named && piece < song_pieces + 2 {
                    if named != usize::MAX {
                        let us = us_since(t0) - piece_t;
                        let h = &s.host;
                        let _ = writeln!(
                            out,
                            "    sent {} kbps, the radio delivered {} kbps, bitpool {piece_low}-{piece_high}",
                            (bytes - piece_bytes) * 8 * 1000 / us.max(1),
                            (h.delivered - piece_delivered) * 8 * 1000 / us.max(1)
                        );
                        let _ = writeln!(
                            out,
                            "    radio: waited {}% for a buffer (longest {} ms), line {}%, {} reports freeing {}.{} each",
                            (h.wait_us - piece_wait) * 100 / us.max(1),
                            h.wait_max_us / 1000,
                            h.line_us * 100 / us.max(1),
                            h.reports,
                            h.freed / h.reports.max(1),
                            h.freed * 10 / h.reports.max(1) % 10
                        );
                    }
                    // the piece just ended: clear, or not
                    if named != usize::MAX && !up {
                        let us = (us_since(t0) - piece_t).max(1);
                        let wait_pct = (s.host.wait_us - piece_wait) * 100 / us;
                        clear = if wait_pct < CLEAR_WAIT_PCT && piece_lag < CLEAR_LAG_MS {
                            clear + 1
                        } else {
                            0
                        };
                    }
                    piece_lag = 0;
                    let h = &mut s.host;
                    (h.wait_max_us, h.line_us, h.reports, h.freed) = (0, 0, 0, 0);
                    piece_wait = h.wait_us;
                    piece_delivered = h.delivered;
                    (piece_bytes, piece_t, piece_low, piece_high) =
                        (bytes, us_since(t0), u8::MAX, 0);
                    named = piece;
                    piece_name(out, piece, song_pieces);
                    // the headset's level once the link has run clear
                    if !up && clear >= SETTLE_PIECES {
                        if let Some(st) = s.stream.as_mut() {
                            let (lo, hi) = st.range();
                            let b = HEADSET_BITPOOL.clamp(lo, hi);
                            up = true;
                            if b != st.bitpool() {
                                st.set_bitpool(b);
                                let _ = writeln!(
                                    out,
                                    "  bitpool {b} from here ({} kbps): the link settled",
                                    st.bps_of(b) / 1000
                                );
                            }
                        }
                    }
                    link_quality(port, s);
                }
            }
            for i in 0..CHUNK {
                if warming {
                    s.pcm[2 * i] = 0;
                    s.pcm[2 * i + 1] = 0;
                    continue;
                }
                let n = made + i as u32 - base;
                // with a song: six labelled pieces (bta2dp-0009: the A50
                // played the chime either side of the song and not the
                // song, whose packets decode cleanly on the PC)
                if let Some(p) = song {
                    let piece = (n / PIECE) as usize;
                    // the song from its first sample in piece 2
                    let at = 4 * ((n.saturating_sub(PIECE)) as usize % (p.len() / 4).max(1));
                    let (l, r) = p.get(at..at + 4).map_or((0, 0), |b| {
                        (
                            i32::from(i16::from_le_bytes([b[0], b[1]])),
                            i32::from(i16::from_le_bytes([b[2], b[3]])),
                        )
                    });
                    let note = (n / NOTE_SAMPLES) as usize % NOTES.len();
                    let into = n % NOTE_SAMPLES;
                    let env = (NOTE_SAMPLES - into) as i32 * 256 / NOTE_SAMPLES as i32;
                    phase = phase.wrapping_add(NOTES[note]);
                    let tone = sine(phase) * env / 256;
                    let (a, b) = if (1..=song_pieces).contains(&piece) {
                        // the song from its start, at 30%
                        (l * SONG_LEVEL / 32_767, r * SONG_LEVEL / 32_767)
                    } else {
                        // the chime at 5%, before and after
                        (tone * LEVEL / 32_767, tone * LEVEL / 32_767)
                    };
                    s.pcm[2 * i] = a as i16;
                    s.pcm[2 * i + 1] = b as i16;
                    continue;
                }
                let note = (n / NOTE_SAMPLES) as usize % NOTES.len();
                let into = n % NOTE_SAMPLES;
                // each note fades out across its half second
                let env = (NOTE_SAMPLES - into) as i32 * 256 / NOTE_SAMPLES as i32;
                phase = phase.wrapping_add(NOTES[note]);
                let v = sine(phase) * LEVEL / 32_767 * env / 256;
                s.pcm[2 * i] = v as i16;
                s.pcm[2 * i + 1] = v as i16;
            }
            // piece 5: ffmpeg's next frame instead of ours (128 samples a
            // frame, as CHUNK)
            let plain = s.sbc.is_some_and(|c| c.freq_mode & 0x0F == 0x02);
            let theirs = if plain && song.is_some() && !warming && (made - base) / PIECE == 4 {
                s.ff.and_then(|f| {
                    let at = s.ff_at;
                    let len = sbc_len(f.get(at..)?)?;
                    s.ff_at = at + len;
                    f.get(at..at + len)
                })
            } else {
                None
            };
            made += CHUNK as u32;
            let State {
                host,
                stream,
                dump,
                dumped,
                pcm,
                ..
            } = s;
            let Some(st) = stream.as_mut() else { break };
            let p0 = rt::ticks();
            let mut send = |pkt: &[u8]| {
                if let Some(d) = dump.as_deref_mut()
                    && let Some(to) = d.get_mut(*dumped..*dumped + 2 + pkt.len())
                {
                    to[..2].copy_from_slice(&(pkt.len() as u16).to_le_bytes());
                    to[2..].copy_from_slice(pkt);
                    *dumped += 2 + pkt.len();
                }
                let s0 = rt::ticks();
                host.send_on(port, media, pkt);
                send_us += us_since(s0);
                packets += 1;
                bytes += pkt.len() as u64;
            };
            push(st, &pcm[..], theirs, &mut send);
            push_us += us_since(p0);
            low = low.min(st.bitpool());
            high = high.max(st.bitpool());
            piece_low = piece_low.min(st.bitpool());
            piece_high = piece_high.max(st.bitpool());
        }
        rp_hal_x51v::cardsink::hold(false);
        Held::emit(shown);
        let out = shown;
        let _ = writeln!(
            out,
            "  this side's longest stall while playing: {} ms ({stalled_windows} windows passed over for one)",
            stall_max / 1000
        );
        let _ = writeln!(
            out,
            "  the link: best {} kbps while the radio had pieces to send; sends waited {}% of the time on average",
            link_best / 1000,
            busy_sum / windows.max(1)
        );
        let us = us_since(t0).max(1);
        let encode_us = push_us.saturating_sub(send_us);
        if skipped > 0 {
            let _ = writeln!(
                out,
                "  {} ms skipped (the radio fell more than 300 ms behind)",
                u64::from(skipped) * 1000 / 44_100
            );
        }
        let _ = writeln!(
            out,
            "  {} s played: {made} samples, {packets} packets, {} kbps, bitpool {low}-{high}",
            us / 1_000_000,
            bytes * 8 * 1000 / us
        );
        let _ = writeln!(
            out,
            "  the encoder took {}.{}% of the processor, sending {}.{}%; at most {} ms behind",
            encode_us * 100 / us,
            encode_us * 1000 / us % 10,
            send_us * 100 / us,
            send_us * 1000 / us % 10,
            behind_max / 1000
        );
        if s.stage != Stage::Streaming {
            let _ = writeln!(out, "  the stream stopped early");
        }
        if s.host.unsent > 0 {
            let _ = writeln!(
                out,
                "  {} packets could not be sent (too long to cut)",
                s.host.unsent
            );
        }
        if s.host.held_lost > 0 {
            let _ = writeln!(
                out,
                "  {} packets from the headset lost (no room to keep them)",
                s.host.held_lost
            );
        }
        keep_dump(out, port, s);
    }

    /// The packets sent, onto the card in the test's own folder.
    #[inline(never)]
    fn keep_dump(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        use rp_bt::bonds::Keep;
        let (Some(d), Some(mut card)) = (s.dump.as_deref(), port.card()) else {
            return;
        };
        let n = s.dumped;
        let ok = card.write("RetroPane/bt/sent.bin", &d[..n]);
        let _ = writeln!(
            out,
            "  the packets sent kept on the card: {} KB{}",
            n / 1024,
            if ok { "" } else { " (the card refused)" }
        );
    }

    /// An SBC frame's length from its header (A2DP's SBC: sync 0x9C), or
    /// `None` for anything else.
    fn sbc_len(h: &[u8]) -> Option<usize> {
        let (&[sync, b1, bitpool], _) = h.split_first_chunk::<3>()?;
        if sync != 0x9C {
            return None;
        }
        let blocks = [4usize, 8, 12, 16][usize::from(b1 >> 4 & 3)];
        let mode = b1 >> 2 & 3;
        let bands = if b1 & 1 == 1 { 8 } else { 4 };
        let ch = if mode == 0 { 1 } else { 2 };
        let bp = usize::from(bitpool);
        let data = match mode {
            0 | 1 => blocks * ch * bp,
            2 => blocks * bp,
            _ => bands + blocks * bp,
        };
        Some(4 + 4 * bands * ch / 8 + data.div_ceil(8))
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
    use super::{LEVEL, NOTES, is_audio_sink, sine};

    #[test]
    fn audio_sinks_are_known_by_their_class() {
        // a headset (0x240404), headphones (0x240418), a speaker (0x240414)
        assert!(is_audio_sink(0x0024_0404));
        assert!(is_audio_sink(0x0024_0418));
        assert!(is_audio_sink(0x0024_0414));
        // a microphone (0x240410), a keyboard, a phone
        assert!(!is_audio_sink(0x0024_0410));
        assert!(!is_audio_sink(0x0000_2540));
        assert!(!is_audio_sink(0x005A_020C));
    }

    #[test]
    fn the_sine_peaks_and_crosses_where_it_should() {
        assert_eq!(sine(0), 0);
        assert!(sine(1 << 30) > 32_000);
        assert!(sine(3 << 30) < -32_000);
        assert!(sine(1 << 31).abs() < 64);
        // no sample past full scale, anywhere in a turn
        let mut p = 0u32;
        for _ in 0..4096 {
            assert!(sine(p).abs() <= 32_767);
            p = p.wrapping_add(1 << 20);
        }
    }

    #[test]
    fn the_level_is_five_percent_and_the_notes_in_tune() {
        assert_eq!(LEVEL, 1638);
        // C5's step: 523.25 Hz of 44.1 kHz of a 2^32 turn
        let hz = u64::from(NOTES[0]) * 44_100 / (1u64 << 32);
        assert_eq!(hz, 523);
    }
}
