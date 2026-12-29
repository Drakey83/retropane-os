//! The six-digit code both screens show at the first meeting
//! (docs/legacysync/device-link.md K2, the pick A of 2026-12-25).
//!
//! The code can't come from the handshake alone: somebody in the middle
//! runs one handshake with each end and tries keys offline until the two
//! codes match, a million tries or so. So each end adds a random number,
//! and the X51v is bound to its own before it sees the PC's (Bluetooth's
//! numeric comparison, analyzed by Lindell, CT-RSA 2009; Vaudenay's
//! short authenticated strings, CRYPTO 2005). Every message goes inside
//! the open `XX` session:
//!
//! 1. X51v to PC: [`Device::promise`], a hash of its number.
//! 2. PC to X51v: its number ([`Pc::promised`]).
//! 3. X51v to PC: its number ([`Device::answer`]), checked by the PC
//!    against the promise ([`Waiting::revealed`]).
//!
//! Whoever is in the middle must fix the last thing that decides a code
//! before learning the other half, so an attempt is one guess in a
//! million, and [`Tries`] allows few. Each step uses up the one before:
//! no number can answer twice.

use rp_crypto::{Sha256, ct_eq};

use crate::Bad;
use crate::noise::{Role, Session};

/// An end's random number, fresh for every pairing.
pub type Number = [u8; 32];

const PROMISE: &[u8] = b"RPS1 pairing promise";
const CODE: &[u8] = b"RPS1 pairing code";

fn hash(label: &[u8], parts: &[&[u8; 32]]) -> [u8; 32] {
    let mut s = Sha256::new();
    s.update(label);
    for p in parts {
        s.update(*p);
    }
    s.finish()
}

/// The six digits both screens show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code(u32);

impl Code {
    fn of(session: &[u8; 32], pc: &Number, device: &Number) -> Self {
        let h = hash(CODE, &[session, pc, device]);
        // (64 bits over a million: no code likelier than another by more
        // than one part in 10^13)
        let v = u64::from_be_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]]);
        Self((v % 1_000_000) as u32)
    }

    /// As shown: `418 207`.
    #[must_use]
    pub const fn text(self) -> [u8; 7] {
        let mut b = *b"000 000";
        let (mut v, mut k) = (self.0, 7);
        while k > 0 {
            k -= 1;
            if k != 3 {
                b[k] = b'0' + (v % 10) as u8;
                v /= 10;
            }
        }
        b
    }
}

/// The X51v's end, its number chosen and not yet told.
pub struct Device {
    session: [u8; 32],
    number: Number,
}

impl Device {
    /// A pairing over `session` (an `XX` one it answered), its `number`
    /// fresh from the generator.
    ///
    /// # Errors
    /// The session is the PC's end.
    pub fn new(session: &Session, number: Number) -> Result<Self, Bad> {
        if session.role() != Role::Responder {
            return Err(Bad);
        }
        Ok(Self {
            session: *session.hash(),
            number,
        })
    }

    /// The first message.
    #[must_use]
    pub fn promise(&self) -> [u8; 32] {
        hash(PROMISE, &[&self.session, &self.number])
    }

    /// The PC's number in: ours to send, and the code to show.
    #[must_use]
    pub fn answer(self, pc: &Number) -> (Number, Code) {
        let code = Code::of(&self.session, pc, &self.number);
        (self.number, code)
    }
}

/// The PC's end, waiting for the X51v's promise.
pub struct Pc {
    session: [u8; 32],
    number: Number,
}

impl Pc {
    /// A pairing over `session` (an `XX` one it began), its `number`
    /// fresh.
    ///
    /// # Errors
    /// The session is the X51v's end.
    pub fn new(session: &Session, number: Number) -> Result<Self, Bad> {
        if session.role() != Role::Initiator {
            return Err(Bad);
        }
        Ok(Self {
            session: *session.hash(),
            number,
        })
    }

    /// The X51v's promise in: only now our number to send.
    #[must_use]
    pub fn promised(self, promise: [u8; 32]) -> (Number, Waiting) {
        (self.number, Waiting { pc: self, promise })
    }
}

/// The PC's end, its number sent.
pub struct Waiting {
    pc: Pc,
    promise: [u8; 32],
}

impl Waiting {
    /// The X51v's number in: the code to show.
    ///
    /// # Errors
    /// Not the number it promised: somebody is in the middle, and the
    /// session must end with nothing shown.
    pub fn revealed(self, device: &Number) -> Result<Code, Bad> {
        let said = hash(PROMISE, &[&self.pc.session, device]);
        if !ct_eq(&said, &self.promise) {
            return Err(Bad);
        }
        Ok(Code::of(&self.pc.session, &self.pc.number, device))
    }
}

/// Pairings begun and not allowed, on the X51v: after [`Tries::MOST`] the
/// next waits [`Tries::WAIT_MS`]. Counted as each begins, so one broken off
/// before its code shows costs a try too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tries {
    begun: u8,
    last: u64,
}

impl Tries {
    /// Pairings that may fail in a row.
    pub const MOST: u8 = 3;
    /// How long the next then waits, ms.
    pub const WAIT_MS: u64 = 60_000;

    /// Whether a pairing may begin at `now` ms (since power-on, never
    /// set back), counted if so.
    pub const fn begin(&mut self, now: u64) -> bool {
        if self.begun >= Self::MOST {
            if now.saturating_sub(self.last) < Self::WAIT_MS {
                return false;
            }
            self.begun = 0;
        }
        self.begun += 1;
        self.last = now;
        true
    }

    /// The user tapped Allow: the count starts over.
    pub const fn allowed(&mut self) {
        self.begun = 0;
    }
}
