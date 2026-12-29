//! Screens for the picks of 2026-12-25, each the shell's own page with the
//! proposal in place: the station's gauges on Weather's Now (R157), the
//! Start button's picked mark in Modern and Classic (R127) and the streets
//! on Contacts' map (R477).

use rp_shell::{Input, Shell};
use rp_weather::settings::Appearance;

use crate::app_mockups::Mock;

/// Weather's Now, as a tap on Today's weather opens it, the preview
/// station live.
fn now(s: &mut Shell) {
    s.set_station_from_tempest(crate::emu::PREVIEW_STATION);
    // (the weather hero's middle)
    let (x, y) = (240, 150);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenUp { x, y });
    s.settle();
}

/// Weather's day page on day `k`, with the picked picture's numbers.
fn day(s: &mut Shell, k: u8, hours: bool) {
    use rp_weather::dayhours::{DayHours, Reader};
    s.give_pics(crate::emu::preview_pics());
    s.set_time(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 2,
        day: 9,
        month: 12,
    });
    let mut f = *s.forecast();
    for (i, d) in f.days.iter_mut().enumerate() {
        d.weekday = (2 + i as u8) % 7;
    }
    // Thursday as drawn: 61 and 48 degrees, rain, 80%.
    let d = &mut f.days[1];
    (d.high, d.low, d.sky.wmo, d.precip) = (161, 89, 63, 80);
    s.set_forecast(f);
    if hours {
        let (lat, lon) = s.place_at();
        let (mut r, mut h) = (Reader::START, DayHours::EMPTY);
        r.begin(lat, lon, &mut h);
        r.feed(
            include_bytes!("../../shell/weather/tests/data/open-meteo-days-made.json"),
            &mut h,
        );
        assert!(r.end(&mut h), "the made answer reads");
        s.day_hours(Some(&h));
    }
    s.show_day(k);
    s.settle();
}

fn both(
    out: &mut Vec<Mock>,
    name: &str,
    what: &'static str,
    f: impl Fn(&mut Shell, bool) + Copy + 'static,
) {
    for (tail, look) in [("", Appearance::Light), ("-dark", Appearance::Dark)] {
        out.push(Mock {
            name: Box::leak(format!("{name}{tail}").into_boxed_str()),
            what,
            prepare: Box::new(move |s| {
                s.set_appearance(look);
                f(s, tail == "-dark");
            }),
        });
    }
}

pub fn mocks() -> Vec<Mock> {
    let mut all = Vec::new();
    both(
        &mut all,
        "r157-gauges",
        "R157: the station's gauges on Now",
        |s, _| now(s),
    );
    both(
        &mut all,
        "r127-modern",
        "R127: the Start mark, Modern",
        |_, _| {},
    );
    both(
        &mut all,
        "r127-classic",
        "R127: the Start mark, Classic",
        |s, dark| {
            crate::classic_mockups::built_desk(s, dark, "", &[]);
        },
    );
    // R476's page as built, beside the picked picture (`r476-day-a-strip`).
    both(
        &mut all,
        "day-page",
        "R476, the pick A: a day's page, Thursday",
        |s, _| day(s, 1, true),
    );
    both(
        &mut all,
        "day-page-far",
        "R476: the last day but one",
        |s, _| day(s, 8, true),
    );
    both(
        &mut all,
        "day-page-no-hours",
        "R476: before any hours have come",
        |s, _| day(s, 1, false),
    );
    for (name, what, var, streets) in [
        (
            "r477-now",
            "R477: the map at its closest today",
            "RP_PREVIEW_MAP",
            None,
        ),
        (
            "r477-streets",
            "R477, A: streets as you look (`RP_PREVIEW_STREETS=<file.rpml>`)",
            "RP_PREVIEW_STREETS",
            Some(rp_app_contacts::map::Area::None),
        ),
        (
            "r477-keep",
            "R477, B: and a key that keeps the area",
            "RP_PREVIEW_STREETS",
            Some(rp_app_contacts::map::Area::Free),
        ),
        (
            "r477-keeping",
            "R477, B: the area being kept",
            "RP_PREVIEW_STREETS",
            Some(rp_app_contacts::map::Area::Part(41, 97)),
        ),
    ] {
        both(&mut all, name, what, move |s, _| {
            crate::app_mockups::map_page_of(s, var, streets);
        });
    }
    both(
        &mut all,
        "r856-headset",
        "R856: a connected headset that takes no music, said after 3 seconds",
        |s, _| {
            let mut name = [0u8; 32];
            name[..9].copy_from_slice(b"Astro A50");
            s.radio_note(rp_app::radio::Note::Found {
                id: 1,
                name,
                len: 9,
                kind: rp_app::radio::Kind::Headset,
                paired: true,
                connected: true,
            });
            s.headset_silent(true);
        },
    );
    for (name, settings) in [("stand-in", false), ("stand-in-settings", true)] {
        both(
            &mut all,
            name,
            "MET Norway chosen and not reached: Open-Meteo's, and said",
            move |s, _| {
                now(s);
                s.choose_forecast(rp_weather::settings::Provider::MetNo);
                while let Some(q) = s.next_ask() {
                    let open = q.line().starts_with(b"RPNET OPENMETEO");
                    s.net_answer(
                        open,
                        if open {
                            include_bytes!("../../shell/weather/tests/data/open-meteo-seattle.json")
                        } else {
                            b""
                        },
                    );
                }
                if settings {
                    // The band's three dots, then its menu's Settings.
                    let r = rp_app::menu::Menu::row(3, 3);
                    for (x, y) in [(438, 66), (r.x + r.w / 2, r.y + r.h / 2)] {
                        s.input(Input::PenDown { x, y });
                        s.input(Input::PenUp { x, y });
                        s.settle();
                    }
                }
            },
        );
    }
    // R1228: the page itself, held by the words' check (no rain in yet).
    let radar = |s: &mut Shell| {
        now(s);
        let (x, y) = (420, 576);
        s.input(Input::PenDown { x, y });
        s.input(Input::PenUp { x, y });
        s.settle();
    };
    both(
        &mut all,
        "radar-page",
        "The radar page, before its rain is in",
        move |s, _| radar(s),
    );
    if let Some(f) = std::env::var_os("RP_PREVIEW_RPRN") {
        let f: &std::ffi::OsStr = Box::leak(f.into_boxed_os_str());
        both(
            &mut all,
            "r159-radar",
            "R159: the radar page with `RP_PREVIEW_RPRN`'s rain",
            move |s, _| {
                crate::emu::set_preview_rain(std::fs::read(f).ok());
                radar(s);
            },
        );
    }
    all
}
