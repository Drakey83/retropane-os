//! The ring's Videos card as built (R1111, the pick C2, 2026-12-25): the
//! real page drawn by the real card code, fed what the player answers.
//! `RP_PREVIEW_PHOTOS` holds the films' pictures (`f<k>.rgb`, 480 x 270);
//! without them each is a plain color. `RP_PREVIEW_WALL` picks the wallpaper
//! (`ui_preview`).

use rp_app::{Ctx, Event, Frame, NetAsk, Program, Reply};

use crate::app_mockups::Mock;

const STILL: (usize, usize) = (480, 270);
/// How many there are in all, as in the picked mock-up.
const ALL: usize = 14;
/// Name, seconds, seconds seen.
const FILMS: [(&str, u32, u32); 7] = [
    ("Morning Light", 6440, 3920),
    ("Orbit", 5525, 1385),
    ("Glacier Lake", 3520, 0),
    ("Joshua Tree", 1452, 912),
    ("Twin Lake", 6693, 0),
    ("Electric Peak", 768, 0),
    ("The Old Oak", 7450, 0),
];

/// Pictures of one color, the hardest for the words on and round them: very
/// dark, very bright, gray, and strong ones. `first` from [`FILMS`]' length
/// on is one of these, on every film.
const FLAT: [(&str, [u32; 3]); 7] = [
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("gray", [128, 128, 128]),
    ("red", [255, 0, 0]),
    ("green", [0, 255, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
];

/// Film `k`'s picture (`flat` instead of it) as a frame of the 2700G's: its
/// own size, luma then chroma at half each way.
fn frame(k: usize, flat: Option<[u32; 3]>) -> (rp_player::largepic::Shot, Vec<u8>) {
    let read = std::env::var_os("RP_PREVIEW_PHOTOS")
        .and_then(|d| std::fs::read(std::path::Path::new(&d).join(format!("f{k}.rgb"))).ok())
        .filter(|b| b.len() == STILL.0 * STILL.1 * 3);
    let px = |x: usize, y: usize| -> [f32; 3] {
        let (x, y) = (x.min(STILL.0 - 1), y.min(STILL.1 - 1));
        let i = (y * STILL.0 + x) * 3;
        match (&read, flat) {
            (_, Some(c)) => c.map(|v| v as f32),
            (Some(b), _) => [b[i], b[i + 1], b[i + 2]].map(f32::from),
            _ => [
                [200., 60., 40.],
                [40., 90., 200.],
                [60., 160., 80.],
                [150.; 3],
            ][k % 4],
        }
    };
    let (stride, rows) = (512, 272);
    let mut m = vec![128u8; stride * rows * 3 / 2];
    for y in 0..rows {
        for x in 0..STILL.0 {
            let [r, g, b] = px(x, y);
            m[y * stride + x] = (16.5 + 0.257 * r + 0.504 * g + 0.098 * b) as u8;
            if x % 2 == 0 && y % 2 == 0 {
                let c = rows * stride + y / 2 * stride + x / 2;
                m[c] = (128.5 - 0.148 * r - 0.291 * g + 0.439 * b) as u8;
                m[c + stride / 2] = (128.5 + 0.439 * r - 0.368 * g - 0.071 * b) as u8;
            }
        }
    }
    let shot = rp_player::largepic::Shot {
        at: 0,
        stride,
        rows,
        size: (STILL.0 as u16, STILL.1 as u16),
        turn: rp_player::largepic::Turn::Upright,
    };
    (shot, m)
}

/// Film `k`'s small picture, made by the player's own code.
fn small(k: usize, flat: Option<[u32; 3]>) -> Vec<u8> {
    let (s, m) = frame(k, flat);
    let mut out = vec![0; rp_player::films::PICTURE_BYTES];
    rp_player::film::small_picture(
        &mut |at, to| to.copy_from_slice(&m[at..at + to.len()]),
        (0, s.stride, s.rows),
        s.size,
        &mut out,
    );
    out
}

/// Strip `n` of the large one, by the player's own too.
fn strip(k: usize, flat: Option<[u32; 3]>, n: u16) -> Vec<u8> {
    let (s, m) = frame(k, flat);
    let mut out = vec![0; rp_player::largepic::STRIP_BYTES];
    rp_player::largepic::strip(
        &mut |at, to| to.copy_from_slice(&m[at..at + to.len()]),
        &s,
        n,
        &mut out,
    );
    out
}

/// The app's idea of the kept picture is the player's.
#[test]
fn the_card_and_the_player_agree_on_the_large_picture() {
    let r = rp_app_home::FILM_LARGE;
    assert_eq!((r.w, r.h), rp_player::largepic::LARGE);
    assert_eq!(rp_app_home::FILM_STRIP, rp_player::largepic::ROWS);
}

/// The page with the player beside it, film `first` seen last.
struct Page {
    app: rp_app_home::Pages,
    first: usize,
    flat: Option<[u32; 3]>,
    given: bool,
    /// The one seen last by now, where the test is the player: the shell
    /// takes the questions and brings the answers, as on the X51v.
    live: Option<std::rc::Rc<core::cell::Cell<usize>>>,
}

impl Page {
    fn answer(&self, a: &NetAsk) -> Vec<u8> {
        answer(self.first, self.flat, a.what, a.arg.get())
    }
}

/// What the player says to `what`, film `first` seen last.
fn answer(first: usize, flat: Option<[u32; 3]>, what: &[u8], arg: &[u8]) -> Vec<u8> {
    // The one seen last, then those begun, then the rest, as the player
    // orders them.
    let mut order: Vec<usize> = (0..FILMS.len()).collect();
    order.sort_by_key(|&k| (k != first, FILMS[k].2 == 0, k));
    let film = |k: usize| order[k];
    match what {
        b"CARDFILES" if arg == b"vid" => {
            let mut out = format!("{ALL} 0 1");
            for k in 0..4 {
                let n = film(k);
                let (name, long, seen) = FILMS[n];
                let tint = rp_player::films::tint_of(&small(n, flat));
                let shot = if k == 0 { "*1" } else { "+" };
                out += &format!("\n{n}|{n}|{shot}|p|{tint}|{seen}|{long}|{name}");
            }
            out.into_bytes()
        }
        b"CARDFILMPIC" => {
            let words = core::str::from_utf8(arg).unwrap_or("");
            let mut w = words.split(' ').map_while(|w| w.parse::<usize>().ok());
            match (w.next(), w.next()) {
                (Some(n), Some(k)) => strip(n, flat, k as u16),
                (Some(n), None) => small(n, flat),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

impl Program for Page {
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
    fn shows_radios(&self) -> bool {
        self.app.shows_radios()
    }
    fn system(&mut self, s: &rp_app::system::System) -> Reply {
        self.app.system(s)
    }
    fn radio(&mut self, n: rp_app::radio::Note, cx: &Ctx) -> Reply {
        self.app.radio(n, cx)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if self.live.is_none() && !self.given && cx.pics.is_some() {
            self.given = true;
            for _ in 0..80 {
                let Some(a) = self.app.card_ask() else { break };
                let said = self.answer(&a);
                self.app.net_answer(!said.is_empty(), &said, cx);
            }
        }
        self.app.draw(f, cx);
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.app.event(e, cx)
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        let now = self.live.as_ref()?.get();
        if now != self.first {
            // Come back to, another film watched meanwhile.
            self.first = now;
            self.app.reopen(0);
        }
        self.app.card_ask()
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.app.net_answer(ok, body, cx)
    }
}

pub(super) fn mocks() -> Vec<Mock> {
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        let shot = (0..FILMS.len()).map(|k| (k, k.to_string(), None));
        let flat = FLAT.iter().map(|f| (0, f.0.to_string(), Some(f.1)));
        for (first, key, flat) in shot.chain(flat) {
            all.push(Mock {
                name: Box::leak(format!("videos-card-{key}{suffix}").into_boxed_str()),
                what: "R1111 C2 as built: the ring's Videos card",
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    let app = rp_app_home::Pages::opened(
                        rp_app::system::System::DEFAULT,
                        rp_app::INTENT_PAGE + 3,
                    );
                    crate::app_mockups::open(
                        s,
                        Page {
                            app,
                            first,
                            flat,
                            given: false,
                            live: None,
                        },
                    );
                }),
            });
        }
    }
    all
}

/// The card's baked pieces, from the picked mock-up's own painters;
/// `RP_BAKE=1` writes them.
#[test]
fn the_ring_card_is_the_mock_up_s_glass() {
    use super::{ORB_BLUE, ORB_SMOKE, Sign, orb};
    let bar = super::film::bar_art();
    // The groove, unplayed and played, and the bead are the Videos app's.
    let px = |(w, h): (u16, u16)| usize::from(w) * usize::from(h) * 4;
    let from: usize = rp_app_videos::bar::PIECES[..2].iter().map(|&s| px(s)).sum();
    let of: usize = rp_app_home::FILM_PIECES[..3].iter().map(|&s| px(s)).sum();
    let mut made = bar[from..from + of].to_vec();
    for img in [
        orb(66, ORB_BLUE, Sign::Play),
        orb(36, ORB_SMOKE, Sign::Play),
    ] {
        // (its color at full where its edge thins: the app works the edge out)
        for (i, p) in img.px.iter().enumerate() {
            let w = usize::from(img.w);
            let c = [16, 8, 0].map(|s| (p >> s) as u8);
            made.extend(rp_app_music::shared::to565(c[0], c[1], c[2], i % w, i / w).to_le_bytes());
        }
    }
    assert_eq!(rp_app_home::FILM_FLAT, 3);
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/home/data/films.bin");
    if std::env::var_os("RP_BAKE").is_some() {
        std::fs::write(file, &made).unwrap();
    }
    assert!(
        std::fs::read(file).unwrap() == made,
        "bake it again: RP_BAKE=1"
    );
}

/// What the card's own movements cost: its picture coming out of the dark,
/// then another film seen last (the old picture into the dark, the glass
/// from one color to the next, the new one out). Each frame's changed part
/// priced by the 2D engine's rates (`motion_cost`: prices, not measurements).
#[test]
fn the_card_s_movements_keep_the_frame_rate() {
    use rp_draw::Renderer as _;
    use rp_mbx_render::{Mbx2dRenderer, model};
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        model::Bus::emulator(mem.clone()),
        model::Mem(mem.clone()),
        rp_mbx_render::Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    // `RP_STRIP=<folder>`: every 16 ms of it as a picture (`RP_STRIP_WALL`,
    // a wallpaper's .yuv, behind; `RP_STRIP_DARK`, the dark look), for the
    // user to watch.
    let strip = std::env::var_os("RP_STRIP").map(std::path::PathBuf::from);
    if let Some(wall) = std::env::var_os("RP_STRIP_WALL") {
        let wall = std::fs::read(wall).expect("the wallpaper");
        rp_today::show_gpu(&mut gpu, &wall, |_| {}, &mut rp_today::WallScratch::new());
    } else {
        for y in 0..640 {
            gpu.wallpaper_row(y, &[0xFF40_5060; 480]);
            gpu.frost_row(y, &[0x4208; 480]);
        }
        gpu.show(|_| {});
    }
    let mut painted = None;
    let mut s = Box::new(rp_shell::Shell::new(
        rp_today::shell_fonts(),
        crate::emu::today_icons(),
        true,
    ));
    s.use_backdrops(true);
    s.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    s.set_appearance(if std::env::var_os("RP_STRIP_DARK").is_some() {
        rp_weather::settings::Appearance::Dark
    } else {
        rp_weather::settings::Appearance::Light
    });
    let app = rp_app_home::Pages::opened(rp_app::system::System::DEFAULT, rp_app::INTENT_PAGE + 3);
    let seen = std::rc::Rc::new(core::cell::Cell::new(0));
    crate::app_mockups::open(
        &mut s,
        Page {
            app,
            first: 0,
            flat: None,
            given: false,
            live: Some(seen.clone()),
        },
    );
    let mut frame = Box::new(Frame::new());
    let (mut slow, mut n) = (Vec::new(), 0);
    for k in 0..320u32 {
        let now = 1_000 + k * 16;
        if now >= 3_000 {
            seen.set(1);
        }
        // One question a round, as the X51v's loop has it.
        let ask = s.card_ask();
        let news = ask.is_some_and(|a| a.0.starts_with(b"CARDFILE") || a.0 == b"CARDFILMPIC");
        if let Some((what, arg, _)) = ask {
            let said = answer(seen.get(), None, what, arg.get());
            s.card_answer(!said.is_empty(), &said);
        }
        s.tick(now);
        s.frame(&mut frame);
        if strip.is_some() {
            crate::emu::window_backdrop(&mut gpu, &mem, &s, &frame, &mut painted);
        }
        gpu.draw(&frame);
        while !gpu.poll() {}
        if let Some(to) = &strip {
            let at = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((at & 0x7F_FFFF) * 16) as usize;
            let rgb: Vec<u8> = mem.borrow()[base..base + rp_mbx_render::SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| crate::emu::shown_565(u16::from_le_bytes(*p)))
                .collect();
            let png = crate::ui_preview::png_rgb(480, 640, &rgb);
            std::fs::write(to.join(format!("{k:03}.png")), png).expect("a picture");
        }
        let area: u32 = frame
            .dirty()
            .iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum();
        if area == 0 {
            continue;
        }
        let two = crate::motion_cost::price(&gpu.last);
        n += 1;
        println!(
            "{now} ms: {area} px, {two} us{}",
            if news { ", news" } else { "" }
        );
        // The page's first frame is the shell's; new words or a row's
        // picture change once; everything else is a movement.
        let most = match (n, news) {
            (1, _) => u32::MAX,
            (_, true) => 45_000,
            _ => 33_000,
        };
        if two > most {
            slow.push((now, two));
        }
    }
    assert!(n > 0, "nothing moved: the test shows nothing");
    assert!(slow.is_empty(), "of {n} frames: {slow:?}");
}
