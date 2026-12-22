//! R940: LegacySync's app on the X51v (the owner 2026-12-21: "should there
//! be a LegacySync companion app that runs on the Axim, I cant remember how
//! it works on WM"). Three layouts for his pick, drawn with the kit's own
//! parts (`cargo xtask ui-preview`, `r940-sync-*`), both looks.
//!
//! Found (research, 2026-12-21): Windows Mobile 5's Start > Programs >
//! ActiveSync showed the link's state ("Connected" / "Not connected"), the
//! last sync's time, two keys (Sync, Stop) and a Menu (Connect via
//! Bluetooth, Add server source, Schedule, Options: what syncs); the work
//! itself ran by itself on docking, so the app was mostly a status screen.
//! It never said which PC, over what, or why a sync failed.
//!
//! Iterate, don't imitate (rule 0): ours names the PC and how it is
//! reached (the dock, the home Wi-Fi, or away through Tailscale), the last
//! sync and what it moved, each kind's state, and the hub's services that
//! run through the PC (internet over the dock, Spotify, covers, updates),
//! each with its own state, so "PC can't be reached" says which part
//! failed. Syncing stays automatic (R826: synced as things change); Sync
//! now is there for the impatient, Stop for a sync that runs long.
//!
//! - **A, Status first**: a hero card with the PC, the link and SYNC NOW;
//!   what syncs as six small tiles; what goes through the PC as rows.
//! - **B, Tabs**: Status / Sync / Through PC chips (the Wireless app's
//!   tabs); Status shows the three ways to reach the PC with the one in
//!   use lit, the last sync and SYNC NOW.
//! - **C, ActiveSync's screen, modernized**: WM5's own layout (the state,
//!   the time, Sync and Stop) with a list of what the last syncs did.
#![allow(clippy::too_many_lines)] // mock-up drawing: one screen a function

use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Argb, Ctx, Frame, MARGIN, Program, Rect, WIDE};

/// A good state's mark.
const OK: Argb = 0xFF5B_C27A;

/// The three layouts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// A: the hero card, tiles and rows.
    Status,
    /// B: three tabs, Status shown.
    Tabs,
    /// C: Windows Mobile's screen, modernized.
    Classic,
}

/// One layout of LegacySync's app.
pub struct Sync(pub Layout);

/// A state's mark: a small lit square before a word.
fn mark(f: &mut Frame, cx: &Ctx, x: u16, y: u16, c: Argb) {
    kit::round_rect(f, cx, Rect::new(x, y, 10, 10), c);
}

/// A grouped card of rows (title, note, value) with a good mark before
/// each value; the y under it.
fn rows(f: &mut Frame, cx: &Ctx, y: u16, list: &[(&[u8], &[u8], &[u8])]) -> u16 {
    let g = kit::group(f, cx, MARGIN, y, WIDE, list.len() as u16, 0);
    for (k, &(title, note, value)) in list.iter().enumerate() {
        let r = kit::group_row(g, k as u16);
        kit::row_words(f, cx, r, 0, title, note, value, DIM);
    }
    g.y + g.h + 10
}

/// The PC and its link in a hero card `h` tall, SYNC NOW at its right when
/// `key`; the y under it.
fn hero(f: &mut Frame, cx: &Ctx, y: u16, h: u16, key: bool) -> u16 {
    let r = Rect::new(MARGIN, y, WIDE, h);
    kit::panel(f, cx, r);
    kit::text(f, r.x + 16, r.y + 22, cx.fonts.label, DIM, b"CONNECTED TO");
    kit::text(f, r.x + 16, r.y + 52, cx.fonts.title, TEXT, b"DESKTOP-PC");
    mark(f, cx, r.x + 16, r.y + 66, OK);
    kit::text(f, r.x + 32, r.y + 76, cx.fonts.ui, TEXT, b"Over the dock");
    if h >= 110 {
        kit::text(
            f,
            r.x + 16,
            r.y + 100,
            cx.fonts.ui,
            DIM,
            b"Synced 10:41 PM, 3 changes",
        );
    }
    if key {
        let k = Rect::new(r.x + r.w - 156, r.y + (h - 52) / 2, 140, 52);
        kit::gel(f, cx, k, b"SYNC NOW", true);
    }
    y + h + 10
}

impl Program for Sync {
    fn title(&self) -> &'static str {
        "LegacySync"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Sync", "Menu")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::WEATHER)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let summary: &[u8] = match self.0 {
            Layout::Classic => b"Connected",
            _ => b"Synced 10:41 PM with DESKTOP-PC",
        };
        let mut y = kit::large_title(f, cx, kit::BAND_TOP, b"LegacySync", summary, tint::WEATHER);
        match self.0 {
            Layout::Status => {
                y = hero(f, cx, y + 4, 116, true);
                kit::section(f, cx, y, b"WHAT SYNCS", DIM);
                y += 26;
                let kinds: [(&[u8], &[u8]); 6] = [
                    (b"CALENDAR", b"Up to date"),
                    (b"CONTACTS", b"2 in"),
                    (b"TASKS", b"Up to date"),
                    (b"NOTES", b"1 out"),
                    (b"MUSIC", b"312 songs"),
                    (b"PICTURES", b"Up to date"),
                ];
                let tw = (WIDE - 2 * 8) / 3;
                for (k, (label, value)) in kinds.iter().enumerate() {
                    let r = Rect::new(
                        MARGIN + (k as u16 % 3) * (tw + 8),
                        y + (k as u16 / 3) * 58,
                        tw,
                        50,
                    );
                    kit::key(f, cx, r, KeyState::Rest);
                    kit::text(f, r.x + 12, r.y + 20, cx.fonts.label, DIM, label);
                    kit::text(f, r.x + 12, r.y + 42, cx.fonts.ui, TEXT, value);
                }
                y += 2 * 58 + 2;
                kit::section(f, cx, y, b"THROUGH YOUR PC", DIM);
                rows(
                    f,
                    cx,
                    y + 26,
                    &[
                        (b"Internet", b"Shared over the dock", b"On"),
                        (b"Spotify", b"Signed in on the PC", b"Ready"),
                    ],
                );
            }
            Layout::Tabs => {
                kit::chips(
                    f,
                    cx,
                    Rect::new(MARGIN, y + 2, WIDE, 40),
                    &[b"STATUS", b"SYNC", b"THROUGH PC"],
                    0,
                    tint::WEATHER,
                );
                y += 52;
                y = hero(f, cx, y, 96, false);
                kit::section(f, cx, y, b"HOW IT REACHES THE PC", DIM);
                y += 26;
                let ways: [(&[u8], &[u8]); 3] = [
                    (b"DOCK", b"In use"),
                    (b"HOME WI-FI", b"Ready"),
                    (b"AWAY", b"Tailscale"),
                ];
                let tw = (WIDE - 2 * 8) / 3;
                for (k, (label, value)) in ways.iter().enumerate() {
                    let r = Rect::new(MARGIN + k as u16 * (tw + 8), y, tw, 64);
                    kit::key(f, cx, r, if k == 0 { KeyState::On } else { KeyState::Rest });
                    kit::centred(f, r, r.y + 26, cx.fonts.label, TEXT, label);
                    kit::centred(
                        f,
                        r,
                        r.y + 50,
                        cx.fonts.ui,
                        if k == 0 { TEXT } else { DIM },
                        value,
                    );
                }
                y += 74;
                kit::section(f, cx, y, b"LAST SYNC", DIM);
                y += 26;
                let g = kit::group(f, cx, MARGIN, y, WIDE, 1, 0);
                let r = kit::group_row(g, 0);
                kit::row_words(
                    f,
                    cx,
                    r,
                    0,
                    b"10:41 PM",
                    b"2 contacts in, 1 note out",
                    b"",
                    DIM,
                );
                y = g.y + g.h + 10;
                kit::gel(f, cx, Rect::new(MARGIN, y, WIDE, 48), b"SYNC NOW", true);
            }
            Layout::Classic => {
                let r = Rect::new(MARGIN, y + 4, WIDE, 132);
                kit::panel(f, cx, r);
                mark(f, cx, r.x + 16, r.y + 18, OK);
                kit::text(
                    f,
                    r.x + 34,
                    r.y + 28,
                    cx.fonts.ui,
                    TEXT,
                    b"Connected to DESKTOP-PC",
                );
                kit::text(
                    f,
                    r.x + 16,
                    r.y + 54,
                    cx.fonts.ui,
                    DIM,
                    b"Synchronized: 10:41 PM, over the dock",
                );
                let half = (r.w - 32 - 12) / 2;
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.x + 16, r.y + 70, half, 48),
                    b"SYNC",
                    true,
                );
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.x + 28 + half, r.y + 70, half, 48),
                    b"STOP",
                    false,
                );
                y = r.y + r.h + 10;
                kit::section(f, cx, y, b"LATELY", DIM);
                rows(
                    f,
                    cx,
                    y + 26,
                    &[
                        (b"10:41 PM", b"2 contacts in, 1 note out", b""),
                        (b"9:05 PM", b"Everything up to date", b""),
                        (b"7:30 PM", b"3 songs onto the card", b""),
                        (b"6:12 PM", b"Spotify signed in on the PC", b""),
                    ],
                );
            }
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
