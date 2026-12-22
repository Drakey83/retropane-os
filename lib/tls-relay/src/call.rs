//! TLS as a program of its own (os-slim F6): rustls, the certificates'
//! parser and the keys out of the always-loaded image and its RAM, loaded
//! when a station first asks for `https://`. The shell's worker thread
//! calls the program once a pass (`rp_tls::call::Program::pass`); each
//! touch of the relay the pass makes is a request ([`Asking`]) the worker
//! answers on the relay it shares with the station ([`Answering`]), the
//! bytes in the program's own mail ([`mail`]), read by the shell as bytes
//! only, by copies with the program's own rights.
//!
//! Rule 0: Android's Conscrypt runs in each app's process, iOS's TLS in a
//! shared daemon reached by XPC; both cross with a copy. Ours crosses with
//! one copy of a packet each way on the worker's own thread (a request is
//! a system call, no switch), rests in the shell between passes (so a
//! program never blocks, and a game's park finds it between calls), and a
//! server that breaks the certificate parser breaks the program, not the
//! OS.

use core::cell::RefCell;

use crate::relay::{Desk, Fault, HOST};

/// The connection asked for: its host name and seed into the mail, its
/// name's length the answer (`u32::MAX`: none).
pub const ASKED: u32 = 64;
/// The mail's first `a` bytes to the wire, the server proved if `b` is 1:
/// how many went (`u32::MAX`: the connection is another now).
pub const TO_WIRE: u32 = 65;
/// The request's next bytes, `a` at most, into the mail: how many.
pub const REQUEST: u32 = 66;
/// Room for plain bytes out.
pub const OUT_ROOM: u32 = 67;
/// The mail's first `a` bytes out, plain.
pub const OUT: u32 = 68;
/// Bytes from the wire, `a` at most, into the mail: how many.
pub const FROM_WIRE: u32 = 69;
/// The connection over, for fault `a` ([`Fault`]'s number).
pub const FAIL: u32 = 70;
/// UTC now (seconds; `u32::MAX`: not known yet).
pub const TIME: u32 = 71;

/// The most bytes one request carries: the station's largest piece (a
/// packet from the wire, 1,460).
pub const MAIL: usize = 2_048;

/// The mail's layout, bytes only (whatever bits the program leaves are a
/// value the shell checks).
pub mod mail {
    /// The host name asked for.
    pub const HOST: usize = 0;
    /// The connection's seed.
    pub const SEED: usize = 256;
    /// A pass's answer (`rp_tls::call::Program::pass`'s, a word).
    pub const SAID: usize = SEED + 32;
    /// The most of its heap the program has held (a word).
    pub const HELD: usize = SAID + 4;
    /// A request's bytes.
    pub const BYTES: usize = HELD + 4;
    /// The whole mail.
    pub const LEN: usize = BYTES + super::MAIL;
}

/// The mail as the program holds it.
pub type Mail = [u8; mail::LEN];

/// A pass's answer: bytes moved.
pub const MOVED: u32 = 1;
/// A pass's answer: nothing to do until woken.
pub const IDLE: u32 = 2;
/// A pass's answer: the connection over (or none asked).
pub const OVER: u32 = 3;

/// A request to the thread that called the program: its number and three
/// words, the answer.
pub type Ask = fn(u32, u32, u32, u32) -> u32;

/// The word at `at`.
#[must_use]
pub fn word(m: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
}

/// `v` written at `at` (the program leaves its pass's answer so).
pub fn put_word(m: &mut [u8], at: usize, v: u32) {
    m[at..at + 4].copy_from_slice(&v.to_ne_bytes());
}

/// How the shell reaches the program's mail: copies in and out at a place
/// in it ([`mail`]), each `false` when the program couldn't reach those
/// bytes itself (on the X51v the kernel's copies with the program's own
/// rights; on the PC a slice).
pub trait Reach {
    /// `b` copied to the mail at `at`.
    fn write(&mut self, at: usize, b: &[u8]) -> bool;
    /// The mail's bytes at `at` copied into `b`.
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

/// A pass's answer and the most heap held, as the program left them;
/// `None`: not readable.
#[must_use]
pub fn said(m: &mut (impl Reach + ?Sized)) -> Option<(u32, u32)> {
    let mut w = [0u8; 8];
    m.read(mail::SAID, &mut w)
        .then(|| (word(&w, 0), word(&w, 4)))
}

/// The program's side of the relay: each operation a request.
pub struct Asking<'m> {
    mail: &'m RefCell<Mail>,
    ask: Ask,
}

impl<'m> Asking<'m> {
    /// Over `mail` (the program's own) by `ask`.
    pub const fn new(mail: &'m RefCell<Mail>, ask: Ask) -> Self {
        Self { mail, ask }
    }

    fn put(&self, d: &[u8]) -> u32 {
        let k = d.len().min(MAIL);
        self.mail.borrow_mut()[mail::BYTES..mail::BYTES + k].copy_from_slice(&d[..k]);
        k as u32
    }

    fn get(&self, n: u32, out: &mut [u8]) -> usize {
        let n = (n as usize).min(out.len()).min(MAIL);
        out[..n].copy_from_slice(&self.mail.borrow()[mail::BYTES..mail::BYTES + n]);
        n
    }
}

impl Desk for Asking<'_> {
    fn asked(&self, host: &mut [u8; HOST]) -> Option<(u32, usize, [u8; 32])> {
        let n = (self.ask)(ASKED, 0, 0, 0);
        if n == u32::MAX {
            return None;
        }
        let m = self.mail.borrow();
        host.copy_from_slice(&m[mail::HOST..mail::HOST + HOST]);
        let mut seed = [0; 32];
        seed.copy_from_slice(&m[mail::SEED..mail::SEED + 32]);
        // (the turn is the answering side's: it keeps the one it gave)
        Some((0, (n as usize).min(HOST), seed))
    }
    fn wire_out(&self, _: u32, up: bool, d: &[u8]) -> Option<usize> {
        let k = self.put(d);
        let n = (self.ask)(TO_WIRE, k, u32::from(up), 0);
        (n != u32::MAX).then_some((n as usize).min(k as usize))
    }
    fn request(&self, _: u32, out: &mut [u8]) -> usize {
        let n = (self.ask)(REQUEST, out.len().min(MAIL) as u32, 0, 0);
        self.get(n, out)
    }
    fn out_room(&self) -> usize {
        (self.ask)(OUT_ROOM, 0, 0, 0) as usize
    }
    fn out(&self, _: u32, d: &[u8]) {
        let k = self.put(d);
        let _ = (self.ask)(OUT, k, 0, 0);
    }
    fn wire_in(&self, _: u32, to: &mut [u8]) -> usize {
        let n = (self.ask)(FROM_WIRE, to.len().min(MAIL) as u32, 0, 0);
        self.get(n, to)
    }
    fn fail(&self, _: u32, f: Fault) {
        let _ = (self.ask)(FAIL, f as u32, 0, 0);
    }
}

/// The program's opening, words only (the shell reads it as words): the
/// mail's length as the shell was built, and the mail's address the
/// program hands back (0: not opened).
pub const OPENING_WORDS: usize = 4;

/// An opening as this build writes it.
#[must_use]
pub const fn opening() -> [u32; OPENING_WORDS] {
    [mail::LEN as u32, 0, 0, 0]
}

/// The mail's address from the words the program left; `None`: it didn't
/// open, or was built with another mail.
#[must_use]
pub const fn opened(w: [u32; OPENING_WORDS]) -> Option<usize> {
    if w[0] == mail::LEN as u32 && w[2] != 0 {
        Some(w[2] as usize)
    } else {
        None
    }
}

/// The shell's side: the connection this call works (its turn, from
/// [`ASKED`]).
#[derive(Default)]
pub struct Answering {
    turn: u32,
}

impl Answering {
    /// No connection yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { turn: 0 }
    }

    /// Request `op` with `a` and `b` answered on `desk`, its bytes in the
    /// program's mail `m`, UTC `now`; `u32::MAX` for one it doesn't know,
    /// or whose bytes couldn't be copied.
    pub fn answer(
        &mut self,
        desk: &impl Desk,
        now: Option<u64>,
        m: &mut (impl Reach + ?Sized),
        op: u32,
        [a, b, _]: [u32; 3],
    ) -> u32 {
        let n = (a as usize).min(MAIL);
        let mut buf = [0u8; MAIL];
        match op {
            ASKED => {
                let mut host = [0; HOST];
                match desk.asked(&mut host) {
                    Some((turn, len, seed)) => {
                        self.turn = turn;
                        if m.write(mail::HOST, &host) && m.write(mail::SEED, &seed) {
                            len as u32
                        } else {
                            u32::MAX
                        }
                    }
                    None => u32::MAX,
                }
            }
            TO_WIRE if m.read(mail::BYTES, &mut buf[..n]) => desk
                .wire_out(self.turn, b == 1, &buf[..n])
                .map_or(u32::MAX, |k| k as u32),
            REQUEST => {
                let k = desk.request(self.turn, &mut buf[..n]);
                if m.write(mail::BYTES, &buf[..k]) {
                    k as u32
                } else {
                    u32::MAX
                }
            }
            OUT_ROOM => desk.out_room() as u32,
            OUT if m.read(mail::BYTES, &mut buf[..n]) => {
                desk.out(self.turn, &buf[..n]);
                0
            }
            FROM_WIRE => {
                let k = desk.wire_in(self.turn, &mut buf[..n]);
                if m.write(mail::BYTES, &buf[..k]) {
                    k as u32
                } else {
                    u32::MAX
                }
            }
            FAIL => {
                let f = if a == Fault::Untrusted as u32 {
                    Fault::Untrusted
                } else {
                    Fault::Broken
                };
                desk.fail(self.turn, f);
                0
            }
            TIME => now.and_then(|t| u32::try_from(t).ok()).unwrap_or(u32::MAX),
            _ => u32::MAX,
        }
    }
}
