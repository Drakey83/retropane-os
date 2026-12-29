//! `cargo xtask capture-film`: a recording with a film in it, made on the
//! PC, and its video made by LegacySync.
//!
//! The real shell and the real Videos app are drawn frame by frame and
//! recorded as the image records them; the film's player alone is a small
//! stand-in here, which says `event::FILM` as the image does. The film is
//! made up too (`music_mockups::film`'s harbor), with a mark: its lamp
//! flashes for 100 ms at each second, with a tone. So the video can be
//! measured, not only looked at: each tone must be on its flash.
//!
//! Written to `target/capture`: `film.rpcap`, the card's folder
//! (`film-card/Films`), `film.mp4`.

use std::path::Path;

use rp_app_videos::bar::{Key as BarKey, PAGE};
use rp_app_videos::{BAR, FILM};
use rp_capture::{Recorder, Sink, event};
use rp_draw::Frame;
use rp_player::film::lay;
use rp_shell::{Input, Key};
use rp_video::draw::Turn;

const FILM_NAME: &str = "Harbor at Dusk.mp4";
const FILM_SIZE: (u16, u16) = (480, 272);
const FPS: u32 = 30;
const SECS: u32 = 40;
const FRAME_MS: u32 = 33;

struct File(Vec<u8>);
impl Sink for File {
    fn put(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
}

/// The film: the harbor going to night, its flash and its tone.
#[cfg(windows)]
fn film() -> Result<Vec<u8>, String> {
    use rp_legacysync::capture::mp4::Mp4;
    let (w, h) = (usize::from(FILM_SIZE.0), usize::from(FILM_SIZE.1));
    let mut m = Mp4::with_quality(w as u32, h as u32, FPS, 3_000_000, 80)?;
    m.with_sound(44_100, 2)?;
    for n in 0..FPS * SECS {
        let t = n as f32 / (FPS * SECS) as f32;
        let mut px = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let c = crate::music_mockups::film::scene(
                    0,
                    x as f32 / w as f32,
                    y as f32 / h as f32,
                    t,
                );
                px.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8));
            }
        }
        if n % FPS < 3 {
            for y in 18..42 {
                let from = (y * w + 18) * 3;
                px[from..from + 72].fill(255);
            }
        }
        m.frame(&px)?;
        let each = 44_100 / FPS;
        let pcm: Vec<i16> = (0..each)
            .flat_map(|i| {
                let s = (n * each + i) as f32 / 44_100.0;
                // a low chord throughout, the tone over it
                let of = |hz: f32| (s * hz * std::f32::consts::TAU).sin();
                let chord = (of(110.0) + of(164.8) + of(220.0)) * 500.0;
                let tone = if n % FPS < 3 {
                    of(1_000.0) * 14_000.0
                } else {
                    0.0
                };
                let v = (chord + tone) as i16;
                [v, v]
            })
            .collect();
        m.sound(&pcm);
    }
    m.finish()
}

#[cfg(not(windows))]
fn film() -> Result<Vec<u8>, String> {
    Err("capture-film makes its film with Windows' encoder".into())
}

/// The film's player as the page hears it, and what the image records.
struct Played {
    open: bool,
    on: bool,
    /// Where it is (ms) at `since`.
    at: u32,
    since: u32,
    full: bool,
    bar: bool,
    seen: bool,
    said: rp_capture::film::Told,
    size: u32,
}

impl Played {
    fn now(&self, ms: u32) -> u32 {
        let on = if self.on { ms - self.since } else { 0 };
        (self.at + on).min(SECS * 1000)
    }

    fn word(&mut self, arg: &str, ms: u32) -> Vec<u8> {
        let (word, n) = arg.split_once(' ').unwrap_or((arg, "0"));
        let n: u32 = n.parse().unwrap_or(0);
        let at = self.now(ms);
        match word {
            "last" | "open" => {
                (self.open, self.on, self.at) = (true, word == "open", 0);
            }
            "go" => (self.on, self.at) = (n != 0, at),
            "seek" | "drag" => self.at = n,
            "full" => (self.full, self.at) = (n != 0, at),
            "bar" => (self.bar, self.at) = (n != 0, at),
            _ => self.at = at,
        }
        self.since = ms;
        let phase = match (self.open, self.on) {
            (false, _) => '-',
            (_, true) => 'p',
            _ => 'h',
        };
        format!(
            "{phase} 0 {} {} {} 1",
            self.now(ms),
            SECS * 1000,
            u8::from(self.full)
        )
        .into_bytes()
    }

    /// What the image would record now, if it is news.
    fn record(&mut self, ms: u32, rec: &mut Recorder<'_>, file: &mut File) {
        let (turn, room) = if self.full {
            (Turn::Left, (0, 0, 480, 640))
        } else {
            (Turn::Upright, (FILM.x, FILM.y, FILM.w, FILM.h))
        };
        let l = lay(FILM_SIZE, (1, 1), turn, room).unwrap();
        let place = if self.seen {
            [l.at.0, l.at.1, l.out.0, l.out.1]
        } else {
            [0; 4]
        };
        let at = self.now(ms);
        let path = format!("/Films/{FILM_NAME}");
        let film = rp_capture::film::Film {
            runs: self.on && at < SECS * 1000,
            full: self.full,
            bar: self.bar,
            cf: false,
            at: place,
            ms: at,
            size: self.size,
            path: path.as_bytes(),
        };
        let film = self.open.then_some(&film);
        if let Some(head) = self.said.news(u64::from(ms), film) {
            let path = film.map_or(&[][..], |f| f.path);
            rec.event_with(u64::from(ms), event::FILM, &head, path, file);
        }
    }
}

/// What is done, and when (ms).
enum Do {
    Open,
    Tap(u16, u16),
    Volume(bool),
    Key(Key),
}

fn walk() -> Vec<(u32, Do)> {
    let key = |k| {
        let r = PAGE.rect(k);
        Do::Tap(BAR.x + r.x + r.w / 2, BAR.y + r.y + r.h / 2)
    };
    vec![
        (700, Do::Open),
        (2_000, key(BarKey::Go)),
        (5_000, Do::Volume(true)),
        (7_500, Do::Volume(false)),
        // the Start menu over it
        (9_000, Do::Tap(52, 18)),
        (10_500, Do::Tap(52, 18)),
        // sought near its end, paused, on again
        (12_000, Do::Tap(BAR.x + 320, BAR.y + 10)),
        (15_000, key(BarKey::Go)),
        (16_500, key(BarKey::Go)),
        (18_000, key(BarKey::Whole)),
        // its bar goes by itself, a tap brings it back
        (23_500, Do::Tap(200, 320)),
        (25_500, Do::Key(Key::Home)),
        (28_000, Do::Key(Key::Home)),
    ]
}

fn record(wall: &[u8], size: u32) -> Vec<u8> {
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.set_dials(crate::emu::today_dials());
    shell.set_time(crate::emu::preview_clock(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    }));
    shell.use_backdrops(true);
    shell.use_programs(true);
    shell.give_pics(crate::emu::preview_pics());
    crate::emu::empty_organiser(&mut shell);
    let mut file = File(Vec::new());
    let mut space = rp_capture::Space::new();
    let mut rec = Recorder::new(space.room(), b"capture-film", 0, &mut file).expect("a whole room");
    rec.event(0, event::WALLPAPER, wall, &mut file);
    let words = |p: rp_draw::pics::Pic, f: &mut dyn FnMut(&[u32])| {
        crate::emu::preview_pics().read(p, |w| f(w)).is_some()
    };
    let mut frame = Frame::new();
    let (mut light, mut window) = (None, None);
    let mut film = Played {
        open: false,
        on: false,
        at: 0,
        since: 0,
        full: false,
        bar: false,
        seen: false,
        said: rp_capture::film::Told::NONE,
        size,
    };
    let mut todo = walk().into_iter().peekable();
    let mut opened = None;
    let mut now = 0;
    while now < 30_000 {
        now += FRAME_MS;
        while let Some((_, d)) = todo.next_if(|d| d.0 <= now) {
            match d {
                Do::Open => {
                    let slot = Box::leak(Box::new_uninit());
                    let app = rp_app_videos::make_in(slot, shell.system());
                    shell.open_program(app);
                    opened = Some(now);
                }
                Do::Tap(x, y) => {
                    let _ = shell.input(Input::PenDown { x, y });
                    let _ = shell.input(Input::PenUp { x, y });
                }
                Do::Volume(open) => shell.set_volume_open(open),
                Do::Key(k) => {
                    if !shell.whole() {
                        // (Home from the page: Today, the film closed)
                        opened = None;
                        (film.open, film.on, film.seen) = (false, false, false);
                    }
                    let _ = shell.input(Input::Key(k));
                }
            }
        }
        let _ = shell.tick(now);
        for _ in 0..20 {
            if let Some((_, arg)) = shell.player_ask() {
                let a = film.word(&String::from_utf8_lossy(arg.get()), now);
                shell.player_answer(true, &a);
            } else if let Some((what, _, _)) = shell.card_ask() {
                let one = format!(
                    "1 0 1\n0|+|{SECS}|{}|{}|{FPS}|{FILM_NAME}",
                    FILM_SIZE.0, FILM_SIZE.1
                );
                match what {
                    b"CARDFILMS" => shell.card_answer(true, one.as_bytes()),
                    b"CARDFILMBAR" => shell.card_answer(true, b""),
                    _ => shell.card_answer(false, b""),
                }
            } else {
                break;
            }
        }
        // (its plane is there once the page stands open)
        film.seen = film.open && opened.is_some_and(|t| now > t + 500);
        film.record(now, &mut rec, &mut file);
        if shell.whole() {
            // the shell draws nothing under the full screen
            continue;
        }
        shell.frame(&mut frame);
        if light != Some(shell.light()) {
            light = Some(shell.light());
            let l = [u8::from(shell.light())];
            rec.event(u64::from(now), event::LOOK, &l, &mut file);
        }
        if frame.floor_picture() && window != shell.backdrop_key() {
            window = shell.backdrop_key();
            let b = rp_legacysync::capture::backdrop_bytes(window);
            rec.event(u64::from(now), event::BACKDROP, &b, &mut file);
        }
        let hidden = shell.rec_hidden();
        rec.frame(u64::from(now), &frame, hidden, &words, &mut file);
    }
    rec.end(u64::from(now), &mut file);
    file.0
}

pub fn run(root: &Path) -> Result<(), String> {
    let dir = root.join("target").join("capture");
    let card = dir.join("film-card");
    let films = card.join("Films");
    let put =
        |p: &Path, b: &[u8]| std::fs::write(p, b).map_err(|e| format!("{}: {e}", p.display()));
    std::fs::create_dir_all(&films).map_err(|e| e.to_string())?;
    let bytes = film()?;
    put(&films.join(FILM_NAME), &bytes)?;
    let wall = crate::emu::today_wallpaper(&crate::arm_release(root))?;
    let file = record(&wall, bytes.len() as u32);
    put(&dir.join("film.rpcap"), &file)?;
    rp_legacysync::capture::use_card(&card);
    let out = dir.join("film.mp4");
    let video = rp_legacysync::capture::video_as(
        &file,
        None,
        rp_legacysync::capture::new_pics(),
        30,
        rp_legacysync::capture::Format::for_path(&out, 92),
        &mut |_| None,
        &rp_legacysync::capture::no_songs,
    )?;
    put(&out, &video)?;
    if let Some(why) = rp_legacysync::capture::film::take_lacks().first() {
        return Err(format!("capture-film: it lacks {why:?}"));
    }
    for f in rp_legacysync::capture::film::changes(&file)? {
        eprintln!(
            "    capture-film: at {} ms: state {}, flags {}, place {:?}, {} ms into the film",
            f.t, f.state, f.flags, f.place, f.at
        );
    }
    eprintln!("    capture-film OK: {}", out.display());
    Ok(())
}
