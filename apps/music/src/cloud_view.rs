//! Spotify's pages in the Music app (K12): its lists in Lists, beside the
//! card's playlists, and a page of one; drawn as the card's own are.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::cloud::{Cloud, FINDS, LISTS, List, Load, row_value};
use crate::music_app::{Detail, Host, SLEEVES, Target, View};
use kit::{DIM, MUSIC_ROW};
use rp_app::MARGIN;

/// A held song of Spotify's: its menu.
pub const CLOUD_ACTIONS: [rp_app::menu::Action<'static>; 4] = [
    rp_app::menu::Action::new(b"Play", b"this song now"),
    rp_app::menu::Action::new(b"Add to queue", b"before the list goes on"),
    rp_app::menu::Action::new(b"Add to Liked Songs", b"on Spotify"),
    rp_app::menu::Action::new(b"Add to a playlist", b"one of yours on Spotify"),
];

impl<H: Host> View<'_, H> {
    /// Whether the PC was set up for Spotify.
    pub fn clouded(&self) -> bool {
        self.cloud.as_ref().is_some_and(|c| c.there())
    }

    /// A row, its key drawn, `on` lit: where its words go.
    fn cloud_row(&mut self, f: &mut Frame, cx: &Ctx, row: Rect, h: H, on: bool) -> Option<Rect> {
        if !self.near(row) {
            return None;
        }
        self.s.spot_at(row, h);
        let r = self.s.screen(row)?;
        let st = match self.s.state(h) {
            KeyState::Rest if on => KeyState::On,
            st => st,
        };
        if st != KeyState::Rest {
            kit::row_key(f, cx, r, st);
        }
        (r.h == row.h).then_some(r)
    }

    /// Lists' Spotify group at the page's top, `x` and `w` as its other
    /// groups; where the next begins.
    pub fn cloud_lists(&mut self, f: &mut Frame, cx: &Ctx, x: u16, w: u16) -> u16 {
        if !self.clouded() {
            return 0;
        }
        let g = Rect::new(x, 0, w, (LISTS.len() as u16 + 1) * kit::ROW + 8);
        self.s.panel(f, cx, g);
        let row = Rect::new(g.x, g.y + 4, g.w, kit::ROW);
        if let Some(r) = self.cloud_row(f, cx, row, H::of(Target::CloudFind), false) {
            let what = b"Songs, albums, playlists, artists";
            kit::row_words(f, cx, r, 0, b"Search Spotify", what, b"", DIM);
        }
        for (k, (_, name)) in LISTS.iter().enumerate() {
            let row = Rect::new(g.x, g.y + 4 + (k as u16 + 1) * kit::ROW, g.w, kit::ROW);
            let h = H::of(Target::CloudList(k as u8));
            if let Some(r) = self.cloud_row(f, cx, row, h, false) {
                kit::row_words(f, cx, r, 0, name, b"Spotify", b"", DIM);
            }
        }
        g.bottom() + 8
    }

    /// Under a search of the card (`g`): the same words looked for on
    /// Spotify; the page's end.
    pub fn cloud_find(&mut self, f: &mut Frame, cx: &Ctx, g: Rect) -> u16 {
        if !self.clouded() {
            return g.bottom();
        }
        let g = Rect::new(g.x, g.bottom() + 8, g.w, kit::ROW + 8);
        self.s.panel(f, cx, g);
        let row = Rect::new(g.x, g.y + 4, g.w, kit::ROW);
        if let Some(r) = self.cloud_row(f, cx, row, H::of(Target::CloudFind), false) {
            let q = &self.m.query[..self.m.query_n];
            kit::row_words(f, cx, r, 0, b"Search Spotify", q, b"", DIM);
        }
        g.bottom()
    }

    /// A key of the search, `on` lit: its words go where the answer is.
    fn cloud_key(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        at: Rect,
        t: Target,
        on: bool,
    ) -> Option<Rect> {
        let h = H::of(t);
        self.s.spot_at(at, h);
        let r = self.s.screen(at).filter(|r| r.h == at.h)?;
        let st = match self.s.state(h) {
            KeyState::Rest if on => KeyState::On,
            st => st,
        };
        kit::key(f, cx, r, st);
        Some(r)
    }

    /// The search's field and the kinds it looks for; where its rows begin.
    fn cloud_search(&mut self, f: &mut Frame, cx: &Ctx, c: &Cloud, x: u16, w: u16) -> u16 {
        let field = Rect::new(x, 0, w, 44);
        if let Some(r) = self.cloud_key(f, cx, field, Target::CloudType, c.typing) {
            let mut b = [0u8; 48];
            let n = join(&mut b, &[c.find.get(), if c.typing { b"_" } else { b"" }]);
            let (word, ink) = if c.find.get().is_empty() && !c.typing {
                (&b"Tap to search"[..], DIM)
            } else {
                (&b[..n], kit::TEXT)
            };
            kit::fitted(f, r.x + 14, r.y + 28, cx.fonts.ui, ink, word, r.w - 28);
        }
        let n = FINDS.len() as u16;
        let kw = (w - 6 * (n - 1)) / n;
        for (k, (word, _)) in FINDS.iter().enumerate() {
            let r = Rect::new(x + k as u16 * (kw + 6), 52, kw, 44);
            let on = usize::from(c.kind) == k;
            if let Some(r) = self.cloud_key(f, cx, r, Target::CloudKind(k as u8), on) {
                kit::centred(f, r, r.y + 28, cx.fonts.ui, kit::TEXT, word);
            }
        }
        108
    }

    /// Row `i`'s cover on it (`at`: its address), or its place while it is
    /// read; wanted if it isn't.
    fn cloud_cover(&mut self, f: &mut Frame, r: Rect, i: u8, at: &str) {
        let (x, y) = (r.x + 8, r.y + (r.h - MUSIC_ROW) / 2);
        if let (Some(pic), Ok(y)) = (self.sleeve_pic(i), i16::try_from(y)) {
            f.push(Cmd::Pic16 { x, y, pic });
            return;
        }
        f.push(Cmd::Tint {
            r: Rect::new(x, y, MUSIC_ROW, MUSIC_ROW),
            color: 0x2E80_98A8,
        });
        if !at.is_empty() && self.m.row_bare & (1u64 << i) == 0 {
            self.row_wanted(i);
        }
    }

    /// A page of a list: Play and Shuffle where it has songs, its rows, the
    /// pages beside it.
    pub fn cloud_page(&mut self, f: &mut Frame, cx: &Ctx, x: u16, w: u16) -> u16 {
        // (lent for the page: its rows' words are read where they lie)
        let Some(c) = self.cloud.take() else { return 0 };
        let y = self.cloud_rows(f, cx, c, x, w);
        self.cloud = Some(c);
        y
    }

    fn cloud_rows(&mut self, f: &mut Frame, cx: &Ctx, c: &Cloud, x: u16, w: u16) -> u16 {
        let mut y = 0;
        // (the rows' pictures are one page's)
        if c.epoch != self.m.row_epoch {
            self.m.row_epoch = c.epoch;
            self.rows_drop(cx);
        }
        if c.list == List::Found {
            y = self.cloud_search(f, cx, c, x, w);
            if c.load == Load::Idle {
                return y;
            }
        }
        if !c.shown() || c.page.is_empty() {
            let g = Rect::new(x, y, w, kit::ROW + 8);
            self.s.panel(f, cx, g);
            let row = Rect::new(g.x, g.y + 4, g.w, kit::ROW);
            let words: (&[u8], &[u8]) = match c.load {
                Load::Failed => (c.why.get(), b"Tap to try again"),
                Load::Ready if c.list == List::Queue => (b"Nothing after this song", b""),
                Load::Ready => (b"Nothing here", b""),
                _ if c.list == List::Found => (b"Searching Spotify", b"through your PC"),
                _ => (b"Reading Spotify", b"through your PC"),
            };
            let r = if c.load == Load::Failed {
                self.cloud_row(f, cx, row, H::of(Target::CloudAgain), false)
            } else {
                self.s.screen(row).filter(|r| r.h == row.h)
            };
            if let Some(r) = r {
                kit::row_words(f, cx, r, 0, words.0, words.1, b"", DIM);
            }
            return g.bottom() + 8;
        }
        if matches!(
            c.list,
            List::Album | List::Playlist | List::Songs | List::Artist
        ) {
            let kw = (W - 2 * MARGIN - 8) / 2;
            for (k, (word, t)) in [
                (&b"PLAY"[..], Target::PlayAll),
                (b"SHUFFLE", Target::ShuffleAll),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(MARGIN + k as u16 * (kw + 8), 0, kw, 44);
                self.s.word_key(f, cx, r, word, H::of(t));
            }
            y = 60;
        }
        let (before, after) = (c.before().is_some(), c.page.next().is_some());
        let n = c.page.len() as u16 + u16::from(before) + u16::from(after);
        let g = Rect::new(x, y, w, n * kit::ROW + 8);
        self.s.panel(f, cx, g);
        let mut row = Rect::new(g.x, g.y + 4, g.w, kit::ROW);
        if before {
            let h = H::of(Target::CloudTurn(false));
            if let Some(r) = self.cloud_row(f, cx, row, h, false) {
                kit::row_words(f, cx, r, 0, b"Earlier in the list", b"", b"", DIM);
            }
            row.y += kit::ROW;
        }
        // (an album's songs all have its one cover: none on each)
        let covers = c.list != List::Album;
        let lead = if covers { MUSIC_ROW + 4 } else { 0 };
        let (mut drawn, mut nd) = ([0u8; SLEEVES], 0);
        for i in 0..c.page.len() {
            if let Some(e) = c.page.row(i) {
                let uri = e.uri.as_bytes();
                let on = self.m.hub_song.get() == uri || c.starting(uri);
                let h = H::of(Target::Cloud(i as u8));
                if let Some(r) = self.cloud_row(f, cx, row, h, on) {
                    let mut v = [0u8; 12];
                    let k = row_value(&e, &mut v);
                    let (t, by) = (e.name.as_bytes(), e.by.as_bytes());
                    if covers {
                        self.cloud_cover(f, r, i as u8, e.cover);
                        if let Some(d) = drawn.get_mut(nd) {
                            (*d, nd) = (i as u8, nd + 1);
                        }
                    }
                    kit::row_words(f, cx, r, lead, t, by, &v[..k], DIM);
                }
            }
            row.y += kit::ROW;
        }
        if after {
            let h = H::of(Target::CloudTurn(true));
            if let Some(r) = self.cloud_row(f, cx, row, h, false) {
                kit::row_words(f, cx, r, 0, b"More of the list", b"", b"", DIM);
            }
        }
        if covers {
            self.sleeves_end(cx, &drawn[..nd]);
        }
        g.bottom() + 8
    }

    /// Now Playing's card of what Spotify plays next: its first two songs
    /// (the rows under the card's heading, `at` the first); `false`: not
    /// read.
    pub fn cloud_next(&mut self, f: &mut Frame, cx: &Ctx, at: Rect) -> bool {
        let Some(c) = self.cloud.take() else {
            return false;
        };
        let there = c.list == List::Queue && c.shown() && !c.page.is_empty();
        if there {
            // (the song playing heads it until it is read again)
            let first = c.page.row(0);
            let first = first.is_some_and(|e| e.uri.as_bytes() == self.m.hub_song.get());
            for (k, i) in (usize::from(first)..c.page.len()).take(2).enumerate() {
                let row = Rect::new(at.x, at.y + k as u16 * at.h, at.w, at.h);
                let h = H::of(Target::Cloud(i as u8));
                if let (Some(r), Some(e)) = (self.cloud_row(f, cx, row, h, false), c.page.row(i)) {
                    let mut v = [0u8; 12];
                    let n = row_value(&e, &mut v);
                    let (t, by) = (e.name.as_bytes(), e.by.as_bytes());
                    crate::music_app::next_row(f, cx, r, t, by, &v[..n]);
                }
            }
        }
        self.cloud = Some(c);
        there
    }

    /// Row `i` held: whether it has a menu (a song's).
    pub fn cloud_hold(&mut self, i: u8) -> bool {
        let c = self.cloud.as_deref_mut();
        c.is_some_and(|c| c.hold(usize::from(i)))
    }

    /// The held song's menu's action `k` ([`CLOUD_ACTIONS`]).
    pub fn cloud_pick(&mut self, k: usize) {
        let Some(c) = self.cloud.as_deref_mut() else {
            return;
        };
        match k {
            0 => c.play_held(),
            1 => c.queue_held(),
            _ => {
                c.keep_held(k == 2);
                self.m.detail = Some(Detail::Cloud);
                self.s.list.top();
                self.s.fsel = None;
            }
        }
    }

    /// Spotify's targets acted on; `None`: not one of them.
    pub fn cloud_act(&mut self, t: Target) -> Option<Reply> {
        let here = self.m.detail == Some(Detail::Cloud);
        let c = self.cloud.as_deref_mut()?;
        let moved = match t {
            Target::CloudList(k) => {
                c.show(LISTS[usize::from(k) % LISTS.len()].0);
                self.m.detail = Some(Detail::Cloud);
                true
            }
            // (all of what plays next: Spotify's own while it plays)
            Target::UpNext if !self.m.hub_song.is_empty() => {
                c.queue(self.m.hub_song.get());
                self.m.detail = Some(Detail::Cloud);
                true
            }
            Target::CloudType => {
                c.typing = true;
                return Some(Reply::Redraw);
            }
            Target::CloudKind(k) => {
                c.look_for(k);
                true
            }
            Target::CloudFind => {
                c.search(&self.m.query[..self.m.query_n]);
                self.m.searching = false;
                self.m.detail = Some(Detail::Cloud);
                true
            }
            Target::Cloud(i) => !c.tap(usize::from(i)),
            Target::CloudTurn(on) => c.turn(on),
            Target::CloudAgain => {
                c.retry();
                true
            }
            Target::PlayAll | Target::ShuffleAll if here => {
                if c.play_all() {
                    // (told once it plays: the PC's player keeps its own)
                    self.m.after_queue = Some(Want::Shuffle(t == Target::ShuffleAll));
                }
                false
            }
            _ => return None,
        };
        if moved {
            self.s.list.top();
            self.s.fsel = None;
        }
        Some(Reply::Animate)
    }

    /// Back on one of Spotify's pages: to the list behind an album or a
    /// playlist; `false`: out of them.
    pub fn cloud_back(&mut self) -> bool {
        self.m.detail == Some(Detail::Cloud) && self.cloud.as_deref_mut().is_some_and(Cloud::back)
    }
}
