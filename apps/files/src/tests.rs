//! The app driven as the D-pad and the stylus drive it, the cards and the
//! OS's answers made here.

extern crate std;

use super::*;
use rp_app::door::{BROKEN, Change, FOLDER, Far, HIDDEN, MORE, Mark, PERMIT, Part};
use rp_app::{Fonts, Look, Now, PanelArt, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

static FONT: Font = Font {
    line: 20,
    ascent: 16,
    first: 32,
    glyphs: &[],
    glow: None,
    glows: false,
    more: None,
};
static CORNER: Image = Image {
    w: 0,
    h: 0,
    px: &[],
};
static ROWS: [Argb; 64] = [0xFF20_2020; 64];
static ART: PanelArt = PanelArt {
    radius: 0,
    rows: &ROWS,
    top: [0, 0],
    bottom: [0, 0],
    side: 0,
    corners: [&CORNER, &CORNER, &CORNER, &CORNER],
    frost: false,
    xf: rp_draw::Xf::NONE,
};
static FONTS: Fonts = Fonts {
    ui: &FONT,
    label: &FONT,
    big: &FONT,
    num: &FONT,
    title: &FONT,
};
static LOOK: Look = Look {
    light: false,
    panel: &ART,
    pressed: &ART,
    key: &ART,
    key_down: &ART,
    on: &ART,
    blank: &ART,
};

fn cx() -> Ctx<'static, 'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 20_800,
            minute: 700,
        },
        pics: None,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
        motion: rp_app::system::Motion::Full,
    }
}

/// A card made here: what each folder holds, by the number in its ticket.
#[derive(Default)]
struct Cards {
    /// (folder, name, attrs, size, day of December)
    all: Vec<(u32, String, u8, u64, u8)>,
    change: u32,
    cf: bool,
    walks: [Option<(u32, usize)>; 2],
    /// Rows an answer.
    each: usize,
    asked: Vec<String>,
    /// What was sent to the desktop.
    sent: Vec<String>,
    /// A folder that can't be opened, one that breaks off.
    gone: Option<u32>,
    breaks: Option<u32>,
    /// Answers till the free space is counted.
    count: u32,
    /// Whether a card may be changed; what was asked for; steps a thing
    /// takes; why the next one fails.
    writes: bool,
    edits: Vec<Edit>,
    steps: u32,
    left: u32,
    fails: Option<&'static str>,
    /// The owner's no, to the shell's question.
    says: Option<&'static str>,
}

const SD: u32 = 90_000;
const CF: u32 = 100_000;

fn ticket(id: u32) -> Ticket {
    let mut t = [0; door::TICKET];
    t[0] = u8::from(id >= CF);
    t[2..6].copy_from_slice(&id.to_le_bytes());
    t[17] = 0x5A;
    Ticket(t)
}

fn id(t: &Ticket) -> u32 {
    assert_eq!(t.0[17], 0x5A, "a ticket made up");
    u32::from_le_bytes([t.0[2], t.0[3], t.0[4], t.0[5]])
}

impl Cards {
    fn new() -> Self {
        Self {
            change: 1,
            cf: true,
            each: 7,
            ..Self::default()
        }
    }

    /// `path` on the card `root`, its folders made as needed; its number.
    fn put(&mut self, root: u32, path: &str, attrs: u8, size: u64) -> u32 {
        let mut at = root;
        let n = path.split('/').count();
        for (i, part) in path.split('/').enumerate() {
            let last = i + 1 == n;
            let has = self.all.iter().position(|a| a.0 == at && a.1 == part);
            let k = has.unwrap_or_else(|| {
                let (a, s) = if last { (attrs, size) } else { (FOLDER, 0) };
                let day = (self.all.len() % 28 + 1) as u8;
                self.all.push((at, part.to_string(), a, s, day));
                self.all.len() - 1
            });
            at = if root == CF { CF } else { 0 } + k as u32 + 1;
        }
        at
    }

    fn holds(&self, dir: u32) -> Vec<Vec<u8>> {
        let base = if dir >= CF { CF } else { 0 };
        let own = self.all.iter().enumerate().filter(|(_, a)| a.0 == dir);
        own.map(|(k, a)| {
            let r = Row {
                ticket: ticket(base + k as u32 + 1),
                size: a.3,
                when: When::of(2026, 12, a.4, 9, 30),
                attrs: a.2,
                name: a.1.as_bytes(),
            };
            let mut b = vec![0; r.bytes()];
            r.put(&mut b).unwrap();
            b
        })
        .collect()
    }

    fn more(&mut self, w: usize) -> Vec<u8> {
        let (dir, from) = self.walks[w].expect("a listing under way");
        let rows = self.holds(dir);
        let to = (from + self.each).min(rows.len());
        let broken = self.breaks == Some(dir);
        let mut b = vec![if broken {
            BROKEN
        } else if to < rows.len() {
            MORE
        } else {
            0
        }];
        b.extend(rows[from..to].concat());
        self.walks[w] = (b[0] == MORE).then_some((dir, to));
        b
    }

    /// A change's step: kept, and answered as the shell does.
    fn edit(&mut self, words: &[u8]) -> Result<Vec<u8>, &'static str> {
        let e = Edit::of(words).expect("a step");
        if !self.writes {
            return Err("writing is off");
        }
        let mut far = Far {
            files: 3,
            folders: 1,
            total: 1000,
            permit: [7; PERMIT],
            ..Far::default()
        };
        match e {
            Edit::Step => self.left -= 1,
            Edit::Go(_) => self.left = self.steps,
            Edit::Stop if self.left > 0 => {
                self.left = 0;
                self.edits.push(e);
                return Err("stopped");
            }
            _ => {}
        }
        if !matches!(e, Edit::Step) {
            self.edits.push(e);
        }
        if e == Edit::Go(Change::Ask)
            && let Some(no) = self.says.take()
        {
            self.left = 0;
            return Err(no);
        }
        if matches!(e, Edit::Go(_))
            && let Some(no) = self.fails.take()
        {
            self.left = 0;
            return Err(no);
        }
        if self.left > 0 {
            far.part = Part::Copying;
            far.bytes = 1000 - u64::from(self.left) * 1000 / u64::from(self.steps + 1);
        }
        let mut b = vec![0; Far::LEN];
        far.put(&mut b).unwrap();
        Ok(b)
    }

    fn answer(&mut self, words: &[u8]) -> Result<Vec<u8>, &'static str> {
        let ask = Ask::of(words).expect("an ask");
        self.asked.push(format!("{ask:?}")[..4].to_string());
        Ok(match ask {
            Ask::Cards => {
                self.count = self.count.saturating_sub(1);
                let counted = self.count == 0;
                let card = |root, on: bool| Card {
                    state: if on { Slot::In } else { Slot::Out },
                    change: self.change,
                    total: 8 << 30,
                    free: counted.then_some(3 << 30),
                    root: ticket(root),
                };
                let mut b = vec![0; 200];
                let n = door::put_cards(&[card(SD, true), card(CF, self.cf)], &mut b).unwrap();
                b.truncate(n);
                b
            }
            Ask::List(w, t) => {
                if self.gone == Some(id(&t)) {
                    return Err("changed");
                }
                self.walks[usize::from(w)] = Some((id(&t), 0));
                self.more(usize::from(w))
            }
            Ask::More(w) => self.more(usize::from(w)),
            Ask::Count(t) => {
                let n = self.holds(id(&t)).len() as u32;
                let mut b = vec![0];
                b.extend(n.to_le_bytes());
                b
            }
            Ask::Open(t) => {
                let k = id(&t) % CF - 1;
                let name = &self.all[k as usize].1;
                if name.ends_with(".mp3") {
                    vec![8]
                } else {
                    return Err("no app");
                }
            }
            Ask::Desk(t) => {
                let k = id(&t) % CF - 1;
                self.sent.push(self.all[k as usize].1.clone());
                if self.sent.len() > 2 {
                    return Err("full");
                }
                vec![]
            }
        })
    }
}

struct Run {
    a: &'static mut Files,
    cards: Cards,
    cx: Ctx<'static, 'static>,
    opened: Option<Reply>,
}

impl Run {
    fn of(cards: Cards) -> Self {
        let mut r = Self {
            a: Files::new_in(Box::leak(Box::new_uninit())),
            cards,
            cx: cx(),
            opened: None,
        };
        r.settle();
        r
    }

    fn draw(&mut self) {
        self.a.draw(&mut Box::new(Frame::new()), &self.cx);
    }

    /// One question answered; whether there was one.
    fn one(&mut self) -> bool {
        self.draw();
        let Some(q) = self.a.card_ask() else {
            return false;
        };
        assert!(self.a.card_ask().is_none(), "one at a time");
        let r = if q.what == b"CARDSYNC" {
            self.a.net_answer(false, b"no", &self.cx)
        } else {
            let r = if q.what == door::EDIT {
                self.cards.edit(q.arg.get())
            } else {
                assert_eq!(q.what, door::ASK);
                self.cards.answer(q.arg.get())
            };
            match r {
                Ok(b) => self.a.net_answer(true, &b, &self.cx),
                Err(e) => self.a.net_answer(false, e.as_bytes(), &self.cx),
            }
        };
        if matches!(r, Reply::Open(_)) {
            self.opened = Some(r);
        }
        true
    }

    fn settle(&mut self) {
        for _ in 0..5000 {
            if !self.one() {
                return;
            }
        }
        panic!(
            "it never stops asking: {:?}",
            self.cards.asked.last_chunk::<8>()
        );
    }

    fn key(&mut self, k: Key) -> Reply {
        let r = self.a.event(Event::Key(k), &self.cx);
        self.settle();
        r
    }

    /// To a place whose key may not be shown yet.
    fn go(&mut self, place: u8) {
        self.a.go(self.a.at, place);
        self.settle();
    }

    fn tap(&mut self, hit: Hit) -> Reply {
        self.draw();
        let r = self
            .a
            .hits
            .find(hit)
            .unwrap_or_else(|| panic!("{hit:?} is not on the page"));
        // (a row's middle; its box lies over its left end)
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        self.a.event(Event::PenDown { x, y }, &self.cx);
        self.draw();
        let r = self.a.event(Event::PenUp { x, y }, &self.cx);
        self.settle();
        r
    }

    fn names(&self) -> Vec<String> {
        let t = self.a.panes[self.a.at].ticket().unwrap();
        (0..self.a.shelf.len(&t))
            .map(|i| String::from_utf8(self.a.shelf.row(&t, i).unwrap().0.name.to_vec()).unwrap())
            .collect()
    }

    fn live(&self) -> String {
        String::from_utf8(self.a.live().get().to_vec()).unwrap()
    }

    fn title(&self) -> String {
        String::from_utf8(self.a.title().get().to_vec()).unwrap()
    }

    fn edits(&mut self) -> Vec<Edit> {
        core::mem::take(&mut self.cards.edits)
    }

    fn asks(&mut self) -> Vec<String> {
        core::mem::take(&mut self.cards.asked)
    }
}

fn filled() -> Cards {
    let mut c = Cards::new();
    c.put(SD, "track 10.mp3", 0, 5_300_000);
    c.put(SD, "track 9.mp3", 0, 900);
    c.put(SD, "Music/one.mp3", 0, 1 << 20);
    c.put(SD, "Music/Deep/two.mp3", 0, 1 << 21);
    c.put(SD, "albums/x.txt", 0, 10);
    c.put(SD, "secret.txt", HIDDEN, 10);
    c
}

#[test]
fn a_folder_lists_folders_first_and_numbers_as_numbers() {
    let r = Run::of(filled());
    assert_eq!(
        r.names(),
        ["albums", "Music", "track 9.mp3", "track 10.mp3"]
    );
    assert_eq!(r.live(), "SD Card, 4 items, 3.0 GB free");
    let t = r.a.panes[0].ticket().unwrap();
    assert_eq!(r.a.shelf.count(&t, 1), Some(2), "what a folder holds");
}

#[test]
fn a_folder_opened_again_asks_the_card_nothing() {
    let mut r = Run::of(filled());
    r.tap(Hit::Row(0, 1));
    assert_eq!(
        (r.title(), r.names()),
        ("Music".into(), vec!["Deep".into(), "one.mp3".into()])
    );
    r.asks();
    assert_eq!(r.key(Key::SoftLeft), Reply::Redraw);
    assert_eq!(r.title(), "SD Card");
    r.tap(Hit::Row(0, 1));
    assert_eq!(r.names(), ["Deep", "one.mp3"]);
    assert!(r.asks().is_empty(), "nothing asked again");
    // the card changed: read again
    r.cards.change += 1;
    r.cx.now.minute += 1;
    r.a.event(Event::Tick, &r.cx);
    r.settle();
    assert!(r.asks().contains(&"List".to_string()));
    // Back at the top leaves the app
    r.key(Key::SoftLeft);
    assert_eq!(r.key(Key::SoftLeft), Reply::Close);
}

#[test]
fn free_space_is_counted_after_the_lists_and_never_for_ever() {
    let mut c = filled();
    c.count = 5;
    let mut r = Run::of(c);
    assert_eq!(r.live(), "SD Card, 4 items, 3.0 GB free");
    let asks = r.asks();
    assert_eq!(asks[1], "List", "the folder first: {asks:?}");
    let mut c = filled();
    c.count = u32::MAX;
    assert_eq!(Run::of(c).live(), "SD Card, 4 items");
}

#[test]
fn a_file_opens_in_its_app_and_says_so_when_none_does() {
    let mut r = Run::of(filled());
    r.tap(Hit::Row(0, 2));
    assert_eq!(r.opened, Some(Reply::Open(Place::Handed(8))));
    r.tap(Hit::Row(0, 0));
    r.tap(Hit::Row(0, 0));
    assert_eq!(r.live(), "No app here opens this kind of file yet");
}

/// Windows' right button: a row held is picked alone and its menu opens; the
/// first thing in it puts the file on the desktop. A tap is still a tap.
#[test]
fn a_file_held_is_sent_to_the_desktop() {
    let mut r = Run::of(filled());
    let hold = |r: &mut Run, hit| {
        r.draw();
        let at = r.a.hits.find(hit).unwrap();
        let (x, y) = (at.x + at.w / 2, at.y + at.h / 2);
        r.a.event(Event::PenDown { x, y }, &r.cx);
        r.cx.ms += HOLD;
        r.a.event(Event::PenUp { x, y }, &r.cx);
        r.settle();
    };
    r.tap(Hit::Pick(0, 3));
    hold(&mut r, Hit::Row(0, 2));
    assert!(r.a.menu.is_open() && r.opened.is_none());
    let t = r.a.panes[0].ticket().unwrap();
    assert_eq!(r.a.shelf.picked(&t).0, 1, "it alone");
    r.draw();
    assert_eq!(r.a.actions()[0].word, b"Send to desktop");
    r.key(Key::Enter);
    r.settle();
    assert_eq!(r.cards.sent, ["track 9.mp3"]);
    assert_eq!(r.live(), "On Classic's desktop: track 9.mp3");
    // a folder says why not; nothing picked says how; a full desktop says so
    hold(&mut r, Hit::Row(0, 1));
    r.key(Key::Enter);
    assert_eq!(r.live(), "A folder can't go on the desktop yet");
    r.a.shelf.pick_all(&t, false);
    r.a.focus.clear();
    r.a.picked_action(0, &r.cx);
    assert!(r.live().starts_with("Hold a file"));
    for _ in 0..2 {
        hold(&mut r, Hit::Row(0, 3));
        r.key(Key::Enter);
        r.settle();
    }
    assert_eq!(r.live(), "The desktop has as many files as it can hold");
}

#[test]
fn properties_tell_the_picked_file() {
    let mut r = Run::of(filled());
    r.tap(Hit::Pick(0, 3));
    let f = r.a.about().expect("one is picked");
    assert_eq!(f.name.get(), b"track 10.mp3");
    assert!(f.size.get().ends_with(b" bytes)"));
    assert!(!f.kind.is_empty() && f.place.get().starts_with(b"SD Card"));
}

#[test]
fn it_sorts_by_each_head_and_the_other_way_again() {
    let mut r = Run::of(filled());
    r.tap(Hit::Head(1));
    assert_eq!(r.names()[2..], ["track 10.mp3", "track 9.mp3"]);
    r.tap(Hit::Head(1));
    assert_eq!(r.names()[2..], ["track 9.mp3", "track 10.mp3"]);
    assert_eq!(
        r.names()[..2],
        ["albums", "Music"],
        "folders first, by name"
    );
    assert!(
        !r.asks()[3..].contains(&"List".to_string()),
        "no card asked"
    );
}

#[test]
fn hidden_things_show_when_asked_for_and_are_never_picked_unseen() {
    let mut r = Run::of(filled());
    r.a.picked_action(1, &cx());
    assert!(
        r.live().starts_with("SD Card, 4 of 4 picked, 5.1 MB"),
        "{}",
        r.live()
    );
    r.a.picked_action(3, &cx());
    r.settle();
    assert_eq!(r.names().len(), 5);
    assert!(
        r.live().starts_with("SD Card, 4 of 5 picked"),
        "{}",
        r.live()
    );
}

#[test]
fn two_thousand_five_hundred_files_come_in_order_and_the_last_is_reached() {
    let mut c = Cards::new();
    c.each = 64;
    for i in 0..2500u32 {
        // (a card lists them as they were written)
        let i = i * 1237 % 2500;
        c.put(SD, &format!("file {i}.txt"), 0, u64::from(i));
    }
    let mut r = Run::of(c);
    let names = r.names();
    assert_eq!(names.len(), 2500);
    for (i, n) in names.iter().enumerate() {
        assert_eq!(*n, format!("file {i}.txt"));
    }
    r.a.panes[0].list.scroll.set(i32::MAX / 512);
    r.draw();
    assert!(r.a.hits.find(Hit::Row(0, 2499)).is_some(), "its last row");
}

#[test]
fn the_first_rows_show_before_the_folder_is_read() {
    let mut c = Cards::new();
    for i in 0..100 {
        c.put(SD, &format!("{i:03}.txt"), 0, 1);
    }
    let mut r = Run {
        a: Files::new_in(Box::leak(Box::new_uninit())),
        cards: c,
        cx: cx(),
        opened: None,
    };
    r.one();
    r.one();
    r.draw();
    assert!(
        r.a.hits.find(Hit::Row(0, 6)).is_some(),
        "seven rows after one answer"
    );
    assert_eq!(r.live(), "SD Card, 7 items, reading");
}

#[test]
fn a_tap_opens_what_the_pen_went_down_on_though_rows_came_in_above() {
    let mut c = Cards::new();
    c.each = 1;
    c.put(SD, "m.mp3", 0, 1);
    c.put(SD, "a.txt", 0, 1);
    let mut r = Run {
        a: Files::new_in(Box::leak(Box::new_uninit())),
        cards: c,
        cx: cx(),
        opened: None,
    };
    r.one();
    r.one();
    r.draw();
    let at = r.a.hits.find(Hit::Row(0, 0)).unwrap();
    let (x, y) = (at.x + 200, at.y + 10);
    r.a.event(Event::PenDown { x, y }, &r.cx);
    r.one();
    r.draw();
    assert_eq!(r.names(), ["a.txt", "m.mp3"]);
    r.a.event(Event::PenUp { x, y }, &r.cx);
    r.settle();
    assert_eq!(r.opened, Some(Reply::Open(Place::Handed(8))));
}

#[test]
fn a_folder_gone_or_broken_says_so() {
    let mut r = Run::of(filled());
    let t = r.a.panes[0].ticket().unwrap();
    let music = id(&r.a.shelf.row(&t, 1).unwrap().0.ticket);
    r.cards.gone = Some(music);
    r.tap(Hit::Row(0, 1));
    assert_eq!(r.title(), "SD Card");
    assert_eq!(r.live(), "That folder changed, so here is the one above");
    (r.cards.gone, r.cards.breaks) = (None, Some(music));
    r.tap(Hit::Row(0, 1));
    assert_eq!(
        r.live(),
        "Music, 2 items, the rest can't be read".replace("Music", "SD Card")
    );
    // the card itself: said, and not asked for ever
    let mut c = filled();
    c.gone = Some(SD);
    let r = Run::of(c);
    assert_eq!(r.live(), "The card can't be read");
}

#[test]
fn a_card_taken_out_leaves_an_empty_slot_said_so() {
    let mut r = Run::of(filled());
    r.tap(Hit::Place(2));
    assert_eq!(r.a.why(0), Some([&b"Nothing in this folder"[..], b""]));
    r.cards.cf = false;
    r.cx.now.minute += 1;
    r.a.event(Event::Tick, &r.cx);
    r.settle();
    assert_eq!(r.a.why(0), Some([&b"No CF card is in"[..], b""]));
    r.go(3);
    assert_eq!(r.a.why(0).unwrap()[0], b"No PC is connected");
}

#[test]
fn before_the_door_has_its_key_it_says_it_looks_and_asks_again_when_told() {
    let a = Files::new_in(Box::leak(Box::new_uninit()));
    let cx = cx();
    a.draw(&mut Box::new(Frame::new()), &cx);
    assert!(a.card_ask().is_some());
    a.net_answer(false, b"not ready yet", &cx);
    a.draw(&mut Box::new(Frame::new()), &cx);
    assert_eq!(a.why(0).unwrap()[0], b"Looking for the cards");
    while let Some(q) = a.card_ask() {
        assert_ne!(q.what, door::ASK, "it doesn't ask over and over");
        a.net_answer(false, b"no", &cx);
    }
    a.system(&rp_app::system::System::DEFAULT);
    assert_eq!(a.card_ask().unwrap().what, door::ASK);
}

#[test]
fn search_walks_every_folder_and_a_longer_word_asks_nothing_more() {
    let mut r = Run::of(filled());
    r.tap(Hit::Tab(2));
    assert!(r.a.keyboard().is_some());
    for c in "mp3".chars() {
        r.a.event(Event::Char(c), &r.cx);
        r.settle();
    }
    assert_eq!(r.live(), "4 found on the cards");
    r.asks();
    r.a.event(Event::Delete, &r.cx);
    r.a.event(Event::Char('3'), &r.cx);
    r.settle();
    assert!(!r.asks().is_empty(), "a shorter word is looked for afresh");
    r.a.event(Event::Done, &r.cx);
    let two = (0..4)
        .find(|&i| r.a.hunt.row(i).unwrap().name == b"two.mp3")
        .unwrap();
    assert_eq!(r.a.place_of(two).get(), b"SD Card / Music / Deep");
    r.tap(Hit::Found(two as u16));
    r.tap(Hit::Tool(1));
    assert_eq!((r.title(), r.a.tab), ("Deep".into(), Tab::One));
    r.key(Key::SoftLeft);
    assert_eq!(r.names(), ["Deep", "one.mp3"]);
    // by kind
    r.tap(Hit::Tab(2));
    r.tap(Hit::Only(3));
    assert!(r.a.hunt.is_empty());
}

#[test]
fn a_word_typed_further_keeps_what_is_found() {
    let mut r = Run::of(filled());
    r.tap(Hit::Tab(2));
    r.a.event(Event::Char('t'), &r.cx);
    r.settle();
    r.asks();
    for c in "wo".chars() {
        r.a.event(Event::Char(c), &r.cx);
        r.settle();
    }
    assert_eq!(r.a.hunt.len(), 1);
    assert!(r.asks().is_empty());
}

#[test]
fn the_d_pad_goes_down_a_long_list_and_opens() {
    let mut c = Cards::new();
    for i in 0..40 {
        c.put(SD, &format!("{i:02}.mp3"), 0, 1);
    }
    let mut r = Run::of(c);
    r.draw();
    while !matches!(
        r.a.hits.held(&r.a.focus),
        Some(Hit::Row(..) | Hit::Pick(..))
    ) {
        assert_eq!(r.key(Key::Down), Reply::Redraw);
        r.draw();
    }
    for _ in 0..60 {
        if matches!(
            r.a.hits.held(&r.a.focus),
            Some(Hit::Row(_, 39) | Hit::Pick(_, 39))
        ) {
            break;
        }
        assert_eq!(r.key(Key::Down), Reply::Redraw);
        r.draw();
    }
    r.key(Key::SoftRight);
    assert_eq!(r.opened, Some(Reply::Open(Place::Handed(8))));
    r.draw();
    assert_eq!(r.key(Key::Down), Reply::Redraw);
    r.draw();
    assert!(
        matches!(r.a.hits.held(&r.a.focus), Some(Hit::Tool(_))),
        "on to the keys"
    );
}

#[test]
fn nothing_that_changes_a_card_is_ever_asked() {
    let mut r = Run::of(filled());
    r.tap(Hit::Pick(0, 2));
    r.asks();
    for k in 0..TOOLS.len() as u8 {
        r.tap(Hit::Tool(k));
        assert_eq!(r.live().as_bytes(), NO_WRITING);
    }
    assert!(r.asks().is_empty() && r.edits().is_empty());
}

fn writing() -> Run {
    let mut c = filled();
    (c.writes, c.cf, c.steps) = (true, true, 3);
    let mut r = Run::of(c);
    // (whether it may be done, asked once: to stop nothing)
    assert_eq!(r.edits(), [Edit::Stop]);
    r
}

/// The tickets of pane `p`'s rows, and of the folder it shows.
fn there(r: &Run, p: usize) -> (Vec<Ticket>, Ticket) {
    let t = r.a.panes[p].ticket().unwrap();
    let rows = (0..r.a.shelf.len(&t)).map(|i| r.a.shelf.row(&t, i).unwrap().0.ticket);
    (rows.collect(), t)
}

#[test]
fn copy_and_move_carry_what_is_ticked_to_another_folder() {
    for (k, kind) in [(0, Change::Copy), (1, Change::Move)] {
        let mut r = writing();
        r.tap(Hit::Tool(k));
        assert_eq!(r.live(), "Tick the box of a file or a folder first");
        r.tap(Hit::Pick(0, 1));
        r.tap(Hit::Pick(0, 2));
        let (rows, from) = there(&r, 0);
        r.tap(Hit::Tool(k));
        let key = if k == 0 { "COPY HERE" } else { "MOVE HERE" };
        assert_eq!(r.live(), format!("2 items: go to a folder, then tap {key}"));
        r.go(0);
        r.tap(Hit::Tool(0));
        assert_eq!(r.live(), "Go to a folder on a card first");
        r.tap(Hit::Place(2));
        assert!(r.edits().is_empty());
        let to = there(&r, 0).1;
        r.asks();
        r.tap(Hit::Tool(0));
        let mut want = vec![Edit::Mark(Mark::To, to)];
        if k == 1 {
            want.push(Edit::Mark(Mark::From, from));
        }
        for i in [1, 2] {
            want.extend([Edit::Mark(Mark::Item, rows[i]), Edit::Go(kind)]);
        }
        assert_eq!(r.edits(), want);
        assert!(r.live().contains("ed 2 items"), "{}", r.live());
        assert!(r.asks().contains(&"Card".to_string()), "looked at again");
        // put aside before it began: nothing asked
        r.tap(Hit::Place(1));
        r.tap(Hit::Pick(0, 1));
        r.tap(Hit::Tool(k));
        r.tap(Hit::Tool(1));
        assert_eq!(r.a.work.stage, Stage::Idle);
        assert!(r.edits().is_empty());
    }
}

#[test]
fn from_two_panes_it_goes_straight_to_the_other() {
    let mut r = writing();
    r.tap(Hit::Tab(1));
    r.tap(Hit::Pick(0, 1));
    let (from, to) = (there(&r, 0), there(&r, 1).1);
    r.tap(Hit::Tool(0));
    let want = [
        Edit::Mark(Mark::To, to),
        Edit::Mark(Mark::Item, from.0[1]),
        Edit::Go(Change::Copy),
    ];
    assert_eq!(r.edits(), want);
}

#[test]
fn deleting_is_asked_by_the_shell_and_a_no_keeps_all() {
    let mut r = writing();
    r.tap(Hit::Pick(0, 1));
    r.tap(Hit::Pick(0, 2));
    let rows = there(&r, 0).0;
    let [a, b] = [1, 2].map(|i| Edit::Mark(Mark::Item, rows[i]));
    let (weigh, ask) = (Edit::Go(Change::Weigh), Edit::Go(Change::Ask));
    r.cards.says = Some("kept");
    r.tap(Hit::Tool(3));
    assert_eq!(r.edits(), [a, weigh, b, weigh, ask]);
    assert_eq!(r.live(), "Nothing was deleted");
    assert_eq!(r.a.work.stage, Stage::Idle);
    r.tap(Hit::Pick(0, 1));
    r.tap(Hit::Pick(0, 2));
    r.tap(Hit::Tool(3));
    let gone = Edit::Go(Change::Delete([7; PERMIT]));
    assert_eq!(r.edits(), [a, weigh, b, weigh, ask, a, gone, b, gone]);
    assert_eq!(r.live(), "Deleted 2 items");
}

#[test]
fn a_name_is_typed_for_a_new_folder_and_an_old_file() {
    let mut r = writing();
    let (rows, dir) = there(&r, 0);
    r.tap(Hit::Tool(4));
    assert!(r.a.keyboard().is_some());
    let long = "\u{e9}".repeat(45);
    for c in long.chars() {
        r.a.event(Event::Char(c), &r.cx);
    }
    r.a.event(Event::Done, &r.cx);
    r.settle();
    let all = r.edits();
    assert_eq!(all[0], Edit::Mark(Mark::To, dir));
    let mut name: Vec<u8> = vec![];
    for e in &all[1..3] {
        let Edit::Name(first, p) = e else {
            panic!("{e:?}")
        };
        assert_eq!(*first, name.is_empty());
        name.extend(p.get());
    }
    assert_eq!(name, long.as_bytes());
    assert_eq!(all[3..], [Edit::Go(Change::Folder)]);
    assert!(r.a.keyboard().is_none());
    // renamed: its name as it is, to change
    r.tap(Hit::Pick(0, 2));
    let old = r.names()[2].clone();
    r.tap(Hit::Tool(2));
    assert_eq!(&r.a.work.name[..r.a.work.name_n], old.as_bytes());
    r.a.event(Event::Delete, &r.cx);
    r.key(Key::SoftRight);
    let want = [
        Edit::Mark(Mark::From, dir),
        Edit::Name(true, Text::of(&old.as_bytes()[..old.len() - 1])),
        Edit::Mark(Mark::Item, rows[2]),
        Edit::Go(Change::Rename),
    ];
    assert_eq!(r.edits(), want);
    // given up: nothing
    r.tap(Hit::Tool(4));
    r.key(Key::SoftLeft);
    assert!(r.a.keyboard().is_none() && r.edits().is_empty());
}

#[test]
fn a_change_can_be_stopped_and_says_why_it_failed() {
    let mut r = writing();
    r.tap(Hit::Tab(1));
    r.tap(Hit::Pick(0, 1));
    // on its way: the page stays in use, and leaving waits for STOP
    r.draw();
    r.a.act(Hit::Tool(0), &r.cx);
    for _ in 0..4 {
        r.one();
    }
    assert!(r.live().starts_with("Copying, "), "{}", r.live());
    assert_eq!(r.a.event(Event::Key(Key::SoftLeft), &r.cx), Reply::Redraw);
    assert!(r.live().contains("STOP"));
    r.a.said = Text::EMPTY;
    r.tap(Hit::Tool(0));
    assert_eq!(r.live(), "Stopped: the last one was taken back");
    assert_eq!(r.edits().last(), Some(&Edit::Stop));
    r.tap(Hit::Pick(0, 1));
    r.cards.fails = Some("the card didn't keep the copy");
    r.tap(Hit::Tool(0));
    assert!(r.live().starts_with("The card didn't keep the copy"));
    assert_eq!(r.a.work.stage, Stage::Idle);
}

#[test]
fn a_full_shelf_lets_the_oldest_go_and_keeps_what_is_shown() {
    let mut c = Cards::new();
    c.each = 200;
    let long = "a name that is long enough to fill the room in time ".repeat(4);
    for d in 0..6 {
        for i in 0..400 {
            c.put(SD, &format!("{d}/{long}{i}"), 0, 1);
        }
    }
    let mut r = Run::of(c);
    for d in 0..6u16 {
        r.tap(Hit::Row(0, d));
        assert_eq!(r.names().len(), 400, "folder {d}");
        assert_eq!(r.names()[399], format!("{long}399"));
        r.key(Key::SoftLeft);
        assert_eq!(r.names(), ["0", "1", "2", "3", "4", "5"]);
    }
}

#[test]
fn sizes_and_days_are_said_short() {
    let s = |n| String::from_utf8(say::size(n).get().to_vec()).unwrap();
    assert_eq!(
        [
            s(0),
            s(1023),
            s(1024),
            s(5_347_738),
            s(18 << 20),
            s((1 << 20) - 1),
            s(5 << 40)
        ],
        [
            "0 B", "1023 B", "1 KB", "5.1 MB", "18 MB", "1.0 MB", "5.0 TB"
        ]
    );
    let d = |w, us| String::from_utf8(say::day(w, 20_800, us).get().to_vec()).unwrap();
    assert_eq!(d(When::of(2026, 10, 4, 0, 0), true), "Oct 4");
    assert_eq!(d(When::of(2026, 10, 4, 0, 0), false), "4 Oct");
    // (day 20,800: December 13, 2026)
    assert_eq!(d(When::of(2026, 1, 4, 0, 0), true), "Jan 4");
    assert_eq!(d(When::of(2025, 12, 30, 0, 0), true), "2025");
    assert_eq!(d(When::of(2024, 10, 4, 0, 0), true), "2024");
    assert_eq!(d(When(0), true), "");
}

#[test]
fn names_are_filed_as_people_file_them() {
    let mut all = ["b", "a10", "A9", "a", "10", "9", "a9b", "é", "f", "a09"];
    all.sort_by(|a, b| shelf::natural(a.as_bytes(), b.as_bytes()));
    assert_eq!(all[..2], ["9", "10"]);
    assert_eq!(all[2], "a");
    assert_eq!(all[6..], ["a10", "b", "é", "f"]);
}

/// Only a place with files to show has a key; from a card's top, the folder
/// above is the other card's; the three dots offer no PC.
#[test]
fn a_place_that_does_not_work_yet_has_no_key() {
    let mut r = Run::of(filled());
    r.draw();
    let shown = |r: &Run| [0, 1, 2, 3].map(|k| r.a.hits.find(Hit::Place(k)).is_some());
    assert_eq!(shown(&r), WORKS);
    assert_eq!(WORKS, [false, true, true, false]);
    r.tap(Hit::Tab(1));
    r.tap(Hit::Up(0));
    assert_eq!(r.a.panes[0].place, 2);
    r.tap(Hit::Up(0));
    assert_eq!(r.a.panes[0].place, 1);
}
