//! The library's frame and its list pages (R813, the owner's pick B):
//! the tabs and the search key along the top, the player in a dock along
//! the foot, both standing still while the list between them moves; Songs
//! with each album's songs beside its sleeve; Lists, the card's playlists.
//!
//! Iterate, don't imitate (rule 0): Windows Media Player Mobile's library
//! was five menus deep with no player in sight; iTunes and Windows Media
//! Player 11 put a song's sleeve beside it on a desktop's width. Android's
//! and iOS's players dock a mini player under the list, but as a bar of its
//! own over the tab bar, two rows lost. Until now ours scrolled its player
//! away with the list. Here the tabs go where the title band was (the title
//! bar says Music already), so the list keeps 434 of 564 rows with the
//! player always in reach, and only the list is drawn again as it moves.

use super::media::Media;
use super::music_app::{Host, Library, TABS, Tab, Target, VARIOUS, View, playlist_title, plural};
use super::{SLEEVE, clock_of, join, num};
use crate::{Argb, Cmd, Ctx, FILES, Frame, Got, Key, KeyState, Rect, TEXT, Thumb, W, kit};
use rp_app::kit::DIM;

/// The tabs' bar, and the search key at its right end: at the very foot,
/// over the softkeys, the dock above it (the owner 2026-12-18, marking the
/// sheet: "id rather this be on the bottom rather then the top so it doenst
/// look weird next to 3 dot setting button", then "move this to the very
/// bottom right above the bottom buttons"); the top is the band every app
/// has, the tab's name and the ⋯ (R864).
pub(crate) const BAR: Rect = Rect::new(8, DOCK.y + DOCK.h - 42, W - 16, 42);
/// The dock over the tabs, on the library's tabs.
pub const DOCK_OVER_TABS: Rect = Rect::new(DOCK.x, BAR.y - 4 - DOCK.h, DOCK.w, DOCK.h);
/// The band's foot: the list starts under it.
pub(crate) const BAND_FOOT: u16 = kit::BAND_TOP + kit::TITLE_BAND;
const TAB_W: u16 = (BAR.w - 48) / WORDS.len() as u16;
pub const FIND: Rect = Rect::new(BAR.right() - 46, BAR.y, 44, BAR.h);
/// The player's dock.
pub const DOCK: Rect = Rect::new(8, 526, W - 16, 70);
/// The list's window between them, and an opened list's (an album's, an
/// artist's), under its title band.
pub const LIST_VIEW: Rect = Rect::new(0, BAND_FOOT, W, DOCK_OVER_TABS.y - 4 - BAND_FOOT);
pub const OPEN_VIEW: Rect = Rect::new(0, super::VIEW.y, W, DOCK.y - 4 - super::VIEW.y);
/// The lists' left edge and width.
pub const LX: u16 = 8;
pub const LW: u16 = W - 16;
/// A song's row beside its sleeve, the least a group is tall, and the gap
/// between two.
const SLIM: u16 = 44;
const GROUP_H: u16 = 140;
const GROUP_GAP: u16 = 5;
/// The dock's cover, a side.
pub const DOCK_COVER: u16 = kit::MUSIC_DOCK;

/// White that stays white on the black glass in both looks.
const INK: Argb = kit::keep(0xFFF0_F2F4);
const FAINT: Argb = kit::keep(0xFFCC_D3DA);

/// The looking glass's side.
pub(crate) const SIGN: usize = 26;
/// The search key's looking glass, a ring and its handle, 16 samples a
/// pixel: drawn into the picture store as the tabs first show.
pub(crate) fn sign(px: &mut [Argb]) {
    for (i, p) in px.iter_mut().enumerate().take(SIGN * SIGN) {
        // eighths of a pixel
        let (x, y) = ((i % SIGN) as i32 * 8, (i / SIGN) as i32 * 8);
        let mut n = 0u32;
        for k in 0..16 {
            let (u, v) = (x + 1 + 2 * (k % 4), y + 1 + 2 * (k / 4));
            let (dx, dy) = (u - 87, v - 87);
            let d = dx * dx + dy * dy;
            let ring = d > 43 * 43 && d < 65 * 65;
            let (s, t) = (u + v, u - v);
            if ring || (s > 254 && s < 384 && t > -20 && t < 20) {
                n += 1;
            }
        }
        *p = match n {
            0 => 0,
            n => (n * 16).min(255) << 24 | 0x00F0_F2F4,
        };
    }
}

/// A slab of the deck's black glass on the screen.
pub(crate) fn black_glass(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::panel(f, cx, r);
    let (x, y, w) = (r.x + 2, r.y + 2, r.w - 4);
    for (h, color) in [(r.h - 4, 0xC806_080C), (r.h / 2 - 4, 0x18FF_FFFF)] {
        f.push(Cmd::Tint {
            r: Rect::new(x, y, w, h),
            color: kit::keep(color),
        });
    }
}

/// The tabs' words along the top ([`TABS`] but Now Playing).
/// Radio the last (R1024, the owner's pick 1, 2026-12-23): it opens the
/// tuner, not a tab.
const WORDS: [&[u8]; 6] = [
    b"Albums", b"Songs", b"Artists", b"Genres", b"Lists", b"Radio",
];

pub const fn tab_rect(k: usize) -> Rect {
    Rect::new(BAR.x + 2 + k as u16 * TAB_W, BAR.y, TAB_W, BAR.h)
}

/// The lit part of a key that fills the bar.
pub(crate) const fn lit_in(r: Rect) -> Rect {
    Rect::new(r.x + 2, r.y + 4, r.w - 4, r.h - 8)
}

impl<H: Host> View<'_, H> {
    /// Whether a search stands in the tabs' place.
    pub fn finding(&self) -> bool {
        self.m.searching || self.m.query_n > 0
    }

    /// The search let go: the tabs back.
    pub fn find_end(&mut self) {
        self.m.searching = false;
        self.m.query_n = 0;
        self.s.list.top();
        self.s.fsel = None;
    }

    /// The tabs and the search key, or the field while a search is on.
    pub fn tab_bar(&mut self, f: &mut Frame, cx: &Ctx) {
        black_glass(f, cx, BAR);
        if self.finding() {
            self.find_bar(f, cx);
            return;
        }
        for (k, word) in WORDS.iter().enumerate() {
            let r = tab_rect(k);
            let t = TABS.get(k + 1).copied();
            let h = t.map_or(H::of(Target::Tuner), |_| H::of(Target::Tab(k as u8 + 1)));
            self.s.dots.add(r, h);
            let st = match self.s.state(h) {
                KeyState::Rest if t.is_some() && self.m.app() == t => KeyState::On,
                st => st,
            };
            if st != KeyState::Rest {
                kit::key(f, cx, lit_in(r), st);
            }
            kit::centred(f, r, r.y + 27, cx.fonts.ui, INK, word);
        }
        let h = H::of(Target::Search);
        self.s.dots.add(FIND, h);
        if self.s.state(h) != KeyState::Rest {
            kit::key(f, cx, lit_in(FIND), self.s.state(h));
        }
        let n = SIGN as u16;
        if self.m.sign.is_none()
            && let Some(pics) = cx.pics
        {
            self.m.sign = pics.alloc(n, n).inspect(|&p| {
                pics.write(p, sign);
            });
        }
        if let Some(pic) = self.m.sign {
            f.push(Cmd::Pic {
                x: FIND.x + (FIND.w - n) / 2,
                y: (FIND.y + (FIND.h - n) / 2) as i16,
                pic,
            });
        }
    }

    /// What is searched for, and the cross that lets it go.
    fn find_bar(&mut self, f: &mut Frame, cx: &Ctx) {
        let field = Rect::new(BAR.x + 4, BAR.y + 4, BAR.w - 56, BAR.h - 8);
        let h = H::of(Target::Search);
        self.s.dots.add(field, h);
        let st = match self.s.state(h) {
            KeyState::Rest if self.m.searching => KeyState::On,
            st => st,
        };
        kit::key(f, cx, field, st);
        let mut b = [0u8; 64];
        let q = &self.m.query[..self.m.query_n];
        let n = join(&mut b, &[q, if self.m.searching { b"_" } else { b"" }]);
        let (word, ink) = if self.m.query_n == 0 {
            (&b"Songs, artists, albums"[..], FAINT)
        } else {
            (&b[..n], INK)
        };
        let w = field.w - 24;
        kit::fitted(f, field.x + 12, field.y + 23, cx.fonts.ui, ink, word, w);
        let h = H::of(Target::FindEnd);
        self.s.dots.add(FIND, h);
        if self.s.state(h) != KeyState::Rest {
            kit::key(f, cx, lit_in(FIND), self.s.state(h));
        }
        let (x, y) = (FIND.x + FIND.w / 2, FIND.y + FIND.h / 2 - 7);
        for k in 0..15u16 {
            for x in [x - 7 + k, x + 7 - k] {
                f.push(Cmd::Tint {
                    r: Rect::new(x - 1, y + k, 3, 1),
                    color: INK,
                });
            }
        }
    }

    /// The player that never leaves: the song's cover with its record
    /// behind, its names, play and next, its place along the top edge. A
    /// tap on the rest of it opens Now Playing.
    /// Where the dock is: over the tabs on the library's tabs, else at the
    /// foot.
    pub fn dock_rect(&self) -> Rect {
        if self.m.detail.is_none() {
            DOCK_OVER_TABS
        } else {
            DOCK
        }
    }

    pub fn dock(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = self.dock_rect();
        black_glass(f, cx, r);
        let body = H::of(Target::Tab(0));
        self.s.dots.add(Rect::new(r.x, r.y, r.w - 122, r.h), body);
        if self.s.state(body) != KeyState::Rest {
            let lit = Rect::new(r.x + 3, r.y + 4, r.w - 126, r.h - 7);
            kit::key(f, cx, lit, self.s.state(body));
        }
        let art = |k: usize| match self.m.art[k] {
            Thumb::Made(p) => Some(p),
            _ => None,
        };
        // (R1030: at rest, the last song played, ready to play again)
        let playing = self.m.playing.or_else(|| self.m.cued());
        let station = self.m.station.filter(|_| playing.is_none());
        let live = playing.is_some() || station.is_some();
        if let (true, Some(pic)) = (live, art(super::DOCK_DISC)) {
            let (x, y) = (r.x + 46, (r.y + 9) as i16);
            f.push(Cmd::Pic { x, y, pic });
        }
        let small = Rect::new(r.x + 8, r.y + 7, DOCK_COVER, DOCK_COVER);
        // R1060 (the owner, 2026-12-24: the bar under a playing station
        // "still has no album art" while the hero had it): the hero's
        // cover, the station song's too, made small; a card song's only
        // when one plays
        match self.m.dock_pic {
            Some((pic, _)) if live => f.push(Cmd::Pic16 {
                x: small.x,
                y: small.y as i16,
                pic,
            }),
            _ => {
                // (laid over the dock's glass, never a fill: R755)
                f.push(Cmd::Tint {
                    r: small,
                    color: kit::keep(if live { SLEEVE } else { 0xFF14_181E }),
                });
                f.push(Cmd::Tint {
                    r: Rect::new(small.x, small.y, small.w, small.h / 2),
                    color: kit::keep(0x18FF_FFFF),
                });
            }
        }
        f.push(Cmd::Tint {
            r: Rect::new(small.x, small.y, small.w, 1),
            color: kit::keep(0x66FF_FFFF),
        });
        let song = playing
            .filter(|p| p.n < self.m.lib.n)
            .map(|p| &self.m.lib.songs[usize::from(p.n)]);
        let (title, by): (&[u8], &[u8]) = match (playing, song, &station) {
            (_, Some(s), _) => (
                s.title.get(),
                self.m.lib.artists[usize::from(s.artist)].name.get(),
            ),
            // (Spotify's, through the PC: no song of the card's)
            (Some(p), None, _) if p.n == super::RADIO_SONG => {
                (self.m.song.title.get(), self.m.song.artist.get())
            }
            (Some(p), None, _) => (self.files[0].name(usize::from(p.n)), b""),
            (None, _, Some(s)) if s.title.get().is_empty() => (s.name.get(), b""),
            (None, _, Some(s)) => (s.title.get(), s.name.get()),
            _ => (b"Nothing playing", b""),
        };
        let x = r.x + if live { 108 } else { 76 };
        let w = r.right() - 124 - x;
        let y = r.y + if by.is_empty() { 42 } else { 30 };
        kit::fitted(f, x, y, cx.fonts.ui, INK, title, w);
        kit::fitted(f, x, r.y + 53, cx.fonts.label, FAINT, by, w);
        let held = match (playing, &station) {
            (Some(p), _) => p.held,
            (None, Some(s)) => s.held || s.phase == b'f',
            _ => true,
        };
        let play = if station.is_some() {
            Target::Radio(0)
        } else {
            Target::Player(1)
        };
        let go = super::DOCK_GO + usize::from(!held);
        for (t, x, side, orb) in [
            (play, r.right() - 112, 52, go),
            (Target::Player(2), r.right() - 50, 40, super::NEXT_ORB),
        ] {
            let h = H::of(t);
            let o = Rect::new(x, r.y + 2 + (r.h - side) / 2, side, side);
            let at = Rect::new(o.x - 4, r.y + 4, o.w + 8, r.h - 8);
            self.s.dots.add(at, h);
            if self.s.state(h) != KeyState::Rest {
                let lit = Rect::new(o.x - 3, o.y - 3, o.w + 6, o.h + 6);
                kit::key(f, cx, lit, self.s.state(h));
            }
            if let Thumb::Made(pic) = self.m.art[orb] {
                let y = o.y as i16;
                f.push(Cmd::Pic { x: o.x, y, pic });
            } else {
                // (an old card)
                let word: &[u8] = match (t, held) {
                    (Target::Player(2), _) => b">>",
                    (_, true) => b"PLAY",
                    _ => b"PAUSE",
                };
                kit::centred(f, o, o.y + o.h / 2 + 6, cx.fonts.label, INK, word);
            }
        }
        // the song's place
        let line = Rect::new(r.x + 10, r.y, r.w - 20, 3);
        let part = playing.map_or(0, |p| {
            let total = self.song_total(p.n);
            self.m.place(p, total, cx.ms).1
        });
        let lit = (u32::from(line.w) * u32::from(part) / 1000) as u16;
        for (w, color) in [(line.w, 0xFF20_262C), (lit, 0xFF4F_B4F5)] {
            if w > 0 {
                f.push(Cmd::Tint {
                    r: Rect::new(line.x, line.y, w, line.h),
                    color: kit::keep(color),
                });
            }
        }
    }

    /// An arrow with the focus on the frame round the list: along the tabs
    /// or the dock, and back into the list from either. `None`: the focus
    /// is not on the frame.
    pub fn frame_key(&mut self, k: Key) -> Option<bool> {
        if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) {
            return None;
        }
        let at = self.s.fsel.filter(|&h| h != H::MENU)?;
        if let Some(Target::Album(_)) = at.music()
            && self.s.dots.find(at).is_some()
        {
            // the facing sleeve: the tabs over it, its songs under it, and
            // left and right turn the row
            return match k {
                Key::Up => Some(self.focus_menu()),
                Key::Down => {
                    self.s.fsel = None;
                    Some(self.s.step_focus(k) || self.focus_foot())
                }
                _ => None,
            };
        }
        let from = self.s.dots.find(at)?;
        let view = self.s.view;
        Some(match k {
            Key::Left | Key::Right => {
                let mut f = kit::Focus::default();
                f.set(from);
                // (the same row only: the tabs' or the dock's)
                let row = self.s.dots.rects();
                let moved = f.step(k, row.filter(|r| r.y.abs_diff(from.y) < 60));
                if let (true, Some(r)) = (moved, f.rect()) {
                    self.s.fsel = self.s.dots.at(r.x + r.w / 2, r.y + r.h / 2);
                }
                moved
            }
            Key::Down if from.y < view.y => {
                if self.focus_sleeve() {
                    return Some(true);
                }
                self.s.fsel = None;
                self.s.step_focus(k) || self.focus_foot()
            }
            // the tabs, the last row: the dock over them
            Key::Down if from.y == BAR.y => false,
            Key::Up if from.y == BAR.y => {
                let to = [Target::Player(1), Target::Radio(0), Target::Tab(0)];
                self.focus_frame(&to.map(H::of), false)
            }
            // the dock: the tabs under it
            Key::Down if from.y > view.y && self.focus_tabs() => true,
            Key::Up if from.y > view.y => {
                // the list's target nearest above the foot
                let y = self.s.list.offset().max(0) as u16 + view.h;
                self.s.step_from(k, Rect::new(from.x, y, from.w, 1)) || self.focus_head()
            }
            _ => false,
        })
    }

    /// The focus to the first of `to` on the frame above the list, or
    /// below it.
    fn focus_frame(&mut self, to: &[H], above: bool) -> bool {
        let y = self.s.view.y;
        let on = |h: &&H| self.s.dots.find(**h).is_some_and(|r| (r.y < y) == above);
        let found = to.iter().find(on).copied();
        if found.is_some() {
            self.s.fsel = found;
        }
        found.is_some()
    }

    /// The focus to the frame's foot: the dock's Play, or Now Playing's
    /// own tab.
    pub fn focus_foot(&mut self) -> bool {
        let to = [Target::Player(1), Target::Radio(0), Target::Tab(0)];
        self.focus_frame(&to.map(H::of), false) || self.focus_tabs()
    }

    /// The focus to the facing sleeve, in Albums.
    fn focus_sleeve(&mut self) -> bool {
        let al = self.facing().filter(|_| self.flowing());
        al.is_some_and(|al| self.focus_frame(&[H::of(Target::Album(al))], true))
    }

    /// The focus to the frame's head: the facing sleeve, else the tabs.
    pub fn focus_head(&mut self) -> bool {
        let on_sleeve = self
            .s
            .fsel
            .and_then(H::music)
            .is_some_and(|t| matches!(t, Target::Album(_)));
        (!on_sleeve && self.focus_sleeve()) || self.focus_menu()
    }

    /// The focus to the ⋯ (R864: on every page, Now Playing's too, where
    /// it lies over the page's top rather than above it).
    fn focus_menu(&mut self) -> bool {
        let there = self.s.fsel != Some(H::MENU) && self.s.dots.find(H::MENU).is_some();
        if there {
            self.s.fsel = Some(H::MENU);
        }
        there
    }

    /// The focus to the tab shown or the search's field, at the foot (once
    /// there it stays: the dock is next).
    fn focus_tabs(&mut self) -> bool {
        let tab = TABS.iter().position(|&t| Some(t) == self.m.app());
        let tab = H::of(Target::Tab(tab.unwrap_or(0) as u8));
        let on = self
            .s
            .fsel
            .and_then(|h| self.s.dots.find(h))
            .is_some_and(|r| r.y == BAR.y);
        !on && self.focus_frame(&[tab, H::of(Target::Search)], false)
    }

    /// Lists: the card's playlists (Windows Media Player's My Playlists).
    pub fn lists_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let n = usize::from(self.m.npls);
        let y = self.cloud_lists(f, cx, LX, LW);
        if n == 0 {
            let g = Rect::new(LX, y, LW, 92);
            self.s.panel(f, cx, g);
            let (head, rest): (&[u8], &[u8]) = match self.m.pls_got {
                Got::Yes => (
                    b"No playlists on the card yet",
                    b"Menu, Save queue as playlist makes one",
                ),
                Got::Failed => (b"The card's playlists can't be read", b""),
                _ => (b"Reading the card", b""),
            };
            crate::shared::text(f, top, g.x + 16, y + 40, cx.fonts.ui, TEXT, head);
            crate::shared::text(f, top, g.x + 16, y + 68, cx.fonts.label, DIM, rest);
            return g.bottom();
        }
        let g = Rect::new(LX, y, LW, n as u16 * kit::ROW + 8);
        self.s.panel(f, cx, g);
        for k in 0..n {
            let row = Rect::new(g.x, g.y + 4 + k as u16 * kit::ROW, g.w, kit::ROW);
            if !self.near(row) {
                continue;
            }
            let h = H::of(Target::Playlist(k as u8));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            let st = self.s.state(h);
            if st != KeyState::Rest {
                kit::row_key(f, cx, r, st);
            }
            if r.h == row.h {
                let name = playlist_title(self.m.pls[k].get());
                kit::row_words(f, cx, r, 0, name, b"Playlist", b"", DIM);
            }
        }
        g.bottom() + 8
    }

    /// Songs: each album's songs beside its sleeve, the albums in their
    /// order; or a search's matches.
    pub fn songs_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        if self.m.lib.got != Got::Yes {
            return self.reading(f, cx, top, 0);
        }
        if self.m.query_n > 0 {
            return self.found_page(f, cx, top);
        }
        let mut y = 0;
        let (mut drawn, mut nd) = ([u8::MAX; 12], 0);
        for i in 0..usize::from(self.m.lib.na) {
            let al = self.m.lib.album_order[i];
            let g = Rect::new(LX, y, LW, self.group_h(al));
            y += g.h + GROUP_GAP;
            if !self.near(g) {
                continue;
            }
            if nd < drawn.len() {
                drawn[nd] = al;
                nd += 1;
            }
            self.group(f, cx, top, g, al);
        }
        self.sleeves_end(cx, &drawn[..nd]);
        y
    }

    /// Album `al`'s group's height in Songs.
    fn group_h(&self, al: u8) -> u16 {
        let n = self.m.lib.albums[usize::from(al)].songs;
        GROUP_H.max(u16::from(n) * SLIM + 8)
    }

    /// One album of Songs: its sleeve (the way to its page), its names,
    /// its songs by track.
    fn group(&mut self, f: &mut Frame, cx: &Ctx, top: i32, g: Rect, al: u8) {
        self.s.panel(f, cx, g);
        let side = kit::MUSIC_BESIDE;
        let h = H::of(Target::Album(al));
        self.s
            .spot_at(Rect::new(g.x + 4, g.y + 6, side + 8, GROUP_H - 12), h);
        let r = Rect::new(g.x + 8, g.y + 10, side, side);
        self.sleeve(f, cx, r, al, self.s.state(h));
        let a = self.m.lib.albums[usize::from(al)];
        for (word, y, ink) in [(a.name.get(), 116, TEXT), (self.by(al), 132, DIM)] {
            let font = cx.fonts.label;
            crate::shared::fitted(f, top, g.x + 10, g.y + y, font, ink, word, 112);
        }
        let mut songs = [0u8; FILES];
        let n = self.m.lib.album_songs(al, &mut songs);
        for (j, &s) in songs[..n].iter().enumerate() {
            let row = Rect::new(g.x + 126, g.y + 4 + j as u16 * SLIM, g.w - 130, SLIM);
            if !self.near(row) {
                continue;
            }
            let h = H::of(Target::Song(s));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            let st = match self.s.state(h) {
                KeyState::Rest if self.m.playing.is_some_and(|p| p.n == s) => KeyState::On,
                st => st,
            };
            if st != KeyState::Rest {
                kit::row_key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let x = &self.m.lib.songs[usize::from(s)];
            let mut b = [0u8; 12];
            let tn = match x.secs {
                0 => 0,
                secs => clock_of(u32::from(secs), &mut b),
            };
            let title = match x.title.get() {
                b"" => self.files[0].name(usize::from(s)),
                t => t,
            };
            let (y, small) = (r.y + 28, cx.fonts.label);
            kit::fitted(f, r.x + 12, y, cx.fonts.ui, TEXT, title, r.w - 84);
            kit::right(f, r.right() - 12, y, small, DIM, &b[..tn]);
        }
    }

    /// The matches of the search (R763: the words in a song's title, its
    /// artist, its album or its genre).
    fn found_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let mut found = [0u8; FILES];
        let n = self.searched(&mut found);
        let g = Rect::new(LX, 0, LW, (n as u16 * kit::ROW).max(40) + 8);
        self.s.panel(f, cx, g);
        if n == 0 {
            crate::shared::text(f, top, g.x + 14, 30, cx.fonts.ui, DIM, b"No songs match");
        }
        for (i, &s) in found[..n].iter().enumerate() {
            let row = Rect::new(g.x, g.y + 4 + i as u16 * kit::ROW, g.w, kit::ROW);
            self.song_row(f, cx, row, s, H::of(Target::Song(s)), false);
        }
        self.cloud_find(f, cx, g) + 8
    }

    /// Album `al`'s artist.
    pub fn by(&self, al: u8) -> &[u8] {
        match self.m.lib.albums[usize::from(al)].other {
            VARIOUS => b"Various artists",
            a => self.m.lib.artists[usize::from(a)].name.get(),
        }
    }

    /// Every song in Songs' own order: the albums', each by track (what a
    /// song tapped there plays on into).
    pub fn songs_order(&self, out: &mut [u8; FILES]) -> usize {
        let mut n = 0;
        for &al in &self.m.lib.album_order[..usize::from(self.m.lib.na)] {
            let mut songs = [0u8; FILES];
            let k = self.m.lib.album_songs(al, &mut songs);
            let end = (n + k).min(FILES);
            out[n..end].copy_from_slice(&songs[..end - n]);
            n = end;
        }
        n
    }

    /// Where the albums under the letter after (or before) the one at the
    /// list's top begin in Songs.
    pub fn letter_beside(&self, after: bool) -> Option<u16> {
        let off = self.s.list.offset().max(0) as u16;
        let mut y = 0;
        // (the last letter begun at or above the top, and the one before)
        let (mut here, mut before) = (None::<(u8, u16)>, None);
        for &al in &self.m.lib.album_order[..usize::from(self.m.lib.na)] {
            let l = Library::letter(self.m.lib.albums[usize::from(al)].name.get());
            if here.is_none_or(|(k, _)| k != l) {
                if y > off + 4 {
                    if after {
                        return Some(y);
                    }
                    break;
                }
                before = here;
                here = Some((l, y));
            }
            y += self.group_h(al) + GROUP_GAP;
        }
        before.filter(|_| !after).map(|(_, y)| y)
    }

    /// Tab `t`'s count in words ("12 albums").
    pub fn count_of(&self, t: Tab, out: &mut [u8; 48]) -> usize {
        let lib = &self.m.lib;
        let (n, one, many): (u8, &'static [u8], &'static [u8]) = match t {
            Tab::Now => return 0,
            Tab::Songs => (lib.n, b" song", b" songs"),
            Tab::Albums => (lib.na, b" album", b" albums"),
            Tab::Artists => (lib.nr, b" artist", b" artists"),
            Tab::Genres => (lib.ng, b" genre", b" genres"),
            Tab::Lists => (self.m.npls, b" playlist", b" playlists"),
        };
        let mut d = [0u8; 4];
        join(out, &[num(usize::from(n), &mut d), plural(n, one, many)])
    }
}

impl Media {
    /// The dock's small cover made from the song's once it is read, and
    /// let go with it; and Radio's tuned card's (R1060), the same way.
    pub fn dock_cover(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        let cover = match self.m.cover {
            // (the station's own, never the one before it on the dial, nor
            // the card song's before the radio)
            Thumb::Made(p)
                if p.h == kit::MUSIC_SLEEVE
                    && !crate::tuner_view::between(&self.m)
                    && (self.m.station.is_none() || self.m.song.n == Some(super::RADIO_SONG)) =>
            {
                Some(p)
            }
            _ => None,
        };
        // R1060: a station with no cover, the tile its card has, painted
        // once (its ten tints a frame overran the Radio page's 256
        // commands: the ⋯ lost its dots)
        let station = self.m.station.is_some_and(|s| s.phase != b'f')
            && self.m.playing.or_else(|| self.m.cued()).is_none();
        let from = cover.or_else(|| {
            let k = crate::tuner_view::tile_of(crate::tuner_view::playing_group(&self.m));
            station.then(|| rp_app::Pic::of_key(k, 0, 0))
        });
        let a = small_of(pics, &mut self.m.dock_pic, from, DOCK_COVER);
        // (the tuned card's own tile the same way, when no song's cover is)
        let tuned = crate::tuner::Station::read(self.m.tune.tuned.get());
        let from = cover.filter(|_| self.m.song_art).or_else(|| {
            (!tuned.url.is_empty())
                .then(|| rp_app::Pic::of_key(crate::tuner_view::tile_of(tuned.group()), 0, 0))
        });
        let b = small_of(pics, &mut self.m.tuned_pic, from, kit::MUSIC_TUNED);
        let roomless = !(a && b);
        if roomless && !self.dock_roomless {
            self.m.said = rp_app::Text::of(b"a small cover: no room in the picture store (R1060)");
        }
        self.dock_roomless = roomless;
    }
}

/// `slot`'s small copy (`side` a side) of `cover`, made once and made again
/// when the song's cover changes or the copy is gone (R1060, the owner
/// 2026-12-24, his finger on the bar's square: "no album art ever appears
/// here"; today-0269: Music back warm with "pictures frozen 54, put back
/// 28", R923's heal had the deck's pictures, not these). False: no room.
fn small_of(
    pics: &rp_app::Pics<'static>,
    slot: &mut Option<(rp_app::Pic, rp_app::Pic)>,
    cover: Option<rp_app::Pic>,
    side: u16,
) -> bool {
    let alive = slot.is_some_and(|(p, _)| pics.read(p, |_: &[u32]| ()).is_some());
    if alive && slot.map(|(_, from)| from) == cover {
        return true;
    }
    match slot.take() {
        Some((old, _)) if alive => pics.free(old),
        _ => {}
    }
    let Some(c) = cover else { return true };
    *slot = pics.alloc_exact(side / 2, side).map(|pic| {
        if c.w == 0 {
            // (a tile's number, never a picture's handle: read as one it
            // found the store's first picture when that one's count was
            // the tile's, and Music stopped)
            pics.write(pic, |out| {
                crate::tuner_view::paint_tile(c.key(), out, usize::from(side));
            });
        } else {
            pics.read(c, |from: &[u32]| {
                pics.write(pic, |out| shrink(from, kit::MUSIC_SLEEVE, out, side));
            });
        }
        (pic, c)
    });
    slot.is_some()
}

/// A 16-bit picture `a` a side made `b` a side, each pixel the mean of the
/// ones it covers (both hold two pixels a word).
pub fn shrink(from: &[u32], a: u16, out: &mut [u32], b: u16) {
    let (a, b) = (usize::from(a), usize::from(b));
    let px = |x: usize, y: usize| {
        let span = |k: usize| k * a / b..((k + 1) * a).div_ceil(b).min(a);
        let (mut s, mut n) = ([0u32; 3], 0);
        for v in span(y) {
            for u in span(x) {
                let c = (from[v * (a / 2) + u / 2] >> (16 * (u & 1))) as u16;
                let c = rp_app::turn::rgb_of_565(c);
                for (s, at) in s.iter_mut().zip([16, 8, 0]) {
                    *s += c >> at & 255;
                }
                n += 1;
            }
        }
        let [r, g, b] = s.map(|s| (s / n) as u8);
        u32::from(super::to565(r, g, b, x, y))
    };
    for (i, w) in out.iter_mut().enumerate().take(b * b / 2) {
        let (x, y) = (i * 2 % b, i * 2 / b);
        *w = px(x, y) | px(x + 1, y) << 16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    /// Found drawing the station's hero (2026-12-24): a station's tile is
    /// asked for by its number, 0 to 8, and the store's first picture may
    /// have that count: the tile painted, never that picture read (Music
    /// stopped, "index out of bounds").
    #[test]
    fn a_stations_tile_is_never_read_as_a_picture() {
        let mut met = 0;
        for tile in 0..=crate::tuner_view::PLAIN {
            let words = rp_app::Pics::words(&kit::PIC_CLASSES);
            let block = std::boxed::Box::leak(std::vec![0u32; words].into_boxed_slice());
            let pics = rp_app::Pics::new(block, &kit::PIC_CLASSES);
            // (the slot numbered 0, in use with each count a tile may be)
            let size = kit::PIC_CLASSES
                .iter()
                .find(|&&(w, h, n)| {
                    let of: std::vec::Vec<_> =
                        (0..n).filter_map(|_| pics.alloc_exact(w, h)).collect();
                    of.iter().for_each(|&p| pics.free(p));
                    of.iter().any(|p| p.key() >> 16 == 0)
                })
                .unwrap();
            // (the least free slot is taken first; the ones over 0 held)
            let mut held = std::vec::Vec::new();
            let first = loop {
                let p = pics.alloc_exact(size.0, size.1).unwrap();
                if p.key() >> 16 != 0 {
                    held.push(p);
                } else if p.key() >= tile {
                    break p;
                } else {
                    pics.free(p);
                }
            };
            held.into_iter().for_each(|p| pics.free(p));
            met += u32::from(first.key() == tile);
            let mut slot = None;
            let from = Some(rp_app::Pic::of_key(tile, 0, 0));
            assert!(small_of(&pics, &mut slot, from, DOCK_COVER), "tile {tile}");
            let made = slot.unwrap().0;
            assert!(pics.read(made, |w| w.iter().any(|&v| v != 0)).unwrap());
            pics.free(made);
            pics.free(first);
        }
        assert!(met >= 2, "{met} tiles met a picture of their number");
    }

    /// Half black, half white keeps its halves.
    #[test]
    fn a_cover_is_shrunk_by_its_mean() {
        let n = usize::from(kit::MUSIC_SLEEVE);
        let m = usize::from(DOCK_COVER);
        let from: std::vec::Vec<u32> = (0..n * n / 2)
            .map(|i| if i * 2 % n < n / 2 { 0 } else { u32::MAX })
            .collect();
        let mut out = std::vec![1u32; m * m / 2];
        shrink(&from, n as u16, &mut out, m as u16);
        for (i, w) in out.iter().enumerate() {
            let dark = i * 2 % m < m / 2;
            let lit = w.count_ones();
            assert!(if dark { lit < 8 } else { lit == 32 }, "{i}: {w:08x}");
        }
    }
}
