//! A film the X51v played while it recorded, in the recording's video
//! ([`event::FILM`]).
//!
//! Rule 0: a screen recorder on a phone films the finished pixels, the
//! film's with them. The X51v's film is a plane of its own that no list of
//! drawing holds, and copying it would cost the X51v the film's own frames.
//! So the recording holds only what the film did (its place on the panel,
//! its place in time, its file), a few bytes at each change, and this PC
//! plays the same file into the video.
//!
//! What the X51v drew over the film (a menu's glass, the volume's) is
//! found without knowing any of its rules: the page is replayed twice, the
//! film's window black and then white. A pixel's difference is how much of
//! the film shows through it, glass and fades included.
//!
//! The film is read by FFmpeg where the PC has it, else by Windows' own
//! reader; neither is shipped with LegacySync.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use rp_app_videos::bar;
use rp_capture::event;
use rp_capture::player::{Item, Player};
use rp_player::slide::Slide;

use super::{H, W};

/// The film as it changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// When, ms into the recording.
    pub t: u64,
    /// 0 closed, 1 playing, 2 paused.
    pub state: u8,
    /// [`event::FILM`]'s flags.
    pub flags: u8,
    /// Its whole place on the panel: left, top, width, height (none wide:
    /// heard, not seen).
    pub place: [u16; 4],
    /// Its place in time, ms.
    pub at: u32,
    /// Its file's size, bytes (0: not known).
    pub size: u32,
    /// Its file's path on the card.
    pub path: Vec<u8>,
}

impl Change {
    /// The whole screen is the film's.
    #[must_use]
    pub fn full(&self) -> bool {
        self.flags & 1 != 0
    }
    /// Its top is at the panel's left.
    #[must_use]
    pub fn turned(&self) -> bool {
        self.flags & 2 != 0
    }
    fn bar(&self) -> bool {
        self.flags & 4 != 0
    }
    /// Its file is on the CF card.
    #[must_use]
    pub fn cf(&self) -> bool {
        self.flags & 8 != 0
    }
    fn seen(&self) -> bool {
        self.state != 0
            && self.place[2] > 1
            && self.place[3] > 1
            && usize::from(self.place[0]) + usize::from(self.place[2]) <= W
            && usize::from(self.place[1]) + usize::from(self.place[3]) <= H
    }
    /// Its place in time at `t`.
    fn pos(&self, t: u64) -> u64 {
        let on = if self.state == 1 {
            t.saturating_sub(self.t)
        } else {
            0
        };
        u64::from(self.at) + on
    }
    pub(crate) fn same_file(&self, o: &Self) -> bool {
        self.path == o.path && self.size == o.size && self.cf() == o.cf()
    }
    /// Its file's name, for words.
    #[must_use]
    pub fn name(&self) -> String {
        let p = String::from_utf8_lossy(&self.path).replace('\\', "/");
        p.rsplit('/').next().unwrap_or_default().to_owned()
    }
}

/// The films' changes in a recording.
///
/// # Errors
/// `file` is no recording.
pub fn changes(file: &[u8]) -> Result<Vec<Change>, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::FILM,
            data,
            t,
        } = i
            && data.len() >= event::FILM_HEAD
        {
            let two = |k: usize| u16::from_le_bytes([data[k], data[k + 1]]);
            let four =
                |k: usize| u32::from_le_bytes([data[k], data[k + 1], data[k + 2], data[k + 3]]);
            out.push(Change {
                t,
                state: data[0],
                flags: data[1],
                place: [two(2), two(4), two(6), two(8)],
                at: four(10),
                size: four(14),
                path: data[event::FILM_HEAD..].to_vec(),
            });
        }
    }
    Ok(out)
}

/// The film's window on the Videos page: what the replay draws black, and
/// white for [`Glass`].
pub const PAGE: rp_draw::Rect = rp_app_videos::FILM;

/// How much of the film shows through each pixel of its window on the page
/// (255: all of it), one for each of the replay's screens; the same one
/// shared while it stays.
pub type Glass = Vec<Option<Arc<Vec<u8>>>>;

/// [`PAGE`]'s green of a screen: every step of a glass over black or white
/// is in it, at the panel's finest.
#[must_use]
pub fn window(rgb: &[u8]) -> Vec<u8> {
    let r = PAGE;
    let (x, w) = (usize::from(r.x), usize::from(r.w));
    (usize::from(r.y)..usize::from(r.y + r.h))
        .flat_map(|y| rgb[(y * W + x) * 3..(y * W + x + w) * 3].as_chunks::<3>().0)
        .map(|p| p[1])
        .collect()
}

/// The glass between the replay's `black` and `white` windows.
#[must_use]
pub fn through(black: &[u8], white: &[u8]) -> Vec<u8> {
    let part = |(&b, &w): (&u8, &u8)| match w.saturating_sub(b) {
        // (the panel's own rounding is no glass)
        0..=5 => 0,
        250.. => 255,
        d => d,
    };
    black.iter().zip(white).map(part).collect()
}

/// What a video lacks of its films.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    /// This film's file is nowhere here.
    Film(Change),
    /// This place's map is nowhere here.
    Map(rp_weather::mapcard::Key),
    /// Something else, in words.
    Said(String),
}

/// What the video being made lacks, for the app to say beside it.
static LACKS: std::sync::Mutex<Vec<Lack>> = std::sync::Mutex::new(Vec::new());

/// Held while a video is made: one at a time, so what each lacks is its
/// own (a recording may come over the link while another is made again).
pub fn one_video() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // (one that panicked left nothing half done here)
    ONE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn lack(l: Lack) {
    if let Ok(mut n) = LACKS.lock()
        && !n.contains(&l)
    {
        n.push(l);
    }
}

/// All the last video made lacks of its films, once.
pub fn take_lacks() -> Vec<Lack> {
    LACKS
        .lock()
        .map(|mut l| core::mem::take(&mut *l))
        .unwrap_or_default()
}

/// One of FFmpeg's programs (`ffmpeg`, `ffprobe`), started low and with no
/// window; reading a film may open that file and nothing else.
fn tool(name: &str) -> Command {
    let mut c = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, BELOW_NORMAL_PRIORITY_CLASS
        c.creation_flags(0x0800_0000 | 0x4000);
    }
    c.stdin(Stdio::null()).stderr(Stdio::null());
    c.args(["-v", "error", "-protocol_whitelist", "file"]);
    c
}

/// A film's frames from some place on, one a video frame: `w * h * 3`
/// bytes of RGB, as they lie on the panel.
type Frames = Box<dyn FnMut() -> Option<Vec<u8>>>;

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What to open of a film: from (ms), its size on the panel, turned.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Open {
    from: u64,
    w: usize,
    h: usize,
    turned: bool,
    fps: u32,
}

fn by_ffmpeg(path: &Path, o: Open) -> Option<Frames> {
    // Opened a little before: the picture on the glass at `from` began
    // before it. Its time is then the video's own, that picture's under 0.
    let start = o.from.saturating_sub(250);
    let lead = (o.from - start) as f64 / 1000.0;
    let (sw, sh) = if o.turned { (o.h, o.w) } else { (o.w, o.h) };
    // (round=up: a picture is shown from the first refresh at or after its
    // own time, never early; the X51v's planes are BT.601)
    let mut chain = format!(
        "setpts=PTS-{lead:.3}/TB,fps=fps={}:start_time=0:round=up,scale={sw}:{sh}:flags=bicubic:in_color_matrix=bt601",
        o.fps
    );
    if o.turned {
        // its top at the panel's left
        chain.push_str(",transpose=2");
    }
    let mut child = tool("ffmpeg")
        .args(["-nostdin", "-threads", "2", "-noautorotate"])
        .args(["-ss", &format!("{:.3}", start as f64 / 1000.0)])
        .arg("-i")
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-sn", "-vf", &chain])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let running = Running(child);
    let mut next = move || {
        let _held = &running;
        let mut px = vec![0u8; o.w * o.h * 3];
        out.read_exact(&mut px).ok()?;
        Some(px)
    };
    let first = next()?;
    let mut first = Some(first);
    Some(Box::new(move || first.take().or_else(&mut next)))
}

#[cfg(windows)]
fn by_windows(path: &Path, o: Open) -> Option<Frames> {
    let (sw, sh) = if o.turned { (o.h, o.w) } else { (o.w, o.h) };
    let mut film = super::crop::Film::open(path, o.from).ok()?;
    let mut k = 0;
    let mut next = move || {
        let at = o.from + k * 1000 / u64::from(o.fps);
        k += 1;
        let px = film.at(at, sw, sh).ok()??;
        Some(if o.turned { turn(&px, sw, sh) } else { px })
    };
    let first = next()?;
    let mut first = Some(first);
    Some(Box::new(move || first.take().or_else(&mut next)))
}

#[cfg(not(windows))]
fn by_windows(_: &Path, _: Open) -> Option<Frames> {
    None
}

/// A picture `w` x `h` with its top put at the left.
#[cfg(windows)]
fn turn(px: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(px.len());
    for x in (0..w).rev() {
        for y in 0..h {
            let i = (y * w + x) * 3;
            out.extend_from_slice(&px[i..i + 3]);
        }
    }
    out
}

/// `ms` of a film's sound from `from`, stereo at `rate`.
fn sound(path: &Path, from: u64, ms: u64, rate: u32) -> Option<Vec<i16>> {
    let secs = |ms: u64| format!("{:.3}", ms as f64 / 1000.0);
    let by_ffmpeg = || {
        let out = tool("ffmpeg")
            .args(["-nostdin", "-ss", &secs(from), "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-vn", "-sn", "-t", &secs(ms)])
            // (a sound that begins late in the film keeps its place)
            .args([
                "-af",
                &format!("aresample={rate}:async=1:first_pts=0"),
                "-ac",
                "2",
            ])
            .args(["-f", "s16le", "pipe:1"])
            .output()
            .ok()?;
        let pcm: Vec<i16> = out
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        (!pcm.is_empty()).then_some(pcm)
    };
    let mut pcm = by_ffmpeg().or_else(|| by_windows_sound(path, from, ms, rate))?;
    pcm.truncate((ms * u64::from(rate) / 1000) as usize * 2);
    // (a song's level in the video)
    for v in &mut pcm {
        *v = (i32::from(*v) * 7 / 10) as i16;
    }
    Some(pcm)
}

#[cfg(windows)]
fn by_windows_sound(path: &Path, from: u64, ms: u64, rate: u32) -> Option<Vec<i16>> {
    let (r, samples) = super::crop::sound_of(path, from, ms).ok()??;
    let s = crate::game::Sound {
        rate: r,
        channels: 2,
        samples,
    };
    Some(super::stereo_at(&s, rate))
}

#[cfg(not(windows))]
fn by_windows_sound(_: &Path, _: u64, _: u64, _: u32) -> Option<Vec<i16>> {
    None
}

/// A film's length, ms.
fn length(path: &Path) -> Option<u64> {
    let out = tool("ffprobe")
        .args(["-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    let s: f64 = String::from_utf8(out.stdout).ok()?.trim().parse().ok()?;
    Some((s * 1000.0) as u64)
}

/// How far apart two places may be and be the same one, ms: a change that
/// moved nothing (the bar's) says the place again, to the X51v's rounding.
/// The sound isn't cut for it.
const SAME: u64 = 40;
/// How far a run of pictures may be from the place asked for, ms: past it
/// the film is opened again right there (0.1 s of work, at a change only).
const NEAR: u64 = 5;

/// A film's file played.
struct Reel {
    path: PathBuf,
    name: String,
    length: Option<u64>,
    open: Option<(Open, Frames)>,
    /// Frames taken since it was opened.
    taken: u64,
    /// The last one, and the place it was asked for.
    last: Option<(u64, Vec<u8>)>,
}

impl Reel {
    fn new(path: PathBuf, name: String) -> Self {
        Self {
            length: length(&path),
            path,
            name,
            open: None,
            taken: 0,
            last: None,
        }
    }

    /// The picture on the glass at `pos` ms, `o.w` x `o.h`.
    fn at(&mut self, pos: u64, w: usize, h: usize, turned: bool, fps: u32) -> Option<&[u8]> {
        let same = self
            .open
            .as_ref()
            .is_some_and(|(o, _)| (o.w, o.h, o.turned) == (w, h, turned));
        if same && self.last.as_ref().is_some_and(|l| l.0 == pos) {
            return self.last.as_ref().map(|l| &l.1[..]);
        }
        let on = self.open.as_ref().filter(|_| same).is_some_and(|(o, _)| {
            (o.from + self.taken * 1000 / u64::from(fps)).abs_diff(pos) <= NEAR
        });
        if !on {
            let o = Open {
                from: pos,
                w,
                h,
                turned,
                fps,
            };
            self.taken = 0;
            self.open = by_ffmpeg(&self.path, o)
                .or_else(|| by_windows(&self.path, o))
                .map(|f| (o, f));
            // (past its end: its last picture stays, as on the X51v)
            if self.open.is_none() && !same {
                self.last = None;
            }
        }
        self.taken += 1;
        if let Some(px) = self.open.as_mut().and_then(|(_, f)| f()) {
            self.last = Some((pos, px));
        }
        self.last.as_ref().map(|l| &l.1[..])
    }
}

/// The films of a recording, put into its video.
pub struct Films {
    changes: Vec<Change>,
    /// Each change's film: its place in `reels`.
    of: Vec<Option<usize>>,
    reels: Vec<Reel>,
    /// The full screen's bar, while the film has the full screen.
    slide: Option<Slide>,
    fps: u32,
    dark: bool,
}

/// What is told to find a film's file: where it is, if it is here.
pub type Find<'a> = &'a dyn Fn(&Change) -> Option<PathBuf>;

impl Films {
    /// The films `changes` tell of, their files found by `find`.
    #[must_use]
    pub fn new(changes: Vec<Change>, find: Find<'_>, fps: u32) -> Self {
        let mut known: Vec<(usize, Option<usize>)> = Vec::new();
        let mut reels = Vec::new();
        let mut of = Vec::new();
        for (k, c) in changes.iter().enumerate() {
            if c.state == 0 || c.path.is_empty() {
                of.push(None);
                continue;
            }
            if let Some(&(_, r)) = known.iter().find(|(i, _)| changes[*i].same_file(c)) {
                of.push(r);
                continue;
            }
            let r = match find(c) {
                Some(path) => {
                    eprintln!("legacysync: the film {} is {}", c.name(), path.display());
                    reels.push(Reel::new(path, c.name()));
                    Some(reels.len() - 1)
                }
                None => {
                    eprintln!(
                        "legacysync: the film {} is on no drive here: not in the video yet",
                        c.name()
                    );
                    lack(Lack::Film(Change {
                        flags: c.flags & 8,
                        size: c.size,
                        path: c.path.clone(),
                        ..Change::default()
                    }));
                    None
                }
            };
            known.push((k, r));
            of.push(r);
        }
        Self {
            changes,
            of,
            reels,
            slide: None,
            fps,
            dark: false,
        }
    }

    /// The films' sounds: each one's place in the recording (ms), stereo.
    #[must_use]
    pub fn sounds(&self, end: u64, rate: u32) -> Vec<(u64, Vec<i16>)> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < self.changes.len() {
            let c = &self.changes[k];
            let first = k;
            k += 1;
            let Some(reel) = self.of[first].filter(|_| c.state == 1) else {
                continue;
            };
            // (a change that moved nothing, the full screen or its bar,
            // is no cut in the sound)
            while self.changes.get(k).is_some_and(|n| {
                n.state == 1 && n.same_file(c) && u64::from(n.at).abs_diff(c.pos(n.t)) <= SAME
            }) {
                k += 1;
            }
            let until = self.changes.get(k).map_or(end, |n| n.t);
            let path = &self.reels[reel].path;
            if let Some(pcm) = sound(path, u64::from(c.at), until.saturating_sub(c.t), rate) {
                out.push((c.t, pcm));
            }
        }
        out
    }

    /// Whether any film plays with its file here (its sound may be wanted).
    #[must_use]
    pub fn any(&self) -> bool {
        !self.reels.is_empty()
    }

    fn now(&self, t: u64) -> Option<usize> {
        let k = self.changes.partition_point(|c| c.t <= t).checked_sub(1)?;
        (self.changes[k].seen() && self.of[k].is_some()).then_some(k)
    }

    /// Whether a film is on the glass at `t` (ms into the recording).
    #[must_use]
    pub fn shown(&self, t: u64) -> bool {
        self.now(t).is_some()
    }

    /// The film at `t` put into `screen`, the OS's as replayed, under what
    /// the OS drew over it (`glass`).
    pub fn put(&mut self, t: u64, screen: &mut [u8], glass: Option<&[u8]>) {
        let Some(k) = self.now(t) else {
            self.slide = None;
            return;
        };
        let c = self.changes[k].clone();
        // (a frame of the video stands for its whole 33 ms: the picture due
        // in the middle of it, so none is early or late by more than half)
        let half = if c.state == 1 {
            500 / u64::from(self.fps)
        } else {
            0
        };
        let pos = c.pos(t) + half;
        let [x0, y0, w, h] = c.place.map(usize::from);
        let Some(reel) = self.of[k].and_then(|r| self.reels.get_mut(r)) else {
            return;
        };
        let part = reel.length.filter(|&l| l > 0);
        let pos = part.map_or(pos, |l| pos.min(l));
        let Some(px) = reel.at(pos, w, h, c.turned(), self.fps) else {
            if !core::mem::replace(&mut self.dark, true) {
                let why = format!(
                    "The film {} couldn't be read on this PC: its picture isn't in the video",
                    c.name()
                );
                eprintln!("legacysync: {why}");
                lack(Lack::Said(why));
            }
            return;
        };
        if c.full() {
            screen.fill(0);
        }
        let r = PAGE;
        let win = |x: usize, y: usize| -> u32 {
            if c.full() {
                return 255;
            }
            let (rx, ry) = (usize::from(r.x), usize::from(r.y));
            if x < rx || y < ry || x >= rx + usize::from(r.w) || y >= ry + usize::from(r.h) {
                return 0;
            }
            match glass {
                Some(g) => u32::from(g[(y - ry) * usize::from(r.w) + x - rx]),
                None => 0,
            }
        };
        for y in 0..h {
            for x in 0..w {
                let a = win(x0 + x, y0 + y);
                if a == 0 {
                    continue;
                }
                let (i, o) = ((y * w + x) * 3, ((y0 + y) * W + x0 + x) * 3);
                // (nothing over it: the plane alone, without what little the
                // page's black is off black)
                if a == 255 {
                    screen[o..o + 3].copy_from_slice(&px[i..i + 3]);
                    continue;
                }
                for n in 0..3 {
                    let v = u32::from(screen[o + n]) + (u32::from(px[i + n]) * a + 127) / 255;
                    screen[o + n] = v.min(255) as u8;
                }
            }
        }
        if !c.full() {
            self.slide = None;
            return;
        }
        let now = t as i64 * 1000;
        let (goal, since) = (if c.bar() { OUT } else { 0 }, c.t as i64 * 1000);
        // (there from the full screen's first picture, as on the X51v)
        let slide = self.slide.get_or_insert(Slide::at(goal));
        slide.to(goal, since);
        slide.go(now, OUT, 8);
        let out = slide.out();
        if out > 0 {
            let reel = &self.reels[self.of[k].unwrap_or(0)];
            draw_bar(screen, out, &reel.name, c.state == 1, pos, part);
        }
    }
}

/// What the full screen's bar slides out by, px (the X51v's `SLIDE`).
const OUT: usize = 96;

/// The full screen's bar over `screen`, `out` px of its way in: the Videos
/// app's own drawing, at 16 bits as its plane holds it.
fn draw_bar(screen: &mut [u8], out: usize, name: &str, playing: bool, pos: u64, long: Option<u64>) {
    use rp_app_videos::films::Line;
    let name = name.rsplit_once('.').map_or(name, |n| n.0);
    let time = |ms: u64| Line::<8>::NEW.time((ms / 1000) as u32).0;
    let times = long.map(|l| [time(pos.min(l)), time(l)]);
    let words: [&[u8]; 2] = match &times {
        Some([a, b]) => [a.get(), b.get()],
        None => [b"", b""],
    };
    let f = rp_today::shell_fonts();
    let fonts = rp_app::Fonts {
        ui: f.ui,
        label: f.label,
        big: f.big,
        num: f.num,
        title: f.title,
    };
    let b = bar::Bar {
        lay: &bar::FULL,
        fonts: &fonts,
        part: long.map_or(0, |l| (pos.min(l) * 1000 / l.max(1)) as u16),
        playing,
        words,
        name: name.as_bytes(),
        level: None,
        ring: None,
    };
    let (wide, high) = bar::FULL.size;
    let (left, top) = rp_app_videos::FULL_AT;
    let mut row = vec![0; usize::from(wide)];
    for y in 0..high {
        b.row(y, &mut row);
        let px = usize::from(left + y) + OUT - out;
        if px >= W {
            continue;
        }
        for (x, &p) in row.iter().enumerate() {
            let up = usize::from(wide) - 1 - x;
            let v = u32::from(bar::sixteen(p, y, up as u16));
            let a = v >> 12;
            let o = ((usize::from(top) + up) * W + px) * 3;
            for (n, s) in [8, 4, 0].into_iter().enumerate() {
                let d = u32::from(screen[o + n]);
                screen[o + n] = (((v >> s & 15) * 17 * a + d * (15 - a) + 7) / 15) as u8;
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use rp_capture::{Recorder, Sink, Space};
    use rp_draw::{Cmd, Frame, Rect};

    use super::super::mp4::Mp4;
    use super::*;

    struct File(Vec<u8>);
    impl Sink for File {
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
    }

    /// Film frame `n`'s grey: 8 steps a frame, the same again each 24.
    fn grey(n: u64) -> u8 {
        40 + (n % 24) as u8 * 8
    }

    /// A film of 160 x 120 at 30 frames a second, 6 s: frame n all
    /// [`grey`] but its top left corner white; a loud 100 ms at each
    /// second.
    fn film(dir: &str) -> (PathBuf, u32) {
        let dir =
            std::env::temp_dir().join(format!("legacysync-film-{dir}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Films")).unwrap();
        let mut m = Mp4::with_quality(160, 120, 30, 4_000_000, 95).unwrap();
        m.with_sound(44_100, 2).unwrap();
        for n in 0..180u64 {
            let mut px = vec![grey(n); 160 * 120 * 3];
            for y in 0..40 {
                px[y * 480..y * 480 + 150].fill(255);
            }
            m.frame(&px).unwrap();
            let pcm: Vec<i16> = (0..1470u64)
                .flat_map(|i| {
                    let on = n % 30 < 3;
                    let v = if on && i / 25 % 2 == 0 { 12_000 } else { 0 };
                    [v, v]
                })
                .collect();
            m.sound(&pcm);
        }
        let b = m.finish().unwrap();
        std::fs::write(dir.join("Films").join("a film.mp4"), &b).unwrap();
        (dir, b.len() as u32)
    }

    fn event_of(state: u8, flags: u8, place: [u16; 4], at: u32, size: u32) -> Vec<u8> {
        let mut d = vec![state, flags];
        for v in place {
            d.extend(v.to_le_bytes());
        }
        d.extend(at.to_le_bytes());
        d.extend(size.to_le_bytes());
        d.extend(b"/Films/a film.mp4");
        d
    }

    const UPRIGHT: [u16; 4] = [60, 112, 360, 270];
    const WHOLE: [u16; 4] = [0, 0, 480, 640];

    /// A recording: the Videos page (a colour, the film's window black),
    /// half a shadow over the window's left half from 1,000 ms on; the film
    /// from 500 ms, as `says`.
    fn recording(says: &[(u64, Vec<u8>)]) -> Vec<u8> {
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        let wall = vec![0u8; rp_today::WALLPAPER_BYTES];
        rec.event(0, event::WALLPAPER, &wall, &mut file);
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        let mut says = says.iter().peekable();
        for (t, glass) in [(100u64, false), (1_000, true), (9_000, true)] {
            while let Some((at, d)) = says.next_if(|s| s.0 < t) {
                rec.event(*at, event::FILM, d, &mut file);
            }
            let mut f = Frame::new();
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Fill {
                r: Rect::new(0, 0, 480, 640),
                color: 0xFF20_4060,
            });
            f.push(Cmd::Fill {
                r: PAGE,
                color: rp_app::kit::keep(0xFF00_0000),
            });
            if glass {
                f.push(Cmd::Tint {
                    r: Rect::new(0, 100, 240, 100),
                    color: 0x8000_0000,
                });
            }
            rec.frame(t, &f, 0..0, &words, &mut file);
        }
        rec.end(9_100, &mut file);
        file.0
    }

    fn at(s: &[u8], x: usize, y: usize) -> i32 {
        i32::from(s[(y * W + x) * 3 + 1])
    }

    /// The film's own pictures lie in its place, the one that is due and no
    /// other, under what the page draws over it; paused it stands, sought
    /// it is where it was sent, closed it is gone.
    #[test]
    fn a_film_is_under_what_the_page_draws_and_shows_the_picture_that_is_due() {
        let (dir, size) = film("under");
        let e = |s, at| event_of(s, 0, UPRIGHT, at, size);
        let file = recording(&[
            (500, e(1, 0)),
            (2_000, e(2, 1_500)),
            (3_000, e(1, 4_000)),
            (4_000, e(0, 5_000)),
        ]);
        let s = super::super::screens(&file, None, super::super::new_pics()).unwrap();
        assert!(s.glass.len() == s.shots.len() && !s.glass.is_empty());
        let find = |c: &Change| crate::recordings::film_file(std::slice::from_ref(&dir), c);
        let mut films = Films::new(changes(&file).unwrap(), &find, 30);
        let (times, mut reel) = (s.shots.times(), s.shots.reel());
        let mut show = |t: u64| {
            let k = times.partition_point(|&at| at <= t) - 1;
            let mut px = reel.at(k).unwrap().to_vec();
            films.put(t, &mut px, s.glass[k].as_ref().map(|g| &g[..]));
            px
        };
        let close =
            |a: i32, b: i32, what: &str| assert!((a - b).abs() <= 5, "{what}: {a}, not {b}");
        // (each time a few ms into a film frame's own time)
        for (t, frame) in [
            (505, 0),
            (605, 3),
            (705, 6),
            (2_500, 45),
            (3_005, 120),
            (3_505, 135),
        ] {
            let px = show(t);
            let want = i32::from(grey(frame));
            close(at(&px, 380, 330), want, &format!("the film at {t}"));
            close(at(&px, 20, 330), 0, "beside the film: the page's black");
            close(at(&px, 380, 60), 0x40, "above it: the page");
            if t > 1_000 {
                // the film dimmed by half there
                close(at(&px, 200, 190), want / 2, "under the glass");
            }
        }
        let gone = show(4_500);
        close(at(&gone, 380, 330), 0, "closed");
        drop(films);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Both readers give the same picture for the same time, upright and
    /// turned (its top at the panel's left).
    #[test]
    fn windows_reader_and_ffmpeg_show_the_same_pictures() {
        let (dir, _) = film("readers");
        let path = dir.join("Films").join("a film.mp4");
        for turned in [false, true] {
            let o = Open {
                from: 1_505,
                w: 120,
                h: if turned { 160 } else { 90 },
                turned,
                fps: 30,
            };
            let readers = [by_windows(&path, o), by_ffmpeg(&path, o)];
            assert!(readers[0].is_some(), "Windows' own");
            // (FFmpeg only where the PC has it)
            for mut r in readers.into_iter().flatten() {
                for n in 45..60 {
                    let px = r().unwrap();
                    let g = |x: usize, y: usize| i32::from(px[(y * o.w + x) * 3]);
                    let want = i32::from(grey(n));
                    assert!((g(100, 20) - want).abs() <= 5, "frame {n}: {}", g(100, 20));
                    let corner = if turned { g(5, 155) } else { g(5, 5) };
                    assert!(corner > 245, "the corner: {corner}");
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The full screen: nothing of the page, the film turned, its bar in
    /// and out; the sound goes on through the change without a cut, and
    /// each second's beat is where the film's picture has it.
    #[test]
    fn the_full_screen_has_the_turned_film_and_its_bar_and_the_sound_no_cut() {
        let (dir, size) = film("full");
        let file = recording(&[
            (500, event_of(1, 0, UPRIGHT, 250, size)),
            (1_500, event_of(1, 7, WHOLE, 1_252, size)),
            (3_000, event_of(1, 3, WHOLE, 2_748, size)),
            (4_000, event_of(2, 3, WHOLE, 3_750, size)),
        ]);
        let find = |c: &Change| crate::recordings::film_file(std::slice::from_ref(&dir), c);
        let mut films = Films::new(changes(&file).unwrap(), &find, 30);
        let page = vec![77u8; W * H * 3];
        let mut show = |t: u64| {
            let mut px = page.clone();
            films.put(t, &mut px, None);
            px
        };
        let with = show(1_600);
        assert!(at(&with, 20, 630) > 245, "its top left at the panel's foot");
        assert!((at(&with, 240, 100) - i32::from(grey(41))).abs() <= 5);
        let _ = show(3_000);
        let without = show(3_300);
        let plain = i32::from(grey(91));
        let odd = |px: &[u8], v: i32| {
            (12..628)
                .filter(|&y| (at(px, 430, y) - v).abs() > 8)
                .count()
        };
        assert!(odd(&with, i32::from(grey(41))) > 400, "the bar in");
        assert_eq!(odd(&without, plain), 0, "the bar out");
        let all = films.sounds(9_100, 44_100);
        assert_eq!(all.len(), 1, "one sound, not three");
        let (t, pcm) = &all[0];
        assert_eq!((*t, pcm.len() / 2), (500, 3_500 * 441 / 10));
        // the beats of the film's seconds 1, 2 and 3 at 1,250, 2,250 and
        // 3,250 ms: 750 ms and on into the sound
        let loud = |ms: usize| {
            let a = ms * 441 / 10 * 2;
            pcm[a..a + 882]
                .iter()
                .map(|v| i32::from(v.unsigned_abs()))
                .max()
                .unwrap()
                > 3_000
        };
        for s in [750, 1_750, 2_750] {
            assert!(
                !loud(s - 15) && loud(s + 5) && loud(s + 80) && !loud(s + 125),
                "{s}"
            );
        }
        drop(films);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A film whose file isn't here, or is another film of its name, isn't
    /// put in, and the app is told; a path out of the card is refused; one
    /// copied from the card is the card's to the byte.
    #[test]
    fn a_film_not_here_is_said_and_never_another_in_its_place() {
        let (dir, size) = film("missing");
        let c = |size, path: &[u8]| Change {
            state: 1,
            place: UPRIGHT,
            size,
            path: path.to_vec(),
            ..Change::default()
        };
        let find = |c: &Change| crate::recordings::film_file(std::slice::from_ref(&dir), c);
        assert!(find(&c(size, b"/Films/a film.mp4")).is_some());
        let _one = one_video();
        let _ = take_lacks();
        // two not here, one of them twice: both are told, once each
        let gone = [
            c(size + 1, b"/Films/a film.mp4"),
            Change {
                flags: 8,
                ..c(7, b"/Movies/b.avi")
            },
            c(size + 1, b"/Films/a film.mp4"),
        ];
        let films = Films::new(gone.to_vec(), &find, 30);
        assert!(!films.shown(10) && !films.any());
        let told = take_lacks();
        let names: Vec<_> = told
            .iter()
            .map(|l| match l {
                Lack::Film(c) => (c.name(), c.cf()),
                l => panic!("{l:?}"),
            })
            .collect();
        assert_eq!(
            names,
            [("a film.mp4".into(), false), ("b.avi".into(), true)]
        );
        assert!(take_lacks().is_empty());
        // (letters that aren't ASCII, as the card's reader gives them)
        let real = dir.join("Films").join("Amélie 映画.mp4");
        std::fs::copy(dir.join("Films/a film.mp4"), &real).unwrap();
        assert_eq!(find(&c(size, b"/Films/Am?lie ??.mp4")), Some(real));
        assert!(find(&c(size + 1, b"/Films/Am?lie ??.mp4")).is_none());
        assert!(find(&c(size, b"/Films/Am?lie ???.mp4")).is_none());
        assert!(
            find(&c(size, b"/Films/? film.mp4")).is_none(),
            "an ASCII letter"
        );
        for bad in [&b"/../a film.mp4"[..], b"C:/Windows/win.ini", b""] {
            assert!(find(&c(0, bad)).is_none());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
