//! Small counts of how long something took, for motion that is judged by
//! its evenness and not by its frames a second (R1064: a slow roll of a
//! pixel at a time draws 10 to 20 frames a second and no more are wanted).
//!
//! Iterate (rule 0): the textbook keeps every sample and sorts them for a
//! median, 4 bytes each for as long as a song; here sixteen counts hold a
//! whole evening, the worst kept exactly and the median to one count's
//! width, never flattering (its upper edge is given).

/// Samples counted in sixteen widths of `W` each, the last open-ended.
#[derive(Clone, Copy, Debug)]
pub struct Steady<const W: u32> {
    /// How many were counted.
    pub n: u32,
    /// The longest.
    pub worst: u32,
    tally: [u16; 16],
}

impl<const W: u32> Steady<W> {
    /// None counted.
    pub const EMPTY: Self = Self {
        n: 0,
        worst: 0,
        tally: [0; 16],
    };

    /// One more.
    pub fn add(&mut self, v: u32) {
        self.n = self.n.saturating_add(1);
        self.worst = self.worst.max(v);
        let k = (v / W).min(15) as usize;
        if self.tally[k] == u16::MAX {
            // (halved alike: the median stays)
            self.tally = self.tally.map(|t| t / 2);
        }
        self.tally[k] += 1;
    }

    /// The median, to the upper edge of its width (0: none counted).
    #[must_use]
    pub fn median(&self) -> u32 {
        let all: u32 = self.tally.iter().map(|&t| u32::from(t)).sum();
        let mut seen = 0;
        for (k, &t) in self.tally.iter().enumerate() {
            seen += u32::from(t);
            if t > 0 && seen * 2 >= all {
                return ((k as u32 + 1) * W).min(self.worst);
            }
        }
        0
    }
}

#[cfg(test)]
#[test]
fn the_median_is_never_flattered_and_the_worst_is_exact() {
    let mut s = Steady::<4>::EMPTY;
    assert_eq!((s.n, s.median(), s.worst), (0, 0, 0));
    for v in [3, 9, 9, 10, 70] {
        s.add(v);
    }
    assert_eq!((s.n, s.median(), s.worst), (5, 12, 70));
    // a long evening: no count runs over, the median stays
    for _ in 0..200_000 {
        s.add(9);
    }
    assert_eq!((s.median(), s.worst), (12, 70));
}
