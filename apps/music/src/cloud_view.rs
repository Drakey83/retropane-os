//! Spotify's pages in the Music app (K12): its lists in Lists, beside the
//! card's playlists, and a page of one; drawn as the card's own are.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::cloud::{Cloud, LISTS, List, Load, row_value};
use crate::music_app::{Detail, Host, Target, View};
use kit::DIM;
use rp_app::MARGIN;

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
            kit::key(f, cx, r, st);
        }
        (r.h == row.h).then_some(r)
    }

    /// Lists' Spotify group at the page's top, `x` and `w` as its other
    /// groups; where the next begins.
    pub fn cloud_lists(&mut self, f: &mut Frame, cx: &Ctx, x: u16, w: u16) -> u16 {
        if !self.clouded() {
            return 0;
        }
        let g = Rect::new(x, 0, w, LISTS.len() as u16 * kit::ROW + 8);
        self.s.panel(f, cx, g);
        for (k, (_, name)) in LISTS.iter().enumerate() {
            let row = Rect::new(g.x, g.y + 4 + k as u16 * kit::ROW, g.w, kit::ROW);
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
        if c.load != Load::Ready || c.page.is_empty() {
            let g = Rect::new(x, 0, w, kit::ROW + 8);
            self.s.panel(f, cx, g);
            let row = Rect::new(g.x, 4, g.w, kit::ROW);
            let words: (&[u8], &[u8]) = match c.load {
                Load::Failed => (c.why.get(), b"Tap to try again"),
                Load::Ready => (b"Nothing here", b""),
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
        if matches!(c.list, List::Album | List::Playlist | List::Songs) {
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
        for i in 0..c.page.len() {
            if let Some(e) = c.page.row(i) {
                let uri = e.uri.as_bytes();
                let on = self.m.hub_song.get() == uri || c.starting(uri);
                let h = H::of(Target::Cloud(i as u8));
                if let Some(r) = self.cloud_row(f, cx, row, h, on) {
                    let mut v = [0u8; 12];
                    let k = row_value(&e, &mut v);
                    let (t, by) = (e.name.as_bytes(), e.by.as_bytes());
                    kit::row_words(f, cx, r, 0, t, by, &v[..k], DIM);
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
        g.bottom() + 8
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
