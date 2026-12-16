//! Pairing a device over the built-in radio's PIN pairing (ADR-0033 P3,
//! option A): keyboards, mice and headsets only, the owner's notice
//! before every pairing, then the PIN by the device's kind. The screen is
//! the app's; this is the flow under it.
//!
//! Rule 0. Windows Mobile asks for a passkey every time, and a keyboard
//! is usually paired with four digits (about 13 bits, so a recorded
//! pairing is broken at once). Ours gives a keyboard a fresh random PIN
//! of Bluetooth 1.2's full 16 digits (about 53 bits) to type on it, a new
//! one on every try, and for a headset or mouse, whose PIN is fixed in
//! its manual, tries the common fixed PINs itself before asking anyone:
//! most pair with no typing at all.

use crate::Kind;

/// The notice before every PIN pairing, word for word (ADR-0033 P3, the
/// owner's fix 5).
pub const NOTICE: &str = "Pair somewhere private. Anyone who recorded this pairing can read \
everything this device ever sends over it: your typing, your passwords and your voice calls.";

/// The fixed PINs headsets and mice commonly use, most common first.
pub const FIXED: [&[u8]; 4] = [b"0000", b"1234", b"1111", b"8888"];

/// The longest PIN (Bluetooth 1.2: 16 bytes).
pub const MAX_PIN: usize = 16;

/// Where the pairing is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// The notice is up; the owner continues or cancels.
    Notice,
    /// A keyboard: the PIN is on screen, to be typed on it, then Enter.
    Typing,
    /// A headset or mouse: trying [`FIXED`]'s PIN at this index.
    Trying(u8),
    /// The fixed PINs all failed: the owner types the device's own.
    AskPin,
    /// Paired and bonded.
    Paired,
    /// Over without a bond.
    Failed(Why),
}

/// Why a pairing ended without a bond.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Not a keyboard, mouse or headset: PIN pairing isn't offered
    /// (files and networking wait for a secure dongle).
    NotOffered,
    /// The owner cancelled.
    Cancelled,
    /// The device didn't answer in time.
    TimedOut,
    /// The PIN typed was wrong (a keyboard: try again for a new one).
    WrongPin,
}

/// One pairing.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    kind: Kind,
    stage: Stage,
    pin: [u8; MAX_PIN],
    len: u8,
}

impl Flow {
    /// Pairing a device of `kind`.
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        let stage = if matches!(kind, Kind::Other) {
            Stage::Failed(Why::NotOffered)
        } else {
            Stage::Notice
        };
        Self {
            kind,
            stage,
            pin: [0; MAX_PIN],
            len: 0,
        }
    }

    /// Where it is.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// The PIN to give the radio now (empty before one is chosen).
    #[must_use]
    pub fn pin(&self) -> &[u8] {
        &self.pin[..usize::from(self.len)]
    }

    /// A keyboard's PIN as the screen shows it: four groups of four.
    #[must_use]
    pub fn groups(&self) -> [&[u8]; 4] {
        let p = self.pin();
        core::array::from_fn(|i| p.get(4 * i..(4 * i + 4).min(p.len())).unwrap_or(&[]))
    }

    /// The owner continued past the notice (or tried a keyboard again);
    /// `random` fresh from the OS's generator for each try (a keyboard's
    /// PIN is drawn from it; no PIN is ever derived from another).
    pub fn proceed(&mut self, random: &[u8; 32]) {
        match (self.stage, self.kind) {
            (Stage::Notice | Stage::Failed(Why::WrongPin), Kind::Keyboard) => {
                self.fresh_pin(random);
                self.stage = Stage::Typing;
            }
            (Stage::Notice, Kind::Mouse | Kind::Controller | Kind::Headset) => self.fixed(0),
            _ => {}
        }
    }

    /// The owner cancelled.
    pub fn cancel(&mut self) {
        if !self.over() {
            self.stage = Stage::Failed(Why::Cancelled);
        }
    }

    /// The radio paired and bonded.
    pub fn paired(&mut self) {
        if matches!(self.stage, Stage::Typing | Stage::Trying(_) | Stage::AskPin) {
            self.stage = Stage::Paired;
        }
    }

    /// The radio's pairing failed on the PIN: the next fixed PIN, or the
    /// owner's own; a keyboard's try is over (a new PIN on the next).
    pub fn wrong_pin(&mut self) {
        self.stage = match self.stage {
            Stage::Trying(i) if usize::from(i) + 1 < FIXED.len() => {
                self.fixed(i + 1);
                return;
            }
            Stage::Trying(_) => {
                self.len = 0;
                Stage::AskPin
            }
            Stage::Typing | Stage::AskPin => Stage::Failed(Why::WrongPin),
            s => s,
        };
    }

    /// The device stopped answering.
    pub fn timed_out(&mut self) {
        if !self.over() {
            self.stage = Stage::Failed(Why::TimedOut);
        }
    }

    /// A digit typed on the X51v while it asks for the device's PIN.
    pub fn digit(&mut self, d: u8) {
        if self.stage == Stage::AskPin && d.is_ascii_digit() && usize::from(self.len) < MAX_PIN {
            self.pin[usize::from(self.len)] = d;
            self.len += 1;
        }
    }

    /// The last digit taken back.
    pub fn erase(&mut self) {
        if self.stage == Stage::AskPin {
            self.len = self.len.saturating_sub(1);
        }
    }

    /// Whether the owner's PIN may be sent (one digit at least).
    #[must_use]
    pub fn ready(&self) -> bool {
        self.stage == Stage::AskPin && self.len > 0
    }

    fn over(&self) -> bool {
        matches!(self.stage, Stage::Paired | Stage::Failed(_))
    }

    fn fixed(&mut self, i: u8) {
        let p = FIXED[usize::from(i)];
        self.pin[..p.len()].copy_from_slice(p);
        self.len = p.len() as u8;
        self.stage = Stage::Trying(i);
    }

    /// 16 digits, each from a byte under 250 (so all ten equally likely);
    /// a byte of 250 or more is passed over. Should fewer than 16 of the
    /// 32 be under 250 (about once in 10^25), the rest take `byte % 10`
    /// from a second pass.
    fn fresh_pin(&mut self, random: &[u8; 32]) {
        let fair = random.iter().filter(|&&b| b < 250);
        for (d, b) in self.pin.iter_mut().zip(fair.chain(random.iter())) {
            *d = b'0' + b % 10;
        }
        self.len = MAX_PIN as u8;
    }
}
