//! An old Windows Mobile program's recording played into its video on the PC
//! (R1351): its tape (`Recordings/<name>.rpop`,
//! `docs/design/screen-capture.md`) gives back what it drew and played.
//!
//! Iterate, don't imitate. A screen recorder keeps every finished frame, and
//! a graphics tracer replays its trace on another chip's driver. Here the
//! same functions that answered the program on the X51v answer again, the
//! X51v's own 3D code (`rp_ce_load::solid`) feeds their words to our model
//! of the 2700G, and nothing here knows any program: one that runs is one
//! that can be made a video.

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use rp_ce_load::sys::tape::play::{Art, Event, counter, play};
use rp_ce_load::sys::tape::reel::tape_of;

use crate::game::{self, Sound};

const W: usize = game::W as usize;
const H: usize = game::H as usize;
/// The video's frames a second.
const FPS: u64 = 30;
/// The mix's sample frames a second.
const RATE: u32 = 44_100;
/// A stream's sound as it was given (the mixer's Q15).
const UNITY: i64 = 1 << 15;

/// A program's recording, ready for the video.
#[derive(Default)]
pub struct Old {
    /// Its pictures, packed ([`game::pack_frame`]), and which each frame of
    /// the video shows.
    pictures: Vec<Vec<u8>>,
    shows: Vec<u32>,
    /// The frame counter over each, if it was: its number, at the left or
    /// not, how it was held; and its tag, once a frame has one.
    counts: Vec<Option<Count>>,
    art: std::sync::OnceLock<Art>,
    /// Its sound; none was made.
    pub sound: Option<Sound>,
    /// 3D frames the model never finished, or there was no model for.
    pub lost: u32,
    /// Where a tape cut short, or damaged, stopped: bytes in.
    pub left: Option<usize>,
}

/// The frame counter as the X51v said: its number, at the left, how held.
type Count = (u32, bool, u32);

impl Old {
    /// Frames of the video.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.shows.len()
    }

    /// The k-th (RGB, the glass's size).
    ///
    /// # Errors
    /// There is no such frame.
    pub fn frame(&self, k: usize) -> Result<Vec<u8>, String> {
        let p = self
            .shows
            .get(k)
            .and_then(|&p| self.pictures.get(p as usize));
        let mut rgb = game::unpack_frame(p.ok_or("past the recording's end")?)?;
        if let Some(&Some((fps, left, way))) = self.counts.get(k) {
            let art = self.art.get_or_init(counter);
            art.over(&mut rgb, fps, left, way);
        }
        Ok(rgb)
    }
}

/// One stream of sound: what was given and hasn't been heard.
struct Voice {
    v: u32,
    channels: usize,
    /// Sample frames of its own a frame of the mix, and where it is in
    /// `queue`, both in 65,536ths.
    step: u64,
    at: u64,
    queue: Vec<i16>,
    loud: i64,
    still: bool,
}

impl Voice {
    /// The next frame of the mix, between its samples as they fall.
    fn next(&mut self) -> Option<[i64; 2]> {
        let (k, part) = ((self.at >> 16) as usize, (self.at & 0xFFFF) as i64);
        let n = self.queue.len() / self.channels;
        if self.still || k >= n {
            return None;
        }
        self.at += self.step;
        let one = |c: usize| {
            let s = |k: usize| i64::from(self.queue[k.min(n - 1) * self.channels + c]);
            (s(k) * (65_536 - part) + s(k + 1) * part) / 65_536 * self.loud / UNITY
        };
        Some([one(0), one(self.channels - 1)])
    }
}

/// The streams mixed, as time goes on.
#[derive(Default)]
struct Mix {
    voices: Vec<Voice>,
    out: Vec<i16>,
    any: bool,
}

impl Mix {
    /// All that is heard until `ms`.
    fn until(&mut self, ms: u32) {
        let to = (u64::from(ms) * u64::from(RATE) / 1000) as usize;
        while self.out.len() / 2 < to {
            let mut sum = [0i64; 2];
            for s in self.voices.iter_mut().filter_map(Voice::next) {
                sum = [sum[0] + s[0], sum[1] + s[1]];
            }
            self.out
                .extend(sum.map(|s| s.clamp(-32_768, 32_767) as i16));
        }
    }

    fn with(&mut self, v: u32, f: impl FnOnce(&mut Voice)) {
        if let Some(s) = self.voices.iter_mut().find(|s| s.v == v) {
            f(s);
        }
    }

    fn event(&mut self, now: u32, e: &Event) {
        self.until(now);
        match *e {
            Event::Voice { v, rate, channels } => {
                self.any = true;
                self.voices.retain(|s| s.v != v);
                self.voices.push(Voice {
                    v,
                    channels: channels.clamp(1, 2) as usize,
                    step: (u64::from(rate) << 16) / u64::from(RATE),
                    at: 0,
                    queue: Vec::new(),
                    loud: UNITY,
                    still: false,
                });
            }
            Event::Say(v, ref s) => self.with(v, |to| {
                // (what was heard goes, so an hour of music is a moment's)
                let gone = ((to.at >> 16) as usize).min(to.queue.len() / to.channels);
                to.queue.drain(..gone * to.channels);
                // (dry since: the new sound starts now, not in the past)
                to.at = if to.queue.is_empty() {
                    0
                } else {
                    to.at - ((gone as u64) << 16)
                };
                to.queue.extend_from_slice(s);
            }),
            Event::Loud(v, loud) => {
                self.with(v, |s| s.loud = i64::from(loud).min(2 * UNITY));
            }
            Event::Hold(v, still) => self.with(v, |s| s.still = still),
            Event::Over(v) => self.voices.retain(|s| s.v != v),
            _ => {}
        }
    }
}

/// What the program itself shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Own {
    /// [`Glass::own`].
    Pixels,
    /// A 3D frame, by its number.
    Solid(usize),
}

/// The glass as the program and the message boxes over it left it.
struct Glass {
    shown: Own,
    own: Vec<u8>,
    over: Vec<u8>,
    front: bool,
    /// Changed since it was last kept.
    fresh: bool,
}

impl Glass {
    /// The program's screen, `w` wide, as large as it goes on the glass.
    fn picture(&mut self, w: usize, px: &[u16]) {
        let t = if w * 2 <= W { 2 } else { 1 };
        for (y, row) in px.chunks_exact(w).take(H / t).enumerate() {
            for (x, p) in row.iter().take(W / t).enumerate() {
                for k in 0..t * t {
                    let at = ((y * t + k / t) * W + x * t + k % t) * 2;
                    self.own[at..at + 2].copy_from_slice(&p.to_le_bytes());
                }
            }
        }
        self.shown = Own::Pixels;
        self.fresh = true;
    }
}

/// What a tape is played with: the video so far, and what makes it.
struct Playing<'a> {
    old: Old,
    glass: Glass,
    /// The picture on it.
    now: usize,
    /// The frame counter's number.
    count: Option<Count>,
    mix: Mix,
    chips: Option<Chips>,
    model: Option<&'a Path>,
    /// The textures' memory as it is now.
    texels: Arc<Vec<u16>>,
    /// The last 3D frame, not drawn yet: only one that is seen is.
    words: Option<(Vec<u32>, Arc<Vec<u16>>)>,
    /// Which picture each frame drawn is.
    asked: Vec<usize>,
}

/// A frame to draw: its number, its words, the textures as they were then.
type Job = (usize, Vec<u32>, Arc<Vec<u16>>);
/// A frame drawn and packed, or lost.
type Done = (usize, Option<Vec<u8>>);

/// The 2700G's model many times over, one a thread: a frame needs only its
/// words and its textures, so none waits for the one before it.
struct Chips {
    jobs: mpsc::SyncSender<Job>,
    done: mpsc::Receiver<Done>,
    threads: Vec<JoinHandle<()>>,
}

impl Chips {
    fn start(dll: &Path) -> Result<Self, String> {
        let n = std::thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .saturating_sub(2)
            .clamp(1, 32);
        let dlls = crate::leftovers::models(&std::env::temp_dir(), dll, n)?;
        let (jobs, take) = mpsc::sync_channel::<Job>(2 * n);
        let (give, done) = mpsc::channel();
        let take = Arc::new(Mutex::new(take));
        let threads = dlls.into_iter().map(|dll| {
            let (take, give) = (take.clone(), give.clone());
            std::thread::spawn(move || {
                crate::recordings::unthrottled();
                let mut chip = game::Chip3d::open(&dll)
                    .map_err(|e| eprintln!("legacysync: the 2700G's model: {e}"))
                    .ok();
                let mut has: Option<Arc<Vec<u16>>> = None;
                loop {
                    let job = take
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .recv();
                    let Ok((k, words, texels)) = job else { break };
                    let drawn = chip.as_mut().and_then(|c| {
                        if !has.as_ref().is_some_and(|h| Arc::ptr_eq(h, &texels)) {
                            c.texels(0, &texels);
                            has = Some(texels);
                        }
                        c.frame(&words)
                            .then(|| game::pack_frame(&game::screen_rgb(c.picture())))
                    });
                    if give.send((k, drawn)).is_err() {
                        break;
                    }
                }
            })
        });
        Ok(Self {
            jobs,
            done,
            threads: threads.collect(),
        })
    }
}

impl<'a> Playing<'a> {
    fn new(model: Option<&'a Path>) -> Self {
        let blank = vec![0u8; W * H * 2];
        Self {
            old: Old::default(),
            glass: Glass {
                shown: Own::Pixels,
                own: blank.clone(),
                over: blank,
                front: false,
                fresh: true,
            },
            now: 0,
            count: None,
            mix: Mix::default(),
            chips: None,
            model,
            texels: Arc::default(),
            words: None,
            asked: Vec::new(),
        }
    }

    /// The last frame's words to a chip; which picture it will be.
    fn draw(&mut self) -> Option<usize> {
        let (words, texels) = self.words.take()?;
        if self.chips.is_none()
            && let Some(dll) = self.model.take()
        {
            match Chips::start(dll) {
                Ok(c) => self.chips = Some(c),
                Err(e) => eprintln!("legacysync: the 2700G's model: {e}"),
            }
        }
        let k = self.asked.len();
        let sent = self
            .chips
            .as_ref()
            .is_some_and(|c| c.jobs.send((k, words, texels)).is_ok());
        if !sent {
            self.old.lost += 1;
            return None;
        }
        // (its place kept; what it is comes when it is drawn)
        self.old.pictures.push(Vec::new());
        self.asked.push(self.old.pictures.len() - 1);
        Some(self.old.pictures.len() - 1)
    }

    /// Every frame asked for in its place, the lost ones as the picture
    /// before them.
    fn drawn(&mut self) {
        let Some(c) = self.chips.take() else { return };
        drop(c.jobs);
        for (k, picture) in c.done.iter() {
            if let Some(p) = picture {
                self.old.pictures[self.asked[k]] = p;
            }
        }
        for t in c.threads {
            let _ = t.join();
        }
        for &k in &self.asked {
            if self.old.pictures[k].is_empty() {
                self.old.lost += 1;
                self.old.pictures[k] = match k.checked_sub(1) {
                    Some(b) => self.old.pictures[b].clone(),
                    None => game::pack_frame(&vec![0; W * H * 3]),
                };
            }
        }
    }

    /// The video's frames up to `ms`, each what was on the glass then.
    fn until(&mut self, ms: u32) {
        while self.old.shows.len() as u64 * 1000 / FPS < u64::from(ms) {
            self.show();
        }
    }

    fn show(&mut self) {
        if self.words.is_some() && !self.glass.front {
            self.glass.fresh = true;
            self.glass.shown = self.draw().map_or(self.glass.shown, Own::Solid);
        }
        if core::mem::take(&mut self.glass.fresh) || self.old.pictures.is_empty() {
            let g = &self.glass;
            self.now = match (g.front, g.shown) {
                (false, Own::Solid(k)) => k,
                (front, _) => {
                    let seen = if front { &g.over } else { &g.own };
                    let packed = game::pack_frame(&game::screen_rgb(seen));
                    self.old.pictures.push(packed);
                    self.old.pictures.len() - 1
                }
            };
        }
        self.old.shows.push(self.now as u32);
        // (a message box covers the tag with the rest)
        self.old
            .counts
            .push(self.count.filter(|_| !self.glass.front));
    }

    fn event(&mut self, now: u32, e: Event) {
        self.until(now);
        self.mix.event(now, &e);
        match e {
            Event::Texels(at, texels) => {
                // (a frame waiting keeps the memory it was made with)
                let to = Arc::make_mut(&mut self.texels);
                to.resize(rp_ce_load::solid::TEXTURES.1 as usize / 2, 0);
                let at = at as usize / 2;
                if let Some(to) = to.get_mut(at..at + texels.len()) {
                    to.copy_from_slice(&texels);
                }
            }
            Event::Frame(words) => {
                #[cfg(test)]
                tests::kept(now, &words);
                self.words = Some((words, self.texels.clone()));
            }
            Event::Picture(w, px) => {
                self.words = None;
                self.glass.picture(w as usize, &px);
            }
            Event::Row(y, row) => {
                let to = self.glass.over.get_mut(2 * W * y..2 * W * (y + 1));
                for (t, p) in to.unwrap_or_default().as_chunks_mut().0.iter_mut().zip(row) {
                    *t = p.to_le_bytes();
                }
                self.glass.fresh |= self.glass.front;
            }
            Event::Front(on) => {
                self.glass.front = on;
                self.glass.fresh = true;
            }
            Event::Count(fps, left, way) => self.count = Some((fps, left, way)),
            _ => {}
        }
    }
}

/// Plays the recording in `file`, a `.rpop` as the X51v wrote it; `model`:
/// the 2700G's model for what it drew in 3D (`rp-2700g.dll`).
///
/// # Errors
/// There is no recording in it.
pub fn made(file: &[u8], model: Option<&Path>) -> Result<Old, String> {
    let tape = tape_of(file).ok_or("no old program's recording in it")?;
    let mut p = Playing::new(model);
    let mut end = 0;
    let r = play(&tape, &mut |now, e| {
        end = now;
        p.event(now, e);
    });
    // (what was on the glass last is seen)
    p.show();
    p.drawn();
    p.mix.until(end);
    p.old.left = r.err().map(|b| b.0);
    let samples = core::mem::take(&mut p.mix.out);
    p.old.sound = p.mix.any.then_some(Sound {
        rate: RATE,
        channels: 2,
        samples,
    });
    Ok(p.old)
}

/// The recordings of the old programs among `games`, by name, from beside
/// the recording that names them (`dir`).
#[must_use]
pub fn beside(dir: &Path, games: &[(u64, String)]) -> Vec<(String, Old)> {
    let model = std::env::current_exe()
        .ok()
        .and_then(|e| game::dll_dir(&e))
        .map(|d| d.join("rp-2700g.dll"));
    let mut out = Vec::new();
    for (_, name) in games {
        let Ok(file) = std::fs::read(dir.join(format!("{name}.rpop"))) else {
            continue;
        };
        let t0 = std::time::Instant::now();
        // (a game closed while it drew leaves a call half told: not damage)
        let all = tape_of(&file).map_or(0, |t| t.len());
        match made(&file, model.as_deref()) {
            Ok(o) => {
                eprintln!(
                    "legacysync: {name}: an old program's recording, {} KB: {} video frames made in {:.1} s, {} 3D frames not drawn{}",
                    file.len() / 1024,
                    o.frames(),
                    t0.elapsed().as_secs_f32(),
                    o.lost,
                    o.left.map_or_else(String::new, |at| format!(
                        ", all but its last {} bytes",
                        all - at.min(all)
                    ))
                );
                out.push((name.clone(), o));
            }
            Err(e) => eprintln!("legacysync: {name}.rpop: {e}"),
        }
    }
    out
}

/// `name`'s span for the video, its sound given to it.
pub fn span<'a>(
    olds: &'a [(String, Old)],
    sounds: &mut [Option<Sound>],
    name: &str,
) -> Option<crate::capture::GameSpan<'a>> {
    let k = olds.iter().position(|o| o.0 == name)?;
    let old = &olds[k].1;
    Some(crate::capture::GameSpan {
        frames: old.frames(),
        frame: Box::new(move |n| old.frame(n)),
        sound: sounds.get_mut(k).and_then(Option::take),
        timed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_ce_api::Dll::Gles;
    use rp_ce_load::solid::TEXTURES;
    use rp_ce_load::sys::pretend::Pretend;
    use rp_ce_load::sys::tape::Tape;
    use rp_ce_load::sys::tape::reel::Reel;
    use rp_ce_load::sys::{Cx, Machine, desk::desk};

    const ONE: u32 = 1 << 16;

    fn recorded() -> Pretend {
        let p = Pretend::new();
        p.solid.set(TEXTURES);
        let t = Tape::new(&p);
        desk(&Cx::new(&p, 0), |d| d.tape = Some(Box::new(t)));
        p
    }

    /// Its tape as the X51v leaves it on the card.
    fn file(p: &Pretend) -> Vec<u8> {
        let tape = desk(&Cx::new(p, 0), |d| d.tape.as_mut().unwrap().take(0));
        let mut all = vec![0u8; tape.len().next_multiple_of(512) + 512];
        let mut put = |at: u32, w: &[u32]| {
            let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
            all[at as usize * 512..][..b.len()].copy_from_slice(&b);
            true
        };
        let mut r = Reel::new(100_000).unwrap();
        r.add(&tape);
        assert!(r.end(&mut put));
        all
    }

    fn at(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
        rgb[(y * W + x) * 3..][..3].try_into().unwrap()
    }

    /// Every frame's words into the file `RP_WORDS`: when, how many, them.
    pub(super) fn kept(now: u32, words: &[u32]) {
        use std::io::Write;
        if let Some(to) = std::env::var_os("RP_WORDS") {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(to)
                .unwrap();
            let all = [now, words.len() as u32];
            let all: Vec<u8> = all
                .iter()
                .chain(words)
                .flat_map(|w| w.to_le_bytes())
                .collect();
            f.write_all(&all).unwrap();
        }
    }

    /// A recording's frames as the X51v's chip is given them, for a look on
    /// the PC: `RP_TAPE` the recording, `RP_WORDS` where they go.
    #[test]
    #[ignore = "a recording's words, by hand (RP_TAPE, RP_WORDS)"]
    fn a_recording_s_frames_as_words() {
        let f = std::fs::read(std::env::var_os("RP_TAPE").expect("RP_TAPE")).unwrap();
        let model = std::env::var_os("RP_2700G");
        let o = made(&f, model.as_ref().map(Path::new)).unwrap();
        // (drawn by the model, every tenth to a file, to lay two builds'
        // side by side)
        if let Some(to) = std::env::var_os("RP_FRAMES") {
            let all: Vec<u8> = (0..o.frames())
                .step_by(10)
                .flat_map(|k| o.frame(k).unwrap())
                .collect();
            // (black against black is no comparison)
            let lit = all.chunks(3 * W * H).filter(|p| p.iter().any(|&b| b > 32));
            let (lit, n) = (lit.count(), o.frames().div_ceil(10));
            assert!(lit * 2 > n, "{lit} of {n} pictures have anything in them");
            std::fs::write(to, all).unwrap();
        }
        println!("{} pictures shown, {} left", o.frames(), o.left.is_some());
    }

    #[test]
    fn its_sound_is_heard_when_it_was_given_and_no_sooner() {
        let mut m = Mix::default();
        let voice = Event::Voice {
            v: 1,
            rate: 22_050,
            channels: 1,
        };
        m.event(0, &voice);
        m.event(100, &Event::Say(1, vec![1000; 2205]));
        m.event(150, &Event::Hold(1, true));
        m.event(250, &Event::Hold(1, false));
        m.event(260, &Event::Loud(1, 1 << 14));
        m.event(400, &Event::Say(1, vec![2000; 2205]));
        m.event(450, &Event::Over(1));
        m.until(500);
        let s = |ms: usize| m.out[2 * (ms * 441 / 10)..][..2].to_vec();
        for (ms, v) in [
            (50, 0),
            (110, 1000),
            (149, 1000),
            (200, 0),
            (255, 1000),
            (270, 500),
            (320, 0),
            (420, 1000),
            (460, 0),
        ] {
            assert_eq!(s(ms), [v, v], "at {ms} ms");
        }
        assert_eq!(m.out.len(), 2 * 22_050);
    }

    #[test]
    fn a_2d_program_fills_the_glass_and_a_message_goes_over_it() {
        let mut p = Playing::new(None);
        let mut px = vec![0u16; 240 * 320];
        px[319 * 240 + 239] = 0xF800;
        p.event(100, Event::Picture(240, px));
        p.event(200, Event::Row(639, vec![0x07E0; W]));
        p.event(300, Event::Front(true));
        p.event(400, Event::Front(false));
        p.show();
        let o = p.old;
        assert_eq!(o.frames(), 13, "at 0, 33 ... 400 ms");
        let seen = |k: usize| at(&o.frame(k).unwrap(), 479, 639);
        assert_eq!(seen(2), [0; 3], "at 67 ms its picture is not there yet");
        assert_eq!(seen(3), [255, 0, 0]);
        assert_eq!(at(&o.frame(4).unwrap(), 477, 639), [0; 3]);
        assert_eq!(seen(10), [0, 255, 0]);
        assert_eq!(seen(12), [255, 0, 0]);
        assert_eq!(o.pictures.len(), 4, "kept once each time it changes");
        assert!(o.frame(13).is_err());
    }

    /// WinRAR's window (2026-12-30): shown once, then nothing for 44 s; the
    /// video had none of it.
    #[test]
    fn a_program_that_sits_still_is_in_the_video_till_it_ends() {
        let p = recorded();
        p.show(
            rp_ce_load::sys::desk::Screen { at: 0, w: 0, h: 0 },
            rp_ce_load::windows::Rect::new(0, 0, 0, 0),
        );
        p.clock.set(p.clock.get() + 44_000);
        desk(&Cx::new(&p, 0), |d| {
            d.tape.as_mut().unwrap().ends(p.clock.get());
        });
        let o = made(&file(&p), None).unwrap();
        assert!((1_320..1_323).contains(&o.frames()), "{}", o.frames());
        assert!(o.left.is_none() && o.sound.is_none());
    }

    #[test]
    fn a_file_that_holds_none_is_said_so() {
        assert!(made(&[0; 1024], None).is_err());
        assert!(made(b"RPOT", None).is_err());
        // a damaged one gives what came before
        let p = recorded();
        p.show(
            rp_ce_load::sys::desk::Screen { at: 0, w: 0, h: 0 },
            rp_ce_load::windows::Rect::new(0, 0, 0, 0),
        );
        let mut f = file(&p);
        f.truncate(520);
        assert!(made(&f, None).is_ok_and(|o| o.left.is_some()));
    }

    /// The whole way: a program's OpenGL calls, its tape on the card, and
    /// the X51v's own 3D code on the 2700G's model. By hand: it needs the
    /// model (`cargo xtask xash-pc`), named by `RP_2700G`.
    #[test]
    #[ignore = "needs the 2700G's model, RP_2700G"]
    fn an_old_game_s_frames_are_drawn_by_the_2700g_s_model() {
        let dll = std::env::var_os("RP_2700G").expect("RP_2700G: the model");
        let p = recorded();
        let gl = |name: &str, a: &[u32]| p.ask(Gles, name, a);
        let n = |v: i32| (v * ONE.cast_signed()).cast_unsigned();
        gl("eglCreateContext", &[1, 1, 0, 0]);
        // red and green squares
        let texels: Vec<u8> = (0..64 * 64u32)
            .flat_map(|k| {
                let on = (k / 32 + k / 64 / 32).is_multiple_of(2);
                (if on { 0xF800u16 } else { 0x07E0 }).to_le_bytes()
            })
            .collect();
        gl("glBindTexture", &[0xDE1, 5]);
        let from = p.put(&texels);
        let tex = [0xDE1, 0, 0x1907, 64, 64, 0, 0x1907, 0x8363, from];
        gl("glTexImage2D", &tex);
        gl("glTexParameterx", &[0xDE1, 0x2801, 0x2600]);
        gl("glTexParameterx", &[0xDE1, 0x2800, 0x2600]);
        gl("glEnable", &[0xDE1]);
        let words = |w: &[u32]| p.put(&w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let half = ONE / 2;
        let less = half.wrapping_neg();
        let corners = words(&[less, less, half, less, less, half, half, half]);
        let places = words(&[0, 0, ONE, 0, 0, ONE, ONE, ONE]);
        gl("glEnableClientState", &[0x8074]);
        gl("glEnableClientState", &[0x8078]);
        gl("glVertexPointer", &[2, 0x140C, 0, corners]);
        gl("glTexCoordPointer", &[2, 0x140C, 0, places]);
        gl("glClearColorx", &[0, 0, ONE, ONE]);
        let count = 300;
        for k in 0..count {
            gl("glClear", &[0x4100]);
            gl("glLoadIdentity", &[]);
            gl("glRotatex", &[n(k * 90 / (count - 1)), 0, 0, ONE]);
            gl("glDrawArrays", &[5, 0, 4]);
            gl("eglSwapBuffers", &[1, 1]);
            p.clock.set(p.clock.get() + 33);
        }
        let f = file(&p);
        let t0 = std::time::Instant::now();
        let o = made(&f, Some(Path::new(&dll))).unwrap();
        let took = t0.elapsed().as_secs_f32();
        println!("{} bytes, {} frames, {took:.2} s", f.len(), o.frames());
        assert_eq!((o.lost, o.left), (0, None));
        let first = o.frame(1).unwrap();
        let last = o.frame(o.frames() - 1).unwrap();
        if let Some(to) = std::env::var_os("RP_2700G_SHOT") {
            let head = format!("P6 {W} {H} 255\n").into_bytes();
            std::fs::write(to, [head, last.clone()].concat()).unwrap();
        }
        assert_eq!(at(&first, 5, 5), [0, 0, 255], "the cleared blue");
        let quarters =
            |f: &[u8]| [(180, 240), (300, 240), (180, 400), (300, 400)].map(|(x, y)| at(f, x, y));
        let (red, green) = ([255, 0, 0], [0, 255, 0]);
        let q = quarters(&first);
        assert!(
            q == [red, green, green, red] || q == [green, red, red, green],
            "{q:?}"
        );
        // a quarter turn later each is the other
        assert_eq!(
            quarters(&last),
            q.map(|c| if c == red { green } else { red })
        );
    }
}
