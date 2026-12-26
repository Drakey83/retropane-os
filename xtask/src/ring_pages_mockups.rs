//! The ring's seven pages beside Today for `cargo xtask ui-preview`
//! (docs/design/spb-pages.md SPB-7f): the pages program itself
//! (`rp_app_home::Pages`), hosted by the shell and drawn by the image's
//! own 2D renderer code, as every app's previews are, so only what the
//! X51v draws can appear. Its card questions are answered here as the
//! image answers them: the Classic icon files cut from the atlas in the
//! repository (`crate::deskicons`), sample file lists, and the pictures
//! read a piece at a time from this checkout's local copies when it has
//! them (`local/imgfs-*`: never committed; without them the thumbnails
//! show the files' names, as the device does before they are cut).
//!
//! The first drafts of these pages (2026-12-04, the kit's pieces drawn by
//! hand here for the owner's look) became the program; the owner signed
//! off the look on the Aero sheet ("Yes, build it").

use rp_app::system::System;
use rp_app_home::{PAGES, Pages};

use crate::app_mockups::Mock;

/// The previews' today (app_mockups' TODAY: Monday 1 January 2024).
const TODAY: i32 = 19_723;

/// Sample lists the card would name (`n|name` lines).
const MUSIC: &[u8] = b"0|Blue Monday.mp3\n1|Bizarre Love Triangle.mp3\n2|Enjoy the Silence.mp3\n3|Just Like Heaven.mp3\n4|Personal Jesus.mp3\n5|Temptation.mp3\n";
/// The Music app's library as `CARDLIB` reads it (R756): the six songs of
/// [`MUSIC`] first, with their albums and lengths, then more of the same
/// albums.
const LIBRARY: &[u8] = b"0|Blue Monday|New Order|Power, Corruption & Lies|0|448\n\
1|Bizarre Love Triangle|New Order|Brotherhood|10|262\n\
2|Enjoy the Silence|Depeche Mode|Violator|6|373\n\
3|Just Like Heaven|The Cure|Kiss Me, Kiss Me, Kiss Me|7|212\n\
4|Personal Jesus|Depeche Mode|Violator|2|296\n\
5|Temptation|New Order|Substance|8|419\n\
6|World in My Eyes|Depeche Mode|Violator|1|266\n\
7|Sweetest Perfection|Depeche Mode|Violator|3|283\n\
8|Halo|Depeche Mode|Violator|4|270\n\
9|Waiting for the Night|Depeche Mode|Violator|5|367\n\
10|Policy of Truth|Depeche Mode|Violator|7|295\n\
11|Blue Dress|Depeche Mode|Violator|8|341\n\
12|Clean|Depeche Mode|Violator|9|328\n\
13|Age of Consent|New Order|Power, Corruption & Lies|1|315\n\
14|Your Silent Face|New Order|Power, Corruption & Lies|3|360\n\
15|Leave Me Alone|New Order|Power, Corruption & Lies|8|281\n\
16|Why Can't I Be You?|The Cure|Kiss Me, Kiss Me, Kiss Me|5|191\n\
17|Catch|The Cure|Kiss Me, Kiss Me, Kiss Me|4|163\n\
18|Hot Hot Hot!!!|The Cure|Kiss Me, Kiss Me, Kiss Me|9|212\n\
19|Paradise|New Order|Brotherhood|1|231\n\
20|Weirdo|New Order|Brotherhood|2|233\n\
21|True Faith|New Order|Substance|11|355\n\
22|Ceremony|New Order|Substance|1|263\n\
23|1963|New Order|Substance|12|333\n";
/// The player's state in the mock-ups: the third song 1:42 in, shuffle
/// off, repeat all, the album's songs queued from it.
const PLAYER: &[u8] = b"P 2 102 230 dbc9a865 0 1 373\nQ 0 0206070809040a0b0c\n";
const VIDEOS: &[u8] = b"0|Trip to the coast.mp4\n1|Birthday.mp4\n2|Snow day.mp4\n3|Concert.avi\n";

/// The local pictures standing in for the card's (none in the repository).
fn local_pictures() -> Vec<std::path::PathBuf> {
    let root = crate::workspace_root();
    let mut v = Vec::new();
    for dir in ["local/imgfs-a08", "local/imgfs-l16"] {
        if let Ok(rd) = std::fs::read_dir(root.join(dir)) {
            let mut files: Vec<_> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg")))
                .collect();
            files.sort();
            v.extend(files);
        }
    }
    v.truncate(12);
    v
}

/// The player's answer while LegacySync plays one of Spotify's (K12).
const PC_PLAYER: &[u8] = b"P 255 61 285 dbc9a865 0 0 214\nQ 0 \nR p Northwind\tBlue Hour\nL 1\t1\t61000\t214000\t0\t1\tspotify:track:1\tBlue Hour\tNorthwind\tHarbor Lights\thttps://i.scdn.co/image/3\n";

/// A search of playlists, as LegacySync answers it.
const SPOTIFY_FOUND: &[u8] = b"T\t214\t0\t10\n\
P\tspotify:playlist:1\tRoad Trip 2025\tMe\t\t64\thttps://i.scdn.co/image/1\n\
P\tspotify:playlist:2\tOn the road again\tMe\t\t31\thttps://i.scdn.co/image/2\n\
p\tspotify:playlist:3\tOpen Road\tNorthwind Radio\t\t0\thttps://i.scdn.co/image/3\n\
p\tspotify:playlist:4\tCoast Road Classics\tThe Tidelines\t\t0\thttps://i.scdn.co/image/4\n\
p\tspotify:playlist:5\tRoad House Blues\tJuniper Lane\t\t0\thttps://i.scdn.co/image/5\n\
p\tspotify:playlist:6\tCountry Roads\tNorthwind Radio\t\t0\thttps://i.scdn.co/image/6\n";

/// The card's questions answered as the image answers them, until the
/// program asks no more.
fn answer_card(s: &mut rp_shell::Shell) {
    answer_as(s, PLAYER, 20_000);
}

/// [`answer_card`] with the player saying `player`, the motion after it
/// from `ms` on.
fn answer_as(s: &mut rp_shell::Shell, player: &[u8], ms: u32) {
    let pics = local_pictures();
    // the desktop's icons and the black-glass Music page's baked pieces
    let icons = crate::deskicons::card_files(&crate::workspace_root())
        .ok()
        .map(|mut v| {
            v.extend(crate::music_mockups::card_files());
            v
        });
    // (kept between calls: a cover asked for in one is taken in a later)
    static COVER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(3);
    use std::sync::atomic::Ordering::Relaxed;
    for _ in 0..900 {
        let mut f = rp_draw::Frame::new();
        s.frame(&mut f);
        let Some((what, arg, _)) = s.card_ask() else {
            // Then a second of the motion a page started (the Music deck's
            // record out of its sleeve), as the shell's ticks give it.
            for k in 0..34u32 {
                let _ = s.tick(ms + k * 30);
                let mut f = rp_draw::Frame::new();
                s.frame(&mut f);
            }
            return;
        };
        let words = arg.get().to_vec();
        match what {
            b"CARDPACK" => {
                let stem = String::from_utf8_lossy(&words).into_owned();
                match icons.as_ref().and_then(|v| v.iter().find(|f| f.1 == stem)) {
                    Some(f) => s.card_answer(true, &f.0),
                    None => s.card_answer(false, b"not on the card"),
                }
            }
            b"CARDFILES" => match &words[..] {
                b"mus" => s.card_answer(true, MUSIC),
                b"vid" => s.card_answer(true, VIDEOS),
                b"pic" => {
                    let mut list = Vec::new();
                    for (k, p) in pics.iter().enumerate() {
                        let name = p
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        list.extend_from_slice(format!("{k}|{name}\n").as_bytes());
                    }
                    s.card_answer(true, &list);
                }
                _ => s.card_answer(true, b""),
            },
            b"CARDFILE" => {
                // "n pic offset": four bytes of the size, then a piece.
                let text = String::from_utf8_lossy(&words).into_owned();
                let mut w = text.split(' ');
                let n: usize = w.next().and_then(|v| v.parse().ok()).unwrap_or(99);
                let _kind = w.next();
                let off: usize = w.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                match pics.get(n).and_then(|p| std::fs::read(p).ok()) {
                    Some(bytes) => {
                        let mut body = (bytes.len() as u32).to_le_bytes().to_vec();
                        let end = (off + 32 * 1024).min(bytes.len());
                        body.extend_from_slice(&bytes[off.min(end)..end]);
                        s.card_answer(true, &body);
                    }
                    None => s.card_answer(false, b"no such file"),
                }
            }
            // The player with the list's third song out and playing, 1:42
            // in (the mock-up's still), and what that song says of itself.
            b"CARDPLAY" => s.card_answer(true, player),
            // LegacySync's connection: the song's cover, whole at once
            b"CARDHUB" => {
                let mut b = [0u8; 300];
                let n = s.program_body(0, &mut b);
                if b[..n].starts_with(b"take ") {
                    let from = String::from_utf8_lossy(&b[5..n]).parse().unwrap_or(0usize);
                    let cover = COVER.load(Relaxed);
                    let file = format!("local/preview-covers/{cover}.jpg");
                    let file = crate::workspace_root().join(file);
                    let bytes = std::fs::read(file).unwrap_or_default();
                    let mut body = vec![b'+'];
                    body.extend((bytes.len() as u32).to_le_bytes());
                    let end = (from + 32 * 1024).min(bytes.len());
                    body.extend_from_slice(&bytes[from.min(end)..end]);
                    s.card_answer(true, &body);
                } else {
                    // (an address's last digit is its picture)
                    if let Some(d) = b[..n].last().filter(|d| d.is_ascii_digit()) {
                        COVER.store(usize::from(d - b'0') % 8, Relaxed);
                    }
                    s.card_answer(true, b"1");
                }
            }
            // the whole library on its first page (24 songs past one page
            // of eight in the OS: the mock-up's card answers it at once)
            b"CARDLIB" => s.card_answer(true, if words == b"0" { LIBRARY } else { b"" }),
            b"CARDSONG" => {
                s.card_answer(true, b"Enjoy the Silence\nDepeche Mode\nViolator\n9 J S\n")
            }
            // covers painted for the previews (local/preview-covers, none
            // of them anyone's), one a song: "n offset", as the card's
            // (R1067: none kept finished, so each is read here)
            b"CARDART" => s.card_answer(true, &[7; 8]),
            b"CARDARTPUT" => s.card_answer(true, b""),
            b"CARDCOVER" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let mut w = text.split(' ').map(|v| v.parse::<usize>().unwrap_or(0));
                let (n, off) = (w.next().unwrap_or(0), w.next().unwrap_or(0));
                let file = format!("local/preview-covers/{}.jpg", n % 8);
                match std::fs::read(crate::workspace_root().join(file)) {
                    Ok(bytes) => {
                        let mut body = (bytes.len() as u32).to_le_bytes().to_vec();
                        let end = (off + 32 * 1024).min(bytes.len());
                        body.extend_from_slice(&bytes[off.min(end)..end]);
                        s.card_answer(true, &body);
                    }
                    Err(_) => s.card_answer(false, b"no cover"),
                }
            }
            _ => s.card_answer(false, b"not a card question"),
        }
    }
}

/// The sample week, and two tasks due today and one late, for Agenda.
fn agenda_data(s: &mut rp_shell::Shell) {
    use rp_pim::store::{Kind, tag};
    crate::app_mockups::sample_week(s);
    let Some(store) = s.pim() else { return };
    for (title, day) in [
        (&b"Renew library books"[..], TODAY),
        (b"Call the garage", TODAY),
        (b"Send the invoice", TODAY - 2),
    ] {
        let d = (day as u32).to_le_bytes();
        store
            .put(Kind::Task, None, &[(tag::TITLE, title), (tag::DUE, &d)])
            .expect("tasks fit");
    }
    s.pim_loaded();
}

/// The glass's settings the R560 sheet shows: name, shade, darkness (the
/// transparency turned round), streaks.
const GLASS_SETS: [(&str, u8, u8, u8); 5] = [
    ("approved", 50, 50, 50),
    ("shade0", 0, 50, 50),
    ("shade100", 100, 50, 50),
    ("clear-streaky", 50, 0, 100),
    ("solid-plain", 50, 100, 0),
];

/// Agenda and System at each of [`GLASS_SETS`], light and dark (R560:
/// the three sliders; R509: the clock card and the title band glass).
fn glass_mocks() -> Vec<Mock> {
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (set, tint, glass, streaks) in GLASS_SETS {
            for page in [rp_app_home::AGENDA, rp_app_home::SYSTEM] {
                let sys = System {
                    tints: [tint, tint],
                    glass,
                    streaks,
                    ..System::DEFAULT
                };
                let name = PAGES[usize::from(page)].to_ascii_lowercase();
                all.push(Mock {
                    name: Box::leak(format!("glass-{set}-{name}{suffix}").into_boxed_str()),
                    what: "R560: the glass's three sliders at one setting",
                    prepare: Box::new(move |s| {
                        s.set_appearance(look);
                        let grid = Box::leak(Box::new(rp_shell::glass::Grid {
                            sets: [rp_shell::glass::NO_SET; rp_shell::glass::GRID],
                            glows: rp_shell::glass::NO_GLOWS,
                        }));
                        s.give_glass(Some(rp_shell::glass::make(grid)));
                        s.set_system(System {
                            light: s.system().light,
                            ..sys
                        });
                        s.set_appearance(look);
                        if page == rp_app_home::AGENDA {
                            agenda_data(s);
                        } else {
                            crate::emu::empty_organiser(s);
                        }
                        s.give_pics(crate::emu::preview_pics());
                        s.open_program(Box::leak(Box::new(Pages::opened(
                            sys,
                            rp_app::INTENT_PAGE + page,
                        ))));
                        answer_card(s);
                    }),
                });
            }
        }
    }
    all
}

/// Every page, light and dark.
pub fn mocks() -> Vec<Mock> {
    let whats = [
        "Ring page 2, Games: the game to continue with Play, every game",
        "Ring page 3, Applications: favourites, then every program with the card's icons",
        "Ring page 4, Music: the player (none yet, said so), the card's songs",
        "Ring page 5, Videos: the player (none yet, said so), the card's videos",
        "Ring page 6, Pictures: the card's pictures as thumbnails, one chosen made the wallpaper",
        "Ring page 7, Agenda: the clock, today's events and the tasks due from the store",
        "Ring page 8, System: status, the look, the motion, the glass, the desktop",
    ];
    let mut all = glass_mocks();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (page, what) in whats.into_iter().enumerate() {
            let name = PAGES[page].to_ascii_lowercase();
            all.push(Mock {
                name: Box::leak(format!("ring-{}-{name}{suffix}", page + 2).into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    if page == usize::from(rp_app_home::AGENDA) {
                        agenda_data(s);
                    } else {
                        crate::emu::empty_organiser(s);
                    }
                    s.give_pics(crate::emu::preview_pics());
                    s.open_program(Box::leak(Box::new(Pages::opened(
                        System::DEFAULT,
                        rp_app::INTENT_PAGE + page as u8,
                    ))));
                    answer_card(s);
                }),
            });
        }
        // R682: Games and System with the radios live (a controller and
        // the headset connected, Home joined), in the look as it ships.
        for (page, key, what) in [
            (
                rp_app_home::GAMES,
                "games",
                "R682, Games fuller: READY TO PLAY reads the controller, where the sound goes and Game Mode's memory live",
            ),
            (
                rp_app_home::SYSTEM,
                "system",
                "R682, System fuller: the Wi-Fi tile names the network joined, Bluetooth counts the devices connected",
            ),
            (
                rp_app_home::MUSIC,
                "music",
                "R682, Music fuller: PLAYS TO names where the sound goes (the connected headset, else the speaker), live",
            ),
        ] {
            all.push(Mock {
                name: Box::leak(format!("r682-{key}-live{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    rp_app::kit::set_plain(true);
                    s.set_appearance(look);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    s.open_program(Box::leak(Box::new(Pages::opened(
                        System::DEFAULT,
                        rp_app::INTENT_PAGE + page,
                    ))));
                    answer_card(s);
                    live_radios(s);
                }),
            });
        }
    }
    music_app_mocks(&mut all);
    all
}

/// R756: the full-screen Music app, every tab and an album's page, in
/// both looks.
fn music_app_mocks(all: &mut Vec<Mock>) {
    use rp_app_home::Tab;
    let shots: [(&str, Option<Tab>, &str); 8] = [
        (
            "now",
            Some(Tab::Now),
            "R756, Music app: Now Playing, the deck whole, shuffle and repeat, UP NEXT from the OS's queue",
        ),
        (
            "songs",
            Some(Tab::Songs),
            "R813, Music app: each album's songs beside its sleeve, the tabs, the dock",
        ),
        (
            "find",
            Some(Tab::Songs),
            "R813, Music app: a search in the tabs' place",
        ),
        ("genres", Some(Tab::Genres), "R813, Music app: Genres"),
        (
            "lists",
            Some(Tab::Lists),
            "R813, Music app: Lists, the card's playlists",
        ),
        (
            "albums",
            Some(Tab::Albums),
            "R756, Music app: Albums as sleeves three across",
        ),
        (
            "artists",
            Some(Tab::Artists),
            "R756, Music app: Artists, each with its albums and songs counted",
        ),
        (
            "album",
            None,
            "R756, Music app: an album's page, PLAY and SHUFFLE, its songs by track",
        ),
    ];
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        // K12: one of Spotify's, as the OS's player and LegacySync say it
        all.push(Mock {
            name: Box::leak(format!("music-spotify-now{suffix}").into_boxed_str()),
            what: "K12, Music app: Now Playing, a song of Spotify's from the PC",
            prepare: Box::new(move |s| {
                s.set_appearance(look);
                crate::emu::empty_organiser(s);
                s.give_pics(crate::emu::preview_pics());
                let p = Box::leak(Box::new(rp_app_music::MusicApp::new(System::DEFAULT)));
                p.show_music_app(Tab::Now, LIBRARY, PC_PLAYER);
                s.open_program(p);
                for k in 0..5 {
                    answer_as(s, PC_PLAYER, 20_000 + k * 1100);
                }
            }),
        });
        // K12: Spotify searched for playlists, their covers on the rows
        for (key, typing) in [("search", false), ("typing", true)] {
            all.push(Mock {
                name: Box::leak(format!("music-spotify-find-{key}{suffix}").into_boxed_str()),
                what: "K12, Music app: Spotify searched by kind, the owner's own playlists first",
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    let p = Box::leak(Box::new(rp_app_music::MusicApp::new(System::DEFAULT)));
                    p.show_music_app(Tab::Lists, LIBRARY, PC_PLAYER);
                    p.show_spotify_search(b"road", 2, typing, SPOTIFY_FOUND);
                    s.open_program(p);
                    for k in 0..12 {
                        answer_as(s, PC_PLAYER, 20_000 + k * 1100);
                    }
                }),
            });
        }
        for (key, tab, what) in shots {
            all.push(Mock {
                name: Box::leak(format!("r756-music-app-{key}{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    let p = Box::leak(Box::new(rp_app_music::MusicApp::new(System::DEFAULT)));
                    match tab {
                        Some(Tab::Lists) => {
                            p.show_music_playlists(
                                LIBRARY,
                                PLAYER,
                                b"0|Road trip.m3u8\n1|Mix.m3u\n",
                            );
                        }
                        Some(t) if key == "find" => {
                            p.show_music_app(t, LIBRARY, PLAYER);
                            p.show_find(b"the");
                        }
                        Some(t) => p.show_music_app(t, LIBRARY, PLAYER),
                        None => p.show_music_album(LIBRARY, PLAYER, b"Violator"),
                    }
                    s.open_program(p);
                    answer_card(s);
                }),
            });
        }
    }
}

/// The radios as a mock-up's OS tells them: both on, Home joined, a
/// controller and the headset connected.
fn live_radios(s: &mut rp_shell::Shell) {
    use rp_app::radio::{Kind, Note};
    let name = |t: &[u8]| {
        let mut n = [0u8; 32];
        n[..t.len()].copy_from_slice(t);
        (n, t.len() as u8)
    };
    s.radio_note(Note::Radios {
        wifi: true,
        bt: true,
    });
    let (n, len) = name(b"Home");
    s.radio_note(Note::WifiJoined {
        name: n,
        len,
        addr: [192, 168, 1, 114],
    });
    for (id, t, kind) in [
        (0x80, &b"Wireless Controller"[..], Kind::Controller),
        (0x81, b"Headphones", Kind::Headset),
    ] {
        let (n, len) = name(t);
        s.radio_note(Note::Found {
            id,
            name: n,
            len,
            kind,
            paired: true,
            connected: true,
        });
    }
}
