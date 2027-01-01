//! Contacts' files, duplicates and pictures (contacts-rule0.md "vCard 3
//! and 4 import and export", "Duplicates offered as one merge", "Photos
//! from a picture file on the card, and from vCard PHOTO").
//!
//! Iterate, don't imitate (rule 0): Windows Mobile read a vCard only
//! through ActiveSync, one at a time; Google imports a file and leaves the
//! doubles for a "merge duplicates" pass the user must remember; iOS
//! merges silently and sometimes wrongly. Ours lists the card's and the
//! PC's .vcf files together (the card needs no dock), imports every person
//! with their picture (decoded as it is read, never held whole), and then
//! **offers each double as one merge at once**: the two side by side, what
//! they share, what the merged card keeps; "Keep both" is remembered so a
//! pair is never asked twice. Export writes every person as vCard 3.0
//! (what Outlook and every phone read) or 4.0, a piece at a time. A
//! picture file on the card is read in pieces a camera's 4 MB needs (its
//! own thumbnail first: rp_pim::jpeg).

use rp_app::did;
pub use rp_app::files::From;
use rp_app::files::{Files, Got};
use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::{Ctx, Event, Frame, Key, MARGIN, Pic, Rect, Reply, Text, WIDE};
use rp_pim::jpeg::{self, Decoder, Progress};
use rp_pim::store::{Kind, Store, tag};
use rp_pim::vcard::{self, Card, Version};

use super::{Contacts, PHOTO_PAGES, View, photo};

/// A question of Contacts' own to the card (the files' are
/// [`rp_app::files`]').
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    /// The card's pictures.
    Pics,
    /// Picture `n` of the card's from byte `at`.
    Pic(u8, u64),
    /// Its thumbnail as the card keeps it finished, asked first (ADR-0044,
    /// the Pictures page's too: whoever shows a photo first makes it for
    /// both).
    Kept(u8),
    /// Cell `k`'s, just made, kept there under this key.
    Keep(u8, u64),
}

/// The tools' keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Import,
    ToCard,
    ToPc,
    V3,
    V4,
    Doubles,
}

/// The export under way (its length is the file list's): how far it has
/// been sent (the record and the byte it starts at), the store's change
/// count it was counted at.
#[derive(Clone, Copy, Debug)]
struct Export {
    rec: usize,
    rec_at: usize,
    changes: u32,
}

/// A card picture being read into the chooser's grid: the card's file
/// and the picture slot the square adds up in.
#[derive(Clone, Copy, Debug)]
struct PicJob {
    n: u8,
    pic: Pic,
}

/// The files' list window's foot: the words under it start here.
const FILES_FOOT: u16 = 520;
/// Doubles found at most.
const PAIRS: usize = 12;
/// The pairs "Keep both" remembers (a `Kind::Data` record "apart").
const APART: usize = 64;
/// The key under the list's search field that opens the tools.
pub const TOOLS_KEY: Rect = Rect::new(MARGIN + WIDE - 52, 44, 52, 40);
/// The merge screen's keys.
const MERGE_KEY: Rect = Rect::new(MARGIN, 532, WIDE / 2 - 4, 52);
const APART_KEY: Rect = Rect::new(MARGIN + WIDE / 2 + 4, 532, WIDE / 2 - 4, 52);

/// The import and export state's one field list (`rp_hal_mem::in_place!`):
/// [`Io::new`] and [`Io::new_in`].
macro_rules! io_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Io {
                files: @with |s| Files::new_in(s, b"vcf"),
                tools_at: [(Rect::new(0, 0, 0, 0), Tool::Import); 6],
                n_tools: 0,
                want_card: None,
                card_asked: None,
                export: None,
                v4: false,
                status: Text::EMPTY,
                pairs: [(0, 0); PAIRS],
                n_pairs: 0,
                job: None,
                key: None,
        })
    };
}

/// The tools', the files' and the merge screen's state.
pub struct Io {
    /// The card's and the PC's .vcf files, read and written (R506: the
    /// apps' one list).
    pub(crate) files: Files,
    tools_at: [(Rect, Tool); 6],
    n_tools: usize,
    /// Contacts' own card question (the pictures), waiting or out.
    want_card: Option<Want>,
    card_asked: Option<Want>,
    export: Option<Export>,
    /// Export as vCard 4.0 (3.0 when false).
    pub v4: bool,
    /// What the last import, export or merge did.
    pub status: Text<48>,
    pairs: [(u32, u32); PAIRS],
    pub(crate) n_pairs: usize,
    /// The card's pictures for the chooser (their numbers and names).
    job: Option<PicJob>,
    /// What the picture being read is to be kept by.
    key: Option<u64>,
}

impl Io {
    /// Nothing under way.
    #[must_use]
    pub fn new() -> Self {
        io_start!(value)
    }

    /// [`Io::new`] made in its slot (its lists stay off the stack: the
    /// stack rule, R408).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        io_start!(slot,)
    }

    /// Whether the answer coming is the files' (the card's, or the PC's).
    #[must_use]
    pub const fn asking(&self) -> bool {
        self.card_asked.is_some() || self.files.asking()
    }

    /// The rows a stylus or the D-pad can choose on the screen shown.
    pub fn targets(&self, view: View) -> impl Iterator<Item = Rect> + '_ {
        let tools = view == View::Tools;
        let files = view == View::Files;
        let merge = view == View::Merge;
        self.tools_at[..self.n_tools]
            .iter()
            .map(|t| t.0)
            .filter(move |_| tools)
            .chain(self.files.targets().filter(move |_| files))
            .chain([MERGE_KEY, APART_KEY].into_iter().filter(move |_| merge))
    }
}

impl Default for Io {
    fn default() -> Self {
        Self::new()
    }
}

fn digits(v: usize, out: &mut [u8; 8]) -> usize {
    let mut d = [0u8; 8];
    let mut k = d.len();
    let mut v = v;
    loop {
        k -= 1;
        d[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 || k == 0 {
            break;
        }
    }
    let n = d.len() - k;
    out[..n].copy_from_slice(&d[k..]);
    n
}

/// Text made of parts (no allocation).
fn join<const N: usize>(parts: &[&[u8]]) -> Text<N> {
    let mut b = [0u8; 64];
    let mut n = 0;
    for p in parts {
        for &c in *p {
            if n < b.len() {
                b[n] = c;
                n += 1;
            }
        }
    }
    Text::of(&b[..n])
}

/// "Contacts 2026-11-23.vcf".
fn export_name(day: i32) -> Text<40> {
    let d = rp_pim::date::date_of(day);
    let two = |v: u8| [b'0' + v / 10, b'0' + v % 10];
    let mut y = [0u8; 8];
    let n = digits(d.year.unsigned_abs() as usize, &mut y);
    join(&[
        b"Contacts ",
        &y[..n],
        b"-",
        &two(d.month),
        b"-",
        &two(d.day),
        b".vcf",
    ])
}

/// The pairs "Keep both" was answered for.
fn apart(store: &Store<'_>) -> ([(u32, u32); APART], usize, Option<u32>) {
    let mut out = [(0u32, 0u32); APART];
    let mut n = 0;
    let rec = store
        .all(Kind::Data)
        .find(|r| r.text(tag::NAME) == b"apart");
    if let Some(r) = &rec {
        for p in r.text(tag::TEXT).as_chunks::<8>().0 {
            if n < APART {
                out[n] = (
                    u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                    u32::from_le_bytes([p[4], p[5], p[6], p[7]]),
                );
                n += 1;
            }
        }
    }
    (out, n, rec.map(|r| r.id))
}

/// Every pair of people with a number or an e-mail in common (lower id
/// first), but those "Keep both" was answered for.
fn doubles(store: &Store<'_>, out: &mut [(u32, u32); PAIRS]) -> usize {
    let (apart, n_apart, _) = apart(store);
    // One pass finds the keys met twice (a bit each by two hashes, now and
    // then one too many), so only their people are held against everyone:
    // each with each was 640,000 pairs for 800 people.
    let mut met = [0u32; 256];
    let mut twice = [0u32; 256];
    let bits = |k: u64| {
        let h = (k ^ (k >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        [(h >> 51) as usize, (h >> 38) as usize & 0x1FFF]
    };
    let on = |t: &[u32; 256], k: u64| bits(k).iter().all(|&b| t[b / 32] & 1 << (b % 32) != 0);
    for a in store.all(Kind::Contact) {
        let mut ka = [0u64; 16];
        let na = rp_pim::contact::keys(&a, &mut ka);
        for &k in &ka[..na] {
            let again = on(&met, k);
            for b in bits(k) {
                met[b / 32] |= 1 << (b % 32);
                if again {
                    twice[b / 32] |= 1 << (b % 32);
                }
            }
        }
    }
    let mut n = 0;
    for a in store.all(Kind::Contact) {
        let mut ka = [0u64; 16];
        let na = rp_pim::contact::keys(&a, &mut ka);
        if n == PAIRS || !ka[..na].iter().any(|&k| on(&twice, k)) {
            continue;
        }
        for b in store.all(Kind::Contact).filter(|b| b.id > a.id) {
            let mut kb = [0u64; 16];
            let nb = rp_pim::contact::keys(&b, &mut kb);
            if ka[..na].iter().any(|k| kb[..nb].contains(k))
                && !apart[..n_apart].contains(&(a.id, b.id))
                && n < PAIRS
            {
                out[n] = (a.id, b.id);
                n += 1;
            }
        }
    }
    n
}

impl Contacts {
    // ---- The tools ---------------------------------------------------

    /// The list's three-dot key: the kit's, the same in every app (R412).
    pub(crate) fn tools_key(&self, f: &mut Frame, cx: &Ctx) {
        self.menu.key(f, cx);
    }

    /// The tools opened: the doubles counted afresh.
    pub(crate) fn open_tools(&mut self, cx: &Ctx) {
        self.go(View::Tools);
        self.count_doubles(cx);
    }

    /// The doubles counted from the store.
    pub(crate) fn count_doubles(&mut self, cx: &Ctx) {
        if let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(s) = g.as_ref()
        {
            self.io.n_pairs = doubles(s, &mut self.io.pairs);
        }
    }

    /// The import's files asked for, as its key does (the previews).
    pub fn ask_import(&mut self) {
        self.io.files.list();
        self.go(View::Files);
    }

    /// The file File Explorer handed over, alone on the import's page.
    pub fn ask_handed(&mut self) {
        self.io.files.list_handed();
        self.go(View::Files);
    }

    pub(crate) fn tools_view(&mut self, f: &mut Frame, cx: &Ctx) {
        self.io.n_tools = 0;
        let mut y = kit::large_title(
            f,
            cx,
            36,
            b"Import and export",
            kit::tagline(b"vCard files on the card or your PC"),
            tint::CONTACTS,
        ) + 8;
        let add = |this: &mut Self,
                   f: &mut Frame,
                   r: Rect,
                   t: Tool,
                   word: &[u8],
                   sub: &[u8],
                   on: bool| {
            kit::key(
                f,
                cx,
                r,
                if on {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::text(f, r.x + 16, r.y + 24, cx.fonts.ui, TEXT, word);
            kit::fitted(f, r.x + 16, r.y + 44, cx.fonts.label, DIM, sub, r.w - 32);
            this.io.tools_at[this.io.n_tools] = (r, t);
            this.io.n_tools += 1;
        };
        let name = export_name(cx.now.day);
        add(
            self,
            f,
            Rect::new(MARGIN, y, WIDE, 52),
            Tool::Import,
            b"Import contacts",
            b"A .vcf file on the card or your PC (vCard 2.1, 3.0, 4.0)",
            false,
        );
        y += 64;
        kit::section(f, cx, y, b"EXPORT EVERYONE", tint::CONTACTS);
        y += 22;
        add(
            self,
            f,
            Rect::new(MARGIN, y, WIDE, 52),
            Tool::ToCard,
            b"Save to the card",
            join::<64>(&[b"RetroPane\\", name.get()]).get(),
            false,
        );
        y += 58;
        add(
            self,
            f,
            Rect::new(MARGIN, y, WIDE, 52),
            Tool::ToPc,
            b"Save to your PC",
            b"Documents\\RetroPane, over the dock",
            false,
        );
        y += 60;
        // The format: 3.0 by default (Outlook reads no 4.0).
        kit::text(f, MARGIN + 6, y + 26, cx.fonts.label, DIM, b"FORMAT");
        for (k, (t, word)) in [(Tool::V3, &b"vCard 3.0"[..]), (Tool::V4, b"vCard 4.0")]
            .into_iter()
            .enumerate()
        {
            let r = Rect::new(MARGIN + 96 + k as u16 * 150, y + 2, 140, 38);
            let on = (t == Tool::V4) == self.io.v4;
            kit::key(
                f,
                cx,
                r,
                if on {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::centred(f, r, r.y + 25, cx.fonts.ui, TEXT, word);
            self.io.tools_at[self.io.n_tools] = (r, t);
            self.io.n_tools += 1;
        }
        y += 56;
        kit::section(f, cx, y, b"DUPLICATES", tint::CONTACTS);
        y += 22;
        let mut count = [0u8; 8];
        let cn = digits(self.io.n_pairs, &mut count);
        let line: Text<48> = if self.io.n_pairs == 0 {
            join(&[b"No one is here twice"])
        } else {
            join(&[
                &count[..cn],
                if self.io.n_pairs == 1 {
                    b" person may be here twice"
                } else {
                    b" people may be here twice"
                },
            ])
        };
        let on = self.io.n_pairs > 0;
        add(
            self,
            f,
            Rect::new(MARGIN, y, WIDE, 52),
            Tool::Doubles,
            line.get(),
            if on {
                b"The same number or e-mail: see each as one"
            } else {
                b"Found by a shared number or e-mail"
            },
            on,
        );
        y += 64;
        if !self.io.status.is_empty() {
            kit::text(
                f,
                MARGIN + 6,
                y + 18,
                cx.fonts.ui,
                kit::FOCUS,
                self.io.status.get(),
            );
        }
    }

    // ---- The files' screen ---------------------------------------------

    pub(crate) fn files_view(&mut self, f: &mut Frame, cx: &Ctx) {
        self.io.files.draw(
            f,
            cx,
            b"Import contacts",
            kit::tagline(b".vcf files on the card and your PC"),
            tint::CONTACTS,
            &[
                b"No .vcf file on the card or the PC yet.",
                b"Put one in the card's RetroPane folder,",
                b"or in Documents\\RetroPane on your PC.",
            ],
            FILES_FOOT,
        );
    }

    // ---- Events on the new screens -----------------------------------

    pub(crate) fn io_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        // The files' list follows the stylus and flies on (R414); a tap
        // on a row asks for that file.
        if self.view == View::Files
            && let Some(r) = self.io.files.event(e, cx)
        {
            return r;
        }
        let Event::PenUp { x, y } = e else {
            if e == Event::Key(Key::SoftLeft) {
                match self.view {
                    View::Tools => self.go(View::List),
                    _ => self.open_tools(cx),
                }
                return Reply::Redraw;
            }
            return Reply::Nothing;
        };
        match self.view {
            View::Tools => {
                let Some(&(_, t)) = self.io.tools_at[..self.io.n_tools]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                else {
                    return Reply::Nothing;
                };
                match t {
                    Tool::Import => self.ask_import(),
                    Tool::ToCard => self.start_export(cx, From::Card),
                    Tool::ToPc => self.start_export(cx, From::Pc),
                    Tool::V3 => self.io.v4 = false,
                    Tool::V4 => self.io.v4 = true,
                    Tool::Doubles if self.io.n_pairs > 0 => self.go(View::Merge),
                    Tool::Doubles => return Reply::Nothing,
                }
                Reply::Redraw
            }
            View::Merge => {
                if MERGE_KEY.contains_point(x, y) {
                    self.merge_pair(cx);
                } else if APART_KEY.contains_point(x, y) {
                    self.keep_apart(cx);
                } else {
                    return Reply::Nothing;
                }
                self.next_pair(cx);
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    // ---- The questions -----------------------------------------------

    /// The card's question, if one waits: the files' first.
    pub(crate) fn io_card_ask(&mut self) -> Option<rp_app::NetAsk> {
        if let Some(a) = self.io.files.card_ask() {
            return Some(a);
        }
        let want = self.io.want_card.take()?;
        self.io.card_asked = Some(want);
        let mut n = [0u8; 8];
        let (what, arg): (&'static [u8], Text<64>) = match want {
            Want::Pics => (b"CARDFILES", Text::of(b"pic")),
            Want::Pic(k, at) => {
                let l = digits(usize::from(k), &mut n);
                let mut a = [0u8; 8];
                let al = digits(at as usize, &mut a);
                (b"CARDFILE", join(&[&n[..l], b" pic ", &a[..al]]))
            }
            Want::Kept(k) => {
                let l = digits(usize::from(k), &mut n);
                (b"CARDART", join(&[b"96 p", &n[..l]]))
            }
            Want::Keep(_, key) => {
                let hex: [u8; 16] = core::array::from_fn(|i| {
                    b"0123456789abcdef"[(key >> (60 - 4 * i)) as usize & 15]
                });
                (b"CARDARTPUT", join(&[b"96 x", &hex]))
            }
        };
        Some(rp_app::NetAsk { what, arg })
    }

    /// The PC's question, if one waits.
    pub(crate) fn io_net_ask(&mut self) -> Option<rp_app::NetAsk> {
        self.io.files.net_ask()
    }

    /// An answer to a files' question, or to the card's pictures' (asked
    /// only while the list has no card question: [`Files::card_free`]).
    pub(crate) fn io_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let Some(want) = self.io.card_asked.take() else {
            match self.io.files.answer(ok, body) {
                Got::File(b) => self.import(b, cx),
                Got::Said => {
                    self.io.status = self.io.files.status;
                    if self.io.status.get().starts_with(b"Saved") {
                        did::did(did::b(18));
                        did::did(did::w(24));
                    }
                }
                Got::Listed => {}
            }
            return Reply::Redraw;
        };
        match want {
            Want::Pics => {
                self.card_listed(if ok { body } else { b"" });
            }
            Want::Pic(_, at) => self.pic_piece(ok, body, at, cx),
            Want::Kept(k) => {
                if !ok || !self.card_thumb_kept(cx, k, body) {
                    // (its key, to keep it by once it is made; with none it
                    // is made all the same)
                    self.io.key = body
                        .first_chunk()
                        .filter(|_| ok)
                        .map(|k| u64::from_le_bytes(*k));
                    if !self.start_card_thumb(cx, k) {
                        self.card_thumb_failed(k, b"No room to show the picture");
                    }
                }
                self.pick_pump();
            }
            Want::Keep(..) => self.pick_pump(),
        }
        Reply::Redraw
    }

    // ---- Import ------------------------------------------------------

    /// A vCard file read in: every person kept with their picture, then
    /// the doubles offered as one merge each.
    fn import(&mut self, body: &[u8], cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let home = rp_pim::phone::plan(*b"US").unwrap_or(&rp_pim::phone::PLANS[0]);
        let (mut people, mut pictures, mut skipped, mut full) = (0u32, 0u32, 0u32, false);
        {
            let Ok(mut guard) = cell.try_borrow_mut() else {
                return;
            };
            let Some(store) = guard.as_mut() else { return };
            let Self {
                work,
                scratch,
                dec,
                pic_buf,
                ..
            } = self;
            vcard::each(body, work, |c| {
                if c.is_empty() {
                    return true;
                }
                scratch.fill(c, home);
                let Ok(id) = store.put(Kind::Contact, None, &scratch.fields(c)) else {
                    full = true;
                    return false;
                };
                people += 1;
                skipped += u32::from(c.skipped);
                if let Some(p) = c.photo
                    && picture_of(dec, pic_buf, cx, store, id, body, p)
                {
                    pictures += 1;
                }
                true
            });
        }
        self.seen = None;
        if people > 0 {
            did::stored(did::b(18));
            did::stored(did::w(24));
        }
        if pictures > 0 {
            did::stored(did::b(5));
        }
        let mut a = [0u8; 8];
        let an = digits(people as usize, &mut a);
        let mut b = [0u8; 8];
        let bn = digits(pictures as usize, &mut b);
        self.io.status = if full {
            join(&[b"Store full after ", &a[..an], b" people"])
        } else if skipped > 0 {
            let mut s = [0u8; 8];
            let sn = digits(skipped as usize, &mut s);
            join(&[b"Imported ", &a[..an], b"; ", &s[..sn], b" fields not kept"])
        } else {
            join(&[b"Imported ", &a[..an], b" people, ", &b[..bn], b" pictures"])
        };
        // The doubles, each offered as one at once.
        if let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(s) = g.as_ref()
        {
            self.io.n_pairs = doubles(s, &mut self.io.pairs);
        }
        let status = self.io.status;
        if self.io.n_pairs > 0 {
            self.go(View::Merge);
        } else {
            self.go(View::Tools);
        }
        self.io.status = status;
        self.io.files.status = status;
    }

    // ---- Export ------------------------------------------------------

    fn start_export(&mut self, cx: &Ctx, to: From) {
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        let x = Export {
            rec: 0,
            rec_at: 0,
            changes: store.changes(),
        };
        let v = if self.io.v4 { Version::V4 } else { Version::V3 };
        let mut len = 0;
        emit_from(
            store,
            &mut self.work,
            &mut self.jpeg_buf,
            v,
            0,
            &mut |_, b| {
                len += b.len();
                true
            },
        );
        drop(guard);
        self.io.export = Some(x);
        self.io.files.put(to, len, export_name(cx.now.day).get());
        self.io.status = Text::of(b"Saving...");
    }

    /// The export's bytes from `at` into `out`.
    pub(crate) fn io_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        if let Some(Want::Keep(k, _)) = self.io.card_asked {
            return self.pick_body(cx, usize::from(k), at, out);
        }
        let (Some(mut x), Some(len)) = (self.io.export, self.io.files.putting()) else {
            return 0;
        };
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return 0;
        };
        let Some(store) = guard.as_ref() else {
            return 0;
        };
        if store.changes() != x.changes || at >= len {
            return 0;
        }
        if at < x.rec_at {
            x.rec = 0;
            x.rec_at = 0;
        }
        let v = if self.io.v4 { Version::V4 } else { Version::V3 };
        let room = out.len();
        let (mut n, mut pos, mut first) = (0, x.rec_at, (x.rec, x.rec_at));
        emit_from(
            store,
            &mut self.work,
            &mut self.jpeg_buf,
            v,
            x.rec,
            &mut |k, b| {
                if pos < at && k > first.0 {
                    first = (k, pos);
                }
                for &c in b {
                    if pos >= at && pos - at < room {
                        out[pos - at] = c;
                        n = n.max(pos - at + 1);
                    }
                    pos += 1;
                }
                pos < at + room
            },
        );
        x.rec = first.0;
        x.rec_at = first.1;
        self.io.export = Some(x);
        n
    }

    // ---- Duplicates ----------------------------------------------------

    /// The pair shown, if any is left.
    fn pair(&self) -> Option<(u32, u32)> {
        self.io.pairs[..self.io.n_pairs].first().copied()
    }

    /// After a pair is answered: the doubles counted again (a merge may
    /// have made or ended others), back to the tools when none is left.
    fn next_pair(&mut self, cx: &Ctx) {
        if let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(s) = g.as_ref()
        {
            self.io.n_pairs = doubles(s, &mut self.io.pairs);
        }
        if self.io.n_pairs == 0 {
            let status = self.io.status;
            self.go(View::Tools);
            self.io.status = status;
        }
    }

    /// The pair shown made one: the lower id kept with every field of
    /// both, the picture the kept one lacks taken from the other, the
    /// other removed.
    fn merge_pair(&mut self, cx: &Ctx) {
        let Some((a, b)) = self.pair() else { return };
        let home = rp_pim::phone::plan(*b"US").unwrap_or(&rp_pim::phone::PLANS[0]);
        let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok()) else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let (Some(ra), Some(rb)) = (store.get(a), store.get(b)) else {
            return;
        };
        let fav = ra.num(tag::FAVOURITE) == Some(1) || rb.num(tag::FAVOURITE) == Some(1);
        vcard::read_into(&ra, &mut self.work);
        vcard::read_into(&rb, &mut self.other);
        vcard::merge(&mut self.work, &self.other);
        self.scratch.fill(&self.work, home);
        let f = self.scratch.fields(&self.work);
        let one = 1u32.to_le_bytes();
        let mut all = [(0u8, &[][..]); vcard::FIELDS + 1];
        all[..vcard::FIELDS].copy_from_slice(&f);
        all[vcard::FIELDS] = (tag::FAVOURITE, if fav { &one } else { &[] });
        if store.change(a, &all).is_err() {
            self.io.status = Text::of(b"The store is full");
            return;
        }
        // The picture: the kept one's, else the other's moved over.
        let (pa, na) = Self::photo_pages(store, a);
        let (pb, nb) = Self::photo_pages(store, b);
        let _ = pa;
        for &page in &pb[..nb] {
            if na == 0 {
                let _ = store.change(page, &[(tag::PARENT, &a.to_le_bytes())]);
            } else {
                let _ = store.remove(page);
            }
        }
        // (its place on a server too, when the kept one has none)
        let _ = store.remove_into(b, a);
        drop(guard);
        self.seen = None;
        did::stored(did::b(17));
        self.io.status = Text::of(b"Merged into one");
    }

    /// The pair shown kept as two, and remembered so it isn't asked again.
    fn keep_apart(&mut self, cx: &Ctx) {
        let Some(pair) = self.pair() else { return };
        let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok()) else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let (mut list, mut n, id) = apart(store);
        if n == APART {
            // The oldest answer gives way.
            list.copy_within(1.., 0);
            n -= 1;
        }
        list[n] = pair;
        n += 1;
        let mut bytes = [0u8; APART * 8];
        for (k, (x, y)) in list[..n].iter().enumerate() {
            bytes[k * 8..k * 8 + 4].copy_from_slice(&x.to_le_bytes());
            bytes[k * 8 + 4..k * 8 + 8].copy_from_slice(&y.to_le_bytes());
        }
        let text = &bytes[..n * 8];
        let _ = match id {
            Some(id) => store.change(id, &[(tag::TEXT, text)]).map(|_| ()),
            None => store
                .put(
                    Kind::Data,
                    None,
                    &[(tag::NAME, b"apart"), (tag::TEXT, text)],
                )
                .map(|_| ()),
        };
        self.io.status = Text::of(b"Kept as two people");
    }

    pub(crate) fn merge_view(&mut self, f: &mut Frame, cx: &Ctx) {
        let Some((a, b)) = self.pair() else { return };
        let mut k = [0u8; 8];
        let kn = digits(self.io.n_pairs, &mut k);
        let sub: Text<48> = join(&[
            &k[..kn],
            if self.io.n_pairs == 1 {
                b" pair to look at"
            } else {
                b" pairs to look at"
            },
        ]);
        let y = kit::large_title(f, cx, 36, b"The same person?", sub.get(), tint::CONTACTS) + 8;
        let shared = {
            let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
                return;
            };
            let Some(store) = guard.as_ref() else { return };
            let (Some(ra), Some(rb)) = (store.get(a), store.get(b)) else {
                return;
            };
            vcard::read_into(&ra, &mut self.work);
            vcard::read_into(&rb, &mut self.other);
            let (ca, cb) = (&self.work, &self.other);
            // What they share, as the card shows it.
            let mut shared = Text::<48>::EMPTY;
            for p in &ca.phones[..ca.n_phones] {
                let key = rp_pim::contact::phone_key(p.value.get());
                if key.is_some()
                    && cb.phones[..cb.n_phones]
                        .iter()
                        .any(|q| rp_pim::contact::phone_key(q.value.get()) == key)
                {
                    shared = join(&[b"Both have ", super::shown(p.value.get()).get()]);
                    break;
                }
            }
            if shared.is_empty() {
                for e in &ca.emails[..ca.n_emails] {
                    if cb.emails[..cb.n_emails]
                        .iter()
                        .any(|q| rp_pim::contact::same_email(q.value.get(), e.value.get()))
                    {
                        shared = join(&[b"Both have ", e.value.get()]);
                        break;
                    }
                }
            }
            shared
        };
        // The two side by side.
        let colw = (WIDE - 8) / 2;
        for k in 0..2 {
            let c = if k == 0 { &self.work } else { &self.other };
            let r = Rect::new(MARGIN + k as u16 * (colw + 8), y, colw, 236);
            kit::panel(f, cx, r);
            let mut nm = [0u8; 64];
            let mut nn = 0;
            for &ch in c
                .first
                .get()
                .iter()
                .chain(if c.first.is_empty() { &b""[..] } else { b" " })
                .chain(c.last.get())
            {
                if nn < nm.len() {
                    nm[nn] = ch;
                    nn += 1;
                }
            }
            let disc = self.big_for(&nm[..nn]);
            let id = if k == 0 { a } else { b };
            self.avatar(
                f,
                cx,
                Some(id),
                disc,
                (r.x + (colw - 64) / 2, r.y + 12),
                64,
                cx.fonts.title,
                &nm[..nn],
            );
            let c = if k == 0 { &self.work } else { &self.other };
            let line = Rect::new(r.x, 0, r.w, 1);
            kit::centred(f, line, r.y + 104, cx.fonts.ui, TEXT, &nm[..nn]);
            kit::centred(f, line, r.y + 126, cx.fonts.label, DIM, c.company.get());
            let mut ly = r.y + 152;
            for p in c.phones[..c.n_phones].iter().take(2) {
                kit::centred(
                    f,
                    line,
                    ly,
                    cx.fonts.label,
                    TEXT,
                    super::shown(p.value.get()).get(),
                );
                ly += 20;
            }
            for e in c.emails[..c.n_emails].iter().take(2) {
                kit::centred(f, line, ly, cx.fonts.label, TEXT, e.value.get());
                ly += 20;
            }
        }
        // What they share, and what the one card will hold.
        let r = Rect::new(MARGIN, y + 246, WIDE, 76);
        kit::tinted(f, cx, r, tint::CONTACTS, 0x30);
        kit::text(f, r.x + 14, r.y + 26, cx.fonts.ui, TEXT, shared.get());
        // What the one card will hold, counted (no third card made).
        let (ca, cb) = (&self.work, &self.other);
        let new_phones = cb.phones[..cb.n_phones]
            .iter()
            .filter(|p| {
                let k = rp_pim::contact::phone_key(p.value.get());
                !ca.phones[..ca.n_phones].iter().any(|q| {
                    q.value.get() == p.value.get()
                        || (k.is_some() && rp_pim::contact::phone_key(q.value.get()) == k)
                })
            })
            .count();
        let new_emails = cb.emails[..cb.n_emails]
            .iter()
            .filter(|e| {
                !ca.emails[..ca.n_emails]
                    .iter()
                    .any(|q| rp_pim::contact::same_email(q.value.get(), e.value.get()))
            })
            .count();
        struct Merged {
            n_phones: usize,
            n_emails: usize,
            address: bool,
            birthday: bool,
        }
        let merged = Merged {
            n_phones: (ca.n_phones + new_phones).min(vcard::PHONES),
            n_emails: (ca.n_emails + new_emails).min(vcard::EMAILS),
            address: !ca.address().is_empty() || !cb.address().is_empty(),
            birthday: ca.birthday.or(cb.birthday).is_some(),
        };
        let mut pn = [0u8; 8];
        let pl = digits(merged.n_phones, &mut pn);
        let mut en = [0u8; 8];
        let el = digits(merged.n_emails, &mut en);
        let mut parts: Text<64> = join(&[
            b"As one: ",
            &pn[..pl],
            if merged.n_phones == 1 {
                b" number, "
            } else {
                b" numbers, "
            },
            &en[..el],
            if merged.n_emails == 1 {
                b" e-mail"
            } else {
                b" e-mails"
            },
        ]);
        if merged.address {
            parts = join(&[parts.get(), b", address"]);
        }
        if merged.birthday {
            parts = join(&[parts.get(), b", birthday"]);
        }
        kit::fitted(
            f,
            r.x + 14,
            r.y + 54,
            cx.fonts.ui,
            DIM,
            parts.get(),
            r.w - 28,
        );
        kit::key(f, cx, MERGE_KEY, kit::KeyState::On);
        kit::centred(
            f,
            MERGE_KEY,
            MERGE_KEY.y + 33,
            cx.fonts.ui,
            TEXT,
            b"Merge into one",
        );
        kit::key(f, cx, APART_KEY, kit::KeyState::Rest);
        kit::centred(
            f,
            APART_KEY,
            APART_KEY.y + 33,
            cx.fonts.ui,
            TEXT,
            b"Keep both",
        );
    }

    // ---- Pictures from the card -----------------------------------------

    /// The chooser asks the card for its pictures too.
    pub(crate) fn ask_card_pics(&mut self) {
        self.io.want_card = Some(Want::Pics);
    }

    /// Whether the card is free for the chooser's next thumbnail.
    pub(crate) const fn card_idle(&self) -> bool {
        self.io.job.is_none()
            && self.io.want_card.is_none()
            && self.io.card_asked.is_none()
            && self.io.files.card_free()
    }

    /// Card picture `n` wanted for the chooser's grid: the one kept.
    pub(crate) fn ask_kept_thumb(&mut self, n: u8) {
        self.io.want_card = Some(Want::Kept(n));
    }

    /// Card picture `n` read for the chooser's grid (its Exif thumbnail
    /// where it has one, else its own pixels at the size needed), in the
    /// decoder's 96 px slot: whether it started.
    pub(crate) fn start_card_thumb(&mut self, cx: &Ctx, n: u8) -> bool {
        let Some(pics) = cx.pics else { return false };
        if let Some(old) = self.io.job.take() {
            pics.free(old.pic);
        }
        let side = jpeg::SIDE as u16;
        let pic = match pics.alloc(side, side) {
            Some(p) => p,
            None => {
                self.drop_big_faces(cx);
                let Some(p) = pics.alloc(side, side) else {
                    return false;
                };
                p
            }
        };
        pics.write(pic, |px| px.fill(0));
        self.dec = Decoder::new();
        self.dec.pace();
        self.io.job = Some(PicJob { n, pic });
        self.io.want_card = Some(Want::Pic(n, 0));
        true
    }

    /// A piece of the card's picture: decoded on, the next piece asked,
    /// or the square handed to the chooser's grid.
    fn pic_piece(&mut self, ok: bool, body: &[u8], at: u64, cx: &Ctx) {
        let (Some(job), Some(pics)) = (self.io.job, cx.pics) else {
            return;
        };
        let fail = |this: &mut Self, why: &'static [u8]| {
            pics.free(job.pic);
            this.io.job = None;
            this.card_thumb_failed(job.n, why);
            this.pick_pump();
        };
        let (Some(size), true) = (body.get(..4), ok) else {
            return fail(self, b"The card's picture couldn't be read");
        };
        let size = u64::from(u32::from_le_bytes([size[0], size[1], size[2], size[3]]));
        let data = &body[4..];
        let last = at + data.len() as u64 >= size;
        let mut got = Ok(Progress::Done);
        let dec = &mut self.dec;
        pics.write(job.pic, |px| got = dec.feed(data, last, px));
        match got {
            Ok(Progress::More(n)) if n > 0 || !data.is_empty() => {
                self.io.want_card = Some(Want::Pic(job.n, at + n as u64));
            }
            Ok(Progress::More(_)) => fail(self, b"The picture ends too soon"),
            Ok(Progress::Done) => {
                let cell = self.card_thumb_done(cx, job.n, job.pic);
                pics.free(job.pic);
                self.io.job = None;
                if let (Some(k), Some(key)) = (cell, self.io.key.take()) {
                    self.io.want_card = Some(Want::Keep(k as u8, key));
                }
                self.pick_pump();
            }
            Err(_) => fail(self, b"That picture can't be read (JPEG only)"),
        }
    }
}

/// A vCard's picture decoded into person `id`'s (in a picture slot, a
/// piece of its base64 at a time): whether it was kept.
// (its own frame: the decoder's pixel counts are 1.3 KB of it)
#[inline(never)]
fn picture_of(
    dec: &mut Decoder,
    buf: &mut [u8; 2048],
    cx: &Ctx,
    store: &mut Store<'_>,
    id: u32,
    text: &[u8],
    p: vcard::Photo,
) -> bool {
    let Some(pics) = cx.pics else { return false };
    let Some(mut bytes) = vcard::PhotoBytes::of(text, p) else {
        return false;
    };
    let Some(pic) = pics.alloc(jpeg::SIDE as u16, jpeg::SIDE as u16) else {
        return false;
    };
    *dec = Decoder::new();
    let mut done = false;
    pics.write(pic, |px| {
        px.fill(0);
        let mut have = 0;
        let mut end = false;
        loop {
            while have < buf.len() && !end {
                match bytes.next() {
                    Some(b) => {
                        buf[have] = b;
                        have += 1;
                    }
                    None => end = true,
                }
            }
            match dec.feed(&buf[..have], end, px) {
                Ok(Progress::Done) => {
                    done = true;
                    return;
                }
                Ok(Progress::More(n)) if n > 0 => {
                    buf.copy_within(n..have, 0);
                    have -= n;
                }
                // Nothing used of a full window (headers past it) or an
                // error: no picture.
                _ => return,
            }
        }
    });
    let mut kept = false;
    if done {
        let dec = dec.pixels();
        pics.write(pic, |px| {
            let get = |x: usize, y: usize| {
                let (r, g, b) = dec.rgb(px, x, y);
                (i32::from(r), i32::from(g), i32::from(b))
            };
            kept = photo::encode_with(&get, |page| {
                store
                    .put(
                        Kind::Ink,
                        None,
                        &[(tag::PARENT, &id.to_le_bytes()), (tag::INK, page)],
                    )
                    .is_ok()
            });
        });
        if !kept {
            let (ids, n) = Contacts::photo_pages(store, id);
            for &page in &ids[..n.min(PHOTO_PAGES)] {
                let _ = store.remove(page);
            }
        }
    }
    pics.free(pic);
    kept
}

/// The export from record `from` on (`from` 0: the first), each piece to
/// `sink` with its record's number, until `sink` answers false. A vCard
/// file has no head or tail: its people one after another.
fn emit_from(
    store: &Store<'_>,
    work: &mut Card,
    jpeg: &mut [u8; JPEG_ROOM],
    v: Version,
    from: usize,
    sink: &mut dyn FnMut(usize, &[u8]) -> bool,
) {
    let mut go = true;
    for (k, r) in store.all(Kind::Contact).enumerate().skip(from) {
        if !go {
            return;
        }
        vcard::read_into(&r, work);
        let n = picture_jpeg(store, r.id, jpeg);
        let photo = n.map(|n| (&jpeg[..n], &b"jpeg"[..]));
        vcard::write(work, photo, v, |b| go = go && sink(k, b));
    }
}

/// The room a person's picture is written as a JPEG in.
pub(crate) const JPEG_ROOM: usize = 8192;

/// Person `id`'s kept picture as a JPEG in `out` (quality 85, lower if it
/// doesn't fit): its length; `None` without a picture.
fn picture_jpeg(store: &Store<'_>, id: u32, out: &mut [u8; JPEG_ROOM]) -> Option<usize> {
    let (ids, n) = Contacts::photo_pages(store, id);
    if n == 0 {
        return None;
    }
    let mut pages: [&[u8]; PHOTO_PAGES] = [&[]; PHOTO_PAGES];
    for (p, &page) in pages.iter_mut().zip(&ids[..n]) {
        *p = store.get(page)?.text(tag::INK);
    }
    let kept = photo::Kept::of(&pages[..n])?;
    [85, 70, 50]
        .into_iter()
        .find_map(|q| rp_pim::jpeg_out::encode(&|x, y| kept.rgb(x, y), q, out))
}

#[cfg(test)]
impl Contacts {
    /// The tools' key `k` as last drawn.
    pub(crate) fn io_tool_for_test(&self, k: usize) -> Rect {
        self.io.tools_at[k].0
    }
    /// The files' row `k` as last drawn.
    pub(crate) fn io_row_for_test(&self, k: usize) -> Option<Rect> {
        self.io.files.shown().get(k).map(|r| r.0)
    }
    /// The merge screen's Merge key (else Keep both).
    pub(crate) const fn io_merge_key_for_test(&self, merge: bool) -> Rect {
        if merge { MERGE_KEY } else { APART_KEY }
    }
}
