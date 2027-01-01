//! The 2700G's 3D for an old game's frames ([`rp_ce_gles`]'s words): the
//! tile accelerator set up once, each frame fed to it and drawn straight
//! into the picture shown, while the program makes the next.
//!
//! Iterate, don't imitate. The vendor's library waits for each frame before
//! the game goes on, and draws beside the screen and copies. Here, as in our
//! own ports (`ports/runner/src/gfx.rs`, whose places and limits these are),
//! the game goes on while the chip draws, and nothing is copied.
//!
//! The clocks are as they are found, but for the 3D core's own, which is on
//! while a game has it. The ports' faster steps and their feed by DMA are
//! theirs until a game has run here on the X51v.

use rp_drv_blit2d::{self as blit, MBX, reg};
use rp_drv_mbx_display::clock::{self, MBXCLK, with_3d};
use rp_drv_mbx3d::{self as m3, ta};
use rp_hal_api::RegisterBus;
use rp_hal_cabi::gfx::{
    FIXED, FIXED_STATE, STATE, STATE_WORDS, STATE2, STATE2_WORDS, SYSCFG, bus_timed_out,
    corner_words, corner_words_in, is_prim, syscfg_timeout_on,
};
use rp_hal_mem::{load32_volatile, store32_volatile};
use rp_mbx3d_render::{Picture, PixelFormat, Target, binner, fixed};

const W: u32 = 480;
const H: u32 = 640;
/// The picture's bytes: it is at the memory's start, the one place the 3D
/// core draws right at every clock (ADR-0034).
pub const PICTURE: usize = (W * H * 2) as usize;
const LISTS: ta::Layout = ta::Layout {
    tail: 0x0010_0000,
    tail_bytes: 0x1_0000,
    regions: 0x0012_0000,
    width: W,
    height: H,
};
const PARAMS: ta::ParamMemory = ta::ParamMemory {
    at: 0x0020_0000,
    size: 0x0050_0000,
    table: 0x000F_C000,
};
/// The program's textures.
pub const TEXTURES: (u32, u32) = (0x0080_0000, 0x0070_0000);
const KEEP: [(u32, u32); 4] = [
    (0, PICTURE as u32),
    (LISTS.tail, LISTS.tail_bytes),
    (LISTS.regions, 0x4B08),
    TEXTURES,
];
const FROM: binner::Layout = binner::Layout {
    params: PARAMS.at,
    params_size: PARAMS.size,
    regions: LISTS.regions,
    w: W as u16,
    h: H as u16,
};
const TO: Target = Target {
    picture: Picture::packed(BACK as u32, W as u16, H as u16, PixelFormat::Rgb565),
    x: 0,
    y: 0,
};
/// Where a frame is drawn, unseen; the word the 2D engine writes once it has
/// copied one is after it.
///
/// Iterate: the vendor's library draws beside the screen too, but the game
/// waits for the drawing and the copy. Here the chip does both while the
/// game goes on, and a frame it never finished is never copied: the last
/// whole one stays (Heretic on the X51v, 2026-12-29: drawn on the glass, a
/// lost frame left white tiles at its corner). 5.0 ms of the chip's time for
/// a whole screen (G20, ADR-0034's option A).
const BACK: usize = 0x00F0_0000;
const COPIED: usize = BACK + PICTURE;
const _: () = assert!(BACK >= (TEXTURES.0 + TEXTURES.1) as usize);
/// A copy is done by then, or the chip hangs.
const COPY_US: u32 = 100_000;
/// A frame's words are in by then, and drawn by then, or the chip hangs.
/// (Drawing is given twice the slowest whole frame seen: one cut at 200 ms
/// was left half drawn over the one before, on the glass: Heretic's levels on
/// the X51v, 2026-12-29.)
const FED_US: u32 = 500_000;
const DRAWN_US: u32 = 400_000;

/// Whether this build is for the emulator, whose 2700G takes float corners
/// alone ([`as_floats`]): `RP_CE_MODEL`, set by hand for such a run and by no
/// kit's build; the run log says so.
pub const FOR_THE_MODEL: bool = option_env!("RP_CE_MODEL").is_some();

/// What the device gives: a clock, a wait in microseconds, and the
/// processor's writes made to land.
#[derive(Clone, Copy)]
pub struct Tools {
    /// The clock.
    pub clock: ta::Clock,
    /// Waits.
    pub delay: fn(u32),
    /// Everything written is in memory.
    pub drain: fn(),
}

/// The 3D core, taken.
pub struct Solid {
    tools: Tools,
    ready: ta::Ready,
    /// The clock register and the bus's, as they were found.
    found: (u32, u32),
    /// When the frame being drawn was started, and `ENABLE` before it.
    drawing: Option<(u32, u32)>,
    /// A frame begun while the game still makes it, and how far it is.
    begun: Option<ta::Held>,
    way: Way,
    /// It was lost on the way: the rest of it goes nowhere.
    spoiled: bool,
    /// Frames that were not drawn: the chip didn't say done.
    pub lost: u32,
    /// The 2D engine's window: where its next word goes. The copies begun,
    /// and when the one it is at was.
    window: usize,
    copies: u32,
    copying: Option<u32>,
    /// The next frame drawn is copied there as well, once.
    pub aside: Option<usize>,
}

impl Solid {
    /// Takes it; the picture shown is at the memory's start already.
    pub fn open<B: RegisterBus>(regs: &mut B, vram: &mut [u8], tools: Tools) -> Option<Self> {
        if vram.len() < COPIED + 4 {
            return None;
        }
        // (a chip that stops answering then ends the bus's cycle, and not
        // the device's day)
        let found = (regs.read32(MBXCLK), regs.read32(SYSCFG));
        regs.write32(SYSCFG, syscfg_timeout_on(found.1));
        clock::restore(regs, with_3d(found.0));
        (tools.delay)(1_000);
        let got = ta::set_up(
            regs,
            vram,
            PARAMS,
            &KEEP,
            tools.delay,
            tools.drain,
            tools.clock,
        );
        match got {
            Ok(ready) => Some(Self {
                tools,
                ready,
                found,
                drawing: None,
                begun: None,
                way: Way::default(),
                spoiled: false,
                lost: 0,
                window: 0,
                copies: 0,
                copying: None,
                aside: None,
            }),
            Err(_) => {
                clock::restore(regs, found.0);
                regs.write32(SYSCFG, found.1);
                None
            }
        }
    }

    /// The next page of [`PARAMS`] the chip takes: 4 KiB each, in a ring
    /// (the manager's first word, R340).
    pub fn page(vram: &[u8]) -> u32 {
        load32_volatile(vram, PARAMS.table as usize).unwrap_or(0) & 0xFFFF
    }

    /// Waits until the last frame is drawn.
    pub fn wait<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) {
        let Some((from, enable)) = self.drawing.take() else {
            return;
        };
        let done = loop {
            let t = (self.tools.clock.now)();
            let s = regs.read32(MBX + reg::STATUS);
            // (a read the bus ended is no answer)
            let answered = !bus_timed_out((self.tools.clock.now)().wrapping_sub(t));
            if answered && s & m3::RENDER_DONE != 0 {
                break true;
            }
            if self.tools.clock.past(from, DRAWN_US) {
                break false;
            }
        };
        regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
        regs.write32(MBX + reg::ENABLE, enable);
        if !done {
            self.again(regs, vram);
        } else {
            self.copy(regs);
        }
    }

    /// The frame drawn put on the glass, by the 2D engine.
    fn copy<B: RegisterBus>(&mut self, regs: &mut B) {
        let row = 2 * W as usize;
        let all = (0, 0, W as u16, H as u16);
        let to = blit::Format::RGB565;
        let mut put = |at: usize, end: &[u32]| {
            let Some((words, n)) = blit::copy(to, (at, row), (BACK, row), (0, 0), all, 0) else {
                return;
            };
            // (the engine has nothing else to do: there is room for them)
            for &w in words[..n].iter().chain(end) {
                regs.write32(blit::PORT + self.window, w);
                self.window = (self.window + 4) % blit::PORT_SIZE;
            }
        };
        self.copies = self.copies.wrapping_add(1);
        if let Some(at) = self.aside.take() {
            put(at, &[]);
        }
        put(0, &blit::fence(COPIED, self.copies));
        self.copying = Some((self.tools.clock.now)());
    }

    /// The copy to the glass done here, where the chip is the PC's model: it
    /// has the 3D core alone (every picture was black without this, and the
    /// next frame lost).
    #[cfg(not(target_os = "none"))]
    pub fn copy_by_hand(&self, vram: &mut [u8]) {
        if self.copying.is_some() {
            vram.copy_within(BACK..BACK + PICTURE, 0);
            store32_volatile(vram, COPIED, self.copies);
        }
    }

    /// Waits until the last frame is drawn and on the glass.
    pub fn settle<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) {
        self.wait(regs, vram);
        let Some(from) = self.copying.take() else {
            return;
        };
        while load32_volatile(vram, COPIED) != Some(self.copies) {
            if self.tools.clock.past(from, COPY_US) {
                self.again(regs, vram);
                return;
            }
        }
    }

    /// The frame drawn sent on to the glass if it is done, without a wait:
    /// asked now and then while the game goes on.
    pub fn poll<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) {
        if self.drawing.is_some() && regs.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
            self.wait(regs, vram);
        }
    }

    /// A frame lost, and the core made ready for the next.
    fn again<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) {
        self.lost += 1;
        let t = self.tools;
        // (not ready now: the next frame is lost too, and tries again)
        let _ = self.ready.recover(regs, vram, t.delay, t.drain, t.clock);
        (self.window, self.copying) = (0, None);
    }

    /// The core made ready again after a clock step.
    pub fn again_ready<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) {
        self.spoiled |= self.shut(regs);
        self.settle(regs, vram);
        let lost = self.lost;
        self.again(regs, vram);
        self.lost = lost;
    }

    /// Texels written `at` bytes into [`TEXTURES`]. The chip draws nothing
    /// meanwhile: it may read what is there.
    pub fn texels<B: RegisterBus>(
        &mut self,
        regs: &mut B,
        vram: &mut [u8],
        at: u32,
        texels: &[u16],
    ) {
        self.wait(regs, vram);
        let end = u64::from(at) + 2 * texels.len() as u64;
        if end > u64::from(TEXTURES.1) {
            return;
        }
        let at = (TEXTURES.0 + at) as usize;
        for (k, p) in texels.chunks(2).enumerate() {
            let high = p.get(1).copied().unwrap_or(0);
            store32_volatile(vram, at + 4 * k, u32::from(p[0]) | u32::from(high) << 16);
        }
    }

    /// Texels read back from there, two at a time as they were written.
    pub fn texels_back(vram: &[u8], at: u32, to: &mut [u16]) {
        let end = u64::from(at) + 2 * to.len() as u64;
        if end > u64::from(TEXTURES.1) {
            return;
        }
        let at = (TEXTURES.0 + at) as usize;
        for (k, p) in to.chunks_mut(2).enumerate() {
            let two = load32_volatile(vram, at + 4 * k).unwrap_or(0);
            for (p, v) in p.iter_mut().zip([two as u16, (two >> 16) as u16]) {
                *p = v;
            }
        }
    }

    /// A scene begun, with nothing in it but what lies behind: whether it
    /// was. The chip draws and copies nothing now.
    fn begin<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8]) -> bool {
        ta::clear(vram, &LISTS);
        (self.tools.drain)();
        self.way = Way::default();
        let mut feed = ta::Feed::start(regs, &self.ready, &LISTS, self.tools.clock, FED_US);
        let whole = feed.put_words(&background()) && feed.put(ta::Item::End);
        self.begun = Some(feed.held());
        whole
    }

    /// The scene begun ended and let go of: whether there was one.
    fn shut<B: RegisterBus>(&mut self, regs: &mut B) -> bool {
        let Some(held) = self.begun.take() else {
            return false;
        };
        let _ = held.on(regs, self.tools.clock, FED_US).finish();
        true
    }

    /// The next words of a frame the game still makes, as many as the chip
    /// has room for now: how many it took. It may stop inside a shape.
    ///
    /// Iterate: the vendor's library gathers a frame and hands it over at its
    /// end, as ours did: a fifth of a busy frame's time on the X51v was the
    /// processor standing at a full FIFO (22 ms of 75,000 words, 2026-12-29).
    /// Given as it is made, the chip takes them while the game goes on, and
    /// nobody waits.
    pub fn pour<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8], words: &[u32]) -> usize {
        if self.spoiled {
            return words.len();
        }
        if self.begun.is_none() {
            self.poll(regs, vram);
            let copied = || load32_volatile(vram, COPIED) == Some(self.copies);
            if self.drawing.is_some() || self.copying.is_some() && !copied() {
                return 0;
            }
            self.copying = None;
            if !self.begin(regs, vram) {
                return self.spoil(regs, vram, words.len());
            }
        }
        let Some(held) = self.begun.take() else {
            return 0;
        };
        let mut feed = held.on(regs, self.tools.clock, FED_US);
        let sent = self.way.send(&mut feed, words, false);
        self.begun = Some(feed.held());
        match sent {
            Some(n) => n,
            None => self.spoil(regs, vram, words.len()),
        }
    }

    /// The frame being made is lost: the chip made ready, and all of its
    /// `words` taken for nothing.
    fn spoil<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8], words: usize) -> usize {
        let _ = self.shut(regs);
        self.again(regs, vram);
        self.spoiled = true;
        words
    }

    /// A frame's words, or what is left of them, once the one before is
    /// drawn: fed, and its drawing begun.
    pub fn frame<B: RegisterBus>(&mut self, regs: &mut B, vram: &mut [u8], words: &[u32]) {
        if core::mem::take(&mut self.spoiled) {
            return;
        }
        let mut whole = true;
        if self.begun.is_none() {
            self.settle(regs, vram);
            whole = self.begin(regs, vram);
        }
        let Some(held) = self.begun.take() else {
            return;
        };
        let mut feed = held.on(regs, self.tools.clock, FED_US);
        if whole {
            let _ = self.way.send(&mut feed, words, true);
        }
        if !feed.finish().done {
            self.again(regs, vram);
            return;
        }
        let enable = regs.read32(MBX + reg::ENABLE);
        regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
        regs.write32(MBX + reg::ENABLE, enable | m3::RENDER_DONE);
        self.drawing = Some(((self.tools.clock.now)(), enable));
        for (off, v) in binner::start_table(&FROM, TO) {
            regs.write32(MBX + off, v);
        }
    }

    /// Gives it back.
    pub fn close<B: RegisterBus>(mut self, regs: &mut B, vram: &mut [u8]) {
        let _ = self.shut(regs);
        self.settle(regs, vram);
        clock::restore(regs, self.found.0);
        regs.write32(SYSCFG, self.found.1);
    }
}

/// How far a scene's words are.
#[derive(Clone, Copy, Debug, Default)]
struct Way {
    /// Whether its last state has two textures.
    two: bool,
    /// The shape it is inside: its first word, the words of its corners sent,
    /// and those to come.
    shape: Option<(u32, usize, usize)>,
}

impl Way {
    /// `words` into the scene, from where it is: how many. As many as go
    /// without a wait, or all with `wait`; nothing said once it is stuck.
    ///
    /// Iterate: whole shapes only, as it was first, stood waiting at every
    /// strip longer than the room there was, and a model's are of hundreds
    /// of words where the chip has room for 510.
    fn send<B: RegisterBus>(
        &mut self,
        feed: &mut ta::Feed<'_, B>,
        words: &[u32],
        wait: bool,
    ) -> Option<usize> {
        let mut at = 0;
        loop {
            if let Some((w, sent, left)) = self.shape {
                // (its end is a word too)
                let free = if wait {
                    usize::MAX
                } else {
                    feed.free(1) as usize
                };
                if free == 0 {
                    return Some(at);
                }
                if left == 0 {
                    self.shape = None;
                    feed.put(ta::Item::End).then_some(())?;
                    continue;
                }
                let n = left.min(free);
                let some = words.get(at..at + n)?;
                let mut floats = alloc::vec::Vec::new();
                let some = if FOR_THE_MODEL {
                    floats.extend_from_slice(some);
                    corners_as_floats(w, corner_words_in(w, self.two), sent, &mut floats);
                    &floats
                } else {
                    some
                };
                feed.put_words(some).then_some(())?;
                self.shape = Some((w, sent + n, left - n));
                at += n;
                continue;
            }
            let Some(&w) = words.get(at) else {
                return Some(at);
            };
            if w == STATE || w == STATE2 {
                let two = w == STATE2;
                let n = 1 + if two { STATE2_WORDS } else { STATE_WORDS };
                let Some(state) = words.get(at..at + n) else {
                    return Some(at);
                };
                if !wait && feed.free(n as u32) < n as u32 {
                    return Some(at);
                }
                let (last, rest) = state.split_last()?;
                let floats = FOR_THE_MODEL && *last == FIXED_STATE;
                let last = if floats { 0 } else { *last };
                (feed.put_words(rest) && feed.put_words(&[last])).then_some(())?;
                self.two = two;
                at += n;
            } else if is_prim(w) {
                let n = (w & 0xFF) as usize * corner_words_in(w, self.two);
                // (a frame's words end with a whole shape)
                if words.len() < at + 1 + n || !wait && feed.free(1) == 0 {
                    return Some(at);
                }
                feed.put_words(&[w & if FOR_THE_MODEL { !FIXED } else { !0 } & 0xFFFF_FF00])
                    .then_some(())?;
                self.shape = Some((w, 0, n));
                at += 1;
            } else {
                return Some(at);
            }
        }
    }
}

/// Some of the words of a shape's corners, from its word `from` on, `each` to
/// a corner, made floats where its first word `w` says fixed point.
fn corners_as_floats(w: u32, each: usize, from: usize, some: &mut [u32]) {
    if w & FIXED == 0 {
        return;
    }
    for (k, c) in some.iter_mut().enumerate() {
        if (from + k) % each != corner_words(w) - 3 {
            *c = fixed::f32_bits(c.cast_signed(), 16);
        }
    }
}

/// A frame's fixed-point corners ([`FIXED`]) made floats, in place. The X51v
/// draws the same picture from either (run port-runner-0002: 7,200 of 7,200
/// blocks); our model of the 2700G takes floats alone (R608), so this is for
/// it, on the PC and in the emulator, and never on the X51v.
pub fn as_floats(words: &mut [u32]) {
    let (mut at, mut two) = (0, false);
    while let Some(&w) = words.get(at) {
        if w == STATE || w == STATE2 {
            two = w == STATE2;
            at += if two { STATE2_WORDS } else { STATE_WORDS };
            if let Some(last) = words.get_mut(at)
                && *last == FIXED_STATE
            {
                *last = 0;
            }
            at += 1;
        } else if is_prim(w) {
            let each = corner_words_in(w, two);
            let corners = at + 1..at + 1 + (w & 0xFF) as usize * each;
            words[at] = w & !FIXED;
            let all = words.get_mut(corners.clone()).unwrap_or_default();
            corners_as_floats(w, each, 0, all);
            at = corners.end;
        } else {
            break;
        }
    }
}

/// What lies behind a frame: black, at the farthest a game's depth goes (a
/// game that draws without clearing first finds nothing in front of it).
fn background() -> [u32; 26] {
    /// The games' depths are sent 16 times over ([`rp_ce_gles`]), this one a
    /// hair past them all.
    const FAR: i32 = (16 << 16) + rp_ce_gles::BEHIND;
    let f = |v: u32| fixed::f32_bits(v.cast_signed(), 0);
    let mut s = [0; 26];
    s[..6].copy_from_slice(&[
        0x1000_0053,
        m3::depth_test(0x2260_0E80, m3::depth::ALWAYS, true),
        m3::ISP_ALWAYS,
        ta::clip(W, H),
        0,
        ta::STRIP,
    ]);
    let corners = [(0, 0), (W, 0), (0, H), (W, H)];
    for (to, (x, y)) in s[6..].as_chunks_mut::<5>().0.iter_mut().zip(corners) {
        let far = fixed::f32_bits(FAR, 16);
        to.copy_from_slice(&[f(x), f(y), far, f(1), 0xFF00_0000]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_cabi::gfx::STRIP;
    use rp_hal_mock::MockBus;
    use std::cell::Cell;

    std::thread_local!(static NOW: Cell<u32> = const { Cell::new(0) });

    /// A clock that goes on 100 us a look, but no single read is slow.
    fn now() -> u32 {
        NOW.with(|n| {
            n.set(n.get() + 100);
            n.get()
        })
    }

    #[test]
    fn fixed_corners_become_the_floats_they_stand_for() {
        let one = 1.0f32.to_bits();
        let block = |last| [STATE, 1, 2, 3, 4, 5, 6, last];
        let corner = [3 << 15, (-5i32 << 16).cast_unsigned(), 1 << 20, 1 << 16];
        let mut fixed = block(FIXED_STATE).to_vec();
        fixed.push(STRIP | FIXED | 3);
        let mut want = block(0).to_vec();
        want.push(STRIP | 3);
        for _ in 0..3 {
            fixed.extend(corner);
            fixed.extend([0xFF12_3456, 1 << 16, 1]);
            let f = [1.5f32, -5.0, 16.0].map(f32::to_bits);
            want.extend(f);
            want.extend([one, 0xFF12_3456, one, (1.0f32 / 65_536.0).to_bits()]);
        }
        // a strip of floats after it stays as it is
        let floats = [STRIP | 3].into_iter().chain([one; 21]);
        fixed.extend(floats.clone());
        want.extend(floats);
        as_floats(&mut fixed);
        assert_eq!(fixed, want);
        as_floats(&mut fixed);
        assert_eq!(fixed, want, "nothing left to change");
        // one cut short is left alone, and ends
        as_floats(&mut [STRIP | FIXED | 3, 1]);
        as_floats(&mut [STATE, 1]);
    }

    const TOOLS: Tools = Tools {
        clock: ta::Clock {
            now,
            ticks_per_ms: 1000,
        },
        delay: |_| {},
        drain: || {},
    };

    /// A chip that says everything asked of it is done.
    const ALL_DONE: u32 = m3::PM_READY | ta::DONE | m3::RENDER_DONE;

    fn chip(status: u32) -> (MockBus, Vec<u8>) {
        let mut b = MockBus::new();
        b.preset(MBX + reg::STATUS, status);
        b.preset(SYSCFG, 0x0C);
        (b, vec![0; 16 << 20])
    }

    /// The words that went into the TA's window, and how many shapes ended.
    fn fed(b: &MockBus, from: usize) -> (Vec<u32>, usize) {
        let w = &b.writes()[from..];
        let port = |at: usize| at..at + ta::PORT_SIZE;
        let words = w.iter().filter(|w| port(ta::PORT).contains(&w.0));
        let ends = w.iter().filter(|w| port(ta::END_PORT).contains(&w.0));
        (words.map(|w| w.1).collect(), ends.count())
    }

    #[test]
    fn a_game_s_words_reach_the_chip_behind_a_background() {
        let (mut b, mut v) = chip(ALL_DONE);
        let mut s = Solid::open(&mut b, &mut v, TOOLS).unwrap();
        s.texels(&mut b, &mut v, 128, &[0x1111, 0x2222, 0x3333]);
        let at = TEXTURES.0 as usize + 128;
        assert_eq!(v[at..at + 6], [0x11, 0x11, 0x22, 0x22, 0x33, 0x33]);
        s.texels(&mut b, &mut v, TEXTURES.1 - 2, &[7, 7]);
        assert_eq!(
            v[(TEXTURES.0 + TEXTURES.1 - 2) as usize],
            0,
            "past its room"
        );

        let mut frame = vec![0x1000_0057, 1, 2, 3, 4, 5, 6, 0x8000_0010];
        frame.push(0x4002_0003);
        frame.extend(100..121);
        let from = b.writes().len();
        s.frame(&mut b, &mut v, &frame);
        let (words, ends) = fed(&b, from);
        let (behind, game) = words.split_at(26);
        assert_eq!(behind, background());
        frame[8] = 0x4002_0000;
        assert_eq!(&game[..frame.len()], frame, "its corners' count left out");
        assert!(ends >= 2);
        // and its drawing is begun, into the picture shown
        let begun = binner::start_table(&FROM, TO);
        let last = &b.writes()[b.writes().len() - begun.len()..];
        assert!(last.iter().zip(begun).all(|(w, t)| *w == (MBX + t.0, t.1)));
        assert_eq!(s.lost, 0);
        s.close(&mut b, &mut v);
        let end = |r: usize| b.writes().iter().rev().find(|w| w.0 == r).unwrap().1;
        assert_eq!(end(SYSCFG), 0x0C, "as it was found");
    }

    /// The same words in the same order whether the frame comes whole or as
    /// it is made; a shape not whole yet stays, and one after a state of
    /// two textures given earlier has its longer corners.
    #[test]
    fn a_frame_poured_reaches_the_chip_as_a_whole_one_does() {
        let mut frame = vec![STATE2];
        frame.extend(1..=STATE2_WORDS as u32);
        for k in 0..60 {
            frame.push(0x4002_0003);
            frame.extend(1_000 * k..1_000 * k + 27);
        }
        let whole = {
            let (mut b, mut v) = chip(ALL_DONE);
            let mut s = Solid::open(&mut b, &mut v, TOOLS).unwrap();
            let from = b.writes().len();
            s.frame(&mut b, &mut v, &frame);
            fed(&b, from)
        };
        let (mut b, mut v) = chip(ALL_DONE);
        let mut s = Solid::open(&mut b, &mut v, TOOLS).unwrap();
        let from = b.writes().len();
        let mut at = 0;
        // (a shape's corners are all there once it is: cut between them)
        for cut in [0, 1, 7, 30, 58].map(|k| 1 + STATE2_WORDS + 28 * k) {
            at += s.pour(&mut b, &mut v, &frame[at..cut]);
            assert!(at <= cut);
        }
        assert!(at > 1_000, "{at} of {} went early", frame.len());
        s.frame(&mut b, &mut v, &frame[at..]);
        assert_eq!(fed(&b, from), whole);
        assert_eq!((s.lost, s.begun.is_none()), (0, true));
        // the next waits for the copy to the glass, and says so by taking
        // nothing
        s.wait(&mut b, &mut v);
        assert_eq!(s.pour(&mut b, &mut v, &frame), 0, "still copied");
        store32_volatile(&mut v, COPIED, s.copies);
        assert!(s.pour(&mut b, &mut v, &frame) > 0);
        // closed with a frame half given: its scene is ended first
        s.close(&mut b, &mut v);
    }

    /// Stuck on the way, the rest of that frame goes nowhere, and the next
    /// is drawn.
    #[test]
    fn a_frame_lost_on_the_way_is_one_lost() {
        let mut frame = vec![STRIP | FIXED | 3; 1];
        frame.extend([0; 21]);
        let (mut b, mut v) = chip(ALL_DONE);
        let mut s = Solid::open(&mut b, &mut v, TOOLS).unwrap();
        assert_eq!(s.pour(&mut b, &mut v, &frame), 22);
        assert_eq!(s.spoil(&mut b, &mut v, 22), 22);
        assert_eq!(s.pour(&mut b, &mut v, &frame), 22, "taken for nothing");
        s.frame(&mut b, &mut v, &frame);
        assert_eq!((s.lost, s.drawing.is_none()), (1, true));
        s.frame(&mut b, &mut v, &frame);
        assert_eq!((s.lost, s.drawing.is_some()), (1, true));
    }

    #[test]
    fn a_chip_that_doesn_t_answer_ends_in_time() {
        let (mut b, mut v) = chip(0);
        assert!(Solid::open(&mut b, &mut v, TOOLS).is_none());
        // it stops once it was taken: the frame is lost, the game goes on
        let (mut b, mut v) = chip(ALL_DONE);
        let mut s = Solid::open(&mut b, &mut v, TOOLS).unwrap();
        s.frame(&mut b, &mut v, &[]);
        b.preset(MBX + reg::STATUS, 0);
        s.wait(&mut b, &mut v);
        s.frame(&mut b, &mut v, &[]);
        assert_eq!(s.lost, 2);
        b.preset(MBX + reg::STATUS, ALL_DONE);
        s.frame(&mut b, &mut v, &[]);
        s.wait(&mut b, &mut v);
        assert_eq!(s.lost, 2);
        let mut small = vec![0; 1 << 20];
        assert!(Solid::open(&mut b, &mut small, TOOLS).is_none());
    }
}
