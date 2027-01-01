//! The recordings (R697, out of main.rs, R787a): what a run records (input,
//! frames, the carousel's faces) onto the card, a recording's start, its
//! pause for a game, its stop and delete.

#[allow(clippy::wildcard_imports)]
use super::*;

/// What a page's build records its bands into (R554).
pub(super) struct RecTap<'a> {
    pub(super) r: &'a mut Recording,
    pub(super) card: &'a mut Option<(Card, u32)>,
    pub(super) pics: &'static rp_draw::pics::Pics<'static>,
    pub(super) now: u64,
    /// The pages' glass lit by the streaks (the lit backdrop's copy
    /// had room).
    pub(super) streaks: bool,
}

/// The screen recorder (R554, `rp_today::rec`): the recorder and its
/// ring, made once in the RAM pool, and the recording running.
pub(super) struct Recording {
    pub(super) rec: rp_capture::Recorder<'static>,
    pub(super) ring: rp_today::rec::Ring<'static>,
    pub(super) live: Option<RecLive>,
    /// A recording asked for (when, ms) and not begun ([`rec_due`]).
    pub(super) asked: Option<u64>,
    /// The last recording saved, for the banner's DELETE.
    pub(super) saved: Option<[u8; 64]>,
    /// The next recording's card run, looked for while the screen is
    /// still (R573).
    pub(super) ahead: rp_today::rec::Ahead,
}

impl Recording {
    /// Recording to the card.
    pub(super) fn to_card(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.staged.is_some())
    }

    /// Going to LegacySync's page (R827).
    pub(super) fn to_link(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.staged.is_none())
    }
}

/// A recording running: its file (`None`: a stream to LegacySync, R827) and
/// what it last recorded outside the frames (`None`: nothing yet, recorded
/// at the next frame).
pub(super) struct RecLive {
    pub(super) staged: Option<rp_fat::Staged>,
    pub(super) name: [u8; 64],
    /// The games it has been through: each has a name of its own.
    pub(super) games: u8,
    pub(super) t0: u64,
    pub(super) light: Option<(bool, u8)>,
    pub(super) window: Option<Option<rp_app::aurora::Backdrop>>,
    pub(super) layer: Option<Option<(u8, Window)>>,
    pub(super) scene: Option<Option<(u16, u16, u16, u16)>>,
    /// A screen kept within the recording: only then may a frame start
    /// from it (the replay has no kept screen from before).
    pub(super) kept: bool,
    /// The compositor was told to keep the screen this pass.
    pub(super) keep: bool,
    /// The next frame starts from the kept screen.
    pub(super) seed: bool,
    /// The CPU's time in the recorder (frames and events made, the
    /// ring's write-throughs) and in the card's writes, microseconds
    /// (71 minutes of either fit): the cost the run log reports at the
    /// stop.
    pub(super) rec_us: u32,
    /// The most any one call of the recorder took (us).
    pub(super) rec_worst: u32,
    pub(super) card_us: u32,
    /// The carousel's faces the replay can't make itself, read out a
    /// part at a time (R576), and the next one's id.
    pub(super) owes: [Option<Owe>; 2 * rp_ring::PAGES + rp_capture::cards::APPS],
    pub(super) face_id: u16,
    /// The open apps whose card the replay has as it is now (a bit each,
    /// R479): the others' pictures go in as the switcher opens, by need.
    pub(super) cards_named: u32,
    /// The faces there before the recording began named (held).
    pub(super) faces_named: bool,
    /// Where the ring's cards stand as the replay last heard (R1146).
    pub(super) places: rp_ring::Places,
    /// The screen as shown is not in the recording yet: its last frame
    /// waited for its pictures (R561's share) and was dropped, or the
    /// shade closed over a screen it restored without drawing. The
    /// screen is drawn whole again until a frame of it is recorded
    /// (`rec_owed`; run emu-game-rec, 2026-12-07: Classic's desktop at
    /// rest, the key let go before a game and the desktop after it
    /// were never recorded, the replay showing the key pressed).
    pub(super) owed: bool,
    /// The last frame offered to the recording (ms).
    pub(super) drawn_ms: u64,
    /// The shade was open at the last pass.
    pub(super) shade: bool,
    /// A frame went into the stream before all its pictures (R827): the
    /// screen is drawn whole once they are in.
    pub(super) holes: bool,
}

impl RecLive {
    /// One begun at `now` (ms), nothing recorded yet.
    #[optimize(size)]
    pub(super) fn new(staged: Option<rp_fat::Staged>, name: [u8; 64], now: u64) -> Self {
        Self {
            staged,
            name,
            games: 0,
            t0: now,
            light: None,
            window: None,
            layer: None,
            scene: None,
            kept: false,
            keep: false,
            seed: false,
            rec_us: 0,
            rec_worst: 0,
            card_us: 0,
            owes: [None; 2 * rp_ring::PAGES + rp_capture::cards::APPS],
            face_id: 0,
            cards_named: 0,
            faces_named: false,
            places: rp_ring::Places::REST,
            owed: true,
            drawn_ms: now,
            shade: true,
            holes: false,
        }
    }

    /// Picture `h` (face `card` of the replay's) owed to the recording: its
    /// id. The same picture owed twice is read once, as the newer.
    fn owe(&mut self, h: Handle, card: u8, epoch: u32) -> u16 {
        let id = self.face_id;
        self.face_id = self.face_id.wrapping_add(1);
        for o in &mut self.owes {
            if o.is_some_and(|o| o.h == h) {
                *o = None;
            }
        }
        if let Some(o) = self.owes.iter_mut().find(|o| o.is_none()) {
            *o = Some(Owe {
                id,
                at: 0,
                h,
                card,
                epoch,
            });
        }
        id
    }
}

/// A carousel face being read out into the recording (R576): its id
/// there, the next byte, its picture, its card, the ring's memory
/// epoch it was made in.
#[derive(Clone, Copy)]
pub(super) struct Owe {
    pub(super) id: u16,
    pub(super) at: u32,
    pub(super) h: Handle,
    pub(super) card: u8,
    pub(super) epoch: u32,
}

/// A carousel face's bytes (`Ring::take_face`'s picture).
pub(super) const FACE_BYTES: u32 = (8u32 << rp_ring::HALF_CODE) * 2 * FACE_ROWS as u32;

/// The build a recording names.
pub(super) const REC_BUILD: &[u8] =
    concat!("RetroPane rp-today ", env!("CARGO_PKG_VERSION")).as_bytes();

/// `f` with the recorder and its card sink (nothing while none runs).
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_with(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    f: impl FnOnce(&mut rp_capture::Recorder<'static>, &mut dyn rp_capture::Sink),
) {
    let mut f = Some(f);
    rec_with_dyn(r, card, &mut |rec, sink| {
        if let Some(f) = f.take() {
            f(rec, sink);
        }
    });
}

/// One event into the recording (nothing while none runs): the one
/// copy every single-event site calls (R620: the chime's event paid
/// for by the closures it replaced).
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_event(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
    kind: u8,
    data: &[u8],
) {
    rec_with_dyn(r, card, &mut |rec, sink| {
        rec.event(now_ms, kind, data, sink)
    });
}

/// The mouse's pointer into the recording ([`rp_capture::event::CURSOR`]):
/// its plane is in no frame. Nothing is looked at while none is made.
#[inline(never)]
#[optimize(size)]
pub(super) fn cursor_event(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    at: Option<rp_capture::cursor::Place>,
    now_ms: u64,
) {
    use rp_capture::cursor::Told;
    static TOLD: rt::Global<Told> = rt::Global::new(Told::NONE);
    if !r.to_card() {
        TOLD.with(|t| *t = Told::NONE);
        return;
    }
    if let Some(d) = TOLD.with(|t| t.news(now_ms, at)) {
        rec_event(r, card, now_ms, rp_capture::event::CURSOR, &d);
    }
}

/// [`rec_with`]'s body, once for all its callers.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_with_dyn(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    f: &mut dyn FnMut(&mut rp_capture::Recorder<'static>, &mut dyn rp_capture::Sink),
) {
    let Some((mut st, name)) = r.live.as_ref().map(|l| (l.staged, l.name)) else {
        return;
    };
    if st.is_some() && card.is_none() {
        return;
    }
    // (a stream's ring full is the stream's end: the link takes it piece by
    // piece, a frame never waits for it)
    let mut w = |at: u32, d: &[u8]| match (&mut st, card.as_mut()) {
        (Some(st), Some((c, start))) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::rec::piece(&mut *c, *start, (st, rp_today::rec::path(&name)), at, d)
        }
        _ => false,
    };
    let mut sink = rp_today::rec::ToCard {
        ring: &mut r.ring,
        write: &mut w,
    };
    let t0 = rt::ticks();
    f(&mut r.rec, &mut sink);
    if let Some(l) = r.live.as_mut() {
        l.staged = st;
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        l.rec_us = l.rec_us.saturating_add(us);
        l.rec_worst = l.rec_worst.max(us);
    }
}

/// A station's sound on its way into the recording: the bytes the player
/// takes, copied where it takes them (the loop or the sound thread) and
/// written out by the loop ([`radio_out`]). Its room is the recorder's
/// (`rp_today::rec::TAP`): nothing more held when nothing records.
struct Tap {
    buf: &'static mut [u8],
    head: usize,
    n: usize,
    /// Recording, and the station isn't LegacySync's own link (its sound
    /// is kept by the PC that sends it).
    on: bool,
    hub: bool,
    /// The next bytes begin a station, and where they are heard (ms).
    first: bool,
    pos: u32,
    /// Bytes with no room (the loop away over a second).
    lost: u32,
}

static TAP: rt::Global<Tap> = rt::Global::new(Tap {
    buf: &mut [],
    head: 0,
    n: 0,
    on: false,
    hub: false,
    first: false,
    pos: 0,
    lost: 0,
});

/// The tap's room, once at the start.
pub(super) fn radio_room(buf: &'static mut [u8]) {
    TAP.with(|t| t.buf = buf);
}

/// A station opened: what comes next is its beginning.
pub(super) fn radio_opened(url: &[u8]) {
    TAP.with(|t| {
        (t.head, t.n, t.first, t.pos) = (0, 0, true, 0);
        t.hub = rp_player::hub::is_hub(url);
    });
}

/// The bytes the player just took.
pub(super) fn radio_took(b: &[u8]) {
    TAP.with(|t| {
        if !t.on || t.hub || t.buf.is_empty() {
            return;
        }
        let len = t.buf.len();
        if b.len() > len - t.n {
            t.lost = t.lost.saturating_add(b.len() as u32);
            return;
        }
        let at = (t.head + t.n) % len;
        let k = b.len().min(len - at);
        t.buf[at..at + k].copy_from_slice(&b[..k]);
        t.buf[..b.len() - k].copy_from_slice(&b[k..]);
        t.n += b.len();
    });
}

/// The tap on (with the place the next bytes are heard, if a station
/// plays already) or off.
pub(super) fn radio_tap(pos: Option<u32>) {
    TAP.with(|t| match pos {
        Some(pos) if !t.on => {
            (t.head, t.n, t.first, t.pos, t.lost, t.on) = (0, 0, true, pos, 0, true);
        }
        Some(_) => {}
        None => t.on = false,
    });
}

/// Whether what streams is LegacySync's own link.
pub(super) fn radio_hub() -> bool {
    TAP.with(|t| t.hub)
}

/// Whether the tap is on.
pub(super) fn radio_tapped() -> bool {
    TAP.with(|t| t.on)
}

/// What the tap holds, into the recording, in pieces (`all`: the last
/// short one too).
#[inline(never)]
#[optimize(size)]
pub(super) fn radio_out(r: &mut Recording, card: &mut Option<(Card, u32)>, now_ms: u64, all: bool) {
    if r.live.is_none() {
        return;
    }
    let mut data = [0u8; 5 + 512];
    // (a pass's most: 16 KB, a second of a 128K station)
    for _ in 0..32 {
        let n = TAP.with(|t| {
            if !t.on || t.n < if all { 1 } else { 512 } {
                return 0;
            }
            let n = t.n.min(512);
            data[0] = u8::from(core::mem::take(&mut t.first));
            data[1..5].copy_from_slice(&t.pos.to_le_bytes());
            let k = n.min(t.buf.len() - t.head);
            data[5..5 + k].copy_from_slice(&t.buf[t.head..t.head + k]);
            data[5 + k..5 + n].copy_from_slice(&t.buf[..n - k]);
            t.head = (t.head + n) % t.buf.len();
            t.n -= n;
            n
        });
        if n == 0 {
            return;
        }
        rec_event(r, card, now_ms, rp_capture::event::RADIO, &data[..5 + n]);
    }
}

/// The last wallpaper load's time by part (`rp_today::WallSplit`,
/// backlog rank 1: os-0012 took 290 ms a load; the part to make faster
/// is measured first). "convert" is YUV, the look, the dither and the
/// frost's sums; the line is short because rp-today is at its budget.
#[inline(never)]
#[optimize(size)]
pub(super) fn wall_split_line(t: rp_today::WallSplit) {
    let us = |ticks: u32| ticks / 13 * 4;
    let _ = rp_logln!(
        RunLog,
        "wallpaper load by part: convert {} us, upload {} us, frost blur {} us, frost written {} us",
        us(t.convert),
        us(t.upload),
        us(t.blur),
        us(t.frost)
    );
}

/// The ring's next whole sectors written (up to `most` bytes).
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_flush(r: &mut Recording, card: &mut Option<(Card, u32)>, most: usize) {
    let Some((Some(mut st), name)) = r.live.as_ref().map(|l| (l.staged, l.name)) else {
        return;
    };
    if let Some((c, start)) = card.as_mut() {
        let start = *start;
        let t0 = rt::ticks();
        let _ = r.ring.flush(
            &mut |at, d| {
                rp_hal_x51v::cardsink::settle_sd();
                let to = (&mut st, rp_today::rec::path(&name));
                rp_today::rec::piece(&mut *c, start, to, at, d)
            },
            most,
        );
        if let Some(l) = r.live.as_mut() {
            l.staged = Some(st);
            l.card_us = l
                .card_us
                .saturating_add(rt::ticks().wrapping_sub(t0) / 13 * 4);
        }
    }
}

/// A recording started (the shade's RECORD SCREEN): its file reserved
/// on the card, its header and the wallpaper written.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_start(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    now_ms: u64,
    scratch: &mut [u8],
    wallpaper: &[u8],
) {
    if r.to_card() {
        return;
    }
    super::live::let_go(r, now_ms, true);
    let Some((c, start)) = card.as_mut() else {
        shell.tell("No SD card");
        return;
    };
    let start = *start;
    let (year, t) = shell.rec_clock();
    let mut s = (now_ms / 1000 % 60) as u8;
    let mut name = rp_today::rec::name(i64::from(year), t.month, t.day, t.hour, t.minute, s);
    // R573: each part of the start timed (os-0011's 10.5 s was one
    // number for all of them).
    let t_name = rt::ticks();
    rp_hal_x51v::cardsink::settle_sd();
    let settled = rt::ticks();
    for _ in 0..60 {
        if !rp_today::rec::taken(&mut *c, start, rp_today::rec::path(&name)) {
            break;
        }
        s = (s + 1) % 60;
        name = rp_today::rec::name(i64::from(year), t.month, t.day, t.hour, t.minute, s);
    }
    let t0 = rt::ticks();
    // The run found ahead while the screen was still (R573), claimed
    // whole now (R578); one looked for now only if it has none.
    let ahead = r.ahead.take();
    let found_ahead = ahead.is_some();
    let staged =
        match rp_today::rec::claim(&mut *c, start, rp_today::rec::path(&name), ahead, scratch) {
            Ok(st) => st,
            Err(e) => {
                let _ = rp_logln!(
                    RunLog,
                    "recorder: no run reserved on the card ({})",
                    e.name()
                );
                shell.tell("Card is full");
                return;
            }
        };
    let claimed = rt::ticks();
    r.ring.reset(staged.len());
    r.live = Some(RecLive::new(Some(staged), name, now_ms));
    rec_with(r, card, |rec, sink| rec.restart(REC_BUILD, now_ms, sink));
    rec_wallpaper(
        r,
        card,
        shell.system().wallpaper,
        now_ms,
        scratch,
        wallpaper,
    );
    shell.set_recording(Some(rp_shell::recorder::Run::default()));
    let _ = rp_logln!(
        RunLog,
        "recorder: started at {now_ms} ms into {} ({} KiB, run found {}, {} us: settle {}, name {}, claim {}, header+wallpaper {} us)",
        rp_today::rec::path(&name),
        staged.len() >> 10,
        if found_ahead { "ahead" } else { "now" },
        rt::ticks().wrapping_sub(t_name) / 13 * 4,
        settled.wrapping_sub(t_name) / 13 * 4,
        t0.wrapping_sub(settled) / 13 * 4,
        claimed.wrapping_sub(t0) / 13 * 4,
        rt::ticks().wrapping_sub(claimed) / 13 * 4
    );
}

/// A recording asked for begins once the tap is answered on the screen and
/// nothing moves (half a second at most): its start is 125 ms of card work
/// in one piece (the file's run claimed, the wallpaper written), and done in
/// the tap's own pass it held the shade's closing 246 and 371 ms on the
/// X51v (today-0273).
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_due(
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    pages: &mut [Page; 3],
    still: bool,
    now_ms: u64,
) {
    let Some(asked) = ls.recording.asked else {
        return;
    };
    if (!still || shell.needs_frame()) && now_ms.wrapping_sub(asked) < 500 {
        return;
    }
    // The live screen (R827) let go a pass before: what a recording is told
    // once (the map, the film, the radar) is told again to this one.
    if ls.recording.to_link() {
        super::live::let_go(&mut ls.recording, now_ms, true);
        return;
    }
    ls.recording.asked = None;
    rec_start(
        &mut *ls.recording,
        card,
        shell,
        now_ms,
        ls.map_scratch,
        ls.wallpaper,
    );
    if ls.recording.live.is_none() {
        return;
    }
    super::live::pages_afresh(pages, ls);
}

/// R570 (run os-0010): a recording running as a game starts goes on
/// through it. The game records itself: its engine's own demo (a few KB a
/// second of the server's messages, streamed to the card by the port),
/// asked of the port by the hand-over file
/// ([`rp_today::rec::GAME_DEMO_FILE`]); a `GAME` event names it; and
/// everything recorded so far goes to the card (a game that never gives
/// the machine back leaves a recording that replays to here). False, and
/// nothing recorded, if the hand-over could not be written: the recording
/// is then finished as before the game ([`rec_stop`]).
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_into_game(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) -> bool {
    // (the live page looks on after the game)
    super::live::let_go(r, now_ms, false);
    let Some((name, games, Some(mut st))) = r.live.as_ref().map(|l| (l.name, l.games, l.staged))
    else {
        return false;
    };
    let Some((demo, len)) = rp_today::rec::demo_name(&name, games) else {
        return false;
    };
    let mut words = [0u8; 40];
    words[..8].copy_from_slice(b"-rpdemo ");
    words[8..8 + len].copy_from_slice(&demo[..len]);
    words[8 + len] = b'\n';
    let put = card.as_mut().is_some_and(|(c, start)| {
        rp_hal_x51v::cardsink::settle_sd();
        AnyVolume::mount(&mut *c, *start).is_ok_and(|mut vol| {
            rp_today::cardread::with(|scratch| {
                vol.put(rp_today::rec::GAME_DEMO_FILE, &words[..9 + len], scratch)
                    .is_ok()
            })
        })
    });
    if !put {
        let _ = rp_logln!(
            RunLog,
            "recorder: the game's hand-over ({}) could not be written: the recording finished before the game",
            rp_today::rec::GAME_DEMO_FILE
        );
        return false;
    }
    rec_event(r, card, now_ms, rp_capture::event::GAME, &demo[..len]);
    let t0 = rt::ticks();
    let synced = card.as_mut().is_some_and(|(c, start)| {
        let start = *start;
        r.ring.sync(&mut |at, d| {
            rp_hal_x51v::cardsink::settle_sd();
            let to = (&mut st, rp_today::rec::path(&name));
            rp_today::rec::piece(&mut *c, start, to, at, d)
        })
    });
    let _ = rp_logln!(
        RunLog,
        "recorder: through the game at {now_ms} ms (R570): its demo {}.dem asked of the port, {} bytes recorded so far {} in {} us",
        core::str::from_utf8(&demo[..len]).unwrap_or("?"),
        r.ring.len(),
        if synced {
            "on the card"
        } else {
            "NOT on the card"
        },
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
    if let Some(l) = r.live.as_mut() {
        l.games = l.games.saturating_add(1);
        l.staged = Some(st);
    }
    true
}

/// R588: the card's cut-short writes settled, at the start and after
/// each game: a game's demo killed before its close (a fault, the hang
/// watchdog, Power's forced way back, a power cut) kept as the demo so
/// far where its claim's note says (`AnyVolume::node_keep_claims`),
/// every other claim freed (`node_recover`; before this nothing in the
/// OS freed one: each killed demo held its 64 MiB claim for good).
/// Whether an old program's saves wait to be put in place (ADR-0043),
/// asked of the same opened card.
#[inline(never)]
#[optimize(size)]
pub(super) fn keep_claims(card: &mut Option<(Card, u32)>, when: &str) -> bool {
    let Some((c, start)) = card.as_mut() else {
        return false;
    };
    let Some((kept, freed, saves)) = claims_kept(c, *start) else {
        return false;
    };
    if kept != Some(0) || freed != Some(0) {
        let _ = rp_logln!(
            RunLog,
            "card: {when}: {} claim(s) kept as their files (R588), {} cut-short write(s) freed",
            kept.map_or(-1, i64::from),
            freed.map_or(-1, i64::from)
        );
    }
    let Some((wait, ticks)) = saves else {
        return false;
    };
    let _ = rp_logln!(
        RunLog,
        "card: {when}: old programs' saves waiting: {}, asked in {} us",
        if wait { "yes" } else { "none" },
        ticks / 13 * 4
    );
    wait
}

/// [`keep_claims`]'s card work, its volume in this frame alone and the
/// log's formatting in the caller's: together they had put Today's
/// deepest call path over its stack line (`cargo xtask stacks`,
/// 2026-12-12). `None` when the card won't mount.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::type_complexity)] // (one caller, which names each)
pub(super) fn claims_kept(
    c: &mut Card,
    start: u32,
) -> Option<(Option<u32>, Option<u32>, Option<(bool, u32)>)> {
    rp_hal_x51v::cardsink::settle_sd();
    let mut vol = AnyVolume::mount(&mut *c, start).ok()?;
    let kept = rp_today::cardread::with(|scratch| vol.node_keep_claims(scratch)).ok();
    // R1162: the files being written over many passes, cut short the same
    let held = rp_today::claimed::sweep(&mut vol);
    let freed = vol.node_recover().ok().map(|n| n + held);
    let saves = rp_kernel_os::OLD_PROGRAMS.then(|| {
        let t0 = rt::ticks();
        // (a card that can't say: asked again where it is opened for them)
        let wait = rp_today::oldsaves::waiting(&mut vol).unwrap_or(true);
        (wait, rt::ticks().wrapping_sub(t0))
    });
    Some((kept, freed, saves))
}

/// An old program's tape beside the recording running cut to its length
/// (R1351); nothing for a port, which makes none.
#[inline(never)]
#[optimize(size)]
pub(super) fn tape_after_game(r: &Recording, card: &mut Option<(Card, u32)>, scratch: &mut [u8]) {
    let word = r
        .live
        .as_ref()
        .and_then(|l| rp_today::rec::demo_name(&l.name, l.games.checked_sub(1)?));
    let (Some((word, n)), Some((c, start))) = (word, card.as_mut()) else {
        return;
    };
    rp_hal_x51v::cardsink::settle_sd();
    if let Some(all) = rp_today::rec::tape_cut(c, *start, &word[..n], scratch) {
        let _ = rp_logln!(RunLog, "recorder: the old program's tape is {all} bytes");
    }
}

/// The recording on after the game (R570, [`rec_into_game`]): the
/// 2700G's picture memory was the game's, so every picture is defined
/// again when next used, and what was last recorded outside the frames
/// (the look, the window, the layers, the 3D area, a kept screen) is
/// recorded again with the next frame.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_after_game(r: &mut Recording, now_ms: u64) {
    // (a run found before the game: found again, the card may be another)
    r.ahead = rp_today::rec::Ahead::new();
    let Some(l) = r.live.as_mut() else {
        return;
    };
    r.rec.lent_back();
    l.light = None;
    l.window = None;
    l.layer = None;
    l.scene = None;
    l.kept = false;
    let _ = rp_logln!(
        RunLog,
        "recorder: on after the game at {now_ms} ms ({} bytes so far)",
        r.ring.len()
    );
}

/// The recording stopped (STOP RECORDING, a full run or a refused
/// write): what was made written out and linked, the banner up.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_stop(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    now_ms: u64,
) {
    super::live::let_go(r, now_ms, false);
    if r.live.is_none() {
        return;
    }
    // (the pictures still owed, a fifth of a second at most)
    if let Some(pics) = r.rec.store {
        let t0 = rt::ticks();
        rec_with(r, card, |rec, sink| {
            let words = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
            while rec.catch_up(&words, sink) && rt::ticks().wrapping_sub(t0) < 650_000 {}
        });
    }
    radio_out(r, card, now_ms, true);
    radio_tap(None);
    rec_with(r, card, |rec, sink| rec.end(now_ms, sink));
    let mut flush = 0;
    let Some(live) = r.live.take() else {
        return;
    };
    let Some(mut st) = live.staged else {
        return;
    };
    let len = r.ring.len() as usize;
    let ring = &mut r.ring;
    let t_end = rt::ticks();
    let ok = card.as_mut().is_some_and(|(c, start)| {
        let start = *start;
        rp_hal_x51v::cardsink::settle_sd();
        let flushed = ring.finish(&mut |at, d| {
            let to = (&mut st, rp_today::rec::path(&live.name));
            rp_today::rec::piece(&mut *c, start, to, at, d)
        });
        flush = rt::ticks().wrapping_sub(t_end);
        // Cut to what it wrote either way (the run's rest freed).
        let cut = rp_today::cardread::with(|scratch| {
            rp_today::rec::finish(
                &mut *c,
                start,
                rp_today::rec::path(&live.name),
                len,
                scratch,
            )
        })
        .is_ok();
        flushed && cut
    });
    let stop = rt::ticks().wrapping_sub(t_end);
    let card_us = live
        .card_us
        .saturating_add(rt::ticks().wrapping_sub(t_end) / 13 * 4);
    shell.set_recording(None);
    let run = rp_shell::recorder::Run {
        ms: now_ms.saturating_sub(live.t0) as u32,
        bytes: len as u32,
    };
    if ok {
        r.saved = Some(live.name);
        shell.rec_saved(Some(run));
    } else {
        shell.tell("Recording not saved");
    }
    let _ = rp_logln!(
        RunLog,
        "recorder: {} at {now_ms} ms: {} ({len} bytes, {} frames, {} same skipped, {} before their pictures (R890), {} waited, {} fonts and images made way, {} defining before the first, {} bytes defined; CPU {} us a frame, {} us at most at once, card {} ms, the stop {} ms ({} of it the last of the ring); {} bytes of a station's sound lost{})",
        if ok { "saved" } else { "NOT saved" },
        rp_today::rec::path(&live.name),
        r.rec.frames,
        r.rec.same,
        r.rec.early,
        r.rec.waited,
        r.rec.cleared,
        r.rec.arming,
        r.rec.def_bytes,
        live.rec_us / r.rec.frames.max(1),
        live.rec_worst,
        card_us / 1000,
        stop / 3_250,
        flush / 3_250,
        TAP.with(|t| t.lost),
        match r.rec.stopped() {
            Some(rp_capture::Stop::TooManyStatics) => "; frames stopped: too many fonts or images",
            Some(rp_capture::Stop::FrameTooBig) => "; frames stopped: a frame too big",
            None => "",
        }
    );
}

/// The banner's DELETE: the recording just saved removed.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_delete(r: &mut Recording, card: &mut Option<(Card, u32)>) {
    let Some(name) = r.saved.take() else {
        return;
    };
    let gone = card.as_mut().is_some_and(|(c, start)| {
        rp_hal_x51v::cardsink::settle_sd();
        rp_today::rec::remove(&mut *c, *start, rp_today::rec::path(&name))
    });
    let _ = rp_logln!(
        RunLog,
        "recorder: {} {}",
        rp_today::rec::path(&name),
        if gone { "deleted" } else { "NOT deleted" }
    );
}

/// A moving list's area when `frame` changed inside it (the 3D
/// compose cuts it from the damage as it draws; the recorder keeps
/// it: audit C112). Out of `main`'s frame (the stack rule).
#[inline(never)]
pub(super) fn list_damaged(frame: &rp_draw::Frame) -> Option<rp_draw::Rect> {
    let (_, _, area) = rp_graphics::compose::eligible(frame).ok()?;
    frame
        .dirty()
        .iter()
        .any(|d| !d.intersect(&area).is_empty())
        .then_some(area)
}

/// What the screen frame about to be recorded needs first (the look,
/// the window's backdrop, the kept screen), then the frame itself
/// (the recorder's own mark left out; nothing while the shade is up:
/// it is never recorded).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_frame(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    shell: &Shell,
    frame: &Frame,
    pics: &'static rp_draw::pics::Pics<'static>,
    window: Option<rp_app::aurora::Backdrop>,
    now_ms: u64,
) {
    let link = r.to_link();
    let behind = link && super::live::behind(r);
    let Some(live) = r.live.as_mut() else {
        return;
    };
    // The look and the streaks' strength (R560): the frost a replay
    // lights.
    let light = (shell.light(), shell.system().streaks);
    let look = (live.light != Some(light)).then(|| {
        live.light = Some(light);
        light
    });
    let back = (frame.floor_picture() && live.window != Some(window)).then(|| {
        live.window = Some(window);
        rp_today::rec::backdrop_bytes(window)
    });
    let keep = core::mem::take(&mut live.keep);
    let seed = core::mem::take(&mut live.seed);
    // (the recorder's own marks are left out of a video, not of the live
    // screen)
    let shade = shell.shade_open() && !link;
    let hide = if link { 0..0 } else { shell.rec_hidden() };
    let mut owed = live.owed;
    let mut early = false;
    let mut r_owed = Some((&mut owed, &mut early));
    rec_with(r, card, |rec, sink| {
        use rp_capture::event;
        if let Some((l, s)) = look {
            rec.event(now_ms, event::LOOK, &[u8::from(l), s], sink);
        }
        if let Some((b, n)) = back {
            rec.event(now_ms, event::BACKDROP, &b[..n], sink);
        }
        if keep {
            rec.event(now_ms, event::KEEP, &[], sink);
        }
        if seed {
            rec.event(now_ms, event::SEED, &[], sink);
        }
        if behind {
            if let Some((o, _)) = r_owed.as_mut() {
                **o = true;
            }
        } else if !shade {
            let words = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
            rec.store = Some(pics);
            let (waited, early) = (rec.waited, rec.early);
            rec.frame(now_ms, frame, hide, &words, sink);
            if let Some((o, e)) = r_owed.as_mut() {
                **o = rec.waited != waited;
                **e = rec.early != early;
            }
        }
    });
    if let Some(live) = r.live.as_mut() {
        live.owed = owed;
        live.drawn_ms = now_ms;
        live.holes |= link && early;
    }
}

/// The screen drawn whole again while the recording lacks it
/// ([`RecLive::owed`]): after a frame that waited for its pictures, and
/// when the shade closes (it restores what it covered without a
/// frame). Called every pass; a whole frame only while owed.
#[inline(never)]
pub(super) fn rec_owed(r: &mut Recording, shell: &mut Shell) {
    // (a stream's: `live::kept_whole`)
    let Some(live) = r.live.as_mut().filter(|l| l.staged.is_some()) else {
        return;
    };
    let shade = shell.shade_open();
    if live.shade && !shade {
        live.owed = true;
    }
    live.shade = shade;
    if live.owed && !shade {
        shell.redraw_all();
    }
}

/// A frame drawn elsewhere than the screen (a page's band, the kept
/// screen's compose): the event naming where, then the frame.
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_frame_to(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    frame: &Frame,
    pics: &'static rp_draw::pics::Pics<'static>,
    kind: u8,
    data: &[u8],
    now_ms: u64,
) {
    if r.live.is_none() {
        return;
    }
    if kind == rp_capture::event::PAGE_BAND && r.to_link() && super::live::band_waits(r) {
        super::live::band_missed();
        return;
    }
    rec_with(r, card, |rec, sink| {
        rec.event(now_ms, kind, data, sink);
        let words = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
        rec.frame_to(now_ms, frame, &words, sink);
    });
}

/// The carousel's changes recorded (R576, before this pass's frame, so
/// a face taken from the shown screen is made by the replay from the
/// screen it has now): every face dropped, a face freed, taken from
/// the screen, held (pixels owed), the ring as set. Then owed faces
/// read out, a part ([`rp_capture::PIC_PART`]) at a time: four while
/// the screen is still, one while the ring is up, none otherwise
/// (`all`: every part, as the recording stops). Nothing while no
/// recording runs (and nothing kept for one).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_carousel(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    ring: &mut Ring,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    still: bool,
    all: bool,
    now_ms: u64,
    scratch: &mut [u8],
) {
    use rp_capture::event;
    let notes = core::mem::take(&mut ring.notes);
    let Some(live) = r.live.as_mut() else {
        (ring.rec_owed, ring.apps.owed) = (0, 0);
        ring.apps.notes = Default::default();
        let old = ring.retired.iter_mut().chain(&mut ring.apps.retired);
        for h in old.filter_map(Option::take) {
            let _ = gfx.free(ring.c, h);
        }
        return;
    };
    // The events, in order: at most 1 + 3 x 8 + 1.
    let mut evs = [(0u8, [0u8; 15], 0u8); 2 + 3 * rp_ring::PAGES];
    let mut n = 0;
    let mut push = |kind: u8, d: &[u8]| {
        let mut b = [0u8; 15];
        b[..d.len()].copy_from_slice(d);
        evs[n] = (kind, b, d.len() as u8);
        n += 1;
    };
    let mut held = notes.held | notes.kept;
    // (read out only once the ring is up: a stream may never show it)
    if !live.faces_named && (live.staged.is_some() || gfx.scene_area().is_some()) {
        live.faces_named = true;
        for (k, f) in ring.faces.iter().enumerate() {
            if f.is_some() {
                held |= 1 << k;
            }
        }
    }
    if notes.dropped {
        push(event::FACES_DROPPED, &[]);
    }
    for k in 0..rp_ring::PAGES {
        let b = 1u8 << k;
        if notes.gone & b != 0 {
            push(event::FACE_GONE, &[k as u8]);
        }
        if notes.shown & b != 0 {
            push(event::FACE, &[k as u8]);
        }
        if held & b != 0
            && let Some(h) = ring.faces[k]
        {
            let [i0, i1] = live.owe(h, k as u8, ring.epoch).to_le_bytes();
            push(event::FACE_HELD, &[k as u8, i0, i1]);
        }
    }
    // Its cards in another order, or on the move (R1146): said before the
    // ring they are in, only when they changed.
    let mut stand = None;
    if let Some((v, light, halo)) = notes.frame {
        if live.places != v.places {
            live.places = v.places;
            stand = Some(v.places.bytes());
        }
        let mut d = [0u8; 15];
        d[0] = u8::from(light);
        d[1..5].copy_from_slice(&v.pull.to_le_bytes());
        d[5..9].copy_from_slice(&v.swoop.unwrap_or(f32::NAN).to_le_bytes());
        d[9..13].copy_from_slice(&v.spin.to_le_bytes());
        d[13] = v.focus as u8;
        d[14] = u8::from(halo);
        push(event::RING, &d);
    }
    // A game took the 2700G: what was owed went with it.
    for o in &mut live.owes {
        if o.is_some_and(|o| o.epoch != ring.epoch) {
            *o = None;
        }
    }
    if n > 0 {
        rec_with(r, card, |rec, sink| {
            if let Some(b) = &stand {
                rec.event(now_ms, event::PLACES, b, sink);
            }
            for (kind, b, len) in &evs[..n] {
                rec.event(now_ms, *kind, &b[..usize::from(*len)], sink);
            }
        });
    }
    rec_cards(r, card, ring, now_ms);
    let parts = if r.to_link() && super::live::band_waits(r) {
        0
    } else if all {
        usize::MAX
    } else if still {
        4
    } else if gfx.scene_area().is_some() {
        1
    } else {
        0
    };
    let part = rp_capture::PIC_PART;
    let Some(scratch) = scratch.get_mut(..part) else {
        return;
    };
    let c = ring.c;
    let mut done = 0;
    while done < parts && !gfx.busy() {
        let Some(o) = r
            .live
            .as_ref()
            .and_then(|l| l.owes.iter().flatten().next().copied())
        else {
            break;
        };
        let slot = r
            .live
            .as_ref()
            .and_then(|l| l.owes.iter().position(|x| x.is_some_and(|x| x.id == o.id)))
            .unwrap_or(0);
        let len = (FACE_BYTES - o.at).min(part as u32);
        // Read 1 KB at a time (the stack rule), into the scratch.
        let mut ok = true;
        let mut words = [0u32; 256];
        let mut off = 0;
        while ok && off < len {
            let k = (len - off).min(1024);
            let w = &mut words[..(k / 4) as usize];
            ok = gfx
                .texture_words(c, o.h, o.at + off, rp_graphics::Words::Read(w))
                .is_ok();
            for (i, w) in w.iter().enumerate() {
                let at = off as usize + 4 * i;
                scratch[at..at + 4].copy_from_slice(&w.to_le_bytes());
            }
            off += k;
        }
        let Some(l) = r.live.as_mut() else { return };
        if !ok {
            // Refused (freed, or the core went busy): dropped; the
            // replay draws the plain card where it has no face.
            l.owes[slot] = None;
            continue;
        }
        let mut head = [0u8; 8];
        head[..2].copy_from_slice(&o.id.to_le_bytes());
        head[2..6].copy_from_slice(&o.at.to_le_bytes());
        head[6..8].copy_from_slice(&(len as u16).to_le_bytes());
        let raw = &scratch[..len as usize];
        rec_with(r, card, |rec, sink| {
            rec.event_squeezed(now_ms, event::FACE_PART, &head, raw, sink);
        });
        let Some(l) = r.live.as_mut() else { return };
        let read_whole = l.owes[slot].as_mut().is_some_and(|x| {
            x.at += len;
            x.at >= FACE_BYTES
        });
        if read_whole {
            l.owes[slot] = None;
            let mut old = ring.retired.iter_mut().chain(&mut ring.apps.retired);
            if let Some(old) = old.find(|x| **x == Some(o.h)) {
                *old = None;
                let _ = gfx.free(c, o.h);
            }
        }
        done += 1;
    }
    if let Some(l) = r.live.as_ref() {
        (ring.rec_owed, ring.apps.owed) = (0, 0);
        for o in l.owes.iter().flatten() {
            let k = usize::from(o.card);
            if let Some(n) = k.checked_sub(usize::from(rp_capture::cards::FACE_AT)) {
                if ring.apps.picture(n) == Some(o.h) {
                    ring.apps.owed |= 1 << n;
                }
            } else if ring.faces[k] == Some(o.h) {
                ring.rec_owed |= 1 << o.card;
            }
        }
    }
}

/// The task switcher's cards recorded (R479): a picture taken from the
/// shown screen is made by the replay from its own, a byte; one it can't
/// make (taken before the recording began, or from a screen nobody was
/// shown) is read out, and only once the switcher shows it; then the frame
/// set, its quads as set.
#[inline(never)]
#[optimize(size)]
fn rec_cards(r: &mut Recording, card: &mut Option<(Card, u32)>, ring: &mut Ring, now_ms: u64) {
    use rp_capture::{cards, event};
    let notes = core::mem::take(&mut ring.apps.notes);
    let Some(live) = r.live.as_mut() else { return };
    // (a picture's: at most one that went or came, and one held)
    let mut evs = [(0u8, [0u8; 3], 0usize); 2 * cards::APPS];
    let mut n = 0;
    let mut push = |kind: u8, b: [u8; 3], len: usize| {
        evs[n] = (kind, b, len);
        n += 1;
    };
    for k in 0..cards::APPS {
        let (b, face) = (1u32 << k, cards::FACE_AT + k as u8);
        if notes.gone & b != 0 {
            if live.cards_named & b != 0 {
                push(event::FACE_GONE, [face, 0, 0], 1);
            }
            live.cards_named &= !b;
        } else if notes.shown & b != 0 {
            push(event::FACE, [face, 0, 0], 1);
            live.cards_named |= b;
        } else if notes.kept & b != 0 {
            live.cards_named &= !b;
        }
        if notes.n > 0
            && live.cards_named & b == 0
            && let Some(h) = ring.apps.picture(k)
        {
            let [i0, i1] = live.owe(h, face, ring.epoch).to_le_bytes();
            push(event::FACE_HELD, [face, i0, i1], 3);
            live.cards_named |= b;
        }
    }
    let frame = &notes.frame[..usize::from(notes.n)];
    if n > 0 || !frame.is_empty() {
        rec_with(r, card, |rec, sink| {
            for (kind, b, len) in &evs[..n] {
                rec.event(now_ms, *kind, &b[..*len], sink);
            }
            if !frame.is_empty() {
                rec.event(now_ms, event::CARDS, frame, sink);
            }
        });
    }
}

/// When [`rec_pass`] last sent owed pictures (ticks).
static CAUGHT: rt::Global<u32> = rt::Global::new(0);

/// The page layer and the 3D area as shown now, recorded when they
/// change; the shell told how long and how big so far; the ring
/// written out while the screen is still (or half full); stopped when
/// the run is nearly full or a write was refused.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[optimize(size)]
pub(super) fn rec_pass(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    layer: Option<LayerState>,
    scene: Option<(u16, u16, u16, u16)>,
    pages: &[Page; 3],
    still: bool,
    now_ms: u64,
) {
    let Some(live) = r.live.as_mut() else {
        return;
    };
    let shown = layer.map(|l| {
        let tab = match l.src {
            Source::Picture(h) => pages
                .iter()
                .position(|p| p.is_some_and(|(ph, _)| ph == h))
                .map_or(u8::MAX, |i| i as u8),
            #[allow(unreachable_patterns)]
            _ => u8::MAX,
        };
        (tab, l.win)
    });
    let layer_ev = (live.layer != Some(shown)).then(|| {
        live.layer = Some(shown);
        let mut d = [0u8; 13];
        let n = match shown {
            Some((tab, w)) => {
                d[0] = tab;
                for (i, v) in [w.x, w.y, w.w, w.h, w.row, w.col].into_iter().enumerate() {
                    d[1 + 2 * i..3 + 2 * i].copy_from_slice(&v.to_le_bytes());
                }
                13
            }
            None => 0,
        };
        (d, n)
    });
    let scene_ev = (live.scene != Some(scene)).then(|| {
        live.scene = Some(scene);
        let mut d = [0u8; 8];
        let n = match scene {
            Some((x, y, w, h)) => {
                for (i, v) in [x, y, w, h].into_iter().enumerate() {
                    d[2 * i..2 + 2 * i].copy_from_slice(&v.to_le_bytes());
                }
                8
            }
            None => 0,
        };
        (d, n)
    });
    let t0 = live.t0;
    if layer_ev.is_some() || scene_ev.is_some() {
        rec_with(r, card, |rec, sink| {
            if let Some((d, n)) = layer_ev {
                rec.event(now_ms, rp_capture::event::LAYER, &d[..n], sink);
            }
            if let Some((d, n)) = scene_ev {
                rec.event(now_ms, rp_capture::event::SCENE, &d[..n], sink);
            }
        });
    }
    // The pictures frames recorded without them whole, a little at a time
    // while nothing moves (today-0271: they went all at once, 2.9 s)
    // (4 ms of it; with something small always moving, a record turning,
    // one piece each 100 ms)
    let caught = rt::ticks();
    // Before the first frame recorded: 3 ms of it every 12 ms whatever
    // moves (its frames then define little themselves); whole, and nothing
    // drawn for a tenth of a second, the screen drawn once to be recorded.
    if r.rec.is_arming() {
        if (still || caught.wrapping_sub(CAUGHT.with(|c| *c)) > 39_000)
            && let Some(pics) = r.rec.store
        {
            CAUGHT.with(|c| *c = caught);
            let mut more = true;
            rec_with(r, card, |rec, sink| {
                let words = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
                while more && rt::ticks().wrapping_sub(caught) < 9_750 {
                    more = rec.arm_on(&words, sink);
                }
            });
            if !more
                && let Some(live) = r.live.as_mut()
                && now_ms.saturating_sub(live.drawn_ms) > 100
            {
                live.owed = true;
            }
        }
    } else if (still || caught.wrapping_sub(CAUGHT.with(|c| *c)) > 325_000)
        && !(r.to_link() && super::live::band_waits(r))
        && let Some(pics) = r.rec.store
    {
        CAUGHT.with(|c| *c = caught);
        rec_with(r, card, |rec, sink| {
            let words = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
            while rec.catch_up(&words, sink) && still && rt::ticks().wrapping_sub(caught) < 13_000 {
            }
        });
    }
    if r.to_link() {
        return;
    }
    let half = r.ring.pending() as usize > rp_today::rec::RING / 2;
    if still || half {
        rec_flush(r, card, if half { 64 << 10 } else { 32 << 10 });
    }
    shell.set_recording(Some(rp_shell::recorder::Run {
        ms: now_ms.saturating_sub(t0) as u32,
        bytes: r.ring.len() as u32,
    }));
    if r.ring.failed() || r.ring.nearly_full(1 << 20) {
        let _ = rp_logln!(
            RunLog,
            "recorder: stopping at {now_ms} ms: {}",
            if r.ring.failed() {
                "a card write was refused or the run is full"
            } else {
                "the run reserved is nearly full"
            }
        );
        rec_stop(r, card, shell, now_ms);
    }
}

/// The wallpaper into a recording as the X51v keeps it (R573): the
/// built-in packed from the image, a pack's packed file from the card
/// a piece at a time, the user's own (kept as the screen's planes)
/// raw. Run os-0011 recorded the planes, 460,802 B of the 898 KB it
/// held before its first frame; the built-in packed is 97,794 B. Rule
/// 0: a screen recorder (Windows' Game Bar, Android's) records pixels
/// from the first frame; ours records what the screen is made of, and
/// the wallpaper as the file it came from.
#[optimize(size)]
#[inline(never)]
pub(super) fn rec_wallpaper(
    r: &mut Recording,
    card: &mut Option<(Card, u32)>,
    w: rp_app::system::Wallpaper,
    now_ms: u64,
    scratch: &mut [u8],
    raw: &[u8],
) {
    use rp_app::system::Wallpaper;
    use rp_capture::event;
    let mut sent = 0usize;
    match w {
        Wallpaper::BuiltIn => {
            for part in WALLPAPER_PACKED.chunks(PACK_CHUNK as usize) {
                rec_event(r, card, now_ms, event::WALLPAPER_PACKED, part);
            }
            sent = WALLPAPER_PACKED.len();
        }
        Wallpaper::Pack(n) => {
            let stem = [b'W', b'P', b'F', b'0', b'0' + n.min(9)];
            let (mut part, mut off) = (0u8, 0u64);
            while part < 26 {
                let got = card
                    .as_mut()
                    .and_then(|(c, start)| read_chunk(c, *start, stem, part, off, scratch));
                match got {
                    Some(0) => (part, off) = (part + 1, 0),
                    Some(k) => {
                        let piece = &scratch[..k];
                        rec_event(r, card, now_ms, event::WALLPAPER_PACKED, piece);
                        off += k as u64;
                        sent += k;
                    }
                    None => break,
                }
            }
        }
        Wallpaper::Own => {}
    }
    if sent == 0 {
        rec_event(r, card, now_ms, event::WALLPAPER, raw);
    }
    let _ = rp_logln!(
        RunLog,
        "recorder: the wallpaper recorded {} ({} bytes)",
        if sent == 0 {
            "as the screen's planes"
        } else {
            "packed"
        },
        if sent == 0 { raw.len() } else { sent }
    );
}

/// The recorder (2026-10-13): every sample while the pen is down, with
/// the filter's verdict, into the run log, so the filter is tuned on the
/// PC against the real taps.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pen_record(
    raw: &Option<rp_drv_tsc2046::RawTouch>,
    ev: Pen,
    was_down: bool,
    recorded: &mut u32,
    now_ms: u64,
    traced: &Option<(rp_drv_tsc2046::RawTouch, rp_drv_tsc2046::Trace)>,
) {
    // The recorder (2026-10-13): every sample while the pen is down, with
    // the filter's verdict, into the run log, so the filter is tuned on
    // the PC against the real taps instead of on the device by guesswork.
    // Up to RECORD samples (~25 s). The sample that ends a touch is
    // recorded whether or not the touch was reported (2026-10-14: a lift
    // before the press left no line, so the replay ran two touches
    // together). With no card log the lines have the run log's 64 KiB
    // alone, and the run's own words come after them (R990: 3,042 samples
    // filled it in emu-today, and all it said from there on was lost). The
    // emulator's film check reads the run log alone, card log or not
    // (2026-12-25: 2,311 samples filled it, and its last lines were lost).
    let most = if rp_hal_x51v::cardsink::current().is_some()
        && option_env!("RP_TODAY_FILM_TWIN").is_none()
    {
        RECORD
    } else {
        RECORD_IN_RAM
    };
    if (!REPLAY || REPLAY_RECORD)
        && (raw.is_some() || ev != Pen::Nothing || was_down)
        && *recorded < most
    {
        *recorded += 1;
        let what = match ev {
            Pen::Nothing => 'n',
            Pen::Down(..) => 'D',
            Pen::Move(..) => 'M',
            Pen::Hold(..) => 'H',
            Pen::Up(..) => 'U',
        };
        let ms = (now_ms & 0xFFFF_FFFF) as u32;
        match *traced {
            // The replay's (`RP_TODAY_REPLAY_RECORD`): as long a
            // line as a recording's, from the replayed values.
            _ if REPLAY => {
                let _ = match *raw {
                    Some(s) => {
                        rp_logln!(RunLog, "R {ms} {} {} {} 0 {what} 0 0 0 0 0", s.x, s.y, s.z1)
                    }
                    None => rp_logln!(RunLog, "R {ms} - - - - {what}"),
                };
            }
            // Then X and Y had they settled 16 conversions (32
            // kept; X's 32/64/128 columns 0 now that it settles
            // 32): how short a sample could be, from recordings.
            Some((s, t)) => {
                let [x16, x32, x64, x128] = t.x.early;
                let _ = rp_logln!(
                    RunLog,
                    "R {ms} {} {} {} {} {what} {x16} {x32} {x64} {x128} {}",
                    s.x,
                    s.y,
                    s.z1,
                    s.z2,
                    t.y.early[0]
                );
            }
            None => {
                let _ = rp_logln!(RunLog, "R {ms} - - - - {what}");
            }
        }
    }
}
