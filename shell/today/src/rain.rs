//! The radar's rain frames on the device (R184 step 2, sheet
//! docs/research/sheets/r184-radar-loop.md, way C).
//!
//! Iterate, don't imitate: web radars (RainViewer's own example, Leaflet,
//! MapLibre) keep every frame as a layer and blend map and rain on every
//! screen refresh; until now we blended every pixel on the CPU at every
//! loop step and wrote the whole map into 2700G memory again (run
//! today-0053: ~35 ms of CPU and a ~36 ms whole-screen redraw a step). Here
//! each frame is composed once, only in the bands of rows where it rains,
//! into RGB565 band slots in 2700G memory (a few large pictures taken when
//! Radar opens, handed out 42 rows at a time: no pool fragmentation); a
//! loop step only points the renderer's wallpaper bands at that frame's
//! slots and redraws the areas where the rain changed. The rain itself is
//! kept as the relay's answers (RPRN, rp_weather::rprn: a frame stitched and
//! run-length coded on the PC, ~11 KB, against 7.1 MB of 32-bit frames
//! before), expanded again only when a frame is composed (a look change,
//! or Radar opened again).

use rp_draw::Rect;
use rp_weather::maplayers::{Look, rain_over};
use rp_weather::radar::PAST;
use rp_weather::tiles::{VIEW_H, VIEW_W};

/// The bands' height: the view's 462 rows in 11 bands of 42.
pub const BAND_H: u16 = 42;
/// Bands in the view.
pub const BANDS: usize = 11;
const _: () = assert!(BAND_H as usize * BANDS == VIEW_H);
const _: () = assert!(BANDS <= rp_mbx_render::BANDS);

/// Tiles in a frame (the view's 3 x 3).
pub const TILES: usize = 9;

/// A rain frame composed over the map: each rainy band's slot in the
/// radar's band pictures ([`BandPool`]), and each band's rain columns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Composed {
    /// Per band, its slot (`None`: no rain there, the map shows).
    pub slots: [Option<u16>; BANDS],
    /// Per band, the columns it rains in (first, last).
    pub spans: [Option<(u16, u16)>; BANDS],
}

/// Bytes of the store's records before its arena: per row and tile where
/// its bytes are, each frame's row, each row's composed frame.
const AT: usize = 0;
const ORDER: usize = AT + PAST * TILES * 8;
const REC: usize = 1 + BANDS * 2 + BANDS * 4;
const COMPOSED: usize = ORDER + PAST;
/// Where the answers start in the store's bytes.
pub const DATA: usize = COMPOSED + PAST * REC;

/// The rain's answers, by frame (and tile: an RPRN frame is the first), in
/// one arena (compacted when full), and each frame's composed bands. Everything lives in the bytes
/// it is given (from the RAM pool, not the image's stack: P6, run
/// emu-today 2026-11-04 at 85% with these tables on the stack). Each
/// frame's records sit in a row; when RainViewer's list moves on only the
/// frame-to-row map changes (13 bytes, no copies).
pub struct Store<'a> {
    bytes: &'a mut [u8],
    top: usize,
}

impl<'a> Store<'a> {
    /// An empty store in `bytes` (more than [`DATA`] long, else it keeps
    /// nothing).
    #[must_use]
    pub fn new(bytes: &'a mut [u8]) -> Self {
        let n = bytes.len().min(DATA);
        bytes[..n].fill(0);
        let s = Self { bytes, top: DATA };
        if s.bytes.len() > DATA {
            for f in 0..PAST {
                s.bytes[ORDER + f] = f as u8;
            }
        }
        s
    }

    /// Its bytes back, what it kept gone (the radar's memory lent back to
    /// the kernel, os-slim R3).
    #[must_use]
    pub fn into_bytes(self) -> &'a mut [u8] {
        self.bytes
    }

    fn live(&self) -> bool {
        self.bytes.len() > DATA
    }

    fn at(&self, r: usize, k: usize) -> (usize, usize) {
        let i = AT + (r * TILES + k) * 8;
        let w = |j: usize| {
            u32::from_le_bytes([
                self.bytes[j],
                self.bytes[j + 1],
                self.bytes[j + 2],
                self.bytes[j + 3],
            ]) as usize
        };
        (w(i), w(i + 4))
    }

    fn set_at(&mut self, r: usize, k: usize, o: usize, n: usize) {
        let i = AT + (r * TILES + k) * 8;
        self.bytes[i..i + 4].copy_from_slice(&(o as u32).to_le_bytes());
        self.bytes[i + 4..i + 8].copy_from_slice(&(n as u32).to_le_bytes());
    }

    fn clear_row(&mut self, r: usize) {
        let i = AT + r * TILES * 8;
        self.bytes[i..i + TILES * 8].fill(0);
    }

    /// Frame `f`'s row.
    fn row(&self, f: usize) -> usize {
        usize::from(self.bytes[ORDER + f])
    }

    /// Keeps tile `k` of frame `f`. A tile the frame already has starts the
    /// frame afresh (it is being fetched again). False if the arena can't
    /// hold it even compacted.
    pub fn put(&mut self, f: usize, k: usize, png: &[u8]) -> bool {
        if f >= PAST || k >= TILES || png.is_empty() || !self.live() {
            return false;
        }
        let r = self.row(f);
        if self.at(r, k).1 != 0 {
            self.clear_row(r);
        }
        if self.top + png.len() > self.bytes.len() {
            self.compact();
        }
        let Some(dst) = self.bytes.get_mut(self.top..self.top + png.len()) else {
            return false;
        };
        dst.copy_from_slice(png);
        self.set_at(r, k, self.top, png.len());
        self.top += png.len();
        true
    }

    /// Forgets frame `f`'s tiles.
    pub fn clear(&mut self, f: usize) {
        if f < PAST && self.live() {
            self.clear_row(self.row(f));
        }
    }

    /// Tile `k` of frame `f`, if kept.
    #[must_use]
    pub fn tile(&self, f: usize, k: usize) -> Option<&[u8]> {
        if f >= PAST || k >= TILES || !self.live() {
            return None;
        }
        let (o, n) = self.at(self.row(f), k);
        (n != 0).then(|| &self.bytes[o..o + n])
    }

    /// RainViewer's list moved on (P7, `Shell::take_radar_moves`): frame
    /// `i` is now what frame `moves[i]` was (`u8::MAX`: none yet, given an
    /// emptied row). Returns the composed frames that went, by row (a bit
    /// each): the caller takes them ([`Self::take_row`]) and gives back
    /// their band slots.
    pub fn moved(&mut self, moves: &[u8; PAST]) -> u16 {
        if !self.live() {
            return 0;
        }
        let mut old = [0u8; PAST];
        old.copy_from_slice(&self.bytes[ORDER..ORDER + PAST]);
        let mut used = 0u16;
        for &j in moves {
            if let Some(&r) = old.get(usize::from(j)) {
                used |= 1 << r;
            }
        }
        let gone = !used & ((1 << PAST) - 1);
        let mut free = gone;
        for (i, &j) in moves.iter().enumerate() {
            self.bytes[ORDER + i] = match old.get(usize::from(j)) {
                Some(&r) => r,
                None => {
                    let r = free.trailing_zeros() as u8;
                    free &= !(1 << r);
                    self.clear_row(usize::from(r));
                    r
                }
            };
        }
        gone
    }

    /// Frame `f`'s composed bands.
    #[must_use]
    pub fn composed(&self, f: usize) -> Option<Composed> {
        (f < PAST && self.live())
            .then(|| self.rec(self.row(f)))
            .flatten()
    }

    /// Frame `f`'s composed bands set (`None`: none).
    pub fn set_composed(&mut self, f: usize, c: Option<Composed>) {
        if f < PAST && self.live() {
            self.set_rec(self.row(f), c);
        }
    }

    /// Frame `f`'s composed bands, taken.
    pub fn take_composed(&mut self, f: usize) -> Option<Composed> {
        let c = self.composed(f);
        self.set_composed(f, None);
        c
    }

    /// Row `r`'s composed bands, taken ([`Self::moved`]'s rows).
    pub fn take_row(&mut self, r: usize) -> Option<Composed> {
        if r >= PAST || !self.live() {
            return None;
        }
        let c = self.rec(r);
        self.set_rec(r, None);
        c
    }

    fn rec(&self, r: usize) -> Option<Composed> {
        let b = &self.bytes[COMPOSED + r * REC..COMPOSED + (r + 1) * REC];
        if b[0] == 0 {
            return None;
        }
        let w = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let mut c = Composed {
            slots: [None; BANDS],
            spans: [None; BANDS],
        };
        for k in 0..BANDS {
            c.slots[k] = Some(w(1 + 2 * k)).filter(|&s| s != u16::MAX);
            let (s, e) = (w(1 + 2 * BANDS + 4 * k), w(3 + 2 * BANDS + 4 * k));
            c.spans[k] = (s <= e).then_some((s, e));
        }
        Some(c)
    }

    fn set_rec(&mut self, r: usize, c: Option<Composed>) {
        let b = &mut self.bytes[COMPOSED + r * REC..COMPOSED + (r + 1) * REC];
        b.fill(0);
        let Some(c) = c else {
            return;
        };
        b[0] = 1;
        for k in 0..BANDS {
            let s = c.slots[k].unwrap_or(u16::MAX);
            b[1 + 2 * k..3 + 2 * k].copy_from_slice(&s.to_le_bytes());
            let (a, z) = c.spans[k].unwrap_or((1, 0));
            let i = 1 + 2 * BANDS + 4 * k;
            b[i..i + 2].copy_from_slice(&a.to_le_bytes());
            b[i + 2..i + 4].copy_from_slice(&z.to_le_bytes());
        }
    }

    /// PNG bytes held.
    #[must_use]
    pub fn used(&self) -> usize {
        if !self.live() {
            return 0;
        }
        (0..PAST)
            .flat_map(|r| (0..TILES).map(move |k| (r, k)))
            .map(|(r, k)| self.at(r, k).1)
            .sum()
    }

    /// Moves every kept tile to the arena's front, in place.
    fn compact(&mut self) {
        let mut top = DATA;
        loop {
            // The kept tile lowest in the arena at or past `top`.
            let next = (0..PAST)
                .flat_map(|r| (0..TILES).map(move |k| (r, k)))
                .map(|(r, k)| (r, k, self.at(r, k)))
                .filter(|&(_, _, (o, n))| n != 0 && o >= top)
                .min_by_key(|&(_, _, (o, _))| o);
            let Some((r, k, (o, n))) = next else {
                break;
            };
            self.bytes.copy_within(o..o + n, top);
            self.set_at(r, k, top, n);
            top += n;
        }
        self.top = top;
    }
}

/// Band pictures at most (each up to [`SLOTS_PER_PIC`] bands: a picture is
/// at most 2048 rows): [`PICS_A_ROUND`] for each of [`ROUNDS`].
pub const PICS: usize = PICS_A_ROUND * ROUNDS;
/// Band pictures one round adds at most.
pub const PICS_A_ROUND: usize = 2;
/// Radar's room is taken a round at a time, the next only once the rain has
/// filled what it has: what is free, then what a page of Weather's gives up
/// ([`page_lent`]). A page not borrowed is there at once as Radar is left.
pub const ROUNDS: usize = 4;
/// Bytes of 2700G memory a band slot takes.
pub const SLOT_BYTES: u32 = BAND_H as u32 * VIEW_W as u32 * 2;

/// The page whose picture round `r` takes: Hourly (57 slots' worth, and the
/// largest), 10 Day (16), and last Now (16), where Radar is mostly left for
/// (3 times of 4 in the X51v's log today-0303).
#[must_use]
pub const fn page_lent(r: usize) -> Option<usize> {
    match r {
        1 => Some(1),
        2 => Some(2),
        3 => Some(0),
        _ => None,
    }
}

/// How many slots the next band picture is asked for, `want` still wanted
/// and `largest` bytes the largest block free: 0 when it isn't worth one
/// (six bands, or all that is wanted).
#[must_use]
pub fn pic_slots(want: u16, largest: u32) -> u16 {
    let fits = u16::try_from(largest / SLOT_BYTES).unwrap_or(u16::MAX);
    let n = want.min(SLOTS_PER_PIC).min(fits);
    if n >= want.min(6) { n } else { 0 }
}
/// Band slots in one picture (48 x 42 = 2,016 rows).
pub const SLOTS_PER_PIC: u16 = 48;
/// Band slots wanted: every band of every frame.
pub const SLOTS: u16 = (PAST * BANDS) as u16;
const _: () = assert!(SLOTS <= SLOTS_PER_PIC * PICS as u16);

/// The band slots in the radar's pictures (`H`: the graphics service's
/// picture handle): which are free, and where each lies.
pub struct BandPool<H> {
    pics: [Option<(H, u16)>; PICS],
    free: [u64; PICS],
}

impl<H: Copy> BandPool<H> {
    /// No pictures yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pics: [None; PICS],
            free: [0; PICS],
        }
    }

    /// Picture `h`, `bands` slots tall, added (all free); false if there
    /// is no room for another.
    pub fn add(&mut self, h: H, bands: u16) -> bool {
        let bands = bands.min(SLOTS_PER_PIC);
        let Some(k) = self.pics.iter().position(Option::is_none) else {
            return false;
        };
        self.pics[k] = Some((h, bands));
        self.free[k] = if bands == 64 {
            u64::MAX
        } else {
            (1u64 << bands) - 1
        };
        true
    }

    /// The pictures (to give back), the pool emptied.
    pub fn take_pics(&mut self) -> [Option<H>; PICS] {
        self.free = [0; PICS];
        core::array::from_fn(|k| self.pics[k].take().map(|p| p.0))
    }

    /// Slots in all.
    #[must_use]
    pub fn total(&self) -> u16 {
        self.pics.iter().flatten().map(|p| p.1).sum()
    }

    /// Slots free.
    #[must_use]
    pub fn free(&self) -> u16 {
        self.free.iter().map(|f| f.count_ones() as u16).sum()
    }

    /// A free slot, now taken.
    pub fn take(&mut self) -> Option<u16> {
        let k = self.free.iter().position(|&f| f != 0)?;
        let b = self.free[k].trailing_zeros() as u16;
        self.free[k] &= !(1 << b);
        Some(k as u16 * SLOTS_PER_PIC + b)
    }

    /// Slot `s` given back.
    pub fn give(&mut self, s: u16) {
        let (k, b) = (usize::from(s / SLOTS_PER_PIC), s % SLOTS_PER_PIC);
        if let (Some(f), Some(Some((_, n)))) = (self.free.get_mut(k), self.pics.get(k))
            && b < *n
        {
            *f |= 1 << b;
        }
    }

    /// Slot `s`'s picture and first row.
    #[must_use]
    pub fn at(&self, s: u16) -> Option<(H, u16)> {
        let (k, b) = (usize::from(s / SLOTS_PER_PIC), s % SLOTS_PER_PIC);
        let (h, n) = (*self.pics.get(k)?)?;
        (b < n).then_some((h, b * BAND_H))
    }
}

impl<H: Copy> Default for BandPool<H> {
    fn default() -> Self {
        Self::new()
    }
}

/// Per band, the columns where `rain` (the view, ARGB) has any rain
/// (first, last), or `None`.
#[must_use]
pub fn bands_of(rain: &[u32]) -> [Option<(u16, u16)>; BANDS] {
    let mut out = [None; BANDS];
    for (b, o) in out.iter_mut().enumerate() {
        let mut span: Option<(u16, u16)> = None;
        for y in b * BAND_H as usize..(b + 1) * BAND_H as usize {
            let Some(row) = rain.get(y * VIEW_W..(y + 1) * VIEW_W) else {
                break;
            };
            let first = row.iter().position(|c| c >> 24 != 0);
            let last = row.iter().rposition(|c| c >> 24 != 0);
            if let (Some(a), Some(z)) = (first, last) {
                let (a, z) = (a as u16, z as u16);
                span = Some(span.map_or((a, z), |(s, e)| (s.min(a), e.max(z))));
            }
        }
        *o = span;
    }
    out
}

/// A composed row (or a run of one): the rain (`rain`, ARGB) over the map (`map`, opaque) in
/// `look`, as RGB565 two pixels a word (the left one low), the screen's
/// top bits as the renderer's own wallpaper rows.
pub fn row565(map: &[u32], rain: &[u32], look: Look, out: &mut [u32]) {
    let px = |x: usize| {
        let m = map.get(x).copied().unwrap_or(0);
        let c = rain.get(x).copied().unwrap_or(0);
        rp_mbx_render::to565(rain_over(m, c, look))
    };
    for (i, w) in out.iter_mut().enumerate().take(VIEW_W / 2) {
        *w = u32::from(px(2 * i)) | u32::from(px(2 * i + 1)) << 16;
    }
}

/// The desktop widget's picture ([`rp_app::kit::RADAR_PIC`]): the middle of
/// the view, `rain` over `map` in `look` (none: the map alone), RGB565, the
/// low byte first. False if `out` is too short.
#[must_use]
pub fn widget(map: &[u32], rain: Option<&[u32]>, look: Look, out: &mut [u8]) -> bool {
    let (w, h) = rp_app::kit::RADAR_PIC;
    let (w, h) = (usize::from(w), usize::from(h));
    let (left, top) = ((VIEW_W - w) / 2, (VIEW_H - h) / 2);
    let Some(out) = out.get_mut(..w * h * 2) else {
        return false;
    };
    for (y, row) in out.chunks_exact_mut(w * 2).enumerate() {
        let at = (top + y) * VIEW_W + left;
        for (x, px) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let m = map.get(at + x).copied().unwrap_or(0);
            let c = rain.and_then(|r| r.get(at + x)).copied().unwrap_or(0);
            *px = rp_mbx_render::to565(rain_over(m, c, look)).to_le_bytes();
        }
    }
    true
}

/// Areas a loop step redraws at most.
pub const AREAS: usize = rp_mbx_render::WALL_BOXES;

/// The screen a switch from frame bands `a` to `b` changes (the view's
/// top at screen row `top`): each band either rains in, across the columns
/// either does; neighbouring bands joined where that wastes under a
/// quarter of their area, the rest kept apart (rain at the left of one band
/// and the right of the next: two areas, not their bounding box), at most
/// [`AREAS`] (the last takes the rest). Empty where neither has rain.
#[must_use]
pub fn changed(
    a: &[Option<(u16, u16)>; BANDS],
    b: &[Option<(u16, u16)>; BANDS],
    top: u16,
) -> ([Rect; AREAS], usize) {
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut out = [Rect::new(0, 0, 0, 0); AREAS];
    let mut n = 0;
    for k in 0..BANDS {
        let span = match (a[k], b[k]) {
            (Some((s, e)), Some((s2, e2))) => Some((s.min(s2), e.max(e2))),
            (x, y) => x.or(y),
        };
        let Some((s, e)) = span else {
            continue;
        };
        let band = Rect::new(s, top + k as u16 * BAND_H, e - s + 1, BAND_H);
        if n > 0 {
            let last = out[n - 1];
            let joined = last.union(&band);
            let adjacent = last.y + last.h == band.y;
            if n == AREAS || adjacent && area(&joined) * 4 <= (area(&last) + area(&band)) * 5 {
                out[n - 1] = joined;
                continue;
            }
        }
        out[n] = band;
        n += 1;
    }
    (out, n)
}

/// The frame whose rain is on the map: `want` once it is composed; while it
/// is still `coming`, the one `up` now stays. The loop begins at its oldest
/// frame, which heavy rain leaves no room to have ready, and the map was
/// bare until it was (emu-radar-loop, 2026-12-26: "frame None shown").
/// None wanted, lost, or with no room to come: no rain, as the page says.
#[must_use]
pub fn on_map(
    want: Option<usize>,
    up: Option<usize>,
    composed: impl Fn(usize) -> bool,
    coming: impl Fn(usize) -> bool,
) -> Option<usize> {
    let w = want?;
    if composed(w) {
        want
    } else {
        up.filter(|&u| coming(w) && composed(u))
    }
}

/// Which frame of the loop is composed next, and whether there is no room
/// for all of them ([`next_frame`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Next {
    /// The frame to begin; `None`: nothing to do, or nothing can be done.
    pub frame: Option<usize>,
    /// With no room for all, the frame the loop shows after this one.
    pub ahead: Option<usize>,
    /// No room for every frame: the loop plays, composing as it comes round.
    pub full: bool,
}

/// The next frame to compose, of those in (`have`) and not yet composed
/// (`done`), a bit each: the one to show first; with no room for all
/// (`full`, R1009) the loop's next; else the newest. `free` of `total` band
/// slots are free.
///
/// R1180: the last slot taken with frames still to compose is no room, as a
/// slot refused is. It was learned only from a refusal, and with no slot
/// left nothing asked: a rain that filled the 48 slots to the last one left
/// the loop waiting for good (emu-radar-loop, 2026-12-26, Radar opened again).
#[must_use]
pub fn next_frame(
    want: Option<usize>,
    have: u16,
    done: u16,
    full: bool,
    free: usize,
    total: usize,
) -> Next {
    let needed = |f: usize| have & !done & 1 << f != 0;
    let full = full || (total > 0 && free == 0 && have & !done != 0);
    let frames_in = 16 - have.leading_zeros() as usize;
    let ahead = want.filter(|_| full).and_then(|w| {
        (1..frames_in.max(1))
            .map(|k| (w + k) % frames_in.max(1))
            .find(|&f| have & 1 << f != 0)
    });
    let frame = want
        .filter(|&w| needed(w))
        .or_else(|| ahead.filter(|&f| needed(f)))
        .or_else(|| (0..PAST).rev().find(|&f| needed(f) && !full && free > 0));
    Next { frame, ahead, full }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many bands of rain the frames have, the loop comes to play:
    /// every frame composed, or no room said. A rain that fills the slots to
    /// the last one says so too (R1180: it waited for good).
    #[test]
    fn the_loop_never_waits_on_slots_that_are_all_taken() {
        let have = (1u16 << PAST) - 1;
        for total in [36usize, 48, 143] {
            for shown in 0..PAST {
                let mut exact = 0;
                for each in 1..=BANDS {
                    for odd in 0..PAST {
                        // `odd` frames have one band fewer
                        let bands = |f: usize| each - usize::from(f < odd && each > 1);
                        let (mut done, mut free, mut full) = (0u16, total, false);
                        // (each frame begun once at most before it is settled)
                        for _ in 0..=PAST {
                            let n = next_frame(Some(shown), have, done, full, free, total);
                            full = n.full;
                            let Some(f) = n.frame.filter(|_| !full) else {
                                break;
                            };
                            if bands(f) > free {
                                full = true;
                            } else {
                                free -= bands(f);
                                done |= 1 << f;
                            }
                        }
                        exact += u32::from(free == 0 && done != have);
                        assert!(full || done == have, "{total} {shown} {each} {odd}");
                        if full && done & 1 << shown != 0 {
                            let n = next_frame(Some(shown), have, done, true, free, total);
                            assert_eq!(n.ahead, Some((shown + 1) % PAST));
                        }
                    }
                }
                assert!(
                    total == 143 || exact > 0,
                    "a rain that fills {total} exactly"
                );
            }
        }
        // no slots yet (the pages not asked for their room): nothing begun
        // behind the one shown, and no room is not said
        let n = next_frame(None, have, 0, false, 0, 0);
        assert_eq!((n.frame, n.full), (None, false));
    }

    #[test]
    fn the_store_keeps_moves_and_compacts_without_losing_a_tile() {
        let mut arena = vec![0u8; DATA + 64];
        let mut s = Store::new(&mut arena);
        assert!(s.put(0, 0, &[1; 10]));
        assert!(s.put(0, 1, &[2; 10]));
        assert!(s.put(1, 0, &[3; 20]));
        assert_eq!(s.used(), 40);
        // Frame 0 fetched again: its old tiles forgotten.
        assert!(s.put(0, 0, &[4; 10]));
        assert_eq!(s.tile(0, 1), None);
        // Room only after compaction (10 + 20 kept, 30 more).
        assert!(s.put(2, 0, &[5; 30]));
        assert_eq!(s.tile(0, 0), Some(&[4u8; 10][..]));
        assert_eq!(s.tile(1, 0), Some(&[3u8; 20][..]));
        assert_eq!(s.tile(2, 0), Some(&[5u8; 30][..]));
        assert!(!s.put(3, 0, &[6; 10]), "full even compacted");
        assert!(!s.put(PAST, 0, &[6; 1]) && !s.put(0, TILES, &[6; 1]));
        // Composed bands go with their frame.
        let c = |n: u16| Composed {
            slots: [Some(n); BANDS],
            spans: [Some((n, n + 1)); BANDS],
        };
        s.set_composed(0, Some(c(5)));
        s.set_composed(1, Some(c(7)));
        let mut half = c(9);
        half.slots[3] = None;
        half.spans[4] = None;
        s.set_composed(2, Some(half));
        assert_eq!(s.composed(2), Some(half), "every field kept");
        // The list moves on: frame 0 is gone, 1 and 2 move down.
        let mut m = [u8::MAX; PAST];
        m[0] = 1;
        m[1] = 2;
        let gone = s.moved(&m);
        assert_eq!(
            gone.count_ones(),
            PAST as u32 - 2,
            "every row but the two kept"
        );
        let went: Vec<_> = (0..PAST)
            .filter(|&r| gone & 1 << r != 0)
            .filter_map(|r| s.take_row(r))
            .collect();
        assert_eq!(went, vec![c(5)], "frame 0's bands to give back");
        assert_eq!(s.composed(0), Some(c(7)));
        assert_eq!(s.take_composed(1), Some(half));
        assert_eq!(s.composed(1), None);
        assert_eq!(s.tile(0, 0), Some(&[3u8; 20][..]));
        assert_eq!(s.tile(1, 0), Some(&[5u8; 30][..]));
        assert_eq!(s.tile(2, 0), None);
        assert!(s.put(2, 0, &[7; 10]), "the old frame's room reused");
        assert_eq!(s.tile(1, 0), Some(&[5u8; 30][..]));
        // Too small to hold its own records: keeps nothing, never panics.
        let mut tiny = [0u8; 16];
        let mut t = Store::new(&mut tiny);
        assert!(!t.put(0, 0, &[1]));
        assert_eq!((t.tile(0, 0), t.composed(0), t.used()), (None, None, 0));
    }

    #[test]
    fn bands_find_the_rain_and_the_change_covers_both_frames() {
        let mut rain = vec![0u32; VIEW_W * VIEW_H];
        rain[5 * VIEW_W + 100] = 0x4000_FF00;
        rain[40 * VIEW_W + 300] = 0xFF00_FF00;
        rain[461 * VIEW_W + 479] = 0x0100_0000;
        let b = bands_of(&rain);
        assert_eq!(b[0], Some((100, 300)));
        assert_eq!(b[BANDS - 1], Some((479, 479)));
        assert!(b[1..BANDS - 1].iter().all(Option::is_none));
        let mut none = [None; BANDS];
        assert_eq!(changed(&none, &none, 70).1, 0, "no rain: nothing redrawn");
        none[2] = Some((10, 20));
        let (r, n) = changed(&b, &none, 70);
        // Bands 0, 2 and 10 apart: three areas, each its own columns.
        assert_eq!(n, 3);
        assert_eq!(r[0], Rect::new(100, 70, 201, BAND_H));
        assert_eq!(r[1], Rect::new(10, 70 + 2 * BAND_H, 11, BAND_H));
        assert_eq!(r[2], Rect::new(479, 70 + 10 * BAND_H, 1, BAND_H));
        // Neighbours with like columns join; more than AREAS go in the last.
        let wide = [Some((0, 479)); BANDS];
        assert_eq!(
            changed(&wide, &none, 70),
            (
                [
                    Rect::new(0, 70, 480, 462),
                    Rect::new(0, 0, 0, 0),
                    Rect::new(0, 0, 0, 0),
                    Rect::new(0, 0, 0, 0)
                ],
                1
            )
        );
        let zig: [Option<(u16, u16)>; BANDS] =
            core::array::from_fn(|k| Some(if k % 2 == 0 { (0, 9) } else { (470, 479) }));
        let (z, zn) = changed(&zig, &zig, 70);
        assert_eq!(zn, AREAS);
        let covered: u32 = (0..BANDS as u16)
            .map(|k| Rect::new(0, 70 + k * BAND_H, 480, BAND_H))
            .map(|band| {
                z[..zn]
                    .iter()
                    .map(|r| u32::from(r.intersect(&band).w))
                    .sum::<u32>()
            })
            .min()
            .unwrap_or(0);
        assert!(covered >= 10, "every band's rain inside an area");
    }

    /// The X51v's own rains (today-0303) against its own room (1.6 MB free,
    /// Hourly's picture 2,296,320 bytes, the others' 658,560): the light
    /// one, which filled 56 slots, now borrows Hourly's alone; the heavy one
    /// ends with as much room as before (119).
    #[test]
    fn pages_are_borrowed_only_as_the_rain_fills_the_room() {
        let blocks = [1_620_000u32, 2_296_320, 658_560, 658_560];
        let rounds = |needed: u16| {
            let mut p: BandPool<u8> = BandPool::new();
            let mut lent = 0u8;
            for (r, mut left) in blocks.into_iter().enumerate() {
                if r > 0 && p.total() >= needed {
                    break;
                }
                lent |= page_lent(r).map_or(0, |i| 1 << i);
                for _ in 0..PICS_A_ROUND {
                    let n = pic_slots(SLOTS - p.total(), left);
                    if n == 0 {
                        break;
                    }
                    assert!(p.add(0, n));
                    left -= u32::from(n) * SLOT_BYTES;
                }
            }
            (lent, p.total())
        };
        assert_eq!(rounds(0), (0, 40));
        assert_eq!(rounds(40).0, 0, "no page");
        assert_eq!(rounds(56), (0b010, 96), "Hourly's");
        let (lent, room) = rounds(118);
        assert!(lent == 0b111 && room >= 119, "{lent:#b} {room}");
    }

    #[test]
    fn a_band_picture_is_as_large_as_fits_and_never_a_scrap() {
        assert_eq!(pic_slots(143, 10_000_000), 48);
        assert_eq!(pic_slots(143, SLOT_BYTES * 21 + 5), 21);
        assert_eq!(pic_slots(143, SLOT_BYTES * 5), 0);
        assert_eq!(pic_slots(3, SLOT_BYTES * 5), 3, "the last few");
        assert_eq!((pic_slots(0, SLOT_BYTES), pic_slots(3, 0)), (0, 0));
    }

    #[test]
    fn the_band_pool_hands_out_each_slot_once_and_takes_it_back() {
        let mut p: BandPool<u8> = BandPool::new();
        assert_eq!(p.take(), None, "no pictures");
        assert!(p.add(7, 2) && p.add(9, 48));
        assert_eq!((p.total(), p.free()), (50, 50));
        let a = p.take().unwrap();
        let b = p.take().unwrap();
        let c = p.take().unwrap();
        assert_eq!(p.at(a), Some((7, 0)));
        assert_eq!(p.at(b), Some((7, BAND_H)));
        assert_eq!(
            p.at(c),
            Some((9, 0)),
            "the second picture once the first is full"
        );
        assert_eq!(p.at(SLOTS_PER_PIC - 1), None, "past the first's slots");
        p.give(b);
        assert_eq!(p.take(), Some(b));
        p.give(SLOTS_PER_PIC - 1);
        assert_eq!(p.free(), 47, "a slot that isn't one is never handed out");
        for h in 2..PICS {
            assert!(p.add(h as u8, 1));
        }
        assert!(!p.add(2, 1), "no more than its places");
        let all = p.take_pics();
        assert_eq!((all[0], all[1], all[2]), (Some(7), Some(9), Some(2)));
        assert!(all.iter().all(Option::is_some));
        assert_eq!((p.total(), p.take()), (0, None));
    }

    #[test]
    fn the_rain_stays_until_the_next_frame_is_ready() {
        // the loop's first step: 12 up, 0 not composed yet, 5 to 12 ready
        let ready = |f: usize| f >= 5;
        let all = |_: usize| true;
        assert_eq!(on_map(Some(0), Some(12), ready, all), Some(12));
        assert_eq!(on_map(Some(0), Some(12), |f| f != 1, all), Some(0));
        // none up yet, or its bands gone: nothing to keep
        assert_eq!(on_map(Some(0), None, ready, all), None);
        assert_eq!(on_map(Some(0), Some(1), ready, all), None);
        // the wanted one lost or without room, or none wanted: no rain
        // passed off as another hour's
        assert_eq!(on_map(Some(0), Some(12), ready, |_| false), None);
        assert_eq!(on_map(None, Some(12), ready, all), None);
    }

    /// A composed row is what the renderer's wallpaper would hold for the
    /// same map and rain: today's blend on Night, the look's factor on the
    /// light maps, truncated to RGB565.
    #[test]
    fn a_composed_row_is_the_rain_over_the_map_at_16_bits() {
        let map = [0xFF22_282Eu32; VIEW_W];
        let mut rain = [0u32; VIEW_W];
        rain[1] = 0x8C3C_BE50;
        let mut out = [0u32; VIEW_W / 2];
        row565(&map, &rain, Look::Night, &mut out);
        let m = u32::from(rp_mbx_render::to565(0xFF22_282E));
        let r = u32::from(rp_mbx_render::to565(rain_over(
            0xFF22_282E,
            0x8C3C_BE50,
            Look::Night,
        )));
        assert_eq!(out[0], m | r << 16);
        assert_eq!(out[1], m | m << 16);
        let mut paper = [0u32; VIEW_W / 2];
        row565(&map, &rain, Look::Paper, &mut paper);
        assert_ne!(paper[0], out[0], "stronger on the light map");
    }
}
