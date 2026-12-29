//! Weather's pictures (out of main.rs, R787a): the rain's bands and the
//! radar's jobs, the map kept on the card, the forecast kept, and the
//! snapshots read and written.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::claimed::{self, Claim};

/// Refreshes kept per opening (~1.6 s at 60 Hz).
pub(super) const TRACE: usize = 96;

/// The dock's dev relay (R132, quality audit C95: dev-only, TLS at the
/// PC while developing): the image brings up its own USB serial port
/// (the loader switched USB off before starting it) and asks the PC's
/// `cargo xtask net` for the Weather app's questions (settings, place
/// search, forecasts, the station). Off in the replay (on
/// with `RP_TODAY_REPLAY_NET`: the link checked unattended), or with
/// `RP_TODAY_NO_NET`; and off where the USB connector is a keyboard's
/// (`RP_TODAY_USB_HOST`): it has one owner.
pub(super) const NET: bool = !USB_HOST
    && option_env!("RP_TODAY_NO_NET").is_none()
    && (!REPLAY || option_env!("RP_TODAY_REPLAY_NET").is_some());
/// The default pack's file (pack 0, VClouds: its 250 px pictures only,
/// ~1.41 MB), kept packed in RAM even with a card in (the choice,
/// 2026-10-31): a card pulled mid-run never leaves a gap.
pub(super) const DEF_FILE: usize = 1536 * 1024;
/// A big picture's stream read from a card pack (the largest ~170 KB),
/// and a pack's table.
pub(super) const STREAM_BUF: usize = 256 * 1024;
/// Today's pictures kept made (R706, R153 step 3: `rp_today::snap`):
/// every size the screens show at once, ~1 MB at most (the store's
/// shell classes: 250 x2, 160 x6, 66 x8, 40 x16 and their table).
pub(super) const SNAP_BUF: usize = 1280 * 1024;
// The wallpaper is made in the kept pictures' room (os-slim R2, R954:
// `system_own_wall`), so it must hold the decode's work.
const _: () = assert!(SNAP_BUF >= rp_today::ownwall::WORK_WORDS * 4);
/// The keeper's tag while no pack is in yet (apart from every pack).
pub(super) const NOT_YET: u8 = 0xFE;

/// The relay's rain frames kept (RPRN, R184 step 2): two live frames
/// measured 10,800 and 10,908 bytes (2026-11-06), the relay refuses
/// any over 240,000; 2 MB holds 13 typical frames many times over and
/// eight of the largest; compacted when full.
pub(super) const RAIN_STORE: usize = 2 << 20;
/// The radar's frames composed in 2700G memory: 13 views at 16 bits at
/// most (rain in every band of every frame); usually far less, only
/// the bands where it rains.
pub(super) const RADAR_QUOTA: u32 =
    (rp_weather::radar::PAST * rp_weather::tiles::VIEW_W * 2 * rp_weather::tiles::VIEW_H) as u32;

pub(super) type Bands = rp_today::rain::BandPool<Handle>;

/// Frame `c`'s band slots given back.
pub(super) fn give_back(pool: &mut Bands, c: &mut Option<Composed>) {
    if let Some(c) = c.take() {
        for s in c.slots.into_iter().flatten() {
            pool.give(s);
        }
    }
}

/// Band pictures added to the radar's from what the pool has free
/// ([`rp_today::rain::pic_slots`]), two at most; logged.
#[inline(never)]
#[optimize(size)]
fn take_band_pics(gfx: &mut Graphics<'static, Mmio, Vram>, rc: ClientId, pool: &mut Bands) {
    use rp_today::rain::{BAND_H, PICS_A_ROUND, SLOT_BYTES, SLOTS, pic_slots};
    for _ in 0..PICS_A_ROUND {
        let want = BAND_ROOM.saturating_sub(pool.total());
        let mut n = pic_slots(want, gfx.pool_room().1);
        // (refused though it fits, by the radar's own share say: less)
        while n > 0 {
            if let Ok(h) = gfx.picture_rgb565_rows(rc, n * BAND_H) {
                if !pool.add(h, n) {
                    let _ = gfx.free_picture(rc, h);
                }
                break;
            }
            n = if n >= 12 { n / 2 } else { 0 };
        }
        if n == 0 {
            break;
        }
    }
    let _ = rp_logln!(
        RunLog,
        "radar: {} band slots of {SLOTS} wanted in 2700G memory ({} bytes)",
        pool.total(),
        u32::from(pool.total()) * SLOT_BYTES
    );
}

/// The band slots wanted (`emu-radar-loop`: only what the X51v had free on
/// kit 20).
const BAND_ROOM: u16 = match option_env!("RP_TODAY_BAND_SLOTS") {
    Some(_) => 48,
    None => rp_today::rain::SLOTS,
};

/// More room for the radar's frames: the next round's
/// ([`rp_today::rain::ROUNDS`]), and those after it until one gives some.
/// `true` if there is more.
///
/// The way A of 2026-11-06 had all three pages' pictures given up as Radar
/// opened, so leaving it held the screen 0.27 s for Now and 0.69 s for
/// Hourly (today-0303) while the page was drawn again. Phones and browsers
/// drop what isn't on screen the same way, all of it; here each is asked
/// for only when the rain has filled the room before it. The pages' own
/// client gives them back (ADR-0027: no service eviction).
///
/// Only with the page layer off: a page lent while the layer still showed
/// one stopped the plane path from turning it off, and Now stayed over the
/// radar (run today-0055).
#[inline(never)]
#[optimize(size)]
fn more_band_room(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: Option<ClientId>,
    ls: &mut Loop<'static>,
    pages: &mut [Page; 3],
) -> bool {
    use rp_today::rain::{ROUNDS, page_lent};
    if gfx.layer().is_some() || gfx.commit_pending() {
        return false;
    }
    let was = ls.band_pool.total();
    while usize::from(ls.band_rounds) < ROUNDS && ls.band_pool.total() == was && was < BAND_ROOM {
        let round = usize::from(ls.band_rounds);
        ls.band_rounds += 1;
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        if let Some(i) = page_lent(round) {
            let Some(pc) = pc else { continue };
            let part = super::draw::part_made_lent(gfx, pc, ls);
            let mut gave = part;
            if let Some((h, k)) = pages[i].take() {
                if gfx.free_picture(pc, h).is_ok() {
                    ls.pages_lent |= 1 << i;
                    gave = true;
                } else {
                    pages[i] = Some((h, k));
                }
            }
            if !gave {
                continue;
            }
            let _ = rp_logln!(
                RunLog,
                "radar: the rain filled its {was} band slots: page {i} lent its picture; lent now {:#05b} (Hourly 0b010)",
                ls.pages_lent
            );
        }
        take_band_pics(gfx, ls.rc, &mut ls.band_pool);
    }
    ls.band_pool.total() > was
}

/// The scratch a frame is composed in: the view's rain.
pub(super) struct RainScratch<'a> {
    pub(super) view: &'a mut [u32],
}

/// The radar's memory (os-slim R3, R955): the rain's store, the map's
/// layers, the map's view and the rain's, 5.6 MB together, carved from the
/// RAM pool as whole pages and lent back to the kernel
/// (`rp_kernel_os::pool_loan`) whenever the radar has no use for them: from
/// the start, again when it is idle ([`rp_shell::Shell::radar_idle`]), and
/// at a game's start; taken back (`pool_reclaim`) when the radar or a
/// program's map needs them.
///
/// Rule 0: Windows Mobile and our first version held them from start to
/// end, used or not (most sessions never open the radar); Android drops a
/// backgrounded activity's bitmaps under pressure (`onTrimMemory`) and
/// rebuilds them; Linux's CMA lends a region to others and migrates them
/// out when its the goal is it. Ours lends the pages to the kernel, which
/// hands them out after every other free frame (so taking them back finds
/// them free unless memory ran short), keeps them while the radar's frames
/// are fresh (reopened within ten minutes it is as it was, at once), and
/// rebuilds the map from its packed copy still in RAM (~175 ms, no card
/// read). Why it wins: 5.6 MB that every app and game has whenever the
/// radar isn't in use, the game's freeze no longer carrying 2 MB of rain
/// that doesn't compress, and nothing on screen changes.
pub(super) struct RadarMem {
    pub(super) store: rp_today::rain::Store<'static>,
    layers: &'static mut [u32],
    view_map: &'static mut [u32],
    view: &'static mut [u32],
}

const VIEW_PX: usize = rp_weather::tiles::VIEW_W * rp_weather::tiles::VIEW_H;
/// The four parts' words, each whole pages.
pub(super) const RADAR_WORDS: [usize; 4] = [
    (RAIN_STORE / 4).next_multiple_of(1024),
    rp_weather::maplayers::BYTES
        .div_ceil(4)
        .next_multiple_of(1024),
    VIEW_PX.next_multiple_of(1024),
    VIEW_PX.next_multiple_of(1024),
];
const _: () = assert!(rp_hal_x51v::devices::LOANS > RADAR_WORDS.len());

/// The radar's memory's runs while the kernel has them.
pub(super) type RadarLent = [rp_kernel_os::PoolLoan; 4];

impl RadarMem {
    /// The bytes it holds.
    pub(super) const BYTES: usize =
        (RADAR_WORDS[0] + RADAR_WORDS[1] + RADAR_WORDS[2] + RADAR_WORDS[3]) * 4;

    /// The map's layers, the map's view, the rain's view and the rain's
    /// store, each its exact length.
    pub(super) fn parts(
        &mut self,
    ) -> (
        &mut rp_today::rain::Store<'static>,
        &mut [u8],
        &mut [u32],
        &mut [u32],
    ) {
        let layers = rp_hal_mem::words_as_bytes_mut(self.layers);
        (
            &mut self.store,
            &mut layers[..rp_weather::maplayers::BYTES],
            &mut self.view_map[..VIEW_PX],
            &mut self.view[..VIEW_PX],
        )
    }

    /// The map's layers and its view.
    pub(super) fn map(&mut self) -> (&mut [u8], &mut [u32]) {
        let (_, layers, view, _) = self.parts();
        (layers, view)
    }

    /// The map's layers alone.
    pub(super) fn layers(&mut self) -> &mut [u8] {
        self.parts().1
    }

    /// From its four runs (fresh: the rain's store emptied).
    fn from_words([rain, layers, view_map, view]: [&'static mut [u32]; 4]) -> Self {
        Self {
            store: rp_today::rain::Store::new(rp_hal_mem::words_as_bytes_mut(rain)),
            layers,
            view_map,
            view,
        }
    }

    /// The runs lent to the kernel (the carves at start, or the memory
    /// given back): `None` (and the runs gone until the next start) if
    /// the kernel refused one, which only a wrong carve can make it do.
    pub(super) fn lend(words: [&'static mut [u32]; 4]) -> Option<RadarLent> {
        let [a, b, c, d] = words.map(rp_kernel_os::pool_loan);
        Some([a.ok()?, b.ok()?, c.ok()?, d.ok()?])
    }

    /// The memory taken back from the kernel; `Err` with the runs still
    /// lent if a page of one is held (memory short: tried again later).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn take(lent: RadarLent) -> Result<Self, RadarLent> {
        let [a, b, c, d] = lent.map(rp_kernel_os::pool_reclaim);
        match (a, b, c, d) {
            (Ok(a), Ok(b), Ok(c), Ok(d)) => Ok(Self::from_words([a, b, c, d])),
            (a, b, c, d) => {
                // Each part taken back lent again, so all four are lent.
                let again = |r: Result<&'static mut [u32], rp_kernel_os::PoolLoan>| match r {
                    Ok(w) => rp_kernel_os::pool_loan(w).ok(),
                    Err(l) => Some(l),
                };
                match (again(a), again(b), again(c), again(d)) {
                    (Some(a), Some(b), Some(c), Some(d)) => Err([a, b, c, d]),
                    _ => panic!("the radar's memory: a part not lent again"),
                }
            }
        }
    }

    /// Its runs back as words, what it held gone.
    fn into_words(self) -> [&'static mut [u32]; 4] {
        let rain = rp_hal_mem::bytes_as_words_mut(self.store.into_bytes());
        let Some(rain) = rain else {
            panic!("the radar's rain store off its words")
        };
        [rain, self.layers, self.view_map, self.view]
    }
}

/// The radar's memory opened when the radar or a program's map needs it,
/// and given back when the radar is idle (`game`: a game starts) with its
/// band pictures in 2700G memory: os-slim R3, R955. Logged both ways.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn radar_memory(
    radar: &mut Option<RadarMem>,
    ls: &mut Loop<'static>,
    kept: &mut KeptMap,
    shell: &mut Shell,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    radar_job: &mut Option<Job>,
    game: bool,
    quiet: bool,
    now_ms: u64,
) {
    let shown =
        shell.backdrop().is_some() || shell.radar_for_widget() || shell.prog_map_key().is_some();
    // (R477: an area of the street map being kept reads and writes the same
    // memory, so nothing is made ahead in it until that is done)
    let keeping = crate::osstreets::keeping(now_ms);
    let open = !game && (shown || keeping);
    // R1198: Weather up on another page: the map made ready before Radar is
    // tapped, the memory taken once nothing moves and given back as Weather
    // closes (nothing of the radar's was asked for: `radar_idle`).
    let ahead = shell
        .radar_ahead()
        .filter(|&k| !game && !keeping && kept.no_ahead != Some(k));
    let need = open || ahead.is_some();
    if (game || !shown) && ahead.is_none() && kept.step.loading() && !shell.radar_told() {
        kept.step = MapStep::Idle;
    }
    if radar.is_none() {
        // (the layers in RAM are in the radar's memory: gone with it)
        kept.ram = None;
    }
    // (R1185: what nobody has asked for yet takes only pages that are free,
    // and is the first to go when an app has taken its room)
    kept.early &= !open && radar.is_some();
    let free = rp_kernel_os::free_frames().0;
    let (left, app) = (rooms::left_free(), rooms::largest());
    if kept.early
        && !rp_today::ahead::may_stay(free, left, app)
        && radar_release(radar, ls, shell, gfx, radar_job, game)
    {
        (kept.step, kept.ram, kept.early) = (MapStep::Idle, None, false);
        return;
    }
    if need && radar.is_none() {
        let takes = RadarMem::BYTES / 4096;
        if !open && !(quiet && rp_today::ahead::may_take(free, takes, left, app)) {
            return;
        }
        // (refused: tried again a second on, the radar saying it's loading)
        if ls
            .radar_refused
            .is_some_and(|t| now_ms.wrapping_sub(t) < 1000)
        {
            return;
        }
        let Some(lent) = ls.radar_lent.take() else {
            return;
        };
        let t0 = rt::ticks();
        match RadarMem::take(lent) {
            Ok(m) => {
                *radar = Some(m);
                kept.early = !open;
                ls.radar_refused = None;
                let _ = rp_logln!(
                    RunLog,
                    "radar: its memory taken back from the kernel, {} bytes in {} us, {} pages left free",
                    RadarMem::BYTES,
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    rp_kernel_os::free_frames().0
                );
            }
            Err(lent) => {
                ls.radar_lent = Some(lent);
                ls.radar_refused = Some(now_ms);
                // (made ahead only where there is room: not asked again)
                kept.no_ahead = ahead.or(kept.no_ahead);
                let _ = rp_logln!(
                    RunLog,
                    "radar: its memory held by the kernel's ({} pages free): asked again in 1 s",
                    rp_kernel_os::free_frames().0
                );
            }
        }
    } else if !need
        && shell.radar_idle(game)
        && !kept.step.loading()
        && radar_release(radar, ls, shell, gfx, radar_job, game)
    {
        kept.ram = None;
    }
}

/// The street map's step (R477): a program's map closer than the relay
/// draws, or an area being kept, in the rain's view while no radar is up.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn streets_pass(
    radar: Option<&mut RadarMem>,
    ls: &mut Loop<'static>,
    kept: &mut KeptMap,
    shell: &mut Shell,
    card: &mut Option<(Card, u32)>,
    pen_down: bool,
    now_ms: u64,
) {
    let wanted = shell.prog_streets().is_some();
    if !pen_down {
        crate::osstreets::resume(card);
    }
    let Some(m) = radar.filter(|_| shell.backdrop().is_none()) else {
        crate::osstreets::forget();
        return;
    };
    if !(wanted || crate::osstreets::keeping(now_ms)) {
        return;
    }
    if !ls.card_tried {
        ls.card_tried = true;
        *card = take_card();
    }
    if wanted {
        // The layers in RAM become this map's.
        kept.ram = None;
        ls.layers_of = None;
        ls.coloured = None;
    }
    let (_, layers, _, view) = m.parts();
    let _ = crate::osstreets::step(
        shell,
        crate::osstreets::Parts {
            view,
            layers,
            scratch: &mut *ls.map_scratch,
            card: card.as_mut().map(|(c, start)| (c, *start)),
        },
        pen_down,
        now_ms,
    );
}

/// The radar's memory and its band pictures given back (the radar not
/// shown: its bands are off). True if it was held.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn radar_release(
    radar: &mut Option<RadarMem>,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    radar_job: &mut Option<Job>,
    game: bool,
) -> bool {
    let Some(mut m) = radar.take() else {
        return false;
    };
    crate::osstreets::forget();
    {
        if let Some(j) = radar_job.take() {
            j.give_back(&mut ls.band_pool);
        }
        for f in 0..rp_weather::radar::PAST {
            give_back(&mut ls.band_pool, &mut m.store.take_composed(f));
        }
        for h in ls.band_pool.take_pics().into_iter().flatten() {
            let _ = gfx.free_picture(ls.rc, h);
        }
        ls.radar_lent = RadarMem::lend(m.into_words());
        ls.banded = None;
        ls.band_rounds = 0;
        ls.gave_way = 0;
        ls.no_band_room = false;
        ls.filling = None;
        ls.layers_of = None;
        ls.coloured = None;
        shell.radar_released();
        let _ = rp_logln!(
            RunLog,
            "radar: its memory lent to the kernel ({} bytes{} and its band pictures{}), {} pages free",
            RadarMem::BYTES,
            if ls.radar_lent.is_some() {
                ""
            } else {
                ", REFUSED: kept nowhere"
            },
            if game {
                ", for a game"
            } else {
                ": idle past its refresh, or made ahead and the room wanted"
            },
            rp_kernel_os::free_frames().0
        );
    }
    true
}

/// A frame being composed, a step a pass (run today-0054: a whole
/// frame in one pass held the loop 0.56 s): step 0 expands its RPRN
/// answer, 1 finds the rainy bands, 2 on write a band each.
#[derive(Clone, Copy)]
pub(super) struct Job {
    pub(super) f: usize,
    pub(super) step: u8,
    pub(super) comp: Composed,
    /// When it started, and the time its steps took (decoding, the
    /// rest), us.
    pub(super) t0: u32,
    pub(super) decode_us: u32,
    pub(super) write_us: u32,
    /// Its answer didn't decode (audit C97): never composed as dry;
    /// the shell asks for it again once, then marks it lost.
    pub(super) bad: bool,
}

impl Job {
    pub(super) fn new(f: usize) -> Self {
        use rp_today::rain::BANDS;
        Self {
            f,
            step: 0,
            comp: Composed {
                slots: [None; BANDS],
                spans: [None; BANDS],
            },
            t0: rt::ticks(),
            decode_us: 0,
            write_us: 0,
            bad: false,
        }
    }

    /// Its band slots given back (abandoned).
    pub(super) fn give_back(self, pool: &mut Bands) {
        give_back(pool, &mut Some(self.comp));
    }
}

/// One step of `job` (frame `job.f`'s rain over `map` in `look`):
/// true once the frame is composed. `NoMemory`: no band slot free for
/// the band due (the job stays at that step). The caller has waited for
/// the engine (a slot given back may have been read by the last frame).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) fn job_step(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    rc: ClientId,
    pool: &mut Bands,
    store: &rp_today::rain::Store<'_>,
    job: &mut Job,
    map: &[u32],
    look: rp_weather::maplayers::Look,
    s: &mut RainScratch<'_>,
) -> Result<bool, rp_graphics::Error> {
    use rp_today::rain::{BAND_H, BANDS};
    use rp_weather::tiles::VIEW_W;
    let t0 = rt::ticks();
    let f = job.f;
    match usize::from(job.step) {
        0 => {
            // The relay's frame (RPRN), checked as hostile input; a
            // damaged one shows no rain and is said so.
            let got = store
                .tile(f, 0)
                .map(|b| rp_weather::rprn::decode(b, s.view));
            if got != Some(Ok(())) {
                // Never composed as a dry frame (audit C97): the caller
                // gives it back to the shell, which asks again once.
                job.bad = true;
                let _ = rp_logln!(
                    RunLog,
                    "radar: frame {f} wasn't read ({got:?}): asked again once, never shown dry"
                );
                job.decode_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
                return Ok(true);
            }
            job.decode_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
        }
        1 => job.comp.spans = rp_today::rain::bands_of(s.view),
        k => {
            let b = k - 2;
            if job.comp.spans[b].is_some() {
                let Some((slot, (h, row))) = pool.take().and_then(|s| Some((s, pool.at(s)?)))
                else {
                    return Err(rp_graphics::Error::NoMemory);
                };
                job.comp.slots[b] = Some(slot);
                // A row a quarter at a time: a whole row's words (960
                // bytes) sat on the image's stack (P6).
                let mut words = [0u32; VIEW_W / 8];
                for y in 0..BAND_H {
                    for q in 0..4 {
                        let at = usize::from(b as u16 * BAND_H + y) * VIEW_W + q * VIEW_W / 4;
                        rp_today::rain::row565(
                            &map[at..at + VIEW_W / 4],
                            &s.view[at..at + VIEW_W / 4],
                            look,
                            &mut words,
                        );
                        let off = u32::from(row + y) * (VIEW_W as u32 * 2)
                            + q as u32 * (VIEW_W as u32 / 2);
                        gfx.write_picture(rc, h, off, &words)?;
                    }
                }
            }
            job.write_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
            if b + 1 == BANDS {
                return Ok(true);
            }
        }
    }
    job.step += 1;
    Ok(false)
}

/// The wallpaper's bands pointed at `frame`'s slots (`None`: the map
/// alone); the areas where the rain differs from the frame shown
/// before, redrawn there only, returned for the shell.
#[inline(never)]
pub(super) fn show_bands(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    rc: ClientId,
    pool: &Bands,
    frame: Option<&Composed>,
    spans_shown: &mut [Option<(u16, u16)>; rp_today::rain::BANDS],
) -> Result<([rp_draw::Rect; rp_today::rain::AREAS], usize), rp_graphics::Error> {
    use rp_today::rain::{BAND_H, BANDS};
    let none = [None; BANDS];
    let spans = frame.map_or(none, |c| c.spans);
    let (areas, n) = rp_today::rain::changed(spans_shown, &spans, rp_today::MAP_TOP);
    let mut bands = [None; BANDS];
    if let Some(c) = frame {
        for (b, s) in bands.iter_mut().zip(c.slots) {
            *b = s.and_then(|s| pool.at(s));
        }
    }
    let nb = if bands.iter().any(Option::is_some) {
        BANDS
    } else {
        0
    };
    gfx.wallpaper_bands(rc, rp_today::MAP_TOP, BAND_H, &bands[..nb], &areas[..n])?;
    *spans_shown = spans;
    Ok((areas, n))
}

/// The desktop's Radar widget's question (R1146): what the shell says, and
/// with a map in, the picture composed into `out` behind it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn widget_asked(
    shell: &mut Shell,
    words: &[u8],
    radar: Option<&mut RadarMem>,
    kept: &mut KeptMap,
    (layers, coloured): (Option<MapOf>, Option<(MapOf, rp_weather::maplayers::Look)>),
    out: &mut [u8],
) -> Result<usize, &'static str> {
    use rp_app::kit::{RADAR_HEAD, RADAR_PIC};
    use rp_shell::radar_widget::Said;
    let (w, h) = RADAR_PIC;
    let whole = RADAR_HEAD + usize::from(w) * usize::from(h) * 2;
    let (head, px) = out
        .get_mut(..whole)
        .and_then(|o| o.split_at_mut_checked(RADAR_HEAD))
        .ok_or("no room")?;
    head.fill(0);
    let said = shell.radar_widget_asked(words);
    let (mut kind, mut frame) = match said {
        Said::Wait(n) => {
            head[1] = n;
            (b'W', None)
        }
        Said::Rain { f, minute, n } => {
            head[1] = n;
            head[2..4].copy_from_slice(&minute.to_le_bytes());
            (b'R', Some(usize::from(f)))
        }
        Said::Dry => (b'D', None),
        Said::None => (b'N', None),
    };
    let look = shell.radar_look();
    if matches!(kind, b'R' | b'D') {
        match radar {
            Some(m) if coloured == Some((MapOf::Place, look)) => {
                let (store, _, map, view) = m.parts();
                let t0 = rt::ticks();
                if let Some(f) = frame
                    && store.tile(f, 0).map(|b| rp_weather::rprn::decode(b, view)) != Some(Ok(()))
                {
                    // (asked for again once, as Radar's page does)
                    shell.radar_forget(f as u8);
                    (kind, frame) = (b'W', None);
                }
                if kind != b'W' {
                    let rain = frame.map(|_| &*view);
                    let _ = rp_today::rain::widget(map, rain, look, px);
                    let _ = rp_logln!(
                        RunLog,
                        "radar widget: {said:?} composed in {} us",
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
            }
            m => {
                // (its map in another look, or its memory not back yet)
                if m.is_some() && layers == Some(MapOf::Place) {
                    kept.colour_again(shell.radar_key());
                }
                kind = b'W';
            }
        }
    }
    head[0] = kind;
    if matches!(kind, b'R' | b'D' | b'N') {
        shell.radar_widget_got();
    }
    Ok(if matches!(kind, b'R' | b'D') {
        whole
    } else {
        RADAR_HEAD
    })
}

/// Whose map the radar's layers are (R184).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MapOf {
    /// The place shown's, drawn by the dock's relay.
    Place,
}
/// The layers coloured into `view` in `look` when they are `of`'s and
/// what is there is another look or another map's (R184, way C); true
/// if it coloured.
#[inline(never)]
pub(super) fn recolour(
    of: MapOf,
    look: Option<rp_weather::maplayers::Look>,
    layers_of: Option<MapOf>,
    coloured: &mut Option<(MapOf, rp_weather::maplayers::Look)>,
    layers: &[u8],
    view: &mut [u32],
) -> bool {
    let Some(l) = look.filter(|_| layers_of == Some(of)) else {
        return false;
    };
    if *coloured == Some((of, l)) {
        return false;
    }
    let t0 = rt::ticks();
    rp_weather::maplayers::colour(layers, l, view);
    *coloured = Some((of, l));
    let _ = rp_logln!(
        RunLog,
        "radar map: {of:?}'s layers coloured {l:?} in {} us",
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
    true
}

/// The time a pass of loading the map may take: a finger waits no longer.
const SLICE_US: u32 = 7_000;
/// Rows coloured a pass (117 ms for 462 on the X51v, kit 21: ~8 ms).
const COLOUR_ROWS: usize = 32;
/// Rows put under the page a pass (82 ms with the window's 178 round them,
/// kit 21: ~7 ms).
const PUT_ROWS: usize = 56;
/// Bytes read from the card a pass while another page is up (174 ms for
/// 234,411 on the X51v, kit 21: ~6 ms).
const AHEAD_PIECE: usize = 8 * 1024;

/// The place's kept map looked for on the card and its reading begun: its
/// CRC-32, or why there is none.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[optimize(size)]
fn find_map(
    kept: &mut KeptMap,
    key: rp_weather::mapcard::Key,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    map_file: &mut [u8],
    layers_of: &mut Option<MapOf>,
    coloured: &mut Option<(MapOf, rp_weather::maplayers::Look)>,
    now_ms: u64,
) -> Result<u32, &'static str> {
    if !*card_tried {
        *card_tried = true;
        *card = take_card();
    }
    let t0 = rt::ticks();
    let got = match card.as_mut() {
        Some((c, start)) => map_head(c, *start, key, map_file),
        None => Err("no SD card"),
    };
    kept.asked_ms = now_ms;
    kept.read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
    let (h, run) = got?;
    // The layers in RAM become this place's.
    (kept.ram, kept.key) = (None, None);
    (*layers_of, *coloured) = (None, None);
    // Straight off the card from the file's start (its header again, then
    // the map); through the folder from the map's start if it isn't one
    // run.
    kept.step = MapStep::Read {
        key,
        head: h,
        run,
        got: if run.is_some() {
            0
        } else {
            rp_weather::mapcard::HEAD
        },
    };
    let _ = rp_logln!(
        RunLog,
        "radar map: the place's on the card ({} bytes, written at {}, {}): reading it, its header in {} us",
        h.len,
        h.at,
        if run.is_some() {
            "one run"
        } else {
            "in pieces"
        },
        kept.read_us
    );
    Ok(h.crc)
}

/// Some rows of the map under Radar's page, the water there until the last
/// is in; then the shell is told.
#[inline(never)]
#[optimize(size)]
fn put_map(
    kept: &mut KeptMap,
    look: rp_weather::maplayers::Look,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    view_map: &[u32],
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) {
    let MapStep::Put { key, row } = kept.step else {
        return;
    };
    if key != shell.radar_key() {
        return;
    }
    if ls.coloured != Some((MapOf::Place, look)) {
        // (the look changed since: coloured and put whole)
        kept.step = MapStep::Idle;
        shell.radar_map_in();
        return;
    }
    while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
    let t0 = rt::ticks();
    let end = (row + PUT_ROWS).min(rp_today::MAP_H);
    rp_today::map_rows(gfx.two_d(), view_map, row..end);
    kept.put_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
    if end < rp_today::MAP_H {
        kept.step = MapStep::Put { key, row: end };
        return;
    }
    gfx.two_d().wallpaper_changed();
    kept.step = MapStep::Idle;
    ls.map_up = true;
    shell.radar_map_in();
    rec_radar(ls, card, shell, Some(look), true, now_ms);
    let _ = rp_logln!(
        RunLog,
        "radar: the map into the wallpaper in {} us, {PUT_ROWS} rows a pass, {} ms after Radar asked",
        kept.put_us,
        now_ms.wrapping_sub(kept.asked_ms)
    );
}

/// One pass of the place's kept radar map (R184 step 3): looked for on
/// the card when the shell asks, a piece read, a layer unpacked, or the
/// dock's map written (pen up). Each step logged after the card is let
/// go (a log line mid-read would send the card log's sector).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
// Card reads and writes a step at a time (cold): built for size
// (ADR-0005 rule 8).
#[optimize(size)]
pub(super) fn kept_map_pass(
    shell: &mut rp_shell::Shell,
    kept: &mut KeptMap,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    map_file: &mut [u8],
    // the map's layers and its view
    mut map: Option<(&mut [u8], &mut [u32])>,
    scratch: &mut [u8],
    layers_of: &mut Option<MapOf>,
    coloured: &mut Option<(MapOf, rp_weather::maplayers::Look)>,
    pen_down: bool,
    quiet: bool,
    now_ms: u64,
) {
    use rp_weather::mapcard::HEAD;
    use rp_weather::maplayers::H;
    let us = |t0: u32| rt::ticks().wrapping_sub(t0) / 13 * 4;
    if let Some(key) = shell.radar_map_wanted() {
        if let Some(crc) = kept.under_way(key) {
            // Being made ready ahead of this opening (R1198): it goes on.
            shell.radar_map_card(Some(crc));
            kept.asked_ms = now_ms;
            let _ = rp_logln!(RunLog, "radar map: the place's half made ahead");
        } else if kept.ram == Some(key) {
            // Still in RAM (the same place after a refused frame list).
            shell.radar_map_card(Some(kept.crc));
            shell.radar_map_in();
            let _ = rp_logln!(RunLog, "radar map: the place's layers still in RAM");
        } else if kept.key == Some(key) && matches!(kept.step, MapStep::Idle) {
            // Its packed copy still in RAM (the radar's memory given back
            // and taken again, os-slim R3): unpacked again, no card read.
            shell.radar_map_card(Some(kept.crc));
            *layers_of = None;
            *coloured = None;
            kept.asked_ms = now_ms;
            kept.read_us = 0;
            kept.unpack(key);
            let _ = rp_logln!(
                RunLog,
                "radar map: the place's packed copy still in RAM: unpacking it"
            );
        } else {
            match find_map(
                kept, key, card, card_tried, map_file, layers_of, coloured, now_ms,
            ) {
                Ok(crc) => shell.radar_map_card(Some(crc)),
                Err(why) => {
                    shell.radar_map_card(None);
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: not from the card ({why}, {} us): the dock's",
                        kept.read_us
                    );
                }
            }
        }
    }
    // R1198: the map made ready while another of Weather's pages is up and
    // still, so Radar opens with it.
    if quiet
        && matches!(kept.step, MapStep::Idle)
        && map.is_some()
        && let Some(key) = shell.radar_ahead()
        && kept.ram != Some(key)
        && kept.no_ahead != Some(key)
    {
        if kept.key == Some(key) {
            (*layers_of, *coloured) = (None, None);
            (kept.asked_ms, kept.read_us) = (now_ms, 0);
            kept.unpack(key);
        } else if let Err(why) = find_map(
            kept, key, card, card_tried, map_file, layers_of, coloured, now_ms,
        ) {
            kept.no_ahead = Some(key);
            let _ = rp_logln!(RunLog, "radar map: none to make ready ahead ({why})");
        }
    }
    // The open program's map (Contacts' address: prog_map.rs) the same
    // way: the layers still in RAM coloured at once, else its file on
    // the card read a piece a pass, else the relay's.
    if let Some(key) = shell.prog_map_wanted() {
        if kept.ram == Some(key)
            && let Some((layers, _)) = map.as_ref()
        {
            shell.prog_map_layers(key, layers);
            let _ = rp_logln!(RunLog, "program map: its layers still in RAM, coloured");
        } else {
            if !*card_tried {
                *card_tried = true;
                *card = take_card();
            }
            let t0 = rt::ticks();
            let got = match card.as_mut() {
                Some((c, start)) => map_head(c, *start, key, map_file),
                None => Err("no SD card"),
            };
            kept.asked_ms = now_ms;
            kept.read_us = us(t0);
            kept.unpack_us = 0;
            match got {
                Ok((h, run)) => {
                    shell.prog_map_card(Some(h.crc));
                    kept.ram = None;
                    kept.key = None;
                    *layers_of = None;
                    *coloured = None;
                    kept.step = MapStep::Read {
                        key,
                        head: h,
                        run,
                        got: if run.is_some() { 0 } else { HEAD },
                    };
                    let _ = rp_logln!(
                        RunLog,
                        "program map: on the card ({} bytes): reading it",
                        h.len
                    );
                }
                Err(why) => {
                    shell.prog_map_card(None);
                    let _ = rp_logln!(RunLog, "program map: not on the card ({why}): the dock's");
                }
            }
        }
    }
    // A step under way for a place no longer shown stops.
    let current = shell.prog_map_key().unwrap_or_else(|| shell.radar_key());
    let fail = |shell: &mut rp_shell::Shell, kept: &mut KeptMap, why: &str| {
        if shell.layers_for_program() {
            shell.prog_map_card_failed();
        } else {
            shell.radar_map_card(None);
        }
        kept.key = None;
        kept.ram = None;
        kept.step = MapStep::Idle;
        let _ = rp_logln!(RunLog, "radar map: the card's not used ({why}): the dock's");
    };
    match kept.step {
        MapStep::Idle => {}
        MapStep::Read { key, .. }
        | MapStep::Unpack { key }
        | MapStep::Colour { key, .. }
        | MapStep::Put { key, .. }
            if key != current =>
        {
            kept.step = MapStep::Idle;
            let _ = rp_logln!(RunLog, "radar map: the card's read stopped (another place)");
        }
        // (a finger and anything that moves first)
        MapStep::Read { .. } | MapStep::Unpack { .. } | MapStep::Colour { .. } if !quiet => {}
        MapStep::Read {
            key,
            head,
            run,
            got,
        } => {
            let t0 = rt::ticks();
            // (a small piece while a page that may be dragged is up)
            let most = if shell.backdrop().is_some() {
                usize::MAX
            } else {
                AHEAD_PIECE
            };
            let n = match (run, card.as_mut()) {
                (Some(run), Some((c, _))) => map_file.get_mut(got..).and_then(|out| {
                    let n = out.len().min(most);
                    map_sectors(c, run, (got / 512) as u32, &mut out[..n])
                }),
                (None, Some((c, start))) => map_file
                    .get_mut(got..HEAD + head.len)
                    .and_then(|out| map_chunk(c, *start, key, got as u64, out)),
                _ => None,
            };
            kept.read_us += us(t0);
            match n {
                Some(n) if n > 0 && got + n < HEAD + head.len => {
                    kept.step = MapStep::Read {
                        key,
                        head,
                        run,
                        got: got + n,
                    };
                }
                Some(n) if n > 0 => {
                    let t0 = rt::ticks();
                    let ok =
                        rp_weather::mapcard::check_map(&head, &map_file[HEAD..HEAD + head.len]);
                    kept.read_us += us(t0);
                    if ok.is_ok() {
                        kept.key = Some(key);
                        kept.len = head.len;
                        kept.crc = head.crc;
                        kept.unpack(key);
                    } else {
                        fail(shell, kept, "its bytes not its checksum");
                    }
                }
                _ => fail(shell, kept, "a piece not readable"),
            }
        }
        MapStep::Unpack { .. } | MapStep::Colour { .. } if map.is_none() => {
            // (the radar's memory not there: opened again first, os-slim R3)
            kept.step = MapStep::Idle;
            kept.ram = None;
        }
        MapStep::Unpack { key } => {
            let Some((map_layers, _)) = map.as_mut() else {
                return;
            };
            let t0 = rt::ticks();
            let file = &map_file[HEAD..HEAD + kept.len];
            let got = loop {
                match kept.unfold.step(file, map_layers) {
                    Ok(false) if us(t0) < SLICE_US => {}
                    o => break o,
                }
            };
            kept.unpack_us += us(t0);
            kept.passes += 1;
            match got {
                Ok(false) => {}
                Ok(true) if shell.layers_for_program() => {
                    // The program's map: coloured into its picture (the
                    // radar's layers are another place's now).
                    kept.ram = Some(key);
                    kept.step = MapStep::Idle;
                    *layers_of = None;
                    *coloured = None;
                    shell.prog_map_layers(key, map_layers);
                    let _ = rp_logln!(
                        RunLog,
                        "program map: from the card, {} bytes: read in {} us, unpacked in {} us",
                        kept.len,
                        kept.read_us,
                        kept.unpack_us
                    );
                }
                Ok(true) => {
                    kept.ram = Some(key);
                    *layers_of = Some(MapOf::Place);
                    *coloured = None;
                    kept.step = MapStep::Colour { key, row: 0 };
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: the place's from the card, {} bytes: read in {} us, unpacked in {} us ({} passes), in {} ms{}",
                        kept.len,
                        kept.read_us,
                        kept.unpack_us,
                        kept.passes,
                        now_ms.wrapping_sub(kept.asked_ms),
                        if shell.radar_told() {
                            " after Radar asked"
                        } else {
                            ", ahead of Radar"
                        }
                    );
                }
                Err(e) => {
                    let _ = rp_logln!(RunLog, "radar map: the card's layers: {e:?}");
                    fail(shell, kept, "a layer not unpacked");
                }
            }
        }
        // Coloured in the look now, some rows a pass. Then Radar, if it is
        // open and waits, has them put under its page (`put_map`).
        MapStep::Colour { key, row } => {
            let Some((layers, view)) = map.as_mut() else {
                return;
            };
            let (t0, look) = (rt::ticks(), shell.radar_look());
            if row == 0 {
                (kept.colour_us, kept.colour_look) = (0, look);
            } else if kept.colour_look != look {
                kept.step = MapStep::Colour { key, row: 0 };
                return;
            }
            let end = (row + COLOUR_ROWS).min(H);
            rp_weather::maplayers::colour_rows(layers, look, row..end, view);
            kept.colour_us += us(t0);
            if end < H {
                kept.step = MapStep::Colour { key, row: end };
                return;
            }
            *coloured = Some((MapOf::Place, look));
            kept.step = if shell.radar_told() {
                kept.put_us = 0;
                MapStep::Put { key, row: 0 }
            } else {
                MapStep::Idle
            };
            let _ = rp_logln!(
                RunLog,
                "radar map: Place's layers coloured {look:?} in {} us, {COLOUR_ROWS} rows a pass",
                kept.colour_us
            );
        }
        // (Radar closed before its map was under the page: the map is in,
        // put there whole when it is opened again)
        MapStep::Put { .. } if shell.backdrop().is_none() => {
            kept.step = MapStep::Idle;
            shell.radar_map_in();
        }
        MapStep::Put { .. } => {}
        MapStep::Write { key, wait: true } => {
            kept.step = MapStep::Write { key, wait: false };
        }
        MapStep::Write { key, .. } if !pen_down => {
            // The first pass of the write a piece a pass (run r184s3a:
            // one put held the loop 532 ms): the header, the folder if
            // missing and the free run found; nothing linked yet.
            kept.step = MapStep::Idle;
            if kept.key != Some(key) {
                return;
            }
            let len = kept.len;
            let head =
                rp_weather::mapcard::head(key, &map_file[HEAD..HEAD + len], shell.radar_newest());
            map_file[..HEAD].copy_from_slice(&head);
            // The last sector's tail zeroed (the file's length bounds it).
            let end = (HEAD + len).div_ceil(512) * 512;
            map_file[HEAD + len..end].fill(0);
            if !*card_tried {
                *card_tried = true;
                *card = take_card();
            }
            let t0 = rt::ticks();
            let got = match card.as_mut() {
                Some((c, start)) => {
                    map_stage(c, *start, key, HEAD + len, scratch).map_err(|e| e.name())
                }
                None => Err("no SD card"),
            };
            let took = us(t0);
            kept.write = (took, took, 1);
            match got {
                Ok(st) => {
                    kept.step = MapStep::Pieces { key, st, at: 0 };
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: writing it to the card ({} bytes, {} sectors): its run found in {took} us",
                        HEAD + len,
                        st.sectors()
                    );
                }
                Err(why) => {
                    let _ = rp_logln!(RunLog, "radar map: not kept on the card ({why}, {took} us)");
                }
            }
        }
        MapStep::Pieces { key, st, at } if !pen_down => {
            if kept.key != Some(key) {
                kept.step = MapStep::Idle;
                let _ = rp_logln!(RunLog, "radar map: its write stopped (a new map)");
                return;
            }
            let n = (st.sectors() - at).min(rp_today::kept::PIECE as u32 / 512);
            let from = at as usize * 512;
            let t0 = rt::ticks();
            let got = match card.as_mut() {
                Some((c, start)) => {
                    map_piece(c, *start, &st, at, &map_file[from..from + n as usize * 512])
                        .map_err(|e| e.name())
                }
                None => Err("no SD card"),
            };
            let took = us(t0);
            kept.write = (
                kept.write.0 + took,
                kept.write.1.max(took),
                kept.write.2 + 1,
            );
            match got {
                Ok(()) if at + n < st.sectors() => {
                    kept.step = MapStep::Pieces {
                        key,
                        st,
                        at: at + n,
                    };
                }
                Ok(()) => kept.step = MapStep::Commit { key, st },
                Err(why) => {
                    kept.step = MapStep::Idle;
                    let _ = rp_logln!(RunLog, "radar map: not kept on the card (a piece: {why})");
                }
            }
        }
        MapStep::Commit { key, st } if !pen_down => {
            kept.step = MapStep::Idle;
            if kept.key != Some(key) {
                return;
            }
            let mut saved = [(i32::MIN, i32::MIN); rp_weather::settings::PLACES_MAX];
            for (s, p) in saved.iter_mut().zip(shell.saved_places()) {
                *s = p;
            }
            let t0 = rt::ticks();
            let got = match card.as_mut() {
                Some((c, start)) => map_commit(
                    c,
                    *start,
                    key,
                    st,
                    &|k| saved.contains(&(k.lat, k.lon)),
                    scratch,
                )
                .map_err(|e| e.name()),
                None => Err("no SD card"),
            };
            let took = us(t0);
            let (total, worst, passes) = (
                kept.write.0 + took,
                kept.write.1.max(took),
                kept.write.2 + 1,
            );
            match got {
                Ok(dropped) => {
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: kept on the card ({} bytes) in {passes} passes, {total} us, the longest pass {worst} us (linked in {took} us){}",
                        kept.len + HEAD,
                        if dropped.is_some() {
                            ", the oldest other place's dropped (the cap)"
                        } else {
                            ""
                        }
                    );
                }
                Err(why) => {
                    let _ = rp_logln!(RunLog, "radar map: not kept on the card ({why}, {took} us)");
                }
            }
        }
        MapStep::Write { .. } | MapStep::Pieces { .. } | MapStep::Commit { .. } => {}
    }
}

/// The kept pictures read at start (R706): their key and the file's
/// length in `snap_file`, if the card holds them for this pack and look.
#[inline(never)]
#[optimize(size)]
pub(super) fn snap_read(
    card: &mut Option<(Card, u32)>,
    pack_shown: u8,
    look_key: (u8, bool),
    snap_file: &mut [u8],
) -> Option<(rp_today::snap::Key, usize)> {
    let t0 = rt::ticks();
    let key = card
        .as_mut()
        .and_then(|(c, start)| snap_key_of(c, *start, pack_shown, look_key));
    // (its top first: how much of the file's room it fills)
    let len = match (key, card.as_mut()) {
        (Some(k), Some((c, start))) => {
            use rp_today::snap::{FILE, TOP, end};
            read_whole(c, *start, FILE, &mut snap_file[..TOP]).and_then(|n| {
                match end(&snap_file[..n], k) {
                    Some(all) if all > n => read_whole(c, *start, FILE, snap_file.get_mut(..all)?),
                    _ => Some(n),
                }
            })
        }
        _ => None,
    };
    let n = match (key, len) {
        (Some(k), Some(n)) => {
            rp_today::snap::Snap::read(&snap_file[..n], k).map(|s| (k, n, s.len()))
        }
        _ => None,
    };
    let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
    let _ = match (n, len) {
        (Some((_, b, c)), _) => rp_logln!(
            RunLog,
            "icons: R706 the kept pictures: {c} read, {b} bytes in {us} us"
        ),
        (None, Some(_)) => rp_logln!(
            RunLog,
            "icons: R706 the kept pictures: none for this pack and look (made again, then kept), in {us} us"
        ),
        (None, None) => rp_logln!(
            RunLog,
            "icons: R706 the kept pictures: none on the card yet, in {us} us"
        ),
    };
    n.map(|(k, b, _)| (k, b))
}

/// Today's pictures kept made being written (R706): the new ones added in
/// the buffer, the file's room on the card found (made once, the first
/// time), and sent there.
pub(super) enum SnapStep {
    Idle,
    Build,
    /// The file's bytes, and those of them on the card already.
    Room(usize, usize),
    /// The room just claimed, to be linked: once a card.
    Link(Claim, usize),
    /// On its way: its longest pass so far (ticks).
    Send(rp_today::snap::Sending, u32),
}

/// The key Today's pictures are made under now: the pack's tag, its
/// first part's length on the card, the look.
#[inline(never)]
#[optimize(size)]
pub(super) fn snap_key_of(
    card: &mut Card,
    start: u32,
    pack: u8,
    (step, original): (u8, bool),
) -> Option<rp_today::snap::Key> {
    rp_hal_x51v::cardsink::settle_sd();
    let mut vol = AnyVolume::mount(&mut *card, start).ok()?;
    let name = [
        b'R',
        b'P',
        b'I',
        b'C',
        b'0' + pack,
        b'A',
        b'.',
        b'P',
        b'A',
        b'K',
    ];
    let file = core::str::from_utf8(&name).ok()?;
    let (size, _) =
        rp_today::cardread::with(|scratch| vol.read_range(file, 0, 0, scratch, &mut |_| {}).ok())?;
    Some(rp_today::snap::Key {
        pack,
        file_len: u32::try_from(size).ok()?,
        step,
        original,
    })
}

/// `file` whole into `out` (one read: by DMA, 64 sectors a command):
/// its length, or `None` (missing, or larger than `out`).
#[inline(never)]
#[optimize(size)]
pub(super) fn read_whole(card: &mut Card, start: u32, file: &str, out: &mut [u8]) -> Option<usize> {
    rp_hal_x51v::cardsink::settle_sd();
    let mut vol = AnyVolume::mount(&mut *card, start).ok()?;
    rp_today::cardread::with(|scratch| {
        let (mut at, mut over) = (0usize, false);
        vol.read_range(file, 0, out.len() as u64, scratch, &mut |c| {
            match out.get_mut(at..at + c.len()) {
                Some(o) => o.copy_from_slice(c),
                None => over = true,
            }
            at += c.len();
        })
        .ok()?;
        (!over && at > 0).then_some(at)
    })
}

/// One still pass of the kept pictures' write (R706): the ones made since
/// added in the buffer, then the card's steps ([`rp_today::snap::send_step`]:
/// no pass waits for the card). A step that fails ends it, said in the log,
/// and the file is written whole the next time.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[optimize(size)]
pub(super) fn snap_write(
    step: &mut SnapStep,
    card: &mut Option<(Card, u32)>,
    shell: &rp_shell::Shell,
    pics: &'static rp_draw::pics::Pics<'static>,
    pack: u8,
    look: (u8, bool),
    buf: &mut [u8],
    key_now: &mut Option<rp_today::snap::Key>,
    len_now: &mut usize,
) {
    use rp_today::facecard::Saved;
    use rp_today::snap;
    let now = core::mem::replace(step, SnapStep::Idle);
    let Some((c, start)) = card.as_mut() else {
        return;
    };
    let t0 = rt::ticks();
    let next = match now {
        SnapStep::Idle => return,
        SnapStep::Build => {
            let Some(key) = snap_key_of(c, *start, pack, look) else {
                let _ = rp_logln!(RunLog, "icons: R706 not kept (the pack's file not read)");
                return;
            };
            let had = if *key_now == Some(key) { *len_now } else { 0 };
            // (all of the buffer's again if the new ones don't fit)
            let mut len = snap_add(shell, pics, key, had, buf);
            let mut had = had;
            if len.is_none() && had > 0 {
                had = 0;
                len = snap_add(shell, pics, key, 0, buf);
            }
            let Some(len) = len else {
                (*key_now, *len_now) = (None, 0);
                let _ = rp_logln!(RunLog, "icons: R706 not kept (the pictures don't fit)");
                return;
            };
            (*key_now, *len_now) = (Some(key), len);
            if len == had {
                return; // (each of them kept already)
            }
            Ok(SnapStep::Room(len, had))
        }
        SnapStep::Room(len, had) => snap_room(c, *start, buf, len, had),
        SnapStep::Link(claim, len) => snap_link(c, *start, claim).map(|()| {
            let _ = rp_logln!(
                RunLog,
                "icons: R706 the kept pictures' room on the card made, once, in {} us",
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
            SnapStep::Room(len, 0)
        }),
        SnapStep::Send(mut s, longest) => {
            let r = snap::send_step(c, &mut s, buf);
            let longest = longest.max(rt::ticks().wrapping_sub(t0));
            match r {
                Ok(Saved::Done) => {
                    let _ = rp_logln!(
                        RunLog,
                        "icons: R706 the pictures made kept on the card ({} bytes in all, the longest pass {} us)",
                        *len_now,
                        longest / 13 * 4
                    );
                    return;
                }
                Ok(_) => Ok(SnapStep::Send(s, longest)),
                Err(e) => Err(e),
            }
        }
    };
    match next {
        Ok(n) => *step = n,
        Err(why) => {
            (*key_now, *len_now) = (None, 0);
            let _ = rp_logln!(RunLog, "icons: R706 not kept ({why})");
        }
    }
}

/// The pictures the screens show and the file in `buf` (`had` bytes; 0:
/// begun for `key`) hasn't yet, added to it: its bytes, or `None` (no room).
#[inline(never)]
#[optimize(size)]
fn snap_add(
    shell: &rp_shell::Shell,
    pics: &'static rp_draw::pics::Pics<'static>,
    key: rp_today::snap::Key,
    had: usize,
    buf: &mut [u8],
) -> Option<usize> {
    use rp_shell::Size;
    use rp_today::snap::Writer;
    let mut w = if had > 0 {
        Writer::go_on(key, buf)?
    } else {
        Writer::begin(key, buf)?
    };
    let want = shell.wanted();
    for size in Size::ALL {
        for i in 0..22u8 {
            if want.has(size, usize::from(i))
                && !w.has(size, i)
                && let Some(p) = shell.pic(size, usize::from(i))
            {
                pics.read(p, |px| w.add(size, i, p.w, p.h, px))??;
            }
        }
    }
    (!w.is_empty()).then_some(w.len())
}

/// Where the kept pictures' file lies and what it holds: what is to be sent.
/// A card without its room yet (or with the smaller file from before) gets
/// it claimed.
#[inline(never)]
#[optimize(size)]
fn snap_room(
    c: &mut Card,
    start: u32,
    buf: &[u8],
    len: usize,
    had: usize,
) -> Result<SnapStep, &'static str> {
    use rp_today::snap::{FILE, Sending, TOP};
    rp_hal_x51v::cardsink::settle_sd();
    let mut vol = AnyVolume::mount(&mut *c, start).map_err(|e| e.name())?;
    let at = match vol.extent(FILE) {
        Ok(r) if r.sectors as usize >= SNAP_BUF / 512 => r.lba,
        Ok(_) | Err(rp_fat::Error::NotFound | rp_fat::Error::Fragmented) => {
            return rp_today::cardread::with(|scratch| {
                claimed::claim(&mut vol, claimed::Of::Pictures, FILE, SNAP_BUF, scratch)
            })
            .map(|claim| SnapStep::Link(claim, len))
            .map_err(|e| e.name());
        }
        Err(e) => return Err(e.name()),
    };
    rp_today::cardread::with(|scratch| {
        let top = &mut scratch[..TOP];
        rp_hal_api::BlockDevice::read_blocks(c, at, top).map_err(|_| "the card not readable")?;
        Ok(SnapStep::Send(Sending::new(at, buf, len, had, top), 0))
    })
}

/// The room claimed made the file, its top wiped first: it holds no picture
/// until one is sent.
#[inline(never)]
#[optimize(size)]
fn snap_link(c: &mut Card, start: u32, claim: Claim) -> Result<(), &'static str> {
    use rp_today::snap::{FILE, TOP};
    rp_hal_x51v::cardsink::settle_sd();
    let mut vol = AnyVolume::mount(&mut *c, start).map_err(|e| e.name())?;
    rp_today::cardread::with(|scratch| {
        scratch[..TOP].fill(0);
        claimed::piece(&mut vol, &claim, 0, &scratch[..TOP])?;
        claimed::link(&mut vol, claim, FILE, scratch)
    })
    .map_err(|e| e.name())
}

/// The bytes one background read takes from the card (~30 ms on the
/// X51v: a pack's 1.9 MB read in 1.4-2.2 s, today-0035/36).
pub(super) const PACK_CHUNK: u64 = 32 * 1024;

/// The next piece of card file `stem` (parts `<stem>A.PAK`, `B`,...)
/// at `part`/`off` into `out`: the bytes read (0 when that part is
/// done: the next part from 0), or `None` once there is no next part
/// (or no card). Nothing is logged while it reads.
#[optimize(size)]
#[inline(never)]
pub(super) fn read_chunk<D: rp_hal_api::BlockDevice>(
    card: &mut D,
    start: u32,
    stem: [u8; 5],
    part: u8,
    off: u64,
    out: &mut [u8],
) -> Option<usize> {
    rp_hal_x51v::cardsink::settle_sd();
    // FAT or exFAT alike (audit C98).
    let mut vol = AnyVolume::mount(&mut *card, start).ok()?;
    let name = [
        stem[0],
        stem[1],
        stem[2],
        stem[3],
        stem[4],
        b'A' + part,
        b'.',
        b'P',
        b'A',
        b'K',
    ];
    let file = core::str::from_utf8(&name).ok()?;
    rp_today::cardread::with(|scratch| {
        let mut at = 0usize;
        let mut over = false;
        let len = PACK_CHUNK.min(out.len() as u64);
        let (size, _) = vol
            .read_range(file, off, len, scratch, &mut |c| {
                match out.get_mut(at..at + c.len()) {
                    Some(o) => o.copy_from_slice(c),
                    None => over = true,
                }
                at += c.len();
            })
            .ok()?;
        // An empty part past the first ends the file.
        if part > 0 && off == 0 && size == 0 {
            return None;
        }
        (!over).then_some(at)
    })
}

/// The kept radar map's header for `key` (R184 step 3,
/// [`rp_today::kept::head`]), the card log's controller settled first.
/// Nothing is logged while it reads.
pub(super) fn map_head(
    card: &mut Card,
    start: u32,
    key: rp_weather::mapcard::Key,
    out: &mut [u8],
) -> Result<(rp_weather::mapcard::Head, Option<rp_fat::Reserved>), &'static str> {
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::head(&mut *card, start, key, out)
}

/// The next piece of `key`'s kept map ([`rp_today::kept::piece`]).
#[inline(never)]
pub(super) fn map_chunk(
    card: &mut Card,
    start: u32,
    key: rp_weather::mapcard::Key,
    off: u64,
    out: &mut [u8],
) -> Option<usize> {
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::piece(&mut *card, start, key, off, out)
}

/// The forecast kept on the card at start (R155,
/// [`rp_today::fcard::read`]), given to the shell to check and show;
/// logged after the card is let go.
#[inline(never)]
#[optimize(size)]
pub(super) fn kept_forecast(
    shell: &mut rp_shell::Shell,
    card: &mut Option<(Card, u32)>,
    buf: &mut [u8],
    offset: Option<i32>,
) {
    let t0 = rt::ticks();
    let got = match card.as_mut() {
        Some((c, start)) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::fcard::read(&mut *c, *start, buf)
        }
        None => Err("no SD card"),
    };
    let t1 = rt::ticks();
    let used = got.and_then(|n| shell.forecast_from_card(&buf[..n]).map(|h| (h, n)));
    let t2 = rt::ticks();
    let (read_us, parse_us) = (t1.wrapping_sub(t0) / 13 * 4, t2.wrapping_sub(t1) / 13 * 4);
    // Local clock times (the PC's offset; UTC without one).
    let hm = |t: i64| {
        let m = (t.div_euclid(60) + i64::from(offset.unwrap_or(0))).rem_euclid(24 * 60);
        (m / 60, m % 60)
    };
    let _ = match used {
        Ok((h, n)) => {
            let ((a, b), (c, d)) = (hm(h.at), hm(h.good_until));
            rp_logln!(
                RunLog,
                "forecast: kept from {a:02}:{b:02} ({:?}, {n} bytes), read in {read_us} us, parsed in {parse_us} us, good until {c:02}:{d:02}",
                h.provider
            )
        }
        Err(e) => rp_logln!(RunLog, "forecast: the card's not used ({e})"),
    };
}

/// R442 L4 (approval, 2026-12-01): the first frame of a new look is
/// drawn under the old one, which fades out over 250 ms on the
/// display's own mixer (`Graphics::fade_begin`); never in the middle of
/// a touch (ui.md), and only from a plain 2D screen: otherwise the look
/// changes at once. Out of line: in the loop it cost 4 KB of `main`.
/// Whether the fade began (a recording then notes it: R557).
#[inline(never)]
#[optimize(size)]
pub(super) fn look_fade(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    light: bool,
    hand_off: bool,
    touching: bool,
    now_ms: u64,
) -> bool {
    let why = if hand_off {
        Some("a hand-off")
    } else if touching {
        Some("a touch in progress")
    } else {
        gfx.fade_begin().err().map(|w| match w {
            NoFade::Busy => "a frame in flight",
            NoFade::Layer => "the page layer up",
            NoFade::Scene => "a 3D scene open",
            NoFade::Fading => "a fade running",
        })
    };
    let _ = rp_logln!(
        RunLog,
        "look: {} at {now_ms} ms, {}{}",
        if light { "light" } else { "dark" },
        if why.is_some() {
            "at once: "
        } else {
            "a cross-fade"
        },
        why.unwrap_or("")
    );
    why.is_none()
}

/// A forecast answer made the card's file in place (R155,
/// [`rp_today::fcard::write`]): `h` put in front of the answer's `l` bytes
/// in `buf`; its length, written later by [`keep_forecast`] (R892: at a
/// pass nothing moves).
#[inline(never)]
#[optimize(size)]
pub(super) fn fold_forecast(
    buf: &mut [u8],
    l: usize,
    h: &[u8; rp_weather::fcard::HEAD],
) -> Option<usize> {
    let n = h.len() + l;
    if buf.len() < n {
        let _ = rp_logln!(RunLog, "forecast: not kept ({l} bytes, no room)");
        return None;
    }
    buf.copy_within(..l, h.len());
    buf[..h.len()].copy_from_slice(h);
    Some(n)
}

/// (R892) the forecast's file owed, written a step a pass nothing moves
/// ([`rp_today::fcard::write_step`]) or after 5 s whatever moves; its bytes
/// stay at the front of the answer's buffer meanwhile (no question is asked
/// over them).
#[inline(never)]
#[optimize(size)]
pub(super) fn forecast_owed_pass(
    ls: &mut Loop<'static>,
    shell: &Shell,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) {
    if let Some((n, at)) = ls.forecast_owed
        && (super::draw::at_rest(shell) || now_ms.wrapping_sub(at) > 5_000)
    {
        if keep_forecast(
            card,
            &mut ls.card_tried,
            &ls.net_buf[..n],
            &mut ls.forecast_run,
            ls.map_scratch,
        ) {
            ls.forecast_owed = None;
            ls.forecast_run = (None, 0, 0);
        }
    }
}

/// The next step of writing the forecast's file made by [`fold_forecast`],
/// `buf`: true once it is over, well or not; logged then, the card let go.
#[inline(never)]
#[optimize(size)]
pub(super) fn keep_forecast(
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    buf: &[u8],
    (run, us, longest): &mut (rp_today::fcard::Run, u32, u32),
    scratch: &mut [u8],
) -> bool {
    let n = buf.len();
    if !*card_tried {
        *card_tried = true;
        *card = take_card();
    }
    let t0 = rt::ticks();
    let r = match card.as_mut().filter(|_| !super::visiting()) {
        Some((c, start)) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::fcard::write_step(&mut *c, *start, buf, run, scratch).map_err(|e| e.name())
        }
        None => Err("no SD card"),
    };
    let step = rt::ticks().wrapping_sub(t0) / 13 * 4;
    *us += step;
    *longest = step.max(*longest);
    let _ = match r {
        Ok(false) => return false,
        Ok(true) => rp_logln!(
            RunLog,
            "forecast: kept on the card ({n} bytes) in {us} us (the longest step {longest})"
        ),
        Err(e) => rp_logln!(RunLog, "forecast: not kept on the card ({e}, {us} us)"),
    };
    true
}

/// The free run for `key`'s kept map ([`rp_today::kept::stage`]).
#[inline(never)]
pub(super) fn map_stage(
    card: &mut Card,
    start: u32,
    key: rp_weather::mapcard::Key,
    bytes: usize,
    scratch: &mut [u8],
) -> Result<Claim, rp_fat::Error> {
    // the system's own cache: no room for it on another card
    if super::visiting() {
        return Err(rp_fat::Error::NoRoom);
    }
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::stage(&mut *card, start, key, bytes, scratch)
}

/// A piece of a staged kept map ([`rp_today::kept::stage_piece`]).
#[inline(never)]
pub(super) fn map_piece(
    card: &mut Card,
    start: u32,
    st: &Claim,
    at: u32,
    data: &[u8],
) -> Result<(), rp_fat::Error> {
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::stage_piece(&mut *card, start, st, at, data)
}

/// Links a staged kept map and keeps the folder to its cap
/// ([`rp_today::kept::commit`]). Nothing is logged while it writes.
#[inline(never)]
pub(super) fn map_commit(
    card: &mut Card,
    start: u32,
    key: rp_weather::mapcard::Key,
    st: Claim,
    keep: &dyn Fn(rp_weather::mapcard::Key) -> bool,
    scratch: &mut [u8],
) -> Result<Option<rp_weather::mapcard::Key>, rp_fat::Error> {
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::commit(&mut *card, start, key, st, keep, scratch)
}

/// Sectors of a kept map lying in one run, straight off the card
/// ([`rp_today::kept::sectors`]).
#[inline(never)]
pub(super) fn map_sectors(
    card: &mut Card,
    run: rp_fat::Reserved,
    at: u32,
    out: &mut [u8],
) -> Option<usize> {
    rp_hal_x51v::cardsink::settle_sd();
    rp_today::kept::sectors(&mut *card, run, at, out)
}

/// Where the place's kept radar map is (R184 step 3).
#[derive(Clone, Copy)]
pub(super) enum MapStep {
    /// Nothing under way.
    Idle,
    /// Read from the card a piece a pass: `got` bytes of the file so far
    /// (its header and map: whole sectors straight off the card when it
    /// lies in one run, `run`; else through the folder, from the map).
    Read {
        key: rp_weather::mapcard::Key,
        head: rp_weather::mapcard::Head,
        run: Option<rp_fat::Reserved>,
        got: usize,
    },
    /// Unpacked, [`SLICE_US`] a pass.
    Unpack { key: rp_weather::mapcard::Key },
    /// Coloured, [`COLOUR_ROWS`] a pass, from `row`.
    Colour {
        key: rp_weather::mapcard::Key,
        row: usize,
    },
    /// Put under Radar's page, [`PUT_ROWS`] a pass, from `row`.
    Put {
        key: rp_weather::mapcard::Key,
        row: usize,
    },
    /// The dock's map to write to the card: in the pass after it was
    /// shown, the pen up (`wait` the pass between): its run found.
    Write {
        key: rp_weather::mapcard::Key,
        wait: bool,
    },
    /// Written a piece a pass (32 KB) into its run, from sector `at`.
    Pieces {
        key: rp_weather::mapcard::Key,
        st: Claim,
        at: u32,
    },
    /// Linked as the place's kept map (the old one whole until then).
    Commit {
        key: rp_weather::mapcard::Key,
        st: Claim,
    },
}

impl MapStep {
    /// Whether a map is on its way in (the radar's memory in use).
    pub(super) const fn loading(&self) -> bool {
        matches!(
            self,
            Self::Read { .. } | Self::Unpack { .. } | Self::Colour { .. } | Self::Put { .. }
        )
    }
}

impl KeptMap {
    /// The packed map in RAM unpacked from its start.
    fn unpack(&mut self, key: rp_weather::mapcard::Key) {
        self.unfold.restart();
        (self.unpack_us, self.passes) = (0, 0);
        self.step = MapStep::Unpack { key };
    }

    /// The layers in RAM coloured again, for the look now up.
    fn colour_again(&mut self, key: rp_weather::mapcard::Key) {
        if matches!(self.step, MapStep::Idle) && self.ram == Some(key) {
            self.step = MapStep::Colour { key, row: 0 };
        }
    }

    /// `key`'s map on its way in: its CRC-32.
    fn under_way(&self, key: rp_weather::mapcard::Key) -> Option<u32> {
        match self.step {
            MapStep::Read { key: k, head, .. } if k == key => Some(head.crc),
            MapStep::Unpack { key: k } | MapStep::Colour { key: k, .. } if k == key => {
                Some(self.crc)
            }
            _ => None,
        }
    }
}

/// The place's radar map: whose bytes the map file holds (after its
/// header), their length and CRC-32, whose layers are unpacked in RAM,
/// the step under way, and its times for the log.
pub(super) struct KeptMap {
    pub(super) key: Option<rp_weather::mapcard::Key>,
    pub(super) len: usize,
    pub(super) crc: u32,
    pub(super) ram: Option<rp_weather::mapcard::Key>,
    pub(super) step: MapStep,
    pub(super) asked_ms: u64,
    pub(super) read_us: u32,
    pub(super) unpack_us: u32,
    pub(super) passes: u32,
    pub(super) unfold: &'static mut rp_weather::maplayers::Unfold,
    /// The colouring's look and time, and the rows' put under the page.
    pub(super) colour_look: rp_weather::maplayers::Look,
    pub(super) colour_us: u32,
    pub(super) put_us: u32,
    /// The radar's memory was taken for a map made ahead, not yet asked for.
    pub(super) early: bool,
    /// The place with no map to make ready ahead, or no room for it.
    pub(super) no_ahead: Option<rp_weather::mapcard::Key>,
    /// The write a piece a pass: its time, its longest pass, its passes.
    pub(super) write: (u32, u32, u32),
}

/// The place's radar map kept on the card (R184 step 3, way A): looked
/// for in the pass Radar asks for it, read a piece a pass beside the
/// rain's asks.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn radar_map_pass(
    shell: &mut Shell,
    kept: &mut KeptMap,
    card: &mut Option<(crate::image::Card, u32)>,
    card_tried: &mut bool,
    map_file: &mut [u8],
    map: Option<(&mut [u8], &mut [u32])>,
    map_scratch: &mut [u8],
    layers_of: &mut Option<weather::MapOf>,
    coloured: &mut Option<(weather::MapOf, rp_weather::maplayers::Look)>,
    pen_down: bool,
    quiet: bool,
    now_ms: u64,
) {
    // The place's radar map kept on the card (R184 step 3, way A):
    // looked for in the pass Radar asks for it (before the frame
    // list can answer), read a piece a pass beside the rain's asks,
    // unpacked a layer a pass, and the dock's written there once.
    kept_map_pass(
        shell,
        kept,
        card,
        card_tried,
        map_file,
        map,
        map_scratch,
        layers_of,
        coloured,
        pen_down,
        quiet,
        now_ms,
    );
}

/// The living sky in the log (2026-11-06): its state each time it
/// changes, with its counts since.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn sky_log(
    sky_logged: &mut Option<((bool, &'static str, u8, bool, u8, u8), u64, u32, u32)>,
    key: (bool, &'static str, u8, bool, u8, u8),
    sky: &rp_shell::sky::SkyReport,
    now_ms: u64,
    sky_log_gap: &mut u64,
    sky_log_pace: &mut u32,
) {
    if sky_logged.map(|(k, _, _, _)| k) != Some(key) {
        let _ = rp_logln!(
            RunLog,
            "sky: {} (test {} {}; the weather shown {}; the sky drawn WMO {} cover {}%, the hero's words \"{}\") at {now_ms} ms",
            if sky.live { "running" } else { sky.why },
            sky.test,
            sky.test_name,
            if sky.moving {
                "moves"
            } else {
                "has nothing that moves"
            },
            sky.wmo,
            sky.cover,
            sky.words
        );
        *sky_logged = Some((key, now_ms, sky.steps, sky.moved));
        *sky_log_gap = rp_today::logpace::FIRST_MS;
    } else if let Some((k, at, steps, moved)) = *sky_logged
        && sky.live
        && now_ms.wrapping_sub(at) >= *sky_log_gap
    {
        let pace =
            rp_today::logpace::per_minute(sky.steps.wrapping_sub(steps), now_ms.wrapping_sub(at));
        *sky_log_gap = rp_today::logpace::next_gap(*sky_log_gap, *sky_log_pace, pace);
        *sky_log_pace = pace;
        let _ = rp_logln!(
            RunLog,
            "sky: {} steps, {} of them moved something, in {} ms",
            sky.steps.wrapping_sub(steps),
            sky.moved.wrapping_sub(moved),
            now_ms.wrapping_sub(at)
        );
        *sky_logged = Some((k, now_ms, sky.steps, sky.moved));
    }
}

/// The real radar (R184): the place's map coloured in the look shown, the
/// rain's frames composed a step a pass, the frame shown blended over it.
#[inline(never)]
// steering only (the pixels are the renderers', at full speed): built
// small to keep rp-today in its 2,916,352 B (R898, R899)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn radar_pass(
    real: &Option<Option<u8>>,
    look: Option<rp_weather::maplayers::Look>,
    ls: &mut Loop<'static>,
    radar: &mut Option<RadarMem>,
    shell: &mut Shell,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    spans_shown: &mut [Option<(u16, u16)>; rp_today::rain::BANDS],
    radar_job: &mut Option<crate::image::weather::Job>,
    pc: Option<rp_graphics::ClientId>,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
    cpu: &mut rp_gfx::render::CpuRenderer<'_>,
    frame: &mut Frame,
    card: &mut Option<(crate::image::Card, u32)>,
    pics: &'static rp_draw::pics::Pics<'static>,
    kept: &mut KeptMap,
    quiet: bool,
    now_ms: u64,
) {
    // The radar's memory is opened before this pass whenever the radar is
    // shown (`radar_memory`, os-slim R3); without it (refused, asked again
    // in a second) only the way back to the wallpaper needs doing.
    let Some((rain_store, map_layers, radar_view_map, view)) = radar.as_mut().map(RadarMem::parts)
    else {
        if look.is_none() && ls.backdrop_shown.is_some() {
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            let split =
                rp_today::show_backdrop(gfx.two_d(), ls.wallpaper, None, None, ls.wall, ls.wall_id);
            if let Some(t) = split {
                wall_split_line(t);
            }
            rec_radar(ls, card, shell, None, false, now_ms);
            ls.backdrop_shown = None;
            ls.map_up = false;
        }
        return;
    };
    let scratch = &mut RainScratch { view };
    if real.is_some() {
        // The place's map: its layers coloured in the look shown
        // when either changed (Paper, Ink or Night from the same
        // layers: R184, way C), written once into the wallpaper;
        // the rain frames composed over it once each, a step a
        // pass, into band slots (R184 step 2), a loop step only
        // switching the wallpaper's bands to the frame shown.
        let changed = recolour(
            MapOf::Place,
            look,
            ls.layers_of,
            &mut ls.coloured,
            map_layers,
            radar_view_map,
        );
        let have = shell.radar_have();
        if changed || look != ls.backdrop_shown || !ls.map_up {
            // A new map or look: every composed frame is the old
            // one's, given back (bands off first) and made again.
            if let Ok((a, n)) = show_bands(gfx, ls.rc, &ls.band_pool, None, spans_shown) {
                a[..n].iter().for_each(|&r| shell.redraw(r));
            }
            ls.banded = None;
            if let Some(j) = radar_job.take() {
                j.give_back(&mut ls.band_pool);
            }
            for f in 0..rp_weather::radar::PAST {
                give_back(&mut ls.band_pool, &mut rain_store.take_composed(f));
            }
            ls.no_band_room = false;
            let t0 = rt::ticks();
            if ls.layers_of != Some(MapOf::Place) {
                // The place's map failed: the map look's own water
                // (dark water in the light look's Paper too, until
                // R511's audit), never another place's map.
                radar_view_map.fill(look.map_or(0xFF06_0E18, rp_weather::maplayers::water));
                ls.coloured = None;
            }
            rp_today::show_radar(gfx.two_d(), radar_view_map, None);
            // Its window round the map (R214: this path never
            // painted it).
            rp_today::show_window(gfx.two_d(), shell.radar_window());
            let mapped = ls.layers_of == Some(MapOf::Place);
            rec_radar(ls, card, shell, look.filter(|_| mapped), true, now_ms);
            ls.backdrop_shown = look;
            ls.map_up = true;
            let _ = rp_logln!(
                RunLog,
                "radar: the map into the wallpaper in {} us",
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
        }
        // A frame no longer in (fetched again, or a new list) is
        // given back, and its job dropped.
        if radar_job.is_some_and(|j| have & 1 << j.f == 0)
            && let Some(j) = radar_job.take()
        {
            j.give_back(&mut ls.band_pool);
        }
        for f in 0..rp_weather::radar::PAST {
            if have & 1 << f == 0 && rain_store.composed(f).is_some() {
                if ls.banded == Some(f)
                    && let Ok((a, n)) = show_bands(gfx, ls.rc, &ls.band_pool, None, spans_shown)
                {
                    a[..n].iter().for_each(|&r| shell.redraw(r));
                    ls.banded = None;
                }
                give_back(&mut ls.band_pool, &mut rain_store.take_composed(f));
                ls.no_band_room = false;
            }
        }
        // Room for the frames: what is free as Radar opens; more as the
        // rain fills it (below)
        if ls.band_rounds == 0 && have != 0 {
            let _ = more_band_room(gfx, pc, ls, pages);
        }
        // The frame to show composed first; the others behind it,
        // the newest first, while there are slots (never by giving
        // way: run today-0054's frames 1 and 2 took each other's
        // slots 83 times).
        let want = real.flatten().map(usize::from);
        let needed = |f: usize| have & 1 << f != 0 && rain_store.composed(f).is_none();
        // R1009 (heavy rain: 13 frames wanted 143 band slots of 36): with
        // no room for every frame, the loop's next frame is composed ahead
        // while the one shown plays, a frame the loop comes to last giving
        // way (the frames in loop order from the one shown: optimal for a
        // fixed cycle, Belady's rule).
        if let Some(w) = want.filter(|&w| needed(w))
            && radar_job.is_some_and(|j| j.f != w)
            && let Some(j) = radar_job.take()
        {
            j.give_back(&mut ls.band_pool);
        }
        let done = (0..rp_weather::radar::PAST)
            .filter(|&f| rain_store.composed(f).is_some())
            .fold(0u16, |m, f| m | 1 << f);
        // (a job in hand may hold the last slots and still finish: no room
        // is looked at between two)
        let total = if radar_job.is_none() {
            usize::from(ls.band_pool.total())
        } else {
            0
        };
        let ask = |ls: &Loop<'static>, total| {
            rp_today::rain::next_frame(
                want,
                have,
                done,
                ls.no_band_room,
                usize::from(ls.band_pool.free()),
                total,
            )
        };
        let mut next = ask(ls, total);
        if next.full && more_band_room(gfx, pc, ls, pages) {
            ls.no_band_room = false;
            next = ask(ls, usize::from(ls.band_pool.total()));
        }
        ls.no_band_room = next.full;
        let ahead = next.ahead;
        if radar_job.is_none() {
            *radar_job = next.frame.map(Job::new);
        }
        let mut room = ls.band_pool.total() > 0;
        if let (Some(mut job), Some(l)) = (*radar_job, look) {
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            let mut got = job_step(
                gfx,
                ls.rc,
                &mut ls.band_pool,
                rain_store,
                &mut job,
                radar_view_map,
                l,
                scratch,
            );
            // No slot for the frame on screen: one composed frame
            // not shown gives way (one, then the next pass tries
            // again); for one behind it, it waits for room.
            if matches!(got, Err(rp_graphics::Error::NoMemory))
                && more_band_room(gfx, pc, ls, pages)
            {
                got = Ok(false);
            }
            if matches!(got, Err(rp_graphics::Error::NoMemory)) {
                let victim = (Some(job.f) == want || Some(job.f) == ahead)
                    .then(|| {
                        let from = want.unwrap_or(job.f);
                        (0..rp_weather::radar::PAST)
                            .filter(|&j| {
                                Some(j) != ls.banded
                                    && Some(j) != want
                                    && Some(j) != ahead
                                    && rain_store
                                        .composed(j)
                                        .is_some_and(|c| c.slots.iter().any(Option::is_some))
                            })
                            // the one the loop comes to last
                            .max_by_key(|&j| {
                                (j + rp_weather::radar::PAST - from) % rp_weather::radar::PAST
                            })
                    })
                    .flatten();
                match victim {
                    Some(j) => {
                        give_back(&mut ls.band_pool, &mut rain_store.take_composed(j));
                        // the first of an opening, then each 64th (each
                        // step of a heavy loop gives way)
                        if ls.gave_way % 64 == 0 {
                            let _ = rp_logln!(
                                RunLog,
                                "radar: frame {j}'s bands given way for {} ({} so far)",
                                job.f,
                                ls.gave_way + 1
                            );
                        }
                        ls.gave_way += 1;
                        got = Ok(false);
                    }
                    None => {
                        ls.no_band_room = true;
                        let _ = rp_logln!(
                            RunLog,
                            "radar: no band slot for frame {} ({} of {} free): it waits",
                            job.f,
                            ls.band_pool.free(),
                            ls.band_pool.total()
                        );
                    }
                }
            }
            match got {
                Ok(true) if job.bad => {
                    // Unreadable (audit C97): never shown dry.
                    job.give_back(&mut ls.band_pool);
                    rain_store.clear(job.f);
                    *radar_job = None;
                    shell.radar_forget(job.f as u8);
                }
                Ok(true) => {
                    let bands = job.comp.spans.iter().filter(|b| b.is_some()).count();
                    rain_store.set_composed(job.f, Some(job.comp));
                    *radar_job = None;
                    let _ = rp_logln!(
                        RunLog,
                        "radar: frame {} composed over the map in {} us of steps ({} decoding, {} composing; {} us since it began; {bands} of {} bands rain; {} of {} band slots free; the rain's PNGs {} bytes)",
                        job.f,
                        job.decode_us + job.write_us,
                        job.decode_us,
                        job.write_us,
                        rt::ticks().wrapping_sub(job.t0) / 13 * 4,
                        rp_today::rain::BANDS,
                        ls.band_pool.free(),
                        ls.band_pool.total(),
                        rain_store.used()
                    );
                }
                Ok(false) => *radar_job = Some(job),
                Err(e) => {
                    job.give_back(&mut ls.band_pool);
                    *radar_job = None;
                    if !matches!(e, rp_graphics::Error::NoMemory) {
                        let _ = rp_logln!(
                            RunLog,
                            "radar: frame {} not composed ({e:?}): asked again once",
                            job.f
                        );
                        // Audit C97: asked again once, then lost.
                        rain_store.clear(job.f);
                        shell.radar_forget(job.f as u8);
                    }
                }
            }
            // The frame shown with no room to compose it (audit
            // C97): the radar says the rain is unavailable.
            // (R1009: not while a passed frame can give way for it: that
            // is the loop composing as it comes round, not "unavailable")
            let can_give_way = (0..rp_weather::radar::PAST).any(|j| {
                Some(j) != ls.banded
                    && Some(j) != want
                    && rain_store
                        .composed(j)
                        .is_some_and(|c| c.slots.iter().any(Option::is_some))
            });
            let shown_waits = ls.no_band_room
                && !can_give_way
                && want.is_some_and(|w| {
                    have & 1 << w != 0
                        && rain_store.composed(w).is_none()
                        && radar_job.is_none_or(|j| j.f == w)
                });
            room = !shown_waits && ls.band_pool.total() > 0;
            shell.set_radar_rain_room(room);
        }
        let ready = (0..rp_weather::radar::PAST)
            .filter(|&f| rain_store.composed(f).is_some())
            .fold(0u16, |m, f| m | 1 << f);
        shell.set_radar_ready(ready);
        shell.set_radar_full(ls.no_band_room);
        // R1009: the loop's state each time it changes (the frame shown
        // aside: that is the loop playing), so a loop held is told why
        let (waits, [have, ready, lost], [full, complete, play, on], _) = shell.radar_loop_state();
        let key = u64::from(have)
            | u64::from(ready) << 16
            | u64::from(lost) << 32
            | u64::from(waits) << 48
            | u64::from(full) << 49
            | u64::from(complete) << 50
            | u64::from(play) << 51
            | u64::from(on) << 52
            | u64::from(ls.no_band_room) << 53;
        if ls.loop_said != Some(key) {
            ls.loop_said = Some(key);
            let _ = rp_logln!(
                RunLog,
                "radar loop: waits {waits} (frames in {have:#06x}, ready {ready:#06x}, lost {lost:#06x}; full {full}, complete {complete}, playing {play}, on the tab {on}; no band room {})",
                ls.no_band_room
            );
        }
        // A loop step: the bands switched to the frame shown.
        let target = rp_today::rain::on_map(
            want,
            ls.banded,
            |f| rain_store.composed(f).is_some(),
            |f| room && have & 1 << f != 0,
        );
        if target != ls.banded {
            let t0 = rt::ticks();
            let c = target.and_then(|f| rain_store.composed(f));
            match show_bands(gfx, ls.rc, &ls.band_pool, c.as_ref(), spans_shown) {
                Ok((a, n)) => {
                    ls.banded = target;
                    // (a recording begun with the radar up: its map first)
                    if !RADAR_SAID.with(|s| *s) {
                        let mapped = ls.layers_of == Some(MapOf::Place);
                        rec_radar(ls, card, shell, look.filter(|_| mapped), true, now_ms);
                    }
                    rec_rain(ls, card, rain_store, target, now_ms);
                    a[..n].iter().for_each(|&r| shell.redraw(r));
                    let px: u32 = a[..n].iter().map(|r| u32::from(r.w) * u32::from(r.h)).sum();
                    let _ = rp_logln!(
                        RunLog,
                        "radar: frame {target:?} shown in {} us ({n} areas, {px} px redrawn)",
                        rt::ticks().wrapping_sub(t0) / 13 * 4,
                    );
                }
                Err(e) => {
                    let _ = rp_logln!(RunLog, "radar: frame {target:?} not shown ({e:?})");
                }
            }
        }
    } else {
        ls.band_rounds = 0;
        ls.gave_way = 0;
        ls.no_band_room = false;
        // The radar's frames given back while it isn't shown (the
        // pages have the pool to themselves again); their PNGs kept;
        // the pages that lent their pictures made again now.
        if ls.band_pool.total() > 0 || radar_job.is_some() {
            if let Ok((a, n)) = show_bands(gfx, ls.rc, &ls.band_pool, None, spans_shown) {
                a[..n].iter().for_each(|&r| shell.redraw(r));
            }
            ls.banded = None;
            *radar_job = None;
            for f in 0..rp_weather::radar::PAST {
                rain_store.set_composed(f, None);
            }
            shell.set_radar_ready(0);
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            for h in ls.band_pool.take_pics().into_iter().flatten() {
                let _ = gfx.free_picture(ls.rc, h);
            }
            let _ = rp_logln!(RunLog, "radar: its band pictures given back");
        }
        // Only the page about to be shown is made now; the others
        // the radar borrowed are made ahead while still, one a pass
        // (item 4, R172: the X51v's run r184s3d held the loop 465 ms
        // leaving Radar for Weather settings, 212 ms of it Hourly's
        // picture, which settings never shows).
        let now_tab = matches!(shell.screen(), rp_shell::Screen::Weather)
            .then(|| shell.weather_page().0)
            .filter(|&t| t < 3 && ls.pages_lent & 1 << t != 0);
        if ls.pages_lent != 0 && now_tab.is_none() {
            ls.pages_check = true;
        }
        if let (Some(t), Some(pc)) = (now_tab, pc) {
            let t0 = rt::ticks();
            let i = usize::from(t);
            if pages[i].is_none() {
                pages[i] = build_page(
                    gfx,
                    pc,
                    shell,
                    cpu,
                    frame,
                    t,
                    &mut RecTap {
                        r: &mut *ls.recording,
                        card: &mut *card,
                        pics,
                        now: now_ms,
                        streaks: ls.window_lit.is_some(),
                    },
                );
                ls.page_light[i] = Some(shell.light());
            }
            // (a page not made is tried again each pass: said once until
            // it is made; os-0037-paging-4 filled its whole card log with
            // the line, 2,675 times, and lost the run's end)
            let said = RADAR_UNMADE.with(|u| {
                let was = *u & 1 << t != 0;
                if pages[i].is_some() {
                    *u &= !(1 << t);
                } else {
                    *u |= 1 << t;
                }
                was && pages[i].is_none()
            });
            if !said {
                let _ = rp_logln!(
                    RunLog,
                    "radar: the page shown ({t}) of those it borrowed from ({:#05b}) made again in {} us{}",
                    ls.pages_lent,
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    if pages[i].is_some() {
                        ""
                    } else {
                        ": not made (no room), the plane path off (tried again each pass, said once)"
                    }
                );
            }
            // Lent until it is made: a page not made stays lent, so
            // the layer's checks below see it as lent, not as lost
            // (os-0016, the photos, 2026-12-11: cleared here though
            // not made, Hourly was neither held nor lent, no layer
            // commit ever ran again, and Weather's Now page stayed
            // on the layer over Today)
            if pages[i].is_some() {
                ls.pages_lent &= !(1 << i);
            }
            ls.pages_check |= ls.pages_lent != 0;
        }
        // Radar closed: the wallpaper. Radar open with no map of
        // the place yet (read from the card or fetched, seconds on
        // the first open): its window round the look's water, the
        // page's loading chip over it, the map drawn in where it
        // lands; never the wallpaper under a full-screen app (the
        // user on the X51v, 2026-11-24; R214, R239).
        let want = look;
        if want != ls.backdrop_shown {
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            let t0 = rt::ticks();
            let split = if let Some(l) = want {
                let water = rp_weather::maplayers::water(l);
                rp_today::show_water(gfx.two_d(), water, shell.radar_window());
                None
            } else {
                rp_today::show_backdrop(gfx.two_d(), ls.wallpaper, None, None, ls.wall, ls.wall_id)
            };
            let _ = rp_logln!(
                RunLog,
                "backdrop: {} in {} us",
                if want.is_some() {
                    "the radar's window, its map still coming"
                } else {
                    "wallpaper"
                },
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
            if let Some(t) = split {
                wall_split_line(t);
            }
            rec_radar(ls, card, shell, None, want.is_some(), now_ms);
            ls.backdrop_shown = want;
            ls.map_up = false;
        } else if let Some(l) = want.filter(|_| quiet) {
            put_map(kept, l, ls, shell, gfx, radar_view_map, card, now_ms);
        }
    }
}

/// R898: the radar's map into the recording ([`rp_capture::event::RADAR`]):
/// `look` the map's (`None`: not here yet, the water), `on` false the
/// wallpaper back.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn rec_radar(
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    shell: &Shell,
    look: Option<rp_weather::maplayers::Look>,
    on: bool,
    now_ms: u64,
) {
    if ls.recording.live.is_none() {
        RADAR_SAID.with(|s| *s = false);
        return;
    }
    RADAR_SAID.with(|s| *s = on);
    let mut d = [0u8; 10 + 8];
    let mut n = 0;
    if on {
        let k = shell.radar_key();
        d[0] = match look {
            Some(rp_weather::maplayers::Look::Paper) => 0,
            Some(rp_weather::maplayers::Look::Night) => 2,
            Some(_) => 1,
            None => 0xFF,
        };
        d[1..5].copy_from_slice(&k.lat.to_le_bytes());
        d[5..9].copy_from_slice(&k.lon.to_le_bytes());
        d[9] = k.zoom;
        let (b, m) = rp_today::rec::backdrop_bytes(shell.radar_window());
        d[10..10 + m].copy_from_slice(&b[..m]);
        n = 10 + m;
    }
    RAIN_SENT.with(|s| *s = [0; rp_weather::radar::PAST]);
    super::recorder::rec_event(
        &mut *ls.recording,
        card,
        now_ms,
        rp_capture::event::RADAR,
        &d[..n],
    );
}

/// The packed map the radar or a program shows into the recording, once
/// each, a piece a pass ([`rp_capture::event::MAP`]): the video needs no
/// card for it. Its bytes are the file's still in RAM: no read.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn map_event(
    ls: &mut Loop<'static>,
    kept: &KeptMap,
    shell: &Shell,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
) {
    use rp_capture::map::PIECE;
    use rp_weather::mapcard::{HEAD, Key};
    // the one under way and how much of it is in; those in whole, the
    // newest four (one shown again after more goes in again)
    static IN: rt::Global<(Option<Key>, usize, [Option<Key>; 4])> =
        rt::Global::new((None, 0, [None; 4]));
    // (LegacySync's page draws the maps the card's copy on the PC has: a
    // stream isn't sent them)
    if !ls.recording.to_card() {
        IN.with(|s| *s = (None, 0, [None; 4]));
        return;
    }
    let shown = |k: &Key| {
        shell.prog_map_key() == Some(*k) || shell.backdrop().is_some() && shell.radar_key() == *k
    };
    let Some(key) = kept.key.filter(shown) else {
        return;
    };
    let len = kept.len;
    let Some(at) = IN.with(|s| {
        if s.2.contains(&Some(key)) {
            return None;
        }
        if s.0 != Some(key) {
            (s.0, s.1) = (Some(key), 0);
        }
        let at = s.1;
        s.1 += PIECE;
        if s.1 >= len {
            s.2.rotate_right(1);
            s.2[0] = s.0.take();
        }
        Some(at)
    }) else {
        return;
    };
    let head = rp_capture::map::head((key.lat, key.lon, key.zoom), len, at);
    let Some(piece) = ls.map_file.get(HEAD + at..HEAD + len.min(at + PIECE)) else {
        return;
    };
    super::recorder::rec_with_dyn(&mut *ls.recording, card, &mut |rec, sink| {
        rec.event_with(now_ms, rp_capture::event::MAP, &head, piece, sink);
    });
}

/// R898: whether this recording has the radar's map (the next one says
/// it again).
static RADAR_SAID: rt::Global<bool> = rt::Global::new(false);

/// R898: each rain frame's file as last put in the recording (a hash; 0:
/// not since the map was).
static RAIN_SENT: rt::Global<[u32; rp_weather::radar::PAST]> =
    rt::Global::new([0; rp_weather::radar::PAST]);

/// R898: the rain frame shown into the recording ([`rp_capture::event::RAIN`]):
/// its number, and its relay file the first time it shows over this map.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn rec_rain(
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    store: &rp_today::rain::Store<'_>,
    f: Option<usize>,
    now_ms: u64,
) {
    if ls.recording.live.is_none() {
        RAIN_SENT.with(|s| *s = [0; rp_weather::radar::PAST]);
        RADAR_SAID.with(|s| *s = false);
        return;
    }
    let file = f.and_then(|f| Some((f, store.tile(f, 0)?)));
    let mut data: &[u8] = &[];
    if let Some((f, b)) = file {
        // FNV-1a over the file: a frame whose rain changed goes again
        let h = b.iter().fold(0x811c_9dc5_u32, |h, &x| {
            (h ^ u32::from(x)).wrapping_mul(0x0100_0193)
        }) | 1;
        if RAIN_SENT.with(|s| core::mem::replace(&mut s[f], h)) != h {
            data = b;
        }
    }
    let head = [file.map_or(0xFF, |(f, _)| f as u8)];
    super::recorder::rec_with_dyn(&mut *ls.recording, card, &mut |rec, sink| {
        rec.event_with(now_ms, rp_capture::event::RAIN, &head, data, sink);
    });
}

/// The radar's borrowed pages (a bit each) whose "not made" was already
/// said, until each is made.
static RADAR_UNMADE: rt::Global<u8> = rt::Global::new(0);
