//! What the panel's 8-color mode saves (R136, ADR-0031): the order, the times
//! and the pages of a run on the battery.
//!
//! Rule 0: Dell's drivers never use the mode. The usual way to know what it
//! saves is a meter in the panel's supply, on an opened unit. Ours: the
//! battery's own meter over many short turns of the two, in an order that takes
//! slow changes out, each turn kept by itself so its spread shows what the
//! difference is worth.

/// The two words compared, by the X51v (2026-12-30): every color, and the
/// panel's 8 (bit 1 clear), both whole and the usual way round.
pub const WORDS: [(u8, u8); 2] = [(0, 0x0F), (0, 0x0D)];

/// The turns on one page; then the next page has as many.
pub const PAGE_TURNS: usize = 16;
/// How many turns: a black page as a clock's, then the bars.
pub const TURNS: usize = 2 * PAGE_TURNS;

/// Turn `k`'s word, by its place: all, 8, 8, all, and again. Whatever climbs or
/// falls slowly over the run weighs on both alike.
#[must_use]
pub const fn word(k: usize) -> usize {
    matches!(k % 4, 1 | 2) as usize
}

/// Turn `k`'s page: 0 the black one, 1 the bars.
#[must_use]
pub const fn number(k: usize) -> usize {
    k / PAGE_TURNS % 2
}

/// One turn.
pub const TURN_MS: u64 = 10_000;
/// The panel off at the end, and on again.
pub const OFF_MS: u64 = 2_000;
/// A turn's first readings don't count: the meter's mean still holds the one
/// before.
pub const SETTLE_MS: u64 = 4_000;

/// The meter over one word's turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mean {
    sum: u32,
    /// How many readings.
    pub n: u32,
}

impl Mean {
    /// None yet.
    pub const NONE: Self = Self { sum: 0, n: 0 };
    /// One reading.
    pub fn add(&mut self, ma: u32) {
        self.sum += ma;
        self.n += 1;
    }
    /// Their mean, 0 for none.
    #[must_use]
    pub fn ma(self) -> u32 {
        self.sum / self.n.max(1)
    }
}

/// What the run is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// A turn, its word sent as it begins.
    Turn(usize),
    /// The panel off.
    Off,
    /// Every word had its turns.
    Over,
}

/// Where the run is, `ms` from its start.
#[must_use]
pub fn at(ms: u64) -> Now {
    let k = (ms / TURN_MS) as usize;
    if k < TURNS {
        Now::Turn(k)
    } else if ms < TURNS as u64 * TURN_MS + OFF_MS {
        Now::Off
    } else {
        Now::Over
    }
}

/// The box: its two grays, just under and just over the middle one. In
/// 262,144 colors they look alike; with one bit a color left, black and white.
const BOX: (usize, usize) = (250, 430);
const UNDER: u16 = 15;
const OVER: u16 = 16;

/// Whether `(x, y)` is ink of `line`, the 5 by 7 font at `scale`, centered.
fn inked(line: &[u8], top: usize, scale: usize, x: usize, y: usize) -> bool {
    use rp_drv_mbx_display::font::glyph;
    let left = (480 - line.len() * 6 * scale) / 2;
    let (Some(x), Some(y)) = (x.checked_sub(left), y.checked_sub(top)) else {
        return false;
    };
    let (c, col, row) = (x / (6 * scale), x / scale % 6, y / scale);
    row < 7 && col < 5 && c < line.len() && glyph(line[c].into())[row] >> (4 - col) & 1 != 0
}

/// The page's dot (RGB565) at `x` of 480 and `y` of 640: 0, black with a
/// clock's white figures; 1, four ramps (red, green, blue, gray, 60 high) and
/// the box whose words are seen in 8 colors alone.
#[must_use]
pub fn dot(number: usize, x: usize, y: usize) -> u16 {
    if number == 0 {
        return if inked(b"12:45", 280, 12, x, y) {
            u16::MAX
        } else {
            0
        };
    }
    if (BOX.0..BOX.1).contains(&y) {
        let g = if inked(b"8 COLORS", 308, 9, x, y) {
            OVER
        } else {
            UNDER
        };
        return g << 11 | (g * 2) << 5 | g;
    }
    let v = (x * 64 / 480) as u16;
    match y / 60 {
        0 => (v >> 1) << 11,
        1 => v << 5,
        2 => v >> 1,
        3 => (v >> 1) << 11 | v << 5 | v >> 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_words_have_their_turns_and_every_color_is_last() {
        assert_eq!(at(0), Now::Turn(0));
        assert_eq!(at(TURN_MS), Now::Turn(1));
        let end = TURNS as u64 * TURN_MS;
        assert_eq!(at(end - 1), Now::Turn(TURNS - 1));
        assert_eq!(at(end), Now::Off);
        assert_eq!(at(end + OFF_MS), Now::Over);
        // register 0 alone, whole and the usual way round; every color last
        assert!(
            WORDS
                .iter()
                .all(|&(r, v)| r == 0 && v < 32 && v & 0xD == 0xD)
        );
        assert_eq!(word(TURNS - 1), 0);
        // on each page as many turns each, and the same mean place in time
        for page in 0..2 {
            let of = |w| (0..TURNS).filter(move |&k| number(k) == page && word(k) == w);
            assert_eq!((of(0).count(), of(1).count()), (8, 8));
            assert_eq!(of(0).sum::<usize>(), of(1).sum::<usize>());
        }
    }

    #[test]
    fn the_mean_is_of_what_was_read() {
        let mut m = Mean::default();
        assert_eq!(m.ma(), 0);
        for v in [200, 210, 220] {
            m.add(v);
        }
        assert_eq!((m.ma(), m.n), (210, 3));
    }

    #[test]
    fn eight_colors_would_be_seen() {
        for y in [0, 60, 120, 180] {
            let row = |x| dot(1, x, y + 30);
            assert_eq!(row(0), 0);
            assert!(
                (0..480)
                    .map(row)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    >= 32
            );
        }
        assert_eq!(dot(1, 479, 210), u16::MAX);
        // the box: with a color's top bit alone, its words black and white
        let bit = |v: u16| (v >> 15 & 1, v >> 10 & 1, v >> 4 & 1);
        let seen: std::collections::BTreeSet<_> = (0..480 * 180)
            .map(|i| bit(dot(1, i % 480, 250 + i / 480)))
            .collect();
        assert_eq!(seen, [(0, 0, 0), (1, 1, 1)].into());
        // the clock's page: white on black, the same in both, mostly black
        let lit = (0..640 * 480)
            .filter(|i| dot(0, i % 480, i / 480) != 0)
            .count();
        assert!(lit > 1_000 && lit < 640 * 480 / 10, "{lit}");
    }
}
