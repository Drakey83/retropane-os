//! A game's textures, in the 2700G's memory as the chip reads them: 16
//! bits a texel, twiddled.
//!
//! Iterate: the vendor's library kept what the game named (`GL_RGBA` bytes
//! became 32 bits or 4444 by the call's own words). Here the texels are
//! looked at: no alpha is 565, alpha that is all or nothing 1555, and only
//! soft alpha pays with its colours (4444).

use crate::order::sort;
use alloc::vec::Vec;

use crate::words::*;
use crate::{Chip, unpack};
use rp_drv_mbx3d::tex;

/// What the chip takes: a side from 8 to 1,024 texels.
const SIDES: core::ops::RangeInclusive<u32> = 3..=10;
/// Where TEX0 has how many smaller pictures there are.
const LEVELS_AT: u32 = 9;
/// A packed picture takes this much at least: the chip reads four blocks.
const PACKED_LEAST: u32 = 32;
/// A texture starts on one of these.
const STEP: u32 = 128;

/// One texture.
#[derive(Clone, Copy, Debug)]
pub struct Texture {
    /// GL's number for it.
    pub name: u32,
    /// Where it is from the start of the memory, and its bytes (0: none).
    pub at: u32,
    /// See `at`.
    pub bytes: u32,
    /// TEX0 less its addressing.
    pub tex0: u32,
    /// Its texels have alpha.
    pub alpha: bool,
    /// It said its holes by a colour ([`unpack::holes`]): they are left out
    /// of a draw, which the game never asked for.
    pub holes: bool,
    /// The smaller pictures it has, each half the last, right after it.
    pub levels: u32,
    /// `GL_TEXTURE_MIN_FILTER` takes one of them when it is far away.
    pub far: bool,
    /// `GL_TEXTURE_MAG_FILTER` is linear.
    pub linear: bool,
    /// It repeats across, and down.
    pub repeat: [bool; 2],
    /// The frame last drawn with it ([`Textures::drawn_with`]).
    used: u32,
    /// How often its sides were halved to make room ([`Textures::ease`]).
    less: u32,
}

impl Texture {
    const fn new(name: u32) -> Self {
        Self {
            name,
            at: 0,
            bytes: 0,
            tex0: 0,
            alpha: false,
            holes: false,
            levels: 0,
            far: true,
            linear: true,
            repeat: [true; 2],
            used: 0,
            less: 0,
        }
    }

    const fn format(&self) -> u32 {
        self.tex0 >> tex::FORMAT_SHIFT & 31
    }

    /// Its sides as the game gave them.
    const fn sides(&self) -> (u32, u32) {
        let more = 3 + self.less;
        (
            1 << ((self.tex0 >> 24 & 15) + more),
            1 << ((self.tex0 >> 20 & 15) + more),
        )
    }

    /// The bytes of its largest picture alone.
    const fn first(&self) -> u32 {
        let (w, h) = (8 << (self.tex0 >> 24 & 15), 8 << (self.tex0 >> 20 & 15));
        match self.format() {
            tex::PVRTC2 => packed_bytes(w, true),
            tex::PVRTC4 => packed_bytes(w, false),
            _ => 2 * w * h,
        }
    }

    /// It has a `level` of `size` texels, the picture itself being 0.
    #[must_use]
    pub fn holds(&self, level: u32, size: (u32, u32)) -> bool {
        let (w, h) = self.sides();
        self.name != 0 && level <= self.levels + self.less && (w >> level, h >> level) == size
    }

    /// TEX0, TEX1 and TEX2, the memory starting at `base`.
    #[must_use]
    pub fn words(&self, base: u32) -> [u32; 3] {
        let way = |on: bool| if on { tex::WRAP } else { tex::CLAMP };
        let filter = if self.linear { tex::TEX1_LINEAR } else { 0 };
        let levels = if self.far { self.levels } else { 0 };
        let near = if levels > 0 { tex::TEX1_MIP_NEAREST } else { 0 };
        [
            tex::with_address(
                self.tex0 | levels << LEVELS_AT,
                way(self.repeat[0]),
                way(self.repeat[1]),
            ),
            tex::tex1(base + self.at, tex::TEX1_LOD, filter | near),
            Env::Times.word(0, self.alpha),
        ]
    }
}

/// All of them.
#[derive(Debug)]
pub struct Textures {
    /// By name.
    all: Vec<Texture>,
    /// Room given up while the frame being made may read it, and what the
    /// frame before it may still be drawn with.
    old: Vec<(u32, u32)>,
    older: Vec<(u32, u32)>,
    room: u32,
    /// The frame being made, counted from 1.
    frame: u32,
}

/// The texture that is none: 8 x 8 white, at the memory's start.
const WHITE: Texture = Texture {
    bytes: STEP,
    tex0: tex::tex0(0, tex::RGB565),
    linear: false,
    ..Texture::new(0)
};

impl Textures {
    /// None, in `room` bytes; the white one written.
    pub fn new(room: u32, chip: &mut impl Chip) -> Self {
        chip.store(0, &[0xFFFF; 64]);
        Self {
            all: Vec::new(),
            old: Vec::new(),
            older: Vec::new(),
            room,
            frame: 1,
        }
    }

    /// Texture `name` (GL makes one by naming it).
    pub fn named(&mut self, name: u32) -> &mut Texture {
        let k = match self.all.binary_search_by_key(&name, |t| t.name) {
            Ok(k) => k,
            Err(k) => {
                self.all.insert(k, Texture::new(name));
                k
            }
        };
        &mut self.all[k]
    }

    /// Texture `name` to draw with: white where it has no texels.
    #[must_use]
    pub fn drawn(&self, name: Option<u32>) -> Texture {
        name.and_then(|n| self.all.binary_search_by_key(&n, |t| t.name).ok())
            .map(|k| self.all[k])
            .filter(|t| t.bytes > 0)
            .unwrap_or(WHITE)
    }

    /// Their names, from the least.
    pub(super) fn names(&self) -> impl DoubleEndedIterator<Item = u32> + '_ {
        self.all.iter().map(|t| t.name)
    }

    /// A name no texture has.
    pub fn fresh(&mut self) -> u32 {
        let name = self.after();
        self.named(name);
        name
    }

    /// Texture `name` let go.
    pub fn delete(&mut self, name: u32) {
        if let Ok(k) = self.all.binary_search_by_key(&name, |t| t.name) {
            let t = self.all.remove(k);
            if t.bytes > 0 {
                self.old.push((t.at, t.bytes));
            }
        }
    }

    /// The frame being made is given to the chip, the one before it drawn.
    pub fn next_frame(&mut self) {
        self.older.clear();
        core::mem::swap(&mut self.old, &mut self.older);
        self.frame = self.frame.wrapping_add(1).max(1);
    }

    /// The frame being made is drawn with texture `name`.
    pub fn drawn_with(&mut self, name: u32) {
        if let Ok(k) = self.all.binary_search_by_key(&name, |t| t.name) {
            self.all[k].used = self.frame;
        }
    }

    /// Texture `name`'s size, where a part of it can be given: it has
    /// texels, and they aren't packed.
    #[must_use]
    pub fn size(&self, name: u32) -> Option<(u32, u32)> {
        let t = self.drawn(Some(name));
        let packed = matches!(t.format(), tex::PVRTC2 | tex::PVRTC4);
        (t.name == name && t.bytes > 0 && !packed).then(|| t.sides())
    }

    /// Texels over a part of texture `name`, `x` and `y` its first and `w`
    /// by `h` its size, all inside ([`Self::size`]). False: no room.
    ///
    /// Iterate: a driver keeps the whole picture in memory and copies all of
    /// it again, or waits for the chip. A texel's place in the chip's order
    /// is worked out from where it is, so only those that change are
    /// written, where they lie; a new copy is made only where the frame
    /// being made has drawn with the old one, or it held no alpha and must.
    pub fn part(
        &mut self,
        name: u32,
        (x, y, w, h): (u32, u32, u32, u32),
        chip: &mut impl Chip,
        texel: &dyn Fn(u32, u32) -> u32,
    ) -> bool {
        let t = *self.named(name);
        // (one with its sides halved for room takes each so-manieth texel)
        let less = t.less;
        let texel = &|a: u32, d: u32| texel((a << less).min(w - 1), (d << less).min(h - 1));
        let (x, y) = (x >> less, y >> less);
        let (w, h) = ((w >> less).max(1), (h >> less).max(1));
        let bits = [t.tex0 >> 24 & 15, t.tex0 >> 20 & 15].map(|c| c + 3);
        let mut new = Vec::with_capacity((w * h) as usize);
        let (mut soft, mut alpha) = (false, false);
        for down in 0..h {
            for across in 0..w {
                let c = texel(across, down);
                alpha |= c >> 24 != 255;
                soft |= !matches!(c >> 24, 0 | 255);
                let k = tex::twiddle_rect(x + across, y + down, bits[0], bits[1]);
                new.push((k, c));
            }
        }
        let had = t.format();
        let format = match (had, alpha, soft) {
            (tex::RGB565 | tex::ARGB1555, _, true) => tex::ARGB4444,
            (tex::RGB565, true, _) => tex::ARGB1555,
            _ => had,
        };
        if format != had || t.used == self.frame {
            let mut all = alloc::vec![0; 1 << (bits[0] + bits[1])];
            chip.load(t.at, &mut all);
            if format != had {
                for v in &mut all {
                    *v = pack(unpacked(*v, had), format);
                }
            }
            for (k, c) in new {
                all[k as usize] = pack(c, format);
            }
            let tex0 = tex::tex0_rect(bits[0] - 3, bits[1] - 3, format);
            let kept = self.keep(name, &all, (tex0, t.alpha || alpha), chip);
            // (and what it was halved by, if it was again meanwhile)
            self.named(name).less += less;
            return kept;
        }
        // (the chip's memory is written two texels at a time: one whose
        // other isn't given has it read)
        let one = |(k, c)| u64::from(k) << 16 | u64::from(pack(c, format));
        let mut new: Vec<u64> = new.into_iter().map(one).collect();
        sort(&mut new);
        let place = |n: u64| (n >> 16) as u32;
        let (mut from, mut run) = (0, Vec::new());
        let mut k = 0;
        while k < new.len() {
            let two = place(new[k]) & !1;
            if from + run.len() as u32 != two {
                if !run.is_empty() {
                    chip.store(t.at + 2 * from, &run);
                }
                (from, run) = (two, Vec::new());
            }
            let mut pair = [0; 2];
            if !new.get(k + 1).is_some_and(|&n| place(n) == two + 1) {
                chip.load(t.at + 2 * two, &mut pair);
            }
            while let Some(&n) = new.get(k).filter(|&&n| place(n) & !1 == two) {
                pair[(place(n) & 1) as usize] = n as u16;
                k += 1;
            }
            run.extend(pair);
        }
        if !run.is_empty() {
            chip.store(t.at + 2 * from, &run);
        }
        self.named(name).alpha |= alpha;
        true
    }

    /// The lowest place `bytes` fit: textures are few, and made while a
    /// game loads, so each is asked, and nothing else is kept.
    fn place(&self, bytes: u32) -> Option<u32> {
        let taken = || {
            let all = self.all.iter().map(|t| (t.at, t.bytes));
            let old = self.old.iter().chain(&self.older).copied();
            all.chain(old).filter(|t| t.1 > 0)
        };
        let free = |at: u32| {
            at + bytes <= self.room && taken().all(|(a, n)| at >= a + n || a >= at + bytes)
        };
        let ends = taken().map(|(a, n)| (a + n).next_multiple_of(STEP));
        ends.chain([STEP]).filter(|&at| free(at)).min()
    }

    /// Texture `name`'s smaller picture `level`, `size` its own, as `texel`
    /// or `packed` gives it: right behind the ones before, where the chip
    /// looks for it. False: not one that follows them, or that room isn't
    /// free. The larger ones are drawn then, as if it had never been given.
    /// True as well for one narrower than the chip reads, which loses nothing.
    pub fn smaller(
        &mut self,
        name: u32,
        (level, size): (u32, (u32, u32)),
        chip: &mut impl Chip,
        given: Given<'_>,
    ) -> bool {
        let t = *self.named(name);
        // (halved for room: this one is the picture itself now, or above it)
        let Some(level) = level.checked_sub(t.less).filter(|&l| l > 0) else {
            return true;
        };
        let sides = [t.tex0 >> 24 & 15, t.tex0 >> 20 & 15]
            .map(|c| (8u32 << c).checked_shr(level).unwrap_or(0));
        // (a narrow picture is one texel wide before it is one high: the
        // chip has no such size, and draws the last one it was given)
        if t.bytes != 0
            && sides != [0, 0]
            && [size.0, size.1] == sides.map(|s| s.max(1))
            && sides.contains(&0)
        {
            return true;
        }
        if t.bytes == 0 || level != t.levels + 1 {
            return false;
        }
        // (one of a single texel is half a word, and nothing is lost)
        if [size.0, size.1] != sides || size == (1, 1) {
            return false;
        }
        let format = t.format();
        let out: Vec<u16> = match given {
            Given::Texels(texel) if format != tex::PVRTC4 && format != tex::PVRTC2 => {
                twiddled([size.0, size.1].map(u32::trailing_zeros), &|x, y| {
                    pack(texel(x, y), format)
                })
            }
            Given::Packed(wide, read) if (format == tex::PVRTC2) == wide && format >= 16 => {
                words(packed_bytes(size.0, wide), |b| {
                    read(b);
                    if t.holes {
                        unpack::holes(b, size.0);
                    }
                })
            }
            _ => return false,
        };
        let (at, bytes) = (t.at + t.bytes, (out.len() * 2) as u32);
        let all = self.all.iter().map(|t| (t.at, t.bytes));
        let mut taken = all.chain(self.old.iter().chain(&self.older).copied());
        if at + bytes > self.room || taken.any(|(a, n)| a < at + bytes && at < a + n) {
            return false;
        }
        chip.store(at, &out);
        let t = self.named(name);
        t.bytes += bytes;
        t.levels = level;
        true
    }

    /// Texture `name`'s texels: `w` across and `h` down, `texel(x, y)`
    /// each as `0xAARRGGBB`. False: no room.
    pub fn fill(
        &mut self,
        name: u32,
        (w, h): (u32, u32),
        chip: &mut impl Chip,
        texel: &dyn Fn(u32, u32) -> u32,
    ) -> bool {
        // (a side under the chip's least is drawn over and over, which
        // looks the same repeated or held)
        let bits = [w, h].map(|s| s.trailing_zeros().clamp(*SIDES.start(), *SIDES.end()));
        let (tw, th) = (1 << bits[0], 1 << bits[1]);
        let (mut soft, mut alpha) = (false, false);
        for y in 0..h {
            for x in 0..w {
                let a = texel(x, y) >> 24;
                alpha |= a != 255;
                soft |= a != 255 && a != 0;
            }
        }
        let format = match (alpha, soft) {
            (false, _) => tex::RGB565,
            (true, false) => tex::ARGB1555,
            _ => tex::ARGB4444,
        };
        let out = twiddled(bits, &|x, y| pack(texel(x * w / tw, y * h / th), format));
        let tex0 = tex::tex0_rect(bits[0] - 3, bits[1] - 3, format);
        self.keep(name, &out, (tex0, alpha), chip)
    }

    /// Texture `name`'s texels as the game's maker packed them for this very
    /// chip (PVRTC, `wide`: two bits a texel, not four), a square of `side`:
    /// into its memory as they are, a quarter or an eighth of 16-bit ones to
    /// write and for the chip to read. None: not a shape it takes.
    pub fn packed(
        &mut self,
        name: u32,
        side: u32,
        (wide, alpha): (bool, bool),
        chip: &mut impl Chip,
        read: impl FnOnce(&mut [u8]),
    ) -> Option<bool> {
        let bits = side.ilog2();
        if !side.is_power_of_two() || !SIDES.contains(&bits) {
            return None;
        }
        let format = if wide { tex::PVRTC2 } else { tex::PVRTC4 };
        let mut holes = false;
        let words = words(packed_bytes(side, wide), |b| {
            read(b);
            holes = !wide && unpack::holes(b, side);
        });
        let tex0 = tex::tex0_rect(bits - 3, bits - 3, format);
        let kept = self.keep(name, &words, (tex0, alpha || holes), chip);
        self.named(name).holes = kept && holes;
        Some(kept)
    }

    /// Texture `name` is `texels` from now on, laid out as the chip reads
    /// them. False: no room.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn keep(
        &mut self,
        name: u32,
        texels: &[u16],
        (tex0, alpha): (u32, bool),
        chip: &mut impl Chip,
    ) -> bool {
        // (a frame being made may read the texels it had: they stay until
        // it is drawn)
        let bytes = (texels.len() * 2) as u32;
        let had = *self.named(name);
        if had.bytes > 0 {
            self.old.push((had.at, had.bytes));
            self.named(name).bytes = 0;
        }
        // (where its smaller pictures fit behind it, if there is such a
        // place: a third more, taken only as they come. One made again that
        // had none won't have them now)
        let more = had.bytes == 0 || had.levels > 0;
        let roomy = more.then(|| self.place(bytes * 4 / 3)).flatten();
        let mut at = roomy.or_else(|| self.place(bytes));
        // (no room: what the frame being made reads goes too. A game that
        // fills the memory while it draws may show one frame wrong; one
        // that loads between frames, none)
        if at.is_none() {
            chip.wait();
            self.old.clear();
            self.older.clear();
            at = self.place(bytes);
            if at.is_none() {
                self.make(bytes, chip);
                at = self.place(bytes);
            }
        }
        let Some(at) = at else { return false };
        chip.store(at, texels);
        let t = self.named(name);
        (t.at, t.bytes, t.tex0, t.alpha) = (at, bytes, tex0, alpha);
        (t.levels, t.holes, t.less) = (0, false, 0);
        true
    }

    /// `bytes` of room made in one piece, where that can be, and some over,
    /// so the next few pictures needn't ask: the largest halved while all
    /// that is free is less, then the gaps closed.
    fn make(&mut self, bytes: u32, chip: &mut impl Chip) {
        const PIECE: usize = 2048;
        let step = |n: u32| n.next_multiple_of(STEP);
        let want = STEP
            + step(bytes)
            + if bytes < self.room / 4 {
                self.room / 32
            } else {
                0
            };
        while want + self.all.iter().map(|t| step(t.bytes)).sum::<u32>() > self.room {
            if !self.ease(chip) {
                break;
            }
        }
        let mut order: Vec<u64> = (0..)
            .zip(&self.all)
            .filter(|(_, t)| t.bytes > 0)
            // (by its step, which with the number is what `sort` looks at)
            .map(|(k, t): (u64, _)| u64::from(t.at / STEP) << 16 | k)
            .collect();
        sort(&mut order);
        let mut piece = alloc::vec![0; PIECE];
        let mut to = STEP;
        for k in order {
            let t = &mut self.all[k as u16 as usize];
            if t.at > to {
                // (down, from its start: no texel is written over unread)
                for n in (0..t.bytes).step_by(2 * PIECE) {
                    let some = ((t.bytes - n) as usize / 2).min(PIECE);
                    chip.load(t.at + n, &mut piece[..some]);
                    chip.store(to + n, &piece[..some]);
                }
                t.at = to;
            }
            to = step(t.at + t.bytes);
        }
    }

    /// Room made: the largest picture there is, the longest not drawn of
    /// those, goes on at half its sides. False: none is large enough.
    ///
    /// Iterate: the vendor's library refuses a texture there is no room for,
    /// and a game draws it white (Quake 3, the player's face); a PC's driver
    /// moves whole ones out and in as they are drawn, over a bus the Axim
    /// hasn't got. Its smaller pictures lie right behind a picture, so the
    /// largest is let go by starting at the next: three quarters of it free,
    /// and not a texel moved. One with none has its texels joined by four
    /// where they lie, which in the chip's order are neighbours.
    fn ease(&mut self, chip: &mut impl Chip) -> bool {
        const LEAST: u32 = 2; // (a side of 32 is the least halved)
        let can = |t: &&mut Texture| {
            let large = t.tex0 >> 24 & 15 >= LEAST && t.tex0 >> 20 & 15 >= LEAST;
            t.bytes > 0 && large && (t.levels > 0 || t.format() < tex::PVRTC2)
        };
        let now = self.frame;
        let old = |t: &Texture| now.wrapping_sub(t.used);
        let most = self.all.iter_mut().filter(can);
        let Some(t) = most.max_by_key(|t| (t.first(), old(t))) else {
            return false;
        };
        let first = t.first();
        if t.levels > 0 {
            (t.at, t.bytes, t.levels) = (t.at + first, t.bytes - first, t.levels - 1);
        } else {
            let mut all = alloc::vec![0; (first / 2) as usize];
            chip.load(t.at, &mut all);
            let format = t.format();
            let joined: Vec<u16> = all
                .as_chunks::<4>()
                .0
                .iter()
                .map(|four| joined(four.map(|v| unpacked(v, format)), format))
                .collect();
            chip.store(t.at, &joined);
            t.bytes = first / 4;
        }
        t.tex0 -= 1 << 24 | 1 << 20;
        t.less += 1;
        true
    }
}

/// Four texels as one, each part their middle.
fn joined(four: [u32; 4], format: u32) -> u16 {
    let part = |down: u32| ((four.iter().map(|c| c >> down & 255).sum::<u32>() + 2) / 4) << down;
    pack(part(24) | part(16) | part(8) | part(0), format)
}

/// A smaller picture as a program gives it: each texel as `0xAARRGGBB`; or
/// packed (two bits a texel, not four), read into what it is given.
pub enum Given<'a> {
    /// See above.
    Texels(&'a dyn Fn(u32, u32) -> u32),
    /// See above.
    Packed(bool, &'a dyn Fn(&mut [u8])),
}

/// The bytes of a packed picture `side` across.
const fn packed_bytes(side: u32, wide: bool) -> u32 {
    let n = side * side / if wide { 4 } else { 2 };
    if n < PACKED_LEAST { PACKED_LEAST } else { n }
}

/// `n` bytes as `read` gives them.
fn words(n: u32, read: impl FnOnce(&mut [u8])) -> Vec<u16> {
    let mut b = alloc::vec![0; n as usize];
    read(&mut b);
    let two = b.as_chunks().0.iter();
    two.map(|&w| u16::from_le_bytes(w)).collect()
}

/// A picture's texels in the chip's order, its sides powers of two.
fn twiddled(bits: [u32; 2], texel: &dyn Fn(u32, u32) -> u16) -> Vec<u16> {
    let mut out = alloc::vec![0; 1 << (bits[0] + bits[1])];
    for y in 0..1 << bits[1] {
        for x in 0..1 << bits[0] {
            out[tex::twiddle_rect(x, y, bits[0], bits[1]) as usize] = texel(x, y);
        }
    }
    out
}

/// `0xAARRGGBB` in 16 bits, each part rounded.
fn pack(c: u32, format: u32) -> u16 {
    let part = |down: u32, bits: u32| {
        let most = (1 << bits) - 1;
        ((c >> down & 255) * most + 127) / 255
    };
    (match format {
        tex::RGB565 => part(16, 5) << 11 | part(8, 6) << 5 | part(0, 5),
        tex::ARGB1555 => part(24, 1) << 15 | part(16, 5) << 10 | part(8, 5) << 5 | part(0, 5),
        _ => part(24, 4) << 12 | part(16, 4) << 8 | part(8, 4) << 4 | part(0, 4),
    }) as u16
}

/// [`pack`]'s other way.
fn unpacked(v: u16, format: u32) -> u32 {
    let part = |down: u32, bits: u32| {
        let most = (1 << bits) - 1;
        ((u32::from(v) >> down & most) * 255 + most / 2) / most
    };
    let of = |a: u32, r: u32, g: u32, b: u32| a << 24 | r << 16 | g << 8 | b;
    match format {
        tex::RGB565 => of(255, part(11, 5), part(5, 6), part(0, 5)),
        tex::ARGB1555 => of(part(15, 1), part(10, 5), part(5, 5), part(0, 5)),
        _ => of(part(12, 4), part(8, 4), part(4, 4), part(0, 4)),
    }
}

/// How a program's texels are written: bytes each, or none for a kind GL
/// doesn't have.
#[must_use]
pub const fn texel_bytes(format: u32, kind: u32) -> Option<u32> {
    Some(match (format, kind) {
        (RGB, US_565) | (RGBA, US_4444 | US_5551) => 2,
        (ALPHA | LUMINANCE, UNSIGNED_BYTE) => 1,
        (LUMINANCE_ALPHA, UNSIGNED_BYTE) => 2,
        (RGB, UNSIGNED_BYTE) => 3,
        (RGBA, UNSIGNED_BYTE) => 4,
        _ => return None,
    })
}

/// The texel in `b` as `0xAARRGGBB`.
#[must_use]
pub fn texel(b: &[u8], format: u32, kind: u32) -> u32 {
    let word = || u32::from(b[0]) | u32::from(b[1]) << 8;
    let part = |v: u32, down: u32, bits: u32| {
        let most = (1 << bits) - 1;
        ((v >> down & most) * 255 + most / 2) / most
    };
    let of = |a: u32, r: u32, g: u32, b: u32| a << 24 | r << 16 | g << 8 | b;
    let at = |k: usize| u32::from(b[k]);
    match (format, kind) {
        (_, US_565) => {
            let v = word();
            of(255, part(v, 11, 5), part(v, 5, 6), part(v, 0, 5))
        }
        (_, US_4444) => {
            let v = word();
            of(part(v, 0, 4), part(v, 12, 4), part(v, 8, 4), part(v, 4, 4))
        }
        (_, US_5551) => {
            let v = word();
            of(part(v, 0, 1), part(v, 11, 5), part(v, 6, 5), part(v, 1, 5))
        }
        // (the corner's colour is multiplied by it: white leaves that be)
        (ALPHA, _) => of(at(0), 255, 255, 255),
        (LUMINANCE, _) => of(255, at(0), at(0), at(0)),
        (LUMINANCE_ALPHA, _) => of(at(1), at(0), at(0), at(0)),
        (RGB, _) => of(255, at(0), at(1), at(2)),
        _ => of(at(3), at(0), at(1), at(2)),
    }
}

/// A palette's kind (`GL_PALETTE4_RGB8_OES` and on): whether a texel is a
/// whole byte, and the format and type of its colours.
#[must_use]
pub const fn palette(format: u32) -> Option<(bool, (u32, u32))> {
    if format < 0x8B90 || format > 0x8B99 {
        return None;
    }
    let k = format - 0x8B90;
    let colours = match k % 5 {
        0 => (RGB, UNSIGNED_BYTE),
        1 => (RGBA, UNSIGNED_BYTE),
        2 => (RGB, US_565),
        3 => (RGBA, US_4444),
        _ => (RGBA, US_5551),
    };
    Some((k >= 5, colours))
}
