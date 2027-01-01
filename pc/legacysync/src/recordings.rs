//! The X51v's screen recordings taken from its card and made videos, and
//! LegacySync put in place on the PC (R554, R557, R620, R735). The window
//! and the `legacysync` commands both work through here.

use crate::capture::film::{Change, Lack};
use std::path::PathBuf;

/// The card's folder of recordings (`rp_today::rec`'s names).
const RECORDINGS: &str = "Recordings";
/// The game demos' folder on the card (the port's `-rpbase`, `valve`).
const DEMOS: &str = "rp-xash/game/valve";
/// What was received, one line a recording (`<size> <name>`), in the
/// folder they go to.
const RECEIVED: &str = "received.txt";

/// `legacysync receive`: the card found (or named), its new recordings
/// taken.
///
/// # Errors
/// As [`receive_from`].
pub fn receive(args: &[String]) -> Result<(), String> {
    let mut from = None;
    let mut to = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--from" => from = Some(drive_root(val()?)),
            "--to" => to = Some(PathBuf::from(val()?)),
            _ => return Err(format!("what is {a}?")),
        }
    }
    let from = match from {
        Some(f) => f,
        None => find_card()?,
    };
    let to = match to {
        Some(t) => t,
        None => videos()?.join("RetroPane"),
    };
    receive_from(&from, &to, &|_, _| ()).map(|_| ())
}

/// `from`'s new recordings received into `to` and made videos, `said` told
/// which of how many is being made: how many were new.
///
/// # Errors
/// The card or the folder couldn't be read or written.
pub fn receive_from(
    from: &std::path::Path,
    to: &std::path::Path,
    said: &dyn Fn(usize, usize),
) -> Result<usize, String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    eprintln!(
        "legacysync: the X51v's card is {}; recordings go to {}",
        from.display(),
        to.display()
    );
    match keep_game_files(from) {
        Ok(0) => {}
        Ok(n) => eprintln!("legacysync: the game's files kept on this PC ({n} changed)"),
        Err(e) => eprintln!("legacysync: the game's files couldn't be kept on this PC: {e}"),
    }
    let book = to.join(RECEIVED);
    let mut received = std::fs::read_to_string(&book).unwrap_or_default();
    let mut found: Vec<(String, u64)> = Vec::new();
    let dir = from.join(RECORDINGS);
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().into_owned();
        if name.to_ascii_lowercase().ends_with(".rpcap") {
            found.push((name, e.metadata().map_err(|e| e.to_string())?.len()));
        }
    }
    found.sort();
    let fresh = found
        .iter()
        .filter(|(n, s)| !received.lines().any(|l| l == format!("{s} {n}")))
        .count();
    let mut new = 0;
    for (name, size) in &found {
        let line = format!("{size} {name}");
        if received.lines().any(|l| l == line) {
            continue;
        }
        new += 1;
        said(new, fresh);
        eprintln!("legacysync: receiving {name} ({} KB)", size / 1024);
        let rpcap = to.join(name);
        let bytes = copy_checked(&dir.join(name), &rpcap)?;
        // The demos its games name, each part (`<name>-1.dem` and on).
        let games = crate::capture::games(&bytes)?;
        let mut demos = 0;
        for (_, game) in &games {
            for part in 0.. {
                let file = if part == 0 {
                    format!("{game}.dem")
                } else {
                    format!("{game}-{part}.dem")
                };
                let src = from.join(DEMOS).join(&file);
                if !src.exists() {
                    break;
                }
                copy_checked(&src, &to.join(&file))?;
                demos += 1;
            }
            // an old program's, beside the recording itself (R1351)
            let old = format!("{game}.rpop");
            if on_card(&dir, &old)?.is_some() {
                copy_checked(&dir.join(&old), &to.join(&old))?;
            }
            // R624: the game's inputs' tape, beside the runner
            // (`rp-xash/<name>.rpin`)
            let tape = format!("{game}.rpin");
            let src = from.join("rp-xash").join(&tape);
            if src.exists() {
                copy_checked(&src, &to.join(&tape))?;
            }
        }
        // (one that won't make a video is still received, and booked)
        if let Err(e) = make_video(&rpcap, &bytes, &games, demos, from) {
            eprintln!(
                "legacysync: {} couldn't be made a video: {e}",
                rpcap.display()
            );
        }
        received.push_str(&line);
        received.push('\n');
        std::fs::write(&book, &received).map_err(|e| format!("{}: {e}", book.display()))?;
    }
    late_tapes(&dir, to)?;
    eprintln!(
        "legacysync: {} recording(s) on the card, {new} new, received into {}",
        found.len(),
        to.display()
    );
    Ok(new)
}

/// `name`'s size in the card's folder `dir`, `None` if it isn't there.
///
/// # Errors
/// The card can't say: gone, or not answering. "Not there" is only believed
/// of a folder that can still be read (the owner's recording of 2026-12-30
/// came with none of its seven games: the card was asked while it changed
/// hands, a failed look was taken for "no such file", and the video was made
/// and booked without them).
fn on_card(dir: &std::path::Path, name: &str) -> Result<Option<u64>, String> {
    match std::fs::metadata(dir.join(name)) {
        Ok(m) => Ok(Some(m.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut there = std::fs::read_dir(dir)
                .map_err(|e| format!("the card went away: {}: {e}", dir.display()))?;
            match there.next() {
                Some(Ok(_)) => Ok(None),
                _ => Err(format!("the card went away: {} is empty", dir.display())),
            }
        }
        Err(e) => Err(format!("{}: {e}", dir.join(name).display())),
    }
}

/// The recording an old program's tape is of: `rec-20261230-101935b.rpop` is
/// the second game in `Screen Recording 2026-12-30 101935`.
fn tape_of(name: &str) -> Option<String> {
    let t = name.strip_prefix("rec-")?.strip_suffix(".rpop")?;
    let t = t.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let (day, time) = t.split_once('-')?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (day.len() == 8 && time.len() == 6 && digits(day) && digits(time)).then(|| {
        format!(
            "Screen Recording {}-{}-{} {time}",
            &day[..4],
            &day[4..6],
            &day[6..]
        )
    })
}

/// The tapes on the card (`dir`) that a recording already in `to` came
/// without: received, and that recording made a video again, with its games.
/// (A recording no longer in `to` was thrown away: nothing of it comes.)
fn late_tapes(dir: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    let mut again: Vec<String> = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(of) = tape_of(&name) else { continue };
        let size = e.metadata().map_err(|e| e.to_string())?.len();
        let here = std::fs::metadata(to.join(&name)).map_or(0, |m| m.len());
        if size == 0 || size == here || !to.join(format!("{of}.rpcap")).exists() {
            continue;
        }
        eprintln!("legacysync: receiving {name} ({} KB), late", size / 1024);
        copy_checked(&e.path(), &to.join(&name))?;
        let _ = std::fs::remove_file(to.join(format!("{name}.part")));
        if !again.contains(&of) {
            again.push(of);
        }
    }
    if again.is_empty() {
        return Ok(());
    }
    render_again(to, None, Some(&again), &mut |_, _| true).map(|_| ())
}

/// `rpcap` (its bytes `bytes`, its games `games`, `demos` of their demo
/// files beside it or on `card`) made a video beside it: MP4 (R557: the
/// 4-minute recording 12.0 MB, against the .avi's 50.2 MB), the .avi if
/// Windows' encoder can't make it. What was made.
fn make_video(
    rpcap: &std::path::Path,
    bytes: &[u8],
    games: &[(u64, String)],
    demos: usize,
    card: &std::path::Path,
) -> Result<PathBuf, String> {
    // (R894: counted whichever way the recording came, the card's, the
    // link's or Render's, for the window's "Making the video")
    MAKING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    unthrottled();
    let _one = crate::capture::film::one_video();
    let _ = crate::capture::film::take_lacks();
    let made = make_video_now(rpcap, bytes, games, demos, card);
    let lacks = crate::capture::film::take_lacks();
    if made.is_ok()
        && let Some(p) = rpcap
            .file_stem()
            .and_then(|s| film_note(&s.to_string_lossy()))
    {
        if lacks.is_empty() {
            let _ = std::fs::remove_file(&p);
        } else {
            let _ = p.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&p, note_of(&lacks));
        }
    }
    crate::capture::rendered();
    MAKING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    made
}

/// The calling thread kept out of Windows 11's efficiency mode (EcoQoS:
/// slow cores at a low clock for a program with no window in front):
/// 2026-12-19, LegacySync hidden by the clock took 4.5 minutes to make a
/// video its command line made in 77 s at low priority, one core busy
/// throughout. Each thread that makes a video says so for itself.
#[allow(unsafe_code)]
pub fn unthrottled() {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct State {
            version: u32,
            control: u32,
            state: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut core::ffi::c_void;
            fn SetThreadInformation(
                thread: *mut core::ffi::c_void,
                class: i32,
                info: *const core::ffi::c_void,
                size: u32,
            ) -> i32;
        }
        // THREAD_POWER_THROTTLING_CURRENT_VERSION, EXECUTION_SPEED, off
        let s = State {
            version: 1,
            control: 1,
            state: 0,
        };
        // SAFETY: ThreadPowerThrottling (3) with its own struct, sized.
        unsafe {
            SetThreadInformation(
                GetCurrentThread(),
                3,
                (&raw const s).cast(),
                size_of::<State>() as u32,
            );
        }
    }
}

/// Videos being made now (R894).
static MAKING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// R898: the recording whose video is being made: its start, local wall
/// ms, from its name (a stream's sound is found by it).
static STARTED: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// How far this PC's clock is ahead of the X51v's (ms), once a stream of
/// the recording being made has shown it (R1076).
static LATE: std::sync::Mutex<Option<i64>> = std::sync::Mutex::new(None);

/// The recording `rpcap`'s video is made next.
pub fn use_start(rpcap: &std::path::Path) {
    #[cfg(windows)]
    let t = rpcap
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(crate::stream::tee::started);
    #[cfg(not(windows))]
    let t = {
        let _ = rpcap;
        None
    };
    if let Ok(mut s) = STARTED.lock() {
        *s = t;
    }
    if let Ok(mut l) = LATE.lock() {
        *l = None;
    }
}

/// The streamed sound `t` ms into the recording being made a video, `at`
/// ms into its playing, `ms` of it: from the stream kept, and from then on
/// from this span's own copy (R1081: the streams are kept three days, and
/// a video made again after that had lost its Spotify).
fn stream_at(t: u64, at: u64, ms: u64) -> Option<Vec<u8>> {
    let start = (*STARTED.lock().ok()?)?;
    let name = format!("stream {start} {t}.aac");
    let kept = songs_kept();
    if let Some(b) = kept
        .as_ref()
        .and_then(|d| std::fs::read(d.join(&name)).ok())
    {
        return Some(b);
    }
    let b = stream_kept(start, t, at, ms)?;
    if let Some(d) = kept {
        keep_song(&d, &name, &b);
    }
    Some(b)
}

fn stream_kept(start: u64, t: u64, at: u64, ms: u64) -> Option<Vec<u8>> {
    #[cfg(windows)]
    return crate::stream::tee::from(
        (start + t).saturating_sub(at),
        start + t,
        ms,
        &mut *LATE.lock().ok()?,
    );
    #[cfg(not(windows))]
    {
        let _ = (start, t, at, ms);
        None
    }
}

/// Videos being made now, however their recordings came (R894).
#[must_use]
pub fn making() -> u32 {
    MAKING.load(std::sync::atomic::Ordering::Relaxed)
}

fn make_video_now(
    rpcap: &std::path::Path,
    bytes: &[u8],
    games: &[(u64, String)],
    demos: usize,
    card: &std::path::Path,
) -> Result<PathBuf, String> {
    crate::capture::use_card(card);
    use_start(rpcap);
    let mut avi = rpcap.with_extension("mp4");
    let started = std::time::Instant::now();
    // (R1351: the old programs' own; with a port's demo too, it is made
    // with the port's PC build below, which takes them up itself)
    let dir = rpcap.parent().unwrap_or(std::path::Path::new("."));
    let olds = if demos == 0 {
        crate::oldgame::beside(dir, games)
    } else {
        Vec::new()
    };
    let played = !games.is_empty() && demos > 0 && game_video(rpcap, &avi, card);
    if !played {
        let song = |p: &[u8]| song_file(Some(card), p);
        let make = |format, songs: crate::capture::Songs<'_>| {
            let mut sounds: Vec<_> = olds.iter().map(|o| o.1.sound.clone()).collect();
            crate::capture::video_from(
                crate::capture::replayed(bytes.to_vec())?,
                bytes,
                30,
                format,
                &mut |name| crate::oldgame::span(&olds, &mut sounds, name),
                songs,
            )
        };
        let format = crate::capture::Format::for_path(&avi, 92);
        let ff = crate::capture::video::by_ffmpeg();
        let video = make(format, &song).or_else(|e| {
            // (FFmpeg broke on the way: once more by Windows' own encoder)
            if ff && !crate::capture::video::by_ffmpeg() {
                eprintln!("legacysync: {e}: made again by Windows' own encoder");
                return make(format, &song);
            }
            Err(e)
        });
        let video = match video {
            Ok(v) => v,
            Err(e) => {
                eprintln!("legacysync: the MP4 couldn't be made ({e}): an .avi instead");
                avi = rpcap.with_extension("avi");
                make(crate::capture::Format::Avi(92), &crate::capture::no_songs)?
            }
        };
        put_video(&avi, &video)?;
        if games.len() > olds.len() {
            eprintln!(
                "legacysync: {} game span(s) in it ({demos} demo file(s) received): not played in, this PC has no RetroPane emulator; each holds the screen before the game",
                games.len() - olds.len()
            );
        }
    }
    eprintln!(
        "legacysync: made {} in {:.1} s",
        avi.display(),
        started.elapsed().as_secs_f32()
    );
    Ok(avi)
}

/// R842 (kit os-0041): every recording in `to` that has no video yet made
/// one now; a game's span played from its demos beside it, else from
/// `card` when the X51v's is here. `only`: the videos picked for Remake
/// (R1079), made again however new they are, the old one kept until the
/// new one is whole. `said(done, of)` after each; false stops. How many
/// were made.
///
/// # Errors
/// `to` can't be read, or a recording can't be made a video.
pub fn render_again(
    to: &std::path::Path,
    card: Option<&std::path::Path>,
    only: Option<&[String]>,
    said: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<usize, String> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(to)
        .map_err(|e| format!("{}: {e}", to.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("rpcap"))
        })
        .collect();
    all.sort();
    // (only a recording that has no video yet: 2026-12-24. Until R1081
    // also every video older than this program: each new LegacySync made
    // all of them again at one press, "rendering in a never ending loop",
    // and lost the sound of streams kept no longer. Remake is for those)
    all.retain(|p| match only {
        // ("<recording> with game.avi" and "(new)" are the recording's too)
        Some(names) => p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
            names
                .iter()
                .any(|n| n.strip_prefix(s).is_some_and(|r| !is_copy(r)))
        }),
        None => !has_video(p),
    });
    let mut made = 0;
    let mut wrong = None;
    for p in &all {
        if !said(made, all.len()) {
            break;
        }
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let games = crate::capture::games(&bytes)?;
        let demos = games
            .iter()
            .filter(|(_, g)| to.join(format!("{g}.dem")).exists())
            .count();
        let at = card.unwrap_or(to);
        // the video before it stays until the new one is whole (R1081)
        let drop = |but: Option<&std::path::Path>| {
            for ext in ["mp4", "avi"] {
                let old = p.with_extension(ext);
                if but != Some(old.as_path()) {
                    let _ = std::fs::remove_file(old);
                }
            }
        };
        let old = ["mp4", "avi"].map(|e| p.with_extension(e));
        let old = old.into_iter().find(|v| games.is_empty() && v.exists());
        crate::capture::use_old(old);
        let new = make_video(p, &bytes, &games, demos, at);
        crate::capture::use_old(None);
        match new {
            Ok(new) => drop(Some(&new)),
            Err(e) => {
                eprintln!("legacysync: {} couldn't be made a video: {e}", p.display());
                wrong = Some(e);
            }
        }
        made += 1;
    }
    said(made, all.len());
    match wrong {
        Some(e) if only.is_some() => Err(format!("A video couldn't be made again: {e}")),
        _ => Ok(made),
    }
}

/// What a cropped copy's name has after its video's (R1077).
const COPY: &str = " crop";
/// What a smaller copy's has (R1270).
const SMALLER: &str = " smaller";

/// Whether `name` is a copy made here of a video, not the video of a
/// recording: it is never made again from one.
#[must_use]
pub fn is_copy(name: &str) -> bool {
    [COPY, SMALLER].iter().any(|c| name.contains(c))
}

/// The first name free beside `video` for a copy of it.
fn copy_name(video: &std::path::Path, kind: &str) -> Result<PathBuf, String> {
    let stem = video.file_stem().ok_or("not a video")?.to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => format!("{stem}{kind}.mp4"),
            n => format!("{stem}{kind} {n}.mp4"),
        })
        .map(|n| video.with_file_name(n))
        .find(|p| !p.exists())
        .ok_or_else(|| "no name left for the copy".into())
}

/// `video` made smaller beside itself (R1270), the video left as it is;
/// the copy. Counted as a video being made, one at a time with the others.
///
/// # Errors
/// As [`crate::capture::smaller::make`].
pub fn smaller_copy(
    video: &std::path::Path,
    to: crate::capture::smaller::To,
) -> Result<PathBuf, String> {
    use std::sync::atomic::Ordering::Relaxed;
    MAKING.fetch_add(1, Relaxed);
    unthrottled();
    let made = {
        let _one = crate::capture::film::one_video();
        crate::capture::progress(1);
        let made = copy_name(video, SMALLER).and_then(|dst| {
            let said = |k: u32| crate::capture::progress(k.max(1));
            crate::capture::smaller::make(video, &dst, to, &said).map(|_| dst)
        });
        crate::capture::rendered();
        made
    };
    MAKING.fetch_sub(1, Relaxed);
    made
}

/// `video`'s part `cut` saved beside it as a copy of its own, the video
/// left as it is; the copy. `said`: how far, 0 to 1000.
///
/// # Errors
/// The video can't be read, or the copy can't be written.
#[cfg(windows)]
pub fn crop_copy(
    video: &std::path::Path,
    cut: crate::capture::crop::Cut,
    said: &dyn Fn(u32),
) -> Result<PathBuf, String> {
    unthrottled();
    let made = crate::capture::crop::copy(video, cut, said)?;
    let to = copy_name(video, COPY)?;
    std::fs::write(&to, made).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

/// Whether `rpcap` has a video, however old (an empty file is none).
fn has_video(rpcap: &std::path::Path) -> bool {
    ["mp4", "avi"]
        .iter()
        .any(|e| std::fs::metadata(rpcap.with_extension(e)).is_ok_and(|m| m.len() > 0))
}

/// R842: a recording coming over the link (the X51v's `rec` and `bit`
/// lines, `rp_player::upload`): put together in `<name>.part` in the
/// videos' folder, which a cut link leaves to go on from; whole, it is
/// booked as received (as from the card) and made a video on a thread of
/// its own, so the link's music never waits on it.
#[derive(Debug)]
pub struct Incoming {
    to: PathBuf,
    /// The one offered: its name, size, and the bytes held of it.
    now: Option<(String, u32, u32)>,
    /// Recordings taken whole this run (the window's count).
    took: u32,
    /// When the one offered began coming this time, and what was held
    /// then; when its last bytes came (R894: the window's progress).
    since: Option<(std::time::Instant, u32)>,
    last: Option<std::time::Instant>,
    /// Recordings taken whole and done with, for the notice (R894): the
    /// recording's name, and whether its video was made.
    done: std::sync::Arc<std::sync::Mutex<Vec<(String, bool)>>>,
}

/// A recording coming over the link, as the window shows it (R894).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Receiving {
    /// Its name, as it is kept.
    pub name: String,
    /// The bytes here of it.
    pub held: u32,
    /// Its size.
    pub size: u32,
    /// Bytes a second since it began coming this time (0: not known yet).
    pub rate: u32,
    /// Seconds since its last bytes came.
    pub quiet: u64,
}

impl Incoming {
    /// Recordings to go into `to`.
    #[must_use]
    pub fn new(to: PathBuf) -> Self {
        Self {
            to,
            now: None,
            took: 0,
            since: None,
            last: None,
            done: std::sync::Arc::default(),
        }
    }

    /// The recordings done with since last asked (R894's notice): each
    /// one's name, and whether its video was made (else it waits for
    /// Render).
    pub fn take_done(&self) -> Vec<(String, bool)> {
        self.done
            .lock()
            .map(|mut d| std::mem::take(&mut *d))
            .unwrap_or_default()
    }

    /// The recording coming now, if one is (not yet whole).
    #[must_use]
    pub fn receiving(&self) -> Option<Receiving> {
        let (name, size, held) = self.now.clone()?;
        if held >= size || !name.to_ascii_lowercase().ends_with(".rpcap") {
            return None;
        }
        let rate = self.since.map_or(0, |(t, h0)| {
            let s = t.elapsed().as_secs_f64();
            if s < 2.0 {
                0
            } else {
                (f64::from(held.saturating_sub(h0)) / s) as u32
            }
        });
        let quiet = self.last.map_or(0, |t| t.elapsed().as_secs());
        Some(Receiving {
            name,
            held,
            size,
            rate,
            quiet,
        })
    }

    /// Recordings taken whole since this began.
    #[must_use]
    pub const fn took(&self) -> u32 {
        self.took
    }

    /// The bytes held of `name` (`size` of them: it is here whole).
    fn held(&self, name: &str, size: u32) -> u32 {
        let book = std::fs::read_to_string(self.to.join(RECEIVED)).unwrap_or_default();
        if book.lines().any(|l| l == format!("{size} {name}")) {
            return size;
        }
        // (an old program's tape the cable brought is in no book; one whose
        // recording was thrown away here isn't wanted)
        if let Some(of) = tape_of(name)
            && (std::fs::metadata(self.to.join(name)).is_ok_and(|m| m.len() == u64::from(size))
                || (book.lines().any(|l| l.ends_with(&format!(" {of}.rpcap")))
                    && !self.to.join(format!("{of}.rpcap")).exists()))
        {
            return size;
        }
        std::fs::metadata(self.to.join(format!("{name}.part")))
            .map_or(0, |m| u32::try_from(m.len()).unwrap_or(0).min(size))
    }

    /// The X51v offered `name` (spaces as `%20`) of `size` bytes: what is
    /// held of it, for [`rp_hublink::Kind::Have`] (`None`: not a name of a
    /// recording, refused).
    pub fn offered(&mut self, name: &str, size: u32) -> Option<u32> {
        let name = name.replace("%20", " ");
        // a recording's name alone: nothing that climbs out of the folder
        let low = name.to_ascii_lowercase();
        let ok = (low.ends_with(".rpcap")
            || (low.starts_with("rec-")
                && [".dem", ".rpin", ".rpop"].iter().any(|e| low.ends_with(e))))
            && !name.contains(['/', '\\', ':'])
            && !name.starts_with('.')
            && name.len() <= 64;
        if !ok {
            self.now = None;
            return None;
        }
        std::fs::create_dir_all(&self.to).ok()?;
        let held = self.held(&name, size);
        if held < size {
            // (a part longer than the size offered: begun again)
            let part = self.to.join(format!("{name}.part"));
            if std::fs::metadata(&part).is_ok_and(|m| m.len() > u64::from(size)) {
                let _ = std::fs::remove_file(&part);
                self.now = Some((name, size, 0));
                return Some(0);
            }
        }
        self.since = Some((std::time::Instant::now(), held));
        self.last = None;
        self.now = Some((name, size, held));
        Some(held)
    }

    /// Bytes `data` (as `rp_hublink::live::words` writes them) of the one
    /// offered, from byte `from`: what to answer (`None`: nothing; the
    /// count held when they weren't where it stands, or when it is whole).
    pub fn bit(&mut self, from: u32, data: &str) -> Option<u32> {
        let (name, size, held) = self.now.clone()?;
        if from != held {
            return Some(held);
        }
        let mut b = Vec::with_capacity(data.len() * 3 / 4);
        if !rp_hublink::live::unwords(data, |x| b.push(x))
            || held as usize + b.len() > size as usize
        {
            return Some(held);
        }
        let part = self.to.join(format!("{name}.part"));
        let wrote = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &b));
        if wrote.is_err() {
            return Some(held);
        }
        let held = held + b.len() as u32;
        self.last = Some(std::time::Instant::now());
        self.now = Some((name.clone(), size, held));
        if held < size {
            return None;
        }
        // whole: in place, booked, made a video
        let rpcap = self.to.join(&name);
        if std::fs::rename(&part, &rpcap).is_err() {
            return Some(held);
        }
        let book = self.to.join(RECEIVED);
        let mut text = std::fs::read_to_string(&book).unwrap_or_default();
        text.push_str(&format!("{size} {name}\n"));
        let _ = std::fs::write(&book, text);
        self.took += 1;
        eprintln!(
            "legacysync: {name} received over the link ({} KB)",
            size / 1024
        );
        // (a game's demo and tape come before their recording: kept)
        // (a tape that comes after its recording: its video made again)
        let done = std::sync::Arc::clone(&self.done);
        if !name.to_ascii_lowercase().ends_with(".rpcap") {
            if let Some(of) = tape_of(&name)
                && self.to.join(format!("{of}.rpcap")).exists()
            {
                let to = self.to.clone();
                std::thread::spawn(move || {
                    let made =
                        render_again(&to, None, Some(std::slice::from_ref(&of)), &mut |_, _| true);
                    if let Err(e) = &made {
                        eprintln!("legacysync: {e}");
                    }
                    if let Ok(mut d) = done.lock() {
                        d.push((format!("{of}.rpcap"), made.is_ok()));
                    }
                });
            }
            return Some(size);
        }
        std::thread::spawn(move || {
            let made = std::fs::read(&rpcap)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    let games = crate::capture::games(&bytes)?;
                    let dir = rpcap
                        .parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_default();
                    let demos = games
                        .iter()
                        .filter(|(_, g)| dir.join(format!("{g}.dem")).exists())
                        .count();
                    make_video(&rpcap, &bytes, &games, demos, &dir)
                });
            if let Err(e) = &made {
                eprintln!(
                    "legacysync: {} couldn't be made a video: {e}",
                    rpcap.display()
                );
            }
            if let Ok(mut d) = done.lock() {
                d.push((name, made.is_ok()));
            }
        });
        Some(size)
    }
}

/// How often the drives are looked at for the X51v's card (s).
const WATCH_EVERY: u64 = 5;
/// While the card stays (docked in drive mode), how often it is looked at
/// again for recordings it didn't have (s).
const WATCH_AGAIN: u64 = 600;

/// R735 (2026-12-11): the X51v's card watched for; each time it comes
/// (the X51v in drive mode on its cable, or its card in a reader), its
/// new recordings received and made videos (`receive`), the folder opened
/// on the newest when there were new ones. Runs until stopped;
/// LegacySync's window does it by itself.
pub fn watch(args: &[String]) -> Result<(), String> {
    let mut to = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--to" => to = Some(it.next().ok_or("--to needs a value")?.clone()),
            _ => return Err(format!("what is {a}?")),
        }
    }
    let to = match to {
        Some(t) => PathBuf::from(t),
        None => videos()?.join("RetroPane"),
    };
    eprintln!(
        "legacysync: watching for the X51v's card every {WATCH_EVERY} s; videos go to {}",
        to.display()
    );
    let mut done_at: Option<std::time::Instant> = None;
    let mut waiting = Waiting::default();
    loop {
        let come = waiting.come(&to);
        if !come.is_empty()
            && let Err(e) = render_again(&to, None, Some(&come), &mut |_, _| true)
        {
            eprintln!("legacysync: {e}");
        }
        match find_card() {
            Ok(card) => {
                let due = done_at.is_none_or(|t| t.elapsed().as_secs() >= WATCH_AGAIN);
                if due {
                    let book = to.join(RECEIVED);
                    let before = std::fs::read_to_string(&book)
                        .unwrap_or_default()
                        .lines()
                        .count();
                    let args = [
                        "--from".to_owned(),
                        card.display().to_string(),
                        "--to".to_owned(),
                        to.display().to_string(),
                    ];
                    if let Err(e) = receive(&args) {
                        eprintln!("legacysync: {e}");
                    }
                    let after = std::fs::read_to_string(&book)
                        .unwrap_or_default()
                        .lines()
                        .count();
                    if after > before {
                        newest_shown(&to);
                    }
                    done_at = Some(std::time::Instant::now());
                }
            }
            // gone (or not yet come): the next time it comes is new
            Err(_) => done_at = None,
        }
        std::thread::sleep(std::time::Duration::from_secs(WATCH_EVERY));
    }
}

/// The folder opened in Explorer with the newest video picked.
fn newest_shown(to: &std::path::Path) {
    let newest = std::fs::read_dir(to).ok().and_then(|r| {
        r.flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.ends_with(".mp4") || n.ends_with(".avi")
            })
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path())
    });
    if let Some(v) = newest {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", v.display()))
            .spawn();
    }
}

/// Where `install` puts LegacySync: the user's own programs folder.
fn install_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?;
    Ok(PathBuf::from(base)
        .join("Programs")
        .join("RetroPane LegacySync"))
}

/// R735: LegacySync installed for the user, needing no checkout: this
/// program, its window and the game's PC DLLs (R620: a recording's game
/// played in on this PC) copied to the user's programs folder, and the
/// window's ball started at every sign-in (the user's Run key) and now. The
/// windowless watcher it took the place of is stopped and taken away.
pub fn install() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let here = exe.parent().ok_or("no folder for this program")?;
    let dir = install_dir()?;
    std::fs::create_dir_all(dir.join("game")).map_err(|e| format!("{}: {e}", dir.display()))?;
    // (one that runs holds its file)
    for name in ["legacysync-window.exe", "legacysync-watch.exe"] {
        let _ = std::process::Command::new("taskkill.exe")
            .args(["/F", "/IM", name])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = std::fs::remove_file(dir.join("legacysync-watch.exe"));
    for name in ["legacysync.exe", "legacysync-window.exe"] {
        let src = here.join(name);
        copy_checked(&src, &dir.join(name))?;
    }
    let dlls = crate::game::dll_dir(&exe).ok_or("no game DLLs to install (cargo xtask xash-pc)")?;
    let mut n = 0;
    for e in std::fs::read_dir(&dlls).map_err(|e| format!("{}: {e}", dlls.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        if e.file_type().is_ok_and(|t| t.is_file()) {
            copy_checked(&e.path(), &dir.join("game").join(e.file_name()))?;
            n += 1;
        }
    }
    let window = dir.join("legacysync-window.exe");
    let ok = std::process::Command::new("reg.exe")
        .args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "RetroPane LegacySync",
            "/t",
            "REG_SZ",
            "/d",
        ])
        .arg(format!("\"{}\" --hidden", window.display()))
        .arg("/f")
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("LegacySync couldn't be added to sign-in (reg add failed)".into());
    }
    let _ = std::process::Command::new(&window).spawn();
    eprintln!(
        "legacysync: installed in {} ({n} game files), its window started and set to start at sign-in",
        dir.display()
    );
    Ok(())
}

/// `X`, `X:` or `X:\` as the drive's root.
fn drive_root(d: &str) -> PathBuf {
    let d = d.trim_end_matches(['\\', '/']);
    if d.len() == 1 {
        PathBuf::from(format!("{d}:\\"))
    } else if d.len() == 2 && d.ends_with(':') {
        PathBuf::from(format!("{d}\\"))
    } else {
        PathBuf::from(d)
    }
}

/// The X51v's card: the one drive with recordings on it.
pub fn find_card() -> Result<PathBuf, String> {
    let mut cards = Vec::new();
    for l in b'D'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", l as char));
        let dir = root.join(RECORDINGS);
        let has = std::fs::read_dir(&dir).is_ok_and(|mut r| {
            r.any(|e| {
                e.is_ok_and(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".rpcap")
                })
            })
        });
        if has {
            cards.push(root);
        }
    }
    match &cards[..] {
        [one] => Ok(one.clone()),
        [] => Err("no X51v card found: put the X51v in drive mode on its cable (or its card in a reader), then run this again; or name it: --from I:".into()),
        many => Err(format!(
            "more than one drive has recordings ({}): name the X51v's with --from",
            many.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The PC's Videos folder.
pub fn videos() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("no home folder (USERPROFILE): name the folder with --to")?;
    Ok(PathBuf::from(home).join("Videos"))
}

/// `src` copied to `dst`, read back and compared byte for byte; its bytes.
pub fn copy_checked(src: &std::path::Path, dst: &std::path::Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
    std::fs::write(dst, &bytes).map_err(|e| format!("{}: {e}", dst.display()))?;
    let back = std::fs::read(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    if back != bytes {
        return Err(format!(
            "{} copied to {} but the copy differs: nothing kept from it",
            src.display(),
            dst.display()
        ));
    }
    Ok(bytes)
}

/// The video with its games played in, by the RetroPane checkout's
/// emulator (`cargo xtask rec-video`), when this PC has one
/// (`RETROPANE_ROOT`, or the checkout this program was built in): true if
/// it made `avi`.
/// A recording's video with its games played in (R620): on this PC, by
/// the game's own code built for it (`cargo xtask xash-pc`'s DLLs beside
/// LegacySync, or this checkout's), its files read from the card;
/// without them, by the emulator (a checkout's `cargo xtask rec-video`).
fn game_video(rpcap: &std::path::Path, avi: &std::path::Path, card: &std::path::Path) -> bool {
    match game_video_pc(rpcap, avi, card) {
        Ok(()) => return true,
        Err(e) => eprintln!("legacysync: the game's PC build couldn't play it in: {e}"),
    }
    game_video_emu(rpcap, avi)
}

/// R898: a song's file by its path on the X51v's card: from the card's
/// folder when it is here, else the file of that name in this PC's Music
/// (the songs came from there). A path that would leave the card (`..`)
/// is refused.
#[must_use]
pub fn song_file(card: Option<&std::path::Path>, path: &[u8]) -> Option<Vec<u8>> {
    // R898: a stream's span: the sound kept as LegacySync sent it
    if let Some(t) = path.strip_prefix(crate::capture::STREAM.as_bytes()) {
        let mut n = std::str::from_utf8(t)
            .ok()?
            .split(':')
            .map(|n| n.parse().ok());
        return stream_at(n.next()??, n.next()??, n.next()??);
    }
    let rel = String::from_utf8_lossy(path).replace('\\', "/");
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() || rel.split('/').any(|c| c == ".." || c.contains(':')) {
        return None;
    }
    let kept = songs_kept();
    if let Some(c) = card
        && let Ok(b) = std::fs::read(c.join(rel))
    {
        if let Some(d) = &kept {
            keep_song(d, rel, &b);
        }
        return Some(b);
    }
    if let Some(b) = kept.and_then(|d| std::fs::read(d.join(kept_name(rel))).ok()) {
        return Some(b);
    }
    let name = rel.rsplit('/').next()?;
    let music = std::path::PathBuf::from(std::env::var_os("USERPROFILE")?).join("Music");
    find_named(&music, name, 6)
}

/// Where the songs recordings played are kept on this PC (R1080): the
/// user took a song off the card, pressed Remake, and the video lost it.
fn songs_kept() -> Option<PathBuf> {
    // (a test's songs never in the owner's folder)
    if cfg!(test) {
        return None;
    }
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(base.join("RetroPane").join("LegacySync").join("songs-kept"))
}

/// The file of a film a recording played, on this PC: the copy kept from
/// an earlier video, else this PC's own of the same name and size, else
/// the one on a card (docked in drive mode, or in a reader; `cards`, the
/// likeliest first), copied here and compared with the card's.
pub fn film_file(cards: &[PathBuf], film: &Change) -> Option<PathBuf> {
    let rel = String::from_utf8_lossy(&film.path).replace('\\', "/");
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() || rel.split('/').any(|c| c == ".." || c.contains(':')) {
        return None;
    }
    let size = u64::from(film.size);
    let right = |p: &std::path::Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && (size == 0 || m.len() == size))
    };
    let kept = songs_kept().map(|d| d.with_file_name("films-kept"));
    if let Some(d) = &kept {
        forget_old(d);
        let p = d.join(format!("{size}~{}", kept_name(rel)));
        if size > 0 && right(&p) {
            // (used now: kept another month)
            if let Ok(f) = std::fs::File::options().write(true).open(&p) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            return Some(p);
        }
    }
    if size > 0 && !cfg!(test) {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        for dir in ["Videos", "Downloads", "Documents\\X51v", "Desktop"] {
            let Some(d) = home.as_ref().map(|h| h.join(dir)) else {
                break;
            };
            if let Some(p) = find_sized(&d, &film.name(), size, 6) {
                return Some(p);
            }
        }
    }
    let from = cards.iter().find_map(|c| {
        if rel.contains('?') {
            return film_on_card(c, rel, size);
        }
        Some(c.join(rel)).filter(|p| right(p))
    })?;
    let Some(d) = kept else { return Some(from) };
    let len = std::fs::metadata(&from).map_or(0, |m| m.len());
    let to = d.join(format!("{len}~{}", kept_name(rel)));
    match keep_film(&from, &to) {
        Ok(()) => Some(to),
        // (no room here: played from the card this once)
        Err(e) => {
            eprintln!("legacysync: the film {} couldn't be kept: {e}", film.name());
            Some(from)
        }
    }
}

/// `from` copied to `to`, compared byte for byte, and only then given its
/// name.
fn keep_film(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    use std::io::Read;
    let part = to.with_extension("part");
    let copy = || -> std::io::Result<bool> {
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::io::copy(
            &mut std::fs::File::open(from)?,
            &mut std::fs::File::create(&part)?,
        )?;
        let (mut a, mut b) = (std::fs::File::open(from)?, std::fs::File::open(&part)?);
        let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        loop {
            let n = a.read(&mut x)?;
            if n == 0 {
                return Ok(b.read(&mut y)? == 0);
            }
            if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
                return Ok(false);
            }
        }
    };
    let r = match copy() {
        Ok(true) => std::fs::rename(&part, to).map_err(|e| e.to_string()),
        Ok(false) => Err("the copy differs from the card's".into()),
        Err(e) => Err(e.to_string()),
    };
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

/// The films kept in `dir` that no video has used for 30 days, dropped:
/// copies of the card's, some hundred MB each.
fn forget_old(dir: &std::path::Path) {
    let month = std::time::Duration::from_secs(30 * 24 * 3600);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e.metadata().is_ok_and(|m| {
            m.is_file()
                && m.modified()
                    .is_ok_and(|t| t.elapsed().is_ok_and(|a| a > month))
        });
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Whether a file here is the one the X51v names `asked`: its card's reader
/// gives a letter that isn't ASCII as `?`, one for each UTF-16 unit.
fn named(real: &str, asked: &str) -> bool {
    let mut asked = asked.chars();
    real.encode_utf16()
        .all(|u| match (asked.next(), u8::try_from(u)) {
            (Some('?'), _) if u >= 0x80 => true,
            (Some(a), Ok(b)) => a.eq_ignore_ascii_case(&char::from(b)),
            _ => false,
        })
        && asked.next().is_none()
}

/// The file at `rel` on the card at `dir`, `size` bytes, its folders and
/// its name as [`named`].
fn film_on_card(dir: &std::path::Path, rel: &str, size: u64) -> Option<PathBuf> {
    let (first, rest) = rel
        .split_once('/')
        .map_or((rel, None), |(a, b)| (a, Some(b)));
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if !named(&e.file_name().to_string_lossy(), first) {
            continue;
        }
        let found = match rest {
            Some(rest) => film_on_card(&e.path(), rest, size),
            None => e
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == size)
                .then(|| e.path()),
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The first file named `name` (any case) and `size` bytes long under
/// `dir`, `depth` folders down at most; links not followed.
fn find_sized(dir: &std::path::Path, name: &str, size: u64, depth: u32) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_file()
            && named(&e.file_name().to_string_lossy(), name)
            && e.metadata().is_ok_and(|m| m.len() == size)
        {
            return Some(e.path());
        }
        if ft.is_dir()
            && depth > 0
            && let Some(p) = find_sized(&e.path(), name, size, depth - 1)
        {
            return Some(p);
        }
    }
    None
}

/// What a video lacks of its films, for the Videos page: kept by the
/// recording's name, gone once a video of it lacks nothing.
fn film_note(stem: &str) -> Option<PathBuf> {
    let d = songs_kept()?.with_file_name("film-notes");
    Some(d.join(format!("{stem}.txt")))
}

/// `lacks` as a note keeps it: a line each.
fn note_of(lacks: &[Lack]) -> String {
    let line = |l: &Lack| match l {
        Lack::Film(c) => format!(
            "film\t{}\t{}\t{}\n",
            u8::from(c.cf()),
            c.size,
            String::from_utf8_lossy(&c.path)
        ),
        Lack::Map(k) => format!("map\t{}\t{}\t{}\n", k.lat, k.lon, k.zoom),
        Lack::Said(s) => format!("said\t{s}\n"),
    };
    lacks.iter().map(line).collect()
}

/// A note read back. (One an older LegacySync wrote is words alone.)
fn lacks_of(note: &str) -> Vec<Lack> {
    let film = |l: &str| {
        let mut p = l.strip_prefix("film\t")?.splitn(3, '\t');
        Some(Lack::Film(Change {
            flags: if p.next()? == "1" { 8 } else { 0 },
            size: p.next()?.parse().ok()?,
            path: p.next()?.as_bytes().to_vec(),
            ..Change::default()
        }))
    };
    let map = |l: &str| {
        let mut p = l.strip_prefix("map\t")?.split('\t');
        Some(Lack::Map(rp_weather::mapcard::Key {
            lat: p.next()?.parse().ok()?,
            lon: p.next()?.parse().ok()?,
            zoom: p.next()?.parse().ok()?,
        }))
    };
    let line = |l: &str| {
        film(l)
            .or_else(|| map(l))
            .unwrap_or_else(|| Lack::Said(l.strip_prefix("said\t").unwrap_or(l).into()))
    };
    note.lines().filter(|l| !l.is_empty()).map(line).collect()
}

/// What the video `file` lacks, in words: every film it waits for, by name
/// and card.
#[must_use]
pub fn lacks(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |f| f.0);
    let note = film_note(stem).and_then(|p| std::fs::read_to_string(p).ok());
    words_of(&lacks_of(&note.unwrap_or_default()))
}

fn words_of(lacks: &[Lack]) -> String {
    let (mut films, mut said) = (Vec::new(), Vec::new());
    for l in lacks {
        match l {
            Lack::Film(c) => films.push(format!(
                "{} ({})",
                c.name(),
                if c.cf() { "CF card" } else { "SD Card" }
            )),
            Lack::Map(_) => {
                let s = "The map waits for the SD Card. It goes in by itself once that card is on this PC";
                if !said.iter().any(|x| x == s) {
                    said.push(s.into());
                }
            }
            Lack::Said(s) => said.push(s.clone()),
        }
    }
    let waits = match &films[..] {
        [] => None,
        [one] => Some(format!(
            "Waiting for the film {one}. It goes in by itself once that card is on this PC"
        )),
        [all @ .., last] => Some(format!(
            "Waiting for the films {} and {last}. They go in by themselves once those cards are on this PC",
            all.join(", ")
        )),
    };
    waits.into_iter().chain(said).collect::<Vec<_>>().join(". ")
}

/// The drives a film may be on, the most likely first: `card` (the one
/// with the recordings) for a film on the SD Card, the others for one on
/// the CF card.
#[must_use]
pub fn cards(card: Option<&std::path::Path>, cf: bool) -> Vec<PathBuf> {
    in_turn(card, cf, if cfg!(test) { Vec::new() } else { drives() })
}

fn in_turn(card: Option<&std::path::Path>, cf: bool, mut all: Vec<PathBuf>) -> Vec<PathBuf> {
    all.retain(|d| Some(d.as_path()) != card);
    let at = if cf { all.len() } else { 0 };
    if let Some(c) = card {
        all.insert(at, c.to_owned());
    }
    all
}

/// The drives there are now, but the PC's own (`C:`).
#[must_use]
pub fn drives() -> Vec<PathBuf> {
    (b'D'..=b'Z')
        .map(|l| PathBuf::from(format!("{}:\\", l as char)))
        .filter(|d| std::fs::read_dir(d).is_ok())
        .collect()
}

/// `key`'s map from the PC's kept copy or one of `cards`.
#[must_use]
pub fn map_layers(cards: &[PathBuf], key: rp_weather::mapcard::Key) -> Option<Vec<u8>> {
    let keep = songs_kept().map(|d| d.with_file_name("maps-kept"));
    crate::capture::maps::from_files(cards, keep.as_deref(), key)
}

/// The videos in `to` that wait for a film or a map which is here now, each
/// by its recording's name: what was missing is copied and kept, so the
/// video can be made again. `find`: whether it is here ([`film_file`],
/// [`map_layers`] on the drives there are).
fn films_come(
    to: &std::path::Path,
    notes: &std::path::Path,
    find: &dyn Fn(&Lack) -> bool,
) -> Vec<String> {
    let mut come = Vec::new();
    for e in std::fs::read_dir(notes).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".txt") else {
            continue;
        };
        let rpcap = to.join(format!("{stem}.rpcap"));
        if !rpcap.is_file() {
            continue;
        }
        let mut lacks = lacks_of(&std::fs::read_to_string(e.path()).unwrap_or_default());
        // (an older LegacySync's words name one film: the recording says
        // which there are)
        if lacks
            .iter()
            .any(|l| matches!(l, Lack::Said(s) if s.contains("then press Remake")))
        {
            let told = std::fs::read(&rpcap).map(|b| crate::capture::film::changes(&b));
            lacks = match told {
                Ok(Ok(t)) => t
                    .into_iter()
                    .filter(|c| c.state != 0 && !c.path.is_empty())
                    .map(Lack::Film)
                    .collect(),
                _ => continue,
            };
        }
        // (each looked for, so all there are are kept)
        let mut here = false;
        let mut seen: Vec<&Change> = Vec::new();
        for l in &lacks {
            if let Lack::Film(c) = l {
                if seen.iter().any(|s| s.same_file(c)) {
                    continue;
                }
                seen.push(c);
            }
            here |= find(l);
        }
        if here {
            come.push(stem.to_owned());
        }
    }
    come.sort();
    come
}

/// Films waited for ([`films_come`]), looked for as drives come and go,
/// and now and then on this PC. One found is tried once, so a video that
/// can't be made with it isn't made forever.
#[derive(Debug, Default)]
pub struct Waiting {
    drives: Vec<PathBuf>,
    looked: Option<std::time::Instant>,
    tried: Vec<(String, String)>,
}

impl Waiting {
    /// The PC's own folders are looked in again this often: a film copied
    /// there by hand.
    const AGAIN: std::time::Duration = std::time::Duration::from_secs(600);

    /// The recordings in `to` to be made videos again now.
    pub fn come(&mut self, to: &std::path::Path) -> Vec<String> {
        let Some(notes) = songs_kept().map(|d| d.with_file_name("film-notes")) else {
            return Vec::new();
        };
        if !std::fs::read_dir(&notes).is_ok_and(|mut d| d.next().is_some()) {
            return Vec::new();
        }
        let now = drives();
        let late = self.looked.is_none_or(|t| t.elapsed() >= Self::AGAIN);
        if now == self.drives && !late {
            return Vec::new();
        }
        self.drives = now;
        let card = self.drives.iter().find(|d| d.join(RECORDINGS).is_dir());
        let mut come = films_come(to, &notes, &|l| {
            let on = |cf| in_turn(card.map(PathBuf::as_path), cf, self.drives.clone());
            match l {
                Lack::Film(c) => film_file(&on(c.cf()), c).is_some(),
                Lack::Map(k) => map_layers(&on(false), *k).is_some(),
                Lack::Said(_) => false,
            }
        });
        // (after the copies, which may take minutes)
        self.looked = Some(std::time::Instant::now());
        come.retain(|stem| {
            let note = std::fs::read_to_string(notes.join(format!("{stem}.txt")));
            let this = (stem.clone(), note.unwrap_or_default());
            let new = !self.tried.contains(&this);
            if new {
                self.tried.push(this);
            }
            new
        });
        come
    }
}

/// The one file name a card's path is kept under: `rel` has no `..` or
/// `:`, and its folders become part of the name.
fn kept_name(rel: &str) -> String {
    // (a `?` can be in no name here)
    rel.replace('/', "~").replace('?', "_")
}

/// `song`, `rel` on the card, kept in `dir` (written once: again only when
/// the card's has changed). A full disk costs only the copy.
fn keep_song(dir: &std::path::Path, rel: &str, song: &[u8]) {
    let to = dir.join(kept_name(rel));
    if std::fs::read(&to).is_ok_and(|b| b == song) {
        return;
    }
    // whole or not at all: a cut copy would be taken for the song
    let part = to.with_extension("part");
    let _ = std::fs::create_dir_all(dir);
    if std::fs::write(&part, song).is_err() || std::fs::rename(&part, &to).is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

/// The first file named `name` (any case) under `dir`, `depth` folders
/// down at most; links not followed.
fn find_named(dir: &std::path::Path, name: &str, depth: u32) -> Option<Vec<u8>> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_file() && e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return std::fs::read(e.path()).ok();
        }
        if ft.is_dir()
            && depth > 0
            && let Some(b) = find_named(&e.path(), name, depth - 1)
        {
            return Some(b);
        }
    }
    None
}

/// The game's PC build plays each game span's demo, its frames kept
/// packed until the video takes them.
pub fn game_video_pc(
    rpcap: &std::path::Path,
    avi: &std::path::Path,
    card: &std::path::Path,
) -> Result<(), String> {
    use crate::game;
    unthrottled();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dlls = game::dll_dir(&exe).ok_or("no game DLLs (cargo xtask xash-pc)")?;
    // R898: the songs and the kept maps from the card itself, not the
    // games' copy
    let songs_root = card.to_path_buf();
    crate::capture::use_card(card);
    use_start(rpcap);
    let source = game_source(card);
    let card = source.as_path();
    let xash = card.join("rp-xash");
    let args = std::fs::read_to_string(xash.join("args.txt"))
        .map_err(|e| format!("{}: {e}", xash.join("args.txt").display()))?;
    // the game's own files: the card's, else this checkout's copy
    let ports = [card.join("Ports")]
        .into_iter()
        .chain(exe.ancestors().map(|a| a.join("local").join("hl")))
        .find(|p| p.join("valve").is_dir())
        .ok_or("the game's files aren't on the card")?;
    let file = std::fs::read(rpcap).map_err(|e| format!("{}: {e}", rpcap.display()))?;
    // the OS's screens replayed on a core of their own while the games play
    // (2026-12-19: one after the other, 24.8 s and 38.8 s of 77)
    let replay = {
        let file = file.clone();
        std::thread::spawn(move || {
            unthrottled();
            crate::capture::replayed(file)
        })
    };
    let dems = rpcap.parent().unwrap_or(std::path::Path::new("."));
    let scratch = std::env::temp_dir().join("legacysync-game");
    let mut spans: Vec<(String, Vec<Vec<u8>>, Option<game::Sound>)> = Vec::new();
    let named = crate::capture::games(&file)?;
    let olds = crate::oldgame::beside(dems, &named);
    let mut old_sounds: Vec<_> = olds.iter().map(|o| o.1.sound.clone()).collect();
    for (_, name) in named {
        if olds.iter().any(|o| o.0 == name) {
            continue;
        }
        let _ = std::fs::remove_dir_all(&scratch);
        copy_tree(&xash.join("game"), &scratch)?;
        let valve = scratch.join("valve");
        std::fs::create_dir_all(&valve).map_err(|e| format!("{}: {e}", valve.display()))?;
        for part in 0.. {
            let f = if part == 0 {
                format!("{name}.dem")
            } else {
                format!("{name}-{part}.dem")
            };
            if std::fs::copy(dems.join(&f), valve.join(&f)).is_err() {
                break;
            }
        }
        let started = std::time::Instant::now();
        let mut frames = Vec::new();
        // R624: the device's tape of the play's inputs when there is one
        // (received beside the recording, or still on the card): the game
        // run from it at the device's own pace, with the words it ran with;
        // else its demo frame by frame. LEGACYSYNC_NOTAPE: the demo anyway.
        let tape = if std::env::var_os("LEGACYSYNC_NOTAPE").is_some() {
            None
        } else {
            [
                dems.join(format!("{name}.rpin")),
                xash.join(format!("{name}.rpin")),
            ]
            .into_iter()
            .find_map(|p| std::fs::read(p).ok())
        };
        let tape_args = tape.as_deref().and_then(|t| {
            let mut r = rp_port::tape::Replay::new(t)?;
            let words: Vec<String> = r
                .args()?
                .skip(1)
                .map(|w| String::from_utf8_lossy(w).into_owned())
                .collect();
            Some(words.join(" "))
        });
        if tape.is_some() {
            eprintln!(
                "legacysync: {name}: played from its tape of the X51v's inputs (R624), the words it ran with: {}",
                tape_args.as_deref().unwrap_or("?")
            );
        }
        let play = game::Play {
            dlls: dlls.clone(),
            mounts: vec![
                ("/Ports".into(), ports.clone()),
                ("/rp-xash".into(), xash.clone()),
            ],
            base: ("/rp-xash/game".into(), scratch.clone()),
            // more words for a look inside (`-dev 2`), by hand
            args: format!(
                "{} {}",
                tape_args.clone().unwrap_or_else(|| demo_args(&args, &name)),
                std::env::var("LEGACYSYNC_GAME_ARGS").unwrap_or_default()
            ),
            tape,
            keep: None,
        };
        // With LEGACYSYNC_COMPARE (a folder of the emulator's kept frames,
        // `00001.f` and on): each frame checked against the emulator's, the
        // pixels that differ counted (R620's proof the PC draws the same).
        let compare = std::env::var_os("LEGACYSYNC_COMPARE").map(PathBuf::from);
        let (mut same, mut differ, mut pixels) = (0u32, 0u32, 0u64);
        // With LEGACYSYNC_HASHES (a file): each frame's number and a hash
        // of its pixels, a line each, so two plays can be diffed.
        let mut hashes = std::env::var_os("LEGACYSYNC_HASHES").map(|_| String::new());
        let played = game::play(&play, &mut |n, rgb| {
            let packed = game::pack_frame(rgb);
            if let Some(h) = hashes.as_mut() {
                use std::hash::{Hash, Hasher};
                let mut s = std::collections::hash_map::DefaultHasher::new();
                rgb.hash(&mut s);
                h.push_str(&format!("{n} {:016x}\n", s.finish()));
            }
            if let Some(dir) = &compare {
                let f = dir.join(format!("{n:05}.f"));
                if let Some(theirs) = std::fs::read(&f)
                    .ok()
                    .and_then(|b| game::unpack_frame(&b).ok())
                {
                    let ours = game::unpack_frame(&packed).unwrap_or_default();
                    let d = ours
                        .chunks(3)
                        .zip(theirs.chunks(3))
                        .filter(|(a, b)| a != b)
                        .count();
                    if let Some(out) = std::env::var_os("LEGACYSYNC_DUMP").map(PathBuf::from)
                        && std::env::var("LEGACYSYNC_DUMP_FRAMES")
                            .ok()
                            .is_some_and(|l| l.split(',').any(|x| x.parse() == Ok(n)))
                    {
                        let _ = std::fs::create_dir_all(&out);
                        let _ = std::fs::write(out.join(format!("{n:05}-pc.rgb")), &ours);
                        let _ = std::fs::write(out.join(format!("{n:05}-emu.rgb")), &theirs);
                    }
                    if d == 0 {
                        same += 1;
                    } else {
                        differ += 1;
                        pixels += d as u64;
                        if differ <= 5 || std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                            eprintln!(
                                "legacysync: frame {n}: {d} pixels differ from the emulator's"
                            );
                        }
                    }
                }
            }
            frames.push(packed);
            true
        })?;
        if let (Some(h), Some(to)) = (hashes, std::env::var_os("LEGACYSYNC_HASHES")) {
            std::fs::write(&to, h).map_err(|e| format!("{}: {e}", PathBuf::from(&to).display()))?;
        }
        if compare.is_some() {
            eprintln!(
                "legacysync: against the emulator's frames: {same} the same, {differ} differ ({pixels} pixels in all)"
            );
        }
        eprintln!(
            "legacysync: {name}: {} frames played on this PC in {:.1} s",
            played.frames,
            started.elapsed().as_secs_f32()
        );
        if let Some(left) = &played.left {
            eprintln!("legacysync: {name}: the replay left its tape: {left}");
        }
        spans.push((name, frames, played.sound));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let screens = replay
        .join()
        .map_err(|_| "the screens' replay failed".to_string())??;
    let mut sounds: Vec<Option<game::Sound>> = spans.iter_mut().map(|s| s.2.take()).collect();
    let spans = &spans;
    let format = crate::capture::Format::for_path(avi, 92);
    let songs = |p: &[u8]| song_file(Some(&songs_root), p);
    let video = crate::capture::video_from(
        screens,
        &file,
        30,
        format,
        &mut |name| {
            if let Some(s) = crate::oldgame::span(&olds, &mut old_sounds, name) {
                return Some(s);
            }
            let k = spans.iter().position(|s| s.0 == name)?;
            let sound = sounds[k].take();
            let frames = &spans[k].1;
            Some(crate::capture::GameSpan {
                frames: frames.len(),
                frame: Box::new(move |k| game::unpack_frame(&frames[k])),
                sound,
                timed: false,
            })
        },
        &songs,
    )?;
    put_video(avi, &video)
}

/// R894 (2026-12-19, the 155919 video open in a player while it was made
/// again: "The process cannot access the file"): the video written to
/// `to`; when a player holds the old one, beside it as `<name>
/// (new).<ext>` instead of the work thrown away, and said.
///
/// # Errors
/// Neither could be written.
fn put_video(to: &std::path::Path, video: &[u8]) -> Result<(), String> {
    match std::fs::write(to, video) {
        Ok(()) => Ok(()),
        Err(e) => {
            let stem = to
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let ext = to
                .extension()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let beside = to.with_file_name(format!("{stem} (new).{ext}"));
            std::fs::write(&beside, video)
                .map_err(|e2| format!("{}: {e}; {}: {e2}", to.display(), beside.display()))?;
            eprintln!(
                "legacysync: {} is open in another program ({e}): made as {}; close it and Render again to replace it",
                to.display(),
                beside.display()
            );
            Ok(())
        }
    }
}

/// The card's command line for playing a demo into frames: its own words
/// but the ones a play's own run sets (the chain to the OS, the quiet
/// console, an earlier demo).
fn demo_args(card: &str, name: &str) -> String {
    let mut out = vec!["-rpnochain", "-rpquiet", "-rpdemoshots", name];
    let mut it = card.split_whitespace();
    while let Some(w) = it.next() {
        match w {
            "-rpnochain" | "-rpquiet" => {}
            "-rpdemoshots" | "-rpdemofrom" | "-rpdemoto" => {
                let _ = it.next();
            }
            _ => out.push(w),
        }
    }
    out.join(" ")
}

/// The PC's own copy of what a game's render needs from the card (its
/// `rp-xash` folder, demos and tapes aside, and the user's
/// `Ports/valve`), laid out as on the card. 2026-12-17: since R842 the
/// recordings come over the link, and the game's files lay only on the
/// card, which then isn't on the PC.
#[must_use]
pub fn game_files() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("LegacySync")
            .join("game-files"),
    )
}

/// Where a game is played from: `card` when the game's files are on it,
/// else the PC's copy of them when it has them, else `card` (said then).
fn game_source(card: &std::path::Path) -> PathBuf {
    let whole = |c: &std::path::Path| {
        c.join("rp-xash").join("args.txt").is_file() && c.join("Ports").join("valve").is_dir()
    };
    if whole(card) {
        return card.to_path_buf();
    }
    game_files()
        .filter(|g| whole(g))
        .unwrap_or_else(|| card.to_path_buf())
}

/// The card's game files copied to [`game_files`] where they changed
/// (missing, another length, or newer on the card): how many were.
///
/// # Errors
/// A file couldn't be copied.
pub fn keep_game_files(card: &std::path::Path) -> Result<usize, String> {
    let Some(to) = game_files() else {
        return Ok(0);
    };
    if !card.join("rp-xash").join("args.txt").is_file() {
        return Ok(0);
    }
    let mut n = mirror_tree(&card.join("rp-xash"), &to.join("rp-xash"))?;
    let valve = card.join("Ports").join("valve");
    if valve.is_dir() {
        n += mirror_tree(&valve, &to.join("Ports").join("valve"))?;
    }
    Ok(n)
}

/// `from` copied into `to` where a file changed; a game's demos and tapes
/// aside (they are the recordings', received beside them).
fn mirror_tree(from: &std::path::Path, to: &std::path::Path) -> Result<usize, String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let Ok(rd) = std::fs::read_dir(from) else {
        return Ok(0);
    };
    let mut n = 0;
    for e in rd.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            n += mirror_tree(&src, &dst)?;
            continue;
        }
        if src
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("dem") || x.eq_ignore_ascii_case("rpin"))
        {
            continue;
        }
        let (Ok(a), b) = (src.metadata(), dst.metadata()) else {
            continue;
        };
        let same = b.is_ok_and(|b| {
            b.len() == a.len()
                && match (a.modified(), b.modified()) {
                    (Ok(x), Ok(y)) => x <= y,
                    _ => true,
                }
        });
        if !same {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
            n += 1;
        }
    }
    Ok(n)
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let Ok(rd) = std::fs::read_dir(from) else {
        return Ok(());
    };
    for e in rd.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        // a game's demos are copied by name, never the card's whole pile
        if src
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("dem"))
        {
            continue;
        }
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

fn game_video_emu(rpcap: &std::path::Path, avi: &std::path::Path) -> bool {
    let root = std::env::var_os("RETROPANE_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe().ok()?.ancestors().find_map(|a| {
                a.join("xtask")
                    .join("Cargo.toml")
                    .exists()
                    .then(|| a.to_path_buf())
            })
        });
    let Some(root) = root else {
        return false;
    };
    eprintln!(
        "legacysync: its game played in by the emulator, frame by frame (about 0.6 s a frame: a minute of play is about 20 minutes)"
    );
    let ok = std::process::Command::new("cargo")
        .current_dir(&root)
        .args(["xtask", "rec-video"])
        .arg(rpcap)
        .arg("--out")
        .arg(avi)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!(
            "legacysync: the game couldn't be played in (its lines above say why): the video is made without it"
        );
    }
    ok && avi.exists()
}

#[cfg(test)]
mod tests {
    use super::{
        Change, Lack, PathBuf, film_file, films_come, in_turn, lacks_of, note_of, words_of,
    };
    /// R1080: a song kept is there whole under one name in the folder.
    #[test]
    fn a_song_a_recording_played_is_kept_for_its_remake() {
        let dir = std::env::temp_dir().join(format!("rp-songs-kept-{}", std::process::id()));
        for song in [&b"one"[..], b"one", b"another"] {
            super::keep_song(&dir, "Music/MP3s/18 Song.mp3", song);
            let at = dir.join("Music~MP3s~18 Song.mp3");
            assert_eq!(std::fs::read(at).unwrap(), song);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R898: a recording's song path never reads outside the card or
    /// this PC's Music (a recording is the X51v's word, not trusted).
    #[test]
    fn a_song_path_that_leaves_the_card_is_refused() {
        let dir = std::env::temp_dir().join(format!("rp-songs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Music")).unwrap();
        std::fs::write(dir.join("Music").join("a.mp3"), b"song").unwrap();
        std::fs::write(dir.join("secret.txt"), b"no").unwrap();
        assert_eq!(
            crate::recordings::song_file(Some(&dir.join("Music")), b"a.mp3").as_deref(),
            Some(&b"song"[..])
        );
        assert_eq!(
            crate::recordings::song_file(Some(&dir.join("Music")), b"../secret.txt"),
            None
        );
        assert_eq!(
            crate::recordings::song_file(Some(&dir), b"Music/../secret.txt"),
            None
        );
        assert_eq!(
            crate::recordings::song_file(Some(&dir), b"C:/Windows/win.ini"),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    use rp_capture::{Recorder, Sink, Space};

    /// 2026-12-17: with no card on the PC the game is played from
    /// LegacySync's own copy of its files; demos and tapes are never
    /// copied with them, and a second look copies nothing unchanged.
    #[test]
    fn the_cards_game_files_are_kept_and_used_when_the_card_is_gone() {
        let root = std::env::temp_dir().join(format!("ls-gamefiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let card = root.join("card");
        let mine = root.join("mine");
        std::fs::create_dir_all(card.join("rp-xash").join("game").join("valve")).unwrap();
        std::fs::create_dir_all(card.join("Ports").join("valve").join("maps")).unwrap();
        std::fs::write(card.join("rp-xash").join("args.txt"), "-game valve").unwrap();
        std::fs::write(card.join("rp-xash").join("rec-1.rpin"), "tape").unwrap();
        std::fs::write(card.join("rp-xash/game/valve/rec-1.dem"), "demo").unwrap();
        std::fs::write(card.join("rp-xash/game/valve/config.cfg"), "cfg").unwrap();
        std::fs::write(card.join("Ports/valve/maps/c1a0.bsp"), "map").unwrap();
        let n = super::mirror_tree(&card.join("rp-xash"), &mine.join("rp-xash")).unwrap()
            + super::mirror_tree(&card.join("Ports/valve"), &mine.join("Ports/valve")).unwrap();
        assert_eq!(n, 3);
        assert!(mine.join("rp-xash/args.txt").is_file());
        assert!(mine.join("Ports/valve/maps/c1a0.bsp").is_file());
        assert!(!mine.join("rp-xash/rec-1.rpin").exists());
        assert!(!mine.join("rp-xash/game/valve/rec-1.dem").exists());
        assert_eq!(
            super::mirror_tree(&card.join("rp-xash"), &mine.join("rp-xash")).unwrap(),
            0
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    struct File(Vec<u8>);
    impl Sink for File {
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
    }

    /// R842, R1081: Render now makes only a recording with no video yet one,
    /// each frame of the steady 30 a second in it (a screen
    /// held for 2 s is 60 frames, not one long one).
    #[test]
    fn render_now_makes_only_a_recording_with_no_video_at_the_steady_rate() {
        let dir = std::env::temp_dir().join(format!("rp-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        // a plain wallpaper (480 x 640, its three planes)
        let planes = vec![90u8; 480 * 640 * 3 / 2];
        rec.event(0, rp_capture::event::WALLPAPER, &planes, &mut file);
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        rec.frame(0, &rp_draw::Frame::new(), 0..0, &words, &mut file);
        rec.end(2_000, &mut file);
        let rpcap = dir.join("Screen Recording 1.rpcap");
        std::fs::write(&rpcap, &file.0).unwrap();
        std::fs::write(rpcap.with_extension("mp4"), b"the broken one").unwrap();
        // a video there, older than its recording and this program: left
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(rpcap.with_extension("mp4"))
            .and_then(|f| f.set_modified(old))
            .unwrap();
        let left = super::render_again(&dir, None, None, &mut |_, _| true);
        assert_eq!(left, Ok(0));
        let there = std::fs::read(rpcap.with_extension("mp4")).unwrap();
        assert_eq!(there, b"the broken one");
        // none: made
        std::fs::remove_file(rpcap.with_extension("mp4")).unwrap();
        let mut seen = Vec::new();
        let made = super::render_again(&dir, None, None, &mut |a, n| {
            seen.push((a, n));
            true
        })
        .unwrap();
        assert_eq!((made, seen.last().copied()), (1, Some((1, 1))));
        let video = ["mp4", "avi"]
            .iter()
            .map(|e| rpcap.with_extension(e))
            .find(|p| p.exists())
            .unwrap();
        let bytes = std::fs::read(&video).unwrap();
        assert_ne!(bytes, b"the broken one");
        // pressed again: the video just made is kept, nothing made
        let again =
            |only: Option<&[String]>| super::render_again(&dir, None, only, &mut |_, _| true);
        assert_eq!(again(None), Ok(0));
        assert!(video.exists(), "the video just made kept");
        // R1079: Remake makes the one picked again, however new, and only it
        std::fs::write(&video, b"a silent one").unwrap();
        assert_eq!(again(Some(&["Screen Recording 2.mp4".into()])), Ok(0));
        assert_eq!(std::fs::read(&video).unwrap(), b"a silent one");
        // (R1270: nor is a copy of it, cut out or made smaller)
        let stem = video.file_stem().unwrap().to_string_lossy();
        for kind in [
            " crop.mp4",
            " smaller.mp4",
            " smaller 2.mp4",
            " (new) smaller.mp4",
        ] {
            assert_eq!(again(Some(&[format!("{stem}{kind}")])), Ok(0), "{kind}");
        }
        assert_eq!(std::fs::read(&video).unwrap(), b"a silent one");
        let name = video.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(again(Some(&[name])), Ok(1));
        assert_eq!(std::fs::read(&video).unwrap().len(), bytes.len());
        if video.extension().is_some_and(|e| e == "mp4") {
            // each track's sample count (`stsz`): the video's 60
            let counts: Vec<u32> = bytes
                .windows(4)
                .enumerate()
                .filter(|(_, w)| *w == b"stsz")
                .map(|(i, _)| {
                    u32::from_be_bytes([bytes[i + 12], bytes[i + 13], bytes[i + 14], bytes[i + 15]])
                })
                .collect();
            assert!(counts.contains(&60), "samples per track: {counts:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R842: a recording sent over the link in bites, cut half way: put
    /// together whole from where the PC said it stood, booked as received,
    /// answered as whole when offered again; a name that climbs out of the
    /// folder is refused.
    #[test]
    fn a_recording_over_the_link_is_put_together_from_where_it_stood() {
        let dir = std::env::temp_dir().join(format!("rp-incoming-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rec: Vec<u8> = (0..1000u32).map(|i| (i * 13 % 251) as u8).collect();
        let words = |b: &[u8]| {
            let mut w = [0u8; 400];
            rp_hublink::live::words(b, &mut w).unwrap().to_string()
        };
        let name = "Screen%20Recording%201.rpcap";
        let mut inc = super::Incoming::new(dir.clone());
        assert_eq!(inc.offered("../x.rpcap", 10), None);
        assert_eq!(inc.offered("a%20b.txt", 10), None);
        assert_eq!(inc.offered(name, 1000), Some(0));
        assert_eq!(inc.bit(0, &words(&rec[..240])), None);
        assert_eq!(inc.bit(240, &words(&rec[240..480])), None);
        // (R894) the window is told what comes, and how far it has come
        let r = inc.receiving().expect("coming");
        assert_eq!(
            (r.name.as_str(), r.held, r.size),
            ("Screen Recording 1.rpcap", 480, 1000)
        );
        // the link cut; a fresh one: offered again, it goes on from 480
        let mut inc = super::Incoming::new(dir.clone());
        assert_eq!(inc.offered(name, 1000), Some(480));
        assert_eq!(
            inc.bit(0, &words(&rec[..240])),
            Some(480),
            "not where it stands"
        );
        let mut at = 480;
        let mut last = None;
        while at < 1000 {
            let to = (at + 240).min(1000);
            last = inc.bit(at as u32, &words(&rec[at..to]));
            at = to;
        }
        assert_eq!(last, Some(1000));
        assert_eq!(inc.took(), 1);
        assert_eq!(inc.receiving(), None, "whole: nothing coming");
        assert_eq!(
            std::fs::read(dir.join("Screen Recording 1.rpcap")).unwrap(),
            rec
        );
        assert!(!dir.join("Screen Recording 1.rpcap.part").exists());
        assert_eq!(
            super::Incoming::new(dir.clone()).offered(name, 1000),
            Some(1000)
        );
        // (its video is made on a thread: let it finish before the folder goes)
        for _ in 0..200 {
            if dir.join("Screen Recording 1.mp4").exists()
                || dir.join("Screen Recording 1.avi").exists()
            {
                break;
            }
            std::thread::yield_now();
            let _ = std::fs::metadata(&dir);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tape_names_its_recording() {
        let of = |n| super::tape_of(n);
        let rec = Some("Screen Recording 2026-12-30 101935".to_owned());
        assert_eq!(of("rec-20261230-101935.rpop"), rec);
        assert_eq!(of("rec-20261230-101935g.rpop"), rec);
        assert_eq!(of("rec-20261230-101935.dem"), None);
        assert_eq!(of("rec-1.rpop"), None);
    }

    /// The card not answering is never "no such file".
    #[test]
    fn a_card_that_went_away_is_not_a_missing_tape() {
        let dir = std::env::temp_dir().join(format!("rp-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(super::on_card(&dir, "a.rpop").is_err(), "no card");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::on_card(&dir, "a.rpop").is_err(), "nothing readable");
        std::fs::write(dir.join("b.rpcap"), b"123").unwrap();
        assert_eq!(super::on_card(&dir, "a.rpop"), Ok(None));
        assert_eq!(super::on_card(&dir, "b.rpcap"), Ok(Some(3)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The cable's copy of a tape isn't sent for again, nor one of a
    /// recording thrown away here.
    #[test]
    fn a_tape_here_or_not_wanted_is_not_sent_again() {
        let dir = std::env::temp_dir().join(format!("rp-tapes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut inc = super::Incoming::new(dir.clone());
        let tape = "rec-20261230-101935b.rpop";
        assert_eq!(inc.offered(tape, 5), Some(0));
        std::fs::write(dir.join(tape), b"12345").unwrap();
        assert_eq!(inc.offered(tape, 5), Some(5));
        assert_eq!(inc.offered(tape, 6), Some(0), "another of the name");
        let book = "9 Screen Recording 2026-12-30 101935.rpcap\n";
        std::fs::write(dir.join(super::RECEIVED), book).unwrap();
        assert_eq!(inc.offered(tape, 6), Some(6), "its recording thrown away");
        std::fs::write(dir.join(&book[2..book.len() - 1]), b"123456789").unwrap();
        assert_eq!(inc.offered(tape, 6), Some(0), "its recording is here");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn missing(cf: bool, size: u32, path: &str) -> Lack {
        Lack::Film(Change {
            flags: if cf { 8 } else { 0 },
            size,
            path: path.as_bytes().to_vec(),
            ..Change::default()
        })
    }

    #[test]
    fn every_missing_film_is_named_with_its_card() {
        let one = missing(true, 202_212_088, "/Movies/Grandmas.Boy.avi");
        let two = missing(false, 5, "/Clerks.2.avi");
        let map = Lack::Map(rp_weather::mapcard::Key {
            lat: -34_684,
            lon: 33_037,
            zoom: 7,
        });
        let kept = [map.clone(), one.clone()];
        assert_eq!(lacks_of(&note_of(&kept)), kept);
        assert!(words_of(&[map]).starts_with("The map waits for the SD Card"));
        let all = vec![one.clone(), two, Lack::Said("Something else".into())];
        assert_eq!(lacks_of(&note_of(&all)), all);
        assert_eq!(
            words_of(&all),
            "Waiting for the films Grandmas.Boy.avi (CF card) and Clerks.2.avi (SD Card). They go in by themselves once those cards are on this PC. Something else"
        );
        assert_eq!(
            words_of(&[one]),
            "Waiting for the film Grandmas.Boy.avi (CF card). It goes in by itself once that card is on this PC"
        );
        assert_eq!(words_of(&lacks_of("An older note")), "An older note");
        assert_eq!(words_of(&lacks_of("")), "");
    }

    #[test]
    fn the_card_a_film_is_on_is_looked_at_first() {
        let d = |l: &str| PathBuf::from(l);
        let all = || vec![d("I:"), d("J:"), d("K:")];
        let sd = d("J:");
        assert_eq!(
            in_turn(Some(&sd), false, all()),
            [d("J:"), d("I:"), d("K:")]
        );
        assert_eq!(in_turn(Some(&sd), true, all()), [d("I:"), d("K:"), d("J:")]);
        assert_eq!(in_turn(None, true, all()), all());
    }

    /// Two cards, the recordings on one and a film on each: the finding was
    /// that only the recordings' card was looked at.
    #[test]
    fn a_film_on_either_card_brings_its_video_back() {
        let dir = std::env::temp_dir().join(format!("legacysync-two-{}", std::process::id()));
        let at = |p: &str| dir.join(p);
        for p in ["sd/Recordings", "cf/Movies", "to", "notes"] {
            std::fs::create_dir_all(at(p)).unwrap();
        }
        std::fs::write(at("cf/Movies/a.avi"), b"on the other card").unwrap();
        // (the same name on the first card, another film)
        std::fs::create_dir_all(at("sd/Movies")).unwrap();
        std::fs::write(at("sd/Movies/a.avi"), b"not this").unwrap();
        let a = missing(true, 17, "/Movies/a.avi");
        let b = missing(false, 3, "/b.avi");
        for (n, l) in [
            ("one", vec![a.clone()]),
            ("two", vec![b.clone(), a]),
            ("three", vec![b]),
        ] {
            std::fs::write(at(&format!("to/{n}.rpcap")), b"").unwrap();
            std::fs::write(at(&format!("notes/{n}.txt")), note_of(&l)).unwrap();
        }
        // (its recording is gone: nothing to make a video from)
        std::fs::write(
            at("notes/gone.txt"),
            note_of(&[missing(true, 17, "/Movies/a.avi")]),
        )
        .unwrap();
        let come = |cards: &[&str]| {
            films_come(&at("to"), &at("notes"), &|l| {
                let all = cards.iter().map(|c| at(c)).collect();
                let Lack::Film(c) = l else { return false };
                film_file(&in_turn(Some(&at("sd")), c.cf(), all), c).is_some()
            })
        };
        assert!(come(&["sd"]).is_empty(), "the film's card isn't here");
        assert_eq!(come(&["sd", "cf"]), ["one", "two"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
