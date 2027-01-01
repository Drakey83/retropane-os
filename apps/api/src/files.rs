//! An app's files on the card and the PC, in one list (R506): the
//! questions to the card and to the dock's PC, their answers, the list
//! drawn and chosen from, and a file written out in pieces. Calendar's
//! `.ics`, Contacts' `.vcf` and Tasks' `.ics` each had or would have had
//! their own copy of this (about 600 lines each); one is kept here.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile read no file in its
//! PIM apps (ActiveSync carried records to Outlook); Android's and iOS's
//! apps hand a file to the system's picker, one source at a time. Ours
//! lists the card's and the PC's files of the app's kind together (the
//! card needs no dock), every one of each (80 kept), in one list the
//! stylus throws and the D-pad walks, and writes an export a piece at a
//! time from the app's own records (never held whole).
//!
//! The card's and the PC's answers are text the app never trusts: a list
//! line is `n|name`, a number over 255 or a line without a bar is left
//! out (security.md).

use crate::kit::{self, DIM, TEXT};
use crate::{Argb, Ctx, Event, Frame, MARGIN, NetAsk, Rect, Reply, Text, W, WIDE};

/// Where a file comes from or goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum From {
    /// The device's own card.
    Card,
    /// The PC on the dock.
    Pc,
}

/// A question about files, to the card or the PC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    /// The app's files there.
    List,
    /// The one File Explorer handed over.
    Handed,
    /// File `n` of that list.
    File(u8),
    /// The export written there.
    Put,
}

/// What an answer was, for the app.
#[derive(Debug, PartialEq, Eq)]
pub enum Got<'a> {
    /// A list came (or failed): the rows changed, nothing else to do.
    Listed,
    /// The chosen file's bytes, to read in (its name: [`Files::chosen`]).
    File(&'a [u8]),
    /// A file could not be read, or an export was or wasn't written: the
    /// status line says which.
    Said,
}

/// The rows the list keeps: every one the card and the PC list (40 a
/// side; R408: Contacts' list stopped at ten).
pub const LIST: usize = 80;
/// The rows drawn at once (and two over, for the edges).
const SHOWN: usize = 11;
/// A row's height.
const ROW: u16 = 50;
/// The list's first row's top (under the large title from 36).
pub const LIST_TOP: u16 = 36 + kit::TITLE_BAND + 8;

/// Row `k`'s place while the list is unscrolled (the emulator's walk taps
/// it).
#[must_use]
pub const fn row(k: u16) -> Rect {
    Rect::new(MARGIN, LIST_TOP + k * ROW, WIDE, 46)
}

/// The list and its questions. Made in place ([`Files::new_in`]): its 80
/// rows are 3.6 KB, off the stack (the stack rule).
pub struct Files {
    /// The file kind asked for (`ics`, `vcf`).
    kind: &'static [u8],
    rows: [(From, u8, Text<40>); LIST],
    n_rows: usize,
    /// The list's kinetic scroll (R414).
    pub scroll: crate::scroll::List,
    view: Rect,
    rows_at: [(Rect, u8); SHOWN],
    n_at: usize,
    want_card: Option<Want>,
    want_pc: Option<Want>,
    card_asked: Option<Want>,
    pc_asked: Option<Want>,
    /// The file chosen (the name of what is being read).
    pub chosen: Text<40>,
    /// The export: its length and its file name.
    put: Option<(usize, Text<40>)>,
    /// What the last list, read or write did.
    pub status: Text<48>,
}

/// Every field's start (`rp_hal_mem::in_place!`): one list for
/// [`Files::new`] and [`Files::new_in`].
macro_rules! files_start {
    ($kind:expr, $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Files {
            kind: $kind,
            rows: @each (From::Card, 0, Text::EMPTY),
            n_rows: 0,
            scroll: crate::scroll::List::new(),
            view: Rect::new(0, 0, 0, 0),
            rows_at: [(Rect::new(0, 0, 0, 0), 0); SHOWN],
            n_at: 0,
            want_card: None,
            want_pc: None,
            card_asked: None,
            pc_asked: None,
            chosen: Text::EMPTY,
            put: None,
            status: Text::EMPTY,
        })
    };
}

/// Why the card didn't take a file, from the reason it gives
/// (`rp_player::cardfiles`), short enough for the status line.
fn not_saved(why: &[u8]) -> &'static [u8] {
    match why {
        b"the card is full" => b"Not saved: the card is full",
        b"no card" | b"the card not readable" => b"Not saved: no SD card",
        b"too big to write" => b"Not saved: too large a file",
        b"the app's file was short" => b"Not saved: it changed meanwhile, try again",
        _ => b"Not saved: the card refused it",
    }
}

impl Files {
    /// Nothing asked yet, for files of `kind` (`ics`, `vcf`).
    #[must_use]
    pub const fn new(kind: &'static [u8]) -> Self {
        files_start!(kind, value)
    }

    /// [`Files::new`] made in its slot.
    pub fn new_in<'a>(
        slot: &'a mut core::mem::MaybeUninit<Self>,
        kind: &'static [u8],
    ) -> &'a mut Self {
        files_start!(kind, slot,)
    }

    /// Both lists asked for afresh (the screen opening).
    pub fn list(&mut self) {
        self.n_rows = 0;
        self.n_at = 0;
        self.scroll = crate::scroll::List::new();
        self.want_card = Some(Want::List);
        self.want_pc = Some(Want::List);
        self.status = Text::of(b"Looking for files...");
    }

    /// The one file File Explorer handed over asked for ([`crate::door`]):
    /// the list holds it alone, and a tap reads it in, as any other.
    pub fn list_handed(&mut self) {
        self.list();
        (self.want_card, self.want_pc) = (Some(Want::Handed), None);
    }

    /// Whether the next answer is one of this list's (the card's or the
    /// PC's question is out).
    #[must_use]
    pub const fn asking(&self) -> bool {
        self.card_asked.is_some() || self.pc_asked.is_some()
    }

    /// Whether the PC's list is still to come (the empty words wait).
    #[must_use]
    pub const fn pc_pending(&self) -> bool {
        self.want_pc.is_some() || self.pc_asked.is_some()
    }

    /// The rows listed.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n_rows
    }

    /// Whether no file is listed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n_rows == 0
    }

    /// An export of `len` bytes written to `to` as `name`; the app gives
    /// its bytes to [`crate::Program::net_body`].
    pub fn put(&mut self, to: From, len: usize, name: &[u8]) {
        self.put = Some((len, Text::of(name)));
        match to {
            From::Card => self.want_card = Some(Want::Put),
            From::Pc => self.want_pc = Some(Want::Put),
        }
        self.status = Text::of(b"Saving...");
    }

    /// The export's length while one is being written.
    #[must_use]
    pub fn putting(&self) -> Option<usize> {
        self.put.map(|p| p.0)
    }

    /// The card's question, if one waits ([`crate::Program::card_ask`]).
    pub fn card_ask(&mut self) -> Option<NetAsk> {
        let want = self.want_card.take()?;
        self.card_asked = Some(want);
        Some(self.ask(want, true))
    }

    /// The PC's question, if one waits ([`crate::Program::net_ask`]).
    pub fn net_ask(&mut self) -> Option<NetAsk> {
        let want = self.want_pc.take()?;
        self.pc_asked = Some(want);
        Some(self.ask(want, false))
    }

    fn ask(&self, want: Want, card: bool) -> NetAsk {
        let mut arg = Text::<64>::EMPTY;
        let what: &'static [u8] = match want {
            Want::List => {
                arg.push(self.kind);
                if card { b"CARDFILES" } else { b"FILES" }
            }
            Want::Handed => {
                arg.push(self.kind);
                arg.push(crate::door::HANDED_ONLY);
                b"CARDFILES"
            }
            Want::File(k) => {
                push_num(&mut arg, usize::from(k));
                arg.push(b" ");
                arg.push(self.kind);
                if card { b"CARDFILE" } else { b"FILE" }
            }
            Want::Put => {
                let (len, name) = self.put.unwrap_or((0, Text::EMPTY));
                push_num(&mut arg, len);
                arg.push(b" ");
                arg.push(name.get());
                if card { b"CARDPUT" } else { b"PUT" }
            }
        };
        NetAsk { what, arg }
    }

    /// An answer ([`crate::Program::net_answer`]) to the question that is
    /// out ([`Files::asking`]): the card's first, as they are asked.
    pub fn answer<'a>(&mut self, ok: bool, body: &'a [u8]) -> Got<'a> {
        let (want, from) = match (self.card_asked.take(), self.pc_asked) {
            (Some(w), _) => (w, From::Card),
            (None, Some(w)) => {
                self.pc_asked = None;
                (w, From::Pc)
            }
            (None, None) => return Got::Listed,
        };
        match want {
            Want::List | Want::Handed => {
                if ok {
                    self.take(body, from);
                }
                if !self.asking() && self.want_card.is_none() && self.want_pc.is_none() {
                    self.status = Text::of(if self.n_rows == 0 {
                        b""
                    } else {
                        b"Choose a file"
                    });
                }
                Got::Listed
            }
            Want::File(_) if ok => Got::File(body),
            Want::File(_) => {
                self.status = Text::of(match from {
                    From::Card => b"The card's file couldn't be read",
                    From::Pc => b"No connection to your PC (the dock)",
                });
                Got::Said
            }
            Want::Put => {
                self.put = None;
                self.status = Text::of(match (ok, from) {
                    (true, From::Card) => b"Saved in the card's RetroPane folder",
                    (true, From::Pc) => b"Saved in Documents\\RetroPane on your PC",
                    (false, From::Card) => not_saved(body),
                    (false, From::Pc) => b"No connection to your PC (the dock)",
                });
                Got::Said
            }
        }
    }

    /// A list's `n|name` lines added to the rows.
    fn take(&mut self, body: &[u8], from: From) {
        for line in body.split(|&c| c == b'\n') {
            let Some(bar) = line.iter().position(|&c| c == b'|') else {
                continue;
            };
            let Some(n) = line[..bar].iter().try_fold(0u8, |v, &c| {
                c.is_ascii_digit()
                    .then(|| v.checked_mul(10)?.checked_add(c - b'0'))
                    .flatten()
            }) else {
                continue;
            };
            if bar == 0 || self.n_rows >= LIST {
                continue;
            }
            let name = &line[bar + 1..];
            let name = name.strip_suffix(b"\r").unwrap_or(name);
            self.rows[self.n_rows] = (from, n, Text::of(name));
            self.n_rows += 1;
        }
    }

    /// The list drawn from `top` to `foot` under the app's large title
    /// (`title`, `summary`, its `tint`), its rows' targets kept; `empty`
    /// said when neither side has a file (and the PC has answered); the
    /// status under it. Gives the line under what was drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        title: &[u8],
        summary: &[u8],
        tint: Argb,
        empty: &[&[u8]],
        foot: u16,
    ) -> u16 {
        self.n_at = 0;
        let mut y = kit::large_title(f, cx, 36, title, summary, tint) + 8;
        debug_assert_eq!(y, LIST_TOP);
        let view = Rect::new(0, y, W, foot.saturating_sub(y));
        self.view = view;
        let outer = self.scroll.window(f, view);
        let base = i32::from(y) - self.scroll.offset();
        for k in 0..self.n_rows {
            let at = base + k as i32 * i32::from(ROW);
            if at + 46 <= i32::from(view.y) || at >= i32::from(foot) || at < 0 {
                continue;
            }
            if self.n_at >= self.rows_at.len() {
                break;
            }
            let (from, _, name) = self.rows[k];
            let r = Rect::new(MARGIN, at as u16, WIDE, 46);
            kit::panel(f, cx, r);
            kit::fitted(
                f,
                r.x + 14,
                r.y + 29,
                cx.fonts.ui,
                TEXT,
                name.get(),
                r.w - 110,
            );
            kit::right(
                f,
                r.right() - 14,
                r.y + 29,
                cx.fonts.label,
                tint,
                match from {
                    From::Card => b"CARD",
                    From::Pc => b"PC",
                },
            );
            self.rows_at[self.n_at] = (r.intersect(&view), k as u8);
            self.n_at += 1;
        }
        let content = (self.n_rows as u16).saturating_mul(ROW);
        self.scroll.fit(content, view.h);
        self.scroll.close(f, cx, view, outer);
        y += content.min(view.h);
        if self.n_rows == 0 && !self.pc_pending() {
            for (k, l) in empty.iter().enumerate() {
                kit::text(f, MARGIN + 8, y + 26 + k as u16 * 24, cx.fonts.ui, DIM, l);
            }
            y += 8 + 24 * empty.len() as u16;
        }
        if !self.status.is_empty() {
            kit::text(
                f,
                MARGIN + 8,
                y + 26,
                cx.fonts.ui,
                kit::FOCUS,
                self.status.get(),
            );
            y += 32;
        }
        y
    }

    /// The rows drawn: each one's place and its number in the list.
    #[must_use]
    pub fn shown(&self) -> &[(Rect, u8)] {
        &self.rows_at[..self.n_at]
    }

    /// Whether no card question of the list's waits or is out (an app
    /// with its own card questions asks only then).
    #[must_use]
    pub const fn card_free(&self) -> bool {
        self.want_card.is_none() && self.card_asked.is_none()
    }

    /// The rows a stylus or the D-pad can choose.
    pub fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        self.rows_at[..self.n_at].iter().map(|r| r.0)
    }

    /// The list's event: the stylus throws it (R414), a tap on a row asks
    /// for that file. `None`: not the list's.
    pub fn event(&mut self, e: Event, cx: &Ctx) -> Option<Reply> {
        match self.scroll.event(e, self.view, cx.ms) {
            crate::scroll::Answer::Moved => {
                return Some(if self.scroll.moving() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                });
            }
            crate::scroll::Answer::Nothing => return Some(Reply::Nothing),
            _ => {}
        }
        let Event::PenUp { x, y } = e else {
            return None;
        };
        let &(_, k) = self.rows_at[..self.n_at]
            .iter()
            .find(|(r, _)| r.contains_point(x, y))?;
        let (from, n, name) = self.rows[usize::from(k)];
        self.chosen = name;
        match from {
            From::Card => self.want_card = Some(Want::File(n)),
            From::Pc => self.want_pc = Some(Want::File(n)),
        }
        self.status = Text::of(b"Reading the file...");
        Some(Reply::Redraw)
    }
}

/// The export screen's file line, under the large title.
const FIELD: Rect = Rect::new(MARGIN, 36 + kit::TITLE_BAND + 4, WIDE, 38);
/// The export screen's keys: to the card, to the PC.
pub const TO_CARD: Rect = Rect::new(MARGIN, 220, WIDE, 52);
/// The PC's.
pub const TO_PC: Rect = Rect::new(MARGIN, 284, WIDE, 52);

impl Files {
    /// The export screen (Calendar's, R506 made one): the file's name and
    /// the two places it can go, the status under them.
    pub fn draw_export(
        &self,
        f: &mut Frame,
        cx: &Ctx,
        title: &[u8],
        summary: &[u8],
        tint: Argb,
        name: &[u8],
    ) {
        kit::large_title(f, cx, 36, title, summary, tint);
        kit::text(
            f,
            MARGIN + 8,
            FIELD.y + 26,
            cx.fonts.label,
            DIM,
            b"THE FILE",
        );
        kit::fitted(
            f,
            MARGIN + 100,
            FIELD.y + 27,
            cx.fonts.ui,
            TEXT,
            name,
            WIDE - 110,
        );
        for (r, word, sub) in [
            (
                TO_CARD,
                &b"Save to the card"[..],
                &b"In its RetroPane folder"[..],
            ),
            (
                TO_PC,
                b"Save to your PC",
                b"Documents\\RetroPane, over the dock",
            ),
        ] {
            kit::key(f, cx, r, kit::KeyState::On);
            kit::text(f, r.x + 16, r.y + 24, cx.fonts.ui, TEXT, word);
            kit::text(f, r.x + 16, r.y + 44, cx.fonts.label, DIM, sub);
        }
        if !self.status.is_empty() {
            let y = TO_PC.bottom() + 8;
            kit::text(
                f,
                MARGIN + 8,
                y + 26,
                cx.fonts.ui,
                kit::FOCUS,
                self.status.get(),
            );
        }
    }

    /// Where a tap on the export screen sends the file, if on a key.
    #[must_use]
    pub fn export_tap(x: u16, y: u16) -> Option<From> {
        if TO_CARD.contains_point(x, y) {
            Some(From::Card)
        } else if TO_PC.contains_point(x, y) {
            Some(From::Pc)
        } else {
            None
        }
    }
}

/// `v` in decimal after what `t` holds.
fn push_num<const N: usize>(t: &mut Text<N>, v: usize) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    let mut v = v;
    loop {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    t.push(&d[i..]);
}

/// A file name for an export: `<stem> YYYY-MM-DD.<kind>` (`Calendar
/// 2026-12-09.ics`), the day it was written: a second export the same day
/// replaces the first, another day's is kept beside it.
#[must_use]
pub fn export_name(stem: &[u8], day: i32, kind: &[u8]) -> Text<40> {
    let d = rp_pim::date::date_of(day);
    let mut t = Text::<40>::of(stem);
    t.push(b" ");
    push_num(&mut t, d.year.unsigned_abs() as usize);
    for v in [d.month, d.day] {
        t.push(if v < 10 { b"-0" } else { b"-" });
        push_num(&mut t, usize::from(v));
    }
    t.push(b".");
    t.push(kind);
    t
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn lists_from_both_sides_are_kept_whole_and_hostile_lines_left_out() {
        let mut f = Files::new(b"ics");
        f.list();
        let a = f.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDFILES"[..], &b"ics"[..]));
        let a = f.net_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"FILES"[..], &b"ics"[..]));
        // the card's answer first, then the PC's
        assert_eq!(
            f.answer(true, b"0|work.ics\n1|home.ics\r\n999|big.ics\nno bar\n|x\n"),
            Got::Listed
        );
        assert!(f.asking() && f.pc_pending());
        assert_eq!(f.answer(true, b"3|outlook.ics\n"), Got::Listed);
        assert!(!f.asking());
        assert_eq!(f.len(), 3);
        assert_eq!(f.rows[1].2.get(), b"home.ics");
        assert_eq!(f.rows[2].0, From::Pc);
        assert_eq!(f.status.get(), b"Choose a file");
        // a full list stops at LIST
        let mut big = std::vec::Vec::new();
        for k in 0..120 {
            big.extend_from_slice(std::format!("{}|f{k}.ics\n", k % 200).as_bytes());
        }
        f.take(&big, From::Card);
        assert_eq!(f.len(), LIST);
    }

    #[test]
    fn a_file_asked_and_an_export_put_name_their_side_and_number() {
        let mut f = Files::new(b"vcf");
        f.rows[0] = (From::Pc, 7, Text::of(b"people.vcf"));
        f.n_rows = 1;
        f.rows_at[0] = (Rect::new(10, 100, 200, 46), 0);
        f.n_at = 1;
        f.view = Rect::new(0, 0, 0, 0);
        f.want_pc = None;
        f.want_card = None;
        // the tap's question (Files::event without a Ctx: its row's pick)
        let (from, n, name) = f.rows[0];
        f.chosen = name;
        assert_eq!(from, From::Pc);
        f.want_pc = Some(Want::File(n));
        let a = f.net_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"FILE"[..], &b"7 vcf"[..]));
        assert_eq!(f.answer(true, b"BEGIN:VCARD"), Got::File(b"BEGIN:VCARD"));
        f.want_pc = Some(Want::File(7));
        f.net_ask();
        assert_eq!(f.answer(false, b""), Got::Said);
        assert_eq!(f.status.get(), b"No connection to your PC (the dock)");
        // an export
        f.put(From::Card, 12_345, b"tasks-2026-12-09.ics");
        assert_eq!(f.putting(), Some(12_345));
        let a = f.card_ask().unwrap();
        assert_eq!(
            (a.what, a.arg.get()),
            (&b"CARDPUT"[..], &b"12345 tasks-2026-12-09.ics"[..])
        );
        assert_eq!(f.answer(true, b""), Got::Said);
        assert_eq!(f.putting(), None);
        assert_eq!(f.status.get(), b"Saved in the card's RetroPane folder");
        // refused: why, whole on the line, and it can be tried again
        for (why, said) in [
            (
                &b"the card is full"[..],
                &b"Not saved: the card is full"[..],
            ),
            (b"no card", b"Not saved: no SD card"),
            (b"too big to write", b"Not saved: too large a file"),
            (
                b"the app's file was short",
                b"Not saved: it changed meanwhile, try again",
            ),
            (b"", b"Not saved: the card refused it"),
        ] {
            f.put(From::Card, 12_345, b"tasks-2026-12-09.ics");
            f.card_ask().unwrap();
            assert_eq!(f.answer(false, why), Got::Said);
            assert_eq!((f.status.get(), f.putting()), (said, None));
        }
    }

    #[test]
    fn an_exports_name_carries_its_day() {
        use rp_pim::date::{Date, days_from};
        let day = days_from(Date {
            year: 2026,
            month: 12,
            day: 9,
        });
        assert_eq!(
            export_name(b"Tasks", day, b"ics").get(),
            b"Tasks 2026-12-09.ics"
        );
        let day = days_from(Date {
            year: 2027,
            month: 1,
            day: 31,
        });
        assert_eq!(
            export_name(b"Contacts", day, b"vcf").get(),
            b"Contacts 2027-01-31.vcf"
        );
    }
}
