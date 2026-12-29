//! The carousel's motion (docs/design/spb-pages.md SPB-3e, "Rule 0 for the
//! build"): one critically damped spring from wherever the ring is, at the
//! speed it has, to the card a flick lands on; the flick's speed by a
//! least-squares line over the pen's last 64 ms; which card is under the
//! stylus; how far the stylus moves for one card.
//!
//! iOS decays a flick exponentially, then snaps in a second motion;
//! Android flings a spline, then snaps. Both kink where the two meet, and
//! smootherstep starts at rest, so a snap after a flick stops dead first.
//! Here the flick's speed carries into the one spring: no kink. The spring
//! is in closed form, so a frame late or early lands on the same curve
//! (the emulator's hashes hold whatever the frame times).

use super::{Cam, PAGES, Places, dot, norm, sub};

/// `e^-y` for `y >= 0` (no `libm` in the image): `2^-(y log2 e)`, its
/// whole part an exponent, its fraction the series to degree 8 (within 1e-5 of the textbook).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn exp_neg(y: f32) -> f32 {
    if y <= 0.0 {
        return 1.0;
    }
    let t = y * core::f32::consts::LOG2_E;
    if t >= 126.0 {
        return 0.0;
    }
    let whole = t as i32;
    let f = (t - whole as f32) * core::f32::consts::LN_2;
    // e^-f, f in [0, ln 2): the series to f^8 (its tail under 1e-7).
    let mut s = 1.0;
    for k in (1..=8).rev() {
        s = 1.0 - f / k as f32 * s;
    }
    s * f32::from_bits(((127 - whole) as u32) << 23)
}

/// The spring's stiffness: 98% of the way in 250 ms from rest ((1 + wt)
/// e^-wt = 0.02 at wt = 5.83).
pub const OMEGA: f32 = 5.83 / 0.25;
/// How far ahead a flick is projected (seconds of its speed).
pub const PROJECT_S: f32 = 0.12;
/// At rest: within this of the target (pages)...
pub const REST: f32 = 1.0 / 64.0;
/// ...and slower than this (pages a second: under 1/120 of a card a
/// 60 Hz frame).
pub const REST_V: f32 = 0.5;

/// A critically damped spring along the ring, in pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Where the ring is.
    pub x: f32,
    /// Its speed, pages a second.
    pub v: f32,
    /// Where it is going.
    pub target: f32,
}

impl Spring {
    /// At rest at `x`.
    #[must_use]
    pub const fn at(x: f32) -> Self {
        Self {
            x,
            v: 0.0,
            target: x,
        }
    }

    /// `dt_ms` on: x(t) = target + (e0 + (v0 + w e0) t) e^-wt.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn step(&mut self, dt_ms: u32) {
        let t = dt_ms.min(1000) as f32 / 1000.0;
        let e0 = self.x - self.target;
        let b = self.v + OMEGA * e0;
        let k = exp_neg(OMEGA * t);
        self.x = self.target + (e0 + b * t) * k;
        self.v = (b - OMEGA * (e0 + b * t)) * k;
        if self.resting() {
            (self.x, self.v) = (self.target, 0.0);
        }
    }

    /// Settled.
    #[must_use]
    pub fn resting(&self) -> bool {
        (self.x - self.target).abs() < REST && self.v.abs() < REST_V
    }
}

/// Where a flick from `x` at `v` pages a second lands: the nearest card to
/// its projection.
#[must_use]
pub fn land(x: f32, v: f32) -> f32 {
    round(x + v * PROJECT_S)
}

/// Nearest whole number (half away from zero).
#[must_use]
pub fn round(x: f32) -> f32 {
    if x < 0.0 {
        -((-x + 0.5) as i32 as f32)
    } else {
        (x + 0.5) as i32 as f32
    }
}

/// The card in front at `spin`: 0..= 7.
#[must_use]
pub fn front(spin: f32) -> usize {
    (round(spin) as i32).rem_euclid(PAGES as i32) as usize
}

/// The pen's recent positions, for a flick's speed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flick {
    t: [u32; 8],
    x: [f32; 8],
    n: usize,
    at: usize,
}

/// The window the speed is fitted over.
pub const FLICK_MS: u32 = 64;

impl Flick {
    /// Forgets every sample.
    pub fn clear(&mut self) {
        self.n = 0;
    }

    /// The pen at `x` at `t_ms`.
    pub fn add(&mut self, t_ms: u32, x: f32) {
        self.t[self.at] = t_ms;
        self.x[self.at] = x;
        self.at = (self.at + 1) % self.t.len();
        self.n = (self.n + 1).min(self.t.len());
    }

    /// The speed in units a second at `now_ms`: the slope of the
    /// least-squares line through the samples of the last [`FLICK_MS`]
    /// (0 with fewer than two, or a pen held still past the window). With
    /// one moment alone in the window (a slow frame, or no move reported
    /// between), the slope from the sample before it.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn speed(&self, now_ms: u32) -> f32 {
        let (mut n, mut st, mut sx, mut stt, mut stx) = (0.0f32, 0.0, 0.0, 0.0, 0.0);
        for k in 0..self.n {
            let i = (self.at + self.t.len() - 1 - k) % self.t.len();
            let age = now_ms.wrapping_sub(self.t[i]);
            if age > FLICK_MS {
                break;
            }
            let t = -(age as f32) / 1000.0;
            n += 1.0;
            st += t;
            sx += self.x[i];
            stt += t * t;
            stx += t * self.x[i];
        }
        let d = n * stt - st * st;
        if n < 1.0 {
            return 0.0;
        }
        if n < 2.0 || d.abs() < 1e-9 {
            let of = |k: usize| (self.at + self.t.len() - 1 - k) % self.t.len();
            let last = of(0);
            let before = (1..self.n).map(of).find(|&i| self.t[i] != self.t[last]);
            return before.map_or(0.0, |i| {
                let ms = self.t[last].wrapping_sub(self.t[i]);
                (self.x[last] - self.x[i]) * 1000.0 / ms as f32
            });
        }
        (n * stx - st * sx) / d
    }
}

/// A card on the screen: its corners (top left, top right, bottom right,
/// bottom left), its depth, whether it faces the camera.
pub type Card = ([(f32, f32); 4], f32, bool);

/// Card `i`'s corners on the screen (top left, top right, bottom right,
/// bottom left), its depth and whether it faces the camera, with the ring
/// turned `spin` (as [`super::scene`] places it); `None` behind the camera.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn card(cam: &Cam, spin: f32, places: &Places, i: usize) -> Option<Card> {
    let (mid, _, n) = places.frame(spin, i);
    let p = places.corners(spin, i, 1.0).map(|q| cam.project(q));
    if p.iter().any(|q| q.2 <= 0.05) {
        return None;
    }
    let facing = dot(n, norm(sub(cam.eye, mid))) > 0.05;
    Some((p.map(|q| (q.0, q.1)), dot(sub(mid, cam.eye), cam.f), facing))
}

/// The nearest card facing the camera under `(x, y)`, if any.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn card_at(cam: &Cam, spin: f32, places: &Places, x: f32, y: f32) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for i in 0..PAGES {
        let Some((q, z, true)) = card(cam, spin, places, i) else {
            continue;
        };
        let side = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
        let s = [
            side(q[0], q[1]),
            side(q[1], q[2]),
            side(q[2], q[3]),
            side(q[3], q[0]),
        ];
        let inside = s.iter().all(|&v| v >= 0.0) || s.iter().all(|&v| v <= 0.0);
        if inside && best.is_none_or(|(bz, _)| z < bz) {
            best = Some((z, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Pixels the front card's middle moves across the screen for one card's
/// turn of the ring near rest: a drag of this many pixels turns it a card,
/// so the card under the stylus follows it.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn px_per_page(cam: &Cam) -> f32 {
    let mid = |spin: f32| {
        card(cam, spin, &Places::REST, 0)
            .map_or(0.0, |(q, _, _)| (q[0].0 + q[1].0 + q[2].0 + q[3].0) / 4.0)
    };
    let d = (mid(0.05) - mid(-0.05)).abs() * 10.0;
    if d < 1.0 { 1.0 } else { d }
}

/// The camera `pull` of the way from the level view (0) to the overview
/// (1), clamped (the carousel's one camera path).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn lifted(pull: f32) -> Cam {
    super::between(&super::level(0.0), &super::overview(), pull.clamp(0.0, 1.0))
}

/// The front card's height on the screen at `pull` (pixels): 564 at the
/// level view to 160 at the overview, falling the whole way. The up-and-down
/// drag (R577) holds it to the stylus: every pixel down takes a pixel off
/// it. A point on the card can't be held instead: its height on the screen
/// rises and then falls again between the two views (the card's top edge
/// 36, 332, 317 at pulls 0, 0.7, 1), so no pull answers some strokes and
/// a point below the middle would move against the stylus.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn tall(pull: f32) -> f32 {
    card(&lifted(pull), 0.0, &Places::REST, 0)
        .map_or(0.0, |(q, _, _)| (q[2].1 + q[3].1 - q[0].1 - q[1].1) / 2.0)
}

/// Pixels of [`tall`] per whole pull at `pull` (positive: the slope's
/// size, at least 1), measured across 0.02 of pull.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn tall_per_pull(pull: f32) -> f32 {
    let (a, b) = ((pull - 0.01).max(0.0), (pull + 0.01).min(1.0));
    let d = (tall(a) - tall(b)) / (b - a);
    if d < 1.0 { 1.0 } else { d }
}

/// The pull at which the front card is `h` pixels tall, clamped to the two
/// views: Newton's method from `guess` (the last frame's pull, so one or
/// two steps a stylus sample; [`tall`] is smooth and falls the whole way).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn pull_for(h: f32, guess: f32) -> f32 {
    let mut p = guess.clamp(0.0, 1.0);
    for _ in 0..4 {
        let next = (p + (tall(p) - h) / tall_per_pull(p)).clamp(0.0, 1.0);
        let done = (next - p).abs() < 1e-4;
        p = next;
        if done {
            break;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{level, overview};

    #[test]
    fn the_front_card_s_height_falls_the_whole_way_and_pull_for_inverts_it() {
        let mut last = f32::MAX;
        for k in 0..=50 {
            let h = tall(k as f32 / 50.0);
            assert!(h < last, "pull {}: {h} not below {last}", k as f32 / 50.0);
            last = h;
        }
        assert!(tall(0.0) > 500.0 && tall(1.0) < 200.0);
        // From any guess, within a hundredth of a pixel's worth.
        for k in 0..=20 {
            let want = k as f32 / 20.0;
            for g in [0.0, 0.5, 1.0] {
                let p = pull_for(tall(want), g);
                assert!(
                    (tall(p) - tall(want)).abs() < 0.5,
                    "want {want} from {g}: {p}"
                );
            }
        }
        // Past either end: the clamp.
        assert_eq!(pull_for(tall(0.0) + 50.0, 0.5), 0.0);
        assert_eq!(pull_for(tall(1.0) - 50.0, 0.5), 1.0);
    }

    #[test]
    fn exp_neg_matches_the_textbook_across_its_range() {
        for k in 0..400 {
            let y = k as f32 * 0.05;
            let want = (-f64::from(y)).exp() as f32;
            let got = exp_neg(y);
            assert!(
                (got - want).abs() <= want * 1e-5 + 1e-12,
                "e^-{y}: {got} want {want}"
            );
        }
        assert_eq!(exp_neg(0.0), 1.0);
        assert_eq!(exp_neg(200.0), 0.0);
    }

    #[test]
    fn the_spring_settles_within_300_ms_without_overshoot_at_any_frame_rate() {
        for &dt in &[8u32, 16, 17, 33, 50] {
            let mut s = Spring {
                x: 0.0,
                v: 0.0,
                target: 1.0,
            };
            let mut t = 0;
            while !s.resting() {
                s.step(dt);
                t += dt;
                assert!(s.x <= 1.0 + 1e-6, "overshoot at {dt} ms frames: {}", s.x);
                assert!(t < 1000, "never settled at {dt} ms frames");
            }
            assert!(t <= 300, "{dt} ms frames: settled at {t} ms");
        }
    }

    #[test]
    fn the_spring_is_the_same_curve_whatever_the_frame_times() {
        let mut a = Spring {
            x: 0.3,
            v: 4.0,
            target: 2.0,
        };
        let mut b = a;
        for _ in 0..6 {
            a.step(16);
        }
        b.step(48);
        b.step(48);
        assert!(
            (a.x - b.x).abs() < 1e-4 && (a.v - b.v).abs() < 1e-3,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn a_flick_carries_its_speed_into_the_snap() {
        // Moving at 6 cards a second toward 2: the first frame keeps going
        // the same way at nearly the same speed (no stop, no kink).
        let mut s = Spring {
            x: 1.4,
            v: 6.0,
            target: land(1.4, 6.0),
        };
        assert_eq!(s.target, 2.0);
        s.step(16);
        assert!(s.v > 4.0, "the speed fell to {}", s.v);
        assert!(s.x > 1.4);
    }

    #[test]
    fn a_flick_lands_on_the_card_its_speed_reaches() {
        assert_eq!(land(0.0, 0.0), 0.0);
        assert_eq!(land(0.3, 0.0), 0.0);
        assert_eq!(land(0.3, 3.0), 1.0);
        assert_eq!(land(0.0, -20.0), -2.0);
        assert_eq!(front(-1.0), 7);
        assert_eq!(front(9.2), 1);
    }

    #[test]
    fn the_flick_speed_is_the_least_squares_slope_and_ignores_old_samples() {
        let mut f = Flick::default();
        // 300 units a second, sampled every 10 ms, with the panel's jitter.
        for k in 0..8u32 {
            let jitter = if k % 2 == 0 { 1.5 } else { -1.5 };
            f.add(1000 + k * 10, k as f32 * 3.0 + jitter);
        }
        let v = f.speed(1070);
        assert!((v - 300.0).abs() < 40.0, "{v}");
        // Held still past the window: no flick.
        assert_eq!(f.speed(1070 + FLICK_MS + 11), 0.0);
        f.clear();
        f.add(5, 1.0);
        assert_eq!(f.speed(5), 0.0);
    }

    #[test]
    fn the_front_card_is_under_the_middle_and_follows_the_drag() {
        let cam = overview();
        for spin in 0..PAGES {
            let at = card_at(
                &cam,
                spin as f32,
                &Places::REST,
                crate::W as f32 / 2.0,
                400.0,
            );
            assert_eq!(at, Some(spin), "spin {spin}");
        }
        let px = px_per_page(&cam);
        assert!(px > 50.0 && px < 480.0, "{px}");
        // Level: the front card fills the window, a card's turn moves it
        // about a page across.
        let lv = px_per_page(&level(0.0));
        assert!(lv > 300.0, "{lv}");
        assert_eq!(
            card_at(&level(0.0), 0.0, &Places::REST, 10.0, 50.0),
            Some(0)
        );
    }

    #[test]
    fn the_focus_glow_frames_its_card_and_is_clear_over_it() {
        let cam = overview();
        let h = crate::halo(&cam, 0.0, &Places::REST, 0, crate::tests_tex())
            .expect("the front card's glow");
        let (q, _, _) = card(&cam, 0.0, &Places::REST, 0).unwrap();
        // Wider than the card on both sides.
        let x = |p: rp_mbx3d_render::Point| p.x as f32 / rp_mbx3d_render::SUB as f32;
        assert!(x(h.corners[0]) < q[0].0 && x(h.corners[1]) > q[1].0);
        // Clear in the middle, blue and opaque-ish at the card's edge,
        // nothing at the quad's rim.
        assert_eq!(crate::halo_texel(32, 32) >> 12, 0);
        assert!(crate::halo_texel(0, 32) >> 12 <= 2);
        assert!(
            crate::halo_texel(4, 32) >> 12 >= 8,
            "{:x}",
            crate::halo_texel(4, 32)
        );
        // A card facing away has none.
        assert!(crate::halo(&cam, 0.0, &Places::REST, 4, crate::tests_tex()).is_none());
    }
}
