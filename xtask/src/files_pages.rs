//! File Explorer as built (`apps/files`), on cards made up here: every page
//! for `cargo xtask ui-preview` (`RP_PREVIEW_ONLY=files-app`), and nothing
//! drawn here that the app doesn't draw.

use crate::app_mockups::{Mock, mock_ctx};
use rp_app::door::{
    self, Ask, Card, Change, Edit, FOLDER, Far, HIDDEN, Part, READ_ONLY, Row, State, Ticket, When,
};
use rp_app::{Event, Key, MARGIN, Program, WIDE, kit};
use rp_app_files::Files;

/// A folder's number, a name, its bytes (0 with a slash: a folder).
type Thing = (u32, &'static str, u8, u64, (u16, u8, u8));

const SD: u32 = 1000;
const CF: u32 = 2000;
const NEW: (u16, u8, u8) = (2023, 12, 9);

/// The cards: a thing's own number is its place here, from 1. (A folder's
/// size: how many it says it holds, where the sample has nothing in it.)
const THINGS: &[Thing] = &[
    (SD, "DCIM", FOLDER, 34, (2023, 7, 2)),
    (SD, "Documents", FOLDER, 0, (2023, 11, 21)),
    (SD, "Games", FOLDER, 6, (2023, 10, 3)),
    (SD, "Music", FOLDER, 0, (2023, 12, 2)),
    (SD, "Ports", FOLDER, 3, (2023, 11, 8)),
    (SD, "RetroPane", FOLDER, 12, NEW),
    (SD, "Videos", FOLDER, 9, (2023, 8, 30)),
    (SD, "budget 2005.xls", 0, 48_300, (2022, 4, 4)),
    (SD, "directions.txt", 0, 1_870, (2023, 9, 14)),
    (SD, "family.vcf", 0, 9_400, (2023, 6, 1)),
    (SD, "holiday.ics", 0, 3_100, (2023, 11, 30)),
    (SD, "lake at sunrise.jpg", 0, 2_340_000, (2023, 7, 2)),
    (
        SD,
        "Pocket Atlas Setup.cab",
        READ_ONLY,
        4_880_000,
        (2021, 3, 9),
    ),
    (SD, "retropane.bin", door::OWN, 4_190_000, NEW),
    (SD, "trail video.mp4", 0, 88_400_000, (2023, 8, 30)),
    (SD, "voice memo 12.wav", 0, 760_000, (2023, 10, 11)),
    (SD, "thumbs.db", HIDDEN, 22_000, (2020, 1, 5)),
    (4, "Northern Lines", FOLDER, 11, (2023, 12, 2)),
    (4, "Open Water", FOLDER, 0, (2023, 5, 2)),
    (4, "01 Morning Ferry.mp3", 0, 5_340_000, (2023, 2, 11)),
    (4, "02 Copper Wire.mp3", 0, 4_120_000, (2023, 2, 11)),
    (4, "10 Lantern.mp3", 0, 6_020_000, (2023, 2, 11)),
    (18, "03 Lantern Road.mp3", 0, 7_020_000, (2023, 12, 2)),
    (2, "lantern festival notes.txt", 0, 2_200, (2023, 11, 21)),
    (2, "warranty.pdf", 0, 310_000, (2023, 1, 21)),
    (CF, "Backup", FOLDER, 4, (2022, 5, 5)),
    (CF, "Lantern photos", FOLDER, 27, (2023, 7, 2)),
    (CF, "map tiles.dat", 0, 121_000_000, (2023, 3, 3)),
];

fn ticket(id: u32) -> Ticket {
    let mut t = [0; door::TICKET];
    t[0] = u8::from(id == CF);
    t[2..6].copy_from_slice(&id.to_le_bytes());
    Ticket(t)
}

fn of(t: &Ticket) -> u32 {
    u32::from_le_bytes([t.0[2], t.0[3], t.0[4], t.0[5]])
}

fn holds(dir: u32) -> impl Iterator<Item = (u32, &'static Thing)> {
    let all = THINGS.iter().enumerate();
    all.filter(move |(_, t)| t.0 == dir)
        .map(|(k, t)| (k as u32 + 1, t))
}

/// What the shell's door would say, a folder an answer.
fn said(words: &[u8], cf: bool) -> Vec<u8> {
    let list = |dir| {
        let mut b = vec![0];
        for (id, t) in holds(dir) {
            let r = Row {
                ticket: ticket(id),
                // (a folder has none, as from a real card)
                size: if t.2 & FOLDER == 0 { t.3 } else { 0 },
                when: When::of(t.4.0, t.4.1, t.4.2, 10, 24),
                attrs: t.2,
                name: t.1.as_bytes(),
            };
            let at = b.len();
            b.resize(at + r.bytes(), 0);
            r.put(&mut b[at..]).expect("room");
        }
        b
    };
    match Ask::of(words).expect("the app asks in its own words") {
        Ask::Cards => {
            let card = |root, on, total: u64, free| Card {
                state: if on { State::In } else { State::Out },
                change: 1,
                total,
                free: Some(free),
                root: ticket(root),
            };
            let mut b = vec![0; 200];
            let cards = [
                card(SD, true, 32 << 30, 11_600_000_000),
                card(CF, cf, 4 << 30, 900_000_000),
            ];
            let n = door::put_cards(&cards, &mut b).expect("room");
            b.truncate(n);
            b
        }
        Ask::List(_, t) => list(of(&t)),
        Ask::More(_) => vec![0],
        Ask::Count(t) => {
            let mut b = vec![0];
            let id = of(&t);
            let n = match holds(id).count() as u32 {
                0 => (id as usize)
                    .checked_sub(1)
                    .and_then(|i| THINGS.get(i))
                    .map_or(0, |t| t.3 as u32),
                n => n,
            };
            b.extend(n.to_le_bytes());
            b
        }
        Ask::Open(_) => b"no app".to_vec(),
        Ask::Desk(_) => vec![],
    }
}

/// The app opened, all it asks answered, then each of `steps` and what it
/// asks after it.
fn shown(steps: &[Event], cf: bool) -> &'static mut Files {
    let a = Files::new_in(Box::leak(Box::new_uninit()));
    let cx = mock_ctx();
    let settle = |a: &mut Files| {
        for _ in 0..400 {
            a.draw(&mut Box::new(rp_draw::Frame::new()), &cx);
            let Some(q) = a.card_ask() else { return };
            if q.what == door::EDIT {
                let copies = Edit::of(q.arg.get()) == Some(Edit::Go(Change::Copy));
                let mut b = vec![0; Far::LEN];
                let far = Far {
                    part: if copies { Part::Copying } else { Part::Done },
                    files: 14,
                    folders: 1,
                    bytes: 1_530_000,
                    total: 3_640_000,
                    ..Far::default()
                };
                far.put(&mut b);
                a.net_answer(true, &b, &cx);
                if copies {
                    // (a copy stays where it is, to be looked at)
                    return;
                }
            } else if q.what == door::ASK {
                let b = said(q.arg.get(), cf);
                a.net_answer(b != b"no app", &b, &cx);
            } else {
                a.net_answer(false, b"", &cx);
            }
        }
        panic!("it never stops asking");
    };
    settle(a);
    for &e in steps {
        a.event(e, &cx);
        settle(a);
    }
    a
}

const fn tap(x: u16, y: u16) -> [Event; 2] {
    [Event::PenDown { x, y }, Event::PenUp { x, y }]
}

fn tab(i: usize) -> [Event; 2] {
    let r = kit::foot_tab(3, i);
    tap(r.x + r.w / 2, r.y + r.h / 2)
}

fn more() -> [Event; 2] {
    let r = rp_app::menu::MORE;
    tap(r.x + r.w / 2, r.y + r.h / 2)
}

fn typed(words: &str) -> Vec<Event> {
    let mut all = tab(2).to_vec();
    all.extend(words.chars().map(Event::Char));
    all
}

/// Opened as the device opens it: its pictures' room given, the plain look.
fn open(s: &mut rp_shell::Shell, a: &'static mut Files) {
    kit::set_plain(true);
    s.give_pics(crate::emu::preview_pics());
    s.open_program_n(rp_app::system::FILES, a);
}

pub fn mocks() -> Vec<Mock> {
    let found = || [typed("lantern"), vec![Event::Done]].concat();
    let down = |n| vec![Event::Key(Key::Down); n];
    let mut all: Vec<(&'static str, &'static str, Vec<Event>, bool)> = vec![
        (
            "files-app",
            "as it opens: one list, the SD card",
            vec![],
            true,
        ),
        ("files-app-two", "the two panes", tab(1).to_vec(), true),
        ("files-app-search", "search over both cards", found(), true),
        (
            "files-app-typing",
            "search, being typed in",
            typed("lant"),
            true,
        ),
        ("files-app-menu", "its three dots", more().to_vec(), true),
        ("files-app-pad", "the D-pad among the rows", down(6), true),
    ];
    // (the places along the top)
    let r = rp_app_files::place_key(2, 1);
    let t = tap(r.x + r.w / 2, r.y + r.h / 2).to_vec();
    all.push(("files-app-cf-out", "the CF card out", t, false));
    // (the list's first row, 32 px each)
    let r = rp_draw::Rect::new(MARGIN, 185, WIDE, 32);
    all.push((
        "files-app-folder",
        "a folder opened: Music",
        tap(r.x + 200, r.y + 3 * r.h + 10).to_vec(),
        true,
    ));
    let mut picks = tap(r.x + 12, r.y + 7 * r.h + 10).to_vec();
    picks.extend(tap(r.x + 12, r.y + 8 * r.h + 10));
    all.push(("files-app-picked", "two files picked", picks.clone(), true));
    // (the keys under the list, and under the two panes' upper one)
    let tool = |y, k| {
        let r = kit::chip(rp_draw::Rect::new(MARGIN, y, WIDE, 36), 5, k);
        tap(r.x + r.w / 2, r.y + r.h / 2)
    };
    let mut two = tab(1).to_vec();
    two.extend(tap(r.x + 12, 148 + 5 * r.h + 10));
    two.extend(tool(380, 0));
    all.push(("files-app-copying", "a copy on its way", two, true));
    let carry = [picks.clone(), tool(512, 0).to_vec()].concat();
    all.push(("files-app-carry", "copied to where", carry, true));
    let mut new = tool(512, 4).to_vec();
    new.extend("Summer trip".chars().map(Event::Char));
    all.push(("files-app-new", "a new folder's name", new, true));
    let mut mocks: Vec<Mock> = all
        .into_iter()
        .map(|(name, what, steps, cf)| Mock {
            name,
            what,
            prepare: Box::new(move |s| {
                open(s, shown(&steps, cf));
            }),
        })
        .collect();
    mocks.push(Mock {
        name: "files-app-delete",
        what: "the shell asks before a deletion",
        prepare: Box::new(move |s| {
            open(s, shown(&picks, true));
            s.ask_delete(rp_shell::delete_ask::Doomed {
                name: rp_app::Text::of(b"budget 2005.xls"),
                items: 2,
                files: 2,
                folders: 0,
                bytes: 50_170,
            });
        }),
    });
    mocks.push(Mock {
        name: "files-app-settings",
        what: "its settings page",
        prepare: Box::new(|s| {
            let a = shown(&[], true);
            a.show_settings();
            open(s, a);
        }),
    });
    mocks
}
