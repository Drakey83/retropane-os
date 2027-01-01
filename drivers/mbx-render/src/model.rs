//! A model of the 2D engine, enough for [`crate::Mbx2dRenderer`]: 32 bpp
//! fills, copies (any signed stride, 0 included) and blends with the blend
//! word `0x09100000`, using the arithmetic fitted to the X51v's results
//! (the fork's model, rp-v0.13.0: alpha weighed `a + (a >> 7)` of 256,
//! `(s × A + d × (256 − A)) >> 8`). Copies between 32 bpp and RGB565 as
//! measured: a 16-bit source widened by repeating each channel's top bits
//! (2026-10-17), a 16-bit destination given each channel's top bits,
//! truncated (`rp-mbx-blend` B7, 2026-10-21). Anything else panics, so a
//! test sees the renderer ask for something the model (and the device runs
//! so far) doesn't cover.

extern crate std;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::vec::Vec;

use rp_drv_blit2d::{MBX, PORT, PORT_SIZE, reg};
use rp_hal_api::RegisterBus;

use crate::LocalMem;

/// 2700G local memory, shared by the model and the renderer.
pub type Shared = Rc<RefCell<Vec<u8>>>;

/// 16 MiB of zeroed local memory.
#[must_use]
pub fn memory() -> Shared {
    Rc::new(RefCell::new(std::vec![0; 16 << 20]))
}

/// The renderer's view of [`Shared`] memory.
pub struct Mem(pub Shared);

impl LocalMem for Mem {
    fn store(&mut self, at: usize, words: &[u32]) {
        let mut m = self.0.borrow_mut();
        for (k, w) in words.iter().enumerate() {
            m[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn load(&self, at: usize) -> Option<u32> {
        let m = self.0.borrow();
        Some(u32::from_le_bytes(m.get(at..at + 4)?.try_into().ok()?))
    }

    fn sync(&mut self) {}
}

#[derive(Default)]
enum Want {
    #[default]
    Command,
    DestAddr,
    SrcAddr,
    Blend,
    Key(u8),
    Colour,
    Xy0,
    Xy1,
}

/// The register window: the command window runs the model, other
/// registers just hold what was written.
pub struct Bus {
    mem: Shared,
    regs: BTreeMap<usize, u32>,
    want: Want,
    dest: (u32, u32),
    src: (u32, u32),
    origin: u32,
    /// The scale word's 32nds a destination pixel, across and down.
    scale: (u32, u32),
    blend: u32,
    op: u32,
    colour: u32,
    xy0: u32,
    /// Commands run (fills, copies, blends; fences included).
    pub ops: u32,
    /// Status reads still to report the FIFO full (a slow engine).
    pub full_reads: u32,
    /// Status bits the engine has set (the job end's) and nobody cleared.
    pub status: u32,
    /// Job ends that raised the interrupt line.
    pub edges: u32,
    /// A moving scan: `DVLNUM` advances this many lines a read (0: the
    /// scan always in the blanking, on line 642 or 643).
    pub scan_step: u32,
    line: u32,
    /// The scan line each `GSCADR` write fell on.
    pub flip_lines: Vec<u32>,
    /// A busy engine: command words are queued, not run, until
    /// [`Self::run_held`] (the X51v's engine is still working when the
    /// CPU first polls a frame's fence; the model otherwise finishes at
    /// once and hides a caller that waits wrongly: R395, run today-0013).
    pub hold: bool,
    held: Vec<u32>,
    /// Blends as the emulator does ([`Self::emulator`]).
    one_sum: bool,
}

impl Bus {
    /// A window over `mem`.
    #[must_use]
    pub fn new(mem: Shared) -> Self {
        Self {
            mem,
            regs: BTreeMap::new(),
            want: Want::Command,
            dest: (0, 0),
            src: (0, 0),
            origin: 0,
            scale: (32, 32),
            blend: 0,
            op: 0,
            colour: 0,
            xy0: 0,
            ops: 0,
            full_reads: 0,
            status: 0,
            edges: 0,
            scan_step: 0,
            line: 0,
            flip_lines: Vec::new(),
            hold: false,
            held: Vec::new(),
            one_sum: false,
        }
    }

    /// The engine as the emulator has it (rp-v0.55.0), for the pictures its
    /// screens are held to, pixel for pixel: a blend's two products cut
    /// once, after their sum, not each as the X51v does (R135). Goes when
    /// the fork blends by the X51v's rule (R1117).
    #[must_use]
    pub fn emulator(mem: Shared) -> Self {
        Self {
            one_sum: true,
            ..Self::new(mem)
        }
    }

    /// `s` blended onto `d` under the blend word set.
    fn mix(&self, s: u32, d: u32) -> u32 {
        if !self.one_sum {
            return blend(self.blend, s, d);
        }
        let a = s >> 24;
        let (fs, fd) = (factor(self.blend >> 20, a), factor(self.blend >> 24, a));
        let ch = |sh: u32| ((((s >> sh) & 0xFF) * fs + ((d >> sh) & 0xFF) * fd) >> 8).min(255);
        0xFF00_0000 | ch(16) << 16 | ch(8) << 8 | ch(0)
    }

    /// The scan line now, without moving the scan.
    #[must_use]
    pub const fn scan_line(&self) -> u32 {
        self.line
    }

    /// The display takes a posted register list, as the X51v does at line
    /// 643 (runs blend-0011 and -0012): its pairs written in order, the
    /// valid bit cleared.
    pub fn take_list(&mut self) {
        use rp_drv_mbx_display::reglist;
        let word = self.reg(reglist::DLLCTRL);
        if word & 1 << 23 == 0 {
            return;
        }
        self.regs.insert(reglist::DLLCTRL, word & !(1 << 23));
        let at = (word & 0x7F_FFFF) as usize * 16;
        for k in 0..(word >> 24) as usize {
            let p = at + k * reglist::PAIR_BYTES;
            let (off, data) = {
                let m = self.mem.borrow();
                let w = |p: usize| u32::from_le_bytes([m[p], m[p + 1], m[p + 2], m[p + 3]]);
                (w(p) as usize, w(p + 4))
            };
            if off == rp_drv_mbx_display::reg::GSCADR {
                self.flip_lines.push(643);
            }
            self.regs.insert(off, data);
        }
    }

    /// Runs the command words held while [`Self::hold`] was set (the
    /// engine catching up), and stops holding.
    pub fn run_held(&mut self) {
        self.hold = false;
        for w in core::mem::take(&mut self.held) {
            self.command(w);
        }
    }

    /// A register's last written value.
    #[must_use]
    pub fn reg(&self, off: usize) -> u32 {
        self.regs.get(&off).copied().unwrap_or(0)
    }

    fn command(&mut self, w: u32) {
        self.want = match core::mem::take(&mut self.want) {
            Want::Command => match w >> 28 {
                0x2 if w == 0x2000_0004 => Want::Blend,
                0x2 if w == 0x2000_0001 => Want::Key(2),
                0x3 => {
                    self.origin = w;
                    Want::Command
                }
                // The scale word (rp-mbx-blend B9): 32nds of a source pixel
                // a destination pixel, each way.
                0x6 => {
                    self.scale = ((w >> 18) & 0x3FF, (w >> 4) & 0x3FF);
                    Want::Command
                }
                0x7 => Want::Command,
                // the job-end mark: status bit 10, and the line's edge if
                // nothing enabled holds it already (night-2700g-line, L2)
                0xF if w == rp_drv_blit2d::JOB_END => {
                    let end = rp_drv_blit2d::STATUS_JOB_END;
                    let en = self.reg(MBX + reg::ENABLE);
                    let up = en & (1 << 15) != 0 && self.reg(0x018) & 0x8004 == 0x8004;
                    if up && en & end != 0 && self.status & en & 0x7FFF == 0 {
                        self.edges += 1;
                    }
                    self.status |= end;
                    Want::Command
                }
                0x8 => {
                    self.op = w;
                    if w & (1 << 16) != 0 {
                        Want::Xy0
                    } else {
                        Want::Colour
                    }
                }
                0x9 => {
                    self.src.0 = w;
                    Want::SrcAddr
                }
                0xA => {
                    self.dest.0 = w;
                    Want::DestAddr
                }
                _ => panic!("model: command 0x{w:08x}"),
            },
            Want::DestAddr => {
                self.dest.1 = w & 0x03FF_FFFC;
                Want::Command
            }
            Want::SrcAddr => {
                self.src.1 = w & 0x03FF_FFFC;
                Want::Command
            }
            Want::Blend => {
                self.blend = w;
                Want::Command
            }
            Want::Key(n) => {
                assert!(n != 2 || w == 0, "model: colour keys");
                if n > 1 {
                    Want::Key(n - 1)
                } else {
                    Want::Command
                }
            }
            Want::Colour => {
                self.colour = w;
                Want::Xy0
            }
            Want::Xy0 => {
                self.xy0 = w;
                Want::Xy1
            }
            Want::Xy1 => {
                self.run(w);
                Want::Command
            }
        };
    }

    fn run(&mut self, xy1: u32) {
        self.ops += 1;
        let stride = |s: u32| -> i64 {
            let v = i64::from(s & 0x7FFF);
            if v & 0x4000 != 0 { v - 0x8000 } else { v }
        };
        let fmt = |s: u32| (s >> 15) & 0x1F;
        let (dfmt, sfmt) = (fmt(self.dest.0), fmt(self.src.0));
        assert!(
            dfmt == BPP32 || dfmt == RGB565,
            "model: 32 bpp and RGB565 destinations only"
        );
        let dpx = if dfmt == BPP32 { 4 } else { 2 };
        let (x0, y0) = (
            i64::from((self.xy0 >> 16) & 0x1FFF),
            i64::from(self.xy0 & 0x1FFF),
        );
        let (x1, y1) = (i64::from((xy1 >> 16) & 0x1FFF), i64::from(xy1 & 0x1FFF));
        let (ds, da) = (stride(self.dest.0), i64::from(self.dest.1));
        let rop = self.op & 0xFFFF;
        let blended = self.op & (1 << 17) != 0;
        let mut m = self.mem.borrow_mut();
        // A pixel as 8-bit xRGB, whatever the surface's format.
        let rd = |m: &Vec<u8>, at: i64, f: u32| -> u32 {
            let at = usize::try_from(at).expect("model: address below 0");
            if f == RGB565 {
                widen(u16::from_le_bytes([m[at], m[at + 1]]))
            } else {
                u32::from_le_bytes(m[at..at + 4].try_into().expect("4 bytes"))
            }
        };
        let (sx, sy) = (
            i64::from((self.origin >> 14) & 0x1FFF),
            i64::from(self.origin & 0x3FFF),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let d_at = da + y * ds + x * dpx;
                let v = match (rop, blended) {
                    (0xF0F0, false) => {
                        assert_eq!(dfmt, BPP32, "model: 32 bpp fills only");
                        self.colour
                    }
                    // 4 bpp coverage (code 5): the colour word through a
                    // pixel's four bits, widened to eight by repeating
                    // them, the first pixel in a byte's high half
                    // (rp-mbx-blend B1 on the X51v; the emulator's model).
                    (0xCCCC, true) if sfmt == COVERAGE4 => {
                        let i = sx + x - x0;
                        let at = i64::from(self.src.1) + (sy + y - y0) * stride(self.src.0) + i / 2;
                        let byte =
                            u32::from(m[usize::try_from(at).expect("model: address below 0")]);
                        let n = if i & 1 == 0 { byte >> 4 } else { byte & 15 };
                        let s = (n * 17) << 24 | (self.colour & 0x00FF_FFFF);
                        self.mix(s, rd(&m, d_at, dfmt))
                    }
                    (0xCCCC, b) => {
                        assert!(
                            sfmt == BPP32 || sfmt == RGB565,
                            "model: 32 bpp and RGB565 sources only"
                        );
                        let spx = if sfmt == BPP32 { 4 } else { 2 };
                        // Nearest pixel through the scale word (1:1 at 32).
                        let (kx, ky) = (i64::from(self.scale.0), i64::from(self.scale.1));
                        let s_at = i64::from(self.src.1)
                            + (sy + (((y - y0) * ky) >> 5)) * stride(self.src.0)
                            + (sx + (((x - x0) * kx) >> 5)) * spx;
                        let s = rd(&m, s_at, sfmt);
                        if b {
                            self.mix(s, rd(&m, d_at, dfmt))
                        } else {
                            s
                        }
                    }
                    _ => panic!("model: operation 0x{:08x}", self.op),
                };
                let at = usize::try_from(d_at).expect("model: address below 0");
                if dfmt == RGB565 {
                    m[at..at + 2].copy_from_slice(&narrow(v).to_le_bytes());
                } else {
                    m[at..at + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
    }
}

/// The surface format fields (bits 19-15 of a surface word).
const BPP32: u32 = 0xC;
const RGB565: u32 = 0xA;
const COVERAGE4: u32 = 0x5;

/// An RGB565 pixel as the engine reads it: each channel widened to 8 bits
/// by repeating its top bits (measured 2026-10-17, 64 of 64 pixels).
#[must_use]
pub fn widen(p: u16) -> u32 {
    let p = u32::from(p);
    let (r, g, b) = (p >> 11, (p >> 5) & 0x3F, p & 0x1F);
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

/// An 8-bit xRGB pixel written to RGB565: each channel's top bits
/// (truncated: `rp-mbx-blend` B7a, 256 of 256 levels a channel).
#[must_use]
pub fn narrow(v: u32) -> u16 {
    ((v >> 8) & 0xF800 | (v >> 5) & 0x07E0 | (v >> 3) & 0x001F) as u16
}

/// The engine's "over" (blend word `0x09100000`) on 8-bit channels.
#[must_use]
pub fn over(s: u32, d: u32) -> u32 {
    blend(0x0910_0000, s, d)
}

/// A blend factor code (blend word bits 23-20 for the source, 27-24 for the
/// destination) as measured: 0 one, 1 and 3 A, 2 and 4-8 zero, 9 and 11
/// 1 - A, 10 and 12-15 one; A weighed `a + (a >> 7)` of 256.
fn factor(code: u32, a: u32) -> u32 {
    let k = a + (a >> 7);
    match code & 0xF {
        0 | 10 | 12..=15 => 256,
        1 | 3 => k,
        9 | 11 => 256 - k,
        _ => 0,
    }
}

/// The emulator's rule in place of the X51v's: one cut, after the sum (its
/// fork hasn't R135's yet). Only a check that holds a picture against the
/// emulator's screen sets it, never LegacySync.
pub static EMULATORS: AtomicBool = AtomicBool::new(false);

/// The engine's blend of `s` onto `d` under blend word `word`, 8-bit
/// channels, saturating. **Each product is cut to 8 bits before the sum**
/// (R135: run night-2700g-line on the X51v, 2026-12-25, 786,432 channels
/// over every alpha, 0 wrong; one cut after the sum, as this model had it,
/// was a level high in 384,865). The alpha byte of "over" is the source's
/// alpha plus the destination's cut product: 255 over an opaque picture up
/// to alpha 127, 254 from 128 to 254 (all 256 alphas); under another word
/// it isn't measured and is left opaque.
#[must_use]
pub fn blend(word: u32, s: u32, d: u32) -> u32 {
    let a = s >> 24;
    let (fs, fd) = (factor(word >> 20, a), factor(word >> 24, a));
    let cut = |v: u32, sh: u32, f: u32| (((v >> sh) & 0xFF) * f) >> 8;
    let ch = |sh: u32| {
        if EMULATORS.load(Ordering::Relaxed) {
            return ((((s >> sh) & 0xFF) * fs + ((d >> sh) & 0xFF) * fd) >> 8).min(255);
        }
        (cut(s, sh, fs) + cut(d, sh, fd)).min(255)
    };
    let alpha = if word == 0x0910_0000 {
        (a + cut(d, 24, fd)).min(255)
    } else {
        255
    };
    alpha << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

impl RegisterBus for Bus {
    fn read32(&mut self, offset: usize) -> u32 {
        if offset == MBX + reg::STATUS {
            if self.full_reads > 0 {
                self.full_reads -= 1;
                return 0x00FF_0000 | 1 << 30; // 511 words used: no room
            }
            return self.status;
        }
        if offset == rp_drv_mbx_display::reg::DVLNUM {
            if self.scan_step == 0 {
                // whichever is waited for: the place's lines or the flip's
                self.line = if self.line == 642 { 643 } else { 642 };
                return self.line;
            }
            let was = self.line;
            self.line = (self.line + self.scan_step) % 645;
            if was < 643 && (self.line >= 643 || self.line < was) {
                self.take_list();
            }
            return self.line;
        }
        if offset == rp_drv_mbx_display::reg::DINTRS {
            // The end of a frame's active lines has always just passed.
            return self.reg(offset) | rp_drv_mbx_display::event::VEVENT0;
        }
        self.reg(offset)
    }

    fn write32(&mut self, offset: usize, value: u32) {
        if offset == rp_drv_mbx_display::reg::GSCADR {
            self.flip_lines.push(self.line);
        }
        if offset == MBX + reg::CLEAR {
            self.status &= !value;
        }
        if (PORT..PORT + PORT_SIZE).contains(&offset) {
            if self.hold {
                self.held.push(value);
            } else {
                self.command(value);
            }
        } else {
            self.regs.insert(offset, value);
        }
    }
}
