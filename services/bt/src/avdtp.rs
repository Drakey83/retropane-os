//! A2DP's signalling (AVDTP 1.3), this side the audio source: finding a
//! headset's sink, agreeing SBC's settings, opening and starting the
//! stream; and answering a headset that starts it the other way. No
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
        let pick = |have: u8, order: &[u8]| order.iter().copied().find(|b| have & b != 0);
        if self.freq_mode & 0x20 == 0 {
            return None;
        }
        let mode = pick(self.freq_mode & 0x0F, modes)?;
        let blocks = pick(self.blocks_bands & 0xF0, &[0x10, 0x20, 0x40, 0x80])?;
        // 8 subbands: every A2DP sink takes them, and `rp-sbc` encodes
        // only those.
        let bands = pick(self.blocks_bands & 0x0C, &[0x04])?;
        let alloc = pick(self.blocks_bands & 0x03, &[0x02, 0x01])?;
        let min = self.min.max(OUR_SBC.min);
        let max = self.max.min(OUR_SBC.max);
        if min > max || self.min < 2 || self.max > 250 {
            return None;
        }
        Some(Self {
            freq_mode: 0x20 | mode,
            blocks_bands: blocks | bands | alloc,
            min,
            max,
        })
    }

    /// Whether this is one configuration this side can play: one bit in
    /// each field, inside what this side has.
    #[must_use]
    pub fn playable(&self) -> bool {
        let one = |v: u8| v.count_ones() == 1;
        one(self.freq_mode & 0xF0)
            && self.freq_mode & 0xF0 & OUR_SBC.freq_mode != 0
            && one(self.freq_mode & 0x0F)
            && one(self.blocks_bands & 0xF0)
            && one(self.blocks_bands & 0x0C)
            && one(self.blocks_bands & 0x03)
            && self.min >= OUR_SBC.min
            && self.min <= self.max
            && self.max <= OUR_SBC.max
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

/// One headset's signalling channel.
#[derive(Clone, Debug)]
pub struct Source {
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
            state: State::Idle,
            modes: &MODES,
            scms_t: false,
            delay: None,
            remote: None,
            config: None,
            waiting: None,
            label: 0,
            sinks: [0; 4],
            n_sinks: 0,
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

    /// Starts streaming (once open).
    pub fn start(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Open, Some(r)) = (self.state, self.remote) {
            self.command(sig::START, &[r << 2], send);
        }
    }

    /// Pauses streaming.
    pub fn suspend(&mut self, send: &mut dyn FnMut(&[u8])) {
        if let (State::Streaming, Some(r)) = (self.state, self.remote) {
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
            return self.refused(signal, send);
        }
        match signal {
            sig::DISCOVER => {
                self.n_sinks = 0;
                for e in body.as_chunks::<2>().0 {
                    let (seid, in_use) = (e[0] >> 2, e[0] & 2 != 0);
                    // audio (0), sink (TSEP 1)
                    if !in_use && e[1] >> 4 == 0 && e[1] & 8 != 0 && self.n_sinks < self.sinks.len()
                    {
                        self.sinks[self.n_sinks] = seid;
                        self.n_sinks += 1;
                    }
                }
                self.next_sink(send)
            }
            sig::GET_CAPABILITIES | sig::GET_ALL_CAPABILITIES => {
                let modes = self.modes;
                let read = caps(body);
                let chosen = read.and_then(|c| c.1).and_then(|c| c.choose_in(modes));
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
                        self.command(sig::SET_CONFIGURATION, &b[..n], send);
                        Note::Nothing
                    }
                    _ => self.next_sink(send),
                }
            }
            sig::SET_CONFIGURATION => {
                self.state = State::Configured;
                let r = self.remote.unwrap_or(0);
                self.command(sig::OPEN, &[r << 2], send);
                self.config.map_or(Note::Nothing, Note::Configured)
            }
            sig::OPEN => {
                self.state = State::Open;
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
            sig::START | sig::SUSPEND => Note::Nothing,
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
                // One audio source, in use once configured.
                let used = u8::from(self.state != State::Idle) << 1;
                accept(send, &[OUR_SEID << 2 | used, 0x00]);
                Note::Nothing
            }
            sig::GET_CAPABILITIES | sig::GET_ALL_CAPABILITIES => {
                if b.len() != 1 {
                    reject(send, &[err::BAD_LENGTH]);
                } else if !ours {
                    reject(send, &[err::BAD_ACP_SEID]);
                } else {
                    let s = OUR_SBC.bytes();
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
                    Some((true, c)) => match c.filter(Sbc::playable) {
                        Some(c) => {
                            self.remote = Some(b[1] >> 2);
                            self.config = Some(c);
                            self.state = State::Configured;
                            accept(send, &[]);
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
