//! A headset the OS plays to (M6, docs/hw/bluetooth.md "Sound from the
//! OS"): the session from the link's security to a running A2DP stream,
//! driven by [`crate::service::Service::poll`] and never waiting on the
//! radio.
//!
//! Rule 0. The test images (`rp-bta2dp`) run this as one blocking program:
//! SDP, then AVDTP, then a loop that sends while it waits for buffers.
//! Android's stack runs it in threads of its own and Windows Mobile's
//! Widcomm in the stack's threads, both waiting where the radio is slow.
//! Ours is a state machine on the OS's own loop: each step taken when its
//! answer comes, media sent only when the radio has a free buffer for every
//! piece of the packet ([`crate::host::Host::try_send_on`] refuses the
//! rest), so the screen never stops for the radio and the music's samples
//! wait in the stream instead of the CPU waiting on the UART.

use rp_bt::a2dp::Stream;
use rp_bt::a2dp::level::Begin;
use rp_bt::allow::psm;
use rp_bt::avdtp::{Due, Lead, Note as Av, Opened, Sbc, Source};
use rp_bt::avrcp::{Note as Rc, Remote};
use rp_bt::{Addr, l2cap, sdp};

use crate::Uart;
use crate::host::Host;

/// Where the session is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Paged, its link not yet secure.
    Connecting,
    /// Its SDP record being read for the sink's PSM.
    Describing,
    /// AVDTP agreeing the stream.
    Agreeing,
    /// The stream agreed and open, paused (nothing to play).
    Paused,
    /// The stream running: media is sent.
    Streaming,
    /// Over: the link gone, or a refusal (its reason in [`Sink::why`]).
    Over,
}

/// The most of the radio's pieces one media packet takes: an MTU of SBC
/// frames (672 bytes) in the BRF6150's 339-byte pieces is two at most.
///
/// R937: a packet is sent when the radio has room for it, so all six of
/// its buffers stay in flight. Until today-0218 the stream waited for
/// three free (half of six), so at most four were in flight and the
/// link's measured room was 50-59 pieces a second in every OS run,
/// barely bitpool 17; the test images that kept the radio full carried
/// 100-114 (bta2dp-0030; run 37, capped at four of six, had a 4 s slow
/// spell). Not yet proven the cause: the next kit's room says. The music's lateness is bounded by the headset's 200 ms,
/// not by holding buffers back: six pieces are about 25 ms of music.
const PIECES: u16 = 2;
/// R878: the silent start's length (ms): about 30 of the radio's pieces
/// on a busy air, the level within one step.
const PROBE_MS: u32 = 500;
/// Silence, 16 stereo samples a push (the encoder gathers its blocks).
static SILENCE: [i16; 32] = [0; 32];

/// No link's handle (HCI's are 12 bits): an open on it is refused.
const NO_LINK: u16 = 0xFFFF;
/// R1032: music played clean this long (ms) before its first step down
/// keeps the next play's level near where this one was held.
const LATE_LAG_MS: u32 = 60_000;

/// One headset's session.
pub struct Sink {
    /// The headset.
    pub addr: Addr,
    /// Its link, once connected.
    pub link: Option<u16>,
    stage: Stage,
    /// Why it ended, for the OS's log.
    why: &'static str,
    /// This host's channels: SDP (ours, to read its record), its SDP to
    /// us (it looks this host up before agreeing a stream: the A50,
    /// bta2dp-0003) with its MTU, AVDTP's signalling and media, AVRCP.
    sdp: Option<u16>,
    asked: Option<(u16, u16)>,
    sig: Option<u16>,
    media: Option<u16>,
    avctp: Option<u16>,
    /// The sink's PSM, the media channel's MTU, the agreed settings.
    avdtp: u16,
    mtu: u16,
    sbc: Option<Sbc>,
    /// SDP's pieces read so far (in the caller's room) and its request.
    have: usize,
    tid: u16,
    ssrc: u32,
    source: Source,
    /// Who leads the set-up, this side or the headset.
    lead: Lead,
    remote: Remote,
    stream: Option<Stream>,
    /// The headset's known quirks (`rp_bt_x51v::quirk`).
    pub quirks: u32,
    /// Pages sent.
    pub pages: u32,
    /// Its kept key refused (R1018): 1 its link going, 2 paged to pair
    /// again (once only).
    pub rekeyed: u8,
    /// The air this call gives Wi-Fi while it joins (R815).
    pub air: rp_bt::airtime::Airtime,
    /// When the session's step began (ms).
    pub since: u32,
    /// The headset's learned level and clean run (its bond's, M6c): the
    /// stream plays at `rp_bt::a2dp::level::start` of it, held.
    pub kept: (u8, u8),
    /// The same for music played while Wi-Fi is on the air (R866: its own
    /// level, so the busy air's falls never pull the quiet air's down).
    pub kept_busy: (u8, u8),
    /// Wi-Fi on the air now (joined to a network), as the service is told;
    /// and whether this play started so (the level it learns into).
    pub busy: bool,
    play_busy: bool,
    /// Wi-Fi joined or left during this play: it played on both airs, so
    /// it teaches neither level.
    mixed: bool,
    /// The level this play is at.
    level_at: u8,
    /// The link's room, measured this play (R866).
    room: rp_bt::a2dp::level::Room,
    /// R878 (kit 007fd9ba: the first song shouldn't wait for the second
    /// to sound right): the stream's first moments sent as silence at the
    /// top level, the radio kept full, the pieces it frees measured: when
    /// it began (0: not yet) and the freed count then. The music waits
    /// meanwhile ([`Sink::can_take`]); when it runs:
    /// [`rp_bt::a2dp::level::Starts`].
    probe: Option<(u32, u32)>,
    /// Whether a sound waits for the stream (from [`Sink::resume`] to
    /// [`Sink::pause`]: the stream is started, and kept started, and the
    /// link kept awake, until it plays), and when each air was last
    /// measured.
    starts: rp_bt::a2dp::level::Starts,
    /// The last measure (pieces freed, ms), for the run's log once.
    pub measured: Option<(u32, u32)>,
    /// This play judged as it goes.
    judge: rp_bt::a2dp::level::Judge,
    /// The music's furthest past what the headset holds (ms), counted
    /// lost once.
    over: u32,
    /// When the play last stepped down mid-song ([`Sink::music_pass`]).
    rescued: Option<u32>,
    /// The music's steering, the game's (`rp_bt::a2dp::Window`).
    steer: rp_bt::a2dp::Window,
    /// The lowest level this play reached (what [`Sink::learned`] judges).
    low: u8,
    /// R1032: the level the play was held at (where a climb stops), the
    /// mid-play steering's state, and the music played (ms) before its
    /// first step down.
    held: u8,
    steer_lvl: rp_bt::a2dp::level::Steer,
    lag_after: Option<u32>,
    /// Changes of level mid-play (the run's log: each one the A50 hears).
    pub changes: u16,
    /// Why the play is at its level (the run's log).
    why_level: &'static str,
    /// R764: the OS's volume (0-100) for the headset, and a change made
    /// on the headset itself (its wheel, under absolute volume) for the
    /// OS to follow.
    volume: u8,
    turned: Option<u8>,
    /// A button pressed on the headset (AVRCP's pass-through: play,
    /// pause, next, previous), for the OS's player to take.
    pressed: Option<rp_bt::avrcp::Key>,
    /// When the last START went (ms), until the stream runs.
    start_at: Option<u32>,
    /// The clock at the last [`Sink::tick`] (ms).
    clock: u32,
    /// STARTs sent again ([`rp_bt::avdtp::START_RETRY_MS`]), for the run's log.
    pub restarts: u16,
}

impl Sink {
    /// A session for `addr`, paged by the caller (`ssrc`: RTP's stream
    /// id, any value differing from other streams').
    #[must_use]
    pub const fn new(addr: Addr, ssrc: u32, now: u32) -> Self {
        Self {
            addr,
            link: None,
            stage: Stage::Connecting,
            why: "",
            sdp: None,
            asked: None,
            sig: None,
            media: None,
            avctp: None,
            avdtp: 0,
            mtu: 0,
            sbc: None,
            have: 0,
            tid: 0,
            ssrc,
            source: Source::new(),
            lead: Lead::new(),
            remote: Remote::new(),
            stream: None,
            quirks: 0,
            pages: 1,
            rekeyed: 0,
            air: rp_bt::airtime::Airtime::new(),
            since: now,
            kept: (0, 0),
            kept_busy: (0, 0),
            probe: None,
            starts: rp_bt::a2dp::level::Starts::NEW,
            measured: None,
            busy: false,
            play_busy: false,
            mixed: false,
            level_at: 0,
            room: rp_bt::a2dp::level::Room::NEW,
            judge: rp_bt::a2dp::level::Judge::DEFAULT,
            over: 0,
            rescued: None,
            steer: rp_bt::a2dp::Window::new(),
            low: 0,
            held: 0,
            steer_lvl: rp_bt::a2dp::level::Steer::NEW,
            lag_after: None,
            changes: 0,
            why_level: "",
            volume: 50,
            turned: None,
            pressed: None,
            start_at: None,
            clock: now,
            restarts: 0,
        }
    }

    /// The learned level held for the play to come (at the stream's start
    /// and at each resume: never in the middle of a sound); `measure`: the
    /// half second of silence first ([`rp_bt::a2dp::level::Starts`]).
    fn hold_level(&mut self, measure: bool) {
        if let Some(st) = self.stream.as_mut() {
            let (lo, hi) = st.range();
            self.play_busy = self.busy;
            self.mixed = false;
            self.room = rp_bt::a2dp::level::Room::NEW;
            let kept = if self.busy { self.kept_busy } else { self.kept };
            st.hold_bitpool(rp_bt::a2dp::level::start(kept, lo, hi));
            // R878: this air not measured lately: silence first
            self.probe = None;
            if measure {
                st.hold_bitpool(hi);
                self.probe = Some((0, 0));
            }
            self.level_at = st.bitpool();
            self.low = self.level_at;
            (self.held, self.steer_lvl, self.lag_after) =
                (self.level_at, rp_bt::a2dp::level::Steer::NEW, None);
            self.why_level = if self.busy {
                "held for the play, Wi-Fi on the air"
            } else {
                "held for the play"
            };
            self.changes = 0;
        }
        // each play measured afresh from the learned level
        self.steer = rp_bt::a2dp::Window::new();
    }

    /// The OS's volume (0-100) for this headset (R764): where it has
    /// absolute volume, told to it (the stream at full scale); else the
    /// caller scales the sound. Whether the headset keeps it.
    pub fn set_volume(&mut self, host: &mut Host, port: &mut Uart, level: u8) -> bool {
        let level = level.min(100);
        let changed = level != self.volume;
        self.volume = level;
        let absolute = self.remote.absolute();
        if changed
            && absolute
            && let Some(cid) = self.avctp
        {
            self.remote
                .set_volume(rp_bt::avrcp::volume_of_level(level), &mut |b| {
                    host.send_on(port, cid, b)
                });
        }
        absolute
    }

    /// Whether the headset keeps the volume itself (AVRCP 1.4).
    #[must_use]
    pub fn absolute(&self) -> bool {
        self.remote.absolute()
    }

    /// A volume set on the headset itself since the last call (0-100).
    pub fn take_turned(&mut self) -> Option<u8> {
        self.turned.take()
    }

    /// A button pressed on the headset since the last call.
    pub fn take_pressed(&mut self) -> Option<rp_bt::avrcp::Key> {
        self.pressed.take()
    }

    /// Wi-Fi joined or left (`busy`): between songs the level is held for
    /// the new air at once (today-0176: the stream opened before Wi-Fi
    /// joined, the first song played at the quiet air's 28 with Wi-Fi up,
    /// fell behind, and its 19 was learned as the quiet air's); mid-song
    /// it stays (the A50 glitches at a change), the next song taking it.
    pub fn set_busy(&mut self, busy: bool) {
        if busy == self.busy {
            return;
        }
        self.busy = busy;
        if self.judge.resting() && self.stream.is_some() {
            self.begin(Begin::Air);
        } else {
            self.mixed = true;
        }
    }

    /// Whether this play started with Wi-Fi on the air.
    #[must_use]
    pub const fn play_busy(&self) -> bool {
        self.play_busy
    }

    /// Why the steering chose the level in use (the run's log).
    #[must_use]
    pub const fn steer_why(&self) -> &'static str {
        self.why_level
    }

    /// The stream's level now (0 before the stream).
    #[must_use]
    pub fn bitpool_now(&self) -> u8 {
        self.stream.as_ref().map_or(0, Stream::bitpool)
    }

    /// The level this play is at (0 before the stream).
    #[must_use]
    pub const fn level_at(&self) -> u8 {
        self.level_at
    }

    /// A pass of the OS's music at `ms`: `full` if the radio had no
    /// buffer for music that was due, `behind` how far the music is behind
    /// real time (ms); past what the headset holds is audio lost.
    ///
    /// R765 (kit os-0028; its log: the music held at bitpool 26-28 a whole
    /// song while Wi-Fi shared the air, the radio full 25,000 times, up to
    /// a second behind, where the game's stream stepped to 19-22 and played
    /// clean): R765 tried holding the level with a rare emergency step; kit
    /// os-0032 still cut in and out (one level, bitpool 24, 307 ms behind),
    /// while the game's steering played clean on the same headset and air.
    /// So the music now steers as the game does ([`Sink::steer`]).
    pub fn music_pass(&mut self, ms: u32, full: bool, behind: u32, freed: u32) {
        self.judge.pass(ms, rp_bt::a2dp::level::tight(full, behind));
        self.room.pass(ms, full, freed);
        let holds = u32::from(self.delay_ms().map_or(300, |d| d.clamp(60, 300)));
        let over = behind.saturating_sub(holds);
        if over > self.over {
            self.judge.lost(over - self.over);
            self.over = over;
        }
        self.steer(ms, full, behind);
    }

    /// The level held for the play, stepped down early and to the floor
    /// as the music falls behind, and back up when it has been calm
    /// (`rp_bt::a2dp::level::steer_level`, R1032; before it, a drop to the
    /// floor held to the song's end: today-0241's "tinny").
    fn steer(&mut self, ms: u32, _full: bool, behind: u32) {
        let Some(st) = self.stream.as_mut() else {
            return;
        };
        let (now_b, (lo, hi)) = (st.bitpool(), st.range());
        let held = if self.held == 0 { now_b } else { self.held };
        let b =
            rp_bt::a2dp::level::steer_level(now_b, held, lo, hi, behind, ms, &mut self.steer_lvl);
        if b != now_b {
            st.hold_bitpool(b);
            self.changes = self.changes.saturating_add(1);
            if b < now_b {
                self.rescued = Some(ms);
                self.lag_after.get_or_insert(self.judge.played_ms());
                self.why_level = "behind: stepped down";
            } else {
                self.why_level = "calm: climbed back";
            }
        }
        let b = st.bitpool();
        self.low = if self.low == 0 { b } else { self.low.min(b) };
        self.level_at = self.low;
    }

    /// The link's room measured this play (pieces a second, tenths; 0
    /// until a second is measured).
    #[must_use]
    pub fn room_x10(&self) -> u32 {
        self.room.x10()
    }

    /// The music stopped (the sound ended).
    pub fn music_rest(&mut self) {
        self.judge.rest();
        self.room.rest();
        self.over = 0;
        self.rescued = None;
    }

    /// The level and run learned from the plays since the last call
    /// (and the game's `game`, if it played), if any taught anything:
    /// kept here for the next play, for the caller to keep in the bond.
    /// Which of the two it learned into: `true` the busy air's.
    pub fn learned(&mut self, game: Option<rp_bt::a2dp::level::Play>) -> Option<((u8, u8), bool)> {
        let (lo, hi) = self.stream.as_ref()?.range();
        let busy = self.play_busy;
        let mut next = None;
        let plays = if self.mixed {
            [None, None]
        } else {
            [self.judge.play(), game]
        };
        let room = self.room;
        for play in plays.into_iter().flatten() {
            let kept = if busy {
                &mut self.kept_busy
            } else {
                &mut self.kept
            };
            let mut n = rp_bt::a2dp::level::learn(*kept, self.level_at, play, lo, hi);
            // the link's measured room, 2 s or more of it, sets the level
            // (never past it after a lag); a lag unmeasured, the floor
            let fit =
                (room.measured_ms() >= 2_000).then(|| rp_bt::a2dp::level::fits(room.x10(), lo, hi));
            n.0 = rp_bt::a2dp::level::settle(n.0, play, fit, lo, hi);
            // R1032 (today-0241: 3 min clean at 23, a lag at 209 s, and the
            // next song started at 18, tinny): a play clean for its first
            // minute or more keeps no less than a step under where it was
            // held; its late lag says the air turned, not the level
            if self.lag_after.is_some_and(|t| t >= LATE_LAG_MS) {
                let floor = lo.max(rp_bt::a2dp::level::FLOOR.min(hi));
                n.0 =
                    n.0.max(rp_bt::a2dp::level::step_down(self.held, floor).max(floor))
                        .min(hi);
            }
            *kept = n;
            next = Some((n, busy));
        }
        self.judge = rp_bt::a2dp::level::Judge::DEFAULT;
        self.over = 0;
        next
    }

    /// Where it is.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// Why it ended (empty while it runs).
    #[must_use]
    pub const fn why(&self) -> &'static str {
        self.why
    }

    /// The agreed SBC settings, once agreed.
    #[must_use]
    pub const fn sbc(&self) -> Option<Sbc> {
        self.sbc
    }

    /// The delay the headset reported (AVDTP 1.3), if it did.
    #[must_use]
    pub fn delay_ms(&self) -> Option<u16> {
        self.source.sink_delay_ms()
    }

    /// Ended from outside the session (its page refused or unanswered).
    pub fn give_up(&mut self, why: &'static str) {
        self.end(why);
    }

    fn end(&mut self, why: &'static str) {
        self.stage = Stage::Over;
        self.why = why;
    }

    /// Its link secure: its sink asked of its SDP server.
    // its own frame: never under the service's poll (the stack rule)
    #[inline(never)]
    pub fn on_secure(&mut self, host: &mut Host, port: &mut Uart, now: u32) {
        if self.stage != Stage::Connecting {
            return;
        }
        let Some(h) = self.link else {
            self.end("its link went");
            return;
        };
        host.set_sound(h);
        match host.open(port, h, psm::SDP) {
            Ok(c) => {
                self.sdp = Some(c);
                self.stage = Stage::Describing;
                self.since = now;
            }
            Err(_) => self.end("SDP's channel refused"),
        }
    }

    /// A channel's note; `true` when it was the session's.
    // its own frame: never under the service's poll (the stack rule)
    #[inline(never)]
    pub fn on_channel(&mut self, host: &mut Host, port: &mut Uart, note: l2cap::Note) -> bool {
        match note {
            l2cap::Note::Opened { cid, psm: p, mtu } => {
                if Some(cid) == self.sdp {
                    self.have = 0;
                    self.ask_sdp(host, port, &[]);
                } else if p == psm::SDP {
                    self.asked = Some((cid, mtu));
                } else if p == psm::AVCTP {
                    // AVRCP: "playing" and its volume (the A50 stops the
                    // sound when a phone says nothing there, bta2dp-0006)
                    self.avctp = Some(cid);
                    self.remote = Remote::new();
                    if self.quirks & crate::quirk::NO_ABSOLUTE_VOLUME != 0 {
                        self.remote.refuse_absolute();
                    }
                    self.remote.playing(self.stage == Stage::Streaming);
                    let r = &mut self.remote;
                    r.begin(&mut |b| host.send_on(port, cid, b));
                } else if Some(cid) == self.media {
                    self.media_open(host, port, mtu);
                } else if p == psm::AVDTP {
                    match self.lead.opened(cid) {
                        Opened::Begin => {
                            self.source.begin(&mut |b| host.send_on(port, cid, b));
                        }
                        // the headset called in and leads (os-0038's A50)
                        Opened::Follow => {
                            self.sig = Some(cid);
                            self.avdtp = p;
                            self.stage = Stage::Agreeing;
                        }
                        Opened::Close => host.close(port, cid),
                        Opened::Media if self.media.is_none() && self.source.is_open() => {
                            self.media = Some(cid);
                            self.media_open(host, port, mtu);
                        }
                        Opened::Media => return false,
                    }
                } else {
                    return false;
                }
                true
            }
            l2cap::Note::Closed { cid } => {
                if self.asked.is_some_and(|(c, _)| c == cid) {
                    self.asked = None;
                    return true;
                }
                if self.avctp == Some(cid) {
                    self.avctp = None;
                    return true;
                }
                if Some(cid) == self.sig || Some(cid) == self.media {
                    self.end("its stream's channel closed");
                    return true;
                }
                false
            }
            l2cap::Note::Refused { psm: p, .. } => {
                if p == psm::SDP {
                    // (not once the headset leads: its record isn't needed)
                    if !self.lead.theirs() {
                        self.end("its records' channel refused");
                    }
                    return true;
                }
                if p == self.avdtp {
                    if self.source.is_open() {
                        self.end("the media channel refused");
                    } else if self.lead.refused() {
                        self.end("a channel refused, twice");
                    }
                    return true;
                }
                false
            }
        }
    }

    /// A frame on channel `cid` (`frame`; `room`: the caller's for SDP's
    /// pieces); `true` when it was the session's.
    // its own frame: never under the service's poll (the stack rule)
    #[inline(never)]
    pub fn on_data(
        &mut self,
        host: &mut Host,
        port: &mut Uart,
        cid: u16,
        frame: &[u8],
        room: &mut [u8],
        now: u32,
    ) -> bool {
        if let Some((c, mtu)) = self.asked
            && c == cid
        {
            // its lookup of us: our audio source's record, nothing else
            let mut rsp = [0u8; 300];
            if let Ok(n) = sdp::serve(frame, &sdp::SOUND, mtu, &mut rsp) {
                host.send_on(port, c, &rsp[..n]);
            }
            return true;
        }
        if Some(cid) == self.sdp {
            self.sdp_piece(host, port, frame, room, now);
            return true;
        }
        if Some(cid) == self.sig {
            let c = cid;
            // a command (message type 0): the headset's own move
            let its = frame.first().is_some_and(|b| b & 3 == 0);
            if its {
                self.lead.heard();
            }
            let note = self.source.input(frame, &mut |b| host.send_on(port, c, b));
            // it opened the stream: its media channel comes from it too
            if !(its && note == Av::MediaChannel) {
                self.on_avdtp(host, port, note, now);
            }
            return true;
        }
        if Some(cid) == self.avctp {
            let r = &mut self.remote;
            match r.input(frame, &mut |b| host.send_on(port, cid, b)) {
                // it keeps the volume (R764): set to the OS's, the stream
                // at full scale from here
                Rc::AbsoluteVolume => {
                    r.set_volume(rp_bt::avrcp::volume_of_level(self.volume), &mut |b| {
                        host.send_on(port, cid, b)
                    });
                }
                // its own wheel turned: the OS's slider follows
                Rc::Volume(v) => {
                    let level = rp_bt::avrcp::level_of_volume(v);
                    self.volume = level;
                    self.turned = Some(level);
                }
                // its own buttons: the OS's player answers them
                Rc::Key(k) => self.pressed = Some(k),
                _ => {}
            }
            return true;
        }
        Some(cid) == self.media
    }

    fn on_avdtp(&mut self, host: &mut Host, port: &mut Uart, note: Av, now: u32) {
        match note {
            Av::Configured(c) => self.sbc = Some(c),
            Av::MediaChannel => match host.open(port, self.link.unwrap_or(NO_LINK), self.avdtp) {
                Ok(c) => self.media = Some(c),
                Err(_) => self.end("the media channel refused"),
            },
            Av::Streaming => {
                self.start_at = None;
                self.stage = Stage::Streaming;
                self.since = now;
                self.remote.playing(true);
            }
            Av::Suspended => {
                // (the headset's own SUSPEND while a sound waits: started
                // again by the next tick)
                self.start_at = None;
                self.stage = Stage::Paused;
                self.since = now;
                self.remote.playing(false);
            }
            Av::Closed => self.end("the headset closed the stream"),
            Av::Failed => self.end("the stream wasn't agreed"),
            Av::Nothing => {}
        }
    }

    fn ask_sdp(&mut self, host: &mut Host, port: &mut Uart, cont: &[u8]) {
        let Some(c) = self.sdp else { return };
        self.tid = self.tid.wrapping_add(1);
        let mut req = [0u8; 40];
        if let Ok(n) = sdp::request(self.tid, sdp::uuid::AUDIO_SINK, 600, cont, &mut req) {
            host.send_on(port, c, &req[..n]);
        }
    }

    /// One SDP answer: kept in `room`, the next asked for, or the record
    /// read for AVDTP's PSM, SDP closed and AVDTP opened.
    fn sdp_piece(
        &mut self,
        host: &mut Host,
        port: &mut Uart,
        frame: &[u8],
        room: &mut [u8],
        now: u32,
    ) {
        // the headset leads already: its record isn't needed
        if self.lead.theirs() {
            if let Some(c) = self.sdp.take() {
                host.close(port, c);
            }
            return;
        }
        let mut cont = [0u8; 17];
        let cn = match sdp::response(frame, self.tid) {
            Ok((piece, c)) if piece.len() <= room.len() - self.have && c.len() <= cont.len() => {
                room[self.have..self.have + piece.len()].copy_from_slice(piece);
                self.have += piece.len();
                cont[..c.len()].copy_from_slice(c);
                c.len()
            }
            _ => {
                self.end("its SDP answer was malformed or too long");
                return;
            }
        };
        if cn > 0 {
            self.ask_sdp(host, port, &cont[..cn]);
            return;
        }
        let found = sdp::records(&room[..self.have]).find_map(sdp::psm);
        if let Some(c) = self.sdp.take() {
            host.close(port, c);
        }
        // R947 (kit c8a72c78: the A50 just paired, its records read with no
        // sink, the session ended in 0.8 s): AVDTP's PSM is fixed by the
        // A2DP spec (0x0019), so an answer naming none is tried on it; a
        // device with no sink refuses the channel and the session ends then
        match found.unwrap_or(psm::AVDTP) {
            p if p == psm::AVDTP => {
                self.avdtp = p;
                match host.open(port, self.link.unwrap_or(NO_LINK), p) {
                    Ok(c) => {
                        self.sig = Some(c);
                        self.lead.asked(c);
                        self.stage = Stage::Agreeing;
                        self.since = now;
                    }
                    Err(_) => self.end("AVDTP's channel refused"),
                }
            }
            _ => self.end("its sink names another PSM than AVDTP's"),
        }
    }

    /// The media channel open: the stream built for its `mtu`, then started.
    fn media_open(&mut self, host: &mut Host, port: &mut Uart, mtu: u16) {
        self.mtu = mtu;
        // built where it is kept, then set there: a builder's
        // chain moved it three times through this frame (the
        // stack rule, CI 2026-12-11)
        self.stream = self
            .sbc
            .as_ref()
            .and_then(|sbc| Stream::new(sbc, mtu, self.ssrc));
        let scms = self.source.scms_t();
        if let Some(st) = self.stream.as_mut() {
            st.set_piece(host.acl_max);
            if scms {
                st.set_scms_t();
            }
        }
        self.begin(Begin::Opened);
        if self.stream.is_none() {
            self.end("the agreed settings can't be encoded");
        } else if let Some(c) = self.sig {
            self.source.start(&mut |b| host.send_on(port, c, b));
        }
    }

    /// The set-up's clock, each pass: a headset that opened the channel and
    /// said nothing begun for, one that refused this side's asked once more.
    pub fn tick(&mut self, host: &mut Host, port: &mut Uart, now: u32) {
        self.clock = now;
        if self.starts.waiting() && matches!(self.stage, Stage::Paused | Stage::Streaming) {
            self.keep_started(host, port, now);
        }
        if self.stage != Stage::Agreeing {
            return;
        }
        match (self.lead.tick(now), self.sig) {
            (Due::Begin, Some(c)) => self.source.begin(&mut |b| host.send_on(port, c, b)),
            (Due::Ask, _) => match host.open(port, self.link.unwrap_or(NO_LINK), self.avdtp) {
                Ok(c) => {
                    self.sig = Some(c);
                    self.lead.asked(c);
                }
                Err(_) => self.end("AVDTP's channel refused"),
            },
            _ => {}
        }
    }

    /// Whether a chunk can be encoded and sent now: streaming, and the
    /// radio has room for a packet ([`PIECES`]).
    #[must_use]
    pub fn can_take(&self, host: &Host) -> bool {
        self.room_for(host) && self.probe.is_none()
    }

    /// R878: the silent measure is running (the music's clock held).
    #[must_use]
    pub const fn probing(&self) -> bool {
        self.probe.is_some()
    }

    /// The stream running and the radio with room for a packet.
    fn room_for(&self, host: &Host) -> bool {
        self.stage == Stage::Streaming
            && self.stream.is_some()
            && host.awake()
            && host.room.free() >= host.reserve.saturating_add(PIECES)
    }

    /// R878: while the stream starts, silence at the top level as fast as
    /// the radio takes it, for [`PROBE_MS`]; then the level the pieces
    /// it freed fit, before the first note (a change in silence is not
    /// heard). True while it runs (the music waits).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn probe_pass(&mut self, host: &mut Host, port: &mut Uart, ms: u32) -> bool {
        let Some((at, was)) = self.probe else {
            return false;
        };
        if at == 0 {
            // timed from the stream's first room
            if self.room_for(host) {
                self.probe = Some((ms | 1, host.freed));
            }
        } else if ms.wrapping_sub(at) >= PROBE_MS {
            self.probe = None;
            let again = self.starts.measured(self.busy, ms);
            self.measured = Some((host.freed.wrapping_sub(was), ms.wrapping_sub(at)));
            if let Some(st) = self.stream.as_mut() {
                let (lo, hi) = st.range();
                let b = rp_bt::a2dp::level::probed(
                    host.freed.wrapping_sub(was),
                    ms.wrapping_sub(at),
                    lo,
                    hi,
                );
                // (measured again: only ever up from what the plays since
                // taught, which come down by themselves when they lag)
                let kept = if self.busy {
                    &mut self.kept_busy
                } else {
                    &mut self.kept
                };
                let b = if again { b.max(kept.0) } else { b };
                st.hold_bitpool(b);
                // R1032 (today-0242): the probe's level is where the play
                // is held, so a climb stops there; held at the probe's top
                // (53), the song climbed 26 to 34 and fell to the floor
                (self.level_at, self.low, self.held) = (b, b, b);
                kept.0 = b;
                self.why_level = "probed at the start";
            }
            return false;
        }
        while self.room_for(host) {
            self.take(host, port, &SILENCE);
        }
        true
    }

    /// `pcm` (interleaved stereo at the agreed rate) encoded and its full
    /// packets sent. The caller checks [`Sink::can_take`] first, so the
    /// host's sends find their buffers free.
    // its own frame: never under the service's poll (the stack rule)
    #[inline(never)]
    pub fn take(&mut self, host: &mut Host, port: &mut Uart, pcm: &[i16]) {
        let (Some(st), Some(c)) = (self.stream.as_mut(), self.media) else {
            return;
        };
        let sent = &mut self.steer;
        st.push(pcm, &mut |b| {
            if host.try_send_on(port, c, b) {
                sent.sent(b.len());
            } else {
                // the radio filled between the check and the send: this
                // packet is dropped, counted by the host's unsent
                host.unsent = host.unsent.saturating_add(1);
            }
        });
    }

    /// The radio's freed buffers and the time, for the stream's level
    /// steering (`rp_bt::a2dp::Steer`).
    pub fn completed(&mut self, n: u16, ms: u32) {
        if let Some(st) = self.stream.as_mut() {
            st.completed(n, ms);
        }
    }

    /// `what` begins: the learned level taken, and measured first, as
    /// [`rp_bt::a2dp::level::Starts`] says.
    fn begin(&mut self, what: Begin) {
        let paused = self.stage == Stage::Paused;
        if let Some(measure) = self.starts.begin(what, paused, self.busy, self.clock) {
            self.hold_level(measure);
        }
    }

    /// The stream started again after a pause (a sound to play, `music` or
    /// a chime): from
    /// here until [`Sink::pause`] the stream is kept started and the link
    /// awake ([`Sink::tick`]), whatever the headset answered.
    pub fn resume(&mut self, host: &mut Host, port: &mut Uart, music: bool) {
        if !matches!(self.stage, Stage::Paused | Stage::Streaming) {
            return;
        }
        // the level learned from the last plays, between sounds
        self.begin(if music { Begin::Music } else { Begin::Chime });
        let now = self.clock;
        self.keep_started(host, port, now);
    }

    /// A sound waits: the link awake (R745; also when the stream already
    /// runs, as one the headset started itself while the link dozed: the
    /// sends had waited for an awake link for ever), and a paused stream's
    /// START sent, again each [`rp_bt::avdtp::START_RETRY_MS`] it stays unanswered.
    fn keep_started(&mut self, host: &mut Host, port: &mut Uart, now: u32) {
        host.wake(port);
        if self.stage != Stage::Paused || self.source.is_streaming() {
            return;
        }
        let Some(c) = self.sig else { return };
        let Some(again) = rp_bt::avdtp::start_due(self.start_at, now) else {
            return;
        };
        self.restarts = self.restarts.saturating_add(u16::from(again));
        self.start_at = Some(now);
        // every fourth try after three refused: SUSPEND first, so a
        // headset that thinks the stream still runs comes back to open
        // (R850, today-0164: 629 STARTs refused after a game); at once
        // after a START refused as BAD_STATE (R1021, today-0240: the game
        // gave up at 1.5 s, three refusals in, before the fourth try)
        if again && (self.restarts % 4 == 3 || self.source.start_refused_as_bad_state()) {
            self.source.resync(&mut |b| host.send_on(port, c, b));
        } else {
            self.source.start(&mut |b| host.send_on(port, c, b));
        }
    }

    /// Whether a sound waits for the stream (for tests and the log).
    #[must_use]
    pub const fn wants(&self) -> bool {
        self.starts.waiting()
    }

    /// The headset's refusals of START and SUSPEND (for the run's log).
    #[must_use]
    pub const fn refusals(&self) -> u16 {
        self.source.refusals
    }

    /// The headset's error code on its last refused START or SUSPEND.
    #[must_use]
    pub const fn refused_why(&self) -> u8 {
        self.source.refused_why
    }

    /// The stream paused (nothing to play for a while: the headset's own
    /// power saving), what is left in the packer sent first.
    pub fn pause(&mut self, host: &mut Host, port: &mut Uart) {
        self.starts.paused();
        self.start_at = None;
        if self.stage != Stage::Streaming {
            return;
        }
        if let (Some(st), Some(m)) = (self.stream.as_mut(), self.media) {
            st.flush(&mut |b| {
                let _ = host.try_send_on(port, m, b);
            });
        }
        if let Some(c) = self.sig {
            self.source.suspend(&mut |b| host.send_on(port, c, b));
        }
        // nothing to play for a while: the radio may sleep (R745)
        host.doze(port);
    }

    /// The running stream for Game Mode's game (M7b): `None` unless it
    /// streams now with every part known. The OS stops sending while the
    /// game holds it.
    #[must_use]
    pub fn hand_out(&self, host: &Host) -> Option<rp_bt::handover::Handed> {
        if self.stage != Stage::Streaming {
            return None;
        }
        let (st, sbc, media, sig) = (self.stream.as_ref()?, self.sbc?, self.media?, self.sig?);
        let (handle, remote) = host.remote(media)?;
        let (seq, stamp) = st.rtp();
        Some(rp_bt::handover::Handed {
            handle,
            media: (remote, media),
            sig,
            mtu: self.mtu,
            acl_max: u16::try_from(host.acl_max).ok()?,
            credits: host.room.free(),
            reserve: host.reserve,
            sbc,
            bitpool: st.bitpool(),
            scms_t: self.source.scms_t(),
            ssrc: self.ssrc,
            seq,
            stamp,
            stop: None,
            play: None,
        })
    }

    /// The stream back from the game: RTP carries on from its numbers,
    /// the radio's buffers as the game left them. Its stop, if any: the
    /// link gone (the session over, the host's link let go), or the
    /// headset's signal that the game's pump saw and couldn't answer (the
    /// stream closed, so the headset and this session agree again; the
    /// next sound pages it).
    pub fn hand_back(&mut self, host: &mut Host, port: &mut Uart, back: &rp_bt::handover::Handed) {
        host.room.back_from_game(back.credits, back.handle);
        if let Some(st) = self.stream.as_mut() {
            st.set_rtp((back.seq, back.stamp));
        }
        match back.stop {
            None => {}
            Some(rp_bt::handover::Stop::Gone) => {
                host.dropped(back.handle);
                self.end("its link went during a game");
            }
            Some(rp_bt::handover::Stop::Asked | rp_bt::handover::Stop::Line) => {
                self.close(host, port);
                self.why = "its signal came during a game: closed to agree again";
            }
        }
    }

    /// The stream closed and the link let go (the OS turning the sound
    /// back to the speaker, or the radio going off).
    pub fn close(&mut self, host: &mut Host, port: &mut Uart) {
        if let Some(c) = self.sig {
            self.source.close(&mut |b| host.send_on(port, c, b));
        }
        self.end("closed by the OS");
    }
}
