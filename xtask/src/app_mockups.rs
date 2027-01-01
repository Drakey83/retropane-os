//! The organiser apps' version 2 screens for `cargo xtask ui-preview`
//! (design-language.md version 2; each app's sheet): the app programs
//! themselves (rp-app), hosted by the shell and drawn by the image's own 2D
//! renderer code, with sample records. So a "mock-up" here is the real
//! program's screen, and only what the X51v draws can appear in it.

use rp_app::DayWeather;
use rp_app::kit::IDENTITY;
use rp_app_calculator::{Calculator, Mode};
use rp_app_calendar::{Cal, Calendar, View};
use rp_app_contacts::{Contacts, EditField};
use rp_app_notes::{Block, Note, Notes};
use rp_app_tasks::{List, Tasks};

/// A dial's answer from the PC: the stations round the needle.
pub(crate) const DIAL: &[u8] = b"T\t1760\t1700\t1750\t\n\
            Z\thttp://a.example/1\tLow Tide Lo-fi\tLo-fi, United Kingdom\t96K AAC\t40\tradio:a\n\
            Z\thttp://a.example/2\tStudy Beats\tLo-fi, Finland\t192K MP3\t30\tradio:b\n\
            Z\thttp://a.example/3\tRainy Room\tLo-fi, United States\t128K AAC\t20\tradio:c\n\
            Z\thttps://radio.plaza.one/ogg\tNightwave Plaza\tVaporwave, Russia\t96K OGG\t2\tradio:n\n\
            Z\thttps://yumicoradio.net/stream\tYumi Co. Radio\tVaporwave, France\t256K MP3\t1\tradio:y\n\
            Z\thttp://b.example/6\tChillwave Caprice\tVaporwave, Russia\t320K AAC+\t0\tradio:z\n\
            Z\thttp://b.example/7\tXRaydio\tVaporwave, Bulgaria\t160K AAC\t0\tradio:x\n\
            G\t1662\tLatin\nG\t1684\tLo-fi\nG\t1703\tVaporwave\nG\t1727\tJazz\n";

/// One mock-up: a file name, what it shows, and how the shell is set up.
pub struct Mock {
    /// The PNG's name.
    pub name: &'static str,
    /// What it shows.
    pub what: &'static str,
    /// The shell made ready to show it.
    pub prepare: Box<dyn Fn(&mut rp_shell::Shell)>,
}

/// The previews' today: Monday 1 January 2024 (their clock reads noon).
const TODAY: i32 = 19_723;

pub(crate) static CALS: [Cal; 4] = [
    Cal {
        name: b"Personal",
        colour: IDENTITY[0],
    },
    Cal {
        name: b"Work",
        colour: IDENTITY[4],
    },
    Cal {
        name: b"Family",
        colour: IDENTITY[2],
    },
    Cal {
        name: b"Birthdays",
        colour: IDENTITY[7],
    },
];

/// The sample week's appointments: (day from today, start minute,
/// length (0: all day), title, place, calendar), as records of the store.
/// One sample appointment.
type Sample = (i32, u32, u32, &'static [u8], &'static [u8], usize);

const WEEK: [Sample; 12] = [
    (0, 9 * 60 + 30, 30, b"Stand-up", b"Zoom", 1),
    (0, 12 * 60 + 30, 60, b"Lunch with Sam", b"Cafe Vita", 0),
    (0, 15 * 60, 60, b"Dentist", b"Dr. Lee, 410 Pine St", 0),
    (0, 15 * 60 + 30, 45, b"Review with Jo", b"Room 4B", 1),
    (0, 18 * 60 + 30, 90, b"Book club", b"Library", 2),
    (1, 8 * 60, 120, b"Car service", b"Main St garage", 0),
    (1, 18 * 60, 60, b"Gym", b"City gym", 0),
    (2, 0, 0, b"Mum's birthday", b"", 3),
    (2, 10 * 60, 60, b"Design review", b"Room 2", 1),
    (
        3,
        7 * 60 + 15,
        135,
        b"Flight to Portland",
        b"SEA gate C9",
        0,
    ),
    (4, 19 * 60, 120, b"Dinner with the Parks", b"Their place", 2),
    (6, 11 * 60, 60, b"Brunch", b"The Diner", 2),
];

/// The shell's store given and loaded (empty), then the four calendars
/// and the sample week put in it, as the app keeps them.
pub fn sample_week(s: &mut rp_shell::Shell) {
    crate::emu::empty_organiser(s);
    put_week(s);
}

/// The sample calendars and week put in the shell's store as it is.
fn put_week(s: &mut rp_shell::Shell) {
    use rp_pim::store::{Kind, tag};
    let Some(store) = s.pim() else { return };
    let n = |v: u32| v.to_le_bytes();
    let mut ids = Vec::new();
    for (k, c) in CALS.iter().enumerate() {
        let colour = IDENTITY.iter().position(|&x| x == c.colour).unwrap_or(k) as u32;
        let col = n(colour);
        ids.push(
            store
                .put(
                    Kind::Calendar,
                    None,
                    &[(tag::NAME, c.name), (tag::COLOUR, &col)],
                )
                .expect("the sample calendars fit"),
        );
    }
    for (day, start, len, title, place, cal) in WEEK {
        let at = n(rp_pim::date::start_of(TODAY + day) + start);
        let minutes = n(len.max(1));
        let all = n(1);
        let calid = n(ids[cal]);
        let remind = n(15);
        let mut fields: Vec<(u8, &[u8])> = vec![
            (tag::TITLE, title),
            (tag::PLACE, place),
            (tag::START, &at),
            (tag::MINUTES, &minutes),
            (tag::CAL, &calid),
            (tag::REMIND, &remind),
        ];
        if len == 0 {
            fields.push((tag::ALL_DAY, &all));
        }
        store
            .put(Kind::Appointment, None, &fields)
            .expect("the sample week fits");
    }
    s.pim_loaded();
}

/// US customary on the 24-hour clock (R383's mock-ups: the clock is a
/// setting of its own).
fn clock24() -> rp_weather::Region {
    rp_weather::Region {
        clock12: false,
        ..rp_weather::Region::US
    }
}

/// The agenda's first row, where a tap opens it in the editor.
const EDIT_TAP_Y: u16 = 278;

pub(crate) fn calendar(view: View, line: &[u8]) -> Calendar {
    let mut c = Calendar::new(&CALS, TODAY);
    c.show(view);
    c.set_line(line);
    c
}

/// The forecast the shell lends: five days of the previews' weather with
/// the Weather app's own row icons.
pub(crate) fn forecast(shell: &mut rp_shell::Shell) {
    let icons = [3u8, 1, 9, 4, 2];
    let hi_lo = [(54, 41), (58, 43), (49, 40), (51, 38), (56, 42)];
    let days: Vec<DayWeather> = (0..5)
        .map(|i| DayWeather {
            day: TODAY + i,
            high: hi_lo[i as usize].0,
            low: hi_lo[i as usize].1,
            icon: shell.row_icon(icons[i as usize]),
        })
        .collect();
    shell.set_app_forecast(&days);
}

/// The look is the mock's ([`mocks`] sets it, both looks drawn).
/// The kit's three-dot key tapped through the shell (R412).
pub(crate) fn tap_more(s: &mut rp_shell::Shell) {
    tap_at(s, rp_app::menu::MORE);
}

/// A tap at a rectangle's middle, through the shell.
fn tap_at(s: &mut rp_shell::Shell, r: rp_app::Rect) {
    // Drawn first: a screen's targets are where it last drew them.
    let mut f = rp_draw::Frame::new();
    s.frame(&mut f);
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.input(rp_shell::Input::PenDown { x, y });
    s.input(rp_shell::Input::PenUp { x, y });
}

/// Settings on its App background page, every style tile made (the X51v
/// makes one a frame: ten frames drawn here before the one shown).
struct AppBackgroundPage(rp_app_settings::Settings);

impl rp_app::Program for AppBackgroundPage {
    fn title(&self) -> &'static str {
        self.0.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.0.softkeys()
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        self.0.accent()
    }
    fn draw(&mut self, f: &mut rp_app::Frame, cx: &rp_app::Ctx) {
        for _ in 0..10 {
            let mut scratch = Box::new(rp_app::Frame::new());
            self.0.draw(&mut scratch, cx);
        }
        self.0.draw(f, cx);
    }
    fn event(&mut self, e: rp_app::Event, cx: &rp_app::Ctx) -> rp_app::Reply {
        self.0.event(e, cx)
    }
    fn system(&mut self, s: &rp_app::system::System) -> rp_app::Reply {
        self.0.system(s)
    }
}

/// Settings > App background as built, `changes` made first (each through
/// the shell, as a tap's is).
fn app_background(s: &mut rp_shell::Shell, changes: &[rp_app::system::Change]) {
    let page = rp_app_settings::Settings::at(TODAY, s.system(), rp_app_settings::Page::Background);
    open(s, AppBackgroundPage(page));
    for c in changes {
        s.change_system(*c);
    }
}

/// The App background styles, each behind Calendar's agenda (the ten,
/// 2026-12-05) and the Settings page that picks them.
fn backdrop_mocks() -> Vec<Mock> {
    use rp_app::aurora::Style;
    use rp_app::system::{Change, Color};
    let mut all: Vec<Mock> = Style::ALL
        .into_iter()
        .enumerate()
        .map(|(n, style)| Mock {
            name: Box::leak(format!("backdrop-style-{:02}", n + 1).into_boxed_str()),
            what: Box::leak(
                format!(
                    "App background style {}, {}: Calendar's agenda over it",
                    n + 1,
                    Style::NAMES[n]
                )
                .into_boxed_str(),
            ),
            prepare: Box::new(move |s| {
                sample_week(s);
                open(s, calendar(View::Agenda, b""));
                s.change_system(Change::BackdropStyle(style));
            }),
        })
        .collect();
    // Settings' home, One Settings as built (the pick A, 2026-12-07;
    // Themes & desktop merged into it): at the top, then Calm picked and
    // the page dragged up 230 pixels (the os-0011 photo's section heads
    // and captions when scrolled). (Each in both looks: [`mocks`] makes
    // the `-dark` one.)
    all.push(Mock {
        name: "settings-home",
        what: "Settings' home (One Settings, built) at its top",
        prepare: Box::new(|s| {
            let page =
                rp_app_settings::Settings::at(TODAY, s.system(), rp_app_settings::Page::Home);
            open(s, page);
        }),
    });
    all.push(Mock {
        name: "settings-home-calm-scrolled",
        what: "Settings' home (One Settings, built) with Calm picked, dragged up 230 pixels",
        prepare: Box::new(|s| {
            s.change_system(Change::Motion(rp_app::system::Motion::Calm));
            let page =
                rp_app_settings::Settings::at(TODAY, s.system(), rp_app_settings::Page::Home);
            open(s, page);
            for i in [
                rp_shell::Input::PenDown { x: 240, y: 520 },
                rp_shell::Input::PenMove { x: 240, y: 420 },
                rp_shell::Input::PenMove { x: 240, y: 290 },
                rp_shell::Input::PenUp { x: 240, y: 290 },
            ] {
                s.input(i);
            }
        }),
    });
    // Screen & region with Start's three tools (One Settings, R586).
    all.push(Mock {
        name: "settings-screen",
        what: "Settings > Screen & region: Align screen and the test tools",
        prepare: Box::new(|s| {
            let page =
                rp_app_settings::Settings::at(TODAY, s.system(), rp_app_settings::Page::Screen);
            open(s, page);
        }),
    });
    // Sounds & notifications (R781): the volume and mute, which sounds
    // play, Music's own sound settings.
    all.push(Mock {
        name: "settings-sounds",
        what: "Settings > Sounds & notifications: the volume, which sounds play",
        prepare: Box::new(|s| {
            let page =
                rp_app_settings::Settings::at(TODAY, s.system(), rp_app_settings::Page::Sounds);
            open(s, page);
        }),
    });
    // Headphones (R740, the pick B): off, and one of the own.
    for (name, own) in [("settings-phones", false), ("settings-phones-own", true)] {
        all.push(Mock {
            name,
            what: "Settings > Sounds & notifications > Headphones: the curve, the ready-made sounds, bass, treble, 3D sound",
            prepare: Box::new(move |s| {
                let mut sys = s.system();
                if own {
                    sys.sounds.phones = sys.sounds.phones.set(0, 4).set(1, 2).set(2, 4);
                }
                let page =
                    rp_app_settings::Settings::at(TODAY, sys, rp_app_settings::Page::Headphones);
                open(s, page);
            }),
        });
    }
    // R770 and R772: the Music layouts built under the delegation, for
    // the sheet (keep, or the other ways the rows name).
    {
        const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n3|Evening Train|Juniper Lane|Open Roads|2|201\n4|First Light|Northwind|Harbor Lights|3|176\n5|Golden Fields|The Tidelines|Summer Static|1|233\n6|Highway Song|The Tidelines|Summer Static|2|219\n7|Lanterns|Juniper Lane|Open Roads|3|205\n";
        const PLAYER: &[u8] = b"P 0 61 214 1 1 1 220\nQ 0 0001020304050607\n";
        all.push(Mock {
            name: "music-playlists-group",
            what: "R770: the card's playlists in a PLAYLISTS group at the top of Songs (no sixth tab)",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_playlists(LIB, PLAYER, b"0|Road trip.m3u8\n1|Morning run.m3u\n2|Rainy day.m3u8\n");
                open(s, p);
            }),
        });
        // K12: Spotify from the PC, in the card's own pages
        let albums = b"T\t86\t0\nA\tspotify:album:1\tHarbor Lights\tNorthwind\t\t11\t\nA\tspotify:album:2\tOpen Roads (Deluxe Edition)\tJuniper Lane\t\t18\t\nA\tspotify:album:3\tSummer Static\tThe Tidelines\t\t9\t\nA\tspotify:album:4\tAfter Hours at the Marina\tNorthwind, Juniper Lane\t\t14\t\nA\tspotify:album:5\tCoastline\tNorthwind\t\t10\t\nA\tspotify:album:6\tPaper Planes\tThe Tidelines\t\t12\t\nA\tspotify:album:7\tLanterns\tJuniper Lane\t\t8\t\n";
        let songs = b"T\t5\t0\nS\tspotify:track:1\tBlue Hour\tNorthwind\tHarbor Lights\t214000\t\nS\tspotify:track:2\tCoastline\tNorthwind\tHarbor Lights\t188000\t\nS\tspotify:track:3\tFirst Light\tNorthwind\tHarbor Lights\t176000\t\nS\tspotify:track:4\tHarbor Lights (feat. Juniper Lane)\tNorthwind, Juniper Lane\tHarbor Lights\t243000\t\nS\tspotify:track:5\tStill Water\tNorthwind\tHarbor Lights\t301000\t\n";
        for (name, what, which) in [
            (
                "music-spotify-lists",
                "K12: Spotify's lists over the card's playlists in Lists",
                0,
            ),
            (
                "music-spotify-albums",
                "K12: Spotify's albums, a page of fifty",
                1,
            ),
            ("music-spotify-album", "K12: an album of Spotify's", 2),
            (
                "music-spotify-search",
                "K12: a search of the card, the same words on Spotify",
                3,
            ),
        ] {
            all.push(Mock {
                name,
                what,
                prepare: Box::new(move |s| {
                    use rp_app_music::cloud::List;
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_music_playlists(
                        LIB,
                        PLAYER,
                        b"0|Road trip.m3u8\n1|Morning run.m3u\n2|Rainy day.m3u8\n",
                    );
                    match which {
                        1 => p.show_spotify(List::Albums, b"", albums),
                        2 => p.show_spotify(List::Album, b"Harbor Lights", songs),
                        _ => p.show_spotify(List::Songs, b"", b""),
                    }
                    if which == 3 {
                        p.show_music_app(rp_app_music::Tab::Songs, LIB, PLAYER);
                        p.show_find(b"light");
                    }
                    open(s, p);
                }),
            });
        }
        for (name, what, full, held) in [
            (
                "music-spotify-next",
                "K12: what Spotify plays next, under the record",
                false,
                None,
            ),
            (
                "music-spotify-upnext",
                "K12: all of what Spotify plays next",
                true,
                None,
            ),
            (
                "music-spotify-held",
                "K12: a song of Spotify's held: play, queue, like, a playlist",
                true,
                Some(1),
            ),
        ] {
            all.push(Mock {
                name,
                what,
                prepare: Box::new(move |s| {
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_spotify_next(LIB, PLAYER, songs, full, held);
                    open(s, p);
                }),
            });
        }
        all.push(Mock {
            name: "music-upnext-held",
            what: "R770: an Up Next row held: Move up and Move down in its menu (no drag grips)",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_queue_menu(LIB, PLAYER, 2);
                open(s, p);
            }),
        });
        all.push(Mock {
            name: "music-station-card",
            what: "R772: a station playing: the station card in the deck's place",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_live(
                    b"http://g.example/1\tChristmas Vinyl\tHolidays, United States\t128K MP3\t",
                    b"P 255 9 0\nR p Christmas Vinyl\tNorthwind - Blue Hour\nQ 0 \n",
                    &[],
                );
                open_music(s, p);
            }),
        });
        // R1013, R1014 (the picks H3 + F3): the build, beside the
        // mock-ups' sheets (docs/design/mockups/music/radio-*.jpg)
        const YUMI: &[u8] =
            b"https://yumicoradio.net/stream\tYumi Co. Radio\tVaporwave, France\t256K MP3\tradio:y";
        const NIGHT: &[u8] =
            b"https://radio.plaza.one/ogg\tNightwave Plaza\tVaporwave, Russia\t96K OGG\tradio:n";
        all.push(Mock {
            name: "music-radio-tuner",
            what: "R1014 (F3): the tuner, the needle on a station",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_tuner(DIAL, 1704, &[NIGHT]);
                open(s, p);
            }),
        });
        all.push(Mock {
            name: "music-radio-live",
            what: "R1013 (H3): a station on the deck, LIVE, the song it names",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_live(
                    YUMI,
                    b"P 255 9 0\nR p Yumi\tLucid Dreams - Neon Arcade\nQ 0 \n",
                    &[NIGHT, YUMI],
                );
                open(s, p);
            }),
        });
        // R1060: the sequence (a card song played, then a station): the
        // station on the bar, never the card song kept to play again
        all.push(Mock {
            name: "music-radio-over-card-song",
            what: "R1060: a station playing after a card song, the bar the station's",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_tuner(DIAL, 1704, &[NIGHT]);
                p.show_music_cued(LIB, 6);
                p.show_music_tuned_playing(
                    YUMI,
                    b"P 255 9 0\nR p Yumi Co. Radio\tLucid Dreams - Neon Arcade\nQ 0 \n",
                );
                open(s, p);
            }),
        });
        // R1090 (pick B): a silent station passed, and three in a row
        for (name, missed, needle, says) in [
            (
                "music-radio-skipped",
                &b"Yumi Co. Radio"[..],
                1705,
                &b"P 255 9 0\nR p Chillwave Caprice\tNight Drive - Neon Arcade\nQ 0 \n"[..],
            ),
            ("music-radio-gave-up", b"", 1704, b"S 0 0\nR f 4 0\nQ 0 \n"),
        ] {
            all.push(Mock {
                name,
                what: "R1090 (B): the dial after a station with no answer",
                prepare: Box::new(move |s| {
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_music_tuner(DIAL, needle, &[NIGHT]);
                    let on = if missed.is_empty() {
                        YUMI
                    } else {
                        b"http://b.example/6\tChillwave Caprice\tVaporwave, Russia\t320K AAC+\tradio:z"
                    };
                    p.show_music_tuned_playing(on, says);
                    p.show_music_missed(missed);
                    open(s, p);
                }),
            });
        }
        // R1024 (the pick 1, 2026-12-23): Radio the last foot tab, on Now
        // Playing and on the library's bar, the deck drawn whole
        for (name, what, tab) in [
            (
                "music-radio-tab-now",
                "R1024: Radio the seventh tab of Now Playing's foot",
                rp_app_music::Tab::Now,
            ),
            (
                "music-radio-tab-songs",
                "R1024: Radio the last tab of the library's bar",
                rp_app_music::Tab::Songs,
            ),
        ] {
            all.push(Mock {
                name,
                what,
                prepare: Box::new(move |s| {
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_music_app(tab, LIB, PLAYER);
                    open_music(s, p);
                }),
            });
        }
        // R1062: synced lyrics from the song's `.lrc` (a community ask the
        // user brought): the LYRICS key on the deck, and their page
        const LRC: &[u8] = b"[00:48.00]Morning on the water\n[00:53.50]the harbor's half asleep\n\
            [00:58.00]Blue hour, hold the light a while\n[01:03.00]before the day begins\n\
            [01:08.00]\n[01:12.00]Gulls above the ferry lane\n[01:17.00]a bell across the bay\n\
            [01:22.00]Blue hour, hold the light a while\n[01:27.00]and I will find my way\n";
        for (name, what, page) in [
            (
                "music-lyrics-now",
                "R1062: Now Playing, the deck's LYRICS key for a song with an .lrc",
                false,
            ),
            (
                "music-lyrics-page",
                "R1062: the Lyrics page, the line sung bright near the middle",
                true,
            ),
        ] {
            all.push(Mock {
                name,
                what,
                prepare: Box::new(move |s| {
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
                    p.show_music_lyrics(b"Blue Hour\nNorthwind\nHarbor Lights\n0 - -\n", LRC, page);
                    open_music(s, p);
                }),
            });
        }
        // its hard cases: lines close together, a long wait, long lines
        const HARD: &[u8] = b"[00:20]one\n[00:59.8]quick\n[01:00.3]and quick again\n\
            [01:00.8]a line so long that the large letters could never hold it\n\
            [01:03]two\n[01:20]after a long wait\n[01:24]three\n";
        all.push(Mock {
            name: "music-lyrics-time",
            what: "R1078: the Lyrics page's corner open, the words half a second later",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
                p.show_music_lyrics(b"Blue Hour\nNorthwind\nHarbor Lights\n0 - -\n", LRC, true);
                p.show_music_words(1);
                open_music(s, p);
            }),
        });
        all.push(Mock {
            name: "music-lyrics-hard",
            what: "R1062: the Lyrics page, close and long lines, a wait",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
                p.show_music_lyrics(b"Blue Hour\nNorthwind\nHarbor Lights\n0 - -\n", HARD, true);
                open_music(s, p);
            }),
        });
        all.push(Mock {
            name: "music-open-url",
            what: "R772: Open URL: the typed address over the STATIONS kept",
            prepare: Box::new(|s| {
                let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                p.show_music_open_url(&[
                    b"http://ice.example.org:8000/groove",
                    b"http://radio.example.net/jazz.mp3",
                    b"http://stream.example.com:8080/news",
                ]);
                open(s, p);
            }),
        });
    }
    // R1182: the real lock, an alarm ringing over it (the pick A).
    all.push(Mock {
        name: "lock-alarm",
        what: "Locked with a PIN, an alarm ringing: its card over the lock",
        prepare: Box::new(|s| {
            use rp_pim::store::{Kind, tag};
            sample_tasks(s);
            let clock = |hour, minute| rp_shell::Time {
                hour,
                minute,
                weekday: 0,
                day: 1,
                month: 1,
            };
            s.set_year(2024);
            s.set_time(clock(6, 59));
            let at = (rp_pim::date::start_of(TODAY) + 7 * 60) as u32;
            let p = s.pim().unwrap();
            let fields: [(u8, &[u8]); 4] = [
                (tag::TITLE, b"Wake up"),
                (tag::START, &at.to_le_bytes()),
                (tag::REMIND, &0u32.to_le_bytes()),
                (tag::RING, &[1]),
            ];
            p.put(Kind::Appointment, None, &fields).unwrap();
            s.pim_loaded();
            s.tick(1_000);
            s.preview_lock();
            s.set_time(clock(7, 0));
            s.tick(1_100);
        }),
    });
    // R784: the lock, three ways for the sheet.
    for (name, what, which) in [
        (
            "lock-a-clock",
            "R784 lock A: the clock face's time over the PIN pad, the owner's line at its foot",
            b'A',
        ),
        (
            "lock-b-sheet",
            "R784 lock B: a glass sheet over the wallpaper, the owner's initials over the pad",
            b'B',
        ),
        (
            "lock-c-owner",
            "R784 lock C: Windows Mobile's owner card on top, the pad under it",
            b'C',
        ),
    ] {
        all.push(Mock {
            name,
            what,
            prepare: Box::new(move |s| open(s, LockMock(which))),
        });
    }
    // R783: Settings' four pages that were "Not yet".
    for (name, what, page) in [
        (
            "settings-power",
            "Settings > Brightness & power: the light, the clock face's times, the battery",
            rp_app_settings::Page::Power,
        ),
        (
            "settings-buttons",
            "Settings > Buttons & input: the program each button opens",
            rp_app_settings::Page::Buttons,
        ),
        (
            "settings-owner",
            "Settings > Owner: who it belongs to",
            rp_app_settings::Page::Owner,
        ),
        (
            "settings-memory",
            "Settings > Memory & programs: the RAM and the card's space",
            rp_app_settings::Page::Memory,
        ),
    ] {
        all.push(Mock {
            name,
            what,
            prepare: Box::new(move |s| {
                let mut sys = s.system();
                sys.charge = Some((73, false));
                let p = rp_app_settings::Settings::at(TODAY, sys, page);
                open(s, p);
            }),
        });
    }
    // R136: the standby screen's clock face, a minute idle on battery: its
    // sky's outline glyph and the temperature over the time (2026-12-11),
    // in four skies.
    for (name, what, wmo, night, temp) in [
        ("standby-face", "partly cloudy", 2u8, false, 72i32),
        ("standby-face-night", "a clear night", 0, true, 48),
        ("standby-face-rain", "rain", 63, false, 55),
        ("standby-face-snow", "snow", 73, false, 28),
        ("standby-face-empty", "empty", 2, false, 72),
    ] {
        all.push(Mock {
            name,
            what: match what {
                "partly cloudy" => "The standby screen, a minute idle on battery: the light at 5%, the sky's outline glyph (partly cloudy) and the temperature over the clock",
                "a clear night" => "The standby screen's glyph for a clear night",
                "rain" => "The standby screen's glyph for rain",
                "empty" => "The battery empty off the dock: the face at once, as built",
                _ => "The standby screen's glyph for snow",
            },
            prepare: Box::new(move |s| {
                s.set_battery(rp_shell::Battery {
                    mv: 3_850,
                    docked: false,
                    level: if what == "empty" { 0 } else { 64 },
                });
                // a forecast come for the place (not the built-in sample)
                let mut wx = rp_weather::sample();
                wx.place = rp_weather::Name::new("Portland");
                wx.now.sky.wmo = wmo;
                wx.now.sky.night = night;
                wx.now.temp = (((temp - 32) * 50 + 4) / 9) as i16;
                s.set_forecast(wx);
                // the picture store the X51v gives the shell at start
                s.give_pics(crate::emu::preview_pics());
                // drawn for the panel's 8 colors, as on the X51v
                s.set_eight(true);
                s.input(rp_shell::Input::Key(rp_shell::Key::Down));
                let now = s.now();
                s.tick(now + rp_shell::IDLE_BATTERY_MS + 10);
            }),
        });
    }
    // The shade's All settings key (One Settings' shortcut), both looks.
    all.push(Mock {
        name: "shade-all-settings",
        what: "The shade with its All settings key focused (Up from the switch)",
        prepare: Box::new(|s| {
            s.use_programs(true);
            s.input(rp_shell::Input::PenDown { x: 300, y: 18 });
            s.input(rp_shell::Input::PenUp { x: 300, y: 18 });
            s.input(rp_shell::Input::Key(rp_shell::Key::Up));
        }),
    });
    // R586: every setting in one place, three choices, each two screens.
    for (choice, key, what) in [
        (
            crate::settings_place_mockups::Choice::One,
            "a-one-settings",
            "A, One Settings: the heroes, the look and glass live at the top, every applet and app below",
        ),
        (
            crate::settings_place_mockups::Choice::System,
            "b-system-is-settings",
            "B, System is Settings: the ring's System page holds it all, Start > Settings turns there",
        ),
        (
            crate::settings_place_mockups::Choice::Tiles,
            "c-tiles",
            "C, Tiles and a quick shade: the heroes over eight category tiles",
        ),
    ] {
        for second in [false, true] {
            all.push(Mock {
                name: Box::leak(
                    format!("r586-{key}-{}", if second { 2 } else { 1 }).into_boxed_str(),
                ),
                what: Box::leak(
                    format!(
                        "{what} ({})",
                        if second {
                            "its second screen"
                        } else {
                            "its first screen"
                        }
                    )
                    .into_boxed_str(),
                ),
                prepare: Box::new(move |s| {
                    open(s, crate::settings_place_mockups::Concept { choice, second });
                }),
            });
        }
    }
    all.push(Mock {
        name: "settings-app-background",
        what: "Settings > App background as built: the ten styles as tiles (Soft ribbons the default), each app in its own color",
        prepare: Box::new(|s| app_background(s, &[])),
    });
    all.push(Mock {
        name: "settings-app-background-one-color",
        what: "Settings > App background with one color for every app: the wallpaper's, a swatch (Clay here), or any hue on the strip",
        prepare: Box::new(|s| {
            app_background(
                s,
                &[
                    Change::BackdropPerApp(false),
                    Change::BackdropColor(Color::Hue(6)),
                ],
            );
        }),
    });
    // R567: the Lightness slider (the Contrast slider it replaced): the
    // whole picture darker or lighter, its own light and shade kept.
    for (name, what, v) in [
        (
            "backdrop-lightness-0",
            "App background, Soft ribbons with Lightness at its lowest: the whole picture darker, its light and shade kept",
            0,
        ),
        (
            "backdrop-lightness-25",
            "App background, Soft ribbons with Lightness at 25: a little darker",
            25,
        ),
        (
            "backdrop-lightness-50",
            "App background, Soft ribbons with Lightness at 50: the style as drawn",
            50,
        ),
        (
            "backdrop-lightness-75",
            "App background, Soft ribbons with Lightness at 75: a little lighter",
            75,
        ),
        (
            "backdrop-lightness-100",
            "App background, Soft ribbons with Lightness at its highest: the whole picture lighter, never washed out",
            100,
        ),
    ] {
        all.push(Mock {
            name,
            what,
            prepare: Box::new(move |s| {
                app_background(s, &[Change::BackdropLightness(v)]);
            }),
        });
    }
    all.push(Mock {
        name: "settings-app-background-linen",
        what: "Settings > App background with Linen picked: the page's own backdrop changes at once",
        prepare: Box::new(|s| app_background(s, &[Change::BackdropStyle(Style::Linen)])),
    });
    all
}

/// A step of a pairing mock-up.
enum Step {
    Continue,
    Wrong,
    Paired,
    Digit(u8),
}

/// Wireless's Bluetooth page (layout B, the pick) pairing device `dev`
/// (the sample's travel mouse is 2; 4 an unpaired keyboard added here),
/// after `steps`. Wireless's sample with hero `h` (R681), its headset
/// connected at 60%, on the Bluetooth page if `bt`, in the look as it
/// ships (R663's plain).
fn hero_sample(h: rp_app_wireless::Hero, bt: bool) -> rp_app_wireless::Wireless {
    use rp_app_wireless::{Dev, Kind, Layout, Radio, Wireless};
    rp_app::kit::set_plain(true);
    let mut w = Wireless::sample(Layout::Tabs);
    w.set_hero(h);
    w.found(Dev::new(b"Headphones", Kind::Headset, true, true, None));
    w.radio_note(rp_app::radio::Note::WifiJoined {
        name: *b"Home\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
        len: 4,
        addr: [192, 168, 1, 114],
    });
    if bt {
        w.show_tab(Radio::Bluetooth);
    }
    w
}

/// A page of the Wireless app (Bluetooth's or Wi-Fi's) at 72% signal: the headphones the one Bluetooth link (the
/// X51v's radio holds one), Wi-Fi joined at -61 dBm.
/// The bonded headset as the OS tells it (R724's mock-ups).
fn headset_note(connected: bool) -> rp_app::radio::Note {
    let mut name = [0u8; 32];
    name[..9].copy_from_slice(b"Jabra 45h");
    rp_app::radio::Note::Found {
        id: 0x80,
        name,
        len: 9,
        kind: rp_app::radio::Kind::Headset,
        paired: true,
        connected,
    }
}

/// The radios on and the headset known, not connected (R724).
fn radio_steps(s: &mut rp_shell::Shell) {
    s.radio_note(rp_app::radio::Note::Radios {
        wifi: true,
        bt: true,
    });
    s.radio_note(headset_note(false));
}

fn signal_sample(bt: bool) -> rp_app_wireless::Wireless {
    use rp_app_wireless::{Dev, Kind};
    let mut w = hero_sample(rp_app_wireless::Hero::Gauge, bt);
    w.found(Dev::new(
        b"Folding keyboard",
        Kind::Keyboard,
        true,
        false,
        None,
    ));
    w.radio_note(rp_app::radio::Note::BtSignal { percent: 72 });
    w.radio_note(rp_app::radio::Note::WifiInfo(rp_app::radio::WifiInfo {
        dbm: -61,
        channel: 6,
        rate: 11,
        ..Default::default()
    }));
    w
}

fn pairing(dev: u8, steps: &[Step]) -> rp_app_wireless::Wireless {
    use rp_app_wireless::{Dev, Kind, Layout, PairKey, PairResult, Radio, Wireless};
    let mut w = Wireless::sample(Layout::Tabs);
    w.show_tab(Radio::Bluetooth);
    w.found(Dev::new(b"Pocket keys", Kind::Keyboard, false, false, None));
    w.start_pairing(dev);
    // the mock-up's PIN bytes (the device draws them from its generator)
    w.random([
        0x5A, 0x13, 0xC7, 0x2E, 0x91, 0x48, 0x06, 0xBD, 0x74, 0xE2, 0x39, 0x8F, 0x20, 0x65, 0xDA,
        0x1C, 0xA3, 0x57, 0x0B, 0xF4, 0x86, 0x2D, 0x69, 0xC0, 0x3E, 0x92, 0x47, 0xEB, 0x15, 0x78,
        0xBF, 0x04,
    ]);
    for st in steps {
        match st {
            Step::Continue => w.pair_key(PairKey::Continue),
            Step::Wrong => w.pair_result(PairResult::WrongPin),
            Step::Paired => w.pair_result(PairResult::Paired),
            Step::Digit(d) => w.pair_key(PairKey::Digit(*d)),
        }
    }
    w
}

/// R677's incoming file: a phone offers a photo; kept (or not) after.
fn offer(look: rp_app_wireless::OfferLook, done: Option<bool>) -> rp_app_wireless::Wireless {
    use rp_app_wireless::{Dev, FileKey, Kind, Layout, Wireless};
    let mut w = Wireless::sample(Layout::Tabs);
    w.found(Dev::new(b"Pixel 8", Kind::Other, true, true, None));
    w.offer_look(look);
    w.file_offered(b"Pixel 8", b"PXL_20261211_081502.jpg", 3_250_585);
    if let Some(kept) = done {
        w.file_key(FileKey::Keep);
        w.file_done(kept);
    }
    w
}

/// The on-screen keyboard as the OS draws it (R1128), in the three sizes:
/// a new person's form over it, each thing it does.
fn keyboard_screens() -> Vec<Mock> {
    use rp_app::system::{Change, KeySize};
    use rp_shell::Input;
    let mut all = Vec::new();
    for size in KeySize::ALL {
        for show in [
            "idle", "held", "words", "signs", "more", "number", "greek", "russian",
        ] {
            if show == "more" && size != KeySize::Large {
                continue;
            }
            let word = String::from_utf8_lossy(size.name()).to_lowercase();
            all.push(Mock {
                name: Box::leak(format!("r1124-keys-{word}-{show}").into_boxed_str()),
                what: Box::leak(format!("The on-screen keyboard, {word}: {show}").into_boxed_str()),
                prepare: Box::new(move |s| {
                    sample_people(s);
                    let sys = s.system().with(Change::Keys(size)).expect("a size");
                    // (R1282: both alphabets on, as the longest keyboard)
                    let on = u8::from(matches!(show, "greek" | "russian")) * 3;
                    s.set_system(sys.with(Change::Alphabets(on)).expect("alphabets"));
                    let at = if show == "number" {
                        EditField::Mobile
                    } else {
                        EditField::First
                    };
                    let mut c = contacts(rp_app_contacts::View::Edit(at));
                    if show != "number" {
                        c.typed_field(EditField::First, b"Zo");
                    }
                    open(s, c);
                    s.settle();
                    let mut tap = |x, y| {
                        s.input(Input::PenDown { x, y });
                        s.input(Input::PenUp { x, y });
                    };
                    // E's row, the first letters' and the last's
                    let (e, second, low, foot) = match size {
                        KeySize::Small => (476, 509, 542, 575),
                        KeySize::Medium => (454, 493, 532, 571),
                        KeySize::Large => (420, 469, 518, 567),
                    };
                    match show {
                        // a letter some name in the store starts with
                        "words" => {
                            tap(440, low);
                            tap(440, low);
                            tap(50, second);
                        }
                        // its key, beside the space bar
                        "greek" => tap(if size == KeySize::Small { 88 } else { 160 }, foot),
                        "russian" => {
                            for _ in 0..2 {
                                tap(if size == KeySize::Small { 88 } else { 160 }, foot);
                            }
                        }
                        "signs" => tap(36, foot),
                        "more" => {
                            tap(36, foot);
                            tap(36, low);
                        }
                        "held" => {
                            s.tick(1_000);
                            s.input(Input::PenDown { x: 124, y: e });
                            s.tick(2_000);
                            s.input(Input::PenMove { x: 252, y: e });
                        }
                        _ => {}
                    }
                }),
            });
        }
    }
    all
}

pub(crate) fn open<P: rp_app::Program + 'static>(shell: &mut rp_shell::Shell, c: P) {
    // A page drawn here for a sheet is no app: no wall before it. Every
    // shipped app's screens go through the wall.
    if core::any::type_name::<P>().starts_with("xtask::") {
        shell.set_guard(rp_app::guard::mocked);
    }
    shell.give_pics(crate::emu::preview_pics());
    forecast(shell);
    // The radios as on the X51v: an app opening hears them from the OS
    // (R700's fix), so the samples' joined network and headset are the OS's
    // too, or every preview showed both radios off.
    shell.set_radios(sample_radios());
    shell.open_program(Box::leak(Box::new(c)));
}

/// The map over the calendar's page, as the picture has it.
fn map_behind(s: &mut rp_shell::Shell) {
    s.set_battery(rp_shell::Battery {
        mv: 4_100,
        docked: true,
        level: 100,
    });
    open(
        s,
        crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Calendar, false),
    );
}

/// The radios and the paired devices of the picture, or (`on` false) with
/// none of them connected.
fn map_radios(s: &mut rp_shell::Shell, on: bool) {
    use rp_app::radio::{BtNow, Kind, Note, Now, WifiInfo, WifiNow};
    let word = |w: &[u8]| {
        let mut n = [0u8; 32];
        n[..w.len()].copy_from_slice(w);
        (n, w.len() as u8)
    };
    let (name, len) = word(b"A50");
    let pc: &[u8] = if on { b"DESKTOP-PC" } else { b"" };
    s.set_radio_pc(rp_app::Text::of(pc));
    s.set_radios(if on {
        Now {
            bt: BtNow::Connected { name, len },
            ..sample_radios()
        }
    } else {
        Now {
            wifi: WifiNow::Off,
            bt: BtNow::On,
        }
    });
    for (id, w, kind, connected) in [
        (0x80, &b"A50"[..], Kind::Headset, on),
        (0x81, b"PS4 pad", Kind::Controller, false),
    ] {
        let (name, len) = word(w);
        s.radio_note(Note::Found {
            id,
            name,
            len,
            kind,
            paired: true,
            connected,
        });
    }
    if on {
        s.radio_note(Note::BtSignal { percent: 70 });
        s.radio_note(Note::WifiInfo(WifiInfo {
            dbm: -57,
            ..WifiInfo::default()
        }));
    }
}

/// The OS's radios in the previews: Wi-Fi joined to the samples' "Home",
/// the samples' headset connected.
fn sample_radios() -> rp_app::radio::Now {
    use rp_app::radio::{BtNow, Now, WifiNow};
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    let mut dev = [0u8; 32];
    dev[..10].copy_from_slice(b"Headphones");
    Now {
        wifi: WifiNow::Joined {
            name,
            len: 4,
            addr: [192, 168, 1, 114],
        },
        bt: BtNow::Connected { name: dev, len: 10 },
    }
}

/// R469's Weather in the shared frame, with the pictures the shell lends
/// the real app (the big one, a row one).
fn weather_frame(s: &mut rp_shell::Shell, menu: bool) {
    s.give_pics(crate::emu::preview_pics());
    forecast(s);
    let mut c = crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Weather, menu);
    c.sky = (s.hero_icon(3), [s.row_icon(3), None]);
    s.open_program(Box::leak(Box::new(c)));
}

/// R476's day page with the pictures the shell lends the real app.
fn day_page(s: &mut rp_shell::Shell, way: crate::day_mockups::Way) {
    s.give_pics(crate::emu::preview_pics());
    forecast(s);
    let mut c = crate::day_mockups::DayPage::new(way);
    c.card = s.card_icon(10);
    for id in crate::day_mockups::ICONS {
        c.rows.insert(id, s.row_icon(id));
    }
    s.open_program(Box::leak(Box::new(c)));
}

/// The sample people: first, last, company, mobile (E.164), favourite,
/// and Grace's e-mail, work number and address.
/// One sample person.
type SamplePerson = (
    &'static [u8],
    &'static [u8],
    &'static [u8],
    &'static [u8],
    bool,
);

const PEOPLE: [SamplePerson; 9] = [
    (b"Grace", b"Hopper", b"US Navy", b"+17035550107", true),
    (
        b"Ada",
        b"Lovelace",
        b"Analytical Engines",
        b"+12065550142",
        true,
    ),
    (b"Alan", b"Turing", b"", b"+442079460958", true),
    (
        b"Katherine",
        b"Johnson",
        b"NASA Langley",
        b"+17575550116",
        true,
    ),
    (b"Edsger", b"Dijkstra", b"", b"+15125550133", false),
    (b"Margaret", b"Hamilton", b"MIT", b"+16175550111", false),
    (b"Donald", b"Knuth", b"Stanford", b"+16505550188", false),
    (b"Barbara", b"Liskov", b"MIT", b"+16175550170", false),
    (b"Hedy", b"Lamarr", b"", b"+13105550105", false),
];

/// The shell's store given and loaded (empty), then the sample people put
/// in it, as Contacts keeps them.
pub fn sample_people(s: &mut rp_shell::Shell) {
    use rp_pim::store::{Kind, tag};
    crate::emu::empty_organiser(s);
    let Some(store) = s.pim() else { return };
    let fav = 1u32.to_le_bytes();
    for (first, last, company, mobile, favourite) in PEOPLE {
        let mut fields: Vec<(u8, &[u8])> = vec![
            (tag::FIRST, first),
            (tag::LAST, last),
            (tag::COMPANY, company),
            (tag::MOBILE, mobile),
        ];
        if favourite {
            fields.push((tag::FAVOURITE, &fav));
        }
        if first == b"Grace" {
            fields.push((tag::EMAIL, b"grace@example.org"));
            fields.push((tag::WORK, b"+17035550155"));
            fields.push((tag::ADDRESS, b"2100 Clarendon Blvd\nArlington, VA 22201"));
        }
        store
            .put(Kind::Contact, None, &fields)
            .expect("the sample people fit");
    }
    s.pim_loaded();
}

/// Grace's map page: the shell asked for her place's map (as the image's
/// loop asks), then given the relay's layers from `RP_PREVIEW_MAP`.
fn map_page(s: &mut rp_shell::Shell) {
    map_page_of(s, "RP_PREVIEW_MAP", None);
}

/// The map page with the layers in the file `var` names, and with street
/// data's credit and "Keep this area" key (R477's proposals).
pub fn map_page_of(
    s: &mut rp_shell::Shell,
    var: &str,
    streets: Option<rp_app_contacts::map::Area>,
) {
    sample_people(s);
    let mut c = contacts(rp_app_contacts::View::List);
    // 2100 Clarendon Blvd, Arlington: where Photon puts it.
    c.mock_map(0, (38_887_100, -77_094_700), None);
    if let Some(area) = streets {
        c.mock_streets(area);
    }
    open(s, c);
    let _ = s.prog_map_wanted();
    let Some(key) = s.prog_map_key() else {
        return;
    };
    let Ok(path) = std::env::var(var) else {
        return;
    };
    let mut layers = vec![0u8; rp_weather::maplayers::BYTES];
    // A folder of street tiles (`z_x_y.pbf`), `RP_PREVIEW_VIEW="zoom left
    // top"`: drawn as the X51v draws them, names and all.
    if std::path::Path::new(&path).is_dir() {
        let v: Vec<i32> = std::env::var("RP_PREVIEW_VIEW")
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let &[zoom, left, top] = &v[..] else { return };
        let zoom = zoom as u8;
        let view = rp_shell::street_view::View { zoom, left, top };
        let z = rp_weather::streetmap::At::tiles_of(zoom);
        let tiles: std::collections::HashMap<_, _> = view
            .tiles()
            .filter_map(|(x, y, _)| {
                let f = std::fs::read(format!("{path}/{z}_{x}_{y}.pbf")).ok()?;
                Some(((x, y), f))
            })
            .collect();
        let t0 = std::time::Instant::now();
        let mut strip = vec![0; rp_shell::street_view::STRIP];
        let names = rp_shell::street_view::draw(
            view,
            |x, y| tiles.get(&(x, y)).map(Vec::as_slice),
            &rp_today::fonts::LABEL,
            &mut layers,
            &mut strip,
        );
        println!("streets: {names} names, drawn in {:?}", t0.elapsed());
        s.prog_map_layers(key, &layers);
        return;
    }
    let Ok(file) = std::fs::read(&path) else {
        return;
    };
    if rp_weather::maplayers::unpack(&file, &mut layers).is_ok() {
        s.prog_map_layers(key, &layers);
    }
}

/// The sample people, Ada with every field of version 3 (a job, a
/// number and an e-mail of their own labels, the address in its parts, her
/// birthday, a website) and Grace twice (the double the merge offers).
pub fn sample_people_v3(s: &mut rp_shell::Shell) {
    use rp_pim::store::{Kind, tag};
    sample_people(s);
    let Some(store) = s.pim() else { return };
    let ada = store
        .all(Kind::Contact)
        .find(|r| r.text(tag::FIRST) == b"Ada")
        .map(|r| r.id);
    let mut more = [0u8; 200];
    let mut n = 0;
    for (kind, label, value) in [
        (
            rp_pim::contact::Kind::Phone,
            &b"Cabin"[..],
            &b"+13605550199"[..],
        ),
        (
            rp_pim::contact::Kind::Email,
            b"School",
            b"ada@school.example",
        ),
    ] {
        n = rp_pim::contact::push_entry(
            &mut more,
            n,
            rp_pim::contact::Entry { kind, label, value },
        )
        .expect("fits");
    }
    let bday = rp_pim::contact::Day {
        year: Some(1815),
        month: 12,
        day: 10,
    }
    .field()
    .expect("a day");
    if let Some(id) = ada {
        let _ = store.change(
            id,
            &[
                (tag::JOB, b"Programmer"),
                (tag::HOME, b"+12065550143"),
                (tag::EMAIL, b"ada@example.com"),
                (tag::MORE, &more[..n]),
                (tag::ADDRESS, b"12 St James Sq\nSeattle\nWA\n98101\n"),
                (tag::BIRTHDAY, &bday),
                (tag::WEBSITE, b"ada.example"),
            ],
        );
    }
    let _ = store.put(
        Kind::Contact,
        None,
        &[
            (tag::FIRST, b"G."),
            (tag::LAST, b"Hopper"),
            (tag::EMAIL, b"Grace@Example.org"),
            (tag::HOME, b"+17035550190"),
        ],
    );
}

/// The Today screen at noon on the previews' Monday with the sample week
/// and tasks in the store, the tasks line on the panel's top line (the
/// pick A, R374).
fn today_panel(s: &mut rp_shell::Shell) {
    sample_tasks(s);
    put_week(s);
    s.set_year(2024);
    s.set_time(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    });
}

pub(crate) fn contacts(view: rp_app_contacts::View) -> Contacts {
    let mut c = Contacts::new();
    c.show(view);
    c
}

pub(crate) static LISTS: [List; 4] = [
    List {
        name: b"Home",
        colour: IDENTITY[2],
    },
    List {
        name: b"Work",
        colour: IDENTITY[4],
    },
    List {
        name: b"Errands",
        colour: IDENTITY[1],
    },
    List {
        name: b"Trip to Portland",
        colour: IDENTITY[6],
    },
];

/// The sample tasks: title, due (days from today), flag (0-3), list,
/// done, repeats, steps (done, of).
/// One sample task.
type SampleTask = (&'static [u8], Option<i32>, u32, usize, bool, bool, (u8, u8));

const TASKS: [SampleTask; 11] = [
    (b"Renew passport", Some(-2), 3, 3, false, false, (0, 0)),
    (b"Pay rent", Some(0), 3, 0, false, true, (0, 0)),
    (b"Call the bank", Some(0), 0, 2, false, false, (0, 0)),
    (b"Pack for Portland", Some(1), 2, 3, false, false, (2, 5)),
    (b"Book flights", Some(1), 2, 3, false, false, (0, 0)),
    (b"Water the plants", Some(4), 0, 0, false, false, (0, 0)),
    (b"Quarterly report", Some(3), 2, 1, false, false, (0, 0)),
    (b"Fix the gate", Some(20), 0, 0, false, false, (0, 0)),
    (b"Return library books", Some(-1), 0, 2, true, false, (0, 0)),
    (b"Buy stamps", Some(0), 0, 2, true, false, (0, 0)),
    (b"Email Jo the slides", Some(0), 0, 1, true, false, (0, 0)),
];

/// The shell's store given and loaded, then the four lists and the sample
/// tasks (with "Pack for Portland"'s five steps) put in it.
pub fn sample_tasks(s: &mut rp_shell::Shell) {
    use rp_pim::store::{Kind, tag};
    crate::emu::empty_organiser(s);
    let Some(store) = s.pim() else { return };
    let n = |v: u32| v.to_le_bytes();
    let mut ids = Vec::new();
    for (k, l) in LISTS.iter().enumerate() {
        let colour = n(IDENTITY.iter().position(|&x| x == l.colour).unwrap_or(k) as u32);
        ids.push(
            store
                .put(
                    Kind::List,
                    None,
                    &[(tag::NAME, l.name), (tag::COLOUR, &colour)],
                )
                .expect("lists fit"),
        );
    }
    let noon = rp_pim::date::start_of(TODAY) + 12 * 60;
    for (title, due, flag, list, done, repeats, steps) in TASKS {
        let d = n(due.map_or(0, |d| (TODAY + d) as u32));
        let (fl, li, dn) = (n(flag), n(ids[list]), n(noon));
        let rule = n(rp_pim::repeat::Rule {
            every: rp_pim::repeat::Every::MonthDate,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(TODAY));
        let mut fields: Vec<(u8, &[u8])> = vec![(tag::TITLE, title), (tag::LIST, &li)];
        if due.is_some() {
            fields.push((tag::DUE, &d));
        }
        if flag > 0 {
            fields.push((tag::PRIORITY, &fl));
        }
        if done {
            fields.push((tag::DONE, &dn));
        }
        if repeats {
            fields.push((tag::REPEAT, &rule));
        }
        let id = store.put(Kind::Task, None, &fields).expect("tasks fit");
        let parent = n(id);
        for k in 0..steps.1 {
            let mut step: Vec<(u8, &[u8])> = vec![(tag::TITLE, b"A step"), (tag::PARENT, &parent)];
            if k < steps.0 {
                step.push((tag::DONE, &dn));
            }
            store.put(Kind::Task, None, &step).expect("steps fit");
        }
    }
    s.pim_loaded();
}

pub(crate) fn tasks(view: rp_app_tasks::View, line: &[u8]) -> Tasks {
    let mut t = Tasks::new(&LISTS);
    t.show(view);
    t.set_line(line);
    t
}

/// A handwriting-like line: a looping trochoid across the box (the shape
/// cursive makes), and a circled sketch.
fn cursive(y: i16, x0: i16, x1: i16) -> Vec<(i16, i16)> {
    (0..=((x1 - x0) / 3))
        .map(|k| {
            let t = f32::from(k) * 0.42;
            let x = f32::from(x0) + f32::from(k) * 3.0 + 7.0 * t.cos();
            let yy = f32::from(y) - 9.0 * t.sin() - 4.0 * (t * 0.31).sin();
            (x as i16, yy as i16)
        })
        .collect()
}

fn ink() -> &'static [&'static [(i16, i16)]] {
    let mut strokes: Vec<&'static [(i16, i16)]> = vec![
        Box::leak(cursive(40, 20, 210).into_boxed_slice()),
        Box::leak(cursive(40, 236, 330).into_boxed_slice()),
        Box::leak(cursive(92, 20, 150).into_boxed_slice()),
        Box::leak(cursive(92, 176, 300).into_boxed_slice()),
    ];
    // A circle around a sketch and an arrow to it.
    let circle: Vec<(i16, i16)> = (0..=40i16)
        .map(|k| {
            let a = f32::from(k) * 0.165;
            (
                (390.0 + 40.0 * a.cos()) as i16,
                (130.0 + 34.0 * a.sin()) as i16,
            )
        })
        .collect();
    strokes.push(Box::leak(circle.into_boxed_slice()));
    strokes.push(Box::leak(
        vec![(250, 160), (300, 150), (346, 136)].into_boxed_slice(),
    ));
    strokes.push(Box::leak(
        vec![(334, 128), (348, 136), (336, 146)].into_boxed_slice(),
    ));
    strokes.push(Box::leak(
        vec![(372, 146), (378, 112), (392, 126), (404, 108), (410, 146)].into_boxed_slice(),
    ));
    Box::leak(strokes.into_boxed_slice())
}

/// The sample notes put in the shell's store as Notes keeps them: the
/// title, colour, pin, the text's lines and the packed ink.
pub(crate) fn notes(s: &mut rp_shell::Shell, view: rp_app_notes::View) -> Notes {
    notes_times(s, view, 1)
}

/// [`notes`], the samples put `times` over (a list long enough to scroll).
fn notes_times(s: &mut rp_shell::Shell, view: rp_app_notes::View, times: usize) -> Notes {
    use rp_pim::store::{Kind, tag};
    crate::emu::empty_organiser(s);
    for note in sample_notes()
        .iter()
        .cycle()
        .take(sample_notes().len() * times)
    {
        let mut text = vec![0u8; rp_pim::store::TEXT_MAX];
        let mut ink = vec![0u8; rp_pim::store::TEXT_MAX];
        let (t, i) = rp_app_notes::fields_of(note.blocks, &mut text, &mut ink);
        let colour =
            (IDENTITY.iter().position(|&x| x == note.colour).unwrap_or(1) as u32).to_le_bytes();
        let pin = 1u32.to_le_bytes();
        let mut fields: Vec<(u8, &[u8])> = vec![
            (tag::TITLE, note.title),
            (tag::TEXT, &text[..t]),
            (tag::INK, &ink[..i]),
            (tag::COLOUR, &colour),
        ];
        if note.pinned {
            fields.push((tag::PINNED, &pin));
        }
        if let Some(store) = s.pim() {
            store
                .put(Kind::Note, None, &fields)
                .expect("the sample notes fit");
        }
    }
    s.pim_loaded();
    let mut n = Notes::new(&[]);
    n.show(view);
    n
}

/// A stroke packed with widths from its own speed (a step's length, as the
/// pen filter gives them): the sample's handwriting.
fn packed(st: &[(i16, i16)], style: u8, block: u8, out: &mut Vec<u8>) {
    let mut w = Vec::with_capacity(st.len());
    let mut last = st[0];
    for &p in st {
        let d = (p.0 - last.0).abs() + (p.1 - last.1).abs();
        w.push((11 - d / 2).clamp(5, 11) as u8);
        last = p;
    }
    let widths = (style & rp_app_notes::MARKER == 0).then_some(&w[..]);
    let mut buf = [0u8; 1024];
    let n = rp_app_notes::encode_stroke(st, widths, style, block, &mut buf).expect("a stroke fits");
    out.extend_from_slice(&buf[..n]);
}

/// The blocks sample: "Saturday market" with an ink block, a paragraph, a
/// checklist and a second ink block (a sketch with a marker band), in look
/// `design`, with the preview's tool, menu row and typing.
fn block_note(
    s: &mut rp_shell::Shell,
    design: u8,
    tool: u8,
    menu: Option<u8>,
    typing: Option<usize>,
) -> Notes {
    use rp_pim::store::{Kind, tag};
    crate::emu::empty_organiser(s);
    let mut ink = Vec::new();
    packed(&cursive(40, 20, 230), 0, 0, &mut ink);
    packed(&cursive(40, 256, 380), 0, 0, &mut ink);
    packed(&cursive(96, 20, 170), 1, 0, &mut ink);
    let circle: Vec<(i16, i16)> = (0..=40i16)
        .map(|k| {
            let a = f32::from(k) * 0.165;
            (
                (300.0 + 46.0 * a.cos()) as i16,
                (80.0 + 36.0 * a.sin()) as i16,
            )
        })
        .collect();
    packed(&circle, 2, 1, &mut ink);
    packed(&[(40, 96), (210, 98)], rp_app_notes::MARKER, 1, &mut ink);
    packed(&cursive(90, 40, 200), 0, 1, &mut ink);
    packed(&[(206, 70), (240, 76), (252, 80)], 2, 1, &mut ink);
    packed(&[(240, 70), (254, 80), (240, 90)], 2, 1, &mut ink);
    let text: &[u8] = b"\x01\nBring the big basket and cash for the bakery; they don't take cards.\n[ ] Tomatoes\n[x] Honey\n[ ] Flowers for Mom\n\x01!";
    // (Typing: a word half written, for the suggestions.)
    let typed: Vec<u8> = if typing.is_some() {
        let mut t = text.to_vec();
        let at = t.windows(6).position(|w| w == b"cards.").expect("the line") + 6;
        t.splice(at..at, b" Ask if they open tomor".iter().copied());
        t
    } else {
        text.to_vec()
    };
    if let Some(store) = s.pim() {
        store
            .put(
                Kind::Note,
                None,
                &[
                    (tag::TITLE, b"Saturday market"),
                    (tag::TEXT, &typed),
                    (tag::INK, &ink),
                    (tag::COLOUR, &5u32.to_le_bytes()),
                ],
            )
            .expect("the sample fits");
    }
    s.pim_loaded();
    let mut n = Notes::new(&[]);
    n.show(rp_app_notes::View::Note(0));
    n.design = design;
    n.preview(tool, menu, typing);
    if let Some(store) = s.pim()
        && let Some(r) = store.all(Kind::Note).next()
    {
        let id = r.id;
        n.suggest_in(store, id);
    }
    n
}

/// Notes' home dragged up 150 px: let go and still (`held` false), or the
/// pen still down on it (any part of a sheet drawn).
fn notes_dragged(s: &mut rp_shell::Shell, held: bool) {
    let n = notes_times(s, rp_app_notes::View::Home, 3);
    open(s, n);
    let mut f = rp_draw::Frame::new();
    s.frame(&mut f);
    s.input(rp_shell::Input::PenDown { x: 240, y: 480 });
    for k in 1..=15u16 {
        s.tick(1_000 + u32::from(k) * 40);
        s.input(rp_shell::Input::PenMove {
            x: 240,
            y: 480 - k * 10,
        });
        s.frame(&mut rp_draw::Frame::new());
    }
    // Held still a moment: no fling.
    s.tick(2_000);
    s.input(rp_shell::Input::PenMove { x: 240, y: 330 });
    if !held {
        s.tick(2_500);
        s.input(rp_shell::Input::PenUp { x: 240, y: 330 });
        for k in 0..60 {
            s.tick(2_600 + k * 50);
            s.frame(&mut rp_draw::Frame::new());
        }
    }
    s.redraw_all();
}

/// The sample notes, as written.
fn sample_notes() -> &'static [Note] {
    let ink = ink();
    let blocks = |b: Vec<Block>| -> &'static [Block] { Box::leak(b.into_boxed_slice()) };
    let list: &'static [Note] = Box::leak(
        vec![
            Note {
                title: b"Portland trip",
                blocks: blocks(vec![
                    Block::Text(b"Flight Thu 7:15 AM, gate C9"),
                    Block::Check(b"Book the hotel", true),
                    Block::Check(b"Rain jacket", false),
                    Block::Check(b"Charger for the Axim", false),
                    Block::Ink(ink),
                ]),
                colour: IDENTITY[6],
                pinned: true,
            },
            Note {
                title: b"Ideas for the garden",
                blocks: blocks(vec![Block::Ink(ink)]),
                colour: IDENTITY[2],
                pinned: true,
            },
            Note {
                title: b"Shopping",
                blocks: blocks(vec![
                    Block::Check(b"Milk", true),
                    Block::Check(b"Coffee beans", false),
                    Block::Check(b"Stamps", false),
                ]),
                colour: IDENTITY[1],
                pinned: false,
            },
            Note {
                title: b"Book club",
                blocks: blocks(vec![
                    Block::Text(b"Next: The Left Hand of Darkness"),
                    Block::Text(b"Bring the cheese board"),
                ]),
                colour: IDENTITY[0],
                pinned: false,
            },
            Note {
                title: b"Wi-Fi at the library",
                blocks: blocks(vec![Block::Text(b"Network: Library-Guest")]),
                colour: IDENTITY[4],
                pinned: false,
            },
            Note {
                title: b"Gate measurements",
                blocks: blocks(vec![
                    Block::Text(b"Width 46 in, height 52 in"),
                    Block::Ink(ink),
                ]),
                colour: IDENTITY[3],
                pinned: false,
            },
        ]
        .into_boxed_slice(),
    );
    list
}

/// A calculator in `mode` with `keys` pressed, as taps would.
fn calc_typed(mode: Mode, keys: &[&[u8]]) -> Calculator {
    let mut c = Calculator::new(mode, TODAY);
    c.type_keys(keys);
    c
}

/// The calendar synced through the shell's own question path: the PC's
/// list of links answered, then link 0's file (a Google calendar,
/// canned). Seattle's winter offset, so the UTC times land as they would.
fn calendar_synced(s: &mut rp_shell::Shell, view: View) {
    sample_week(s);
    s.set_utc_offset(-480);
    let mut c = calendar(View::Calendars, b"");
    // The "Get calendars" key, as a tap.
    let _ = rp_app::Program::event(&mut c, rp_app::Event::PenUp { x: 240, y: 560 }, &mock_ctx());
    open(s, c);
    let answers: [&[u8]; 2] = [
        b"0|Work (Google)
",
        include_bytes!("../../shell/weather/tests/data/google-work.ics"),
    ];
    // The Weather app's own questions come first (no relay here: each
    // refused), then the program's, each answered as the relay would.
    for a in answers {
        while let Some(q) = s.next_ask() {
            if q.ask == rp_shell::Ask::Program {
                s.net_answer(true, a);
                break;
            }
            s.net_answer(false, &[]);
        }
    }
    if view != View::Calendars {
        // Back to the chosen view, as the Back softkey and its chip would.
        s.input(rp_shell::Input::PenDown { x: 120, y: 620 });
        s.input(rp_shell::Input::PenUp { x: 120, y: 620 });
    }
}

/// A context for driving a program before the shell hosts it (no store,
/// no pictures: only for events that don't need them).
pub(crate) fn mock_ctx() -> rp_app::Ctx<'static, 'static> {
    let fonts: &'static rp_app::Fonts = Box::leak(Box::new(rp_app::Fonts {
        ui: &rp_today::fonts::UI,
        label: &rp_today::fonts::LABEL,
        big: &rp_today::fonts::BIG,
        num: &rp_today::fonts::NUM,
        title: &rp_today::fonts::TITLE,
    }));
    let look: &'static rp_app::Look = Box::leak(Box::new(rp_app::Look {
        light: false,
        panel: rp_shell::panel::art(rp_shell::glass::Glass::APPROVED, false),
        pressed: rp_shell::panel::pressed(rp_shell::glass::Glass::APPROVED, false),
        key: rp_shell::panel::art(rp_shell::glass::Glass::APPROVED, false),
        blank: rp_shell::panel::art(rp_shell::glass::Glass::APPROVED, false),
        key_down: rp_shell::panel::art(rp_shell::glass::Glass::APPROVED, false),
        on: rp_shell::panel::art(rp_shell::glass::Glass::APPROVED, false),
    }));
    rp_app::Ctx {
        fonts,
        look,
        now: rp_app::Now {
            day: TODAY,
            minute: 720,
        },
        pics: None,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(rp_app::Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(rp_app::Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
        motion: rp_app::system::Motion::Full,
    }
}

/// Every version 2 mock-up. Every mock-up in both looks (2026-11-14):
/// `<name>` in the light look, `<name>-dark` in the dark.
pub fn mocks() -> Vec<Mock> {
    use rp_weather::settings::Appearance;
    let mut all = Vec::new();
    for (suffix, look) in [("", Appearance::Light), ("-dark", Appearance::Dark)] {
        for m in base() {
            let prepare = m.prepare;
            all.push(Mock {
                name: Box::leak(format!("{}{suffix}", m.name).into_boxed_str()),
                what: m.what,
                prepare: Box::new(move |s| {
                    // R663's switch back to the signed-off look; its own
                    // "after" mock-ups set it again.
                    rp_app::kit::set_plain(false);
                    // (The look first too: what a program is lent while it
                    // is prepared, a map's colours, follows it.)
                    s.set_appearance(look);
                    prepare(s);
                    s.set_appearance(look);
                    // Light behind the glass (design-language.md version 3).
                    s.use_backdrops(true);
                }),
            });
        }
    }
    // The window body's three (R201, 2026-11-14: the apps in their own
    // window, no wallpaper behind): one screen of each look per body,
    // beside the current one.
    use rp_shell::WindowBody;
    for (bname, body) in [
        ("solid", WindowBody::Solid),
        ("aero", WindowBody::Aero),
        ("tinted", WindowBody::Tinted),
    ] {
        for m in base().into_iter().filter(|m| {
            matches!(
                m.name,
                "v2-calendar-agenda" | "v2-contacts-list" | "v2-notes-home"
            )
        }) {
            let prepare: std::rc::Rc<dyn Fn(&mut rp_shell::Shell)> = std::rc::Rc::from(m.prepare);
            for (suffix, look) in [("", Appearance::Light), ("-dark", Appearance::Dark)] {
                let prepare = prepare.clone();
                all.push(Mock {
                    name: Box::leak(format!("body-{bname}-{}{suffix}", m.name).into_boxed_str()),
                    what: m.what,
                    prepare: Box::new(move |s| {
                        prepare(s);
                        s.set_appearance(look);
                        s.set_window_body(body);
                    }),
                });
            }
        }
    }
    // R180: the Classic desktop's concepts (crate::classic_mockups).
    all.extend(crate::classic_mockups::mocks());
    all.extend(crate::picks_mockups::mocks());
    all.extend(crate::kit23_mockups::mocks());
    // R493: the Games page's looks (crate::games_mockups).
    all.extend(crate::games_mockups::mocks());
    // R1146: the widgets the picked picture didn't draw.
    all.extend(crate::widget_mockups::mocks());
    // R708: the music player's looks (crate::music_mockups).
    all.extend(crate::music_mockups::mocks());
    // The carousel's new pages (crate::ring_pages_mockups).
    all.extend(crate::ring_pages_mockups::mocks());
    // R664 and R665: the plain switcher and Today's plug-ins.
    all.extend(crate::switcher_mockups::mocks());
    // R1140: every page words are typed on, typed in.
    all.extend(crate::typing::mocks());
    all
}

/// A reminder due at 12:15 on the previews' Monday, the banner
/// (docs/design/notifications.md: the pick, look A), over Calendar's
/// agenda (Lunch with Sam, 12:30, 15 minutes before) or over Tasks (a
/// task at 12:15).
fn banner(s: &mut rp_shell::Shell, task: bool) {
    use rp_pim::store::{Kind, tag};
    if task {
        sample_tasks(s);
        let at = (rp_pim::date::start_of(TODAY) + 12 * 60 + 15).to_le_bytes();
        if let Some(p) = s.pim() {
            let _ = p.put(
                Kind::Task,
                None,
                &[
                    (tag::TITLE, b"Call the bank about the card"),
                    (tag::REMIND_AT, &at),
                ],
            );
        }
        open(s, tasks(rp_app_tasks::View::Home, b""));
    } else {
        sample_week(s);
        open(s, calendar(View::Agenda, b""));
    }
    s.set_time(rp_shell::Time {
        hour: 12,
        minute: 15,
        weekday: 0,
        day: 1,
        month: 1,
    });
}

fn base() -> Vec<Mock> {
    let mut all = base_apps();
    all.extend(backdrop_mocks());
    all.extend(keyboard_screens());
    all.extend(r663_mocks());
    all.extend(r809_mocks());
    all.extend(r865_mocks());
    all.extend(r1103_mocks());
    // R1352: File Explorer as built (crate::files_pages).
    all.extend(crate::files_pages::mocks());
    all
}

/// R809 (kit os-0038): the ring's pages with the cue the user picked.
fn r809_mocks() -> Vec<Mock> {
    let mut all = Vec::new();
    let pages = [(1u8, "apps"), (2, "music"), (5, "agenda"), (6, "system")];
    for (page, key) in pages {
        all.push(Mock {
            name: Box::leak(format!("r809-{key}").into_boxed_str()),
            what: "the more-below cue as built (the pick B)",
            prepare: Box::new(move |s| {
                rp_app::kit::set_plain(true);
                let mut p = rp_app_home::Pages::opened(
                    rp_app::system::System::DEFAULT,
                    rp_app::INTENT_PAGE + page,
                );
                sample_card(&mut p);
                open(s, p)
            }),
        });
    }
    all
}

/// Songs and the playing screen's stars as built (R1103, R1104).
fn r1103_mocks() -> Vec<Mock> {
    // (made-up songs: 26 over eight albums, one of them long, as the card)
    const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n3|Evening Train|Juniper Lane|Open Roads|2|201\n4|First Light|Northwind|Harbor Lights|3|176\n5|Golden Fields|The Tidelines|Summer Static|1|233\n6|Highway Song|The Tidelines|Summer Static|2|219\n7|Lanterns|Juniper Lane|Open Roads|3|205\n8|Bells at Midnight|Carol Rivers|Winter Songs for a Small Town|1|180\n9|Candle in the Hall|Carol Rivers|Winter Songs for a Small Town|2|195\n10|December Road|Carol Rivers|Winter Songs for a Small Town|3|222\n11|Evergreen|Carol Rivers|Winter Songs for a Small Town|4|201\n12|Frost on the Glass|Carol Rivers|Winter Songs for a Small Town|5|188\n13|Home by Seven|Carol Rivers|Winter Songs for a Small Town|6|240\n14|Mittens|Carol Rivers|Winter Songs for a Small Town|7|164\n15|North Star|Carol Rivers|Winter Songs for a Small Town|8|210\n16|Paper Snow|Carol Rivers|Winter Songs for a Small Town|9|199\n17|Quiet Street|Carol Rivers|Winter Songs for a Small Town|10|207\n18|Sleds|Carol Rivers|Winter Songs for a Small Town|11|172\n19|Afterglow|Mesa Verde|Desert Radio|1|251\n20|Tin Roof|Mesa Verde|Desert Radio|2|230\n21|Radio Tower|Mesa Verde|Desert Radio|3|226\n22|Slow River|Hollis Grant|Slow River|1|244\n23|Under the Bridge Lights|Hollis Grant|Slow River|2|236\n24|Wildfire Season|Ada Moreno|Wildfire Season|1|218\n25|Yellow House|Ada Moreno|Wildfire Season|2|205\n";
    const PLAYER: &[u8] = b"P 1 61 188 1 1 1 220\nQ 0 0001020304050607\n";
    const RATED: [(u8, u8); 11] = [
        (1, 5),
        (2, 3),
        (4, 4),
        (8, 5),
        (10, 4),
        (11, 2),
        (13, 5),
        (16, 3),
        (19, 4),
        (22, 5),
        (25, 1),
    ];
    use rp_app_music::Tab::{Now, Songs};
    [
        ("r1103-songs", Songs, None, false),
        ("r1103-letters", Songs, Some(16), false),
        ("r1103-sorts", Songs, None, true),
        ("r1104-stars", Now, None, false),
    ]
    .into_iter()
    .map(|(name, tab, held, open)| Mock {
        name,
        what: "R1103, R1104 as built (the pick D): Songs by its letters, and stars",
        prepare: Box::new(move |s| {
            let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
            p.show_music_app(tab, LIB, PLAYER);
            p.show_songs(&RATED, held, open);
            open_music(s, p);
        }),
    })
    .collect()
}

/// R865 and R864 as built: a full-screen app's title-bar minimize and X
/// (the pick C), on Music's Songs: the band and its ⋯ on top, the tabs at
/// the foot, R867's softkeys (Back, Pause); `mocks` draws it light and
/// dark.
fn r865_mocks() -> Vec<Mock> {
    const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n3|Evening Train|Juniper Lane|Open Roads|2|201\n4|First Light|Northwind|Harbor Lights|3|176\n5|Golden Fields|The Tidelines|Summer Static|1|233\n6|Highway Song|The Tidelines|Summer Static|2|219\n7|Lanterns|Juniper Lane|Open Roads|3|205\n";
    const PLAYER: &[u8] = b"P 0 61 214 1 1 1 220\nQ 0 0001020304050607\n";
    vec![Mock {
        name: "r865",
        what: "R865 as built: minimize and X as marks on the bar (the pick C), Music's tabs at the foot",
        prepare: Box::new(|s| {
            let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
            p.show_music_app(rp_app_music::Tab::Songs, LIB, PLAYER);
            open(s, p);
        }),
    }]
}

/// R1024: Music as the shell opens it, its deck's baked pieces handed in
/// at its first draw as the card gives them (`CARDPACK`,
/// `music_mockups::card_files`): only then is the picture store's wall
/// open to it, as on the X51v (the previews had shown the plain card).
struct MusicWithDeck {
    app: rp_app_music::MusicApp,
    given: bool,
}

impl rp_app::Program for MusicWithDeck {
    fn title(&self) -> &'static str {
        self.app.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.app.softkeys()
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        self.app.accent()
    }
    fn over_wallpaper(&self) -> bool {
        self.app.over_wallpaper()
    }
    fn quick(&self) -> bool {
        self.app.quick()
    }
    fn shows_radios(&self) -> bool {
        self.app.shows_radios()
    }
    fn system(&mut self, s: &rp_app::system::System) -> rp_app::Reply {
        self.app.system(s)
    }
    fn radio(&mut self, n: rp_app::radio::Note, cx: &rp_app::Ctx) -> rp_app::Reply {
        self.app.radio(n, cx)
    }
    fn draw(&mut self, f: &mut rp_draw::Frame, cx: &rp_app::Ctx) {
        if !self.given && cx.pics.is_some() {
            self.given = true;
            let files: &'static [crate::usb::CardFile] =
                Box::leak(crate::music_mockups::card_files().into_boxed_slice());
            self.app.show_deck_art(cx, &|stem| {
                files
                    .iter()
                    .find(|f| f.1.as_bytes() == stem)
                    .map_or(&[][..], |f| f.0.as_slice())
            });
        }
        self.app.draw(f, cx);
    }
    fn event(&mut self, e: rp_app::Event, cx: &rp_app::Ctx) -> rp_app::Reply {
        self.app.event(e, cx)
    }
}

/// [`MusicWithDeck`] opened.
pub(crate) fn open_music(s: &mut rp_shell::Shell, app: rp_app_music::MusicApp) {
    open(s, MusicWithDeck { app, given: false });
}

/// What the card and the player say in R809's mock-ups: a few songs, one
/// playing at 60% (drawn and asked in turn, as the shell does it).
fn sample_card(p: &mut impl rp_app::Program) {
    let cx = mock_ctx();
    for _ in 0..80 {
        p.draw(&mut Box::new(rp_draw::Frame::new()), &cx);
        let Some(a) = p.card_ask() else { break };
        let said: &[u8] = match a.what {
            b"CARDFILES" if a.arg.get() == b"mus" => {
                b"0|Song one.mp3\n1|Song two.mp3\n2|Song three.mp3\n3|Song four.mp3\n4|Song five.mp3\n5|Song six.mp3\n"
            }
            b"CARDPLAY" => b"P 1 42 200 13579bdf 0 0 153\n",
            b"CARDLIB" if a.arg.get() == b"0" => {
                b"0|Song one|Artist A|Album A|1|200\n1|Song two|Artist A|Album A|2|200\n2|Song three|Artist B|Album B|1|185\n3|Song four|Artist B|Album B|2|230\n4|Song five|Artist C|Album C|1|210\n5|Song six|Artist C|Album C|2|240\n"
            }
            b"CARDSONG" => b"Song two\nArtist A\nAlbum A\n0 - -\n",
            _ => b"",
        };
        p.net_answer(!said.is_empty(), said, &cx);
    }
}

/// R663 (community feedback the user adopted 2026-12-09): each screen with
/// a decorative accent bar or a title-restating line, before (as signed
/// off) and after (`kit::set_plain`), for the sign-off of the look.
fn r663_mocks() -> Vec<Mock> {
    type Prep = fn(&mut rp_shell::Shell);
    let screens: [(&str, &str, Prep); 5] = [
        ("games", "Home's Games page", |s| {
            open(
                s,
                rp_app_home::Pages::opened(rp_app::system::System::DEFAULT, rp_app::INTENT_PAGE),
            )
        }),
        ("system", "Home's System page", |s| {
            open(
                s,
                rp_app_home::Pages::opened(
                    rp_app::system::System::DEFAULT,
                    rp_app::INTENT_PAGE + 6,
                ),
            )
        }),
        ("tasks", "Tasks' home (its stat tiles)", |s| {
            open(s, tasks(rp_app_tasks::View::Home, b""))
        }),
        ("contacts", "Contacts' list", |s| {
            open(s, contacts(rp_app_contacts::View::List))
        }),
        ("calculator", "Calculator", |s| {
            open(s, Calculator::new(Mode::Basic, TODAY))
        }),
    ];
    let mut all = Vec::new();
    for (key, what, prep) in screens {
        for (when, plain) in [("before", false), ("after", true)] {
            all.push(Mock {
                name: Box::leak(format!("r663-{key}-{when}").into_boxed_str()),
                what: Box::leak(
                    format!(
                        "R663, {what}, {when}: {}",
                        if plain {
                            "no accent bar beside the title or on cards, no line restating the title"
                        } else {
                            "as signed off, with the title's accent bar"
                        }
                    )
                    .into_boxed_str(),
                ),
                prepare: Box::new(move |s| {
                    rp_app::kit::set_plain(plain);
                    prep(s);
                }),
            });
        }
    }
    all
}

fn base_apps() -> Vec<Mock> {
    vec![
        // R724 (kit os-0021): the Wireless button's card, a press
        // awaiting its second, over Today and over an app.
        Mock {
            name: "wireless-card-today",
            what: "The Wireless button pressed on Today: its card says what a second press does, the 5 seconds' bar, each radio's state",
            prepare: Box::new(|s| {
                s.set_radios(sample_radios());
                s.input(rp_shell::Input::Key(rp_shell::Key::Wireless));
            }),
        },
        Mock {
            name: "wireless-card-app",
            what: "The Wireless button pressed over Notes: the card over the app",
            prepare: Box::new(|s| {
                s.set_radios(sample_radios());
                let n = notes(s, rp_app_notes::View::Home);
                open(s, n);
                s.input(rp_shell::Input::Key(rp_shell::Key::Wireless));
            }),
        },
        // The look sheet of 2026-12-01, items 8 and 9: each option drawn by
        // the shell's own code (`Shell::preview_look`, host only).
        Mock {
            name: "look8-b-auto-sheet",
            what: "Look sheet item 8, B: Appearance as it is; Auto opens a small sheet, By the sun (today's times) or At set times",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_TIMES_SHEET)),
        },
        Mock {
            name: "look9-age-line",
            what: "Look sheet item 9, recommended: an old forecast says when it came, after the place, in the place's dim colour",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_AGE_LINE)),
        },
        Mock {
            name: "look9-no-line",
            what: "Look sheet item 9, the other way: no line on the hero (the Weather app's header keeps its time)",
            prepare: Box::new(|s| s.preview_look(0)),
        },
        // Item 10, A (the pick): the shade, as built (R448).
        Mock {
            name: "look10-a-shade-switch",
            what: "Look sheet item 10, A (picked, built): the shade under the status bar, the look as a Light | Dark switch, Auto's next change under it, the reminders",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_SHADE)),
        },
        // The screen recorder's controls for the pick (R554,
        // docs/design/screen-capture.md "Controls"; shell/core/src/recorder.rs).
        Mock {
            name: "rec1-shade-record",
            what: "Screen recorder 1: the shade with RECORD SCREEN under the switch, the D-pad's focus on it",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_SHADE | rp_shell::LOOK_REC)),
        },
        Mock {
            name: "rec2a-bar-dot-time",
            what: "Screen recorder 2, A (the pick, 2026-12-06): recording; the status bar's mark a red dot with the time so far",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_REC_ON)),
        },
        Mock {
            name: "rec3-shade-stop",
            what: "Screen recorder 3: a tap on the bar while it records; the shade's key is STOP RECORDING with the time and size so far",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_SHADE | rp_shell::LOOK_REC_ON)),
        },
        Mock {
            name: "rec4-saved",
            what: "Screen recorder 4: the banner after a stop: saved, its length and size, DELETE and OK",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_REC_SAVED)),
        },
        // The next look sheet, item 11 (R447): changing Auto's set times.
        // (B, steps of 15 minutes, was not picked: its pictures stay in
        // docs/reports/look-sheet-2026-12-01.)
        Mock {
            name: "look11-a-time-picker",
            what: "Look sheet item 11, A (picked, built): a set time tapped opens the picker in the sheet's place: hour keys, the quarter hours, AM / PM, Done",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_TIMES_PICKER)),
        },
        Mock {
            name: "look11-sheet-time-keys",
            what: "Look sheet item 11, A as built: Auto's sheet, the set times as keys on its At set times card",
            prepare: Box::new(|s| s.preview_look(rp_shell::LOOK_TIMES_SHEET)),
        },
        // The reminder banner (docs/design/notifications.md).
        Mock {
            name: "notify-banner",
            what: "The reminder banner: a glass card under the title bar, what and when over four keys (5 MIN, 15 MIN, DISMISS, OPEN), over Calendar",
            prepare: Box::new(|s| banner(s, false)),
        },
        Mock {
            name: "notify-banner-task",
            what: "The reminder banner over Tasks: a task due now",
            prepare: Box::new(|s| banner(s, true)),
        },
        // Wireless (docs/design/wireless.md): the app itself with sample
        // networks and devices, in the pick (B, two chips, 2026-12-08).
        Mock {
            name: "wireless-b-wifi",
            what: "Wireless, B: a page each behind two chips; the Wi-Fi page",
            prepare: Box::new(|s| open(s, rp_app_wireless::Wireless::sample(rp_app_wireless::Layout::Tabs))),
        },
        Mock {
            name: "wireless-b-bluetooth",
            what: "Wireless, B: the Bluetooth page",
            prepare: Box::new(|s| {
                let mut w = rp_app_wireless::Wireless::sample(rp_app_wireless::Layout::Tabs);
                w.show_tab(rp_app_wireless::Radio::Bluetooth);
                open(s, w);
            }),
        },
        // R804: My devices as the OS tells them (the arrow, a headset's and
        // a controller's keys), closed and with the headset's keys open.
        Mock {
            name: "r804-bt",
            what: "Wireless, Bluetooth: a headset and a controller, both connected",
            prepare: Box::new(|s| open(s, bt_rows(false))),
        },
        Mock {
            name: "r804-bt-open",
            what: "Wireless, Bluetooth: the headset's row open, its keys under it",
            prepare: Box::new(|s| open(s, bt_rows(true))),
        },
        // R681: the hero's three ways for the pick, each on both pages,
        // in the look as it ships (no accent bars, R663).
        Mock {
            name: "wireless-hero-a-gauge-wifi",
            what: "Wireless hero, A (the family's, as Tasks): a ring for the joined network's signal, its name, security, address and since; NEARBY, SAVED, CAN JOIN under it",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Gauge, false))),
        },
        Mock {
            name: "wireless-hero-a-gauge-bluetooth",
            what: "Wireless hero, A, Bluetooth: the ring is the connected headset's battery; CONNECTED, PAIRED, FOUND under it",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Gauge, true))),
        },
        Mock {
            name: "wireless-hero-b-card-wifi",
            what: "Wireless hero, B: one tall card, the signal's four bars drawn large beside the network's name and details",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Card, false))),
        },
        Mock {
            name: "wireless-hero-b-card-bluetooth",
            what: "Wireless hero, B, Bluetooth: a battery drawn at the connected headset's level beside its name",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Card, true))),
        },
        Mock {
            name: "wireless-hero-c-tiles-wifi",
            what: "Wireless hero, C: both radios side by side, this page's tile lit, the other's a tap away",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Tiles, false))),
        },
        Mock {
            name: "wireless-hero-c-tiles-bluetooth",
            what: "Wireless hero, C, the Bluetooth page: its tile lit",
            prepare: Box::new(|s| open(s, hero_sample(rp_app_wireless::Hero::Tiles, true))),
        },
        // The Wi-Fi hero redone for the pick (2026-12-11). The Bluetooth
        // hero redone for the pick (kit os-0019, 2026-12-11). Today as it
        // starts, for its glass beside the apps' (kit os-0019).
        Mock {
            name: "home-today-glass",
            what: "Today as it starts: its cards in the one glass every screen has",
            prepare: Box::new(|_s| {}),
        },
        // 2026-12-11: both heroes designed together as one family of
        // signal icons; each way shown on both pages.
        Mock {
            name: "signal-ring-wifi",
            what: "The Wi-Fi hero (the pick, Ring): the glass well, its edge filled clockwise to the signal (72%), the Wi-Fi symbol inside, the percent under",
            prepare: Box::new(|s| open(s, signal_sample(false))),
        },
        Mock {
            name: "signal-ring-bt",
            what: "The Bluetooth hero (the pick, Ring): the same well and ring, the Bluetooth symbol inside",
            prepare: Box::new(|s| open(s, signal_sample(true))),
        },
        // R724 (kit os-0020): the radios' steps in the OS's notice, on
        // Today and over an app.
        Mock {
            name: "r724-today-connecting",
            what: "Today: a CONNECT tapped, the notice says the step by name as it starts",
            prepare: Box::new(|s| {
                radio_steps(s);
                s.radio_asked(rp_app::radio::Ask::Connect(0x80));
            }),
        },
        Mock {
            name: "r724-wireless-connected",
            what: "Wireless open: the headset's stream opened, the notice says it connected",
            prepare: Box::new(|s| {
                open(s, signal_sample(true));
                radio_steps(s);
                s.radio_asked(rp_app::radio::Ask::Connect(0x80));
                s.radio_note(headset_note(true));
            }),
        },
        Mock {
            name: "r724-wireless-turning-on",
            what: "Wireless open: the Bluetooth switch tapped, the notice says it is turning on until it is on",
            prepare: Box::new(|s| {
                open(s, signal_sample(true));
                s.radio_asked(rp_app::radio::Ask::Power(true));
            }),
        },
        // R705: the states of the photos (kit os-0018, 2026-12-11):
        // scrolled, so a card cut at the list's top shows whether it is cut
        // cleanly under the chips.
        Mock {
            name: "r705-wifi-scrolled",
            what: "Wireless, Wi-Fi joined, scrolled to the connection card: nothing above the list's top",
            prepare: Box::new(|s| {
                let mut w = hero_sample(rp_app_wireless::Hero::Gauge, false);
                w.start_at(150);
                open(s, w);
            }),
        },
        Mock {
            name: "r705-bluetooth-scrolled",
            what: "Wireless, Bluetooth with devices (one nameless mouse, a speaker), scrolled: the tiles cut at the list's top",
            prepare: Box::new(|s| {
                use rp_app_wireless::{Dev, Kind};
                let mut w = hero_sample(rp_app_wireless::Hero::Gauge, true);
                w.found(Dev::new(b"", Kind::Mouse, true, false, None));
                w.found(Dev::new(b"Pixoo-Max", Kind::Headset, true, false, None));
                w.start_at(120);
                open(s, w);
            }),
        },
        // R680: a keyboard the community has paired with an X51v, found
        Mock {
            name: "r680-known-to-work",
            what: "Bluetooth: a found keyboard the community has paired with an X51v says so",
            prepare: Box::new(|s| {
                use rp_app_wireless::{Dev, Kind, Layout, Radio, Wireless};
                let mut w = Wireless::new(Layout::Tabs, true, true);
                w.show_tab(Radio::Bluetooth);
                w.found(Dev::new(b"Arteck HB030B", Kind::Keyboard, false, false, None));
                w.found(Dev::new(b"Freedom Pro", Kind::Keyboard, false, false, None));
                open(s, w);
            }),
        },
        // R677 O2c: a file a paired phone offers, asked on the Bluetooth
        // page; two layouts for the pick, and the result.
        Mock {
            name: "r677-offer-a-card",
            what: "Incoming file, A: a row like a device's, DECLINE and KEEP under it",
            prepare: Box::new(|s| open(s, offer(rp_app_wireless::OfferLook::Card, None))),
        },
        Mock {
            name: "r677-offer-b-sheet",
            what: "Incoming file, B: one glass panel, the file's name large",
            prepare: Box::new(|s| open(s, offer(rp_app_wireless::OfferLook::Sheet, None))),
        },
        Mock {
            name: "r677-offer-kept",
            what: "Incoming file: kept whole (A's layout)",
            prepare: Box::new(|s| open(s, offer(rp_app_wireless::OfferLook::Card, Some(true)))),
        },
        // R638: pairing (ADR-0033 P3), the real page at each stage.
        Mock {
            name: "wireless-pair-1-notice",
            what: "Pairing, 1: the owner's notice before every PIN pairing (a keyboard)",
            prepare: Box::new(|s| open(s, pairing(4, &[]))),
        },
        Mock {
            name: "wireless-pair-2-keyboard-pin",
            what: "Pairing, 2: a keyboard's 16-digit PIN, fresh each try, typed on the keyboard",
            prepare: Box::new(|s| open(s, pairing(4, &[Step::Continue]))),
        },
        Mock {
            name: "wireless-pair-3-trying",
            what: "Pairing, 3: a mouse tried on the common fixed PINs (here the second, 1234)",
            prepare: Box::new(|s| open(s, pairing(2, &[Step::Continue, Step::Wrong]))),
        },
        Mock {
            name: "wireless-pair-4-its-pin",
            what: "Pairing, 4: the fixed PINs all failed: its own PIN on the keypad",
            prepare: Box::new(|s| {
                open(
                    s,
                    pairing(
                        2,
                        &[
                            Step::Continue,
                            Step::Wrong,
                            Step::Wrong,
                            Step::Wrong,
                            Step::Wrong,
                            Step::Digit(b'5'),
                            Step::Digit(b'2'),
                            Step::Digit(b'7'),
                        ],
                    ),
                )
            }),
        },
        Mock {
            name: "wireless-pair-5-paired",
            what: "Pairing, 5: paired",
            prepare: Box::new(|s| open(s, pairing(4, &[Step::Continue, Step::Paired]))),
        },
        Mock {
            name: "wireless-pair-6-wrong",
            what: "Pairing, 6: a keyboard's PIN didn't match: try again for a new one",
            prepare: Box::new(|s| open(s, pairing(4, &[Step::Continue, Step::Wrong]))),
        },
        // R476: a day's own page, three ways (day_mockups.rs).
        Mock {
            name: "r476-day-a-strip",
            what: "A day's page, A: a strip of days over the day, its hours as one graph (left and right a day)",
            prepare: Box::new(|s| day_page(s, crate::day_mockups::Way::Strip)),
        },
        Mock {
            name: "r476-day-b-tiles",
            what: "A day's page, B: the day, its hours as eight three-hourly tiles, rain, wind and UV as stats",
            prepare: Box::new(|s| day_page(s, crate::day_mockups::Way::Tiles)),
        },
        Mock {
            name: "r476-day-c-in-place",
            what: "A day's page, C: no new screen, the day's row opens in place in 10 Day",
            prepare: Box::new(|s| day_page(s, crate::day_mockups::Way::InPlace)),
        },
        // Half-Life's two screens for the pick (hl_mockups.rs).
        Mock {
            name: "hl-files-steps",
            what: "Half-Life opened with no game files on the card, A: where they go and how, as three steps",
            prepare: Box::new(|s| open(s, crate::hl_mockups::HlFiles { steps: true })),
        },
        Mock {
            name: "hl-files-short",
            what: "Half-Life opened with no game files on the card, B: the folder first, the how in two lines",
            prepare: Box::new(|s| open(s, crate::hl_mockups::HlFiles { steps: false })),
        },
        Mock {
            name: "hl-controls-doomgles",
            what: "Half-Life's default controls in landscape, A: as DoomGLES (the pad moves and turns, the stylus looks)",
            prepare: Box::new(|s| open(s, crate::hl_mockups::HlControls { strafe: false })),
        },
        Mock {
            name: "hl-controls-strafe",
            what: "Half-Life's default controls in landscape, B: the pad moves and steps sideways, the stylus turns and looks",
            prepare: Box::new(|s| open(s, crate::hl_mockups::HlControls { strafe: true })),
        },
        // R397: three ways to see a picture before it is taken
        // (picture_mockups.rs), for the pick.
        Mock {
            name: "r397-picture-a-grid",
            what: "Contacts' picture chooser, A: a grid of thumbnails (12 a page), a tap tries one in the person's disc, USE PICTURE keeps it",
            prepare: Box::new(|s| open(s, crate::picture_mockups::PickGrid::default())),
        },
        Mock {
            name: "r397-picture-b-strip",
            what: "Contacts' picture chooser, B: the picture large beside its round disc, a strip of thumbnails to step through, USE THIS PICTURE",
            prepare: Box::new(|s| open(s, crate::picture_mockups::PickStrip::default())),
        },
        Mock {
            name: "r397-picture-c-list",
            what: "Contacts' picture chooser, C: today's list with a thumbnail on each row, a tap tries it in the disc and lights the row's USE",
            prepare: Box::new(|s| open(s, crate::picture_mockups::PickList::default())),
        },
        // R412: one way into every app's menu and settings, three ways it
        // could open, and the shared Settings page; R411: an alert that
        // rings as an alarm with a sound picked (menu_mockups.rs).
        Mock {
            name: "r412-menu-a-drop",
            what: "Every app's menu, A: the three-dot key at the top right opens its rows under it; Settings and About always last",
            prepare: Box::new(|s| open(s, crate::menu_mockups::MenuDrop)),
        },
        Mock {
            name: "r412-menu-b-foot",
            what: "Every app's menu, B: the same three-dot key, its rows rising from the foot, full width",
            prepare: Box::new(|s| open(s, crate::menu_mockups::MenuFoot)),
        },
        Mock {
            name: "r412-menu-c-softkey",
            what: "Every app's menu, C: Windows Mobile's way, the right softkey is Menu in every app",
            prepare: Box::new(|s| open(s, crate::menu_mockups::MenuSoftkey)),
        },
        Mock {
            name: "r778-volume",
            what: "Volume in the title bar (R778, the pick C): the speaker's sheet, built: VOLUME and its level, - slider +, PLAYING ON SPEAKER / HEADSET, MUTE, SETTINGS",
            prepare: Box::new(|s| {
                open(s, crate::volume_mockups::Behind);
                s.set_volume_state(60, true, false);
                s.set_volume_open(true);
            }),
        },
        // R843, the pick F (2026-12-25): the real sheet, in the states
        // of the picture, then with nothing on.
        Mock {
            name: "r843-map",
            what: "Bluetooth and Wi-Fi one tap away (R843, the pick F), built: the X51v in the middle, a lit line to all it is connected to, a tap connects or drops one",
            prepare: Box::new(|s| {
                map_behind(s);
                map_radios(s, true);
                // (drawn once: the map hangs from the mark as it was drawn)
                s.frame(&mut rp_draw::Frame::new());
                s.set_radio_map(true);
            }),
        },
        Mock {
            name: "r843-map-idle",
            what: "The Bluetooth and Wi-Fi map (R843) with nothing connected: dim lines, what a tap does under each",
            prepare: Box::new(|s| {
                map_behind(s);
                map_radios(s, false);
                // (drawn once: the map hangs from the mark as it was drawn)
                s.frame(&mut rp_draw::Frame::new());
                s.set_radio_map(true);
            }),
        },
        Mock {
            name: "r1145-vpn-a-route-on",
            what: "LegacySync's VPN switch on the X51v (R1145), A: the X51v, the way and the PC drawn, the switch under them, every way out; on",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Route,
                        crate::vpn_mockups::State::On,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-a-route-off",
            what: "LegacySync's VPN switch on the X51v (R1145), A: the X51v, the way and the PC drawn, the switch under them, every way out; off",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Route,
                        crate::vpn_mockups::State::Off,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-a-route-stopped",
            what: "LegacySync's VPN switch on the X51v (R1145), A: the X51v, the way and the PC drawn, the switch under them, every way out; stopped",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Route,
                        crate::vpn_mockups::State::Stopped,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-b-key-on",
            what: "LegacySync's VPN switch on the X51v (R1145), B: one large round key, every way out; on",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Key,
                        crate::vpn_mockups::State::On,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-b-key-off",
            what: "LegacySync's VPN switch on the X51v (R1145), B: one large round key, every way out; off",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Key,
                        crate::vpn_mockups::State::Off,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-b-key-stopped",
            what: "LegacySync's VPN switch on the X51v (R1145), B: one large round key, every way out; stopped",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::Key,
                        crate::vpn_mockups::State::Stopped,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-c-first-on",
            what: "LegacySync's VPN switch on the X51v (R1145), C: the switch a row on the first page; on",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::First,
                        crate::vpn_mockups::State::On,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-c-first-off",
            what: "LegacySync's VPN switch on the X51v (R1145), C: the switch a row on the first page; off",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::First,
                        crate::vpn_mockups::State::Off,
                    ),
                );
            }),
        },
        Mock {
            name: "r1145-vpn-c-first-stopped",
            what: "LegacySync's VPN switch on the X51v (R1145), C: the switch a row on the first page; stopped",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::vpn_mockups::Vpn::new(
                        crate::vpn_mockups::Choice::First,
                        crate::vpn_mockups::State::Stopped,
                    ),
                );
            }),
        },
        Mock {
            name: "sync-app",
            what: "R940 as built: LegacySync's app itself, the PC there, to compare with r940-sync-a-link",
            prepare: Box::new(|s| {
                let said = crate::sync_mockups::there(s.today_days());
                open(s, rp_app_legacysync::LegacySync::told(said));
            }),
        },
        Mock {
            name: "sync-app-away",
            what: "R940 as built: LegacySync's app itself, the PC not found, to compare with r940-sync-a-link-away",
            prepare: Box::new(|s| {
                let said = crate::sync_mockups::away(s.today_days());
                open(s, rp_app_legacysync::LegacySync::told(said));
            }),
        },
        Mock {
            name: "sync-app-first",
            what: "R940 as built: LegacySync's app before any PC was met (no picture had this)",
            prepare: Box::new(|s| {
                let said = rp_app::synced::Synced {
                    stage: rp_app::synced::Stage::NoPc,
                    ..Default::default()
                };
                open(s, rp_app_legacysync::LegacySync::told(said));
            }),
        },
        // R940: LegacySync's app on the X51v, drawn again in the app frame
        // (sync_mockups.rs, docs/design/legacysync-app.md).
        Mock {
            name: "r940-sync-a-link",
            what: "LegacySync on the X51v (R940), A: the X51v and the PC drawn with the way between them lit, the four apps as tiles, what runs through the PC",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Link, true),
                );
            }),
        },
        Mock {
            name: "r940-sync-a-link-away",
            what: "LegacySync on the X51v (R940), A: the X51v and the PC drawn with the way between them lit, the four apps as tiles, what runs through the PC, the PC away",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Link, false),
                );
            }),
        },
        Mock {
            name: "r940-sync-b-ring",
            what: "LegacySync on the X51v (R940), B: the family's ring, came in / went out / waiting, a row for each app, tabs at the foot",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Ring, true),
                );
            }),
        },
        Mock {
            name: "r940-sync-b-ring-away",
            what: "LegacySync on the X51v (R940), B: the family's ring, came in / went out / waiting, a row for each app, tabs at the foot, the PC away",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Ring, false),
                );
            }),
        },
        Mock {
            name: "r940-sync-c-day",
            what: "LegacySync on the X51v (R940), C: the last sync's time large, the day as a ribbon with a mark for each sync, what each one moved",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Day, true),
                );
            }),
        },
        Mock {
            name: "r940-sync-c-day-away",
            what: "LegacySync on the X51v (R940), C: the last sync's time large, the day as a ribbon with a mark for each sync, what each one moved, the PC away",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::sync_mockups::Sync::new(crate::sync_mockups::Layout::Day, false),
                );
            }),
        },
        Mock {
            name: "r778-volume-muted",
            what: "Volume in the title bar (R778): muted, no headset: MUTED, the slider dim, the speaker crossed in the bar, PAIR A HEADSET",
            prepare: Box::new(|s| {
                open(s, crate::volume_mockups::Behind);
                s.set_volume_state(60, false, false);
                s.set_volume_open(true);
                s.volume_preview_mute();
            }),
        },
        Mock {
            name: "r469-frame-tasks",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Tasks)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Tasks, false))),
        },
        Mock {
            name: "r469-frame-tasks-menu",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Tasks, menu up)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Tasks, true))),
        },
        Mock {
            name: "r469-frame-contacts",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Contacts)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Contacts, false))),
        },
        Mock {
            name: "r469-frame-notes",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Notes)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Notes, false))),
        },
        Mock {
            name: "r469-frame-calendar",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Calendar)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Calendar, false))),
        },
        Mock {
            name: "r469-frame-calculator",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Calculator)",
            prepare: Box::new(|s| open(s, crate::app_frame_mockups::Frame1::new(crate::app_frame_mockups::App::Calculator, false))),
        },
        Mock {
            name: "r469-frame-weather",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Weather)",
            prepare: Box::new(|s| weather_frame(s, false)),
        },
        Mock {
            name: "r469-frame-weather-menu",
            what: "One app frame for every app (R469): the band with the dots, one hero card, tiles or a strip, grouped lists, the foot tabs; nothing past its card (Weather, menu up)",
            prepare: Box::new(|s| weather_frame(s, true)),
        },
        Mock {
            name: "r468-a-band-tasks-closed",
            what: "The three-dot menu designed in (R468), A: the dots a glyph at the right of the app's title band, lit only while open; the menu one glass panel of rows hanging from the band (Tasks, closed)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Band,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: false,
                    },
                )
            }),
        },
        Mock {
            name: "r468-a-band-tasks-open",
            what: "The three-dot menu designed in (R468), A: the dots a glyph at the right of the app's title band, lit only while open; the menu one glass panel of rows hanging from the band (Tasks, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Band,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r468-a-band-weather-open",
            what: "The three-dot menu designed in (R468), A: the dots a glyph at the right of the app's title band, lit only while open; the menu one glass panel of rows hanging from the band (Weather, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Band,
                        app: crate::menu_fit_mockups::App::Weather,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r468-b-bar-tasks-closed",
            what: "The three-dot menu designed in (R468), B: the dots beside the app's name in the top bar, the app's own screen untouched; the menu drops from the bar (Tasks, closed)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Bar,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: false,
                    },
                )
            }),
        },
        Mock {
            name: "r468-b-bar-tasks-open",
            what: "The three-dot menu designed in (R468), B: the dots beside the app's name in the top bar, the app's own screen untouched; the menu drops from the bar (Tasks, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Bar,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r468-b-bar-weather-open",
            what: "The three-dot menu designed in (R468), B: the dots beside the app's name in the top bar, the app's own screen untouched; the menu drops from the bar (Weather, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Bar,
                        app: crate::menu_fit_mockups::App::Weather,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r468-c-matched-tasks-closed",
            what: "The three-dot menu designed in (R468), C: the key clear glass the height of the app's first row (search, place), the dots in the text colour; the menu hangs under it (Tasks, closed)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Matched,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: false,
                    },
                )
            }),
        },
        Mock {
            name: "r468-c-matched-tasks-open",
            what: "The three-dot menu designed in (R468), C: the key clear glass the height of the app's first row (search, place), the dots in the text colour; the menu hangs under it (Tasks, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Matched,
                        app: crate::menu_fit_mockups::App::Tasks,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r468-c-matched-weather-open",
            what: "The three-dot menu designed in (R468), C: the key clear glass the height of the app's first row (search, place), the dots in the text colour; the menu hangs under it (Weather, open)",
            prepare: Box::new(|s| {
                open(
                    s,
                    crate::menu_fit_mockups::Fit {
                        way: crate::menu_fit_mockups::Way::Matched,
                        app: crate::menu_fit_mockups::App::Weather,
                        open: true,
                    },
                )
            }),
        },
        Mock {
            name: "r412-settings-page",
            what: "Every app's own Settings page, one layout: sections of rows, applied as changed (Contacts' shown)",
            prepare: Box::new(|s| open(s, crate::menu_mockups::AppSettings)),
        },
        Mock {
            name: "r411-alarm-pick",
            what: "An alert's ring and sound: chime once or ring as an alarm (soft, rising, until stopped), six synthesized tones",
            prepare: Box::new(|s| open(s, crate::menu_mockups::AlarmPick)),
        },
        Mock {
            name: "r411-alarm-ringing",
            what: "An alarm ringing over any screen: the time, what it is, STOP and three snoozes",
            prepare: Box::new(|s| open(s, crate::menu_mockups::AlarmRinging)),
        },
        // R401-R404 (question 7): the ways each row names. R401 and R404
        // as built (R412's menu reaches both); R402 and R403 the real apps
        // with the concept drawn over them (crate::pim_mockups says why).
        Mock {
            name: "r401-calendar-today-menu",
            what: "R401 as built: Calendar's Today tab, its three-dot menu open: Calendars (show or hide, import, export, online) is one tap from the screen the app opens on",
            prepare: Box::new(|s| {
                open(s, Calendar::new(&CALS, TODAY));
                tap_more(s);
            }),
        },
        Mock {
            name: "r402-tasks-repeat",
            what: "R402 as built: an opened task's REPEAT row under TIME, its value the task's rule (Never until one is picked)",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::List(None), b""));
                tap_at(s, crate::pim_mockups::TASK_ROW);
            }),
        },
        Mock {
            name: "r402-tasks-repeat-pick",
            what: "R402 as built: REPEAT... tapped: the five common patterns named from the task's day, Never, and Typed... for any phrase the add line reads",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::List(None), b""));
                tap_at(s, crate::pim_mockups::TASK_ROW);
                tap_at(s, crate::pim_mockups::REPEAT_ROW);
            }),
        },
        Mock {
            name: "r402-tasks-hint",
            what: "R402 as built: the add line's hint naming \"every\" (a repeat typed with the task)",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::List(None), b""));
            }),
        },
        Mock {
            name: "r403-notes-home-menu",
            what: "R403 as built: Notes' home menu with New note and Import a file (a text file from the card as a new note), then Settings and About",
            prepare: Box::new(|s| {
                let n = notes(s, rp_app_notes::View::Home);
                open(s, n);
                tap_more(s);
            }),
        },
        // R412 built: the kit's three-dot menu open in each app, drawn by
        // the apps themselves (the key tapped through the shell).
        Mock {
            name: "r412-built-contacts-menu",
            what: "Contacts with the kit's three-dot menu open: Import, Export everyone, Find doubles, Settings, About",
            prepare: Box::new(|s| {
                open(s, contacts(rp_app_contacts::View::List));
                tap_more(s);
            }),
        },
        Mock {
            name: "r412-built-calendar-menu",
            what: "Calendar's Agenda with the three-dot menu open: Calendars, Find, Time zone, Settings, About",
            prepare: Box::new(|s| {
                let mut c = Calendar::new(&CALS, TODAY);
                c.show(rp_app_calendar::View::Agenda);
                open(s, c);
                tap_more(s);
            }),
        },
        Mock {
            name: "r412-built-tasks-menu",
            what: "Tasks' home with the three-dot menu open: Lists, Find, Settings, About",
            prepare: Box::new(|s| {
                open(s, tasks(rp_app_tasks::View::Home, b""));
                tap_more(s);
            }),
        },
        Mock {
            name: "r412-built-notes-menu",
            what: "Notes' home with the three-dot menu open: Settings, About",
            prepare: Box::new(|s| {
                open(s, Notes::new(&[]));
                tap_more(s);
            }),
        },
        Mock {
            name: "r412-built-calculator-menu",
            what: "Calculator with the three-dot menu open: Settings, About",
            prepare: Box::new(|s| {
                open(s, Calculator::new(Mode::Basic, TODAY));
                tap_more(s);
            }),
        },
        Mock {
            name: "r412-built-contacts-settings",
            what: "Contacts' own Settings page (the kit's layout), reached by its menu",
            prepare: Box::new(|s| {
                open(s, contacts(rp_app_contacts::View::List));
                tap_more(s);
                let r = rp_app::menu::Menu::row(4, 4);
                tap_at(s, r);
            }),
        },
        // Design language version 3: the concept homes (design_v3.rs).
        Mock {
            name: "v3-calendar",
            what: "Version 3 concept, Calendar: today as a hero, the day's ribbon, next up with its countdown, the week's load",
            prepare: Box::new(|s| open(s, crate::design_v3::CalendarHome::default())),
        },
        Mock {
            name: "v3-tasks",
            what: "Version 3 concept, Tasks: the day's progress ring, three numbers, the lists as tiles",
            prepare: Box::new(|s| open(s, crate::design_v3::TasksHome::default())),
        },
        Mock {
            name: "v3-notes",
            what: "Version 3 concept, Notes: the pinned sheet with its handwriting, the rest as coloured paper",
            prepare: Box::new(|s| open(s, crate::design_v3::NotesHome::default())),
        },
        Mock {
            name: "v3-notes-pen",
            what: "Version 3 concept, Notes writing: the sheet and the pen palette (colour wells, stroke sizes, tools)",
            prepare: Box::new(|s| open(s, crate::design_v3::NotesPen::default())),
        },
        Mock {
            name: "v3-calculator",
            what: "Version 3 concept, Calculator: the glass display with its tape, gel keys",
            prepare: Box::new(|s| open(s, crate::design_v3::CalcHome)),
        },
        Mock {
            name: "v3-contacts",
            what: "Version 3 concept, Contacts: favourites as big glossy avatars, the last person spoken to, grouped cards",
            prepare: Box::new(|s| open(s, crate::design_v3::ContactsHome::default())),
        },
        // Today's calendar panel from the store, the tasks line on its top
        // line (the pick A of three, 2026-11-23, R374).
        Mock {
            name: "today-tasks",
            what: "Today's calendar panel from the store, the tasks line on the panel's top line, right of TODAY",
            prepare: Box::new(today_panel),
        },
        Mock {
            name: "app-calendar-home",
            what: "Calendar (the app itself): the day's board, from the store's records",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::Home, b""));
            }),
        },
        Mock {
            name: "v2-calendar-agenda",
            what: "Calendar: the agenda under the large title and the week strip, the forecast on each day",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::Agenda, b""));
            }),
        },
        Mock {
            name: "v2-calendar-day",
            what: "Calendar: Day, blocks sized to their length, overlaps side by side, the now line",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::Day, b""));
            }),
        },
        Mock {
            name: "v2-calendar-week",
            what: "Calendar: Week, seven columns of coloured blocks",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::Week, b""));
            }),
        },
        Mock {
            name: "v2-calendar-month",
            what: "Calendar: Month with coloured bars and the chosen day's list",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::Month, b""));
            }),
        },
        // Group E's motion (calendar-rule0.md): frames of the real code
        // for the pick of the looks.
        Mock {
            name: "e-strip-drag",
            what: "Week strip (the pick B): dragged left, the week arriving named on a glass chip",
            prepare: Box::new(|s| {
                sample_week(s);
                let mut c = calendar(View::Day, b"");
                c.mock_motion(-170, None, true);
                open(s, c);
            }),
        },
        Mock {
            name: "e-strip-back",
            what: "Week strip: dragged right into last year's last week, the chip naming both months",
            prepare: Box::new(|s| {
                sample_week(s);
                let mut c = calendar(View::Agenda, b"");
                c.mock_motion(250, None, true);
                open(s, c);
            }),
        },
    ]
    .into_iter()
    // The map page (contacts-rule0.md "Where they are"): Grace's address
    // on a map the relay's drawer made (`RP_PREVIEW_MAP=<file.rpml>`,
    // tools/maps/radar_layers.py at her place, zoom 10), coloured by the
    // shell's own path (prog_map.rs); without the file, the page waiting.
    .chain(std::iter::once(Mock {
        name: "e-map",
        what: "Map (the pick A): the map with the pin and the zoom keys over it, the address on glass under it",
        prepare: Box::new(map_page),
    }))
    .chain(vec![
        Mock {
            name: "v2-calendar-new",
            what: "Calendar: quick add, the understood words in the tint, the preview card",
            prepare: Box::new(|s| {
                sample_week(s);
                open(s, calendar(View::New, b"Dentist tue 3pm 1h"));
            }),
        },
        Mock {
            name: "v2-calendar-edit-rule",
            what: "Calendar: the editor with a repeat its chip says only in part, the whole rule in words beside REPEAT (R375)",
            prepare: Box::new(|s| {
                use rp_pim::repeat::{Every, Rule};
                use rp_pim::store::{Kind, tag};
                sample_week(s);
                if let Some(store) = s.pim() {
                    let at = rp_pim::date::start_of(TODAY) + 8 * 60 + 30;
                    let rule = Rule {
                        every: Every::Week,
                        n: 2,
                        days: 1 | 1 << 2 | 1 << 4,
                        until: Some(TODAY + 61),
                        after: false,
                    };
                    store
                        .put(
                            Kind::Appointment,
                            None,
                            &[
                                (tag::TITLE, b"Team standup"),
                                (tag::START, &at.to_le_bytes()),
                                (tag::MINUTES, &15u32.to_le_bytes()),
                                (tag::REPEAT, &rule.pack(TODAY).to_le_bytes()),
                            ],
                        )
                        .expect("the standup fits");
                }
                open(s, calendar(View::Agenda, b""));
                // The agenda drawn once (its rows are where it drew them),
                // then its row, the day's first, as a tap.
                s.frame(&mut Box::new(rp_draw::Frame::new()));
                s.input(rp_shell::Input::PenDown {
                    x: 240,
                    y: EDIT_TAP_Y,
                });
                s.input(rp_shell::Input::PenUp {
                    x: 240,
                    y: EDIT_TAP_Y,
                });
            }),
        },
        Mock {
            name: "r558-notice-a-slot",
            what: "R558, how a notice shows: As built: in the slot between the soft keys, over the orb and the soft keys' words (\"That picture can't be made a wallpaper\", on Today)",
            prepare: Box::new(|s| {
                s.set_notice_style(rp_shell::NoticeStyle::Slot);
                s.tell("That picture can't be made a wallpaper");
            }),
        },
        Mock {
            name: "r558-notice-b-toast",
            what: "R558, how a notice shows: A glass plate the width of its words just above the bar; the bar, its soft keys and the orb untouched (\"That picture can't be made a wallpaper\", on Today)",
            prepare: Box::new(|s| {
                s.set_notice_style(rp_shell::NoticeStyle::Toast);
                s.tell("That picture can't be made a wallpaper");
            }),
        },
        Mock {
            name: "r558-notice-c-bar",
            what: "R558, how a notice shows: The whole bar a glass plate for the notice's two seconds; the soft keys and the orb under it (\"That picture can't be made a wallpaper\", on Today)",
            prepare: Box::new(|s| {
                s.set_notice_style(rp_shell::NoticeStyle::Bar);
                s.tell("That picture can't be made a wallpaper");
            }),
        },
        Mock {
            name: "r566-calendar-delete-repeat",
            what: "R566: a repeat's Delete asked: Delete's own second tap, the row's two keys This day (leaves out only the day opened on) and All of them",
            prepare: Box::new(|s| {
                use rp_pim::repeat::{Every, Rule};
                use rp_pim::store::{Kind, tag};
                sample_week(s);
                if let Some(store) = s.pim() {
                    let at = rp_pim::date::start_of(TODAY) + 8 * 60 + 30;
                    let rule = Rule {
                        every: Every::Day,
                        n: 1,
                        days: 0,
                        until: None,
                        after: false,
                    };
                    store
                        .put(
                            Kind::Appointment,
                            None,
                            &[
                                (tag::TITLE, b"Team standup"),
                                (tag::START, &at.to_le_bytes()),
                                (tag::MINUTES, &15u32.to_le_bytes()),
                                (tag::REPEAT, &rule.pack(TODAY).to_le_bytes()),
                            ],
                        )
                        .expect("the standup fits");
                }
                open(s, calendar(View::Agenda, b""));
                s.frame(&mut Box::new(rp_draw::Frame::new()));
                s.input(rp_shell::Input::PenDown {
                    x: 240,
                    y: EDIT_TAP_Y,
                });
                s.input(rp_shell::Input::PenUp {
                    x: 240,
                    y: EDIT_TAP_Y,
                });
                // Down to the last row, then Delete (its first press asks).
                for _ in 0..9 {
                    s.input(rp_shell::Input::Key(rp_shell::Key::Down));
                }
                s.input(rp_shell::Input::Key(rp_shell::Key::Right));
            }),
        },
        Mock {
            name: "v2-calendar-calendars",
            what: "Calendar: the calendars, a Google one got through its private link and synced",
            prepare: Box::new(|s| calendar_synced(s, View::Calendars)),
        },
        Mock {
            name: "v2-calendar-synced",
            what: "Calendar: the agenda with the Google calendar's events in its own colour",
            prepare: Box::new(|s| calendar_synced(s, View::Agenda)),
        },
        Mock {
            name: "v2-contacts-list",
            what: "Contacts: favourites grid, avatars with initials, formatted numbers, the letter strip",
            prepare: Box::new(|s| {
                sample_people(s);
                open(s, contacts(rp_app_contacts::View::List));
            }),
        },
        Mock {
            name: "v2-contacts-card",
            what: "Contacts: the card with its action row and grouped details",
            prepare: Box::new(|s| {
                sample_people(s);
                open(s, contacts(rp_app_contacts::View::Card(0)));
            }),
        },
        Mock {
            name: "v2-contacts-several",
            what: "Contacts: several chosen at once (R692, design pick A): their pictures the check, Cancel and Delete with the count",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::List);
                c.preview_several(&[b"Dijkstra", b"Hopper"], false);
                open(s, c);
            }),
        },
        Mock {
            name: "v2-contacts-several-sure",
            what: "Contacts: two chosen, Delete pressed once: it asks once more",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::List);
                c.preview_several(&[b"Dijkstra", b"Hopper"], false);
                open(s, c);
                s.frame(&mut rp_draw::Frame::new());
                tap_at(s, rp_app::Rect::new(320, 600, 160, 40));
            }),
        },
        Mock {
            name: "v2-contacts-several-names",
            what: "Contacts, names only: two chosen, the check left of the name",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::List);
                c.preview_several(&[b"Dijkstra", b"Hopper"], true);
                open(s, c);
            }),
        },
        Mock {
            name: "v2-notes-several",
            what: "Notes, its Pinned tab: both chosen (R692), the check in the large sheet's corner and in the small one's PIN's place",
            prepare: Box::new(|s| {
                let n = notes(s, rp_app_notes::View::Home);
                open(s, n);
                tap_at(s, rp_app::Rect::new(140, 562, 88, 32));
                tap_more(s);
                tap_at(s, rp_app::menu::Menu::row(4, 3));
                tap_at(s, rp_app::Rect::new(40, 190, 40, 40));
                tap_at(s, rp_app::Rect::new(40, 345, 40, 40));
            }),
        },
        Mock {
            name: "v2-contacts-several-menu",
            what: "Contacts: the three-dot menu's Select several (R692)",
            prepare: Box::new(|s| {
                sample_people(s);
                open(s, contacts(rp_app_contacts::View::List));
                tap_more(s);
            }),
        },
        Mock {
            name: "v2-contacts-picture",
            what: "Contacts: a person's picture chosen from a grid of the card's and the PC's (R397 design A, as built), the third tried in the disc",
            prepare: Box::new(|s| {
                sample_people(s);
                open(s, crate::picture_mockups::RealGrid::new(0));
            }),
        },
        Mock {
            name: "v2-contacts-picture-down",
            what: "Contacts: the same grid scrolled (R478, the pick B): the rows cut at its edges fade, the bar beside it",
            prepare: Box::new(|s| {
                sample_people(s);
                open(s, crate::picture_mockups::RealGrid::new(54));
            }),
        },
        Mock {
            name: "v2-contacts-phone",
            what: "Contacts: the phone pad, the number formatted as typed",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::Mobile));
                c.typed(b"Mae", b"2065550", b"");
                open(s, c);
            }),
        },
        Mock {
            name: "v2-contacts-address",
            what: "Contacts: address suggestions while typing, capitals at each word",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::Street));
                c.typed(b"Mae", b"2065550142", b"410 Pi");
                c.set_places_from(include_bytes!(
                    "../../shell/weather/tests/data/photon-410-pi.json"
                ));
                open(s, c);
            }),
        },
        // Version 3, group A (2026-11-23): the records and files rows.
        Mock {
            name: "v3-contacts-card",
            what: "Contacts: the card with a job title, numbers and e-mails of their own labels, the birthday and the website, a page at a time",
            prepare: Box::new(|s| {
                sample_people_v3(s);
                open(s, contacts(rp_app_contacts::View::Card(1)));
            }),
        },
        Mock {
            name: "v3-contacts-editor-more",
            what: "Contacts: + Add under the phones and e-mails, each extra with its own label",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::Extra(0)));
                c.typed(b"Ada", b"2065550142", b"");
                c.typed_field(EditField::Home, b"2065550143");
                c.typed_extra(true, b"Cabin", b"3605550199");
                c.typed_extra(false, b"School", b"ada@school.example");
                open(s, c);
            }),
        },
        // R1128: the real page the choices of typing an accent are drawn on
        // (docs/design/mockups/accents-typing.png)
        Mock {
            name: "r1124-accents-page",
            what: "Contacts: a name being typed, for the accents on the keyboard",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::First));
                c.typed_field(EditField::First, b"Zo");
                open(s, c);
            }),
        },
        Mock {
            name: "v3-contacts-editor-label",
            what: "Contacts: an extra number's label typed, or picked from the strip over the keyboard",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::Label(0)));
                c.typed(b"Ada", b"2065550142", b"");
                c.typed_extra(true, b"Cab", b"3605550199");
                open(s, c);
            }),
        },
        Mock {
            name: "v3-contacts-editor-address",
            what: "Contacts: the address in its parts, the days typed the region's way, the website",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::Edit(EditField::Anniversary));
                c.typed(b"Ada", b"2065550142", b"12 St James Sq");
                for (f, t) in [
                    (EditField::City, &b"Seattle"[..]),
                    (EditField::Region, b"WA"),
                    (EditField::Postal, b"98101"),
                    (EditField::Birthday, b"12/10/1815"),
                ] {
                    c.typed_field(f, t);
                }
                c.typed_bad_day(EditField::Anniversary, b"02/30");
                open(s, c);
            }),
        },
        Mock {
            name: "v3-contacts-tools",
            what: "Contacts: import and export (vCard 3.0 or 4.0, the card or the PC) and the doubles found",
            prepare: Box::new(|s| {
                sample_people_v3(s);
                open(s, contacts(rp_app_contacts::View::Tools));
            }),
        },
        Mock {
            name: "v3-contacts-import",
            what: "Contacts: the .vcf files on the card and the PC, to import",
            prepare: Box::new(|s| {
                sample_people(s);
                let mut c = contacts(rp_app_contacts::View::List);
                c.ask_import();
                let cx = mock_ctx();
                let _ = rp_app::Program::card_ask(&mut c);
                rp_app::Program::net_answer(
                    &mut c,
                    true,
                    b"0|people.vcf\n1|From my old phone.vcf\n",
                    &cx,
                );
                let _ = rp_app::Program::net_ask(&mut c);
                rp_app::Program::net_answer(
                    &mut c,
                    true,
                    b"0|Outlook contacts.vcf\n1|Google contacts.vcf\n",
                    &cx,
                );
                open(s, c);
            }),
        },
        Mock {
            name: "v3-contacts-merge",
            what: "Contacts: a double offered as one: the two side by side, what they share, what the one card keeps",
            prepare: Box::new(|s| {
                sample_people_v3(s);
                open(s, contacts(rp_app_contacts::View::Merge));
            }),
        },
        Mock {
            name: "v3-calendar-calendars",
            what: "Calendar: the time zone's row (from the PC, or chosen) and Import / Export .ics",
            prepare: Box::new(|s| {
                sample_week(s);
                s.set_utc_offset(-480);
                open(s, calendar(View::Calendars, b""));
            }),
        },
        Mock {
            name: "v3-calendar-zones",
            what: "Calendar: the time zone chosen from every zone on Earth, by typing a city",
            prepare: Box::new(|s| {
                sample_week(s);
                s.set_utc_offset(-480);
                open(s, calendar(View::Zones, b""));
            }),
        },
        Mock {
            name: "v3-calendar-import",
            what: "Calendar: the .ics files on the card and the PC, to import into a calendar of their own",
            prepare: Box::new(|s| {
                sample_week(s);
                let mut c = calendar(View::Calendars, b"");
                let cx = mock_ctx();
                let k = rp_app_calendar::IMPORT_KEY_FOR_PREVIEW;
                let _ = rp_app::Program::event(
                    &mut c,
                    rp_app::Event::PenUp {
                        x: k.x + 20,
                        y: k.y + 20,
                    },
                    &cx,
                );
                let _ = rp_app::Program::card_ask(&mut c);
                rp_app::Program::net_answer(&mut c, true, b"0|Work.ics\n1|School year.ics\n", &cx);
                let _ = rp_app::Program::net_ask(&mut c);
                rp_app::Program::net_answer(&mut c, true, b"0|US holidays 2027.ics\n", &cx);
                open(s, c);
            }),
        },
        Mock {
            name: "v3-calendar-export",
            what: "Calendar: every appointment written as one .ics, to the card or the PC",
            prepare: Box::new(|s| {
                sample_week(s);
                let mut c = calendar(View::Calendars, b"");
                let cx = mock_ctx();
                let k = rp_app_calendar::EXPORT_KEY_FOR_PREVIEW;
                let _ = rp_app::Program::event(
                    &mut c,
                    rp_app::Event::PenUp {
                        x: k.x + 20,
                        y: k.y + 20,
                    },
                    &cx,
                );
                open(s, c);
            }),
        },
        Mock {
            name: "v2-tasks-home",
            what: "Tasks: smart tiles with counts over the coloured lists and their progress",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::Home, b""));
            }),
        },
        Mock {
            name: "v2-tasks-lists",
            what: "Tasks: the lists' own screen, each made, renamed, recoloured or deleted",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::Lists, b""));
            }),
        },
        Mock {
            name: "v2-tasks-today",
            what: "Tasks: Today, late first, round ticks in the list's colour, flags, subtasks",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(s, tasks(rp_app_tasks::View::List(None), b""));
            }),
        },
        Mock {
            name: "v2-tasks-time",
            what: "Tasks: a task's time typed to the minute (hour and minute fields, AM/PM, quick minutes)",
            prepare: Box::new(|s| {
                sample_tasks(s);
                let mut t = tasks(rp_app_tasks::View::List(None), b"");
                t.show_time_pad(Some(15 * 60 + 7), true);
                open(s, t);
            }),
        },
        Mock {
            name: "v2-tasks-time-24h",
            what: "Tasks: the time pad on the 24-hour clock (R383): the hour typed whole, no AM/PM",
            prepare: Box::new(|s| {
                sample_tasks(s);
                s.set_region(clock24());
                let mut t = tasks(rp_app_tasks::View::List(None), b"");
                t.show_time_pad(Some(15 * 60 + 7), false);
                open(s, t);
            }),
        },
        Mock {
            name: "v2-calendar-day-24h",
            what: "Calendar: Day on the 24-hour clock (R383): every time and the hour lines as 15:00",
            prepare: Box::new(|s| {
                sample_week(s);
                s.set_region(clock24());
                open(s, calendar(View::Day, b""));
            }),
        },
        Mock {
            name: "v2-calendar-agenda-24h",
            what: "Calendar: the agenda on the 24-hour clock, the next one's gauge as 12 over :30",
            prepare: Box::new(|s| {
                sample_week(s);
                s.set_region(clock24());
                open(s, calendar(View::Agenda, b""));
            }),
        },
        Mock {
            name: "v2-calendar-alert",
            what: "Calendar: an alert's lead as a number and its unit",
            prepare: Box::new(|s| {
                sample_week(s);
                let mut c = calendar(View::Agenda, b"");
                c.show_alert_pad(45);
                open(s, c);
            }),
        },
        Mock {
            name: "v2-tasks-add",
            what: "Tasks: the add line, the understood words in the tint",
            prepare: Box::new(|s| {
                sample_tasks(s);
                open(
                    s,
                    tasks(
                        rp_app_tasks::View::List(None),
                        b"Pay rent fri !1 every month #home",
                    ),
                );
            }),
        },
        Mock {
            name: "r471-notes-rest",
            what: "R471: Notes' home at rest after a drag: every sheet drawn, those past the search field or the tabs cut at them (2026-12-03)",
            prepare: Box::new(|s| notes_dragged(s, false)),
        },
        Mock {
            name: "v2-notes-home",
            what: "Notes: pinned first, cards in their colours with ink miniatures",
            prepare: Box::new(|s| {
                let n = notes(s, rp_app_notes::View::Home);
                open(s, n);
            }),
        },
        Mock {
            name: "v2-notes-note",
            what: "Notes: text, a checklist and handwriting in one note on ruled paper",
            prepare: Box::new(|s| {
                let n = notes(s, rp_app_notes::View::Note(0));
                open(s, n);
            }),
        },
        // Group D (2026-11-23): a note as blocks, in the three looks the
        // pick is from, and the ink tools.
        Mock {
            name: "v3-notes-blocks-a-open",
            what: "Notes blocks, look A (open sheet): ink, a paragraph, a checklist and a second ink block on one ruled sheet, the ink blocks unmarked like paper",
            prepare: Box::new(|s| {
                let n = block_note(s, 0, 0, None, None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-blocks-b-framed",
            what: "Notes blocks, look B (framed pads): each ink block a sunken pad of the paper a shade deeper",
            prepare: Box::new(|s| {
                let n = block_note(s, 1, 0, None, None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-blocks-c-margin",
            what: "Notes blocks, look C (margin marks): each ink block marked by a bar in the note's colour in the margin",
            prepare: Box::new(|s| {
                let n = block_note(s, 2, 0, None, None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-ink-marker",
            what: "Notes ink tools: the marker chosen, its see-through band over each colour well, an orange hue picked",
            prepare: Box::new(|s| {
                let n = block_note(s, 0, 1, None, None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-ink-eraser",
            what: "Notes ink tools: the stroke eraser part way along its path (its trail and the ring where it is)",
            prepare: Box::new(|s| {
                let n = block_note(s, 0, 2, None, None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-export",
            what: "Notes: Menu, Export: text, Markdown, SVG or PNG to RetroPane\\Notes on the card",
            prepare: Box::new(|s| {
                let n = block_note(s, 0, 0, Some(1), None);
                open(s, n);
            }),
        },
        Mock {
            name: "v3-notes-typing",
            what: "Notes: typing a paragraph, the caret at its end, word suggestions on the keyboard's strip",
            prepare: Box::new(|s| {
                let n = block_note(s, 0, 0, None, Some(1));
                open(s, n);
            }),
        },
        Mock {
            name: "v2-calc-basic",
            what: "Calculator: the tape, the sum with its answer live, memory keys, orange operators",
            prepare: Box::new(|s| {
                open(
                    s,
                    calc_typed(
                        Mode::Basic,
                        &[
                            b"1", b"2", b"5", b"0", b"x", b"1", b"2", b"=", b"/", b"5", b"2", b"=",
                            b"M+", b"+", b"1", b"5", b"%",
                        ],
                    ),
                )
            }),
        },
        Mock {
            name: "v2-calc-sci",
            what: "Calculator: the scientific keys",
            prepare: Box::new(|s| {
                open(
                    s,
                    calc_typed(
                        Mode::Scientific,
                        &[b"s(", b"3", b"0", b")", b"+", b"2", b"^", b"1", b"0"],
                    ),
                )
            }),
        },
        Mock {
            name: "v2-calc-money",
            what: "Calculator: money at the ECB's daily rates, kept for offline",
            prepare: Box::new(|s| {
                open(s, {
                    let mut c = calc_typed(Mode::Money, &[]);
                    c.set_rates_from(include_bytes!(
                        "../../shell/weather/tests/data/ecb-daily.xml"
                    ));
                    c.set_entry(b"120");
                    c
                })
            }),
        },
        Mock {
            name: "v2-calc-tip",
            what: "Calculator: tip and split",
            prepare: Box::new(|s| {
                open(s, {
                    let mut c = calc_typed(Mode::Tip, &[]);
                    c.set_entry(b"86.40");
                    c
                })
            }),
        },
        Mock {
            name: "v2-calc-dates",
            what: "Calculator: days between dates",
            prepare: Box::new(|s| {
                open(s, {
                    let mut c = calc_typed(Mode::Dates, &[]);
                    c.set_dates(TODAY, TODAY + 359);
                    c
                })
            }),
        },
    ])
    .collect()
}

#[cfg(test)]
mod settings_glass {
    /// R571 (run os-0011: Settings' list went by the 2D path 18 frames for
    /// "glass", the old Themes page dragged): One Settings' home, the
    /// Wallpaper page and App background keep every Aero panel's lit
    /// pieces in the 3D compose's slots at every D-pad scroll, sliders
    /// moved on the way. App background's 14 style cards took the 2D path
    /// 183 frames in run os-0012 (R592): the wide layout holds them.
    #[test]
    fn settings_pages_compose_with_their_glass_at_every_scroll() {
        use rp_app::Program;
        use rp_draw::Frame;
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        let cx = super::mock_ctx();
        let sys = rp_app::system::System {
            wallpapers: 10,
            ..rp_app::system::System::DEFAULT
        };
        for (page, want) in [
            (rp_app_settings::Page::Home, Ok(())),
            (rp_app_settings::Page::Wallpaper, Ok(())),
            (rp_app_settings::Page::Background, Ok(())),
        ] {
            let mut s = Box::new(rp_app_settings::Settings::at(19_723, sys, page));
            let mut f = Box::new(Frame::new());
            let mut last = None;
            for k in 0..40 {
                f.clear();
                s.draw(&mut f, &cx);
                let (win, offset) = f.moving().expect("a list");
                let area = area_of(win).expect("an area");
                let mut out = [Piece::default(); LITS];
                let got = lit_pieces(&f, area, &mut out).map(drop);
                if want.is_ok() {
                    assert_eq!(got, want, "{page:?} at scroll {offset} (step {k})");
                } else if got.is_err() {
                    return assert_eq!(got, want);
                }
                if last == Some(offset) && k > 10 {
                    break;
                }
                last = Some(offset);
                s.event(rp_app::Event::Key(rp_app::Key::Down), &cx);
            }
            assert!(want.is_ok(), "{page:?}: the known refusal went away");
        }
    }
}

#[cfg(test)]
mod pages_glass {
    /// R571 (emu-happy 2026-12-07: the ring's System page went by the 2D
    /// path for "glass", its 14 Aero panels past the 10 the 3D compose's
    /// lit slots hold): every ring page keeps its glass in the compose at
    /// every D-pad scroll (System slimmed to its status keys and All
    /// settings by One Settings, R586).
    #[test]
    fn every_ring_page_composes_with_its_glass_at_every_scroll() {
        use rp_app::Program;
        use rp_draw::Frame;
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        let cx = super::mock_ctx();
        for page in 0..7u8 {
            let mut p = Box::new(rp_app_home::Pages::opened(
                rp_app::system::System::DEFAULT,
                rp_app::INTENT_PAGE + page,
            ));
            let mut f = Box::new(Frame::new());
            for k in 0..30 {
                f.clear();
                p.draw(&mut f, &cx);
                let Some((win, off)) = f.moving() else {
                    break;
                };
                let area = area_of(win).expect("an area");
                let mut out = [Piece::default(); LITS];
                assert!(
                    lit_pieces(&f, area, &mut out).is_ok(),
                    "page {page} at scroll {off} (step {k})"
                );
                p.event(rp_app::Event::Key(rp_app::Key::Down), &cx);
            }
        }
    }
}

#[cfg(test)]
mod music_app_glass {
    /// R756: every tab of the full-screen Music app keeps its glass in the
    /// 3D compose at every D-pad scroll, with a library of 120 songs (the
    /// lists, the letter rail, the mini player, the foot tabs).
    #[test]
    fn every_music_app_tab_composes_with_its_glass_at_every_scroll() {
        use rp_app::Program;
        use rp_draw::Frame;
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        let cx = super::mock_ctx();
        let mut lib = std::vec::Vec::new();
        for k in 0..120u32 {
            let letter = char::from(b'A' + (k % 26) as u8);
            lib.extend_from_slice(
                std::format!(
                    "{k}|{letter} song {k}|Artist {}|Album {}|{}|{}\n",
                    k % 7,
                    k % 11,
                    k / 11 + 1,
                    100 + k
                )
                .as_bytes(),
            );
        }
        let player = b"P 3 40 200 13579bdf 1 1 220\nQ 3 00010203040506070809\n";
        for tab in rp_app_home::music_app_tabs() {
            let mut p = Box::new(rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT));
            p.show_music_app(tab, &lib, player);
            let mut f = Box::new(Frame::new());
            let mut steps = 0;
            for k in 0..80 {
                f.clear();
                p.draw(&mut f, &cx);
                assert!(!f.overflowed(), "{tab:?}: the frame overflowed (step {k})");
                let Some((win, off)) = f.moving() else {
                    break;
                };
                steps += 1;
                let area = area_of(win).expect("an area");
                let mut out = [Piece::default(); LITS];
                assert!(
                    lit_pieces(&f, area, &mut out).is_ok(),
                    "{tab:?} at scroll {off} (step {k})"
                );
                p.event(rp_app::Event::Key(rp_app::Key::Down), &cx);
            }
            // the lists scrolled (Now Playing fits its screen)
            assert!(steps > 0, "{tab:?}: no moving list");
            std::eprintln!("{tab:?}: {steps} steps");
        }
    }
}

#[cfg(test)]
mod wireless_glass {
    /// R702 (kit os-0018, 2026-12-11: Wireless scrolled at 8-20 fps, its
    /// list by the 2D path for "glass", reason 9, 1,463 rows drawn a
    /// frame): both of Wireless's pages keep every Aero card's lit pieces
    /// in the 3D compose's slots at every scroll.
    #[test]
    fn wireless_composes_with_its_glass_at_every_scroll() {
        use rp_app::Program;
        use rp_draw::{Cmd, Frame};
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        let cx = super::mock_ctx();
        for bt in [false, true] {
            let mut w = Box::new(super::hero_sample(rp_app_wireless::Hero::Gauge, bt));
            let mut f = Box::new(Frame::new());
            let mut last = None;
            for k in 0..60 {
                f.clear();
                w.draw(&mut f, &cx);
                let Some((win, off)) = f.moving() else {
                    panic!("bt {bt}: no moving list (step {k})");
                };
                let area = area_of(win).expect("an area");
                let mut out = [Piece::default(); LITS];
                if lit_pieces(&f, area, &mut out).is_err() {
                    // say which: a card cut by the sides, the count, or
                    // something plain over the glass
                    let mut inside = false;
                    let mut why = std::vec::Vec::new();
                    for c in f.cmds() {
                        match *c {
                            Cmd::Moving { .. } if !inside => inside = true,
                            Cmd::Moving { .. } | Cmd::Clip { .. } if inside => break,
                            Cmd::Panel { r, art, .. }
                                if inside && !r.intersect(&area).is_empty() =>
                            {
                                if !art.frost {
                                    why.push(std::format!("plain panel {r:?}"));
                                } else if r.x < area.x || r.right() > area.right() {
                                    why.push(std::format!("card past the sides {r:?} of {area:?}"));
                                }
                            }
                            Cmd::Fill { r, color }
                                if inside
                                    && color >> 24 != 0xFF
                                    && !rp_draw::on_glass(&f, c, r) =>
                            {
                                why.push(std::format!(
                                    "see-through fill off the glass {r:?} {color:08x}"
                                ));
                            }
                            Cmd::HGradient { r, left, right }
                                if inside
                                    && (left & right) >> 24 != 0xFF
                                    && !rp_draw::on_glass(&f, c, r) =>
                            {
                                why.push(std::format!("see-through gradient off the glass {r:?}"));
                            }
                            _ => {}
                        }
                    }
                    panic!("bt {bt} at scroll {off} (step {k}): {why:?}");
                }
                if last == Some(off) && k > 10 {
                    break;
                }
                last = Some(off);
                w.event(rp_app::Event::Key(rp_app::Key::Down), &cx);
            }
        }
    }

    /// The same through the shell's whole frame while the pen drags the
    /// list, the Bluetooth page holding the run's search results (kit
    /// os-0018's scroll was a drag just after a search).
    #[test]
    fn wireless_composes_while_the_pen_drags_it() {
        use rp_app_wireless::{Dev, Kind};
        use rp_draw::{Cmd, Frame};
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        for bt in [false, true] {
            let mut s = Box::new(rp_shell::Shell::new(
                rp_today::shell_fonts(),
                crate::emu::today_icons(),
                true,
            ));
            let mut w = super::hero_sample(rp_app_wireless::Hero::Gauge, bt);
            for (n, k) in [
                (&b"A50"[..], Kind::Headset),
                (b"Pixoo-Max", Kind::Headset),
                (b"DAL-9067", Kind::Other),
                (b"Pixoo", Kind::Other),
                (b"", Kind::Mouse),
            ] {
                w.found(Dev::new(n, k, false, false, None));
            }
            super::open(&mut s, w);
            for k in 0..40 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.input(rp_shell::Input::PenDown { x: 240, y: 560 });
            let mut bad = std::vec::Vec::new();
            for k in 1..=40u16 {
                s.tick(2_000 + u32::from(k) * 16);
                s.input(rp_shell::Input::PenMove {
                    x: 240,
                    y: 560 - k * 9,
                });
                let mut f = Box::new(Frame::new());
                s.frame(&mut f);
                let Some((win, off)) = f.moving() else {
                    continue;
                };
                let Some(area) = area_of(win) else { continue };
                let mut out = [Piece::default(); LITS];
                if lit_pieces(&f, area, &mut out).is_err() {
                    let mut inside = false;
                    let mut why = std::vec::Vec::new();
                    let mut n = 0;
                    for c in f.cmds() {
                        match *c {
                            Cmd::Moving { .. } if !inside => inside = true,
                            Cmd::Moving { .. } | Cmd::Clip { .. } if inside => break,
                            Cmd::Panel { r, art, .. }
                                if inside && !r.intersect(&area).is_empty() =>
                            {
                                n += 1;
                                if !art.frost {
                                    why.push(std::format!("plain panel {r:?}"));
                                } else if r.x < area.x || r.right() > area.right() {
                                    why.push(std::format!("card past the sides {r:?} of {area:?}"));
                                }
                            }
                            Cmd::Fill { r, color }
                                if inside
                                    && color >> 24 != 0xFF
                                    && !rp_draw::on_glass(&f, c, r) =>
                            {
                                why.push(std::format!(
                                    "see-through fill off the glass {r:?} {color:08x}"
                                ));
                            }
                            Cmd::HGradient { r, left, right }
                                if inside
                                    && (left & right) >> 24 != 0xFF
                                    && !rp_draw::on_glass(&f, c, r) =>
                            {
                                why.push(std::format!("see-through gradient off the glass {r:?}"));
                            }
                            _ => {}
                        }
                    }
                    bad.push(std::format!(
                        "bt {bt} drag step {k} at {off}: {n} cards, {why:?}"
                    ));
                }
            }
            assert!(bad.is_empty(), "{bad:#?}");
        }
    }

    /// R757: kit os-0026's Bluetooth page scrolled at 12-17 fps by the 2D
    /// path (its log: `Covered` and `Glass`). Every state the redesign drew
    /// (devices found, a pairing in place, a pairing failed on its row, the
    /// hero under the lists), the radio's steps under way, while the pen
    /// drags it: every frame the 3D core's whole check takes.
    #[test]
    fn the_bluetooth_page_composes_in_every_state() {
        use rp_app::radio::Ask;
        use rp_app_wireless::{Dev, Kind, PairResult};
        use rp_draw::Frame;
        use rp_graphics::compose::{LITS, Piece, area_of, eligible, lit_pieces};
        let mut bad = std::vec::Vec::new();
        for state in ["found", "pairing", "failed"] {
            let mut s = Box::new(rp_shell::Shell::new(
                rp_today::shell_fonts(),
                crate::emu::today_icons(),
                true,
            ));
            let mut w = super::hero_sample(rp_app_wireless::Hero::Gauge, true);
            for (n, k) in [
                (&b"A50"[..], Kind::Headset),
                (b"Pixoo-Max", Kind::Headset),
                (b"DAL-9067", Kind::Other),
                (b"Pixoo", Kind::Other),
                (b"", Kind::Mouse),
            ] {
                w.found(Dev::new(n, k, false, false, None));
            }
            if state != "found" {
                let i = (0..16u8)
                    .find(|&i| w.dev(i).is_some_and(|d| d.name() == b"A50"))
                    .expect("the A50 listed");
                w.start_pairing(i);
                if state == "failed" {
                    w.pair_result(PairResult::TimedOut);
                }
            }
            // the window's backdrop picture, as the image gives it
            s.use_backdrops(true);
            super::open(&mut s, w);
            // the radio's step under way, as the run had it
            s.radio_asked(if state == "found" {
                Ask::Search
            } else {
                Ask::Pair {
                    id: 0,
                    pin: rp_app::radio::Hidden([0; rp_app::radio::PIN]),
                    len: 0,
                }
            });
            for k in 0..40 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.input(rp_shell::Input::PenDown { x: 240, y: 560 });
            for k in 1..=40u16 {
                s.tick(2_000 + u32::from(k) * 16);
                s.input(rp_shell::Input::PenMove {
                    x: 240,
                    y: 560 - k * 9,
                });
                let mut f = Box::new(Frame::new());
                s.frame(&mut f);
                if f.moving().is_none() {
                    continue;
                }
                match eligible(&f) {
                    Err(why) => bad.push(std::format!("{state} step {k}: {why:?}")),
                    Ok((win, _, _)) => {
                        let area = area_of(win).expect("an area");
                        let mut out = [Piece::default(); LITS];
                        if lit_pieces(&f, area, &mut out).is_err() {
                            bad.push(std::format!("{state} step {k}: Glass"));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[cfg(test)]
mod every_list_glass {
    use rp_draw::{Cmd, Frame, NO_CLIP};

    /// The list edges of `f` a row is cut on with no fade over them
    /// (2026-12-16): what is drawn past the window by more than a few rows
    /// of air, and, at rest, the card cut where the window ends on its last
    /// whole row. And a list on a panel of its own, whose edges would fade
    /// to the page behind that panel.
    fn hard_edges(f: &Frame) -> std::vec::Vec<std::string::String> {
        let mut bad = std::vec::Vec::new();
        let Some((win, _)) = f.moving() else {
            return bad;
        };
        let fade = |top: bool| {
            f.cmds().any(|c| match *c {
                Cmd::Fade { r, up, .. } => {
                    let outer = if up {
                        r.y == win.y
                    } else {
                        r.bottom() == win.bottom() || r.y == win.bottom()
                    };
                    up == top && outer
                }
                _ => false,
            })
        };
        let mut at = 0;
        let mut clip = NO_CLIP;
        for c in f.cmds() {
            match *c {
                Cmd::Moving { .. } if at == 0 => at = 1,
                Cmd::Clip { .. } | Cmd::Moving { .. } if at == 1 => break,
                Cmd::Clip { r } => clip = r,
                Cmd::Panel { r, .. } if at == 0 && r.intersect(&clip).intersect(&win) == win => {
                    bad.push(std::format!("a list {win:?} on a panel {r:?}"));
                }
                // glass, its first rows only its rim
                Cmd::Panel { r, cut, .. } if at == 1 => {
                    let top = i32::from(r.y) - i32::from(cut);
                    let shown = !r.intersect(&win).is_empty();
                    if shown && top + 8 < i32::from(win.y) && !fade(true) {
                        bad.push(std::format!("top edge {win:?} cuts {r:?}"));
                    }
                    if shown && r.bottom() > win.bottom() + 8 && !fade(false) {
                        bad.push(std::format!("bottom edge {win:?} cuts {r:?}"));
                    }
                }
                _ => {}
            }
        }
        bad
    }

    /// The hard edges found in every screen as [`hard_edges`] names them,
    /// the first of each.
    fn note(seen: &mut std::vec::Vec<std::string::String>, name: &str, when: &str, f: &Frame) {
        // (File Explorer's list on one sheet of glass is the look picked,
        // D, 2026-12-28, one of three drawn again for R1491: a row cut at
        // its edge fades by as much of it as shows, `List::close_rows`, and
        // a row whole there has nothing to fade)
        let sheet = name.starts_with("files-app");
        if let Some(b) = hard_edges(f)
            .iter()
            .find(|b| !(sheet && b.starts_with("a list ")))
            && !seen.iter().any(|s| s.starts_with(name))
        {
            seen.push(std::format!("{name} {when}: {b}"));
        }
    }

    /// R702's class (kit os-0018: app lists scrolled at 8-20 fps by the 2D
    /// path; Wireless's for its gels on glass): every preview screen with
    /// a moving list keeps its glass in the 3D compose's pieces while the
    /// pen drags it.
    #[test]
    fn every_app_list_composes_while_the_pen_drags_it() {
        use rp_graphics::compose::{LITS, Piece, area_of, lit_pieces};
        let mut bad = std::vec::Vec::new();
        let mut hard = std::vec::Vec::new();
        let mut seen = 0;
        // (decoded once: for each screen, the two checks took 32 minutes)
        let icons = crate::emu::today_icons();
        for m in super::mocks() {
            let mut s = Box::new(rp_shell::Shell::new(rp_today::shell_fonts(), icons, true));
            (m.prepare)(&mut s);
            for k in 0..30 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.redraw_all();
            let mut still = Box::new(Frame::new());
            s.frame(&mut still);
            note(&mut hard, m.name, "at rest", &still);
            s.input(rp_shell::Input::PenDown { x: 240, y: 520 });
            let mut failed = 0;
            let mut frames = 0;
            let mut first = std::string::String::new();
            let (mut from, mut moved) = (None, false);
            for k in 1..=30u16 {
                s.tick(2_000 + u32::from(k) * 16);
                s.input(rp_shell::Input::PenMove {
                    x: 240,
                    y: 520 - k * 8,
                });
                let mut f = Box::new(Frame::new());
                s.frame(&mut f);
                let Some((win, at)) = f.moving() else {
                    continue;
                };
                let Some(area) = area_of(win) else { continue };
                // (the press's own frame, before the list moves, is no drag's)
                moved |= *from.get_or_insert(at) != at;
                if !moved {
                    continue;
                }
                frames += 1;
                note(&mut hard, m.name, "dragged", &f);
                let mut out = [Piece::default(); LITS];
                if lit_pieces(&f, area, &mut out).is_err() {
                    if failed == 0 {
                        first = super::why_glass(&f, area);
                    }
                    failed += 1;
                }
            }
            s.input(rp_shell::Input::PenUp { x: 240, y: 280 });
            if frames > 0 && moved {
                seen += 1;
            }
            if failed > 0 && moved {
                bad.push(std::format!(
                    "{}: {failed} of {frames} drag frames: {first}",
                    m.name
                ));
            }
        }
        assert!(seen > 20, "only {seen} screens had a moving list");
        assert!(
            hard.is_empty(),
            "{} screens with a hard edge:\n{}",
            hard.len(),
            hard.join("\n")
        );
        assert!(
            bad.is_empty(),
            "{} screens by the 2D path:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }
}

/// Why a frame's list glass refuses the 3D compose, said for a test.
#[cfg(test)]
fn why_glass(f: &rp_draw::Frame, area: rp_draw::Rect) -> std::string::String {
    use rp_graphics::compose::{LITS, Piece, lit_pieces_why};
    let mut out = [Piece::default(); LITS];
    std::format!("{:?} in {area:?}", lit_pieces_why(f, area, &mut out))
}

#[cfg(test)]
mod title_lines {
    /// R663's class (2026-12-11, the community's photo again): the line
    /// each screen draws under its large title, read from the drawn frame
    /// (the source scan missed a fixed line carried in a variable, Tasks'
    /// "Tap the circle when it's done").
    pub fn lines() -> std::collections::BTreeMap<std::string::String, std::string::String> {
        use rp_draw::{Cmd, Frame};
        let mut seen = std::collections::BTreeMap::new();
        rp_app::kit::set_plain(true);
        // (decoded once: for each screen, the two checks took 32 minutes)
        let icons = crate::emu::today_icons();
        for m in super::mocks() {
            // (shown only when the test fails: which screen it was at)
            println!("{}", m.name);
            let mut s = Box::new(rp_shell::Shell::new(rp_today::shell_fonts(), icons, true));
            (m.prepare)(&mut s);
            rp_app::kit::set_plain(true);
            for k in 0..30 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            for c in f.cmds() {
                if let Cmd::Text {
                    x, baseline, text, ..
                } = *c
                    && baseline == rp_app::kit::BAND_TOP + 64
                    && x == rp_app::MARGIN
                {
                    // (the fonts' bytes aren't UTF-8: 0x80, the dot between two
                    // words was lost to a lossy reading, and no line with it
                    // could be told apart)
                    let said = f.text_of(text);
                    let t = std::str::from_utf8(said).map_or_else(
                        |_| said.iter().map(|&b| char::from(b)).collect(),
                        std::string::String::from,
                    );
                    seen.entry(t).or_insert_with(|| m.name.to_string());
                }
            }
        }
        seen
    }

    /// Lines under titles that carry no number but are live: a state, a
    /// mode chosen, a date, a place, nothing due. Each reviewed (Claude's
    /// call); a line not here and with no digit is taken for a tagline
    /// and fails.
    const LIVE: &[&str] = &[
        "Basic",
        "Scientific",
        "Units",
        "Money",
        "Tip and split",
        "Dates",
        "Nothing today",
        "On Home, Bluetooth on",
        "on Home",
        "Half-Life, not played yet",
        "Half-Life, played a while ago",
        "None on your cards yet",
        "Monday, January 1",
        "Dentist, Thursday 10:30 AM",
        "Seattle \u{b7} updated 12:00 PM",
        "Seattle \u{b7} rain from noon to 5 PM",
        // the day page: the place and that day's own weather (R476);
        // the dot is the fonts' own code
        "Seattle \u{80} heavy rain",
        "Seattle \u{80} partly cloudy",
        // a station's state on Music's Now (as a song's "Playing 3 of 12")
        "Connecting",
        "Playing live",
        "Paused",
        "Stopped",
        // the lyrics page's: its song's album and artist (R1062)
        "Blue Hour - Northwind",
        // LegacySync's, before any PC was met (R940)
        "No PC yet",
        // the VPN's state on Wireless (R1145): off, by which PC, or why not
        "VPN off",
        "VPN on, through DESKTOP-PC",
        "VPN stopped, DESKTOP-PC not found",
        "VPN stopped, internet is blocked",
        // Games: the game shown large, and when it was played
        "Pocket Doom, played today",
        // File Explorer's: what its keyboard is up for, and the place
        // shown when that card is out
        "A name for the new folder",
        "CF Card",
    ];
    /// The old sheets' "before" mock-ups, drawn by the mock-up itself (not
    /// shipped): R586's Settings places, the Classic switch's sheet and the
    /// VPN's three layouts.
    const SHEETS: [&str; 6] = [
        "r586-",
        "classic-s0",
        "r412-settings-page",
        "r412-built",
        "v2-",
        "r1145-",
    ];

    #[test]
    fn no_screen_has_a_tagline_under_its_title() {
        let bad: std::vec::Vec<_> = lines()
            .into_iter()
            .filter(|(t, at)| {
                !t.is_empty()
                    && !t.bytes().any(|b| b.is_ascii_digit())
                    && !LIVE.contains(&t.as_str())
                    && !SHEETS.iter().any(|s| at.starts_with(s))
            })
            .collect();
        assert!(bad.is_empty(), "taglines under titles (R663): {bad:?}");
    }
}

#[cfg(test)]
mod layout {
    //! R705 (the photos, kit os-0018): every preview screen's drawn frame
    //! read for a line through words, words over words, and words past
    //! the card or button they sit on.
    use rp_draw::{Cmd, Frame, Rect};

    #[derive(Clone, Debug)]
    struct Run {
        at: usize,
        ink: (i32, i32, i32, i32),
        pen: (i32, i32),
        text: std::string::String,
    }

    fn inside(r: &Rect, x: i32, y: i32) -> bool {
        x >= i32::from(r.x)
            && x < i32::from(r.right())
            && y >= i32::from(r.y)
            && y < i32::from(r.bottom())
    }

    /// What's wrong on one frame, each said once.
    pub fn faults(f: &Frame) -> std::vec::Vec<std::string::String> {
        let full = Rect::new(0, 0, 480, 640);
        let mut clip = full;
        let mut runs: std::vec::Vec<Run> = std::vec::Vec::new();
        let mut lines: std::vec::Vec<(usize, Rect)> = std::vec::Vec::new();
        let mut panels: std::vec::Vec<Rect> = std::vec::Vec::new();
        // what hides what was drawn before it: a panel (glass is frosted,
        // a gel opaque) or an opaque fill, in draw order
        let mut covers: std::vec::Vec<(usize, (i32, i32, i32, i32))> = std::vec::Vec::new();
        let span = |r: Rect| {
            (
                i32::from(r.x),
                i32::from(r.right()),
                i32::from(r.y),
                i32::from(r.bottom()),
            )
        };
        for (at, c) in f.cmds().enumerate() {
            match *c {
                Cmd::Clip { r } => clip = r.intersect(&full),
                Cmd::Text {
                    x,
                    baseline,
                    font,
                    text,
                    ..
                } => {
                    let bytes = f.text_of(text);
                    let Some((l, r, t, b)) = font.ink(bytes) else {
                        continue;
                    };
                    let (px, py) = (i32::from(x), i32::from(baseline));
                    let ink = (px + l, px + r, py + t, py + b);
                    // wholly clipped away: not drawn
                    let c = (
                        i32::from(clip.x),
                        i32::from(clip.right()),
                        i32::from(clip.y),
                        i32::from(clip.bottom()),
                    );
                    if ink.1 <= c.0 || ink.0 >= c.1 || ink.3 <= c.2 || ink.2 >= c.3 {
                        continue;
                    }
                    runs.push(Run {
                        at,
                        ink,
                        pen: (px, py),
                        text: std::string::String::from_utf8_lossy(bytes).into_owned(),
                    });
                }
                Cmd::Fill { r, .. } if (r.h <= 2 && r.w >= 8) || (r.w <= 2 && r.h >= 8) => {
                    let r = r.intersect(&clip);
                    if !r.is_empty() {
                        lines.push((at, r));
                    }
                }
                Cmd::Fill { r, color } if color >> 24 == 255 => {
                    let r = r.intersect(&clip);
                    if !r.is_empty() {
                        covers.push((at, span(r)));
                    }
                }
                Cmd::Panel { r, .. } => {
                    let r = r.intersect(&clip);
                    if !r.is_empty() {
                        panels.push(r);
                        covers.push((at, span(r)));
                    }
                }
                _ => {}
            }
        }
        // the box (l, r, t, b) drawn at `a` is hidden where something drawn
        // after it, up to `b`, covers it
        let hidden = |a: usize, b: usize, o: (i32, i32, i32, i32)| {
            covers.iter().any(|&(k, c)| {
                k > a && k <= b && c.0 <= o.0 && c.1 >= o.1 && c.2 <= o.2 && c.3 >= o.3
            })
        };
        let mut out = std::vec::Vec::new();
        for t in &runs {
            let (l, r, top, b) = t.ink;
            // a line through the words (not an underline at their foot)
            for &(at, ln) in &lines {
                let (lx0, lx1, ly0, ly1) = (
                    i32::from(ln.x),
                    i32::from(ln.right()),
                    i32::from(ln.y),
                    i32::from(ln.bottom()),
                );
                let o = (lx0.max(l), lx1.min(r), ly0, ly1);
                let gone = if at < t.at {
                    hidden(at, t.at, o)
                } else {
                    hidden(t.at, at, (l, r, top, b))
                };
                if lx0 < r - 1 && lx1 > l + 1 && ly0 > top + 1 && ly1 < b - 1 && !gone {
                    out.push(std::format!("a line {ln:?} through {:?}", t.text));
                }
            }
            // past the card or button it sits on: the smallest panel
            // holding its pen
            if let Some(p) = panels
                .iter()
                .filter(|p| inside(p, t.pen.0 + 1, t.pen.1 - 2))
                .min_by_key(|p| u32::from(p.w) * u32::from(p.h))
                && (l < i32::from(p.x) - 1 || r > i32::from(p.right()) + 1)
            {
                out.push(std::format!(
                    "{:?} past its box {p:?} (ink {l}..{r})",
                    t.text
                ));
            }
        }
        // words over words (a shadow under its own words is one run)
        for (i, a) in runs.iter().enumerate() {
            for bb in &runs[i + 1..] {
                if a.text == bb.text
                    && (a.pen.0 - bb.pen.0).abs() <= 2
                    && (a.pen.1 - bb.pen.1).abs() <= 2
                {
                    continue;
                }
                let ox = a.ink.1.min(bb.ink.1) - a.ink.0.max(bb.ink.0);
                let oy = a.ink.3.min(bb.ink.3) - a.ink.2.max(bb.ink.2);
                let o = (
                    a.ink.0.max(bb.ink.0),
                    a.ink.1.min(bb.ink.1),
                    a.ink.2.max(bb.ink.2),
                    a.ink.3.min(bb.ink.3),
                );
                if ox > 2 && oy > 2 && !hidden(a.at.min(bb.at), a.at.max(bb.at), o) {
                    out.push(std::format!("{:?} over {:?}", a.text, bb.text));
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    #[test]
    #[ignore]
    fn list_layout_faults() {
        let mut n = 0;
        for m in super::mocks() {
            let mut s = Box::new(rp_shell::Shell::new(
                rp_today::shell_fonts(),
                crate::emu::today_icons(),
                true,
            ));
            (m.prepare)(&mut s);
            rp_app::kit::set_plain(true);
            for k in 0..30 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            for e in faults(&f) {
                n += 1;
                std::println!("FAULT {}: {e}", m.name);
            }
        }
        std::println!("FAULTS {n}");
    }
}

/// R784's lock mock-ups (the morning sheet, rule 5: how it looks is the
/// user's): Windows Mobile 5's lock asks a PIN after the device sits unused
/// and shows its Owner Information at power-on. Three ways, drawn with the
/// kit the apps use (so the build can match them): `A` the clock face's
/// time over the PIN pad, the if found line at its foot; `B` a glass sheet
/// over the wallpaper, the initials over the pad; `C` Windows Mobile's
/// owner card on top, the pad under it. Two digits typed.
struct LockMock(u8);

impl LockMock {
    const NAME: &'static [u8] = b"Jordan Lee";
    const PHONE: &'static [u8] = b"(555) 010-4477";

    /// The pad: 1-9, then a blank, 0 and DEL; its top and key height.
    fn pad(f: &mut rp_draw::Frame, cx: &rp_app::Ctx, x: u16, top: u16, w: u16, kh: u16) {
        use rp_app::kit;
        let kw = (w - 16) / 3;
        let keys: [&[u8]; 12] = [
            b"1", b"2", b"3", b"4", b"5", b"6", b"7", b"8", b"9", b"", b"0", b"DEL",
        ];
        for (k, word) in keys.iter().enumerate() {
            if word.is_empty() {
                continue;
            }
            let r = rp_draw::Rect::new(
                x + (k % 3) as u16 * (kw + 8),
                top + (k / 3) as u16 * (kh + 8),
                kw,
                kh,
            );
            kit::key(f, cx, r, kit::KeyState::Rest);
            let font = if word.len() == 1 {
                cx.fonts.num
            } else {
                cx.fonts.label
            };
            let y = r.y + r.h / 2 + if word.len() == 1 { 13 } else { 6 };
            kit::centred(f, r, y, font, kit::TEXT, word);
        }
    }

    /// Four places for the PIN, `typed` of them filled, centred on `y`.
    fn dots(f: &mut rp_draw::Frame, cx: &rp_app::Ctx, y: u16, typed: usize) {
        use rp_app::kit;
        let x0 = 240 - (4 * 28 - 12) / 2;
        for k in 0..4u16 {
            let fill = if usize::from(k) < typed {
                kit::FOCUS
            } else {
                kit::track(cx)
            };
            let pic = cx.pics.and_then(|p| kit::disc(p, 16, fill, None));
            kit::dot(f, pic, x0 + k * 28, y);
        }
    }
}

impl rp_app::Program for LockMock {
    fn title(&self) -> &'static str {
        "Locked"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }

    fn over_wallpaper(&self) -> bool {
        self.0 == b'B'
    }

    fn draw(&mut self, f: &mut rp_draw::Frame, cx: &rp_app::Ctx) {
        use rp_app::kit;
        use rp_draw::Rect;
        match self.0 {
            b'A' => {
                kit::centred(
                    f,
                    Rect::new(0, 40, 480, 120),
                    140,
                    cx.fonts.big,
                    kit::TEXT,
                    b"12:00",
                );
                kit::centred(
                    f,
                    Rect::new(0, 150, 480, 40),
                    182,
                    cx.fonts.ui,
                    kit::DIM,
                    b"Monday, January 1",
                );
                kit::centred(
                    f,
                    Rect::new(0, 200, 480, 30),
                    226,
                    cx.fonts.label,
                    kit::DIM,
                    b"ENTER PIN",
                );
                Self::dots(f, cx, 238, 2);
                Self::pad(f, cx, 40, 278, 400, 62);
                kit::centred(
                    f,
                    Rect::new(0, 560, 480, 40),
                    586,
                    cx.fonts.ui,
                    kit::DIM,
                    b"If found: Jordan Lee, (555) 010-4477",
                );
            }
            b'B' => {
                let sheet = Rect::new(32, 70, 416, 500);
                kit::panel(f, cx, sheet);
                let ini = kit::initials(Self::NAME);
                if let Some(d) = cx.pics.and_then(|p| {
                    kit::gloss_disc(p, 64, kit::person_disc(cx, kit::colour_of(b"blue")))
                }) {
                    kit::dot(f, Some(d), 240 - 32, 92);
                }
                kit::centred(
                    f,
                    Rect::new(208, 92, 64, 64),
                    134,
                    cx.fonts.title,
                    kit::person_ink(cx),
                    ini.get(),
                );
                kit::centred(f, sheet, 186, cx.fonts.title, kit::TEXT, Self::NAME);
                kit::centred(
                    f,
                    sheet,
                    214,
                    cx.fonts.ui,
                    kit::DIM,
                    b"Enter your PIN to unlock",
                );
                Self::dots(f, cx, 230, 2);
                Self::pad(f, cx, 56, 268, 368, 64);
            }
            _ => {
                let card = Rect::new(16, 64, 448, 176);
                kit::card(f, cx, card, b"OWNER", kit::DIM);
                kit::text(
                    f,
                    card.x + 16,
                    card.y + 62,
                    cx.fonts.title,
                    kit::TEXT,
                    Self::NAME,
                );
                kit::text(
                    f,
                    card.x + 16,
                    card.y + 94,
                    cx.fonts.ui,
                    kit::DIM,
                    b"Northwind Studio",
                );
                kit::text(
                    f,
                    card.x + 16,
                    card.y + 124,
                    cx.fonts.ui,
                    kit::TEXT,
                    Self::PHONE,
                );
                kit::text(
                    f,
                    card.x + 16,
                    card.y + 152,
                    cx.fonts.ui,
                    kit::TEXT,
                    b"jordan@northwind.example",
                );
                kit::centred(
                    f,
                    Rect::new(0, 250, 480, 30),
                    274,
                    cx.fonts.label,
                    kit::DIM,
                    b"ENTER PIN",
                );
                Self::dots(f, cx, 286, 2);
                Self::pad(f, cx, 40, 316, 400, 52);
            }
        }
    }

    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// R804's rows, by the OS's own notes.
fn bt_rows(opened: bool) -> rp_app_wireless::Wireless {
    use rp_app::radio::{Kind, Note};
    let mut w = rp_app_wireless::Wireless::new(rp_app_wireless::Layout::Tabs, false, true);
    w.show_tab(rp_app_wireless::Radio::Bluetooth);
    let mut note = |id: u8, n: &[u8], kind, paired, connected| {
        let mut name = [0; 32];
        name[..n.len()].copy_from_slice(n);
        w.radio_note(Note::Found {
            id,
            name,
            len: n.len() as u8,
            kind,
            paired,
            connected,
        });
    };
    note(0x80, b"A50", Kind::Headset, true, true);
    note(0x81, b"Wireless Controller", Kind::Controller, true, true);
    note(0, b"Pixoo-Max", Kind::Headset, false, false);
    w.radio_note(Note::SearchDone);
    if opened {
        w.open_dev(0);
    }
    w
}

#[cfg(test)]
mod row_cost {
    use rp_app_music::music_app::Tab;
    use rp_draw::Frame;

    type Prepare = Box<dyn Fn(&mut rp_shell::Shell)>;

    /// The lists a person drags: Music's five with a full library, and the
    /// mock-ups' longest.
    fn lists() -> Vec<(String, Prepare)> {
        use std::fmt::Write as _;
        let mut lib = String::new();
        for i in 0..120 {
            let _ = writeln!(
                lib,
                "{i}|Song title number {i}|Artist {}|Album {}|{}|214",
                i % 30,
                i % 40,
                i % 12 + 1
            );
        }
        let mut all: Vec<(String, Prepare)> = Vec::new();
        for (name, tab) in [
            ("songs", Tab::Songs),
            ("albums", Tab::Albums),
            ("artists", Tab::Artists),
            ("genres", Tab::Genres),
            ("lists", Tab::Lists),
        ] {
            let lib = lib.clone();
            all.push((
                name.into(),
                Box::new(move |s| {
                    let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
                    p.show_music_app(
                        tab,
                        lib.as_bytes(),
                        b"P 0 61 214 1 1 1 220\nQ 0 0001020304050607\n",
                    );
                    super::open(s, p);
                }),
            ));
        }
        for m in super::mocks() {
            let long = [
                "settings", "contacts", "calendar", "tasks", "notes", "files",
            ];
            if m.name == "music-playlists-group"
                || !m.name.ends_with("-dark") && long.iter().any(|l| m.name.starts_with(l))
            {
                all.push((m.name.into(), m.prepare));
            }
        }
        all
    }

    /// A list dragged up 470 rows, 12 a frame: its last frame, and the
    /// content rows the compose drew that it held already with other keys.
    fn dragged(prepare: &Prepare) -> (Box<Frame>, u32, u32) {
        let mut s = Box::new(rp_shell::Shell::new(
            rp_today::shell_fonts(),
            crate::emu::today_icons(),
            true,
        ));
        prepare(&mut s);
        for k in 0..30 {
            s.tick(1_000 + k * 20);
            s.frame(&mut Frame::new());
        }
        s.input(rp_shell::Input::PenDown { x: 240, y: 560 });
        let mut held = std::collections::HashMap::<i32, (u16, u64)>::new();
        let (mut new, mut again) = (0, 0);
        let mut f = Box::new(Frame::new());
        for k in 1..=40u16 {
            s.tick(2_000 + u32::from(k) * 16);
            s.input(rp_shell::Input::PenMove {
                x: 240,
                y: 560 - k * 12,
            });
            f = Box::new(Frame::new());
            s.frame(&mut f);
            let Some((win, off)) = f.moving() else {
                continue;
            };
            let mut w = std::vec![0u32; 2 * usize::from(win.h)];
            let _ = rp_draw::changes::content_keys(&f, off, &mut w);
            for (i, q) in w.chunks(2).enumerate() {
                let key = u64::from(q[1]) << 32 | u64::from(q[0]);
                // (the frame the press or the drag's start changed the rows
                // in is not the drag's)
                match held.insert(off + i as i32, (k, key)) {
                    Some((_, old)) if old == key => {}
                    Some(_) if k > 4 => again += 1,
                    None if k > 4 => new += 1,
                    _ => {}
                }
            }
        }
        (f, new, again)
    }

    /// R813: a drag draws the rows that come in and no row twice (the 3D
    /// compose keeps the rest). Music's Songs drew its whole window again
    /// every frame, 16-22 fps on the X51v, once its long panel's top had
    /// gone past the screen's.
    #[test]
    fn a_drag_draws_no_row_twice() {
        let (mut seen, mut bad) = (0, Vec::new());
        for (name, prepare) in lists() {
            let (_, new, again) = dragged(&prepare);
            seen += u32::from(new > 100);
            // (one is the last row of a heading's box, under its letters:
            // the page leaves the heading out a row before the box ends)
            if again > 1 {
                bad.push(format!("{name}: {new} rows new, {again} drawn again"));
            }
        }
        assert!(seen >= 5, "only {seen} lists moved");
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// How many of a still list's rows the press and a drag's first moves
    /// change, list by list.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_press_changes() {
        for (name, prepare) in lists() {
            let mut s = Box::new(rp_shell::Shell::new(
                rp_today::shell_fonts(),
                crate::emu::today_icons(),
                true,
            ));
            prepare(&mut s);
            for k in 0..30 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            let mut held = std::collections::HashMap::<i32, u64>::new();
            let mut said = String::new();
            for k in 0..=8u16 {
                s.tick(2_000 + u32::from(k) * 16);
                match k {
                    0 => {}
                    1 => {
                        s.input(rp_shell::Input::PenDown { x: 240, y: 520 });
                    }
                    _ => {
                        s.input(rp_shell::Input::PenMove {
                            x: 240,
                            y: 520 - (k - 1) * 10,
                        });
                    }
                }
                let mut f = Box::new(Frame::new());
                s.frame(&mut f);
                let Some((win, off)) = f.moving() else {
                    said += " -";
                    continue;
                };
                let mut w = std::vec![0u32; 2 * usize::from(win.h)];
                let _ = rp_draw::changes::content_keys(&f, off, &mut w);
                let mut cold = 0;
                for (i, q) in w.chunks(2).enumerate() {
                    let key = u64::from(q[1]) << 32 | u64::from(q[0]);
                    cold += u32::from(held.insert(off + i as i32, key) != Some(key));
                }
                said += &format!(" {cold}/{}@{off}", win.h);
            }
            eprintln!("{name}:{said}");
        }
    }

    /// What 16 new rows cost the CPU renderer on this PC, list by list.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_strip_costs() {
        use rp_gfx::{
            Rect,
            layer::{Layer, PlaneFormat},
            render::CpuRenderer,
        };
        for (name, prepare) in lists() {
            let (f, new, again) = dragged(&prepare);
            let Some((win, _)) = f.moving() else {
                continue;
            };
            let mut buf = std::vec![0u32; 512 * 16];
            let mut total = 0;
            let n = u32::from(win.h) / 16;
            for i in 0..n {
                let y0 = u32::from(win.y) + i * 16;
                total += (0..40)
                    .map(|_| {
                        let l = Layer::new(&mut buf, 512, 16, 512).unwrap().at_row(y0);
                        let mut none: [u8; 0] = [];
                        let mut cpu = CpuRenderer::new(l, &mut none, 0, PlaneFormat::Argb8888);
                        let t = std::time::Instant::now();
                        cpu.draw_moving(&f, Rect::new(0, y0, 512, 16));
                        t.elapsed().as_nanos()
                    })
                    .min()
                    .unwrap_or(0);
            }
            std::println!(
                "{name}: {new} rows new, {again} again; {} cmds; a strip {} ns",
                f.cmds().count(),
                total / u128::from(n.max(1))
            );
        }
    }
}
