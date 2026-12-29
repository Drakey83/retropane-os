//! Today's card slot (R665, the community's; mock-ups A-C in
//! `xtask/src/switcher_mockups.rs`).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile stacked its Today
//! items as rows until the screen ran out, so a fifth plug-in pushed the
//! rest off the bottom; SPB Mobile Shell and Android page widgets, but by
//! a swipe that on our Today already turns the carousel. Ours: the one
//! glass panel under the forecast pages through the cards chosen in
//! Settings > Today's cards, in their order, by the dots under it (a tap,
//! or Enter on them by the D-pad): Today keeps its layout and its 60 fps
//! sky whatever is added, and every card is one tap from its app. Windows
//! Mobile's own plug-ins join the list as cards once the compatibility
//! layer runs them (ADR-0016).

use rp_app::radio::{BtNow, WifiNow};
use rp_app::system::TodayCard;
use rp_draw::Rect;

use crate::{CALENDAR_PANEL, DIM, Frame, GLASS_LEFT, GLASS_RIGHT, Shell, TEXT, Target, panel};

/// The dots under the panel: the slot's pages (one target, sized for the
/// stylus).
pub(crate) const DOTS: Rect = Rect::new(
    CALENDAR_PANEL.x + CALENDAR_PANEL.w / 2 - 80,
    CALENDAR_PANEL.y + CALENDAR_PANEL.h + 4,
    160,
    30,
);

/// The Wireless program's place in the OS's list (`PROGRAMS` in rp-today).
pub const WIRELESS_PROGRAM: u8 = 7;

impl Shell {
    /// How many cards the slot pages through.
    pub(crate) fn cards(&self) -> u8 {
        self.system.today.shown().count() as u8
    }

    /// The card shown now.
    pub(crate) fn today_card(&self) -> TodayCard {
        let n = self.cards().max(1);
        self.system
            .today
            .shown()
            .nth(usize::from(self.card_at % n))
            .unwrap_or(TodayCard::Agenda)
    }

    /// The next card turned to (the dots' tap or Enter).
    pub(crate) fn next_card(&mut self) {
        let n = self.cards().max(1);
        self.card_at = (self.card_at % n + 1) % n;
        self.dirty(CALENDAR_PANEL);
        self.dirty(DOTS);
    }

    /// The radios as the OS last saw them.
    #[must_use]
    pub const fn radios(&self) -> rp_app::radio::Now {
        self.radios
    }

    /// The radios as the OS sees them now (each pass; redrawn only on a
    /// change, and only while the Wireless card shows). Whether a frame
    /// is owed.
    pub fn set_radios(&mut self, now: rp_app::radio::Now) -> bool {
        if self.radios == now {
            return false;
        }
        // the title bar's Bluetooth rune: off, on, or a device connected
        let rune = |b: rp_app::radio::BtNow| match b {
            rp_app::radio::BtNow::Off => 0,
            rp_app::radio::BtNow::On => 1,
            rp_app::radio::BtNow::Connected { .. } => 2,
        };
        let titled = rune(self.radios.bt) != rune(now.bt);
        if titled {
            self.dirty(super::TITLE_CLOCK);
        }
        self.radios = now;
        // the network the OS is on is known, not news: a join is said by
        // its note, as it happens (R724), never again by a state told
        if let rp_app::radio::WifiNow::Joined { name, len, .. } = now.wifi {
            let n = usize::from(len).min(name.len());
            self.radio_net = Some(super::radio_notice::net_hash(&name[..n]));
        }
        let shown = self.today_card() == TodayCard::Wireless;
        if shown {
            self.dirty(CALENDAR_PANEL);
        }
        self.wl_radios_changed();
        self.radio_map_changed();
        // The desktop's widget: told, and drawn again if it shows it.
        self.tell_desk_system();
        if self.desk_home() {
            self.desk_tick();
        }
        titled || shown || self.wl_card_up()
    }

    /// The slot: the card shown, and the dots when there are more.
    pub(crate) fn card_slot(&self, f: &mut Frame) {
        match self.today_card() {
            TodayCard::Agenda => self.calendar_panel(f),
            TodayCard::Wireless => self.wireless_card(f),
        }
        let n = self.cards();
        if n > 1 {
            self.press_under(f, Target::Cards);
            let at = self.card_at % n;
            let step = 18;
            let x0 = DOTS.x + DOTS.w / 2 - (u16::from(n) * step) / 2 + 5;
            for k in 0..n {
                let on = k == at;
                let d = if on { 10 } else { 8 };
                let x = x0 + u16::from(k) * step + (10 - d) / 2;
                let y = DOTS.y + DOTS.h / 2 - d / 2;
                // tinted over the card under it: a translucent dot filled
                // would set the wallpaper behind it (R755's fill audit)
                f.push(rp_draw::Cmd::Tint {
                    r: Rect::new(x, y, d, d),
                    color: if on { TEXT } else { DIM },
                });
            }
            self.decorate(f, Target::Cards);
        }
    }

    /// The Wireless card: Wi-Fi's network and Bluetooth's device (a tap
    /// opens Wireless).
    fn wireless_card(&self, f: &mut Frame) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let p = CALENDAR_PANEL;
        if self.pressed == Some(Target::Agenda) && !self.panels_off {
            panel::draw_pressed(f, p, self.glass, self.light());
        } else {
            self.glass(f, p, GLASS_LEFT, GLASS_RIGHT);
        }
        f.text(p.x + 16, p.y + 28, label, DIM, b"WIRELESS");
        let room = p.w - 112 - 16;
        let mut buf = [0u8; 56];
        let wifi: &[u8] = match self.radios.wifi {
            WifiNow::Off => b"Off",
            WifiNow::Looking => b"Looking for networks",
            WifiNow::Joined { name, len, .. } => {
                let n = usize::from(len).min(32);
                buf[..n].copy_from_slice(&name[..n]);
                &buf[..n]
            }
        };
        f.text(p.x + 16, p.y + 58, ui, DIM, b"Wi-Fi");
        let mut w_room = room;
        if let WifiNow::Joined { addr, .. } = self.radios.wifi {
            let a = rp_weather::Line::new()
                .num(i32::from(addr[0]))
                .push(b".")
                .num(i32::from(addr[1]))
                .push(b".")
                .num(i32::from(addr[2]))
                .push(b".")
                .num(i32::from(addr[3]));
            let aw = label.width(a.as_bytes());
            f.text(p.x + p.w - 16 - aw, p.y + 58, label, DIM, a.as_bytes());
            w_room -= aw + 12;
        }
        rp_app::kit::fitted(f, p.x + 112, p.y + 58, ui, TEXT, wifi, w_room);
        let mut nb = [0u8; 32];
        let bt: &[u8] = match self.radios.bt {
            BtNow::Off => b"Off",
            BtNow::On => b"On, nothing connected",
            BtNow::Connected { name, len } => {
                let n = usize::from(len).min(32);
                nb[..n].copy_from_slice(&name[..n]);
                &nb[..n]
            }
        };
        f.text(p.x + 16, p.y + 86, ui, DIM, b"Bluetooth");
        rp_app::kit::fitted(f, p.x + 112, p.y + 86, ui, TEXT, bt, room);
        self.decorate(f, Target::Agenda);
    }
}
