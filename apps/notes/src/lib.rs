//! Notes, version 2 ([notes-rule0.md](../../../docs/design/notes-rule0.md)):
//! an app program ([`rp_app::Program`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 listed note names and
//! drew ink as jagged one-pixel lines; Keep shows a grid of coloured cards
//! and Apple mixes ink, text and checklists in one note. Ours does both on
//! the X51v: cards with a miniature of the ink, and notes made of blocks.
//! Ink is smoothed (the touch points fitted by a Catmull-Rom curve and
//! laid down as anti-aliased round stamps, width from speed since the
//! TSC2046 has no pressure), painted once into a picture the 2700G only
//! places; a stroke added paints only itself.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::did;
use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::menu::{self, Menu, Setting};
use rp_app::several::{self, Several};
use rp_app::{
    Argb, Ctx, Event, Field, Frame, Key, MARGIN, Pic, Program, Rect, Reply, Text, W, WIDE,
};

mod pen;
use rp_pim::store::{Kind, tag};

/// One block of a note, as a note is written (the previews' samples, and
/// the store's text and ink once parsed).
#[derive(Clone, Copy, Debug)]
pub enum Block {
    /// A paragraph.
    Text(&'static [u8]),
    /// A checklist item, ticked or not.
    Check(&'static [u8], bool),
    /// Handwriting: strokes as point lists in a 448 x 196 box.
    Ink(&'static [&'static [(i16, i16)]]),
}

/// One note, as written (the previews' samples).
#[derive(Clone, Copy, Debug)]
pub struct Note {
    /// Its title.
    pub title: &'static [u8],
    /// Its blocks.
    pub blocks: &'static [Block],
    /// Its colour (an identity colour).
    pub colour: Argb,
    /// Pinned.
    pub pinned: bool,
}

/// The views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// The grid of cards.
    Home,
    /// One note (its place in the store's order).
    Note(u8),
}

pub mod clip;
pub mod doc;
pub mod export;
pub mod import;
pub mod words;

use doc::INK_LINE;

/// A stroke's style bit: an extension byte follows its first point (the
/// ink block it belongs to, and whether a width for each point follows its
/// steps). Strokes written before blocks have none: block 0, one width.
pub const EXT: u8 = 0x80;
/// The extension byte's bit: the stroke's widths follow its steps, four
/// bits a point ([`width_scale`]).
const EXT_WIDTHS: u8 = 0x80;

/// The packed stroke `ink` starts with: its length in bytes (`None`
/// where the ink ends, or breaks).
fn stroke_len(ink: &[u8]) -> Option<usize> {
    let count = usize::from(*ink.first()?);
    let style = *ink.get(1)?;
    let mut len = 6 + 2 * count.checked_sub(1)?;
    if style & EXT != 0 {
        let ext = *ink.get(6)?;
        len += 1;
        if ext & EXT_WIDTHS != 0 {
            len += count.div_ceil(2);
        }
    }
    (len <= ink.len()).then_some(len)
}

/// A packed stroke unpacked: its style (without [`EXT`]), its points'
/// count, its ink block, and whether `widths` were filled.
#[derive(Clone, Copy, Debug)]
struct Unpacked {
    style: u8,
    n: usize,
    block: u8,
    widths: bool,
}

/// A packed stroke ([`stroke_len`]'s bytes) as its points (and, where it
/// has them, its widths).
fn unpack_all(s: &[u8], pts: &mut [(i16, i16); 255], widths: &mut [u8; 255]) -> Unpacked {
    let count = usize::from(s[0]);
    let (ext, steps) = if s[1] & EXT != 0 { (s[6], 7) } else { (0, 6) };
    let mut x = i16::from_le_bytes([s[2], s[3]]);
    let mut y = i16::from_le_bytes([s[4], s[5]]);
    pts[0] = (x, y);
    for k in 1..count {
        x = x.saturating_add(i16::from(s[steps + 2 * k - 2] as i8));
        y = y.saturating_add(i16::from(s[steps + 2 * k - 1] as i8));
        pts[k] = (x, y);
    }
    let has = ext & EXT_WIDTHS != 0;
    if has {
        let w = steps + 2 * (count - 1);
        for (k, out) in widths.iter_mut().enumerate().take(count) {
            let b = s[w + k / 2];
            *out = if k % 2 == 0 { b & 15 } else { b >> 4 };
        }
    }
    Unpacked {
        style: s[1] & !EXT,
        n: count,
        block: ext & 0x7F,
        widths: has,
    }
}

/// [`unpack_all`] for the points alone: its style and how many.
fn unpack(s: &[u8], pts: &mut [(i16, i16); 255]) -> (u8, usize) {
    let mut w = [0u8; 255];
    let u = unpack_all(s, pts, &mut w);
    (u.style, u.n)
}

/// The block a packed stroke belongs to.
fn block_of(s: &[u8]) -> u8 {
    if s[1] & EXT != 0 { s[6] & 0x7F } else { 0 }
}

/// A point's width (four bits) as a scale of the stroke's size, in 1/12:
/// 8 is the size itself, 0 a third of it, 15 nearly twice.
#[must_use]
pub const fn width_scale(w: u8) -> i32 {
    (w as i32 & 15) + 4
}

/// How much of `ink` is whole strokes that fit a field (the tests': a
/// field never ends mid-stroke).
#[cfg(test)]
fn split(ink: &[u8]) -> usize {
    let mut at = 0;
    while let Some(n) = stroke_len(&ink[at..]) {
        if at + n > rp_pim::store::TEXT_MAX {
            break;
        }
        at += n;
    }
    at
}

/// The pages a note's ink may go on to past its own record (`Kind::Ink`
/// records naming it, about 4,000 bytes each): a record held it all at
/// first, and a note written full took no more (R206). With these a note
/// holds some 64 KB of strokes, a quarter of the organiser's whole store.
const PAGES: usize = 15;

/// Note `id`'s ink pages, in the order they were added.
/// Whether note `id` is as [`Notes::new_note`] made it: its text only the
/// ink block, no strokes, no title, no pages (R403's cancelled import).
fn untouched(cx: &Ctx, id: u32) -> bool {
    let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
        return false;
    };
    let Some(store) = g.as_ref() else {
        return false;
    };
    let Some(r) = store.get(id) else {
        return false;
    };
    r.text(tag::TEXT) == [INK_LINE]
        && r.text(tag::INK).is_empty()
        && r.text(tag::TITLE).is_empty()
        && pages(store, id).1 == 0
}

fn pages(store: &rp_pim::store::Store<'_>, id: u32) -> ([u32; PAGES], usize) {
    let mut ids = [0u32; PAGES];
    let mut n = 0;
    for r in store.all(Kind::Ink) {
        if r.num(tag::PARENT) == Some(id) && n < PAGES && !doc::is_text_page(&r) {
            // Kept in order as they come (the store gives none).
            let at = ids[..n].iter().position(|&i| i > r.id).unwrap_or(n);
            ids.copy_within(at..n, at + 1);
            ids[at] = r.id;
            n += 1;
        }
    }
    (ids, n)
}

/// [`pages`] through the app's store (none where it is busy or away).
fn pages_of(cx: &Ctx, id: u32) -> ([u32; PAGES], usize) {
    cx.pim
        .and_then(|c| c.try_borrow().ok())
        .and_then(|g| g.as_ref().map(|s| pages(s, id)))
        .unwrap_or(([0; PAGES], 0))
}

/// The first stroke of ink block `block` a point of the pen's `path` came
/// within 8 px of taken out of `ink`: its bytes closed over.
#[inline(never)]
fn erase_in(ink: &mut [u8], inn: &mut usize, path: &[(i16, i16)], block: u8) -> bool {
    let near = |s: &[(i16, i16)]| {
        s.iter().any(|&(x, y)| {
            path.iter()
                .any(|&(a, b)| (x - a).abs() < 8 && (y - b).abs() < 8)
        })
    };
    let mut pts = [(0i16, 0i16); 255];
    let mut at = 0;
    while let Some(len) = stroke_len(&ink[at..*inn]) {
        let (_, k) = unpack(&ink[at..at + len], &mut pts);
        if block_of(&ink[at..at + len]) == block && near(&pts[..k]) {
            ink.copy_within(at + len..*inn, at);
            *inn -= len;
            return true;
        }
        at += len;
    }
    false
}

/// Every stroke of block `b` taken out of `ink` (the rest closed up):
/// whether any was.
fn drop_block(ink: &mut [u8], inn: &mut usize, b: u8) -> bool {
    let (mut at, mut to) = (0, 0);
    while let Some(len) = stroke_len(&ink[at..*inn]) {
        if block_of(&ink[at..at + len]) != b {
            ink.copy_within(at..at + len, to);
            to += len;
        }
        at += len;
    }
    let had = to != *inn;
    *inn = to;
    had
}

/// Packed stroke `s` as block `b`'s, into `out`: its length (a stroke
/// from before blocks gains its extension byte).
fn reblock(s: &[u8], b: u8, out: &mut [u8]) -> Option<usize> {
    let len = stroke_len(s)?;
    if s[1] & EXT != 0 {
        let to = out.get_mut(..len)?;
        to.copy_from_slice(&s[..len]);
        to[6] = (to[6] & EXT_WIDTHS) | (b & 0x7F);
        Some(len)
    } else {
        let to = out.get_mut(..len + 1)?;
        to[..6].copy_from_slice(&s[..6]);
        to[1] |= EXT;
        to[6] = b & 0x7F;
        to[7..].copy_from_slice(&s[6..len]);
        Some(len + 1)
    }
}

/// The last stroke taken off `ink` (its start is the ink's new end).
fn drop_last(ink: &[u8], inn: &mut usize) -> bool {
    let (mut at, mut last) = (0, 0);
    while let Some(len) = stroke_len(&ink[at..*inn]) {
        last = at;
        at += len;
    }
    let had = *inn > 0;
    *inn = last;
    had
}

/// The ink a note's own record takes: its text may always be 2,000 bytes
/// beside it (the record holds about 4,080 with its title and marks).
/// The first pages filled the note's record with 4,000 bytes of ink, and
/// then nothing could be typed in it (the user on the X51v, 2026-11-15).
/// The ink past this is its pages'.
const OWN_INK: usize = 1900;

/// A change to a record's ink.
enum InkOp<'a> {
    /// A packed stroke added at its end.
    Add(&'a [u8]),
    /// The first stroke of the block the pen's path crossed taken out.
    Erase(&'a [(i16, i16)], u8),
    /// Its last stroke taken off.
    Last,
    /// Every stroke of a block taken out (its line cut).
    DropBlock(u8),
}

/// One change to the ink of record `rec` (a note, or with `page` one of
/// its ink pages, removed once it is empty): false where it did not
/// apply (no room, no stroke crossed, no ink). The ink is two fields of
/// whole strokes, the second following the first, and a change copies
/// only the one it touches: a stroke is added to the second once that
/// has any, so their order holds. (The first version copied the text and
/// both fields for every change: a 6 to 7.5 KB frame on a 40 KB stack,
/// over the stack rule's 4,096.)
#[inline(never)]
fn ink_op(cx: &Ctx, rec: u32, op: InkOp<'_>, page: bool) -> bool {
    use rp_pim::store::TEXT_MAX;
    let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok()) else {
        return false;
    };
    let Some(store) = guard.as_mut() else {
        return false;
    };
    let mut buf = [0u8; TEXT_MAX];
    let lens = |store: &rp_pim::store::Store<'_>| {
        store
            .get(rec)
            .map(|r| (r.text(tag::INK).len(), r.text(tag::INK_MORE).len()))
    };
    let Some((a, b)) = lens(store) else {
        return false;
    };
    // The fields to try, in the order the change reads them.
    let fields: [u8; 2] = match op {
        // The note's own record: its first field only, to `OWN_INK`.
        InkOp::Add(s) if !page && (b > 0 || a + s.len() > OWN_INK) => return false,
        InkOp::Add(s) if b > 0 || a + s.len() > TEXT_MAX => [tag::INK_MORE, 0],
        InkOp::Add(_) => [tag::INK, 0],
        InkOp::Erase(..) | InkOp::DropBlock(_) => [tag::INK, tag::INK_MORE],
        InkOp::Last if b > 0 => [tag::INK_MORE, 0],
        InkOp::Last => [tag::INK, 0],
    };
    let mut done = false;
    for t in fields.into_iter().filter(|&t| t != 0) {
        let Some(r) = store.get(rec) else {
            return false;
        };
        let mut n = r.text(t).len().min(buf.len());
        buf[..n].copy_from_slice(&r.text(t)[..n]);
        let changed = match op {
            InkOp::Add(s) => buf.get_mut(n..n + s.len()).is_some_and(|to| {
                to.copy_from_slice(s);
                n += s.len();
                true
            }),
            InkOp::Erase(path, block) => erase_in(&mut buf, &mut n, path, block),
            InkOp::Last => drop_last(&buf, &mut n),
            InkOp::DropBlock(b) => drop_block(&mut buf, &mut n, b),
        };
        if changed {
            done = store.change(rec, &[(t, &buf[..n])]).is_ok();
            // a block's strokes may be in both fields
            if !matches!(op, InkOp::DropBlock(_)) {
                break;
            }
        }
    }
    if done && page && lens(store) == Some((0, 0)) {
        let _ = store.remove(rec);
    }
    done
}

/// The packed stroke `stroke` added at the end of note `id`'s ink: the
/// last page's, or the note's own while it has none; where that is full, a
/// new page. (Its ink block's line is the caller's: the stroke names it.)
fn add_stroke(cx: &Ctx, id: u32, stroke: &[u8]) -> bool {
    let (page, np) = pages_of(cx, id);
    let on_last = match page[..np].last() {
        Some(&p) => ink_op(cx, p, InkOp::Add(stroke), true),
        None => ink_op(cx, id, InkOp::Add(stroke), false),
    };
    on_last
        || (np < PAGES
            && cx
                .pim
                .and_then(|c| c.try_borrow_mut().ok())
                .and_then(|mut g| {
                    g.as_mut()?
                        .put(
                            Kind::Ink,
                            None,
                            &[(tag::PARENT, &id.to_le_bytes()), (tag::INK, stroke)],
                        )
                        .ok()
                })
                .is_some())
}

/// An edit to note `id`'s text through the app's store
/// ([`doc::edit`]).
fn text_op(cx: &Ctx, id: u32, e: &doc::Edit<'_>) -> Result<([u8; 4], usize), doc::Refused> {
    let mut g = cx
        .pim
        .and_then(|c| c.try_borrow_mut().ok())
        .ok_or(doc::Refused::Full)?;
    let store = g.as_mut().ok_or(doc::Refused::Full)?;
    doc::edit(store, id, e)
}

/// The last stroke of record `rec`'s ink copied into `out`: its length (0
/// with no ink).
#[inline(never)]
fn last_stroke(cx: &Ctx, rec: u32, out: &mut [u8; STROKE_MAX]) -> usize {
    let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
        return 0;
    };
    let Some(r) = guard.as_ref().and_then(|s| s.get(rec)) else {
        return 0;
    };
    let field = if r.text(tag::INK_MORE).is_empty() {
        r.text(tag::INK)
    } else {
        r.text(tag::INK_MORE)
    };
    let (mut at, mut last) = (0, None);
    while let Some(len) = stroke_len(&field[at..]) {
        last = Some((at, len));
        at += len;
    }
    match last {
        Some((at, len)) if len <= out.len() => {
            out[..len].copy_from_slice(&field[at..at + len]);
            len
        }
        _ => 0,
    }
}

/// `text` on a note's paper as [`kit::fitted`] draws it, the part that
/// holds the search `q` marked first as a highlighter marks paper (a
/// yellow band under the letters: a search's matches were found but not
/// shown).
fn marked(
    f: &mut Frame,
    (x, y): (u16, u16),
    font: &'static rp_app::Font,
    colour: Argb,
    text: &[u8],
    max: u16,
    q: &[u8],
) {
    if let Some(m) = rp_app::words::find(text, q) {
        let x0 = font.width(&text[..m.start]);
        let w = font.width(&text[m]).min(max.saturating_sub(x0));
        if w > 0 {
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(
                    x + x0,
                    y.saturating_sub(u16::from(font.ascent)),
                    w,
                    u16::from(font.line),
                ),
                color: kit::keep(0xFFFF_E066),
            });
        }
    }
    kit::fitted(f, x, y, font, colour, text, max);
}

/// The pen's six colours (`STYLE` bits 0-2 choose), dark first.
pub const PEN: [Argb; 6] = [
    kit::keep(0xFF20_2A38),
    kit::keep(0xFF1C_3A6E),
    kit::keep(0xFFC0_3030),
    kit::keep(0xFF2E_8B57),
    kit::keep(0xFFFF_9F2E),
    kit::keep(0xFF7A_3FC0),
];
/// A stroke's style bit: the marker (wide, see-through yellow).
pub const MARKER: u8 = 0x08;
/// A marker stroke's style bit: it takes the colour in bits 0-2 (the
/// user on the X51v, 2026-11-15: a colour chosen with the marker
/// switched to the pen). Without it, the marker's own yellow (every
/// marker stroke written before).
pub const MARKER_HUE: u8 = 0x40;
/// A stroke's size, style bits 4-5: 0 medium (every stroke written before
/// sizes), 1 fine, 2 bold (2026-11-14).
pub const SIZE_FINE: u8 = 0x10;
/// See [`SIZE_FINE`].
pub const SIZE_BOLD: u8 = 0x20;

/// A stroke's points thinned as it is kept (Ramer-Douglas-Peucker, a
/// pixel's tolerance): the pen gives a point every few pixels, a line
/// needs its two ends and a curve a few more, so a note holds several
/// times the writing in the same room and the spline brush draws the same
/// stroke. Returns how many of `pts[..n]` are left, in place.
fn simplify(pts: &mut [(i16, i16); LIVE], ws: &mut [u8; LIVE], n: usize) -> usize {
    if n < 3 {
        return n;
    }
    let mut keep = [false; LIVE];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = [(0usize, 0usize); 24];
    stack[0] = (0, n - 1);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (a, b) = stack[sp];
        if b <= a + 1 {
            continue;
        }
        let (ax, ay) = (i64::from(pts[a].0), i64::from(pts[a].1));
        let (dx, dy) = (i64::from(pts[b].0) - ax, i64::from(pts[b].1) - ay);
        let len2 = (dx * dx + dy * dy).max(1);
        // The point farthest from the chord (its distance squared times
        // the chord's length squared: no divide, no root).
        let (mut far, mut at) = (0i64, a);
        for (k, q) in pts.iter().enumerate().take(b).skip(a + 1) {
            let cross = dx * (i64::from(q.1) - ay) - dy * (i64::from(q.0) - ax);
            if cross * cross > far {
                far = cross * cross;
                at = k;
            }
        }
        if far > len2 {
            keep[at] = true;
            if sp + 2 <= stack.len() {
                stack[sp] = (a, at);
                stack[sp + 1] = (at, b);
                sp += 2;
            } else {
                // No room to split further: keep the span as it is.
                keep[a..=b].iter_mut().for_each(|k| *k = true);
            }
        }
    }
    let mut m = 0;
    for k in 0..n {
        if keep[k] {
            pts[m] = pts[k];
            ws[m] = ws[k];
            m += 1;
        }
    }
    m
}

/// Packs `strokes` into `out` (the store's `INK` field): per stroke its
/// point count, its style (the pen colour 0-4, [`MARKER`]), the first
/// point as two little-endian i16, then each next one as a byte pair of
/// signed steps (a longer step is split, so nothing is lost). The length,
/// or `None` when it doesn't fit. `styles` gives each stroke's style (0
/// when shorter).
pub fn encode_ink(strokes: &[&[(i16, i16)]], out: &mut [u8]) -> Option<usize> {
    encode_styled(strokes, &[], out)
}

/// [`encode_ink`] with each stroke's style.
pub fn encode_styled(strokes: &[&[(i16, i16)]], styles: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    for (si, st) in strokes.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        let style = styles.get(si).copied().unwrap_or(0) & !EXT;
        n += encode_stroke(st, None, style, 0, out.get_mut(n..)?)?;
    }
    Some(n)
}

/// One stroke packed (version 2): its points, a width for each where
/// given (four bits, [`width_scale`]), its style and its ink block (block
/// 0 with no widths packs as version 1, the way every stroke before blocks
/// was kept). Long steps are split (a split point takes the width before
/// it), so nothing is lost. The length, or `None` when it doesn't fit.
pub fn encode_stroke(
    st: &[(i16, i16)],
    widths: Option<&[u8]>,
    style: u8,
    block: u8,
    out: &mut [u8],
) -> Option<usize> {
    if st.is_empty() {
        return Some(0);
    }
    let mut pts = [(0i16, 0i16); 255];
    let mut ws = [8u8; 255];
    let w_of = |k: usize| widths.and_then(|w| w.get(k)).copied().unwrap_or(8) & 15;
    let mut k = 1;
    let mut last = st[0];
    pts[0] = last;
    ws[0] = w_of(0);
    for (i, &p) in st.iter().enumerate().skip(1) {
        while k < pts.len() && ((p.0 - last.0).abs() > 127 || (p.1 - last.1).abs() > 127) {
            last = (
                last.0 + (p.0 - last.0).clamp(-127, 127),
                last.1 + (p.1 - last.1).clamp(-127, 127),
            );
            pts[k] = last;
            ws[k] = w_of(i - 1);
            k += 1;
        }
        if k < pts.len() {
            pts[k] = p;
            ws[k] = w_of(i);
            k += 1;
            last = p;
        }
    }
    let ext = block != 0 || widths.is_some();
    let mut n = 0;
    let mut put = |b: u8| -> Option<()> {
        *out.get_mut(n)? = b;
        n += 1;
        Some(())
    };
    put(k as u8)?;
    put(if ext { style | EXT } else { style & !EXT })?;
    for b in pts[0].0.to_le_bytes().iter().chain(&pts[0].1.to_le_bytes()) {
        put(*b)?;
    }
    if ext {
        put((block & 0x7F) | if widths.is_some() { EXT_WIDTHS } else { 0 })?;
    }
    for w in pts[..k].windows(2) {
        put((w[1].0 - w[0].0) as i8 as u8)?;
        put((w[1].1 - w[0].1) as i8 as u8)?;
    }
    if widths.is_some() {
        for pair in ws[..k].chunks(2) {
            put(pair[0] | pair.get(1).copied().unwrap_or(0) << 4)?;
        }
    }
    Some(n)
}

/// Unpacks the store's `INK` field into `pts`, each stroke's end in
/// `ends` and its style in `styles`: the strokes read (a damaged field
/// stops where it breaks).
pub fn decode_ink(
    ink: &[u8],
    pts: &mut [(i16, i16)],
    ends: &mut [u16],
    styles: &mut [u8],
) -> usize {
    let (mut at, mut np, mut ns) = (0usize, 0usize, 0usize);
    let mut one = [(0i16, 0i16); 255];
    while ns < ends.len() {
        let Some(len) = stroke_len(&ink[at..]) else {
            break;
        };
        let (style, count) = unpack(&ink[at..at + len], &mut one);
        if np + count > pts.len() {
            break;
        }
        if let Some(st) = styles.get_mut(ns) {
            *st = style;
        }
        pts[np..np + count].copy_from_slice(&one[..count]);
        np += count;
        ends[ns] = np as u16;
        ns += 1;
        at += len;
    }
    ns
}

/// A note's text and ink for the store from its blocks (the previews put
/// their samples in through it): the text's lines (`[ ] ` and `[x] ` mark
/// checklist items, a line of byte 1 the ink's place) and the packed ink.
/// The lengths.
pub fn fields_of(blocks: &[Block], text: &mut [u8], ink: &mut [u8]) -> (usize, usize) {
    let (mut t, mut i) = (0usize, 0usize);
    let mut push = |b: &[u8], t: &mut usize| {
        for &c in b {
            if *t < text.len() {
                text[*t] = c;
                *t += 1;
            }
        }
    };
    for (k, b) in blocks.iter().enumerate() {
        if k > 0 {
            push(b"\n", &mut t);
        }
        match b {
            Block::Text(s) => push(s, &mut t),
            Block::Check(s, done) => {
                push(if *done { b"[x] " } else { b"[ ] " }, &mut t);
                push(s, &mut t);
            }
            Block::Ink(st) => {
                push(&[INK_LINE], &mut t);
                i = encode_ink(st, ink).unwrap_or(0);
            }
        }
    }
    (t, i)
}

/// A line of a note as a view shows it.
#[derive(Clone, Copy, Debug)]
enum Line {
    Text(Text<48>),
    Check(Text<48>, bool),
    Ink,
}

/// Notes the home holds.
pub const NOTES: usize = 250;

/// A note as the home keeps it, its first lines read from the store as
/// its sheet is drawn ([`Row::lines`]). (Its lines kept here, there was
/// room for 24, and the 25th was in no list and no search: R689.)
#[derive(Clone, Copy, Debug)]
struct Row {
    id: u32,
    title: Text<32>,
    colour: Argb,
    pinned: bool,
    paper: u8,
    /// Whether the note holds the search typed (title or text).
    found: bool,
    /// Written lines its sheet shows, 3 at most, and whether it holds a
    /// checklist.
    n: u8,
    checks: bool,
    /// It holds strokes (its own ink field: the first pages hold them), or
    /// a place for them.
    inked: bool,
    /// When it was last changed, minutes from 1970 (0: never stamped).
    changed: u32,
    /// Its folder (its categories' first name; empty: none).
    folder: Text<24>,
}

impl Row {
    fn of(r: &rp_pim::store::Rec<'_>) -> Self {
        let mut row = Self {
            id: r.id,
            title: Text::of(r.text(tag::TITLE)),
            colour: kit::IDENTITY[(r.num(tag::COLOUR).unwrap_or(1) % 8) as usize],
            pinned: r.num(tag::PINNED) == Some(1),
            paper: r.num(tag::PAPER).unwrap_or(0).min(2) as u8,
            found: true,
            n: 0,
            checks: false,
            inked: !r.text(tag::INK).is_empty(),
            changed: r.num(tag::CHANGED).unwrap_or(0),
            folder: Text::of(
                r.text(tag::CATEGORIES)
                    .split(|&c| c == b'\n')
                    .next()
                    .unwrap_or(&[]),
            ),
        };
        for l in Self::lines(r) {
            match l {
                Line::Ink => row.inked = true,
                Line::Check(..) => row.checks = true,
                Line::Text(_) => {}
            }
            row.n += u8::from(row.n < 3 && !matches!(l, Line::Ink));
        }
        row
    }

    /// The lines of its text.
    fn lines(r: &rp_pim::store::Rec<'_>) -> impl Iterator<Item = Line> {
        r.text(tag::TEXT).split(|&c| c == b'\n').map(|l| {
            let l = l.strip_prefix(&[doc::CONT]).unwrap_or(l);
            if doc::ink_block(l).is_some() {
                Line::Ink
            } else if let Some(t) = l.strip_prefix(b"[x] ") {
                Line::Check(Text::of(t), true)
            } else if let Some(t) = l.strip_prefix(b"[ ] ") {
                Line::Check(Text::of(t), false)
            } else {
                Line::Text(Text::of(l))
            }
        })
    }
}

/// `v` as digits.
fn digits(mut v: usize, out: &mut [u8]) -> usize {
    let mut b = [0u8; 5];
    let mut n = b.len();
    loop {
        n -= 1;
        b[n] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 || n == 0 {
            break;
        }
    }
    let k = b.len() - n;
    out[..k].copy_from_slice(&b[n..]);
    k
}

/// A tool of the note's strip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Pen,
    Marker,
    Erase,
    Text,
    List,
    /// Lines selected for Cut, Copy and Paste ([`clip`]).
    Select,
}

/// The home's search field, and its filters (the foot's tabs).
/// The search field, the content's first line under the band (R469).
const SEARCH: Rect = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 44);
const FILTERS: [&[u8]; 4] = [b"All", b"Pinned", b"Lists", b"Ink"];
/// A note's folder key over its paper, left of the three-dot key, and its
/// title's line (a tap names either: Windows Mobile's Rename/Move).
const FOLDER_KEY: Rect = Rect::new(menu::MORE.x - 156, PAPER.y + 14, 148, 34);
const TITLE_LINE: Rect = Rect::new(PAPER.x + 16, PAPER.y + 6, ZOOM_KEY.x - PAPER.x - 24, 48);
/// The ZOOM key (Windows Mobile's Zoom 200%), in the title row before the
/// folder key.
const ZOOM_KEY: Rect = Rect::new(FOLDER_KEY.x - 66, FOLDER_KEY.y, 62, FOLDER_KEY.h);
/// Zoomed, the band under the rows that slides the writing sideways (the
/// sheet is twice the paper's width there): its left half and its right.
const PAN_H: u16 = 30;
/// How far a tap on the band slides the sheet (sheet pixels).
const PAN_STEP: u16 = INK_W / 4;
/// Folders at most (one page of them, each with its keys).
const FOLDERS: usize = 8;
/// The folders page's rows: All notes, then each folder.
const FOLDER_ROW0: u16 = kit::CONTENT.y + 4;
const FOLDER_STEP: u16 = 47;

/// What is being named: a note's title or folder, or folder `k` renamed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Naming {
    Title,
    Folder,
    Rename(usize),
}

/// A tap on the folders page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FolderHit {
    All,
    Open(usize),
    Rename(usize),
    Delete(usize),
}
/// Ink on paper: the same in both looks.
const INK: Argb = kit::keep(0xFF20_2A38);
const INK_DIM: Argb = kit::keep(0xFF4E_5664);
const INK_DONE: Argb = kit::keep(0xFF5C_616A);

/// A note's paper: a pastel of its colour, the same in both looks (paper
/// is paper; version 2's cards were grey glass with a colour bar).
fn paper_of(c: Argb) -> Argb {
    // Soft paper, not white: half of white's light (it was 84%, the
    // brightest thing in either look; the user on the X51v, 2026-11-15).
    // Ink still stands on it: the black pen at 9:1.
    kit::keep(kit::mix(0xFFCA_C4B6, c, 0x50))
}

/// The note's tool strip, its tools in order, and the pen colours' row.
const STRIP: Rect = Rect::new(8, 548, W - 16, 48);
/// The palette tray (design-language.md version 3): the glass under the
/// sheet holding the colour wells, the stroke sizes and, at its foot, the
/// tool strip.
const TRAY: Rect = Rect::new(8, 450, W - 16, 146);
/// Colour well `i` (40 px, a thumb wide: 2026-11-14).
const fn well(i: u16) -> Rect {
    Rect::new(22 + i * 48, 482, 40, 40)
}
/// Size key `i` (fine, medium, bold).
const fn size_key(i: u16) -> Rect {
    Rect::new(322 + i * 48, 480, 44, 44)
}
const TOOLS: [&[u8]; 8] = [
    b"PEN", b"MARKER", b"ERASE", b"TEXT", b"LIST", b"UNDO", b"REDO", b"EDIT",
];
/// The EDIT tool's key (lines selected for Cut, Copy and Paste).
const SELECT_KEY: usize = 7;
/// Tool key `k`: each its word's width (the label font's, measured) and
/// some 10 px, 2 px apart, so eight fit the strip's 454.
const fn tool_key(k: usize) -> Rect {
    const W: [u16; 8] = [42, 76, 62, 50, 47, 57, 55, 50];
    let mut x = STRIP.x + 5;
    let mut i = 0;
    while i < k && i < 7 {
        x += W[i] + 2;
        i += 1;
    }
    Rect::new(x, STRIP.y + 6, W[if k < 8 { k } else { 7 }], 36)
}
/// Words on the paper (dark on the warm sheet).
const TEXT_ON_PAPER: Argb = kit::keep(0xFF20_2A38);
/// The SELECT tool's keys in the tray, in place of the colours.
const EDIT_KEYS: [&[u8]; 4] = [b"ALL", b"CUT", b"COPY", b"PASTE"];
/// Edit key `k` (select all, cut, copy, paste).
const fn edit_key(k: u16) -> Rect {
    Rect::new(20 + k * 112, 482, 104, 44)
}
/// What UNDO or REDO does next for a cut or a paste: lines put back from
/// the clipboard (of its generation `copies`), or `n` lines taken out again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Put {
        id: u32,
        at: usize,
        copies: u32,
    },
    Take {
        id: u32,
        at: usize,
        n: usize,
        copies: u32,
        copy: bool,
    },
}
/// What UNDO took out, for REDO: each entry its bytes (a packed stroke,
/// or a typed character), then its length (two bytes) and kind.
const REDO_ROOM: usize = 1200;
/// A hold this many ticks (about 30 ms each: half a second) on a sheet of
/// the home offers Delete.
const HOLD_TICKS: u8 = 16;
const PAPER: Rect = Rect::new(8, 40, W - 16, 404);

/// Notes' settings (R412's one page; each new one after the last, so a
/// page kept before reads the same).
const SETTINGS: [Setting; 4] = [
    Setting {
        section: b"NEW NOTES",
        word: b"Paper",
        options: &[b"Ruled", b"Plain", b"Grid"],
        tone: false,
    },
    Setting {
        section: b"NEW NOTES",
        word: b"Starts",
        options: &[b"Writing by pen", b"Typing"],
        tone: false,
    },
    Setting {
        section: b"NEW NOTES",
        word: b"Template",
        options: &[b"Blank", b"Meeting notes", b"Phone memo", b"To do", b"Memo"],
        tone: false,
    },
    Setting {
        section: b"THE LIST",
        word: b"Order",
        options: &[b"Last changed first", b"Oldest first", b"Name", b"As made"],
        tone: false,
    },
];
/// [`SETTINGS`]' bytes.
const P_PAPER: usize = 0;
const P_TYPING: usize = 1;
const P_TEMPLATE: usize = 2;
const P_ORDER: usize = 3;
/// The templates' titles and lines (Windows Mobile's four, ours with
/// checklists where a list belongs and the day and time filled in: `\x03`
/// stands for the day, `\x04` for the time); the caret starts at the end
/// of the line named.
/// A new note's template: its title, lines, and the line typing starts on.
struct Template {
    title: &'static [u8],
    lines: &'static [&'static [u8]],
    caret: usize,
}
const TEMPLATES: [Template; 4] = [
    Template {
        title: b"Meeting notes",
        lines: &[
            b"\x03",
            b"Attending: ",
            b"Agenda",
            b"[ ] ",
            b"Actions",
            b"[ ] ",
        ],
        caret: 1,
    },
    Template {
        title: b"Phone memo",
        lines: &[
            b"Call from: ",
            b"Number: ",
            b"\x03, \x04",
            b"Message: ",
            b"[ ] Call back",
        ],
        caret: 0,
    },
    Template {
        title: b"To do",
        lines: &[b"[ ] ", b"[ ] ", b"[ ] "],
        caret: 0,
    },
    Template {
        title: b"Memo",
        lines: &[b"To: ", b"From: ", b"\x03", b"About: ", b""],
        caret: 0,
    },
];
/// The ink panel's size (the store's coordinates).
const INK_W: u16 = kit::INK_SHEET.0;
const INK_H: u16 = kit::INK_SHEET.1;
/// Where the sheet's ink lies: under the title, down to the tray.
const INK_AT: (u16, u16) = (PAPER.x + 8, PAPER.y + 56);
/// Points a stroke being written keeps.
const LIVE: usize = 200;
/// The card's text files the import list holds: all the device lists
/// (`rp_today::cardfiles::LIST_MAX`).
const FILES_MAX: usize = 40;
/// The import list's rows a page.
const FILE_ROWS: usize = 8;
/// The import list's window over the paper (R414).
const FILES_VIEW: Rect = Rect::new(PAPER.x + 16, 160, PAPER.w - 32, 40 * FILE_ROWS as u16);

/// The Notes program.
pub struct Notes {
    rows: [Option<Row>; NOTES],
    /// Notes there was no room for, said on the home.
    n_more: usize,
    /// The home's kinetic scroll, its window, and each sheet's place in it
    /// (top from the list's top, height), by its place in the order (R414).
    home_scroll: rp_app::scroll::List,
    home_view: Rect,
    home_at: [(i32, u16); NOTES],
    /// The note's tool and pen colour; the stroke being written; where the
    /// ink panel lies on screen; the checklist rows on screen; typing.
    tool: Tool,
    pen: u8,
    /// The marker's colour (a well chosen while the marker is the tool):
    /// none, its own yellow.
    marker_hue: Option<u8>,
    /// The stroke size: 0 fine, 1 medium, 2 bold.
    size: u8,
    /// The colour wells' discs.
    wells: [Option<Pic>; 6],
    /// The marker's wells: each hue whole, as a highlighter's pale ink
    /// (R752: a strip across the pen's disc read as R732's band).
    marker_wells: [Option<Pic>; 6],
    /// The last stroke didn't fit the note's ink (said on the tray until
    /// one fits again: never dropped silently).
    ink_full: bool,
    live: [(i16, i16); LIVE],
    live_n: usize,
    ink_at: Option<(u16, u16)>,
    checks: [(Rect, usize); 12],
    n_checks: usize,
    typing: bool,
    /// A new note to start on the first frame (the Note button).
    start_new: bool,
    /// That new note is File Explorer's text file, read in.
    start_file: bool,
    /// The home's search (being typed), grid or list; a note's menu open,
    /// and Delete asked once.
    query: [u8; 32],
    query_n: usize,
    searching: bool,
    /// The home's filter tab; the first note of its page, the pages
    /// before it, the note after its last; the D-pad's note (shown once a
    /// key was used); where the stylus went down.
    filter: u8,
    first: u8,
    pages: [u8; 12],
    n_pages: usize,
    next: u8,
    sel: u8,
    /// The home's long press: the sheet under the stylus and the ticks it
    /// has been held; the note (its place) Delete is offered for, its key,
    /// and whether the stylus that asked is still down.
    hold: Option<(u8, u8)>,
    ask: Option<u8>,
    ask_key: Rect,
    /// Choosing several offered beside it, and those chosen (R692).
    several_key: Rect,
    several: Several,
    ask_held: bool,
    /// Typing was refused (the note's text is full): said in the tray.
    text_full: bool,
    /// What UNDO took out of the note `redo_of`, newest last
    /// ([`REDO_ROOM`]); writing anything new forgets it.
    redo: [u8; REDO_ROOM],
    redo_n: usize,
    redo_of: Option<u32>,
    /// The D-pad's target in an open note (R203): its tools, colours,
    /// sizes and tick boxes, or the menu's keys.
    focus: kit::Focus,
    /// The three-dot menu (R412: Notes' Menu softkey moved onto it), the
    /// Settings or About page shown over the view, the settings
    /// ([`SETTINGS`], read once), their rows, the D-pad's row on the page,
    /// and the D-pad on the key (the home screen's).
    more: Menu,
    page: Option<menu::Pick>,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    /// A new note's line the caret starts typing on (Settings' Starts in
    /// Typing), taken by [`Self::opened`].
    type_new: Option<usize>,
    /// The store's change count when the open note was opened: changed
    /// by the time it is left, its time is kept ([`tag::CHANGED`]).
    open_changes: Option<u32>,
    /// The day and the minute, the region's order and clock (for a date
    /// offered as "today" is typed, and the templates).
    now: rp_app::Now,
    us: bool,
    clock12: bool,
    /// "today", "date", "now" or "time" being typed: the day or the time
    /// offered first in the strip.
    when: [u8; 40],
    when_n: usize,
    /// The home shows this folder's notes only (empty: all).
    folder: Text<24>,
    /// The folders page up (the home's menu: Folders).
    folders: bool,
    /// Its taps, and the folder whose Delete asked once.
    folder_hits: [(Rect, FolderHit); 1 + 3 * FOLDERS],
    n_folder_hits: usize,
    folder_ask: Option<usize>,
    /// A name being typed, and what it names.
    naming: Option<Naming>,
    name: [u8; 64],
    name_n: usize,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    on_more: bool,
    keys: bool,
    down_y: Option<u16>,
    menu: bool,
    confirm_delete: bool,
    /// The home grid's cards on screen and the notes they open.
    cards: [(Rect, u8); 12],
    n_cards: usize,
    /// The store's change count the rows were copied at.
    seen: Option<u32>,
    view: View,
    /// The open note's ink and the cards' miniatures, painted once.
    /// The open note's ink: a coverage layer a colour in use (the colour,
    /// its picture), over the whole sheet.
    ink: [Option<(Argb, Pic)>; kit::INK_LAYERS as usize],
    /// The stylus went down on the sheet to write (not on a tick box).
    inking: bool,
    minis: [Option<(u32, Pic)>; 4],
    /// The miniatures this frame drew (a bit each).
    mini_used: u8,
    ring: Option<Pic>,
    full: Option<Pic>,
    painted: Option<(View, u32, u16, u16)>,
    /// The pen's filter, and the stroke being written's widths, its ink
    /// block and that block's top below the ink layers' (negative:
    /// scrolled above).
    filt: pen::Filter,
    live_w: [u8; LIVE],
    live_block: u8,
    live_dy: i32,
    /// The open note's layout: the rows scrolled past, the items on
    /// screen, every row it has, its lines, its last item (and that item's
    /// first row), the next ink block's number, and each block's rows.
    scroll: u16,
    vis: [Vis; 24],
    n_vis: usize,
    total_rows: u16,
    n_lines: usize,
    last: Option<(Item, u16)>,
    next_block: u8,
    rows_of: [u8; BLOCKS],
    /// The line typing goes into (none: a new line at the end), and the
    /// view follows it.
    cursor: Option<usize>,
    follow: bool,
    /// A stylus down off the ink: where (a drag scrolls, a tap places the
    /// caret or ticks).
    tap: Option<(u16, u16, bool)>,
    /// The block layout's design (the mock-ups' variants; 0 the default).
    pub design: u8,
    /// The menu's second rows: 1 the export formats, 2 the files to
    /// import.
    menu_row: u8,
    /// A card question waiting for the shell (rp_today:cardfiles:
    /// `CARDFILES`, `CARDFILE`, `CARDPUT`), and the step under way.
    asking: Option<rp_app::NetAsk>,
    job: Job,
    /// The files offered for import, and each one's number in the card's
    /// list (a file is asked for by number, never by path).
    files: [Text<64>; FILES_MAX],
    file_no: [u8; FILES_MAX],
    n_files: usize,
    /// The page of the import list shown ([`FILE_ROWS`] a page, MORE
    /// turns it).
    file_page: usize,
    /// The import list's kinetic scroll (R414: it paged with MORE).
    files_scroll: rp_app::scroll::List,
    /// What the tray says after a file step.
    said: &'static [u8],
    /// The note the home's Import made (R403): taken out again if it is
    /// left untouched (the import cancelled or failed, nothing written).
    import_note: Option<u32>,
    reader: import::Reader,
    png: export::PngWork,
    /// The word suggestions, the words learned from the notes (and the
    /// store change they were counted at).
    sugg: [[u8; words::WORD_MAX]; 3],
    sugg_n: [usize; 3],
    learned: words::Learned,
    learned_at: Option<u32>,
    /// Whether the next letter typed is a capital, and whether the
    /// suggestions wait to be worked out at the next frame (a preview).
    caps_next: bool,
    sugg_stale: bool,
    /// The lines selected (the SELECT tool): the first tapped, and the
    /// one the selection runs to.
    lines_on: Option<(usize, usize)>,
    /// The lines cut or copied ([`clip`]), and the program-wide
    /// clipboard's words as Notes put them there (changed since: another
    /// program copied, and PASTE takes its words).
    clip: clip::Clip,
    clip_put: Text<64>,
    /// A stylus held on a line: the line and the ticks so far (a hold
    /// selects it).
    line_hold: Option<(usize, u8)>,
    /// A cut's or a paste's UNDO, and that UNDO's REDO.
    sel_undo: Option<Step>,
    sel_redo: Option<Step>,
    /// Zoomed to 200%: rows twice as tall, words in the title's size,
    /// the writing twice as big; and how far the sheet is slid (sheet
    /// pixels, 0 to half its width).
    zoom: bool,
    pan: u16,
}

/// What a line of an open note is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Text,
    Check(bool),
    Ink(u8),
}

/// An item of the open note on screen: its line, its first row (counted
/// from the note's top), its rows.
#[derive(Clone, Copy, Debug)]
struct Vis {
    line: usize,
    row: u16,
    rows: u16,
    item: Item,
}

/// A file step under way.
#[derive(Clone, Copy, Debug)]
enum Job {
    None,
    /// Note `id` written as `fmt` (`block` for ink; the blocks still to go
    /// after it), `len` bytes.
    Write {
        id: u32,
        fmt: export::Format,
        block: u8,
        left: u128,
    },
    /// The folder listed for import.
    List,
    /// File `file` of the card's text files read into note `id`: its
    /// lines put in so far, and the bytes read.
    Read {
        id: u32,
        put: u32,
        file: u8,
        at: u32,
    },
}

/// The open note's first row's top (under its title) and a row's height.
const TOP: u16 = PAPER.y + 56;
const ROW: u16 = 28;
/// The scroll rail: a drag along the paper's right edge always scrolls.
const RAIL: u16 = 28;

/// Paints `strokes` (in the sheet's 448 x 352) into `px` (`w` x `h`, scaled to
/// fit) in `c`: each stroke a Catmull-Rom curve through its points, laid
/// as round anti-aliased stamps 2.5 px across at full size.
pub fn paint_ink(px: &mut [Argb], w: u16, h: u16, strokes: &[&[(i16, i16)]], c: Argb) {
    paint_styled(px, w, h, strokes, &[], Some(c));
}

/// [`paint_ink`] with each stroke's style (its pen colour, the marker's
/// width and see-through yellow); `only` paints every stroke in one colour
/// (the cards' miniatures).
pub fn paint_styled(
    px: &mut [Argb],
    w: u16,
    h: u16,
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    only: Option<Argb>,
) {
    px.iter_mut().for_each(|p| *p = 0);
    paint_over(px, w, h, strokes, styles, only);
}

/// The colour a stroke of `style` is drawn in, its alpha the stroke's
/// opacity: a pen's, the marker's own yellow, or the marker in a pen's
/// colour (both see-through).
/// A marker well's colour: the pen's hue as a highlighter's pale ink,
/// opaque, so the disc is one colour whole (R752).
fn marker_well(pen: Argb) -> Argb {
    kit::mix(0xFFFF_FFFF, pen | 0xFF00_0000, 150)
}

fn stroke_colour(style: u8) -> Argb {
    let pen = PEN[usize::from(style & 7).min(5)];
    if style & MARKER == 0 {
        pen
    } else if style & MARKER_HUE != 0 {
        kit::keep((pen & 0x00FF_FFFF) | 0x7000_0000)
    } else {
        kit::keep(0x70FF_E040)
    }
}

/// The brush: `strokes` (in the sheet's 448 x 352) laid as stamps into a
/// `w` x `h` picture scaled to fit, each stamp's pixels given to `put`
/// (the pixel's index, its coverage 0-255 with the colour's opacity in
/// it, the colour): one copy of the curve and the stamp for the
/// miniatures' 32-bit pictures and the sheet's coverage layers.
fn brush(
    w: u16,
    h: u16,
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    only: Option<Argb>,
    put: &mut dyn FnMut(usize, u32, Argb),
) {
    let sx = i32::from(w) * 256 / i32::from(INK_W);
    let sy = i32::from(h) * 256 / i32::from(INK_H);
    brush_at(w, h, sx.min(sy), strokes, styles, &[], (0, 0), only, put);
}

/// [`brush`] with each stroke's point widths (empty: one width) and the
/// strokes moved by `off` (sheet pixels: an ink block's place on the
/// sheet): the radius goes from one point's width to the next along the
/// curve, and a segment wholly off the picture is skipped.
#[allow(clippy::too_many_arguments)]
fn brush_at(
    w: u16,
    h: u16,
    s: i32,
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    widths: &[&[u8]],
    off: (i32, i32),
    only: Option<Argb>,
    put: &mut dyn FnMut(usize, u32, Argb),
) {
    // Stamp radius in 1/16 px (at least a pixel's worth).
    let base_rad = (20 * s / 256).max(10);
    let mut stamp = |cx16: i32, cy16: i32, rad: i32, c: Argb| {
        let (x0, x1) = ((cx16 - rad) >> 4, (cx16 + rad) >> 4);
        let (y0, y1) = ((cy16 - rad) >> 4, (cy16 + rad) >> 4);
        for y in y0.max(0)..=y1.min(i32::from(h) - 1) {
            for x in x0.max(0)..=x1.min(i32::from(w) - 1) {
                let dx = x * 16 + 8 - cx16;
                let dy = y * 16 + 8 - cy16;
                let d = dx * dx + dy * dy;
                let r2 = rad * rad;
                if d < r2 {
                    // Coverage falls off over the last pixel of the radius.
                    let edge = (r2 - d) * 255 / (r2 - (rad - 16).max(0).pow(2)).max(1);
                    let a = edge.clamp(0, 255) as u32 * (c >> 24) / 255;
                    put((y * i32::from(w) + x) as usize, a, c);
                }
            }
        }
    };
    for (si, st) in strokes.iter().enumerate() {
        if st.is_empty() {
            continue;
        }
        let style = styles.get(si).copied().unwrap_or(0);
        let marker = style & MARKER != 0;
        let c = only.unwrap_or(stroke_colour(style));
        let rad = match style & (SIZE_FINE | SIZE_BOLD) {
            SIZE_FINE => base_rad * 5 / 8,
            SIZE_BOLD => base_rad * 2,
            _ => base_rad,
        };
        let rad = if marker { rad * 3 } else { rad };
        let ws: &[u8] = widths.get(si).copied().unwrap_or(&[]);
        let wk = |k: isize| {
            let k = k.clamp(0, st.len() as isize - 1) as usize;
            ws.get(k).map_or(12, |&w| width_scale(w))
        };
        let p = |i: isize| {
            let k = i.clamp(0, st.len() as isize - 1) as usize;
            (
                (i32::from(st[k].0) + off.0) * s / 16,
                (i32::from(st[k].1) + off.1) * s / 16,
            )
        };
        let (wpx, hpx) = (i32::from(w) * 16, i32::from(h) * 16);
        // (A stroke of one point is a dot.)
        for i in 0..(st.len() as isize - 1).max(1) {
            let (p0, p1, p2, p3) = (p(i - 1), p(i), p(i + 1), p(i + 2));
            // A segment wholly off the picture (an ink block scrolled
            // past) costs nothing: the curve stays within its four points.
            let reach = rad * 2;
            let (lo_x, hi_x) = (
                p0.0.min(p1.0).min(p2.0).min(p3.0),
                p0.0.max(p1.0).max(p2.0).max(p3.0),
            );
            let (lo_y, hi_y) = (
                p0.1.min(p1.1).min(p2.1).min(p3.1),
                p0.1.max(p1.1).max(p2.1).max(p3.1),
            );
            if hi_x + reach < 0 || lo_x - reach > wpx || hi_y + reach < 0 || lo_y - reach > hpx {
                continue;
            }
            let (w1, w2) = (wk(i), wk(i + 1));
            // Steps by the segment's length, a stamp every half pixel.
            let len = ((p2.0 - p1.0).abs() + (p2.1 - p1.1).abs()) / 8 + 2;
            for t in 0..len {
                let t = t * 256 / len;
                let t2 = t * t / 256;
                let t3 = t2 * t / 256;
                let cr = |a: i32, b: i32, c: i32, d: i32| {
                    (2 * b * 256
                        + (c - a) * t
                        + (2 * a - 5 * b + 4 * c - d) * t2
                        + (3 * b - a - 3 * c + d) * t3)
                        / 512
                };
                // The width from this point's to the next's.
                let r = if marker {
                    rad
                } else {
                    (rad * (w1 * (256 - t) + w2 * t) / (256 * 12)).max(8)
                };
                stamp(cr(p0.0, p1.0, p2.0, p3.0), cr(p0.1, p1.1, p2.1, p3.1), r, c);
            }
        }
    }
}

/// [`paint_styled`] over what is there, into a 32-bit picture (a card's
/// miniature), the brush keeping the most coverage.
pub fn paint_over(
    px: &mut [Argb],
    w: u16,
    h: u16,
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    only: Option<Argb>,
) {
    brush(w, h, strokes, styles, only, &mut |i, a, c| {
        if let Some(p) = px.get_mut(i)
            && a > *p >> 24
        {
            *p = (c & 0x00FF_FFFF) | (a << 24);
        }
    });
}

/// The strokes of colour `want` among `strokes` painted over what is
/// there in a sheet's coverage layer (`Cmd::Cover`'s words: four bits a
/// pixel, the first pixel in the high half of the first byte), the brush
/// keeping the most coverage: the stroke being written a segment at a
/// time and the kept ink alike, so what is written is what is kept.
pub fn paint_cover(words: &mut [u32], strokes: &[&[(i16, i16)]], styles: &[u8], want: Argb) {
    paint_cover_at(words, strokes, styles, &[], 0, want);
}

/// [`paint_cover_at`] moved by `off` (sheet pixels) and drawn `s` / 256
/// times its size (512: zoomed to 200%, the brush twice as wide too).
pub fn paint_cover_zoom(
    words: &mut [u32],
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    widths: &[&[u8]],
    off: (i32, i32),
    s: i32,
    want: Argb,
) -> (u16, u16) {
    // R899: the first and last row changed (first past last: none)
    let (mut lo, mut hi) = (u16::MAX, 0u16);
    brush_at(
        INK_W,
        INK_H,
        s,
        strokes,
        styles,
        widths,
        off,
        None,
        &mut |i, a, c| {
            if c != want {
                return;
            }
            let n = ((a + 8) / 17).min(15);
            let shift = 8 * ((i / 2) % 4) as u32 + if i.is_multiple_of(2) { 4 } else { 0 };
            if let Some(word) = words.get_mut(i / 8)
                && n > (*word >> shift) & 15
            {
                *word = (*word & !(15 << shift)) | (n << shift);
                let row = (i / usize::from(INK_W)) as u16;
                lo = lo.min(row);
                hi = hi.max(row);
            }
        },
    );
    (lo, hi)
}

/// [`paint_cover`] with each stroke's widths, its ink block `dy` pixels
/// below the layer's top (above it where negative: scrolled).
pub fn paint_cover_at(
    words: &mut [u32],
    strokes: &[&[(i16, i16)]],
    styles: &[u8],
    widths: &[&[u8]],
    dy: i32,
    want: Argb,
) {
    paint_cover_zoom(words, strokes, styles, widths, (0, dy), 256, want);
}

/// Every packed stroke of note `id` in the order written (the note's own
/// fields, then its ink pages'), given to `f`.
pub(crate) fn each_stroke(store: &rp_pim::store::Store<'_>, id: u32, f: &mut dyn FnMut(&[u8])) {
    let Some(rec) = store.get(id) else { return };
    let (page, np) = pages(store, id);
    let recs = core::iter::once(rec).chain(page[..np].iter().filter_map(|&i| store.get(i)));
    for field in recs.flat_map(|r| [r.text(tag::INK), r.text(tag::INK_MORE)]) {
        let mut at = 0;
        while let Some(n) = stroke_len(&field[at..]) {
            f(&field[at..at + n]);
            at += n;
        }
    }
}

/// The ink blocks a note can have (block numbers 0-94: [`doc::ink_line`]).
pub const BLOCKS: usize = 95;
/// A new ink block's height in ruled rows (196 px, the first panel's).
pub const BLOCK_ROWS: u8 = 7;
/// A written ink block's least height in rows (a line of writing and room
/// under it).
pub const WRITTEN_ROWS: i32 = 3;

/// Each ink block's height in ruled rows (28 px): its lowest stroke and a
/// row and a half below it (where the pen goes on and the block grows),
/// [`WRITTEN_ROWS`] at least; [`BLOCK_ROWS`] while it is empty. A block
/// never cuts a stroke.
#[must_use]
pub(crate) fn block_rows(store: &rp_pim::store::Store<'_>, id: u32) -> [u8; BLOCKS] {
    let mut low = [-1i32; BLOCKS];
    let mut pts = [(0i16, 0i16); 255];
    each_stroke(store, id, &mut |p| {
        let (_, n) = unpack(p, &mut pts);
        if let Some(l) = low.get_mut(usize::from(block_of(p))) {
            for q in &pts[..n] {
                *l = (*l).max(i32::from(q.1).max(0));
            }
        }
    });
    let mut rows = [BLOCK_ROWS; BLOCKS];
    for (r, l) in rows.iter_mut().zip(low) {
        if l >= 0 {
            *r = ((l + 40 + 27) / 28).clamp(WRITTEN_ROWS, 255) as u8;
        }
    }
    rows
}

/// Paints the ink of note `id` from the store into a new picture of
/// `w` x `h` in `c`: its blocks one under another, as the note lays them.
fn ink_pic(cx: &Ctx, id: u32, w: u16, h: u16, c: Argb) -> Option<Pic> {
    let pics = cx.pics?;
    let guard = cx.pim?.try_borrow().ok()?;
    let store = guard.as_ref()?;
    let rows = block_rows(store, id);
    // Each block's top: the blocks before it, in number order.
    let mut top = [0i32; BLOCKS];
    let used = export::inked_blocks(store, id);
    let mut y = 0;
    for (b, t) in top.iter_mut().enumerate() {
        *t = y;
        if used & (1 << b) != 0 {
            y += i32::from(rows[b]) * 28;
        }
    }
    let p = pics.alloc(w, h)?;
    pics.write(p, |px| {
        px.iter_mut().for_each(|q| *q = 0);
        let mut pts = [(0i16, 0i16); 255];
        let mut ws = [8u8; 255];
        each_stroke(store, id, &mut |packed| {
            let u = unpack_all(packed, &mut pts, &mut ws);
            let off = (0, top[usize::from(u.block).min(BLOCKS - 1)]);
            let widths: &[u8] = if u.widths { &ws[..u.n] } else { &[] };
            let s =
                (i32::from(w) * 256 / i32::from(INK_W)).min(i32::from(h) * 256 / i32::from(INK_H));
            brush_at(
                w,
                h,
                s,
                &[&pts[..u.n]],
                &[u.style],
                &[widths],
                off,
                Some(c),
                &mut |i, a, c| {
                    if let Some(q) = px.get_mut(i)
                        && a > *q >> 24
                    {
                        *q = (c & 0x00FF_FFFF) | (a << 24);
                    }
                },
            );
        });
    });
    Some(p)
}

impl Notes {
    /// No notes until the store gives them (`_samples` is the previews'
    /// old way in: the store now holds them).
    #[must_use]
    pub fn new(_samples: &'static [Note]) -> Self {
        notes_start!(value)
    }

    /// [`Notes::new`] made straight into `slot` (the program's, in `.bss`),
    /// a field at a time: Notes is about 11 KB (its PNG band 4 KB), and made
    /// on the stack and moved it took an 11,000 B frame in the program's
    /// entry (`cargo xtask stacks`, P6: every frame under 4 KB).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        notes_start!(slot,)
    }
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Notes::new`] and
/// [`Notes::new_in`], as the shell's `shell_start!`.
macro_rules! notes_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Notes {
            tool: Tool::Pen,
            pen: 0,
            marker_hue: None,
            size: 1,
            wells: [None; 6],
            marker_wells: [None; 6],
            ink_full: false,
            live: [(0, 0); LIVE],
            live_n: 0,
            ink_at: None,
            checks: [(Rect::new(0, 0, 0, 0), 0); 12],
            n_checks: 0,
            typing: false,
            start_new: false,
            start_file: false,
            query: [0; 32],
            query_n: 0,
            searching: false,
            filter: 0,
            first: 0,
            pages: [0; 12],
            n_pages: 0,
            next: 0,
            sel: 0,
            hold: None,
            ask: None,
            ask_key: Rect::new(0, 0, 0, 0),
            several_key: Rect::new(0, 0, 0, 0),
            several: Several::new(),
            ask_held: false,
            text_full: false,
            redo: [0; REDO_ROOM],
            redo_n: 0,
            redo_of: None,
            focus: kit::Focus::default(),
            more: Menu::new(),
            page: None,
            prefs: [0; SETTINGS.len()],
            prefs_read: false,
            type_new: None,
            open_changes: None,
            now: rp_app::Now { day: 0, minute: 0 },
            us: true,
            clock12: true,
            when: [0; 40],
            when_n: 0,
            folder: Text::EMPTY,
            folders: false,
            folder_hits: [(Rect::new(0, 0, 0, 0), FolderHit::All); 1 + 3 * FOLDERS],
            n_folder_hits: 0,
            folder_ask: None,
            naming: None,
            name: [0; 64],
            name_n: 0,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
            on_more: false,
            keys: false,
            down_y: None,
            menu: false,
            confirm_delete: false,
            cards: [(Rect::new(0, 0, 0, 0), 0); 12],
            n_cards: 0,
            rows: @each None,
            n_more: 0,
            home_scroll: {
                // (sheets of all heights: one cut by the page's foot fades
                // there, finding 23, never left out)
                let mut l = rp_app::scroll::List::new();
                l.fades = true;
                l
            },
            home_view: Rect::new(0, 0, 0, 0),
            home_at: @each (0, 0),
            seen: None,
            view: View::Home,
            ink: [None; kit::INK_LAYERS as usize],
            inking: false,
            minis: [None; 4],
            mini_used: 0,
            ring: None,
            full: None,
            painted: None,
            filt: pen::Filter::default(),
            live_w: [8; LIVE],
            live_block: 0,
            live_dy: 0,
            scroll: 0,
            vis: [Vis {
                line: 0,
                row: 0,
                rows: 0,
                item: Item::Text,
            }; 24],
            n_vis: 0,
            total_rows: 0,
            n_lines: 0,
            last: None,
            next_block: 1,
            rows_of: [BLOCK_ROWS; BLOCKS],
            cursor: None,
            follow: false,
            tap: None,
            design: 0,
            menu_row: 0,
            asking: None,
            job: Job::None,
            files: [Text::EMPTY; FILES_MAX],
            file_no: [0; FILES_MAX],
            n_files: 0,
            file_page: 0,
            files_scroll: rp_app::scroll::List::new(),
            said: b"",
            import_note: None,
            reader: import::Reader::new(),
            png: export::PngWork::new(),
            sugg: [[0; words::WORD_MAX]; 3],
            sugg_n: [0; 3],
            learned: words::Learned::new(),
            learned_at: None,
            caps_next: true,
            sugg_stale: false,
            lines_on: None,
            clip: clip::Clip::new(),
            clip_put: Text::EMPTY,
            line_hold: None,
            sel_undo: None,
            sel_redo: None,
            zoom: false,
            pan: 0,
        })
    };
}
use notes_start;

impl Notes {
    /// Shows `view`.
    pub fn show(&mut self, view: View) {
        self.view = view;
    }

    /// The previews' states (`cargo xtask ui-preview`): the tool (0 the
    /// pen, 1 the marker, 2 the eraser part way along a path over the first
    /// ink block), the menu's row (none: closed), and typing at the end of
    /// line `typing`.
    pub fn preview(&mut self, tool: u8, menu_row: Option<u8>, typing: Option<usize>) {
        self.tool = match tool {
            1 => Tool::Marker,
            2 => Tool::Erase,
            _ => Tool::Pen,
        };
        if tool == 1 {
            self.marker_hue = Some(4);
        }
        if tool == 2 {
            for (k, p) in self.live.iter_mut().enumerate().take(14) {
                *p = (150 + k as i16 * 7, 46 + ((k as i16 * 5) % 11));
            }
            self.live_n = 14;
            self.live_dy = 0;
        }
        self.menu = menu_row.is_some();
        self.menu_row = menu_row.unwrap_or(0);
        if let Some(k) = typing {
            self.typing = true;
            self.cursor = Some(k);
            self.tool = Tool::Text;
            self.sugg_stale = true;
        }
    }

    /// The notes copied again from the store when its records changed.
    fn refresh(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        if self.seen == Some(store.changes()) {
            return;
        }
        self.seen = Some(store.changes());
        self.rows.fill(None);
        self.n_more = store.all(Kind::Note).skip(NOTES).count();
        for (slot, r) in self.rows.iter_mut().zip(store.all(Kind::Note)) {
            *slot = Some(Row::of(&r));
        }
        self.painted = None;
        // The pictures painted from the old copy go; the new ones are
        // painted from this one.
        if let Some(pics) = cx.pics {
            for m in &mut self.minis {
                if let Some((_, pic)) = m.take() {
                    pics.free(pic);
                }
            }
            for l in &mut self.ink {
                if let Some((_, pic)) = l.take() {
                    pics.free(pic);
                }
            }
        }
    }

    /// The layer for ink of `colour`: the one there is, or a new empty one
    /// (a layer for every colour ink can be: never short).
    fn layer_for(&mut self, pics: &rp_app::Pics, colour: Argb) -> Option<usize> {
        if let Some(k) = self
            .ink
            .iter()
            .position(|l| l.is_some_and(|l| l.0 == colour))
        {
            return Some(k);
        }
        let k = self.ink.iter().position(Option::is_none)?;
        let p = pics.alloc(kit::INK_LAYER.0, kit::INK_LAYER.1)?;
        pics.write(p, |w| w.iter_mut().for_each(|q| *q = 0));
        self.ink[k] = Some((colour, p));
        Some(k)
    }

    /// Note `id`'s ink painted from the store into its layers: the strokes
    /// of each ink block on screen, at the block's place (the note's own
    /// fields, then its pages').
    fn ink_layers(&mut self, cx: &Ctx, id: u32) {
        let Some(pics) = cx.pics else { return };
        for l in &mut self.ink {
            if let Some((_, p)) = l.take() {
                pics.free(p);
            }
        }
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        // Each block's top below the layers' (none: not on screen).
        let mut dy = [None::<i32>; BLOCKS];
        for v in &self.vis[..self.n_vis] {
            if let Item::Ink(b) = v.item {
                dy[usize::from(b)] =
                    Some(i32::from(self.row()) * (i32::from(v.row) - i32::from(self.scroll)));
            }
        }
        let mut pts = [(0i16, 0i16); 255];
        let mut ws = [8u8; 255];
        each_stroke(store, id, &mut |packed| {
            let u = unpack_all(packed, &mut pts, &mut ws);
            let Some(d) = dy.get(usize::from(u.block)).copied().flatten() else {
                return;
            };
            let colour = stroke_colour(u.style);
            let widths: &[u8] = if u.widths { &ws[..u.n] } else { &[] };
            if let Some(l) = self.layer_for(pics, colour)
                && let Some((_, p)) = self.ink[l]
            {
                let (off, s) = self.sheet_off(d);
                pics.write(p, |w| {
                    let _ =
                        paint_cover_zoom(w, &[&pts[..u.n]], &[u.style], &[widths], off, s, colour);
                });
            }
        });
    }

    /// The search typed: each note found when its title or text holds it
    /// (every chunk of its text).
    fn find(&mut self, cx: &Ctx) {
        let q = &self.query[..self.query_n];
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        for row in self.rows.iter_mut().flatten() {
            row.found = q.is_empty()
                || row.folder.get().eq_ignore_ascii_case(q)
                || store
                    .get(row.id)
                    .is_some_and(|r| rp_app::words::find(r.text(tag::TITLE), q).is_some())
                || doc::holds(store, row.id, q);
        }
    }

    fn paint(&mut self, cx: &Ctx) {
        let rows = self.view_rows();
        let key = (
            self.view,
            self.seen.unwrap_or(0),
            self.scroll,
            // (the rows fit 6 bits, the slide 8)
            rows | self.pan << 6 | u16::from(self.zoom) << 15,
        );
        if self.painted == Some(key) {
            return;
        }
        let Some(pics) = cx.pics else { return };
        if self.ring.is_none() {
            self.ring = kit::disc(pics, 24, 0, Some(tint::NOTES));
            self.full = kit::disc(pics, 24, tint::NOTES, None);
            for ((w, m), c) in self.wells.iter_mut().zip(&mut self.marker_wells).zip(PEN) {
                *w = kit::gloss_disc(pics, 40, c | 0xFF00_0000);
                *m = kit::gloss_disc(pics, 40, marker_well(c));
            }
        }
        match self.view {
            // The home's miniatures are painted as its pages show them
            // (`mini`).
            View::Home => {}
            View::Note(i) => {
                if let Some(row) = self.rows.get(usize::from(i)).copied().flatten() {
                    self.ink_layers(cx, row.id);
                }
            }
        }
        self.painted = Some(key);
    }

    /// The rows the open note shows (fewer while the keyboard is up).
    fn view_rows(&self) -> u16 {
        let bottom = if self.typing { 392 } else { TRAY.y };
        let bottom = if self.zoom { bottom - PAN_H } else { bottom };
        (bottom - TOP) / self.row()
    }

    /// A row's height: 28 px, or 56 zoomed.
    const fn row(&self) -> u16 {
        if self.zoom { ROW * 2 } else { ROW }
    }

    /// The words' font: the body's, or the title's zoomed.
    fn font(&self, cx: &Ctx) -> &'static rp_app::Font {
        if self.zoom {
            cx.fonts.title
        } else {
            cx.fonts.ui
        }
    }

    /// An ink block `dy` screen pixels below the sheet's top: the brush's
    /// offset (sheet pixels: the slide, and the block's place) and scale.
    fn sheet_off(&self, dy: i32) -> ((i32, i32), i32) {
        if self.zoom {
            ((-i32::from(self.pan), dy / 2), 512)
        } else {
            ((0, dy), 256)
        }
    }

    /// The pan band (zoomed): under the rows.
    fn pan_band(&self) -> Rect {
        let y = TOP + self.view_rows() * self.row();
        Rect::new(PAPER.x + 12, y, PAPER.w - 24, PAN_H)
    }

    /// Half `k` of the pan band (0 slides left, 1 right).
    fn pan_key(&self, k: u16) -> Rect {
        let b = self.pan_band();
        let w = b.w / 2;
        Rect::new(b.x + k * w, b.y, w, b.h)
    }

    /// A point of the stroke being written on screen.
    fn on_screen(&self, p: (i16, i16)) -> (i32, i32) {
        let z = 1 + i32::from(self.zoom);
        (
            i32::from(INK_AT.0) + (i32::from(p.0) - i32::from(self.pan)) * z,
            i32::from(INK_AT.1) + self.live_dy + i32::from(p.1) * z,
        )
    }

    /// The open note laid out: its lines walked, each item's rows (a
    /// paragraph wrapped to the paper, a checklist item one, an ink block
    /// its rows), those on screen kept; the view moved to the caret's line
    /// when it follows it.
    fn layout(&mut self, cx: &Ctx, id: u32) {
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        self.rows_of = block_rows(store, id);
        for _pass in 0..2 {
            let view = self.view_rows();
            let (top, rows_of, font) = (self.scroll, self.rows_of, self.font(cx));
            let (mut vis, mut nv) = (self.vis, 0usize);
            let (mut row, mut last, mut next_block) = (0u16, None, 1u8);
            let mut cursor_at = None;
            let cursor = self.cursor;
            let n_lines = doc::for_lines(store, id, &mut |k, l| {
                let (item, rows) = match doc::ink_block(l) {
                    Some(b) => {
                        next_block = next_block.max(b + 1);
                        (
                            Item::Ink(b),
                            u16::from(rows_of[usize::from(b).min(BLOCKS - 1)]),
                        )
                    }
                    None if l.starts_with(b"[ ] ") => (Item::Check(false), 1),
                    None if l.starts_with(b"[x] ") => (Item::Check(true), 1),
                    None => (Item::Text, kit::wrap(font, l, PAPER.w - 48, &mut |_| {})),
                };
                if cursor == Some(k) {
                    cursor_at = Some((row, rows));
                }
                if row + rows > top && row < top + view && nv < vis.len() {
                    vis[nv] = Vis {
                        line: k,
                        row,
                        rows,
                        item,
                    };
                    nv += 1;
                }
                last = Some((item, row));
                row = row.saturating_add(rows);
                true
            });
            (self.vis, self.n_vis, self.total_rows, self.n_lines) = (vis, nv, row, n_lines);
            self.last = last;
            self.next_block = next_block.min(94);
            // The caret's line in view (its last row at the foot).
            let want = match (self.follow, cursor_at) {
                (true, Some((r, n))) if r + n > top + view => Some(r + n - view.min(r + n)),
                (true, Some((r, _))) if r < top => Some(r),
                (true, None) if self.cursor.is_none() && row + 1 > top + view => {
                    Some(row + 1 - view)
                }
                _ => None,
            };
            self.follow = false;
            match want {
                Some(s) if s != self.scroll => self.scroll = s,
                _ => break,
            }
        }
    }

    /// The item at screen row `y` (none: blank paper below the last).
    fn item_at(&self, y: u16) -> Option<Vis> {
        let r = self.scroll + (y.saturating_sub(TOP)) / self.row();
        self.vis[..self.n_vis]
            .iter()
            .copied()
            .find(|v| r >= v.row && r < v.row + v.rows)
    }

    /// Item `v`'s rows on screen, cut to the paper's view (`None` where
    /// none of it shows).
    fn line_rect(&self, v: &Vis) -> Option<Rect> {
        let top = self.screen_y(v.row).max(i32::from(TOP));
        let bottom = (self.screen_y(v.row + v.rows))
            .min(i32::from(TOP) + i32::from(self.view_rows() * self.row()));
        (bottom > top).then(|| {
            Rect::new(
                PAPER.x + 6,
                top as u16,
                PAPER.w - 12 - RAIL,
                (bottom - top) as u16,
            )
        })
    }

    /// The pan band (zoomed): a track, the part of the sheet in view lit
    /// on it, an arrow at each end where the sheet can slide that way.
    fn draw_pan(&self, f: &mut Frame, cx: &Ctx) {
        let b = self.pan_band();
        let track = Rect::new(b.x + 28, b.y + b.h / 2 - 3, b.w - 56, 6);
        kit::round_rect(f, cx, track, kit::keep(0x4070_7890));
        let w = track.w / 2;
        let x =
            track.x + (u32::from(track.w - w) * u32::from(self.pan) / u32::from(INK_W / 2)) as u16;
        kit::round_rect(
            f,
            cx,
            Rect::new(x, track.y - 2, w, track.h + 4),
            kit::keep(0xC070_7890),
        );
        let (lc, rc) = (
            if self.pan > 0 {
                TEXT_ON_PAPER
            } else {
                kit::keep(0x4020_2A38)
            },
            if self.pan < INK_W / 2 {
                TEXT_ON_PAPER
            } else {
                kit::keep(0x4020_2A38)
            },
        );
        kit::text(f, b.x + 6, b.y + 21, cx.fonts.label, lc, b"<");
        kit::text(f, b.right() - 16, b.y + 21, cx.fonts.label, rc, b">");
    }

    /// The line at screen row `y` selected (the SELECT tool): the first,
    /// or the selection run to it; the one line selected tapped again,
    /// let go.
    fn select_at(&mut self, y: u16) {
        self.said = b"";
        let Some(v) = self.item_at(y) else {
            return;
        };
        self.lines_on = match self.lines_on {
            Some((a, b)) if a == b && a == v.line => None,
            Some((a, _)) => Some((a, v.line)),
            None => Some((v.line, v.line)),
        };
    }

    /// An edit key: 0 select all, 1 cut, 2 copy, 3 paste.
    fn edit_key(&mut self, cx: &Ctx, id: u32, k: u16) {
        self.said = b"";
        match k {
            0 => {
                self.lines_on = self.n_lines.checked_sub(1).map(|last| (0, last));
            }
            1 | 2 => {
                let Some((a, b)) = self.lines_on else { return };
                let (a, b) = (a.min(b), a.max(b));
                if !self.copy_lines(cx, id, a, b) {
                    self.said = b"TOO MUCH AT ONCE: SELECT FEWER LINES";
                    return;
                }
                if k == 2 {
                    self.said = b"COPIED";
                    did::did(did::w(8));
                    return;
                }
                let n = b - a + 1;
                self.take_lines(cx, id, a, n);
                self.lines_on = None;
                self.sel_undo = Some(Step::Put {
                    id,
                    at: a,
                    copies: self.clip.copies,
                });
                self.sel_redo = None;
                self.said = b"CUT: PASTE PUTS IT BACK ANYWHERE";
            }
            _ => {
                let at = match self.lines_on {
                    Some((a, b)) => a.max(b) + 1,
                    None => self.cursor.map_or(self.n_lines, |c| c + 1),
                }
                .min(self.n_lines);
                let n = self.paste_at(cx, id, at);
                if n > 0 {
                    self.lines_on = Some((at, at + n - 1));
                    self.sel_undo = Some(Step::Take {
                        id,
                        at,
                        n,
                        copies: self.clip.copies,
                        copy: false,
                    });
                    self.sel_redo = None;
                }
            }
        }
    }

    /// Lines `a..=b` of note `id` kept on the clipboard (an ink line with
    /// its strokes), their words on the program-wide one; `false` (the
    /// clipboard emptied) where they don't fit.
    fn copy_lines(&mut self, cx: &Ctx, id: u32, a: usize, b: usize) -> bool {
        use rp_pim::store::TEXT_MAX;
        let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return false;
        };
        let Some(store) = g.as_ref() else {
            return false;
        };
        self.clip.clear();
        let mut shared = [0u8; 64];
        let mut sn = 0;
        let mut line = [0u8; TEXT_MAX];
        for k in a..=b {
            let Some(n) = doc::line(store, id, k, &mut line) else {
                break;
            };
            let l = &line[..n];
            let ok = match doc::ink_block(l) {
                Some(bk) => {
                    let mut fits = self.clip.begin(true);
                    each_stroke(store, id, &mut |s| {
                        let mut out = [0u8; STROKE_MAX + 1];
                        if fits && block_of(s) == bk {
                            fits =
                                reblock(s, 0, &mut out).is_some_and(|m| self.clip.more(&out[..m]));
                        }
                    });
                    self.clip.end();
                    fits
                }
                None => self.clip.push_text(l),
            };
            if !ok {
                self.clip.clear();
                return false;
            }
            let w = clip::words(l);
            if !w.is_empty() && sn < shared.len() {
                if sn > 0 {
                    shared[sn] = b' ';
                    sn += 1;
                }
                let m = w.len().min(shared.len() - sn);
                shared[sn..sn + m].copy_from_slice(&w[..m]);
                sn += m;
            }
        }
        drop(g);
        self.clip_put = Text::of(&shared[..sn]);
        *cx.clip.borrow_mut() = self.clip_put;
        true
    }

    /// `n` lines of note `id` from line `at` taken out, an ink line's
    /// strokes with it.
    fn take_lines(&mut self, cx: &Ctx, id: u32, at: usize, n: usize) {
        for k in (at..at + n).rev() {
            if let Some(Item::Ink(bk)) = self.line_item(cx, id, k) {
                let (page, np) = pages_of(cx, id);
                ink_op(cx, id, InkOp::DropBlock(bk), false);
                for &p in &page[..np] {
                    ink_op(cx, p, InkOp::DropBlock(bk), true);
                }
            }
            if text_op(cx, id, &doc::Edit::Remove(k)).is_ok() {
                self.n_lines = self.n_lines.saturating_sub(1);
            }
        }
        self.cursor = at.checked_sub(1);
        self.painted = None;
    }

    /// The clipboard's lines put in note `id` before line `at` (another
    /// program's words, as one line, where it copied since Notes did; a
    /// pasted ink block under a number of its own): how many went in.
    fn paste_at(&mut self, cx: &Ctx, id: u32, at: usize) -> usize {
        let shared = *cx.clip.borrow();
        if shared.get() != self.clip_put.get() && !shared.get().is_empty() {
            return match text_op(cx, id, &doc::Edit::Insert(at, shared.get())) {
                Ok(_) => {
                    self.n_lines += 1;
                    1
                }
                Err(_) => {
                    self.said = b"NOT PASTED: THE NOTE IS FULL";
                    0
                }
            };
        }
        // the ink blocks in use, so a pasted one takes a free number
        let mut used = 0u128;
        if let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(store) = g.as_ref()
        {
            doc::for_lines(store, id, &mut |_, l| {
                if let Some(b) = doc::ink_block(l) {
                    used |= 1 << b;
                }
                true
            });
        }
        let mut n = 0;
        let mut full = false;
        // (the clipboard is the app's own memory, never the store's: it is
        // read while the store changes)
        for e in self.clip.entries() {
            let ok = match e {
                clip::Entry::Text(l) => text_op(cx, id, &doc::Edit::Insert(at + n, l)).is_ok(),
                clip::Entry::Ink(strokes) => {
                    let Some(b) = (0..BLOCKS as u8).find(|&b| used & (1 << b) == 0) else {
                        self.said = b"NO ROOM FOR MORE WRITING IN THIS NOTE";
                        break;
                    };
                    used |= 1 << b;
                    let (line, ln) = doc::ink_line(b);
                    let mut ok = text_op(cx, id, &doc::Edit::Insert(at + n, &line[..ln])).is_ok();
                    let mut s = strokes;
                    while ok && let Some(len) = stroke_len(s) {
                        let mut out = [0u8; STROKE_MAX + 1];
                        ok = reblock(&s[..len], b, &mut out)
                            .is_some_and(|m| add_stroke(cx, id, &out[..m]));
                        s = &s[len..];
                    }
                    ok
                }
            };
            if !ok {
                full = true;
                break;
            }
            n += 1;
        }
        self.n_lines += n;
        self.cursor = (at + n).checked_sub(1);
        self.painted = None;
        if full {
            self.said = b"PASTED WHAT FIT: THE NOTE IS FULL";
        } else if n > 0 {
            self.said = b"PASTED";
            did::stored(did::w(8));
        }
        n
    }

    /// A cut's or a paste's UNDO or REDO done: its reverse, for the other.
    fn sel_step(&mut self, cx: &Ctx, id: u32, s: Step) -> Option<Step> {
        match s {
            Step::Put { id: of, at, copies } if of == id && copies == self.clip.copies => {
                let n = self.paste_at(cx, id, at);
                (n > 0).then_some(Step::Take {
                    id,
                    at,
                    n,
                    copies,
                    copy: true,
                })
            }
            Step::Take {
                id: of,
                at,
                n,
                copies,
                copy,
            } if of == id => {
                // a cut again keeps the clipboard as the cut made it
                if copy && copies != self.clip.copies {
                    return None;
                }
                self.take_lines(cx, id, at, n);
                self.lines_on = None;
                Some(Step::Put { id, at, copies })
            }
            _ => None,
        }
    }

    /// A note's item's top on screen (above the paper's top where it is
    /// scrolled part away).
    fn screen_y(&self, row: u16) -> i32 {
        i32::from(TOP) + i32::from(self.row()) * (i32::from(row) - i32::from(self.scroll))
    }

    /// Whether the home shows `r`: the search typed and the filter tab.
    fn shows(&self, r: &Row) -> bool {
        r.found
            && (self.folder.is_empty() || r.folder.get() == self.folder.get())
            && match self.filter {
                1 => r.pinned,
                2 => r.checks,
                3 => r.inked,
                _ => true,
            }
    }

    /// The notes the home shows, in its order (pinned first), as their
    /// places in the store's order (what `View::Note` names). Indices: a
    /// copy of all the rows was 17 KB on the stack.
    fn order(&self) -> ([u8; NOTES], usize) {
        let mut order = [0u8; NOTES];
        let mut no = 0;
        for want in [true, false] {
            let from = no;
            for (k, r) in self.rows.iter().enumerate() {
                if r.as_ref()
                    .is_some_and(|r| r.pinned == want && self.shows(r))
                {
                    order[no] = k as u8;
                    no += 1;
                }
            }
            // Settings' Order within the pinned and the rest (Windows
            // Mobile's Sort By; each finds its place by halves, equal ones
            // in the store's order).
            let key = |k: u8| -> (u32, [u8; 16]) {
                let Some(r) = self.rows[usize::from(k)].as_ref() else {
                    return (0, [0; 16]);
                };
                let mut name = [0u8; 16];
                for (o, c) in name.iter_mut().zip(r.title.get()) {
                    *o = c.to_ascii_lowercase();
                }
                match self.prefs[P_ORDER] {
                    0 => (u32::MAX - r.changed, [0; 16]),
                    1 => (r.changed, [0; 16]),
                    2 => (u32::from(r.title.is_empty()), name),
                    _ => (0, [0; 16]),
                }
            };
            for i in from + 1..no {
                let (who, kk) = (order[i], key(order[i]));
                let (mut a, mut b) = (from, i);
                while a < b {
                    let mid = (a + b) / 2;
                    if key(order[mid]) > kk {
                        b = mid;
                    } else {
                        a = mid + 1;
                    }
                }
                order.copy_within(a..i, a + 1);
                order[a] = who;
            }
        }
        (order, no)
    }

    /// The day, or the time, as words (or outside the US); "3:05 PM" (or
    /// "15:05").
    fn when_words(&self, time: bool, out: &mut [u8; 40]) -> usize {
        fn put(out: &mut [u8; 40], n: &mut usize, s: &[u8]) {
            for &c in s {
                if *n < out.len() {
                    out[*n] = c;
                    *n += 1;
                }
            }
        }
        fn num(v: u32, pad: bool) -> ([u8; 4], usize) {
            if v >= 1000 {
                let b = [
                    b'0' + (v / 1000 % 10) as u8,
                    b'0' + (v / 100 % 10) as u8,
                    b'0' + (v / 10 % 10) as u8,
                    b'0' + (v % 10) as u8,
                ];
                return (b, 4);
            }
            if v >= 10 || pad {
                return ([b'0' + (v / 10 % 10) as u8, b'0' + (v % 10) as u8, 0, 0], 2);
            }
            ([b'0' + v as u8, 0, 0, 0], 1)
        }
        let mut n = 0;
        if time {
            let (h, m) = (
                u32::from(self.now.minute / 60),
                u32::from(self.now.minute % 60),
            );
            let shown = if self.clock12 { (h + 11) % 12 + 1 } else { h };
            let (b, k) = num(shown, !self.clock12);
            put(out, &mut n, &b[..k]);
            put(out, &mut n, b":");
            let (b, k) = num(m, true);
            put(out, &mut n, &b[..k]);
            if self.clock12 {
                put(out, &mut n, if h < 12 { b" AM" } else { b" PM" });
            }
            return n;
        }
        const DAYS: [&[u8]; 7] = [
            b"Monday",
            b"Tuesday",
            b"Wednesday",
            b"Thursday",
            b"Friday",
            b"Saturday",
            b"Sunday",
        ];
        let day = self.now.day;
        let d = rp_pim::date::date_of(day);
        put(out, &mut n, DAYS[usize::from(rp_pim::date::weekday(day))]);
        let month = rp_pim::date::MONTHS_LONG[usize::from(d.month - 1)].as_bytes();
        let (dd, dk) = num(u32::from(d.day), false);
        let (yy, yk) = num(d.year.unsigned_abs(), false);
        if self.us {
            put(out, &mut n, b", ");
            put(out, &mut n, month);
            put(out, &mut n, b" ");
            put(out, &mut n, &dd[..dk]);
            put(out, &mut n, b", ");
        } else {
            put(out, &mut n, b" ");
            put(out, &mut n, &dd[..dk]);
            put(out, &mut n, b" ");
            put(out, &mut n, month);
            put(out, &mut n, b" ");
        }
        put(out, &mut n, &yy[..yk]);
        n
    }

    /// The home from its first page (the search or the filter changed).
    fn first_page(&mut self) {
        self.first = 0;
        self.n_pages = 0;
        self.sel = 0;
        self.home_scroll.top();
    }

    /// The miniature of note `id`'s ink: painted the first time a page
    /// shows it, kept by the note's id (by position, a note the search
    /// left out gave its neighbour the wrong drawing), its slot given back
    /// when a later page needs one.
    fn mini(&mut self, cx: &Ctx, id: u32) -> Option<Pic> {
        if let Some(k) = self
            .minis
            .iter()
            .position(|m| m.is_some_and(|(i, _)| i == id))
        {
            self.mini_used |= 1 << k;
            return self.minis[k].map(|(_, p)| p);
        }
        let k = (0..self.minis.len()).find(|&k| self.mini_used & (1 << k) == 0)?;
        if let (Some((_, old)), Some(pics)) = (self.minis[k].take(), cx.pics) {
            pics.free(old);
        }
        let p = ink_pic(cx, id, kit::INK_MINI.0, kit::INK_MINI.1, 0xFF20_2A38)?;
        self.minis[k] = Some((id, p));
        self.mini_used |= 1 << k;
        Some(p)
    }

    /// A note's lines on its paper from `y` down, at most `most`, `max`
    /// wide: text, tick boxes drawn as boxes. Returns the next line's y.
    fn paper_lines(
        f: &mut Frame,
        cx: &Ctx,
        note: &Row,
        (x, mut y): (u16, u16),
        max: u16,
        most: usize,
        q: &[u8],
    ) -> u16 {
        let guard = cx.pim.and_then(|c| c.try_borrow().ok());
        let rec = guard
            .as_ref()
            .and_then(|g| g.as_ref())
            .and_then(|s| s.get(note.id));
        for l in rec
            .iter()
            .flat_map(Row::lines)
            .filter(|l| !matches!(l, Line::Ink))
            .take(most)
        {
            match l {
                Line::Text(t) => marked(f, (x, y), cx.fonts.ui, INK_DIM, t.get(), max, q),
                Line::Check(t, done) => {
                    f.push(rp_app::Cmd::Outline {
                        r: Rect::new(x, y - 13, 13, 13),
                        color: INK_DIM,
                    });
                    if done {
                        f.push(rp_app::Cmd::Fill {
                            r: Rect::new(x + 3, y - 10, 7, 7),
                            color: INK_DIM,
                        });
                    }
                    let col = if done { INK_DONE } else { INK_DIM };
                    marked(f, (x + 20, y), cx.fonts.ui, col, t.get(), max - 20, q);
                }
                Line::Ink => {}
            }
            y += 22;
        }
        y
    }

    fn card_hit(&mut self, r: Rect, place: u8) {
        if self.n_cards < self.cards.len() {
            self.cards[self.n_cards] = (r, place);
            self.n_cards += 1;
        }
    }

    /// The home (design language version 3): search first; the pinned
    /// note leading as a whole sheet with its writing; the rest as sheets
    /// of their own paper, two columns, heights by content; the filters as
    /// tabs along the foot. More notes than a page: a drag or the D-pad
    /// turns the page (no note is out of reach, as the grid's overflow
    /// was).
    fn home(&mut self, f: &mut Frame, cx: &Ctx) {
        // (A copy: the search typed is read while the miniatures are made.)
        let (query, qn) = (self.query, self.query_n);
        self.n_cards = 0;
        self.mini_used = 0;
        let (order, no) = self.order();
        if usize::from(self.first) >= no {
            self.first_page();
        }
        if no > 0 {
            did::shown(did::b(1));
            if qn > 0 {
                did::did(did::b(7));
            }
            if self.prefs[P_ORDER] != 0 {
                did::shown(did::w(12));
            }
            if !self.folder.is_empty() {
                did::did(did::w(13));
            }
        }
        // The band (R469): the name, how many notes and pinned ones, the
        // menu's dots at its right.
        let all = self.rows.iter().flatten().count();
        let pinned = self.rows.iter().flatten().filter(|n| n.pinned).count();
        let mut live = [0u8; 48];
        let mut ln = 0;
        let parts: [(usize, &[u8]); 2] = [
            (all, if all == 1 { b" note" } else { b" notes" }),
            (pinned, b" pinned"),
        ];
        for (k, (v, word)) in parts.into_iter().enumerate() {
            if k > 0 && v == 0 {
                continue;
            }
            if k > 0 {
                for &c in b" \x80 " {
                    live[ln] = c;
                    ln += 1;
                }
            }
            ln += digits(v, &mut live[ln..]);
            for &c in word {
                live[ln] = c;
                ln += 1;
            }
        }
        // Never left out in silence.
        if self.n_more > 0 {
            for &c in b" \x80 more on the card" {
                live[ln] = c;
                ln += 1;
            }
        }
        let name: &[u8] = if self.folder.is_empty() {
            b"Notes"
        } else {
            self.folder.get()
        };
        kit::large_title(f, cx, kit::BAND_TOP, name, &live[..ln], tint::NOTES);
        let field = SEARCH;
        kit::panel(f, cx, field);
        let q = &self.query[..self.query_n];
        {
            let mut s = [0u8; 24];
            let mut k = 0;
            for &c in b"Search " {
                s[k] = c;
                k += 1;
            }
            let all = self.rows.iter().flatten().count();
            k += digits(all, &mut s[k..]);
            for &c in if all == 1 { &b" note"[..] } else { b" notes" } {
                s[k] = c;
                k += 1;
            }
            kit::typed(f, cx, field, q, &s[..k], self.searching);
        }
        let bottom = kit::CONTENT.y + kit::CONTENT.h;
        // One continuous list of sheets (R414: it turned pages), drawn at
        // the list's offset and clipped to its window; sheets wholly
        // outside it skipped.
        let top = SEARCH.y + SEARCH.h + 8;
        let view = Rect::new(0, top, W, bottom - top);
        self.home_view = view;
        // How tall it is, before any of it is drawn: a page at rest ends
        // each column on its last whole sheet.
        let tall = |n: &Row| {
            let lines = u16::from(n.n);
            let ink = n.inked;
            42 + lines * 22 + if ink { kit::INK_MINI.1 + 4 } else { 0 }
        };
        let mut ends = [0i32; 2];
        for (k, &place) in order[..no].iter().enumerate() {
            match self.rows[usize::from(place)].as_ref() {
                Some(n) if k == 0 && n.pinned => ends = [162; 2],
                Some(n) => ends[usize::from(ends[1] < ends[0])] += i32::from(tall(n)) + 8,
                None => {}
            }
        }
        let content = ends[0].max(ends[1]) + 8;
        self.home_scroll
            .fit(content.clamp(0, 60_000) as u16, view.h);
        let off = self.home_scroll.offset();
        let outer = self.home_scroll.window(f, view);
        // Any part of a sheet inside the window, cut at its edge (R471).
        let scroll = self.home_scroll;
        let shown = |y: i32, h: u16| scroll.shows(view, y, i32::from(h));
        let mut y = top;
        let mut at = 0usize;
        let base = i32::from(top) - off;
        let focus = |f: &mut Frame, r: Rect| kit::focus_ring(f, r);
        // The pinned note leads the first page as a whole sheet.
        if no > 0
            && let Some(note) = self.rows[usize::from(order[0])].filter(|n| n.pinned)
            && {
                self.home_at[0] = (0, 154);
                // Never above the screen while shown: 154 px is less than
                // the window's top.
                shown(base, 154) && base >= 0
            }
        {
            let r = Rect::new(MARGIN, base as u16, WIDE, 154);
            let sheet = kit::keep(0xFFC8_C0AA);
            // Its binding in the note's colour, the sheet's rounded edge.
            kit::round_rect(
                f,
                cx,
                r,
                kit::keep(kit::mix(note.colour, 0xFF00_0000, 0x30)),
            );
            kit::round_rect(f, cx, Rect::new(r.x + 10, r.y, r.w - 10, r.h), sheet);
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(r.x + 10, r.y, 14, r.h),
                color: sheet,
            });
            for k in 0..4u16 {
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(r.x + 24, r.y + 64 + k * 22, r.w - 40, 1),
                    color: kit::keep(0xFFC4_D4E4),
                });
            }
            kit::text(
                f,
                r.x + 24,
                r.y + 22,
                cx.fonts.label,
                kit::keep(kit::mix(note.colour, 0xFF00_0000, 0xB0)),
                b"PINNED",
            );
            let chosen = self.several.has(note.id);
            let title: &[u8] = if note.title.is_empty() {
                b"New note"
            } else {
                note.title.get()
            };
            marked(
                f,
                (r.x + 24, r.y + 52),
                cx.fonts.title,
                INK,
                title,
                r.w - 48 - if chosen { 28 } else { 0 },
                &query[..qn],
            );
            // Chosen: the check in the sheet's corner, as the others' (R692).
            if chosen {
                self.several.check(f, cx, r.right() - 34, r.y + 10, 24);
            }
            let ink = note.inked;
            Self::paper_lines(
                f,
                cx,
                &note,
                (r.x + 24, r.y + 82),
                if ink { 196 } else { r.w - 48 },
                3,
                &query[..qn],
            );
            if ink && let Some(p) = self.mini(cx, note.id) {
                f.push(rp_app::Cmd::Pic {
                    x: r.x + r.w - kit::INK_MINI.0 - 8,
                    y: (r.y + 62) as i16,
                    pic: p,
                });
            }
            if self.keys && self.sel == 0 {
                focus(f, r);
            }
            self.card_hit(r.intersect(&view), order[0]);
        }
        if no > 0 && self.rows[usize::from(order[0])].is_some_and(|n| n.pinned) {
            y += 154 + 8;
            at = 1;
        }
        // The rest, each on its own paper, two columns (tops from the
        // list's top).
        let mut col_y = [i32::from(y - top), i32::from(y - top)];
        let mut next = at;
        for (k, &place) in order[..no].iter().enumerate().skip(at) {
            let Some(note) = self.rows[usize::from(place)] else {
                continue;
            };
            let c = usize::from(col_y[1] < col_y[0]);
            let ink = note.inked;
            let lines = u16::from(note.n);
            let h = 42 + lines * 22 + if ink { kit::INK_MINI.1 + 4 } else { 0 };
            if k < self.home_at.len() {
                self.home_at[k] = (col_y[c], h);
            }
            let sy = base + col_y[c];
            col_y[c] += i32::from(h) + 8;
            next = k + 1;
            if !shown(sy, h) {
                continue;
            }
            if sy < 0 {
                // A tall sheet whose top is above the screen (an ink one:
                // up to 26 px of its foot under the window's top, R471):
                // its paper from the screen's top, its fold, and the ink
                // at its own place (a picture's y is signed); no line of
                // its text reaches the window.
                let x = MARGIN + c as u16 * 228;
                let foot = (sy + i32::from(h)) as u16;
                let paper = paper_of(note.colour);
                kit::round_rect(f, cx, Rect::new(x, 0, 220, foot), paper);
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(x + 10, foot - 3, 200, 2),
                    color: kit::keep(kit::mix(paper, 0xFF00_0000, 0x28)),
                });
                if ink && let Some(p) = self.mini(cx, note.id) {
                    f.push(rp_app::Cmd::Pic {
                        x: x + 4,
                        y: (sy + 36 + i32::from(lines) * 22) as i16,
                        pic: p,
                    });
                }
                self.card_hit(
                    Rect::new(x, view.y, 220, foot.saturating_sub(view.y)),
                    place,
                );
                continue;
            }
            let r = Rect::new(MARGIN + c as u16 * 228, sy as u16, 220, h);
            let paper = paper_of(note.colour);
            kit::round_rect(f, cx, r, paper);
            // A fold of shade along the foot: a sheet, not a tile.
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(r.x + 10, r.y + r.h - 3, r.w - 20, 2),
                color: kit::keep(kit::mix(paper, 0xFF00_0000, 0x28)),
            });
            let title: &[u8] = if note.title.is_empty() {
                b"New note"
            } else {
                note.title.get()
            };
            // Chosen: the check in its corner (R692), PIN's place its.
            let chosen = self.several.has(note.id);
            let pin = if note.pinned || chosen { 40 } else { 0 };
            marked(
                f,
                (r.x + 12, r.y + 26),
                cx.fonts.ui,
                INK,
                title,
                r.w - 24 - pin,
                &query[..qn],
            );
            if chosen {
                self.several.check(f, cx, r.right() - 32, r.y + 8, 24);
            } else if note.pinned {
                kit::right(
                    f,
                    r.right() - 10,
                    r.y + 22,
                    cx.fonts.label,
                    kit::keep(kit::mix(note.colour, 0xFF00_0000, 0xB0)),
                    b"PIN",
                );
            }
            let ly = Self::paper_lines(
                f,
                cx,
                &note,
                (r.x + 12, r.y + 50),
                r.w - 24,
                usize::from(lines),
                &query[..qn],
            );
            if ink && let Some(p) = self.mini(cx, note.id) {
                f.push(rp_app::Cmd::Pic {
                    x: r.x + 4,
                    y: (ly - 14) as i16,
                    pic: p,
                });
            }
            if self.keys && usize::from(self.sel) == k {
                focus(f, r);
            }
            self.card_hit(r.intersect(&view), place);
        }
        self.home_scroll.close(f, cx, view, outer);
        self.next = next as u8;
        if no == 0 {
            kit::centred(
                f,
                Rect::new(0, 250, W, 30),
                270,
                cx.fonts.ui,
                DIM,
                if self.query_n == 0 {
                    b"No notes here yet: New starts one"
                } else {
                    b"No note holds that"
                },
            );
        } else if next < no || self.first > 0 {
            // Where this page sits: said in the search field's right.
            let mut s = [0u8; 16];
            let mut k = 0;
            let parts: [(usize, &[u8]); 3] = [
                (usize::from(self.first) + 1, b"-"),
                (next, b" of "),
                (no, b""),
            ];
            for (v, sep) in parts {
                k += digits(v, &mut s[k..]);
                for &c in sep {
                    s[k] = c;
                    k += 1;
                }
            }
            kit::right(
                f,
                field.right() - 14,
                field.y + 24,
                cx.fonts.label,
                DIM,
                &s[..k],
            );
        }
        // Delete, offered by a long press, on the sheet itself.
        if let Some(place) = self.ask {
            match self.cards[..self.n_cards].iter().find(|c| c.1 == place) {
                Some(&(r, _)) => {
                    // The two keys on the sheet, whole in the window.
                    let y = (r.y + r.h / 2)
                        .saturating_sub(43)
                        .clamp(view.y, view.bottom().saturating_sub(86));
                    let key = Rect::new(r.x + 10, y, r.w.min(220) - 20, 40);
                    several::offer(f, cx, key);
                    self.several_key = key;
                    let key = Rect::new(key.x, y + 46, key.w, 40);
                    kit::key(f, cx, key, kit::KeyState::Down);
                    kit::centred(
                        f,
                        key,
                        key.y + 26,
                        cx.fonts.ui,
                        kit::LATE,
                        b"Delete this note",
                    );
                    self.ask_key = key;
                }
                None => self.ask = None,
            }
        }
        kit::foot_tabs(f, cx, &FILTERS, usize::from(self.filter), tint::NOTES);
    }

    fn note(&mut self, f: &mut Frame, cx: &Ctx, i: u8) {
        self.n_checks = 0;
        self.ink_at = Some(INK_AT);
        let Some(note) = self.rows.get(usize::from(i)).copied().flatten() else {
            return;
        };
        if note.n > 0 && note.inked && note.checks {
            did::shown(did::b(5));
        }
        // The paper: warm, ruled every 28 px.
        let paper = PAPER;
        f.push(rp_app::Cmd::Fill {
            r: paper,
            color: kit::keep(0xF0CE_C8B6),
        });
        f.push(rp_app::Cmd::Fill {
            r: Rect::new(paper.x, paper.y, 6, paper.h),
            color: note.colour,
        });
        // Ruled, plain or grid paper (the note's choice, Menu).
        let rh = self.row();
        if note.paper != 1 {
            for k in 0..(paper.h - 60) / rh {
                f.push(rp_app::Cmd::Tint {
                    r: Rect::new(paper.x + 20, paper.y + 60 + k * rh, paper.w - 30, 1),
                    color: kit::keep(0x5070_90B0),
                });
            }
        }
        if note.paper == 2 {
            for k in 0..(paper.w - 30) / rh + 1 {
                f.push(rp_app::Cmd::Tint {
                    r: Rect::new(paper.x + 20 + k * rh, paper.y + 60, 1, paper.h - 70),
                    color: kit::keep(0x5070_90B0),
                });
            }
        }
        let ink: Argb = kit::keep(0xFF20_2A38);
        let naming = self.naming;
        let (title, tcol): (&[u8], Argb) = if naming == Some(Naming::Title) {
            (&self.name[..self.name_n], ink)
        } else if note.title.is_empty() {
            (b"New note", kit::keep(0x9020_2A38))
        } else {
            (note.title.get(), ink)
        };
        let tw = TITLE_LINE.w - 12;
        // the title or the folder's name is typed over the whole row: beside
        // the keys there is room for eight large letters
        let folder = naming == Some(Naming::Folder);
        let titling = naming == Some(Naming::Title);
        if titling {
            rp_app::typed::Typed {
                r: Rect::new(
                    paper.x + 18,
                    paper.y + 12,
                    FOLDER_KEY.right() - paper.x - 18,
                    46,
                ),
                words: title,
                hint: b"Its title",
                on: true,
                black: false,
                word: None,
            }
            .draw(f, cx.fonts, true); // (paper, white in both looks)
        } else if !folder {
            kit::fitted(
                f,
                paper.x + 24,
                paper.y + 44,
                cx.fonts.title,
                tcol,
                title,
                tw,
            );
        }
        // ZOOM: lit at 200%.
        if !folder && !titling {
            kit::key(
                f,
                cx,
                ZOOM_KEY,
                if self.zoom {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::centred(f, ZOOM_KEY, ZOOM_KEY.y + 23, cx.fonts.label, TEXT, b"ZOOM");
        }
        // Its folder: a key over the paper (a tap names it, or moves the
        // note to another).
        let (fw, fcol): (&[u8], Argb) = if note.folder.is_empty() {
            (b"No folder", DIM)
        } else {
            (note.folder.get(), TEXT)
        };
        if folder {
            let r = Rect::new(
                TITLE_LINE.x,
                FOLDER_KEY.y - 3,
                FOLDER_KEY.right() - TITLE_LINE.x,
                40,
            );
            kit::key(f, cx, r, kit::KeyState::Rest);
            let words = &self.name[..self.name_n];
            kit::typed(f, cx, r, words, b"A folder's name", true);
        } else if !titling {
            kit::key(f, cx, FOLDER_KEY, kit::KeyState::Rest);
            kit::fitted(
                f,
                FOLDER_KEY.x + 12,
                FOLDER_KEY.y + 23,
                cx.fonts.label,
                fcol,
                fw,
                FOLDER_KEY.w - 24,
            );
        }
        self.body(f, cx, note.id, note.colour);
        // The ink over the lines: the markers' layers first, the pens'
        // over them (a highlighter lies under the writing).
        let (ix, iy) = INK_AT;
        for see_through in [true, false] {
            for &(colour, pic) in self.ink.iter().flatten() {
                if (colour >> 24 < 0xF0) == see_through {
                    f.push(rp_app::Cmd::Cover {
                        x: ix,
                        y: iy as i16,
                        pic,
                        color: kit::keep(colour),
                    });
                }
            }
        }
        // The eraser's path: a ring where it is, its trail as dots.
        if self.tool == Tool::Erase && self.live_n > 0 {
            let c = kit::keep(0x80FF_FFFF);
            for &p in &self.live[..self.live_n] {
                let (sx, sy) = self.on_screen(p);
                if (i32::from(TOP)..i32::from(TRAY.y)).contains(&sy)
                    && (i32::from(ix)..i32::from(ix + INK_W)).contains(&sx)
                {
                    // a tint: the trail lightens the ink it crosses (a
                    // translucent fill showed the wallpaper through it, R755)
                    f.push(rp_app::Cmd::Tint {
                        r: Rect::new(sx as u16, sy as u16, 3, 3),
                        color: c,
                    });
                }
            }
            let (sx, sy) = self.on_screen(self.live[self.live_n - 1]);
            if sy >= i32::from(TOP) + 12
                && sx >= 12
                && let Some(ring) = self.ring
            {
                f.push(rp_app::Cmd::Pic {
                    x: (sx - 12) as u16,
                    y: (sy - 12) as i16,
                    pic: ring,
                });
            }
        }
        // Under the last whole row the paper again: a row cut by the tray
        // shows neither its writing nor its ink.
        let bottom = TOP + self.view_rows() * self.row();
        if bottom + 2 < TRAY.y {
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(paper.x + 6, bottom + 2, paper.w - 6, TRAY.y - bottom - 2),
                color: kit::keep(0xFFCE_C8B6),
            });
        }
        if self.zoom && !self.typing {
            self.draw_pan(f, cx);
        }
        if self.menu {
            self.draw_menu(f, cx, &note);
            return;
        }
        self.tray(f, cx, note.id);
    }

    /// The open note's lines from its scroll: paragraphs wrapped on the
    /// rules, checklist items with their round tick, ink blocks as the
    /// design draws them, the caret where typing goes, and the scroll's
    /// place along the right edge.
    fn body(&mut self, f: &mut Frame, cx: &Ctx, id: u32, colour: Argb) {
        let ink: Argb = kit::keep(0xFF20_2A38);
        let view = self.view_rows();
        let rh = self.row();
        let caret_h = if self.zoom { 34 } else { 22 };
        let bottom = TOP + view * rh;
        let font = self.font(cx);
        let x0 = PAPER.x + 24;
        let max = PAPER.w - 48;
        // The ink blocks' look under their strokes (the design).
        for v in &self.vis[..self.n_vis] {
            let Item::Ink(b) = v.item else { continue };
            let y = self.screen_y(v.row).max(i32::from(TOP)) as u16;
            let end = (self.screen_y(v.row + v.rows) as u16).min(bottom);
            if end <= y {
                continue;
            }
            match self.design {
                // Framed pads: a sunken sheet of the paper a shade deeper.
                1 => kit::round_rect(
                    f,
                    cx,
                    Rect::new(PAPER.x + 12, y + 2, PAPER.w - 24, end - y - 4),
                    kit::keep(kit::mix(0xFFCE_C8B6, 0xFF70_7890, 0x30)),
                ),
                // Margin marks: the block's bar in the note's colour.
                2 => f.push(rp_app::Cmd::Fill {
                    r: Rect::new(PAPER.x + 12, y + 4, 3, end - y - 8),
                    color: colour,
                }),
                // The open sheet: nothing but the paper (the default).
                _ => {}
            }
            let _ = b;
        }
        let (vis, nv, scroll) = (self.vis, self.n_vis, self.scroll);
        let mut checks = (self.checks, 0usize);
        let caret = if self.typing { self.cursor } else { None };
        let mut caret_at = None;
        if let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(store) = guard.as_ref()
        {
            let first = vis[..nv].first().map_or(usize::MAX, |v| v.line);
            let lastl = vis[..nv].last().map_or(0, |v| v.line);
            doc::for_lines(store, id, &mut |k, l| {
                if k < first {
                    return true;
                }
                if k > lastl {
                    return false;
                }
                let Some(v) = vis[..nv].iter().find(|v| v.line == k) else {
                    return true;
                };
                let row_y =
                    |r: u16| i32::from(TOP) + i32::from(rh) * (i32::from(r) - i32::from(scroll));
                match v.item {
                    Item::Text => {
                        let t = l.strip_prefix(&[doc::CONT]).unwrap_or(l);
                        let mut r = v.row;
                        let mut end_x = x0;
                        kit::wrap(font, t, max, &mut |part| {
                            let y = row_y(r) + i32::from(rh);
                            if y > i32::from(TOP) && y <= i32::from(bottom) {
                                kit::text(f, x0, y as u16, font, ink, part);
                            }
                            end_x = x0 + font.width(part);
                            r += 1;
                        });
                        if caret == Some(k) {
                            caret_at = Some((end_x, row_y(v.row + v.rows - 1)));
                        }
                    }
                    Item::Check(done) => {
                        let t = &l[4..];
                        let y = row_y(v.row) + i32::from(rh);
                        if y > i32::from(TOP) && y <= i32::from(bottom) {
                            let y = y as u16;
                            if checks.1 < checks.0.len() {
                                checks.0[checks.1] = (Rect::new(PAPER.x + 16, y - 24, 40, 30), k);
                                checks.1 += 1;
                            }
                            kit::round_check(f, cx, x0, y - 18, self.ring, self.full, done);
                            let col = if done { kit::keep(0x9020_2A38) } else { ink };
                            kit::fitted(f, x0 + 34, y, font, col, t, max - 34);
                            if done {
                                // the strike tinted over the line's words
                                // (its colour translucent: a fill would set
                                // the wallpaper through the paper, R755)
                                f.push(rp_app::Cmd::Tint {
                                    r: Rect::new(x0 + 34, y - 7, font.width(t).min(max - 34), 1),
                                    color: col,
                                });
                            }
                            if caret == Some(k) {
                                caret_at =
                                    Some((x0 + 34 + font.width(t).min(max - 34), row_y(v.row)));
                            }
                        }
                    }
                    Item::Ink(_) => {}
                }
                true
            });
        }
        self.checks = checks.0;
        self.n_checks = checks.1;
        // The lines selected, lit in the notes' color.
        if let Some((a, b)) = self.lines_on {
            let (a, b) = (a.min(b), a.max(b));
            for v in &self.vis[..self.n_vis] {
                if (a..=b).contains(&v.line)
                    && let Some(r) = self.line_rect(v)
                {
                    f.push(rp_app::Cmd::Tint {
                        r,
                        color: kit::alpha(tint::NOTES, 0x50),
                    });
                }
            }
        }
        // The caret: typing at the end of its line (or a new one).
        if self.typing {
            let at = caret_at
                .or_else(|| (self.cursor.is_none()).then(|| (x0, self.screen_y(self.total_rows))));
            if let Some((x, y)) = at
                && y >= i32::from(TOP)
                && y + i32::from(rh) <= i32::from(bottom)
            {
                // as tall as the words: 22 px, or 34 zoomed (on paper, white
                // in both looks)
                rp_app::typed::cursor(f, x + 1, y as u16 + rh - caret_h, caret_h, true);
            }
        }
        // Where the view is in a note longer than the screen.
        if self.total_rows > view {
            let track = view * rh;
            let h =
                (u32::from(track) * u32::from(view) / u32::from(self.total_rows)).max(24) as u16;
            let room = track - h;
            let max_scroll = self.total_rows - view;
            let y = TOP
                + (u32::from(room) * u32::from(self.scroll.min(max_scroll))
                    / u32::from(max_scroll.max(1))) as u16;
            kit::round_rect(
                f,
                cx,
                Rect::new(PAPER.right() - 9, y, 5, h),
                kit::keep(0x8070_7890),
            );
        }
    }

    /// The menu over the tool strip: its keys, the export formats, or the
    /// files to import (a list over the paper).
    fn draw_menu(&mut self, f: &mut Frame, cx: &Ctx, note: &Row) {
        kit::panel(f, cx, STRIP);
        let words = self.menu_words(note);
        let n = words.iter().filter(|w| !w.is_empty()).count() as u16;
        for (k, w) in words.iter().enumerate().take(usize::from(n)) {
            let r = menu_key(k as u16, n);
            let danger = self.menu_row == 0 && k == 5;
            kit::key(
                f,
                cx,
                r,
                if danger {
                    kit::KeyState::Down
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::centred(
                f,
                r,
                r.y + 23,
                cx.fonts.label,
                if danger { kit::LATE } else { TEXT },
                w,
            );
        }
        if self.menu_row == 1 {
            let hint = Rect::new(TRAY.x, TRAY.y + 40, TRAY.w, 50);
            kit::panel(f, cx, hint);
            kit::centred(
                f,
                hint,
                hint.y + 22,
                cx.fonts.label,
                DIM,
                b"EXPORT TO THE CARD'S RETROPANE FOLDER",
            );
            kit::centred(
                f,
                hint,
                hint.y + 40,
                cx.fonts.label,
                DIM,
                b"INK AS ONE FILE A BLOCK; BACK RETURNS",
            );
        }
        if self.menu_row == 2 {
            let list = Rect::new(PAPER.x + 16, 120, PAPER.w - 32, 40 * 8 + 44);
            kit::panel(f, cx, list);
            kit::text(
                f,
                list.x + 14,
                list.y + 26,
                cx.fonts.label,
                DIM,
                b"IMPORT A TEXT FILE FROM THE CARD",
            );
            if self.n_files == 0 {
                kit::text(
                    f,
                    list.x + 14,
                    list.y + 70,
                    cx.fonts.ui,
                    DIM,
                    if matches!(self.job, Job::List) {
                        b"Looking..."
                    } else {
                        b"No .txt or .md files on the card"
                    },
                );
            }
            // Every file in one list the stylus moves, clipped to its
            // window (R414: it paged with the strip's MORE).
            self.files_scroll
                .fit((self.n_files as u16).saturating_mul(40), FILES_VIEW.h);
            let outer = self.files_scroll.window(f, FILES_VIEW);
            let base = i32::from(FILES_VIEW.y) - self.files_scroll.offset();
            for (k, name) in self.files[..self.n_files].iter().enumerate() {
                let at = base + k as i32 * 40;
                if at + 36 <= i32::from(FILES_VIEW.y)
                    || at >= i32::from(FILES_VIEW.y + FILES_VIEW.h)
                    || at < 0
                {
                    continue;
                }
                let r = Rect::new(list.x + 8, at as u16, list.w - 16, 36);
                kit::key(f, cx, r, kit::KeyState::Rest);
                kit::fitted(
                    f,
                    r.x + 12,
                    r.y + 24,
                    cx.fonts.ui,
                    TEXT,
                    name.get(),
                    r.w - 24,
                );
            }
            self.files_scroll.close(f, cx, FILES_VIEW, outer);
        }
    }

    /// The menu row's words.
    fn menu_words(&self, note: &Row) -> [&'static [u8]; 6] {
        menu_words(self.menu_row, note.pinned, note.paper, self.confirm_delete)
    }

    /// The palette tray: the colour wells (the chosen one in the glow), the
    /// three sizes drawn at their size, what a file step or a full note
    /// says, then the tool strip.
    fn tray(&mut self, f: &mut Frame, cx: &Ctx, id: u32) {
        kit::panel(f, cx, TRAY);
        if self.tool == Tool::Select {
            self.edit_tray(f, cx);
        } else {
            self.palette(f, cx);
        }
        self.strip(f, cx, id);
    }

    /// The SELECT tool's tray: how many lines are selected (or how to
    /// select), and ALL, CUT, COPY, PASTE.
    fn edit_tray(&self, f: &mut Frame, cx: &Ctx) {
        let mut t = [0u8; 48];
        let words: &[u8] = match self.lines_on {
            Some((a, b)) => {
                let n = a.abs_diff(b) + 1;
                let d = Digits::of(n as u32);
                let mut k = 0;
                let end: &[u8] = if n == 1 { b" LINE" } else { b" LINES" };
                for part in [&b"SELECTED: "[..], &d, end] {
                    t[k..k + part.len()].copy_from_slice(part);
                    k += part.len();
                }
                &t[..k]
            }
            None if !self.said.is_empty() => self.said,
            None => b"TAP A LINE, THEN ANOTHER TO SELECT TO IT",
        };
        kit::text(f, 24, 472, cx.fonts.label, DIM, words);
        let can_paste = !self.clip.is_empty() || !cx.clip.borrow().get().is_empty();
        for (k, w) in EDIT_KEYS.iter().enumerate() {
            let r = edit_key(k as u16);
            let live = match k {
                0 => self.n_lines > 0,
                3 => can_paste,
                _ => self.lines_on.is_some(),
            };
            kit::key(f, cx, r, kit::KeyState::Rest);
            let col = if live { TEXT } else { kit::alpha(DIM, 0x80) };
            kit::centred(f, r, r.y + 28, cx.fonts.label, col, w);
        }
    }

    /// The pens' tray: the colour wells (the chosen one in the glow) and
    /// the three sizes drawn at their size.
    fn palette(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::text(f, 24, 472, cx.fonts.label, DIM, b"COLOR");
        let wells = if self.tool == Tool::Marker {
            &self.marker_wells
        } else {
            &self.wells
        };
        for (i, p) in wells.iter().enumerate() {
            let r = well(i as u16);
            let chosen = if self.tool == Tool::Marker {
                self.marker_hue.map(usize::from)
            } else {
                Some(usize::from(self.pen))
            };
            if chosen == Some(i) {
                kit::key(
                    f,
                    cx,
                    Rect::new(r.x - 5, r.y - 5, 50, 50),
                    kit::KeyState::On,
                );
            }
            if let Some(p) = *p {
                f.push(rp_app::Cmd::Pic {
                    x: r.x,
                    y: r.y as i16,
                    pic: p,
                });
            }
        }
        let note: &[u8] = if self.text_full {
            b"THIS NOTE'S TEXT IS FULL"
        } else if self.ink_full {
            b"THIS NOTE'S INK IS FULL"
        } else {
            self.said
        };
        if note.is_empty() {
            kit::text(f, 326, 472, cx.fonts.label, DIM, b"SIZE");
        } else {
            kit::right(f, 456, 472, cx.fonts.label, kit::LATE, note);
        }
        for (i, d) in [6u16, 12, 20].iter().enumerate() {
            let r = size_key(i as u16);
            kit::key(
                f,
                cx,
                r,
                if i == usize::from(self.size) {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::round_rect(
                f,
                cx,
                Rect::new(r.x + (44 - d) / 2, r.y + (44 - d) / 2, *d, *d),
                if cx.look.light {
                    kit::keep(0xFF28_3038)
                } else {
                    TEXT
                },
            );
        }
    }

    /// The tool strip, the tool in use lit.
    fn strip(&self, f: &mut Frame, cx: &Ctx, id: u32) {
        let chosen = match self.tool {
            Tool::Pen => 0,
            Tool::Marker => 1,
            Tool::Erase => 2,
            Tool::Text => 3,
            Tool::List => 4,
            Tool::Select => SELECT_KEY,
        };
        for (k, t) in TOOLS.iter().enumerate() {
            let r = tool_key(k);
            kit::key(
                f,
                cx,
                r,
                if k == chosen {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            // REDO is dim while there is nothing to put back.
            let col = if k == 6 && (self.redo_n == 0 || self.redo_of != Some(id)) {
                kit::alpha(DIM, 0x80)
            } else {
                TEXT
            };
            kit::centred(f, r, r.y + 23, cx.fonts.label, col, t);
        }
    }
}

/// The words of the menu's row `row` for a note (the PC's check measures
/// them in the real letters against [`menu_key`]).
#[must_use]
pub fn menu_words(row: u8, pinned: bool, paper: u8, sure: bool) -> [&'static [u8]; 6] {
    match row {
        1 => [b"TEXT", b"MARKDOWN", b"SVG", b"PNG", b"RTF", b""],
        // MORE once the card has more than a page (R408: the list
        // stopped at eight, and the kit-note.md was past it).
        2 => [b"BACK", b"", b"", b"", b"", b""],
        _ => [
            if pinned { b"UNPIN" } else { b"PIN" },
            b"COLOR",
            [&b"RULED"[..], b"PLAIN", b"GRID"][usize::from(paper)],
            b"EXPORT",
            b"IMPORT",
            if sure { b"DELETE?" } else { b"DELETE" },
        ],
    }
}

/// Menu key `k` of `n` across the strip (the emulator's checks tap them).
#[must_use]
pub const fn menu_key(k: u16, n: u16) -> Rect {
    // The longest word has the room the short ones don't use: MARKDOWN,
    // second of the five export kinds, ran over its key's edges at an even
    // share, and DELETE?, last of the six, touched them.
    let (long, more) = match n {
        5 => (1, 28),
        6 => (5, 8),
        _ => (0, 0),
    };
    let w = (STRIP.w - 12 - more) / n;
    let x = STRIP.x + 6 + k * w + if k > long { more } else { 0 };
    let wide = if k == long { more } else { 0 };
    Rect::new(x, STRIP.y + 6, w - 4 + wide, 36)
}

impl Notes {
    /// The stroke being written, its newest segment painted into the
    /// note's ink layer at its block's place with the saved ink's brush
    /// (2026-11-14). The last three points: the spline's segment before
    /// the newest is painted again with its neighbour known, the brush
    /// keeps the most coverage, so nothing doubles.
    fn live_paint(&mut self, cx: &Ctx) {
        if self.tool == Tool::Erase {
            return;
        }
        let Some(pics) = cx.pics else { return };
        let style = self.style();
        let colour = stroke_colour(style);
        let Some(l) = self.layer_for(pics, colour) else {
            return;
        };
        // Renewed before each change: a picture once drawn is final.
        self.ink[l] = self.ink[l].and_then(|(c, p)| pics.renew(p).map(|p| (c, p)));
        let Some((_, p)) = self.ink[l] else { return };
        let n = self.live_n;
        let from = n.saturating_sub(3);
        let pts = &self.live[from..n];
        let marker = style & MARKER != 0;
        let ws: &[u8] = if marker { &[] } else { &self.live_w[from..n] };
        let (off, s) = self.sheet_off(self.live_dy);
        let mut rows = (u16::MAX, 0);
        pics.write(p, |w| {
            rows = paint_cover_zoom(w, &[pts], &[style], &[ws], off, s, colour);
        });
        // R899: the layer's readers (the screen, the recording) copy these
        // rows alone, not its 79 KB
        pics.rows(p, rows.0, rows.1);
    }

    /// The style of a stroke written now: the pen's colour or the marker,
    /// and the size.
    fn style(&self) -> u8 {
        let size = match self.size {
            0 => SIZE_FINE,
            2 => SIZE_BOLD,
            _ => 0,
        };
        size | if self.tool == Tool::Marker {
            MARKER | self.marker_hue.map_or(0, |h| MARKER_HUE | h)
        } else {
            self.pen
        }
    }

    /// The stroke just written added to the note's ink (or, with the
    /// eraser, the stroke of its block it crossed taken out).
    fn end_stroke(&mut self, cx: &Ctx, id: u32) {
        let (mut live, mut ws, tool, style) = (self.live, self.live_w, self.tool, self.style());
        // Thinned as it is kept (the eraser's path as it was: it is only
        // compared).
        let n = if tool == Tool::Erase {
            self.live_n
        } else {
            simplify(&mut live, &mut ws, self.live_n)
        };
        self.live_n = 0;
        if n == 0 {
            return;
        }
        let block = self.live_block;
        let (page, np) = pages_of(cx, id);
        let kept = if tool == Tool::Erase {
            // The note's own strokes first, then each page's, as they are
            // painted.
            ink_op(cx, id, InkOp::Erase(&live[..n], block), false)
                || page[..np]
                    .iter()
                    .any(|&p| ink_op(cx, p, InkOp::Erase(&live[..n], block), true))
        } else {
            // Packed once (a stroke is 7 + 2 x 254 + 128 bytes at most),
            // then added at the ink's end: the last page's, or the note's
            // own while it has none; where that is full, a new page.
            let mut packed = [0u8; STROKE_MAX];
            let widths = (style & MARKER == 0).then_some(&ws[..n]);
            let Some(len) = encode_stroke(&live[..n], widths, style, block, &mut packed) else {
                return;
            };
            // Something new written: nothing to put back any more.
            self.redo_n = 0;
            (self.sel_undo, self.sel_redo) = (None, None);
            add_stroke(cx, id, &packed[..len])
        };
        // A stroke that didn't fit is said, not dropped in silence
        // (2026-11-14: strokes stopped showing with no word why).
        if kept {
            did::stored(did::b(3));
            did::stored(did::w(2));
        }
        if tool != Tool::Erase {
            self.ink_full = !kept;
        } else if kept {
            self.ink_full = false;
        }
    }

    /// `bytes` of `kind` (0 a stroke, 1 a character) kept for REDO.
    fn remember(&mut self, id: u32, bytes: &[u8], kind: u8) {
        if self.redo_of != Some(id) {
            self.redo_of = Some(id);
            self.redo_n = 0;
        }
        // No room: the oldest are forgotten (all of them: an undo that
        // deep is rare, and half a history would put strokes back out of
        // order).
        if self.redo_n + bytes.len() + 3 > self.redo.len() {
            self.redo_n = 0;
        }
        let n = self.redo_n;
        let Some(to) = self.redo.get_mut(n..n + bytes.len() + 3) else {
            return;
        };
        to[..bytes.len()].copy_from_slice(bytes);
        to[bytes.len()..bytes.len() + 2].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
        to[bytes.len() + 2] = kind;
        self.redo_n += bytes.len() + 3;
    }

    /// The last stroke taken out (UNDO), or the last character typed;
    /// kept for REDO.
    fn undo(&mut self, cx: &Ctx, id: u32) {
        did::did(did::b(10));
        did::did(did::w(7));
        // A cut or a paste first, the last thing done.
        if let Some(s) = self.sel_undo.take() {
            self.sel_redo = self.sel_step(cx, id, s);
            return;
        }
        // The last stroke is the last page's, or the note's own; with
        // no ink, the last character typed.
        let (page, np) = pages_of(cx, id);
        let (rec, is_page) = match page[..np].last() {
            Some(&p) => (p, true),
            None => (id, false),
        };
        let mut last = [0u8; STROKE_MAX];
        let len = last_stroke(cx, rec, &mut last);
        if len > 0 && ink_op(cx, rec, InkOp::Last, is_page) {
            self.remember(id, &last[..len], 0);
            return;
        }
        self.untype(cx, id);
    }

    /// The line typing goes into: the caret's text or checklist line, else
    /// a new line after it (or at the note's end).
    fn typing_line(&mut self, cx: &Ctx, id: u32) -> Option<usize> {
        if let Some(k) = self.cursor
            && self
                .line_item(cx, id, k)
                .is_some_and(|i| !matches!(i, Item::Ink(_)))
        {
            return Some(k);
        }
        let at = self
            .cursor
            .map_or(self.n_lines, |k| k + 1)
            .min(self.n_lines);
        text_op(cx, id, &doc::Edit::Insert(at, b"")).ok()?;
        // An empty note holds no empty line: the first character makes it.
        self.n_lines = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| g.as_ref().map(|s| doc::line_count(s, id)))
            .unwrap_or(0);
        self.cursor = Some(at);
        Some(at)
    }

    /// What line `k` of note `id` is.
    fn line_item(&self, cx: &Ctx, id: u32, k: usize) -> Option<Item> {
        let g = cx.pim?.try_borrow().ok()?;
        let store = g.as_ref()?;
        let mut b = [0u8; 4];
        let n = doc::line(store, id, k, &mut b)?;
        let l = &b[..n];
        Some(match doc::ink_block(l) {
            Some(x) => Item::Ink(x),
            None if l.starts_with(b"[ ] ") => Item::Check(false),
            None if l.starts_with(b"[x] ") => Item::Check(true),
            None => Item::Text,
        })
    }

    /// The last character of the caret's line taken off (the keyboard's
    /// backspace, and UNDO with no ink left); kept for REDO. An emptied
    /// line (or an empty checklist item) goes, the caret to the line
    /// before.
    fn untype(&mut self, cx: &Ctx, id: u32) {
        let k = match self.cursor {
            Some(k) => k,
            None => {
                // The last line, unless it is ink.
                let k = self.n_lines.checked_sub(1);
                match k {
                    Some(k) if !matches!(self.line_item(cx, id, k), Some(Item::Ink(_))) => k,
                    _ => return,
                }
            }
        };
        if matches!(self.line_item(cx, id, k), Some(Item::Ink(_)) | None) {
            return;
        }
        let mut b = [0u8; 8];
        let n = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| g.as_ref().and_then(|s| doc::line(s, id, k, &mut b)))
            .unwrap_or(0);
        let empty = n == 0 || (n == 4 && (b[..4] == *b"[ ] " || b[..4] == *b"[x] "));
        if empty {
            if text_op(cx, id, &doc::Edit::Remove(k)).is_ok() {
                self.remember(id, b"\n", 1);
                self.cursor = k.checked_sub(1);
                self.n_lines = self.n_lines.saturating_sub(1);
            }
            return;
        }
        if let Ok((c, m)) = text_op(cx, id, &doc::Edit::Pop(k)) {
            self.remember(id, &c[..m], 1);
            self.cursor = Some(k);
        }
    }

    /// What UNDO last took out put back (REDO): the stroke where strokes
    /// are added (its block in it), the character at the caret.
    fn redo(&mut self, cx: &Ctx, id: u32) {
        if let Some(s) = self.sel_redo.take() {
            self.sel_undo = self.sel_step(cx, id, s);
            return;
        }
        if self.redo_of != Some(id) || self.redo_n < 3 {
            return;
        }
        let n = self.redo_n;
        let kind = self.redo[n - 1];
        let len = usize::from(u16::from_le_bytes([self.redo[n - 3], self.redo[n - 2]]));
        let Some(from) = n.checked_sub(3 + len) else {
            self.redo_n = 0;
            return;
        };
        let mut bytes = [0u8; STROKE_MAX];
        let Some(to) = bytes.get_mut(..len) else {
            self.redo_n = 0;
            return;
        };
        to.copy_from_slice(&self.redo[from..from + len]);
        let back = if kind == 0 {
            add_stroke(cx, id, &bytes[..len])
        } else if bytes[..len] == *b"\n" {
            let at = self.cursor.map_or(self.n_lines, |k| k + 1);
            let ok = text_op(cx, id, &doc::Edit::Insert(at, b"")).is_ok();
            if ok {
                self.cursor = Some(at);
            }
            ok
        } else {
            self.typing_line(cx, id)
                .is_some_and(|k| append(cx, id, k, &bytes[..len]))
        };
        if back {
            did::did(did::b(10));
            did::did(did::w(7));
            self.redo_n = from;
        }
    }

    /// Text typed into the note at the caret.
    fn type_char(&mut self, cx: &Ctx, id: u32, c: char) {
        let Some(k) = self.typing_line(cx, id) else {
            self.text_full = true;
            return;
        };
        self.text_full = !append(cx, id, k, c.encode_utf8(&mut [0; 4]).as_bytes());
        if !self.text_full {
            did::stored(did::w(1));
        }
        self.follow = true;
    }

    /// Return: a new line after the caret's (a new item in a checklist; an
    /// empty item ends the list).
    fn new_line(&mut self, cx: &Ctx, id: u32) {
        let k = self.typing_line(cx, id);
        let item = k.and_then(|k| self.line_item(cx, id, k));
        let at = k.map_or(self.n_lines, |k| k + 1);
        let mut b = [0u8; 8];
        let n = k
            .and_then(|k| {
                cx.pim
                    .and_then(|c| c.try_borrow().ok())
                    .and_then(|g| g.as_ref().and_then(|s| doc::line(s, id, k, &mut b)))
            })
            .unwrap_or(0);
        if matches!(item, Some(Item::Check(_))) && n == 4 {
            // An empty item: the list ends, the line a paragraph.
            if let Some(k) = k {
                let _ = text_op(cx, id, &doc::Edit::Set(k, b""));
                self.tool = Tool::Text;
            }
            return;
        }
        let start: &[u8] = if matches!(item, Some(Item::Check(_))) {
            b"[ ] "
        } else {
            b""
        };
        if text_op(cx, id, &doc::Edit::Insert(at, start)).is_ok() {
            self.cursor = Some(at);
            self.n_lines += 1;
            self.follow = true;
        } else {
            self.text_full = true;
        }
    }

    /// Checklist line `line` ticked or unticked.
    fn toggle(&mut self, cx: &Ctx, id: u32, line: usize) {
        if text_op(cx, id, &doc::Edit::Tick(line)).is_ok() {
            did::stored(did::b(6));
        }
    }

    /// A new note, empty, its ink block ready: its place in the list.
    fn new_note(&mut self, cx: &Ctx) -> Option<u8> {
        let cell = cx.pim?;
        let mut guard = cell.try_borrow_mut().ok()?;
        let store = guard.as_mut()?;
        // (One the home could not show is not made: its place would be
        // another note's.)
        if store.all(Kind::Note).count() >= NOTES {
            return None;
        }
        let colour = 1u32.to_le_bytes();
        // The paper chosen in Settings (R412).
        let paper = u32::from(self.prefs[P_PAPER]).to_le_bytes();
        // The template's lines (the day and time filled in), the ink block
        // after them; typing starts on its line, or on a first empty line.
        let mut text = [0u8; 256];
        let mut tn = 0;
        let mut title: &[u8] = &[];
        let typing = self.prefs[P_TYPING] == 1;
        let mut caret = None;
        fn push(text: &mut [u8; 256], tn: &mut usize, s: &[u8]) {
            for &c in s {
                if *tn < text.len() {
                    text[*tn] = c;
                    *tn += 1;
                }
            }
        }
        if let Some(tp) = TEMPLATES.get(usize::from(self.prefs[P_TEMPLATE]).wrapping_sub(1)) {
            title = tp.title;
            for l in tp.lines {
                for &c in *l {
                    if c == 3 || c == 4 {
                        let mut w = [0u8; 40];
                        let n = self.when_words(c == 4, &mut w);
                        push(&mut text, &mut tn, &w[..n]);
                    } else {
                        push(&mut text, &mut tn, &[c]);
                    }
                }
                push(&mut text, &mut tn, b"\n");
            }
            caret = Some(tp.caret);
        } else if typing {
            push(&mut text, &mut tn, b"\n");
            caret = Some(0);
        }
        push(&mut text, &mut tn, &[INK_LINE]);
        let stamp = (self.now.day.max(0) as u32 * 1440 + u32::from(self.now.minute)).to_le_bytes();
        let id = store
            .put(
                Kind::Note,
                None,
                &[
                    (tag::TEXT, &text[..tn]),
                    (tag::TITLE, title),
                    (tag::COLOUR, &colour),
                    (
                        tag::PAPER,
                        if self.prefs[P_PAPER] == 0 {
                            &[]
                        } else {
                            &paper
                        },
                    ),
                    (tag::CHANGED, &stamp),
                ],
            )
            .ok()?;
        self.opened();
        if typing {
            did::stored(did::w(3));
        }
        if !title.is_empty() {
            did::stored(did::w(4));
        }
        self.type_new = caret.filter(|_| typing);
        store
            .all(Kind::Note)
            .position(|r| r.id == id)
            .map(|k| k as u8)
    }

    /// A note opened: at its top, the caret at its end, the pen ready.
    fn opened(&mut self) {
        self.scroll = 0;
        self.cursor = None;
        (self.lines_on, self.line_hold) = (None, None);
        self.pan = 0;
        (self.sel_undo, self.sel_redo) = (None, None);
        self.typing = false;
        self.menu = false;
        self.menu_row = 0;
        self.said = b"";
        self.tool = Tool::Pen;
        self.painted = None;
        self.open_changes = None;
        // Settings' Starts in Typing: a new note opens with the keyboard
        // up, the caret on its first line to fill.
        if let Some(k) = self.type_new.take() {
            self.typing = true;
            self.cursor = Some(k);
            self.tool = Tool::Text;
            self.sugg_stale = true;
        }
    }

    /// Note `id` copied whole (Windows Mobile's Create Copy): its fields,
    /// its text and ink pages, "Copy of" its title, not pinned: the copy's
    /// place in the list.
    fn copy_note(&mut self, cx: &Ctx, id: u32) -> Option<u8> {
        // A record's fields copied out (the store can't be read while it
        // is written).
        fn take(
            r: &rp_pim::store::Rec<'_>,
            buf: &mut [u8; 2600],
            at: &mut [(u8, usize, usize); 12],
        ) -> usize {
            let (mut used, mut n) = (0, 0);
            for (t, d) in r.fields() {
                if n == at.len() || used + d.len() > buf.len() {
                    break;
                }
                buf[used..used + d.len()].copy_from_slice(d);
                at[n] = (t, used, d.len());
                used += d.len();
                n += 1;
            }
            n
        }
        let cell = cx.pim?;
        let mut guard = cell.try_borrow_mut().ok()?;
        let store = guard.as_mut()?;
        let mut buf = [0u8; 2600];
        let mut at = [(0u8, 0usize, 0usize); 12];
        let mut title = [0u8; 72];
        let mut tl = 0;
        let n = {
            let r = store.get(id)?;
            for &c in b"Copy of ".iter().chain(r.text(tag::TITLE)).take(64) {
                title[tl] = c;
                tl += 1;
            }
            take(&r, &mut buf, &mut at)
        };
        let stamp = (self.now.day.max(0) as u32 * 1440 + u32::from(self.now.minute)).to_le_bytes();
        let mut f = [(0u8, &[][..]); 14];
        let mut nf = 0;
        for &(t, o, l) in &at[..n] {
            if !matches!(t, tag::TITLE | tag::PINNED | tag::CHANGED) {
                f[nf] = (t, &buf[o..o + l]);
                nf += 1;
            }
        }
        f[nf] = (tag::TITLE, &title[..tl]);
        f[nf + 1] = (tag::CHANGED, &stamp);
        if store.all(Kind::Note).count() >= NOTES {
            return None;
        }
        let copy = store.put(Kind::Note, None, &f[..nf + 2]).ok()?;
        // Its pages (text and ink), named by the copy.
        let mut kids = [0u32; doc::MAX_CHUNKS + PAGES];
        let mut nk = 0;
        for p in store.all(Kind::Ink) {
            if p.num(tag::PARENT) == Some(id) && nk < kids.len() {
                kids[nk] = p.id;
                nk += 1;
            }
        }
        let parent = copy.to_le_bytes();
        let mut whole = true;
        for &k in &kids[..nk] {
            let n = match store.get(k) {
                Some(p) => take(&p, &mut buf, &mut at),
                None => continue,
            };
            let mut f = [(0u8, &[][..]); 12];
            for (o, &(t, s, l)) in f.iter_mut().zip(&at[..n]) {
                *o = (
                    t,
                    if t == tag::PARENT {
                        &parent[..]
                    } else {
                        &buf[s..s + l]
                    },
                );
            }
            if store.put(Kind::Ink, None, &f[..n]).is_err() {
                whole = false;
                break;
            }
        }
        let place = store
            .all(Kind::Note)
            .position(|r| r.id == copy)
            .map(|k| k as u8);
        drop(guard);
        if !whole {
            // Out of room: the half copy taken back whole.
            self.delete_note(cx, copy);
            return None;
        }
        place
    }

    /// Note `id`'s field `which` set to the number `v` (or left out for
    /// `None`), the rest kept.
    fn set_num(&self, cx: &Ctx, id: u32, which: u8, v: Option<u32>) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        // Only this field changes: the store keeps every other one.
        let b = v.map(u32::to_le_bytes);
        if store
            .change(id, &[(which, b.as_ref().map_or(&[][..], |b| &b[..]))])
            .is_ok()
        {
            match which {
                tag::PINNED => did::stored(did::b(2)),
                tag::PAPER => did::stored(did::b(4)),
                _ => {}
            }
        }
    }

    fn open_id(&self) -> Option<u32> {
        match self.view {
            View::Note(i) => self
                .rows
                .get(usize::from(i))
                .copied()
                .flatten()
                .map(|r| r.id),
            View::Home => None,
        }
    }

    /// The stylus down on the open note's paper: a stroke starts in the
    /// ink block under it (or, on the blank paper below the last line, in
    /// the last block when it is ink and close, else a new block), or a
    /// tap or a drag begins.
    fn pen_down(&mut self, cx: &Ctx, id: u32, x: u16, y: u16) -> Reply {
        let rail = x >= PAPER.right() - RAIL;
        let ink_tool = matches!(self.tool, Tool::Pen | Tool::Marker | Tool::Erase);
        let target = if rail || !ink_tool {
            None
        } else {
            match self.item_at(y) {
                Some(Vis {
                    item: Item::Ink(b),
                    row,
                    ..
                }) => Some((b, row)),
                Some(_) => None,
                None if self.tool == Tool::Erase => None,
                None => match self.last {
                    // Below an ink block that ends the note: it grows
                    // there (a new note's sheet takes ink all the way to
                    // the tray, as it always has).
                    Some((Item::Ink(b), row)) => Some((b, row)),
                    // Else a new block where the note ends.
                    _ => {
                        let b = self.next_block;
                        let (line, n) = doc::ink_line(b);
                        text_op(cx, id, &doc::Edit::Insert(self.n_lines, &line[..n]))
                            .ok()
                            .map(|_| {
                                self.n_lines += 1;
                                (b, self.total_rows)
                            })
                    }
                },
            }
        };
        match target {
            Some((b, row)) => {
                self.live_block = b;
                self.live_dy = i32::from(self.row()) * (i32::from(row) - i32::from(self.scroll));
                self.inking = true;
                self.typing = false;
                self.tap = None;
                let local = self.local(x, y);
                let (p, w) = self.filt.start(local.0, local.1);
                self.live[0] = p;
                self.live_w[0] = w;
                self.live_n = 1;
                self.live_paint(cx);
            }
            None => {
                self.inking = false;
                self.tap = Some((x, y, false));
                // held still on a line, it is selected (the SELECT tool's
                // own taps need no hold)
                if self.tool != Tool::Select
                    && !rail
                    && let Some(v) = self.item_at(y)
                {
                    self.line_hold = Some((v.line, 0));
                    return Reply::Animate;
                }
            }
        }
        Reply::Redraw
    }

    /// A screen point in the stroke's block's own coordinates (inside it
    /// across, never above its top).
    fn local(&self, x: u16, y: u16) -> (i16, i16) {
        let z = 1 + i32::from(self.zoom);
        let lx = ((i32::from(x) - i32::from(INK_AT.0)) / z + i32::from(self.pan))
            .clamp(0, i32::from(INK_W) - 1);
        let ly = ((i32::from(y) - i32::from(INK_AT.1) - self.live_dy) / z).clamp(0, 32_000);
        (lx as i16, ly as i16)
    }

    /// The stylus moved on the paper: the stroke goes on (filtered), or a
    /// drag scrolls a row at a time.
    fn pen_move(&mut self, cx: &Ctx, x: u16, y: u16) -> Reply {
        if self.inking {
            if self.live_n < LIVE {
                let local = self.local(x, y);
                let (p, w) = self.filt.step(local.0, local.1);
                self.live[self.live_n] = p;
                self.live_w[self.live_n] = w;
                self.live_n += 1;
                self.live_paint(cx);
            }
            return Reply::Redraw;
        }
        let Some((x0, y0, _)) = self.tap else {
            return Reply::Nothing;
        };
        let d = i32::from(y) - i32::from(y0);
        // moved: a drag, not a hold
        if d.abs() >= 8 || (i32::from(x) - i32::from(x0)).abs() >= 8 {
            self.line_hold = None;
        }
        if d.abs() < i32::from(self.row()) {
            return Reply::Nothing;
        }
        let steps = (d / i32::from(self.row())) as i16;
        let max = self.total_rows.saturating_sub(self.view_rows()) as i32;
        let s = (i32::from(self.scroll) - i32::from(steps)).clamp(0, max.max(0)) as u16;
        self.tap = Some((
            x0,
            (i32::from(y0) + i32::from(steps) * i32::from(self.row())) as u16,
            true,
        ));
        if s == self.scroll {
            return Reply::Nothing;
        }
        self.scroll = s;
        Reply::Redraw
    }

    /// The stylus lifted off the paper: the stroke kept, or a tap placed
    /// (a tick box ticks; a line takes the caret).
    fn pen_up(&mut self, cx: &Ctx, id: u32, x: u16, y: u16) -> Reply {
        if self.inking {
            self.inking = false;
            if self.live_n > 0 && self.live_n < LIVE {
                let local = self.local(x, y);
                let last = self.live[self.live_n - 1];
                if (local.0 - last.0).abs() + (local.1 - last.1).abs() > 0 {
                    let (p, w) = self.filt.lift(local.0, local.1);
                    self.live[self.live_n] = p;
                    self.live_w[self.live_n] = w;
                    self.live_n += 1;
                }
            }
            self.end_stroke(cx, id);
            return Reply::Redraw;
        }
        self.line_hold = None;
        let Some((_, _, dragged)) = self.tap.take() else {
            return Reply::Nothing;
        };
        if dragged || x >= PAPER.right() - RAIL {
            return Reply::Nothing;
        }
        if self.tool == Tool::Select {
            self.select_at(y);
            return Reply::Redraw;
        }
        if let Some(&(_, line)) = self.checks[..self.n_checks]
            .iter()
            .find(|(r, _)| r.contains_point(x, y))
        {
            self.toggle(cx, id, line);
            return Reply::Redraw;
        }
        match self.item_at(y) {
            Some(v) if !matches!(v.item, Item::Ink(_)) => {
                self.cursor = Some(v.line);
                self.typing = true;
                self.tool = if matches!(v.item, Item::Check(_)) {
                    Tool::List
                } else {
                    Tool::Text
                };
            }
            None => {
                // Below the last line: typing goes on at the end.
                self.cursor = self
                    .n_lines
                    .checked_sub(1)
                    .filter(|&k| !matches!(self.line_item(cx, id, k), Some(Item::Ink(_))));
                if self.cursor.is_none() {
                    self.cursor = None;
                }
                self.typing = true;
                self.tool = Tool::Text;
            }
            Some(_) => return Reply::Nothing,
        }
        Reply::Redraw
    }

    /// A file step begun: note `id` exported as `fmt` (each ink block with
    /// strokes, one file each, for SVG and PNG).
    fn export(&mut self, cx: &Ctx, id: u32, fmt: export::Format) {
        let left = match fmt {
            export::Format::Svg | export::Format::Png => {
                let m = cx
                    .pim
                    .and_then(|c| c.try_borrow().ok())
                    .and_then(|g| g.as_ref().map(|s| export::inked_blocks(s, id)))
                    .unwrap_or(0);
                if m == 0 {
                    self.said = b"NO INK TO EXPORT";
                    return;
                }
                m
            }
            _ => 1,
        };
        self.next_file(cx, id, fmt, left);
    }

    /// The next file of an export: its length counted, the shell asked to
    /// write it.
    fn next_file(&mut self, cx: &Ctx, id: u32, fmt: export::Format, left: u128) {
        let ink = matches!(fmt, export::Format::Svg | export::Format::Png);
        let block = if ink { left.trailing_zeros() as u8 } else { 0 };
        let mut count = export::Count::default();
        let mut title = Text::<64>::EMPTY;
        if let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok())
            && let Some(store) = g.as_ref()
        {
            title = Text::of(store.get(id).map_or(&[][..], |r| r.text(tag::TITLE)));
            match fmt {
                export::Format::Svg => export::svg(store, id, block, &mut count),
                export::Format::Png => export::png(store, id, block, &mut self.png, &mut count),
                export::Format::Rtf => export::rtf(store, id, title.get(), &mut count),
                _ => export::text(store, id, title.get(), fmt, &mut count),
            }
        }
        let mut name = [0u8; 64];
        let n = export::file_name(title.get(), if ink { block + 1 } else { 0 }, fmt, &mut name);
        self.job = Job::Write {
            id,
            fmt,
            block,
            left: left & !(1u128 << block),
        };
        self.asking = Some(card_q(b"CARDPUT", count.0 as u32, &[&name[..n]]));
        self.said = b"SAVING...";
    }

    /// An import's piece: its lines put at the note's end as they come; a
    /// damaged file taken back out whole and named.
    fn import_piece(&mut self, cx: &Ctx, off: u32, total: u32, bytes: &[u8]) -> Reply {
        let Job::Read { id, put, file, .. } = self.job else {
            return Reply::Nothing;
        };
        let mut put = put;
        let fail = |me: &mut Self, put: u32, d: import::Damage| {
            for _ in 0..put {
                let _ = text_op(cx, id, &doc::Edit::DropLast);
            }
            me.job = Job::None;
            me.said = d.says();
            me.menu = false;
            me.menu_row = 0;
        };
        if off == 0 {
            if total > import::MAX_FILE {
                fail(self, 0, import::Damage::TooBig(total));
                return Reply::Redraw;
            }
            self.reader = import::Reader::new();
        }
        let mut sink = |l: &[u8]| -> Result<(), import::Damage> {
            text_op(cx, id, &doc::Edit::Push(l)).map_err(|_| import::Damage::NoRoom)?;
            put += 1;
            Ok(())
        };
        let mut r = self.reader.feed(bytes, &mut sink);
        let end = off as usize + bytes.len() >= total as usize;
        if r.is_ok() && end {
            r = self.reader.finish(&mut sink);
        }
        match r {
            Err(d) => fail(self, put, d),
            Ok(()) if end => {
                self.job = Job::None;
                self.said = b"IMPORTED";
                did::stored(did::b(8));
                did::stored(did::w(22));
                self.menu = false;
                self.menu_row = 0;
                self.follow = true;
                self.cursor = None;
            }
            Ok(()) => {
                // The next piece, from where this one ended.
                let at = off + bytes.len() as u32;
                self.job = Job::Read { id, put, file, at };
                self.asking = Some(card_q(
                    b"CARDFILE",
                    u32::from(file),
                    &[b"txt", &Digits::of(at)],
                ));
            }
        }
        Reply::Redraw
    }

    /// The suggestions for the word before the caret, and whether the next
    /// letter starts a sentence, from the caret's line.
    fn suggest_now(&mut self, cx: &Ctx, id: u32) {
        self.sugg_n = [0; 3];
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        self.suggest_in(store, id);
    }

    /// [`Self::suggest_now`] from the store itself (the previews': the
    /// shell draws the strip before the program's frame).
    pub fn suggest_in(&mut self, store: &rp_pim::store::Store<'_>, id: u32) {
        self.sugg_stale = false;
        if self.learned_at != Some(store.changes()) {
            // The user's own words, counted from every note.
            self.learned.clear();
            let dict = words::Dict::default_lang();
            for r in store.all(Kind::Note) {
                doc::for_lines(store, r.id, &mut |_, l| {
                    self.learned.count_in(l, dict.as_ref());
                    true
                });
            }
            self.learned_at = Some(store.changes());
        }
        // The caret's line's end: the word being typed and its sentence.
        let mut b = [0u8; 64];
        let (n, whole) = self
            .cursor
            .and_then(|k| doc::line_tail(store, id, k, &mut b))
            .unwrap_or((0, true));
        let line = &b[..n];
        self.caps_next = if whole || line.iter().any(|&c| c != b' ') {
            words::sentence_starts(line) && (whole || line.trim_ascii_end().len() < n)
        } else {
            false
        };
        let start = line
            .iter()
            .rposition(|c| !(c.is_ascii_alphabetic() || *c == b'\''))
            .map_or(0, |i| i + 1);
        let word = &line[start..];
        let dict = words::Dict::default_lang();
        self.sugg_n = words::suggest(word, dict.as_ref(), &self.learned, &mut self.sugg);
        // "today" or "date" (three letters on) offers the day first, "now"
        // or "time" the time (Windows Mobile's Insert Date, where the
        // typing is: no menu to open).
        let low = |w: &[u8], of: &[u8]| {
            w.len() <= of.len() && w.iter().zip(of).all(|(a, b)| a.to_ascii_lowercase() == *b)
        };
        let day = word.len() >= 3 && (low(word, b"today") || low(word, b"date"));
        let time = (word.len() >= 3 && low(word, b"time")) || word.eq_ignore_ascii_case(b"now");
        self.when_n = if day || time {
            let mut w = [0u8; 40];
            let n = self.when_words(time, &mut w);
            self.when = w;
            n
        } else {
            0
        };
    }

    /// Note `id` left: its time kept if anything changed while it was
    /// open.
    fn stamp(&mut self, cx: &Ctx, id: u32) {
        let Some(was) = self.open_changes.take() else {
            return;
        };
        let Some(cell) = cx.pim else { return };
        let Ok(mut g) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = g.as_mut() else { return };
        if store.changes() != was && store.get(id).is_some() {
            let t = self.now.day.max(0) as u32 * 1440 + u32::from(self.now.minute);
            let _ = store.change(id, &[(tag::CHANGED, &t.to_le_bytes())]);
        }
    }

    /// Suggestion `k` taken: the word being typed finished with it and a
    /// space (the day or time offered: put in its place).
    fn take_suggestion(&mut self, cx: &Ctx, id: u32, k: usize) {
        let Some(line) = self.cursor else { return };
        if k == 0 && self.when_n > 0 {
            let mut b = [0u8; 64];
            let len = cx
                .pim
                .and_then(|c| c.try_borrow().ok())
                .and_then(|g| g.as_ref().and_then(|s| doc::line_tail(s, id, line, &mut b)))
                .map_or(0, |t| t.0);
            let start = b[..len]
                .iter()
                .rposition(|c| !c.is_ascii_alphabetic())
                .map_or(0, |i| i + 1);
            for _ in start..len {
                let _ = text_op(cx, id, &doc::Edit::Pop(line));
            }
            let mut w = [0u8; 41];
            w[..self.when_n].copy_from_slice(&self.when[..self.when_n]);
            w[self.when_n] = b' ';
            let _ = append(cx, id, line, &w[..=self.when_n]);
            self.when_n = 0;
            did::stored(did::w(9));
            return;
        }
        let k = if self.when_n > 0 { k - 1 } else { k };
        let Some(&n) = self.sugg_n.get(k) else { return };
        if n == 0 {
            return;
        }
        let mut b = [0u8; 64];
        let Some((len, _)) = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| g.as_ref().and_then(|s| doc::line_tail(s, id, line, &mut b)))
        else {
            return;
        };
        let start = b[..len]
            .iter()
            .rposition(|c| !(c.is_ascii_alphabetic() || *c == b'\''))
            .map_or(0, |i| i + 1);
        let typed = len - start;
        did::did(did::b(11));
        let word = self.sugg[k];
        if n > typed {
            let mut rest = [0u8; words::WORD_MAX + 1];
            rest[..n - typed].copy_from_slice(&word[typed..n]);
            rest[n - typed] = b' ';
            // The word's own capitals: what was typed is replaced as is.
            let _ = append(cx, id, line, &rest[..n - typed + 1]);
        }
    }
}

/// `bytes` put at the end of line `k` of note `id` (an empty note's first
/// line made).
fn append(cx: &Ctx, id: u32, k: usize, bytes: &[u8]) -> bool {
    match text_op(cx, id, &doc::Edit::Append(k, bytes)) {
        Ok(_) => true,
        Err(doc::Refused::NoLine) => text_op(cx, id, &doc::Edit::Insert(k, bytes)).is_ok(),
        Err(_) => false,
    }
}

/// A packed stroke's most bytes: its head and extension, 254 steps and a
/// width nibble a point.
const STROKE_MAX: usize = 7 + 2 * 254 + 128;

/// Notes as it first opens (the program's entry and the PC's model).
#[must_use]
pub fn opened(_today: i32) -> Notes {
    Notes::new(&[])
}

/// Notes opened for `intent`: [`rp_app::INTENT_NEW`] (the Today screen's
/// Note button) starts a new note, ready for the pen, on its first frame.
#[must_use]
pub fn opened_for(today: i32, intent: u8) -> Notes {
    let mut n = opened(today);
    n.start_new = intent == rp_app::INTENT_NEW;
    n
}

/// [`opened_for`] made straight into the program's slot (no 11 KB value on
/// the stack: [`Notes::new_in`]).
pub fn opened_in(slot: &mut core::mem::MaybeUninit<Notes>, _today: i32, intent: u8) -> &mut Notes {
    let n = Notes::new_in(slot);
    n.start_new = intent == rp_app::INTENT_NEW;
    // Settings' YOUR APPS: straight to its settings page (R775)
    if intent == rp_app::INTENT_SETTINGS {
        n.show_settings();
    }
    if intent == rp_app::INTENT_FILE {
        n.start_with_file();
    }
    n
}

impl Notes {
    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`], R775); Back leaves it for the app.
    pub fn show_settings(&mut self) {
        self.set_focus = None;
        self.page = Some(menu::Pick::Settings);
    }
}

impl Notes {
    /// Text file `file` of the card's list read into note `id`.
    fn read_file(&mut self, id: u32, file: u8) {
        self.job = Job::Read {
            id,
            put: 0,
            file,
            at: 0,
        };
        self.asking = Some(card_q(b"CARDFILE", u32::from(file), &[b"txt", b"0"]));
        self.said = b"IMPORTING...";
    }

    /// A new note, File Explorer's text file read into it, at the next
    /// frame ([`rp_app::INTENT_FILE`]).
    pub fn start_with_file(&mut self) {
        self.page = None;
        (self.start_new, self.start_file) = (true, true);
    }
}

impl Program for Notes {
    /// Kept warm (R779 M5b): a plain opening carries on where it was; a
    /// new note (Today's) and Settings' YOUR APPS as a fresh opening does
    /// them (the new note made at the next frame, [`Program::draw`]).
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => true,
            rp_app::INTENT_NEW => {
                self.page = None;
                self.start_new = true;
                true
            }
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            rp_app::INTENT_FILE => {
                self.start_with_file();
                true
            }
            _ => false,
        }
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        Some(rp_app::kit::tint::NOTES)
    }

    fn title(&self) -> &'static str {
        "Notes"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.view {
            View::Home if self.several.on() => self.several.softkeys(),
            View::Home => ("Back", "New"),
            _ if self.page.is_some() => ("Back", ""),
            View::Note(_) => ("Back", ""),
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.now = cx.now;
        self.us = cx.us;
        self.clock12 = cx.clock12;
        if core::mem::take(&mut self.start_new)
            && let Some(k) = self.new_note(cx)
        {
            self.view = View::Note(k);
            self.opened();
        }
        self.refresh(cx);
        self.find(cx);
        if core::mem::take(&mut self.start_file)
            && let Some(id) = self.open_id()
        {
            self.read_file(id, rp_app::door::HANDED);
        }
        if let Some(id) = self.open_id() {
            if self.open_changes.is_none() {
                self.open_changes = cx
                    .pim
                    .and_then(|c| c.try_borrow().ok())
                    .and_then(|g| g.as_ref().map(rp_pim::store::Store::changes));
            }
            self.layout(cx, id);
            if self.sugg_stale && self.typing {
                self.suggest_now(cx, id);
            }
        }
        self.paint(cx);
        if self.view != View::Home {
            self.several.end();
        }
        self.several.ready(cx, 24);
        if !self.prefs_read {
            self.prefs_read = true;
            menu::load(cx, b"Notes", &mut self.prefs);
        }
        match self.page {
            Some(menu::Pick::About) => {
                return menu::about(
                    f,
                    cx,
                    b"Notes",
                    tint::NOTES,
                    &[
                        b"Notes, version 2 (notes-rule0.md)",
                        b"Ink kept as strokes; export as text, Markdown, SVG, PNG",
                    ],
                );
            }
            Some(_) => {
                return menu::settings_page(
                    f,
                    cx,
                    b"Notes",
                    tint::NOTES,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            None => {}
        }
        match self.view {
            View::Home if self.folders => {
                self.folders_page(f, cx);
                let hits = self.folder_hits;
                self.focus
                    .ring(f, hits[..self.n_folder_hits].iter().map(|h| h.0));
                return;
            }
            View::Home => self.home(f, cx),
            View::Note(i) => {
                self.note(f, cx, i);
                let (t, n) = self.note_targets();
                self.focus.ring(f, t[..n].iter().copied());
            }
        }
        if !self.typing && self.naming.is_none() {
            self.more.key(f, cx);
            if self.on_more && !self.more.is_open() {
                kit::focus_ring(f, menu::MORE);
            }
            let mut pin = [0u8; 24];
            let actions = self.more_actions(&mut pin);
            self.more
                .draw(f, cx, &actions[..self.n_more_actions()], b"Notes");
        }
    }

    fn quick(&self) -> bool {
        self.home_scroll.moving() || self.files_scroll.moving()
    }

    fn written_on(&self) -> bool {
        matches!(self.view, View::Note(_))
            && matches!(self.tool, Tool::Pen | Tool::Marker | Tool::Erase)
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        if self.page.is_some() {
            return self.settings_event(e, cx);
        }
        if self.naming.is_some()
            && let Some(r) = self.naming_event(e, cx)
        {
            return r;
        }
        if self.folders && self.view == View::Home {
            return self.folders_event(e, cx);
        }
        // A note's title or folder named by a tap (the pen never writes
        // there: the ink starts under the title). Never under the open
        // three-dot menu: zoomed, the band's keys took its Delete (R689).
        if let (View::Note(_), false) = (self.view, self.menu || self.more.is_open()) {
            match e {
                Event::PenDown { x, y } | Event::PenMove { x, y }
                    if TITLE_LINE.contains_point(x, y)
                        || FOLDER_KEY.contains_point(x, y)
                        || ZOOM_KEY.contains_point(x, y) =>
                {
                    return Reply::Nothing;
                }
                Event::PenUp { x, y } if ZOOM_KEY.contains_point(x, y) => {
                    self.zoom = !self.zoom;
                    did::did(did::w(6));
                    self.pan = 0;
                    self.follow = self.typing;
                    return Reply::Redraw;
                }
                // Zoomed, the band under the rows slides the sheet.
                Event::PenDown { x, y } | Event::PenMove { x, y }
                    if self.zoom && !self.typing && self.pan_band().contains_point(x, y) =>
                {
                    return Reply::Nothing;
                }
                Event::PenUp { x, y }
                    if self.zoom
                        && !self.typing
                        && !self.inking
                        && self.pan_band().contains_point(x, y) =>
                {
                    self.tap = None;
                    self.pan = if self.pan_key(0).contains_point(x, y) {
                        self.pan.saturating_sub(PAN_STEP)
                    } else {
                        (self.pan + PAN_STEP).min(INK_W / 2)
                    };
                    return Reply::Redraw;
                }
                Event::PenUp { x, y } if TITLE_LINE.contains_point(x, y) => {
                    return self.start_naming(Naming::Title, cx);
                }
                Event::PenUp { x, y } if FOLDER_KEY.contains_point(x, y) => {
                    return self.start_naming(Naming::Folder, cx);
                }
                _ => {}
            }
        }
        if !self.typing {
            // The home screen's D-pad: up from the first card reaches the
            // key, down goes back, the centre opens it.
            if self.on_more && !self.more.is_open() {
                match e {
                    Event::Key(Key::Enter) => {
                        self.more.open();
                        return Reply::Redraw;
                    }
                    Event::Key(Key::Down) => {
                        self.on_more = false;
                        return Reply::Redraw;
                    }
                    Event::Key(Key::Up) => {
                        self.on_more = false;
                        self.keys = false;
                        return Reply::Redraw;
                    }
                    _ => self.on_more = false,
                }
            }
            match self.more.event(e) {
                menu::Answer::Not => {}
                menu::Answer::Nothing => return Reply::Nothing,
                menu::Answer::Redraw => return Reply::Redraw,
                menu::Answer::Picked(p) => return self.picked(p, cx),
            }
        }
        let id = self.open_id();
        // The stylus takes over from the D-pad (the centre key's tap is
        // a lift only).
        if matches!(e, Event::PenDown { .. }) {
            self.focus.clear();
        }
        // The D-pad in an open note (R203): the arrows walk what a stylus
        // can tap that is not writing (the tools, the colour wells, the
        // sizes, a list's tick boxes; the menu's keys while it is up), the
        // centre taps it. Windows Mobile's Notes has no keys in a note
        // but the softkeys.
        if let (Event::Key(k), View::Note(_)) = (e, self.view) {
            let (t, n) = self.note_targets();
            // The first arrow lands on the writing tools, not the
            // three-dot key above the paper (up from them reaches it).
            let first = self.focus.rect().is_none();
            let walk = t[..n].iter().copied().filter(|&r| {
                !(first && (r == menu::MORE || r == TITLE_LINE || r == FOLDER_KEY || r == ZOOM_KEY))
            });
            if self.focus.step(k, walk) {
                return Reply::Redraw;
            }
            if k == Key::Enter
                && let Some(r) = self.focus.rect()
                && t[..n].contains(&r)
                && let Some((x, y)) = self.focus.point()
            {
                return self.event(Event::PenUp { x, y }, cx);
            }
        }
        let was = self.open_id();
        let reply = self.event_in(e, cx, id);
        // A note left changed: its time kept (one write as it is left,
        // never one a keystroke: the text's chunks are what an edit
        // writes).
        if let (Some(left), None) = (was, self.open_id()) {
            self.stamp(cx, left);
        }
        // What typing changed: the suggestions and the next capital.
        if let (Some(id), true) = (self.open_id(), self.typing)
            && matches!(
                e,
                Event::Char(_)
                    | Event::Delete
                    | Event::Done
                    | Event::Suggestion(_)
                    | Event::PenUp { .. }
            )
        {
            self.suggest_now(cx, id);
        }
        reply
    }

    fn keyboard(&self) -> Option<Field> {
        if self.naming.is_some() {
            return Some(Field::Name);
        }
        match self.view {
            View::Home if self.searching => Some(Field::Line),
            View::Note(_) if self.typing => Some(Field::Sentence),
            _ => None,
        }
    }

    fn suggestions(&self) -> [&[u8]; 3] {
        if matches!(self.naming, Some(Naming::Folder | Naming::Rename(_))) {
            return self.folder_suggestions();
        }
        if !self.typing {
            return [&[], &[], &[]];
        }
        if self.when_n > 0 {
            return [
                &self.when[..self.when_n],
                &self.sugg[0][..self.sugg_n[0]],
                &self.sugg[1][..self.sugg_n[1]],
            ];
        }
        [
            &self.sugg[0][..self.sugg_n[0]],
            &self.sugg[1][..self.sugg_n[1]],
            &self.sugg[2][..self.sugg_n[2]],
        ]
    }

    fn caps(&self) -> Option<bool> {
        (self.typing && matches!(self.view, View::Note(_))).then_some(self.caps_next)
    }

    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        self.asking.take()
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        let Job::Write { id, fmt, block, .. } = self.job else {
            return 0;
        };
        let Some(g) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return 0;
        };
        let Some(store) = g.as_ref() else { return 0 };
        let mut w = export::Window::new(at, out);
        let mut title = [0u8; 64];
        let tn = store.get(id).map_or(0, |r| {
            let t = r.text(tag::TITLE);
            let n = t.len().min(64);
            title[..n].copy_from_slice(&t[..n]);
            n
        });
        match fmt {
            export::Format::Svg => export::svg(store, id, block, &mut w),
            export::Format::Png => export::png(store, id, block, &mut self.png, &mut w),
            export::Format::Rtf => export::rtf(store, id, &title[..tn], &mut w),
            _ => export::text(store, id, &title[..tn], fmt, &mut w),
        }
        w.got
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        match (ok, self.job) {
            (false, Job::Write { .. }) => {
                self.job = Job::None;
                self.said = not_saved(body);
                Reply::Redraw
            }
            (false, Job::Read { id, put, at, .. }) => {
                // What was put in so far taken back out.
                for _ in 0..put {
                    let _ = text_op(cx, id, &doc::Edit::DropLast);
                }
                self.job = Job::None;
                self.said = if at == 0 && body == b"no card" {
                    b"NOT IMPORTED: NO CARD"
                } else {
                    b"NOT IMPORTED: UNREADABLE"
                };
                Reply::Redraw
            }
            (_, Job::List) => {
                self.n_files = 0;
                // "n|name" lines (none if the card isn't there).
                for l in body.split(|&c| c == b'\n').filter(|_| ok) {
                    let Some(bar) = l.iter().position(|&c| c == b'|') else {
                        continue;
                    };
                    let no = core::str::from_utf8(&l[..bar])
                        .ok()
                        .and_then(|t| t.parse::<u8>().ok());
                    if let Some(no) = no
                        && self.n_files < self.files.len()
                    {
                        self.files[self.n_files] = Text::of(&l[bar + 1..]);
                        self.file_no[self.n_files] = no;
                        self.n_files += 1;
                    }
                }
                self.job = Job::None;
                Reply::Redraw
            }
            (true, Job::Write { id, fmt, left, .. }) => {
                if left != 0 {
                    self.next_file(cx, id, fmt, left);
                } else {
                    self.job = Job::None;
                    self.said = b"SAVED IN RETROPANE ON THE CARD";
                    did::did(did::b(8));
                    did::did(did::w(22));
                    if matches!(fmt, export::Format::Text | export::Format::Rtf) {
                        did::did(did::w(20));
                    }
                }
                Reply::Redraw
            }
            (true, Job::Read { at, .. }) => {
                // The file's size, then its bytes from `at`.
                let Some((size, bytes)) = body.split_first_chunk::<4>() else {
                    return self.net_answer(false, b"", cx);
                };
                let total = u32::from_le_bytes(*size);
                if bytes.is_empty() && at < total {
                    // The file shrank under the read: said, not waited on.
                    return self.net_answer(false, b"", cx);
                }
                self.import_piece(cx, at, total, bytes)
            }
            _ => Reply::Nothing,
        }
    }
}

/// A card question: `what`, then `n` and the words after it.
fn card_q(what: &'static [u8], n: u32, rest: &[&[u8]]) -> rp_app::NetAsk {
    let mut b = [0u8; 64];
    let d = Digits::of(n);
    let mut k = d.len();
    b[..k].copy_from_slice(&d);
    for w in rest {
        let w = &w[..w.len().min(b.len().saturating_sub(k + 1))];
        if k < b.len() {
            b[k] = b' ';
            b[k + 1..k + 1 + w.len()].copy_from_slice(w);
            k += 1 + w.len();
        }
    }
    rp_app::NetAsk {
        what,
        arg: Text::of(&b[..k]),
    }
}

/// What the tray says when the card refused a save (its reason, from
/// `rp_today::cardfiles`).
fn not_saved(why: &[u8]) -> &'static [u8] {
    match why {
        b"no card" | b"the card not readable" => b"NOT SAVED: NO CARD",
        b"the card is full" => b"NOT SAVED: THE CARD IS FULL",
        b"too big to write" => b"NOT SAVED: TOO LARGE",
        b"the app's file was short" => b"NOT SAVED: THE NOTE CHANGED",
        _ => b"NOT SAVED: THE CARD REFUSED IT",
    }
}

/// A number's decimal digits, without a heap.
struct Digits {
    b: [u8; 10],
    n: usize,
}

impl Digits {
    fn of(mut v: u32) -> Self {
        let mut b = [0u8; 10];
        let mut n = 0;
        loop {
            b[9 - n] = b'0' + (v % 10) as u8;
            n += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        Self { b, n }
    }
}

impl core::ops::Deref for Digits {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.b[10 - self.n..]
    }
}

impl Notes {
    /// The events, past the D-pad's walk.
    #[allow(clippy::too_many_lines)]
    fn event_in(&mut self, e: Event, cx: &Ctx, id: Option<u32>) -> Reply {
        // The import list follows the stylus and flies on (R414); a still
        // tap takes a file below.
        if self.menu && self.menu_row == 2 && matches!(self.view, View::Note(_)) {
            match self.files_scroll.event(e, FILES_VIEW, cx.ms) {
                rp_app::scroll::Answer::Moved => {
                    return if self.files_scroll.moving() {
                        Reply::Animate
                    } else {
                        Reply::Redraw
                    };
                }
                rp_app::scroll::Answer::Nothing => return Reply::Nothing,
                _ => {}
            }
        }
        match (e, self.view) {
            // Choosing: Cancel, or those chosen deleted (it asks once more).
            (Event::Key(Key::SoftLeft), View::Home) if self.several.on() => {
                self.several.end();
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Home) if self.several.on() => {
                if self.several.delete() {
                    let mut several = core::mem::take(&mut self.several);
                    for &id in several.ids() {
                        self.delete_note(cx, id);
                    }
                    several.end();
                    self.several = several;
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::Home) if !self.folder.is_empty() => {
                self.folder = Text::EMPTY;
                self.first_page();
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::Home) => Reply::Close,
            (Event::Key(Key::SoftLeft), _) => {
                if self.menu {
                    if self.menu_row != 0 {
                        self.menu_row = 0;
                    } else {
                        self.menu = false;
                    }
                } else if self.typing {
                    self.typing = false;
                } else {
                    self.view = View::Home;
                    // The home's Import made a note and nothing came into
                    // it: it goes, so a cancelled import leaves no blank.
                    if let Some(id) = self.import_note.take()
                        && untouched(cx, id)
                    {
                        self.delete_note(cx, id);
                    }
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Note(_)) => Reply::Nothing,
            // A file to import, from the list over the paper.
            (Event::PenUp { x, y }, View::Note(_))
                if self.menu
                    && self.menu_row == 2
                    && FILES_VIEW.contains_point(x, y)
                    && !STRIP.contains_point(x, y) =>
            {
                let k = usize::try_from(
                    (i32::from(y - FILES_VIEW.y) + self.files_scroll.offset()) / 40,
                )
                .unwrap_or(usize::MAX);
                if let (Some(id), true) = (id, k < self.n_files) {
                    self.read_file(id, self.file_no[k]);
                    self.menu = false;
                    self.menu_row = 0;
                }
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Note(i)) if self.menu && STRIP.contains_point(x, y) => {
                let Some(row) = self.rows.get(usize::from(i)).copied().flatten() else {
                    return Reply::Nothing;
                };
                let words = self.menu_words(&row);
                let n = words.iter().filter(|w| !w.is_empty()).count() as u16;
                let Some(k) = (0..n).find(|&k| menu_key(k, n).contains_point(x, y)) else {
                    return Reply::Nothing;
                };
                match (self.menu_row, k) {
                    (1, 0..=4) => {
                        let fmt = [
                            export::Format::Text,
                            export::Format::Markdown,
                            export::Format::Svg,
                            export::Format::Png,
                            export::Format::Rtf,
                        ][usize::from(k)];
                        self.export(cx, row.id, fmt);
                        self.menu = false;
                        self.menu_row = 0;
                    }
                    (2, 1) => {
                        self.file_page =
                            (self.file_page + 1) % self.n_files.div_ceil(FILE_ROWS).max(1);
                    }
                    (2, _) => self.menu_row = 0,
                    (_, 0) => self.set_num(cx, row.id, tag::PINNED, (!row.pinned).then_some(1)),
                    (_, 1) => {
                        let c = kit::IDENTITY
                            .iter()
                            .position(|&x| x == row.colour)
                            .unwrap_or(1);
                        self.set_num(cx, row.id, tag::COLOUR, Some(((c + 1) % 8) as u32));
                    }
                    (_, 2) => {
                        self.set_num(cx, row.id, tag::PAPER, Some(u32::from((row.paper + 1) % 3)))
                    }
                    (_, 3) => self.menu_row = 1,
                    (_, 4) => {
                        self.menu_row = 2;
                        self.n_files = 0;
                        self.file_page = 0;
                        self.job = Job::List;
                        self.asking = Some(rp_app::NetAsk {
                            what: b"CARDFILES",
                            arg: Text::of(b"txt"),
                        });
                    }
                    _ if self.confirm_delete => {
                        self.delete_note(cx, row.id);
                        self.menu = false;
                        self.confirm_delete = false;
                        self.view = View::Home;
                    }
                    _ => self.confirm_delete = true,
                }
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Home) if SEARCH.contains_point(x, y) => {
                self.searching = true;
                Reply::Redraw
            }
            // The stylus down on a sheet: held half a second, Delete is
            // offered for that note (2026-11-15; Windows Mobile's
            // tap-and-hold menu, ours one key on the sheet itself). The
            // sheets follow the stylus and fly on (R414); a drag is no
            // hold.
            (Event::PenMove { .. }, View::Home)
                if self.home_scroll.event(e, self.home_view, cx.ms)
                    == rp_app::scroll::Answer::Moved =>
            {
                self.hold = None;
                if self.home_scroll.moving() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                }
            }
            (Event::Tick, View::Home) if self.home_scroll.moving() => {
                let _ = self.home_scroll.event(e, self.home_view, cx.ms);
                Reply::Animate
            }
            (Event::PenUp { .. }, View::Home)
                if self.home_scroll.event(e, self.home_view, cx.ms)
                    == rp_app::scroll::Answer::Moved =>
            {
                self.down_y = None;
                self.hold = None;
                if self.home_scroll.moving() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                }
            }
            (Event::PenDown { x, y }, View::Home) => {
                let _ = self.home_scroll.event(e, self.home_view, cx.ms);
                self.down_y = Some(y);
                self.hold = self.cards[..self.n_cards]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                    .map(|c| (c.1, 0))
                    .filter(|_| !self.several.on());
                if self.hold.is_some() && self.ask.is_none() {
                    Reply::Animate
                } else {
                    Reply::Nothing
                }
            }
            (Event::PenMove { y, .. }, View::Home) => {
                // A drag is no hold.
                if self.down_y.is_some_and(|y0| y0.abs_diff(y) > 8) {
                    self.hold = None;
                }
                Reply::Nothing
            }
            (Event::Tick, View::Home) => match self.hold {
                Some((place, t)) if t + 1 >= HOLD_TICKS => {
                    self.hold = None;
                    self.ask = Some(place);
                    self.ask_held = true;
                    Reply::Redraw
                }
                Some((place, t)) => {
                    self.hold = Some((place, t + 1));
                    Reply::Animate
                }
                None => Reply::Nothing,
            },
            // The lift that ends the hold leaves the question up; the next
            // tap answers it: on its key the note goes, anywhere else it
            // stays.
            (Event::PenUp { .. }, View::Home) if self.ask_held => {
                self.ask_held = false;
                self.down_y = None;
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Home) if self.ask.is_some() => {
                self.down_y = None;
                self.hold = None;
                let place = self.ask.take();
                if let Some(id) = place
                    .and_then(|p| self.rows.get(usize::from(p))?.as_ref())
                    .map(|r| r.id)
                {
                    if self.ask_key.contains_point(x, y) {
                        self.delete_note(cx, id);
                    } else if self.several_key.contains_point(x, y) {
                        self.several.start(Some(id));
                    }
                }
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Home) if kit::FOOT.contains_point(x, y) => {
                self.down_y = None;
                if let Some(i) = (0..FILTERS.len())
                    .find(|&i| kit::foot_tab(FILTERS.len(), i).contains_point(x, y))
                {
                    self.filter = i as u8;
                    self.first_page();
                }
                Reply::Redraw
            }
            // The D-pad: left and right step the filters, up and down the
            // notes (turning the page at its ends), the centre opens.
            (Event::Key(k @ (Key::Left | Key::Right)), View::Home) => {
                let n = FILTERS.len() as u8;
                self.filter = (self.filter + if k == Key::Right { 1 } else { n - 1 }) % n;
                self.first_page();
                Reply::Redraw
            }
            (Event::Key(k @ (Key::Up | Key::Down)), View::Home) => {
                // No sheets to choose (an empty list or filter): up is the
                // three-dot key at once and down has nothing (the first
                // arrow chose a sheet that wasn't there, and the screen
                // didn't change: R775's conformance check).
                if self.next == 0 && !self.on_more {
                    if k == Key::Down {
                        return Reply::Nothing;
                    }
                    self.on_more = true;
                    self.keys = false;
                    return Reply::Redraw;
                }
                if !self.keys {
                    self.keys = true;
                    self.sel = self.first;
                } else if k == Key::Down {
                    if self.sel + 1 < self.next {
                        self.sel += 1;
                    } else {
                        return Reply::Nothing;
                    }
                } else if self.sel > 0 {
                    self.sel -= 1;
                } else {
                    // Nothing higher: the three-dot key (R412), then the
                    // shell's Start.
                    self.on_more = true;
                    self.keys = false;
                }
                // The chosen sheet brought into view (R414).
                if let Some(&(t, h)) = self.home_at.get(usize::from(self.sel)) {
                    // whole over the more-below key, or it isn't drawn: the
                    // window as shown, which ends on a whole tile
                    let shown = rp_app::scroll::whole_tiles(self.home_view).h;
                    self.home_scroll.show(t, i32::from(h), i32::from(shown));
                }
                Reply::Redraw
            }
            (Event::Key(Key::Enter), View::Home) => {
                let (order, no) = self.order();
                if !self.keys || usize::from(self.sel) >= no {
                    self.keys = true;
                    return Reply::Redraw;
                }
                self.take_or_open(order[usize::from(self.sel)]);
                Reply::Redraw
            }
            (Event::Char(c), View::Home) if self.searching => {
                rp_app::words::put(&mut self.query, &mut self.query_n, c);
                self.first_page();
                Reply::Redraw
            }
            (Event::Delete, View::Home) if self.searching => {
                rp_app::words::rub(&self.query, &mut self.query_n);
                self.first_page();
                Reply::Redraw
            }
            (Event::Done, View::Home) if self.searching => {
                self.searching = false;
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Home) => {
                if let Some(k) = self.new_note(cx) {
                    self.view = View::Note(k);
                    self.opened();
                }
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Home) => {
                self.hold = None;
                // A card opens its note.
                match self.cards[..self.n_cards]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                {
                    Some(&(_, k)) => {
                        self.take_or_open(k);
                        Reply::Redraw
                    }
                    None => Reply::Nothing,
                }
            }
            // A held line: selected once the hold is long enough.
            (Event::Tick, View::Note(_)) if self.line_hold.is_some() => match self.line_hold {
                Some((line, t)) if t + 1 >= HOLD_TICKS => {
                    self.line_hold = None;
                    // the lift that ends the hold is no tap
                    if let Some(t) = self.tap.as_mut() {
                        t.2 = true;
                    }
                    self.tool = Tool::Select;
                    self.typing = false;
                    self.lines_on = Some((line, line));
                    Reply::Redraw
                }
                Some((line, t)) => {
                    self.line_hold = Some((line, t + 1));
                    Reply::Animate
                }
                None => Reply::Nothing,
            },
            // The SELECT tool's keys: all, cut, copy, paste.
            (Event::PenUp { x, y }, View::Note(_))
                if self.tool == Tool::Select
                    && TRAY.contains_point(x, y)
                    && y < STRIP.y
                    && !self.menu =>
            {
                if let (Some(id), Some(k)) =
                    (id, (0..4u16).find(|&k| edit_key(k).contains_point(x, y)))
                {
                    self.edit_key(cx, id, k);
                }
                Reply::Redraw
            }
            // The D-pad's centre on a line (the SELECT tool): as a tap.
            (Event::PenUp { x, y }, View::Note(_))
                if self.tool == Tool::Select
                    && self.tap.is_none()
                    && !self.inking
                    && !self.menu
                    && PAPER.contains_point(x, y)
                    && x < PAPER.right() - RAIL
                    && (TOP..TOP + self.view_rows() * self.row()).contains(&y) =>
            {
                self.select_at(y);
                Reply::Redraw
            }
            // The palette: a colour well (the pen takes it), a size.
            (Event::PenUp { x, y }, View::Note(_))
                if TRAY.contains_point(x, y) && y < STRIP.y && !self.menu =>
            {
                if let Some(i) = (0..6u16).find(|&i| {
                    let r = well(i);
                    Rect::new(r.x - 4, r.y - 6, 48, 52).contains_point(x, y)
                }) {
                    // The marker takes the colour and stays the marker;
                    // any other tool gives way to the pen in it.
                    if self.tool == Tool::Marker {
                        self.marker_hue = Some(i as u8);
                    } else {
                        self.pen = i as u8;
                        if self.tool != Tool::Pen {
                            self.tool = Tool::Pen;
                            self.typing = false;
                        }
                    }
                } else if let Some(i) = (0..3u16).find(|&i| size_key(i).contains_point(x, y)) {
                    self.size = i as u8;
                }
                Reply::Redraw
            }
            // The tool strip.
            (Event::PenUp { x, y }, View::Note(_)) if STRIP.contains_point(x, y) => {
                let Some(k) = (0..TOOLS.len()).find(|&k| tool_key(k).contains_point(x, y)) else {
                    return Reply::Nothing;
                };
                if k != SELECT_KEY && k < 5 {
                    self.lines_on = None;
                }
                match k {
                    0 => self.tool = Tool::Pen,
                    1 => self.tool = Tool::Marker,
                    2 => self.tool = Tool::Erase,
                    SELECT_KEY => {
                        self.tool = Tool::Select;
                        self.typing = false;
                        self.said = b"";
                    }
                    3 | 4 => {
                        // A new paragraph, or a new checklist item, after
                        // the caret's line (at the end with none).
                        self.tool = if k == 3 { Tool::Text } else { Tool::List };
                        self.typing = true;
                        if let Some(id) = id {
                            let at = self
                                .cursor
                                .map_or(self.n_lines, |c| c + 1)
                                .min(self.n_lines);
                            let start: &[u8] = if k == 3 { b"" } else { b"[ ] " };
                            if text_op(cx, id, &doc::Edit::Insert(at, start)).is_ok() {
                                self.cursor = Some(at);
                                self.n_lines += 1;
                                self.follow = true;
                            } else if k == 4 || self.n_lines > 0 {
                                self.text_full = true;
                            }
                        }
                    }
                    5 => {
                        if let Some(id) = id {
                            self.undo(cx, id);
                        }
                    }
                    _ => {
                        if let Some(id) = id {
                            self.redo(cx, id);
                        }
                    }
                }
                Reply::Redraw
            }
            // A tick box tapped (the D-pad's centre lifts only).
            (Event::PenUp { x, y }, View::Note(_))
                if !self.inking
                    && !self.menu
                    && self.tool != Tool::Select
                    && self.checks[..self.n_checks]
                        .iter()
                        .any(|(r, _)| r.contains_point(x, y)) =>
            {
                self.tap = None;
                if let (Some(id), Some(&(_, line))) = (
                    id,
                    self.checks[..self.n_checks]
                        .iter()
                        .find(|(r, _)| r.contains_point(x, y)),
                ) {
                    self.toggle(cx, id, line);
                }
                Reply::Redraw
            }
            // The paper: writing, ticking, placing the caret, scrolling.
            (Event::PenDown { x, y }, View::Note(_))
                if !self.menu
                    && (TOP..TOP + self.view_rows() * self.row()).contains(&y)
                    && PAPER.contains_point(x, y) =>
            {
                match id {
                    Some(id) => self.pen_down(cx, id, x, y),
                    None => Reply::Nothing,
                }
            }
            (Event::PenMove { x, y }, View::Note(_)) if self.inking || self.tap.is_some() => {
                self.pen_move(cx, x, y)
            }
            (Event::PenUp { x, y }, View::Note(_)) if self.inking || self.tap.is_some() => match id
            {
                Some(id) => self.pen_up(cx, id, x, y),
                None => Reply::Nothing,
            },
            (Event::Char(c), View::Note(_)) if self.typing => {
                if let Some(id) = id {
                    self.type_char(cx, id, c);
                    self.redo_n = 0;
                    (self.sel_undo, self.sel_redo) = (None, None);
                }
                Reply::Redraw
            }
            (Event::Suggestion(k), View::Note(_)) if self.typing => {
                if let Some(id) = id {
                    self.take_suggestion(cx, id, usize::from(k));
                }
                Reply::Redraw
            }
            (Event::Delete, View::Note(_)) if self.typing => {
                if let Some(id) = id {
                    self.untype(cx, id);
                    self.follow = true;
                }
                Reply::Redraw
            }
            (Event::Done, View::Note(_)) if self.typing => {
                if let Some(id) = id {
                    self.new_line(cx, id);
                }
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    /// The note in row `k`: opened, or while choosing several, chosen.
    fn take_or_open(&mut self, k: u8) {
        let id = self.rows.get(usize::from(k)).and_then(Option::as_ref);
        if let (true, Some(row)) = (self.several.on(), id) {
            self.several.toggle(row.id);
        } else {
            self.view = View::Note(k);
            self.opened();
        }
    }

    /// Note `id` taken out of the store, its ink pages and text pages with
    /// it.
    fn delete_note(&mut self, cx: &Ctx, id: u32) {
        if let Some(cell) = cx.pim
            && let Ok(mut g) = cell.try_borrow_mut()
            && let Some(store) = g.as_mut()
        {
            let (page, np) = pages(store, id);
            for &p in &page[..np] {
                let _ = store.remove(p);
            }
            doc::remove_pages(store, id);
            if store.remove(id).is_ok() {
                did::stored(did::w(16));
            }
        }
    }

    /// What a stylus can tap in an open note besides writing, for the
    /// D-pad: the menu's keys while it is up; else the tick boxes, the
    /// colour wells, the sizes and the tools.
    fn note_targets(&self) -> ([Rect; 44], usize) {
        let mut t = [Rect::new(0, 0, 0, 0); 44];
        let mut n = 0;
        let mut add = |r: Rect| {
            if n < t.len() {
                t[n] = r;
                n += 1;
            }
        };
        if !self.typing {
            add(menu::MORE);
        }
        if !self.menu {
            add(TITLE_LINE);
            add(ZOOM_KEY);
            add(FOLDER_KEY);
            if self.zoom && !self.typing {
                add(self.pan_key(0));
                add(self.pan_key(1));
            }
        }
        if self.menu {
            let k = match self.menu_row {
                1 => 5,
                2 => 1,
                _ => 6,
            };
            for i in 0..k {
                add(menu_key(i, k));
            }
        } else {
            if self.tool == Tool::Select {
                // each line on screen, then the edit keys
                for v in &self.vis[..self.n_vis] {
                    if let Some(r) = self.line_rect(v) {
                        add(r);
                    }
                }
                for k in 0..4 {
                    add(edit_key(k));
                }
            } else {
                for (r, _) in &self.checks[..self.n_checks] {
                    add(*r);
                }
                for i in 0..6 {
                    add(well(i));
                }
                for i in 0..3 {
                    add(size_key(i));
                }
            }
            for k in 0..TOOLS.len() {
                add(tool_key(k));
            }
        }
        (t, n)
    }
}

impl Notes {
    /// The folders, by name, each with how many notes it holds (at most
    /// [`FOLDERS`]).
    fn folder_list(&self) -> ([Text<24>; FOLDERS], [u8; FOLDERS], usize) {
        let mut names = [Text::EMPTY; FOLDERS];
        let mut counts = [0u8; FOLDERS];
        let mut n = 0;
        for r in self.rows.iter().flatten() {
            if r.folder.is_empty() {
                continue;
            }
            if let Some(k) = names[..n].iter().position(|t| t.get() == r.folder.get()) {
                counts[k] += 1;
            } else if n < FOLDERS {
                let key = |t: &Text<24>| {
                    let mut k = [0u8; 24];
                    for (o, c) in k.iter_mut().zip(t.get()) {
                        *o = c.to_ascii_lowercase();
                    }
                    k
                };
                let at = names[..n]
                    .iter()
                    .position(|t| key(t) > key(&r.folder))
                    .unwrap_or(n);
                names.copy_within(at..n, at + 1);
                counts.copy_within(at..n, at + 1);
                names[at] = r.folder;
                counts[at] = 1;
                n += 1;
            }
        }
        (names, counts, n)
    }

    /// The strip over the keyboard while a folder is named: the folders
    /// that start with what is typed (any case), not the one typed.
    fn folder_suggestions(&self) -> [&[u8]; 3] {
        let typed = &self.name[..self.name_n];
        let mut out: [&[u8]; 3] = [&[], &[], &[]];
        let mut k = 0;
        for r in self.rows.iter().flatten() {
            let f = r.folder.get();
            if k < 3
                && !f.is_empty()
                && f.len() >= typed.len()
                && f[..typed.len()].eq_ignore_ascii_case(typed)
                && f != typed
                && !out[..k].contains(&f)
            {
                out[k] = f;
                k += 1;
            }
        }
        out
    }

    /// Naming begun: what is there now in the line, the keyboard up.
    fn start_naming(&mut self, what: Naming, cx: &Ctx) -> Reply {
        let now: Text<64> = match what {
            // (Whole, from the store: the home's row holds its first 32
            // bytes, and Done on a longer one cut it there.)
            Naming::Title => self
                .open_id()
                .and_then(|id| {
                    let g = cx.pim?.try_borrow().ok()?;
                    Some(Text::of(g.as_ref()?.get(id)?.text(tag::TITLE)))
                })
                .unwrap_or(Text::EMPTY),
            Naming::Folder => self
                .open_row()
                .map_or(Text::EMPTY, |r| Text::of(r.folder.get())),
            Naming::Rename(k) => Text::of(self.folder_list().0[k].get()),
        };
        self.name_n = now.get().len();
        self.name[..self.name_n].copy_from_slice(now.get());
        self.naming = Some(what);
        self.typing = false;
        self.folder_ask = None;
        Reply::Redraw
    }

    fn open_row(&self) -> Option<Row> {
        match self.view {
            View::Note(i) => self.rows.get(usize::from(i)).copied().flatten(),
            View::Home => None,
        }
    }

    /// The keys while a name is typed: letters into it, Done (or Back, or
    /// a tap elsewhere) keeps it, a suggested folder taken whole.
    fn naming_event(&mut self, e: Event, cx: &Ctx) -> Option<Reply> {
        match e {
            Event::Char(c) if c != '\n' && c != '\r' => {
                rp_app::words::put(&mut self.name, &mut self.name_n, c);
            }
            Event::Char(_) | Event::Done | Event::Key(Key::SoftLeft) => {
                self.keep_name(cx);
            }
            Event::Delete => {
                rp_app::words::rub(&self.name, &mut self.name_n);
            }
            Event::Suggestion(k) => {
                let s = self.folder_suggestions()[usize::from(k).min(2)];
                if !s.is_empty() {
                    let t = Text::<24>::of(s);
                    self.name_n = t.get().len();
                    self.name[..self.name_n].copy_from_slice(t.get());
                    self.keep_name(cx);
                }
            }
            Event::PenUp { .. } => {
                // Kept, and the tap goes on to what it touched.
                self.keep_name(cx);
                return None;
            }
            Event::PenDown { .. } | Event::PenMove { .. } => return None,
            _ => return Some(Reply::Nothing),
        }
        Some(Reply::Redraw)
    }

    /// The name typed kept: the note's title or folder (empty: none), or
    /// every note of a folder renamed. A ninth folder is refused, said.
    fn keep_name(&mut self, cx: &Ctx) {
        let Some(what) = self.naming.take() else {
            return;
        };
        let mut buf = [0u8; 64];
        let typed = self.name[..self.name_n].trim_ascii();
        let n = typed.len().min(if what == Naming::Title { 64 } else { 24 });
        buf[..n].copy_from_slice(&typed[..n]);
        let name = &buf[..n];
        let (folders, _, nf) = self.folder_list();
        let ids: ([u32; NOTES], usize) = match what {
            Naming::Title | Naming::Folder => match self.open_id() {
                Some(id) => {
                    let mut a = [0u32; NOTES];
                    a[0] = id;
                    (a, 1)
                }
                None => return,
            },
            Naming::Rename(k) => {
                let old = folders[k];
                if name.is_empty() || name == old.get() {
                    return;
                }
                let mut a = [0u32; NOTES];
                let mut m = 0;
                for r in self.rows.iter().flatten() {
                    if r.folder.get() == old.get() {
                        a[m] = r.id;
                        m += 1;
                    }
                }
                if self.folder.get() == old.get() {
                    self.folder = Text::of(name);
                }
                (a, m)
            }
        };
        if what == Naming::Folder
            && !name.is_empty()
            && nf == FOLDERS
            && !folders.iter().any(|t| t.get() == name)
        {
            self.said = b"EIGHT FOLDERS AT MOST: USE ONE OF THEM";
            return;
        }
        let Some(cell) = cx.pim else { return };
        let Ok(mut g) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = g.as_mut() else { return };
        let t = if what == Naming::Title {
            tag::TITLE
        } else {
            tag::CATEGORIES
        };
        for &id in &ids.0[..ids.1] {
            // Left as it was: a title longer than the line stays whole.
            if store
                .get(id)
                .is_some_and(|r| r.text(t).get(..64).unwrap_or(r.text(t)) == name)
            {
                continue;
            }
            if store.change(id, &[(t, name)]).is_err() {
                self.said = b"NOT KEPT: THE STORE IS FULL";
            } else {
                did::stored(did::w(14));
                if t == tag::CATEGORIES {
                    did::stored(did::w(13));
                }
            }
        }
    }

    /// The folders page: All notes, then each folder with its count, its
    /// Rename and Delete keys (Delete asks once; its notes stay, out of
    /// any folder). A folder is made by naming one on a note.
    fn folders_page(&mut self, f: &mut Frame, cx: &Ctx) {
        let (names, counts, n) = self.folder_list();
        let all = self.rows.iter().flatten().count();
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            b"Folders",
            kit::tagline(b"A note's folder key makes a new one"),
            tint::NOTES,
        );
        self.n_folder_hits = 0;
        let hit = |this: &mut Self, r: Rect, h: FolderHit| {
            if this.n_folder_hits < this.folder_hits.len() {
                this.folder_hits[this.n_folder_hits] = (r, h);
                this.n_folder_hits += 1;
            }
        };
        let count = |v: usize, out: &mut [u8; 12]| -> usize {
            let mut k = 0;
            k += digits(v, &mut out[..]);
            for &c in if v == 1 { &b" note"[..] } else { b" notes" } {
                out[k] = c;
                k += 1;
            }
            k
        };
        let mut c = [0u8; 12];
        for row in 0..=n {
            let y = FOLDER_ROW0 + row as u16 * FOLDER_STEP;
            let r = Rect::new(MARGIN, y, WIDE, FOLDER_STEP - 4);
            kit::panel(f, cx, r);
            let selected = if row == 0 {
                self.folder.is_empty()
            } else {
                self.folder.get() == names[row - 1].get()
            };
            let col = if selected { tint::NOTES } else { TEXT };
            if row == 0 {
                kit::text(f, r.x + 14, r.y + 28, cx.fonts.ui, col, b"All notes");
                let k = count(all, &mut c);
                kit::right(f, r.right() - 14, r.y + 28, cx.fonts.label, DIM, &c[..k]);
                hit(self, r, FolderHit::All);
                continue;
            }
            let k = row - 1;
            let rename = Rect::new(r.right() - 196, r.y + 5, 92, 33);
            let delete = Rect::new(r.right() - 98, r.y + 5, 90, 33);
            if self.naming == Some(Naming::Rename(k)) {
                let typed = &self.name[..self.name_n];
                let at = Rect::new(r.x, r.y + 1, rename.x - r.x - 6, r.h - 2);
                kit::typed(f, cx, at, typed, b"Its name", true);
            } else {
                kit::fitted(
                    f,
                    r.x + 14,
                    r.y + 20,
                    cx.fonts.ui,
                    col,
                    names[k].get(),
                    rename.x - r.x - 24,
                );
                let m = count(usize::from(counts[k]), &mut c);
                kit::text(f, r.x + 14, r.y + 37, cx.fonts.label, DIM, &c[..m]);
            }
            hit(
                self,
                Rect::new(r.x, r.y, rename.x - r.x - 4, r.h),
                FolderHit::Open(k),
            );
            for (key, word, h) in [
                (rename, &b"RENAME"[..], FolderHit::Rename(k)),
                (
                    delete,
                    if self.folder_ask == Some(k) {
                        &b"DELETE?"[..]
                    } else {
                        b"DELETE"
                    },
                    FolderHit::Delete(k),
                ),
            ] {
                let danger = matches!(h, FolderHit::Delete(_)) && self.folder_ask == Some(k);
                kit::key(
                    f,
                    cx,
                    key,
                    if danger {
                        kit::KeyState::Down
                    } else {
                        kit::KeyState::Rest
                    },
                );
                kit::centred(
                    f,
                    key,
                    key.y + 21,
                    cx.fonts.label,
                    if danger { kit::LATE } else { TEXT },
                    word,
                );
                hit(self, key, h);
            }
        }
        if n == 0 {
            let y = FOLDER_ROW0 + FOLDER_STEP + 24;
            kit::text(
                f,
                MARGIN + 8,
                y,
                cx.fonts.ui,
                DIM,
                b"No folders yet: open a note",
            );
            kit::text(
                f,
                MARGIN + 8,
                y + 24,
                cx.fonts.ui,
                DIM,
                b"and tap its folder key to name one.",
            );
        }
    }

    /// The folders page's taps and keys: a row opens its folder on the
    /// home, Rename types its name, Delete asks once; Back to the home.
    fn folders_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let tap = match e {
            Event::Key(Key::SoftLeft) => {
                self.folders = false;
                self.focus.clear();
                return Reply::Redraw;
            }
            Event::PenUp { x, y } => Some((x, y)),
            Event::Key(Key::Enter) => self.focus.point(),
            Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) => {
                let hits = self.folder_hits;
                let moved = self
                    .focus
                    .step(k, hits[..self.n_folder_hits].iter().map(|h| h.0));
                return if moved { Reply::Redraw } else { Reply::Nothing };
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        let Some(&(_, h)) = self.folder_hits[..self.n_folder_hits]
            .iter()
            .find(|(r, _)| r.contains_point(x, y))
        else {
            return Reply::Nothing;
        };
        let (names, _, _) = self.folder_list();
        match h {
            FolderHit::All | FolderHit::Open(_) => {
                self.folder = match h {
                    FolderHit::Open(k) => names[k],
                    _ => Text::EMPTY,
                };
                self.folders = false;
                self.focus.clear();
                self.first_page();
            }
            FolderHit::Rename(k) => return self.start_naming(Naming::Rename(k), cx),
            FolderHit::Delete(k) if self.folder_ask == Some(k) => {
                self.folder_ask = None;
                let old = names[k];
                if let Some(cell) = cx.pim
                    && let Ok(mut g) = cell.try_borrow_mut()
                    && let Some(store) = g.as_mut()
                {
                    for r in self.rows.iter().flatten() {
                        if r.folder.get() == old.get() {
                            let _ = store.change(r.id, &[(tag::CATEGORIES, &[])]);
                        }
                    }
                }
                if self.folder.get() == old.get() {
                    self.folder = Text::EMPTY;
                }
            }
            FolderHit::Delete(k) => self.folder_ask = Some(k),
        }
        Reply::Redraw
    }

    /// The three-dot menu's actions for the screen up (R412): a note's
    /// (what its Menu softkey's strip held); on the home screen a new note
    /// and Import (R403: the home had none, so "Notes > Import" found
    /// nothing; a file comes in as a new note).
    fn more_actions<'a>(&self, pin: &'a mut [u8; 24]) -> [menu::Action<'a>; 7] {
        let none = menu::Action::new(b"", b"");
        let row = match self.view {
            View::Note(i) => self.rows.get(usize::from(i)).copied().flatten(),
            View::Home => {
                return [
                    menu::Action::new(b"New note", b"typed or written by pen"),
                    menu::Action::new(b"Import a file", b"from the card, as a new note"),
                    menu::Action::new(b"Folders", b"open, rename or delete one"),
                    menu::Action::new(several::WORDS, b"to delete them together"),
                    none,
                    none,
                    none,
                ];
            }
        };
        let Some(row) = row else {
            return [none; 7];
        };
        let p: &[u8] = if row.pinned { b"Unpin" } else { b"Pin" };
        pin[..p.len()].copy_from_slice(p);
        let paper: &'static [u8] =
            [&b"Ruled paper"[..], b"Plain paper", b"Grid paper"][usize::from(row.paper).min(2)];
        [
            menu::Action::new(&pin[..p.len()], b"keep it first in the list"),
            menu::Action::new(b"Color", b"the next of eight"),
            menu::Action::new(b"Paper", paper),
            menu::Action::new(b"Export", b"text, Markdown, SVG, PNG or RTF"),
            menu::Action::new(b"Import", b"a text file from the card"),
            menu::Action::new(b"Delete", b"asks once more"),
            menu::Action::new(b"Copy", b"a new note with all of this one"),
        ]
    }

    fn n_more_actions(&self) -> usize {
        if matches!(self.view, View::Note(_)) {
            7
        } else {
            4
        }
    }

    /// A pick in the three-dot menu: a note's action as its strip's key
    /// did it (Export and Import go on to the strip's next row), or a page.
    fn picked(&mut self, p: menu::Pick, cx: &Ctx) -> Reply {
        // The home's two (R403): a new note, or a new note that the
        // note's own Import (its action 4) then fills from the card.
        if let (menu::Pick::Action(3), View::Home) = (p, self.view) {
            self.several.start(None);
            return Reply::Redraw;
        }
        if let (menu::Pick::Action(2), View::Home) = (p, self.view) {
            self.folders = true;
            self.folder_ask = None;
            self.focus.clear();
            return Reply::Redraw;
        }
        if let (menu::Pick::Action(k), View::Home) = (p, self.view) {
            let Some(i) = self.new_note(cx) else {
                self.said = b"NOT MADE: STORE BUSY OR FULL";
                return Reply::Redraw;
            };
            self.refresh(cx);
            self.view = View::Note(i);
            self.opened();
            self.import_note = (k == 1).then(|| self.open_id()).flatten();
            return if k == 1 {
                self.picked(menu::Pick::Action(4), cx)
            } else {
                Reply::Redraw
            };
        }
        match p {
            menu::Pick::Action(6) => {
                if let Some(id) = self.open_id() {
                    self.stamp(cx, id);
                    match self.copy_note(cx, id) {
                        Some(i) => {
                            did::stored(did::w(15));
                            self.refresh(cx);
                            self.view = View::Note(i);
                            self.opened();
                        }
                        None => self.said = b"NOT COPIED: THE STORE IS FULL",
                    }
                }
                Reply::Redraw
            }
            menu::Pick::Action(k) => {
                self.menu = true;
                self.menu_row = 0;
                self.confirm_delete = false;
                if k == 5 {
                    // Delete asks: the strip's DELETE? confirms it.
                    self.confirm_delete = true;
                    return Reply::Redraw;
                }
                let r = menu_key(u16::from(k), 6);
                let id = self.open_id();
                let reply = self.event_in(
                    Event::PenUp {
                        x: r.x + r.w / 2,
                        y: r.y + r.h / 2,
                    },
                    cx,
                    id,
                );
                if k <= 2 {
                    self.menu = false;
                }
                reply
            }
            page => {
                self.page = Some(page);
                self.set_focus = None;
                Reply::Redraw
            }
        }
    }

    /// The Settings and About pages' events: a row's tap steps it (kept at
    /// once), Back to where the menu was opened.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let n = SETTINGS.len();
        let on_settings = self.page == Some(menu::Pick::Settings);
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return Reply::Redraw;
            }
            Event::PenUp { x, y } if on_settings => Some((x, y)),
            Event::Key(Key::Enter) => self
                .set_focus
                .map(|k| (self.set_rows[k].x + 4, self.set_rows[k].y + 4)),
            Event::Key(Key::Down | Key::Up) if on_settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| k.min(n - 1)));
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        if menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y).is_none() {
            return Reply::Nothing;
        }
        let _ = menu::save(cx, b"Notes", &self.prefs);
        Reply::Redraw
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_d;
