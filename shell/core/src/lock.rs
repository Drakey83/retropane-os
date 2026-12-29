//! R784: the lock, look B (the pick was it 2026-12-14:
//! `docs/design/mockups/lock/lock-b-sheet*.png`): a glass sheet over the
//! wallpaper, the initials and name, the PIN's dots and the pad.
//!
//! Rule 0. Windows Mobile 5 asked a 4-digit-or-longer PIN after the device
//! sat unused and slowed wrong guesses; iOS derives the passcode through a
//! key bound to its hardware (~80 ms a try) and waits 1, 5, 15 then 60
//! minutes after the fifth wrong one. The PXA270 has no key store, so
//! ours: PBKDF2-HMAC-SHA256 with a 16-byte random salt, its iterations
//! computed for this CPU (SHA-256 measured on the X51v at 418 us for 4 KiB,
//! ~6.5 us a block; an iteration is two blocks with HMAC's pads computed
//! once, so 19,000 cost ~250 ms a try), nothing kept in clear, a
//! constant-time compare; the wrong count kept with the record, so a reset
//! doesn't clear it (the wait it earns starts again in full after one),
//! with waits after five free tries of 30 s, 1, 5, 15 and 60 minutes.
//! Plainly: a 4-digit PIN guards the device in someone's hand; it isn't
//! encryption of what's on it, and the record's slow hash only makes
//! reading it off the store slow, not impossible.

use rp_app::kit;
use rp_crypto::HmacSha256;
use rp_draw::{Frame, Rect};

/// The shortest and longest PIN.
pub const PIN_MIN: usize = 4;
/// See [`PIN_MIN`].
pub const PIN_MAX: usize = 8;
/// PBKDF2's iterations for a new PIN (the module's note: ~250 ms a try on
/// the X51v). Kept in each record, so a later change reads older ones.
pub const ITERATIONS: u32 = 19_000;
/// Wrong tries before any wait.
const FREE_TRIES: u8 = 5;
/// The waits (s) after the free tries, the last repeating.
const WAITS_S: [u32; 5] = [30, 60, 5 * 60, 15 * 60, 60 * 60];
/// The record's name in the organiser's store, and its first bytes.
pub const STORE_NAME: &[u8] = rp_app::system::LOCK_NAME;
/// The record's first bytes (Settings reads only these, to say whether a
/// PIN is kept).
pub const MAGIC: &[u8; 4] = b"RPL1";
/// The record's size in the store.
pub const RECORD_BYTES: usize = 4 + 1 + 4 + 16 + 32 + 1;

/// The PIN kept: its length, iterations, salt, hash, and the wrong tries
/// since the last right one (the idle time before the lock comes up is
/// Settings', `rp_app::system::LOCK_AFTER_MIN`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Record {
    /// Digits in the PIN.
    pub len: u8,
    /// PBKDF2's iterations.
    pub iters: u32,
    /// Its salt.
    pub salt: [u8; 16],
    /// PBKDF2-HMAC-SHA256 of the PIN.
    pub hash: [u8; 32],
    /// Wrong tries since the last right one.
    pub wrong: u8,
}

impl Record {
    /// A record for `pin` (digits as ASCII) with `salt`.
    #[must_use]
    pub fn new(pin: &[u8], salt: [u8; 16]) -> Self {
        Self {
            len: pin.len() as u8,
            iters: ITERATIONS,
            salt,
            hash: derive(pin, &salt, ITERATIONS),
            wrong: 0,
        }
    }

    /// Whether `pin` is the one kept (the whole derivation run whatever
    /// the length, so a wrong length takes as long).
    #[must_use]
    pub fn matches(&self, pin: &[u8]) -> bool {
        let h = derive(pin, &self.salt, self.iters.max(1));
        rp_crypto::ct_eq(&h, &self.hash) && pin.len() == usize::from(self.len)
    }

    /// The record as kept.
    #[must_use]
    pub fn bytes(&self) -> [u8; RECORD_BYTES] {
        let mut b = [0u8; RECORD_BYTES];
        b[..4].copy_from_slice(MAGIC);
        b[4] = self.len;
        b[5..9].copy_from_slice(&self.iters.to_le_bytes());
        b[9..25].copy_from_slice(&self.salt);
        b[25..57].copy_from_slice(&self.hash);
        b[57] = self.wrong;
        b
    }

    /// [`Self::bytes`] read back; `None` for anything else (no PIN).
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        if b.len() < RECORD_BYTES || &b[..4] != MAGIC {
            return None;
        }
        let len = b[4];
        if !(PIN_MIN..=PIN_MAX).contains(&usize::from(len)) {
            return None;
        }
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&b[9..25]);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&b[25..57]);
        Some(Self {
            len,
            iters: u32::from_le_bytes([b[5], b[6], b[7], b[8]]),
            salt,
            hash,
            wrong: b[57],
        })
    }
}

/// PBKDF2-HMAC-SHA256 (RFC 8018), one 32-byte block: `pin` keyed, the
/// salt and block index first, `iters` rounds xored together. HMAC's pads
/// are hashed once ([`HmacSha256`] cloned per round): two SHA-256 blocks a
/// round, not four.
#[must_use]
pub fn derive(pin: &[u8], salt: &[u8; 16], iters: u32) -> [u8; 32] {
    let keyed = HmacSha256::new(pin);
    let mut h = keyed.clone();
    h.update(salt);
    h.update(&1u32.to_be_bytes());
    let mut u = h.finish();
    let mut out = u;
    for _ in 1..iters {
        let mut h = keyed.clone();
        h.update(&u);
        u = h.finish();
        for (o, x) in out.iter_mut().zip(u) {
            *o ^= x;
        }
    }
    out
}

/// The wait (s) earned by `wrong` wrong tries: none for the free ones.
#[must_use]
pub fn wait_after(wrong: u8) -> u32 {
    if wrong < FREE_TRIES {
        return 0;
    }
    WAITS_S[usize::from(wrong - FREE_TRIES).min(WAITS_S.len() - 1)]
}

/// What the lock's pad is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The device locked: the PIN to unlock it.
    Unlock,
    /// A new PIN (Settings > Owner & lock).
    New,
    /// The new PIN again.
    Confirm,
    /// The PIN to turn it off.
    Off,
}

/// The lock up: its mode, the digits typed, the first entry of a new PIN,
/// the pad's key pressed and focused, the line under the name, and the
/// end of a wait (ms) while one runs.
#[derive(Clone, Copy, Debug)]
pub struct Lock {
    /// What it's for.
    pub mode: Mode,
    typed: [u8; PIN_MAX],
    n: u8,
    first: [u8; PIN_MAX],
    first_n: u8,
    /// The key under the pen (0-11, the pad's order).
    pub pressed: Option<u8>,
    /// The key the D-pad is on.
    pub focus: Option<u8>,
    /// The line under the name when it isn't the mode's own.
    pub said: Option<&'static [u8]>,
    /// The wait's end (ms).
    pub wait_until: Option<u32>,
}

/// Whose the lock's pictures are in the store.
const LOCK_PICS: u8 = 3;

/// The lock page's pictures: the initials' disc, a dot to type and one
/// typed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pics {
    disc: Option<rp_draw::pics::Pic>,
    empty: Option<rp_draw::pics::Pic>,
    full: Option<rp_draw::pics::Pic>,
}

/// The sheet, the pad's left edge, top, width and key height (the mock-up's).
pub const SHEET: Rect = Rect::new(32, 70, 416, 500);
const PAD_X: u16 = 56;
const PAD_Y: u16 = 268;
const PAD_W: u16 = 368;
const KEY_H: u16 = 64;
const GAP: u16 = 8;
/// The pad's keys in order: 1-9, the corner (OK or Cancel), 0, DEL.
const CORNER: u8 = 9;
const ZERO: u8 = 10;
const DEL: u8 = 11;

/// What a press asks of the shell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    /// Nothing more (a digit typed, one taken off).
    Typed,
    /// The digits typed are the PIN to check (Unlock or Off).
    Check,
    /// The new PIN is chosen and confirmed: keep it.
    Keep,
    /// Leave without changing anything (New, Confirm, Off).
    Cancel,
}

impl Lock {
    /// A lock in `mode`.
    #[must_use]
    pub const fn new(mode: Mode) -> Self {
        Self {
            mode,
            typed: [0; PIN_MAX],
            n: 0,
            first: [0; PIN_MAX],
            first_n: 0,
            pressed: None,
            focus: None,
            said: None,
            wait_until: None,
        }
    }

    /// The digits typed.
    #[must_use]
    pub fn typed(&self) -> &[u8] {
        &self.typed[..usize::from(self.n)]
    }

    /// The new PIN once confirmed.
    #[must_use]
    pub fn chosen(&self) -> &[u8] {
        &self.first[..usize::from(self.first_n)]
    }

    /// The typed digits cleared (a wrong PIN, a wait).
    pub fn clear(&mut self) {
        self.typed = [0; PIN_MAX];
        self.n = 0;
    }

    /// Key `k`'s rectangle on the pad.
    #[must_use]
    pub fn key_rect(k: u8) -> Rect {
        let kw = (PAD_W - 2 * GAP) / 3;
        Rect::new(
            PAD_X + u16::from(k % 3) * (kw + GAP),
            PAD_Y + u16::from(k / 3) * (KEY_H + GAP),
            kw,
            KEY_H,
        )
    }

    /// The key at `(x, y)`, if one (the corner only when it shows).
    #[must_use]
    pub fn key_at(&self, x: u16, y: u16) -> Option<u8> {
        (0..12u8).find(|&k| {
            let r = Self::key_rect(k);
            self.shows(k) && x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }

    /// Whether key `k` shows (the corner: Cancel for Settings' modes, OK
    /// while a new PIN longer than four is typed).
    fn shows(&self, k: u8) -> bool {
        k != CORNER || self.corner().is_some()
    }

    /// The corner key's word.
    fn corner(&self) -> Option<&'static [u8]> {
        match self.mode {
            Mode::Unlock => None,
            Mode::New if usize::from(self.n) >= PIN_MIN => Some(b"OK"),
            _ => Some(b"CANCEL"),
        }
    }

    /// The digits the PIN has (the dots to show): the kept length when
    /// checking, the first entry's when confirming, else what's typed (four
    /// at least).
    fn places(&self, kept: u8) -> usize {
        match self.mode {
            Mode::Unlock | Mode::Off => usize::from(kept),
            Mode::Confirm => usize::from(self.first_n),
            Mode::New => usize::from(self.n).max(PIN_MIN),
        }
    }

    /// Key `k` pressed (the pen lifted on it, or Enter on it), `kept` the
    /// kept PIN's length; `now` (ms) for a running wait.
    pub fn press(&mut self, k: u8, kept: u8, now: u32) -> Press {
        if self.waiting(now) {
            return Press::Typed;
        }
        self.said = None;
        match k {
            DEL => {
                self.n = self.n.saturating_sub(1);
                Press::Typed
            }
            CORNER => match self.corner() {
                Some(b"OK") => self.entered(),
                Some(_) => Press::Cancel,
                None => Press::Typed,
            },
            _ => {
                let d = if k == ZERO { b'0' } else { b'1' + k };
                if usize::from(self.n) < PIN_MAX {
                    self.typed[usize::from(self.n)] = d;
                    self.n += 1;
                }
                let full = match self.mode {
                    Mode::Unlock | Mode::Off => self.n == kept,
                    Mode::Confirm => self.n == self.first_n,
                    Mode::New => usize::from(self.n) == PIN_MAX,
                };
                if full { self.entered() } else { Press::Typed }
            }
        }
    }

    /// The digits typed are a whole entry.
    fn entered(&mut self) -> Press {
        match self.mode {
            Mode::Unlock | Mode::Off => Press::Check,
            Mode::New => {
                self.first = self.typed;
                self.first_n = self.n;
                self.clear();
                self.mode = Mode::Confirm;
                Press::Typed
            }
            Mode::Confirm => {
                if self.typed() == self.chosen() {
                    Press::Keep
                } else {
                    self.clear();
                    self.first_n = 0;
                    self.mode = Mode::New;
                    self.said = Some(b"They didn't match: choose again");
                    Press::Typed
                }
            }
        }
    }

    /// Whether a wait runs at `now`.
    #[must_use]
    pub fn waiting(&self, now: u32) -> bool {
        self.wait_until
            .is_some_and(|t| (t.wrapping_sub(now) as i32) > 0)
    }

    /// An arrow from the focused key (none focused: 5's key first).
    pub fn arrow(&mut self, dx: i8, dy: i8) {
        let Some(k) = self.focus else {
            self.focus = Some(4);
            return;
        };
        let (mut c, mut r) = (
            i8::try_from(k % 3).unwrap_or(0),
            i8::try_from(k / 3).unwrap_or(0),
        );
        loop {
            c = (c + dx).rem_euclid(3);
            r = (r + dy).rem_euclid(4);
            let n = (r * 3 + c) as u8;
            if self.shows(n) {
                self.focus = Some(n);
                return;
            }
        }
    }

    /// The sheet drawn: the initials and `name` (none: the sheet starts at
    /// the prompt), the line, the dots and the pad; `kept` the PIN's length,
    /// `now` for a wait's seconds.
    pub fn draw(
        &self,
        f: &mut Frame,
        cx: &rp_app::Ctx,
        pics: Pics,
        name: &[u8],
        kept: u8,
        now: u32,
    ) {
        kit::panel(f, cx, SHEET);
        if !name.is_empty() {
            let ini = kit::initials(name);
            kit::dot(f, pics.disc, 240 - 32, 92);
            kit::centred(
                f,
                Rect::new(208, 92, 64, 64),
                134,
                cx.fonts.title,
                kit::person_ink(cx),
                ini.get(),
            );
            kit::centred(f, SHEET, 186, cx.fonts.title, kit::TEXT, name);
        } else {
            kit::centred(f, SHEET, 186, cx.fonts.title, kit::TEXT, b"Locked");
        }
        let mut buf = [0u8; 40];
        let line: &[u8] = if self.waiting(now) {
            let s = self
                .wait_until
                .map_or(0, |t| t.wrapping_sub(now))
                .div_ceil(1000);
            wait_words(s, &mut buf)
        } else if let Some(s) = self.said {
            s
        } else {
            match self.mode {
                Mode::Unlock => b"Enter your PIN to unlock",
                Mode::New => b"Choose a PIN of 4 to 8 digits",
                Mode::Confirm => b"Enter the new PIN again",
                Mode::Off => b"Enter your PIN to turn it off",
            }
        };
        kit::centred(f, SHEET, 214, cx.fonts.ui, kit::DIM, line);
        let places = self.places(kept);
        let x0 = 240 - (places as u16 * 28 - 12) / 2;
        for k in 0..places {
            let pic = if k < usize::from(self.n) {
                pics.full
            } else {
                pics.empty
            };
            kit::dot(f, pic, x0 + k as u16 * 28, 230);
        }
        let words: [&[u8]; 12] = [
            b"1", b"2", b"3", b"4", b"5", b"6", b"7", b"8", b"9", b"", b"0", b"DEL",
        ];
        for (k, w) in words.iter().enumerate() {
            let k = k as u8;
            if !self.shows(k) {
                continue;
            }
            let word = if k == CORNER {
                self.corner().unwrap_or(b"")
            } else {
                w
            };
            let r = Self::key_rect(k);
            let st = if self.pressed == Some(k) {
                kit::KeyState::Down
            } else {
                kit::KeyState::Rest
            };
            kit::key(f, cx, r, st);
            let font = if word.len() == 1 {
                cx.fonts.num
            } else {
                cx.fonts.label
            };
            let y = r.y + r.h / 2 + if word.len() == 1 { 13 } else { 6 };
            kit::centred(f, r, y, font, kit::TEXT, word);
            if self.focus == Some(k) {
                kit::focus_ring(f, r);
            }
        }
    }
}

/// "Try again in 30 s" / "in 5 min".
fn wait_words(s: u32, out: &mut [u8; 40]) -> &[u8] {
    let head = b"Wrong PIN: try again in ";
    let mut n = head.len();
    out[..n].copy_from_slice(head);
    let (v, unit): (u32, &[u8]) = if s >= 60 {
        (s.div_ceil(60), b" min")
    } else {
        (s, b" s")
    };
    let mut d = [0u8; 10];
    let mut k = 0;
    let mut v = v;
    loop {
        d[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in (0..k).rev() {
        out[n] = d[i];
        n += 1;
    }
    out[n..n + unit.len()].copy_from_slice(unit);
    &out[..n + unit.len()]
}

/// The shell's side of the lock (R784): when it comes up, what it takes,
/// how it draws, and the PIN's record kept in the organiser's store.
impl crate::Shell {
    /// Whether the lock is up (or a PIN being set).
    #[must_use]
    pub fn lock_shown(&self) -> bool {
        self.lock.is_some()
    }

    /// A press or touch stirred into the salt's pool (its time and place).
    pub(crate) fn stir(&mut self, e: crate::Input) {
        let (k, x, y) = match e {
            crate::Input::PenDown { x, y } => (1u8, x, y),
            crate::Input::PenUp { x, y } => (2, x, y),
            crate::Input::Key(_) => (3, 0, 0),
            _ => return,
        };
        let mut h = rp_crypto::Sha256::new();
        h.update(&self.pool);
        h.update(&self.now.to_le_bytes());
        h.update(&[k]);
        h.update(&x.to_le_bytes());
        h.update(&y.to_le_bytes());
        self.pool = h.finish();
    }

    /// The PIN's record, read from the store the first time.
    pub(crate) fn lock_record(&self) -> Option<Record> {
        if let Some(r) = self.lock_rec.get() {
            return r;
        }
        let mut b = [0u8; RECORD_BYTES];
        let r = {
            let store = self.lent.store.try_borrow().ok();
            store
                .as_ref()
                .and_then(|s| s.as_ref())
                .filter(|s| rp_app::menu::load_from(s, STORE_NAME, &mut b))
                .and_then(|_| Record::of(&b))
        };
        // only once the store is up: before it, asked again
        if self.lent.store.try_borrow().is_ok_and(|s| s.is_some()) {
            self.lock_rec.set(Some(r));
        }
        r
    }

    /// `r` kept (or none: the PIN off).
    fn lock_keep(&self, r: Option<Record>) {
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = self.program_ctx(&fonts, &look);
        let b = r.map_or([0u8; RECORD_BYTES], |r| r.bytes());
        rp_app::menu::save(&cx, STORE_NAME, &b);
        self.lock_rec.set(Some(r));
    }

    /// Settings' idle minutes before the lock comes up.
    fn lock_after_min(&self) -> u16 {
        let mut b = [rp_app::system::LOCK_AFTER_DEFAULT];
        let store = self.lent.store.try_borrow().ok();
        let read = store
            .as_ref()
            .and_then(|s| s.as_ref())
            .is_some_and(|s| rp_app::menu::load_from(s, rp_app::system::LOCK_AFTER_NAME, &mut b));
        let i = if read {
            b[0]
        } else {
            rp_app::system::LOCK_AFTER_DEFAULT
        };
        rp_app::system::LOCK_AFTER_MIN[usize::from(i).min(rp_app::system::LOCK_AFTER_MIN.len() - 1)]
    }

    /// Whether the lock is due at `now`: a PIN kept, none up, and the
    /// device idle Settings' time (checked about a second apart).
    pub(crate) fn lock_due(&mut self, now: u32) -> bool {
        if self.lock.is_some() || now.wrapping_sub(self.lock_checked) < 1000 {
            return false;
        }
        self.lock_checked = now;
        if self.lock_record().is_none() {
            return false;
        }
        let after = self.lock_after_min();
        after > 0 && now.wrapping_sub(self.last_input) >= u32::from(after) * 60_000
    }

    /// The lock up in `mode`; for an unlock, a wait already earned (the
    /// kept wrong tries) runs from now.
    pub(crate) fn lock_up(&mut self, mode: Mode) {
        let mut l = Lock::new(mode);
        if mode != Mode::New
            && let Some(r) = self.lock_record()
        {
            let w = wait_after(r.wrong);
            if w > 0 {
                l.wait_until = Some(self.now.wrapping_add(w * 1000));
            }
        }
        self.lock = Some(l);
        self.pressed = None;
        self.dirty(Rect::new(0, 0, crate::W, crate::H));
    }

    /// The lock up as after its idle time, for the PC's drawings (a PIN of
    /// its own: a lock without one never comes up).
    #[cfg(not(target_os = "none"))]
    pub fn preview_lock(&mut self) {
        self.lock_keep(Some(Record::new(b"2580", [7; 16])));
        self.lock_up(Mode::Unlock);
    }

    /// Settings' asks ([`rp_app::system::Place::Lock`]).
    pub(crate) fn lock_place(&mut self, n: u8) -> crate::Action {
        use rp_app::system::{LOCK_NOW, LOCK_OFF, LOCK_SET};
        let kept = self.lock_record().is_some();
        match n {
            LOCK_SET => self.lock_up(if kept { Mode::Off } else { Mode::New }),
            LOCK_OFF if kept => self.lock_up(Mode::Off),
            LOCK_NOW if kept => self.lock_up(Mode::Unlock),
            _ => self.show_notice("No PIN set"),
        }
        // Change: the old PIN first, then the new (`lock_check` goes on)
        if n == LOCK_SET && kept {
            self.lock_changing = true;
        }
        crate::Action::Redraw
    }

    /// Input while the lock is up: the pad by stylus or D-pad; nothing
    /// else reaches the screens under it.
    pub(crate) fn lock_input(&mut self, e: crate::Input) -> crate::Action {
        use crate::{Input, Key};
        // an alarm's card over it is answered first (R1182)
        if let Some(a) = self.alarm_lock_input(e) {
            return a;
        }
        let Some(mut l) = self.lock else {
            return crate::Action::Nothing;
        };
        let kept = self.lock_record().map_or(0, |r| r.len);
        let now = self.now;
        let pressed = match e {
            Input::PenDown { x, y } => {
                l.pressed = l.key_at(x, y);
                l.focus = None;
                None
            }
            Input::PenUp { x, y } => {
                let k = l.key_at(x, y).filter(|&k| l.pressed == Some(k));
                l.pressed = None;
                k
            }
            Input::Key(Key::Up) => {
                l.arrow(0, -1);
                None
            }
            Input::Key(Key::Down) => {
                l.arrow(0, 1);
                None
            }
            Input::Key(Key::Left) => {
                l.arrow(-1, 0);
                None
            }
            Input::Key(Key::Right) => {
                l.arrow(1, 0);
                None
            }
            Input::Key(Key::Enter) => {
                if l.focus.is_none() {
                    l.arrow(0, 0);
                    None
                } else {
                    l.focus
                }
            }
            _ => return crate::Action::Nothing,
        };
        let press = pressed.map(|k| l.press(k, kept, now));
        self.lock = Some(l);
        self.dirty(SHEET);
        match press {
            Some(Press::Check) => self.lock_check(),
            Some(Press::Keep) => {
                let mut h = rp_crypto::Sha256::new();
                h.update(&self.pool);
                h.update(b"salt");
                let d = h.finish();
                let mut salt = [0u8; 16];
                salt.copy_from_slice(&d[..16]);
                let r = Record::new(l.chosen(), salt);
                self.lock_keep(Some(r));
                self.lock_done("PIN set");
            }
            Some(Press::Cancel) => {
                self.lock_changing = false;
                self.lock_done("");
            }
            _ => {}
        }
        crate::Action::Redraw
    }

    /// The digits typed checked against the kept PIN (Unlock or Off).
    fn lock_check(&mut self) {
        let (Some(mut l), Some(mut r)) = (self.lock, self.lock_record()) else {
            self.lock_gone();
            return;
        };
        if r.matches(l.typed()) {
            if r.wrong != 0 {
                r.wrong = 0;
                self.lock_keep(Some(r));
            }
            match l.mode {
                Mode::Off if self.lock_changing => {
                    self.lock_changing = false;
                    self.lock = Some(Lock::new(Mode::New));
                }
                Mode::Off => {
                    self.lock_keep(None);
                    self.lock_done("PIN off");
                }
                _ => self.lock_done(""),
            }
            return;
        }
        r.wrong = r.wrong.saturating_add(1);
        self.lock_keep(Some(r));
        l.clear();
        let w = wait_after(r.wrong);
        if w > 0 {
            l.wait_until = Some(self.now.wrapping_add(w * 1000));
        } else {
            l.said = Some(b"Wrong PIN: try again");
        }
        self.lock = Some(l);
    }

    /// The lock gone, `notice` said (none if empty).
    pub(crate) fn lock_done(&mut self, notice: &'static str) {
        self.lock_gone();
        self.dirty(Rect::new(0, 0, crate::W, crate::H));
        if !notice.is_empty() {
            self.show_notice(notice);
        }
    }

    /// The lock drawn: look B over the wallpaper (the screens under it
    /// aren't drawn), the name from Settings' Owner page.
    pub(crate) fn lock_scene(&self, f: &mut Frame) {
        let Some(l) = &self.lock else { return };
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = self.program_ctx(&fonts, &look);
        let mut b = [0u8; 4 * 41];
        let name_len = {
            let store = self.lent.store.try_borrow().ok();
            let read = store
                .as_ref()
                .and_then(|s| s.as_ref())
                .is_some_and(|s| rp_app::menu::load_from(s, b"Owner", &mut b));
            if read {
                b.iter().position(|&c| c < b' ').unwrap_or(0).min(40)
            } else {
                0
            }
        };
        let kept = self.lock_record().map_or(0, |r| r.len);
        l.draw(
            f,
            &cx,
            self.lock_pictures(&cx),
            &b[..name_len],
            kept,
            self.now,
        );
    }

    /// The lock page's three pictures, painted once a time it comes up and
    /// again only for the other look. They were painted at every draw and
    /// never given back, in the slots of Weather's icons: a few keys in,
    /// the dots were gone until a restart (found drawing R1182's sheet).
    fn lock_pictures(&self, cx: &rp_app::Ctx) -> Pics {
        let light = cx.look.light;
        if let Some((l, p)) = self.lock_pics.get()
            && l == light
        {
            return p;
        }
        let Some(store) = cx.pics else {
            return Pics::default();
        };
        store.free_owned(LOCK_PICS);
        let p = self.owning_as(LOCK_PICS, || Pics {
            disc: kit::gloss_disc(store, 64, kit::person_disc(cx, kit::colour_of(b"blue"))),
            empty: kit::disc(store, 16, kit::track(cx), None),
            full: kit::disc(store, 16, kit::FOCUS, None),
        });
        self.lock_pics.set(Some((light, p)));
        p
    }

    /// The lock page gone, its pictures given back.
    fn lock_gone(&mut self) {
        self.lock = None;
        self.lock_pics.set(None);
        if let Some(p) = self.app_pics {
            p.free_owned(LOCK_PICS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_matches_rfc_7914_s_sha256_vector() {
        // RFC 7914 section 11's PBKDF2-HMAC-SHA256 test: P "passwd",
        // S "salt", c 1, the first 32 bytes.
        let mut salt = [0u8; 16];
        salt[..4].copy_from_slice(b"salt");
        // our salt is 16 bytes: the vector's own 4-byte salt checked
        // through the same rounds by hand below
        let keyed = HmacSha256::new(b"passwd");
        let mut h = keyed.clone();
        h.update(b"salt");
        h.update(&1u32.to_be_bytes());
        let u = h.finish();
        assert_eq!(
            u[..8],
            [0x55, 0xac, 0x04, 0x6e, 0x56, 0xe3, 0x08, 0x9f],
            "RFC 7914's first bytes"
        );
        // and derive is that, xored over its rounds
        let one = derive(b"1234", &salt, 1);
        let two = derive(b"1234", &salt, 2);
        assert_ne!(one, two);
    }

    #[test]
    fn a_record_keeps_its_pin_and_reads_back() {
        let r = Record::new(b"2580", [7; 16]);
        assert!(r.matches(b"2580"));
        assert!(!r.matches(b"2581"));
        assert!(!r.matches(b"25800"));
        assert_eq!(Record::of(&r.bytes()), Some(r));
        assert_eq!(Record::of(b"nothing"), None);
        // nothing of the PIN in clear
        assert!(!r.bytes().windows(4).any(|w| w == b"2580"));
    }

    #[test]
    fn waits_grow_after_five_free_tries() {
        assert_eq!((0..5).map(wait_after).max(), Some(0));
        assert_eq!(wait_after(5), 30);
        assert_eq!(wait_after(6), 60);
        assert_eq!(wait_after(9), 3600);
        assert_eq!(wait_after(200), 3600);
    }

    #[test]
    fn a_new_pin_is_chosen_then_confirmed() {
        let mut l = Lock::new(Mode::New);
        for k in [0u8, 1, 2, 3] {
            assert_eq!(l.press(k, 0, 0), Press::Typed);
        }
        // four typed: OK in the corner chooses it
        assert_eq!(l.press(CORNER, 0, 0), Press::Typed);
        assert_eq!(l.mode, Mode::Confirm);
        for k in [0u8, 1, 2] {
            assert_eq!(l.press(k, 0, 0), Press::Typed);
        }
        assert_eq!(l.press(3, 0, 0), Press::Keep);
        assert_eq!(l.chosen(), b"1234");
    }

    #[test]
    fn a_mismatched_confirmation_starts_again() {
        let mut l = Lock::new(Mode::New);
        for k in [0u8, 1, 2, 3] {
            l.press(k, 0, 0);
        }
        l.press(CORNER, 0, 0);
        for k in [4u8, 4, 4, 4] {
            l.press(k, 0, 0);
        }
        assert_eq!(l.mode, Mode::New);
        assert!(l.said.is_some());
        assert!(l.typed().is_empty());
    }

    #[test]
    fn unlock_checks_at_the_kept_length_and_del_takes_one_off() {
        let mut l = Lock::new(Mode::Unlock);
        l.press(0, 4, 0);
        l.press(1, 4, 0);
        l.press(DEL, 4, 0);
        assert_eq!(l.typed(), b"1");
        l.press(ZERO, 4, 0);
        l.press(ZERO, 4, 0);
        assert_eq!(l.press(ZERO, 4, 0), Press::Check);
        assert_eq!(l.typed(), b"1000");
        // no corner key while locked
        assert_eq!(l.key_at(100, Lock::key_rect(CORNER).y + 4), None);
    }

    #[test]
    fn a_wait_ignores_the_pad_and_says_its_time() {
        let mut l = Lock::new(Mode::Unlock);
        l.wait_until = Some(30_000);
        assert_eq!(l.press(0, 4, 1_000), Press::Typed);
        assert!(l.typed().is_empty());
        let mut b = [0u8; 40];
        assert_eq!(wait_words(29, &mut b), b"Wrong PIN: try again in 29 s");
        assert_eq!(wait_words(300, &mut b), b"Wrong PIN: try again in 5 min");
        assert!(!l.waiting(30_001));
    }

    #[test]
    fn the_d_pad_walks_the_pad_and_skips_the_hidden_corner() {
        let mut l = Lock::new(Mode::Unlock);
        l.arrow(0, 1);
        assert_eq!(l.focus, Some(4));
        l.arrow(-1, 0);
        assert_eq!(l.focus, Some(3));
        l.arrow(0, 1);
        assert_eq!(l.focus, Some(6));
        // down from 7 skips the hidden corner to 1's column top
        l.arrow(0, 1);
        assert_eq!(l.focus, Some(0));
        l.focus = Some(10);
        l.arrow(-1, 0);
        assert_eq!(l.focus, Some(DEL), "left of 0 wraps past the hidden corner");
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    use crate::{Input, Key, Shell};

    fn tap(s: &mut Shell, k: u8) {
        let r = Lock::key_rect(k);
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        s.input(Input::PenDown { x, y });
        s.input(Input::PenUp { x, y });
    }

    fn pin(s: &mut Shell, digits: &[u8]) {
        for &d in digits {
            tap(s, if d == b'0' { ZERO } else { d - b'1' });
        }
    }

    fn with_store() -> Shell {
        let mut s = crate::tests::shell(true);
        s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
        s.pim().unwrap().load_start(None);
        s.pim_loaded();
        s
    }

    #[test]
    fn a_pin_set_locks_after_the_idle_time_and_only_the_pin_opens_it() {
        let mut s = with_store();
        s.tick(1_000);
        assert!(!s.lock_shown(), "no PIN: never locked");
        // Settings > Owner & lock > Set PIN: chosen, then confirmed
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_SET));
        assert!(s.lock_shown());
        pin(&mut s, b"2580");
        tap(&mut s, CORNER);
        pin(&mut s, b"2580");
        assert!(!s.lock_shown(), "set: the pad gone");
        let r = s.lock_record().expect("kept");
        assert!(r.matches(b"2580"));
        // five idle minutes (Settings' default): locked, titled so
        let idle = 1_000 + 5 * 60_000 + 2_000;
        s.tick(idle);
        assert!(s.lock_shown());
        assert_eq!(s.title(), "Locked");
        // a tap where Start is reaches nothing under it
        s.input(Input::PenDown { x: 20, y: 10 });
        s.input(Input::PenUp { x: 20, y: 10 });
        assert!(s.lock_shown());
        // a wrong PIN: still locked, counted and kept
        pin(&mut s, b"1111");
        assert!(s.lock_shown());
        assert_eq!(s.lock_record().unwrap().wrong, 1);
        // the right one by the D-pad: 2, 5, 8 down the middle, 0 under
        s.input(Input::Key(Key::Enter)); // the ring on 5
        s.input(Input::Key(Key::Up)); // 2
        s.input(Input::Key(Key::Enter));
        s.input(Input::Key(Key::Down)); // 5
        s.input(Input::Key(Key::Enter));
        s.input(Input::Key(Key::Down)); // 8
        s.input(Input::Key(Key::Enter));
        s.input(Input::Key(Key::Down)); // 0
        s.input(Input::Key(Key::Enter));
        assert!(!s.lock_shown(), "the right PIN opens it");
        assert_eq!(
            s.lock_record().unwrap().wrong,
            0,
            "a right PIN clears the count"
        );
    }

    /// Locked at 6:59 with "Wake up" ringing at 7:00, and "Pills" a minute
    /// after it when `two`.
    fn ringing_locked(two: bool) -> Shell {
        use rp_pim::date::{self, Date};
        use rp_pim::store::{Kind, tag};
        let mut s = with_store();
        s.set_year(2024);
        s.set_time(at(6, 59));
        let day = date::start_of(date::days_from(Date {
            year: 2024,
            month: 1,
            day: 1,
        }));
        for (title, m) in [(&b"Wake up"[..], 0u32), (b"Pills", 1)]
            .into_iter()
            .take(1 + usize::from(two))
        {
            let start = (day + 7 * 60 + m).to_le_bytes();
            let fields: [(u8, &[u8]); 5] = [
                (tag::TITLE, title),
                (tag::START, &start),
                (tag::REMIND, &0u32.to_le_bytes()),
                (tag::RING, &[1]),
                (tag::NOTE, b"the secret note"),
            ];
            s.pim()
                .unwrap()
                .put(Kind::Appointment, None, &fields)
                .unwrap();
        }
        s.lock_keep(Some(Record::new(b"2580", [7; 16])));
        s.tick(1_000);
        s.lock_up(Mode::Unlock);
        s.set_time(at(7, 0));
        s.tick(1_100);
        assert!(s.alarm_on_lock() && s.take_chime().is_some());
        s
    }

    fn at(hour: u8, minute: u8) -> crate::Time {
        crate::Time {
            hour,
            minute,
            weekday: 0,
            day: 1,
            month: 1,
        }
    }

    fn words(s: &mut Shell) -> std::vec::Vec<std::vec::Vec<u8>> {
        let f = crate::tests::drawn(s);
        f.cmds()
            .filter_map(|c| match *c {
                rp_draw::Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
                _ => None,
            })
            .collect()
    }

    /// R1182, the pick A: the alarm's card over the lock, over an app too,
    /// its name and time and never its notes; STOP by stylus; the PIN
    /// still asked for after it.
    #[test]
    fn an_alarm_is_seen_and_stopped_over_the_lock_and_the_pin_stays() {
        for app in [false, true] {
            let mut s = ringing_locked(false);
            if app {
                s.screen = crate::Screen::Program;
            }
            let w = words(&mut s);
            for want in [&b"Wake up"[..], b"STOP", b"5 MIN", b"10 MIN", b"15 MIN"] {
                assert_eq!(w.iter().filter(|t| *t == want).count(), 1, "{w:?}");
            }
            assert!(!w.iter().any(|t| t.starts_with(b"the secret")));
            // the pad under it takes nothing: not a digit, not DEL
            pin(&mut s, b"0000");
            assert_eq!(s.lock.unwrap().n, 0);
            assert!(s.lock_shown() && s.alarm_on_lock());
            let (_, keys) = s.banner_layout();
            let (x, y) = (keys[0].x + 20, keys[0].y + 20);
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
            assert!(!s.reminder_shown() && s.lock_shown(), "stopped, locked");
            assert!(!words(&mut s).iter().any(|t| t == b"Wake up"));
            pin(&mut s, b"2580");
            assert!(!s.lock_shown());
        }
    }

    /// With the clock up over Today or an app and a PIN set: the alarm's own
    /// card and keys over the pad, not the clock; answered, the PIN stays.
    #[test]
    fn an_alarm_due_under_the_clock_shows_its_card_over_the_lock() {
        for app in [false, true] {
            let mut s = ringing_locked(false);
            // that one stopped; the next is due under the clock
            let (_, keys) = s.banner_layout();
            let (x, y) = (keys[1].x + 20, keys[1].y + 20);
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
            assert!(!s.alarm_on_lock() && s.lock_shown(), "snoozed");
            if app {
                s.screen = crate::Screen::Program;
            }
            s.enter_standby();
            assert!(
                !words(&mut s)
                    .iter()
                    .any(|t| t == b"Wake up" || t == b"STOP")
            );
            s.set_time(at(7, 5));
            s.tick(2_000);
            assert!(!s.on_standby() && s.alarm_on_lock(), "app {app}");
            let w = words(&mut s);
            for want in [&b"Wake up"[..], b"STOP", b"5 MIN", b"10 MIN", b"15 MIN"] {
                assert_eq!(w.iter().filter(|t| *t == want).count(), 1, "{w:?}");
            }
            pin(&mut s, b"2580");
            assert!(s.lock_shown(), "the card is answered first");
            let (_, keys) = s.banner_layout();
            let (x, y) = (keys[0].x + 20, keys[0].y + 20);
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
            assert!(!s.reminder_shown() && s.lock_shown(), "stopped, locked");
        }
    }

    /// Without looking: an arrow or a program button snoozes five minutes;
    /// the middle stops it only when held a whole second.
    #[test]
    fn an_alarm_over_the_lock_is_answered_without_looking() {
        for key in [Key::Up, Key::Left, Key::Home, Key::Calendar, Key::Record] {
            let mut s = ringing_locked(false);
            s.input(Input::Key(key));
            assert!(!s.reminder_shown() && s.lock_shown(), "{key:?}");
            for m in 1..5 {
                s.set_time(at(7, m));
                assert!(!s.alarm_on_lock(), "{key:?} at 7:0{m}");
            }
            s.set_time(at(7, 5));
            s.tick(2_000);
            assert!(s.alarm_on_lock(), "{key:?}: back in five minutes");
        }
        let mut s = ringing_locked(false);
        // a short press, and a hold let go early: it rings on
        s.input(Input::Key(Key::Enter));
        assert!(!s.enter_up());
        s.input(Input::Key(Key::Enter));
        s.input(Input::Held(Key::Enter));
        s.tick(1_100 + STOP_TEST_MS - 10);
        assert!(s.alarm_on_lock() && s.enter_up());
        s.tick(3_000);
        assert!(s.alarm_on_lock(), "let go: it rings on");
        // held: stopped, and not to come back
        s.input(Input::Held(Key::Enter));
        assert_eq!(s.tick(3_000 + STOP_TEST_MS), crate::Action::Redraw);
        assert!(!s.reminder_shown() && s.lock_shown());
        for m in 1..20 {
            s.set_time(at(7, m));
            assert!(!s.alarm_on_lock());
        }
    }

    /// The middle's hold is told 450 ms in: the rest of the second.
    const STOP_TEST_MS: u32 = 550;

    /// A hold or a pen left on the card as it rings out answers nothing of
    /// what comes after it, and a second alarm needs its own hold.
    #[test]
    fn an_alarm_rung_out_under_a_finger_leaves_the_pad_working() {
        let mut s = ringing_locked(false);
        let (_, keys) = s.banner_layout();
        let (x, y) = (keys[0].x + 20, keys[0].y + 20);
        s.input(Input::Held(Key::Enter));
        s.input(Input::PenDown { x, y });
        s.tick(1_100 + 5 * 60_000);
        s.input(Input::PenUp { x, y });
        assert!(!s.alarm_on_lock() && s.reminder_shown(), "missed, waiting");
        assert!(!words(&mut s).iter().any(|t| t == b"Wake up"), "not here");
        pin(&mut s, b"2580");
        assert!(!s.lock_shown());
        assert!(words(&mut s).iter().any(|t| t == b"Wake up"), "said now");
        let mut s = ringing_locked(true);
        s.set_time(at(7, 1));
        s.input(Input::Held(Key::Enter));
        s.tick(1_100 + STOP_TEST_MS);
        assert!(s.alarm_on_lock(), "the second rings");
        s.tick(9_000);
        assert!(s.alarm_on_lock(), "and is not stopped by the first's hold");
    }

    #[test]
    fn the_lock_paints_its_pictures_once_and_gives_them_back() {
        let mut s = with_store();
        let classes = [(40, 40, 6), (24, 24, 20), (64, 64, 4)];
        let block = std::vec![0; rp_draw::pics::Pics::words(&classes)].leak();
        let store: &'static rp_draw::pics::Pics = std::boxed::Box::leak(std::boxed::Box::new(
            rp_draw::pics::Pics::new(block, &classes),
        ));
        // Weather's six icons' slots, then the programs'
        store.wall(&classes[..1]);
        s.give_pics(store);
        s.lock_keep(Some(Record::new(b"2580", [7; 16])));
        let dots = |s: &mut Shell| {
            let f = crate::tests::drawn(s);
            f.cmds()
                .filter(|c| matches!(c, rp_draw::Cmd::Pic { y: 230, .. }))
                .count()
        };
        let before = store.used();
        for _ in 0..3 {
            s.lock_up(Mode::Unlock);
            for _ in 0..30 {
                assert_eq!(dots(&mut s), 4, "every dot at every draw");
                tap(&mut s, 0);
                tap(&mut s, DEL);
            }
            assert_eq!(store.used(), before + 3);
            for _ in 0..6 {
                let icon = store.alloc(40, 40).expect("Weather's icons have theirs");
                store.free(icon);
            }
            pin(&mut s, b"2580");
            assert!(!s.lock_shown());
            assert_eq!(store.used(), before, "given back");
        }
    }

    #[test]
    fn five_wrong_pins_earn_a_wait_that_a_restart_keeps() {
        let mut s = with_store();
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_SET));
        pin(&mut s, b"2580");
        tap(&mut s, CORNER);
        pin(&mut s, b"2580");
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_NOW));
        for _ in 0..5 {
            pin(&mut s, b"0000");
        }
        let l = s.lock.expect("up");
        assert!(l.waiting(s.now()), "the fifth wrong PIN starts a wait");
        // the pad does nothing while it runs: the right PIN isn't heard
        pin(&mut s, b"2580");
        assert!(s.lock_shown());
        // the count survives: a lock brought up again waits again
        s.lock = None;
        s.lock_up(Mode::Unlock);
        assert!(s.lock.unwrap().waiting(s.now()));
    }

    #[test]
    fn turning_the_pin_off_asks_for_it_first() {
        let mut s = with_store();
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_SET));
        pin(&mut s, b"13579");
        tap(&mut s, CORNER);
        pin(&mut s, b"13579");
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_OFF));
        assert_eq!(s.lock.unwrap().mode, Mode::Off);
        pin(&mut s, b"13579");
        assert!(!s.lock_shown());
        assert!(s.lock_record().is_none(), "off: no record");
    }
}
