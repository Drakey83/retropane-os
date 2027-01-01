//! Pictures the CPU makes itself, in cached memory, and hands on in finished
//! rows: for the formats whose pixels the 2700G can't make (ADR-0042
//! amendments B6, B7).

/// The rows couldn't be taken: who takes them knows why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

/// Who takes the finished rows.
pub trait Out {
    /// Rows of `plane` (0 luma, then the two of color) from `y` on, each
    /// `wide` pixels. In order, every row once.
    ///
    /// # Errors
    /// They couldn't be taken.
    fn rows(&mut self, plane: usize, y: usize, wide: usize, pixels: &[u8]) -> Result<(), Stopped>;
}

/// Bytes of a band, for each macroblock across: 24 lines of luma and 16 of
/// both colors.
pub const BAND: usize = 24 * 16 + 2 * 16 * 8;

/// The picture's planes being drawn: whole, or the lines from `top` on.
pub struct Now<'a> {
    /// All three.
    pub pixels: &'a mut [u8],
    /// Macroblocks across.
    pub cols: usize,
    at: [usize; 3],
    top: [usize; 3],
    band: bool,
}

impl<'a> Now<'a> {
    /// A whole picture of `cols` x `rows` macroblocks, 384 bytes each.
    #[must_use]
    pub const fn whole(pixels: &'a mut [u8], cols: usize, rows: usize) -> Self {
        Self {
            pixels,
            cols,
            at: [0, 256 * cols * rows, 320 * cols * rows],
            top: [0; 3],
            band: false,
        }
    }

    /// The band row `row` of macroblocks is drawn in ([`BAND`]).
    #[must_use]
    pub const fn band(pixels: &'a mut [u8], cols: usize, row: usize) -> Self {
        let color = row.saturating_sub(1) * 8;
        Self {
            pixels,
            cols,
            at: [0, 384 * cols, 512 * cols],
            top: [(row * 16).saturating_sub(8), color, color],
            band: true,
        }
    }

    /// Pixels to a line of `plane`.
    #[must_use]
    #[inline]
    pub const fn wide(&self, plane: usize) -> usize {
        if plane == 0 {
            self.cols * 16
        } else {
            self.cols * 8
        }
    }

    /// The place of the pixel `x`, `y`.
    #[must_use]
    #[inline]
    pub const fn place(&self, plane: usize, x: usize, y: usize) -> usize {
        self.at[plane] + (y - self.top[plane]) * self.wide(plane) + x
    }

    /// Row `row` of macroblocks is drawn: the lines nothing changes any more
    /// (a smoothing reaches half a macroblock of luma back at most) go to
    /// `out`, and a band's others to its top.
    ///
    /// # Errors
    /// `out`'s.
    pub fn finished(&mut self, out: &mut dyn Out, row: usize, last: bool) -> Result<(), Stopped> {
        self.finished_kept(out, None, row, last)
    }

    /// [`Self::finished`], a band's lines put in `keep` too, the whole
    /// picture others are built on: drawn and smoothed in the cache, written
    /// to memory once, in order.
    ///
    /// # Errors
    /// `out`'s.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn finished_kept(
        &mut self,
        out: &mut dyn Out,
        mut keep: Option<&mut [u8]>,
        row: usize,
        last: bool,
    ) -> Result<(), Stopped> {
        for plane in 0..3 {
            let one = if plane == 0 { 16 } else { 8 };
            let from = (row * one).saturating_sub(8);
            let end = (row + 1) * one;
            let to = if last { end } else { end - 8 };
            let (a, b) = (self.place(plane, 0, from), self.place(plane, 0, to));
            if to > from {
                if let Some(keep) = &mut keep {
                    // (the planes one after another, as `whole` has them)
                    let start = keep.len() / 6 * [0, 4, 5][plane];
                    let at = start + from * self.wide(plane);
                    rp_hal_simd::lines::copy(&mut keep[at..], &self.pixels[a..b]);
                }
                out.rows(plane, from, self.wide(plane), &self.pixels[a..b])?;
            }
            if self.band && !last {
                let end = self.place(plane, 0, end);
                rp_hal_simd::lines::down(self.pixels, b, end, self.at[plane]);
            }
        }
        Ok(())
    }
}
