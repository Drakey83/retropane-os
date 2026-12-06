//! An app opening in depth: the numbers every part of it shares (the
//! owner's pick "4" of 2026-12-05, `docs/research/rule0-deep-dive-2026-12.md`
//! section A: one motion, the same from the Start menu, a button, an icon
//! or a card).
//!
//! **Rule 0.** Phones do this on a GPU compositor: both screens are
//! textures, scaled, dimmed and mixed again every frame (Android's
//! `activity_open_enter`, iOS's zoom). On the 2700G that is two
//! full-screen translucent layers a frame, past its frame time. Here the
//! display's own mixer does the fade and the dimming while it scans out
//! (two plane alphas, written in the blanking, at every refresh, for
//! nothing: the leaving screen on the video plane over black, the
//! arriving one on the graphics plane over it), and the 2D engine does
//! only the two small changes of size, each a scaled copy when its size
//! step changes ([`steps`]: three places a screen; `LayerOp::Depth`). The
//! first design had the video plane's scaler size the app; `docs/hw/2700g.md` (GC2CD, 2026-10-28) shows that scaler gets
//! RGB pictures wrong on the X51v, so it is not used.
//!
//! One place for the motion's numbers, so the shell's clock, the
//! renderer's sizes and the display's alphas cannot drift apart.

use crate::Rect;

/// The screen.
pub const SCREEN: Rect = Rect::new(0, 0, 480, 640);

/// The motion's length, ms (inside Windows' 167-333 ms band, half
/// Material's 500: section A's table).
pub const MS: u32 = 250;

/// A critically damped spring's place at sixteenths of [`MS`], of 255
/// (`1 - (1 + wt) e^-wt`, `w = 5.83 / 0.25 s`, the spring Apple recommends
/// for a tap: no overshoot; made offline and scaled to end on 255, so the
/// device does no exponent).
const SPRING: [u8; 17] = [
    0, 14, 43, 78, 111, 141, 167, 188, 205, 218, 229, 237, 243, 247, 251, 253, 255,
];

/// How far the motion is `us` microseconds after it began, 0 ..= 255.
#[must_use]
pub const fn progress(us: u32) -> u8 {
    let total = MS * 1000;
    if us >= total {
        return 255;
    }
    // In 1/4096ths of a step.
    let at = us as u64 * 16 * 4096 / total as u64;
    let (k, f) = ((at >> 12) as usize, (at & 4095) as u32);
    let (a, b) = (SPRING[k] as u32, SPRING[k + 1] as u32);
    (a + ((b - a) * f + 2048) / 4096) as u8
}

/// The arriving screen's opacity at `p` (the graphics plane's alpha).
#[must_use]
pub const fn alpha(p: u8) -> u8 {
    p
}

/// The leaving screen's brightness at `p` (the video plane's alpha over
/// black): whole down to half.
#[must_use]
pub const fn dim(p: u8) -> u8 {
    255 - p / 2
}

/// The size steps at `p`, 0, 1 or 2 each: how far the leaving screen has
/// sunk, and how far the arriving one still has to come. The 2D engine's
/// scale word has five fraction bits (`rp-mbx-blend` B9: source
/// `(i * s) >> 5`), so near full size it makes only 32/33 and 32/34
/// smaller (97.0%, 94.1%) and 32/31 and 32/30 larger (103.2%, 106.7%):
/// the motion in size is these three places a screen; the fade and the
/// dimming between them are every refresh's.
///
/// The four changes come at four different places of the way, so no frame
/// holds two scaled copies (priced together 42 ms, past the 33 ms rule;
/// apart 19 to 22 ms each: `cargo xtask motion-cost`, 2026-12-05), and
/// each where it shows least: the arriving screen reaches its own size
/// while it is still half clear, the leaving one its smallest once it is
/// two thirds covered and dimmed.
#[must_use]
pub const fn steps(p: u8) -> (u8, u8) {
    (
        (p >= 80) as u8 + (p >= 180) as u8,
        2 - (p >= 40) as u8 - (p >= 128) as u8,
    )
}

/// Where the leaving screen is drawn at `p` and the scale word that puts
/// the whole screen there: whole, then 97%, then 94%, about the middle.
#[must_use]
pub const fn sunk(p: u8) -> (Rect, u32) {
    let s = 32 + steps(p).0 as u32;
    let (w, h) = ((480 * 32 / s) as u16, (640 * 32 / s) as u16);
    (Rect::new((480 - w) / 2, (640 - h) / 2, w, h), s)
}

/// The middle part of the arriving screen that fills the whole screen at
/// `p`, and its scale word: 93.75% of it (shown at 106.7%), then 96.9%
/// (103.2%), then all of it.
#[must_use]
pub const fn near(p: u8) -> (Rect, u32) {
    let s = 32 - steps(p).1 as u32;
    let (w, h) = ((480 * s / 32) as u16, (640 * s / 32) as u16);
    (Rect::new((480 - w) / 2, (640 - h) / 2, w, h), s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_motion_starts_at_rest_ends_whole_and_never_goes_back() {
        assert_eq!(progress(0), 0);
        assert_eq!(progress(MS * 1000), 255);
        assert_eq!(progress(u32::MAX), 255);
        let mut last = 0;
        for us in (0..=MS * 1000).step_by(997) {
            let p = progress(us);
            assert!(p >= last, "{us}: {p} after {last}");
            last = p;
        }
        // Fast out, braking: half the way in the first quarter or so.
        assert!(progress(MS * 1000 * 5 / 16) > 127);
    }

    #[test]
    fn the_ends_are_the_screens_themselves() {
        // At rest the leaving screen is whole and bright, the arriving one
        // invisible at 106%; at the end the arriving one is whole and
        // opaque: nothing pops when the planes go back to one.
        assert_eq!(sunk(0), (SCREEN, 32));
        assert_eq!((dim(0), alpha(0)), (255, 0));
        assert_eq!(near(255), (SCREEN, 32));
        assert_eq!(alpha(255), 255);
        assert_eq!(sunk(255), (Rect::new(14, 19, 451, 602), 34));
        assert_eq!(near(0), (Rect::new(15, 20, 450, 600), 30));
        assert_eq!(dim(255), 128);
        // Every size on the way is one the scale word makes exactly (the
        // last source pixel read is inside the picture), inside the
        // screen, and only ever smaller (or, the arriving one, larger).
        let mut last = (480, 480);
        for p in 0..=255u8 {
            let (r, s) = sunk(p);
            assert!(u32::from(r.w - 1) * s / 32 < 480 && u32::from(r.h - 1) * s / 32 < 640);
            assert!(r.right() <= 480 && r.bottom() <= 640);
            let (c, s) = near(p);
            assert!(479 * s / 32 < u32::from(c.w) && 639 * s / 32 < u32::from(c.h));
            assert!(r.w <= last.0 && c.w >= 450 && (p == 0 || c.w >= last.1));
            last = (r.w, c.w);
        }
        // No place of the way changes both sizes (one scaled copy a frame).
        for p in 1..=255u8 {
            let (a, b) = (steps(p - 1), steps(p));
            assert!(a.0 == b.0 || a.1 == b.1, "{p}: {a:?} to {b:?}");
        }
    }
}
