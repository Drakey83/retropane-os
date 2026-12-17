//! Bluetooth and Wi-Fi one tap away (R843; the owner, kit os-0041,
//! 2026-12-17: "there need to be an easier way to get to bt and wifi
//! setting"; and with it "no clear way to connect my headset").
//!
//! Found (survey, 2026-12-17): Windows Mobile 5 put the radios in the
//! Comm Manager (Start, Settings, Connections, a grid of switches) and in
//! the title bar's connectivity bubble (a tap on the antenna mark: the
//! network, Wireless Manager behind a link), both small stylus targets;
//! iOS's Control Center (a swipe from the corner) has the radios beside
//! the sound, a long press opening each; Android's quick settings (a pull
//! from the top) are a strip of round keys, a long press for the page;
//! SPB Shell's Now screen had a row of switches on Today.
//!
//! Iterate (rule 0): ours stays where the owner already looks, the title
//! bar on every screen, never behind a gesture; the sheet is the same
//! glass as the volume's (his pick C), sized for a thumb and the D-pad;
//! and it carries what he asked for by name, the headset's CONNECT and
//! the network, not only two switches. Three layouts for his pick (a look
//! question): A, the bar's radio marks open their own sheet; B, the
//! speaker's sheet grows the radios; C, a strip of three keys. Only the
//! layout he picks gets its keys and the D-pad; the rest go.

use rp_app::radio::{BtNow, WifiNow};
use rp_draw::{Cmd, Frame, Rect};

use super::{DIM, FOCUS, ON_TEXT, Shell, TEXT, W};

/// The layouts drawn for the owner's pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// A: the bar's radio marks open one sheet of their own.
    Own,
    /// B: the speaker's sheet with the radios under the sound.
    WithVolume,
    /// C: a strip of three keys under the bar.
    Strip,
}

/// A's sheet, under the title bar.
const OWN: Rect = Rect::new(8, 40, W - 16, 246);
/// B's rows, under the volume's card (`volume::CARD`).
const WITH: Rect = Rect::new(
    8,
    super::volume::CARD.y + super::volume::CARD.h + 6,
    W - 16,
    112,
);
/// C's strip.
const STRIP: Rect = Rect::new(8, 40, W - 16, 100);

impl Shell {
    /// R843's layouts drawn for the owner's pick (`None`: none).
    pub fn set_radio_sheet_preview(&mut self, l: Option<Layout>) {
        self.radio_sheet = match l {
            None => 0,
            Some(Layout::Own) => 1,
            Some(Layout::WithVolume) => 2,
            Some(Layout::Strip) => 3,
        };
    }

    /// The headset's name and whether it is connected (none paired: None).
    fn headset_words(&self) -> (&[u8], bool) {
        match &self.radios.bt {
            BtNow::Connected { name, len } => (&name[..usize::from(*len).min(name.len())], true),
            _ => (b"Headset", false),
        }
    }

    /// The network's name, or what Wi-Fi is doing.
    fn network_words(&self) -> &[u8] {
        match &self.radios.wifi {
            WifiNow::Joined { name, len, .. } => &name[..usize::from(*len).min(name.len())],
            WifiNow::Off => b"Off",
            _ => b"Looking",
        }
    }

    /// A key with a word at its left and a state at its right.
    fn sheet_key(&self, f: &mut Frame, r: Rect, word: &[u8], state: &[u8], lit: bool) {
        let label = self.fonts.label;
        let look = self.program_look();
        f.push(Cmd::Panel {
            r,
            art: if lit { look.on } else { look.key },
            cut: 0,
            left: 0,
        });
        f.text(r.x + 14, r.y + r.h / 2 + 5, label, TEXT, word);
        let w = label.width(state);
        f.text(
            r.x + r.w.saturating_sub(14 + w),
            r.y + r.h / 2 + 5,
            label,
            if lit { ON_TEXT } else { DIM },
            state,
        );
    }

    /// The glass a sheet lies on (the volume's way, R755).
    fn sheet_glass(&self, f: &mut Frame, r: Rect) {
        f.push(Cmd::Tint {
            r,
            color: super::APP_TITLE_LEFT,
        });
        super::panel::draw(f, r, self.glass, self.light());
    }

    /// The layout picked for the preview over the screen.
    pub(crate) fn radio_sheet_scene(&self, f: &mut Frame) {
        let l = match self.radio_sheet {
            1 => Layout::Own,
            2 => Layout::WithVolume,
            3 => Layout::Strip,
            _ => return,
        };
        let (bt, wifi) = (
            !matches!(self.radios.bt, BtNow::Off),
            !matches!(self.radios.wifi, WifiNow::Off),
        );
        let (head, joined) = self.headset_words();
        let net = self.network_words();
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let half = (W - 16 - 24) / 2;
        match l {
            Layout::Own => {
                let c = OWN;
                self.sheet_glass(f, c);
                f.text(c.x + 16, c.y + 30, label, DIM, b"WIRELESS");
                // Bluetooth: the switch, the headset's connect
                f.text(c.x + 16, c.y + 62, label, DIM, b"BLUETOOTH");
                let row = |y: u16, i: u16| Rect::new(c.x + 8 + i * (half + 8), y, half, 40);
                self.sheet_key(
                    f,
                    row(c.y + 70, 0),
                    b"BLUETOOTH",
                    if bt { b"ON" } else { b"OFF" },
                    bt,
                );
                self.sheet_key(
                    f,
                    row(c.y + 70, 1),
                    head,
                    if joined { b"" } else { b"CONNECT" },
                    joined,
                );
                // Wi-Fi: the switch, the network
                f.text(c.x + 16, c.y + 134, label, DIM, b"WI-FI");
                self.sheet_key(
                    f,
                    row(c.y + 142, 0),
                    b"WI-FI",
                    if wifi { b"ON" } else { b"OFF" },
                    wifi,
                );
                self.sheet_key(f, row(c.y + 142, 1), net, b"NETWORKS", false);
                // the full pages
                self.sheet_key(f, row(c.y + 194, 0), b"BLUETOOTH SETTINGS", b"", false);
                self.sheet_key(f, row(c.y + 194, 1), b"WI-FI SETTINGS", b"", false);
            }
            Layout::WithVolume => {
                let c = WITH;
                self.sheet_glass(f, c);
                f.text(c.x + 16, c.y + 26, label, DIM, b"WIRELESS");
                let row = |y: u16, i: u16| Rect::new(c.x + 8 + i * (half + 8), y, half, 36);
                self.sheet_key(
                    f,
                    row(c.y + 34, 0),
                    b"BLUETOOTH",
                    if bt { b"ON" } else { b"OFF" },
                    bt,
                );
                self.sheet_key(
                    f,
                    row(c.y + 34, 1),
                    head,
                    if joined { b"" } else { b"CONNECT" },
                    joined,
                );
                self.sheet_key(
                    f,
                    row(c.y + 74, 0),
                    b"WI-FI",
                    if wifi { b"ON" } else { b"OFF" },
                    wifi,
                );
                self.sheet_key(f, row(c.y + 74, 1), net, b"NETWORKS", false);
            }
            Layout::Strip => {
                let c = STRIP;
                self.sheet_glass(f, c);
                let kw = (c.w - 16 - 16) / 3;
                let look = self.program_look();
                for (i, (word, state, lit)) in [
                    (&b"WI-FI"[..], net, wifi),
                    (
                        &b"BLUETOOTH"[..],
                        if bt { &b"On"[..] } else { &b"Off"[..] },
                        bt,
                    ),
                    (
                        head,
                        if joined {
                            &b"Connected"[..]
                        } else {
                            &b"Connect"[..]
                        },
                        joined,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(c.x + 8 + i as u16 * (kw + 8), c.y + 10, kw, 58);
                    f.push(Cmd::Panel {
                        r,
                        art: if lit { look.on } else { look.key },
                        cut: 0,
                        left: 0,
                    });
                    f.text(
                        r.x + 10,
                        r.y + 22,
                        label,
                        if lit { ON_TEXT } else { TEXT },
                        word,
                    );
                    f.text(
                        r.x + 10,
                        r.y + 44,
                        ui,
                        if lit { ON_TEXT } else { DIM },
                        state,
                    );
                }
                f.text(
                    c.x + 16,
                    c.y + c.h - 6,
                    label,
                    DIM,
                    b"HOLD A KEY FOR ITS SETTINGS",
                );
                let _ = FOCUS;
            }
        }
    }
}
