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
    /// Looks (about 10 s each): up to 5 minutes for the device to be put
    /// in pairing mode, the search ending at the first sight of it
    /// (bta2dp-0028, -0031, -0033 each ended unplayed: 12 looks were too
    /// tight for the owner to reach the headset).
    const LOOKS: u32 = 30;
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
    /// Each headset's learned level (`rp_bt::a2dp::level`), as this test
    /// image keeps it: it pairs afresh each run and keeps no bond, so its
    /// levels live in their own file, four entries of a headset's address
    /// hashed (FNV-1a, 4 bytes: no address on the card), its level and
    /// its run. The OS keeps the same two bytes in the sealed bond
    /// (`bonds::Bond::level`), on the card for an SD install, in flash for
    /// a ROM install (R676).
    const LEVELS_FILE: &str = "RetroPane/bt/levels.bin";
    const LEVELS: usize = 4;
    /// A level pinned for one diagnostic run (bta2dp-0044: run 43's 29
    /// again, the A50's base station unplugged, nothing else changed);
    /// `None`: the learned level.
    const PIN_LEVEL: Option<u8> = None;

    /// A headset's address hashed for the levels file.
    fn addr_hash(a: &[u8; 6]) -> [u8; 4] {
        let mut h = 0x811C_9DC5u32;
        for &b in a {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
        h.to_le_bytes()
    }

    /// The levels file read (all zero if absent).
    fn levels_read(port: &mut Uart) -> [u8; 6 * LEVELS] {
        use rp_bt::bonds::Keep;
        let mut f = [0u8; 6 * LEVELS];
        let got = port.card().and_then(|mut c| c.read(LEVELS_FILE, &mut f));
        if got != Some(f.len()) {
            f = [0; 6 * LEVELS];
        }
        f
    }

    /// This headset's kept level and run, `(0, 0)` if none.
    fn level_of(f: &[u8; 6 * LEVELS], h: [u8; 4]) -> (u8, u8) {
        f.chunks_exact(6)
            .find(|e| e[..4] == h)
            .map_or((0, 0), |e| (e[4], e[5]))
    }
    /// Dip and recover (the owner chose it, 2026-12-10: "build the
    /// dip-and-recover version"): bta2dp-0037 played 33 clean but for one
    /// 4 s spell where the link gave 171 kbps (each report freeing two
    /// buffers), 937 ms skipped. SBC's level may change frame by frame, so
    /// the music dips to [`DIP_BITPOOL`] (about 167 kbps) the moment a
    /// [`DIP_WINDOW_MS`] window has sends waiting over [`DIP_WAIT_PCT`] or
    /// the music [`DIP_LAG_MS`] behind, long before the headset's 200 ms
    /// runs out, and returns to the song's level after [`RECOVER_WINDOWS`]
    /// windows in a row with sends waiting under [`RECOVER_WAIT_PCT`]: a
    /// few seconds slightly softer instead of a cut-out. It never starts
    /// low and never climbs above the song's level.
    const DIP_BITPOOL: u8 = 23;
    /// Off: bta2dp-0039 dipped about 20 times and skipped nothing, yet
    /// the owner heard each change of level as a cut-out ("it cut out ...
    /// 3 times", at the same spots): the A50 glitches when the bitpool
    /// changes mid-stream (Android never changes it). One level per song.
    const DIP: bool = false;
    const DIP_WINDOW_MS: u32 = 250;
    const DIP_WAIT_PCT: u64 = 50;
    const DIP_LAG_MS: u64 = 60;
    const RECOVER_WAIT_PCT: u64 = 15;
    const RECOVER_WINDOWS: u32 = 4;
    /// Radio buffers the music leaves free: at most four of the six in
    /// flight (bta2dp-0034's slow spells came only with every buffer full;
    /// bta2dp-0036, DH packets only, carried 85 kbps: the DM packets stay).
    const RESERVE: u16 = 2;
    /// The hopping map learned on the last connection, kept on the card and
    /// given to the radio before the first note (HCI 1.2's Set AFH Host
    /// Channel Classification; the X51v leads the link, so its radio sets
    /// the map). bta2dp-0029 to -0032: the link was slow for the first
    /// 4-16 s while the radio still hopped on all 79 channels, fast once
    /// its map dropped the busy ones (79 to 36 in run 32, the link's waits
    /// 66% to 0%). A phone relearns the map each connection; this starts
    /// from what the last one learned.
    const AFH_FILE: &str = "RetroPane/bt/afh.bin";
    const SET_AFH_HOST_CLASS: u16 = 0x0C3F;
    /// The fewest channels a map may keep (Bluetooth's N_min, 20).
    const AFH_MIN: u32 = 20;
    /// Each channel's score across connections (`rp_bt::a2dp::channels`):
    /// 79 bytes, made from [`AFH_FILE`]'s last map the first time.
    const SCORES_FILE: &str = "RetroPane/bt/afh-scores.bin";
    /// The longest wait for the link's settings (no power-save pauses, the
    /// 5-slot packets) to be confirmed before the music starts. bta2dp-0031:
    /// sent as the stream opened and answered only after it ended (the
    /// loop, always behind on a slow link, never read the radio's answers),
    /// the link at 200 kbps throughout, 6,170 ms skipped; bta2dp-0030's
    /// answers came at 8 s, the moment its link sped up.
    const SETUP_MS: u64 = 2_000;
    /// The headset's own set-up settled before the first note: quiet (no
    /// channel opened or closed, no message on its control or lookup
    /// channels) for [`QUIET_MS`], at most [`SETTLE_MS`] after the
    /// stream's start. bta2dp-0045: the A50 X opened AVRCP, set the volume
    /// and looked this side up over SDP inside the chime's first 4 s, the
    /// only piece that waited (32%) and the only skip (336 ms, the crack
    /// the owner heard); every song piece after it clean. A phone never
    /// meets it (its music starts when someone presses play, seconds after
    /// the headset connects); Android's A2DP source opens AVRCP at connect
    /// for the same reason. Ours waits for the quiet itself, measured, not
    /// a fixed delay: a headset that sets up fast starts fast.
    const QUIET_MS: u64 = 700;
    const SETTLE_MS: u64 = 5_000;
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
        /// This headset's kept level and run, and the level this play is at.
        level_kept: (u8, u8),
        level_at: u8,
        /// The timer when the music started (for the link's event times).
        t_start: u32,
        /// The timer at the headset's last set-up traffic (a channel
        /// opened or closed, a message not on the media channel).
        talk_t: u32,
        /// The link's commands waiting their turn (the radio takes one at a
        /// time), and the one it is answering.
        cmds: [(u16, [u8; 10], u8); 8],
        cmds_len: usize,
        waiting: Option<u16>,
        /// The hopping map last read (79 bits), its channels in use, and
        /// whether a saved one was given to the radio this connection.
        afh: [u8; 10],
        afh_used: u32,
        afh_seeded: bool,
        /// The channel scores read at the start, and the channels given.
        scores: Option<[u8; 79]>,
        afh_given: [u8; 10],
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
                level_kept: (0, 0),
                level_at: 0,
                t_start: 0,
                talk_t: 0,
                cmds: [(0, [0; 10], 0); 8],
                cmds_len: 0,
                waiting: None,
                afh: [0; 10],
                afh_used: 0,
                afh_seeded: false,
                scores: None,
                afh_given: [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F],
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
        match s.host.open_first(port, psm::SDP) {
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
        match s.host.open_first(port, s.avdtp) {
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
                    "step 11 of {STEPS}: the link's settings and its saved channel map first, then the chime and {} s of the song at one level",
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
        if got.channels.iter().flatten().next().is_some()
            || got.data.is_some_and(|(c, _)| Some(c) != s.media)
        {
            s.talk_t = rt::ticks();
        }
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
    /// Packets the radio gave up on (their flush timeout passed): read each
    /// piece, to set against the slow spells (bta2dp-0043).
    const READ_FAILED_CONTACT: u16 = 0x1401;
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
        // the last connection's map, given before the first note
        use rp_bt::a2dp::channels;
        use rp_bt::bonds::Keep;
        let mut scores = [0u8; channels::N];
        let mut map = [0u8; 10];
        let from_scores = port
            .card()
            .and_then(|mut c| c.read(SCORES_FILE, &mut scores));
        s.scores = if from_scores == Some(channels::N) {
            Some(scores)
        } else {
            let got = port.card().and_then(|mut c| c.read(AFH_FILE, &mut map));
            let used: u32 = map.iter().map(|b| b.count_ones()).sum();
            (got == Some(10) && used >= AFH_MIN).then(|| channels::from_map(&map))
        };
        if let Some(sc) = s.scores {
            let seed = channels::seed(&sc);
            s.afh_given = seed;
            if channels::count(&seed) < channels::N {
                queue(port, s, SET_AFH_HOST_CLASS, &seed);
                s.afh_seeded = true;
            }
        }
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
        queue(port, s, READ_FAILED_CONTACT, &[a, b]);
        // the hopping map each piece: whether the A50's slow first 15 s
        // (bta2dp-0029, -0030) end as adaptive hopping drops the busy
        // channels (its map starts with all 79)
        queue(port, s, READ_AFH_MAP, &[a, b]);
    }

    /// A link command queued, sent at once if none is waiting.
    #[inline(never)]
    fn queue(port: &mut Uart, s: &mut State, op: u16, params: &[u8]) {
        if s.cmds_len < s.cmds.len() {
            let mut p = [0u8; 10];
            let n = params.len().min(10);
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
            // the longest packet the other side now takes (LMP max slots):
            // a headset limiting it to 3 or 1 slots cuts the link's rate
            0x1B if p.len() >= 3 => {
                let _ = writeln!(
                    out,
                    "  link: the headset now takes packets of {} slots at most ({} ms in)",
                    p[2],
                    us_since(s.t_start) / 1000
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
            SET_AFH_HOST_CLASS => {
                let _ = writeln!(out, "  link: the scored channel map given to the radio");
            }
            READ_AFH_MAP if r.len() >= 13 => {
                let used: u32 = r[3..13].iter().map(|b| b.count_ones()).sum();
                s.afh.copy_from_slice(&r[3..13]);
                s.afh_used = used;
                let _ = write!(
                    out,
                    "  link: hopping {} ({used} of 79 channels in use):",
                    if r[2] == 1 {
                        "around busy channels"
                    } else {
                        "on every channel"
                    }
                );
                // which ones (bit n: 2402 + n MHz), to line slow pieces up
                // with the channels in use (bta2dp-0046's kept scores: the
                // top 30 channels and 2436-2441 MHz always busy)
                for b in &r[3..13] {
                    let _ = write!(out, " {b:02X}");
                }
                let _ = writeln!(out);
            }
            READ_RSSI if r.len() >= 3 => {
                let _ = writeln!(out, "    signal {} (0 = ideal)", r[2] as i8);
            }
            READ_LINK_QUALITY if r.len() >= 3 => {
                let _ = writeln!(out, "    link quality {} of 255", r[2]);
            }
            READ_FAILED_CONTACT if r.len() >= 4 => {
                let _ = writeln!(
                    out,
                    "    packets given up on so far: {}",
                    u16::from_le_bytes([r[2], r[3]])
                );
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
            Av::MediaChannel => match s.host.open_first(port, s.avdtp) {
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
        // the link's settings (queued as the stream opened) confirmed first
        let w0 = rt::ticks();
        while (s.waiting.is_some() || s.cmds_len > 0) && us_since(w0) / 1000 < SETUP_MS {
            let _ = serve(out, port, s, 10);
        }
        let _ = writeln!(
            out,
            "  the link's settings {} in {} ms",
            if s.waiting.is_none() && s.cmds_len == 0 {
                "confirmed"
            } else {
                "NOT all confirmed"
            },
            us_since(w0) / 1000
        );
        // the headset's own set-up (AVRCP, its lookup of us) over first
        let w1 = rt::ticks();
        s.talk_t = w1;
        while us_since(s.talk_t) / 1000 < QUIET_MS && us_since(w1) / 1000 < SETTLE_MS {
            let _ = serve(out, port, s, 10);
        }
        let settled = us_since(s.talk_t) / 1000 >= QUIET_MS;
        let _ = writeln!(
            out,
            "  the headset's own set-up {} after {} ms",
            if settled { "quiet" } else { "NOT quiet" },
            us_since(w1) / 1000
        );
        s.host.reserve = RESERVE;
        let (mut made, mut phase) = (0u32, 0u32);
        let (mut packets, mut bytes) = (0u32, 0u64);
        let (mut push_us, mut send_us) = (0u64, 0u64);
        let (mut low, mut high) = (u8::MAX, 0u8);
        let mut behind_max = 0u64;
        // how far behind the music may fall before it skips: the sink's
        // own delay report where it sends one (AVDTP 1.3), else 300 ms.
        // bta2dp-0050: the A50 reports 200 ms; the music fell 264 ms
        // behind at 12-16 s, under the fixed 300 ms, so nothing was
        // counted, and the owner heard it cut out there.
        let lag_limit = u64::from(s.source.sink_delay_ms().map_or(300, |d| d.clamp(60, 300)));
        let _ = writeln!(
            out,
            "  the headset holds {lag_limit} ms{}",
            if s.source.sink_delay_ms().is_some() {
                " (its delay report)"
            } else {
                " (no delay report: 300 ms assumed)"
            }
        );
        let song = s.song;
        // the song's whole 4 s pieces, at most 15 (60 s)
        let song_pieces = song.map_or(0, |p| (p.len() / 4 / PIECE as usize).min(PIECES - 2));
        let play_ms = song.map_or(PLAY_MS, |_| {
            // the chime, the song's whole 4 s pieces, the chime
            (song_pieces as u64 + 2) * u64::from(PIECE) * 1000 / 44_100
        });
        let mut named = usize::MAX;
        let mut skipped = 0u32;
        // skipped in the first piece, before the headset's set-up was done
        let mut skipped_first = 0u32;
        let mut worst_wait = 0u32;
        let (mut window_t, mut window_wait, mut window_sent, mut window_busy) =
            (0u32, s.host.wait_us, s.host.delivered, s.host.busy_us());
        if let Some(st) = s.stream.as_mut() {
            let (lo, hi) = st.range();
            // the headset's level when the last connection's channel map
            // was given (no slow start to ride out), else the safe level;
            // one level for the whole song either way
            // one level for the whole song, the radio's queue kept short
            // so the link doesn't fall into its slow spells (bta2dp-0035)
            let kept = level_of(&levels_read(port), addr_hash(&s.peer));
            s.level_kept = kept;
            let b = PIN_LEVEL.map_or(rp_bt::a2dp::level::start(kept, lo, hi), |p| p.clamp(lo, hi));
            st.set_bitpool(b);
            s.level_at = st.bitpool();
            if kept.0 == 0 {
                let _ = writeln!(
                    out,
                    "  this headset's learned level: none yet (its first play)"
                );
            } else {
                let _ = writeln!(
                    out,
                    "  this headset's learned level: bitpool {} (run {})",
                    kept.0, kept.1 as i8
                );
            }
            let _ = writeln!(
                out,
                "  bitpool {} for the whole song ({} kbps){}",
                st.bitpool(),
                st.bps_of(st.bitpool()) / 1000,
                if s.afh_seeded {
                    ": one level the whole play; four radio buffers in flight at most; started on the best scored channels"
                } else {
                    ": one level the whole play; four radio buffers in flight at most; all 79 channels (no scores yet)"
                }
            );
        }
        let song_level = s.level_at;
        // the music's clock starts here, after every card read: bta2dp-0047
        // and -0048 started it before the learned level's read (about
        // 300 ms), so the first note was 313 ms behind and that much of
        // the chime skipped on a perfect link, and learned as the level's
        let t0 = rt::ticks();
        s.t_start = t0;
        let mut piece_wait = s.host.wait_us;
        // whether the song is above the safe level (the safety net's
        // concern), and the piece's longest lag
        let mut piece_lag = 0u64;
        // dip and recover: the quarter-second window, whether dipped, the
        // clear windows since, the dips and their time
        let (mut dip_t, mut dip_wait) = (0u32, s.host.wait_us);
        let (mut dipped, mut clear, mut dips, mut dip_from, mut dipped_ms) =
            (false, 0u32, 0u32, 0u32, 0u32);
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
        while us_since(t0) / 1000 < play_ms && s.stage == Stage::Streaming {
            // the radio's answers read on every pass, behind or not: a
            // loop always behind on a slow link never read them, and the
            // link's settings never took (bta2dp-0031)
            while s.host.has_held() {
                let _ = serve(out, port, s, 0);
            }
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
            // the safety net: falling behind at the headset's level, back
            // to the safe one before a skip
            // dip and recover, judged each quarter second by the time sends
            // waited for a radio buffer: link time only (this side's own
            // pauses wait on nothing). bta2dp-0038 also passed over windows
            // with a pass gap over 20 ms, and a send waiting on a slow
            // link makes exactly that gap: no dip ever fired, 1,555 ms
            // skipped
            if now_ms.wrapping_sub(dip_t) >= DIP_WINDOW_MS {
                let w = u64::from(now_ms - dip_t).max(1);
                let wait_pct = (s.host.wait_us - dip_wait) / w / 10;
                (dip_t, dip_wait) = (now_ms, s.host.wait_us);
                if let Some(st) = s.stream.as_mut() {
                    let (lo, hi) = st.range();
                    if DIP && !dipped && (wait_pct > DIP_WAIT_PCT || behind_ms > DIP_LAG_MS) {
                        dipped = true;
                        dips += 1;
                        clear = 0;
                        dip_from = now_ms;
                        st.set_bitpool(DIP_BITPOOL.clamp(lo, hi));
                        let _ = writeln!(
                            out,
                            "  dip at {}.{} s: bitpool {} (sends waited {wait_pct}%, {behind_ms} ms behind)",
                            now_ms / 1000,
                            now_ms / 100 % 10,
                            st.bitpool()
                        );
                    } else if dipped {
                        clear = if wait_pct < RECOVER_WAIT_PCT {
                            clear + 1
                        } else {
                            0
                        };
                        if clear >= RECOVER_WINDOWS {
                            dipped = false;
                            dipped_ms += now_ms - dip_from;
                            st.set_bitpool(song_level.clamp(lo, hi));
                            let _ = writeln!(
                                out,
                                "  back to bitpool {} at {}.{} s ({} ms dipped)",
                                st.bitpool(),
                                now_ms / 1000,
                                now_ms / 100 % 10,
                                now_ms - dip_from
                            );
                        }
                    }
                }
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
            if behind_ms > lag_limit {
                // to real time, as the PC's simulation does; the head
                // start refills as the stream runs
                let skip = due.saturating_sub(LEAD + made) / CHUNK as u32 * CHUNK as u32;
                if made < PIECE {
                    skipped_first += skip;
                }
                made += skip;
                skipped += skip;
                continue;
            }
            if song.is_some() {
                let piece = (made / PIECE) as usize;
                if piece != named && piece < song_pieces + 2 {
                    if named != usize::MAX {
                        let us = us_since(t0) - piece_t;
                        let h = &s.host;
                        worst_wait =
                            worst_wait.max(((h.wait_us - piece_wait) * 100 / us.max(1)) as u32);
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
                    piece_lag = 0;
                    let h = &mut s.host;
                    (h.wait_max_us, h.line_us, h.reports, h.freed) = (0, 0, 0, 0);
                    piece_wait = h.wait_us;
                    piece_delivered = h.delivered;
                    (piece_bytes, piece_t, piece_low, piece_high) =
                        (bytes, us_since(t0), u8::MAX, 0);
                    named = piece;
                    piece_name(out, piece, song_pieces);
                    link_quality(port, s);
                }
            }
            for i in 0..CHUNK {
                let n = made + i as u32;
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
            let theirs = if plain && song.is_some() && made / PIECE == 4 {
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
        s.host.reserve = 0;
        let _ = writeln!(
            out,
            "  dips: {dips}, {} ms in all at bitpool {DIP_BITPOOL}",
            dipped_ms
                + if dipped {
                    (us_since(t0) / 1000) as u32 - dip_from
                } else {
                    0
                }
        );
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
                "  {} ms skipped (the radio fell more than the headset holds behind)",
                u64::from(skipped) * 1000 / 44_100
            );
        }
        // the level judges the link: a skip in the first piece while the
        // headset was still setting up is the set-up's, not the level's
        let judged = if settled {
            skipped
        } else {
            if skipped_first > 0 {
                let _ = writeln!(
                    out,
                    "  {} ms of it in the first piece, the headset still setting up: not held against the level",
                    u64::from(skipped_first) * 1000 / 44_100
                );
            }
            skipped - skipped_first
        };
        // a lag past half what the headset holds is no room to climb
        let late = behind_max / 1000 > lag_limit / 2;
        if late {
            let _ = writeln!(
                out,
                "  fell {} ms behind, past half the headset's {lag_limit} ms: no room to climb",
                behind_max / 1000
            );
        }
        learn_level(
            out,
            port,
            s,
            (u64::from(judged) * 1000 / 44_100) as u32,
            if late {
                worst_wait.max(u32::from(rp_bt::a2dp::level::ROOM_PCT))
            } else {
                worst_wait
            },
        );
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

    /// This play's result learned into the headset's level and kept.
    #[inline(never)]
    fn learn_level(
        out: &mut dyn Write,
        port: &mut Uart,
        s: &mut State,
        skipped_ms: u32,
        worst: u32,
    ) {
        use rp_bt::a2dp::level;
        use rp_bt::bonds::Keep;
        let Some((lo, hi)) = s.stream.as_ref().map(|st| st.range()) else {
            return;
        };
        let play = level::Play {
            skipped_ms,
            worst_wait_pct: worst,
        };
        let next = level::learn(s.level_kept, s.level_at, play, lo, hi);
        let h = addr_hash(&s.peer);
        let mut f = levels_read(port);
        // this headset's entry, else a free one, else the first
        let i = f
            .chunks_exact(6)
            .position(|e| e[..4] == h)
            .or_else(|| f.chunks_exact(6).position(|e| e[..4] == [0; 4]))
            .unwrap_or(0);
        f[i * 6..i * 6 + 4].copy_from_slice(&h);
        f[i * 6 + 4] = next.0;
        f[i * 6 + 5] = next.1;
        let kept = port.card().is_some_and(|mut c| c.write(LEVELS_FILE, &f));
        let _ = writeln!(
            out,
            "  the level learned: played at {} (skipped {} ms, the worst piece waited {worst}%): the next play at {} (run {}){}",
            s.level_at,
            skipped_ms,
            level::start(next, lo, hi),
            next.1 as i8,
            if kept {
                ""
            } else {
                " (the card refused: not kept)"
            }
        );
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
        // the channel map this connection learned, for the next one
        if s.afh_used >= AFH_MIN {
            let mut sc = s.scores.unwrap_or([255; 79]);
            rp_bt::a2dp::channels::learn(&mut sc, &s.afh_given, &s.afh);
            let kept = card.write(SCORES_FILE, &sc);
            let good = rp_bt::a2dp::channels::count(&rp_bt::a2dp::channels::seed(&sc));
            let _ = writeln!(
                out,
                "  channel scores kept: this connection used {} of 79; the next starts on {}{}",
                s.afh_used,
                good,
                if kept { "" } else { " (the card refused)" }
            );
        }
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
