//! The map page's streets (R477, the pick B): the street tiles over a view
//! drawn into the map's own layers, names and all, in the shell's letters.
//! The layers then go the way the dock's map does: colored in the look
//! shown, kept, packed, played back.

use rp_draw::Font;
use rp_weather::maplayers::{H, LAYERS, W};
use rp_weather::streetmap::{self, At, Place};
use rp_weather::streetnames::{self, Letter, Letters, Names, TURNS};
use rp_weather::streets::Work;

/// The strip [`draw`] works in, words.
pub const STRIP: usize = 32 * (W + 2);
/// The points a step looks at before it leaves the rest to the next.
pub const SHARE: u32 = 16_384;
/// The rows of the whole view a step passes over (the shore, the names'
/// edges).
const ROWS: usize = 48;

/// A view of the streets: its zoom and its corner in the world's pixels at
/// that zoom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    /// 11 to [`streetmap::CLOSEST`].
    pub zoom: u8,
    /// The view's left.
    pub left: i32,
    /// The view's top.
    pub top: i32,
}

impl View {
    /// The view with a place (millionths of a degree) at its middle.
    #[must_use]
    pub fn of(ask: rp_app::MapAsk) -> Self {
        let zoom = ask.zoom.min(streetmap::CLOSEST);
        let (x, y) = streetmap::world(ask.lat, ask.lon, zoom);
        Self {
            zoom,
            left: x - W as i32 / 2,
            top: y - H as i32 / 2,
        }
    }

    /// The tiles over the view, each (its column, its row, its place): at
    /// most six from zoom 14 in, three by three farther out.
    pub fn tiles(self) -> impl Iterator<Item = (i32, i32, At)> + Clone {
        let side = At {
            zoom: self.zoom,
            x: 0,
            y: 0,
        }
        .side();
        let over = move |from: i32, len: usize| {
            from.div_euclid(side)..=(from + len as i32 - 1).div_euclid(side)
        };
        over(self.top, H).flat_map(move |ty| {
            over(self.left, W).map(move |tx| {
                let at = At {
                    zoom: self.zoom,
                    x: tx * side - self.left,
                    y: ty * side - self.top,
                };
                (tx, ty, at)
            })
        })
    }
}

/// The shell's letters for the names.
struct Shown(&'static Font);

impl Letters for Shown {
    fn letter(&self, c: u8) -> Option<Letter<'_>> {
        let g = self.0.glyph(c)?;
        Some(Letter {
            cover: g.cover,
            w: g.w.into(),
            h: g.h.into(),
            left: g.left.into(),
            top: g.top.into(),
            advance: g.advance.into(),
        })
    }

    fn capital(&self) -> i32 {
        self.0.glyph(b'H').map_or(10, |g| g.h.into())
    }
}

/// What the map page lays over the picture, in the view's pixels: its zoom
/// keys, its "Keep this area" key, its credit and the pin.
const OVER: [(i32, i32, i32, i32); 4] = {
    let (w, h) = (rp_app::kit::MAP_PIC.0 as i32, rp_app::kit::MAP_PIC.1 as i32);
    let (x, y) = ((W as i32 - w) / 2, (H as i32 - h) / 2);
    [
        (x + w - 56, y + 12, 44, 94),
        (x + 12, y + h - 50, 164, 40),
        (x + w - 116, y + h - 22, 110, 18),
        (x + w / 2 - 14, y + h / 2 - 36, 28, 40),
    ]
};

/// Where a drawing is.
#[derive(Clone, Copy)]
enum Part {
    /// This layer emptied.
    Empty(usize),
    /// This tile's water and streets.
    Tile(usize, Place),
    /// The shore from this row.
    Shore(usize),
    /// The names of this turn of this tile, from this feature.
    Names(usize, usize, u32),
    /// The names' edges from this row.
    Edges(usize),
}

/// A view being drawn, about [`SHARE`] points a step (the X51v's loop draws
/// a step a pass, so nothing on the screen waits for a whole map, whatever
/// its tiles hold).
pub struct Drawing {
    view: View,
    part: Part,
    names: Names,
    /// The points the last step looked at.
    pub looked_at: u32,
}

impl Drawing {
    /// No view: [`Self::start`] gives it one.
    pub const IDLE: Self = Self {
        view: View {
            zoom: 0,
            left: 0,
            top: 0,
        },
        part: Part::Empty(0),
        names: Names::EMPTY,
        looked_at: 0,
    };

    /// `view` before its first step, where this lies (2.4 KB, so never
    /// made on the stack and moved).
    pub fn start(&mut self, view: View) {
        let (w, h) = (
            i32::from(rp_app::kit::MAP_PIC.0),
            i32::from(rp_app::kit::MAP_PIC.1),
        );
        let (x, y) = ((W as i32 - w) / 2, (H as i32 - h) / 2);
        (self.view, self.part, self.looked_at) = (view, Part::Empty(0), 0);
        let names = &mut self.names;
        names.start((x + 4, y + 4, x + w - 4, y + h - 4));
        for (x, y, w, h) in OVER {
            let step = 12;
            for j in 0..=h / step {
                for i in 0..=w / step {
                    names.keep_clear(x + i * w / (w / step), y + j * h / (h / step));
                }
            }
        }
    }

    /// The next step into `layers` ([`rp_weather::maplayers::BYTES`]) from
    /// the tiles `tile` has (one it hasn't stays land): the names on the
    /// map once it is whole. A tile that can't be read is drawn as far as
    /// it goes. `strip`: [`STRIP`] words to work in.
    pub fn step<'t>(
        &mut self,
        tile: impl Fn(i32, i32) -> Option<&'t [u8]>,
        font: &'static Font,
        layers: &mut [u8],
        strip: &mut [i32],
    ) -> Option<usize> {
        let mut work = Work::new(SHARE);
        let mut all = self.view.tiles();
        self.part = match self.part {
            Part::Empty(k) => {
                streetmap::clear(layers, k);
                work.add((W * H / 4) as u32);
                if k + 1 < LAYERS {
                    Part::Empty(k + 1)
                } else {
                    Part::Tile(0, Place::default())
                }
            }
            Part::Tile(k, mut place) => match all.nth(k) {
                None => Part::Shore(0),
                Some((x, y, at)) => {
                    let done = tile(x, y).is_none_or(|t| {
                        // (damaged, or more than a map has: as far as it goes)
                        streetmap::draw(t, at, &mut place, &mut work, layers, strip) != Ok(false)
                    });
                    if done {
                        Part::Tile(k + 1, Place::default())
                    } else {
                        Part::Tile(k, place)
                    }
                }
            },
            Part::Shore(row) => {
                streetmap::shore(layers, row..row + ROWS);
                work.add((ROWS * W) as u32);
                if row + ROWS < H {
                    Part::Shore(row + ROWS)
                } else {
                    Part::Names(0, 0, 0)
                }
            }
            Part::Names(TURNS, ..) => Part::Edges(0),
            Part::Names(turn, k, mut from) => match all.nth(k) {
                None => Part::Names(turn + 1, 0, 0),
                Some((x, y, at)) => {
                    let names = &mut self.names;
                    let font = &Shown(font);
                    let done = tile(x, y).is_none_or(|t| {
                        names.draw(t, at, turn, &mut from, &mut work, font, layers) != Ok(false)
                    });
                    if done {
                        Part::Names(turn, k + 1, 0)
                    } else {
                        Part::Names(turn, k, from)
                    }
                }
            },
            Part::Edges(row) => {
                streetnames::halo(layers, row..row + ROWS);
                work.add((ROWS * W) as u32);
                if row + ROWS >= H {
                    self.looked_at = work.done();
                    return Some(self.names.len());
                }
                Part::Edges(row + ROWS)
            }
        };
        self.looked_at = work.done();
        None
    }
}

/// Draws the whole view at once: how many names are on it.
pub fn draw<'t>(
    view: View,
    tile: impl Fn(i32, i32) -> Option<&'t [u8]>,
    font: &'static Font,
    layers: &mut [u8],
    strip: &mut [i32],
) -> usize {
    let mut d = Drawing::IDLE;
    d.start(view);
    loop {
        if let Some(n) = d.step(&tile, font, layers, strip) {
            return n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiles_cover_the_view() {
        for (zoom, left, top) in [
            (14, 671_639, 1_464_600),
            (16, 2_687_278, 5_859_094),
            (12, 5, 5),
        ] {
            let v = View { zoom, left, top };
            let mut covered = 0;
            for (_, _, at) in v.tiles() {
                let cut = |a: i32, len: usize| ((a + at.side()).min(len as i32) - a.max(0)).max(0);
                let part = cut(at.x, W) * cut(at.y, H);
                assert!(part > 0, "a tile off the view");
                covered += part;
            }
            assert_eq!(covered, (W * H) as i32);
            assert!(v.tiles().count() <= 9);
        }
    }
}
