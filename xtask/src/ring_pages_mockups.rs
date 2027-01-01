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
//! hand here for the look) became the program; the user signed off the
//! look on the Aero sheet.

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
/// [`LIBRARY`] by seven artists.
fn peopled() -> Vec<u8> {
    let mut out = String::new();
    for (k, line) in String::from_utf8_lossy(LIBRARY).lines().enumerate() {
        let mut w: Vec<&str> = line.split('|').collect();
        w[2] = [
            "Garth Brooks",
            "Big & Rich",
            "Johnny Cash",
            "Alan Jackson",
            "Paul McCartney",
            "George Strait",
            "New Order",
        ][k * 5 % 7];
        out += &(w.join("|") + "\n");
    }
    out.into_bytes()
}

/// [`LIBRARY`] with a genre a song.
fn genred() -> Vec<u8> {
    let mut out = Vec::new();
    for (k, line) in LIBRARY.split_inclusive(|&c| c == b'\n').enumerate() {
        let of = [
            "Electronic",
            "Rock",
            "Synthpop",
            "Live",
            "Dance",
            "Electronic",
        ][k % 6];
        out.extend_from_slice(line.trim_ascii_end());
        out.extend_from_slice(format!("|{of}\n").as_bytes());
    }
    out
}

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

/// What Spotify played last, as LegacySync answers it.
const SPOTIFY_LATELY: &[u8] = b"T\t50\t0\t6\n\
S\tspotify:track:1\tMan on the Run\tPaul McCartney\tMan on the Run\t231\thttps://i.scdn.co/image/3\n\
S\tspotify:track:2\tBig Time\tBig & Rich\tHorse of a Different Color\t236\thttps://i.scdn.co/image/5\n\
S\tspotify:track:3\tI Walk the Line\tJohnny Cash\tThe Fabulous\t165\thttps://i.scdn.co/image/2\n";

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

/// No game's folder on the cards (the pictures of a page without one).
static NO_GAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The old games (`local/apps`; none in the repository) as the OS finds
/// them: folder, program, card, and its own icon.
const HIS: [(&str, &str, u8); 7] = [
    ("Pocket Doom", "DoomGLES.exe", 0),
    ("Pocket Doom 2", "Doom2GLES.exe", 0),
    ("HereticGLES", "HereticGLES.exe", 0),
    ("Quake 3", "Q3CE.EXE", 1),
    ("thps2", "THPS2.exe", 0),
    ("cod2", "cod2.exe", 0),
    ("vpgles", "VPMobileGLES.exe", 1),
];

/// The games on the page, as the OS was last told.
static ON_PAGE: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// `HIS[n]`'s own icon at 48 px, as `CARDGAMEICON` answers it.
fn his_icon(n: usize) -> Option<Vec<u8>> {
    let (folder, exe, _) = HIS.get(n)?;
    let apps = std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
        .join("retropane-os/local/apps");
    let file = std::fs::read(apps.join(folder).join(exe)).ok()?;
    let mut read = |at: u32, b: &mut [u8]| {
        let at = at as usize;
        let from = file.get(at..at + b.len());
        from.map(|f| b.copy_from_slice(f)).is_some()
    };
    let mut out = vec![0u8; 48 * 48 * 4];
    rp_today::gameicon::program(
        &mut read,
        &mut vec![0; rp_today::gameicon::PROGRAM_ROOM],
        &mut vec![0; 64 * 1024],
        &mut out,
        48,
    )
    .then_some(out)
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
            // each game's own icon in its slot, as the image puts it there
            // (from the owner's game files, when they are here)
            let game =
                crate::emu::hl_folder().and_then(|g| std::fs::read(g.join("valve/game.ico")).ok());
            for (pack, stem) in v.iter_mut().map(|f| (&mut f.0, &f.1)) {
                let widgets = stem.as_bytes() == rp_app::system::WIDGET_PACK;
                let side = stem.strip_prefix("DKI").and_then(|s| s.parse().ok());
                let side = if widgets { Some(64) } else { side };
                let (Some(side), Some(game)) = (side, &game) else {
                    continue;
                };
                let one: usize = side * side * 4;
                let slot = if widgets {
                    rp_app::system::WIDGET_GAMES
                } else {
                    usize::from(rp_app::system::GAME_ICONS[0])
                };
                let at = slot * one;
                let mut work = vec![0u8; 64 * 1024];
                if let Some(out) = pack.get_mut(at..at + one) {
                    let shown = rp_today::gameicon::icon(game, &mut work, out, side);
                    assert!(shown, "the game's own icon at {side}");
                }
            }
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
            b"CARDGAMES" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let only = text.split(' ').nth(1).and_then(|w| w.parse().ok());
                let only: u8 = only.unwrap_or(0);
                let these = || {
                    let on = move |p: &(usize, &(&str, &str, u8))| only == 0 || p.1.2 + 1 == only;
                    HIS.iter().enumerate().filter(on)
                };
                let port = u8::from(!NO_GAMES.load(Relaxed));
                let on = ON_PAGE.lock().unwrap().clone();
                let these: Vec<_> = these()
                    .filter(|t| !on.contains(&(t.0 as u32 + 16)))
                    .collect();
                let mut b = format!("0 {} {port}\n", these.len());
                for (n, (folder, exe, card)) in these {
                    b += &format!("{:08x} {card} {folder}|{exe}\n", n + 16);
                }
                s.card_answer(true, b.as_bytes());
            }
            b"CARDGAMESON" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let mut on = ON_PAGE.lock().unwrap();
                if text.starts_with('=') {
                    on.clear();
                }
                let numbers = text.trim_start_matches('=').split(' ');
                let numbers = numbers.filter_map(|w| u32::from_str_radix(w, 16).ok());
                let n = on.len();
                on.extend(numbers);
                let n = on.len() - n;
                drop(on);
                s.card_answer(true, &vec![b'1'; n]);
            }
            // (several at once, as the image answers: how many it speaks of, a
            // bit for each there is, two bytes more, then their pixels)
            b"CARDGAMEICON" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let mut answer = vec![0u8; 4];
                for (k, w) in text.split_whitespace().enumerate() {
                    answer[0] += 1;
                    let n = usize::from_str_radix(w, 16).ok();
                    if let Some(icon) = n.and_then(|n| his_icon(n.checked_sub(16)?)) {
                        answer[1] |= 1 << k;
                        answer.extend_from_slice(&icon);
                    }
                }
                s.card_answer(true, &answer);
            }
            // an old game's last scene as an emulator run left it
            // (local/preview-games, none in the repository)
            b"CARDGAMESCENE" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let w: Vec<&str> = text.split(' ').collect();
                let n = w.first().and_then(|w| u32::from_str_radix(w, 16).ok());
                let num = |k: usize| w.get(k).and_then(|w| w.parse::<usize>().ok()).unwrap_or(0);
                let file = format!("local/preview-games/s{:x}.565", n.unwrap_or(0));
                match std::fs::read(crate::workspace_root().join(file))
                    .ok()
                    .and_then(|b| b.get(num(1)..num(1) + num(2)).map(<[u8]>::to_vec))
                {
                    Some(mut piece) => {
                        piece.push(1);
                        s.card_answer(true, &piece);
                    }
                    None => s.card_answer(false, b"no such picture"),
                }
            }
            // the games' pictures (local/preview-games, none in the
            // repository): "game offset length"
            b"CARDGAMEPIC" => {
                let text = String::from_utf8_lossy(&words).into_owned();
                let mut w = text.split(' ').map(|v| v.parse::<usize>().unwrap_or(0));
                let mut next = || w.next().unwrap_or(0);
                let (n, off, len) = (next(), next(), next());
                let file = format!("local/preview-games/{n}.565");
                match std::fs::read(crate::workspace_root().join(file))
                    .ok()
                    .and_then(|b| b.get(off..off + len).map(<[u8]>::to_vec))
                {
                    Some(piece) => s.card_answer(true, &piece),
                    None => s.card_answer(false, b"no such picture"),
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
            // 33 MB of the memory free, 12 GB of a 32 GB card (R682's picture)
            b"CARDSPACE" => {
                let mut b = Vec::new();
                b.extend(((316u64 << 30) / 10).to_le_bytes());
                b.extend(((12u64 << 30) + (1 << 20)).to_le_bytes());
                b.push(1);
                b.extend((33u32 << 20).to_le_bytes());
                b.extend((64u32 << 20).to_le_bytes());
                s.card_answer(true, &b);
            }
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
                "R682, Games A as picked, with the games there are: where he left off, what a game plays with, the key that adds one",
            ),
            (
                rp_app_home::GAMES,
                "games-none",
                "R682, the Games card with no game on either card: which show up, and the key that adds one",
            ),
            (
                rp_app_home::SYSTEM,
                "system",
                "R682, System A as picked: the battery, the memory and the SD card as instruments, the radios, the volume, the screen",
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
                    NO_GAMES.store(key == "games-none", std::sync::atomic::Ordering::Relaxed);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    s.open_program(Box::leak(Box::new(Pages::opened(
                        System::DEFAULT,
                        rp_app::INTENT_PAGE + page,
                    ))));
                    answer_card(s);
                    live_radios(s);
                    s.set_battery(rp_shell::Battery {
                        mv: 3950,
                        docked: false,
                        level: 82,
                    });
                    // (the volume at 40%, and the notice of what connected
                    // gone by)
                    let player = [PLAYER, b"V 40\n"].concat();
                    answer_as(s, &player, 35_000);
                    answer_as(s, &player, 50_000);
                    NO_GAMES.store(false, std::sync::atomic::Ordering::Relaxed);
                }),
            });
        }
    }
    picker_mocks(&mut all);
    music_app_mocks(&mut all);
    all
}

/// R682: "Add a game" as the user picked it (B, tiles), the page with a
/// game added by hand among the others, and its menu, with the old
/// games.
fn picker_mocks(all: &mut Vec<Mock>) {
    for (key, picker, menu, what) in [
        (
            "games-alike",
            false,
            false,
            "R1236, D: the page once a game was played: it is the large one, the rest all alike under it",
        ),
        (
            "games-all",
            false,
            false,
            "R1236, D: every game found on both cards, each with its own icon, none marked",
        ),
        (
            "games-scenes",
            false,
            false,
            "R682, D: the games played have their last scene, in the large place and at the foot",
        ),
        (
            "games-scenes-all",
            false,
            false,
            "R682, D: every game, its last scene where it was played, its icon where not",
        ),
        (
            "games-scenes-find",
            false,
            false,
            "R682, D: a letter leaves the matches, glided to their places",
        ),
        (
            "games-scenes-picked",
            false,
            false,
            "R682, D: one tapped among all is the large one, with Play",
        ),
        (
            "games-message",
            false,
            false,
            "R1236, D: one that can't start yet says so when it is tapped, and only then",
        ),
        (
            "picker",
            true,
            false,
            "R682, Add a game B as picked: every game not on the page yet as tiles, a card at a time",
        ),
        (
            "games-added",
            false,
            false,
            "R682, the Games card with two games added by hand beside Half-Life, all the same",
        ),
        (
            "games-menu",
            false,
            true,
            "R682, a game's menu (held, or by the menu key): it comes off the page, its files stay",
        ),
    ] {
        for (look, suffix) in [
            (rp_weather::settings::Appearance::Light, ""),
            (rp_weather::settings::Appearance::Dark, "-dark"),
        ] {
            all.push(Mock {
                name: Box::leak(format!("r682-{key}{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    rp_app::kit::set_plain(true);
                    s.set_appearance(look);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    let page = rp_app::INTENT_PAGE + rp_app_home::GAMES;
                    let mut p = Pages::opened(System::DEFAULT, page);
                    // (Quake 3 and Pocket Doom; pick D: every one of them)
                    let d = matches!(key, "games-alike" | "games-all" | "games-message")
                        || key.starts_with("games-scenes");
                    let some: &[usize] = if d { &[0, 1, 2, 3, 4, 5, 6] } else { &[3, 0] };
                    for &n in some {
                        p.with_added(n as u32 + 16, HIS[n].2, HIS[n].0.as_bytes());
                    }
                    if d || menu {
                        p.with_played(0, 1);
                    }
                    if key.starts_with("games-scenes") {
                        let first = rp_app::system::GAMES.len() as u8;
                        let now = TODAY as u32 * 1440;
                        for (k, at) in [
                            (0, now + 60),
                            (1, now - 1440),
                            (2, now - 4 * 1440),
                            (3, now - 9 * 1440),
                        ] {
                            p.with_played(first + k, at);
                        }
                    }
                    if d && !matches!(key, "games-alike" | "games-scenes") {
                        p.with_all();
                    }
                    if menu {
                        p.with_menu();
                    }
                    if picker {
                        p.with_picker();
                    }
                    s.open_program(Box::leak(Box::new(p)));
                    answer_card(s);
                    live_radios(s);
                    s.set_battery(rp_shell::Battery {
                        mv: 3950,
                        docked: false,
                        level: 82,
                    });
                    let player = [PLAYER, b"V 40\n"].concat();
                    answer_as(s, &player, 35_000);
                    answer_as(s, &player, 50_000);
                    NO_GAMES.store(false, std::sync::atomic::Ordering::Relaxed);
                    let tap = |s: &mut rp_shell::Shell, (x, y): (u16, u16), ms: u32| {
                        s.frame(&mut rp_draw::Frame::new());
                        s.input(rp_shell::Input::PenDown { x, y });
                        s.input(rp_shell::Input::PenUp { x, y });
                        for k in 0..60 {
                            s.tick(ms + k * 20);
                            s.frame(&mut rp_draw::Frame::new());
                        }
                    };
                    if key == "games-scenes-picked" {
                        tap(s, (240, 160), 52_000);
                        answer_as(s, &player, 60_000);
                    }
                    if key == "games-scenes-find" {
                        tap(s, (400, 620), 52_000);
                        // (the D of its keyboard)
                        tap(s, (133, 509), 54_000);
                        answer_as(s, &player, 60_000);
                    }
                    if key == "games-message" {
                        // Quake 3 tapped, second row, in the middle
                        let (x, y) = (240, 276);
                        s.frame(&mut rp_draw::Frame::new());
                        s.input(rp_shell::Input::PenDown { x, y });
                        s.input(rp_shell::Input::PenUp { x, y });
                        for k in 0..20 {
                            s.tick(52_000 + k * 20);
                            s.frame(&mut rp_draw::Frame::new());
                        }
                    }
                }),
            });
        }
    }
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
        // R1139: Spotify's own page (the pick B)
        for (key, names) in [
            ("home", &b""[..]),
            ("home-card", b"0|Road trip.m3u8\n1|Mix.m3u\n"),
        ] {
            all.push(Mock {
                name: Box::leak(format!("music-spotify-{key}{suffix}").into_boxed_str()),
                what: "R1139, Music app: Spotify, what played last large, its lists under it",
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    crate::emu::empty_organiser(s);
                    s.give_pics(crate::emu::preview_pics());
                    let p = Box::leak(Box::new(rp_app_music::MusicApp::new(System::DEFAULT)));
                    p.show_music_playlists(LIBRARY, PLAYER, names);
                    p.show_spotify_home(SPOTIFY_LATELY);
                    s.open_program(p);
                    for k in 0..12 {
                        answer_as(s, PLAYER, 20_000 + k * 1100);
                    }
                }),
            });
        }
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
                        Some(Tab::Genres) => p.show_music_app(Tab::Genres, &genred(), PLAYER),
                        Some(Tab::Artists) => p.show_music_app(Tab::Artists, &peopled(), PLAYER),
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

/// System's card on the ring has its three gauges as its page has: the page
/// is drawn behind Today, where nothing gave it the ticks they are painted
/// in, so its card had the numbers alone (kit 22).
#[test]
fn system_s_card_on_the_ring_has_its_gauges() {
    let icons = crate::emu::today_icons();
    let mut s = Box::new(rp_shell::Shell::new(rp_today::shell_fonts(), icons, true));
    rp_today::keep_graph(&mut s, crate::emu::preview_pics(), &mut None);
    s.use_programs(true);
    crate::emu::empty_organiser(&mut s);
    s.give_pics(crate::emu::preview_pics());
    let mut f = Box::new(rp_draw::Frame::new());
    s.frame(&mut f);
    let page = rp_app::INTENT_PAGE + rp_app::system::PAGE_SYSTEM;
    assert!(s.hold_behind(Box::leak(Box::new(Pages::opened(System::DEFAULT, page)))));
    assert!(s.behind_frame(&mut f));
    let faces = f
        .cmds()
        .filter(|c| matches!(c, rp_draw::Cmd::Pic { pic, .. } if (pic.w, pic.h) == (66, 132)))
        .count();
    let arcs = f
        .cmds()
        .filter(|c| matches!(c, rp_draw::Cmd::Cover { pic, .. } if pic.h == 132))
        .count();
    assert_eq!((faces, arcs), (6, 6));
}
