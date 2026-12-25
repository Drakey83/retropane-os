//! The tuner's page (R1014, the owner's pick F3, docs/design/mockups/music/
//! radio-finder.jpg): the search over the keys of what the dial holds, the
//! dial (a tick a station, its genres and places named along it, the red
//! needle in the middle), the station under the needle, and the two either
//! side of it. Its machine is [`crate::tuner`].

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::cloud::{Cloud, List, Load};
use crate::music_app::{Host, Music, Target, View};
use crate::pclib::Kind;
use crate::tuner::{BANDS, Band, Station, TICK};
use kit::DIM;
use rp_app::MARGIN;

/// The dial's ink: the lamp's amber, the scale's words, the needle.
const AMBER: Argb = kit::keep(0xFFFF_C878);
const DUSK: Argb = kit::keep(0xFFB8_A890);
const NEEDLE: u32 = 0xFFF8_3329;
/// The URL key's width beside the bands (R1025).
const URL_W: u16 = 56;

/// The genres in LegacySync's order (`radio::GENRES`), for a station's
/// colors where it has no sleeve here.
const GENRES: [&[u8]; 16] = [
    b"Pop",
    b"Rock",
    b"News",
    b"Talk",
    b"Dance",
    b"Hip-hop",
    b"Electronic",
    b"Jazz",
    b"Classical",
    b"Country",
    b"Latin",
    b"Oldies",
    b"Ambient",
    b"Lo-fi",
    b"Metal",
    b"Vaporwave",
];

/// The record's label for a card song with no cover: its sleeve's color,
/// banded ([`tile_colors`]).
pub const PLAIN: u32 = 8;
/// Which of the eight tiles `group` has.
pub fn tile_of(group: &[u8]) -> u32 {
    let k = GENRES
        .iter()
        .position(|g| g.eq_ignore_ascii_case(group))
        .unwrap_or_else(|| {
            // (a place, or another genre: its letters pick)
            group.iter().fold(0usize, |a, &c| {
                a.wrapping_mul(31).wrapping_add(usize::from(c))
            })
        });
    k as u32 % 8
}

/// The station playing's genre, if it was tuned here (its tile's colors,
/// the same wherever it shows).
pub fn playing_group(m: &Music) -> &[u8] {
    if between(m) {
        return Station::read(m.tune.pick.get()).group();
    }
    let tuned = Station::read(m.tune.tuned.get());
    if !tuned.url.is_empty() && tuned.url == m.url.get() {
        tuned.group()
    } else {
        b""
    }
}

/// Whether the station up is the one the dial goes to, not played yet
/// ([`super::TUNED_NEXT`]): its own name and tile, never the last one's.
#[must_use]
pub fn between(m: &Music) -> bool {
    m.station.is_some_and(|s| s.why == super::TUNED_NEXT)
}

/// Tile `k`'s band `t` of eight.
fn band(k: u32, t: u32) -> u32 {
    rp_app::turn::band(tile_colors(k), t)
}

/// Tile `k` painted `side` a side at 16 bits (two pixels a word), its
/// bands, sheen and rim as [`tile_on`] draws them.
#[optimize(size)]
#[inline(never)]
pub fn paint_tile(k: u32, out: &mut [u32], side: usize) {
    for (i, w) in out.iter_mut().enumerate().take(side * side / 2) {
        let (x, y) = (i * 2 % side, i * 2 / side);
        let c = band(k, (y * 8 / side) as u32);
        let light = match y {
            0 => 0x80,
            y if y < side / 3 => 0x22,
            _ => 0,
        };
        let px = |x: usize| {
            let l = |s: u32| {
                let v = c >> s & 0xFF;
                (v + (255 - v) * light / 255) as u8
            };
            u32::from(super::to565(l(16), l(8), l(0), x, y))
        };
        *w = px(x) | px(x + 1) << 16;
    }
}

/// A tile's two colors (LegacySync's sleeve's, `radio::sleeve::colors`).
#[must_use]
pub fn tile_colors(k: u32) -> (u32, u32) {
    // (the recorder's player has the same table: R1101)
    let pairs = &rp_app::turn::PAIRS;
    pairs[match k {
        PLAIN => 8,
        k => k.min(7) as usize,
    }]
}

/// The stations the dial holds, as it stands: the saved, or LegacySync's
/// list (0 until its first page is in).
#[must_use]
#[optimize(size)]
#[inline(never)]
pub fn total(m: &Music, cloud: Option<&Cloud>, band: Band) -> u32 {
    match (band.list(), cloud) {
        (None, _) => m.stations.iter().filter(|s| !s.is_empty()).count() as u32,
        (Some(l), Some(c)) if c.list == l && c.page.total > 0 => c.page.total,
        _ => 0,
    }
}

/// Whether the stations read of `band` stand in their groups' order: fewer
/// groups begin than there are stations, and no more than the dial has
/// names for. The whole page judged, not the part on the dial, so it is
/// one answer however the dial turns.
fn in_groups(m: &Music, cloud: Option<&Cloud>, band: Band) -> bool {
    let from = cloud.map_or(0, |c| c.page.from);
    let from = if band.list().is_none() { 0 } else { from };
    let (mut rows, mut starts) = (0, 0);
    let mut last: &[u8] = b"";
    while let Some(s) = station_at(m, cloud, band, from + rows) {
        if s.group() != last {
            last = s.group();
            starts += 1;
            if starts > 8 {
                return false;
            }
        }
        rows += 1;
    }
    starts < rows
}

/// Station `i` of the dial, where this page holds it.
#[must_use]
#[optimize(size)]
#[inline(never)]
pub fn station_at<'a>(
    m: &'a Music,
    cloud: Option<&'a Cloud>,
    band: Band,
    i: u32,
) -> Option<Station<'a>> {
    match band.list() {
        None => m
            .stations
            .get(i as usize)
            .filter(|s| !s.is_empty())
            .map(|s| Station::read(s.get())),
        Some(l) => {
            let c = cloud.filter(|c| c.list == l && c.load == Load::Ready)?;
            let r = c.page.row(i.checked_sub(c.page.from)? as usize)?;
            (r.kind == Kind::Station).then_some(Station {
                url: r.uri.as_bytes(),
                name: r.name.as_bytes(),
                by: r.by.as_bytes(),
                how: r.album.as_bytes(),
                cover: r.cover.as_bytes(),
            })
        }
    }
}

/// A station's tile at `r`, each part put on the screen by `on` (the page's
/// scroll, or as it is on the bar).
#[optimize(size)]
#[inline(never)]
pub fn tile_on(f: &mut Frame, r: Rect, group: &[u8], on: &dyn Fn(Rect) -> Option<Rect>) {
    let mix = |t: u32| kit::keep(band(tile_of(group), t));
    for k in 0..8u16 {
        let band = Rect::new(r.x, r.y + k * r.h / 8, r.w, r.h / 8 + 1);
        if let Some(s) = on(band) {
            f.push(Cmd::Tint {
                r: s,
                color: mix(u32::from(k)),
            });
        }
    }
    // the glass's sheen and rim
    if let Some(s) = on(Rect::new(r.x, r.y, r.w, r.h / 3)) {
        f.push(Cmd::Tint {
            r: s,
            color: kit::keep(0x22FF_FFFF),
        });
    }
    if let Some(s) = on(Rect::new(r.x, r.y, r.w, 1)) {
        f.push(Cmd::Tint {
            r: s,
            color: kit::keep(0x80FF_FFFF),
        });
    }
}

impl<H: Host> View<'_, H> {
    /// The tuner's page; its height.
    #[optimize(size)]
    #[inline(never)]
    pub fn tuner_page(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let top = i32::from(self.s.view.y) - self.s.list.offset();
        let band = self.m.tune.band;
        // what the dial holds and the search key, on black glass (F3); the
        // field while a search or an address is typed
        let b = Rect::new(MARGIN, 0, WIDE, 42);
        if let Some(s) = self.s.screen(b) {
            crate::library::black_glass(f, cx, s);
        }
        let find = Rect::new(b.right() - 46, b.y, 44, b.h);
        let ink = kit::keep(0xFFF0_F2F4);
        if self.m.typing_url || band == Band::Found {
            let field = Rect::new(b.x + 4, b.y + 4, b.w - 56, b.h - 8);
            let h = H::of(if self.m.address {
                Target::Address
            } else {
                Target::Url
            });
            self.s.spot_at(field, h);
            if let Some(s) = self.s.screen(field) {
                let st = match self.s.state(h) {
                    KeyState::Rest if self.m.typing_url => KeyState::On,
                    st => st,
                };
                kit::key(f, cx, s, st);
            }
            let mut shown = [0u8; 201];
            let u = if self.m.address {
                self.m.url.get()
            } else {
                self.m.find.get()
            };
            shown[..u.len()].copy_from_slice(u);
            let mut k = u.len();
            if self.m.typing_url {
                shown[k] = b'_';
                k += 1;
            }
            let (line, ink) = if k == 0 {
                (
                    if self.m.address {
                        &b"A station's address: http://..."[..]
                    } else {
                        &b"A station, a genre or a place"[..]
                    },
                    kit::keep(0xFFCC_D3DA),
                )
            } else {
                (&shown[k.saturating_sub(30)..k], ink)
            };
            crate::shared::fitted(
                f,
                top,
                field.x + 10,
                26,
                cx.fonts.ui,
                ink,
                line,
                field.w - 20,
            );
            // the search let go
            let h = H::of(Target::Band(255));
            self.s.spot_at(find, h);
            if let Some(s) = self.s.screen(find) {
                if self.s.state(h) != KeyState::Rest {
                    kit::key(f, cx, crate::library::lit_in(s), self.s.state(h));
                }
                kit::centred(f, s, s.y + 27, cx.fonts.ui, ink, b"X");
            }
        } else {
            // R1025: the bands, then the URL key, then the looking glass
            let kw = (b.w - 48 - URL_W) / BANDS.len() as u16;
            let url = Rect::new(find.x - URL_W, b.y, URL_W, b.h);
            let h = H::of(Target::Address);
            self.s.spot_at(url, h);
            if let Some(s) = self.s.screen(url) {
                if self.s.state(h) != KeyState::Rest {
                    kit::key(f, cx, crate::library::lit_in(s), self.s.state(h));
                }
                kit::centred(f, s, s.y + 27, cx.fonts.ui, ink, b"URL");
            }
            for (i, (which, word)) in BANDS.iter().enumerate() {
                let key = Rect::new(b.x + 2 + i as u16 * kw, b.y, kw, b.h);
                let h = H::of(Target::Band(i as u8));
                self.s.spot_at(key, h);
                if let Some(s) = self.s.screen(key) {
                    let st = match self.s.state(h) {
                        KeyState::Rest if *which == band => KeyState::On,
                        st => st,
                    };
                    if st != KeyState::Rest {
                        kit::key(f, cx, crate::library::lit_in(s), st);
                    }
                    kit::centred(f, s, s.y + 27, cx.fonts.ui, ink, word);
                }
            }
            let h = H::of(Target::Url);
            self.s.spot_at(find, h);
            if let Some(s) = self.s.screen(find) {
                if self.s.state(h) != KeyState::Rest {
                    kit::key(f, cx, crate::library::lit_in(s), self.s.state(h));
                }
                let n = crate::library::SIGN as u16;
                if self.m.sign.is_none()
                    && let Some(pics) = cx.pics
                {
                    self.m.sign = pics.alloc(n, n).inspect(|&p| {
                        pics.write(p, crate::library::sign);
                    });
                }
                if let Some(pic) = self.m.sign {
                    f.push(Cmd::Pic {
                        x: s.x + (s.w - n) / 2,
                        y: (s.y + (s.h - n) / 2) as i16,
                        pic,
                    });
                }
            }
        }
        let cloud = self.cloud.as_deref();
        let n = total(self.m, cloud, band);
        // the dial
        // the mock's (R1023): the page's width less 8 a side, 150 tall
        let g = Rect::new(
            8,
            b.bottom() + 6,
            crate::dial_art::DIAL_W,
            crate::dial_art::DIAL_H,
        );
        self.s.spot_at(g, H::of(Target::Dial));
        self.dial(f, cx, g, band, n);
        // the station under the needle
        let c = Rect::new(MARGIN, g.bottom() + 6, WIDE, 134);
        self.s.panel(f, cx, c);
        // (copied: the page is drawn on while it is read)
        let here =
            station_at(self.m, self.cloud.as_deref(), band, self.m.tune.needle).map(|s| s.record());
        let here = here.as_ref().map(|r| Station::read(r.get()));
        let says = self.dial_says(band, n);
        match here {
            Some(st) => {
                let tuned = crate::tuner::Station::read(self.m.tune.tuned.get()).url == st.url;
                // R1060 (the owner, 2026-12-24, his finger on this square:
                // "no album art here either"): the station tuned and playing
                // a song whose cover came, that cover, as on the hero
                let art = Rect::new(c.x + 12, c.y + 11, 112, 112);
                let tile = tile_of(st.group());
                let song = self.m.tuned_pic.filter(|&(_, from)| {
                    (from.w == 0 && from.key() == tile)
                        || tuned
                            && self.m.song_art
                            && self.m.station.is_some_and(|s| s.phase == b'p')
                            && self.m.cover == crate::Thumb::Made(from)
                });
                match (song, self.s.screen(art)) {
                    (Some((pic, _)), Some(s)) if s.h == art.h => f.push(Cmd::Pic16 {
                        x: s.x,
                        y: s.y as i16,
                        pic,
                    }),
                    _ => self.tile(f, art, st.group()),
                }
                let x = c.x + 136;
                let mut d = [0u8; 4];
                let mut e = [0u8; 4];
                let mut l = [0u8; 64];
                let head: &[u8] = if tuned { b"TUNED  " } else { b"" };
                let k = join(
                    &mut l,
                    &[
                        head,
                        num(self.m.tune.needle as usize + 1, &mut d),
                        b" OF ",
                        num(n as usize, &mut e),
                        b"  ",
                        st.group(),
                    ],
                );
                l[..k].make_ascii_uppercase();
                crate::shared::text(f, top, x, c.y + 26, cx.fonts.label, DIM, &l[..k]);
                crate::shared::fitted(
                    f,
                    top,
                    x,
                    c.y + 54,
                    cx.fonts.title,
                    TEXT,
                    st.name,
                    c.right() - x - 10,
                );
                // what it plays now, once it is the one tuned
                let now = self
                    .m
                    .station
                    .filter(|s| tuned && s.phase == b'p' && !s.title.is_empty());
                let now = now.map(|s| s.title);
                let (words, ink) = match (now.as_ref(), self.m.station) {
                    (Some(t), _) => (t.get(), TEXT),
                    (None, Some(s)) if tuned && s.phase == b'f' => (super::station_why(&s), DIM),
                    (None, Some(_)) if tuned => (&b"Connecting"[..], DIM),
                    _ => (st.by, DIM),
                };
                crate::shared::fitted(
                    f,
                    top,
                    x,
                    c.y + 78,
                    cx.fonts.ui,
                    ink,
                    words,
                    c.right() - x - 10,
                );
                let saved = self.saved_at(st.url).is_some();
                let word: &[u8] = if saved { b"SAVED" } else { b"+ SAVE" };
                self.s.word_key(
                    f,
                    cx,
                    Rect::new(x, c.y + 90, 110, 36),
                    word,
                    H::of(Target::TuneSave),
                );
                if tuned && self.m.station.is_some() {
                    let pause: &[u8] = if self.m.station.is_some_and(|s| s.held) {
                        b"PLAY"
                    } else {
                        b"PAUSE"
                    };
                    self.s.word_key(
                        f,
                        cx,
                        Rect::new(x + 116, c.y + 90, 96, 36),
                        pause,
                        H::of(Target::Radio(0)),
                    );
                    self.s.word_key(
                        f,
                        cx,
                        Rect::new(x + 218, c.y + 90, 80, 36),
                        b"STOP",
                        H::of(Target::Radio(1)),
                    );
                }
            }
            None => {
                crate::shared::fitted(f, top, c.x + 16, c.y + 62, cx.fonts.ui, DIM, says, c.w - 32);
            }
        }
        // either side on the dial (a search's genres and places with it)
        let jumps = self.jumps();
        let rows = 2u16;
        let e = Rect::new(MARGIN, c.bottom() + 6, WIDE, 24 + rows * 52);
        self.s.panel(f, cx, e);
        let title: &[u8] = if jumps > 0 {
            b"GENRES AND PLACES"
        } else {
            b"EITHER SIDE ON THE DIAL"
        };
        crate::shared::text(f, top, e.x + 14, e.y + 18, cx.fonts.label, DIM, title);
        for k in 0..rows {
            let row = Rect::new(e.x, e.y + 22 + k * 52, e.w, 52);
            if jumps > 0 {
                self.jump_row(f, cx, row, k as u8);
                continue;
            }
            let i = match k {
                0 => self.m.tune.needle.checked_sub(1),
                _ => Some(self.m.tune.needle + 1).filter(|&i| i < n),
            };
            let Some(rec) = i
                .and_then(|i| station_at(self.m, self.cloud.as_deref(), band, i))
                .map(|s| s.record())
            else {
                continue;
            };
            let st = Station::read(rec.get());
            let h = H::of(Target::Near(k as u8));
            self.s.spot_at(row, h);
            if let Some(s) = self.s.screen(row)
                && self.s.state(h) != KeyState::Rest
            {
                kit::row_key(f, cx, s, self.s.state(h));
            }
            self.tile(f, Rect::new(row.x + 12, row.y + 8, 36, 36), st.group());
            crate::shared::fitted(
                f,
                top,
                row.x + 58,
                row.y + 24,
                cx.fonts.ui,
                TEXT,
                st.name,
                row.w - 160,
            );
            let mut l = [0u8; 96];
            let gap: &[u8] = if st.how.is_empty() { b"" } else { b", " };
            let k2 = join(&mut l, &[st.by, gap, st.how]);
            crate::shared::fitted(
                f,
                top,
                row.x + 58,
                row.y + 42,
                cx.fonts.label,
                DIM,
                &l[..k2],
                row.w - 160,
            );
            let word: &[u8] = if self.saved_at(st.url).is_some() {
                b"SAVED"
            } else {
                b""
            };
            if let Ok(ty) = u16::try_from(top + i32::from(row.y + 32)) {
                kit::right(f, row.right() - 14, ty, cx.fonts.label, DIM, word);
            }
        }
        e.bottom() + 6
    }

    /// What the dial says where it has no station to show.
    #[optimize(size)]
    #[inline(never)]
    fn dial_says(&self, band: Band, n: u32) -> &[u8] {
        let c = self.cloud.as_deref();
        match (band.list(), c) {
            (None, _) if n == 0 => b"Stations you save are kept here",
            (Some(_), None) => b"Not connected: dock it or join Wi-Fi to find stations",
            // R1020: the X51v's own directory says why (not connected, the
            // directory not answering), else the dial asks for a touch
            (Some(l), Some(c)) if c.list == l && c.load == Load::Failed => match c.why.get() {
                w if w.starts_with(b"Not connected") => w,
                _ => b"The stations didn't come: touch the dial to try again",
            },
            (Some(_), Some(c)) if c.load == Load::Ready && n == 0 => b"No stations found",
            (Some(_), _) if self.m.station.is_some() => {
                b"Turn the dial: the station stops while it tunes"
            }
            _ => b"Finding stations...",
        }
    }

    /// The dial's three layers and its scale's ten ticks (R1068), painted
    /// once into the pictures' store (again if the store let them go);
    /// `None` with no room (without the ticks' alone, the layers still).
    #[optimize(size)]
    #[inline(never)]
    fn dial_layers(&mut self, cx: &Ctx) -> Option<([Pic; 3], Option<Pic>)> {
        use crate::dial_art::{DIAL_H, DIAL_WORDS, TEN_H, TEN_WORDS, paint, paint_ten};
        let pics = cx.pics?;
        if let Some(d) = self.m.dial {
            let all = d.0.iter().chain(&d.1);
            if all.clone().all(|&p| pics.is_live(p)) {
                return Some(d);
            }
            all.for_each(|&p| pics.free(p));
            self.m.dial = None;
        }
        // R1038 (the owner, 2026-12-24: "the dial fps is very slow";
        // today-0248: Music's draws 23 ms a frame): all placed before
        // any is painted, and none tried again each frame, so a store
        // without their room never paints two of them a frame to let go
        if self.m.dial_none {
            return None;
        }
        let got = [(); 3].map(|()| pics.alloc_exact(DIAL_WORDS, DIAL_H));
        let [Some(a), Some(b), Some(c)] = got else {
            got.into_iter().flatten().for_each(|p| pics.free(p));
            self.m.dial_none = true;
            self.m.said = Text::of(b"dial: no picture room");
            return None;
        };
        for (k, p) in [a, b, c].into_iter().enumerate() {
            pics.write(p, |px| paint(k, px));
        }
        let ten = pics.alloc_exact(TEN_WORDS, TEN_H);
        match ten {
            Some(p) => {
                pics.write(p, paint_ten);
            }
            None => self.m.said = Text::of(b"dial: no room for its ticks"),
        }
        let d = ([a, b, c], ten);
        self.m.dial = Some(d);
        Some(d)
    }

    /// The dial in `g`: the lamp-lit glass, a tick a station (taller where
    /// a genre or a place begins, its name over it), the needle.
    #[optimize(size)]
    #[inline(never)]
    fn dial(&mut self, f: &mut Frame, cx: &Ctx, g: Rect, band: Band, n: u32) {
        use crate::dial_art::{SCALE_INK, SHORT, TALL};
        let top = i32::from(self.s.view.y) - self.s.list.offset();
        let Some(s) = self.s.screen(g) else { return };
        // the mock's glass, lamp and pane (R1023): its three layers, else
        // (no room for them) their flat tints
        let art = self.dial_layers(cx);
        if let Some((layers, _)) = art
            && let Ok(y) = i16::try_from(top + i32::from(g.y))
        {
            for (pic, ink) in layers.into_iter().zip(crate::dial_art::DIAL_INKS) {
                f.push(Cmd::Cover {
                    x: g.x,
                    y,
                    pic,
                    color: kit::keep(ink),
                });
            }
        } else {
            for (r, color) in [
                (s, 0xF00E_0C0F),
                (Rect::new(s.x, s.y, s.w, s.h / 3), 0x18FF_FFFF),
                (Rect::new(s.x + 2, s.y + 66, s.w - 4, 52), 0x28F2_8C1F),
                (Rect::new(s.x + 2, s.y + 80, s.w - 4, 26), 0x20F2_8C1F),
                (Rect::new(s.x, s.y, s.w, 1), 0x99B3_BDCC),
            ] {
                f.push(Cmd::Tint {
                    r,
                    color: kit::keep(color),
                });
            }
        }
        let mid = g.x + g.w / 2;
        let needle = self.m.tune.needle;
        let half = i32::from((g.w / 2 - 14) / TICK);
        let cloud = self.cloud.as_deref();
        // R1033 (the owner, 2026-12-23: "the dial looks nothing like it is
        // supposed to"): the names along the top, as F3 has them across the
        // whole scale: LegacySync's marks (where each genre or place
        // begins), else where the page's own rows change group
        let page = cloud.filter(|c| band.list() == Some(c.list) && c.load == Load::Ready);
        let mut names = [(0i32, [0u8; 16], 0usize); 8];
        let mut nn = 0;
        // the name whose first station isn't known, and where it is said
        let mut begun = None;
        let mut add = |i: u32, w: &[u8]| {
            let d = i64::from(i) - i64::from(needle);
            if nn < names.len() && d.abs() <= i64::from(half) + 40 {
                let k = w.len().min(16);
                names[nn].0 = d as i32;
                names[nn].1[..k].copy_from_slice(&w[..k]);
                names[nn].1[..k].make_ascii_uppercase();
                names[nn].2 = k;
                nn += 1;
            }
        };
        let marked = page.filter(|c| c.page.mark(0).is_some());
        let grouped = marked.is_some()
            || matches!(band, Band::Genres | Band::Places)
            || in_groups(self.m, cloud, band);
        if let Some(c) = marked {
            for k in 0..crate::pclib::MARKS {
                if let Some((i, w)) = c.page.mark(k) {
                    add(i, w);
                }
            }
        } else {
            // a list in its groups' order has a name wherever they change;
            // on any other nearly every station is of another genre than
            // its neighbor, so the eight names went to the dial's left, a
            // block of tall ticks that jumped as it turned (R1096, the
            // owner, 2026-12-24: "it shows two rows of dials with the second
            // one glitching, blinking in and out"): the needle's own there
            let group = |d: i32| {
                u32::try_from(i64::from(needle) + i64::from(d))
                    .ok()
                    .and_then(|i| station_at(self.m, cloud, band, i))
                    .map(|s| s.group())
            };
            if grouped {
                // (a name begins at a station only where the one before it
                // is known to be of another, or it is the first: the dial's
                // left edge, and the first station read while a page comes,
                // stood tall and stayed there as the scale turned, R1112)
                let mut last: &[u8] = b"";
                let mut before = false;
                for d in -half - 1..=half {
                    let g = group(d);
                    if let Some(g) = g.filter(|g| *g != last) {
                        last = g;
                        let i = i64::from(needle) + i64::from(d);
                        if before || i == 0 {
                            // (one beginning right at the edge is its own)
                            begun = begun.filter(|b| *b != d);
                            add(i as u32, g);
                        } else {
                            // begun off the dial: said at its left edge
                            let d = if d > 0 { d } else { -half };
                            begun = Some(d);
                            add((i64::from(needle) + i64::from(d)) as u32, g);
                        }
                    }
                    before = g.is_some();
                }
            } else if let Some(g) = group(0) {
                add(needle, g);
            }
        }
        let names = &names[..nn];
        // the scale: a tick a station, the mock's (52-70% down), a tall one
        // (44-78%) every tenth and where a name begins; read or not, a
        // station is on the scale (a dial with nothing read yet is dim)
        let ink = if n == 0 {
            kit::keep(0x66FF_BC52)
        } else {
            SCALE_INK
        };
        let first = (-half).max(if n > 0 {
            -(needle.min(1000) as i32)
        } else {
            -half
        });
        let last = half.min(if n > 0 {
            (i64::from(n) - 1 - i64::from(needle)).min(1000) as i32
        } else {
            half
        });
        let tenth = |d: i32| (i64::from(needle) + i64::from(d)).rem_euclid(10) == 0;
        let named = |d: i32| grouped && begun != Some(d) && names.iter().any(|m| m.0 == d);
        let at = |d: i32| i32::from(mid) + d * i32::from(TICK);
        let mark = |f: &mut Frame, d: i32, (y, h): (u16, u16)| {
            if let Some(r) = self.s.screen(Rect::new(at(d) as u16, g.y + y, 2, h)) {
                f.push(Cmd::Tint { r, color: ink });
            }
        };
        // R1068: ten ticks a picture wherever ten stations are, one at a
        // time before the first of those and after the last (never a clip
        // to cut one: it would end the page's own list, and with it the
        // page's scrolling and its cut above the key), and a name's between
        // two tenths made tall
        let ten = art
            .and_then(|a| a.1)
            .filter(|_| n > 0)
            .zip(i16::try_from(top + i32::from(g.y + TALL.0)).ok());
        let mut d = first;
        while d <= last {
            if let Some((pic, y)) = ten
                && tenth(d)
                && d + 9 <= last
            {
                f.push(Cmd::Cover {
                    x: at(d) as u16,
                    y,
                    pic,
                    color: ink,
                });
                for m in names.iter().filter(|_| grouped) {
                    if begun != Some(m.0) && (d + 1..d + 10).contains(&m.0) {
                        mark(f, m.0, (TALL.0, SHORT.0 - TALL.0));
                        let foot = SHORT.0 + SHORT.1;
                        mark(f, m.0, (foot, TALL.0 + TALL.1 - foot));
                    }
                }
                d += 10;
            } else {
                mark(f, d, if tenth(d) || named(d) { TALL } else { SHORT });
                d += 1;
            }
        }
        // the names at their ticks: the needle's own first (from the left
        // edge where it began off the dial), then out from it, none crowded
        let mut placed = [(0u16, 0u16); 8];
        let mut np = 0;
        let own = names.iter().filter(|m| m.0 <= 0).max_by_key(|m| m.0);
        let rest = names.iter().filter(|m| m.0 > 0 || Some(*m) != own);
        if let Ok(ty) = u16::try_from(top + i32::from(g.y + 34)) {
            for m in own.into_iter().chain(rest) {
                let w = cx.fonts.label.width(&m.1[..m.2]);
                let x = (i32::from(mid) + m.0 * i32::from(TICK)).max(i32::from(g.x + 14));
                let Ok(x) = u16::try_from(x) else { continue };
                if x + w >= g.right() - 8
                    || placed[..np]
                        .iter()
                        .any(|&(a, b)| x < b + 12 && x + w + 12 > a)
                {
                    continue;
                }
                kit::text(f, x, ty, cx.fonts.label, AMBER, &m.1[..m.2]);
                placed[np] = (x, x + w);
                np += 1;
            }
        }
        // (the mock's needle: 20-92% down)
        if let Some(r) = self.s.screen(Rect::new(mid - 1, g.y + 30, 3, 108)) {
            f.push(Cmd::Tint {
                r,
                color: kit::keep(NEEDLE),
            });
        }
        if let Ok(ty) = u16::try_from(top + i32::from(g.y + g.h - 14)) {
            kit::text(f, g.x + 14, ty, cx.fonts.label, DUSK, b"< TURN");
            kit::right(f, g.right() - 14, ty, cx.fonts.label, DUSK, b"TURN >");
        }
    }

    /// R1013 H3, the owner's pick (2026-12-23): a station's sleeve with no
    /// cover: black glass, the station's tile in its genre's colors where
    /// its logo would be, its name along the foot.
    #[optimize(size)]
    #[inline(never)]
    pub fn station_sleeve(&self, f: &mut Frame, cx: &Ctx, r: Rect) {
        let st = self.m.station;
        let tuned = Station::read(self.m.tune.tuned.get());
        let ours = !tuned.url.is_empty() && tuned.url == self.m.url.get() && !between(self.m);
        let name: &[u8] = match (ours, &st) {
            (true, _) => tuned.name,
            (false, Some(s)) if !s.name.is_empty() => s.name.get(),
            _ => Station::read(self.m.url.get()).name,
        };
        // black glass, lit a little at its top
        for k in 0..4u16 {
            let band = Rect::new(r.x, r.y + k * r.h / 4, r.w, r.h / 4 + 1);
            if let Some(s) = self.s.screen(band) {
                let c = 0x1A - 0x05 * u32::from(k);
                f.push(Cmd::Fill {
                    r: s,
                    // (black in the light look too: its name is light)
                    color: kit::keep(0xFF00_0000 | c << 16 | c << 8 | (c + 4)),
                });
            }
        }
        // the tile where its logo would be (the mock-up's place: 22%, 14%,
        // 56% a side)
        let side = r.w * 56 / 100;
        self.tile(
            f,
            Rect::new(r.x + r.w * 22 / 100, r.y + r.h * 14 / 100, side, side),
            playing_group(self.m),
        );
        if let Some(s) = self.s.screen(r)
            && s.h == r.h
        {
            let w = cx.fonts.label.width(name).min(r.w - 16);
            kit::fitted(
                f,
                r.x + (r.w - w) / 2,
                s.y + r.h - 16,
                cx.fonts.label,
                kit::keep(0xFFE8_ECF0),
                name,
                r.w - 16,
            );
        }
    }

    /// A station's tile in its genre's colors (its sleeve is the deck's).
    fn tile(&self, f: &mut Frame, r: Rect, group: &[u8]) {
        tile_on(f, r, group, &|r| self.s.screen(r));
    }

    /// The saved station at `url`, if it is.
    #[must_use]
    pub fn saved_at(&self, url: &[u8]) -> Option<usize> {
        self.m
            .stations
            .iter()
            .position(|s| !s.is_empty() && Station::read(s.get()).url == url)
    }

    /// The jumps a search found (genres and places), on the page.
    #[optimize(size)]
    #[inline(never)]
    fn jumps(&self) -> u8 {
        let Some(c) = self
            .cloud
            .as_deref()
            .filter(|c| c.list == List::Stations && c.load == Load::Ready)
        else {
            return 0;
        };
        (0..c.page.len())
            .filter(|&i| c.page.row(i).is_some_and(|r| r.kind == Kind::Jump))
            .count()
            .min(2) as u8
    }

    /// Jump `k` of a search: a genre or a place to turn the dial to.
    #[optimize(size)]
    #[inline(never)]
    fn jump_row(&mut self, f: &mut Frame, cx: &Ctx, row: Rect, k: u8) {
        let top = i32::from(self.s.view.y) - self.s.list.offset();
        let Some(c) = self.cloud.as_deref() else {
            return;
        };
        let Some(r) = (0..c.page.len())
            .filter_map(|i| c.page.row(i))
            .filter(|r| r.kind == Kind::Jump)
            .nth(usize::from(k))
        else {
            return;
        };
        let (mut name, mut what) = ([0u8; 64], [0u8; 16]);
        let nn = r.name.len().min(64);
        name[..nn].copy_from_slice(&r.name.as_bytes()[..nn]);
        let wn = r.by.len().min(16);
        what[..wn].copy_from_slice(&r.by.as_bytes()[..wn]);
        let h = H::of(Target::Jump(k));
        self.s.spot_at(row, h);
        if let Some(s) = self.s.screen(row)
            && self.s.state(h) != KeyState::Rest
        {
            kit::row_key(f, cx, s, self.s.state(h));
        }
        crate::shared::fitted(
            f,
            top,
            row.x + 14,
            row.y + 28,
            cx.fonts.ui,
            TEXT,
            &name[..nn],
            row.w - 120,
        );
        if let Ok(ty) = u16::try_from(top + i32::from(row.y + 28)) {
            kit::right(f, row.right() - 14, ty, cx.fonts.label, DIM, &what[..wn]);
        }
    }

    /// The tuner's targets acted on.
    #[optimize(size)]
    #[inline(never)]
    pub fn tuner_act(&mut self, t: Target, ms: u32) -> Reply {
        match t {
            // the search let go: the dial as it held before it
            Target::Band(255) => {
                (self.m.typing_url, self.m.url) = (false, rp_app::Text::EMPTY);
                if self.m.tune.band == Band::Found {
                    self.show_band(Band::Popular, 0);
                }
            }
            Target::Band(k) => {
                let band = BANDS[usize::from(k) % BANDS.len()].0;
                self.show_band(band, 0);
            }
            // R1033: Enter on the dial tunes the station under the needle
            Target::Dial if self.dial_holds() => {
                self.m.tune.turned = Some(ms.wrapping_sub(crate::tuner::SETTLE_MS));
            }
            // R1033 (the owner: the empty dial "doesnt work at all"): an
            // empty dial touched asks the PC for its stations again
            Target::Dial => self.show_band(self.m.tune.band, 0),
            Target::Near(k) => {
                let n = total(self.m, self.cloud.as_deref(), self.m.tune.band);
                self.m.tune.turn(if k == 0 { -1 } else { 1 }, n, ms);
                // (a row tapped tunes at once)
                self.m.tune.turned = Some(ms.wrapping_sub(crate::tuner::SETTLE_MS));
            }
            Target::Jump(k) => {
                let uri = self.cloud.as_deref().and_then(|c| {
                    (0..c.page.len())
                        .filter_map(|i| c.page.row(i))
                        .filter(|r| r.kind == Kind::Jump)
                        .nth(usize::from(k))
                        .map(|r| Text::<64>::of(r.uri.as_bytes()))
                });
                if let Some(u) = uri {
                    let u = u.get();
                    let band = if u.starts_with(b"r=places") {
                        Band::Places
                    } else {
                        Band::Genres
                    };
                    let at = u
                        .split(|&c| c == b'&')
                        .find_map(|p| p.strip_prefix(b"at="))
                        .unwrap_or(b"");
                    // (its words as the PC said them: %20 stays, it is read back)
                    let mut g = [0u8; 40];
                    let mut gn = 0;
                    let mut i = 0;
                    while i < at.len() && gn < g.len() {
                        let c = if at[i] == b'%' && i + 2 < at.len() {
                            let h = core::str::from_utf8(&at[i + 1..i + 3])
                                .ok()
                                .and_then(|h| u8::from_str_radix(h, 16).ok());
                            i += 2;
                            h.unwrap_or(b' ')
                        } else {
                            at[i]
                        };
                        g[gn] = c;
                        gn += 1;
                        i += 1;
                    }
                    self.m.tune.set(band, 0);
                    if let (Some(c), Some(l)) = (self.cloud.as_deref_mut(), band.list()) {
                        c.dial(l, 0, &g[..gn]);
                    }
                }
            }
            // R1060 (the owner, 2026-12-24: "stations button on music card
            // does nothing"): on Today's card the app opens on the dial (the
            // card shows no dial of its own; set here, it went unseen)
            Target::Tuner if self.m.app().is_none() => {
                return Reply::Open(rp_app::system::Place::MusicRadio);
            }
            Target::Tuner => {
                self.m.detail = Some(crate::music_app::Detail::Radio);
                let (band, at) = (self.m.tune.band, self.m.tune.needle);
                self.show_band(band, at);
                self.s.list.top();
                self.s.fsel = None;
            }
            Target::TuneSave => {
                let band = self.m.tune.band;
                let rec = if self.m.detail == Some(crate::music_app::Detail::Radio) {
                    station_at(self.m, self.cloud.as_deref(), band, self.m.tune.needle)
                        .map(|s| s.record())
                } else {
                    // (on the deck: the station playing, tuned or typed)
                    let t = self.m.tune.tuned;
                    let tuned = Station::read(t.get()).url == self.m.url.get();
                    Some(if tuned { t } else { Text::of(self.m.url.get()) })
                        .filter(|r| !r.is_empty())
                };
                if let Some(rec) = rec {
                    let url = Station::read(rec.get()).url;
                    match self.saved_at(url) {
                        // saved: let go (the saved dial keeps its place)
                        // (in place: a copy of all sixteen passed the stack
                        // rule's 4 KB)
                        Some(k) => {
                            self.m.stations.copy_within(k + 1.., k);
                            self.m.stations[STATIONS - 1] = crate::tuner::Rec::EMPTY;
                        }
                        None => {
                            // (the newest last: the dial's order is the
                            // order they were saved in; full, the oldest goes)
                            let n = self.m.stations.iter().filter(|s| !s.is_empty()).count();
                            if n == STATIONS {
                                self.m.stations.copy_within(1.., 0);
                                self.m.stations[STATIONS - 1] = rec;
                            } else {
                                self.m.stations[n] = rec;
                            }
                        }
                    }
                    self.m.stations_dirty = true;
                }
            }
            _ => return Reply::Nothing,
        }
        Reply::Animate
    }

    /// Back or Next on the deck while a station plays: the saved station
    /// before or after it (the first, if it isn't saved), tuned.
    #[optimize(size)]
    #[inline(never)]
    pub fn saved_step(&mut self, ahead: bool) {
        let n = self.m.stations.iter().filter(|s| !s.is_empty()).count();
        if n == 0 {
            return;
        }
        let k = match self.saved_at(self.m.url.get()) {
            Some(k) if ahead => (k + 1) % n,
            Some(k) => (k + n - 1) % n,
            None => 0,
        };
        let now = self.m.tune.now;
        self.m.tune.set(Band::Saved, k as u32);
        self.m.tune.turned = Some(now.wrapping_sub(crate::tuner::SETTLE_MS));
    }

    /// Now Playing while a station is up (R1013, the owner's pick H3): the
    /// deck as a song has it (its sleeve the station's logo on black
    /// glass, the record turning, the meters), the song it names over the
    /// station's name, LIVE where the song's place is, and under it the
    /// saved stations, as a song's next is; [`Self::station_on_deck`] the
    /// deck alone (Home's music card too, R1014).
    #[optimize(size)]
    #[inline(never)]
    pub fn station_on_deck(&mut self, f: &mut Frame, cx: &Ctx, top: i32, s: super::Station) {
        let t = self.m.tune.tuned;
        let tuned = Station::read(t.get());
        let ours = tuned.url == self.m.url.get() && !tuned.url.is_empty() && !between(self.m);
        let name: &[u8] = match (ours, s.name.is_empty()) {
            (true, _) => tuned.name,
            (false, false) => s.name.get(),
            (false, true) => Station::read(self.m.url.get()).name,
        };
        // the song it names: "Artist - Title" as stations say it
        let said_title = s.title;
        let words = said_title.get();
        let cut = words.windows(3).position(|w| w == b" - ");
        let (artist, title): (&[u8], &[u8]) = match cut {
            Some(k) if s.phase == b'p' => (&words[..k], &words[k + 3..]),
            _ if s.phase == b'p' && !words.is_empty() => (b"", words),
            _ => (b"", b""),
        };
        let mut song = self.m.song;
        song.n = Some(super::RADIO_SONG);
        let why;
        (song.title, song.artist, song.album) = match s.phase {
            b'p' if !title.is_empty() => (Text::of(title), Text::of(artist), Text::of(name)),
            b'p' => (
                Text::of(name),
                Text::of(if ours { tuned.by } else { b"" }),
                Text::EMPTY,
            ),
            b'f' => {
                why = super::station_why(&s);
                (Text::of(name), Text::of(why), Text::EMPTY)
            }
            // R1030: the last played, ready to play again
            b'r' => (
                Text::of(name),
                Text::of(if ours { tuned.by } else { b"" }),
                Text::EMPTY,
            ),
            _ => (Text::of(name), Text::of(b"Connecting"), Text::EMPTY),
        };
        let playing = self.m.live().or(Some(super::Playing {
            n: super::RADIO_SONG,
            held: s.held,
            secs: 0,
            part: 1000,
            ms: 0,
            meters: [0; 8],
        }));
        // (the sleeve held is this station's only once it was tuned here)
        // (R1051: a song's own cover, found by its title, is this song's
        // wherever the station was tuned)
        self.m.sleeve_off = between(self.m)
            || !self.m.song_art
                && (!ours
                    || self.m.song.n != Some(super::RADIO_SONG)
                    || !self.m.hub_song.is_empty());
        self.m.on_station = true;
        self.deck(f, cx, top, playing, Some(song));
        (self.m.sleeve_off, self.m.on_station) = (false, false);
    }

    /// Music's Now page while a station plays: the station on the deck,
    /// the saved stations under it.
    #[optimize(size)]
    pub fn station_deck(&mut self, f: &mut Frame, cx: &Ctx, top: i32, s: super::Station) -> u16 {
        self.station_on_deck(f, cx, top, s);
        self.your_stations(f, cx, top, super::DECK + 2)
    }

    /// The saved stations under the deck: the next one, and how many.
    #[optimize(size)]
    #[inline(never)]
    fn your_stations(&mut self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        let g = Rect::new(MARGIN, y, WIDE, 24 + 44);
        self.s.panel(f, cx, g);
        crate::shared::text(
            f,
            top,
            g.x + 14,
            y + 18,
            cx.fonts.label,
            DIM,
            b"YOUR STATIONS",
        );
        let n = self.m.stations.iter().filter(|s| !s.is_empty()).count();
        let mut d = [0u8; 4];
        let mut b = [0u8; 16];
        let k = join(&mut b, &[num(n, &mut d), b" SAVED"]);
        if let Ok(ty) = u16::try_from(top + i32::from(y + 18)) {
            kit::right(f, g.right() - 14, ty, cx.fonts.label, DIM, &b[..k]);
        }
        let row = Rect::new(g.x, g.y + 24, g.w, 44);
        if n == 0 {
            crate::shared::text(
                f,
                top,
                row.x + 14,
                row.y + 28,
                cx.fonts.ui,
                DIM,
                b"Save a station to keep it here",
            );
            return g.bottom();
        }
        let next = self.saved_at(self.m.url.get()).map_or(0, |k| (k + 1) % n);
        let rec = self.m.stations[next];
        let st = Station::read(rec.get());
        let h = H::of(Target::Station(next as u8));
        self.s.spot_at(row, h);
        if let Some(s) = self.s.screen(row)
            && self.s.state(h) != KeyState::Rest
        {
            kit::row_key(f, cx, s, self.s.state(h));
        }
        self.tile(f, Rect::new(row.x + 10, row.y + 4, 36, 36), st.group());
        crate::shared::fitted(
            f,
            top,
            row.x + 56,
            row.y + 20,
            cx.fonts.ui,
            TEXT,
            st.name,
            row.w - 70,
        );
        crate::shared::fitted(
            f,
            top,
            row.x + 56,
            row.y + 38,
            cx.fonts.label,
            DIM,
            st.by,
            row.w - 70,
        );
        g.bottom()
    }

    /// The dial set to `band` at `at`, its first page asked for.
    #[optimize(size)]
    #[inline(never)]
    pub fn show_band(&mut self, band: Band, at: u32) {
        self.m.dial_none = false;
        self.m.tune.set(band, at);
        if let (Some(c), Some(l)) = (self.cloud.as_deref_mut(), band.list())
            && !(c.list == l && c.load == Load::Ready && c.jump.is_empty())
        {
            c.dial(l, at.saturating_sub(25), b"");
        }
    }

    /// Whether the dial holds any station.
    #[must_use]
    pub fn dial_holds(&self) -> bool {
        total(self.m, self.cloud.as_deref(), self.m.tune.band) > 0
    }

    /// The dial turned `by` stations (the D-pad, the pen); `true` if it
    /// moved.
    #[optimize(size)]
    #[inline(never)]
    pub fn tune_turn(&mut self, by: i32, ms: u32) -> bool {
        let n = total(self.m, self.cloud.as_deref(), self.m.tune.band);
        self.m.tune.turn(by, n, ms)
    }
}
