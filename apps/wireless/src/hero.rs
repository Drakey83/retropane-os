//! The hero at the top of each radio's page (R681, the owner, kit os-0015:
//! "there are also no heros in this app"): the radio's live state, drawn
//! as well as written (design-language.md version 3).
//!
//! Three ways, for the owner's pick (mock-ups `wireless-hero-*`):
//! - [`Hero::Gauge`]: the family's hero (Tasks' and Calendar's ring): a
//!   ring for the signal or the headset's battery, the words beside it,
//!   three live numbers under it.
//! - [`Hero::Card`]: one tall glass card, the signal drawn large.
//! - [`Hero::Tiles`]: both radios side by side, the page's own lit, the
//!   other a tap away.
//!
//! What Windows Mobile 5 does: Wireless Manager's two flat buttons and a
//! status word; Android and iOS: a switch row and a list. Ours: the state
//! a glance answers (joined where, how strong, which device and its
//! battery) before any list, from what the OS's radio service already
//! sends (no extra radio traffic, no polling).

use super::{Kind, Radio, Security, Wireless, bars, dec, join};
use rp_app::kit::{self, DIM, FOCUS, tint};
use rp_app::{Cmd, Ctx, Frame, MARGIN, Pic, Rect, WIDE};

/// The hero's ways (the owner's pick; [`Hero::Gauge`] until he picks).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hero {
    /// A ring and three numbers (the family's hero).
    Gauge,
    /// One tall card, the signal drawn large.
    Card,
    /// Both radios side by side.
    Tiles,
}

// Both radios' heroes show the signal as one family (the owner,
// 2026-12-11: "Design thiem both together, as both being cohesive
// icons/singal strenght idicators"; of Ring, Level and Ticks he picked
// "ring 1"): the same glass well (80 px, its rim light and gloss), an arc
// round its edge filled clockwise from the top to the signal, the radio's
// symbol inside at the same size and stroke (the Wi-Fi fan or the
// Bluetooth rune, about 36 px, 6 px strokes, blue when linked and dim
// when not), and the percent under it. Windows Mobile shows bars for
// Wi-Fi and nothing for a Bluetooth link; Android and iOS the same.

/// The hero card's height.
const TALL: u16 = 112;
/// The numbers' tiles' height.
const TILE: u16 = 72;

/// What the hero shows of a radio, worked out once a draw.
struct State<'a> {
    /// The big word: the network or the device, or the radio's state.
    head: &'a [u8],
    /// The line under it.
    note: &'a [u8],
    /// The third line (dim).
    more: &'a [u8],
    /// The gauge's part of 256.
    part: u16,
    /// Signal bars (Wi-Fi) or none (Bluetooth).
    bars: Option<u8>,
    /// Three numbers: label and value.
    nums: [(&'a [u8], u8); 3],
}

impl Wireless {
    /// The hero for radio `r` at `y` in the list; the next part's top.
    pub(crate) fn hero_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32, r: Radio) -> i32 {
        let mut a = [0u8; 64];
        let mut b = [0u8; 64];
        let mut h = [0u8; 32];
        let s = self.hero_state(cx, r, &mut a, &mut b, &mut h);
        match self.hero {
            Hero::Gauge => self.gauge_hero(f, cx, y, r, &s),
            Hero::Card => self.card_hero(f, cx, y, r, &s),
            Hero::Tiles => self.tiles_hero(f, cx, y, r),
        }
    }

    fn hero_state<'a>(
        &self,
        cx: &Ctx,
        r: Radio,
        a: &'a mut [u8; 64],
        b: &'a mut [u8; 64],
        h: &'a mut [u8; 32],
    ) -> State<'a> {
        match r {
            Radio::WiFi => {
                let nearby = self.nets.iter().flatten().count() as u8;
                let saved = self.nets.iter().flatten().filter(|n| n.saved).count() as u8;
                let can = self
                    .nets
                    .iter()
                    .flatten()
                    .filter(|n| n.fit == super::Fit::Joins)
                    .count() as u8;
                let nums = [
                    (&b"NEARBY"[..], nearby),
                    (b"SAVED", saved),
                    (b"CAN JOIN", can),
                ];
                let joined = self.nets.iter().flatten().find(|n| n.joined);
                match (self.wifi, joined) {
                    (false, _) => State {
                        head: b"Off",
                        note: if self.dock {
                            b"The dock's internet in use"
                        } else {
                            b"The radio sleeps"
                        },
                        more: b"",
                        part: 0,
                        bars: Some(0),
                        nums,
                    },
                    (true, None) => State {
                        head: if self.scanning {
                            b"Looking"
                        } else {
                            b"Not joined"
                        },
                        note: if self.scanning {
                            b"Channel by channel, 1 to 11"
                        } else {
                            b"Tap a network to join it"
                        },
                        more: b"",
                        part: 0,
                        bars: Some(0),
                        nums,
                    },
                    (true, Some(j)) => {
                        let sec: &[u8] = match j.security {
                            Security::Open => b"Open",
                            Security::Wpa3 => b"WPA3",
                            _ => b"WPA2",
                        };
                        let mut k = join(a, &[sec]);
                        if let Some(ad) = self.addr {
                            k += join(&mut a[k..], &[b", "]);
                            for (i, v) in ad.iter().enumerate() {
                                if i > 0 {
                                    k += join(&mut a[k..], &[b"."]);
                                }
                                let mut t = [0u8; 4];
                                k += join(&mut a[k..], &[dec(*v, &mut t)]);
                            }
                        }
                        let m = match j.since {
                            Some(m) => {
                                join(b, &[b"Since ", rp_app::clock::time(m, cx.clock12).get()])
                            }
                            None => 0,
                        };
                        let hn = join(h, &[j.name()]);
                        State {
                            head: &h[..hn],
                            note: &a[..k],
                            more: &b[..m],
                            part: u16::from(j.bars.min(4)) * 64,
                            // the signal as bars with its word, not "4 OF 4"
                            // (the owner, kit os-0018, 2026-12-11: "what
                            // does this wifi 4 of 4 mean?")
                            bars: Some(j.bars),
                            nums,
                        }
                    }
                }
            }
            Radio::Bluetooth => {
                let connected = self.devs.iter().flatten().filter(|d| d.connected).count() as u8;
                let paired = self.devs.iter().flatten().filter(|d| d.paired).count() as u8;
                let found = self.devs.iter().flatten().filter(|d| !d.paired).count() as u8;
                let nums = [
                    (&b"CONNECTED"[..], connected),
                    (b"PAIRED", paired),
                    (b"FOUND", found),
                ];
                // The first connected, a headset before the rest (where the
                // sound goes).
                let first = self
                    .devs
                    .iter()
                    .flatten()
                    .filter(|d| d.connected)
                    .min_by_key(|d| d.kind != Kind::Headset);
                match (self.bt, first) {
                    (false, _) => State {
                        head: b"Off",
                        note: b"The radio sleeps",
                        more: b"",
                        part: 0,
                        bars: None,
                        nums,
                    },
                    (true, None) => State {
                        head: b"Nothing connected",
                        note: if paired > 0 {
                            b"Tap a paired device to connect it"
                        } else {
                            b"Find devices to pair one"
                        },
                        more: b"",
                        part: 0,
                        bars: None,
                        nums,
                    },
                    (true, Some(d)) => {
                        let kind: &[u8] = match d.kind {
                            Kind::Keyboard => b"Keyboard",
                            Kind::Mouse => b"Mouse",
                            Kind::Controller => b"Controller",
                            Kind::Headset => b"The OS's sound plays here",
                            Kind::Other => b"Connected",
                        };
                        let k = join(a, &[kind]);
                        let m = if connected > 1 {
                            let mut t = [0u8; 4];
                            join(
                                b,
                                &[b"And ", dec(connected - 1, &mut t), b" more connected"],
                            )
                        } else {
                            0
                        };
                        // linked (the signal is read beside: signal_of)
                        let part = 256;
                        let hn = join(h, &[d.name()]);
                        State {
                            head: &h[..hn],
                            note: &a[..k],
                            more: &b[..m],
                            part,
                            bars: None,
                            nums,
                        }
                    }
                }
            }
        }
    }

    /// A: the picture, the words beside it, three numbers under.
    fn gauge_hero(&mut self, f: &mut Frame, cx: &Ctx, y: i32, r: Radio, s: &State) -> i32 {
        let t = tint::WEATHER;
        self.hero_pic(cx, r, s);
        if self.list.shows(self.view(), y, i32::from(TALL))
            && let Ok(sy) = u16::try_from(y)
        {
            let hero = Rect::new(MARGIN, sy, WIDE, TALL);
            kit::card(f, cx, hero, b"", t);
            self.art_hero(f, cx, hero, r, s);
        }
        let ty = y + i32::from(TALL) + 8;
        if self.list.shows(self.view(), ty, i32::from(TILE))
            && let Ok(sy) = u16::try_from(ty)
        {
            let w = (WIDE - 16) / 3;
            for (i, (label, n)) in s.nums.iter().enumerate() {
                let tr = Rect::new(MARGIN + i as u16 * (w + 8), sy, w, TILE);
                let mut d = [0u8; 4];
                kit::stat(f, cx, tr, label, dec(*n, &mut d), t);
            }
        }
        ty + i32::from(TILE) + 12
    }

    /// B: one tall card, the signal (or the battery) drawn large.
    fn card_hero(&mut self, f: &mut Frame, cx: &Ctx, y: i32, r: Radio, s: &State) -> i32 {
        if self.list.shows(self.view(), y, i32::from(TALL))
            && let Ok(sy) = u16::try_from(y)
        {
            let hero = Rect::new(MARGIN, sy, WIDE, TALL);
            kit::card(f, cx, hero, b"", tint::WEATHER);
            self.hero_pic(cx, r, s);
            self.art_hero(f, cx, hero, r, s);
        }
        y + i32::from(TALL) + 12
    }

    /// C: both radios side by side, this page's lit; the other a tap away
    /// (B's chips' twin: a page each).
    fn tiles_hero(&mut self, f: &mut Frame, cx: &Ctx, y: i32, here: Radio) -> i32 {
        let w = (WIDE - 8) / 2;
        let shown = self.list.shows(self.view(), y, i32::from(TALL));
        for (i, r) in [Radio::WiFi, Radio::Bluetooth].into_iter().enumerate() {
            let mut a = [0u8; 64];
            let mut b = [0u8; 64];
            let mut h = [0u8; 32];
            let s = self.hero_state(cx, r, &mut a, &mut b, &mut h);
            let x = MARGIN + i as u16 * (w + 8);
            if shown && let Ok(sy) = u16::try_from(y) {
                let tr = Rect::new(x, sy, w, TALL);
                kit::panel(f, cx, tr);
                if r == here {
                    for g in [0u16, 1] {
                        f.push(Cmd::Outline {
                            r: Rect::new(tr.x + g, tr.y + g, tr.w - 2 * g, tr.h - 2 * g),
                            color: FOCUS,
                        });
                    }
                }
                let label: &[u8] = if r == Radio::WiFi {
                    b"WI-FI"
                } else {
                    b"BLUETOOTH"
                };
                let lx = tr.x + 12;
                let tw = tr.w - 24;
                kit::text(f, lx, tr.y + 22, cx.fonts.label, tint::WEATHER, label);
                kit::fitted(f, lx, tr.y + 50, cx.fonts.ui, kit::TEXT, s.head, tw);
                kit::fitted(f, lx, tr.y + 72, cx.fonts.label, DIM, s.note, tw);
                let foot = Rect::new(lx, tr.y + TALL - 30, tw, 20);
                match s.bars {
                    Some(n) => bars(f, cx, Rect::new(foot.x, foot.y - 4, 40, 24), n, true),
                    None => {
                        let n = s.nums[0].1;
                        let mut d = [0u8; 4];
                        let mut t = [0u8; 24];
                        let k = join(&mut t, &[dec(n, &mut d), b" CONNECTED"]);
                        kit::text(f, foot.x, foot.y + 16, cx.fonts.label, DIM, &t[..k]);
                    }
                }
            }
            if self.layout == super::Layout::Tabs && r != here {
                self.target(super::Hit::Chip(r), Rect::new(x, 0, w, TALL), y);
            }
        }
        y + i32::from(TALL) + 12
    }

    /// Frees the hero's picture (the program closing, or the look changed).
    pub fn free_hero(&mut self, cx: &Ctx) {
        if let (Some((p, _, _)), Some(pics)) = (self.gauge.take(), cx.pics) {
            pics.free(p);
        }
    }

    /// The hero's way (the mock-ups', and the owner's pick).
    pub fn set_hero(&mut self, h: Hero) {
        self.hero = h;
    }

    /// Radio `r`'s link and its signal, percent: Wi-Fi's from the joined
    /// network's received strength (-90 dBm 0%, -50 dBm 100%, Android's
    /// span less its 10 dB that 802.11b can't use) or its bars without
    /// the details; Bluetooth's from the radio's reads (Read RSSI).
    fn signal_of(&self, r: Radio, s: &State) -> (bool, Option<u8>) {
        match r {
            Radio::WiFi => {
                let joined = self.wifi && self.nets.iter().flatten().any(|n| n.joined);
                if !joined {
                    return (false, None);
                }
                let dbm = self.info.map(|i| i.dbm).filter(|&d| d != 0);
                // R942: no strength read yet and no bars heard is no number,
                // never a false 0%
                let pct = match dbm {
                    Some(d) => Some(((i16::from(d) + 90).clamp(0, 40) * 100 / 40) as u8),
                    None => s.bars.filter(|&b| b > 0).map(|b| b * 25),
                };
                (true, pct)
            }
            Radio::Bluetooth => {
                let linked = s.part > 0;
                (linked, if linked { self.signal } else { None })
            }
        }
    }

    /// The hero's picture made for radio `r`'s state, if it changed.
    fn hero_pic(&mut self, cx: &Ctx, r: Radio, s: &State) {
        let (linked, pct) = self.signal_of(r, s);
        let key = 0x8000
            | u16::from(r == Radio::Bluetooth) << 12
            | u16::from(linked) << 9
            | u16::from(pct.is_some()) << 8
            | u16::from(pct.unwrap_or(0).min(100));
        let want = (key, cx.look.light);
        if self.gauge.is_some_and(|(_, p, l)| (p, l) == want) {
            return;
        }
        let Some(pics) = cx.pics else { return };
        if let Some((old, _, _)) = self.gauge.take() {
            pics.free(old);
        }
        let look = Look {
            on: kit::painted(cx, FOCUS),
            off: kit::track(cx),
            light: cx.look.light,
        };
        self.gauge = signal_pic(pics, r, linked, pct, look).map(|p| (p, key, cx.look.light));
    }

    /// The hero's art, the same for both radios: the well with its gauge
    /// and symbol at the left, the percent under it (a dim word with no
    /// link or no read yet), the words beside.
    fn art_hero(&self, f: &mut Frame, cx: &Ctx, hero: Rect, r: Radio, s: &State) {
        let art_r = Rect::new(hero.x + 14, hero.y + 6, ART as u16, ART as u16);
        if let Some((p, _, _)) = self.gauge {
            f.push(Cmd::Pic {
                x: art_r.x,
                y: art_r.y as i16,
                pic: p,
            });
        }
        let (linked, pct) = self.signal_of(r, s);
        let mut t = [0u8; 4];
        let (col, word): (_, &[u8]) = match (linked, pct) {
            (true, Some(v)) => (kit::TEXT, super::percent(v, &mut t)),
            (true, None) => (DIM, b"LINKED"),
            (false, _) if r == Radio::WiFi && !self.wifi => (DIM, b"OFF"),
            (false, _) => (DIM, b"NO LINK"),
        };
        let under = Rect::new(art_r.x, art_r.y, art_r.w, art_r.h);
        let font = if col == kit::TEXT {
            cx.fonts.ui
        } else {
            cx.fonts.label
        };
        kit::centred(f, under, hero.y + TALL - 9, font, col, word);
        words(f, cx, hero, 112, r, s);
    }
}

/// The hero's well's side (px): both radios'.
const ART: i32 = 80;

/// The colors a hero's picture is drawn in.
#[derive(Clone, Copy)]
struct Look {
    /// Lit: the glow's blue.
    on: crate::Argb,
    /// Unlit: the track.
    off: crate::Argb,
    /// The light look.
    light: bool,
}

/// The Bluetooth rune's distance (1/16 px) at `(x, y)` about its centre,
/// `h` (1/16 px) tall: its six strokes (the stem, the two pointed loops to
/// the right, the two arms to the left).
fn rune_d(x: i32, y: i32, h: i32) -> i32 {
    let (h2, h4, w) = (h / 2, h / 4, h / 4);
    let pts: [(i32, i32); 6] = [(-w, -h4), (w, h4), (0, h2), (0, -h2), (w, -h4), (-w, h4)];
    let mut best = i32::MAX;
    for k in 0..5 {
        best = best.min(seg_d2(x, y, pts[k], pts[k + 1]));
    }
    best.isqrt()
}

/// The angle of `(x, y)` (y down) clockwise from straight up, in 1/4096
/// turn (an octant's arctangent to within 0.3 degrees).
fn turn(x: i32, y: i32) -> i32 {
    let (ax, ay) = (x.abs(), y.abs());
    let (lo, hi) = (ax.min(ay), ax.max(ay).max(1));
    let t = lo * 1024 / hi; // 0..1024
    // atan(t) in 1/4096 turn: t/8 turn plus 0.0435 t(1 - t)
    let a = t * 512 / 1024 + 178 * t * (1024 - t) / (1024 * 1024);
    // from up, clockwise
    let a = if ax > ay { 1024 - a } else { a };
    match (x >= 0, y <= 0) {
        (true, true) => a,
        (true, false) => 2048 - a,
        (false, false) => 2048 + a,
        (false, true) => 4096 - a,
    }
}

/// A colour at `c` sixteenths of its alpha.
fn cover(col: crate::Argb, c: i32) -> crate::Argb {
    if c <= 0 {
        0
    } else {
        (col & 0x00FF_FFFF) | (((col >> 24) * c.min(16) as u32 / 16) << 24)
    }
}

/// `top` over `under` (both premultiplied by nothing: straight alpha).
fn over(top: crate::Argb, under: crate::Argb) -> crate::Argb {
    let ta = top >> 24;
    if ta == 0 {
        return under;
    }
    let ua = under >> 24;
    let oa = ta + ua * (255 - ta) / 255;
    if oa == 0 {
        return 0;
    }
    let ch = |s: u32| {
        let (t, u) = ((top >> s) & 0xFF, (under >> s) & 0xFF);
        // at most 255: the two truncations can round a channel to 256,
        // which carried into the next and drew white as near black
        ((t * ta + u * ua * (255 - ta) / 255) / oa).min(255) << s
    };
    oa << 24 | ch(16) | ch(8) | ch(0)
}

/// The Wi-Fi symbol's distance (1/16 px) at `(x, y)` about the well's
/// centre: the dot at its foot and two arcs opening upward, 45 degrees
/// either side of upright, with round ends; 36 px across and 32 tall, its
/// middle on the centre (the rune's twin in size and stroke).
fn fan_d(x: i32, y: i32) -> i32 {
    // the arcs' centre: the dot's, 12 px under the well's
    let (dx, dy) = (x, y - 12 * 16);
    let d = (dx * dx + dy * dy).isqrt();
    // the dot, 5 px across: its edge as a stroke's line
    let mut best = (d - 40 + 16).max(0);
    for r in [13 * 16, 24 * 16] {
        let arc = if -dy >= dx.abs() {
            (d - r).abs()
        } else {
            // the nearer end, at 45 degrees
            let e = r * 181 / 256;
            to(dx, dy, e, -e).min(to(dx, dy, -e, -e))
        };
        best = best.min(arc);
    }
    best
}

/// The distance (1/16 px) between two points' offsets.
fn to(x: i32, y: i32, ax: i32, ay: i32) -> i32 {
    let (dx, dy) = (x - ax, y - ay);
    (dx * dx + dy * dy).isqrt()
}

/// A hero's picture, [`ART`] square: the glass well, its ring filled to
/// `pct` (none: unlit), and radio `r`'s symbol (lit
/// while `linked`). Edges blended by coverage; made once per change (a
/// few times a minute at most: the signal is told on a move of 3%).
fn signal_pic(
    pics: &rp_app::Pics,
    r: Radio,
    linked: bool,
    pct: Option<u8>,
    look: Look,
) -> Option<rp_app::Pic> {
    // the gauge's part of 4096
    let part = i32::from(pct.unwrap_or(0).min(100)) * 4096 / 100;
    let p = pics.alloc(ART as u16, ART as u16)?;
    let mid = ART * 8;
    // the well's radius, the gauge's band (1/16 px)
    let (rw, g0, g1) = (39 * 16, 34 * 16, 39 * 16);
    let well = if look.light { 0x55FF_FFFF } else { 0x40FF_FFFF };
    let sym_col = if linked { look.on } else { look.off };
    pics.write(p, |px| {
        for y in 0..ART {
            for x in 0..ART {
                let (fx, fy) = (x * 16 + 8 - mid, y * 16 + 8 - mid);
                let d = (fx * fx + fy * fy).isqrt();
                let inside = (rw - d + 8).clamp(0, 16);
                if inside == 0 {
                    px[(y * ART + x) as usize] = 0;
                    continue;
                }
                // the well: glass, its rim light, its gloss on top
                let mut out = cover(well, inside);
                let lit = |c: i32| cover(look.on, c);
                let unlit = |c: i32| cover(look.off, c);
                // the ring, filled clockwise from the top
                let c = ((d - g0).min(g1 - d) + 8).clamp(0, 16).min(inside);
                if c > 0 {
                    let on = turn(fx, fy) < part;
                    out = over(if on { lit(c) } else { unlit(c) }, out);
                }
                let rim = (d - (rw - 24) + 8).clamp(0, 16).min(inside);
                out = over(cover(0x70FF_FFFF, rim / 2), out);
                let (gx, gy) = (fx, fy + 19 * 16);
                let e = (gx * gx / 3 + gy * gy).isqrt();
                let g = ((17 * 16 - e) / 14).clamp(0, 16).min(inside);
                out = over(cover(0x40FF_FFFF, g), out);
                // the symbol: about 36 px, 6 px strokes
                let sd = match r {
                    Radio::WiFi => fan_d(fx, fy),
                    Radio::Bluetooth => rune_d(fx, fy, 40 * 16),
                };
                let sc = (48 + 8 - sd).clamp(0, 16);
                if sc > 0 {
                    out = over(cover(sym_col, sc), out);
                }
                px[(y * ART + x) as usize] = out;
            }
        }
    });
    Some(p)
}

/// The squared distance (1/256 px) from point `(x, y)` to segment `a`-`b`
/// (all in 1/16 px): the nearest point on it first, then the distance. In
/// 32 bits: the hero's 96 x 88 px keep every product under 2^31 (the
/// rune's longest segment squared 0.7 M, times a side's 1,024).
fn seg_d2(x: i32, y: i32, a: (i32, i32), b: (i32, i32)) -> i32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (x - a.0, y - a.1);
    let len2 = (dx * dx + dy * dy).max(1);
    let t = (px * dx + py * dy).clamp(0, len2);
    let (ex, ey) = (px - dx * t / len2, py - dy * t / len2);
    ex * ex + ey * ey
}

fn words(f: &mut Frame, cx: &Ctx, hero: Rect, at: u16, r: Radio, s: &State) {
    let (tx, tw) = (hero.x + at, hero.w - at - 12);
    let label: &[u8] = if r == Radio::WiFi {
        b"WI-FI"
    } else {
        b"BLUETOOTH"
    };
    kit::text(f, tx, hero.y + 26, cx.fonts.label, tint::WEATHER, label);
    kit::fitted(f, tx, hero.y + 52, cx.fonts.ui, kit::TEXT, s.head, tw);
    kit::fitted(f, tx, hero.y + 76, cx.fonts.ui, DIM, s.note, tw);
    kit::fitted(f, tx, hero.y + 98, cx.fonts.label, DIM, s.more, tw);
}

/// The hero's picture, as the program keeps it.
pub(crate) type Gauge = Option<(Pic, u16, bool)>;

#[cfg(test)]
mod art_tests {
    use super::*;

    #[test]
    fn white_over_white_stays_white_at_every_strength() {
        // The gloss's rings (2026-12-11): a channel rounded to 256 carried
        // into the next and drew white over white as near black.
        for a in 1..=255u32 {
            for b in [0x40u32, 0x55, 0x80, 0xFF] {
                let o = over(a << 24 | 0x00FF_FFFF, b << 24 | 0x00FF_FFFF);
                assert_eq!(
                    o & 0x00FF_FFFF,
                    0x00FF_FFFF,
                    "{a:#x} over {b:#x}: {o:#010x}"
                );
            }
        }
    }

    #[test]
    fn the_ring_lights_the_signals_share_of_its_round_for_both_radios() {
        extern crate std;
        use std::{boxed::Box, vec};
        const CLASSES: [(u16, u16, u8); 1] = [(ART as u16, ART as u16, 1)];
        let pics = rp_app::Pics::new(
            Box::leak(vec![0; rp_app::Pics::words(&CLASSES)].into_boxed_slice()),
            &CLASSES,
        );
        let (on, off) = (0xFF00_80FF, 0xFF80_8080);
        let look = Look {
            on,
            off,
            light: true,
        };
        for r in [Radio::WiFi, Radio::Bluetooth] {
            for pct in [0u8, 25, 72, 100] {
                let p = signal_pic(&pics, r, true, Some(pct), look).unwrap();
                // the ring's middle (36.5 px out): its lit share
                let (mut lit, mut all) = (0, 0);
                pics.read(p, |px| {
                    for k in 0..720 {
                        let a = k as f64 * core::f64::consts::TAU / 720.0;
                        let x = (40.0 + 36.5 * a.sin()) as usize;
                        let y = (40.0 - 36.5 * a.cos()) as usize;
                        let c = px[y * ART as usize + x];
                        if c >> 24 > 0x80 {
                            all += 1;
                            // the lit blue against the grey track, under
                            // the gloss's tint too: by hue
                            lit += usize::from((c & 0xFF) > (c >> 16 & 0xFF) + 0x30);
                        }
                    }
                });
                let share = lit * 100 / all.max(1);
                assert!(
                    share.abs_diff(usize::from(pct)) <= 3,
                    "{r:?} {pct}%: {share}% lit"
                );
                pics.free(p);
            }
        }
    }

    #[test]
    fn both_symbols_sit_inside_the_gauge_and_on_the_centre() {
        // the symbols' ink (stroke reach 3.5 px) within the ring's inside
        // edge, and their middles within 2 px of the well's
        for r in [Radio::WiFi, Radio::Bluetooth] {
            let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
            for y in -ART / 2..ART / 2 {
                for x in -ART / 2..ART / 2 {
                    let (fx, fy) = (x * 16 + 8, y * 16 + 8);
                    let d = match r {
                        Radio::WiFi => fan_d(fx, fy),
                        Radio::Bluetooth => rune_d(fx, fy, 40 * 16),
                    };
                    if d < 48 {
                        let ring = (fx * fx + fy * fy).isqrt();
                        assert!(ring < 33 * 16, "{r:?} ink at ({x}, {y}) reaches the ring");
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
            }
            assert!(
                (x0 + x1).abs() <= 4 && (y0 + y1).abs() <= 4,
                "{r:?}: {x0}..{x1}, {y0}..{y1}"
            );
            assert!(y1 - y0 >= 30, "{r:?} {} px tall", y1 - y0);
        }
    }
}
