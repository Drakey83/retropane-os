//! A play replayed on the X51v and timed: the whole-campaign test's
//! measurement (hl-campaign-test.md, the roadmap's 7h3).
//!
//! [`Replaying`] is the [`Sys`] a game is given for a replay. Every call
//! that decides the play (the clock, the pad and stylus, the sound's clock,
//! a frame taken) is answered from the tape ([`crate::tape::Stream`]), so
//! the game runs the play again frame for frame. Every call is still made
//! on the device too, its answer set aside: the clock's read runs the
//! system's pumps (the mixer, the pad, the screen: about 2.8 ms of a fight
//! frame, R441), a frame is drawn, the sound written, so the time measured
//! is what the play costs on this kit. Files, memory and modules go to the
//! device as they are; the saves' folder is moved to the tape's own
//! ([`Replaying::saves`]), so a replay never writes over the owner's saves.
//!
//! Each frame's real time is read from the CPU's timer, which the game
//! never sees ([`Frames`]): frames divided by real time is the kit's rate
//! for that play, timedemo's rule with the whole game running. The game's
//! own frame counter shows the recorded play's times, not these.
//!
//! Iterate: Xash's `timedemo` replays only the server's messages to the
//! client (`cl_demo.c`), so the monsters' AI, the physics and the scripted
//! scenes never run, and it reports one number. Reviewers' frame-time tools
//! (PresentMon, CapFrameX) report the average and the 1% low from real
//! play that can't be run twice. Ours replays real play exactly with the
//! whole game running, on the device, and reports the average, the 1% low,
//! the time under 20 fps and the worst second, map by map.

use core::fmt::Write as _;

use rp_hal_cabi::{Errno, Event, FileStat, Gfx, Module, Sys};

use crate::tape::{Call, Feed, Stream, Sync};

/// Quick frames in a row that end a load waiting on the recording: play (a
/// loading screen draws a few at most; the attract demo plays from the
/// game's pak and opens no `.dem`).
const PLAY_RUN: u64 = 30;

/// A clock read the sitting didn't make, answered this much after the last
/// time (us): enough that a game waiting on the clock sees it move.
const FILL_US: u64 = 50;

/// The saves a replay remembers deleting (Half-Life's own clear of its
/// level files deletes a dozen or so at a new game).
const GONE: usize = 64;

/// Frame times kept in 1 ms steps; slower frames in the last.
pub const STEPS: usize = 256;

/// A frame slower than this is under 20 fps (the owner's floor,
/// 2026-11-27).
pub const SLOW_US: u64 = 50_000;

/// After a map's file opens, frames this slow or slower are its load (the
/// level built, its models and sounds read while the loading picture
/// shows), counted apart until the first quicker frame: play starts there.
/// Timedemo and reviewers' tools leave loads out of a rate as well.
pub const LOAD_US: u64 = 100_000;

/// One stretch of play's frames, timed: a map's, or the whole replay's.
#[derive(Clone, Copy)]
pub struct Frames {
    /// Frames drawn.
    pub frames: u64,
    /// Their real time, from the first frame's start (us).
    pub real_us: u64,
    /// The real time in frames slower than [`SLOW_US`].
    pub slow_us: u64,
    /// How many frames took each whole millisecond.
    pub hist: [u32; STEPS],
    /// The fewest frames drawn in one second of real time, and the second.
    pub worst_second: Option<(u32, u64)>,
    /// Frames in the second now being counted, and where it began.
    second: (u32, u64),
    /// Load frames ([`LOAD_US`]), counted apart.
    pub loads: u32,
    /// The load frames' time (us).
    pub load_us: u64,
}

impl Default for Frames {
    fn default() -> Self {
        Self::new()
    }
}

impl Frames {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            frames: 0,
            real_us: 0,
            slow_us: 0,
            hist: [0; STEPS],
            worst_second: None,
            second: (0, 0),
            loads: 0,
            load_us: 0,
        }
    }

    /// A load's frame of `us`, ending `at` us in: counted apart, and the
    /// seconds of play counted again from its end (a load is never a
    /// second of play with no frames).
    pub fn load(&mut self, us: u64, at: u64) {
        self.loads += 1;
        self.load_us += us;
        self.second = (0, at);
    }

    /// A frame of `us`, ending `at` us into the stretch.
    pub fn add(&mut self, us: u64, at: u64) {
        if self.frames == 0 && self.loads == 0 {
            // a stretch's seconds start at its first frame, never at the
            // replay's start (a stretch begun late counted the seconds
            // before it as seconds with no frames)
            self.second = (0, at.saturating_sub(us));
        }
        self.frames += 1;
        self.real_us += us;
        if us > SLOW_US {
            self.slow_us += us;
        }
        let step = usize::try_from(us / 1000)
            .unwrap_or(STEPS - 1)
            .min(STEPS - 1);
        self.hist[step] += 1;
        // whole seconds of real time: the second's frames, counted when
        // it ends (a frame longer than a second ends seconds with none)
        while at >= self.second.1 + 1_000_000 {
            let (n, from) = self.second;
            if self.worst_second.is_none_or(|(w, _)| n < w) {
                self.worst_second = Some((n, from));
            }
            self.second = (0, from + 1_000_000);
        }
        self.second.0 += 1;
    }

    /// The average rate, in hundredths of a frame a second.
    #[must_use]
    pub fn fps_x100(&self) -> u64 {
        (self.frames * 100_000_000)
            .checked_div(self.real_us)
            .unwrap_or(0)
    }

    /// The 1% low, in hundredths of a frame a second: the average rate of
    /// the slowest 1% of frames (at least one), each taken at its
    /// millisecond step's middle.
    #[must_use]
    pub fn low1_x100(&self) -> u64 {
        let want = self.frames.div_ceil(100).max(1);
        let (mut n, mut us) = (0u64, 0u64);
        for (step, &k) in self.hist.iter().enumerate().rev() {
            let take = u64::from(k).min(want - n);
            n += take;
            us += take * (step as u64 * 1000 + 500);
            if n >= want {
                break;
            }
        }
        (n * 100_000_000).checked_div(us).unwrap_or(0)
    }

    /// The share of real time spent in frames under 20 fps, in tenths of
    /// a percent.
    #[must_use]
    pub fn slow_permille(&self) -> u64 {
        (self.slow_us * 1000).checked_div(self.real_us).unwrap_or(0)
    }

    /// `other`'s frames added (a map's into the whole replay's).
    pub fn merge(&mut self, other: &Frames) {
        if self.frames == 0 {
            // a stretch taken whole (a demo's play found after its run of
            // quick frames): its second being counted goes on
            self.second = other.second;
        }
        self.loads += other.loads;
        self.load_us += other.load_us;
        self.frames += other.frames;
        self.real_us += other.real_us;
        self.slow_us += other.slow_us;
        for (a, b) in self.hist.iter_mut().zip(other.hist.iter()) {
            *a += b;
        }
        if let Some((n, at)) = other.worst_second
            && self.worst_second.is_none_or(|(w, _)| n < w)
        {
            self.worst_second = Some((n, at));
        }
    }
}

/// One stretch's numbers as a line `cargo xtask hl-campaign` reads (the
/// card log and the tape's `.fps` file): `rp-bench: <name> frames=N
/// real_ms=N slow_ms=N loads=N load_ms=N fps=N.NN low1=N.NN slow=N.N% worst=N@Ns`, then with `hist`
/// each millisecond step that has frames (`ms:count`), so a chapter's and
/// the campaign's 1% low are worked from the frames themselves, never by
/// averaging maps' lows.
pub fn line(
    name: &[u8],
    f: &Frames,
    hist: bool,
    w: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let (fps, low, slow) = (f.fps_x100(), f.low1_x100(), f.slow_permille());
    let _ = w.write_str("rp-bench: ");
    for &b in name {
        let c = if b.is_ascii_graphic() { b as char } else { '?' };
        w.write_char(c)?;
    }
    write!(
        w,
        " frames={} real_ms={} slow_ms={} loads={} load_ms={} fps={}.{:02} low1={}.{:02} slow={}.{}%",
        f.frames,
        f.real_us / 1000,
        f.slow_us / 1000,
        f.loads,
        f.load_us / 1000,
        fps / 100,
        fps % 100,
        low / 100,
        low % 100,
        slow / 10,
        slow % 10
    )?;
    if let Some((n, at)) = f.worst_second {
        write!(w, " worst={n}@{}s", at / 1_000_000)?;
    }
    if hist {
        w.write_str(" hist=")?;
        let mut first = true;
        for (ms, &k) in f.hist.iter().enumerate() {
            if k != 0 {
                if !first {
                    w.write_char(',')?;
                }
                first = false;
                write!(w, "{ms}:{k}")?;
            }
        }
    }
    Ok(())
}

/// Text written into a fixed buffer; what doesn't fit is cut, said by
/// [`Fill::cut`].
pub struct Fill<'a> {
    /// The buffer.
    pub buf: &'a mut [u8],
    /// Bytes written.
    pub len: usize,
    /// Some text didn't fit.
    pub cut: bool,
}

impl core::fmt::Write for Fill<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = self.buf.len() - self.len;
        let n = s.len().min(room);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        if n < s.len() {
            self.cut = true;
        }
        Ok(())
    }
}

/// A tape file read through the device's own [`Sys`] (its reads never
/// answered from the tape).
pub struct SysFeed<'a> {
    /// The device.
    pub sys: &'a mut dyn Sys,
    /// The tape's open file.
    pub fd: i32,
}

impl Feed for SysFeed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> usize {
        self.sys.read(self.fd, buf).unwrap_or(0)
    }
}

/// The longest path a moved save's may be.
const PATH: usize = 192;

/// A game's [`Sys`] for a replay: the tape's answers, the device's work,
/// each frame timed.
pub struct Replaying<'a, 'b> {
    tape: Stream<'b, SysFeed<'a>>,
    /// The CPU's timer in us, never the game's clock.
    ticks: fn() -> u64,
    /// The saves' folder and the replay's own work folder for it (emptied
    /// before each replay by the runner: a replay never sees another's).
    saves: (&'b [u8], &'b [u8]),
    /// The tape's kept starting saves (7h2: never written by a replay),
    /// read before the owner's own.
    kept: &'b [u8],
    /// The latest time given the game (it never goes back).
    shown_us: u64,
    /// The saves the game deleted in this replay (FNV-1a of the path
    /// under the saves' folder): never copied in again.
    gone: [u32; GONE],
    gone_n: usize,
    /// The last frame's end (real us), and the replay's start.
    last: u64,
    start: u64,
    /// This map's frames and the whole replay's.
    pub map: Frames,
    /// The map's name, as its file was opened (`c1a0e`).
    pub map_name: ([u8; 24], u8),
    /// The whole replay's frames.
    pub all: Frames,
    /// Each map's frames, said as it ends: its name and its frames.
    say: fn(&[u8], &Frames, &mut dyn Sys),
    /// Where the run ends once the tape is over (the runner's finish), its
    /// numbers said first; none: the game goes on (the tests).
    stop: Option<fn() -> !>,
    /// A map's load under way ([`LOAD_US`]): from the start (the engine's
    /// own) and from each map's file opened.
    loading: bool,
    /// This map's load ends when the game starts its recording (its
    /// `.dem` opened to write: the map is playable, "recording to ..." in
    /// its log), not at its first quick frame: a loading screen's quick
    /// frame in the middle had ended four loads early, their last seconds
    /// counted as play (2026-12-12, every map's four frames of 255 ms+).
    until_dem: bool,
    /// The last `.dem` opened was read (a demo playing: its maps load by
    /// the frame rule), and one has been opened to write.
    dem_read: bool,
    dem_written: bool,
    /// The sitting recorded its play (`-rpdemo`): its maps' loads end at
    /// the recording's start.
    records: bool,
    /// While a load waits for the recording: the quick frames in a row
    /// since the last long one (play, if [`PLAY_RUN`] come before another
    /// long frame: a demo playing from the game's pak opens no `.dem`).
    quick: Frames,
    /// The results file, held open by the runner: the replay's closeness
    /// to the tape said there too (the console's log can fill).
    results: Option<i32>,
    /// Writes to a save that wasn't moved to the tape's folder, refused
    /// (a path spelled unlike the saves' folder: the owner's saves are
    /// never written by a replay, whatever the spelling).
    pub refused: u32,
}

impl<'a, 'b> Replaying<'a, 'b> {
    /// A replay of `tape` (read past its command line), timed by `ticks`,
    /// each map's frames handed to `say` as it ends.
    pub fn new(
        tape: Stream<'b, SysFeed<'a>>,
        ticks: fn() -> u64,
        say: fn(&[u8], &Frames, &mut dyn Sys),
    ) -> Self {
        let now = ticks();
        Self {
            tape,
            ticks,
            saves: (&[], &[]),
            kept: &[],
            shown_us: 0,
            gone: [0; GONE],
            gone_n: 0,
            last: now,
            start: now,
            map: Frames::new(),
            map_name: ([0; 24], 0),
            all: Frames::new(),
            say,
            stop: None,
            loading: true,
            until_dem: false,
            dem_read: false,
            dem_written: false,
            records: false,
            quick: Frames::new(),
            results: None,
            refused: 0,
        }
    }

    /// The run ended by `stop` at the frame the tape is over (every record
    /// answered, or the play left it): past it the game has no hands on it,
    /// so nothing more is measured (an unattended run ends by itself).
    #[must_use]
    pub fn stop_at_end(mut self, stop: fn() -> !) -> Self {
        self.stop = Some(stop);
        self
    }

    /// Why the replay is over, on the program's output (the run log):
    /// every record answered, or where the play left the tape.
    fn say_over(&mut self) {
        let mut buf = [0u8; 160];
        let mut w = Fill {
            buf: &mut buf,
            len: 0,
            cut: false,
        };
        let _ = match self.tape.left() {
            Some(l) => writeln!(
                w,
                "rp-bench: the play left its tape at byte {}: the game made {:?}, the tape had {:?}; the numbers up to there stand",
                l.at, l.made, l.taped
            ),
            None => writeln!(w, "rp-bench: the tape is over, every record answered"),
        };
        let n = w.len;
        let _ = self.dev().write(1, &buf[..n]);
    }

    /// The tape is over: every record answered, or the play left it.
    #[must_use]
    pub fn over(&self) -> bool {
        self.tape.done() || self.tape.left().is_some()
    }

    /// Whether the sitting recorded its play (its command line's
    /// `-rpdemo`): each map's load then lasts to the recording's start.
    #[must_use]
    pub fn records(mut self, records: bool) -> Self {
        self.records = records;
        self
    }

    /// The results file (`fd`) the counts of [`Self::lenient`] are said
    /// into as well as the console, before the whole replay's line.
    #[must_use]
    pub fn results(mut self, fd: Option<i32>) -> Self {
        self.results = fd;
        self
    }

    /// Kept to the tape through the game's small differences of timing
    /// ([`Stream::lenient`]: the whole-campaign test's replays).
    #[must_use]
    pub fn lenient(mut self) -> Self {
        self.tape.lenient();
        self
    }

    /// The saves' folder `from` (the game's) read and written in `work`
    /// instead: each save copied in the first time the game touches it,
    /// from `kept` (the tape's starting saves, 7h2) if it has it, else from
    /// `from` (a tape from before saves were kept). `work` starts empty.
    #[must_use]
    pub fn saves(mut self, from: &'b [u8], kept: &'b [u8], work: &'b [u8]) -> Self {
        self.saves = (from, work);
        self.kept = kept;
        self
    }

    /// Where the replay left its tape, if it did.
    #[must_use]
    pub fn left(&self) -> Option<crate::tape::Left> {
        self.tape.left()
    }

    /// Every record of the tape answered.
    #[must_use]
    pub fn done(&self) -> bool {
        self.tape.done()
    }

    fn dev(&mut self) -> &mut dyn Sys {
        self.tape.feed_mut().sys
    }

    /// The tape's answer for `call`, the device's `got` set aside; the
    /// device's when the replay has left the tape (the game goes on, the
    /// numbers up to there stand).
    fn answer<T: Copy>(
        &mut self,
        call: Call,
        got: Result<T, Errno>,
        from: impl Fn(u64) -> T,
    ) -> Result<T, Errno> {
        if self.tape.sync(call) == Sync::Fill {
            // filler the sitting didn't make here: the device's own
            return got;
        }
        match self.tape.answer(call) {
            Some(r) => r.map(from),
            None => got,
        }
    }

    /// A demo's file opened: to write, the map's play has begun (its load
    /// over); to read, a demo plays (its maps' loads end by the frame rule).
    fn dem_opened(&mut self, path: &[u8], flags: i32) {
        let dem = path.len() > 4 && path[path.len() - 4..].eq_ignore_ascii_case(b".dem");
        if !dem {
            return;
        }
        if flags & rp_hal_cabi::flags::ACCESS != 0 {
            self.dem_written = true;
            self.dem_read = false;
            if self.until_dem {
                self.until_dem = false;
                self.loading = false;
                let q = core::mem::take(&mut self.quick);
                self.map.loads += u32::try_from(q.frames).unwrap_or(u32::MAX);
                self.map.load_us += q.real_us;
            }
        } else {
            self.dem_read = true;
        }
    }

    /// The clock as the tape tells it: its own record, or for a clock read
    /// the sitting didn't make here (lenient), the last time a little on
    /// (a game waiting for the clock to move must see it move); never
    /// backward. `got` (the device's) once the replay has left the tape.
    fn taped_time(&mut self, got: u64) -> u64 {
        let t = if self.tape.sync(Call::Time) == Sync::Fill {
            self.shown_us.max(self.tape.last_us()) + FILL_US
        } else {
            match self.tape.time() {
                Some(t) => t,
                None => return got,
            }
        };
        self.shown_us = self.shown_us.max(t);
        self.shown_us
    }

    /// A map's file opened: the last map's frames said, a new map's begun.
    fn map_opened(&mut self, path: &[u8]) {
        let Some(name) = map_of(path) else { return };
        if self.map.frames > 0 {
            self.end_map();
        }
        self.loading = true;
        // a played map whose recording hasn't started: its load lasts to it
        self.until_dem = self.records && !self.dem_read && !self.dem_written;
        self.quick = Frames::new();
        let n = name.len().min(24);
        self.map_name.0[..n].copy_from_slice(&name[..n]);
        self.map_name.1 = n as u8;
    }

    /// A save the game touches for the first time in this replay: copied
    /// into the work folder first, from the kept start if it holds it,
    /// else from the owner's; never one the game deleted in this replay.
    fn first_touch(&mut self, path: &[u8]) {
        let (from, work) = self.saves;
        if from.is_empty() || !path.starts_with(from) || self.is_gone(path) {
            return;
        }
        let kept = self.kept;
        let mut kb = [0u8; PATH];
        let in_kept = moved((from, kept), path, &mut kb);
        let src_kept = !kept.is_empty() && !core::ptr::eq(in_kept, path) && {
            let dev = self.dev();
            dev.stat(in_kept).is_ok()
        };
        let src = if src_kept { in_kept } else { path };
        copy_in(self.dev(), (from, work), path, src);
    }

    fn gone_key(&self, path: &[u8]) -> u32 {
        let rest = path.strip_prefix(self.saves.0).unwrap_or(path);
        rest.iter().fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
        })
    }

    fn is_gone(&self, path: &[u8]) -> bool {
        let k = self.gone_key(path);
        self.gone[..self.gone_n].contains(&k)
    }

    /// A save deleted (or moved away) in this replay: not copied in again.
    fn mark_gone(&mut self, path: &[u8]) {
        let (from, _) = self.saves;
        if from.is_empty() || !path.starts_with(from) || self.is_gone(path) {
            return;
        }
        let k = self.gone_key(path);
        if self.gone_n < GONE {
            self.gone[self.gone_n] = k;
            self.gone_n += 1;
        }
    }

    /// A save made again after it was deleted: no longer gone.
    fn unmark_gone(&mut self, path: &[u8]) {
        let k = self.gone_key(path);
        if let Some(i) = self.gone[..self.gone_n].iter().position(|&g| g == k) {
            self.gone_n -= 1;
            self.gone[i] = self.gone[self.gone_n];
        }
    }

    fn end_map(&mut self) {
        let m = self.map;
        let (name, n) = self.map_name;
        let say = self.say;
        // before any map: the engine's start and its menu
        let name: &[u8] = if n == 0 {
            b"menu"
        } else {
            &name[..usize::from(n)]
        };
        say(name, &m, self.dev());
        self.all.merge(&m);
        self.map = Frames::new();
    }
}

/// `path` with the saves' folder `from` moved to `to` (into `buf`), or
/// as it is.
fn moved<'p>((from, to): (&[u8], &[u8]), path: &'p [u8], buf: &'p mut [u8; PATH]) -> &'p [u8] {
    match path.strip_prefix(from) {
        Some(rest) if !from.is_empty() && to.len() + rest.len() <= PATH => {
            buf[..to.len()].copy_from_slice(to);
            buf[to.len()..to.len() + rest.len()].copy_from_slice(rest);
            &buf[..to.len() + rest.len()]
        }
        _ => path,
    }
}

/// `path` as the card knows it from its root: a relative one (the engine
/// opens `valve/save/...` from its base folder) joined to the program's
/// folder (`cwd`), `\\` read as `/`, `./` dropped; one too long as it is.
pub fn absolute<'p>(dev: &mut dyn Sys, path: &'p [u8], buf: &'p mut [u8; PATH]) -> &'p [u8] {
    if path.first() == Some(&b'/') && !path.contains(&b'\\') {
        return path;
    }
    let mut n = 0;
    if !matches!(path.first(), Some(b'/' | b'\\')) {
        match dev.cwd(&mut buf[..]) {
            Some(k) if k < PATH => n = k,
            _ => return path,
        }
        while n > 0 && buf[n - 1] == b'/' {
            n -= 1;
        }
    }
    for part in path.split(|&b| b == b'/' || b == b'\\') {
        if part.is_empty() || part == b"." {
            continue;
        }
        if n + 1 + part.len() > PATH {
            return path;
        }
        buf[n] = b'/';
        buf[n + 1..n + 1 + part.len()].copy_from_slice(part);
        n += 1 + part.len();
    }
    if n == 0 {
        buf[0] = b'/';
        n = 1;
    }
    &buf[..n]
}

/// A save under `from` copied into `to` the first time it is touched,
/// unless `to` has it already (the folder made if it isn't): the save as it
/// was before the touch. A recording keeps each save its sitting started
/// from this way (7h2); a replay's reads and writes then go to the copies
/// ([`Replaying::saves`]), so the play starts as it did and the owner's own
/// saves are never written.
pub fn keep_first(dev: &mut dyn Sys, (from, to): (&[u8], &[u8]), path: &[u8]) {
    let mut ab = [0u8; PATH];
    let path = absolute(dev, path, &mut ab);
    if from.is_empty() || !path.starts_with(from) {
        return;
    }
    copy_in(dev, (from, to), path, path);
}

/// `path` (under `from`) given its copy under `to` from `src`, unless the
/// copy is there already.
fn copy_in(dev: &mut dyn Sys, (from, to): (&[u8], &[u8]), path: &[u8], src: &[u8]) {
    let mut buf = [0u8; PATH];
    let mv = moved((from, to), path, &mut buf);
    if core::ptr::eq(mv, path) || dev.stat(mv).is_ok() {
        return;
    }
    let Ok(src) = dev.open(src, 0) else { return };
    let _ = dev.mkdir(to.strip_suffix(b"/").unwrap_or(to));
    let how = 1 | rp_hal_cabi::flags::CREATE | rp_hal_cabi::flags::TRUNCATE;
    if let Ok(dst) = dev.open(mv, how) {
        let mut chunk = [0u8; 512];
        while let Ok(k) = dev.read(src, &mut chunk) {
            if k == 0 || dev.write(dst, &chunk[..k]).is_err() {
                break;
            }
        }
        let _ = dev.close(dst);
    }
    let _ = dev.close(src);
}

/// A save's path (a `save` folder in it, any case) left where it is
/// while the saves are moved: one a replay must not write.
fn unmoved_save((from, to): (&[u8], &[u8]), path: &[u8]) -> bool {
    !from.is_empty()
        && !path.starts_with(to)
        && path
            .split(|&b| b == b'/')
            .any(|part| part.eq_ignore_ascii_case(b"save"))
}

/// A campaign map's name from its file's path (`.../maps/c1a0e.bsp`).
#[must_use]
pub fn map_of(path: &[u8]) -> Option<&[u8]> {
    let file = path.rsplit(|&b| b == b'/').next()?;
    let name = file.strip_suffix(b".bsp")?;
    let dir = &path[..path.len().checked_sub(file.len() + 1)?];
    // the folder is `maps` itself, not one whose name ends in it
    let folder = dir.rsplit(|&b| b == b'/').next()?;
    (folder == b"maps").then_some(name)
}

impl Sys for Replaying<'_, '_> {
    fn write(&mut self, fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
        self.dev().write(fd, bytes)
    }

    fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
        self.dev().read(fd, into)
    }

    fn open(&mut self, path: &[u8], flags: i32) -> Result<i32, Errno> {
        let mut ab = [0u8; PATH];
        let path = absolute(self.dev(), path, &mut ab);
        self.map_opened(path);
        self.dem_opened(path, flags);
        self.first_touch(path);
        let (saves, mut buf) = (self.saves, [0u8; PATH]);
        let to = moved(saves, path, &mut buf);
        if flags & rp_hal_cabi::flags::ACCESS != 0 && unmoved_save(saves, to) {
            self.refused += 1;
            return Err(Errno::Invalid);
        }
        let r = self.dev().open(to, flags);
        if r.is_ok() && flags & rp_hal_cabi::flags::CREATE != 0 {
            self.unmark_gone(path);
        }
        r
    }

    fn close(&mut self, fd: i32) -> Result<(), Errno> {
        self.dev().close(fd)
    }

    fn seek(&mut self, fd: i32, by: i64, whence: i32) -> Result<i64, Errno> {
        self.dev().seek(fd, by, whence)
    }

    fn remove(&mut self, path: &[u8]) -> Result<(), Errno> {
        let mut ab = [0u8; PATH];
        let path = absolute(self.dev(), path, &mut ab);
        let (saves, mut buf) = (self.saves, [0u8; PATH]);
        let to = moved(saves, path, &mut buf);
        if unmoved_save(saves, to) {
            self.refused += 1;
            return Err(Errno::Invalid);
        }
        let r = self.dev().remove(to);
        // deleted: never copied in from the kept start or the owner again
        self.mark_gone(path);
        r
    }

    fn grow(&mut self, by: isize) -> Option<usize> {
        self.dev().grow(by)
    }

    fn big_alloc(&mut self, size: usize) -> Option<usize> {
        self.dev().big_alloc(size)
    }

    fn big_free(&mut self, at: usize) -> bool {
        self.dev().big_free(at)
    }

    fn big_size(&mut self, at: usize) -> usize {
        self.dev().big_size(at)
    }

    fn now_us(&mut self) -> u64 {
        let got = self.dev().now_us();
        self.taped_time(got)
    }

    fn clock_us(&mut self) -> u64 {
        let got = self.dev().clock_us();
        self.taped_time(got)
    }

    fn snd_open(&mut self, rate: u32, channels: u8) -> Result<(), Errno> {
        let got = self.dev().snd_open(rate, channels);
        self.answer(Call::SndOpen, got, |_| ())
    }

    fn snd_room(&mut self) -> Result<u32, Errno> {
        let got = self.dev().snd_room();
        self.answer(Call::SndRoom, got, |v| v as u32)
    }

    fn snd_write(&mut self, samples: &[i16]) -> Result<u32, Errno> {
        let got = self.dev().snd_write(samples);
        self.answer(Call::SndWrite, got, |v| v as u32)
    }

    fn snd_played(&mut self) -> Result<u64, Errno> {
        let got = self.dev().snd_played();
        self.answer(Call::SndPlayed, got, |v| v)
    }

    fn snd_close(&mut self) -> Result<(), Errno> {
        let got = self.dev().snd_close();
        self.answer(Call::SndClose, got, |_| ())
    }

    fn stat(&mut self, path: &[u8]) -> Result<FileStat, Errno> {
        let mut ab = [0u8; PATH];
        let path = absolute(self.dev(), path, &mut ab);
        self.first_touch(path);
        let (saves, mut buf) = (self.saves, [0u8; PATH]);
        self.dev().stat(moved(saves, path, &mut buf))
    }

    fn dir_open(&mut self, path: &[u8]) -> Result<i32, Errno> {
        // the owner's saves listed as they are (the load menu as he saw
        // it); each one opened is copied first (`first_touch`)
        self.dev().dir_open(path)
    }

    fn dir_next(&mut self, fd: i32, name: &mut [u8]) -> Result<Option<(usize, bool)>, Errno> {
        self.dev().dir_next(fd, name)
    }

    fn mkdir(&mut self, path: &[u8]) -> Result<(), Errno> {
        let mut ab = [0u8; PATH];
        let path = absolute(self.dev(), path, &mut ab);
        let (saves, mut buf) = (self.saves, [0u8; PATH]);
        self.dev().mkdir(moved(saves, path, &mut buf))
    }

    fn rename(&mut self, from: &[u8], to: &[u8]) -> Result<(), Errno> {
        let (mut fa, mut ta) = ([0u8; PATH], [0u8; PATH]);
        let from = absolute(self.dev(), from, &mut fa);
        let to = absolute(self.dev(), to, &mut ta);
        // the file moved is the one the replay sees: copied in first
        self.first_touch(from);
        let (saves, mut b1, mut b2) = (self.saves, [0u8; PATH], [0u8; PATH]);
        let r = self
            .dev()
            .rename(moved(saves, from, &mut b1), moved(saves, to, &mut b2));
        if r.is_ok() {
            self.mark_gone(from);
            self.unmark_gone(to);
        }
        r
    }

    fn dup(&mut self, fd: i32) -> Result<i32, Errno> {
        self.dev().dup(fd)
    }

    fn chdir(&mut self, path: &[u8]) -> Result<(), Errno> {
        self.dev().chdir(path)
    }

    fn cwd(&mut self, into: &mut [u8]) -> Option<usize> {
        self.dev().cwd(into)
    }

    fn sync(&mut self, fd: i32) -> Result<(), Errno> {
        self.dev().sync(fd)
    }

    fn input_open(&mut self, turn: u8) -> Result<(), Errno> {
        let got = self.dev().input_open(turn);
        self.answer(Call::InputOpen, got, |_| ())
    }

    fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
        // the device's own presses read (and dropped): the cost counted,
        // the owner's hands never steering a replay
        let got = self.dev().input_poll();
        if self.tape.sync(Call::Poll) == Sync::Fill {
            // no press here in the sitting: none now
            return Ok(None);
        }
        self.tape.poll().unwrap_or(got)
    }

    fn gfx_open(&mut self) -> Result<Gfx, Errno> {
        self.dev().gfx_open()
    }

    fn gfx_frame(&mut self, parts: &[&[u32]]) -> Result<(), Errno> {
        let got = self.dev().gfx_frame(parts);
        let now = (self.ticks)();
        let us = now.saturating_sub(self.last);
        self.last = now;
        let at = now.saturating_sub(self.start);
        if self.loading && self.until_dem && us < LOAD_US {
            // a quick frame inside a load: play only if a run of them comes
            self.quick.add(us, at);
            if self.quick.frames >= PLAY_RUN {
                self.until_dem = false;
                self.loading = false;
                let q = core::mem::take(&mut self.quick);
                self.map.merge(&q);
            }
        } else if self.loading && (self.until_dem || us >= LOAD_US) {
            if self.quick.frames > 0 {
                // the quick ones were the loading screen's: load too
                let q = core::mem::take(&mut self.quick);
                self.map.loads += u32::try_from(q.frames).unwrap_or(u32::MAX);
                self.map.load_us += q.real_us;
            }
            self.map.load(us, at);
        } else {
            self.loading = false;
            self.map.add(us, at);
        }
        let r = self.answer(Call::GfxFrame, got, |_| ());
        if self.over()
            && let Some(stop) = self.stop
        {
            self.say_over();
            self.end();
            stop();
        }
        r
    }

    fn gfx_wait(&mut self) -> Result<(), Errno> {
        self.dev().gfx_wait()
    }

    fn gfx_quiet(&mut self, hold: bool) -> bool {
        self.dev().gfx_quiet(hold)
    }

    fn gfx_look(&mut self, level: u8) -> bool {
        self.dev().gfx_look(level)
    }

    fn screen_pump(&mut self) {
        self.dev().screen_pump();
    }

    fn gfx_close(&mut self) -> Result<(), Errno> {
        self.dev().gfx_close()
    }

    fn code_hint(&mut self, hot: bool) {
        self.dev().code_hint(hot);
    }

    fn module_load(&mut self, name: &[u8]) -> Result<Module, Errno> {
        self.dev().module_load(name)
    }

    fn module_free(&mut self, handle: usize) -> Result<(), Errno> {
        self.dev().module_free(handle)
    }

    fn module_find(&mut self, handle: usize, name: &[u8]) -> Result<usize, Errno> {
        self.dev().module_find(handle, name)
    }

    fn module_name(&mut self, handle: usize, function: usize) -> Result<usize, Errno> {
        self.dev().module_name(handle, function)
    }

    fn module_reason(&mut self) -> &'static core::ffi::CStr {
        self.dev().module_reason()
    }

    fn end(&mut self) {
        // how near the sitting the replay kept, however it ended
        let mut buf = [0u8; 160];
        let mut w = Fill {
            buf: &mut buf,
            len: 0,
            cut: false,
        };
        let (skipped, filled) = (self.tape.skipped, self.tape.filled);
        let _ = writeln!(
            w,
            "rp-bench: kept to the tape through {skipped} filler records read past and {filled} filler calls answered without it"
        );
        let n = w.len;
        let _ = self.dev().write(1, &buf[..n]);
        if let Some(fd) = self.results {
            let _ = self.dev().write(fd, &buf[..n]);
        }
        // the last map's frames, then the whole replay's
        if self.map.frames > 0 {
            self.end_map();
        }
        let all = self.all;
        let say = self.say;
        say(b"(the whole replay)", &all, self.dev());
        self.dev().end();
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::string::String;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::vec::Vec;

    use super::*;
    use crate::tape::{TapeOut, Taped};

    #[test]
    fn frames_give_the_average_the_1_percent_low_the_slow_share_and_the_worst_second() {
        let mut f = Frames::new();
        let mut at = 0;
        // 99 frames of 20 ms (50 fps), one of 100 ms (10 fps)
        for k in 0..100 {
            let us = if k == 50 { 100_000 } else { 20_000 };
            at += us;
            f.add(us, at);
        }
        assert_eq!(f.frames, 100);
        assert_eq!(f.real_us, 2_080_000);
        // 100 frames in 2.08 s: 48.07 fps
        assert_eq!(f.fps_x100(), 4807);
        // the slowest 1% is the one 100 ms frame, at its step's middle
        assert_eq!(f.low1_x100(), 100_000_000 / 100_500);
        // 100 ms of 2080 under 20 fps: 4.8%
        assert_eq!(f.slow_permille(), 48);
        // the first second held 50 frames; the second, with the slow
        // frame, 46
        assert_eq!(f.worst_second, Some((46, 1_000_000)));
        // merged twice over: the same rates
        let mut all = Frames::new();
        all.merge(&f);
        all.merge(&f);
        assert_eq!(
            (all.fps_x100(), all.low1_x100()),
            (f.fps_x100(), f.low1_x100())
        );
        assert_eq!(all.frames, 200);
    }

    #[test]
    fn none_yet_and_a_frame_past_the_histogram_are_safe() {
        let f = Frames::new();
        assert_eq!((f.fps_x100(), f.low1_x100(), f.slow_permille()), (0, 0, 0));
        let mut f = Frames::new();
        // a 10 s frame (a map's load): the last step, seconds with none
        f.add(10_000_000, 10_000_000);
        assert_eq!(f.hist[STEPS - 1], 1);
        // the first second, which the long frame ended with none, is the
        // worst
        assert_eq!(f.worst_second, Some((0, 0)));
        assert_eq!(f.slow_permille(), 1000);
    }

    #[test]
    fn a_map_is_named_from_its_file_and_only_a_map() {
        assert_eq!(map_of(b"/Ports/valve/maps/c1a0e.bsp"), Some(&b"c1a0e"[..]));
        assert_eq!(map_of(b"maps/c0a0.bsp"), Some(&b"c0a0"[..]));
        assert_eq!(map_of(b"/Ports/valve/c1a0e.bsp"), None);
        assert_eq!(map_of(b"/Ports/valve/maps/c1a0e.wad"), None);
        assert_eq!(map_of(b"c1a0e.bsp"), None);
        assert_eq!(map_of(b"/Ports/valve/notmaps/c1a0e.bsp"), None);
    }

    #[test]
    fn the_saves_folder_moves_and_nothing_else_does() {
        let s: (&[u8], &[u8]) = (b"/Ports/valve/save", b"rp-xash/sit1.save");
        let mut buf = [0u8; PATH];
        assert_eq!(
            moved(s, b"/Ports/valve/save/quick.sav", &mut buf),
            b"rp-xash/sit1.save/quick.sav"
        );
        let mut buf = [0u8; PATH];
        assert_eq!(
            moved(s, b"/Ports/valve/maps/c0a0.bsp", &mut buf),
            b"/Ports/valve/maps/c0a0.bsp"
        );
        // no folder set: as it is
        let mut buf = [0u8; PATH];
        assert_eq!(moved((b"", b"x"), b"/a", &mut buf), b"/a");
        // too long to move: as it is, never cut
        let long = [b'a'; PATH];
        let mut path = Vec::from(&b"/Ports/valve/save/"[..]);
        path.extend_from_slice(&long);
        let mut buf = [0u8; PATH];
        assert_eq!(moved(s, &path, &mut buf), &path[..]);
    }

    /// A card in memory: files by path, handles into them (the tape at 9).
    #[derive(Default)]
    struct Disk {
        files: std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
        open: std::collections::BTreeMap<i32, (Vec<u8>, usize)>,
        next: i32,
        tape: Vec<u8>,
        tape_at: usize,
        dirs: Vec<Vec<u8>>,
    }

    impl Sys for Disk {
        fn write(&mut self, fd: i32, b: &[u8]) -> Result<usize, Errno> {
            let (path, _) = self.open.get(&fd).ok_or(Errno::BadHandle)?.clone();
            self.files.entry(path).or_default().extend_from_slice(b);
            Ok(b.len())
        }
        fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
            if fd == 9 {
                let n = into.len().min(self.tape.len() - self.tape_at);
                into[..n].copy_from_slice(&self.tape[self.tape_at..self.tape_at + n]);
                self.tape_at += n;
                return Ok(n);
            }
            let (path, at) = self.open.get(&fd).ok_or(Errno::BadHandle)?.clone();
            let f = &self.files[&path];
            let n = into.len().min(f.len() - at);
            into[..n].copy_from_slice(&f[at..at + n]);
            self.open.insert(fd, (path, at + n));
            Ok(n)
        }
        fn open(&mut self, p: &[u8], f: i32) -> Result<i32, Errno> {
            if f & rp_hal_cabi::flags::CREATE != 0 {
                self.files.insert(p.to_vec(), Vec::new());
            } else if !self.files.contains_key(p) {
                return Err(Errno::NoEntry);
            }
            self.next += 1;
            let fd = 20 + self.next;
            self.open.insert(fd, (p.to_vec(), 0));
            Ok(fd)
        }
        fn close(&mut self, fd: i32) -> Result<(), Errno> {
            self.open.remove(&fd);
            Ok(())
        }
        fn seek(&mut self, _fd: i32, by: i64, _w: i32) -> Result<i64, Errno> {
            Ok(by)
        }
        fn remove(&mut self, p: &[u8]) -> Result<(), Errno> {
            self.files.remove(p);
            Ok(())
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            0
        }
        fn stat(&mut self, p: &[u8]) -> Result<FileStat, Errno> {
            let f = self.files.get(p).ok_or(Errno::NoEntry)?;
            Ok(FileStat {
                size: f.len() as u64,
                folder: false,
                modified: 0,
            })
        }
        fn mkdir(&mut self, p: &[u8]) -> Result<(), Errno> {
            self.dirs.push(p.to_vec());
            Ok(())
        }
        fn dir_open(&mut self, p: &[u8]) -> Result<i32, Errno> {
            self.dirs.push([b"listed:", p].concat());
            Ok(30)
        }
    }

    /// 7h2: a save the replay loads is copied from the owner's folder into
    /// the tape's first, so it loads as he had it; the game's writes land
    /// in the copy; his own save is untouched; the load menu lists his
    /// folder as it is.
    #[test]
    fn a_replay_reads_the_owners_saves_and_writes_only_its_own_copies() {
        let mut mem = Mem(Vec::new());
        let mut rec = Played { us: 0, polls: 0 };
        {
            let mut t = Taped::new(&mut rec, &mut mem);
            t.args(&[b"xash"]);
        }
        let mut disk = Disk {
            tape: mem.0,
            ..Disk::default()
        };
        let his = b"/Ports/valve/save/quick.sav".to_vec();
        disk.files.insert(his.clone(), b"HIS SAVE".to_vec());
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut disk,
                fd: 9,
            },
            &mut buf,
        )
        .unwrap();
        let _ = stream.args();
        let mut r = Replaying::new(stream, still, quiet).saves(
            b"/Ports/valve/save",
            b"",
            b"rp-xash/sit1.save",
        );
        // the load menu: his folder listed
        let _ = r.dir_open(b"/Ports/valve/save");
        // loaded: the copy's handle reads his bytes
        let fd = r.open(&his, 0).unwrap();
        let mut got = [0u8; 16];
        let n = r.read(fd, &mut got).unwrap();
        assert_eq!(&got[..n], b"HIS SAVE");
        let _ = r.close(fd);
        // saved over: the copy written, his untouched
        let how = 1 | rp_hal_cabi::flags::CREATE | rp_hal_cabi::flags::TRUNCATE;
        let fd = r.open(&his, how).unwrap();
        r.write(fd, b"REPLAY").unwrap();
        let _ = r.close(fd);
        // spelled another way (its case, its folder's form): refused
        assert!(r.open(b"/Ports/valve/SAVE/quick.sav", how).is_err());
        assert!(r.remove(b"valve/save/quick.sav").is_err());
        assert_eq!(r.refused, 2);
        assert_eq!(disk.files[&his], b"HIS SAVE", "his save never written");
        assert_eq!(
            disk.files[&b"rp-xash/sit1.save/quick.sav".to_vec()],
            b"REPLAY"
        );
        assert!(
            disk.dirs.contains(&b"rp-xash/sit1.save".to_vec()),
            "its folder made"
        );
        assert!(
            disk.dirs.contains(&b"listed:/Ports/valve/save".to_vec()),
            "his folder listed"
        );
    }

    #[test]
    fn a_stretchs_line_says_its_numbers_and_its_frames() {
        let mut f = Frames::new();
        for k in 0..100u64 {
            f.add(if k == 50 { 60_000 } else { 20_000 }, k * 20_000);
        }
        let mut s = String::new();
        line(b"c1a0e", &f, true, &mut s).unwrap();
        assert!(
            s.starts_with(
                "rp-bench: c1a0e frames=100 real_ms=2040 slow_ms=60 loads=0 load_ms=0 fps=49.01 low1=16.52 slow=2.9%"
            ),
            "{s}"
        );
        assert!(s.ends_with(" hist=20:99,60:1"), "{s}");
        let mut b = [0u8; 20];
        let mut w = Fill {
            buf: &mut b,
            len: 0,
            cut: false,
        };
        line(b"c1a0e", &f, false, &mut w).unwrap();
        assert!(w.cut && w.len == 20);
    }

    /// A map's load (its slow frames after its file opens) is counted
    /// apart until the first quick frame; a slow frame in play is play.
    #[test]
    fn a_maps_load_is_counted_apart_from_its_play() {
        let mut f = Frames::new();
        // the load: 3 s, 400 ms; then play: 20 ms frames and one of 200
        f.load(3_000_000, 3_000_000);
        f.load(400_000, 3_400_000);
        let mut at = 3_400_000;
        for us in [20_000, 20_000, 200_000, 20_000] {
            at += us;
            f.add(us, at);
        }
        assert_eq!(
            (f.loads, f.load_us, f.frames, f.real_us),
            (2, 3_400_000, 4, 260_000)
        );
        assert_eq!(f.slow_us, 200_000, "a slow frame in play counts");
        // no second of play with no frames: the load restarted the count
        f.add(20_000, at + 1_000_000);
        assert_eq!(f.worst_second, Some((4, 3_400_000)));
    }

    /// The engine's relative paths are the card's from its folder: a save
    /// opened as `valve/save/x` is the saves' folder's, as `/g/valve/save/x`.
    #[test]
    fn a_relative_path_is_read_from_the_programs_folder() {
        struct Cwd;
        impl Sys for Cwd {
            fn write(&mut self, _: i32, b: &[u8]) -> Result<usize, Errno> {
                Ok(b.len())
            }
            fn read(&mut self, _: i32, _: &mut [u8]) -> Result<usize, Errno> {
                Ok(0)
            }
            fn open(&mut self, _: &[u8], _: i32) -> Result<i32, Errno> {
                Err(Errno::NoEntry)
            }
            fn close(&mut self, _: i32) -> Result<(), Errno> {
                Ok(())
            }
            fn seek(&mut self, _: i32, by: i64, _: i32) -> Result<i64, Errno> {
                Ok(by)
            }
            fn remove(&mut self, _: &[u8]) -> Result<(), Errno> {
                Ok(())
            }
            fn grow(&mut self, _: isize) -> Option<usize> {
                None
            }
            fn now_us(&mut self) -> u64 {
                0
            }
            fn cwd(&mut self, into: &mut [u8]) -> Option<usize> {
                into[..7].copy_from_slice(b"/g/game");
                Some(7)
            }
        }
        let mut b = [0u8; PATH];
        assert_eq!(
            absolute(&mut Cwd, b"valve/save/a.sav", &mut b),
            b"/g/game/valve/save/a.sav"
        );
        let mut b = [0u8; PATH];
        assert_eq!(
            absolute(&mut Cwd, b"./valve\\save\\a.sav", &mut b),
            b"/g/game/valve/save/a.sav"
        );
        let mut b = [0u8; PATH];
        assert_eq!(
            absolute(&mut Cwd, b"/Ports/valve/x", &mut b),
            b"/Ports/valve/x"
        );
        let mut b = [0u8; PATH];
        assert_eq!(absolute(&mut Cwd, b"\\Ports\\x", &mut b), b"/Ports/x");
    }

    /// A timer and a teller of their own for the save tests (the timed
    /// test's are shared statics; tests run at once).
    fn still() -> u64 {
        0
    }
    fn quiet(_name: &[u8], _f: &Frames, _sys: &mut dyn Sys) {}

    /// 7h2: a sitting keeps the save it starts from, as it was before the
    /// game overwrote it; its replay then loads that one, never the save
    /// the owner has now.
    #[test]
    fn a_sitting_keeps_its_starting_save_and_its_replay_loads_it() {
        let his = b"/g/save/quick.sav".to_vec();
        let kept = b"rp-xash/sit2.save/quick.sav".to_vec();
        let mut disk = Disk::default();
        disk.files.insert(his.clone(), b"BEFORE".to_vec());
        let mut mem = Mem(Vec::new());
        {
            let mut t =
                Taped::new(&mut disk, &mut mem).keeping_saves(b"/g/save", b"rp-xash/sit2.save");
            t.args(&[b"xash"]);
            // loaded, then saved over in play
            let fd = t.open(&his, 0).unwrap();
            let _ = t.close(fd);
            let how = 1 | rp_hal_cabi::flags::CREATE | rp_hal_cabi::flags::TRUNCATE;
            let fd = t.open(&his, how).unwrap();
            t.write(fd, b"AFTER").unwrap();
            let _ = t.close(fd);
        }
        assert_eq!(disk.files[&his], b"AFTER", "the sitting plays as ever");
        assert_eq!(disk.files[&kept], b"BEFORE", "its start kept");
        // the replay reads the kept start, not his save as it is now
        disk.tape = mem.0;
        let lvl = b"/g/save/c1a0.hl1".to_vec();
        disk.files.insert(lvl.clone(), b"HIS LATER PLAY".to_vec());
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut disk,
                fd: 9,
            },
            &mut buf,
        )
        .unwrap();
        let _ = stream.args();
        let mut r = Replaying::new(stream, still, quiet).saves(
            b"/g/save",
            b"rp-xash/sit2.save",
            b"rp-xash/replay.save",
        );
        let fd = r.open(&his, 0).unwrap();
        let mut got = [0u8; 16];
        let n = r.read(fd, &mut got).unwrap();
        assert_eq!(&got[..n], b"BEFORE");
        let _ = r.close(fd);
        // the replay saves over it: its work copy written
        let how = 1 | rp_hal_cabi::flags::CREATE | rp_hal_cabi::flags::TRUNCATE;
        let fd = r.open(&his, how).unwrap();
        r.write(fd, b"REPLAYED").unwrap();
        let _ = r.close(fd);
        // a level file the game deletes stays deleted: not copied in again
        // from his folder (Half-Life clears its level files at a new game)
        let _ = r.remove(&lvl);
        assert!(r.open(&lvl, 0).is_err(), "deleted in this replay");
        // made again, it is there
        let fd = r.open(&lvl, how).unwrap();
        let _ = r.close(fd);
        assert!(r.open(&lvl, 0).is_ok());
        // the kept start and his own untouched: the next replay starts
        // from BEFORE again
        assert_eq!(disk.files[&his], b"AFTER", "his save as his play left it");
        assert_eq!(disk.files[&lvl], b"HIS LATER PLAY", "his level file");
        assert_eq!(disk.files[&kept], b"BEFORE", "the kept start");
        assert_eq!(
            disk.files[&b"rp-xash/replay.save/quick.sav".to_vec()],
            b"REPLAYED"
        );
    }

    /// The recording's device: a 16 ms frame, a key every third poll.
    struct Played {
        us: u64,
        polls: u32,
    }

    impl Sys for Played {
        fn write(&mut self, _fd: i32, b: &[u8]) -> Result<usize, Errno> {
            Ok(b.len())
        }
        fn read(&mut self, _fd: i32, _into: &mut [u8]) -> Result<usize, Errno> {
            Err(Errno::BadHandle)
        }
        fn open(&mut self, _p: &[u8], _f: i32) -> Result<i32, Errno> {
            Err(Errno::NoEntry)
        }
        fn close(&mut self, _fd: i32) -> Result<(), Errno> {
            Ok(())
        }
        fn seek(&mut self, _fd: i32, by: i64, _w: i32) -> Result<i64, Errno> {
            Ok(by)
        }
        fn remove(&mut self, _p: &[u8]) -> Result<(), Errno> {
            Ok(())
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            self.us += 16_000;
            self.us
        }
        fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
            self.polls += 1;
            Ok(self.polls.is_multiple_of(3).then_some(Event {
                kind: 1,
                code: 7,
                down: 1,
                pad: 0,
                x: 10,
                y: 20,
                time_us: self.us,
            }))
        }
        fn snd_room(&mut self) -> Result<u32, Errno> {
            Ok(512)
        }
        fn snd_write(&mut self, s: &[i16]) -> Result<u32, Errno> {
            Ok(s.len() as u32)
        }
        fn gfx_frame(&mut self, _parts: &[&[u32]]) -> Result<(), Errno> {
            Ok(())
        }
    }

    struct Mem(Vec<u8>);

    impl TapeOut for &mut Mem {
        fn put(&mut self, _sys: &mut dyn Sys, bytes: &[u8]) -> bool {
            self.0.extend_from_slice(bytes);
            true
        }
    }

    /// The replay's device: its own clock and no keys pressed, the tape's
    /// file at handle 9, every path opened kept.
    struct Card {
        tape: Vec<u8>,
        at: usize,
        us: u64,
        opened: Vec<Vec<u8>>,
    }

    impl Sys for Card {
        fn write(&mut self, _fd: i32, b: &[u8]) -> Result<usize, Errno> {
            Ok(b.len())
        }
        fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
            if fd != 9 {
                return Err(Errno::BadHandle);
            }
            // a few bytes at a time: the window refilled often
            let n = into.len().min(37).min(self.tape.len() - self.at);
            into[..n].copy_from_slice(&self.tape[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
        fn open(&mut self, p: &[u8], f: i32) -> Result<i32, Errno> {
            // opened to write, or a map read (a save only read, to copy it
            // into the tape's folder, is not kept: 7h2)
            if f != 0 || !p.starts_with(b"/Ports/valve/save") {
                self.opened.push(p.to_vec());
            }
            Err(Errno::NoEntry)
        }
        fn close(&mut self, _fd: i32) -> Result<(), Errno> {
            Ok(())
        }
        fn seek(&mut self, _fd: i32, by: i64, _w: i32) -> Result<i64, Errno> {
            Ok(by)
        }
        fn remove(&mut self, _p: &[u8]) -> Result<(), Errno> {
            Ok(())
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            self.us += 3;
            self.us
        }
        fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
            Ok(None)
        }
        fn snd_room(&mut self) -> Result<u32, Errno> {
            Ok(99)
        }
        fn snd_write(&mut self, _s: &[i16]) -> Result<u32, Errno> {
            Ok(1)
        }
        fn gfx_frame(&mut self, _parts: &[&[u32]]) -> Result<(), Errno> {
            Ok(())
        }
    }

    /// A game's play: each map opened, then frames of the clock, the keys,
    /// the sound and a frame drawn; the save written. What steered it.
    fn play(s: &mut dyn Sys, maps: &[(&[u8], u32)]) -> Vec<String> {
        let mut seen = Vec::new();
        for &(map, frames) in maps {
            let mut path = Vec::from(&b"/Ports/valve/maps/"[..]);
            path.extend_from_slice(map);
            path.extend_from_slice(b".bsp");
            let _ = s.open(&path, 0);
            for _ in 0..frames {
                seen.push(std::format!("{}", s.now_us()));
                seen.push(std::format!("{:?}", s.input_poll()));
                seen.push(std::format!("{:?}", s.snd_room()));
                seen.push(std::format!("{:?}", s.snd_write(&[0; 64])));
                seen.push(std::format!("{:?}", s.gfx_frame(&[])));
            }
        }
        let _ = s.open(b"/Ports/valve/save/quick.sav", 1);
        seen
    }

    /// The CPU's timer for the test: 25 ms a frame (40 fps).
    static TICKS: AtomicU64 = AtomicU64::new(0);
    fn ticks() -> u64 {
        TICKS.fetch_add(25_000, Ordering::Relaxed)
    }

    static SAID: Mutex<Vec<(String, u64, u64)>> = Mutex::new(Vec::new());
    fn say(name: &[u8], f: &Frames, _sys: &mut dyn Sys) {
        SAID.lock().unwrap().push((
            String::from_utf8_lossy(name).into_owned(),
            f.frames,
            f.fps_x100(),
        ));
    }

    #[test]
    fn a_replay_plays_the_recording_again_and_times_each_map() {
        // recorded
        let mut dev = Played { us: 0, polls: 0 };
        let mut mem = Mem(Vec::new());
        let maps: [(&[u8], u32); 2] = [(b"c1a0", 30), (b"c1a0d", 12)];
        let recorded = {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"xash", b"-rpdemo", b"sit1"]);
            play(&mut t, &maps)
        };
        // replayed on a device whose clock and keys differ
        let mut card = Card {
            tape: mem.0,
            at: 0,
            us: 0,
            opened: Vec::new(),
        };
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut card,
                fd: 9,
            },
            &mut buf,
        )
        .expect("a tape");
        assert_eq!(stream.args().map(|w| w.count()), Some(3));
        TICKS.store(0, Ordering::Relaxed);
        SAID.lock().unwrap().clear();
        let mut r = Replaying::new(stream, ticks, say).saves(
            b"/Ports/valve/save",
            b"",
            b"rp-xash/sit1.save",
        );
        let replayed = play(&mut r, &maps);
        assert_eq!(replayed, recorded, "every answer the play's");
        assert!(r.left().is_none() && r.done());
        assert!(r.over(), "an unattended run ends here");
        r.end();
        // each map's frames said, then the whole: 40 fps by the CPU's timer
        let said = SAID.lock().unwrap().clone();
        let names: Vec<_> = said.iter().map(|s| (s.0.as_str(), s.1)).collect();
        assert_eq!(
            names,
            [("c1a0", 30), ("c1a0d", 12), ("(the whole replay)", 42)]
        );
        assert!(said.iter().all(|s| s.2 == 4000), "{said:?}");
        // the save went to the tape's folder, never written in the owner's
        assert!(
            card.opened
                .iter()
                .any(|p| p == b"rp-xash/sit1.save/quick.sav")
        );
        assert!(
            !card
                .opened
                .iter()
                .any(|p| p.starts_with(b"/Ports/valve/save"))
        );
    }

    #[test]
    fn a_replay_that_plays_differently_leaves_the_tape_and_keeps_its_numbers() {
        let mut dev = Played { us: 0, polls: 0 };
        let mut mem = Mem(Vec::new());
        {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"xash"]);
            play(&mut t, &[(b"c2a1", 10)]);
        }
        let mut card = Card {
            tape: mem.0,
            at: 0,
            us: 0,
            opened: Vec::new(),
        };
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut card,
                fd: 9,
            },
            &mut buf,
        )
        .expect("a tape");
        stream.args();
        let mut r = Replaying::new(stream, still, quiet);
        // the game draws a frame where the tape had its clock read: left,
        // the device answering from there, no panic
        let _ = r.gfx_frame(&[]);
        let left = r.left().expect("left");
        assert_eq!(left.made, Call::GfxFrame);
        assert_eq!(left.taped, Some(Call::Time));
        let _ = r.now_us();
        assert_eq!(r.map.frames, 1, "the frames up to there stand");
    }

    /// A played map's load lasts until the game starts its recording,
    /// whatever quick frames its loading screen draws on the way; a
    /// demo's map (the attract loop's) loads by the frame rule.
    #[test]
    fn a_maps_load_lasts_until_its_recording_starts() {
        static CLOCK: AtomicU64 = AtomicU64::new(0);
        fn clock() -> u64 {
            CLOCK.load(Ordering::Relaxed)
        }
        let mut dev = Played { us: 0, polls: 0 };
        let mut mem = Mem(Vec::new());
        {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"xash"]);
        }
        let mut card = Card {
            tape: mem.0,
            at: 0,
            us: 0,
            opened: Vec::new(),
        };
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut card,
                fd: 9,
            },
            &mut buf,
        )
        .expect("a tape");
        stream.args();
        let mut r = Replaying::new(stream, clock, quiet).lenient().records(true);
        let frame = |r: &mut Replaying<'_, '_>, ms: u64| {
            CLOCK.fetch_add(ms * 1000, Ordering::Relaxed);
            let _ = r.gfx_frame(&[]);
        };
        let _ = r.open(b"/Ports/valve/maps/t0a0.bsp", 0);
        // the load: long, a quick loading-screen frame, long again
        for ms in [900, 30, 400, 300, 255] {
            frame(&mut r, ms);
        }
        assert_eq!(
            (r.map.loads, r.map.frames),
            (5, 0),
            "all load, the quick one too"
        );
        let _ = r.open(b"valve/rec-1.dem", 1 | rp_hal_cabi::flags::CREATE);
        // play: a slow frame now is play's
        for ms in [40, 150, 40] {
            frame(&mut r, ms);
        }
        assert_eq!((r.map.loads, r.map.frames), (5, 3));
        assert_eq!(r.map.slow_us, 150_000, "a slow frame in play counts");
        // a demo playing from the pak (no .dem opened): a run of quick
        // frames is its play, the run's own frames with it
        let _ = r.open(b"/Ports/valve/maps/hldemo2.bsp", 0);
        assert_eq!(r.map.frames, 0, "a new map");
        r.dem_written = false;
        r.until_dem = true;
        for ms in [700, 30, 600] {
            frame(&mut r, ms);
        }
        for _ in 0..PLAY_RUN + 5 {
            frame(&mut r, 20);
        }
        assert_eq!((r.map.loads, r.map.frames), (3, PLAY_RUN + 5));
        assert!(
            r.map.worst_second.is_none_or(|(n, _)| n > 0),
            "no second before the play counted as one with no frames"
        );
        // a demo playing: its map loads by the frame rule
        let _ = r.open(b"/Ports/valve/hldemo1.dem", 0);
        let _ = r.open(b"/Ports/valve/maps/hldemo1.bsp", 0);
        for ms in [500, 20, 300] {
            frame(&mut r, ms);
        }
        assert_eq!((r.map.loads, r.map.frames), (1, 2));
    }

    /// R734: a lenient replay keeps to the tape when a load reads the
    /// clock and the sound more or fewer times than the sitting did, and
    /// still gives every press where the sitting had it; the clock never
    /// goes back.
    #[test]
    fn a_lenient_replay_keeps_to_the_tape_through_filler_and_never_drops_a_press() {
        let mut dev = Played { us: 0, polls: 0 };
        let mut mem = Mem(Vec::new());
        {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"xash"]);
            play(&mut t, &[(b"c2a1", 9)]);
        }
        let mut card = Card {
            tape: mem.0,
            at: 0,
            us: 0,
            opened: Vec::new(),
        };
        let mut buf = [0u8; 300];
        let mut stream = Stream::new(
            SysFeed {
                sys: &mut card,
                fd: 9,
            },
            &mut buf,
        )
        .expect("a tape");
        stream.args();
        let mut r = Replaying::new(stream, still, quiet).lenient();
        let _ = r.open(b"/Ports/valve/maps/c2a1.bsp", 0);
        let (mut presses, mut last) = (0, 0u64);
        for f in 0..9 {
            // frame 1: no clock read; frame 2: three; others as taped
            let reads = match f {
                1 => 0,
                2 => 3,
                _ => 1,
            };
            for _ in 0..reads {
                let t = r.now_us();
                assert!(t >= last, "the clock never goes back");
                last = t;
            }
            // frame 4: an extra poll and sound read before the taped ones
            if f == 4 {
                assert_eq!(r.snd_played().ok(), r.snd_played().ok().or(None));
                let _ = r.input_poll();
            }
            if let Ok(Some(e)) = r.input_poll() {
                assert_eq!(e.code, 7);
                presses += 1;
            }
            let _ = r.snd_room();
            let _ = r.snd_write(&[0; 64]);
            let _ = r.gfx_frame(&[]);
            assert_eq!(r.left(), None, "frame {f} kept to the tape");
        }
        assert_eq!(presses, 3, "every taped press given");
        assert!(r.tape.skipped >= 1 && r.tape.filled >= 3);
    }
}
