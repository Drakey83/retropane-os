//! R778: volume in the title bar, on every screen (the owner 2026-12-13,
//! kit os-0030: "I couldnt find a permanent (which is how it should be)
//! dropdown that has a sound slider to turn the volume up and down. see
//! windows mobile"). The four layouts are drawn by the shell itself
//! (`rp_shell::volume`, the code the pick ships); this file is only the
//! screen behind them, an app as any other.
//!
//! Found (research, 2026-12-13): Windows Mobile 5's speaker icon in the
//! navigation bar, tapped from any program, dropped a small box under it:
//! a Volume slider and On / Vibrate / Off (Off mutes every system sound
//! and saves power). Small targets, a stylus' box. Android's volume keys
//! drop a slider at the screen's edge with an output and a mute key; iOS
//! puts it in Control Center behind a swipe.
//!
//! Iterate, don't imitate (rule 0): the speaker stays where WM had it, in
//! the title bar on every screen (apps, Today, Classic), so it is always
//! one tap away (never behind a gesture), its icon showing the level
//! (bars) or muted; the sheet is the OS's glass, sized for a thumb and the
//! D-pad (left and right step the level, Enter mutes), one volume for the
//! player and the chimes, set in the codec (no CPU a sample) or on the
//! headset itself (AVRCP absolute volume). The X51v has no vibrator, so
//! WM's three become Sound on and Mute. Four ways to lay it out (the
//! fourth: a row in the shade); the owner picks.

use rp_app::kit::{self, FOCUS, TEXT};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Program, Rect, WIDE};

/// Now Playing's place (any app is the same) under the volume's layouts.
#[derive(Default)]
pub struct Behind;

impl Program for Behind {
    fn title(&self) -> &'static str {
        "Music"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Menu")
    }
    fn accent(&self) -> Option<Argb> {
        Some(FOCUS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title_at(
            f,
            cx,
            i32::from(kit::BAND_TOP),
            b"Music",
            b"Now playing",
            FOCUS,
        );
        kit::panel(f, cx, Rect::new(MARGIN, 120, WIDE, 330));
        for k in 0..4u16 {
            f.push(Cmd::Tint {
                r: Rect::new(MARGIN, 462 + k * 22, WIDE, 16),
                color: kit::alpha(TEXT, 0x18),
            });
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
