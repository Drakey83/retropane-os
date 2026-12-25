//! Finding devices: an inquiry with signal strength, each device listed as
//! it answers (nearest first), then their names, one request at a time.
//! A machine with no I/O: [`Inquiry::start`], then every event and a tick
//! now and then; each [`Do::Send`] is an H4 command packet to send.

use crate::event::{self, Event, Found};
use crate::{Addr, command, op};

/// Devices listed at most (the rest of a crowded room: the farthest).
pub const DEVICES: usize = 16;
/// A name's bytes kept (cut at a character's start).
pub const NAME: usize = 32;
/// Names remembered from earlier looks.
pub const KNOWN: usize = 8;
/// The inquiry's length in 1.28 s units: 5.12 s (Windows Mobile: 8,
/// 10.24 s).
pub const LENGTH: u8 = 4;
/// How long a search keeps looking: inquiry after inquiry (each
/// [`LENGTH`]), the new devices named between them, until this long since
/// it began (R757: one 5.12 s inquiry missed the owner's A50 in pairing
/// mode, kit os-0026; an inquiry needs about 10.24 s to find every device
/// in range reliably, and Wi-Fi shares the air; iOS and Android look all
/// the while their page is open, ours stops by itself for the battery).
pub const SEARCH_MS: u32 = 30_000;
/// The General Inquiry Access Code's LAP (0x9E8B33), least byte first.
const GIAC: [u8; 3] = [0x33, 0x8B, 0x9E];
/// No Inquiry Complete this long after the inquiry's own end: the radio
/// is taken as done (a lost event never hangs the list).
const SLACK_MS: u32 = 2000;
/// A name request unanswered this long: the next one (the radio's page
/// timeout is 5.12 s by default).
const NAME_MS: u32 = 8000;
/// R924 (the owner, 2026-12-20: the Bluetooth app "unable to even see any
/// new devices ... it has never not been broken"): a command the radio
/// never answered hung the search for good, saying nothing (today-0187: a
/// Search asked, then nothing for 25 s). The radio takes one command at a
/// time, and a search begun while the bonded headset was being called
/// sent the call's cancel and its own first command back to back. Each
/// step now has its deadline: inquiry mode unanswered this long, the
/// inquiry goes ahead without it (results then may carry no signal).
const MODE_MS: u32 = 750;
/// An inquiry neither taken nor refused this long: sent again.
const ACK_MS: u32 = 1500;
/// An inquiry refused (the radio still busy, say with the cancelled
/// page): asked again this long after, while the search lasts.
const RETRY_MS: u32 = 1000;
/// R673: a whole inquiry leaves a joined Wi-Fi nothing for its 5 s. Beside
/// it the search goes in slices this long, as far apart, Wi-Fi's frames
/// kept by its access point through each: on the X51v no traffic lost
/// (night-radios-rp-radios-5), and over ten fresh starts of the radio the
/// slices found every device the whole searches did, 20 of 20
/// (night-radios-rp-radios-6: an inquiry doesn't always begin on the same
/// half of the channels).
pub const SLICE_MS: u32 = 640;
/// Wi-Fi's air between two slices.
pub const GAP_MS: u32 = 640;
/// Wi-Fi not quiet this long after it was asked: the slice goes ahead.
const QUIET_MS: u32 = 200;
/// A slice's inquiry in 1.28 s units, the shortest there is: over by
/// itself should its cancel be lost.
const SLICE_LENGTH: u8 = 1;

/// What became of a device's name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Named {
    /// Not asked yet.
    Unknown,
    /// Asked, no answer yet.
    Asked,
    /// Known (asked now or remembered).
    Known,
    /// It didn't answer: shown by its address.
    NoAnswer,
}

/// A device found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Device {
    /// What it answered.
    pub found: Found,
    name: [u8; NAME],
    name_len: u8,
    /// Its name's state.
    pub named: Named,
}

impl Device {
    /// Its name, where known (valid UTF-8, at most [`NAME`] bytes).
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        (self.named == Named::Known)
            .then(|| core::str::from_utf8(&self.name[..usize::from(self.name_len)]).ok())
            .flatten()
    }
}

/// What the caller does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    /// Send `out[..n]` (an H4 command).
    Send(usize),
    /// The list changed: draw it again.
    Changed,
    /// Nothing now.
    Wait,
    /// Finished: every device listed and asked.
    Done,
    /// The radio refused the inquiry (its status).
    Failed(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Idle,
    /// Inquiry mode asked; since when (the first tick's time: the start
    /// has no clock).
    Mode {
        since: Option<u32>,
    },
    /// Asked at `at`; `taken` once the radio said it took it.
    Inquiring {
        at: u32,
        taken: bool,
    },
    /// Refused at `at`: asked again [`RETRY_MS`] on.
    Refused {
        at: u32,
    },
    /// Beside Wi-Fi: its quiet asked for, then a slice.
    Asking {
        at: u32,
    },
    /// Beside Wi-Fi: the air its own until [`GAP_MS`] on.
    Gap {
        at: u32,
    },
    Naming {
        at: u32,
    },
    Done,
}

/// The inquiry and its list.
pub struct Inquiry {
    stage: Stage,
    list: [Option<Device>; DEVICES],
    known: [Option<(Addr, [u8; NAME], u8)>; KNOWN],
    with_rssi: bool,
    /// When the search's first inquiry began.
    began: u32,
    /// Wi-Fi is joined (slices), and quiet now.
    beside: bool,
    quiet: bool,
    /// The inquiry under way is a slice, and its cancel sent.
    slice: bool,
    cut: bool,
    /// Slices made.
    pub slices: u16,
    /// The time looked in them (ms).
    pub looked: u32,
}

impl Default for Inquiry {
    fn default() -> Self {
        Self::new()
    }
}

/// `b` cut to at most `max` bytes at a character's start, where it is
/// valid UTF-8 that far (an invalid name: its valid start).
fn utf8_cut(b: &[u8], max: usize) -> &[u8] {
    let b = &b[..b.len().min(max)];
    match core::str::from_utf8(b) {
        Ok(_) => b,
        Err(e) => &b[..e.valid_up_to()],
    }
}

impl Inquiry {
    /// A new list.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stage: Stage::Idle,
            list: [None; DEVICES],
            known: [None; KNOWN],
            with_rssi: false,
            began: 0,
            beside: false,
            quiet: false,
            slice: false,
            cut: false,
            slices: 0,
            looked: 0,
        }
    }

    /// Wi-Fi's state, every pass: `joined` to a network (the search goes in
    /// slices from the next inquiry on), and `quiet` (its access point
    /// keeps its frames).
    pub fn beside_wifi(&mut self, joined: bool, quiet: bool) {
        (self.beside, self.quiet) = (joined, quiet);
    }

    /// Whether Wi-Fi is asked to be quiet: from just before a slice to its
    /// end.
    #[must_use]
    pub fn wants_quiet(&self) -> bool {
        match self.stage {
            Stage::Asking { .. } => true,
            Stage::Inquiring { .. } => self.slice,
            _ => false,
        }
    }

    /// A name known from an earlier look: shown at once for `addr`, never
    /// asked again (the oldest forgotten past [`KNOWN`]).
    pub fn remember(&mut self, addr: Addr, name: &[u8]) {
        let name = utf8_cut(name, NAME);
        let mut n = [0u8; NAME];
        n[..name.len()].copy_from_slice(name);
        let slot = self
            .known
            .iter()
            .position(|k| k.is_some_and(|(a, ..)| a == addr))
            .unwrap_or_else(|| {
                self.known.rotate_right(1);
                0
            });
        self.known[slot] = Some((addr, n, name.len() as u8));
    }

    /// The devices, nearest first (those without a signal last, in the
    /// order they answered).
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.list.iter().flatten()
    }

    /// Whether the radio is still looking or naming.
    #[must_use]
    pub fn busy(&self) -> bool {
        !matches!(self.stage, Stage::Idle | Stage::Done)
    }

    /// Starts a look: inquiry mode 1 (results with their signal), then the
    /// inquiry. The list is emptied; remembered names stay.
    pub fn start(&mut self, out: &mut [u8]) -> Do {
        self.list = [None; DEVICES];
        self.stage = Stage::Mode { since: None };
        command(op::WRITE_INQUIRY_MODE, &[1], out).map_or(Do::Failed(0xFF), Do::Send)
    }

    /// The next inquiry: whole, or Wi-Fi's quiet asked for a slice.
    fn inquire(&mut self, now: u32, out: &mut [u8]) -> Do {
        if self.beside {
            self.stage = Stage::Asking { at: now };
            return Do::Wait;
        }
        self.ask(now, false, out)
    }

    fn ask(&mut self, now: u32, slice: bool, out: &mut [u8]) -> Do {
        self.stage = Stage::Inquiring {
            at: now,
            taken: false,
        };
        (self.slice, self.cut) = (slice, false);
        self.slices += u16::from(slice);
        let length = if slice { SLICE_LENGTH } else { LENGTH };
        let p = [GIAC[0], GIAC[1], GIAC[2], length, 0];
        command(op::INQUIRY, &p, out).map_or(Do::Failed(0xFF), Do::Send)
    }

    /// The inquiry asked at `at` is over: the names, then more.
    fn over(&mut self, at: u32, now: u32, out: &mut [u8]) -> Do {
        if self.slice {
            self.looked += now.wrapping_sub(at);
        }
        self.next_name(now, out)
    }

    /// The search ended early (its caller's deadline, the app's Cancel, a
    /// new search): what the radio still has under way taken back, the
    /// inquiry (Inquiry Cancel) or the name asked (Remote Name Request
    /// Cancel), its command in `out`; `None` with nothing under way. A
    /// name request left running is a page the radio still makes: the next
    /// inquiry on top of it, again and again, left the BRF6150 silent with
    /// its CTS held low (bta2dp 2026-12-22: ten 20 s looks, each cut off
    /// mid-naming, then no events at all and every send refused; the
    /// owner's Bluetooth app "looking but not finding anything" until the
    /// radio was turned off and on).
    pub fn cancel(&mut self, out: &mut [u8]) -> Option<usize> {
        let stage = core::mem::replace(&mut self.stage, Stage::Done);
        match stage {
            // (a slice's own cancel already on its way)
            Stage::Inquiring { .. } if self.slice && self.cut => None,
            Stage::Inquiring { .. } => command(op::INQUIRY_CANCEL, &[], out),
            Stage::Naming { .. } => {
                let d = self
                    .list
                    .iter_mut()
                    .flatten()
                    .find(|d| d.named == Named::Asked)?;
                d.named = Named::NoAnswer;
                let addr = d.found.addr;
                command(op::REMOTE_NAME_CANCEL, &addr, out)
            }
            _ => None,
        }
    }

    /// The next name to ask, nearest first; or on with the search; or done.
    fn next_name(&mut self, now: u32, out: &mut [u8]) -> Do {
        let Some(d) = self
            .list
            .iter_mut()
            .flatten()
            .find(|d| d.named == Named::Unknown)
        else {
            // every name asked: another round while the search lasts
            if now.wrapping_sub(self.began) < SEARCH_MS {
                if self.slice {
                    // Wi-Fi's air first; a name just come is shown
                    self.stage = Stage::Gap { at: now };
                    return Do::Changed;
                }
                return self.inquire(now, out);
            }
            self.stage = Stage::Done;
            return Do::Done;
        };
        d.named = Named::Asked;
        let f = d.found;
        let mut p = [0u8; 10];
        p[..6].copy_from_slice(&f.addr);
        p[6] = f.scan_mode;
        // the offset the device gave, marked valid (bit 15)
        p[8..10].copy_from_slice(&(f.clock | 0x8000).to_le_bytes());
        self.stage = Stage::Naming { at: now };
        command(op::REMOTE_NAME, &p, out).map_or(Do::Failed(0xFF), Do::Send)
    }

    /// A device answered: listed (or its signal updated), in place by
    /// signal; a remembered name given at once.
    fn add(&mut self, f: Found) -> bool {
        if let Some(d) = self
            .list
            .iter_mut()
            .flatten()
            .find(|d| d.found.addr == f.addr)
        {
            if d.found.rssi == f.rssi {
                return false;
            }
            d.found.rssi = f.rssi.or(d.found.rssi);
        } else {
            let mut d = Device {
                found: f,
                name: [0; NAME],
                name_len: 0,
                named: Named::Unknown,
            };
            if let Some((_, n, len)) = self.known.iter().flatten().find(|(a, ..)| *a == f.addr) {
                d.name = *n;
                d.name_len = *len;
                d.named = Named::Known;
            }
            match self.list.iter().position(Option::is_none) {
                Some(free) => self.list[free] = Some(d),
                None => {
                    // full: it takes the farthest's place if nearer
                    let last = &mut self.list[DEVICES - 1];
                    let key = |d: &Device| d.found.rssi.map_or(i16::MIN, i16::from);
                    if last.is_some_and(|l| key(&l) < key(&d)) {
                        *last = Some(d);
                    } else {
                        return false;
                    }
                }
            }
        }
        // nearest first, answer order kept among equals: an insertion
        // sort (stable, in place; sixteen slots, no allocation)
        let key = |d: &Option<Device>| match d {
            Some(d) => (0u8, -d.found.rssi.map_or(-200, i16::from)),
            None => (1, 0),
        };
        for i in 1..DEVICES {
            let mut j = i;
            while j > 0 && key(&self.list[j - 1]) > key(&self.list[j]) {
                self.list.swap(j - 1, j);
                j -= 1;
            }
        }
        true
    }

    /// An event packet from the radio (H4, `04` first).
    pub fn on_event(&mut self, p: &[u8], now: u32, out: &mut [u8]) -> Do {
        let Some(e) = event::parse(p) else {
            return Do::Wait;
        };
        match (self.stage, e) {
            // mode 1 refused: results come without signal strength
            (Stage::Mode { .. }, Event::Complete(_, op::WRITE_INQUIRY_MODE, r)) => {
                self.with_rssi = r.first() == Some(&0);
                self.began = now;
                self.inquire(now, out)
            }
            // refused: asked again a moment on while the search lasts,
            // the radio's own refusal said only once it is over
            (Stage::Inquiring { .. }, Event::Status(s, _, op::INQUIRY)) if s != 0 => {
                if now.wrapping_sub(self.began) < SEARCH_MS {
                    self.stage = Stage::Refused { at: now };
                    Do::Wait
                } else {
                    self.stage = Stage::Done;
                    Do::Failed(s)
                }
            }
            (Stage::Inquiring { at, .. }, Event::Status(0, _, op::INQUIRY)) => {
                self.stage = Stage::Inquiring { at, taken: true };
                Do::Wait
            }
            (Stage::Inquiring { at, .. }, Event::Results { n, .. }) => {
                self.stage = Stage::Inquiring { at, taken: true };
                let mut changed = false;
                for i in 0..n {
                    if let Some(f) = e.found(i) {
                        changed |= self.add(f);
                    }
                }
                if changed { Do::Changed } else { Do::Wait }
            }
            // (over by itself as it was cut: the cancel's own answer waited
            // for, the radio takes one command at a time)
            (Stage::Inquiring { .. }, Event::InquiryComplete(_)) if self.cut => Do::Wait,
            (Stage::Inquiring { at, .. }, Event::InquiryComplete(_)) => self.over(at, now, out),
            (Stage::Inquiring { at, .. }, Event::Complete(_, op::INQUIRY_CANCEL, _))
                if self.cut =>
            {
                self.over(at, now, out)
            }
            // a name request refused at once: shown by its address
            (Stage::Naming { .. }, Event::Status(s, _, op::REMOTE_NAME)) if s != 0 => {
                self.settle_asked();
                self.next_name(now, out)
            }
            (Stage::Naming { .. }, Event::Name(s, addr, name)) => {
                if let Some(d) = self
                    .list
                    .iter_mut()
                    .flatten()
                    .find(|d| d.found.addr == addr && d.named == Named::Asked)
                {
                    if s == 0 {
                        let name = utf8_cut(name, NAME);
                        d.name = [0; NAME];
                        d.name[..name.len()].copy_from_slice(name);
                        d.name_len = name.len() as u8;
                        d.named = Named::Known;
                        self.remember(addr, name);
                    } else {
                        d.named = Named::NoAnswer;
                    }
                }
                // the name shown and the next asked (the caller draws after
                // a send too), or done
                self.next_name(now, out)
            }
            _ => Do::Wait,
        }
    }

    /// A name asked and never answered: shown by its address.
    fn settle_asked(&mut self) {
        for d in self.list.iter_mut().flatten() {
            if d.named == Named::Asked {
                d.named = Named::NoAnswer;
            }
        }
    }

    /// Time passing: an Inquiry Complete or a name that never came.
    pub fn on_tick(&mut self, now: u32, out: &mut [u8]) -> Do {
        match self.stage {
            Stage::Mode { since: None } => {
                self.stage = Stage::Mode { since: Some(now) };
                Do::Wait
            }
            Stage::Mode { since: Some(t) } if now.wrapping_sub(t) > MODE_MS => {
                self.began = now;
                self.inquire(now, out)
            }
            Stage::Inquiring { at, taken: false } if now.wrapping_sub(at) > ACK_MS => {
                self.again(now, out)
            }
            Stage::Refused { at } if now.wrapping_sub(at) > RETRY_MS => self.again(now, out),
            Stage::Gap { at } if now.wrapping_sub(at) >= GAP_MS => self.again(now, out),
            // Wi-Fi gone meanwhile: whole again
            Stage::Asking { .. } if !self.beside => self.ask(now, false, out),
            Stage::Asking { at } if self.quiet || now.wrapping_sub(at) > QUIET_MS => {
                self.ask(now, true, out)
            }
            Stage::Inquiring { at, .. }
                if self.slice && !self.cut && now.wrapping_sub(at) >= SLICE_MS =>
            {
                self.cut = true;
                command(op::INQUIRY_CANCEL, &[], out).map_or(Do::Wait, Do::Send)
            }
            Stage::Inquiring { at, .. }
                if now.wrapping_sub(at)
                    > u32::from(if self.slice { SLICE_LENGTH } else { LENGTH }) * 1280
                        + SLACK_MS =>
            {
                self.over(at, now, out)
            }
            Stage::Naming { at } if now.wrapping_sub(at) > NAME_MS => {
                self.settle_asked();
                self.next_name(now, out)
            }
            _ => Do::Wait,
        }
    }

    /// The inquiry asked again, while the search lasts; else done with what
    /// it found.
    fn again(&mut self, now: u32, out: &mut [u8]) -> Do {
        if now.wrapping_sub(self.began) < SEARCH_MS {
            self.inquire(now, out)
        } else {
            self.stage = Stage::Done;
            Do::Done
        }
    }

    /// Whether results carry their signal (the radio took inquiry mode 1).
    #[must_use]
    pub fn with_rssi(&self) -> bool {
        self.with_rssi
    }
}
