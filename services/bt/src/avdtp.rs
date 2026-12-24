//! A2DP's signalling (AVDTP 1.3), this side the audio source: finding a
//! headset's sink, agreeing SBC's settings, opening and starting the
//! stream; and answering a headset that starts it the other way. Or this
//! side the sink ([`Source::sink`], R786: the X51v as a phone's speaker):
//! answering the phone's discovery as an audio sink, taking its
//! configuration inside what `rp-sbc`'s decoder plays, reporting the
//! delay the receive path holds, or finding the phone's source when the
//! X51v reconnects to it. No
//! allocation and no I/O: packets come in whole on the signalling channel
//! and go out through the caller's `send`; the media channel (a second
//! L2CAP channel on the same PSM) is the caller's to open when told.
//!
//! Rule 0. A fixed configuration (one bitpool for the whole stream) is
//! what most sources agree, so a busy air either breaks up the sound or
//! is avoided by a low bitpool all the time. SBC carries its bitpool in
//! every frame and a sink must play any bitpool inside the agreed range,
//! so ours agrees a range: ADR-0033 R5's high quality (53) at the top,
//! the sink's own minimum at the bottom, and the encoder may step down
//! frame by frame while Wi-Fi shares the air and back up after, with no
//! renegotiation. 44.1 kHz only (ADR-0032: no rate conversion); joint
//! stereo, 16 blocks, 8 subbands and SNR allocation where the sink has
//! them, each settled from the sink's capability bits. SNR allocation, not
//! loudness: sources by tradition take loudness (Android, BlueZ), but on
//! a real song through an independent decoder `tools/sbc/quality.py`'s
//! noise-to-mask ratio at bitpool 28 is 0.71 dB with SNR against 2.15
//! with loudness (audible noise 18.8% against 23.8%), and every sink must
//! take both (A2DP's SBC: both allocations mandatory for a sink).

/// Signals (AVDTP's signal identifiers).
pub mod sig {
    /// Find the other side's stream end points.
    pub const DISCOVER: u8 = 0x01;
    /// An end point's capabilities.
    pub const GET_CAPABILITIES: u8 = 0x02;
    /// Configure a stream.
    pub const SET_CONFIGURATION: u8 = 0x03;
    /// Read a stream's configuration.
    pub const GET_CONFIGURATION: u8 = 0x04;
    /// Change a configured stream.
    pub const RECONFIGURE: u8 = 0x05;
    /// Open the configured stream (the media channel follows).
    pub const OPEN: u8 = 0x06;
    /// Start streaming.
    pub const START: u8 = 0x07;
    /// Close the stream.
    pub const CLOSE: u8 = 0x08;
    /// Pause streaming.
    pub const SUSPEND: u8 = 0x09;
    /// Drop the stream at once.
    pub const ABORT: u8 = 0x0A;
    /// Content protection's exchange.
    pub const SECURITY_CONTROL: u8 = 0x0B;
    /// Capabilities, AVDTP 1.3's extended categories too.
    pub const GET_ALL_CAPABILITIES: u8 = 0x0C;
    /// The sink's delay.
    pub const DELAY_REPORT: u8 = 0x0D;
}

/// Error codes this side sends.
pub mod err {
    /// A malformed header.
    pub const BAD_HEADER_FORMAT: u8 = 0x01;
    /// A length that doesn't fit.
    pub const BAD_LENGTH: u8 = 0x11;
    /// No such end point.
    pub const BAD_ACP_SEID: u8 = 0x12;
    /// The end point is in use.
    pub const SEP_IN_USE: u8 = 0x13;
    /// An unknown service category.
    pub const BAD_SERV_CATEGORY: u8 = 0x17;
    /// A command not supported.
    pub const NOT_SUPPORTED_COMMAND: u8 = 0x19;
    /// Capabilities this end point doesn't have.
    pub const INVALID_CAPABILITIES: u8 = 0x1A;
    /// Not now.
    pub const BAD_STATE: u8 = 0x31;
    /// A2DP: a configuration this side can't play.
    pub const UNSUPPORTED_CONFIGURATION: u8 = 0x29;
}

/// Message types (header bits 1-0).
mod msg {
    pub const COMMAND: u8 = 0;
    pub const GENERAL_REJECT: u8 = 1;
    pub const ACCEPT: u8 = 2;
    pub const REJECT: u8 = 3;
}

/// Service categories.
mod cat {
    pub const MEDIA_TRANSPORT: u8 = 0x01;
    pub const CONTENT_PROTECTION: u8 = 0x04;
    pub const MEDIA_CODEC: u8 = 0x07;
    pub const DELAY_REPORTING: u8 = 0x08;
}

/// This side's one end point.
pub const OUR_SEID: u8 = 1;

/// Which end of the stream this side is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// The audio comes from here (a headset or speaker plays it).
    Source,
    /// The audio plays here (a phone sends it).
    Sink,
}
/// The bitpool at the top of the agreed range (ADR-0033 R5).
pub const HIGH_BITPOOL: u8 = 53;

/// SBC's settings, as A2DP's codec information carries them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sbc {
    /// Sampling frequencies (0x80 16k, 0x40 32k, 0x20 44.1k, 0x10 48k) and
    /// channel modes (8 mono, 4 dual, 2 stereo, 1 joint stereo).
    pub freq_mode: u8,
    /// Block lengths (0x80 4 ... 0x10 16), subbands (8: 4, 4: 8) and
    /// allocation (2 SNR, 1 loudness).
    pub blocks_bands: u8,
    /// The bitpool's range.
    pub min: u8,
    /// Its top.
    pub max: u8,
}

/// What this side can encode (`rp-sbc`): 44.1 kHz, every channel mode,
/// every block length, 8 subbands, both allocations, bitpool 2-53.
pub const OUR_SBC: Sbc = Sbc {
    freq_mode: 0x20 | 0x0F,
    blocks_bands: 0xF7,
    min: 2,
    max: HIGH_BITPOOL,
};

/// What this side can decode as a sink (`rp-sbc`'s decoder): 44.1 and
/// 48 kHz (both mandatory for an A2DP sink), every channel mode, every
/// block length, 4 and 8 subbands (both mandatory too), both allocations;
/// the bitpool from 2 to the
/// top the caller sets ([`Source::set_sink_max`], [`HIGH_BITPOOL`] until
/// then: above it nothing is audible, and the BRF6150's basic-rate air is
/// shared with Wi-Fi).
pub const OUR_SINK_SBC: Sbc = Sbc {
    freq_mode: 0x30 | 0x0F,
    blocks_bands: 0xFF,
    min: 2,
    max: HIGH_BITPOOL,
};

impl Sbc {
    /// Read from a codec element's value (media type, codec type, four
    /// bytes); `None` if it isn't audio SBC.
    #[must_use]
    pub fn read(v: &[u8]) -> Option<Self> {
        match v {
            [0x00, 0x00, a, b, min, max] => Some(Self {
                freq_mode: *a,
                blocks_bands: *b,
                min: *min,
                max: *max,
            }),
            _ => None,
        }
    }

    /// The best single configuration both `self` (the sink's) and this
    /// side can do: 44.1 kHz, then the best mode, blocks, subbands and
    /// allocation; the bitpool range where both overlap. `None` if none.
    #[must_use]
    pub fn choose(&self) -> Option<Self> {
        self.choose_in(&MODES)
    }

    /// [`Self::choose`] with the channel modes tried in `modes`' order
    /// (A2DP's bits: 1 joint stereo, 2 stereo, 4 dual, 8 mono).
    #[must_use]
    pub fn choose_in(&self, modes: &[u8]) -> Option<Self> {
        self.choose_from(&OUR_SBC, modes)
    }

    /// The best single configuration both `self` (the other side's) and
    /// `ours` can do, channel modes in `modes`' order, 44.1 kHz before 48.
    #[must_use]
    pub fn choose_from(&self, ours: &Self, modes: &[u8]) -> Option<Self> {
        let pick = |have: u8, order: &[u8]| order.iter().copied().find(|b| have & b != 0);
        let rate = pick(self.freq_mode & ours.freq_mode & 0xF0, &[0x20, 0x10])?;
        let mode = pick(self.freq_mode & 0x0F, modes)?;
        let blocks = pick(self.blocks_bands & 0xF0, &[0x10, 0x20, 0x40, 0x80])?;
        // 8 subbands: every A2DP sink takes them, and `rp-sbc` encodes
        // only those.
        let bands = pick(self.blocks_bands & ours.blocks_bands & 0x0C, &[0x04, 0x08])?;
        let alloc = pick(self.blocks_bands & 0x03, &[0x02, 0x01])?;
        let min = self.min.max(ours.min);
        let max = self.max.min(ours.max);
        if min > max || self.min < 2 || self.max > 250 {
            return None;
        }
        Some(Self {
            freq_mode: rate | mode,
            blocks_bands: blocks | bands | alloc,
            min,
            max,
        })
    }

    /// Whether this is one configuration this side can play: one bit in
    /// each field, inside what this side has.
    #[must_use]
    pub fn playable(&self) -> bool {
        self.playable_by(&OUR_SBC)
    }

    /// Whether this is one configuration inside `ours`: one bit in each
    /// field, each a bit `ours` has, the bitpool range inside its.
    #[must_use]
    pub fn playable_by(&self, ours: &Self) -> bool {
        let one = |v: u8| v.count_ones() == 1;
        one(self.freq_mode & 0xF0)
            && self.freq_mode & 0xF0 & ours.freq_mode != 0
            && one(self.freq_mode & 0x0F)
            && one(self.blocks_bands & 0xF0)
            && one(self.blocks_bands & 0x0C)
            && self.blocks_bands & 0x0C & ours.blocks_bands != 0
            && one(self.blocks_bands & 0x03)
            && self.min >= ours.min
            && self.min <= self.max
            && self.max <= ours.max
    }

    fn bytes(&self) -> [u8; 6] {
        [
            0x00,
            0x00,
            self.freq_mode,
            self.blocks_bands,
            self.min,
            self.max,
        ]
    }
}

/// Where the stream is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Nothing agreed.
    Idle,
    /// Settings agreed.
    Configured,
    /// Open: the media channel is up (or opening).
    Open,
    /// Streaming.
    Streaming,
}

/// What a packet meant to the caller.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Nothing new.
    Nothing,
    /// Settings agreed.
    Configured(Sbc),
    /// Open the media channel now (this side opened the stream), or
    /// expect the headset's (it did).
    MediaChannel,
    /// Stream: encode at the agreed settings.
    Streaming,
    /// Pause the encoder.
    Suspended,
    /// The stream ended.
    Closed,
    /// The headset has no sink this side can play to, or refused.
    Failed,
}

/// The channel modes, best first: joint stereo, stereo, dual, mono.
pub const MODES: [u8; 4] = [1, 2, 4, 8];

/// What an AVDTP channel that opened is ([`Lead::opened`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opened {
    /// The signalling channel, this side's: begin.
    Begin,
    /// The signalling channel, the headset's: let it lead.
    Follow,
    /// This side's, late: the headset's is in use, close this one.
    Close,
    /// After the signalling channel: the media channel, the headset's.
    Media,
}

/// What [`Lead::tick`] asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Due {
    /// Nothing yet.
    Nothing,
    /// The headset opened the channel and said nothing: begin.
    Begin,
    /// It refused this side's channel and opened none: ask once more.
    Ask,
}

/// Who leads the stream's set-up: one signalling channel a link (AVDTP 1.3
/// 5.4.6), the first to open, whoever asked for it. os-0038: the owner's
/// A50 called in by itself and opened its own; this side ignored that, asked
/// for a second, was refused and gave the headset up.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Lead {
    asked: Option<u16>,
    open: bool,
    theirs: bool,
    refused: bool,
    wait: bool,
    since: Option<u32>,
}

/// How long a headset that opened the channel (or refused this side's) may
/// take to lead, ms.
pub const LEAD_MS: u32 = 1_500;

impl Lead {
    /// Nobody yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            asked: None,
            open: false,
            theirs: false,
            refused: false,
            wait: false,
            since: None,
        }
    }

    /// This side asked for the signalling channel, its `cid`.
    pub fn asked(&mut self, cid: u16) {
        self.asked = Some(cid);
    }

    /// Whether the headset's channel is the one in use.
    #[must_use]
    pub const fn theirs(&self) -> bool {
        self.theirs
    }

    /// An AVDTP channel opened (not this side's media channel).
    pub fn opened(&mut self, cid: u16) -> Opened {
        let ours = self.asked == Some(cid);
        if ours {
            self.asked = None;
        }
        match (ours, self.open) {
            (true, true) => Opened::Close,
            (false, true) => Opened::Media,
            (ours, false) => {
                (self.open, self.theirs, self.wait) = (true, !ours, !ours);
                self.since = None;
                if ours { Opened::Begin } else { Opened::Follow }
            }
        }
    }

    /// The headset refused this side's signalling channel: `true` when that
    /// ends it (the second time, with none of its own open).
    pub fn refused(&mut self) -> bool {
        self.asked = None;
        if self.open {
            return false;
        }
        (self.wait, self.since) = (true, None);
        core::mem::replace(&mut self.refused, true)
    }

    /// A command came from the headset: it leads.
    pub fn heard(&mut self) {
        self.wait = false;
    }

    /// The time now.
    pub fn tick(&mut self, now: u32) -> Due {
        if !self.wait {
            return Due::Nothing;
        }
        let since = *self.since.get_or_insert(now);
        if now.wrapping_sub(since) < LEAD_MS {
            return Due::Nothing;
        }
        self.wait = false;
        if self.open { Due::Begin } else { Due::Ask }
    }
}

/// One headset's signalling channel.
#[derive(Clone, Debug)]
pub struct Source {
    role: Role,
    /// What this end point can do ([`OUR_SBC`] or [`OUR_SINK_SBC`], the
    /// sink's top bitpool as set).
    have: Sbc,
    /// A sink's delay, tenths of a millisecond: reported to the source
    /// once configured (when it took delay reporting) and on each change.
    my_delay: u16,
    /// The source configured delay reporting.
    reports: bool,
    state: State,
    /// The channel modes tried, best first ([`MODES`] unless a test asks).
    modes: &'static [u8],
    /// SCMS-T content protection asked for (the sink offered it).
    scms_t: bool,
    /// The headset's sink end point, when known.
    remote: Option<u8>,
    config: Option<Sbc>,
    /// The label of the command waiting for its answer, and its signal.
    waiting: Option<(u8, u8)>,
    label: u8,
    /// Sinks heard in DISCOVER still to ask about.
    sinks: [u8; 4],
    n_sinks: usize,
    /// The sink's last delay report, in tenths of a millisecond.
    delay: Option<u16>,
    /// STARTs and SUSPENDs the headset refused (each one tried again by
    /// the caller's clock, never left as a stream that never starts).
    pub refusals: u16,
    /// The headset's error code on its last refused START or SUSPEND.
    pub refused_why: u8,
    /// R1021: the signal the headset refused last (START or SUSPEND).
    pub refused_sig: u8,
}

impl Source {
    /// R1021 (today-0240): the headset refused a START as BAD_STATE, so it
    /// holds the stream as started or suspended where this side has it
    /// open: the next try is the SUSPEND that brings both ends back to
    /// open ([`Source::resync`]), not three more STARTs first. A game
    /// waits 1.5 s for its stream; the fourth try came after it gave up.
    #[must_use]
    pub const fn start_refused_as_bad_state(&self) -> bool {
        self.refused_sig == sig::START && self.refused_why == err::BAD_STATE
    }
}

impl Default for Source {
    fn default() -> Self {
        Self::new()
    }
}

fn packet(send: &mut dyn FnMut(&[u8]), label: u8, kind: u8, signal: u8, body: &[u8]) {
    let mut b = [0u8; 48];
    b[0] = label << 4 | kind;
    b[1] = signal;
    let n = body.len().min(46);
    b[2..2 + n].copy_from_slice(&body[..n]);
    send(&b[..2 + n]);
}

impl Source {
    /// Nothing agreed yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            role: Role::Source,
            have: OUR_SBC,
            my_delay: 0,
            reports: false,
            state: State::Idle,
            modes: &MODES,
            scms_t: false,
            delay: None,
            remote: None,
            config: None,
            refusals: 0,
            refused_why: 0,
            refused_sig: 0,
            waiting: None,
            label: 0,
            sinks: [0; 4],
            n_sinks: 0,
        }
    }

    /// The sink side: the X51v as the phone's speaker (R786). Its delay
    /// starts at 150 ms (the receive path's first jitter buffer) until
    /// [`Self::set_delay_ms`].
    #[must_use]
    pub const fn sink() -> Self {
        let mut s = Self::new();
        s.role = Role::Sink;
        s.have = OUR_SINK_SBC;
        s.my_delay = 1500;
        s
    }

    /// Which end this side is.
    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }

    /// The sink's top bitpool (from 2 to 250): what the air, measured,
    /// carries; a configuration already agreed is kept.
    pub fn set_sink_max(&mut self, max: u8) {
        if self.role == Role::Sink {
            self.have.max = max.clamp(2, 250);
        }
    }

    /// The sink's delay (what the receive path holds before playing), in
    /// milliseconds: reported to the source at once when it took delay
    /// reporting and the stream is configured.
    pub fn set_delay_ms(&mut self, ms: u16, send: &mut dyn FnMut(&[u8])) {
        let d = ms.saturating_mul(10);
        if self.role != Role::Sink || d == self.my_delay {
            return;
        }
        self.my_delay = d;
        self.report_delay(send);
    }

    /// A sink's DELAY_REPORT, when the source took it and a stream is set.
    fn report_delay(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (Role::Sink, true, Some(r), false) = (
            self.role,
            self.reports,
            self.remote,
            self.state == State::Idle,
        ) {
            let [hi, lo] = self.my_delay.to_be_bytes();
            self.command(sig::DELAY_REPORT, &[r << 2, hi, lo], send);
        }
    }

    /// The channel modes to try, best first (a test's choice: the A50 and
    /// joint stereo, bta2dp-0010).
    pub fn prefer_modes(&mut self, modes: &'static [u8]) {
        self.modes = modes;
    }

    /// Where the stream is.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// Whether SCMS-T content protection was asked for.
    #[must_use]
    pub fn scms_t(&self) -> bool {
        self.scms_t
    }

    /// The sink's delay as it last reported it (AVDTP 1.3's
    /// DELAY_REPORT), in milliseconds: how much audio it holds before
    /// playing, so how late a packet may come before it runs dry.
    #[must_use]
    pub fn sink_delay_ms(&self) -> Option<u16> {
        self.delay.map(|d| d / 10)
    }

    /// The agreed settings, once configured.
    #[must_use]
    pub fn config(&self) -> Option<Sbc> {
        self.config
    }

    fn command(&mut self, signal: u8, body: &[u8], send: &mut dyn FnMut(&[u8])) {
        self.label = (self.label + 1) & 0x0F;
        self.waiting = Some((self.label, signal));
        packet(send, self.label, msg::COMMAND, signal, body);
    }

    /// Begins (this side connected): DISCOVER.
    pub fn begin(&mut self, send: &mut dyn FnMut(&[u8])) {
        self.command(sig::DISCOVER, &[], send);
    }

    /// Whether the stream is open and waits for its media channel.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.state == State::Open
    }

    /// Starts streaming (once open).
    pub fn start(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Open, Some(r)) = (self.state, self.remote) {
            self.command(sig::START, &[r << 2], send);
        }
    }

    /// Whether the stream runs (the headset accepted a START, or asked
    /// for one itself).
    #[must_use]
    pub fn is_streaming(&self) -> bool {
        self.state == State::Streaming
    }

    /// Pauses streaming.
    pub fn suspend(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Streaming, Some(r)) = (self.state, self.remote) {
            self.command(sig::SUSPEND, &[r << 2], send);
        }
    }

    /// A SUSPEND sent whatever this side thinks, the stream open (R850,
    /// today-0164: the A50 refused 629 STARTs in a row after a game's
    /// handover; a headset that thinks its stream still runs refuses a
    /// START, so SUSPEND first brings both ends back to open).
    pub fn resync(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Open | State::Streaming, Some(r)) = (self.state, self.remote) {
            self.command(sig::SUSPEND, &[r << 2], send);
        }
    }

    /// Ends the stream.
    pub fn close(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Open | State::Streaming, Some(r)) = (self.state, self.remote) {
            self.command(sig::CLOSE, &[r << 2], send);
        }
    }

    /// A packet from the headset.
    pub fn input(&mut self, p: &[u8], send: &mut dyn FnMut(&[u8])) -> Note {
        if p.len() < 2 {
            return Note::Nothing;
        }
        let label = p[0] >> 4;
        let kind = p[0] & 3;
        if (p[0] >> 2) & 3 != 0 {
            // Fragmented: never needed at these sizes, not taken.
            if kind == msg::COMMAND {
                packet(send, label, msg::GENERAL_REJECT, p[1] & 0x3F, &[]);
            }
            return Note::Nothing;
        }
        let signal = p[1] & 0x3F;
        let body = &p[2..];
        if kind == msg::COMMAND {
            return self.answer(label, signal, body, send);
        }
        if self.waiting != Some((label, signal)) {
            return Note::Nothing;
        }
        self.waiting = None;
        if kind != msg::ACCEPT {
            self.refused_why = body.last().copied().unwrap_or(0);
            self.refused_sig = signal;
            return self.refused(signal, send);
        }
        match signal {
            sig::DISCOVER => {
                self.n_sinks = 0;
                // the other end: a sink (TSEP 1) for a source, a source
                // (TSEP 0) for a sink
                let want = if self.role == Role::Sink { 0 } else { 8 };
                for e in body.as_chunks::<2>().0 {
                    let (seid, in_use) = (e[0] >> 2, e[0] & 2 != 0);
                    // audio (media type 0), the wanted end
                    if !in_use
                        && e[1] >> 4 == 0
                        && e[1] & 8 == want
                        && self.n_sinks < self.sinks.len()
                    {
                        self.sinks[self.n_sinks] = seid;
                        self.n_sinks += 1;
                    }
                }
                self.next_sink(send)
            }
            sig::GET_CAPABILITIES | sig::GET_ALL_CAPABILITIES => {
                let (modes, have) = (self.modes, self.have);
                let read = caps(body);
                let chosen = read
                    .and_then(|c| c.1)
                    .and_then(|c| c.choose_from(&have, modes));
                // delay reporting where the sink offers it (AVDTP 1.3, as
                // Android's and Widcomm's Broadcom stack configure it)
                let delay = offers(body, cat::DELAY_REPORTING);
                // SCMS-T where the sink offers it (Android's source turns
                // it on; the A50 offers it, bta2dp-0015)
                let scms_t = offers_scms_t(body);
                match (chosen, self.remote) {
                    (Some(c), Some(r)) => {
                        self.config = Some(c);
                        let mut b = [0u8; 18];
                        b[0] = r << 2;
                        b[1] = OUR_SEID << 2;
                        b[2] = cat::MEDIA_TRANSPORT;
                        b[3] = 0;
                        b[4] = cat::MEDIA_CODEC;
                        b[5] = 6;
                        b[6..12].copy_from_slice(&c.bytes());
                        let mut n = 12;
                        if scms_t {
                            b[n..n + 4].copy_from_slice(&[cat::CONTENT_PROTECTION, 2, 0x02, 0x00]);
                            n += 4;
                        }
                        if delay {
                            b[n] = cat::DELAY_REPORTING;
                            b[n + 1] = 0;
                            n += 2;
                        }
                        self.scms_t = scms_t;
                        self.reports = delay;
                        self.command(sig::SET_CONFIGURATION, &b[..n], send);
                        Note::Nothing
                    }
                    _ => self.next_sink(send),
                }
            }
            sig::SET_CONFIGURATION => {
                self.state = State::Configured;
                let r = self.remote.unwrap_or(0);
                // a sink's first delay report waits for OPEN's answer (one
                // command at a time from this side)
                self.command(sig::OPEN, &[r << 2], send);
                self.config.map_or(Note::Nothing, Note::Configured)
            }
            sig::OPEN => {
                self.state = State::Open;
                self.report_delay(send);
                Note::MediaChannel
            }
            sig::START => {
                self.state = State::Streaming;
                Note::Streaming
            }
            sig::SUSPEND => {
                self.state = State::Open;
                Note::Suspended
            }
            sig::CLOSE | sig::ABORT => self.reset(),
            _ => Note::Nothing,
        }
    }

    /// The next sink found by DISCOVER, or none left.
    fn next_sink(&mut self, send: &mut dyn FnMut(&[u8])) -> Note {
        if self.n_sinks == 0 {
            self.remote = None;
            return Note::Failed;
        }
        self.n_sinks -= 1;
        let s = self.sinks[self.n_sinks];
        self.remote = Some(s);
        // AVDTP 1.3's GET_ALL_CAPABILITIES (delay reporting among them);
        // a sink refusing it is asked GET_CAPABILITIES
        self.command(sig::GET_ALL_CAPABILITIES, &[s << 2], send);
        Note::Nothing
    }

    fn refused(&mut self, signal: u8, send: &mut dyn FnMut(&[u8])) -> Note {
        match signal {
            sig::GET_ALL_CAPABILITIES if self.state == State::Idle => {
                let s = self.remote.unwrap_or(0);
                self.command(sig::GET_CAPABILITIES, &[s << 2], send);
                Note::Nothing
            }
            sig::GET_CAPABILITIES | sig::SET_CONFIGURATION if self.state == State::Idle => {
                self.next_sink(send)
            }
            sig::START | sig::SUSPEND => {
                self.refusals = self.refusals.saturating_add(1);
                Note::Nothing
            }
            _ => {
                self.reset();
                Note::Failed
            }
        }
    }

    fn reset(&mut self) -> Note {
        let was = self.state;
        self.state = State::Idle;
        self.config = None;
        self.remote = None;
        self.reports = false;
        self.scms_t = false;
        if was == State::Idle {
            Note::Nothing
        } else {
            Note::Closed
        }
    }

    /// A command from the headset.
    fn answer(&mut self, label: u8, signal: u8, b: &[u8], send: &mut dyn FnMut(&[u8])) -> Note {
        let accept = |send: &mut dyn FnMut(&[u8]), body: &[u8]| {
            packet(send, label, msg::ACCEPT, signal, body)
        };
        let reject = |send: &mut dyn FnMut(&[u8]), body: &[u8]| {
            packet(send, label, msg::REJECT, signal, body)
        };
        let ours = b.first().is_some_and(|&s| s >> 2 == OUR_SEID);
        match signal {
            sig::DISCOVER => {
                // One audio end point (a source, or a sink: TSEP 1), in use
                // once configured.
                let used = u8::from(self.state != State::Idle) << 1;
                let tsep = if self.role == Role::Sink { 0x08 } else { 0x00 };
                accept(send, &[OUR_SEID << 2 | used, tsep]);
                Note::Nothing
            }
            sig::GET_CAPABILITIES | sig::GET_ALL_CAPABILITIES => {
                if b.len() != 1 {
                    reject(send, &[err::BAD_LENGTH]);
                } else if !ours {
                    reject(send, &[err::BAD_ACP_SEID]);
                } else {
                    let s = self.have.bytes();
                    let c = [
                        cat::MEDIA_TRANSPORT,
                        0,
                        cat::MEDIA_CODEC,
                        6,
                        s[0],
                        s[1],
                        s[2],
                        s[3],
                        s[4],
                        s[5],
                        cat::DELAY_REPORTING,
                        0,
                    ];
                    // a sink reports its delay (AVDTP 1.3: in the full list
                    // only; the basic one stays 1.2's), so the phone holds
                    // its video back by the X51v's jitter buffer
                    let n = if self.role == Role::Sink && signal == sig::GET_ALL_CAPABILITIES {
                        12
                    } else {
                        10
                    };
                    accept(send, &c[..n]);
                }
                Note::Nothing
            }
            sig::SET_CONFIGURATION => {
                if b.len() < 2 {
                    reject(send, &[0, err::BAD_LENGTH]);
                    return Note::Nothing;
                }
                if !ours {
                    reject(send, &[0, err::BAD_ACP_SEID]);
                    return Note::Nothing;
                }
                if self.state != State::Idle {
                    reject(send, &[0, err::SEP_IN_USE]);
                    return Note::Nothing;
                }
                match caps(&b[2..]) {
                    None => {
                        reject(send, &[0, err::BAD_LENGTH]);
                        Note::Nothing
                    }
                    Some((false, _)) => {
                        reject(send, &[cat::MEDIA_TRANSPORT, err::BAD_SERV_CATEGORY]);
                        Note::Nothing
                    }
                    Some((true, c)) => match c.filter(|c| c.playable_by(&self.have)) {
                        Some(c) => {
                            self.remote = Some(b[1] >> 2);
                            self.config = Some(c);
                            self.state = State::Configured;
                            self.reports = offers(&b[2..], cat::DELAY_REPORTING);
                            accept(send, &[]);
                            // a sink's first delay report, once configured
                            // (AVDTP 1.3 8.19)
                            self.report_delay(send);
                            Note::Configured(c)
                        }
                        None => {
                            reject(send, &[cat::MEDIA_CODEC, err::UNSUPPORTED_CONFIGURATION]);
                            Note::Nothing
                        }
                    },
                }
            }
            sig::GET_CONFIGURATION => {
                match (ours, self.config) {
                    (true, Some(c)) => {
                        let s = c.bytes();
                        accept(
                            send,
                            &[
                                cat::MEDIA_TRANSPORT,
                                0,
                                cat::MEDIA_CODEC,
                                6,
                                s[0],
                                s[1],
                                s[2],
                                s[3],
                                s[4],
                                s[5],
                            ],
                        );
                    }
                    (false, _) => reject(send, &[err::BAD_ACP_SEID]),
                    (true, None) => reject(send, &[err::BAD_STATE]),
                }
                Note::Nothing
            }
            sig::OPEN | sig::START | sig::SUSPEND | sig::CLOSE => {
                let (from, to, note) = match signal {
                    sig::OPEN => (State::Configured, State::Open, Note::MediaChannel),
                    sig::START => (State::Open, State::Streaming, Note::Streaming),
                    sig::SUSPEND => (State::Streaming, State::Open, Note::Suspended),
                    _ => (self.state, State::Idle, Note::Closed),
                };
                let fine = ours
                    && (self.state == from)
                    && (signal != sig::CLOSE
                        || matches!(self.state, State::Open | State::Streaming));
                if !fine {
                    let code = if ours {
                        err::BAD_STATE
                    } else {
                        err::BAD_ACP_SEID
                    };
                    if matches!(signal, sig::START | sig::SUSPEND) {
                        reject(send, &[b.first().copied().unwrap_or(0), code]);
                    } else {
                        reject(send, &[code]);
                    }
                    return Note::Nothing;
                }
                accept(send, &[]);
                if to == State::Idle {
                    return self.reset();
                }
                self.state = to;
                note
            }
            sig::ABORT => {
                accept(send, &[]);
                self.reset()
            }
            sig::DELAY_REPORT => {
                // its SEID, then the delay in tenths of a millisecond,
                // big-endian
                if let [_, hi, lo, ..] = *b {
                    self.delay = Some(u16::from_be_bytes([hi, lo]));
                }
                accept(send, &[]);
                Note::Nothing
            }
            _ => {
                packet(send, label, msg::GENERAL_REJECT, signal, &[]);
                Note::Nothing
            }
        }
    }
}

/// Whether a capabilities list offers SCMS-T content protection (category
/// 4, protection type 0x0002 little-endian).
fn offers_scms_t(mut b: &[u8]) -> bool {
    while let [c, len, rest @ ..] = b {
        let Some(v) = rest.get(..usize::from(*len)) else {
            return false;
        };
        if *c == cat::CONTENT_PROTECTION && v.get(..2) == Some(&[0x02, 0x00][..]) {
            return true;
        }
        b = &rest[usize::from(*len)..];
    }
    false
}

/// Whether a capabilities list holds category `want` (lengths checked).
fn offers(mut b: &[u8], want: u8) -> bool {
    while let [c, len, rest @ ..] = b {
        if *c == want {
            return true;
        }
        let Some(r) = rest.get(usize::from(*len)..) else {
            return false;
        };
        b = r;
    }
    false
}

/// Service capabilities read: whether media transport is among them, and
/// the SBC codec element if one is; `None` if the lengths don't fit or a
/// category is unknown.
fn caps(mut b: &[u8]) -> Option<(bool, Option<Sbc>)> {
    let (mut transport, mut sbc) = (false, None);
    while !b.is_empty() {
        let [c, len, rest @ ..] = b else {
            return None;
        };
        let len = usize::from(*len);
        let v = rest.get(..len)?;
        match *c {
            cat::MEDIA_TRANSPORT => transport = true,
            cat::MEDIA_CODEC => sbc = sbc.or(Sbc::read(v)),
            2..=6 | cat::DELAY_REPORTING => {}
            _ => return None,
        }
        b = &rest[len..];
    }
    Some((transport, sbc))
}

/// A START the headset hasn't answered (or refused) in this long (ms) is
/// sent again while a sound waits. The owner's A50, kit os-0043 and the
/// replay today-0161: the music sent 0 blocks for whole songs, the radio
/// idle (6 buffers free, the link active), because its one START per
/// song was never answered as streaming and nothing asked again. Bluedroid
/// and BlueZ give a command 2-3 s and then drop the stream; ours asks
/// again, as a headset that missed one answers the next.
pub const START_RETRY_MS: u32 = 500;

/// Whether a paused stream's START goes now, the last having gone at
/// `start_at` (ms): `None` not yet, `Some(true)` sent again.
#[must_use]
pub const fn start_due(start_at: Option<u32>, now: u32) -> Option<bool> {
    match start_at {
        None => Some(false),
        Some(t) if now.wrapping_sub(t) < START_RETRY_MS => None,
        Some(_) => Some(true),
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;

    /// today-0161 and os-0043: one START a song, never answered, and the
    /// song sent nothing. Asked at once, then again each 500 ms until the
    /// stream runs, across the clock's wrap; a refused one counted.
    #[test]
    fn an_unanswered_start_is_asked_again_until_the_stream_runs() {
        assert_eq!(start_due(None, 107_241), Some(false));
        assert_eq!(start_due(Some(107_241), 107_500), None);
        assert_eq!(start_due(Some(107_241), 107_741), Some(true));
        assert_eq!(start_due(Some(u32::MAX - 100), 50), None);
        assert_eq!(start_due(Some(u32::MAX - 100), 400), Some(true));
        let mut s = Source::new();
        assert_eq!(s.refusals, 0);
        assert_eq!(s.refused(sig::START, &mut |_| {}), Note::Nothing);
        assert_eq!(s.refusals, 1);
        assert!(!s.is_streaming());
    }

    /// R1021 (today-0240): a START refused as BAD_STATE makes the next try
    /// the resync; a refused SUSPEND, or a START refused for another
    /// reason, doesn't (no SUSPEND loop that never starts).
    #[test]
    fn a_start_refused_as_bad_state_resyncs_next() {
        let mut s = Source::new();
        (s.state, s.remote) = (State::Open, Some(1));
        let mut sent = [0u8; 8];
        let refuse = |s: &mut Source, sent: &[u8; 8], why: u8| {
            let label = sent[0] >> 4;
            let _ = s.input(
                &[label << 4 | msg::REJECT, sent[1] & 0x3F, 0x04, why],
                &mut |_| {},
            );
        };
        assert!(!s.start_refused_as_bad_state());
        s.start(&mut |b| sent[..b.len()].copy_from_slice(b));
        refuse(&mut s, &sent, err::BAD_STATE);
        assert!(s.start_refused_as_bad_state());
        s.resync(&mut |b| sent[..b.len()].copy_from_slice(b));
        refuse(&mut s, &sent, err::BAD_STATE);
        assert!(
            !s.start_refused_as_bad_state(),
            "a refused SUSPEND: START next"
        );
        s.start(&mut |b| sent[..b.len()].copy_from_slice(b));
        refuse(&mut s, &sent, 0x12);
        assert!(!s.start_refused_as_bad_state());
    }

    /// today-0164: after a game's handover the A50 refused every START
    /// (629). Every fourth try is a SUSPEND (resync), so a headset that
    /// thinks the stream runs comes back to open; its error code kept.
    #[test]
    fn a_stream_the_headset_refuses_to_start_is_suspended_then_started() {
        let mut s = Source::new();
        (s.state, s.remote) = (State::Open, Some(1));
        let mut sent = [0u8; 8];
        let mut n = 0;
        s.resync(&mut |b| {
            n = b.len();
            sent[..n].copy_from_slice(&b[..n]);
        });
        assert_eq!(sent[1] & 0x3F, sig::SUSPEND, "{:02X?}", &sent[..n]);
        // the headset refuses a START with BAD_STATE (0x31): kept
        let label = sent[0] >> 4;
        let reject = [label << 4 | msg::REJECT, sig::SUSPEND, 0x04, 0x31];
        let _ = s.input(&reject, &mut |_| {});
        assert_eq!(s.refused_why, 0x31);
        // or accepts the SUSPEND: open, and the next START goes out
        s.resync(&mut |b| sent[..b.len()].copy_from_slice(b));
        let label = sent[0] >> 4;
        let _ = s.input(&[label << 4 | msg::ACCEPT, sig::SUSPEND], &mut |_| {});
        assert_eq!(s.state, State::Open);
        let mut started = false;
        s.start(&mut |b| started = b[1] & 0x3F == sig::START);
        assert!(started);
    }
}
