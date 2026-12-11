//! A file a paired phone or PC offers (R677, ADR-0033): the owner is
//! asked before a byte is kept, on the Bluetooth page as pairing is.
//!
//! Windows Mobile's Beam asked in a modal box over whatever was open, and
//! its "Receive all incoming beams" switch kept every file unasked;
//! Android posts a notification that is easy to miss, and declines after a
//! while. Ours asks on the Bluetooth page (the shell brings it forward),
//! says who sent what and how big before the answer, keeps the file whole
//! or not at all (the service's staged write), and a no or 30 s unanswered
//! keeps nothing. There is no "accept all": every file is asked.

use super::{DIM, Radio, WIDE, Wireless, join, kit, radio};
use rp_app::{Ctx, Frame, MARGIN, Rect};

/// A key on the incoming-file part.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKey {
    /// Keep the file.
    Keep,
    /// Don't.
    Decline,
    /// The result read: the part closes.
    Done,
}

/// How the question is laid out (mock-ups on the owner's sheet).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// A row like a device's, the keys under it.
    Card,
    /// One glass panel: the question, the file's name large, the keys.
    Sheet,
}

/// Where the offer stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    /// The owner is asked.
    Asked,
    /// Kept asked for: the bytes arriving.
    Receiving,
    /// Kept whole.
    Kept,
    /// Not kept (declined, no answer, or the transfer broke).
    NotKept,
}

/// A file offered.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Offer {
    from: [u8; 32],
    from_len: u8,
    name: [u8; radio::FILE_NAME],
    name_len: u8,
    len: u32,
    pub(crate) stage: Stage,
}

impl Offer {
    fn from(&self) -> &[u8] {
        &self.from[..usize::from(self.from_len).min(32)]
    }

    fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len).min(radio::FILE_NAME)]
    }
}

/// A size as words: "1.2 MB", "340 KB", "820 bytes" (empty: not said).
fn size(len: u32, out: &mut [u8; 16]) -> &[u8] {
    fn digits(mut v: u32, out: &mut [u8]) -> usize {
        let mut t = [0u8; 10];
        let mut k = 0;
        loop {
            t[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        for (i, d) in t[..k].iter().rev().enumerate() {
            out[i] = *d;
        }
        k
    }
    if len == 0 {
        return &out[..0];
    }
    let (whole, tenth, unit): (u32, Option<u32>, &[u8]) = if len >= 1 << 20 {
        // to the nearest tenth (a 1.19 MB photo reads 1.2, as Android's)
        let tenths = ((u64::from(len) * 10 + (1 << 19)) / (1 << 20)) as u32;
        (tenths / 10, Some(tenths % 10), b" MB")
    } else if len >= 1 << 10 {
        (len.div_ceil(1 << 10), None, b" KB")
    } else {
        (len, None, b" bytes")
    };
    let mut n = digits(whole, &mut out[..]);
    if let Some(t) = tenth.filter(|_| whole < 10) {
        out[n] = b'.';
        n += 1 + digits(t, &mut out[n + 1..]);
    }
    out[n..n + unit.len()].copy_from_slice(unit);
    &out[..n + unit.len()]
}

impl Wireless {
    /// A paired phone or PC offers `name` (`len` bytes, 0 not said): the
    /// Bluetooth page asks. `false` when this offer was already asked (the
    /// shell says it again each pass until the app is open).
    pub fn file_offered(&mut self, from: &[u8], name: &[u8], len: u32) -> bool {
        // the same offer while it is open (asked or arriving) is not
        // asked again: the shell says it each pass until it hears the
        // answer, and a tap can come between
        if let Some(o) = self.offer
            && matches!(o.stage, Stage::Asked | Stage::Receiving)
            && o.name() == name
            && o.from() == from
        {
            return false;
        }
        let mut o = Offer {
            from: [0; 32],
            from_len: from.len().min(32) as u8,
            name: [0; radio::FILE_NAME],
            name_len: name.len().min(radio::FILE_NAME) as u8,
            len,
            stage: Stage::Asked,
        };
        o.from[..usize::from(o.from_len)].copy_from_slice(&from[..usize::from(o.from_len)]);
        o.name[..usize::from(o.name_len)].copy_from_slice(&name[..usize::from(o.name_len)]);
        self.offer = Some(o);
        self.show_tab(Radio::Bluetooth);
        true
    }

    /// The offered file is over: kept whole, or not.
    pub fn file_done(&mut self, kept: bool) {
        if let Some(o) = self.offer.as_mut() {
            o.stage = if kept { Stage::Kept } else { Stage::NotKept };
        }
    }

    /// The offer is over (kept or not): only its result shows.
    pub(crate) fn offer_over(&self) -> bool {
        self.offer
            .is_some_and(|o| matches!(o.stage, Stage::Kept | Stage::NotKept))
    }

    /// The question's layout (the mock-ups).
    pub fn offer_look(&mut self, l: Look) {
        self.offer_look = l;
    }

    /// A key on the part (the stylus's or the D-pad's).
    pub fn file_key(&mut self, k: FileKey) {
        let Some(o) = self.offer.as_mut() else {
            return;
        };
        match (k, o.stage) {
            (FileKey::Keep, Stage::Asked) => {
                o.stage = Stage::Receiving;
                self.ask(radio::Ask::FileAnswer(true));
            }
            (FileKey::Decline, Stage::Asked) => {
                self.offer = None;
                self.ask(radio::Ask::FileAnswer(false));
            }
            (FileKey::Done, Stage::Kept | Stage::NotKept) => self.offer = None,
            _ => {}
        }
    }

    /// The part: the question, then its keys. The next row's top.
    pub(crate) fn offer_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        let Some(o) = self.offer else {
            return y;
        };
        let mut sz = [0u8; 16];
        let size = size(o.len, &mut sz);
        let mut s = [0u8; 80];
        let n = if size.is_empty() {
            join(&mut s, &[b"From ", o.from()])
        } else {
            join(&mut s, &[size, b", from ", o.from()])
        };
        let about = &s[..n];
        let state: &[u8] = match o.stage {
            Stage::Asked => b"Keep it? Nothing is kept unless you say",
            Stage::Receiving => b"Receiving: kept only once it's whole",
            Stage::Kept => b"Kept in the Bluetooth folder",
            Stage::NotKept => b"Not kept: nothing was saved",
        };
        self.head(f, cx, y, b"INCOMING FILE");
        y += 24;
        match self.offer_look {
            Look::Card => {
                let card = self.card(f, cx, y, 2);
                if let Some(c) = card {
                    if let Some(r) = c.row(0) {
                        kit::row_words(f, cx, r, 0, o.name(), about, b"", DIM);
                    }
                    if let Some(r) = c.row(1) {
                        kit::row_words(f, cx, r, 0, state, b"", b"", DIM);
                    }
                }
                y += i32::from(2 * kit::ROW + 8) + 10;
            }
            Look::Sheet => {
                let h: u16 = 132;
                let _ = kit::panel_at(f, cx, MARGIN, y, WIDE, h);
                let r = Rect::new(MARGIN, 0, WIDE, 0);
                let inner = WIDE - 24;
                let line = |f: &mut Frame,
                            dy: i32,
                            font: &'static rp_app::Font,
                            c: rp_app::Argb,
                            t: &[u8]| {
                    if let Ok(sy) = u16::try_from(y + dy) {
                        if font.width(t) <= inner {
                            kit::centred(f, r, sy, font, c, t);
                        } else {
                            kit::fitted(f, MARGIN + 12, sy, font, c, t, inner);
                        }
                    }
                };
                let ask: &[u8] = match o.stage {
                    Stage::Asked => b"KEEP THIS FILE?",
                    Stage::Receiving => b"RECEIVING",
                    Stage::Kept => b"KEPT",
                    Stage::NotKept => b"NOT KEPT",
                };
                line(f, 30, cx.fonts.label, DIM, ask);
                line(f, 70, cx.fonts.title, kit::TEXT, o.name());
                line(f, 98, cx.fonts.ui, DIM, about);
                // (the question is the panel's head: not asked twice)
                let state: &[u8] = if o.stage == Stage::Asked {
                    b"Nothing is kept unless you say"
                } else {
                    state
                };
                line(f, 122, cx.fonts.label, DIM, state);
                y += i32::from(h) + 10;
            }
        }
        // The keys: the safe one on the left, the step on the right.
        let keys: [Option<(&[u8], FileKey, bool)>; 2] = match o.stage {
            Stage::Asked => [
                Some((b"DECLINE", FileKey::Decline, false)),
                Some((b"KEEP", FileKey::Keep, true)),
            ],
            Stage::Receiving => [None, None],
            Stage::Kept | Stage::NotKept => [None, Some((b"DONE", FileKey::Done, true))],
        };
        let w = (WIDE - super::PAD_GAP) / 2;
        let mut any = false;
        for (k, key) in keys.iter().enumerate() {
            if let Some((word, fk, on)) = *key {
                any = true;
                let kx = MARGIN + k as u16 * (w + super::PAD_GAP);
                self.gel_key(
                    f,
                    cx,
                    Rect::new(kx, 0, w, 44),
                    y,
                    word,
                    on,
                    super::Hit::File(fk),
                );
            }
        }
        if any { y + 44 + 10 } else { y }
    }
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_read_as_words() {
        let mut b = [0u8; 16];
        assert_eq!(size(0, &mut b), b"");
        assert_eq!(size(820, &mut b), b"820 bytes");
        assert_eq!(size(1024, &mut b), b"1 KB");
        assert_eq!(size(340 * 1024 + 1, &mut b), b"341 KB");
        assert_eq!(size(1_258_291, &mut b), b"1.2 MB");
        assert_eq!(size(25 << 20, &mut b), b"25 MB");
        assert_eq!(size(u32::MAX, &mut b), b"4096 MB");
        assert_eq!(size((10 << 20) - 1, &mut b), b"10 MB");
    }
}
