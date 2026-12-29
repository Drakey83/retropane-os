//! The carousel's 3D drawing made again (R576): the ring's frames
//! ([`event::RING`]) set as the image sets them (`rp_ring::scene_each`,
//! `rp_ring::halo`, each texture tag mapped to the card's face or its
//! plain card, the glow, the wash) and rendered on the 3D core's model
//! (`rp_mbx3d_render::model`, held to the X51v by the emulator checks);
//! the faces made as the image makes them: halved from the screen by the
//! 3D core's write-out ([`event::FACE`]), or put in from the pixels the
//! recording carries ([`event::FACE_HELD`], [`event::FACE_PART`]).
//!
//! The usual way to record a 3D screen is its pixels (538 KB a frame
//! here); the X51v's CPU can't squeeze that at 60 fps without stalling
//! the screen. The ring is a formula of a few numbers and its faces, so
//! the recording carries those (15 bytes a frame, a face once) and this
//! makes the pixels again, on the same renderer code as the device.

use std::collections::BTreeMap;

use rp_capture::cards;
use rp_mbx3d_render::model::{Gpu, Mem, Shared, SimClock};
use rp_mbx3d_render::{
    Draw, Paint, Picture, PixelFormat, Poll, Renderer, Target, Texture, UV_ONE, format,
};
use rp_shell::carousel::View;
use rp_vram_map::{PARAMS, PM_TABLE, POOL, Pool};

/// A face's picture: [`rp_ring::HALF_CODE`]'s side, [`FACE_ROWS`] rows.
const FACE_ROWS: u32 = 288;
/// The band a face is halved from: two of them make one face.
const BAND_ROWS: u32 = 288;
/// A face's side in texels.
const FACE_SIDE: u32 = 8 << rp_ring::HALF_CODE;
/// A face's bytes.
pub const FACE_BYTES: usize = (FACE_SIDE * 2 * FACE_ROWS) as usize;

/// A held face's pixels as the recording brings them in.
#[derive(Default)]
pub struct Held {
    /// Its bytes.
    pub bytes: Vec<u8>,
    /// Bytes put in.
    pub got: usize,
}

impl Held {
    /// All its bytes are in.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.got >= FACE_BYTES
    }
}

/// The faces' pixels a recording carries ([`event::FACE_PART`]), read
/// ahead of the replay: a part may come after the frames that show it.
#[must_use]
pub fn held_faces(parts: &[(u16, u32, Vec<u8>)]) -> BTreeMap<u16, Held> {
    let mut out: BTreeMap<u16, Held> = BTreeMap::new();
    for part in parts {
        put_part(&mut out, part);
    }
    out
}

/// One part put in.
pub fn put_part(out: &mut BTreeMap<u16, Held>, (id, at, raw): &(u16, u32, Vec<u8>)) {
    let h = out.entry(*id).or_insert_with(|| Held {
        bytes: vec![0; FACE_BYTES],
        got: 0,
    });
    let at = *at as usize;
    if let Some(d) = h.bytes.get_mut(at..at + raw.len()) {
        d.copy_from_slice(raw);
        h.got += raw.len();
    }
}

/// A [`event::FACE_PART`]'s bytes read: its id, first byte and pixels.
#[must_use]
pub fn face_part(d: &[u8]) -> Option<(u16, u32, Vec<u8>)> {
    let id = u16::from_le_bytes([*d.first()?, *d.get(1)?]);
    let at = u32::from_le_bytes(d.get(2..6)?.try_into().ok()?);
    let n = usize::from(u16::from_le_bytes(d.get(6..8)?.try_into().ok()?));
    let raw = rp_capture::player::unsqueeze(d.get(8..)?, n)?;
    Some((id, at, raw))
}

/// The textures the ring is made in for a look (the image's `Ring::make`).
#[derive(Clone, Copy)]
struct Made {
    light: bool,
    glow: Texture,
    halo: Texture,
    shadow: Texture,
    wash: Texture,
    plain: [Texture; rp_ring::PAGES],
}

/// The faces the replay holds: the ring's cards and the open apps'.
const FACES: usize = rp_ring::PAGES + cards::APPS;

/// Where face `k` of a recording is among them.
fn place(k: usize) -> Option<usize> {
    match k.checked_sub(usize::from(cards::FACE_AT)) {
        Some(n) => (n < cards::APPS).then_some(rp_ring::PAGES + n),
        None => (k < rp_ring::PAGES).then_some(k),
    }
}

/// A texture's texel at (x, y), RGB565 or ARGB4444.
type Texel = fn(u32, u32) -> u16;

/// The carousel as the replay has it.
pub struct Ring3d {
    mem: Mem,
    gpu: Gpu,
    clock: SimClock,
    pool: Pool,
    made: Option<Made>,
    /// Each card's face picture, and whether it holds a face now.
    /// The ring's first, then the task switcher's, an app each (R479).
    faces: [Texture; FACES],
    has: [bool; FACES],
    band: Texture,
    /// The open scene: its renderer, area and picture.
    scene: Option<(Renderer, [u16; 4], Picture)>,
    /// The last ring rendered, RGB, the area's size.
    rgb: Option<Vec<u8>>,
    /// Where the cards stand ([`event::PLACES`]).
    places: rp_ring::Places,
    /// The ring drawn in painter's order with no depth, as it was until
    /// R571's 2026-12-25 work: the picture the ring by depth has to make.
    #[cfg(test)]
    painter: bool,
}

impl Ring3d {
    /// The carousel's state in `shared` (the replay's 2700G memory): its
    /// pictures from the pool the graphics service gives out on the X51v.
    ///
    /// # Panics
    /// If the pool can't hold the faces (it holds megabytes more).
    #[must_use]
    pub fn new(shared: &Shared) -> Self {
        let clock = SimClock::default();
        let mut pool = Pool::new(POOL);
        let mut picture = |code: u8, rows: u32| {
            let t = Texture::rows_at(0, code, rp_ring::TALLER, format::RGB565);
            let at = pool
                .alloc((t.side() * 2 * rows).min(t.bytes()), 128)
                .expect("the pool's room");
            Texture { at, ..t }.with_linear(true)
        };
        let faces = core::array::from_fn(|_| picture(rp_ring::HALF_CODE, FACE_ROWS));
        let band = picture(rp_ring::CODE, BAND_ROWS);
        Self {
            mem: Mem::new(shared.clone()),
            gpu: Gpu::new(shared.clone(), &clock),
            clock,
            pool,
            made: None,
            faces,
            has: [false; FACES],
            band,
            scene: None,
            rgb: None,
            places: rp_ring::Places::REST,
            #[cfg(test)]
            painter: false,
        }
    }

    /// The glow, focus glow, plain cards and wash for the look `light`
    /// (made again only when it changes).
    fn made(&mut self, light: bool) -> Made {
        if let Some(m) = self.made.filter(|m| m.light == light) {
            return m;
        }
        let (glow, halo): (Texel, Texel) = if light {
            (rp_ring::glow_over_light_stage, rp_ring::halo_light_texel)
        } else {
            (rp_ring::glow_over_stage, rp_ring::halo_texel)
        };
        let (pool, mem) = (&mut self.pool, &mut self.mem);
        let glow =
            rp_mbx3d_render::upload_from(pool, mem, rp_ring::GLOW_CODE, format::RGB565, &glow)
                .expect("the glow");
        let halo =
            rp_mbx3d_render::upload_from(pool, mem, rp_ring::HALO_CODE, format::ARGB4444, &halo)
                .expect("the focus glow");
        let shadow = rp_mbx3d_render::upload_from(
            pool,
            mem,
            rp_ring::SHADOW_CODE,
            format::ARGB4444,
            &rp_ring::shadow_texel,
        )
        .expect("a lifted card's shadow");
        let plain = core::array::from_fn(|i| {
            rp_mbx3d_render::upload(
                pool,
                mem,
                0,
                format::RGB565,
                &[rp_ring::PAGE_COLOURS[i]; 64],
            )
            .expect("a plain card")
        });
        let wash =
            rp_mbx3d_render::upload(pool, mem, 0, format::RGB565, &[0xFFFF; 64]).expect("the wash");
        // The last look's textures stay in the pool: a recording switches
        // looks a handful of times.
        let m = Made {
            light,
            glow,
            halo,
            shadow,
            wash,
            plain,
        };
        self.made = Some(m);
        m
    }

    /// Every face of the ring's dropped ([`event::FACES_DROPPED`]).
    pub fn drop_faces(&mut self) {
        self.has[..rp_ring::PAGES].fill(false);
    }

    /// Card `k`'s face freed ([`event::FACE_GONE`]).
    pub fn gone(&mut self, k: usize) {
        if let Some(k) = place(k) {
            self.has[k] = false;
        }
    }

    /// Card `k`'s face put in from its pixels (`None`: the recording
    /// never brought them whole: the plain card).
    pub fn held(&mut self, k: usize, px: Option<&Held>) {
        let Some(k) = place(k) else { return };
        let t = self.faces[k];
        match px.filter(|p| p.whole()) {
            Some(p) => {
                let at = t.at as usize;
                self.mem.0.borrow_mut()[at..at + FACE_BYTES].copy_from_slice(&p.bytes);
                self.has[k] = true;
            }
            None => self.has[k] = false,
        }
    }

    /// Card `k`'s face made from the screen picture at `screen` (RGB565,
    /// the panel's stride; in `from`, the replay's memory) as the image makes it (`take_face`): two bands
    /// of [`BAND_ROWS`] rows from the ring's top copied into the band
    /// picture, each halved by the 3D core's write-out into its half of
    /// the face.
    pub fn take(&mut self, k: usize, from: &Shared, screen: usize) {
        let Some(k) = place(k) else { return };
        let face = self.faces[k];
        let stride = (self.band.side() * 2) as usize;
        for half in 0..2u32 {
            // The rows read out first: the screen is in the replay's
            // memory, the ring's pictures in its own.
            let rows: Vec<u8> = {
                let m = from.borrow();
                (0..BAND_ROWS as usize)
                    .flat_map(|y| {
                        let sy = rp_ring::TOP as usize + half as usize * BAND_ROWS as usize + y;
                        let at = screen + sy * 480 * 2;
                        m[at..at + 480 * 2].to_vec()
                    })
                    .collect()
            };
            {
                let mut m = self.mem.0.borrow_mut();
                for (y, row) in rows.as_chunks::<{ 480 * 2 }>().0.iter().enumerate() {
                    let to = self.band.at as usize + y * stride;
                    m[to..to + 480 * 2].copy_from_slice(row);
                }
            }
            let Some(mut r) =
                Renderer::new_in(&mut self.pool, 480, BAND_ROWS as u16, PARAMS, PM_TABLE)
            else {
                return;
            };
            let src = self.band.with_linear(false);
            let u1 = UV_ONE * 480 / src.side() as i32;
            let v1 = (i64::from(UV_ONE) * i64::from(BAND_ROWS) / i64::from(src.height())) as i32;
            let draw = Draw::rect(
                0,
                0,
                480,
                BAND_ROWS as i32,
                Paint::Texture {
                    tex: src,
                    uv: [(0, 0), (u1, 0), (u1, v1), (0, v1)],
                    tint: 0xFFFF_FFFF,
                },
            );
            let fstride = face.side() * 2;
            let target = Target {
                picture: Picture {
                    at: face.at + fstride * (half * BAND_ROWS / 2),
                    stride: fstride,
                    w: 480,
                    h: BAND_ROWS as u16,
                    format: PixelFormat::Rgb565,
                },
                x: 0,
                y: 0,
            };
            if r.set(&mut self.mem, 0, Some(&draw)).is_ok() {
                r.set_halve(true);
                self.render(&mut r, target);
            }
            let _ = r.release(&mut self.pool);
        }
        self.has[k] = true;
    }

    /// One render of `r` into `target`, run to the end on the model.
    fn render(&mut self, r: &mut Renderer, target: Target) {
        let Ok(Some(due)) = r.render(&mut self.gpu, &mut self.mem, &mut self.clock, target) else {
            return;
        };
        self.clock.set(due);
        loop {
            match r.poll(&mut self.gpu, &mut self.mem, &mut self.clock) {
                Poll::Wait(at) => self.clock.set(at),
                _ => return,
            }
        }
    }

    /// The 3D area opened at `area` (x, y, w, h) or closed (`None`,
    /// [`event::SCENE`]).
    pub fn area(&mut self, area: Option<[u16; 4]>) {
        if self.scene.as_ref().map(|s| s.1) == area {
            return;
        }
        if let Some((r, _, pic)) = self.scene.take() {
            let _ = r.release(&mut self.pool);
            self.pool.free(pic.at, pic.stride * u32::from(pic.h));
        }
        self.rgb = None;
        let Some([x, y, w, h]) = area else { return };
        let Some(r) = Renderer::new_in(&mut self.pool, w, h, PARAMS, PM_TABLE) else {
            return;
        };
        let stride = u32::from(w) * 2;
        let Some(at) = self.pool.alloc(stride * u32::from(h), 128) else {
            let _ = r.release(&mut self.pool);
            return;
        };
        // The scene's frames land in the screen picture at the area (the
        // graphics service's target), dithered as the screen is.
        let pic = Picture {
            at,
            stride,
            w,
            h,
            format: PixelFormat::Rgb565Dithered,
        };
        self.scene = Some((r, [x, y, w, h], pic));
    }

    /// The cards' places from here on ([`event::PLACES`]'s bytes).
    pub fn stand(&mut self, d: &[u8]) {
        if let Some(p) = rp_ring::Places::of(d) {
            self.places = p;
        }
    }

    /// The ring as set ([`event::RING`]'s bytes): its quads made as the
    /// image makes them and rendered.
    pub fn frame(&mut self, d: &[u8]) {
        let Some(d) = d.get(..15) else { return };
        let f = |i: usize| f32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
        let light = d[0] == 1;
        let swoop = f(5);
        let v = View {
            pull: f(1),
            swoop: (!swoop.is_nan()).then_some(swoop),
            spin: f(9),
            focus: usize::from(d[13]).min(rp_ring::PAGES - 1),
            places: self.places,
        };
        let halo_on = d[14] == 1;
        let m = self.made(light);
        let Some((mut r, area, pic)) = self.scene.take() else {
            return;
        };
        let look = rp_ring::Look::of(light);
        let _ = r.set_background(Some(look.stage));
        // The tags the image gives the ring's quads, then the textures they
        // stand for there (the card's face, else its plain card; the glow;
        // the wash), always filtered as the graphics service sets them.
        let tag = |k: u32| Texture::rows_at(k, rp_ring::CODE, rp_ring::TALLER, format::RGB565);
        let full: [Texture; rp_ring::PAGES] = core::array::from_fn(|k| tag(k as u32));
        let half: [Texture; rp_ring::PAGES] =
            core::array::from_fn(|k| tag((rp_ring::PAGES + k) as u32));
        let glow_tag = tag(2 * rp_ring::PAGES as u32);
        let wash_tag = tag(2 * rp_ring::PAGES as u32 + 1);
        let shadow_tag = tag(2 * rp_ring::PAGES as u32 + 2);
        let (faces, has) = (self.faces, self.has);
        let real = |at: u32| -> Texture {
            let k = at as usize;
            let t = if k == 2 * rp_ring::PAGES {
                m.glow
            } else if k == 2 * rp_ring::PAGES + 1 {
                m.wash
            } else if k == 2 * rp_ring::PAGES + 2 {
                m.shadow
            } else {
                let card = k % rp_ring::PAGES;
                if has[card] {
                    faces[card]
                } else {
                    m.plain[card]
                }
            };
            t.with_linear(true)
        };
        let cam = v.cam();
        let top = rp_ring::TOP as i32 * rp_mbx3d_render::SUB;
        let lift = |d: Draw, tex: Texture| -> Option<Draw> {
            let Paint::Projected { uv, tints, rhw, .. } = d.paint else {
                return None;
            };
            Some(Draw {
                corners: d.corners.map(|p| rp_mbx3d_render::Point {
                    x: p.x,
                    y: p.y - top,
                }),
                paint: Paint::Projected {
                    tex,
                    uv,
                    tints,
                    rhw,
                },
                ..d
            })
        };
        let mem = &mut self.mem;
        rp_ring::scene_each(
            look,
            &cam,
            v.spin,
            &v.places,
            &full,
            Some(&half),
            (glow_tag, wash_tag, shadow_tag),
            &mut |slot, d| {
                let q = d.and_then(|d| {
                    let Paint::Projected { tex, .. } = d.paint else {
                        return None;
                    };
                    lift(d, real(tex.at))
                });
                #[cfg(test)]
                let (slot, q) = if self.painter {
                    let q = q.map(|d| Draw { depth: None, ..d });
                    (painter_s(slot), q)
                } else {
                    (slot, q)
                };
                let _ = r.set(mem, slot, q.as_ref());
            },
        );
        let halo = (v.swoop.is_none() && v.pull > 0.5 && halo_on)
            .then(|| rp_ring::halo(&cam, v.spin, &v.places, v.focus, glow_tag))
            .flatten()
            .and_then(|d| lift(d, m.halo.with_linear(true)));
        let _ = r.set(mem, rp_ring::LOOK_SLOTS, halo.as_ref());
        self.scene_shown(r, area, pic);
    }

    /// The task switcher's cards as set ([`event::CARDS`]'s bytes, R479):
    /// the image's quads (`shell/today`'s `cards_step`), each with the
    /// app's picture, its plain card without one, or the focus glow.
    pub fn cards(&mut self, d: &[u8]) {
        let Some((&light, quads)) = d.split_first() else {
            return;
        };
        let light = light == 1;
        let m = self.made(light);
        let Some((mut r, area, pic)) = self.scene.take() else {
            return;
        };
        let _ = r.set_background(Some(rp_ring::Look::of(light).stage));
        let mut quads = quads
            .as_chunks::<{ cards::QUAD }>()
            .0
            .iter()
            .map(cards::Quad::read);
        for slot in 0..=rp_ring::LOOK_SLOTS {
            let q = quads.next().map(|q| {
                let app = usize::from(q.app.unwrap_or(0));
                let (tex, (u, v)) = match q.app {
                    None => (m.halo, (UV_ONE, UV_ONE)),
                    // The window's part of its picture: 240 of 256 across,
                    // 282 of 512 down.
                    Some(_) if app < cards::APPS && self.has[rp_ring::PAGES + app] => (
                        self.faces[rp_ring::PAGES + app],
                        (UV_ONE / 256 * 240, UV_ONE / 512 * 282),
                    ),
                    Some(_) => (m.plain[app % rp_ring::PAGES], (UV_ONE, UV_ONE)),
                };
                let [l, t, r, b] = q.at.map(i32::from);
                let at = |x, y| rp_mbx3d_render::Point { x, y };
                let grey = u32::from(q.lit) * 0x01_0101;
                let d = Draw {
                    corners: [at(l, t), at(r, t), at(r, b), at(l, b)],
                    ..Draw::rect(
                        0,
                        0,
                        1,
                        1,
                        Paint::Projected {
                            tex: tex.with_linear(true),
                            uv: [(0, 0), (u, 0), (u, v), (0, v)],
                            tints: [u32::from(q.alpha) << 24 | grey; 4],
                            rhw: [1.0f32.to_bits(); 4],
                        },
                    )
                };
                if q.app.is_none() || q.alpha != u8::MAX {
                    d.over()
                } else {
                    d
                }
            });
            let _ = r.set(&mut self.mem, slot, q.as_ref());
        }
        self.scene_shown(r, area, pic);
    }

    /// The scene as set rendered, and its picture read ([`Self::rgb`]).
    fn scene_shown(&mut self, mut r: Renderer, area: [u16; 4], pic: Picture) {
        let target = Target {
            picture: pic,
            x: 0,
            y: 0,
        };
        self.render(&mut r, target);
        let (w, h) = (area[2], area[3]);
        let rgb = {
            let mem = self.mem.0.borrow();
            let mut out = Vec::with_capacity(usize::from(w) * usize::from(h) * 3);
            for y in 0..usize::from(h) {
                for x in 0..usize::from(w) {
                    let a = pic.at as usize + y * pic.stride as usize + 2 * x;
                    out.extend(super::rgb_565(u16::from_le_bytes([mem[a], mem[a + 1]])));
                }
            }
            out
        };
        self.rgb = Some(rgb);
        self.scene = Some((r, area, pic));
    }

    /// The last ring rendered (RGB, the area's size), if any.
    #[must_use]
    pub fn rgb(&self) -> Option<&[u8]> {
        self.rgb.as_deref()
    }

    /// Faces now (a bit a card): for the tests.
    #[must_use]
    pub fn faces_held(&self) -> u8 {
        self.has
            .iter()
            .enumerate()
            .fold(0, |m, (k, h)| m | u8::from(*h) << k)
    }
}

/// Where the ring's `slot` was in painter's order: the reflections, then
/// each page followed by its wash, a lifted card's shadow before the last.
#[cfg(test)]
fn painter_s(slot: usize) -> usize {
    use rp_ring::{PAGE_AT, PAGES, REFLECTION_AT, SHADOW_AT, WASH_AT};
    let nearest = |k: usize| usize::from(k == PAGES - 1);
    match slot {
        SHADOW_AT.. => PAGES + 2 * PAGES,
        WASH_AT.. => 3 + PAGES + 2 * (slot - WASH_AT) + nearest(slot - WASH_AT),
        REFLECTION_AT.. => 2 + (slot - REFLECTION_AT),
        PAGE_AT.. => 2 + PAGES + 2 * (slot - PAGE_AT) + nearest(slot - PAGE_AT),
        _ => slot,
    }
}

#[cfg(test)]
mod tests {
    use rp_capture::cards::Quad;
    use rp_capture::player::{Item, Player};
    use rp_capture::{Recorder, Sink, Space, event};

    use super::*;

    struct File(Vec<u8>);
    impl Sink for File {
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
    }

    /// Each face part as the image records it (`rec_carousel`: id, first
    /// byte, length, the pixels squeezed), read back by [`face_part`].
    fn parts(each: &[(u16, u32, Vec<u8>)]) -> Vec<(u16, u32, Vec<u8>)> {
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        for (id, at, raw) in each {
            let mut head = [0u8; 8];
            head[..2].copy_from_slice(&id.to_le_bytes());
            head[2..6].copy_from_slice(&at.to_le_bytes());
            head[6..].copy_from_slice(&(raw.len() as u16).to_le_bytes());
            rec.event_squeezed(1, event::FACE_PART, &head, raw, &mut file);
        }
        rec.end(2, &mut file);
        let mut p = Player::new(&file.0).unwrap();
        let mut out = Vec::new();
        while let Some(i) = p.read().unwrap() {
            if let Item::Event { kind, data, .. } = i {
                assert_eq!(kind, event::FACE_PART);
                out.push(face_part(data).expect("a part read back"));
            }
        }
        out
    }

    /// R576: a held face's parts, in any order, make its bytes exactly;
    /// it is whole only when every part is in; a part past a face's end is
    /// left out, and a damaged one refused.
    #[test]
    fn a_held_faces_parts_make_it_whole_in_any_order() {
        let part = rp_capture::PIC_PART;
        let n = FACE_BYTES / part;
        assert_eq!(n * part, FACE_BYTES, "a face is whole parts");
        let px = |i: usize| (i * 7 + i / 512) as u8;
        let bytes: Vec<u8> = (0..FACE_BYTES).map(px).collect();
        // Odd parts first, then even: as a face read out a part a pass
        // around another's.
        let order = (0..n)
            .filter(|i| i % 2 == 1)
            .chain((0..n).filter(|i| i % 2 == 0));
        let mut each: Vec<_> = order
            .map(|i| {
                (
                    3u16,
                    (i * part) as u32,
                    bytes[i * part..(i + 1) * part].to_vec(),
                )
            })
            .collect();
        // Another face's part, and one past the end.
        each.push((4, 0, vec![9; 64]));
        each.push((3, FACE_BYTES as u32, vec![1; 64]));
        let read = parts(&each);
        assert_eq!(read, each, "each part read back as written");
        let held = held_faces(&read[..n - 1]);
        assert!(!held[&3].whole(), "one part short");
        let held = held_faces(&read);
        assert!(held[&3].whole());
        assert_eq!(held[&3].bytes, bytes, "every byte where it goes");
        assert!(!held[&4].whole());
        assert_eq!(held[&4].bytes[..64], [9; 64]);
        // Damaged: the squeeze cut short.
        let mut d = Vec::new();
        d.extend_from_slice(&3u16.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&64u16.to_le_bytes());
        d.push(0x40);
        assert_eq!(face_part(&d), None);
        assert_eq!(face_part(&d[..5]), None);
    }

    /// R479: the switcher's cards drawn from a recording: each app's own
    /// picture where its quad was set, the hindmost under the next; an app
    /// whose picture went its plain card; a look's dropped ring faces
    /// leave them be; and what no image wrote draws nothing.
    #[test]
    fn the_switcher_s_cards_are_drawn_where_they_were_set() {
        let mut r = Ring3d::new(&rp_mbx3d_render::model::memory());
        let face = |c: u16| Held {
            bytes: c.to_le_bytes().repeat(FACE_BYTES / 2),
            got: FACE_BYTES,
        };
        let (red, blue) = (0xF800u16, 0x001F);
        r.held(usize::from(cards::FACE_AT) + 3, Some(&face(red)));
        r.held(usize::from(cards::FACE_AT) + 15, Some(&face(blue)));
        r.held(usize::from(cards::FACE_AT) + 16, Some(&face(blue)));
        r.held(rp_ring::PAGES, Some(&face(blue)));
        r.drop_faces();
        r.area(Some([0, 36, 480, 560]));
        let quad = |app, x: i16, y: i16| Quad {
            app,
            alpha: 255,
            lit: 255,
            at: [16 * x, 16 * y, 16 * (x + 200), 16 * (y + 300)],
        };
        let frame = |q: &[Quad]| {
            let mut d = vec![0];
            q.iter().for_each(|q| d.extend(q.bytes()));
            d
        };
        let two = frame(&[quad(Some(3), 40, 40), quad(Some(15), 140, 100)]);
        r.cards(&two);
        let at = |r: &Ring3d, x: usize, y: usize| {
            let i = (y * 480 + x) * 3;
            <[u8; 3]>::try_from(&r.rgb().unwrap()[i..i + 3]).unwrap()
        };
        let near = |p: [u8; 3], q: [u8; 3]| p.iter().zip(q).all(|(a, b)| a.abs_diff(b) < 12);
        assert!(near(at(&r, 60, 60), [255, 0, 0]));
        assert!(near(at(&r, 180, 200), [0, 0, 255]), "the next over it");
        assert!(near(at(&r, 330, 390), [0, 0, 255]));
        let stage = at(&r, 400, 20);
        assert!(!near(stage, [255, 0, 0]) && !near(stage, [0, 0, 255]));
        // half lit, half solid over the stage
        let q = Quad {
            alpha: 255,
            lit: 128,
            ..quad(Some(3), 40, 40)
        };
        r.cards(&frame(&[q]));
        assert!(near(at(&r, 60, 60), [128, 0, 0]), "{:?}", at(&r, 60, 60));
        assert_eq!(at(&r, 330, 390), stage, "the other card gone");
        // its app closed: the plain card, as the image's
        r.gone(usize::from(cards::FACE_AT) + 3);
        r.cards(&frame(&[quad(Some(3), 40, 40)]));
        let c = super::super::rgb_565(rp_ring::PAGE_COLOURS[3]);
        assert!(near(at(&r, 60, 60), c), "{:?} {c:?}", at(&r, 60, 60));
        // cut short, or an app there is none of: no panic
        r.cards(&two[..9]);
        assert_eq!(at(&r, 60, 60), stage);
        r.cards(&frame(&[quad(Some(200), 40, 40), quad(None, 0, 0)]));
        r.cards(&[]);
    }

    /// R571: the ring drawn by depth (what is solid first, a reflection or
    /// a wash only where its floor or page is seen) is, pixel for pixel, the
    /// ring in painter's order: both looks, the overview, the pull between,
    /// the swoop in, the turns between two cards and a card lifted.
    #[test]
    fn the_ring_by_depth_is_the_ring_in_painter_s_order() {
        let draw = |light: bool, (pull, swoop, spin, up): (f32, f32, f32, _), painter: bool| {
            let mut r = Ring3d::new(&rp_mbx3d_render::model::memory());
            r.painter = painter;
            r.places.up = up;
            let mut d = [0u8; 15];
            d[0] = u8::from(light);
            d[1..5].copy_from_slice(&pull.to_le_bytes());
            d[5..9].copy_from_slice(&swoop.to_le_bytes());
            d[9..13].copy_from_slice(&spin.to_le_bytes());
            d[14] = 1;
            r.area(Some([0, 36, 480, 560]));
            r.frame(&d);
            r.rgb().expect("drawn").to_vec()
        };
        for light in [false, true] {
            for view in [
                (1.0, f32::NAN, 0.0, None),
                (1.0, f32::NAN, 0.31, None),
                (1.0, f32::NAN, 3.5, None),
                (0.4, f32::NAN, 0.77, None),
                (0.0, f32::NAN, 0.5, None),
                (1.0, 0.5, 2.0, None),
                // (a card lifted, part way and whole, over its shadow)
                (1.0, f32::NAN, 0.0, Some((0, 0.4))),
                (1.0, f32::NAN, 0.31, Some((1, 1.0))),
            ] {
                let new = draw(light, view, false);
                let old = draw(light, view, true);
                let differ = new
                    .chunks(3)
                    .zip(old.chunks(3))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(differ, 0, "light {light}, {view:?}");
            }
        }
    }

    /// R576: the ring drawn on the 3D core's model from its 15 bytes: the
    /// stage with the cards on it (their plain cards before any face),
    /// made the same every time; nothing outside a scene.
    #[test]
    fn the_ring_is_drawn_from_its_bytes_the_same_every_time() {
        let draw = |light: bool| {
            let mut r = Ring3d::new(&rp_mbx3d_render::model::memory());
            let mut d = [0u8; 15];
            d[0] = u8::from(light);
            d[1..5].copy_from_slice(&1.0f32.to_le_bytes());
            d[5..9].copy_from_slice(&f32::NAN.to_le_bytes());
            d[9..13].copy_from_slice(&0.0f32.to_le_bytes());
            d[14] = 1;
            r.frame(&d);
            assert!(r.rgb().is_none(), "no scene: nothing drawn");
            r.area(Some([0, 36, 480, 560]));
            r.frame(&d);
            let rgb = r.rgb().expect("drawn").to_vec();
            assert_eq!(rgb.len(), 480 * 560 * 3);
            r.area(None);
            assert!(r.rgb().is_none(), "closed: nothing");
            rgb
        };
        assert_ne!(draw(false), draw(true), "each look its own");
        for light in [false, true] {
            let a = draw(light);
            assert_eq!(a, draw(light), "the same every time");
            let stage = rp_ring::Look::of(light).stage;
            let [sr, sg, sb] = [stage >> 16 & 255, stage >> 8 & 255, stage & 255].map(|c| c as i32);
            let near = |p: &[u8]| {
                (i32::from(p[0]) - sr).abs() < 12
                    && (i32::from(p[1]) - sg).abs() < 12
                    && (i32::from(p[2]) - sb).abs() < 12
            };
            let px: Vec<&[u8]> = a.chunks(3).collect();
            // The dark stage plain in the corner; the light one's pearl
            // floor under its pale glow there.
            if light {
                assert!(px[0].iter().all(|&c| c > 150), "a pale corner: {:?}", px[0]);
            } else {
                assert!(near(px[0]), "the stage in the corner");
            }
            let cards = px.iter().filter(|p| !near(p)).count();
            assert!(
                cards > 480 * 560 / 10,
                "cards drawn on it ({light}): {cards}"
            );
        }
    }
}
