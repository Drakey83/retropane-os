//! R1140: every page of the OS words are typed on, opened and typed into
//! through the shell: the previews `typing-*`, and the walk that holds each
//! to the one typing field (`rp_app::typed`, the pick C) and to a frame
//! with room for its whole page.

use rp_app::{Cmd, Frame, MARGIN, kit};
use rp_shell::{Input, Shell};

use crate::app_mockups::{self as mock, DIAL, Mock, open};

/// Longer than any field is wide.
const LONG: &[u8] = b"christmas jazz from new york city";
/// The same with accents, and an ending two letters of three bytes would be
/// cut in (R1128).
const ACCENTS: &str = "\u{17d}lu\u{165}ou\u{10d}k\u{fd} k\u{16f}\u{148} \u{e9}\u{e8}\u{ea} Stra\u{df}e \u{141}\u{f3}d\u{17a} \u{1e83}\u{1ef3}";
const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n3|First Light|Northwind|Harbor Lights|3|176\n";
const PLAYER: &[u8] = b"P 0 61 214 1 1 1 220\nQ 0 00010203\n";

fn tap(s: &mut Shell, x: u16, y: u16) {
    let mut f = Box::new(Frame::new());
    s.frame(&mut f);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenUp { x, y });
}

/// A tap on the words `w` where the page shows them; whether it does.
fn tap_words(s: &mut Shell, w: &[u8]) -> bool {
    let mut f = Box::new(Frame::new());
    s.redraw_all();
    s.frame(&mut f);
    let at = f.cmds_clipped().find_map(|(c, clip)| match *c {
        Cmd::Text {
            x, baseline, text, ..
        } if f.text_of(text) == w && clip.contains_point(x + 4, baseline - 5) => {
            Some((x + 4, baseline - 5))
        }
        _ => None,
    });
    if let Some((x, y)) = at {
        tap(s, x, y);
    }
    at.is_some()
}

/// [`tap_words`], the list dragged up until they show.
fn scroll_to(s: &mut Shell, w: &[u8]) {
    for _ in 0..12 {
        if tap_words(s, w) {
            break;
        }
        s.input(Input::PenDown { x: 100, y: 480 });
        for y in (300..470).rev().step_by(20) {
            s.input(Input::PenMove { x: 100, y });
            s.frame(&mut Frame::new());
        }
        s.input(Input::PenUp { x: 100, y: 300 });
        settle(s);
    }
}

fn types(s: &mut Shell, words: &[u8]) {
    for c in std::str::from_utf8(words).unwrap().chars() {
        s.typed(rp_shell::hwkeys::Typed::Char(c));
    }
}

/// What is typed in: its name, whether it is a field (else a note's page,
/// its own letters kept), the words, the page opened at it.
type Page = (&'static str, bool, &'static [u8], fn(&mut Shell));

/// The first field under a title band.
const TOP: (u16, u16) = (MARGIN + 120, kit::CONTENT.y + 18);

fn music() -> rp_app_music::MusicApp {
    rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT)
}

fn wifi(s: &mut Shell) {
    let mut w = rp_app_wireless::Wireless::new(rp_app_wireless::Layout::Tabs, true, true);
    w.show_tab(rp_app_wireless::Radio::WiFi);
    open(s, w);
}

/// Half a second run, the clock going on from page to page.
fn settle(s: &mut Shell) {
    steps(s, 30, &mut |_| {});
}

/// `n` steps of 20 ms, each one's frame to `look`.
fn steps(s: &mut Shell, n: u32, look: &mut dyn FnMut(&Frame)) {
    static CLOCK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1_000);
    for _ in 0..n {
        s.tick(CLOCK.fetch_add(20, std::sync::atomic::Ordering::Relaxed));
        let mut f = Box::new(Frame::new());
        s.frame(&mut f);
        look(&f);
    }
}

/// The bar's keyboard button, and size `k`'s key over it once it is held.
pub(crate) const BUTTON: (u16, u16) = (240, 620);
pub(crate) const fn size_key(k: usize) -> (u16, u16) {
    (108 + 43 + 89 * k as u16, 568)
}

/// The button held, the sizes up; whether the page has the button (a page
/// of the ring doesn't).
fn hold_button(s: &mut Shell) -> bool {
    if !s.keys_shown() {
        return false;
    }
    let (x, y) = BUTTON;
    s.input(rp_shell::Input::PenDown { x, y });
    settle(s);
    true
}

const PAGES: &[Page] = &[
    ("radio", true, b"jazz seattle", |s| {
        let mut app = music();
        app.show_music_tuner(DIAL, 1704, &[]);
        open(s, app);
        tap(s, 440, kit::CONTENT.y + 21);
    }),
    ("radio-empty", true, b"", |s| {
        let mut app = music();
        app.show_music_tuner(DIAL, 1704, &[]);
        open(s, app);
        tap(s, 440, kit::CONTENT.y + 21);
    }),
    ("songs", true, b"harbor", |s| {
        let mut app = music();
        app.show_music_app(rp_app_music::Tab::Songs, LIB, PLAYER);
        open(s, app);
        let r = rp_app_music::library::FIND;
        tap(s, r.x + r.w / 2, r.y + r.h / 2);
    }),
    ("contacts-find", true, b"ada", |s| {
        mock::sample_people(s);
        open(s, mock::contacts(rp_app_contacts::View::List));
        tap(s, TOP.0, TOP.1);
    }),
    ("contacts-name", true, b"Ada", |s| {
        mock::sample_people(s);
        let v = rp_app_contacts::View::Edit(rp_app_contacts::EditField::First);
        open(s, mock::contacts(v));
    }),
    ("contacts-label", true, b"Boat house", |s| {
        mock::sample_people(s);
        let v = rp_app_contacts::View::Edit(rp_app_contacts::EditField::Label(0));
        let mut c = mock::contacts(v);
        c.typed_extra(true, b"", b"2065550142");
        c.show(v);
        open(s, c);
    }),
    (
        "contacts-longlabel",
        true,
        b"Summer house on the lake",
        |s| {
            mock::sample_people(s);
            let v = rp_app_contacts::View::Edit(rp_app_contacts::EditField::Label(0));
            let mut c = mock::contacts(v);
            c.typed_extra(true, b"", b"+493012345678901");
            c.show(v);
            open(s, c);
        },
    ),
    ("notes-find", true, b"shop", |s| {
        let n = mock::notes(s, rp_app_notes::View::Home);
        open(s, n);
        tap(s, TOP.0, TOP.1);
    }),
    ("notes-title", true, b"Trip", |s| {
        let n = mock::notes(s, rp_app_notes::View::Note(0));
        open(s, n);
        tap(s, 60, 70);
    }),
    ("notes-folder", true, b"House", |s| {
        let n = mock::notes(s, rp_app_notes::View::Note(0));
        open(s, n);
        let more = rp_app::menu::MORE;
        tap(s, more.x - 80, 70);
    }),
    ("tasks-add", true, b"Pay rent fri 3pm !", |s| {
        mock::sample_tasks(s);
        open(s, mock::tasks(rp_app_tasks::View::List(None), b""));
        tap(s, TOP.0, TOP.1);
    }),
    ("tasks-lists", true, b"Garden", |s| {
        mock::sample_tasks(s);
        open(s, mock::tasks(rp_app_tasks::View::Lists, b""));
        tap(s, TOP.0, TOP.1);
    }),
    ("calendar-new", true, b"Lunch Ada fri noon", |s| {
        mock::sample_week(s);
        open(s, mock::calendar(rp_app_calendar::View::New, b""));
    }),
    ("calendar-find", true, b"dentist", |s| {
        mock::sample_week(s);
        open(s, mock::calendar(rp_app_calendar::View::Find, b""));
        tap(s, TOP.0, TOP.1);
    }),
    ("calendar-go", true, b"dec 25", |s| {
        mock::sample_week(s);
        open(s, mock::calendar(rp_app_calendar::View::Find, b""));
        tap(s, TOP.0, TOP.1);
    }),
    ("calendar-zone", true, b"new york", |s| {
        mock::sample_week(s);
        open(s, mock::calendar(rp_app_calendar::View::Zones, b""));
        tap(s, TOP.0, TOP.1);
    }),
    ("settings-find", true, b"sound", |s| {
        let p = rp_app_settings::Settings::at(19_723, s.system(), rp_app_settings::Page::Home);
        open(s, p);
        tap_words(s, b"Type to find a setting");
    }),
    ("settings-owner", true, b"Ada Kit", |s| {
        let p = rp_app_settings::Settings::at(19_723, s.system(), rp_app_settings::Page::Owner);
        open(s, p);
        tap_words(s, b"Tap to add");
    }),
    ("wifi-add", true, b"Harbor", |s| {
        wifi(s);
        scroll_to(s, b"Add a network");
    }),
    ("wifi-ping", true, b"192.168.1.1", |s| {
        wifi(s);
        scroll_to(s, b"DETAILS");
        scroll_to(s, b"Ping an address");
    }),
    ("weather-place", true, b"seattle", |s| {
        s.give_pics(crate::emu::preview_pics());
        mock::forecast(s);
        tap(s, 240, 150);
        settle(s);
        mock::tap_more(s);
        settle(s);
        tap_words(s, b"Settings");
        settle(s);
        tap_words(s, b"Add a place");
    }),
    ("start-find", true, b"cal", |s| {
        s.give_pics(crate::emu::preview_pics());
        let mut sys = s.system();
        sys.desktop = rp_app::system::Desktop::Classic;
        s.set_system(sys);
        let home = Box::leak(Box::new(rp_app_classic::Classic::new(sys)));
        s.set_desktop(Some(home));
        settle(s);
        tap(s, 50, 18);
        settle(s);
        tap(s, 150, 66);
    }),
];

pub fn mocks() -> Vec<Mock> {
    use rp_app::system::KeySize;
    use rp_weather::settings::Appearance;
    let mut all = Vec::new();
    for &(name, field, words, to) in PAGES {
        for (tail, look) in [("", Appearance::Light), ("-dark", Appearance::Dark)] {
            for (size, keys) in KeySize::ALL.into_iter().zip(["", "-medium", "-large"]) {
                for (end, long) in [
                    ("", None),
                    ("-long", Some(LONG)),
                    ("-accents", Some(ACCENTS.as_bytes())),
                    // the most a frame holds: a held letter's choices too
                    ("-held", Some(ACCENTS.as_bytes())),
                    // the button held: the sizes; and one chosen, part way
                    ("-sizes", None),
                    ("-gliding", None),
                ] {
                    // (an address takes digits only)
                    if long.is_some() && (!field || words.is_empty() || name == "wifi-ping") {
                        continue;
                    }
                    all.push(Mock {
                        name: Box::leak(format!("typing-{name}{end}{keys}{tail}").into_boxed_str()),
                        what: "R1140: words typed in",
                        prepare: Box::new(move |s| {
                            kit::set_plain(true);
                            s.set_appearance(look);
                            s.use_backdrops(true);
                            let mut sys = s.system();
                            sys.keys = size;
                            s.set_system(sys);
                            to(s);
                            types(s, long.unwrap_or(words));
                            if matches!(end, "-sizes" | "-gliding")
                                && hold_button(s)
                                && end == "-gliding"
                            {
                                let (x, y) = size_key((size as usize + 1) % 3);
                                s.input(rp_shell::Input::PenMove { x, y });
                                s.input(rp_shell::Input::PenUp { x, y });
                                steps(s, 4, &mut |_| {});
                            }
                            if end == "-held" {
                                // E
                                let (x, y) = match size {
                                    KeySize::Small => (124, 476),
                                    KeySize::Medium => (124, 454),
                                    KeySize::Large => (124, 420),
                                };
                                s.input(rp_shell::Input::PenDown { x, y });
                                settle(s);
                                settle(s);
                            }
                        }),
                    });
                }
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_app::typed;

    /// Every page typed on can be typed on with the D-pad alone, in every
    /// size: the centre on the field comes to the keyboard, the arrows to a
    /// letter, the centre types it.
    #[test]
    fn every_typing_page_types_by_the_d_pad() {
        use rp_shell::key_map::Way;
        let icons = crate::emu::today_icons();
        let ends = |s: &mut Shell, c: u8| {
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            f.cmds()
                .filter(|q| match **q {
                    Cmd::Text { text, .. } => f
                        .text_of(text)
                        .last()
                        .is_some_and(|l| l.eq_ignore_ascii_case(&c)),
                    _ => false,
                })
                .count()
        };
        let mut bad = Vec::new();
        for m in mocks() {
            if ["-dark", "-long", "-accents", "-held", "-sizes", "-gliding"]
                .iter()
                .any(|t| m.name.contains(t))
            {
                continue;
            }
            let mut s = Box::new(Shell::new(rp_today::shell_fonts(), icons, true));
            crate::emu::preview_pics().clear();
            (m.prepare)(&mut s);
            settle(&mut s);
            // (a letter no word on these pages ends with; a pad has digits)
            let key = |s: &Shell| {
                (*b"j7")
                    .into_iter()
                    .find_map(|c| s.way_to_key(c).map(|w| (c, w)))
            };
            // The centre on the field, or Down past the page's own.
            s.input(Input::Key(rp_shell::Key::Enter));
            settle(&mut s);
            let mut downs = 0;
            while key(&s).is_none() && downs < 40 {
                s.input(Input::Key(rp_shell::Key::Down));
                settle(&mut s);
                downs += 1;
            }
            let Some((c, _)) = key(&s) else {
                bad.push(format!("{}: Down never comes to the keyboard", m.name));
                continue;
            };
            let before = ends(&mut s, c);
            for _ in 0..40 {
                match s.way_to_key(c) {
                    Some(Way::Go(k)) => {
                        s.input(Input::Key(k));
                    }
                    _ => break,
                }
            }
            if s.way_to_key(c) != Some(Way::There) {
                bad.push(format!("{}: the arrows never come to its key", m.name));
                continue;
            }
            s.input(Input::Key(rp_shell::Key::Enter));
            settle(&mut s);
            // (Calendar says what it read of the line, too)
            if ends(&mut s, c) <= before {
                bad.push(format!("{}: Enter typed nothing ({downs} Downs)", m.name));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Every page with the keyboard's button goes from every size to every
    /// other with room in each frame of the way, and types on after it.
    #[test]
    fn every_typing_page_changes_its_keys_size() {
        let icons = crate::emu::today_icons();
        let (mut with, mut without, mut most) = (0, Vec::new(), (0, ""));
        for m in mocks() {
            if ["-long", "-accents", "-held", "-sizes", "-gliding"]
                .iter()
                .any(|t| m.name.contains(t))
            {
                continue;
            }
            let mut s = Box::new(Shell::new(rp_today::shell_fonts(), icons, true));
            crate::emu::preview_pics().clear();
            (m.prepare)(&mut s);
            settle(&mut s);
            for k in [1, 2, 0, 2, 1, 0] {
                if !hold_button(&mut s) {
                    without.push(m.name);
                    break;
                }
                with += 1;
                let mut look = |f: &Frame| {
                    assert!(!f.overflowed(), "{}: past the frame's commands", m.name);
                    most = most.max((f.cmds().count(), m.name));
                };
                steps(&mut s, 1, &mut look);
                let (x, y) = size_key(k);
                s.input(Input::PenMove { x, y });
                s.input(Input::PenUp { x, y });
                steps(&mut s, 14, &mut look);
                assert_eq!(s.system().keys as usize, k, "{}", m.name);
            }
        }
        println!("{with} changes; the most commands {most:?}; no button: {without:?}");
        assert!(with > 200 && most.0 <= 250, "{with} {most:?}");
        assert!(without.is_empty(), "no button: {without:?}");
    }

    /// Every page typed on shows its words in the one field: the large
    /// letters, the solid cursor after them, all of it over the keyboard and
    /// inside its field, and the page whole in its frame.
    #[test]
    fn every_typing_page_draws_the_one_field() {
        let icons = crate::emu::today_icons();
        let mut bad = Vec::new();
        let mut most = (0, "");
        for m in mocks() {
            let mut s = Box::new(Shell::new(rp_today::shell_fonts(), icons, true));
            // (a store of its own to each: the dial's glass is pictures)
            crate::emu::preview_pics().clear();
            (m.prepare)(&mut s);
            settle(&mut s);
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            // (a sixteenth spare: a pressed key's pop-up, a notice)
            if f.overflowed() || f.cmds().count() > 240 {
                let mut by = std::collections::BTreeMap::<String, u32>::new();
                for c in f.cmds() {
                    let d = format!("{c:?}");
                    *by.entry(d.split([' ', '{']).next().unwrap_or("").into())
                        .or_default() += 1;
                }
                println!("{} {by:?}", m.name);
                bad.push(format!("{}: past the frame's commands", m.name));
            }
            let cursors: Vec<_> = f
                .cmds_clipped()
                .filter_map(|(c, clip)| match *c {
                    Cmd::Tint { r, color }
                        if [typed::blue(true), typed::blue(false)].contains(&color)
                            && r.w == typed::CURSOR_W =>
                    {
                        Some((r, clip))
                    }
                    _ => None,
                })
                .collect();
            if m.name.contains("-held") {
                // (ę is in none of the words typed here; a name's is a capital)
                let up = f.cmds().any(|c| match *c {
                    Cmd::Text { text, .. } => ["\u{119}", "\u{118}"]
                        .contains(&std::str::from_utf8(f.text_of(text)).unwrap_or("")),
                    _ => false,
                });
                if !up {
                    bad.push(format!("{}: no accents up", m.name));
                }
            }
            most = most.max((f.cmds().count(), m.name));
            let [(cur, clip)] = cursors[..] else {
                bad.push(format!("{}: {} cursors", m.name, cursors.len()));
                continue;
            };
            // (Medium's and Large's row of words stands 34 px over the keys;
            // Music suggests none, so its Songs keeps its field right there)
            let row = m.name.contains("-medium") || m.name.contains("-large");
            let top = if row && !m.name.contains("songs") {
                358
            } else {
                392
            };
            if cur.intersect(&clip) != cur || cur.bottom() > top {
                bad.push(format!("{}: the cursor cut, {cur:?}", m.name));
            }
            if m.name.contains("empty") {
                continue;
            }
            // the words' end stands just before the cursor, large
            let large = rp_today::shell_fonts().title;
            let end = f.cmds().any(|c| match *c {
                Cmd::Text { x, font, text, .. } => {
                    font.ascent == large.ascent && x + large.width(f.text_of(text)) + 2 == cur.x
                }
                _ => false,
            });
            if !end {
                let said: Vec<_> = f
                    .cmds()
                    .filter_map(|c| match *c {
                        Cmd::Text { x, text, font, .. } => Some((
                            x,
                            font.width(f.text_of(text)),
                            String::from_utf8_lossy(f.text_of(text)).into_owned(),
                        )),
                        _ => None,
                    })
                    .filter(|t| t.0 + t.1 + 8 > cur.x && t.0 < cur.x)
                    .collect();
                bad.push(format!("{}: no large words at {cur:?}: {said:?}", m.name));
            }
        }
        println!("the fullest frame: {} commands, {}", most.0, most.1);
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
    /// Radio's dial with the keyboard up and no room for its glass's
    /// pictures (its scale was a command a tick then, some 330 in all: the
    /// frame's last marks were missing): every mark there, with room over.
    #[test]
    fn radios_dial_keeps_its_marks_with_the_picture_store_full() {
        // a layer of the dial's glass, as the store keeps it
        const GLASS: (u16, u16) = (58, 150);
        let icons = crate::emu::today_icons();
        let mut seen = 0;
        for m in mocks() {
            if !m.name.contains("typing-radio") {
                continue;
            }
            let mut s = Box::new(Shell::new(rp_today::shell_fonts(), icons, true));
            let pics = crate::emu::preview_pics();
            pics.clear();
            // (held for a program that never gives one up)
            let (w, h) = GLASS;
            pics.set_owner(u8::MAX);
            while pics.alloc_exact(w, h).is_some() {}
            pics.set_owner(0);
            (m.prepare)(&mut s);
            settle(&mut s);
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            assert!(!f.overflowed(), "{}", m.name);
            let n = f.cmds().count();
            println!("{}: {n} commands", m.name);
            assert!(n <= 240, "{}: {n}", m.name);
            let glass = f
                .cmds()
                .any(|c| matches!(*c, Cmd::Cover { pic, .. } if (pic.w, pic.h) == GLASS));
            assert!(!glass, "{}: the store was not full", m.name);
            let scale = f.cmds().any(
                |c| matches!(c, Cmd::Text { font, .. } if core::ptr::eq(*font, &rp_app::ticks::TICKS)),
            );
            seen += u32::from(scale);
        }
        crate::emu::preview_pics().clear();
        assert!(seen >= 4, "the dial shown on {seen} pages");
    }
}
