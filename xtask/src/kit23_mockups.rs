//! Kit 23's looks for the user to decide, each from the real page: rendered
//! once as it is and once with the change in, into files of the same names.

use rp_app::Ctx;
use rp_app::kit::{self, KeyState, TEXT};
use rp_draw::{Cmd, Frame, Rect};

use crate::app_mockups::{Mock, mock_ctx, open, open_music};

/// Home's page `page` with the games of both cards answered.
fn games(s: &mut rp_shell::Shell, picker: bool) {
    let mut p = rp_app_home::Pages::opened(rp_app::system::System::DEFAULT, rp_app::INTENT_PAGE);
    if picker {
        p.with_picker();
    }
    answer(&mut p);
    open(s, p);
}

/// The card's answers to the Games page: seven programs, no icons.
fn answer(p: &mut rp_app_home::Pages) {
    use rp_app::Program as _;
    const HIS: [(&str, u8); 7] = [
        ("Pocket Doom", 0),
        ("Pocket Doom 2", 0),
        ("HereticGLES", 0),
        ("Quake 3", 1),
        ("thps2", 0),
        ("cod2", 0),
        ("vpgles", 1),
    ];
    let cx = mock_ctx();
    for _ in 0..200 {
        p.draw(&mut Box::new(Frame::new()), &cx);
        let Some(a) = p.card_ask() else { return };
        let mut said = String::new();
        if a.what == b"CARDGAMES" {
            said = format!("0 {} 1\n", HIS.len());
            for (n, (title, card)) in HIS.iter().enumerate() {
                said += &format!("{:08x} {card} {title}|GAME.EXE\n", 0x1000 + n);
            }
        }
        p.net_answer(!said.is_empty(), said.as_bytes(), &cx);
    }
}

/// The open apps, the front one's picture not in yet: a plain card as now,
/// or its name and icon on the glass.
fn stack(f: &mut Frame, cx: &Ctx) {
    use rp_shell::switcher::FRONT;
    f.push(Cmd::Fill {
        r: Rect::new(0, 36, 480, 564),
        color: kit::keep(if cx.look.light {
            0xFFC8_CEDC
        } else {
            0xFF04_060A
        }),
    });
    let apps: [(&str, &[u8], u32); 3] = [
        ("Notes", b"Notes", 0xFF7B_69FF),
        ("Contacts", b"Contacts", 0xFF2D_AEE6),
        ("Calendar", b"Calendar", 0xFF3A_51FF),
    ];
    for (k, (icon, name, color)) in apps.into_iter().enumerate() {
        let back = (2 - k) as f32;
        let w = FRONT.0 - 30.0 * back;
        let r = Rect::new(
            ((480.0 - w) / 2.0) as u16,
            (FRONT.2 - 28.0 * back) as u16,
            w as u16,
            (w * 564.0 / 480.0) as u16,
        );
        if k == 2 {
            let g = Rect::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8);
            kit::key(f, cx, g, KeyState::On);
        }
        let after = std::env::var("RP_K23_AFTER").unwrap_or_default();
        if after.is_empty() {
            f.push(Cmd::Fill {
                r,
                color: kit::keep(color),
            });
            continue;
        }
        f.push(Cmd::Fill {
            r,
            color: kit::keep(if cx.look.light {
                0xFF9F_B6CE
            } else {
                0xFF2A_3A50
            }),
        });
        kit::panel(f, cx, r);
        if after == "B" {
            // its title at the top, as its own page has it
            crate::classic_mockups::icon(f, icon, 32, r.x + 12, r.y + 10);
            kit::text(f, r.x + 54, r.y + 33, cx.fonts.ui, TEXT, name);
            for (at, h) in [(54, 96), (160, 130)] {
                let p = Rect::new(r.x + 14, r.y + at, r.w - 28, h);
                if p.bottom() + 10 < r.bottom() {
                    kit::panel(f, cx, p);
                }
            }
            continue;
        }
        crate::classic_mockups::icon(f, icon, 64, r.x + (r.w - 64) / 2, r.y + r.h / 2 - 62);
        kit::centred(f, r, r.y + r.h / 2 + 40, cx.fonts.title, TEXT, name);
    }
}

/// Every page, light and dark.
pub fn mocks() -> Vec<Mock> {
    const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n";
    const PLAYER: &[u8] = b"P 1 61 188 1 1 1 220\nQ 0 000102\n";
    type Prep = fn(&mut rp_shell::Shell);
    let pages: [(&str, Prep); 9] = [
        ("k23-add-game", |s| games(s, true)),
        ("k23-games", |s| games(s, false)),
        ("k23-contacts", |s| {
            open(s, crate::app_mockups::contacts(rp_app_contacts::View::List));
        }),
        ("k23-calculator", |s| {
            open(
                s,
                rp_app_calculator::Calculator::new(rp_app_calculator::Mode::Basic, 20_000),
            );
        }),
        ("k23-music-settings", |s| {
            let mut p = rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT);
            p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
            p.show_settings();
            open_music(s, p);
        }),
        ("k23-empty-window", |s| {
            use rp_app::{Program as _, system::System};
            let mut p = rp_app_home::Pages::opened(System::DEFAULT, rp_app::INTENT_EMPTY);
            answer(&mut p);
            assert!(!p.title().is_empty());
            open(s, p);
        }),
        ("k23-open-apps", |s| s.preview_home(Some(stack))),
        ("k23-weather-settings", |s| {
            s.open_place(rp_app::system::Place::WeatherSettings);
        }),
        // (two places kept: the page at its fullest)
        ("k23-weather-settings-two", |s| {
            use rp_weather::{Name, settings, store};
            let mut w = settings::Settings {
                appearance: s.appearance(),
                sky_keeps: true,
                ..settings::Settings::DEFAULT
            };
            let mut other = w.place();
            other.name = Name::new("Portland");
            assert!(w.add_place(other));
            s.settings_from_card(&store::encode(&w));
            s.open_place(rp_app::system::Place::WeatherSettings);
        }),
    ];
    let mut all = Vec::new();
    for (tail, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (name, prep) in pages {
            all.push(Mock {
                name: Box::leak(format!("{name}{tail}").into_boxed_str()),
                what: "Kit 23: a look for the owner to decide, from the real page",
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    prep(s);
                }),
            });
        }
    }
    all
}
