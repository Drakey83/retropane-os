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

use super::{Kind, Radio, Security, Wireless, bars, dec, join, percent};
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

/// How the Wi-Fi page's hero shows the signal (the owner, kit os-0018,
/// 2026-12-11: "redo the status hero for wifi, a circle like that doesnt
/// make sense for signal strengths"; three ways for his pick, the
/// Bluetooth page keeps its ring for the headset's battery).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WifiArt {
    /// The Wi-Fi symbol drawn large: the dot and three arcs, lit by
    /// strength, its word under it.
    Fan,
    /// Four signal bars drawn large, the word under them.
    Bars,
    /// No picture: the network's words, the strength as a word and a
    /// number at the right, a glass meter along the card's foot.
    Meter,
}

/// How the Bluetooth page's hero shows the device (the owner, kit
/// os-0019, 2026-12-11: "bt hero doesnt make sense either"; the ring was
/// the connected device's battery; three ways for his pick).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BtArt {
    /// The ring, as before.
    Ring,
    /// A battery drawn large, filled to the device's charge, the percent
    /// under it.
    Battery,
    /// No picture: the device's words, its battery as a number and a
    /// glass meter at the right.
    Meter,
}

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
    /// The gauge's centre.
    centre: &'a [u8],
    /// Under the centre.
    under: &'a [u8],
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
        let mut c = [0u8; 8];
        let mut h = [0u8; 32];
        let s = self.hero_state(cx, r, &mut a, &mut b, &mut c, &mut h);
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
        c: &'a mut [u8; 8],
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
                        centre: b"OFF",
                        under: b"",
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
                        centre: b"--",
                        under: b"",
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
                            centre: b"",
                            // inside the ring: the bars over the word
                            // (EXCELLENT ran across the ring's edge)
                            under: b"SIGNAL",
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
                // sound goes), one with a battery before one without.
                let first = self
                    .devs
                    .iter()
                    .flatten()
                    .filter(|d| d.connected)
                    .min_by_key(|d| (d.kind != Kind::Headset, d.battery.is_none()));
                match (self.bt, first) {
                    (false, _) => State {
                        head: b"Off",
                        note: b"The radio sleeps",
                        more: b"",
                        part: 0,
                        centre: b"OFF",
                        under: b"",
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
                        centre: b"--",
                        under: b"",
                        bars: None,
                        nums,
                    },
                    (true, Some(d)) => {
                        let kind: &[u8] = match d.kind {
                            Kind::Keyboard => b"Keyboard",
                            Kind::Mouse => b"Mouse",
                            Kind::Headset => b"The OS's sound plays here",
                            Kind::Other => b"Connected",
                        };
                        let mut k = join(a, &[kind]);
                        if d.battery.is_some() && d.kind != Kind::Headset {
                            k += join(&mut a[k..], &[b", battery"]);
                        }
                        let m = if connected > 1 {
                            let mut t = [0u8; 4];
                            join(
                                b,
                                &[b"And ", dec(connected - 1, &mut t), b" more connected"],
                            )
                        } else {
                            0
                        };
                        let (part, centre, under): (u16, &[u8], &[u8]) = match d.battery {
                            Some(v) => {
                                let mut t = [0u8; 4];
                                let p = percent(v, &mut t);
                                c[..p.len()].copy_from_slice(p);
                                (u16::from(v.min(100)) * 256 / 100, &c[..p.len()], b"")
                            }
                            None => (256, b"ON", b"CONNECTED"),
                        };
                        let hn = join(h, &[d.name()]);
                        State {
                            head: &h[..hn],
                            note: &a[..k],
                            more: &b[..m],
                            part,
                            centre,
                            under,
                            bars: None,
                            nums,
                        }
                    }
                }
            }
        }
    }

    /// A: the ring, the words beside it, three numbers under.
    fn gauge_hero(&mut self, f: &mut Frame, cx: &Ctx, y: i32, r: Radio, s: &State) -> i32 {
        let t = tint::WEATHER;
        let art = (r == Radio::WiFi).then_some(self.wifi_art);
        let bt_flat = r == Radio::Bluetooth && self.bt_art != BtArt::Ring;
        // the picture's key: the fan's own (its lit parts), the ring's part
        let key = match art {
            Some(WifiArt::Fan) => 0x8000 | u16::from(s.bars.unwrap_or(0)),
            _ => s.part,
        };
        let want = (key, cx.look.light);
        if self.gauge.is_none_or(|(_, p, l)| (p, l) != want)
            && let Some(pics) = cx.pics
        {
            if let Some((old, _, _)) = self.gauge.take() {
                pics.free(old);
            }
            self.gauge = match art {
                Some(WifiArt::Fan) => fan(
                    pics,
                    s.bars.unwrap_or(0),
                    kit::painted(cx, FOCUS),
                    kit::track(cx),
                ),
                Some(_) => None,
                None => kit::ring(pics, 96, 10, s.part, kit::painted(cx, t), kit::track(cx)),
            }
            .map(|p| (p, key, cx.look.light));
        }
        if self.list.shows(self.view(), y, i32::from(TALL))
            && let Ok(sy) = u16::try_from(y)
        {
            let hero = Rect::new(MARGIN, sy, WIDE, TALL);
            kit::card(f, cx, hero, b"", t);
            let dial = Rect::new(hero.x + 8, hero.y + 8, 96, 96);
            if let Some(a) = art {
                self.wifi_hero(f, cx, hero, dial, a, s);
            } else if bt_flat {
                self.bt_hero(f, cx, hero, dial, s);
            } else {
                if let Some((p, _, _)) = self.gauge {
                    f.push(Cmd::Pic {
                        x: dial.x,
                        y: dial.y as i16,
                        pic: p,
                    });
                }
                kit::centred(f, dial, dial.y + 58, cx.fonts.num, kit::TEXT, s.centre);
                kit::centred(f, dial, dial.y + 76, cx.fonts.label, DIM, s.under);
                words(f, cx, hero, 120, r, s);
            }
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
            let art = Rect::new(hero.x + 16, hero.y + 20, 88, 72);
            match s.bars {
                Some(n) => big_bars(f, cx, art, n),
                None => battery(f, cx, art, s),
            }
            words(f, cx, hero, 120, r, s);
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
            let mut c = [0u8; 8];
            let mut h = [0u8; 32];
            let s = self.hero_state(cx, r, &mut a, &mut b, &mut c, &mut h);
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

    /// The Wi-Fi hero's way ([`WifiArt`]).
    pub fn set_wifi_art(&mut self, a: WifiArt) {
        self.wifi_art = a;
    }

    /// The Bluetooth hero's way ([`BtArt`]).
    pub fn set_bt_art(&mut self, a: BtArt) {
        self.bt_art = a;
    }

    /// The Bluetooth page's hero by [`BtArt`] (not the ring): the device's
    /// battery shown as a battery, or as words and a meter.
    fn bt_hero(&self, f: &mut Frame, cx: &Ctx, hero: Rect, art_r: Rect, s: &State) {
        // the battery's part of 256 where the device has one (`centre`
        // holds its percent then)
        let has = s.part > 0 && s.part < 256 || s.centre.ends_with(b"%");
        let low = has && s.part < 52;
        let fill = if low {
            kit::painted(cx, 0xFFD0_3A2A)
        } else {
            kit::painted(cx, FOCUS)
        };
        match self.bt_art {
            BtArt::Ring => {}
            BtArt::Battery => {
                if has {
                    // the body 72 x 36 with its nub, a 3 px glass rim, the
                    // charge filled inside
                    let body = Rect::new(art_r.x + 8, art_r.y + 20, 72, 36);
                    kit::round_rect(f, cx, body, kit::track(cx));
                    kit::round_rect(
                        f,
                        cx,
                        Rect::new(body.x + body.w, body.y + 11, 6, 14),
                        kit::track(cx),
                    );
                    let inner = Rect::new(body.x + 4, body.y + 4, body.w - 8, body.h - 8);
                    let w = (u32::from(inner.w) * u32::from(s.part.min(256)) / 256) as u16;
                    if w > 0 {
                        kit::round_rect(
                            f,
                            cx,
                            Rect::new(inner.x, inner.y, w.max(4), inner.h),
                            fill,
                        );
                    }
                    kit::centred(f, art_r, art_r.y + 86, cx.fonts.ui, kit::TEXT, s.centre);
                } else {
                    kit::centred(f, art_r, art_r.y + 58, cx.fonts.num, kit::TEXT, s.centre);
                    kit::centred(f, art_r, art_r.y + 76, cx.fonts.label, DIM, s.under);
                }
                words(f, cx, hero, 120, Radio::Bluetooth, s);
            }
            BtArt::Meter => {
                words(f, cx, hero, 16, Radio::Bluetooth, s);
                if has {
                    let right = hero.x + hero.w - 16;
                    kit::right(f, right, hero.y + 52, cx.fonts.ui, kit::TEXT, s.centre);
                    kit::right(f, right, hero.y + 94, cx.fonts.label, DIM, b"BATTERY");
                    let track = Rect::new(right - 128, hero.y + 62, 128, 8);
                    kit::round_rect(f, cx, track, kit::track(cx));
                    let w = (u32::from(track.w) * u32::from(s.part.min(256)) / 256) as u16;
                    if w > 0 {
                        kit::round_rect(
                            f,
                            cx,
                            Rect::new(track.x, track.y, w.max(4), track.h),
                            fill,
                        );
                    }
                }
            }
        }
    }
}

/// The hero's words right of its art: the radio, the big word, two lines.
impl Wireless {
    /// The Wi-Fi page's hero by [`WifiArt`]: the signal shown as signal.
    fn wifi_hero(&self, f: &mut Frame, cx: &Ctx, hero: Rect, art_r: Rect, art: WifiArt, s: &State) {
        let bars = s.bars.unwrap_or(0);
        // the word: from the received strength where the details have
        // it, else from the bars
        let dbm = self.info.map(|i| i.dbm).filter(|&d| d != 0 && bars > 0);
        let word: &[u8] = match (dbm, bars) {
            (Some(d), _) => super::signal_word_caps(d),
            (None, 4) => b"EXCELLENT",
            (None, 3) => b"GOOD",
            (None, 2) => b"FAIR",
            (None, 1) => b"WEAK",
            (None, _) => b"",
        };
        match art {
            WifiArt::Fan => {
                if let Some((p, _, _)) = self.gauge {
                    f.push(Cmd::Pic {
                        x: art_r.x,
                        y: (art_r.y + 4) as i16,
                        pic: p,
                    });
                }
                kit::centred(f, art_r, art_r.y + 94, cx.fonts.label, DIM, word);
                words(f, cx, hero, 120, Radio::WiFi, s);
            }
            WifiArt::Bars => {
                big_bars(f, cx, Rect::new(art_r.x + 14, art_r.y + 12, 68, 60), bars);
                kit::centred(f, art_r, art_r.y + 94, cx.fonts.label, DIM, word);
                words(f, cx, hero, 120, Radio::WiFi, s);
            }
            WifiArt::Meter => {
                words(f, cx, hero, 16, Radio::WiFi, s);
                if bars > 0 || dbm.is_some() {
                    let right = hero.x + hero.w - 16;
                    // the strength in dBm, as the details show it
                    let mut t = [0u8; 16];
                    let mut dd = [0u8; 4];
                    let n = match dbm {
                        Some(d) => {
                            let v = super::dec(u8::try_from(-i16::from(d)).unwrap_or(0), &mut dd);
                            join(&mut t, &[b"-", v, b" dBm"])
                        }
                        None => 0,
                    };
                    kit::right(f, right, hero.y + 52, cx.fonts.ui, kit::TEXT, word);
                    kit::right(f, right, hero.y + 94, cx.fonts.label, DIM, &t[..n]);
                    // the meter: a glass track, filled to the strength
                    // (-90 dBm empty, -40 full; the bars' quarters without
                    // the details)
                    // at the right under the word, clear of the network's lines
                    let track = Rect::new(right - 128, hero.y + 62, 128, 8);
                    kit::round_rect(f, cx, track, kit::track(cx));
                    let part = match dbm {
                        Some(d) => (i32::from(d) + 90).clamp(0, 50) as u16 * 256 / 50,
                        None => u16::from(bars) * 64,
                    };
                    let w = (u32::from(track.w) * u32::from(part) / 256) as u16;
                    if w > 0 {
                        kit::round_rect(
                            f,
                            cx,
                            Rect::new(track.x, track.y, w, track.h),
                            kit::painted(cx, FOCUS),
                        );
                    }
                }
            }
        }
    }
}

/// The Wi-Fi symbol, 96 x 88: a dot and three arcs opening upward at 90
/// degrees, the first `lit` (of four) in `on`, the rest in `off`, edges
/// blended by coverage; drawn once per strength, kept as a picture.
fn fan(pics: &rp_app::Pics, lit: u8, on: crate::Argb, off: crate::Argb) -> Option<rp_app::Pic> {
    const W: i32 = 96;
    const H: i32 = 88;
    let p = pics.alloc(W as u16, H as u16)?;
    pics.write(p, |px| {
        // the centre: the dot's, at the foot's middle (in 1/16 px)
        let (cx0, cy0) = (W * 8, (H - 12) * 16);
        // each part's band of radii (px): the dot, then the arcs
        let bands: [(i32, i32); 4] = [(0, 10), (20, 32), (42, 54), (64, 76)];
        for y in 0..H {
            for x in 0..W {
                let dx = x * 16 + 8 - cx0;
                let dy = cy0 - (y * 16 + 8);
                let d2 = dx * dx + dy * dy;
                let mut d = (dx.abs().max(dy.abs()) + dx.abs().min(dy.abs()) / 2).max(1);
                for _ in 0..4 {
                    d = (d + d2 / d) / 2;
                }
                let mut out = 0u32;
                for (k, &(r0, r1)) in bands.iter().enumerate() {
                    // radial cover: inside r0..r1 with a 1 px blend each side
                    let inner = if r0 == 0 {
                        16
                    } else {
                        (d - r0 * 16).clamp(0, 16)
                    };
                    let outer = (r1 * 16 - d).clamp(0, 16);
                    let mut c = inner.min(outer);
                    // the arcs' sides at 45 degrees from upright (the dot whole)
                    if k > 0 {
                        let side = ((dy - dx.abs()) * 11 / 16).clamp(0, 16);
                        c = c.min(side);
                    }
                    if c > 0 {
                        let col = if (k as u8) < lit { on } else { off };
                        out = (col & 0x00FF_FFFF) | (((col >> 24) * c as u32 / 16) << 24);
                        break;
                    }
                }
                px[(y * W + x) as usize] = out;
            }
        }
    });
    Some(p)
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

/// The signal's four bars, large, in `r` (the lit ones in the glow's blue).
fn big_bars(f: &mut Frame, cx: &Ctx, r: Rect, n: u8) {
    let w = (r.w - 3 * 6) / 4;
    for k in 0..4u16 {
        let h = r.h * (k + 1) / 4;
        let b = Rect::new(r.x + k * (w + 6), r.y + r.h - h, w, h);
        let c = if k < u16::from(n) {
            kit::painted(cx, FOCUS)
        } else {
            kit::track(cx)
        };
        kit::round_rect(f, cx, b, c);
    }
}

/// A battery drawn in `r`: its body filled to the device's level (or a
/// full one for "connected" with no level), the level written under it.
fn battery(f: &mut Frame, cx: &Ctx, r: Rect, s: &State) {
    let body = Rect::new(r.x, r.y + 8, r.w - 8, 40);
    let nub = Rect::new(body.x + body.w, body.y + 12, 6, 16);
    for g in [0u16, 1] {
        f.push(Cmd::Outline {
            r: Rect::new(body.x + g, body.y + g, body.w - 2 * g, body.h - 2 * g),
            color: DIM,
        });
    }
    f.push(Cmd::Fill { r: nub, color: DIM });
    let inner = body.w - 8;
    let fill = u32::from(inner) * u32::from(s.part.min(256)) / 256;
    if fill > 0 {
        let c = if s.part < 52 { kit::AMBER } else { kit::DONE };
        f.push(Cmd::Fill {
            r: Rect::new(body.x + 4, body.y + 4, fill as u16, body.h - 8),
            color: kit::painted(cx, c),
        });
    }
    kit::centred(
        f,
        Rect::new(r.x, r.y, body.w, r.h),
        r.y + r.h,
        cx.fonts.label,
        DIM,
        s.centre,
    );
}

/// The hero's picture, as the program keeps it.
pub(crate) type Gauge = Option<(Pic, u16, bool)>;
