//! Running Programs (C10, the vote of 2026-12-04; mock-up D of
//! `xtask/src/switcher_mockups.rs`): the open apps in a glass list over
//! Classic's home, with Activate, Stop and Stop All.
//!
//! Rule 0: WM5 kept it three levels down (Settings, System, Memory), names
//! only, in the order they were started. Ours is a tap on the status bar
//! away, the last used first, with each app's icon and what it is on; the
//! stylus and the D-pad both reach every row and key.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::desktop::STOP_ALL;

/// Rows it can hold: every app there is.
const ROWS: usize = rp_app::system::APPS.len();
/// The panel.
const PANEL: Rect = Rect::new(8, 40, W - 16, 556);
/// A row's place down the panel at most, and the air between two. Every app
/// open at once, however many there are, stands above the keys with no
/// scroll: the rows share what the panel has.
const PITCH: u16 = 47;
const AIR: u16 = 3;
/// A row's height at most.
const ROW_H: u16 = PITCH - AIR;
/// The first row's top in the panel, under its title.
const TOP: u16 = 54;

/// The list's keys, in order.
const KEYS: [&[u8]; 3] = [b"Activate", b"Stop", b"Stop All"];

/// The list while it is up.
#[derive(Clone, Copy)]
pub(super) struct List {
    rows: [Option<Running>; ROWS],
    /// The app chosen.
    at: u8,
    /// The key the D-pad is on: Enter presses it.
    key: u8,
    /// What the stylus went down on.
    press: Option<Hit>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Row(u8),
    Key(u8),
    /// Outside the panel: leaves.
    Away,
    /// The panel itself: nothing.
    Glass,
}

/// Row `k` of `n`.
const fn row(k: u8, n: u8) -> Rect {
    let share = (key_at(0).y - PANEL.y - TOP) / if n > 0 { n as u16 } else { 1 };
    let pitch = if share < PITCH { share } else { PITCH };
    let y = PANEL.y + TOP + k as u16 * pitch;
    // (all thirteen open: the air goes to the rows, their icons whole)
    let air = match pitch {
        37.. => AIR,
        36 => AIR - 1,
        _ => 1,
    };
    Rect::new(PANEL.x + 8, y, PANEL.w - 16, pitch - air)
}

const fn key_at(k: u8) -> Rect {
    Rect::new(PANEL.x + 12 + k as u16 * 150, PANEL.bottom() - 56, 138, 44)
}

impl List {
    pub(super) const NONE: Self = Self {
        rows: [None; ROWS],
        at: 0,
        key: 0,
        press: None,
    };

    pub(super) fn up(&self) -> bool {
        self.rows[0].is_some()
    }

    /// The apps open now; the row chosen stays where it was.
    pub(super) fn set(&mut self, list: &[Running]) {
        let at = if self.up() { self.at } else { 0 };
        let key = if self.up() { self.key } else { 0 };
        *self = Self::NONE;
        for (to, r) in self.rows.iter_mut().zip(list) {
            *to = Some(*r);
        }
        self.at = at.min(self.n().saturating_sub(1));
        self.key = key;
    }

    fn n(&self) -> u8 {
        self.rows.iter().flatten().count() as u8
    }

    fn hit(&self, x: u16, y: u16) -> Hit {
        if let Some(k) = (0..self.n()).find(|&k| row(k, self.n()).contains_point(x, y)) {
            Hit::Row(k)
        } else if let Some(k) = (0..3).find(|&k| key_at(k).contains_point(x, y)) {
            Hit::Key(k)
        } else if PANEL.contains_point(x, y) {
            Hit::Glass
        } else {
            Hit::Away
        }
    }

    /// Key `k` pressed for the row chosen.
    fn act(&mut self, k: u8) -> Reply {
        let Some(r) = self.rows.get(usize::from(self.at)).copied().flatten() else {
            return Reply::Nothing;
        };
        match k {
            0 => {
                *self = Self::NONE;
                Reply::Open(Place::App(r.app))
            }
            1 => Reply::Stop(r.app),
            _ => Reply::Stop(STOP_ALL),
        }
    }

    fn leave(&mut self) -> Reply {
        *self = Self::NONE;
        Reply::Redraw
    }

    pub(super) fn event(&mut self, e: Event) -> Reply {
        match e {
            Event::PenDown { x, y } => {
                self.press = Some(self.hit(x, y));
                Reply::Redraw
            }
            Event::PenUp { x, y } => {
                let down = self.press.take();
                let up = self.hit(x, y);
                match up {
                    _ if down != Some(up) => Reply::Redraw,
                    // a tap chooses; another on the one chosen opens it
                    Hit::Row(k) if k == self.at => self.act(0),
                    Hit::Row(k) => {
                        self.at = k;
                        Reply::Redraw
                    }
                    Hit::Key(k) => self.act(k),
                    Hit::Away => self.leave(),
                    Hit::Glass => Reply::Redraw,
                }
            }
            Event::Key(Key::Up) => {
                self.at = self.at.saturating_sub(1);
                Reply::Redraw
            }
            Event::Key(Key::Down) => {
                self.at = (self.at + 1).min(self.n().saturating_sub(1));
                Reply::Redraw
            }
            Event::Key(Key::Left) => {
                self.key = self.key.saturating_sub(1);
                Reply::Redraw
            }
            Event::Key(Key::Right) => {
                self.key = (self.key + 1).min(2);
                Reply::Redraw
            }
            Event::Key(Key::Enter) => self.act(self.key),
            Event::Key(Key::SoftLeft) => self.leave(),
            Event::Key(Key::SoftRight) => self.act(1),
            _ => Reply::Nothing,
        }
    }
}

/// App `n`'s picture among [`ICONS`].
fn icon_of(n: u8) -> u8 {
    ITEMS
        .iter()
        .find(|i| i.to == Place::App(n))
        .map(|i| i.icon)
        .unwrap_or(if n == rp_app::system::MUSIC {
            // (the Media row's note)
            7
        } else {
            I_SETTINGS
        })
}

impl Classic {
    pub(super) fn running_draw(&self, f: &mut Frame, cx: &Ctx) {
        let l = &self.running;
        if !l.up() {
            return;
        }
        f.tint(Rect::new(0, VIEW.y, W, VIEW.h), 0x6000_0000);
        kit::panel(f, cx, PANEL);
        let p = PANEL;
        self.icon(f, cx, I_PROGRAMS, 32, p.x + 12, i32::from(p.y) + 10);
        f.text(p.x + 54, p.y + 34, cx.fonts.ui, TEXT, b"Running Programs");
        f.tint(Rect::new(p.x + 8, p.y + 50, p.w - 16, 1), 0x40FF_FFFF);
        for (k, r) in l.rows.iter().flatten().enumerate() {
            let k = k as u8;
            let b = row(k, l.n());
            if k == l.at || l.press == Some(Hit::Row(k)) {
                kit::key(f, cx, b, KeyState::On);
            }
            self.icon(
                f,
                cx,
                icon_of(r.app),
                32,
                b.x + 8,
                i32::from(b.y) + i32::from(b.h - 32) / 2,
            );
            let on = r.on.get();
            // (44 high at most: its two lines closer in a lower one)
            let less = (ROW_H - b.h.min(ROW_H)) / 2;
            let y = if on.is_empty() {
                b.y + 28 - less
            } else {
                b.y + 20 - less / 2
            };
            kit::text(f, b.x + 50, y, cx.fonts.ui, TEXT, r.name.get());
            if !on.is_empty() {
                kit::text(f, b.x + 50, b.y + 38 - less, cx.fonts.label, DIM, on);
            }
        }
        for (k, w) in KEYS.iter().enumerate() {
            let b = key_at(k as u8);
            let on = l.key == k as u8 || l.press == Some(Hit::Key(k as u8));
            let state = if on { KeyState::On } else { KeyState::Rest };
            kit::key(f, cx, b, state);
            kit::centred(f, b, b.y + 29, cx.fonts.ui, TEXT, w);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    fn list(apps: &[u8]) -> Vec<Running> {
        apps.iter()
            .map(|&app| Running {
                name: Name::of(rp_app::system::APPS[usize::from(app)].as_bytes()),
                app,
                on: Name::of(b""),
            })
            .collect()
    }

    fn up(apps: &[u8]) -> List {
        let mut l = List::NONE;
        l.set(&list(apps));
        l
    }

    fn tap(l: &mut List, r: Rect) -> Reply {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        l.event(Event::PenDown { x, y });
        l.event(Event::PenUp { x, y })
    }

    #[test]
    fn every_app_open_fits_above_the_keys() {
        for n in 2..=ROWS as u8 {
            assert!(row(n - 1, n).bottom() <= key_at(0).y);
            assert!(row(0, n).bottom() < row(1, n).y);
            // the icon whole, the second line's foot inside
            assert!(row(0, n).h >= 33);
        }
        assert!(key_at(2).right() <= PANEL.right() && PANEL.bottom() <= VIEW.bottom());
    }

    #[test]
    fn the_stylus_chooses_activates_stops_and_leaves() {
        let mut l = up(&[3, 0, 8]);
        assert_eq!(tap(&mut l, row(1, 3)), Reply::Redraw);
        assert_eq!(tap(&mut l, key_at(1)), Reply::Stop(0));
        assert_eq!(tap(&mut l, key_at(2)), Reply::Stop(STOP_ALL));
        assert_eq!(tap(&mut l, row(1, 3)), Reply::Open(Place::App(0)));
        assert!(!l.up());
        let mut l = up(&[3, 0]);
        assert_eq!(tap(&mut l, key_at(0)), Reply::Open(Place::App(3)));
        // outside it leaves; slid off a row, nothing is chosen
        let mut l = up(&[3, 0]);
        let r = row(1, 2);
        l.event(Event::PenDown { x: 100, y: r.y + 5 });
        l.event(Event::PenUp {
            x: 100,
            y: row(0, 2).y + 5,
        });
        assert_eq!(l.at, 0);
        tap(&mut l, Rect::new(0, 300, 6, 6));
        assert!(!l.up());
    }

    #[test]
    fn the_d_pad_reaches_every_row_and_key() {
        let mut l = up(&[3, 0, 8]);
        let key = |l: &mut List, k| l.event(Event::Key(k));
        for _ in 0..5 {
            key(&mut l, Key::Down);
        }
        assert_eq!(l.at, 2, "stops at the last");
        key(&mut l, Key::Right);
        assert_eq!(key(&mut l, Key::Enter), Reply::Stop(8));
        key(&mut l, Key::Right);
        key(&mut l, Key::Right);
        assert_eq!(key(&mut l, Key::Enter), Reply::Stop(STOP_ALL));
        assert_eq!(key(&mut l, Key::SoftRight), Reply::Stop(8));
        for _ in 0..3 {
            key(&mut l, Key::Left);
            key(&mut l, Key::Up);
        }
        assert_eq!(key(&mut l, Key::Enter), Reply::Open(Place::App(3)));
        let mut l = up(&[3]);
        key(&mut l, Key::SoftLeft);
        assert!(!l.up());
    }

    #[test]
    fn after_a_stop_the_row_below_takes_its_place_and_none_left_puts_it_away() {
        let mut l = up(&[3, 0, 8]);
        l.event(Event::Key(Key::Down));
        l.event(Event::Key(Key::Down));
        l.set(&list(&[3, 0]));
        assert_eq!(l.at, 1);
        l.set(&[]);
        assert!(!l.up());
        // opened again, it starts at the top
        l.set(&list(&[0, 3]));
        assert_eq!((l.at, l.key), (0, 0));
    }
}
