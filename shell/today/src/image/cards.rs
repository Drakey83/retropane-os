//! The task switcher's cards (R479, docs/design/multitasking.md): each open
//! app's picture, halved by the 2700G from the screen as the app is left,
//! and the stack of them drawn as one 3D scene.
//!
//! Rule 0: Android and iOS keep a stored screenshot a task and decode it as
//! the switcher opens; Vista's Flip 3D drew every window live. Ours takes
//! the picture from the screen already drawn (no app asked, no CPU work)
//! and the 3D core moves it: a frame of the switcher is a few quads.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::switcher::{APPS as WARM, Card, Switcher};

/// The quads a frame sets at most: every app's card (its empty window's two
/// pieces and its picture coming up over them) and the glow's ring.
const SLOTS: usize = 3 * WARM + 4;
/// How many apps have an empty window (finding 20), and how many rows of it
/// at half size are the app's own ([`Cards::heads`]).
const NAMED: usize = rp_app::system::APPS.len();
const HEAD: u16 = rp_app::EMPTY_HEAD / 2;
/// The rows of a card at half size, all of them.
const HIGH: f32 = 282.0;
/// An app's picture comes up over its empty window in so long (ticks).
const COME: u32 = 200 * 3_250;

/// One piece of a card: its picture, the rows of the card it covers (of
/// 1), its place in that picture, and how solid it is.
#[derive(Clone, Copy)]
struct Piece {
    pic: Handle,
    rows: (f32, f32),
    part: (f32, f32, f32, f32),
    alpha: f32,
}

impl Piece {
    /// Its quad on card `c`, of whose rows only those above `k` show.
    fn quad(&self, c: &Card, k: f32) -> Option<rp_graphics::Quad> {
        let (a, b) = self.rows;
        let end = b.min(k);
        if end <= a {
            return None;
        }
        let (x, y, w, h) = c.rect;
        let (l, t, r, foot) = self.part;
        let cut = Card {
            rect: (x, y + h * a, w, h * end - h * a),
            alpha: c.alpha * self.alpha,
            ..*c
        };
        let at = cut.corners(1.0, rp_mbx3d_render::SUB, rp_ring::TOP as f32);
        let foot = t + (foot - t) * (end - a) / (b - a);
        let tint = cut.tint();
        Some(textured(
            at,
            self.pic,
            (l, t, r, foot),
            tint,
            tint >> 24 != 0xFF,
        ))
    }
}

/// What an app's picture is halved from.
#[derive(Clone, Copy)]
pub(super) enum From {
    /// A screen, the app's on it now.
    Screen(rp_graphics::Shot),
    /// The screen kept whole as the app was left ([`Cards::left`]).
    Whole(Handle),
}

/// The pictures and the scene.
#[derive(Default)]
pub(super) struct Cards {
    pics: [Option<Handle>; WARM],
    /// The app on the screen with nothing over it, as last seen.
    shown: Option<u8>,
    /// The app just left and its screen, whole, kept to be halved once
    /// nothing moves.
    /// (`true`: in the look still shown).
    left: Option<(u8, Handle, bool)>,
    pub(super) open: bool,
    /// Refused this opening: said once, not tried every pass.
    refused: bool,
    /// Pictures in a look or a glass since changed, to be drawn again, and
    /// those that couldn't be (a bit an app): tried again at the next
    /// change or the app's next opening.
    stale: u32,
    failed: u32,
    /// Pictures the install's card holds (a bit an app, ADR-0044), those
    /// newer than what it holds, and those it couldn't give back.
    on_card: u32,
    dirty: u32,
    lost: u32,
    /// Since when a film waits for pictures to be on the card (ticks).
    hurry: Option<u32>,
    /// The cards last set wait for the end of a render they were set beside.
    beside: bool,
    /// The cards as last set, and how bright the front one's glow was.
    drawn: ([Option<Card>; WARM], f32),
    frames: u32,
    worst: u32,
    /// Which frame of the opening that was.
    worst_at: u32,
    sum: u32,
    last: Option<u32>,
    /// The cards on the screen as the scene closed, for a flick to Today,
    /// and the picture of what its card lay on, held as long as it flies.
    closed: Option<([Option<Card>; WARM], f32)>,
    under: Option<Handle>,
    /// What a screen recording is told, taken each pass.
    pub(super) notes: CardNotes,
    /// Pictures the recorder still reads out (a bit an app): a new one goes
    /// beside, the old kept in `retired` until read.
    pub(super) owed: u32,
    pub(super) retired: [Option<Handle>; WARM],
    /// The apps' empty windows at half size: every app's icon and name in
    /// one picture, [`HEAD`] rows each, and what lies under them, alike for
    /// all, once. Whose head is there, and whose is of a look or a glass
    /// since changed (a bit an app).
    ///
    /// Rule 0: iOS and Android keep a launch picture an app; eleven whole
    /// ones here are 1.6 MB, these 372 KB, drawn by the OS's own glass in
    /// the look now.
    heads: Option<Handle>,
    under_heads: Option<Handle>,
    named: u32,
    old_names: u32,
    /// When a picture came with its card up, to come up over the empty
    /// window (ticks); `still`: at once (Settings' Movement).
    came_at: [Option<u32>; WARM],
    still: bool,
}

/// The cards' changes since the last pass: pictures taken from the shown
/// screen, from the kept one, or gone (a bit an app, the last change
/// counts), and the frame set ([`rp_capture::event::CARDS`]'s bytes).
#[derive(Clone, Copy)]
pub(super) struct CardNotes {
    pub(super) shown: u32,
    pub(super) kept: u32,
    pub(super) gone: u32,
    pub(super) frame: [u8; rp_capture::cards::MAX],
    /// The frame's bytes; 0: none set.
    pub(super) n: u8,
}

impl Default for CardNotes {
    fn default() -> Self {
        Self {
            shown: 0,
            kept: 0,
            gone: 0,
            frame: [0; rp_capture::cards::MAX],
            n: 0,
        }
    }
}

impl CardNotes {
    /// App `n`'s picture changed to `how` (one of the bit sets).
    fn changed(&mut self, n: usize, how: fn(&mut Self) -> &mut u32) {
        let b = 1u32 << n;
        for m in [&mut self.shown, &mut self.kept, &mut self.gone] {
            *m &= !b;
        }
        *how(self) |= b;
    }
}

impl CardNotes {
    /// Quad `q` of the frame being set: app `app`'s card, or the glow.
    fn tell(&mut self, app: Option<u8>, q: &rp_graphics::Quad, tint: u32) {
        let at = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let (a, b) = (q.corners[0], q.corners[2]);
        let n = usize::from(self.n);
        if let Some(to) = self.frame.get_mut(n..n + rp_capture::cards::QUAD) {
            let q = rp_capture::cards::Quad {
                app,
                alpha: (tint >> 24) as u8,
                lit: tint as u8,
                at: [at(a.x), at(a.y), at(b.x), at(b.y)],
            };
            to.copy_from_slice(&q.bytes());
            self.n += rp_capture::cards::QUAD as u8;
        }
    }
}

const _: () = assert!(WARM == rp_capture::cards::APPS && WARM == rp_today::facecard::APPS);

impl Cards {
    /// The 2700G's memory is new (back from a game): nothing is held.
    pub(super) fn forget(&mut self) {
        *self = Self {
            // (what the card holds of them outlives a game)
            on_card: self.on_card & !self.dirty,
            ..Self::default()
        };
        self.notes.gone = u32::MAX;
    }

    /// The next picture newer than the card's, to be written.
    pub(super) fn to_card(&self) -> Option<usize> {
        (0..WARM).find(|&n| self.dirty & 1 << n != 0 && self.pics[n].is_some())
    }

    /// Whether app `n`'s picture is newer than the card's.
    pub(super) fn newer(&self, n: usize) -> bool {
        self.dirty & 1 << n != 0
    }

    /// App `n`'s picture is going to the card, or `kept` there now.
    pub(super) fn on_card(&mut self, n: usize, kept: bool) {
        let bit = 1 << n;
        self.dirty &= !bit;
        self.lost &= !bit;
        self.on_card &= !bit;
        self.on_card |= u32::from(kept) << n;
    }

    /// App `n`'s picture was going to the card and was stopped.
    pub(super) fn cut_off(&mut self, n: usize) {
        self.dirty |= 1 << n;
    }

    /// Whether a film waits for pictures of apps put away to be on the card
    /// (they can't be drawn again): at most three seconds, then it does
    /// without them. `going`: one is on its way there.
    pub(super) fn waited_for(&mut self, going: bool) -> bool {
        const LONGEST: u32 = 3 * 3_250_000;
        let due = going
            || (0..WARM).any(|n| {
                self.dirty & 1 << n != 0 && self.pics[n].is_some() && rp_kernel_os::room_len(n) == 0
            });
        let now = rt::ticks();
        let since = *self.hurry.get_or_insert(now);
        due && now.wrapping_sub(since) < LONGEST
    }

    /// The film has its frames, or is refused.
    pub(super) fn waited(&mut self) {
        self.hurry = None;
    }

    /// Whether a film waits for them.
    pub(super) fn hurried(&self) -> bool {
        self.hurry.is_some()
    }

    /// The card is asked again for what it couldn't give (there may be room).
    pub(super) fn ask_again(&mut self) {
        self.lost = 0;
    }

    /// App `n`'s picture, back from the card; `None`: it couldn't come.
    /// What isn't wanted after all (it was taken again meanwhile): to be
    /// freed.
    pub(super) fn came(&mut self, n: usize, h: Option<Handle>) -> Option<Handle> {
        let Some(h) = h else {
            self.lost |= 1 << n;
            return None;
        };
        if self.pics[n].is_some() {
            return Some(h);
        }
        self.pics[n] = Some(h);
        if self.open && !self.still && self.named & 1 << n != 0 {
            self.came_at[n] = Some(rt::ticks());
        }
        // (a newer one was never written: this one until it is drawn again)
        self.stale |= self.dirty & 1 << n;
        self.dirty &= !(1 << n);
        self.notes.changed(n, |m| &mut m.kept);
        // (set again, with it)
        self.drawn = ([None; WARM], -1.0);
        None
    }

    /// App `n`'s picture.
    pub(super) fn picture(&self, n: usize) -> Option<Handle> {
        self.pics.get(n).copied().flatten()
    }

    /// The look or the glass changed: every picture is of the old one.
    pub(super) fn look_changed(&mut self) {
        (self.stale, self.failed) = (u32::MAX, 0);
        self.old_names = self.named;
        if let Some((.., now)) = &mut self.left {
            *now = false;
        }
    }
}

impl Ring {
    /// An app's picture taken as the screen stops showing it alone, and let
    /// go with the app.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn cards_watch(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        shell: &Shell,
        clock: &mut TickClock,
    ) {
        self.apps.still = !shell.motion_allowed();
        let now = shell.app_shown();
        // the app left last, halved while nothing moves (nor while a scene is
        // up: it can't be then, and the stack shows it whole)
        if self.apps.left.is_some()
            && !self.open
            && !self.apps.open
            && now == self.apps.shown
            && !shell.animating()
            && !shell.needs_frame()
            && !gfx.busy()
            && !gfx.commit_pending()
            && gfx.layer().is_none()
            && !gfx.plane_lent()
        {
            self.cards_halve(gfx, clock);
        }
        let Some(was) = self.apps.shown.filter(|_| now != self.apps.shown) else {
            self.apps.shown = now;
            return;
        };
        self.apps.shown = now;
        // (by need: a picture only while its app is open)
        let open = shell.open_apps();
        for (n, h) in self.apps.pics.iter_mut().enumerate() {
            if open.apps().contains(&(n as u8)) {
                continue;
            }
            // (what the card holds of it was that opening's)
            self.apps.on_card &= !(1 << n);
            self.apps.dirty &= !(1 << n);
            if let Some(h) = h.take() {
                self.apps.notes.changed(n, |m| &mut m.gone);
                // (one a recording still reads out is freed when read)
                let old = &mut self.apps.retired[n];
                if self.apps.owed & 1 << n != 0 && old.is_none() {
                    *old = Some(h);
                } else {
                    let _ = gfx.free(self.c, h);
                }
            }
        }
        if let Some((n, h, _)) = self.apps.left.take_if(|(n, ..)| !open.apps().contains(n)) {
            self.apps.notes.changed(usize::from(n), |m| &mut m.gone);
            let _ = gfx.free(self.c, h);
        }
        let k = usize::from(was);
        if self.open || self.apps.open || !open.apps().contains(&was) || k >= WARM {
            return;
        }
        // (left again before the last one's was halved: that one first)
        self.cards_halve(gfx, clock);
        // the app's last frame lands first
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        // The whole screen copied by the engine before it draws the next
        // frame, nothing waited for; halved by the 3D core later. Rule 0:
        // Android reads the window back as it is left, on the GPU but in
        // the animation's first frames; ours costs that frame a command.
        if let Ok(h) = gfx.picture_texture(self.c, rp_ring::CODE, rp_ring::TALLER, 2 * BAND_ROWS) {
            match gfx.keep_rows(self.c, h, rp_ring::TOP as u16, 2 * BAND_ROWS) {
                Ok(()) => {
                    self.apps.left = Some((was, h, true));
                    self.apps.notes.changed(k, |m| &mut m.shown);
                    return;
                }
                Err(_) => {
                    let _ = gfx.free(self.c, h);
                }
            }
        }
        let _ = self.card_taken(gfx, was, From::Screen(rp_graphics::Shot::Shown), clock);
    }

    /// One open app's picture given back for a film's frames: how many
    /// (0: none left to give). The app in front's first (it is taken anew
    /// as it is left), then the one left longest ago. Each is drawn again
    /// behind Today, before anyone looks ([`Self::card_due`]), or comes from
    /// the card; an app put away couldn't draw its own, so that one stays
    /// until the card has it.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_lend(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        shell: &Shell,
    ) -> u32 {
        if self.apps.open {
            return 0;
        }
        let open = shell.open_apps();
        let (front, others) = open.apps().split_at(open.apps().len().min(1));
        for &n in front.iter().chain(others.iter().rev()) {
            let k = usize::from(n);
            // (one a recording still reads out stays)
            if k >= WARM || self.apps.owed & 1 << k != 0 {
                continue;
            }
            let kept = self.apps.on_card & !self.apps.dirty & 1 << k != 0;
            if !kept && rp_kernel_os::room_len(k) == 0 {
                continue;
            }
            let left = self.apps.left.take_if(|(app, ..)| *app == n).map(|l| l.1);
            if let Some(h) = left.or_else(|| self.apps.pics[k].take()) {
                self.apps.notes.changed(k, |m| &mut m.gone);
                return u32::from(gfx.free(self.c, h).is_ok());
            }
        }
        0
    }

    /// The next open app whose picture went and is on the card.
    pub(super) fn card_back(&self, shell: &Shell) -> Option<u8> {
        let a = &self.apps;
        shell.open_apps().apps().iter().copied().find(|&n| {
            let k = usize::from(n);
            k < WARM
                && a.pics[k].is_none()
                && a.on_card & !a.lost & 1 << k != 0
                && a.left.is_none_or(|(app, ..)| app != n)
        })
    }

    /// The next open app with no picture, or one in the look before.
    pub(super) fn card_due(&self, shell: &Shell) -> Option<u8> {
        let a = &self.apps;
        shell.open_apps().apps().iter().copied().find(|&n| {
            let (k, bit) = (usize::from(n), 1u32 << (n & 31));
            let pending = a.left.is_some_and(|(app, ..)| app == n);
            k < WARM
                && !pending
                && a.failed & bit == 0
                && (a.pics[k].is_none() || a.stale & bit != 0)
                // (one put away has no memory to draw from)
                && rp_kernel_os::room_len(k) > 0
        })
    }

    /// App `n`'s picture couldn't be drawn: not tried again every pass.
    pub(super) fn card_failed(&mut self, n: u8) {
        self.apps.failed |= 1 << (n & 31);
    }

    /// App `was`'s picture halved from the screen `from`; whether it is.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_taken(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        was: u8,
        from: From,
        clock: &mut TickClock,
    ) -> bool {
        let t0 = rt::ticks();
        let k = usize::from(was);
        if self.apps.owed & 1 << k != 0 && self.apps.retired[k].is_none() {
            self.apps.retired[k] = self.apps.pics[k].take();
            self.apps.owed &= !(1 << k);
        }
        let pic = self.apps.pics[k].or_else(|| {
            gfx.picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                .ok()
        });
        let Some(pic) = pic else {
            let _ = rp_logln!(RunLog, "switcher: no room for app {was}'s picture");
            return false;
        };
        self.apps.pics[k] = Some(pic);
        let r = match (from, self.band) {
            (From::Whole(h), _) => gfx.halve_into(self.c, h, pic, (480, 2 * BAND_ROWS), 0, clock),
            (From::Screen(shot), Some(band)) => (0..2u16).try_for_each(|half| {
                let top = rp_ring::TOP as u16 + half * BAND_ROWS;
                gfx.copy_rows_into(self.c, band, shot, top, BAND_ROWS)?;
                let to = half * BAND_ROWS / 2;
                gfx.halve_into(self.c, band, pic, (480, BAND_ROWS), to, clock)
            }),
            (From::Screen(_), None) => Err(rp_graphics::Error::NoMemory),
        };
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        match r {
            Ok(()) => {
                let _ = rp_logln!(RunLog, "switcher: app {was}'s picture taken in {us} us");
                let bit = 1 << (was & 31);
                self.apps.stale &= !bit;
                self.apps.failed &= !bit;
                self.apps.dirty |= bit;
                match from {
                    From::Screen(rp_graphics::Shot::Shown) => {
                        self.apps.notes.changed(k, |m| &mut m.shown);
                    }
                    From::Screen(_) => self.apps.notes.changed(k, |m| &mut m.kept),
                    // (told as it was left)
                    From::Whole(_) => {}
                }
                true
            }
            Err(e) => {
                let _ = rp_logln!(RunLog, "switcher: app {was}'s picture refused ({e:?})");
                // half made, never shown
                self.apps.pics[k] = None;
                self.apps.notes.changed(k, |m| &mut m.gone);
                let _ = gfx.free(self.c, pic);
                false
            }
        }
    }

    /// The app just left's screen halved into its picture (one render, ~15
    /// ms), and let go.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn cards_halve(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>, clock: &mut TickClock) {
        let Some((app, whole, now)) = self.apps.left.take() else {
            return;
        };
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        let _ = self.card_taken(gfx, app, From::Whole(whole), clock);
        if !now {
            self.apps.stale |= 1 << (app & 31);
        }
        let _ = gfx.free(self.c, whole);
    }

    /// The next app whose empty window is to be drawn behind Today.
    pub(super) fn empty_due(&self) -> Option<usize> {
        let a = &self.apps;
        (0..NAMED).find(|&n| {
            n != usize::from(rp_app::system::PAGES)
                && (a.named & 1 << n == 0 || a.old_names & 1 << n != 0)
        })
    }

    /// App `n`'s empty window taken from the kept picture; whether it is.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn empty_taken(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        n: usize,
        clock: &mut TickClock,
    ) -> bool {
        let t0 = rt::ticks();
        let c = self.c;
        let mut room = |h: &mut Option<Handle>, rows: u16| {
            if h.is_none() {
                *h = gfx
                    .picture_texture(c, rp_ring::HALF_CODE, rp_ring::TALLER, rows)
                    .ok();
            }
            *h
        };
        let heads = room(&mut self.apps.heads, HEAD * NAMED as u16);
        let under = room(&mut self.apps.under_heads, FACE_ROWS);
        let (Some(heads), Some(under), Some(band)) = (heads, under, self.band) else {
            let _ = rp_logln!(RunLog, "switcher: no room for the empty windows");
            return false;
        };
        let (kept, top) = (rp_graphics::Shot::Kept, rp_ring::TOP as u16);
        let a = &self.apps;
        // (the foot once a look: the first head's window)
        let foot = a.named & !a.old_names == 0;
        let mut take = |to, y: u16, rows: u16, at: u16| {
            gfx.copy_rows_into(c, band, kept, top + y, rows)?;
            gfx.halve_into(c, band, to, (480, rows), at, clock)
        };
        let mut r = take(heads, 0, 2 * HEAD, n as u16 * HEAD);
        if foot {
            r = r
                .and_then(|()| take(under, 0, BAND_ROWS, 0))
                .and_then(|()| take(under, BAND_ROWS, BAND_ROWS, BAND_ROWS / 2));
        }
        if r.is_ok() {
            self.apps.named |= 1 << n;
            self.apps.old_names &= !(1 << n);
        }
        let _ = rp_logln!(
            RunLog,
            "switcher: app {n}'s empty window {} in {} us",
            if r.is_ok() { "taken" } else { "refused" },
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        r.is_ok()
    }

    /// The empty windows given back, the last thing of all (a film whose
    /// frames fit nowhere else): how many pictures.
    pub(super) fn empty_lend(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) -> u32 {
        if self.apps.open {
            return 0;
        }
        (self.apps.named, self.apps.old_names) = (0, 0);
        let both = [self.apps.heads.take(), self.apps.under_heads.take()];
        both.into_iter()
            .flatten()
            .map(|h| u32::from(gfx.free(self.c, h).is_ok()))
            .sum()
    }

    /// What app `app`'s card is made of, the hindmost first: its picture;
    /// until that is there its empty window, and that under it as it comes
    /// up, `now` (ticks).
    fn pieces(&self, app: u8, now: u32) -> [Option<Piece>; 3] {
        let n = usize::from(app);
        let (pic, part) = self.card_pic(app);
        let a = &self.apps;
        let there =
            a.pics.get(n).is_some_and(|p| p.is_some()) || a.left.is_some_and(|(of, ..)| of == app);
        let up = match a.came_at.get(n).copied().flatten() {
            Some(t) if there => now.wrapping_sub(t).min(COME) as f32 / COME as f32,
            _ if there => 1.0,
            _ => 0.0,
        };
        let whole = |pic, alpha| Piece {
            pic,
            rows: (0.0, 1.0),
            part: (0.0, 0.0, part.0, part.1),
            alpha,
        };
        if up < 1.0
            && a.named & 1u32.checked_shl(n as u32).unwrap_or(0) != 0
            && let (Some(heads), Some(under)) = (a.heads, a.under_heads)
        {
            // (half a row short of the next app's, which the filter would mix
            // in)
            let of = |row: f32| row / 512.0;
            let (from, head) = (n as f32 * f32::from(HEAD), f32::from(HEAD) - 0.5);
            let wide = 240.0 / 256.0;
            let at = head / HIGH;
            let first = Piece {
                pic: heads,
                rows: (0.0, at),
                part: (0.0, of(from + 0.5), wide, of(from + head)),
                alpha: 1.0,
            };
            let rest = Piece {
                pic: under,
                rows: (at, 1.0),
                part: (0.0, of(head), wide, of(HIGH)),
                alpha: 1.0,
            };
            let over = pic.filter(|_| there && up > 0.0).map(|h| whole(h, up));
            return [Some(first), Some(rest), over];
        }
        [pic.map(|h| whole(h, 1.0)), None, None]
    }

    /// App `app`'s picture as the stack shows it, and the part of it the
    /// window fills.
    fn card_pic(&self, app: u8) -> (Option<Handle>, (f32, f32)) {
        let n = usize::from(app);
        let whole = self.apps.left.filter(|l| l.0 == app).map(|l| l.1);
        let half = self.apps.pics.get(n).copied().flatten();
        if whole.is_some() || half.is_some() {
            // (480 x 564 halved, in 256 x 512; the whole one in 512 x
            // 1,024: the same part)
            (whole.or(half), (240.0 / 256.0, 282.0 / 512.0))
        } else {
            (self.plain[n % rp_ring::PAGES], (1.0, 1.0))
        }
    }

    /// A flick up from the bar (R1197), its scene just closed: Today's kept
    /// picture put under the stack's last one, which fades as its front card
    /// flies on up, let go at `v` rows a second (0: only the fade). `None`:
    /// not from here (Today is then drawn first and fades in by itself);
    /// else whether the card flies. `frame`: the loop's, empty.
    ///
    /// Rule 0: Today's own frame took 22-29 ms of the CPU on the X51v
    /// before anything could move (kit 21's log); here it waits until the
    /// card has gone, and what starts the movement is one copy and one small
    /// render.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn cards_fly(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        pc: rp_graphics::ClientId,
        frame: &Frame,
        v: u32,
        clock: &mut TickClock,
    ) -> Option<bool> {
        let (cards, _) = self.apps.closed.take()?;
        if gfx.busy() || gfx.fading() || gfx.kept_number().is_none() {
            return None;
        }
        // (the front card's pixels are read by nothing here, the hidden
        // ones' are: a picture only handed in is waited for by the service)
        let under = cards
            .iter()
            .flatten()
            .find(|c| c.focus && v > 0)
            .and_then(|c| self.cards_under(gfx, c, &cards, clock));
        if gfx.fade_begin().is_err() {
            if let Some((h, _)) = under {
                let _ = gfx.free(self.c, h);
            }
            return None;
        }
        let flies = under.is_some_and(|(h, r)| {
            self.apps.under = Some(h);
            gfx.fade_fly(self.c, h, r, rp_ring::TOP as u16, v)
        });
        // Today's kept picture by the ordinary frame's path, nothing of its
        // own over it
        if gfx.seed_next_frame(pc).is_err() || gfx.frame(frame, clock).is_err() {
            gfx.fade_end();
            return None;
        }
        Some(flies)
    }

    /// What card `front` covers of `cards`, drawn into a picture of its own,
    /// and where that lies on the screen. (It has no glow yet while the
    /// stylus lifts it.)
    fn cards_under(
        &self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        front: &Card,
        cards: &[Option<Card>; WARM],
        clock: &mut TickClock,
    ) -> Option<(Handle, rp_draw::Rect)> {
        const SUB: i32 = rp_mbx3d_render::SUB;
        let (_, top, _, rows) = RING_AREA;
        let [(l, t), _, (r, b), _] = front.corners(1.0, SUB, f32::from(top));
        // whole tiles of the scene it was drawn in, so its pixels are the
        // same ones
        let lo = |v: i32, tile: i32, end: i32| (v.div_euclid(SUB * tile) * tile).clamp(0, end);
        let hi = |v: i32, tile: i32, end: i32| lo(v + SUB * tile - 1, tile, end);
        let (x0, x1) = (lo(l, 8, 480), hi(r, 8, 480));
        let (y0, y1) = (lo(t, 16, rows.into()), hi(b, 16, rows.into()));
        let (w, h) = ((x1 - x0) as u16, (y1 - y0) as u16);
        if w == 0 || h == 0 {
            return None;
        }
        let to = gfx
            .picture_texture(self.c, rp_ring::CODE, rp_ring::TALLER, h)
            .ok()?;
        let now = rt::ticks();
        let hidden = cards.iter().flatten().filter(|c| !c.focus);
        let pieces = hidden.flat_map(|c| self.pieces(c.app, now).map(|p| (c, p)));
        let mut quads = pieces.filter_map(|(c, p)| {
            let mut q = p?.quad(c, 1.0)?;
            for p in &mut q.corners {
                (p.x, p.y) = (p.x - x0 * SUB, p.y - y0 * SUB);
            }
            Some(q)
        });
        let stage = rp_ring::Look::of(self.light).stage;
        match gfx.draw_into(self.c, to, (w, h), stage, &mut quads, clock) {
            Ok(()) => Some((to, rp_draw::Rect::new(x0 as u16, y0 as u16 + top, w, h))),
            Err(e) => {
                let _ = rp_logln!(RunLog, "switcher: no picture under the card ({e:?})");
                let _ = gfx.free(self.c, to);
                None
            }
        }
    }

    /// The switcher's scene for this pass; whether a frame is to be drawn.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn cards_step(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        up: Option<&Switcher>,
        clock: &mut TickClock,
    ) -> bool {
        if !gfx.fading()
            && !gfx.busy()
            && let Some(h) = self.apps.under.take()
        {
            let _ = gfx.free(self.c, h);
        }
        let Some(up) = up else {
            self.apps.refused = false;
            self.apps.closed = None;
            if self.apps.open {
                // (as the ring's: closed on a later pass while the core
                // still renders)
                if gfx.close_scene(self.c) == Err(rp_graphics::Error::Busy) {
                    return false;
                }
                let us = |t: u32| t / 13 * 4;
                let a = &mut self.apps;
                let _ = rp_logln!(
                    RunLog,
                    "switcher: closed, {} frames, {} us apart on average, the longest {} us (the {}th)",
                    a.frames,
                    us(a.sum) / a.frames.max(1),
                    us(a.worst),
                    a.worst_at
                );
                a.beside = false;
                a.closed = Some(a.drawn);
                a.came_at = [None; WARM];
                (a.open, a.drawn, a.last) = (false, ([None; WARM], 0.0), None);
                (a.frames, a.sum, a.worst) = (0, 0, 0);
            }
            return false;
        };
        let mut cards = [None; WARM];
        for (to, c) in cards.iter_mut().zip(up.cards()) {
            *to = Some(c);
        }
        let glow = up.glow();
        // (a picture coming up over its empty window: a frame each pass)
        let now = rt::ticks();
        let still = self.apps.still;
        let mut coming = false;
        for t in &mut self.apps.came_at {
            // (its last frame, whole, is set once more)
            coming |= t.is_some();
            let _ = t.take_if(|t| still || now.wrapping_sub(*t) >= COME);
        }
        let new = coming || self.apps.drawn != (cards, glow);
        if self.open {
            return false;
        }
        // (as the ring's: the next frame's cards set beside the render)
        let beside = gfx.busy();
        if beside {
            if self.apps.beside || !self.apps.open || !new {
                return self.apps.beside || new;
            }
            if self.apps.drawn.0[0].is_none() || !gfx.scene_beside(self.c) {
                return true;
            }
        } else if core::mem::take(&mut self.apps.beside) && gfx.scene_kept(self.c) {
            return true;
        }
        if self.apps.refused {
            return false;
        }
        if !self.apps.open {
            // (an opening or the look's fade ended first, slept to)
            if !gfx.planes_clear(clock) {
                return new;
            }
            // (the app just left is shown from its whole screen, halved once
            // the stack has gone: halving it here held the first frame 19 ms,
            // 29 at most, on the X51v; its copy has to be there)
            if self.apps.left.is_some() {
                let _ = gfx.two_d().finish();
            }
            let (x, y, w, h) = RING_AREA;
            if let Err(e) = gfx.open_scene(self.c, x, y, w, h) {
                let _ = rp_logln!(RunLog, "switcher: the scene refused ({e:?})");
                self.apps.refused = true;
                return false;
            }
            let _ = gfx.set_background(self.c, Some(rp_ring::Look::of(self.light).stage));
            gfx.scene_steady(self.c, true);
            self.apps.open = true;
            let left = self.apps.left.map(|(n, ..)| usize::from(n));
            let held = (0..WARM)
                .filter(|&n| self.apps.pics[n].is_some() || left == Some(n))
                .count();
            let _ = rp_logln!(RunLog, "switcher: opened, {held} pictures held");
        }
        if !new {
            return false;
        }
        let mut slot = 0;
        let mut told = CardNotes::default();
        told.frame[0] = u8::from(self.light);
        told.n = 1;
        for (i, c) in cards.iter().enumerate() {
            let Some(c) = c else { continue };
            // the glow under the card it is round
            if c.focus
                && glow > 0.0
                && let Some(h) = self.halo
            {
                let tint = ((glow * 255.0) as u32) << 24 | 0x00FF_FFFF;
                // (a recording is told the one quad they make up)
                let whole = quad(c, rp_ring::HALO_SCALE, h, (1.0, 1.0), tint);
                told.tell(None, &whole, tint);
                let top = rp_ring::TOP as f32;
                for (at, part) in c.rim(rp_ring::HALO_SCALE, rp_mbx3d_render::SUB, top) {
                    let _ = gfx.set(self.c, slot, Some(&textured(at, h, part, tint, true)));
                    slot += 1;
                }
            }
            let (pic, part) = self.card_pic(c.app);
            if let Some(h) = pic {
                // (a recording is told the card whole)
                let q = quad(c, 1.0, h, part, c.tint());
                told.tell(Some(c.app), &q, c.tint());
                // what is seen through only where it shows
                let clear = c.tint() >> 24 != 0xFF || self.apps.came_at.iter().any(|t| t.is_some());
                let k = if clear {
                    c.shows(cards[i + 1..].iter().flatten().copied())
                } else {
                    1.0
                };
                for p in self.pieces(c.app, now).into_iter().flatten() {
                    if let Some(q) = p.quad(c, k) {
                        let _ = gfx.set(self.c, slot, Some(&q));
                        slot += 1;
                    }
                }
            }
        }
        for s in slot..SLOTS {
            let _ = gfx.set(self.c, s, None);
        }
        if beside {
            gfx.scene_made(clock);
        }
        let a = &mut self.apps;
        a.beside = beside;
        (a.notes.frame, a.notes.n) = (told.frame, told.n);
        a.drawn = (cards, glow);
        let t = rt::ticks();
        if let Some(l) = a.last.replace(t) {
            let gap = t.wrapping_sub(l);
            // (a pause at rest isn't a frame's time)
            if gap < 100_000 / 4 * 13 {
                a.sum = a.sum.wrapping_add(gap);
                a.frames += 1;
                if gap > a.worst {
                    (a.worst, a.worst_at) = (gap, a.frames);
                }
            }
        }
        true
    }
}

/// Card `c`'s quad, `grow` times its size, showing `part` of `tex`.
fn quad(c: &Card, grow: f32, tex: Handle, part: (f32, f32), tint: u32) -> rp_graphics::Quad {
    let at = c.corners(grow, rp_mbx3d_render::SUB, rp_ring::TOP as f32);
    let clear = tint >> 24 != 0xFF || grow > 1.0;
    textured(at, tex, (0.0, 0.0, part.0, part.1), tint, clear)
}

/// A quad at `at` showing `part` (left, top, right, bottom, of 1) of `tex`,
/// blended if `clear`.
fn textured(
    at: [(i32, i32); 4],
    tex: Handle,
    part: (f32, f32, f32, f32),
    tint: u32,
    clear: bool,
) -> rp_graphics::Quad {
    let one = |v: f32| (v * 65_536.0) as i32;
    let (l, t, r, b) = (one(part.0), one(part.1), one(part.2), one(part.3));
    rp_graphics::Quad {
        corners: at.map(|(x, y)| rp_mbx3d_render::Point { x, y }),
        // (flat, yet "projected": the core darkens an opaque picture only
        // so; a plain textured quad's tint is let be)
        fill: rp_graphics::Fill::Projected {
            tex,
            uv: [(l, t), (r, t), (r, b), (l, b)],
            tints: [tint; 4],
            rhw: [1.0f32.to_bits(); 4],
        },
        blend: clear.then_some((
            rp_mbx3d_render::factor::SRC_ALPHA,
            rp_mbx3d_render::factor::INV_SRC_ALPHA,
        )),
        depth: None,
        alpha: None,
    }
}
