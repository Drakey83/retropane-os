//! R1145: the VPN's switch in LegacySync's app on the X51v (2026-12-25;
//! the picks: LegacySync its own way out, the X51v a real device that may
//! leave by any machine the user allows). Three choices, each on the app's
//! picked page (R940, A: The link), in the app frame.
//!
//! - **A, The route**: a tab of its own; the X51v, the way and the PC it
//!   leaves from drawn, the switch under them, every way out listed.
//! - **B, The key**: a tab of its own; one large round key, what it does
//!   beside it, every way out listed.
//! - **C, On the first page**: no tabs; the switch a row on the page
//!   itself, the ways out one tap further.
//!
//! Each on, off, and stopped (the PC not found: the internet is blocked). Findings:
//! docs/design/tailscale.md.
#![allow(
    clippy::type_complexity,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // mock-up drawing: rows as tuples; pictures painted on the PC

use std::sync::OnceLock;

use rp_app::kit::{self, AMBER, DIM, DONE, TEXT};
use rp_app::menu::Menu;
use rp_app::{Argb, Ctx, Frame, MARGIN, Program, Rect, WIDE};
use rp_draw::Image;

use crate::classic_mockups::icon;
use crate::sync_mockups::{Layout, Paint, Sync, TINT, axim, dot, image, pc};

/// The PC at a row's size, 32 x 30, in the large one's material.
pub(crate) fn small_pc() -> &'static Image {
    static P: OnceLock<&'static Image> = OnceLock::new();
    P.get_or_init(|| {
        let (light, dark) = ([0.86, 0.89, 0.92, 1.], [0.42, 0.46, 0.51, 1.]);
        let mut p = Paint::new(32, 30);
        p.put([13., 21., 19., 27.], 0.5, dark, light);
        p.put([8., 26., 24., 29.], 1.5, light, dark);
        p.put([0.5, 1., 31.5, 22.5], 2.5, light, dark);
        p.put(
            [2., 2.5, 30., 21.],
            1.5,
            [0.1, 0.12, 0.15, 1.],
            [0.05, 0.06, 0.08, 1.],
        );
        p.put(
            [3., 3.5, 29., 20.],
            1.,
            [0.55, 0.83, 1.0, 1.0],
            [0.05, 0.28, 0.62, 1.0],
        );
        p.done()
    })
}

/// The large key, a glass ball `N` px wide in a metal rim: dark at its
/// middle, lit from its foot, the light's reflection over its top half. One
/// picture, painted once a state.
fn ball(state: State) -> &'static Image {
    const N: usize = 136;
    static B: [OnceLock<&'static Image>; 3] = [const { OnceLock::new() }; 3];
    let (k, deep, lit) = match state {
        State::On => (0, [0.02, 0.16, 0.42], [0.36, 0.82, 1.0]),
        State::Off => (1, [0.13, 0.15, 0.18], [0.50, 0.56, 0.62]),
        State::Stopped => (2, [0.38, 0.17, 0.0], [1.0, 0.72, 0.22]),
    };
    B[k].get_or_init(|| {
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
        };
        let half = N as f32 / 2.0;
        let mut px = vec![0u32; N * N];
        for (i, o) in px.iter_mut().enumerate() {
            let (x, y) = (
                ((i % N) as f32 + 0.5 - half) / half,
                ((i / N) as f32 + 0.5 - half) / half,
            );
            let d = x.hypot(y);
            let edge = |r: f32| ((r - d) * half + 0.5).clamp(0.0, 1.0);
            // the rim, light above and dark below, then a dark seat
            let rim = mix([0.93, 0.95, 0.97], [0.36, 0.40, 0.45], (y + 1.0) / 2.0);
            let mut c = mix(rim, [0.03, 0.04, 0.05], edge(0.92));
            // the ball: deep at the middle, its foot lit through the glass
            let foot = 1.0 - (x * 0.95).hypot((y - 0.95) * 0.85);
            let body = mix(deep, lit, (foot * 1.25).max(0.0).powf(1.2));
            let body = mix(body, lit, ((d - 0.62) * 1.1).max(0.0));
            c = mix(c, body, edge(0.88));
            // the reflection: an ellipse over the top half, fading down
            let e = (x / 0.74).hypot((y + 0.44) / 0.40);
            let g = ((1.0 - e) * 14.0).clamp(0.0, 1.0) * (0.62 - (y + 0.84) * 0.62);
            c = mix(c, [1.0; 3], g.max(0.0));
            let v = |f: f32| (f * 255.0).round() as u32;
            *o = v(edge(1.0)) << 24 | v(c[0]) << 16 | v(c[1]) << 8 | v(c[2]);
        }
        Box::leak(Box::new(Image {
            w: N as u16,
            h: N as u16,
            px: Box::leak(px.into_boxed_slice()),
        }))
    })
}

/// The three choices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A: the way drawn.
    Route,
    /// B: one large key.
    Key,
    /// C: a row on the first page.
    First,
}

/// How it stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Everything goes through.
    On,
    /// The Wi-Fi's own internet.
    Off,
    /// On, the PC not found: the internet is blocked.
    Stopped,
}

/// One choice in one state.
pub struct Vpn {
    choice: Choice,
    state: State,
}

impl Vpn {
    /// `choice`, standing at `state`.
    pub const fn new(choice: Choice, state: State) -> Self {
        Self { choice, state }
    }

    /// The state's word, what it means, and its color.
    const fn words(&self) -> (&'static [u8], &'static [u8], Argb) {
        match self.state {
            State::On => (b"On", b"Internet goes through your PC", DONE),
            State::Off => (b"Off", b"The Wi-Fi's own internet", DIM),
            State::Stopped => (b"Stopped", b"Internet is blocked", AMBER),
        }
    }

    /// The machines that offer a way out, the chosen one lit.
    fn exits(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        kit::section(f, cx, y, b"GOES THROUGH", TINT);
        let lost = self.state == State::Stopped;
        let used = self.state == State::On;
        let list: [(&[u8], &[u8], &[u8], Argb); 2] = [
            (
                b"DESKTOP-PC",
                b"LegacySync on it",
                if lost {
                    b"NOT FOUND"
                } else if used {
                    b"IN USE"
                } else {
                    b"CHOSEN"
                },
                if lost {
                    AMBER
                } else if used {
                    DONE
                } else {
                    TEXT
                },
            ),
            (b"LAPTOP", b"Tailscale's app on it", b"READY", DIM),
        ];
        let g = kit::group(f, cx, MARGIN, y + 24, WIDE, 2, 44);
        for (k, (title, note, value, c)) in list.into_iter().enumerate() {
            let r = kit::group_row(g, k as u16);
            image(f, r.x + 12, r.y + 11, small_pc());
            kit::row_words(f, cx, r, 44, title, note, value, c);
        }
    }

    /// A: the two machines and the way between them.
    fn route(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        let on = self.state == State::On;
        let h = Rect::new(MARGIN, y, WIDE, 164);
        kit::panel(f, cx, h);
        image(f, h.x + 14, h.y + 12, axim());
        image(f, h.x + h.w - 148 - 16, h.y + 20, pc(on));
        let (x0, x1, ly) = (h.x + 108, h.x + h.w - 172, h.y + 76);
        crate::sync_mockups::draw_way(f, x0, ly, on, false);
        let mid = Rect::new(x0, h.y, x1 - x0, h.h);
        let (word, c): (&[u8], _) = match self.state {
            State::On => (b"SEALED", TINT),
            State::Off => (b"NOT USED", DIM),
            State::Stopped => (b"PC NOT FOUND", AMBER),
        };
        kit::centred(f, mid, ly - 20, cx.fonts.label, c, word);
        if on {
            kit::centred(f, mid, ly + 32, cx.fonts.label, DIM, b"DIRECT");
        }
        self.row(f, cx, h.y + h.h + 8);
        self.exits(f, cx, h.y + h.h + 8 + 112 + 6);
    }

    /// The switch's row: the state, what it means, the key.
    fn row(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        let (word, note, _) = self.words();
        let g = kit::group(f, cx, MARGIN, y, WIDE, 2, 0);
        automatic(f, cx, kit::group_row(g, 1));
        let r = kit::group_row(g, 0);
        let mut s = *b"VPN             ";
        s[4..4 + word.len()].copy_from_slice(&word.to_ascii_lowercase());
        let room = Rect::new(r.x, r.y, r.w - self.key_w() - 16, r.h);
        kit::row_words(f, cx, room, 0, &s[..4 + word.len()], note, b"", DIM);
        self.gel(f, cx, r);
    }

    /// The switch key's width: with the way out lost it says what a tap
    /// does (the pick 3 A, 2026-12-25).
    const fn key_w(&self) -> u16 {
        if matches!(self.state, State::Stopped) {
            188
        } else {
            76
        }
    }

    /// The kit's switch key at a row's right (the Wireless app's).
    fn gel(&self, f: &mut Frame, cx: &Ctx, r: Rect) {
        let w = self.key_w();
        let k = Rect::new(r.x + r.w - 12 - w, r.y + 9, w, 34);
        let (word, on): (&[u8], bool) = match self.state {
            State::On => (b"ON", true),
            State::Off => (b"OFF", false),
            State::Stopped => (b"TURN OFF TUNNEL", true),
        };
        kit::gel(f, cx, k, word, on);
    }

    /// B: one large round key, its meaning beside it.
    fn key(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        let (word, note, c) = self.words();
        let h = Rect::new(MARGIN, y, WIDE, 164);
        kit::panel(f, cx, h);
        image(f, h.x + 16, h.y + 14, ball(self.state));
        let at = Rect::new(h.x + 16, h.y + 14, 136, 136);
        let w: &[u8] = if self.state == State::Off {
            b"OFF"
        } else {
            b"ON"
        };
        kit::centred(f, at, at.y + 82, cx.fonts.title, kit::keep(0xFFFF_FFFF), w);
        let (tx, tw) = (h.x + 168, h.w - 180);
        kit::text(f, tx, h.y + 46, cx.fonts.title, TEXT, word);
        let mut ty = h.y + 78;
        kit::wrap(cx.fonts.ui, note, tw, &mut |l| {
            kit::text(f, tx, ty, cx.fonts.ui, TEXT, l);
            ty += 24;
        });
        let state: &[u8] = match self.state {
            State::On => b"DIRECT TO DESKTOP-PC",
            State::Off => b"NOT CONNECTED",
            State::Stopped => b"LOOKING FOR IT",
        };
        if self.state == State::Stopped {
            let k = Rect::new(tx, h.y + 108, tw, 40);
            kit::gel(f, cx, k, b"TURN OFF TUNNEL", true);
        } else {
            dot(f, cx, tx, h.y + 129, c);
            kit::text(f, tx + 18, h.y + 139, cx.fonts.label, DIM, state);
        }
        self.exits(f, cx, h.y + h.h + 10);
        let g = kit::group(f, cx, MARGIN, h.y + h.h + 10 + 24 + 112 + 10, WIDE, 1, 0);
        automatic(f, cx, kit::group_row(g, 0));
    }
}

impl Program for Vpn {
    fn title(&self) -> &'static str {
        "LegacySync"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        match (self.choice, self.state) {
            (Choice::First, _) => ("Back", "Sync"),
            (_, State::Off) => ("Back", "Turn on"),
            _ => ("Back", "Turn off"),
        }
    }
    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        // (as on the X51v: R663's plain look, no line beside the title)
        kit::set_plain(true);
        let y = kit::CONTENT.y;
        if self.choice == Choice::First {
            let mut page = Sync::new(Layout::Link, true);
            page.vpn = Some(self.state);
            page.draw(f, cx);
            return;
        }
        let live: &[u8] = match self.state {
            State::On => b"VPN on, through DESKTOP-PC",
            State::Off => b"VPN off",
            State::Stopped => b"VPN stopped, DESKTOP-PC not found",
        };
        kit::large_title(f, cx, kit::BAND_TOP, b"LegacySync", live, TINT);
        Menu::new().key(f, cx);
        if self.choice == Choice::Route {
            self.route(f, cx, y);
        } else {
            self.key(f, cx, y);
        }
        kit::foot_keys(f, cx, &[b"Sync", b"VPN"], 1);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// The setting that starts off (the pick 4 C, 2026-12-25).
fn automatic(f: &mut Frame, cx: &Ctx, r: Rect) {
    let room = Rect::new(r.x, r.y, r.w - 92, r.h);
    kit::row_words(
        f,
        cx,
        room,
        0,
        b"Automatic away from home",
        b"On by itself on other Wi-Fi",
        b"",
        DIM,
    );
    let k = Rect::new(r.x + r.w - 88, r.y + 9, 76, 34);
    kit::gel(f, cx, k, b"OFF", false);
}

/// C's rows on the first page: the switch, then what the PC does.
pub(crate) fn first_rows(f: &mut Frame, cx: &Ctx, y: u16, state: State) {
    let v = Vpn::new(Choice::First, state);
    let (word, note, _) = v.words();
    let g = kit::group(f, cx, MARGIN, y, WIDE, 2, 44);
    let r = kit::group_row(g, 0);
    icon(f, "Browser", 32, r.x + 12, r.y + 10);
    let mut s = *b"VPN             ";
    s[4..4 + word.len()].copy_from_slice(&word.to_ascii_lowercase());
    let room = Rect::new(r.x, r.y, r.w - v.key_w() - 16, r.h);
    kit::row_words(f, cx, room, 44, &s[..4 + word.len()], note, b"", DIM);
    v.gel(f, cx, r);
    let r = kit::group_row(g, 1);
    icon(f, "Media", 32, r.x + 12, r.y + 10);
    kit::row_words(
        f,
        cx,
        r,
        44,
        b"Spotify, Recordings",
        b"Through your PC",
        b"READY",
        DONE,
    );
}
