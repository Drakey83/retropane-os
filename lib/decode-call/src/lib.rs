//! The music decoders as a program of their own (os-slim F5,
//! docs/research/os-slim-2026-12-21.md): what the player asks of them, as
//! one call ([`Call`]), and the server that owns every decoder and their
//! shared work block ([`Decoders`]) and answers it ([`Decoders::serve`]).
//!
//! On the X51v the server is a user-mode program (`rp-decode`) loaded when
//! a song starts and released after the queue ends, called from the sound
//! thread through the kernel's app call, its room in an ARM domain only
//! that thread opens (`hosts::Host::Program`); the player's window and its
//! sample buffer are lent to it for the call, so nothing is copied. On the
//! PC, and in the player's tests, the same server is called in place.
//!
//! Rule 0: the player called six decoders' fields directly, ~50 places
//! across its containers, so the decoders (229 KB of code, a 128 KB work
//! block) were part of the always-loaded image and its RAM whether a song
//! played or not, and a malformed file parsed in the OS's own memory.
//! Android's answer after Stagefright (2015) was media decoders in a
//! sandboxed process, paid for with Binder transactions and shared-memory
//! buffers per frame; ours is a synchronous call on the sound thread (two
//! exceptions, microseconds against a frame's 23 ms) whose bytes are the
//! player's own, lent, not copied, and after every call the server leaves
//! the decoders' state the player reads ([`State`]) beside the reply, so a
//! question about a rate or a channel count is never a call of its own.

#![cfg_attr(target_os = "none", no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod wire;

/// Samples a channel the player's buffer holds (an MP3 frame's).
pub const PCM: usize = 1152;

/// The player's sample buffer, a channel a row.
pub type Pcm = [[i16; PCM]; 2];

/// Bytes of the player's window: from `at`, `len` of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Bytes {
    /// The first byte's place in the window.
    pub at: u32,
    /// How many.
    pub len: u32,
}

impl Bytes {
    /// These bytes of `win`; `None` when they aren't all in it (never a
    /// wrap: the places are the player's, but checked as untrusted).
    #[must_use]
    pub fn of(self, win: &[u8]) -> Option<&[u8]> {
        let at = self.at as usize;
        win.get(at..at.checked_add(self.len as usize)?)
    }

    /// The window's bytes `r`.
    #[must_use]
    pub const fn span(r: core::ops::Range<usize>) -> Self {
        Self {
            at: r.start as u32,
            len: (r.end - r.start) as u32,
        }
    }
}

/// The most pieces an Ogg packet comes in (a packet across pages).
pub const PIECES: usize = 8;

/// A packet in pieces of the window, as the Ogg pages split it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pieces {
    /// Each piece.
    pub at: [Bytes; PIECES],
    /// How many.
    pub n: u8,
}

/// What the player asks. Bytes are named by their place in the player's
/// window ([`Call::win`]): the program reaches nothing of the player's but
/// that window and its sample buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Every decoder back to its start (a new song).
    Restart,
    /// An MP3 frame (header to end) decoded into the sample buffer.
    Mp3Frame(Bytes),
    /// Half an AC-3 frame (header to end) decoded into the sample buffer:
    /// its first, then (`true`) its second. Answered as MP3's.
    Ac3Half(Bytes, bool),
    /// MP3's bit reservoir and overlap forgotten (a seek).
    Mp3Reset,
    /// A FLAC stream's info, for the frames that take theirs from it.
    FlacStart(rp_flac::Info),
    /// The FLAC frame at the bytes' start decoded into the work block.
    FlacFrame(Bytes),
    /// AAC's stream set up.
    AacStart(rp_aac::Config),
    /// AAC's overlap forgotten (a seek).
    AacReset,
    /// An AAC frame decoded.
    AacFrame(Bytes),
    /// ALAC's stream set up (its magic cookie's config).
    AlacStart(rp_alac::Config),
    /// An ALAC packet decoded into the work block.
    AlacFrame(Bytes),
    /// The first `n` samples of the work block's channels made silent (a
    /// packet that couldn't be decoded is heard as its length of silence).
    Silence(usize),
    /// A Vorbis header packet.
    VorbisHeader(Pieces),
    /// A Vorbis audio packet decoded.
    VorbisFrame(Pieces),
    /// The block size a Vorbis packet starting with this byte codes.
    VorbisBlockOf(u8),
    /// Vorbis's overlap forgotten (a seek).
    VorbisReset,
    /// An Opus header packet.
    OpusHeader(Pieces),
    /// An Opus audio packet decoded.
    OpusPacket(Pieces),
    /// Opus's state forgotten (a seek).
    OpusReset,
    /// A Windows Media song set up: answered [`Reply::Size`] with a frame's
    /// samples, `None` for one that isn't WMA 1 or 2.
    WmaStart(Wma),
    /// WMA's next packet: how many frames it ends ([`Reply::Size`]), each
    /// asked for with [`Op::WmaFrame`] before the next packet.
    WmaPacket(Bytes),
    /// The packet's next frame decoded: its samples, `None` for a damaged
    /// one, which is silent.
    WmaFrame,
    /// WMA's sound so far forgotten (a seek).
    WmaReset,
    /// `n` samples from `from` of the last frame decoded by `codec` put in
    /// the sample buffer as 16-bit.
    Out {
        /// Whose frame.
        codec: Codec,
        /// The first sample.
        from: usize,
        /// How many (at most [`PCM`]).
        n: usize,
    },
}

/// A Windows Media song as its file describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Wma {
    /// WAV's number for its coding: 0x160 is WMA 1, 0x161 WMA 2.
    pub coding: u16,
    /// Channels.
    pub channels: u16,
    /// Samples a second.
    pub rate: u32,
    /// Bytes a second.
    pub speed: u32,
    /// A packet's bytes.
    pub block: u32,
    /// The start of the coding's own description, zeros past its end.
    pub setup: [u8; 8],
}

/// A decoder whose frame [`Op::Out`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// FLAC.
    Flac,
    /// AAC (its own samples, 16-bit already).
    Aac,
    /// ALAC.
    Alac,
    /// Vorbis.
    Vorbis,
    /// Opus.
    Opus,
    /// Windows Media Audio.
    Wma,
}

/// What the server answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Reply {
    /// Nothing to say (a set-up step, a reset, samples put out).
    #[default]
    Done,
    /// The MP3 or AC-3 frame's samples, or `None`.
    Mp3(Option<rp_mp3::Made>),
    /// The FLAC frame.
    Flac(rp_flac::Frame),
    /// The AAC frame decoded, or why not.
    Aac(Result<(), rp_aac::Bad>),
    /// The ALAC packet's samples, or why not.
    Alac(Result<usize, rp_alac::Bad>),
    /// A Vorbis header's answer (whether it was the last), or why not.
    VorbisHeader(Result<bool, rp_vorbis::Bad>),
    /// A Vorbis packet's samples, or why not.
    Vorbis(Result<usize, rp_vorbis::Bad>),
    /// A Vorbis block's size, or WMA's answers ([`Op::WmaStart`]).
    Size(Option<usize>),
    /// An Opus header's answer, or why not.
    OpusHeader(Result<bool, rp_opus::Bad>),
    /// An Opus packet's samples, or why not.
    Opus(Result<usize, rp_opus::Bad>),
    /// The call couldn't be made (the program not there, or it faulted),
    /// or named bytes outside the window: the song stops as on bad data.
    Lost,
}

/// The decoders' state the player reads, left beside every reply
/// ([`State::NONE`] before the first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct State {
    /// FLAC's stream info, its last block's (channels, samples, bits) and
    /// that block's first sample in the stream.
    pub flac: (rp_flac::Info, (usize, usize, u8), u64),
    /// AAC's config and its last frame's spectrum by band (the meters).
    pub aac: (rp_aac::Config, [u32; 32]),
    /// MP3's last frame's spectrum by band (the meters).
    pub mp3_bands: [u32; 32],
    /// ALAC's config.
    pub alac: rp_alac::Config,
    /// Vorbis: ready, channels, rate, bit rate.
    pub vorbis: (bool, usize, u32, u32),
    /// Opus: ready, channels, rate, pre-skip.
    pub opus: (bool, usize, u32, u32),
}

impl State {
    /// No stream: every decoder at its start.
    pub const NONE: Self = Self {
        flac: (
            rp_flac::Info {
                rate: 0,
                channels: 0,
                bits: 0,
                total: 0,
                max_block: 0,
                max_frame: 0,
                md5: [0; 16],
            },
            (0, 0, 16),
            0,
        ),
        aac: (
            rp_aac::Config {
                rate_index: 0,
                rate: 0,
                channels: 0,
                sbr: false,
            },
            [0; 32],
        ),
        mp3_bands: [0; 32],
        alac: rp_alac::Config::EMPTY,
        vorbis: (false, 0, 0, 0),
        opus: (false, 0, 0, 0),
    };
}

/// One call: what to do, the bytes it names, where the samples go, and the
/// answer.
pub struct Call<'a> {
    /// What to do.
    pub op: Op,
    /// The player's window (read only).
    pub win: &'a [u8],
    /// The player's sample buffer (MP3's and AC-3's frames and [`Op::Out`] write it).
    pub pcm: &'a mut Pcm,
    /// The answer.
    pub reply: Reply,
    /// The state after it.
    pub state: State,
}

impl<'a> Call<'a> {
    /// A call of `op` over the window `win`, writing into `pcm`.
    pub fn new(op: Op, win: &'a [u8], pcm: &'a mut Pcm) -> Self {
        Self {
            op,
            win,
            pcm,
            reply: Reply::Done,
            state: State::default(),
        }
    }
}

/// How the player reaches the decoders: makes the call, `false` when it
/// couldn't be made (the program not loaded, or it faulted). A plain
/// function: the player's state is a value the OS makes in place, and a
/// function's address is one word that needs no lifetime.
pub type Link = fn(&mut Call<'_>) -> bool;

/// No decoders reachable: every call is [`Reply::Lost`] (the X51v's player
/// before the program is loaded).
pub fn no_link(c: &mut Call<'_>) -> bool {
    c.reply = Reply::Lost;
    false
}

/// The decoders in place, on the PC (the player's tests, the OS's PC
/// build): one server a thread, made the first time it is asked.
#[cfg(not(target_os = "none"))]
pub fn in_place(c: &mut Call<'_>) -> bool {
    std::thread_local! {
        static SERVER: core::cell::RefCell<Option<&'static mut Decoders>> =
            const { core::cell::RefCell::new(None) };
    }
    SERVER.with(|s| {
        let mut s = s.borrow_mut();
        let d = s.get_or_insert_with(|| Decoders::make(Box::leak(Box::new_uninit())));
        d.serve(c);
    });
    true
}

/// The link the player starts with: none on the X51v (the program is
/// loaded with the first song), the decoders in place on the PC.
#[must_use]
pub const fn first_link() -> Link {
    #[cfg(target_os = "none")]
    {
        no_link
    }
    #[cfg(not(target_os = "none"))]
    {
        in_place
    }
}

/// The most bytes one call reads: the player's whole window (a FLAC frame
/// is looked for in what is left of it).
pub const BYTES: usize = 65_536;

/// Where a call crosses to the program on the X51v, in the program's own
/// memory: words and bytes only, so any bits the program leaves there are
/// a value the shell checks ([`wire`]), never a typed value it trusts. The
/// player's bytes are copied in and the samples copied out (never the
/// player's own memory lent: an app's rights are the page's, and the app
/// the shell calls meanwhile would reach them too).
pub mod area {
    use crate::wire::{OP_WORDS, REPLY_WORDS, STATE_WORDS};
    /// The op's words.
    pub const OP: usize = 0;
    /// The answer's words.
    pub const REPLY: usize = OP + 4 * OP_WORDS;
    /// The decoders' state's words.
    pub const STATE: usize = REPLY + 4 * REPLY_WORDS;
    /// The bytes the op names.
    pub const BYTES: usize = STATE + 4 * STATE_WORDS;
    /// The samples made, a channel after the other, 16-bit.
    pub const PCM: usize = BYTES + crate::BYTES;
    /// The whole area.
    pub const LEN: usize = PCM + 2 * 2 * crate::PCM;
}

/// The area as the program holds it.
#[repr(C, align(4))]
pub struct Area {
    /// [`area`]'s layout.
    pub bytes: [u8; area::LEN],
}

impl Area {
    /// An empty area, made straight into `m` (never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Area { bytes: @each 0 })
    }
}

/// `N` words of `a` from `at` (native order: the program and the shell
/// share the CPU).
fn words<const N: usize>(a: &[u8], at: usize) -> [u32; N] {
    let mut w = [0; N];
    for (k, q) in a[at..at + 4 * N].as_chunks::<4>().0.iter().enumerate() {
        w[k] = u32::from_ne_bytes(*q);
    }
    w
}

fn put_words(a: &mut [u8], at: usize, w: &[u32]) {
    for (q, v) in a[at..at + 4 * w.len()]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(w)
    {
        *q = v.to_ne_bytes();
    }
}

/// The program's side: the call in `a` (an [`area`]) answered by
/// `server`, `pcm` its scratch for the samples.
pub fn serve(a: &mut [u8], pcm: &mut Pcm, server: &mut Decoders) {
    let (head, tail) = a.split_at_mut(area::BYTES);
    let (win, out) = tail.split_at_mut(BYTES);
    let (reply, state) = match Op::from_words(&words(head, area::OP)) {
        Some(op) => {
            let mut c = Call::new(op, win, pcm);
            server.serve(&mut c);
            let n = samples_made(&op, &c.reply).min(PCM);
            for (k, row) in c.pcm.iter().enumerate() {
                for (q, s) in out[k * 2 * PCM..]
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(&row[..n])
                {
                    *q = s.to_ne_bytes();
                }
            }
            (c.reply, c.state)
        }
        None => (Reply::Lost, State::NONE),
    };
    put_words(head, area::REPLY, &reply.to_words());
    put_words(head, area::STATE, &state.to_words());
}

/// The program's memory as the shell reaches it: the call area first (all
/// the shell reads or writes), the decoders after.
#[repr(C)]
pub struct Program {
    /// Where each call crosses.
    pub area: Area,
    pcm: Pcm,
    server: Decoders,
}

impl Program {
    /// The area and every decoder at its start, made straight into `m`.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Program {
            area: @with Area::make,
            pcm: @each [0; PCM],
            server: @with Decoders::make,
        })
    }

    /// The call in the area answered (the program's answering entry).
    pub fn answer(&mut self) {
        serve(&mut self.area.bytes, &mut self.pcm, &mut self.server);
    }
}

/// The program's opening, words only (the shell reads it as words): what
/// the shell was built with, and what the program hands back.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    /// The [`area`]'s length and [`Program`]'s size as the player was
    /// built: a program built from other sources refuses to open.
    pub shapes: [u32; 2],
    /// Its [`Program`]'s address, its [`Area`] at the start (0: not
    /// opened: no room, or the shapes differ, [`Opening::fits`]).
    pub program: u32,
    /// Unused (0).
    pub spare: u32,
}

/// An [`Opening`]'s words.
pub const OPENING_WORDS: usize = 4;

impl Opening {
    /// An opening as this build sees it.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            shapes: [area::LEN as u32, core::mem::size_of::<Program>() as u32],
            program: 0,
            spare: 0,
        }
    }

    /// Whether the player's shapes are the program's.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.shapes == Self::new().shapes
    }

    /// As words.
    #[must_use]
    pub const fn to_words(&self) -> [u32; OPENING_WORDS] {
        [self.shapes[0], self.shapes[1], self.program, self.spare]
    }

    /// From words (any are an opening; [`Self::fits`] and the address are
    /// the shell's to check).
    #[must_use]
    pub const fn from_words(w: [u32; OPENING_WORDS]) -> Self {
        Self {
            shapes: [w[0], w[1]],
            program: w[2],
            spare: w[3],
        }
    }
}

impl Default for Opening {
    fn default() -> Self {
        Self::new()
    }
}

/// `op`'s byte ranges of `win` copied into `bytes` one after another, and
/// the op with them renamed to their places there; `None`: a range outside
/// `win`, or more than `bytes` holds.
#[must_use]
pub fn copy_in(op: Op, win: &[u8], bytes: &mut [u8]) -> Option<Op> {
    let room = bytes.len();
    pack(op, win, room, &mut |at, b| {
        bytes[at..at + b.len()].copy_from_slice(b);
        true
    })
    .ok()
}

/// Why an op's bytes weren't packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unpacked {
    /// A range outside the window, or more than the room holds.
    Outside,
    /// A copy refused (the program's memory isn't as it opened).
    Refused,
}

/// [`copy_in`] by `put` (each range at its place, within `room` bytes).
///
/// # Errors
/// [`Unpacked`].
pub fn pack(
    op: Op,
    win: &[u8],
    room: usize,
    put: &mut dyn FnMut(usize, &[u8]) -> bool,
) -> Result<Op, Unpacked> {
    let mut used = 0usize;
    let mut take = |b: Bytes| -> Result<Bytes, Unpacked> {
        let from = b.of(win).ok_or(Unpacked::Outside)?;
        let end = used
            .checked_add(from.len())
            .filter(|&e| e <= room)
            .ok_or(Unpacked::Outside)?;
        if !put(used, from) {
            return Err(Unpacked::Refused);
        }
        let at = Bytes {
            at: used as u32,
            len: b.len,
        };
        used = end;
        Ok(at)
    };
    let mut pieces = |p: Pieces| -> Result<Pieces, Unpacked> {
        let mut out = p;
        for k in 0..usize::from(p.n).min(PIECES) {
            out.at[k] = take(p.at[k])?;
        }
        Ok(out)
    };
    Ok(match op {
        Op::Mp3Frame(b) => Op::Mp3Frame(take(b)?),
        Op::Ac3Half(b, second) => Op::Ac3Half(take(b)?, second),
        Op::FlacFrame(b) => Op::FlacFrame(take(b)?),
        Op::AacFrame(b) => Op::AacFrame(take(b)?),
        Op::AlacFrame(b) => Op::AlacFrame(take(b)?),
        Op::VorbisHeader(p) => Op::VorbisHeader(pieces(p)?),
        Op::VorbisFrame(p) => Op::VorbisFrame(pieces(p)?),
        Op::OpusHeader(p) => Op::OpusHeader(pieces(p)?),
        Op::OpusPacket(p) => Op::OpusPacket(pieces(p)?),
        Op::WmaPacket(b) => Op::WmaPacket(take(b)?),
        other => other,
    })
}

/// The samples a channel `op` answered by `reply` wrote into the sample
/// buffer (what the player copies back out).
#[must_use]
pub const fn samples_made(op: &Op, reply: &Reply) -> usize {
    match (op, reply) {
        (Op::Mp3Frame(_) | Op::Ac3Half(..), Reply::Mp3(Some(m))) => m.samples,
        (Op::Out { n, .. }, _) => *n,
        _ => 0,
    }
}

/// How the shell reaches the program's call area: copies in and out at a
/// place in it ([`area`]), each `false` when the program couldn't reach
/// those bytes itself (on the X51v the kernel's copies with the program's
/// own rights; on the PC a slice).
pub trait Reach {
    /// `b` copied to the area at `at`.
    fn write(&mut self, at: usize, b: &[u8]) -> bool;
    /// The area's bytes at `at` copied into `b`.
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool;
}

impl Reach for [u8] {
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        self.get_mut(at..at.saturating_add(b.len()))
            .map(|to| to.copy_from_slice(b))
            .is_some()
    }
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool {
        self.get(at..at.saturating_add(b.len()))
            .map(|from| b.copy_from_slice(from))
            .is_some()
    }
}

/// The shell's side, before the call: `c` put in the area, its bytes
/// copied in. `Ok(Some(op))`: the op as put, call it; `Ok(None)`: it names
/// bytes outside the window ([`Reply::Lost`] is the answer, no call made).
///
/// # Errors
/// A copy refused: the program is broken.
pub fn put(a: &mut (impl Reach + ?Sized), c: &Call<'_>) -> Result<Option<Op>, Unpacked> {
    let op = match pack(c.op, c.win, BYTES, &mut |at, b| {
        a.write(area::BYTES + at, b)
    }) {
        Ok(op) => op,
        Err(Unpacked::Outside) => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut w = [0u8; 4 * wire::OP_WORDS];
    put_words(&mut w, 0, &op.to_words());
    if a.write(area::OP, &w) {
        Ok(Some(op))
    } else {
        Err(Unpacked::Refused)
    }
}

/// The shell's side, after the call: the answer to `op` checked and taken
/// into `c`, its samples copied out; `false` when what the program left
/// isn't an answer, or can't be read (it is broken: `c` as it was).
#[must_use]
pub fn take(a: &mut (impl Reach + ?Sized), op: &Op, c: &mut Call<'_>) -> bool {
    let mut w = [0u8; area::BYTES - area::REPLY];
    if !a.read(area::REPLY, &mut w) {
        return false;
    }
    let (Some(reply), Some(state)) = (
        Reply::from_words(&words(&w, 0)),
        State::from_words(&words(&w, area::STATE - area::REPLY)),
    ) else {
        return false;
    };
    let n = samples_made(op, &reply).min(PCM);
    let mut row = [0u8; 2 * PCM];
    for (k, to) in c.pcm.iter_mut().enumerate() {
        if !a.read(area::PCM + k * 2 * PCM, &mut row[..2 * n]) {
            return false;
        }
        for (s, q) in to[..n].iter_mut().zip(row.as_chunks::<2>().0) {
            *s = i16::from_ne_bytes(*q);
        }
    }
    (c.reply, c.state) = (reply, state);
    true
}

/// Call `c` made through the area `a`: its op and bytes put, `run`
/// crossing to the program, its answer taken. `false`: a copy was
/// refused, `run` couldn't make the call, or its answer isn't one, and
/// `c`'s answer is as it was.
pub fn through<R: Reach + ?Sized>(
    a: &mut R,
    c: &mut Call<'_>,
    run: impl FnOnce(&mut R) -> bool,
) -> bool {
    match put(a, c) {
        Ok(Some(op)) => run(a) && take(a, &op, c),
        Ok(None) => {
            // (as the server answers it: bytes outside the window)
            c.reply = Reply::Lost;
            true
        }
        Err(_) => false,
    }
}

const _: () = assert!(rp_wma::ROOM == 2 * rp_flac::MAX_BLOCK, "WMA's room");

/// Every decoder and their shared work block (FLAC's block, ALAC's, AAC's
/// spectra and overlap, Vorbis's and Opus's arenas: the largest's size,
/// not the sum, R758).
pub struct Decoders {
    mp3: rp_mp3::Decoder,
    ac3: rp_ac3::Decoder,
    flac: rp_flac::Decoder,
    aac: rp_aac::Decoder,
    alac: rp_alac::Decoder,
    vorbis: rp_vorbis::Decoder,
    opus: rp_opus::Decoder,
    wma: rp_wma::Decoder,
    block: rp_flac::Block,
}

impl Decoders {
    /// Every decoder at its start, made straight into `m` (the work block
    /// is 128 KB: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Decoders {
            mp3: @with rp_mp3::Decoder::make,
            ac3: rp_ac3::Decoder::new(),
            flac: @with rp_flac::Decoder::make,
            aac: @with rp_aac::Decoder::make,
            alac: rp_alac::Decoder::new(rp_alac::Config::EMPTY),
            vorbis: rp_vorbis::Decoder::new(),
            opus: rp_opus::Decoder::new(),
            wma: rp_wma::Decoder::new(),
            block: @each [0; rp_flac::MAX_BLOCK],
        })
    }

    /// Answers `c`.
    #[inline(never)]
    pub fn serve(&mut self, c: &mut Call<'_>) {
        c.reply = self.answer(c.op, c.win, c.pcm).unwrap_or(Reply::Lost);
        c.state = self.state();
    }

    /// The answer; `None` when the op names bytes outside the window.
    fn answer<'w>(&mut self, op: Op, win: &'w [u8], pcm: &mut Pcm) -> Option<Reply> {
        let bytes = |b: Bytes| b.of(win);
        let mut list: [&'w [u8]; PIECES] = [&[]; PIECES];
        let pieces = |p: Pieces, list: &mut [&'w [u8]; PIECES]| -> Option<usize> {
            let n = usize::from(p.n).min(PIECES);
            for (k, b) in p.at[..n].iter().enumerate() {
                list[k] = b.of(win)?;
            }
            Some(n)
        };
        let arena = self.block.as_flattened_mut();
        Some(match op {
            Op::Restart => {
                self.mp3.reset();
                self.ac3.reset();
                self.aac.reset();
                self.vorbis.restart();
                self.opus.restart();
                self.wma = rp_wma::Decoder::new();
                // the work block too (Opus' and Vorbis' overlap live in
                // it): a song decodes the same whatever played before it
                for row in &mut self.block {
                    row.fill(0);
                }
                Reply::Done
            }
            // Layer II's frames too (a film's sound): the header says which.
            Op::Mp3Frame(b) => {
                let b = bytes(b)?;
                let head = b.first_chunk().copied();
                Reply::Mp3(if head.and_then(rp_mp3::layer2::Header::parse).is_some() {
                    self.mp3.layer2(b, pcm)
                } else {
                    self.mp3.frame(b, pcm)
                })
            }
            Op::Ac3Half(b, second) => {
                let frame = bytes(b)?;
                let pcm = pcm.each_mut().map(|c| &mut c[..]);
                let made = self.ac3.half(arena, frame, second, pcm);
                Reply::Mp3(made.map(|h| rp_mp3::Made {
                    samples: rp_ac3::SAMPLES,
                    channels: h.channels,
                    rate: h.rate,
                }))
            }
            Op::Mp3Reset => {
                self.mp3.reset();
                Reply::Done
            }
            Op::FlacStart(info) => {
                self.flac.start(info);
                Reply::Done
            }
            Op::FlacFrame(b) => Reply::Flac(self.flac.frame(&mut self.block, bytes(b)?)),
            Op::AacStart(cfg) => {
                self.aac.start(cfg);
                Reply::Done
            }
            Op::AacReset => {
                self.aac.reset();
                Reply::Done
            }
            Op::AacFrame(b) => Reply::Aac(self.aac.frame(arena, bytes(b)?)),
            Op::AlacStart(cfg) => {
                self.alac = rp_alac::Decoder::new(cfg);
                Reply::Done
            }
            Op::AlacFrame(b) => Reply::Alac(self.alac.frame(&mut self.block, bytes(b)?)),
            Op::Silence(n) => {
                for row in &mut self.block {
                    let k = n.min(row.len());
                    row[..k].fill(0);
                }
                Reply::Done
            }
            Op::VorbisHeader(p) => {
                let n = pieces(p, &mut list)?;
                Reply::VorbisHeader(self.vorbis.header(arena, &list[..n]))
            }
            Op::VorbisFrame(p) => {
                let n = pieces(p, &mut list)?;
                Reply::Vorbis(self.vorbis.frame(arena, &list[..n]))
            }
            Op::VorbisBlockOf(first) => Reply::Size(self.vorbis.block_of(first)),
            Op::VorbisReset => {
                self.vorbis.reset();
                Reply::Done
            }
            Op::OpusHeader(p) => {
                let n = pieces(p, &mut list)?;
                Reply::OpusHeader(self.opus.header(&list[..n]))
            }
            Op::OpusPacket(p) => {
                let n = pieces(p, &mut list)?;
                Reply::Opus(self.opus.packet(arena, &list[..n]))
            }
            Op::OpusReset => {
                self.opus.reset(arena);
                Reply::Done
            }
            Op::WmaStart(w) => {
                let (channels, block) = (w.channels.into(), w.block as usize);
                let song =
                    rp_wma::Config::new(w.coding, channels, w.rate, w.speed, block, &w.setup);
                Reply::Size(song.map(|c| {
                    self.wma.start(arena, c);
                    c.frame()
                }))
            }
            Op::WmaPacket(b) => Reply::Size(Some(self.wma.packet(arena, bytes(b)?))),
            Op::WmaFrame => {
                let frame = self.wma.config().frame();
                let good = self.wma.frame(arena);
                // (0: the packet had no more)
                let n = if self.wma.over() { 0 } else { frame };
                Reply::Size((good || n == 0).then_some(n))
            }
            Op::WmaReset => {
                self.wma.reset(arena);
                Reply::Done
            }
            Op::Out { codec, from, n } => {
                let n = n.min(PCM);
                match codec {
                    Codec::Flac => self.flac.out16(&self.block, from, pcm, n),
                    Codec::Alac => self.alac.out16(&self.block, from, pcm, n),
                    Codec::Vorbis => self.vorbis.out16(self.block.as_flattened(), from, pcm, n),
                    Codec::Opus => self.opus.out16(self.block.as_flattened(), from, pcm, n),
                    Codec::Wma => {
                        let pcm = pcm.each_mut().map(|c| &mut c[..]);
                        self.wma.out16(self.block.as_flattened(), from, pcm, n);
                    }
                    Codec::Aac => {
                        let ch = usize::from(self.aac.config().channels).clamp(1, 2);
                        for (c, row) in pcm.iter_mut().enumerate().take(ch) {
                            if let Some(s) = self.aac.samples(c).get(from..from + n) {
                                row[..n].copy_from_slice(s);
                            }
                        }
                    }
                }
                Reply::Done
            }
        })
    }

    /// The state the player reads.
    fn state(&self) -> State {
        State {
            flac: (*self.flac.info(), self.flac.shape(), self.flac.first()),
            aac: (*self.aac.config(), self.aac.bands()),
            mp3_bands: self.mp3.bands(),
            alac: self.alac.config(),
            vorbis: (
                self.vorbis.ready(),
                self.vorbis.channels(),
                self.vorbis.rate(),
                self.vorbis.bitrate(),
            ),
            opus: (
                self.opus.ready(),
                self.opus.channels(),
                self.opus.rate(),
                self.opus.pre_skip(),
            ),
        }
    }
}

#[cfg(test)]
mod tests;
