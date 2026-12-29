//! R1146: the widgets the picked picture didn't draw (Game, Radio, the
//! stopwatch, Radar), three looks each for the pick, laid over the real Classic
//! page beside two widgets that are built. Everything here is the kit's own
//! glass, keys and gauge, so each is what the X51v can draw.
//!
//! Iterate, don't imitate (rule 0): Vista and Windows Mobile had no game
//! or stopwatch gadget, and their radio one was a web page always running.
//! Ours stand still until a value changes: the game's facts are the
//! OS's own record, a station's name comes with the stream, and the
//! stopwatch counts from one kept time and is drawn only while it shows.

use rp_app::desktop::{Bars, Home, WeatherNow};
use rp_app::dial::{GAUGE, MASK, Part, arc_colors};
use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Image, NetAsk, Rect, Reply};
use rp_app_classic::Classic;

use crate::app_mockups::Mock;
use crate::classic_mockups::{built_desk_with, icon};
use crate::music_mockups::station_thumb;

const WHITE: Argb = keep(0xFFFF_FFFF);
/// LIVE's lamp and the dial's needle.
const RED: Argb = keep(0xFFE0_3A30);

/// The desktop itself, with a proposal laid over its page.
struct Over(Classic, u8);

impl Home for Over {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.0.softkeys()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.0.draw(f, cx);
        page(f, cx, self.1);
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.0.event(e, cx)
    }
    fn start_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.0.start_draw(f, cx);
    }
    fn start_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.0.start_event(e, cx)
    }
    fn system(&mut self, s: &rp_app::system::System) {
        self.0.system(s);
    }
    fn bars(&mut self, f: &mut Frame, b: Bars, cx: &Ctx) -> bool {
        self.0.bars(f, b, cx)
    }
    fn weather(&mut self, w: &WeatherNow) -> Reply {
        self.0.weather(w)
    }
    fn quick(&self) -> bool {
        self.0.quick()
    }
    fn area(&self) -> Rect {
        self.0.area()
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        self.0.card_ask()
    }
    fn card_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.0.card_answer(ok, body, cx)
    }
    fn restore(&mut self, kept: &[u8]) {
        self.0.restore(kept);
    }
}

/// The small widget's glass at column 0 or 1, row 0 to 2 (the desktop's
/// own cells: 120 x 94, two by two).
const fn slot(col: u16, row: u16) -> Rect {
    Rect::new(col * 240 + 6, 36 + row * 188 + 5, 228, 178)
}

fn page(f: &mut Frame, cx: &Ctx, way: u8) {
    let [game, radio, watch] = [slot(0, 0), slot(1, 0), slot(0, 1)];
    for r in [game, radio, watch] {
        kit::panel(f, cx, r);
    }
    // (the whole width, where the weather's place is)
    let wide = Rect::new(6, 417, 468, 178);
    kit::panel(f, cx, wide);
    radar(f, cx, wide, way);
    match way {
        0 => {
            game_last(f, cx, game);
            radio_one(f, cx, radio);
            watch_digits(f, cx, watch);
        }
        1 => {
            game_big(f, cx, game);
            radio_dial(f, cx, radio);
            watch_gauge(f, cx, watch);
        }
        _ => {
            game_row(f, cx, game);
            radio_saved(f, cx, radio);
            watch_laps(f, cx, watch);
        }
    }
}

fn key(f: &mut Frame, cx: &Ctx, r: Rect, on: bool, word: &[u8]) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    let c = if on { WHITE } else { TEXT };
    kit::centred(f, r, r.y + r.h / 2 + 7, cx.fonts.ui, c, word);
}

/// The key along a widget's foot (the Timer's own place).
const fn foot(r: Rect) -> Rect {
    Rect::new(r.x + 14, r.y + r.h - 56, r.w - 28, 44)
}

// ---- Game ----

fn game_last(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"GAME");
    icon(f, "Games", 64, r.x + 12, r.y + 40);
    kit::fitted(
        f,
        r.x + 88,
        r.y + 68,
        cx.fonts.ui,
        TEXT,
        b"Half-Life",
        r.w - 98,
    );
    kit::fitted(
        f,
        r.x + 88,
        r.y + 92,
        cx.fonts.ui,
        DIM,
        b"Played today",
        r.w - 98,
    );
    key(f, cx, foot(r), true, b"Play");
}

fn game_big(f: &mut Frame, cx: &Ctx, r: Rect) {
    icon(f, "Games", 64, r.x + (r.w - 64) / 2, r.y + 26);
    kit::centred(f, r, r.y + 122, cx.fonts.title, TEXT, b"Half-Life");
    kit::centred(f, r, r.y + 152, cx.fonts.ui, DIM, b"Tap to play");
}

fn game_row(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"GAMES");
    for (k, name) in [(0u16, &b"Half-Life"[..]), (1, b"Add a game")] {
        let c = Rect::new(r.x + 10, r.y + 36 + k * 68, r.w - 20, 60);
        kit::key(f, cx, c, KeyState::Rest);
        icon(
            f,
            if k == 0 { "Games" } else { "Folder" },
            48,
            c.x + 8,
            c.y + 6,
        );
        kit::fitted(f, c.x + 66, c.y + 37, cx.fonts.ui, TEXT, name, c.w - 74);
    }
}

// ---- Radio ----

fn live(f: &mut Frame, cx: &Ctx, x: u16, y: u16) {
    kit::round_rect(f, cx, Rect::new(x, y - 9, 8, 8), RED);
    kit::text(f, x + 14, y, cx.fonts.label, DIM, b"LIVE");
}

fn picture(f: &mut Frame, k: usize, size: u16, x: u16, y: u16) {
    f.push(Cmd::Image {
        x,
        y,
        img: station_thumb(k, size),
    });
}

/// Back, stop and next, as the Music widget's.
fn transport(f: &mut Frame, cx: &Ctx, r: Rect) {
    let w = (r.w - 16) / 3;
    for k in 0..3u16 {
        let c = Rect::new(r.x + k * (w + 8), r.y, w, r.h);
        kit::key(f, cx, c, if k == 1 { KeyState::On } else { KeyState::Rest });
        let ink = if k == 1 { WHITE } else { TEXT };
        let (x, y) = (c.x + c.w / 2, c.y + c.h / 2);
        if k == 1 {
            fill(f, Rect::new(x - 6, y - 6, 12, 12), ink);
            continue;
        }
        for n in 0..8u16 {
            let col = if k == 0 { x - 6 + n } else { x + 5 - n };
            fill(f, Rect::new(col, y - n, 1, 2 * n + 1), ink);
        }
        let bar = if k == 0 { x - 9 } else { x + 7 };
        fill(f, Rect::new(bar, y - 7, 2, 15), ink);
    }
}

fn radio_one(f: &mut Frame, cx: &Ctx, r: Rect) {
    picture(f, 1, 80, r.x + 14, r.y + 16);
    live(f, cx, r.x + 106, r.y + 34);
    kit::fitted(
        f,
        r.x + 106,
        r.y + 60,
        cx.fonts.ui,
        TEXT,
        b"Harbor Jazz FM",
        r.w - 116,
    );
    kit::text(f, r.x + 106, r.y + 84, cx.fonts.ui, DIM, b"Jazz");
    transport(f, cx, foot(r));
}

fn radio_dial(f: &mut Frame, cx: &Ctx, r: Rect) {
    live(f, cx, r.x + 14, r.y + 24);
    kit::right(f, r.right() - 14, r.y + 24, cx.fonts.label, DIM, b"JAZZ");
    // the tuner's ticks, a longer one at each genre
    let (mid, base) = (r.x + r.w / 2, r.y + 78);
    for k in 0..21u16 {
        let x = r.x + 14 + k * 10;
        let h = if k % 5 == 0 { 24 } else { 14 };
        f.tint(Rect::new(x, base - h, 2, h), DIM);
    }
    f.tint(Rect::new(r.x + 14, base, r.w - 28, 1), DIM);
    f.tint(Rect::new(mid - 1, base - 36, 3, 44), RED);
    kit::centred(f, r, r.y + 112, cx.fonts.ui, TEXT, b"Harbor Jazz FM");
    transport(f, cx, foot(r));
}

fn radio_saved(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::text(f, r.x + 14, r.y + 22, cx.fonts.label, DIM, b"RADIO");
    for k in 0..6u16 {
        let (x, y) = (r.x + 12 + k % 3 * 70, r.y + 32 + k / 3 * 70);
        if k == 1 {
            // the one playing: the blue glow round it
            kit::key(f, cx, Rect::new(x - 3, y - 3, 70, 70), KeyState::On);
        }
        picture(f, usize::from(k), 64, x, y);
    }
}

// ---- Stopwatch ----

fn two_keys(f: &mut Frame, cx: &Ctx, r: Rect) {
    let c = foot(r);
    let w = (c.w - 8) / 2;
    key(f, cx, Rect::new(c.x, c.y, w, c.h), true, b"Stop");
    key(f, cx, Rect::new(c.x + w + 8, c.y, w, c.h), false, b"Lap");
}

fn watch_digits(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"STOPWATCH");
    let big = cx.fonts.big;
    let w = big.width(b"2:41");
    f.text(r.x + (r.w - w) / 2, r.y + 96, big, TEXT, b"2:41");
    two_keys(f, cx, r);
}

/// The gauge's art at a share: a pixel picture of the instrument the
/// Battery and Memory widgets draw.
fn gauge(light: bool, share: u8) -> &'static Image {
    let side = usize::from(GAUGE);
    let mut px = vec![0u32; side * side];
    for k in 0..2u8 {
        let mut half = vec![0u32; side / 2 * side];
        Part::Face(k).paint(&mut half, light);
        for (y, row) in half.chunks(side / 2).enumerate() {
            let x = usize::from(k) * side / 2;
            px[y * side + x..][..side / 2].copy_from_slice(row);
        }
    }
    let [arc, shine, _] = arc_colors(light);
    for (part, color) in [(Part::Arc(share), arc), (Part::Shine(share), shine)] {
        let mut mask = vec![0u32; usize::from(MASK) * side];
        part.paint(&mut mask, light);
        for (at, p) in px.iter_mut().enumerate() {
            let (x, y) = (at % side, at / side);
            // (eight pixels a word, the first in its first byte's high half)
            let n = x % 8;
            let word = mask[y * usize::from(MASK) + x / 8];
            let cover = (word >> (n / 2 * 8 + (1 - n % 2) * 4) & 0xF) * 17;
            let mix = |s: u32| {
                let (a, b) = (*p >> s & 0xFF, color >> s & 0xFF);
                ((a * (255 - cover) + b * cover) / 255) << s
            };
            if cover > 0 {
                *p = 0xFF00_0000 | mix(16) | mix(8) | mix(0);
            }
        }
    }
    Box::leak(Box::new(Image {
        w: GAUGE,
        h: GAUGE,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

fn watch_gauge(f: &mut Frame, cx: &Ctx, r: Rect) {
    let (x, y) = (r.x + (r.w - GAUGE) / 2, r.y + 8);
    // (the ring goes round once a minute)
    f.push(Cmd::Image {
        x,
        y,
        img: gauge(cx.look.light, 68),
    });
    let mid = y + GAUGE / 2;
    kit::centred(f, r, mid + 11, cx.fonts.title, TEXT, b"2:41");
    kit::text(f, r.x + 16, r.bottom() - 12, cx.fonts.ui, TEXT, b"Stop");
    kit::right(f, r.right() - 16, r.bottom() - 12, cx.fonts.ui, DIM, b"Lap");
}

fn watch_laps(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::text(f, r.x + 14, r.y + 32, cx.fonts.title, TEXT, b"2:41");
    kit::right(
        f,
        r.right() - 14,
        r.y + 28,
        cx.fonts.label,
        DIM,
        b"STOPWATCH",
    );
    for (k, (n, t)) in (0u16..).zip([(&b"Lap 3"[..], &b"0:49"[..]), (b"Lap 2", b"0:54")]) {
        let y = r.y + 66 + k * 28;
        f.tint(Rect::new(r.x + 14, y - 22, r.w - 28, 1), 0x40FF_FFFF);
        kit::text(f, r.x + 14, y, cx.fonts.ui, DIM, n);
        kit::right(f, r.right() - 14, y, cx.fonts.ui, TEXT, t);
    }
    two_keys(f, cx, r);
}

// ---- Radar ----

/// How much of the Radar page's map `tools/widget_sheet.py` cuts out.
const MAP: (u16, u16) = (456, 166);

/// `w` of the map's columns from `from` on, its corners round as the
/// glass's are: the Radar page's own map and sample rain.
fn map(light: bool, from: u16, w: u16) -> &'static Image {
    let name = if light { "light" } else { "dark" };
    let path = crate::workspace_root().join(format!("target/radar-mock/{name}.rgb"));
    let rgb = std::fs::read(path).unwrap_or_default();
    let mut px = Vec::with_capacity(usize::from(w) * usize::from(MAP.1));
    for y in 0..MAP.1 {
        for x in 0..w {
            let at = (usize::from(y) * usize::from(MAP.0) + usize::from(from + x)) * 3;
            let c = rgb.get(at..at + 3).unwrap_or(&[60, 70, 80]);
            let rgb = u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
            let (dx, dy) = (x.min(w - 1 - x), y.min(MAP.1 - 1 - y));
            let far = |d: u16| 8.0 - f32::from(d.min(8));
            let a = (8.5 - far(dx).hypot(far(dy))).clamp(0.0, 1.0);
            px.push(((a * 255.0) as u32) << 24 | rgb);
        }
    }
    Box::leak(Box::new(Image {
        w,
        h: MAP.1,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

fn radar(f: &mut Frame, cx: &Ctx, r: Rect, way: u8) {
    let (from, w) = if way == 1 { (100, 270) } else { (0, MAP.0) };
    f.push(Cmd::Image {
        x: r.x + 6,
        y: r.y + 6,
        img: map(cx.look.light, from, w),
    });
    match way {
        0 => {
            let pill = Rect::new(r.x + 14, r.y + 14, 176, 32);
            kit::key(f, cx, pill, KeyState::Rest);
            kit::text(
                f,
                pill.x + 12,
                pill.y + 22,
                cx.fonts.ui,
                TEXT,
                b"Radar  11:00 AM",
            );
        }
        1 => {
            let x = r.x + 290;
            kit::text(f, x, r.y + 28, cx.fonts.label, DIM, b"RADAR");
            kit::text(f, x, r.y + 60, cx.fonts.title, TEXT, b"Seattle");
            kit::text(f, x, r.y + 88, cx.fonts.ui, DIM, b"11:00 AM");
            key(f, cx, Rect::new(x, r.bottom() - 58, 164, 44), true, b"Play");
        }
        _ => {
            let bar = Rect::new(r.x + 14, r.bottom() - 52, r.w - 28, 38);
            kit::key(f, cx, bar, KeyState::Rest);
            let mid = bar.y + bar.h / 2;
            for n in 0..8u16 {
                let h = 2 * (7 - n) + 1;
                fill(f, Rect::new(bar.x + 16 + n * 2, mid - (7 - n), 2, h), TEXT);
            }
            kit::text(f, bar.x + 44, mid + 7, cx.fonts.ui, TEXT, b"11:00 AM");
            let (x, w) = (bar.x + 140, bar.w - 158);
            f.tint(Rect::new(x, mid - 1, w, 3), DIM);
            kit::round_rect(
                f,
                cx,
                Rect::new(x + w * 2 / 3, mid - 8, 8, 16),
                keep(0xFF3D_9BFF),
            );
        }
    }
}

/// A solid mark.
fn fill(f: &mut Frame, r: Rect, color: Argb) {
    f.push(Cmd::Fill { r, color });
}

/// Every look, each on the desktop's page in both looks.
pub fn mocks() -> Vec<Mock> {
    let mut out = Vec::new();
    for (way, key) in (0u8..).zip(["a", "b", "c"]) {
        for dark in [false, true] {
            let tail = if dark { "-dark" } else { "" };
            out.push(Mock {
                name: Box::leak(format!("r1146-more-{key}{tail}").into_boxed_str()),
                what: "R1146: Game, Radio, the stopwatch and Radar on Classic's page",
                prepare: Box::new(move |s| {
                    // (its pictures are the PC's own, no app's to send)
                    s.set_guard(rp_app::guard::mocked);
                    let desk = Classic::new(rp_app::system::System::DEFAULT);
                    built_desk_with(s, dark, "", &[], Box::leak(Box::new(Over(desk, way))));
                    // (a built one beside them: the clock's digits)
                    let mut kept = vec![2u8, 0, 0, 3, 2, 12, 5, 9];
                    kept.extend([0; 13]);
                    kept.extend([1, 1]);
                    kept.extend([0x40 | 5, 10 | 2 << 5, 1]);
                    s.restore_desk(&kept);
                    s.set_battery(rp_shell::Battery {
                        mv: 3900,
                        docked: false,
                        level: 82,
                    });
                }),
            });
        }
    }
    out
}
