//! The Installer (R1452, ADR-0043 rule 11): a Windows Mobile program's
//! `.cab`, tapped in File Explorer, put on the SD card and ready to start.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile said "Installing..." over
//! a bar that jumped, asked where to put it by a list of cards whose room it
//! didn't tell, and left the program to be looked for in Start. Ours says
//! what it is and who made it before anything is written, shows how far it
//! is by the bytes that are on the card, gives up cleanly at any moment and
//! ends with the program's own key.

#![no_std]
#![forbid(unsafe_code)]

use job::{Job, Stage, Want};
use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::menu::{self, Menu};
use rp_app::system::{FILES, Place};
use rp_app::{
    Argb, Ctx, Event, Frame, Key, MARGIN, NetAsk, Program, Rect, Reply, Text, WIDE, install,
};

pub mod job;

/// The app's tint: File Explorer's, which opens it.
pub const TINT: Argb = kit::tint::FILES;
const NAME: &[u8] = b"Installer";

const TOP: u16 = kit::BAND_TOP + kit::TITLE_BAND + 24;
/// The program's card.
const CARD: Rect = Rect::new(MARGIN, TOP, WIDE, 150);
/// The key under it.
pub const GO: Rect = Rect::new(MARGIN, TOP + 174, WIDE, 56);

/// The key under that one, for a program that is there already.
pub const REMOVE: Rect = Rect::new(MARGIN, TOP + 242, WIDE, 56);
const REMOVE_WORD: &str = "Remove";

/// The app.
pub struct Installer {
    job: Job,
    menu: Menu,
    page: Option<menu::Pick>,
    /// The pen went down on: the first key, or the one under it.
    down: Option<Rect>,
    focus: kit::Focus,
    out: Option<Want>,
    /// The bar's width at the last drawing.
    drawn: u16,
}

impl Installer {
    /// The app, made in `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Installer {
            job: @with Job::new_in,
            menu: Menu::new(),
            page: None,
            down: None,
            focus: kit::Focus::default(),
            out: None,
            drawn: 0,
        })
    }

    /// What the page's one key does now, and the word beside it (the right
    /// softkey's too).
    fn key(&self) -> &'static str {
        match self.job.stage() {
            Stage::Ready => "Install",
            Stage::There => "Install over it",
            Stage::Making | Stage::Files | Stage::Rest => "Stop",
            Stage::Done if self.job.number.is_some() => "Open",
            Stage::Done | Stage::Removed | Stage::Failed(_) => "Done",
            Stage::Reading | Stage::Undoing | Stage::Removing => "",
        }
    }

    fn press(&mut self) -> Reply {
        match self.job.stage() {
            Stage::Ready => self.job.go(false),
            Stage::There => self.job.go(true),
            Stage::Making | Stage::Files | Stage::Rest => self.job.stop(),
            Stage::Done => {
                return match self.job.number {
                    Some(n) => Reply::Open(Place::OldGame(n)),
                    None => Reply::Close,
                };
            }
            Stage::Failed(_) | Stage::Removed => return Reply::Close,
            Stage::Reading | Stage::Undoing | Stage::Removing => return Reply::Nothing,
        }
        Reply::Redraw
    }

    /// Whether the program is there, and may be taken off the card.
    fn removable(&self) -> bool {
        self.job.stage() == Stage::There
    }

    /// The keys the D-pad finds now, the menu's three dots the last.
    fn keys(&self) -> impl Iterator<Item = Rect> + Clone + use<> {
        let go = (!self.key().is_empty()).then_some(GO);
        let remove = self.removable().then_some(REMOVE);
        go.into_iter().chain(remove).chain([menu::MORE])
    }

    fn remove(&mut self) -> Reply {
        self.job.remove();
        self.focus.clear();
        Reply::Redraw
    }

    /// The bar's lit part, of [`CARD`]'s width.
    fn bar(&self) -> u16 {
        let (all, done) = self.job.bytes;
        let w = u64::from(CARD.w - 32);
        (done * w).checked_div(all).unwrap_or(0).min(w) as u16
    }

    fn words(&self) -> &'static [u8] {
        match self.job.stage() {
            Stage::Reading => b"Reading the installer",
            Stage::Ready => b"Goes to Program Files on the SD Card",
            Stage::There => b"Already installed. What it saved is kept.",
            Stage::Making | Stage::Files | Stage::Rest => b"Installing on the SD Card",
            Stage::Undoing => b"Taking it back off the SD Card",
            Stage::Removing => b"Taking it off the SD Card",
            Stage::Removed => b"Removed from the SD Card",
            Stage::Done if self.job.number.is_none() => b"Installed: it has nothing to start",
            Stage::Done if self.job.library => b"Installed. It sets itself up at its first start.",
            Stage::Done => b"Installed",
            Stage::Failed(why) => why.as_bytes(),
        }
    }
}

/// `n` after `head`, in figures.
fn figures<const N: usize>(head: &[u8], n: u64, after: &[u8]) -> Text<N> {
    let mut b = [0u8; 48];
    let mut at = b.len() - after.len();
    b[at..].copy_from_slice(after);
    let mut n = n;
    loop {
        at -= 1;
        b[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let from = at - head.len();
    b[from..at].copy_from_slice(head);
    Text::of(&b[from..])
}

/// `n` bytes in KB or MB.
fn size(n: u64) -> Text<16> {
    if n < 1 << 20 {
        return figures(b"", n.div_ceil(1024), b" KB");
    }
    let tenths = (n * 10).div_ceil(1 << 20);
    let part = [b'.', b'0' + (tenths % 10) as u8, b' ', b'M', b'B'];
    figures(b"", tenths / 10, &part)
}

impl Program for Installer {
    fn title(&self) -> &'static str {
        "Installer"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.page.is_some() {
            ("Back", "")
        } else if self.job.under_way() {
            ("", self.key())
        } else {
            ("Back", self.key())
        }
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if self.page.is_some() {
            let lines: [&[u8]; 3] = [
                b"Puts Windows Mobile programs on the SD Card",
                b"from their own installers (.cab files)",
                b"Open one from File Explorer",
            ];
            return menu::about(f, cx, NAME, TINT, &lines);
        }
        kit::large_title(f, cx, kit::BAND_TOP, NAME, b"", TINT);
        self.menu.key(f, cx);
        kit::panel(f, cx, CARD);
        let (x, w) = (CARD.x + 16, CARD.w - 32);
        let title = if self.job.stage() == Stage::Reading {
            b""
        } else {
            self.job.title.get()
        };
        kit::fitted(f, x, CARD.y + 38, cx.fonts.title, TEXT, title, w);
        let all = size(self.job.bytes.0);
        if self.job.bytes.0 > 0 {
            let n = cx.fonts.label.width(all.get());
            kit::fitted(
                f,
                x,
                CARD.y + 64,
                cx.fonts.label,
                DIM,
                self.job.maker.get(),
                w.saturating_sub(n + 12),
            );
            kit::right(f, x + w, CARD.y + 64, cx.fonts.label, DIM, all.get());
        }
        self.drawn = self.bar();
        if self.job.under_way() {
            let r = Rect::new(x, CARD.y + 84, w, 6);
            kit::progress_bar(f, r, self.drawn, w, TINT);
        }
        kit::fitted(f, x, CARD.y + 126, cx.fonts.ui, TEXT, self.words(), w);
        let word = self.key();
        if !word.is_empty() {
            for (r, word, rest) in [
                (GO, word, KeyState::On),
                (REMOVE, REMOVE_WORD, KeyState::Rest),
            ] {
                if r == REMOVE && !self.removable() {
                    continue;
                }
                let down = self.down == Some(r);
                kit::key(f, cx, r, if down { KeyState::Down } else { rest });
                kit::centred(f, r, r.y + 35, cx.fonts.ui, TEXT, word.as_bytes());
            }
        }
        self.focus.ring(f, [GO, REMOVE, menu::MORE].into_iter());
        self.menu.draw(f, cx, &[], NAME);
    }

    fn event(&mut self, e: Event, _cx: &Ctx) -> Reply {
        if self.page.is_some() {
            return match e {
                Event::Key(Key::SoftLeft | Key::App) => {
                    self.page = None;
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            };
        }
        if !self.menu.is_open() {
            if e == Event::Key(Key::SoftLeft) {
                // (one under way isn't left by a key pressed by chance)
                return if self.job.under_way() {
                    Reply::Nothing
                } else {
                    Reply::Close
                };
            }
            if let Event::PenUp { x, y } = e
                && menu::MORE.contains_point(x, y)
            {
                self.menu.open();
                return Reply::Redraw;
            }
        }
        match self.menu.event(e) {
            menu::Answer::Nothing => return Reply::Nothing,
            menu::Answer::Redraw => return Reply::Redraw,
            menu::Answer::Picked(p) => {
                if p == menu::Pick::Settings {
                    // (one under way isn't left for it: it would be undone)
                    if self.job.under_way() {
                        return Reply::Redraw;
                    }
                    // (it has none of its own: File Explorer's, which opens it)
                    return Reply::Open(Place::AppSettings(FILES));
                }
                self.page = (p == menu::Pick::About).then_some(p);
                return Reply::Redraw;
            }
            menu::Answer::Not => {}
        }
        match e {
            Event::Key(Key::Enter) if self.focus.rect() == Some(menu::MORE) => {
                self.menu.open();
                Reply::Redraw
            }
            Event::Key(Key::Enter) if self.removable() && self.focus.rect() == Some(REMOVE) => {
                self.remove()
            }
            Event::Key(Key::SoftRight | Key::Enter) => self.press(),
            Event::Key(k) => {
                let on = self.keys();
                if self.focus.step(k, on) {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Event::PenDown { x, y } => {
                let on = |r: &Rect| *r != menu::MORE && r.contains_point(x, y);
                self.down = self.keys().find(on);
                if self.down.is_none() {
                    return Reply::Nothing;
                }
                self.focus.clear();
                Reply::Redraw
            }
            Event::PenUp { x, y } => match self.down.take() {
                None => Reply::Nothing,
                Some(r) if !r.contains_point(x, y) => Reply::Redraw,
                Some(REMOVE) if self.removable() => self.remove(),
                Some(GO) => self.press(),
                Some(_) => Reply::Redraw,
            },
            _ => Reply::Nothing,
        }
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.out.is_some() {
            return None;
        }
        let want = self.job.next()?;
        self.out = Some(want);
        let (what, arg) = match want {
            Want::Read(at) => (&b"CARDFILE"[..], figures(b"255 cab ", at, b"")),
            Want::Step => (
                install::ASK,
                figures(b"", self.job.step().len() as u64, b""),
            ),
        };
        Some(NetAsk { what, arg })
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], _cx: &Ctx) -> usize {
        self.job.step().body(at, out)
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &Ctx) -> Reply {
        let was = self.job.stage();
        match (self.out.take(), ok) {
            (Some(Want::Read(at)), true) => match body.split_first_chunk::<4>() {
                Some((n, b)) => self.job.bytes_read(at, u32::from_le_bytes(*n), b),
                None => self.job.unread(),
            },
            (Some(Want::Read(_)), false) => self.job.unread(),
            (Some(Want::Step), true) => self.job.stepped(body),
            (Some(Want::Step), false) => self.job.refused(body),
            (None, _) => return Reply::Nothing,
        }
        // (drawn again only when it looks different)
        if was == self.job.stage() && self.bar() == self.drawn {
            Reply::Nothing
        } else {
            Reply::Redraw
        }
    }
}

#[cfg(test)]
mod tests;
