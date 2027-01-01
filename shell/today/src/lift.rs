//! The light follows the picture on a page left alone (R1489): how far the
//! backlight may go down, and the gamma table that lifts the picture by as
//! much, so only a page's brightest dots change.
//!
//! Rule 0. Windows Mobile's light stands where it was set, whatever is on the
//! screen. A phone's content dimming (the textbook) counts every frame and
//! bends the picture in a chip made for it. Ours counts a page once, when it
//! has come to rest, and the 2700G's own table does the rest: nothing a frame.
//! The curve is this panel's as measured on the X51v (1.5, where the textbook
//! says 2.2; docs/design/display-calibration.md, run 5).

use rp_drv_mbx_display::scanout::GAMMA_ENTRIES;

/// The whole light, and the whole picture.
pub const FULL: u32 = 256;
/// The least light a page is given, of [`FULL`]: 80% (picked 2026-12-30 from a
/// picture of 100, 80 and 61%: white stays white, a little softer).
pub const LEAST: u32 = 205;
/// Of a page's dots, how many in a thousand may lie past what the table can
/// make up.
pub const PAST: u32 = 40;
/// Where this panel's white begins: its levels from here up look alike
/// (run 2, by eye). Lifting a dot past it would lose it in the white.
pub const WHITE: u32 = 220;

/// A page's dots by their brightest color, in 32 steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    steps: [u32; 32],
    dots: u32,
}

impl Default for Count {
    fn default() -> Self {
        Self::new()
    }
}

impl Count {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            steps: [0; 32],
            dots: 0,
        }
    }

    /// One dot more, as the screen holds it (5, 6 and 5 bits).
    pub fn add(&mut self, dot: u16) {
        let (r, g, b) = (dot >> 11, dot >> 6 & 31, dot & 31);
        self.steps[usize::from(r.max(g).max(b))] += 1;
        self.dots += 1;
    }

    /// The light this page needs, of [`FULL`]: all of it for a page with none
    /// counted, or too much white.
    #[must_use]
    pub fn light(&self) -> u32 {
        let may = u64::from(self.dots) * u64::from(PAST) / 1000;
        let mut past = 0u64;
        // the brightest step that has to stay as it is
        let mut top = 31;
        while top > 0 {
            past += u64::from(self.steps[top]);
            if past > may {
                break;
            }
            top -= 1;
        }
        // (a step's own brightest dot)
        let level = top as u32 * 8 + 7;
        if self.dots == 0 || level >= WHITE {
            return FULL;
        }
        (LEAST..FULL)
            .find(|&l| level * lift(l) <= WHITE * FULL)
            .unwrap_or(FULL)
    }
}

/// How much the picture's levels go up, of [`FULL`], for `light` of it:
/// `(FULL / light)` to the power 1 / 1.5.
#[must_use]
pub fn lift(light: u32) -> u32 {
    let light = u64::from(light.clamp(1, FULL));
    // x = 256 * (256 / l)^(2/3), so x^3 = 256^5 / l^2
    let cube = (1u64 << 40) / (light * light);
    let (mut lo, mut hi) = (u64::from(FULL), 1 << 14);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if mid * mid * mid <= cube {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo as u32
}

/// `full` lifted for `light`: each color of each point, no higher than the
/// table's own last one.
#[must_use]
pub fn table(full: &[u32; GAMMA_ENTRIES], light: u32) -> [u32; GAMMA_ENTRIES] {
    let up = lift(light);
    let last = full[GAMMA_ENTRIES - 1];
    core::array::from_fn(|i| {
        let lane =
            |s: u32| (((full[i] >> s & 0xFF) * up + FULL / 2) / FULL).min(last >> s & 0xFF) << s;
        lane(16) | lane(8) | lane(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_drv_mbx_display::scanout::{WM_GAMMA, gamma};

    fn page(of: &[(u16, u32)]) -> Count {
        let mut c = Count::new();
        for &(dot, n) in of {
            for _ in 0..n {
                c.add(dot);
            }
        }
        c
    }
    const fn grey(v: u16) -> u16 {
        (v >> 3) << 11 | (v >> 2) << 5 | v >> 3
    }

    #[test]
    fn a_white_page_and_none_at_all_keep_the_whole_light() {
        assert_eq!(Count::new().light(), FULL);
        assert_eq!(page(&[(0xFFFF, 1000)]).light(), FULL);
        // a twentieth white is past the fortieth of a thousand allowed
        assert_eq!(page(&[(0xFFFF, 50), (0, 950)]).light(), FULL);
    }

    #[test]
    fn a_dark_page_with_white_letters_gives_light_up_to_the_least() {
        assert_eq!(page(&[(0xFFFF, 30), (grey(40), 970)]).light(), LEAST);
        // one color alone counts as its own level
        assert_eq!(page(&[(0xF800, 50), (0, 950)]).light(), FULL);
        let mid = page(&[(0xFFFF, 30), (grey(192), 970)]).light();
        assert!((LEAST + 1..FULL).contains(&mid), "{mid}");
    }

    /// The light down and the picture up leave every dot the page kept as
    /// bright as it was, by the panel's curve, to within two of its 8-bit
    /// levels; none comes out darker than its share of the light.
    #[test]
    fn what_is_kept_looks_as_before() {
        for level in [16u16, 40, 80, 120, 160, 176] {
            let light = page(&[(0xFFFF, 30), (grey(level), 970)]).light();
            let t = table(&WM_GAMMA, light);
            let was = f64::from(gamma(&WM_GAMMA, level as u8, 0));
            let now = f64::from(gamma(&t, level as u8, 0));
            // the level that is as bright in the whole light
            let seen = now * (f64::from(light) / 256.0).powf(1.0 / 1.5);
            assert!(
                (seen - was).abs() <= 2.0,
                "{level} at {light}: {was} seen as {seen}"
            );
        }
    }

    #[test]
    fn the_whole_light_changes_nothing_and_no_table_falls_or_passes_its_end() {
        assert_eq!(table(&WM_GAMMA, FULL), WM_GAMMA);
        for light in LEAST..=FULL {
            let t = table(&WM_GAMMA, light);
            assert!(t.windows(2).all(|w| w[0] <= w[1]), "{light}");
            assert_eq!(t[GAMMA_ENTRIES - 1], WM_GAMMA[GAMMA_ENTRIES - 1]);
        }
        assert!((LEAST..FULL).all(|l| lift(l) >= lift(l + 1)));
        assert_eq!((lift(256), lift(128)), (256, 406));
    }
}
