//! Where a frame differs from the one drawn before it, found from the two
//! draw lists (R191, the owner's list of 2026-11-11).
//!
//! The shell marks damage by hand: a state change says which rectangle it
//! touches. A change of data that may show anywhere (a picture decoded, a
//! forecast answered) can't say, so it marked the whole screen: the X51v
//! drew Today whole for every icon at start-up and Settings whole for every
//! forecast and radar answer, 36-52 ms each, though nothing on Settings
//! changed (run today-0115). Windows Mobile's GWES has the same split (the
//! caller's `InvalidateRect`, else the whole window). Today's retained
//! renderers find it from the lists instead (Chromium's raster
//! invalidation, Flutter's layer diff, Android's damage from render
//! nodes): this is their idea at this list's size. Each command gets a
//! key, a 64-bit hash of everything it draws with (its fields, its text's
//! bytes, the clip it is drawn in) and the pixels it may touch; the lists
//! are compared from both ends, and only the commands between the first
//! and last difference mark their areas. 256 commands at most, about
//! 0.1 ms on the X51v; a frame whose list didn't change draws nothing.
//!
//! The keys are words (four a command), so an image keeps its lists in
//! its RAM pool, outside its zeroed RAM budget (two lists, 8 KB: the
//! budget had 1.1 KB left).
//!
//! What it can't see: pixels a command reads from outside the list (the
//! wallpaper or radar map under it, a picture's pixels behind an unchanged
//! handle). Those changes keep marking their own damage; a picture's
//! handle carries a generation ([`crate::pics::Pic::key`]), so new pixels
//! are a new handle.

use crate::{Cmd, Frame, Rect};

/// Words a command's key takes: the hash of what it draws (two), and the
/// pixels it may touch inside its clip (two: x and y, w and h).
pub const KEY_WORDS: usize = 4;

/// The pixels a key says its command may touch.
fn area(k: &[u32]) -> Rect {
    Rect::new(
        k[2] as u16,
        (k[2] >> 16) as u16,
        k[3] as u16,
        (k[3] >> 16) as u16,
    )
}

/// FNV-1a, 64 bits.
struct Hash(u64);

impl Hash {
    const fn new() -> Self {
        Self(0xCBF2_9CE4_8422_2325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn rect(&mut self, r: Rect) {
        self.u32(u32::from(r.x) | u32::from(r.y) << 16);
        self.u32(u32::from(r.w) | u32::from(r.h) << 16);
    }
    /// A `'static` table's address: the same table, the same drawing.
    fn addr<T>(&mut self, p: &T) {
        self.bytes(&(core::ptr::from_ref(p) as usize).to_le_bytes());
    }
}

/// `f`'s commands' keys into `out` ([`KEY_WORDS`] each), in drawing order
/// (`Clip`s fold into the commands after them): how many commands. `None`
/// when `out` is too small or the frame dropped commands: its list doesn't
/// say what it shows.
#[must_use]
pub fn cmd_keys(f: &Frame, out: &mut [u32]) -> Option<usize> {
    if f.overflowed() {
        return None;
    }
    let mut n = 0;
    for (c, clip) in f.cmds_clipped() {
        let Some(k) = key(f, c, clip) else {
            continue;
        };
        out.get_mut(n * KEY_WORDS..(n + 1) * KEY_WORDS)?
            .copy_from_slice(&k);
        n += 1;
    }
    Some(n)
}

/// [`cmd_keys`], a picture renewed from an earlier version keyed as that
/// version (R899): if the last frame showed that version, the two compare
/// the same and `renewed` is told the command's place in the list, its
/// own key (to keep for the next frame) and the rows it changed on the
/// screen, to mark alone (Notes' ink: a stroke's rows, not its 448 x 352
/// sheet). `delta` is the store's [`crate::pics::Pics::delta`]. At most
/// `most` pictures so; any more keyed as they are.
pub fn cmd_keys_by(
    f: &Frame,
    out: &mut [u32],
    delta: &dyn Fn(crate::pics::Pic) -> Option<(u16, u16, u16)>,
    most: usize,
    renewed: &mut dyn FnMut(usize, [u32; KEY_WORDS], Rect),
) -> Option<usize> {
    if f.overflowed() {
        return None;
    }
    let (mut n, mut told) = (0, 0);
    for (c, clip) in f.cmds_clipped() {
        let Some(k) = key(f, c, clip) else {
            continue;
        };
        let was = match *c {
            Cmd::Cover { pic, y, .. } | Cmd::Pic { pic, y, .. } | Cmd::Pic16 { pic, y, .. }
                if told < most =>
            {
                delta(pic).map(|(b, y0, y1)| {
                    let old = crate::pics::Pic::of_key(
                        (pic.key() & !0xFFFF) | u32::from(b),
                        pic.w,
                        pic.h,
                    );
                    let c2 = match *c {
                        Cmd::Cover { x, color, .. } => Cmd::Cover {
                            x,
                            y,
                            pic: old,
                            color,
                        },
                        Cmd::Pic { x, .. } => Cmd::Pic { x, y, pic: old },
                        _ => Cmd::Pic16 { x: 0, y, pic: old },
                    };
                    let c2 = match (c2, *c) {
                        (Cmd::Pic16 { y, pic, .. }, Cmd::Pic16 { x, .. }) => {
                            Cmd::Pic16 { x, y, pic }
                        }
                        (c2, _) => c2,
                    };
                    (
                        c2,
                        i32::from(y) + i32::from(y0),
                        i32::from(y) + i32::from(y1) + 1,
                    )
                })
            }
            _ => None,
        };
        let slot = out.get_mut(n * KEY_WORDS..(n + 1) * KEY_WORDS)?;
        match was.and_then(|(c2, top, end)| Some((key(f, &c2, clip)?, top, end))) {
            Some((k2, top, end)) => {
                slot.copy_from_slice(&k2);
                let b = area(&k);
                let t = top.max(i32::from(b.y));
                let e = end.min(i32::from(b.y) + i32::from(b.h));
                let rows = if t < e {
                    Rect::new(b.x, t as u16, b.w, (e - t) as u16)
                } else {
                    Rect::new(b.x, b.y, 0, 0)
                };
                renewed(n, k, rows);
                told += 1;
            }
            None => slot.copy_from_slice(&k),
        }
        n += 1;
    }
    Some(n)
}

/// Whether `f`'s commands' keys are exactly `keys` (from [`cmd_keys`]),
/// worked out one at a time, with no room needed: a list kept for a
/// screen still matches the screen as it would be drawn now. `false` for
/// a frame that dropped commands.
#[must_use]
pub fn same_keys(f: &Frame, keys: &[u32]) -> bool {
    if f.overflowed() {
        return false;
    }
    let mut kept = keys.as_chunks::<KEY_WORDS>().0.iter();
    for (c, clip) in f.cmds_clipped() {
        if let Some(k) = key(f, c, clip)
            && kept.next() != Some(&k)
        {
            return false;
        }
    }
    kept.next().is_none()
}

/// One command's key (`None`: a `Clip`, folded into the commands after it).
/// What it draws and where it shows are told apart: a clip only crops, so
/// the hash leaves it out and the area holds its whole effect. A list's
/// window made shorter (R809's cue coming and going) then changes nothing
/// of the rows inside it; with the clip in the hash every row was new, the
/// whole window painted again, 56 ms of CPU a frame (today-0095).
fn key(f: &Frame, c: &Cmd, clip: Rect) -> Option<[u32; KEY_WORDS]> {
    let h = hash(f, c, None, 0)?;
    let b = c.bounds(f).intersect(&clip);
    Some([
        h as u32,
        (h >> 32) as u32,
        u32::from(b.x) | u32::from(b.y) << 16,
        u32::from(b.w) | u32::from(b.h) << 16,
    ])
}

/// The key of the moving list's overlay in `area` ([`Frame::over_cmds`],
/// R420): its commands hashed in drawing order, each with its clip cut to
/// `area`, and the bounds they draw in there; `None` without one. Two
/// frames with the same key draw the same overlay: a renderer keeping it
/// drawn (the 3D core's overlay texture) draws it again only when it
/// changes.
#[must_use]
#[inline(never)]
pub fn over_key(f: &Frame, area: Rect) -> Option<(u64, Rect)> {
    let mut h = Hash::new();
    h.rect(area);
    let mut bounds: Option<Rect> = None;
    f.over_cmds(area, &mut |c, clip| {
        if let Some(k) = hash(f, c, Some(clip), 0) {
            h.bytes(&k.to_le_bytes());
            let b = c.bounds(f).intersect(&clip);
            bounds = Some(bounds.map_or(b, |u| u.union(&b)));
        }
    });
    bounds.map(|b| (h.0, b))
}

/// The keys of the frame's moving list's rows (R414,
/// `docs/design/list-3d-compose.md`): two words a row (low, high),
/// `out[2 * i..2 * i + 2]` for content row `first +
/// i`, from the list's own commands (its first [`Cmd::Moving`] up to the
/// next `Clip`), each hashed as [`cmd_keys`] does but in content
/// co-ordinates (content row = screen row - window top + offset) and
/// without the window's clip, folded in drawing order into every row it
/// touches, with the row's number and the window's columns. Two frames
/// give a row the same key when the same commands draw it the same way at
/// the same content place, wherever the list has moved: a renderer
/// keeping the rows drawn (the 3D core's ring) draws again only rows
/// whose key changed. Returns the window and offset; `None` (and `out`
/// untouched) without a list.
pub fn content_keys(f: &Frame, first: i32, out: &mut [u32]) -> Option<(Rect, i32)> {
    let (win, offset) = f.moving()?;
    let dy = offset - i32::from(win.y);
    let (out, _) = out.as_chunks_mut::<2>();
    for (i, k) in out.iter_mut().enumerate() {
        let mut h = Hash::new();
        h.u32((first + i as i32).cast_unsigned());
        h.u32(u32::from(win.x) | u32::from(win.w) << 16);
        *k = [h.0 as u32, (h.0 >> 32) as u32];
    }
    let mut inside = false;
    for c in f.cmds() {
        match *c {
            Cmd::Moving { .. } if !inside => inside = true,
            Cmd::Moving { .. } | Cmd::Clip { .. } if inside => break,
            _ if inside => {
                let Some(h) = hash(f, c, None, dy) else {
                    continue;
                };
                let b = c.bounds(f);
                let top = i32::from(b.y) + dy - first;
                let (lo, hi) = (top.max(0), (top + i32::from(b.h)).min(out.len() as i32));
                for k in out.iter_mut().take(hi.max(0) as usize).skip(lo as usize) {
                    let v = ((u64::from(k[1]) << 32 | u64::from(k[0])) ^ h)
                        .wrapping_mul(0x0000_0100_0000_01B3);
                    *k = [v as u32, (v >> 32) as u32];
                }
            }
            _ => {}
        }
    }
    Some((win, offset))
}

/// A command's hash: everything it draws with (its fields, its text's
/// bytes, `clip` if given), its rows moved down by `dy` (a list's content
/// co-ordinates). `None` for a clip.
fn hash(f: &Frame, c: &Cmd, clip: Option<Rect>, dy: i32) -> Option<u64> {
    {
        let mut h = Hash::new();
        if let Some(clip) = clip {
            h.rect(clip);
        }
        // A row moved down (wrapping: only equality matters).
        let at_y = |y: u16| y.wrapping_add(dy as u16);
        let at = |r: Rect| Rect { y: at_y(r.y), ..r };
        match *c {
            Cmd::Fill { r, color } => {
                h.u32(1);
                h.rect(at(r));
                h.u32(color);
            }
            Cmd::Tint { r, color } => {
                h.u32(11);
                h.rect(at(r));
                h.u32(color);
            }
            Cmd::Fade { r, dim, up } => {
                h.u32(15 | u32::from(up) << 8);
                h.rect(at(r));
                h.u32(dim);
            }
            Cmd::Outline { r, color } => {
                h.u32(2);
                h.rect(at(r));
                h.u32(color);
            }
            Cmd::HGradient { r, left, right } => {
                h.u32(3);
                h.rect(at(r));
                h.u32(left);
                h.u32(right);
            }
            Cmd::Image { x, y, img } => {
                h.u32(4);
                h.u32(u32::from(x) | u32::from(at_y(y)) << 16);
                h.addr(img);
            }
            Cmd::Pic { x, y, pic } => {
                h.u32(5);
                h.u32(u32::from(x) | u32::from(at_y(y.cast_unsigned())) << 16);
                h.u32(pic.key());
                h.u32(u32::from(pic.w) | u32::from(pic.h) << 16);
            }
            Cmd::Layers { op } => {
                h.u32(11 + u32::from(op == crate::LayerOp::Land));
                if let crate::LayerOp::Capture { part, of } = op {
                    h.u32(u32::from(part) | u32::from(of) << 8);
                }
                if let crate::LayerOp::Depth { p, back } = op {
                    h.u32(0x4400 | u32::from(p) | u32::from(back) << 16);
                }
                if let crate::LayerOp::Show {
                    card,
                    from,
                    arriving_in_card,
                    band,
                } = op
                {
                    h.rect(card);
                    h.rect(from);
                    h.u32(u32::from(arriving_in_card));
                    h.u32(u32::from(band));
                }
            }
            Cmd::Pic16 { x, y, pic } => {
                h.u32(10);
                h.u32(u32::from(x) | u32::from(at_y(y.cast_unsigned())) << 16);
                h.u32(pic.key());
                h.u32(u32::from(pic.w) | u32::from(pic.h) << 16);
            }
            Cmd::Cover { x, y, pic, color } => {
                h.u32(9);
                h.u32(u32::from(x) | u32::from(at_y(y.cast_unsigned())) << 16);
                h.u32(pic.key());
                h.u32(u32::from(pic.w) | u32::from(pic.h) << 16);
                h.u32(color);
            }
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                h.u32(6);
                h.u32(u32::from(x) | u32::from(at_y(baseline)) << 16);
                h.addr(font);
                h.u32(color);
                let t = f.text_of(text);
                h.u32(t.len() as u32);
                h.bytes(t);
            }
            Cmd::Panel { r, art, cut, left } => {
                // The whole panel's place and height, not the part of it
                // below the screen's top: it draws the same rows however
                // much of it has gone past (where it shows is the key's
                // bounds, or the row's own number). With the cut in the
                // hash a long list's one panel was new every frame, and
                // with it every row: Music's Songs drew its whole window
                // again each frame once 260 rows down (R813).
                h.u32(7);
                h.u32(u32::from(left));
                // (an overlay's key has no bounds in it: the cut told)
                if clip.is_some() {
                    h.u32(u32::from(cut));
                }
                let whole = Rect {
                    y: r.y.wrapping_sub(cut),
                    h: r.h.saturating_add(cut),
                    ..r
                };
                h.rect(at(whole));
                h.addr(art);
            }
            // Folded into the commands after it by `cmds_clipped`.
            Cmd::Clip { .. } | Cmd::Moving { .. } => return None,
        }
        Some(h.0)
    }
}

/// Whether two keys draw the same thing, each where its area shows it.
fn same_draw(a: &[u32], b: &[u32]) -> bool {
    a[..2] == b[..2]
}

/// The parts of `a` outside `b`: a band over it, one under, one each side.
fn outside(a: Rect, b: Rect, mark: &mut impl FnMut(Rect)) {
    if a.w == 0 || a.h == 0 {
        return;
    }
    let i = a.intersect(&b);
    if i.w == 0 || i.h == 0 {
        mark(a);
        return;
    }
    for r in [
        Rect::new(a.x, a.y, a.w, i.y - a.y),
        Rect::new(a.x, i.bottom(), a.w, a.bottom() - i.bottom()),
        Rect::new(a.x, i.y, i.x - a.x, i.h),
        Rect::new(i.right(), i.y, a.right() - i.right(), i.h),
    ] {
        if r.w > 0 && r.h > 0 {
            mark(r);
        }
    }
}

/// A matched pair's change: only where one shows and the other doesn't.
fn cropped(a: &[u32], b: &[u32], mark: &mut impl FnMut(Rect)) {
    if a[2..] != b[2..] {
        let (a, b) = (area(a), area(b));
        outside(a, b, mark);
        outside(b, a, mark);
    }
}

/// Each area where a frame drawn from `new` differs from one drawn from
/// `old` (keys from [`cmd_keys`]), passed to `mark`: the commands both lists
/// share at the start and at the end are matched (one drawn the same but
/// cropped otherwise marks only what one crop shows and the other hides),
/// and every command between (of either list) marks the pixels it may
/// touch. Lists of one length are matched command by command, so a change
/// in the middle marks only what changed.
///
/// Sound because a pixel no marked area holds is drawn by matched commands
/// alone, the same ones in the same order in both frames.
pub fn changed_areas(old: &[u32], new: &[u32], mut mark: impl FnMut(Rect)) {
    let (old, new) = (
        old.as_chunks::<KEY_WORDS>().0,
        new.as_chunks::<KEY_WORDS>().0,
    );
    if old.len() == new.len() {
        for (a, b) in old.iter().zip(new) {
            if same_draw(a, b) {
                cropped(a, b, &mut mark);
            } else {
                mark(area(a));
                mark(area(b));
            }
        }
        return;
    }
    let pair = |(a, b): &(&[u32; KEY_WORDS], &[u32; KEY_WORDS])| same_draw(*a, *b);
    let head = old.iter().zip(new).take_while(pair).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(pair)
        .count();
    for (a, b) in old[..head].iter().zip(new) {
        cropped(a, b, &mut mark);
    }
    for (a, b) in old[old.len() - tail..].iter().zip(&new[new.len() - tail..]) {
        cropped(a, b, &mut mark);
    }
    for k in &old[head..old.len() - tail] {
        mark(area(k));
    }
    for k in &new[head..new.len() - tail] {
        mark(area(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Font, Frame, Glyph, NO_CLIP};

    static A: Glyph = Glyph {
        w: 2,
        h: 3,
        left: 0,
        top: 3,
        advance: 4,
        cover: &[255; 6],
        sub: 0,
    };
    static FONT: Font = Font {
        line: 10,
        ascent: 8,
        first: b'A',
        glyphs: &[A, A, A],
        glow: None,
        glows: false,
        more: None,
    };

    fn keys(f: &Frame) -> std::vec::Vec<u32> {
        let mut out = [0; crate::MAX_CMDS * KEY_WORDS];
        let n = cmd_keys(f, &mut out).expect("room");
        out[..n * KEY_WORDS].to_vec()
    }
    fn marked(old: &Frame, new: &Frame) -> std::vec::Vec<Rect> {
        let mut v = std::vec::Vec::new();
        changed_areas(&keys(old), &keys(new), |r| v.push(r));
        v.retain(|r| !r.is_empty());
        v
    }
    fn fill(f: &mut Frame, x: u16, color: u32) {
        f.push(Cmd::Fill {
            r: Rect::new(x, 0, 10, 10),
            color,
        });
    }

    #[test]
    fn an_unchanged_list_marks_nothing_and_a_changed_command_only_itself() {
        let (mut a, mut b) = (Frame::new(), Frame::new());
        for f in [&mut a, &mut b] {
            fill(f, 0, 1);
            fill(f, 20, 2);
            fill(f, 40, 3);
        }
        assert!(marked(&a, &b).is_empty());
        b.clear();
        fill(&mut b, 0, 1);
        fill(&mut b, 20, 9);
        fill(&mut b, 40, 3);
        assert_eq!(marked(&a, &b), [Rect::new(20, 0, 10, 10); 2]);
    }

    #[test]
    fn a_command_added_or_taken_away_marks_only_its_area() {
        let (mut a, mut b) = (Frame::new(), Frame::new());
        fill(&mut a, 0, 1);
        fill(&mut a, 40, 3);
        fill(&mut b, 0, 1);
        fill(&mut b, 20, 2);
        fill(&mut b, 40, 3);
        assert_eq!(marked(&a, &b), [Rect::new(20, 0, 10, 10)]);
        assert_eq!(marked(&b, &a), [Rect::new(20, 0, 10, 10)]);
    }

    #[test]
    fn same_keys_is_exactly_the_kept_list() {
        let (mut a, mut b) = (Frame::new(), Frame::new());
        fill(&mut a, 0, 1);
        fill(&mut a, 20, 2);
        fill(&mut b, 0, 1);
        fill(&mut b, 20, 2);
        let k = keys(&a);
        assert!(same_keys(&b, &k));
        fill(&mut b, 40, 3);
        assert!(!same_keys(&b, &k), "a command more");
        assert!(!same_keys(&a, &k[..KEY_WORDS]), "a command fewer");
        b.clear();
        fill(&mut b, 0, 1);
        fill(&mut b, 20, 9);
        assert!(!same_keys(&b, &k), "one changed");
    }

    #[test]
    fn the_same_text_place_with_other_words_or_another_clip_is_a_change() {
        let font = &FONT;
        let (mut a, mut b) = (Frame::new(), Frame::new());
        a.text(0, 20, font, 1, b"AB");
        b.text(0, 20, font, 1, b"AC");
        assert_eq!(
            marked(&a, &b).len(),
            2,
            "same text store place, other bytes"
        );
        let (mut a, mut b) = (Frame::new(), Frame::new());
        a.clip(Some(Rect::new(0, 0, 5, 5)));
        fill(&mut a, 0, 1);
        b.clip(Some(NO_CLIP));
        fill(&mut b, 0, 1);
        // (what the first clip hid, and nothing it showed)
        let bands = [Rect::new(0, 5, 10, 5), Rect::new(5, 0, 5, 5)];
        assert_eq!(marked(&a, &b), bands);
        assert_eq!(marked(&b, &a), bands);
    }

    /// R809's cue on the X51v (today-0095): a list's window ended on a whole
    /// row and a key drawn under it, then whole again for a drag. Only the
    /// foot is painted again, never the rows above it.
    #[test]
    fn a_list_s_window_made_shorter_changes_only_its_foot() {
        let whole = list(0, None);
        let mut rest = list(0, None);
        rest.trim_list(260);
        rest.push(Cmd::Fill {
            r: Rect::new(200, 262, 80, 30),
            color: 9,
        });
        for m in [marked(&whole, &rest), marked(&rest, &whole)] {
            assert!(!m.is_empty());
            assert!(m.iter().all(|r| r.y >= 260), "{m:?}");
            assert!(m.iter().any(|r| r.bottom() >= 298), "{m:?}");
        }
    }

    /// Any two crops of one command: the marks cover each pixel only one
    /// shows, and none both show.
    #[test]
    fn a_crop_s_marks_are_exactly_the_difference() {
        let cut = |x, y, w, h| {
            let mut f = Frame::new();
            f.clip(Some(Rect::new(x, y, w, h)));
            fill(&mut f, 0, 1);
            f
        };
        for (p, q) in [
            ((0, 0, 10, 10), (2, 3, 4, 5)),
            ((0, 0, 4, 4), (6, 6, 4, 4)),
            ((0, 2, 10, 3), (3, 0, 2, 10)),
            ((1, 1, 5, 5), (3, 3, 7, 7)),
            ((0, 0, 10, 10), (50, 50, 5, 5)),
        ] {
            let m = marked(&cut(p.0, p.1, p.2, p.3), &cut(q.0, q.1, q.2, q.3));
            let has = |r: (u16, u16, u16, u16), x: u16, y: u16| {
                x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
            };
            for y in 0..10 {
                for x in 0..10 {
                    let one = has(p, x, y) != has(q, x, y);
                    let marked = m.iter().any(|r| has((r.x, r.y, r.w, r.h), x, y));
                    assert_eq!(one, marked, "{p:?} {q:?} at {x},{y}: {m:?}");
                }
            }
        }
    }

    /// A list at `offset` in a window at rows 100..300: rows of 20 at
    /// content rows `20 * k`, those meeting the window only (as apps skip
    /// the rest), row `odd` in another colour.
    fn list(offset: i32, odd: Option<i32>) -> Frame {
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 100),
            color: 7,
        });
        let win = Rect::new(0, 100, 480, 200);
        f.push(Cmd::Moving { r: win, offset });
        for k in 0..100 {
            let y = 100 + 20 * k - offset;
            if y + 20 <= 100 || y >= 300 {
                continue;
            }
            let color = if Some(k) == odd {
                0xFF00_00FF
            } else {
                0xFF00_FF00
            };
            f.push(Cmd::Fill {
                r: Rect::new(0, y as u16, 480, 18),
                color,
            });
        }
        f.push(Cmd::Clip { r: NO_CLIP });
        f
    }

    #[test]
    fn content_keys_follow_the_rows_not_the_screen() {
        let keys = |f: &Frame, first: i32| {
            let mut w = [0u32; 800];
            assert_eq!(
                content_keys(f, first, &mut w).map(|(_, o)| o),
                f.moving().map(|(_, o)| o)
            );
            let mut k = [0u64; 400];
            for (i, k) in k.iter_mut().enumerate() {
                *k = u64::from(w[2 * i + 1]) << 32 | u64::from(w[2 * i]);
            }
            k
        };
        let (a, b) = (list(0, None), list(37, None));
        let (ka, kb) = (keys(&a, 0), keys(&b, 0));
        // Rows both frames draw whole (content 40..200; 20..40 and 200..220
        // held rows the window cut in one frame and not the other) match.
        assert_eq!(ka[40..200], kb[40..200]);
        // Rows only one frame shows: the other's commands skipped them.
        assert_ne!(ka[237..240], kb[237..240]);
        // Each row its own key; the gap rows too (by their number).
        assert_ne!(ka[40], ka[60]);
        assert_ne!(ka[58], ka[59]);
        // A row recoloured changes only its own rows' keys.
        let kc = keys(&list(37, Some(5)), 0);
        for r in 40..200 {
            assert_eq!(kc[r] == kb[r], !(100..118).contains(&r), "row {r}");
        }
        // The window's columns are part of it; `first` places `out`.
        assert_eq!(keys(&b, 60)[0], kb[60]);
        let mut c = Frame::new();
        c.push(Cmd::Moving {
            r: Rect::new(8, 100, 400, 200),
            offset: 37,
        });
        c.push(Cmd::Fill {
            r: Rect::new(0, 103, 480, 18),
            color: 0xFF00_FF00,
        });
        assert_ne!(keys(&c, 0)[40], kb[40]);
        // No list: nothing.
        let mut k = [9u32; 4];
        assert_eq!(content_keys(&Frame::new(), 0, &mut k), None);
        assert_eq!(k, [9; 4]);
    }
}
