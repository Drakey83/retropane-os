//! Something of ours over a game's picture (the frame counter): pieces of
//! one sheet of texels, drawn by the chip at the end of the game's frame.
//!
//! Iterate: a counter usually draws into the finished picture, which here
//! would wait for the chip and for the copy to the glass. Ours is a few more
//! corners of the frame itself, and its texels go to the chip's memory once.

use rp_drv_mbx3d::factor;

use super::textures::Textures;
use super::words::{STRIP, tsp};
use super::{Chip, Gl, SCREEN};

/// The sheet's name among the textures: no game's.
pub(super) const OWN: u32 = u32::MAX;

/// The ways a game's picture may be held, each a quarter turn from the last:
/// where its right is on the upright screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Right {
    /// Held upright.
    #[default]
    Right,
    /// The screen's foot.
    Down,
    /// Upside down.
    Left,
    /// The screen's top.
    Up,
}

/// A piece: where its top left corner goes, its size, and where it is on the
/// sheet, in pixels of the picture as it is held.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    /// Where to.
    pub at: [i32; 2],
    /// Across and down.
    pub size: [i32; 2],
    /// Where from.
    pub from: [i32; 2],
}

impl Right {
    /// The way of a picture whose own right goes `x` across the screen and
    /// `y` down it.
    pub(super) const fn of(x: i64, y: i64) -> Self {
        match (x.abs() >= y.abs(), x >= 0, y >= 0) {
            (true, true, _) => Self::Right,
            (true, false, _) => Self::Left,
            (_, _, true) => Self::Down,
            _ => Self::Up,
        }
    }

    /// The picture's size as it is held.
    #[must_use]
    pub const fn size(self) -> [i32; 2] {
        match self {
            Self::Right | Self::Left => [SCREEN.0, SCREEN.1],
            _ => [SCREEN.1, SCREEN.0],
        }
    }

    /// Where a place of the held picture is on the screen.
    const fn on_screen(self, [x, y]: [i32; 2]) -> [i32; 2] {
        match self {
            Self::Right => [x, y],
            Self::Down => [SCREEN.0 - y, x],
            Self::Left => [SCREEN.0 - x, SCREEN.1 - y],
            Self::Up => [y, SCREEN.1 - x],
        }
    }
}

impl Gl {
    /// How the game's flat drawing last lay (its text and its counters).
    #[must_use]
    pub fn held(&self) -> Right {
        self.held.unwrap_or_default()
    }

    /// The same as the shell is told it (`PICTURE_HELD`): one that drew
    /// nothing flat is held as nearly every 3D game of the time was, its
    /// right at the glass's top.
    #[must_use]
    pub fn way(&self) -> u32 {
        self.held.unwrap_or(Right::Up) as u32 + 1
    }

    /// The sheet's texels, `size` a power of two each way, `0xAARRGGBB`
    /// each. False: no room.
    pub fn sheet(
        &mut self,
        size: (u32, u32),
        chip: &mut impl Chip,
        texel: &dyn Fn(u32, u32) -> u32,
    ) -> bool {
        self.textures.fill(OWN, size, chip, texel) && {
            let t = self.textures.named(OWN);
            (t.linear, t.repeat) = (false, [false; 2]);
            true
        }
    }

    /// `pieces` of the sheet over the frame being made, if there is one.
    pub fn over(&mut self, pieces: &[Piece]) {
        if self.frame.is_empty() {
            return;
        }
        let Some((w, h)) = self.textures.size(OWN) else {
            return;
        };
        self.textures.drawn_with(OWN);
        let t = self.textures.drawn(Some(OWN)).words(self.base);
        let mixed = Some((factor::SRC_ALPHA, factor::INV_SRC_ALPHA));
        // (over everything, and no depth of its own)
        self.say([tsp(false, false, mixed, (7, false)), 0xE000_0000], t, None);
        for p in pieces {
            self.frame.push(STRIP | 4);
            for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let of = |a: [i32; 2]| [a[0] + x * p.size[0], a[1] + y * p.size[1]];
                let [sx, sy] = self.held().on_screen(of(p.at));
                let [u, v] = of(p.from);
                self.frame.extend([
                    (sx << 16) as u32,
                    (sy << 16) as u32,
                    0,
                    1 << 16,
                    0xFFFF_FFFF,
                    (u as u32) << 16 >> w.trailing_zeros(),
                    (v as u32) << 16 >> h.trailing_zeros(),
                ]);
            }
        }
    }
}

impl Textures {
    /// The name after the last a game has.
    pub(super) fn after(&self) -> u32 {
        let last = self.names().rfind(|&n| n != OWN);
        last.map_or(1, |n| n.wrapping_add(1)).max(1)
    }
}
