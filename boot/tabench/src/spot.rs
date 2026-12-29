//! Which pixels come out wrong, and why (`RP_TABENCH_SPOT=1`, R1151).
//!
//! On 2026-12-26 `rp-tabench`'s small smooth-shaded triangles, drawn straight
//! into the screen at the clock Half-Life runs at, gave another checksum than
//! off screen at the everyday clock, while the textured picture and the large
//! triangles gave the right one. One checksum can't say whether the chip drew
//! wrong, the CPU read wrong, or the place mattered: place and clock had
//! changed together.
//!
//! *A benchmark's way* is a second checksum. Ours changes one thing at a time
//! and counts pixels. Each of four kinds of the same 2,000 triangles is drawn
//! off screen at Windows Mobile's clock and kept in the main memory; then 20
//! frames straight into the screen at each of [`CLOCKS`]. Every frame: how
//! many pixels are wrong, how many of them read differently a second time (a
//! read fault), whether they are a shade off or something else; over the 20,
//! how many places were ever wrong and how many always. A last frame that is
//! wrong is counted again at Windows Mobile's clock, untouched: still wrong
//! there means drawn wrong. A setting that is ever wrong is asked again with
//! the CPU kept off the 2700G's memory during the render: the way into the
//! screen clears the next frame's lists meanwhile, which the off-screen way
//! never did, so that had changed on the 26th too. One pixel changed by hand first shows that the
//! count sees one. The textured, shaded kind is what Half-Life draws.

use core::fmt::Write;

use rp_drv_mbx_display::clock;
use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_mbx3d_render::LocalMem;

use super::super::{TA, TA_NEXT, TARGET, TARGET_WORDS, W};
use super::{Bench, FRAMES, GAME, Scene, TRIED, hash_of, set_cs3, small, tiny};
use rp_drv_mbx3d::ta;

macro_rules! log {
    ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
}

const KINDS: [Scene; 4] = [
    Scene::Small,
    Scene::SmallFlat,
    Scene::SmallTextured,
    Scene::SmallShaded,
];

/// The place alone (the OS's clock), the system clock alone (Half-Life's,
/// the cores still at half of it), Half-Life's, the next step below it. All
/// four have run on the X51v before (ADR-0035).
const CLOCKS: [(&str, clock::Rung); 4] = [
    ("the OS's clock", clock::Rung::TOP),
    ("125.67 / 2", clock::Rung { div: 2, ..GAME }),
    ("Half-Life's clock, 125.67 / 1", GAME),
    (
        "117.00 / 1",
        clock::Rung {
            speed: clock::Speed::ladder(18 << 7 | 2 << 4 | 1),
            div: 1,
        },
    ),
];
const _: () = assert!(CLOCKS[3].1.speed.khz() == 117_000);
/// Settings asked.
pub(super) const ASKED: u32 = (KINDS.len() * CLOCKS.len()) as u32;

/// Words of a map with a bit a pixel.
const MAP: usize = TARGET_WORDS * 2 / 32;

/// A frame against the picture it should be.
#[derive(Clone, Copy, Default)]
struct Count {
    wrong: u32,
    /// Of them, each channel at most a step off.
    shade: u32,
    /// Of them, another value when read again.
    unsteady: u32,
    /// The first one: its place, what it should be, what it is.
    first: Option<(u32, u16, u16)>,
}

/// Whether two RGB565 pixels differ by at most one step a channel.
const fn a_shade(a: u16, b: u16) -> bool {
    (a >> 11).abs_diff(b >> 11) <= 1
        && (a >> 5 & 63).abs_diff(b >> 5 & 63) <= 1
        && (a & 31).abs_diff(b & 31) <= 1
}
const _: () = assert!(a_shade(0x0841, 0x1062) && !a_shade(0x0841, 0x0843) && a_shade(7, 7));

/// The screen's words (`read`) against `want`; the wrong pixels' bits in
/// `map`, which is cleared first.
fn count(mut read: impl FnMut(usize) -> u32, want: &[u32], map: &mut [u32]) -> Count {
    let mut c = Count::default();
    map.fill(0);
    for (k, &w) in want.iter().enumerate() {
        let got = read(k);
        if got == w {
            continue;
        }
        let again = read(k);
        for half in 0..2 {
            let of = |v: u32| (v >> (16 * half)) as u16;
            if of(got) == of(w) {
                continue;
            }
            let at = 2 * k as u32 + half;
            c.wrong += 1;
            c.shade += u32::from(a_shade(of(got), of(w)));
            c.unsteady += u32::from(of(again) != of(got));
            if c.first.is_none() {
                c.first = Some((at, of(w), of(got)));
            }
            if let Some(m) = map.get_mut(at as usize / 32) {
                *m |= 1 << (at % 32);
            }
        }
    }
    c
}

fn bits(map: &[u32]) -> u32 {
    map.iter().map(|m| m.count_ones()).sum()
}

impl Bench {
    /// The word of the screen that holds pixels `2 * k` and the next.
    fn screen_word(&self, k: usize) -> u32 {
        let across = W as usize / 2;
        let at = self.screen.offset + k / across * self.screen.stride + k % across * 4;
        self.mem.load(at).unwrap_or(0)
    }

    /// One kind at one clock; whether it was asked, and drew all right.
    fn spot(&mut self, scene: Scene, at: &str, want: &[u32], maps: &mut [u32]) -> Option<bool> {
        let refresh = self.refresh_us()?;
        let (now, rest) = maps.split_at_mut(MAP);
        let (ever, rest) = rest.split_at_mut(MAP);
        let always = &mut rest[..MAP];
        ever.fill(0);
        always.fill(u32::MAX);
        let _ = ta::clear(self.mem.0, &TA);
        let _ = ta::clear(self.mem.0, &TA_NEXT);
        let (mut next, mut render) = (false, 0);
        let (mut frames, mut lost, mut bad, mut most) = (0, 0, 0, 0);
        let (mut shade, mut unsteady, mut all) = (0, 0, 0);
        let (mut last, mut by_memory) = (Count::default(), [0; 2]);
        let mut first = None;
        while frames < FRAMES {
            let Some(p) = self.direct(scene, next, render, refresh, None) else {
                lost += 1;
                if lost == 3 || !self.recover() {
                    log!(
                        "SPOT {} at {at}: STOPPED, {lost} frames never drawn",
                        scene.name()
                    );
                    return None;
                }
                let _ = ta::clear(self.mem.0, &TA);
                let _ = ta::clear(self.mem.0, &TA_NEXT);
                next = false;
                continue;
            };
            (render, next) = (p.render, !next);
            frames += 1;
            last = count(|k| self.screen_word(k), want, now);
            if last.wrong > 0 {
                bad += 1;
                // `next` is the coming frame's: this one used the other.
                by_memory[usize::from(!next)] += 1;
                most = most.max(last.wrong);
                all += last.wrong;
                shade += last.shade;
                unsteady += last.unsteady;
                first = first.or(last.first);
                for ((n, e), a) in now.iter().zip(ever.iter_mut()).zip(always.iter_mut()) {
                    *e |= n;
                    *a &= n;
                }
            }
        }
        if bad == 0 {
            log!(
                "SPOT {} at {at}: 0 of {frames} frames wrong, {lost} never drawn, {render} us",
                scene.name()
            );
            return Some(true);
        }
        let (place, w, g) = first.unwrap_or_default();
        log!(
            "SPOT {} at {at}: {bad} of {frames} frames WRONG (by the two list memories {by_memory:?}), {lost} never drawn, {render} us; {all} pixels in all, {most} at most; {shade} a shade off, {unsteady} read differently again; {} places, {} of them every time; the first {},{} {w:04x} came {g:04x}",
            scene.name(),
            bits(ever),
            bits(always),
            place % W,
            place / W,
        );
        // The last frame again with the 2700G at Windows Mobile's clock.
        if last.wrong > 0 {
            let back = clock::put_back(&mut self.e.regs, rt::delay_us, set_cs3).is_some();
            let slow = count(|k| self.screen_word(k), want, now);
            log!(
                "SPOT {} at {at}: the last frame's {} wrong pixels read at Windows Mobile's clock: {} wrong (clock back {back}): {}",
                scene.name(),
                last.wrong,
                slow.wrong,
                if slow.wrong == last.wrong {
                    "DRAWN WRONG"
                } else {
                    "READ WRONG, or both"
                }
            );
        }
        Some(false)
    }

    /// The whole question; how many settings were asked, how many drew every
    /// frame right, and whether a pixel changed by hand was seen.
    pub(super) fn spots(&mut self, room: &mut [u32]) -> (u32, u32, bool) {
        let (want, maps) = room.split_at_mut(TARGET_WORDS);
        small(self.corners);
        let (mut asked, mut right, mut seen) = (0, 0, false);
        for scene in KINDS {
            // Its picture, off screen at Windows Mobile's clock, twice.
            let _ = clock::put_back(&mut self.e.regs, rt::delay_us, set_cs3);
            if !self.warm() || self.draw(scene).is_none() {
                log!("SPOT {}: no picture to hold to", scene.name());
                continue;
            }
            for (k, w) in want.iter_mut().enumerate() {
                *w = self.mem.load(TARGET as usize + 4 * k).unwrap_or(0);
            }
            let kept = hash_of(want.iter().copied());
            let same = self.draw(scene).is_some() && self.hash() == kept;
            log!(
                "SPOT {}: the picture to hold to {kept:08x}, {}",
                scene.name(),
                if same {
                    "twice the same"
                } else {
                    "NOT TWICE THE SAME"
                }
            );
            if !same {
                continue;
            }
            for (at, rung) in CLOCKS {
                rt::check_in();
                if !self.step_to(rung, at) {
                    continue;
                }
                if let Some(all) = self.spot(scene, at, want, maps) {
                    asked += 1;
                    right += u32::from(all);
                    if !all && self.step_to(rung, at) {
                        log!("SPOT: the same again, the CPU off the 2700G's memory while it draws");
                        self.quiet = true;
                        let _ = self.spot(scene, at, want, maps);
                        self.quiet = false;
                    }
                    if all && !seen {
                        seen = self.control(want, maps);
                    }
                }
            }
        }
        self.dropped(want);
        (asked, right, seen)
    }

    /// The pixels Dell's `0x85C` bit 6 drops from tiny triangles (103 of them
    /// on the X51v, 2026-12-26), each one named: the triangles' own corners
    /// say they should show, so ours has the bit off since 2026-12-27.
    fn dropped(&mut self, want: &mut [u32]) {
        let _ = clock::put_back(&mut self.e.regs, rt::delay_us, set_cs3);
        tiny(self.corners);
        if !self.warm() || self.draw(Scene::Tiny).is_none() {
            log!("SPOT tiny triangles: no picture");
            return;
        }
        for (k, w) in want.iter_mut().enumerate() {
            *w = self.mem.load(TARGET as usize + 4 * k).unwrap_or(0);
        }
        log!(
            "SPOT tiny triangles, ours: {:08x}",
            hash_of(want.iter().copied())
        );
        for (i, t) in TRIED.iter().enumerate() {
            if t.1 != 0x85C || t.2 & 0x41 == 0 {
                continue;
            }
            self.tried = Some(i);
            let drawn = self.draw(Scene::Tiny).is_some();
            self.tried = None;
            if !drawn {
                log!("SPOT tiny triangles, {}: no picture", t.0);
                let _ = self.recover();
                continue;
            }
            let _ = write!(
                RunLog,
                "SPOT tiny triangles, {}: {:08x}, unlike ours at (place across + 480 x down, our colour, this one, hex):",
                t.0,
                self.hash()
            );
            let mut n = 0;
            for (k, &w) in want.iter().enumerate() {
                let got = self.mem.load(TARGET as usize + 4 * k).unwrap_or(0);
                for half in 0..2 {
                    let of = |v: u32| (v >> (16 * half)) as u16;
                    if of(got) != of(w) {
                        n += 1;
                        // The X51v's 103, and room for a surprise.
                        if n <= 160 {
                            let at = 2 * k as u32 + half;
                            let _ = write!(RunLog, " {at:x}:{:x}:{:x}", of(w), of(got));
                        }
                    }
                }
            }
            log!("; {n} in all");
        }
    }

    /// One pixel of a right picture changed by the CPU: the count's own check.
    fn control(&mut self, want: &[u32], maps: &mut [u32]) -> bool {
        const X: usize = 241;
        const Y: usize = 320;
        let at = self.screen.offset + Y * self.screen.stride + (X & !1) * 2;
        let was = self.mem.load(at).unwrap_or(0);
        self.mem.store(at, &[was ^ 1 << 16]);
        self.mem.sync();
        let c = count(|k| self.screen_word(k), want, &mut maps[..MAP]);
        self.mem.store(at, &[was]);
        self.mem.sync();
        let seen = c.wrong == 1
            && c.shade == 1
            && c.first.is_some_and(|f| f.0 == (Y * W as usize + X) as u32);
        log!(
            "SPOT control: one pixel changed by hand, {} counted: {}",
            c.wrong,
            if seen { "seen" } else { "NOT SEEN" }
        );
        seen
    }
}
