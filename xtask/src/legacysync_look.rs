//! LegacySync's app held to the pictures the pick was (R940): the app itself
//! and the mock-up drawn by the same shell and 2D engine, both looks, every
//! pixel compared; and the app's pictures made by the mock-up's own
//! painters.

use rp_app_legacysync::LegacySync;
use rp_draw::Frame;
use rp_shell::Shell;
use rp_weather::settings::Appearance;

use crate::readcheck::Engine;
use crate::sync_mockups::{Layout, Sync, away, there};

/// `P` opened in a shell of its own: the frame it stands at.
fn frame<P: rp_app::Program + 'static>(look: Appearance, p: impl FnOnce(i32) -> P) -> Box<Frame> {
    let pics = crate::emu::preview_pics();
    let mut s = Box::new(Shell::new(
        rp_today::shell_fonts(),
        crate::emu::today_icons(),
        true,
    ));
    rp_today::keep_graph(&mut s, pics, &mut None);
    s.use_backdrops(true);
    let day = s.today_days();
    crate::app_mockups::open(&mut s, p(day));
    s.set_appearance(look);
    rp_app::kit::set_plain(true);
    for k in 0..30 {
        s.tick(1_000 + k * 20);
        s.frame(&mut Frame::new());
    }
    s.redraw_all();
    let mut f = Box::new(Frame::new());
    s.frame(&mut f);
    f
}

/// The most a color may be off: one step of the screen's 16 bits (the app's
/// pictures are kept at what the screen shows).
const STEP: u32 = 9;

/// The rows and columns where `a` and `b` differ, and how many pixels do.
fn off(a: &[u32], b: &[u32]) -> Option<(usize, [usize; 4])> {
    let (mut n, mut at) = (0, [usize::MAX, usize::MAX, 0, 0]);
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        if [16, 8, 0]
            .iter()
            .any(|s| (a >> s & 255).abs_diff(b >> s & 255) > STEP)
        {
            let (x, y) = (i % 480, i / 480);
            n += 1;
            at = [at[0].min(x), at[1].min(y), at[2].max(x), at[3].max(y)];
        }
    }
    (n > 0).then_some((n, at))
}

/// The app and the picture in both looks: what differs, by name.
fn compare<A, B>(what: &str, app: impl Fn(i32) -> A, picture: impl Fn() -> B, bad: &mut Vec<String>)
where
    A: rp_app::Program + 'static,
    B: rp_app::Program + 'static,
{
    for look in [Appearance::Light, Appearance::Dark] {
        let mut e = Engine::over(0xFF20_3040);
        // (each drawn before the next takes its pictures' slots)
        let want = e.screen(&frame(look, |_| picture()));
        let got = e.screen(&frame(look, &app));
        assert!(want.iter().any(|p| *p != want[0]), "a page is drawn");
        // (`RP_LOOK=<folder>`: both kept there to look at, raw ARGB)
        if let Some(to) = std::env::var_os("RP_LOOK").map(std::path::PathBuf::from) {
            for (side, px) in [("picture", &want), ("app", &got)] {
                let raw: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
                std::fs::write(to.join(format!("{what} {look:?} {side}.raw")), raw).unwrap();
            }
        }
        if let Some(d) = off(&want, &got) {
            bad.push(format!("{what}, {look:?}: {d:?}"));
        }
    }
}

#[test]
fn the_app_is_the_picked_picture() {
    let mut bad = Vec::new();
    compare(
        "the PC there",
        |day| LegacySync::told(there(day)),
        || Sync::new(Layout::Link, true),
        &mut bad,
    );
    compare(
        "the PC away",
        |day| LegacySync::told(away(day)),
        || Sync::new(Layout::Link, false),
        &mut bad,
    );
    assert!(bad.is_empty(), "not the picture: {bad:#?}");
}

/// The app's pictures are the mock-ups' own; `RP_BAKE=1` writes them.
#[test]
fn legacysyncs_pictures_are_the_mock_ups_own() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../apps/legacysync/data/art.bin"
    );
    let made = crate::sync_mockups::art();
    if std::env::var_os("RP_BAKE").is_some() {
        std::fs::write(file, &made).unwrap();
        println!("{} bytes", made.len());
    }
    assert!(
        std::fs::read(file).unwrap() == made,
        "bake it again: RP_BAKE=1"
    );
}
