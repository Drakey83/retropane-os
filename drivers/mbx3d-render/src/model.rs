//! A model of the 2700G's MBX 3D core, as measured on the X51v (`rp-mbx3d`
//! versions 3-23, ADR-0024/0026), for host tests: it reads the region
//! array, object lists and objects from memory exactly where the start
//! table says, and renders each listed tile into the target.
//!
//! Modelled (measured): 8 x 16 tiles written whole, uncovered pixels white;
//! unlisted tiles untouched; the target `0x65C` at any pixel offset with
//! the stride `0x660`; the flat (17-word) and textured (26-word) one-
//! triangle objects behind strip pointers `0x40800000` / `0x41000000`, and
//! the flat (22-word) four-corner object behind `0x60A00000` (test G2: one
//! drew exactly what its two triangles draw); flat
//! shading from the first vertex, Gouraud with TSP bit 22; twiddled point-
//! sampled textures in the four decoded formats, wrap/mirror/clamp from
//! TEX0 bits 31-28; blending with TSP bit 13 and the factors in bits 31-26
//! (each term `value x factor >> 8`, alpha factor `a` and `256 - a`: fits
//! the device's `0xBF7F007F` and `0xBF770087` exactly); depth compare and
//! write in TSP bits 11-9 and 7 (a tile's depth undefined until written
//! while `0x6DC` bit 0 is clear: run 1), larger z nearer ("greater", "greater or
//! equal", "always"; "less" and "less or equal" never passed, even where
//! they should have: kept as measured), each tile starting at `0x6DC`; render done (status bit 2) after ~16 us + 5.2 us a tile; the
//! parameter memory manager ready (bit 6) 164 us after `0x838`, only with
//! the 3D clock on; TSP bits 16 and 19 hang the core until a reset.
//!
//! Assumed (not measured; listed in docs/hw/emulator.md): pixel centres at
//! +0.5 with a top-left fill rule (each pixel of a shared edge drawn once);
//! Gouraud and modulate rounding; the textured four-corner object (33
//! words behind `0x61200000`, Dell's display driver's rectangle, not yet
//! drawn by our code on the device) drawn as its strip's two triangles,
//! as the flat one measured; 5/6-bit texel channels widened by
//! repeating their top bits; both windings drawn; `0x654`/`0x658` not
//! clipping; the core's state kept across the 3D clock off is measured
//! (T9). Anything else in the words panics, so a test sees the
//! renderer ask for something no device run has shown.

extern crate std;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::vec::Vec;

use rp_drv_blit2d::{MBX, reg};
use rp_drv_mbx_display::clock::MBXCLK;
use rp_drv_mbx3d::{self as m3, tex};
use rp_hal_api::RegisterBus;

use crate::{Clock, LocalMem, predict_us, quad_cost};

/// 2700G local memory, shared by the model and the renderer.
pub type Shared = Rc<RefCell<Vec<u8>>>;

/// 16 MiB of zeroed local memory.
#[must_use]
pub fn memory() -> Shared {
    Rc::new(RefCell::new(std::vec![0; 16 << 20]))
}

/// The renderer's view of [`Shared`] memory; counts the words stored.
pub struct Mem(pub Shared, pub u32);

impl Mem {
    /// A view of `m`.
    #[must_use]
    pub fn new(m: Shared) -> Self {
        Self(m, 0)
    }

    /// The 32-bit pixel at `(x, y)` of a picture at `at`, `stride` bytes a
    /// line.
    #[must_use]
    pub fn px(&self, at: u32, stride: u32, x: u32, y: u32) -> u32 {
        self.load((at + y * stride + 4 * x) as usize)
            .unwrap_or(0xDEAD_BEEF)
    }

    /// Fills a `w` x `h` rectangle of a picture with `c` (as the 2D engine
    /// would).
    pub fn fill(&mut self, at: u32, stride: u32, (x, y, w, h): (u32, u32, u32, u32), c: u32) {
        let mut m = self.0.borrow_mut();
        for yy in y..y + h {
            for xx in x..x + w {
                let a = (at + yy * stride + 4 * xx) as usize;
                m[a..a + 4].copy_from_slice(&c.to_le_bytes());
            }
        }
    }
}

impl LocalMem for Mem {
    fn store(&mut self, at: usize, words: &[u32]) {
        let mut m = self.0.borrow_mut();
        for (k, w) in words.iter().enumerate() {
            m[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.1 += words.len() as u32;
    }

    fn load(&self, at: usize) -> Option<u32> {
        let m = self.0.borrow();
        Some(u32::from_le_bytes(m.get(at..at + 4)?.try_into().ok()?))
    }

    fn sync(&mut self) {}
}

/// A clock that moves only when waited on or told to.
#[derive(Clone, Default)]
pub struct SimClock(pub Rc<Cell<u32>>);

impl SimClock {
    /// Moves time on by `us`.
    pub fn advance(&self, us: u32) {
        self.0.set(self.0.get().wrapping_add(us));
    }

    /// Moves time to `t`.
    pub fn set(&self, t: u32) {
        self.0.set(t);
    }
}

impl Clock for SimClock {
    fn now_us(&mut self) -> u32 {
        self.0.get()
    }

    fn delay_us(&mut self, us: u32) {
        self.advance(us);
    }
}

/// The register window with the 3D core behind it.
pub struct Gpu {
    mem: Shared,
    now: Rc<Cell<u32>>,
    regs: BTreeMap<usize, u32>,
    status: u32,
    done_at: Option<u32>,
    ready_at: Option<u32>,
    pm_set: bool,
    hung: bool,
    /// Every write, in order.
    pub writes: Vec<(usize, u32)>,
    /// Status reads.
    pub status_reads: u32,
    /// The next render hangs (as TSP bit 16 did on the device).
    pub hang_next: bool,
    /// The hang outlasts a core reset unless the 3D clock went off after
    /// it (a two-unit hang on the TA path, audit C53, rp-glesfeat M2).
    pub hang_needs_clock: bool,
    /// The 3D clock went off since the core hung.
    clock_cycled: bool,
    /// Renders started.
    pub renders: u32,
    /// Tiles the last render covered.
    pub tiles: u32,
    /// Render-done edges on the interrupt line (GPIO85), counted when a
    /// status read or clear notices the render finished.
    pub irqs: u32,
    /// A render's time against [`predict_us`]'s, x 256 (256: as predicted;
    /// 128: a core twice as fast, as at divide 1).
    pub time_q8: u32,
}

const RENDER_DONE: u32 = m3::RENDER_DONE;
const PM_READY: u32 = m3::PM_READY;

impl Gpu {
    /// A core over `mem`, on the clock `clock`; `MBXCLK` as Windows Mobile
    /// leaves it (2D only).
    #[must_use]
    pub fn new(mem: Shared, clock: &SimClock) -> Self {
        let mut regs = BTreeMap::new();
        regs.insert(MBXCLK, 0x5);
        Self {
            mem,
            now: clock.0.clone(),
            regs,
            status: 0,
            done_at: None,
            ready_at: None,
            pm_set: false,
            hung: false,
            writes: Vec::new(),
            status_reads: 0,
            hang_next: false,
            hang_needs_clock: false,
            clock_cycled: false,
            renders: 0,
            tiles: 0,
            irqs: 0,
            time_q8: 256,
        }
    }

    /// An MBX register's last written value.
    #[must_use]
    pub fn reg(&self, off: usize) -> u32 {
        self.regs.get(&(MBX + off)).copied().unwrap_or(0)
    }

    /// Whether the core is hung (until a reset).
    #[must_use]
    pub fn hung(&self) -> bool {
        self.hung
    }

    fn passed(&self, t: u32) -> bool {
        self.now.get().wrapping_sub(t) < 1 << 31
    }

    fn tick(&mut self) {
        if self.done_at.is_some_and(|t| self.passed(t)) {
            self.done_at = None;
            self.status |= RENDER_DONE;
            // An edge on GPIO85 with the MBX core's master and render-done
            // enables and MINTENABLE's master and MBX bits (version 24).
            let both = 0x8000 | RENDER_DONE;
            let en = self.regs.get(&(MBX + reg::ENABLE)).copied().unwrap_or(0);
            let mint = self.regs.get(&crate::MINTENABLE).copied().unwrap_or(0);
            if en & both == both && mint & 0x8004 == 0x8004 {
                self.irqs += 1;
            }
        }
        if self.ready_at.is_some_and(|t| self.passed(t)) {
            self.ready_at = None;
            self.status |= PM_READY;
        }
    }

    fn clock_3d(&self) -> bool {
        self.regs.get(&MBXCLK).is_some_and(|&v| v & 3 == 2)
    }

    fn word(m: &[u8], a: u32) -> u32 {
        let a = a as usize;
        u32::from_le_bytes(m[a..a + 4].try_into().expect("4 bytes"))
    }

    /// Renders the region array: returns the tiles rendered and the
    /// objects drawn beyond the first in each (stops early if an object
    /// hangs the core).
    fn render(&mut self) -> (u32, u32) {
        let mem = self.mem.clone();
        let mut m = mem.borrow_mut();
        let regions = self.reg(0x608) & m3::ADDR_MASK;
        let params = self.reg(0x60C);
        let target = self.reg(0x65C);
        let stride = self.reg(0x660) * 4;
        // Bit 0 clear: the tiles' depth isn't cleared (`rp-mbx3d-api` run 1:
        // "greater" failed wherever nothing had written depth), so it starts
        // undefined: no compare passes but "always".
        let r6dc = self.reg(0x6DC);
        let clear_z = if r6dc & 1 != 0 {
            f64::from(f32::from_bits(r6dc & !1))
        } else {
            f64::NAN
        };
        let mut quads = 0u32;
        let mut n = 0;
        for k in 0..128 * 128 {
            let w0 = Self::word(&m, regions + 8 * k);
            let mut list = Self::word(&m, regions + 8 * k + 4) & m3::ADDR_MASK;
            if w0 & REGION_EMPTY != 0 {
                // The tile accelerator's empty tile (`rp-tabench` run 4:
                // "tiles without a quad left untouched"): not rendered.
                if w0 & m3::LAST_REGION != 0 {
                    return (n, quads / 2);
                }
                continue;
            }
            let (tx, ty) = (w0 & 127, (w0 >> 8) & 127);
            let mut tile = Tile {
                x: tx * m3::TILE_W,
                y: ty * m3::TILE_H,
                c: [0xFFFF_FFFF; 128],
                z: [clear_z; 128],
            };
            let mut objects = 0u32;
            for _ in 0..LIST_MAX {
                let p = Self::word(&m, list);
                list += 4;
                if p >> 28 == 0xF {
                    break;
                }
                if p >> 28 == 0xE {
                    // The TA's 16-word blocks link on in word 15 (Dell's
                    // captured frame, `local/g7-dell-frame.bin`).
                    list = p & m3::ADDR_MASK;
                    continue;
                }
                let at = params + (p & 0x001F_FFFF) * 4;
                let mask = (p >> 25) & 0x3F;
                let corners = ((p >> 21) & 3) as usize + 3;
                assert!(
                    p & m3::LAST_REGION == 0 && mask != 0 && mask & ((1 << (8 - corners)) - 1) == 0,
                    "strip pointer {p:#010x} never measured"
                );
                let o = match (p >> 23) & 3 {
                    1 => Obj::flat(&m, at, corners, mask),
                    2 => Obj::textured(&m, at, corners, mask),
                    // A two-unit object (the TA's, `rp-glesfeat` M): the
                    // hang a reset alone keeps (C53, M2).
                    3 => {
                        self.hung = true;
                        self.hang_needs_clock = true;
                        self.clock_cycled = false;
                        return (n, 0);
                    }
                    _ => panic!(
                        "strip pointer {p:#010x}: the GLES clear's colourless object (class 0) drew nothing on the X51v (audit C80)"
                    ),
                };
                // TEX1 bit 30 without bit 29 (mipmap "linear", no levels)
                // hung the core too (version 24).
                let mip_hang = o.tex.is_some_and(|t| t[1] & 0x6000_0000 == 0x4000_0000);
                if o.tsp & (1 << 16 | 1 << 19) != 0 || mip_hang {
                    // TSP bits 16 and 19 hung the device's core.
                    self.hung = true;
                    return (n, 0);
                }
                o.draw(&m, &mut tile);
                // Time: every object but the tile's first (the
                // background), each half a quad (run 2's fit); a
                // four-corner object as its two triangles (assumed: its
                // time on the core is to measure).
                if objects > 0 {
                    // 1:1 assumed: the model doesn't keep the quad's scale.
                    let c = quad_cost(o.tex.is_some().then_some(16), o.tsp & m3::TSP_BLEND != 0);
                    quads += c * o.mask.count_ones();
                }
                objects += 1;
            }
            // The target's format (`0x650`, version 26 and `rp-gpubench`
            // runs P and P2): bits 2-0 the layout, 0 RGB555 with the top
            // bit 0, 1 RGB565, 2 and 7 ARGB4444, 3 ARGB1555 with the top
            // bit 1 whatever the alpha, 4 packed 24-bit (blue first), 5
            // xRGB8888 with the top byte 0, 6 ARGB8888; channels truncated,
            // or with bit 3 on a 16-bit layout dithered by run P2's 4 x 4
            // matrix (alpha not dithered: P2's alpha was exact).
            let format = self.reg(0x650) & 7;
            let dither = self.reg(0x650) & 8 != 0;
            // `0x644` bit 0 / bit 1 (run T): the write-out halves the rows /
            // the columns, each pixel the average of the two (both: of
            // four) rendered ones; an odd sum truncated (assumed).
            let (bx, by) = ((self.reg(0x644) >> 1) & 1, self.reg(0x644) & 1);
            for py in 0..m3::TILE_H >> by {
                for px in 0..m3::TILE_W >> bx {
                    let mut sum = [0u32; 4];
                    for j in 0..1 << by {
                        for i in 0..1 << bx {
                            let v =
                                tile.c[(((py << by) + j) * m3::TILE_W + (px << bx) + i) as usize];
                            for (k, s) in sum.iter_mut().enumerate() {
                                *s += (v >> (8 * k)) & 0xFF;
                            }
                        }
                    }
                    let n = bx + by;
                    let c = (0..4).fold(0, |c, k| c | (sum[k] >> n) << (8 * k));
                    let x = (tile.x >> bx) + px;
                    let y = (tile.y >> by) + py;
                    let row = target + y * stride;
                    let t = dither.then(|| DITHER[(y % 4 * 4 + x % 4) as usize]);
                    let ch = |v: u32, bits: u32| channel(v & 0xFF, bits, t);
                    let (r, g, b) = (c >> 16, c >> 8, c);
                    match format {
                        0..=3 | 7 => {
                            let v = match format {
                                0 => ch(r, 5) << 10 | ch(g, 5) << 5 | ch(b, 5),
                                1 => ch(r, 5) << 11 | ch(g, 6) << 5 | ch(b, 5),
                                3 => 1 << 15 | ch(r, 5) << 10 | ch(g, 5) << 5 | ch(b, 5),
                                _ => (c >> 28) << 12 | ch(r, 4) << 8 | ch(g, 4) << 4 | ch(b, 4),
                            };
                            let a = (row + 2 * x) as usize;
                            m[a..a + 2].copy_from_slice(&(v as u16).to_le_bytes());
                        }
                        4 => {
                            let a = (row + 3 * x) as usize;
                            m[a..a + 3].copy_from_slice(&c.to_le_bytes()[..3]);
                        }
                        _ => {
                            let v = if format == 5 { c & 0x00FF_FFFF } else { c };
                            let a = (row + 4 * x) as usize;
                            m[a..a + 4].copy_from_slice(&v.to_le_bytes());
                        }
                    }
                }
            }
            n += 1;
            if w0 & m3::LAST_REGION != 0 {
                return (n, quads / 2);
            }
        }
        panic!("region array without a last entry");
    }
}

/// Region header bit 25: the tile accelerator's empty tile.
const REGION_EMPTY: u32 = 1 << 25;
/// Words a tile's list may run to, its links followed.
const LIST_MAX: u32 = 16_384;

/// The 3D core's dither (`0x650` bit 3, `rp-gpubench` run P2 on the
/// X51v): a 4 x 4 ordered matrix from the target's first pixel, in
/// sixteenths of a step; 16 never rounds up.
pub const DITHER: [u32; 16] = [11, 3, 9, 1, 7, 15, 5, 13, 10, 2, 12, 4, 6, 14, 8, 16];

/// An 8-bit channel `v` to `bits`: truncated, or one step up where the
/// dropped fraction reaches threshold `t` (sixteenths of a step; run P2:
/// the 5- and 6-bit channels use the same matrix at their coarser steps),
/// never past the top.
fn channel(v: u32, bits: u32, t: Option<u32>) -> u32 {
    let lost = 8 - bits;
    let (q, frac) = (v >> lost, v & ((1 << lost) - 1));
    match t {
        Some(t) if frac * 16 >= t << lost && q < (1 << bits) - 1 => q + 1,
        _ => q,
    }
}

impl RegisterBus for Gpu {
    fn read32(&mut self, off: usize) -> u32 {
        if off == MBX + reg::STATUS {
            self.status_reads += 1;
            self.tick();
            return self.status;
        }
        self.regs.get(&off).copied().unwrap_or(0)
    }

    fn write32(&mut self, off: usize, v: u32) {
        self.writes.push((off, v));
        self.regs.insert(off, v);
        match off {
            o if o == MBX + reg::CLEAR => {
                self.tick();
                self.status &= !v;
            }
            o if o == MBX + reg::RESET && v == 0x111 => {
                self.status = 0;
                self.done_at = None;
                self.ready_at = None;
                self.pm_set = false;
                if !self.hang_needs_clock || self.clock_cycled {
                    self.hung = false;
                }
            }
            o if o == MBXCLK && v & 3 != 2 && self.hung => self.clock_cycled = true,
            o if o == MBX + 0x838 && v == 1 && self.clock_3d() => {
                self.pm_set = true;
                self.ready_at = Some(self.now.get().wrapping_add(164));
            }
            o if o == MBX + m3::START && v == 1 => {
                // Nothing happens without the clock and the memory manager
                // (version 1), or once hung (version 21).
                if !self.clock_3d() || !self.pm_set || self.hung {
                    return;
                }
                self.renders += 1;
                if core::mem::take(&mut self.hang_next) {
                    self.hung = true;
                    self.clock_cycled = false;
                    return;
                }
                let (n, quads) = self.render();
                self.tiles = n;
                if !self.hung {
                    let t = predict_us(n, quads) * self.time_q8 / 256;
                    self.done_at = Some(self.now.get().wrapping_add(t));
                }
            }
            _ => {}
        }
    }
}

struct Tile {
    x: u32,
    y: u32,
    c: [u32; 128],
    z: [f64; 128],
}

#[derive(Clone, Copy)]
struct V {
    x: f64,
    y: f64,
    z: f64,
    argb: u32,
    u: f64,
    v: f64,
    /// 1/w: u and v are corrected by it.
    rhw: f64,
}

/// u, v at screen weights `w`, corrected by each corner's 1/w as the X51v
/// draws (`rp-glesfeat` test P run 1, R289, 2026-11-16: 31 of 31 and 34 of
/// 36 probes the perspective-correct texel, none the affine one). With the
/// three 1/w equal (every object before R289 sent 1.0) the affine sum,
/// taken as such so those pictures stay bit for bit; a 1/w that isn't a
/// positive finite number falls back to it too (never measured). The QEMU
/// fork's `m3_tex_uv` is the same.
fn tex_uv(v: [V; 3], w: [f64; 3]) -> (f64, f64) {
    let r = w[0] * v[0].rhw + w[1] * v[1].rhw + w[2] * v[2].rhw;
    let flat = (v[0].rhw == v[1].rhw && v[1].rhw == v[2].rhw)
        || v.iter().any(|c| !c.rhw.is_finite() || c.rhw <= 0.0)
        || r == 0.0;
    if flat {
        return (
            w[0] * v[0].u + w[1] * v[1].u + w[2] * v[2].u,
            w[0] * v[0].v + w[1] * v[1].v + w[2] * v[2].v,
        );
    }
    (
        (w[0] * v[0].u * v[0].rhw + w[1] * v[1].u * v[1].rhw + w[2] * v[2].u * v[2].rhw) / r,
        (w[0] * v[0].v * v[0].rhw + w[1] * v[1].v * v[1].rhw + w[2] * v[2].v * v[2].rhw) / r,
    )
}

struct Obj {
    /// The second word: the alpha test (bits 31-29 and 28-21).
    isp: u32,
    tsp: u32,
    tex: Option<[u32; 3]>,
    /// The corners, in strip order; `n` of them (3 to 6).
    v: [V; 6],
    n: usize,
    /// The strip pointer's triangle mask (bit 5 the first triangle).
    mask: u32,
}

fn f(w: u32) -> f64 {
    f64::from(f32::from_bits(w))
}

impl Obj {
    /// A flat object of `n` corners: ISP, TSP, the x/y pairs, then z, 1/w
    /// and the colours, `n` words each (17 words for 3, 22 for 4).
    fn flat(m: &[u8], at: u32, n: usize, mask: u32) -> Self {
        let w = |k: u32| Gpu::word(m, at + 4 * k);
        let c = n as u32;
        let v = [0, 1, 2, 3, 4, 5].map(|k: u32| {
            let k = k.min(c - 1);
            V {
                x: f(w(2 + 2 * k)),
                y: f(w(3 + 2 * k)),
                z: f(w(2 + 2 * c + k)),
                rhw: f(w(2 + 3 * c + k)),
                argb: w(2 + 4 * c + k),
                u: 0.0,
                v: 0.0,
            }
        });
        Self {
            isp: w(0),
            tsp: w(1),
            tex: None,
            v,
            n,
            mask,
        }
    }

    /// A textured object of `n` corners: ISP, TEX0-2, TSP, the x/y pairs,
    /// z, 1/w (`n` words each), then colour, u, v a corner (26 words for 3,
    /// 33 for 4).
    fn textured(m: &[u8], at: u32, n: usize, mask: u32) -> Self {
        let w = |k: u32| Gpu::word(m, at + 4 * k);
        let c = n as u32;
        let v = [0, 1, 2, 3, 4, 5].map(|k: u32| {
            let k = k.min(c - 1);
            V {
                x: f(w(5 + 2 * k)),
                y: f(w(6 + 2 * k)),
                z: f(w(5 + 2 * c + k)),
                rhw: f(w(5 + 3 * c + k)),
                argb: w(5 + 4 * c + 3 * k),
                u: f(w(6 + 4 * c + 3 * k)),
                v: f(w(7 + 4 * c + 3 * k)),
            }
        });
        Self {
            isp: w(0),
            tsp: w(4),
            tex: Some([w(1), w(2), w(3)]),
            v,
            n,
            mask,
        }
    }

    /// Draws the triangles its mask holds into the tile, each the strip's
    /// corners `i, i+1, i+2`, odd ones `i, i+2, i+1` (the winding kept: a
    /// four-corner object `v0 v1 v2`, `v1 v3 v2`; which corner leads, and
    /// so the order the model sums in, is assumed: our two-triangle
    /// form's, `rp-mbx3d` versions 21-23).
    fn draw(&self, m: &[u8], t: &mut Tile) {
        let v = self.v;
        for i in 0..self.n - 2 {
            if self.mask & (0x20 >> i) != 0 {
                let odd = i & 1;
                self.triangle(m, t, [v[i], v[i + 1 + odd], v[i + 2 - odd]]);
            }
        }
    }

    fn triangle(&self, m: &[u8], t: &mut Tile, v: [V; 3]) {
        let e = |a: V, b: V, x: f64, y: f64| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
        let area = e(v[0], v[1], v[2].x, v[2].y);
        if area == 0.0 {
            return;
        }
        let s = area.signum();
        for py in 0..m3::TILE_H {
            for px in 0..m3::TILE_W {
                let (x, y) = (f64::from(t.x + px) + 0.5, f64::from(t.y + py) + 0.5);
                let mut w = [0.0; 3];
                let mut inside = true;
                for i in 0..3 {
                    let (a, b) = (v[(i + 1) % 3], v[(i + 2) % 3]);
                    let ei = e(a, b, x, y) * s;
                    // The edge as the normalised winding runs it.
                    let (dx, dy) = ((b.x - a.x) * s, (b.y - a.y) * s);
                    let tie = dy > 0.0 || (dy == 0.0 && dx < 0.0);
                    inside &= ei > 0.0 || (ei == 0.0 && tie);
                    w[i] = ei * s / area;
                }
                if !inside {
                    continue;
                }
                let k = (py * m3::TILE_W + px) as usize;
                let z = w[0] * v[0].z + w[1] * v[1].z + w[2] * v[2].z;
                // The depth test, TSP bits 11-9, in GL order (all eight
                // as their names: `rp-glesfeat` D, 2026-10-18).
                if !compare((self.tsp >> 9) & 7, z, t.z[k]) {
                    continue;
                }
                let mut src = if self.tsp & m3::TSP_GOURAUD != 0 {
                    let ch = |sh: u32| {
                        let c = (0..3)
                            .map(|i| w[i] * f64::from((v[i].argb >> sh) & 0xFF))
                            .sum::<f64>();
                        ((c + 0.5).floor().clamp(0.0, 255.0) as u32) << sh
                    };
                    ch(24) | ch(16) | ch(8) | ch(0)
                } else {
                    v[0].argb
                };
                if let Some(tw) = self.tex {
                    // Filtered textures sample at the pixel's corner, not
                    // its centre (version 24: the checker's ramp 0x3F,
                    // 0x7F, 0xBF fits only that).
                    let w = if tw[1] & tex::TEX1_LINEAR != 0 {
                        let (cx, cy) = (x - 0.5, y - 0.5);
                        [0, 1, 2].map(|i| {
                            let (a, b) = (v[(i + 1) % 3], v[(i + 2) % 3]);
                            e(a, b, cx, cy) / area
                        })
                    } else {
                        w
                    };
                    let (u, vv) = tex_uv(v, w);
                    // TEX2 bit 13 (Dell's opaque combine word) makes the
                    // texel's alpha 1 (version 23: texture alpha blended
                    // only with it clear; version 24: a 32-bit texel at
                    // alpha 0x80 and a black PVRTC block drew alpha 0xFF).
                    let level = mip_level(
                        tw,
                        |px, py| {
                            let w = [0, 1, 2].map(|i| {
                                let (a, b) = (v[(i + 1) % 3], v[(i + 2) % 3]);
                                e(a, b, px, py) / area
                            });
                            tex_uv(v, w)
                        },
                        x,
                        y,
                    );
                    let mut t = sample(m, tw, u, vv, level);
                    if tw[2] & (1 << 13) != 0 {
                        t |= 0xFF00_0000;
                    }
                    // TEX2 bits 31-28 0xD (Dell's display word and GLES's
                    // DECAL / REPLACE): the texel's colour, the corner's
                    // alpha (`rp-gpubench` CR1, 2026-12-04: dark corner
                    // colours left opaque pages bright, the reflections'
                    // corner alpha faded them); 0x8 (MODULATE) multiplies
                    // both.
                    src = if tw[2] >> 28 == 0xD {
                        (modulate(t, src) & 0xFF00_0000) | (t & 0x00FF_FFFF)
                    } else {
                        modulate(t, src)
                    };
                }
                // The alpha test (the second word; `rp-glesfeat` A): a
                // pixel that fails is neither drawn nor writes its depth.
                let alpha = f64::from(src >> 24);
                if !compare(self.isp >> 29, alpha, f64::from((self.isp >> 21) & 0xFF)) {
                    continue;
                }
                t.c[k] = blend(self.tsp, src, t.c[k]);
                if self.tsp & (1 << 7) == 0 {
                    t.z[k] = z;
                }
            }
        }
    }
}

/// The texture's colour at `(u, v)` (0 to 1 across it), ARGB8888: point
/// sampled, or bilinear with TEX1 bit 31 (version 24: weights from the
/// texel centres, each channel truncated).
fn sample(m: &[u8], tw: [u32; 3], u: f64, v: f64, level: u32) -> u32 {
    let tex0 = tw[0];
    let side_u = (8i64 << ((tex0 >> 24) & 15)) >> level;
    let side_v = (8i64 << ((tex0 >> 20) & 15)) >> level;
    let wrap = |i: i64, side: i64, mode: u32| match mode {
        tex::WRAP => i.rem_euclid(side),
        tex::MIRROR => {
            let p = i.rem_euclid(2 * side);
            if p >= side { 2 * side - 1 - p } else { p }
        }
        tex::CLAMP => i.clamp(0, side - 1),
        _ => panic!("address mode 3 broke sampling on the device"),
    };
    let (mu, mv) = (tex0 >> 30, (tex0 >> 28) & 3);
    let at = |x: i64, y: i64| {
        texel(
            m,
            tw,
            level,
            wrap(x, side_u, mu) as u32,
            wrap(y, side_v, mv) as u32,
        )
    };
    if tw[1] & tex::TEX1_LINEAR == 0 {
        let x = (u * side_u as f64).floor() as i64;
        let y = (v * side_v as f64).floor() as i64;
        return at(x, y);
    }
    let (tu, tv) = (u * side_u as f64 - 0.5, v * side_v as f64 - 0.5);
    let (x0, y0) = (tu.floor() as i64, tv.floor() as i64);
    let (fx, fy) = (tu - x0 as f64, tv - y0 as f64);
    let q = [
        at(x0, y0),
        at(x0 + 1, y0),
        at(x0, y0 + 1),
        at(x0 + 1, y0 + 1),
    ];
    (0..4)
        .map(|i| {
            let sh = 8 * i;
            let c = |k: usize| f64::from((q[k] >> sh) & 0xFF);
            let top = c(0) * (1.0 - fx) + c(1) * fx;
            let bottom = c(2) * (1.0 - fx) + c(3) * fx;
            ((top * (1.0 - fy) + bottom * fy).floor() as u32).min(255) << sh
        })
        .fold(0, |a, b| a | b)
}

/// The mip level a pixel at `(x, y)` samples: with TEX1 bits 30-29 = 1
/// (the nearest level), the one whose texels match the pixels (the larger
/// of the steps in texels across and down: `rp-mbx3d` version 25, a 64 x
/// 64 texture over 16 and 8 px drew levels 2 and 3), up to TEX0 bits 12-9
/// (0: the base only, version 24). Between powers of two the nearest in
/// log2 is assumed. `uv` gives the texture coordinates at a point.
fn mip_level(tw: [u32; 3], uv: impl Fn(f64, f64) -> (f64, f64), x: f64, y: f64) -> u32 {
    if tw[1] & 0x6000_0000 != tex::TEX1_MIP_NEAREST {
        return 0;
    }
    let size = f64::from(8u32 << ((tw[0] >> 24) & 15));
    let (u0, v0) = uv(x, y);
    let (u1, v1) = uv(x + 1.0, y);
    let (u2, v2) = uv(x, y + 1.0);
    let step = ((u1 - u0).hypot(v1 - v0)).max((u2 - u0).hypot(v2 - v0)) * size;
    let top = ((tw[0] >> 9) & 15).min(((tw[0] >> 24) & 15) + 3);
    if step <= 1.0 {
        return 0;
    }
    (step.log2().round() as u32).min(top)
}

/// Texel `(x, y)` of mip level `level` of the texture, ARGB8888 (levels
/// after the base, each after the larger one: version 25). The two sides'
/// size codes apart, a rectangle's texels in `tex::twiddle_rect`'s order
/// (`rp-gpubench` G4a, 2026-10-19: 64 x 32, 32 x 64 and 512 x 1024 drew
/// right).
fn texel(m: &[u8], [tex0, tex1, _]: [u32; 3], level: u32, x: u32, y: u32) -> u32 {
    let (bu, bv) = (3 + ((tex0 >> 24) & 15), 3 + ((tex0 >> 20) & 15));
    let texel_bytes = if (tex0 >> tex::FORMAT_SHIFT) & 0x1F == tex::ARGB8888 {
        4
    } else {
        2
    };
    let base = ((tex1 & 0x01FF_FFFF) << 7) as usize
        + (0..level)
            .map(|k| ((1usize << bu) >> k) * ((1usize << bv) >> k) * texel_bytes)
            .sum::<usize>();
    // TEX0 bit 0 with TEX1 bit 29: row order at a stride of the width
    // (`rp-gpubench` GC2CH, GC2CI on the X51v), no levels.
    let i = if tex0 & crate::TEX0_ROWS != 0 && tex1 & tex::TEX1_MIP_NEAREST != 0 {
        (y << bu | x) as usize
    } else {
        tex::twiddle_rect(x, y, bu.saturating_sub(level), bv.saturating_sub(level)) as usize
    };
    let word = |a: usize| u32::from_le_bytes([m[a], m[a + 1], m[a + 2], m[a + 3]]);
    let wide = |c: u32, bits: u32| match bits {
        5 => c << 3 | c >> 2,
        6 => c << 2 | c >> 4,
        4 => c * 17,
        3 => c << 5 | c << 2 | c >> 1,
        2 => c * 85,
        _ => unreachable!(),
    };
    let argb = |a: u32, r: u32, g: u32, b: u32| a << 24 | r << 16 | g << 8 | b;
    let format = (tex0 >> tex::FORMAT_SHIFT) & 0x1F;
    match format {
        tex::ARGB8888 => return word(base + 4 * i),
        tex::PVRTC4 | tex::PVRTC2 => {
            // Approximate (exact for solid blocks, as version 24 drew
            // them): the block's colour A, modulation and the blending
            // between neighbouring blocks left out. Blocks in twiddled
            // order (PVRTC's; version 24 couldn't tell it from row order).
            let bw = if format == tex::PVRTC4 { 4 } else { 8 };
            let b = tex::twiddle(x / bw, y / 4) as usize;
            let c = word(base + 8 * b + 4) & 0xFFFF;
            return if c & 0x8000 != 0 {
                argb(
                    255,
                    wide((c >> 10) & 31, 5),
                    wide((c >> 5) & 31, 5),
                    wide((c >> 1) & 15, 4),
                )
            } else {
                argb(
                    wide((c >> 12) & 7, 3),
                    wide((c >> 8) & 15, 4),
                    wide((c >> 4) & 15, 4),
                    wide((c >> 1) & 7, 3),
                )
            };
        }
        _ => {}
    }
    let a = base + 2 * i;
    let t = u32::from(u16::from_le_bytes([m[a], m[a + 1]]));
    match format {
        tex::ARGB1555 => argb(
            if t & 0x8000 != 0 { 255 } else { 0 },
            wide((t >> 10) & 31, 5),
            wide((t >> 5) & 31, 5),
            wide(t & 31, 5),
        ),
        tex::RGB565 => argb(
            255,
            wide(t >> 11, 5),
            wide((t >> 5) & 63, 6),
            wide(t & 31, 5),
        ),
        tex::ARGB4444 => argb(
            wide(t >> 12, 4),
            wide((t >> 8) & 15, 4),
            wide((t >> 4) & 15, 4),
            wide(t & 15, 4),
        ),
        tex::RGB332 => argb(
            255,
            wide((t >> 5) & 7, 3),
            wide((t >> 2) & 7, 3),
            wide(t & 3, 2),
        ),
        fm => panic!("texel format {fm} not decoded on the device"),
    }
}

fn modulate(t: u32, c: u32) -> u32 {
    (0..4)
        .map(|i| {
            let sh = 8 * i;
            ((((t >> sh) & 0xFF) * ((c >> sh) & 0xFF) + 127) / 255) << sh
        })
        .fold(0, |a, b| a | b)
}

/// A compare mode in GL order: `new` against `stored`.
fn compare(mode: u32, new: f64, stored: f64) -> bool {
    match mode & 7 {
        0 => false,
        1 => new < stored,
        2 => new == stored,
        3 => new <= stored,
        4 => new > stored,
        5 => new != stored,
        6 => new >= stored,
        _ => true,
    }
}

fn blend(tsp: u32, s: u32, d: u32) -> u32 {
    let (fs, fd) = ((tsp >> 29) & 7, (tsp >> 26) & 7);
    // Without bit 13 alpha acts as 1 (version 21).
    let on = tsp & m3::TSP_BLEND != 0;
    // An alpha of 255 weighs as 256 (R421, `rp-gpubench` run P2's P2c:
    // 0xc08040 at alpha 0xFF over black stores 0xc08040 exactly, not one
    // step low; 0x55 and 0xAA store `value x a >> 8` exactly, so
    // `a + (a >> 7)` is ruled out: it gives 0x80 at 0xAA, the X51v 0x7f).
    // The destination's alpha the same way (assumed: not measured alone).
    let weigh = |a: u32| if a == 255 { 256 } else { a };
    let sa = if on { weigh(s >> 24) } else { 256 };
    let da = if on { weigh(d >> 24) } else { 256 };
    (0..4)
        .map(|i| {
            let sh = 8 * i;
            let (sc, dc) = ((s >> sh) & 0xFF, (d >> sh) & 0xFF);
            let factor = |code: u32, other: u32| match code {
                0 => 0,
                1 => 256,
                2 => other,
                3 => 256 - other,
                4 => sa,
                5 => 256 - sa.min(256),
                6 => da,
                _ => 256 - da.min(256),
            };
            let v = ((sc * factor(fs, dc)) >> 8) + ((dc * factor(fd, sc)) >> 8);
            v.min(255) << sh
        })
        .fold(0, |a, b| a | b)
}

#[cfg(test)]
mod blend_points {
    //! R421: the blend against `rp-gpubench` run P2's P2c, the X51v's own
    //! words (`local/rp-gpubench-runP2.txt`): 0xc08040 at alpha 0, 0x55,
    //! 0xAA and 0xFF over 0x00000000, source alpha and its inverse.

    use super::{blend, m3};

    #[test]
    fn a_source_blends_as_the_x51v_stored_it_at_every_alpha_measured() {
        // Source alpha (4) and its inverse (5), blending on.
        let tsp = 4 << 29 | 5 << 26 | m3::TSP_BLEND;
        let at = |a: u32| blend(tsp, a << 24 | 0x00c0_8040, 0) & 0x00FF_FFFF;
        assert_eq!(at(0x00), 0);
        assert_eq!(at(0x55), 0x003f_2a15);
        assert_eq!(at(0xAA), 0x007f_552a);
        assert_eq!(at(0xFF), 0x00c0_8040, "opaque is the source, exactly");
        // Its alpha blended as the colour (code 6's 0, 28, 112, 255).
        let a = |a: u32| blend(tsp, a << 24 | 0x00c0_8040, 0) >> 24;
        assert_eq!([a(0), a(0x55), a(0xAA), a(0xFF)], [0, 28, 112, 255]);
        // At 255 the destination counts for nothing, whatever it is.
        assert_eq!(blend(tsp, 0xFFC0_8040, 0xFFFF_FFFF), 0xFFC0_8040);
    }
}

#[cfg(test)]
mod ta_forms {
    //! The tile accelerator's list forms (R288; Dell's captured frame
    //! `local/g7-dell-frame.bin`, `rp-tabench` run 4), as the QEMU fork's
    //! 3D core reads them: the two must agree.

    use super::{Gpu, LocalMem, Mem, SimClock, memory};
    use rp_drv_blit2d::MBX;
    use rp_drv_mbx3d::{self as m3};
    use rp_hal_api::RegisterBus;

    const PARAMS: u32 = 0x10_0000;
    const REGIONS: u32 = 0x30_0000;
    const TARGET: u32 = 0x40_0000;
    const STRIDE: u32 = 480 * 4;
    const RED: u32 = 0xFFFF_0000;
    const GREEN: u32 = 0xFF00_FF00;
    const BLUE: u32 = 0xFF00_00FF;
    const YELLOW: u32 = 0xFFFF_FF00;
    const PREFILL: u32 = 0x5A5A_5A5A;

    /// A flat six-corner strip (class 1, layout 7) over x 0-16, y 0-16:
    /// triangles T0-T3 lead with red, green, blue, yellow; listed with only
    /// T0 and T3 (`0x48E00000`, the form of Dell's frame's `0x48ea7340`),
    /// tile 0's list reached through a link word, tile 2 empty (bit 25).
    #[test]
    fn a_masked_six_corner_strip_through_a_link_and_an_empty_tile() {
        let shared = memory();
        let clock = SimClock::default();
        let mut mem = Mem::new(shared.clone());
        let f = |v: f32| v.to_bits();
        let xy = [
            (0.0, 0.0),
            (0.0, 16.0),
            (8.0, 0.0),
            (8.0, 16.0),
            (16.0, 0.0),
            (16.0, 16.0),
        ];
        let mut obj = vec![0xE000_0000, 0x2220_0E80];
        obj.extend(xy.iter().flat_map(|&(x, y)| [f(x), f(y)]));
        obj.extend([f(1.0); 6]); // z
        obj.extend([f(1.0); 6]); // 1/w
        obj.extend([RED, GREEN, BLUE, YELLOW, BLUE, BLUE]);
        mem.store(PARAMS as usize, &obj);
        let ptr = 0x48E0_0000;
        mem.store(0x20_0000, &[0xE000_0000 | 0x20_0100]);
        mem.store(0x20_0100, &[ptr, 0xF000_0000]);
        mem.store(0x20_0200, &[ptr, 0xF000_0000]);
        mem.store(
            REGIONS as usize,
            &[
                0x2000_0000,
                0x20_0000,
                0x2000_0001,
                0x20_0200,
                0x2000_0002 | 1 << 25 | m3::LAST_REGION,
                0,
            ],
        );
        mem.fill(TARGET, STRIDE, (0, 0, 24, 16), PREFILL);
        let mut gpu = Gpu::new(shared, &clock);
        rp_drv_mbx_display::clock::restore(&mut gpu, 0x6);
        gpu.write32(MBX + 0x838, 1);
        for (off, v) in [
            (0x608, REGIONS),
            (0x60C, PARAMS),
            (0x650, 6),
            (0x65C, TARGET),
            (0x660, STRIDE / 4),
            (0x6DC, 0),
            (m3::START, 1),
        ] {
            gpu.write32(MBX + off, v);
        }
        assert!(!gpu.hung());
        let px = |x, y| mem.px(TARGET, STRIDE, x, y);
        assert_eq!(px(1, 1), RED, "T0, through the link");
        assert_eq!(px(6, 14), 0xFFFF_FFFF, "T1 masked out: uncovered");
        assert_eq!(px(9, 1), 0xFFFF_FFFF, "T2 masked out");
        assert_eq!(px(14, 14), YELLOW, "T3, its lead corner v3");
        assert_eq!(px(17, 3), PREFILL, "the empty tile untouched");
        let _ = (GREEN, BLUE);
    }

    /// u, v corrected by 1/w (R289, `rp-glesfeat` test P on the X51v): a
    /// textured triangle whose right corner lies 16 times deeper samples,
    /// halfway across the screen, the texel perspective puts there (u =
    /// 0.0588, texel 0), not the affine one (u = 0.5, texel 4).
    #[test]
    fn textures_are_corrected_by_each_corners_1_over_w() {
        const TEX: u32 = 0x50_0000;
        let shared = memory();
        let clock = SimClock::default();
        let mut mem = Mem::new(shared.clone());
        // Every texel its own green (RGB565, the stored index as the six
        // green bits, twiddled order).
        let words: std::vec::Vec<u32> = (0..32u32)
            .map(|k| (2 * k) << 5 | (2 * k + 1) << 21)
            .collect();
        mem.store(TEX as usize, &words);
        let mut texw = m3::ta::dell_texture(TEX);
        texw[0] = m3::tex::tex0(0, m3::tex::RGB565);
        texw[2] = 0x8608_6610;
        let v = |x, y, rhw, u| m3::tex::Vertex {
            x,
            y,
            z: 0.5,
            rhw,
            argb: 0xFFFF_FFFF,
            u,
            v: 0.07,
        };
        let tri = m3::tex::triangle(
            m3::ISP_ALWAYS,
            texw,
            m3::ta::TSP_DELL_TEXTURED,
            &[
                v(0.0, 0.0, 1.0, 0.0),
                v(64.0, 0.0, 1.0 / 16.0, 1.0),
                v(0.0, 16.0, 1.0, 0.0),
            ],
        );
        mem.store(PARAMS as usize, &tri);
        mem.store(0x20_0000, &[m3::tex::STRIP_GAME, 0xF000_0000]);
        mem.store(
            REGIONS as usize,
            &[0x2000_0004 | m3::LAST_REGION, 0x20_0000],
        );
        let mut gpu = Gpu::new(shared, &clock);
        rp_drv_mbx_display::clock::restore(&mut gpu, 0x6);
        gpu.write32(MBX + 0x838, 1);
        for (off, val) in [
            (0x608, REGIONS),
            (0x60C, PARAMS),
            (0x650, 6),
            (0x65C, TARGET),
            (0x660, STRIDE / 4),
            (0x6DC, 0),
            (m3::START, 1),
        ] {
            gpu.write32(MBX + off, val);
        }
        // Pixel (32, 1): screen weights from its centre (32.5, 1.5).
        let (x, y) = (32.5f64, 1.5f64);
        let w1 = x / 64.0;
        let w2 = y / 16.0;
        let w0 = 1.0 - w1 - w2;
        let u = w1 / 16.0 / (w0 + w1 / 16.0 + w2);
        let texel = rp_drv_mbx3d::tex::twiddle((u * 8.0) as u32, 0);
        let green = |i: u32| (i << 2) | (i >> 4);
        let got = (mem.px(TARGET, STRIDE, 32, 1) >> 8) & 0xFF;
        assert_eq!(got, green(texel), "u {u:.4}: the perspective texel");
        assert_ne!(
            got,
            green(rp_drv_mbx3d::tex::twiddle(4, 0)),
            "not the affine one"
        );
    }
}
