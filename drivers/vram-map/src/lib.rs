//! The 2700G's 16 MiB of local memory (ADR-0027): every fixed region in one
//! map, checked for overlaps and alignment, and a pool allocator for the
//! space left (textures, 3D buffers, video frames).
//!
//! Why one map: the 2D engine and the 3D core can only read this memory
//! (measured: the engine can't reach system RAM), so every surface lives
//! here, and before this crate each image kept its own constants (the old
//! Today screen's video plane and the 2D renderer's image cache both sat at
//! 6 MiB, 2026-10-15). A clash now fails a test instead of corrupting a
//! picture.
//!
//! Pure: no hardware access, no allocation.
//!
//! Watch item (ADR-0027): the pool is shared by textures, 3D buffers, depth
//! and video frames; a 3D game and video at once will press on it, so the
//! graphics service arbitrates (quotas, refusals reported, no silent
//! eviction).

#![no_std]
#![forbid(unsafe_code)]

/// The size of 2700G local memory.
pub const SIZE: u32 = 0x0100_0000;

/// One screen picture, RGB565 (480 x 640 x 2): ADR-0023's screens are
/// 16-bit since the 2026-10-21 vote.
pub const SCREEN_BYTES: u32 = 480 * 2 * 640;

/// One 32-bit picture (480 x 640 x 4): the work picture and the
/// background, where every blend happens at 8 bits a channel.
pub const PICTURE32_BYTES: u32 = 480 * 4 * 640;

/// A fixed region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// What it holds.
    pub name: &'static str,
    /// Its first byte.
    pub at: u32,
    /// Its size in bytes.
    pub size: u32,
    /// The alignment its user needs.
    pub align: u32,
}

impl Region {
    /// One past its last byte.
    #[must_use]
    pub const fn end(&self) -> u32 {
        self.at + self.size
    }
}

const fn r(name: &'static str, at: u32, size: u32, align: u32) -> Region {
    Region {
        name,
        at,
        size,
        align,
    }
}

/// The end of the safe region (ADR-0034 amendment P, rules 1-2; quality
/// audit C71): while the 3D core draws, the display reads only below it,
/// or what the core writes comes out wrong (G16-G20, C71's runs: at every
/// clock). 704 KiB, the 2700G5's on-die memory: R23E measured the edge
/// three times on the X51v (gpubench-0226, -0227, -0233: a shown screen
/// ending at `0xB0000` right at 74.75 / 1 and 149.50 / 2, one ending at
/// `0xB0400` wrong at 74.75 / 1), the same edge where render targets turn
/// slower (R23T); raised from G19's `0xAE000` by 2026-10-30. Ruled for
/// divide 2: at 143.00 / 1 the edge isn't readable yet (R120). The
/// smallest proven until each device's self-test measures its own
/// (amendment P, P3).
pub const SAFE_END: u32 = 0x000B_0000;

/// The loader's and Windows Mobile's display planes, after the screen:
/// the video band inside the safe region (amendment P rule 1, 104 KiB)
/// and the rest of the first MiB. The loader's own picture at `0x60000`
/// is under screen 0 from the moment an image shows its screen.
pub const PLANES: Region = r(
    "video band and loader planes",
    SCREEN_BYTES,
    0x000F_C000 - SCREEN_BYTES,
    4,
);
/// The 3D parameter memory (objects, lists) on die while a scene is open
/// (R116, the pick C, 2026-10-29): the first 704 KiB are faster memory
/// (R23T on the X51v: a target there renders 15% faster; the lists there
/// save ~0.31 ms a render, R114 against R23T). The video band's place
/// inside the safe region, which the display doesn't read while the 3D
/// core draws (ADR-0034 amendment P), so time-shared with [`PLANES`] and
/// not in [`MAP`]: a program showing the video band with a scene open
/// keeps the lists in [`PARAMS`] (`Graphics::lists_on_die(false)`).
pub const LISTS_ON_DIE: Region = r(
    "3D parameter memory on die (the video band's place)",
    SCREEN_BYTES,
    SAFE_END - SCREEN_BYTES,
    0x1000,
);

/// 3D parameter memory manager's 16 KiB block (16 KiB aligned).
/// **Proposed** (ADR-0026/0027): placement rules only partly known.
pub const PM_TABLE: Region = r("3D memory manager block", 0x000F_C000, 0x4000, 0x4000);
/// 3D parameter memory: objects and lists (4 KiB aligned, kept low: the
/// manager's pages misbehaved above 8 MiB, `rp-mbx3d` version 14).
/// **Proposed.**
pub const PARAMS: Region = r("3D parameter memory", 0x0010_0000, 0x0010_0000, 0x1000);
/// A film's own places (R1111, ADR-0042 decision 17), in [`PARAMS`]: the
/// 3D core's lists go there only while a scene is open, and a film has the
/// video plane only while none is and none may open (`rp_graphics::film`).
/// So its full screen's bar, one small frame and its register lists are
/// always there, whatever the pool holds. Time-shared, so not in [`MAP`].
pub const FILM: [Region; 3] = [
    r("film: full screen's bar", PARAMS.at, 0xB_4000, 0x1000),
    r(
        "film: a small frame",
        PARAMS.at + 0xB_4000,
        0x2_D000,
        0x1000,
    ),
    r("film: register lists", PARAMS.at + 0xE_1000, 0x1000, 0x1000),
];
const _: () = assert!(check(&FILM).is_ok() && FILM[2].end() <= PARAMS.end());

/// A screen kept for a return (RGB565, the ruling of 2026-11-12 on R191:
/// Today's last picture, so coming back to it is one copy, not a redraw of
/// its 706 blits): screen 0's old place, unused since screen 0 moved to
/// `0x0` (docs/design/c71-screen-place.md), so it costs the pool nothing.
/// Outside the safe region: never shown, only copied by the 2D engine.
pub const KEPT: Region = r("kept screen", 0x0020_0000, SCREEN_BYTES, 0x1000);
/// ADR-0023's two screen pictures, RGB565 (option L1, 2026-10-21). Screen 0
/// at `0x0`, inside the safe region ([`SAFE_END`]): the one shown, and drawn
/// by the 3D core, while the 3D core works (ADR-0034 amendment P, P1 C;
/// Windows Mobile's place, G17). Screen 1 outside: its job under P1 C is the
/// ruling (docs/design/c71-screen-place.md: R-A drops it, R-B keeps it as the
/// 2D renderer's back picture).
pub const SCREENS: [Region; 2] = [
    r("screen 0", 0, SCREEN_BYTES, 0x1000),
    r("screen 1", 0x0029_6000, SCREEN_BYTES, 0x1000),
];
/// The 2D renderer's work picture, 32-bit: each changed rectangle is
/// composed here, then converted into a screen (ADR-0023 Q1 A).
pub const WORK: Region = r("work picture", 0x0032_C000, PICTURE32_BYTES, 0x1000);
/// The wallpaper, RGB565 (quantised once on the CPU; the engine widens it
/// by repeating the top bits, measured 2026-10-17).
pub const WALLPAPER: Region = r("wallpaper", 0x0045_8000, SCREEN_BYTES, 0x1000);
/// The 2D renderer's row ring (64 rows of 2.5 KiB).
pub const ROWS: Region = r("row ring", 0x004E_E000, 64 * 2560, 4);
/// The 2D renderer's image cache. 384 KiB since the ruling of 2026-11-10
/// (was 256): Today's own pictures (a 250 x 176 hero and eight 66 x 66
/// cards, 315 KB) never fitted in 256 KiB, so every return to Today
/// uploaded them again (run today-0082).
pub const IMAGES: Region = r("image cache", 0x0051_6000, 384 * 1024, 4);
/// The glyph atlases: 384 KiB (was 512) since the same ruling; every pair
/// on the look route draws 279 KiB of glyphs, at most 64 KiB more in
/// part-filled chunks (R172).
pub const GLYPHS: Region = r("glyph atlases", 0x0057_6000, 384 * 1024, 4);
/// The background: wallpaper and hoisted glass, 32-bit.
pub const BACKGROUND: Region = r("background", 0x005D_6000, PICTURE32_BYTES, 0x1000);
/// The dither pattern's four rows (32-bit, the work picture's stride
/// apart).
pub const DITHER: Region = r("dither rows", 0x0070_2000, 4 * 480 * 4, 4);
/// Finished areas kept for reuse: screen pixels, RGB565. A screen's bytes
/// and 8 KiB (2026-12-15): Start's menu open and closed (280 x 552 each,
/// seventeen rows since Music joined it) are 618,240 B together, 3,840
/// past a screen, so each pushed the other out and every opening was drawn
/// again (rp-today's `gpu_today_matches_the_cpu_renderer`: 0 hits); the
/// 8 KiB came from the gap before the pool, the frost and the pointer
/// moved up by it.
pub const CACHE: Region = r("area cache", 0x0070_4000, SCREEN_BYTES + 0x2000, 0x1000);
/// The wallpaper blurred (RGB565, laid out as the screen): read under Aero
/// glass in place of the wallpaper (SPB-7b, the sign-off of 2026-12-04;
/// `rp_draw::frost`), written once a wallpaper change.
pub const FROST: Region = r("frost", 0x0079_C000, SCREEN_BYTES, 0x1000);
/// The mouse's pointer (ADR-0033 P4-A, R667): the hardware cursor plane's
/// 32 x 32 ARGB4444 picture (`rp_shell::pointer::PICTURE`), written once
/// when a mouse first connects; in the 64 KiB between the frost and the
/// pool.
pub const CURSOR: Region = r("pointer", 0x0083_2000, 32 * 32 * 2, 16);
/// A posted flip's register list (one pair, R610): off the die, so never
/// posted while the 3D core draws (ADR-0034). The chip read it whole here
/// and on the die alike, the 2D engine busy or not (night-2700g-flip).
pub const FLIP_LIST: Region = r("flip list", 0x0083_2800, 16, 16);
/// The 2D engine's fence word (its page).
pub const FENCE: Region = r("2D fence", 0x00FF_F000, 0x1000, 4);

/// Every fixed region, in address order.
pub const MAP: [Region; 19] = [
    SCREENS[0], PLANES, PM_TABLE, PARAMS, KEPT, SCREENS[1], WORK, WALLPAPER, ROWS, IMAGES, GLYPHS,
    BACKGROUND, DITHER, CACHE, FROST, CURSOR, FLIP_LIST, POOL, FENCE,
];

/// Screen 0 inside the safe region, the video band after it, and nothing
/// else of the map there (amendment P rules 1 and 5).
const _: () = assert!(SCREENS[0].at == 0 && SCREENS[0].end() <= SAFE_END);
const _: () = assert!(safe_holds_only(&MAP, 2));

/// Whether only the first `n` regions of `map` (in address order) start
/// below [`SAFE_END`].
#[must_use]
pub const fn safe_holds_only(map: &[Region], n: usize) -> bool {
    let mut k = n;
    while k < map.len() {
        if map[k].at < SAFE_END {
            return false;
        }
        k += 1;
    }
    true
}

/// The space handed out at run time (textures, the 3D core's per-tile
/// buffer and region arrays, depth, video frames): from the frost's end
/// (rounded up to 128 KiB, the 3D per-tile buffer's alignment) to the
/// fence, ~7.75 MiB (~8.4 before the frost, 2026-12-04; 6.75 MiB with
/// 32-bit screens).
pub const POOL: Region = r("pool", 0x0084_0000, 0x00FF_F000 - 0x0084_0000, 0x2_0000);

/// The map as it was with 32-bit screens (ADR-0023 before its
/// 2026-10-21 amendment), kept unchanged for the test images measured
/// with it (`rp-gpubench`, `rp-mbx3d-api`, `rp-looks`, the display and
/// bus probes): their device runs stay comparable, byte for byte. The OS
/// (the renderers, the graphics service, the shell) uses the crate's own
/// map. Never both in one image's drawing: the two overlap.
pub mod bench32 {
    use super::{Region, r};

    /// One picture of the screen, XRGB8888 (480 x 640 x 4).
    pub const SCREEN_BYTES: u32 = 480 * 4 * 640;

    /// The loader's and Windows Mobile's display planes (below 1 MiB; the
    /// loader's at `0x60000`). Kept while the loader may still show them.
    pub const PLANES: Region = r("loader and WM planes", 0, 0x000F_C000, 4);
    /// 3D parameter memory manager's 16 KiB block (16 KiB aligned).
    /// **Proposed** (ADR-0026/0027): placement rules only partly known.
    pub const PM_TABLE: Region = r("3D memory manager block", 0x000F_C000, 0x4000, 0x4000);
    /// 3D parameter memory: objects and lists (4 KiB aligned, kept low: the
    /// manager's pages misbehaved above 8 MiB, `rp-mbx3d` version 14).
    /// **Proposed.**
    pub const PARAMS: Region = r("3D parameter memory", 0x0010_0000, 0x0010_0000, 0x1000);
    /// ADR-0023's two 32-bit screen pictures (before the 16-bit amendment).
    pub const SCREENS: [Region; 2] = [
        r("screen 0", 0x0020_0000, SCREEN_BYTES, 0x1000),
        r("screen 1", 0x0034_0000, SCREEN_BYTES, 0x1000),
    ];
    /// The wallpaper, XRGB8888.
    pub const WALLPAPER: Region = r("wallpaper", 0x0048_0000, SCREEN_BYTES, 0x1000);
    /// The 2D renderer's row ring (64 rows of 2.5 KiB).
    pub const ROWS: Region = r("row ring", 0x005C_0000, 64 * 2560, 4);
    /// The 2D renderer's image cache.
    pub const IMAGES: Region = r("image cache", 0x0060_0000, 256 * 1024, 4);
    /// The glyph atlases.
    pub const GLYPHS: Region = r("glyph atlases", 0x0064_0000, 512 * 1024, 4);
    /// The background: wallpaper and hoisted glass.
    pub const BACKGROUND: Region = r("background", 0x006C_0000, SCREEN_BYTES, 0x1000);
    /// The dither pattern's four rows (screen stride apart).
    pub const DITHER: Region = r("dither rows", 0x0080_0000, 4 * 480 * 4, 4);
    /// Finished areas kept for reuse.
    pub const CACHE: Region = r("area cache", 0x0081_0000, SCREEN_BYTES, 0x1000);
    /// The 2D engine's fence word (its page).
    pub const FENCE: Region = r("2D fence", 0x00FF_F000, 0x1000, 4);

    /// Every fixed region, in address order.
    pub const MAP: [Region; 14] = [
        PLANES, PM_TABLE, PARAMS, SCREENS[0], SCREENS[1], WALLPAPER, ROWS, IMAGES, GLYPHS,
        BACKGROUND, DITHER, CACHE, POOL, FENCE,
    ];

    /// The space handed out at run time (textures, the 3D core's per-tile
    /// buffer and region arrays, depth, video frames): from the area cache's
    /// end (rounded up to 128 KiB, the 3D per-tile buffer's alignment) to the
    /// fence, 6.75 MiB.
    pub const POOL: Region = r("pool", 0x0094_0000, 0x00FF_F000 - 0x0094_0000, 0x2_0000);

    const _: () = assert!(super::check(&MAP).is_ok());
}

/// Why a map is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    /// The region runs past the end of local memory.
    OutOfRange(&'static str),
    /// The region isn't at its alignment.
    Misaligned(&'static str),
    /// Two regions overlap (or are out of order).
    Overlap(&'static str, &'static str),
}

/// Checks that every region of `map` fits, is aligned, and that they're in
/// address order without overlaps.
pub const fn check(map: &[Region]) -> Result<(), Clash> {
    let mut k = 0;
    while k < map.len() {
        let g = map[k];
        if g.at as u64 + g.size as u64 > SIZE as u64 {
            return Err(Clash::OutOfRange(g.name));
        }
        if g.align == 0 || !g.at.is_multiple_of(g.align) {
            return Err(Clash::Misaligned(g.name));
        }
        if k > 0 && map[k - 1].end() > g.at {
            return Err(Clash::Overlap(map[k - 1].name, g.name));
        }
        k += 1;
    }
    Ok(())
}

/// 2700G local memory as the CPU sees it (the 2D and 3D renderers write
/// it through this, so the same code runs on the device and against a
/// model in tests).
pub trait LocalMem {
    /// Stores `words` from byte offset `at`.
    fn store(&mut self, at: usize, words: &[u32]);
    /// The word at byte offset `at`.
    fn load(&self, at: usize) -> Option<u32>;
    /// Makes every store so far visible to the engine (drains the CPU's
    /// write buffer on the device).
    fn sync(&mut self);
    /// From here to [`Self::unhold`] stores are kept in the CPU's RAM and
    /// this memory isn't touched, while the engine reads it ([`Held`]).
    /// `false`, nothing changed, where it can't.
    fn hold(&mut self) -> bool {
        false
    }
    /// Stores go straight in again; those kept wait for [`Self::release`].
    fn unhold(&mut self) {}
    /// Whether stores are being kept ([`Self::hold`]).
    fn holding(&self) -> bool {
        false
    }
    /// What was kept stored, in order. `false` if some of it was lost (more
    /// than the room): what it belonged to is to be written whole again.
    fn release(&mut self) -> bool {
        true
    }
    /// What else reads this memory from now on, for the writes' times
    /// ([`StagingMem::times`]): a frame on its way through the engines, a
    /// second plane on the display.
    fn working(&mut self, _frame: bool, _second_plane: bool) {}
}

// The map is checked when anything using it builds.
const _: () = assert!(check(&MAP).is_ok());

/// Blocks a [`Pool`] can track.
pub const BLOCKS: usize = 32;

/// A piece under this many bytes is a small one in a [`Pool::two_ended`]:
/// a ring face or an app's picture (147,456) is, a page (658,560 and up) or
/// a list's texture (524,288 and up) isn't. (ADR-0011's amendment of
/// 2026-12-26: 700,000 did no better than first fit on kit 20's history.)
pub const SMALL: u32 = 200_000;

/// An allocator over a region, with no heap: up to [`BLOCKS`] free blocks,
/// in address order, merged when freed next to each other. First fit, or
/// with [`Self::two_ended`] the small pieces from the top.
#[derive(Clone, Debug)]
pub struct Pool {
    free: [(u32, u32); BLOCKS],
    n: usize,
    /// Pieces under this go to the top (0: first fit for all).
    small: u32,
    /// What was asked of it, for the log.
    tape: Option<&'static tape::Tape>,
}

impl Pool {
    /// A pool over `region`, all free.
    #[must_use]
    pub const fn new(region: Region) -> Self {
        let mut free = [(0, 0); BLOCKS];
        free[0] = (region.at, region.size);
        Self {
            free,
            n: 1,
            small: 0,
            tape: None,
        }
    }

    /// A pool over `region`, all free, where pieces under [`SMALL`] are
    /// placed from the top down and the others from the bottom up, first fit
    /// each: what comes and goes with an app leaves no gap between the
    /// large ones (ADR-0011's amendment of 2026-12-26).
    #[must_use]
    pub const fn two_ended(region: Region) -> Self {
        let mut p = Self::new(region);
        p.small = SMALL;
        p
    }

    /// The same pool, every take, give and refusal put on `tape`.
    #[must_use]
    pub const fn taped(mut self, tape: &'static tape::Tape) -> Self {
        self.tape = Some(tape);
        self
    }

    /// Bytes free in all.
    #[must_use]
    pub fn free_bytes(&self) -> u32 {
        self.free[..self.n].iter().map(|b| b.1).sum()
    }

    /// The largest free block.
    #[must_use]
    pub fn largest(&self) -> u32 {
        self.free[..self.n].iter().map(|b| b.1).max().unwrap_or(0)
    }

    /// `size` bytes at a multiple of `align` (a power of two), or `None`
    /// if no free block fits (or the free list is full).
    pub fn alloc(&mut self, size: u32, align: u32) -> Option<u32> {
        let at = self.place(size, align);
        if let Some(tape) = self.tape {
            match at {
                Some(at) => tape.took(at, size, self.largest()),
                None => tape.refused(size, self.largest()),
            }
        }
        at
    }

    fn place(&mut self, size: u32, align: u32) -> Option<u32> {
        if size == 0 || !align.is_power_of_two() {
            return None;
        }
        let top = size < self.small;
        let mut found: Option<(usize, u32)> = None;
        for (k, &(at, len)) in self.free[..self.n].iter().enumerate() {
            let start = if top {
                (at + len).saturating_sub(size) & !(align - 1)
            } else {
                at.checked_add(align - 1)? & !(align - 1)
            };
            if start < at || (start - at).checked_add(size)? > len {
                continue;
            }
            found = Some((k, start));
            // (from the top: the last that fits, so on to the end)
            if !top {
                break;
            }
        }
        let (k, start) = found?;
        let (at, len) = self.free[k];
        let pad = start - at;
        let rest = len - pad - size;
        match (pad > 0, rest > 0) {
            (false, false) => self.remove(k),
            (false, true) => self.free[k] = (start + size, rest),
            (true, false) => self.free[k] = (at, pad),
            (true, true) => {
                if self.n == BLOCKS {
                    return None;
                }
                self.free[k] = (at, pad);
                self.insert(k + 1, (start + size, rest));
            }
        }
        Some(start)
    }

    /// Gives back `size` bytes at `at` (as `alloc` returned them). Returns
    /// false, changing nothing, if they overlap free space (a double free)
    /// or the free list is full.
    pub fn free(&mut self, at: u32, size: u32) -> bool {
        let back = self.put_back(at, size);
        if let Some(tape) = self.tape
            && back
        {
            tape.gave(at, size);
        }
        back
    }

    fn put_back(&mut self, at: u32, size: u32) -> bool {
        let Some(end) = at.checked_add(size) else {
            return false;
        };
        if size == 0 {
            return false;
        }
        let k = self.free[..self.n]
            .iter()
            .position(|b| b.0 >= at)
            .unwrap_or(self.n);
        let before = k.checked_sub(1).map(|j| self.free[j]);
        let after = (k < self.n).then(|| self.free[k]);
        if before.is_some_and(|b| b.0 + b.1 > at) || after.is_some_and(|a| a.0 < end) {
            return false;
        }
        let joins_before = before.is_some_and(|b| b.0 + b.1 == at);
        let joins_after = after.is_some_and(|a| a.0 == end);
        match (joins_before, joins_after) {
            (true, true) => {
                self.free[k - 1].1 += size + self.free[k].1;
                self.remove(k);
            }
            (true, false) => self.free[k - 1].1 += size,
            (false, true) => self.free[k] = (at, size + self.free[k].1),
            (false, false) => {
                if self.n == BLOCKS {
                    return false;
                }
                self.insert(k, (at, size));
            }
        }
        true
    }

    fn remove(&mut self, k: usize) {
        self.free.copy_within(k + 1..self.n, k);
        self.n -= 1;
    }

    fn insert(&mut self, k: usize, b: (u32, u32)) {
        self.free.copy_within(k..self.n, k + 1);
        self.free[k] = b;
        self.n += 1;
    }
}

pub mod held;
pub mod staged;
pub mod tape;
pub use held::{HELD_WORDS, Held};
pub use staged::{Sender, Staged, StagedStats, StagingMem, WriteTimes, Writes};

#[cfg(test)]
mod tests;
