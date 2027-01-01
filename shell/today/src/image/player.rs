//! The music player and the sound thread (R787a, out of main.rs): the
//! song the OS plays, its card reads and the song cache, the speaker's
//! and the headset's feeds, storage's job in the loop's sleeps, and the
//! sound thread that steps in when the loop is late (R779 M1b).

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_player::bell::Voice;
use rp_player::pace::Short;
use rp_player::speaker;

/// The headset's stream rate: the A2DP SBC this source offers is
/// 44.1 kHz only (`rp_bt::avdtp`'s `OUR_SBC`).
pub(super) const HS_RATE: u32 = 44_100;
/// Frames sent ahead of real time (100 ms: the radio's slow moments
/// covered, well inside the A50's 200 ms buffer).
pub(super) const HS_LEAD: u32 = HS_RATE / 10;

/// R753's music mode: how far ahead of real time a song is sent. A
/// game's sound must stay close to the picture, so it keeps
/// [`HS_LEAD`]; a song has no picture to match, so it is sent as far
/// ahead as the headset says it holds (its AVDTP delay report), 150 to
/// 300 ms, 200 when it says nothing: a pass of the OS's loop that runs
/// long (an app opening) is then covered from the headset's own store.
#[inline(never)]
pub(super) fn music_lead(b: &Bt) -> u32 {
    let ms = b
        .svc
        .sink_delay_ms()
        .map_or(200, |d| u32::from(d).clamp(150, 300));
    HS_RATE / 1000 * ms
}
/// The stream paused this long after the last sound (ms).
pub(super) const HS_PAUSE_MS: u32 = 5_000;

/// Whether the OS's sound goes to a headset now (its stream agreed).
pub(super) fn hs_up(b: &Bt) -> bool {
    b.svc.sink().is_some_and(|s| {
        matches!(
            s.stage(),
            rp_bt_x51v::sink::Stage::Streaming | rp_bt_x51v::sink::Stage::Paused
        )
    })
}

/// Bluetooth's receiver off before any game (R748: it fills memory the
/// game's run freezes), what it had taken heard by the service first, so
/// no answer is lost between the OS and the game.
#[inline(never)]
pub(super) fn bt_line_held(b: &mut Bt) {
    let Some(port) = b.port.as_mut() else { return };
    port.hold_rx(true);
    let at = b.scratch.len().saturating_sub(8192);
    // (2 KB held at most: 8 bytes an event)
    for _ in 0..256 {
        let more = b.svc.poll(
            port,
            &mut b.scratch[at..],
            &mut rp_bt::obex::NoFiles,
            music_ms(),
            &mut |_| {},
            &mut |_| {},
        );
        if !more {
            break;
        }
    }
}

/// The receiver on again after the game.
pub(super) fn bt_line_back(b: &mut Bt) {
    if let Some(port) = b.port.as_mut() {
        port.hold_rx(false);
    }
}

/// M7b: the headset's stream for a game (`rp_bt::handover`): the OS's
/// chime dropped, the stream started if paused (its answer awaited up
/// to 400 ms), every send finished; the record's length in `out` (0:
/// no headset playing, the game plays to the speaker).
#[inline(never)]
pub(super) fn hs_to_game(b: &mut Bt, out: &mut [u8; rp_bt::handover::LEN]) -> usize {
    b.hs = None;
    b.hs_idle = None;
    if !hs_up(b) {
        return 0;
    }
    let Some(port) = b.port.as_mut() else {
        return 0;
    };
    // a search never runs under a game's sound (the inquiry would
    // starve it)
    if b.svc.searching() {
        let mut log = RunLog;
        b.svc.stop(&mut log, port);
        let _ = rp_logln!(RunLog, "bluetooth: the search ended for the game's sound");
    }
    b.svc.resume_sound(port, true);
    let t0 = rt::ticks();
    let at = b.scratch.len().saturating_sub(8192);
    // (today-0164: waiting for the headset to go quiet first lost the
    // stream before the game had it, and the A50 refused every START
    // after: handed the moment it streams, as before; today-0167: 400 ms
    // was too short for a headset whose link had rested 20 s since the
    // song's pause, where a playing one starts in 92 ms (today-0165), and
    // the game went to the speaker: up to 1.5 s, under the game's load)
    while !b
        .svc
        .sink()
        .is_some_and(|s| s.stage() == rp_bt_x51v::sink::Stage::Streaming)
        && rt::ticks().wrapping_sub(t0) < 1_500 * 3250
    {
        // (the loop's clock, as every other call the service sees: K1)
        let ms = music_ms();
        b.svc.poll(
            port,
            &mut b.scratch[at..],
            &mut rp_bt::obex::NoFiles,
            ms,
            &mut |_| {},
            &mut |_| {},
        );
    }
    port.finish_sends();
    let Some(r) = b.svc.hand_out() else {
        let (again, refused, why) = b.svc.starts();
        let _ = rp_logln!(
            RunLog,
            "game: the headset's stream didn't start in 1.5 s ({again} STARTs again, {refused} refused, code {why}): the speaker plays"
        );
        return 0;
    };
    *out = r;
    let _ = rp_logln!(
        RunLog,
        "game: the headset's stream handed to the game ({} ms to start)",
        rt::ticks().wrapping_sub(t0) / 3250
    );
    r.len()
}

/// R925: a connected controller for the game (`rp_bt::padover`), its
/// record in `out` after the headset's; its length (0: none). The port's
/// sends finished and a search ended, so the game takes a quiet line.
#[inline(never)]
pub(super) fn pad_to_game(b: &mut Bt, out: &mut [u8]) -> usize {
    let Some(r) = b.svc.pad_out() else {
        // R945: today-0189's game read no controller and said nothing why
        let _ = rp_logln!(RunLog, "game: no controller ({})", b.svc.pad_why());
        return 0;
    };
    let Some(port) = b.port.as_mut() else {
        return 0;
    };
    let Some(to) = out.get_mut(..r.len()) else {
        return 0;
    };
    if b.svc.searching() {
        let mut log = RunLog;
        b.svc.stop(&mut log, port);
    }
    b.svc.pad_for_game(port);
    port.finish_sends();
    to.copy_from_slice(&r);
    let _ = rp_logln!(RunLog, "game: the controller handed to the game (R925)");
    r.len()
}

/// M7b: the headset's stream back from the game: its numbers carried
/// on, or closed as the game's record says.
#[inline(never)]
pub(super) fn hs_from_game(b: &mut Bt, back: &[u8], now: u32) {
    let Some(port) = b.port.as_mut() else { return };
    let ok = b.svc.hand_back(port, back);
    let stop = rp_bt::handover::Handed::from_bytes(back).and_then(|h| h.stop);
    let _ = rp_logln!(
        RunLog,
        "game: the headset's stream back from the game ({}; stopped: {stop:?})",
        if ok {
            "taken"
        } else {
            "NOT taken: the record was refused"
        }
    );
    // paused after the OS's usual quiet
    b.hs_idle = Some(now);
}

/// A chime to the headset (M6b): the stream started if paused, the
/// samples made and sent as the loop goes ([`hs_pass`]).
pub(super) fn hs_chime(b: &mut Bt, tone: usize, level: u16, now: u32) {
    hs_notes(b, &rp_audio::chime::TONES[tone.min(5)], level, now);
}

/// The volume's tick to the headset, at `level` (R806): told to a headset
/// that keeps its own volume (the tick at full), else in the samples.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn hs_tick(b: &mut Bt, level: u32, now: u32) {
    let Some(port) = b.port.as_mut() else { return };
    let own = b.svc.sink_volume(port, level.min(100) as u8);
    let gain = if own {
        1 << 15
    } else {
        rp_audio::level_gain_q15(level) as u32
    };
    let loud = (u32::from(TICK_AMPLITUDE) * gain) >> 15;
    hs_notes(b, &rp_audio::chime::TICK, loud as u16, now);
}

/// R857: each volume tick's road in the run's log (the user: the tick): 0
/// into a song on the headset, 1 the headset with no song (its stream
/// running or not), 2 into a song on the speaker, 3 the speaker alone (its
/// codec up already or not).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tick_log(road: u8, ready: bool, now: u32) {
    let _ = rp_logln!(RunLog, "sound: vol tick {road} ready {ready} at {now}");
    TICK_HEARD.with(|t| *t = Some(now));
}

/// R904 (2026-12-19): the volume's tick (the Ding) played at this time
/// on any road, for [`chime_pass`] to put on the recording as
/// [`TICK_TONE`] (the tick goes straight to the DMA or the headset, past
/// the alerts' one recorded path).
static TICK_HEARD: rt::Global<Option<u32>> = rt::Global::new(None);

/// The recording's sound event's tone for the volume's tick: the six
/// alert tones are 0-5 (`rp_audio::chime::TONES`).
pub(super) const TICK_TONE: u8 = 6;

/// The tick's level: its twelve partials add to about 25,400 at their
/// peak (0.77 of this times 32,767), under full scale.
const TICK_AMPLITUDE: u16 = 10_000;

/// The silence that holds a headset unmuted under the volume sheet
/// (R857): a second at a time, 100 ms of it sent ahead (`HS_LEAD`), so a
/// tick waits at most that.
const HOLD: [rp_audio::chime::Note; 4] = {
    let n = rp_audio::chime::n(1000, 0, 1000);
    [n, n, n, n]
};

/// The part of the speaker's ring a tick takes: all of it, 743 ms, the
/// 600 ms Ding and then silence, so a loop held up 123 ms never hears it
/// twice.
const TICK_RING: usize = 131_072;
/// Where the Ding's mark is read in the ring (words, inside its first
/// 600 ms).
const MARKS: [usize; 8] = [101, 997, 2_503, 4_099, 7_001, 11_003, 17_011, 23_003];

/// The volume's tick on the speaker at the level just set (R806), played by
/// the DMA alone: a reminder's chime holds the loop till it ends, which
/// would stop the slider under the pen at every step.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn speaker_tick(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    ring: &mut [u8],
    now: u32,
) {
    m.ring_taken();
    let was = a.level();
    let _ = a.set_level(out_level(m.volume));
    let len = ring.len().min(TICK_RING);
    let ring = &mut ring[..len];
    let word = |r: &[u8], i: usize| {
        r.get(4 * i..4 * i + 4)
            .map_or(0, |w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    };
    let kept = m.tick_mark[0] != 0
        && MARKS
            .iter()
            .zip(&m.tick_mark)
            .all(|(&i, &v)| word(ring, i) == v);
    if !kept {
        let mut tick = rp_audio::chime::Sound::new(
            &rp_audio::chime::TICK,
            rp_audio::LINK_RATE.hz(),
            TICK_AMPLITUDE,
        );
        for f in ring.chunks_exact_mut(4) {
            f.copy_from_slice(&tick.next().unwrap_or(0).to_le_bytes());
        }
        dma.filled(ring);
        for (k, &i) in m.tick_mark.iter_mut().zip(&MARKS) {
            *k = word(ring, i);
        }
    }
    if a.up().is_ok() && dma.start(rp_drv_pxa_i2s::TX_PORT, ring) {
        m.tick_on = Some((now, was));
    } else {
        let _ = a.set_level(was);
        let _ = rp_logln!(RunLog, "sound: the volume's tick refused at {now} ms");
    }
}

/// A volume's tick over the song on the speaker (R850): mixed into the
/// parts made and not yet played, from the one after the engine's (about
/// 6 ms on), so it is heard within a few ms of the step; the rest goes
/// into each part as it is made ([`rp_player::engine::music_fill`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tick_over_song(m: &mut Music, dma: &mut dyn rp_hal_api::DmaRing, ring: &mut [u8]) {
    let mut tick = Some(rp_audio::chime::Sound::new(
        &rp_audio::chime::TICK,
        rp_audio::LINK_RATE.hz(),
        TICK_AMPLITUDE,
    ));
    let part = ring.len() / SPK_PARTS;
    if let (Some(next), Some(pos)) = (m.spk, dma.position()) {
        let mut k = (pos / part + 1) % SPK_PARTS;
        while k != next && tick.is_some() {
            let p = &mut ring[k * part..(k + 1) * part];
            let f = p.as_chunks_mut::<4>().0;
            // (as loud over a song made quieter for a strong boost)
            rp_audio::phones::take(f, m.spk_taken, 0);
            rp_player::speaker::mix_tick(&mut tick, f);
            rp_audio::phones::take(f, 0, m.spk_taken);
            dma.filled(p);
            k = (k + 1) % SPK_PARTS;
        }
    }
    m.mix = tick;
}

/// Before the music's pass: audio a game had taken down; a tick that has
/// sounded (or that a song or the headset wants out of the way) ended; and
/// the codec woken once the volume sheet is down and drawn, so its 146 ms
/// (its supply's charge and the amplifier) fall before the first tick, not
/// under the pen (R806).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tick_before(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    now: u32,
    hs: bool,
    sheet: bool,
) {
    if core::mem::take(&mut m.audio_lost) {
        if m.spk.take().is_some() || m.tick_on.take().is_some() {
            dma.stop();
        }
        let _ = a.down();
    }
    if let Some((at, was)) = m.tick_on
        && (hs || m.sounding() || now.wrapping_sub(at) > rp_audio::chime::TICK_MS + 20)
    {
        dma.stop();
        m.tick_on = None;
        let _ = a.set_level(was);
    }
    m.sheet = match m.sheet {
        _ if !sheet || hs => None,
        None => Some((now, false)),
        Some((at, false)) if now.wrapping_sub(at) >= 100 => {
            // (a step a pass, until it is up or refused)
            Some((at, !matches!(a.up_step(), Ok(None))))
        }
        // kept awake while the sheet is down
        Some((at, true)) => {
            if a.is_up() {
                let _ = a.wake();
            }
            Some((at, true))
        }
        s => s,
    };
}

/// Headphones' bass, treble and 3D sound as set now (R740), given to both
/// of their roads: the codec has the wire, the player's own step the
/// headset. No sound goes down both.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn phones_sound(
    m: &mut Music,
    audio: Option<&mut rp_audio_x51v::Service<'_>>,
    p: rp_app::system::Phones,
) {
    let t = p.now();
    let s = rp_audio::Sound {
        bass: t.bass,
        bass_high: false,
        treble: t.treble,
        treble_low: t.low,
        wide: t.wide,
    };
    // each pass, so one brought up later has it too; the same again writes
    // nothing
    let wire = audio.map(|a| {
        // a song in the ring: its samples follow in its own pass
        // (`music_taken`); anything else sounds as it is made
        if m.spk.is_none() && m.spk_pre == 0 {
            // (a film held up has its samples in the ring still)
            if m.film_kept.is_none() {
                m.spk_taken = 0;
            }
            let _ = a.set_taken(0);
        }
        a.set_sound(s)
    });
    m.phones_past = s.past_room();
    if m.phones_set == p {
        return;
    }
    m.phones_set = p;
    m.phones.set(s);
    let _ = rp_logln!(
        RunLog,
        "sound: headphones bass {} treble {} 3D {} (steps); the chip {}",
        t.bass,
        t.treble,
        t.wide,
        match wire {
            Some(Ok(())) => "has it",
            Some(Err(_)) => "refused it",
            None => "is not there",
        }
    );
}

/// The ring's song given what the headphones' boost asks for past the
/// chip's own room ([`rp_audio::Sound::past_room`]), as soon as it is
/// asked for: the parts made and not yet played too, 0.7 s of them. The
/// quieter side always first, so nothing is louder on the way. `cur`: the
/// part playing (`None`: not started, all of them wait).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn music_taken(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    ring: &mut [u8],
    cur: Option<usize>,
) {
    let had = m.spk_taken;
    let to = if m.spk_speaker { 0 } else { m.phones_past };
    if to != had {
        if to < had {
            let _ = a.set_taken(to);
        }
        let part = ring.len() / SPK_PARTS;
        let (mut k, end) = match (cur, m.spk) {
            (Some(c), Some(next)) => ((c + 1) % SPK_PARTS, next),
            _ => (0, usize::from(m.spk_pre)),
        };
        while k != end {
            let p = &mut ring[k * part..(k + 1) * part];
            rp_audio::phones::take(p.as_chunks_mut::<4>().0, had, to);
            dma.filled(p);
            k = (k + 1) % SPK_PARTS;
        }
        m.spk_taken = to;
    }
    let _ = a.set_taken(to);
}

/// `tone` to the headset at amplitude `level` ([`hs_chime`]).
fn hs_notes(b: &mut Bt, tone: &[rp_audio::chime::Note], level: u16, now: u32) {
    hs_voice(b, Voice::notes(tone, HS_RATE, level), now);
    b.hs_fill = level == 0;
}

/// `voice` to the headset from now, its stream started if paused.
fn hs_voice(b: &mut Bt, voice: Voice, now: u32) {
    b.hs = Some((voice, now, 0));
    b.hs_idle = None;
    b.hs_fill = false;
    if let Some(port) = b.port.as_mut() {
        b.svc.resume_sound(port, false);
    }
}

/// One pass of the headset's sound: the frames due by now (plus the
/// lead) encoded and sent while the radio has room, never waiting; the
/// stream paused once quiet for [`HS_PAUSE_MS`].
#[inline(never)]
pub(super) fn hs_pass(b: &mut Bt, now: u32) {
    // (a song's lead, not a game's: today-0171's Ding cut out over the
    // headset while the slider's drag held the loop, 100 ms ahead)
    let lead = music_lead(b);
    // (one clock with the sound thread's: a pass's older `now` after the
    // thread sent would owe a wrapped wait)
    let now = now.max(music_ms());
    let Some(port) = b.port.as_mut() else { return };
    let Some((chime, start, sent)) = b.hs.as_mut() else {
        if let Some(t) = b.hs_idle
            && now.wrapping_sub(t) > HS_PAUSE_MS
        {
            b.svc.pause_sound(port);
            b.hs_idle = None;
            silent("headset's stream");
        }
        return;
    };
    // (the chime's clock starts at its first send: a stream still
    // starting would owe its wait as a burst, heard broken up)
    if *sent == 0 && !b.svc.can_play() {
        *start = now;
    }
    let due = now.wrapping_sub(*start).saturating_mul(HS_RATE / 1000) + lead;
    let mut pcm = [0i16; 2 * 128];
    let mut ended = false;
    while *sent < due && b.svc.can_play() {
        for f in pcm.chunks_exact_mut(2) {
            f.copy_from_slice(&chime.next().unwrap_or_else(|| {
                ended = true;
                [0; 2]
            }));
        }
        b.svc.play(port, &pcm);
        *sent += 128;
        if ended {
            break;
        }
    }
    // the play judged for the headset's learned level (M6c): the radio
    // full while music was due, how far the music is behind
    let behind = due.saturating_sub(lead + *sent) / (HS_RATE / 1000);
    let full = *sent < due && !ended && !b.svc.can_play();
    b.svc.music_pass(port, now, full, behind);
    if ended && core::mem::take(&mut b.hs_fill) {
        b.hs = None;
        b.hs_idle = Some(now);
    } else if ended {
        b.svc.music_rest();
        let (dma, faults) = port.tx.as_ref().map_or((0, 0), |t| (t.sent, t.faults));
        let _ = rp_logln!(
            RunLog,
            "bluetooth: chime sent, {sent} frames (DMA {dma}, faults {faults}; stuck {}, CTS {} ms; modes {} last {:?}, unsniff {}, dozes {}; queue {} us most, freed {})",
            port.stuck,
            port.held_ms,
            b.svc.host.modes,
            b.svc.host.mode,
            b.svc.host.unsniffed,
            b.svc.host.dozes,
            port.gap_us,
            b.svc.host.freed
        );
        b.hs = None;
        b.hs_idle = Some(now);
    }
}

/// The OS the music player runs in ([`rp_player::engine::Os`], R787a):
/// the image's run log, clock, card and station.
pub(super) struct ImageOs;

impl core::fmt::Write for ImageOs {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        RunLog.write_str(s)
    }
}

impl rp_player::engine::Os for ImageOs {
    type Card = Card;
    fn ticks(&self) -> u32 {
        rt::ticks()
    }
    fn settle_card(&mut self) {
        rp_hal_x51v::cardsink::settle_sd();
    }
    fn take_card(&mut self) -> Option<(Card, u32)> {
        take_card()
    }
    fn decoders(&mut self) -> bool {
        super::decode::ready()
    }
    fn film_read(&mut self, out: &mut [u8]) -> usize {
        super::film::sound_read(out)
    }
    fn worker(&self) -> bool {
        crate::storage::on()
    }
    fn wifi_on(&self) -> bool {
        // H1: docked, LegacySync is reached over the cable
        crate::oswifi::is_on() || crate::osradio::is_docked()
    }
    fn radio_open(&mut self, url: &[u8]) -> Result<(), crate::osradio::Why> {
        super::recorder::radio_opened(url);
        crate::osradio::open(url)
    }
    fn radio_close(&mut self) {
        crate::osradio::close();
    }
    fn radio_hold(&mut self, on: bool) {
        crate::osradio::hold(on);
    }
    fn radio_now(&self) -> crate::osradio::Now {
        crate::osradio::now()
    }
    fn radio_names(
        &self,
        name: &mut [u8; 48],
        title: &mut [u8; rp_today::stream::TITLE_MAX],
    ) -> (usize, usize) {
        crate::osradio::names(name, title)
    }
    fn radio_read(&mut self, out: &mut [u8]) -> usize {
        let n = crate::osradio::read(out);
        super::recorder::radio_took(&out[..n]);
        n
    }
    fn radio_key(&mut self, k: rp_player::hub::Key) -> bool {
        crate::osradio::key(k)
    }
    fn radio_song(&self, out: &mut [u8]) -> (usize, bool) {
        crate::osradio::song(out)
    }
    fn radio_heard(&mut self, afresh: bool) -> Option<rp_net::tcp::Heard> {
        crate::osradio::heard(afresh)
    }
}

/// The music player (its own crate since R787a: rp-player's engine), in
/// the image's OS.
pub(super) type Music = rp_player::engine::Music<ImageOs>;
pub(super) use rp_player::engine::{music_fill, music_read, rescue_feed, rescue_fill, song_ahead};

/// R753's music mode: the loop's longest sleep while a song plays (a
/// 128-sample block is 2.9 ms at 44.1 kHz: the radio's buffers are
/// refilled about as fast as it frees them).
pub(super) const MUSIC_WAKE_MS: u32 = 4;

/// The loop's last sleep was the seldom look's with a song on the ring
/// (`naps::LONG_MS`): the next refill is of the whole ring.
pub(super) static SLEPT_LONG: rt::Global<bool> = rt::Global::new(false);

/// How long ago (ms) the speaker's ring was full, by what is left in it,
/// while a card's song or a film's sound plays on it with the sound thread
/// behind (R659: `naps::song_rides`), and whether it is a film's; `None` for
/// all else.
#[inline(never)]
pub(super) fn unfed_ms() -> Option<(u32, bool)> {
    if !super::SOUND_THREAD {
        return None;
    }
    sound::with(|p| {
        let m = p.music.as_ref()?;
        (m.spk.is_some()
            && m.pace.is_none()
            && m.song.is_some()
            && !m.paused
            && (!m.radio || m.film.is_some())
            && m.spk_end == 0
            && !m.player.ended())
        .then(|| {
            let ms = rt::ticks().wrapping_sub(m.spk_fed) / TICKS_MS;
            (ms, m.film.is_some())
        })
    })
}

/// R1510 (`RP_TODAY_HS_RIDES`; owed on the X51v with a real headset): a
/// song on a headset is left to the sound thread while nothing goes on.
const HS_RIDES: bool = option_env!("RP_TODAY_HS_RIDES").is_some() && super::SOUND_THREAD;

/// Whether the sound thread can carry the headset's song by itself: a card's
/// song, streaming, its end not reached (the loop changes songs).
#[inline(never)]
pub(super) fn hs_carried() -> bool {
    HS_RIDES
        && sound::with(|p| {
            p.music.as_ref().is_some_and(|m| {
                m.pace.is_some()
                    && m.song.is_some()
                    && !m.paused
                    && !m.radio
                    && m.film.is_none()
                    && !m.player.ended()
            })
        })
}

/// M4: the loop's sleep while a song plays and a program's file waits to
/// be read (a piece needs 2 ms of a sleep after the pass's own work).
pub(super) const MUSIC_READ_WAKE_MS: u32 = 12;

/// M3b: the loop's wait while the stylus is held on what opens a program
/// whose file is being read: a few pieces of it, and short enough that a
/// stroke starting to move is seen within half a refresh.
pub(super) const PRESS_READ_WAKE_MS: u32 = 8;

/// The standby clock's line (R136, the pick 2026-12-26): the song or the
/// station that plays; none paused, stopped or for a film's sound. The
/// shell draws it again only when it changes.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn clock_line(shell: &mut Shell) {
    let mut name = [0u8; rp_today::stream::TITLE_MAX];
    let radio = sound::with(|p| {
        let m = p.music.as_ref()?;
        (m.song.is_some() && !m.paused && m.film.is_none()).then(|| {
            if !m.radio {
                let t = m.title.get();
                let n = rp_app::words::cut(t, name.len());
                name[..n].copy_from_slice(&t[..n]);
                return Some(n);
            }
            None
        })
    });
    let n = match radio {
        None => 0,
        Some(Some(n)) => n,
        Some(None) => crate::osradio::shown(&mut name),
    };
    if shell.set_playing(&name[..n]) && super::wakes::ON {
        let _ = rp_logln!(
            RunLog,
            "wakes: the clock's line: \"{}\"",
            core::str::from_utf8(&name[..n]).unwrap_or("?")
        );
    }
}

/// Song `n` of the card's list as its page asks of it (R749): found
/// when first asked (its tag walked, its cover placed) and kept while
/// the page reads the cover's pieces.
#[inline(never)]
#[optimize(size)]
pub(super) fn song_of<'m>(
    info: &'m mut SongInfo,
    card: &mut Card,
    at: u32,
    n: usize,
) -> Result<&'m mut rp_today::cardfiles::Song, &'static str> {
    let k = u8::try_from(n).map_err(|_| "no such song")?;
    if info.as_ref().is_none_or(|(have, _)| *have != k) {
        rp_hal_x51v::cardsink::settle_sd();
        let t0 = rt::ticks();
        // the song playing is found already: the player's own file
        let playing =
            sound::with(|p| p.music.as_ref()?.song).filter(|s| s.1 == k && s.0.size != u64::MAX);
        let file = match playing {
            Some((f, _)) => f,
            None => rp_today::cardfiles::open(&mut *card, at, b"mus", n)?,
        };
        let mut song = rp_today::cardfiles::song_words(&mut *card, at, file);
        let t1 = rt::ticks();
        rp_today::cardfiles::find_cover(&mut *card, at, &mut song)?;
        let _ = rp_logln!(
            RunLog,
            "music: song {n} says {} + {} + {} bytes of title, artist and album; a cover of {} bytes; found in {} us, its cover in {}",
            song.tags.title.get().len(),
            song.tags.artist.get().len(),
            song.tags.album.get().len(),
            song.cover().map_or(0, |c| c.0),
            t1.wrapping_sub(t0) / 13 * 4,
            rt::ticks().wrapping_sub(t1) / 13 * 4
        );
        *info = Some((k, song));
    }
    info.as_mut().map(|(_, s)| s).ok_or("no such song")
}

/// The song last asked about by its page (R749): its words and where
/// its cover lies, found once and kept for the cover's pieces. The
/// loop's alone (R779 M1b-2: os-0030's 748 ms details read held the
/// player; now it holds nothing the sound thread needs).
pub(super) type SongInfo = Option<(u8, rp_today::cardfiles::Song)>;
/// R801: where the listed songs' covers lie on the card, in the RAM pool
/// (1 KB out of the image's zeroed RAM: R865's title-bar keys took the
/// image past Game Mode's megabyte), given at the start by `covers_in`.
static COVERS_AT: rt::Global<Option<&'static mut rp_today::cardfiles::Places>> =
    rt::Global::new(None);

/// The covers' places laid in `bytes` of the RAM pool, once at the start;
/// false if they don't fit. A frame of its own: made in `main` (even
/// through `Places::make`) the kilobyte stayed in `main`'s frame and took
/// rp-today's stack past its 75% line (measured: 32,000 B to 33,024 B).
#[inline(never)]
pub(super) fn covers_in_pool(bytes: &'static mut [u8]) -> bool {
    let Some((slot, rest)) = rp_hal_mem::uninit_in::<rp_today::cardfiles::Places>(bytes) else {
        return false;
    };
    let Some(room) = rest.get_mut(..rp_today::coverart::ROOM) else {
        return false;
    };
    KEEP.with(|k| k.0 = Some(room));
    let at = rp_today::cardfiles::Places::make(slot);
    COVERS_AT.with(|p| *p = Some(at));
    true
}

/// A page of the library's songs from `from` (`CARDLIB`), the covers'
/// places noted as it reads. Its own frame, kept off the card questions'
/// deepest path (a cover's read through the folder's pictures): inlined
/// there it took rp-today's stack past its 75% line.
#[inline(never)]
fn library_page(
    c: &mut Card,
    start: u32,
    from: usize,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    COVERS_AT.with(|p| match p {
        Some(p) => rp_today::cardfiles::library(c, start, from, out, p),
        None => Err("no room for the covers' places"),
    })
}

/// The covers' places forgotten (the card changed under them).
fn covers_clear() {
    COVERS_AT.with(|p| {
        if let Some(p) = p {
            p.clear();
        }
    });
}

/// A page's question of the card answered into `out`: how long the
/// answer is, or why not. `ask` is the question, its words and its
/// body's length; `body` gives that body (a `CARDPUT`'s file, a
/// `CARDKEEP`'s cover) a piece at a time.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn card_asked(
    card: &mut Option<(Card, u32)>,
    info: &mut SongInfo,
    ask: (&[u8], &[u8], usize),
    now: u32,
    out: &mut [u8],
    room: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<usize, &'static str> {
    cost::timed(cost::CARD, || {
        card_asked_in(card, info, ask, now, out, room, body)
    })
}

/// The Radio widget's station (R1146): its address, the first `n` bytes of
/// `buf`, to the player, whose state is then in `buf`.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn station(buf: &mut [u8], n: usize) -> Result<usize, &'static str> {
    sound::with(|p| {
        let m = p.music.as_mut().ok_or("no player")?;
        m.radio(&buf[..n]);
        Ok(m.state(buf))
    })
}

/// The Radio widget's picture of station `id`'s logo (R1146, R1050), 80 a
/// side, into `buf`: the card's kept one, or, with `make`, one found and
/// made now, then kept as Music keeps its own (`1`: the first ask of it;
/// `2`: again). `Ok(1)`: on its way.
///
/// Iterate, don't imitate (rule 0): a phone's widget is handed its app's
/// picture and has none until the app has run; ours has it off the card, or
/// made with no app opened, once for each station.
#[inline(never)]
#[optimize(size)]
pub(super) fn logo_shown(
    card: &mut Option<(Card, u32)>,
    id: &[u8; 36],
    how: u8,
    now: u64,
    buf: &mut [u8],
) -> Result<usize, &'static str> {
    use rp_player::logo::{SHOWN_BYTES, SIDE, kept_as, shrink};
    let key = kept_as(id);
    let (shown, room) = buf.split_at_mut_checked(SHOWN_BYTES).ok_or("no room")?;
    if how != b'2'
        && let Some((card, at)) = card
    {
        rp_hal_x51v::cardsink::settle_sd();
        let had = art_lies(card, *at)
            .and_then(|l| rp_today::coverart::get(card, l, SIDE as u16, key, room).ok());
        if had.is_some() && shrink(room, shown) {
            return Ok(SHOWN_BYTES);
        }
    }
    if how == b'0' {
        return Err("no logo kept");
    }
    let made = crate::oslogo::shown(id, how == b'1', now, |laid| {
        if let Some((card, at)) = card {
            rp_hal_x51v::cardsink::settle_sd();
            let kept = art_put(card, *at, (SIDE as u16, key), &mut |from, out| {
                let rest = laid.get(from..).unwrap_or(&[]);
                let n = rest.len().min(out.len());
                out[..n].copy_from_slice(&rest[..n]);
                n
            });
            let _ = rp_logln!(
                RunLog,
                "radio widget: its logo to the card: {}",
                kept.err().unwrap_or("being written")
            );
        }
        shrink(laid, shown)
    });
    match made {
        Ok(None) => {
            buf[0] = b'-';
            Ok(1)
        }
        Ok(Some(true)) => Ok(SHOWN_BYTES),
        _ => Err("no logo to be had"),
    }
}

/// [`card_asked`]'s work (its time counted for R777). Out of line and
/// built for size itself: 376 bytes smaller than inlined into the timer's
/// closure (R901, measured).
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn card_asked_in(
    card: &mut Option<(Card, u32)>,
    info: &mut SongInfo,
    ask: (&[u8], &[u8], usize),
    now: u32,
    out: &mut [u8],
    room: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<usize, &'static str> {
    let (what, words, len) = ask;
    let first = words.split(|&c| c == b' ').next().unwrap_or(&[]);
    let rest = words.get(first.len() + 1..).unwrap_or(&[]);
    let number = core::str::from_utf8(first)
        .ok()
        .and_then(|w| w.parse::<usize>().ok());
    // R763's internet radio: "length", the station's URL as the body
    // (no card needed)
    if what == b"CARDRADIO" {
        let mut url = [0u8; rp_today::stream::URL_MAX];
        let want = number.unwrap_or(len).min(url.len());
        let mut got = 0;
        while got < want {
            let n = body(got, &mut url[got..want]);
            if n == 0 {
                break;
            }
            got += n;
        }
        return sound::with(|p| {
            let m = p.music.as_mut().ok_or("no player")?;
            m.radio(&url[..got]);
            Ok(m.state(out))
        });
    }
    // R1111: Videos' player and its films (the pictures from the card it is
    // on, the rest from memory)
    if matches!(
        what,
        b"CARDFILM" | b"CARDFILMS" | b"CARDFILMPIC" | b"CARDFILMBAR"
    ) || what == b"CARDFILES" && words == b"vid"
    {
        return super::film::asked(card, (what, words), out, body);
    }
    // K12's LegacySync: "length", the words as the body (an address and a
    // song with its playlist are longer than an ask's argument): "open
    // <url>" and "shut" its connection for the library and "ask <words>"
    // (`rp_hublink`'s line without its number), "1" if it went; "state",
    // what plays if that is news; "take <from>", "-" while the answer isn't
    // in, "+", its length (four bytes) and its bytes from there, "!" and
    // why not.
    if what == b"CARDHUB" {
        use crate::osradio as hub;
        let mut words = [0u8; rp_today::stream::URL_MAX + 8];
        let want = number.unwrap_or(0).min(words.len());
        let mut got = 0;
        while got < want {
            let n = body(got, &mut words[got..want]);
            if n == 0 {
                break;
            }
            got += n;
        }
        let words = core::str::from_utf8(&words[..got]).map_err(|_| "not text")?;
        let (verb, rest) = words.split_once(' ').unwrap_or((words, ""));
        let (tag, body) = out.split_first_mut().ok_or("no room")?;
        // R1020, R1046: each ask to whom it belongs, by what it is: the
        // radio's pages (and the open with no address) the X51v's own
        // directory's, always; an answer taken from whoever was asked last;
        // LegacySync's open never cutting a list being read (today-0264: a
        // song's cover opened LegacySync at 72 s and broke the list off)
        static OWN_TAKE: rt::Global<bool> = rt::Global::new(false);
        // R1051: a radio song's cover is the X51v's own finder's, always
        // (LegacySync or not): its take from it too
        static SONG_TAKE: rt::Global<bool> = rt::Global::new(false);
        // R1050: and a station's logo
        static LOGO_TAKE: rt::Global<bool> = rt::Global::new(false);
        let song = match verb {
            "ask" => rest.starts_with("cover song:") || rest.starts_with("cover logo:"),
            "take" => SONG_TAKE.with(|o| *o),
            _ => false,
        };
        if verb == "ask" {
            SONG_TAKE.with(|o| *o = song);
        }
        if song {
            let (t, n) = if verb == "ask" {
                let id = rest.strip_prefix("cover logo:");
                LOGO_TAKE.with(|o| *o = id.is_some());
                let ok = match id {
                    Some(id) => crate::oslogo::ask(id.as_bytes(), u64::from(now)),
                    None => {
                        let words = rest.trim_start_matches("cover song:").as_bytes();
                        crate::ossong::ask(words, u64::from(now))
                    }
                };
                (b'0' + u8::from(ok), 0)
            } else {
                let from = rest.parse().unwrap_or(0);
                let took = if LOGO_TAKE.with(|o| *o) {
                    crate::oslogo::take(from, body)
                } else {
                    crate::ossong::take(from, body)
                };
                match took {
                    None => (b'-', 0),
                    Some(Ok(n)) => (b'+', n),
                    Some(Err(n)) => (b'!', n),
                }
            };
            *tag = t;
            return Ok(1 + n);
        }
        let own = match verb {
            "open" => rest.is_empty(),
            "ask" => rest.starts_with("page r="),
            "take" => OWN_TAKE.with(|o| *o),
            _ => crate::osdir::local(),
        };
        if verb == "ask" {
            OWN_TAKE.with(|o| *o = own);
        }
        if verb == "shut" {
            crate::osdir::shut();
        }
        if own {
            let (t, n) = match verb {
                "open" => {
                    // R1046: Music's LegacySync connection let go: the
                    // directory's read never waits behind it
                    let _ = hub::hub_open(None);
                    crate::osdir::open();
                    (b'1', 0)
                }
                "shut" => (b'1', 0),
                "ask" => {
                    held::station_soon();
                    (b'0' + u8::from(crate::osdir::open_ask(rest)), 0)
                }
                "state" => (b'S', 0),
                "take" => {
                    let card = card.as_mut().map(|(c, s)| (c, *s));
                    match crate::osdir::take(card, u64::from(now), rest.parse().unwrap_or(0), body)
                    {
                        None => (b'-', 0),
                        Some(Ok(n)) => (b'+', n),
                        Some(Err(n)) => (b'!', n),
                    }
                }
                _ => return Err("not an ask"),
            };
            *tag = t;
            return Ok(1 + n);
        }
        if verb == "open"
            && !rest.is_empty()
            && crate::osdir::wants()
            && !crate::osdir::give_way(now)
        {
            // (LegacySync's turn comes once the list is in: Music asks again)
            *tag = b'0';
            return Ok(1);
        }
        let (t, n) = match verb {
            "open" | "shut" => {
                let url = (verb == "open").then_some(rest.as_bytes());
                let ok = (url.is_none() || crate::oswifi::is_on() || hub::is_docked())
                    && hub::hub_open(url).is_ok();
                (b'0' + u8::from(ok), 0)
            }
            "ask" => (b'0' + u8::from(hub::hub_ask(rest)), 0),
            "state" => (b'S', hub::hub_state(body).unwrap_or(0)),
            "take" => match hub::hub_answer(rest.parse().unwrap_or(0), body) {
                None => (b'-', 0),
                Some(Ok(n)) => (b'+', n),
                Some(Err(n)) => (b'!', n),
            },
            _ => return Err("not an ask"),
        };
        *tag = t;
        return Ok(1 + n);
    }
    // R940: how the records stand with LegacySync's PC; "go": now
    if what == b"CARDSYNC" {
        return crate::osradio::sync_asked(words == b"go", out).ok_or("no room");
    }
    // R783's Memory & programs: "0" from the start, "1" on; the card's
    // size and free space (cardfiles::space), then the RAM free and in
    // all (four bytes each). The RAM is said with no card in.
    if what == b"CARDSPACE" {
        static SPACE: rt::Global<rp_today::cardfiles::Space> =
            rt::Global::new(rp_today::cardfiles::Space::NEW);
        let n = rp_today::cardfiles::SPACE_ANSWER;
        let out = out.get_mut(..n + 8).ok_or("no room")?;
        out[..n].fill(0);
        out[n - 1] = 1;
        if let Some((c, start)) = card.as_mut() {
            rp_hal_x51v::cardsink::settle_sd();
            let start = *start;
            SPACE.with(|s| {
                rp_today::cardfiles::space(&mut *c, start, s, number != Some(1), &mut out[..n])
            })?;
        }
        let free = rp_kernel_os::free_frames().0 * 4096;
        out[n..n + 4].copy_from_slice(&(free as u32).to_le_bytes());
        out[n + 4..].copy_from_slice(&(64u32 << 20).to_le_bytes());
        return Ok(n + 8);
    }
    let Some((c, start)) = card.as_mut() else {
        return Err("no card");
    };
    let start = *start;
    match (what, number) {
        (b"CARDFILES", _) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::list(&mut *c, start, words, out)
        }
        // R763's playlists: "n", playlist n's songs (their numbers, a
        // line each); "length name", the body's song numbers kept as
        // `RetroPane/name`; "n", one this OS made taken away.
        (b"CARDPLS", Some(k)) => {
            rp_hal_x51v::cardsink::settle_sd();
            let mut nums = [0u8; rp_today::cardfiles::LIST_MAX];
            let (text, words_out) = out.split_at_mut(64 * 1024);
            let n = rp_today::cardfiles::playlist_songs(&mut *c, start, k, text, &mut nums)?;
            let mut at = 0;
            for &x in &nums[..n] {
                let mut d = [0u8; 3];
                let v = usize::from(x);
                let w = if v >= 100 {
                    3
                } else if v >= 10 {
                    2
                } else {
                    1
                };
                for (i, slot) in d[..w].iter_mut().rev().enumerate() {
                    *slot = b'0' + (v / 10usize.pow(i as u32) % 10) as u8;
                }
                words_out[at..at + w].copy_from_slice(&d[..w]);
                words_out[at + w] = b'\n';
                at += w + 1;
            }
            out.copy_within(64 * 1024..64 * 1024 + at, 0);
            Ok(at)
        }
        (b"CARDPLSSAVE", Some(want)) => {
            let mut songs = [0u8; rp_today::cardfiles::LIST_MAX];
            let want = want.min(songs.len());
            let mut got = 0;
            while got < want {
                let n = body(got, &mut songs[got..want]);
                if n == 0 {
                    break;
                }
                got += n;
            }
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::playlist_save(&mut *c, start, rest, &songs[..got], out).map(|()| 0)
        }
        // R763: "n", song n deleted from the card (asked and
        // confirmed); never the song playing; the queue renumbered
        (b"CARDDEL", Some(k)) => {
            let n = u8::try_from(k).map_err(|_| "no such song")?;
            if sound::with(|p| {
                p.music
                    .as_ref()
                    .is_some_and(|m| m.song.is_some_and(|(_, s)| s == n))
            }) {
                return Err("it is playing: stop it first");
            }
            rp_hal_x51v::cardsink::settle_sd();
            covers_clear();
            rp_today::cardfiles::song_drop(&mut *c, start, k)?;
            sound::with(|p| {
                if let Some(m) = p.music.as_mut() {
                    m.queue.forget(n);
                    if let Some((_, s)) = m.song.as_mut()
                        && *s > n
                    {
                        *s -= 1;
                    }
                }
            });
            *info = None;
            Ok(0)
        }
        // R682: "game offset length", a piece of its picture.
        (b"CARDGAMEPIC", Some(g)) => {
            let mut w = rest.split(|&c| c == b' ').map(|w| {
                core::str::from_utf8(w)
                    .ok()
                    .and_then(|w| w.parse::<usize>().ok())
            });
            let (Some(Some(from)), Some(Some(len))) = (w.next(), w.next()) else {
                return Err("not an ask");
            };
            let game = rp_today::program::GAMES.get(g).ok_or("no such game")?;
            rp_hal_x51v::cardsink::settle_sd();
            let which =
                rp_today::cardfiles::piece_of(&mut *c, start, game.picture, from as u64, len, out)?;
            // (its last frame, not its own picture: a byte more, so the
            // page says only of a game really left)
            if which == 0
                && let Some(more) = out.get_mut(len)
            {
                *more = 1;
                return Ok(len + 1);
            }
            Ok(len)
        }
        // Settings' Remove programs: the games in Ports, a name a line.
        (b"CARDPORTS", _) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::ports(&mut *c, start, out)
        }
        // "0 <name>": a piece of game <name>'s folder taken away; "1" once
        // it is gone, "0" while there is more (Settings asks again), and
        // the entries that went.
        (b"CARDPORTDEL", Some(_)) => {
            rp_hal_x51v::cardsink::settle_sd();
            let (gone, went) = rp_today::cardfiles::port_drop(
                &mut *c,
                start,
                rest,
                rp_today::cardfiles::PORT_DROP_STEP,
            )?;
            // every delete in the card log (R853: a game half deleted
            // once, found only from the card's raw entries)
            let _ = rp_logln!(
                RunLog,
                "settings: game \"{}\" deleting: {went} entries went{}",
                core::str::from_utf8(rest).unwrap_or("?"),
                if gone { ", the whole of it gone" } else { "" }
            );
            // "1" or "0", then how many entries went (one byte: a step is
            // at most PORT_DROP_STEP)
            let o = out.get_mut(..2).ok_or("no room")?;
            o[0] = b'0' + u8::from(gone);
            o[1] = went.min(255) as u8;
            Ok(2)
        }
        (b"CARDPLSDROP", Some(k)) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::playlist_drop(&mut *c, start, k).map(|()| 0)
        }
        // The Music app's library (R756): "from", a page of songs' words.
        (b"CARDLIB", _) => {
            rp_hal_x51v::cardsink::settle_sd();
            if number.unwrap_or(0) == 0 {
                ART_AT.with(|l| *l = None);
            }
            library_page(&mut *c, start, number.unwrap_or(0), out)
        }
        (b"CARDFILE", Some(k)) => {
            // "n kind [offset]".
            let mut w = rest.split(|&c| c == b' ');
            let kind = w.next().unwrap_or(&[]);
            let offset = w
                .next()
                .and_then(|o| core::str::from_utf8(o).ok()?.parse::<u64>().ok())
                .unwrap_or(0);
            rp_hal_x51v::cardsink::settle_sd();
            if kind != b"pic" {
                return rp_today::cardfiles::read(&mut *c, start, kind, k, offset, out);
            }
            picture_piece(offset > 0, out, &mut |out| {
                rp_today::cardfiles::read(&mut *c, start, kind, k, offset, out)
            })
        }
        // The Music app's queue (R756): "start length" and, as the body
        // (`length` bytes), each song's number and its artist's, in the
        // app's order; it plays from `start`.
        (b"CARDQUEUE", Some(first)) => sound::with(|p| match p.music.as_mut() {
            Some(m) => {
                let mut pairs = [[0u8; 2]; rp_today::queue::MAX];
                let want = core::str::from_utf8(rest)
                    .ok()
                    .and_then(|w| w.parse::<usize>().ok())
                    .unwrap_or(len)
                    .min(2 * rp_today::queue::MAX)
                    & !1;
                let mut got = 0;
                while got < want {
                    let flat = pairs.as_flattened_mut();
                    let n = body(got, &mut flat[got..want]);
                    if n == 0 {
                        break;
                    }
                    got += n;
                }
                let first = u8::try_from(first).unwrap_or(0);
                m.queue.set(&pairs[..got / 2], first, now);
                m.stop("changed");
                if let Some(n) = m.queue.current() {
                    m.start(&mut *c, start, n)?;
                }
                Ok(m.state(out))
            }
            None => Err("no player"),
        }),
        // The music page's word to the player (R708).
        (b"CARDPLAY", _) => sound::with(|p| match p.music.as_mut() {
            // Bluetooth's lock only for the word (R779 M1b-3: never across
            // the card reads above and below, the headset's rescue free)
            Some(m) => sound::bt(|bt| music_ask(m, bt, c, start, words, now, out)),
            None => Err("no player"),
        }),
        // The playing song's own words, its cover a piece at a time,
        // and a cover found online kept for its album (R749): "n",
        // "n offset", "length n".
        // and a picture of the card's chosen as the album's cover,
        // copied on the card: "picture song"
        // R1062: "n", the song's synced lyrics (its `.lrc` beside it);
        // "n online": else those found online, looked for if need be (47)
        (b"CARDSONG" | b"CARDCOVER" | b"CARDKEEP" | b"CARDPICK" | b"CARDLYRICS", Some(k)) => {
            song_ask(info, c, start, what, k, rest, out, body)
        }
        // R1067: "side song" or "side xNAME" (16 hex digits of a cover known
        // by a name: a radio song's title; "side pN": picture N of the
        // card's list): its finished picture, else the
        // 8 bytes of its key, by which ("side xKEY") it is then kept, its
        // pixels the body
        (b"CARDART" | b"CARDARTPUT", Some(side)) => {
            art_ask(info, c, start, what == b"CARDARTPUT", side, rest, out, body)
        }
        (b"CARDPACK", _) => {
            // One of the system's own picture files (O3b: Settings'
            // wallpaper tiles, a desktop's icons), by stem; any other
            // stem refused, so no app reads another's file this way
            // (security.md).
            match <[u8; 5]>::try_from(words) {
                Ok(stem) if rp_today::system_pack(&stem) => {
                    rp_hal_x51v::cardsink::settle_sd();
                    let end = rp_today::program::PackRead::new(stem).finish(c, start, out);
                    match pack_len(end, stem, out.len()) {
                        Some(n) => {
                            game_icons(c, start, stem, out, n, room);
                            Ok(n)
                        }
                        // (kept, so said only of a card that was read: R1193)
                        None if end == rp_today::program::PackEnd::Missing => {
                            Err(rp_today::askcache::LACKS)
                        }
                        None => Err("not read"),
                    }
                }
                _ => Err("not a system picture"),
            }
        }
        (b"CARDPUT", _) => {
            // The body a piece at a time from the app, each staged on
            // the card and linked whole at the end
            // (cardfiles::put_from): no file need fit the pool.
            let (scratch, piece) = out.split_at_mut(rp_today::cardfiles::SCRATCH);
            rp_hal_x51v::cardsink::settle_sd();
            covers_clear();
            rp_today::cardfiles::put_from(&mut *c, start, rest, len, scratch, piece, body)
                .map(|()| 0)
        }
        _ => Err("not a card question"),
    }
}

/// The page's asks about a song (R749), out of the loop's own body:
/// A piece of song `k`'s cover, its place known or found (and then known).
fn cover_bytes(
    info: &mut SongInfo,
    card: &mut Card,
    at: u32,
    k: usize,
    offset: u32,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    if let Some(said) = COVERS_AT.with(|p| {
        p.as_deref()
            .and_then(|p| p.piece(&mut *card, k, offset, out))
    }) {
        return said;
    }
    let s = song_of(info, card, at, k)?;
    COVERS_AT.with(|p| p.as_deref_mut().map(|p| p.keep(k, s)));
    rp_today::cardfiles::cover_piece(&mut *card, at, s, offset, out)
}

/// R1067: a cover's finished picture read from the card's kept ones
/// ([`rp_today::coverart`]), or kept there. Where the file lies is
/// remembered for reads (its list names the cover by its own bytes, so
/// another card's answers "not kept yet"); a write finds it on this card
/// again.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
fn art_ask(
    info: &mut SongInfo,
    card: &mut Card,
    at: u32,
    keep: bool,
    side: usize,
    which: &[u8],
    out: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<usize, &'static str> {
    use rp_today::coverart as art;
    let side = u16::try_from(side).map_err(|_| "not a size kept")?;
    rp_hal_x51v::cardsink::settle_sd();
    if keep {
        let key = which
            .split_first()
            .and_then(|(_, k)| art::key_from(k))
            .ok_or("no such cover")?;
        return art_put(card, at, (side, key), body).map(|()| 0);
    }
    let mut song = None;
    let key = match which.split_first() {
        Some((b'x', name)) if name.len() == 16 => art::key_named(name),
        // (a photo of the card's list, by its own bytes as a cover is)
        Some((b'p', n)) => {
            let n = core::str::from_utf8(n).ok().and_then(|n| n.parse().ok());
            let n = n.ok_or("no such picture")?;
            art::key_of(&mut |o, b| {
                rp_today::cardfiles::read(&mut *card, at, b"pic", n, o.into(), b)
            })?
        }
        _ => {
            let k = core::str::from_utf8(which)
                .ok()
                .and_then(|w| w.parse::<usize>().ok())
                .ok_or("no such song")?;
            song = Some(k);
            art::key_of(&mut |o, b| cover_bytes(info, card, at, k, o, b))?
        }
    };
    let lies = art_lies(card, at);
    let had = |card: &mut Card, key, out: &mut [u8]| art::get(card, lies?, side, key, out).ok();
    if let Some(n) = had(card, key, out) {
        return Ok(n);
    }
    // (a big one in the song itself, at a size not made yet: its small copy
    // is its cover once it has one, and the card's list knows the big one)
    let mut small = key;
    if let Some(k) = song
        && COVERS_AT.with(|p| p.as_deref_mut().is_some_and(|p| p.big_forgotten(k)))
    {
        small = art::key_of(&mut |o, b| cover_bytes(info, card, at, k, o, b))?;
        if small != key
            && let Some(n) = had(card, small, out)
        {
            // (kept by the big one's key too, once: the next start's first
            // look finds it, no song opened and no folder walked)
            let kept = art::also(&mut *card, at, side, key, out);
            let _ = rp_logln!(
                RunLog,
                "card files: song {}'s kept cover known by its big one too: {} (R1109)",
                song.unwrap_or(0),
                match kept {
                    Ok(true) => "yes",
                    Ok(false) => "already",
                    Err(e) => e,
                }
            );
            return Ok(n);
        }
    }
    // (then both keys: kept by each, the next start finds it by the big one)
    let said = out.get_mut(..16).ok_or("no room")?;
    said[..8].copy_from_slice(&small.to_le_bytes());
    said[8..].copy_from_slice(&key.to_le_bytes());
    Ok(if small == key { 8 } else { 16 })
}

/// R1120: the finished cover being kept: the room its pixels wait in
/// (62 KB of the RAM pool, [`covers_in_pool`]), and how far it is.
static KEEP: rt::Global<(
    Option<&'static mut [u8]>,
    Option<rp_today::coverart::Keeping>,
)> = rt::Global::new((None, None));

/// The finished picture kept for `key` at `side`, into `out`: its bytes, 0
/// if it is known that there is none; `None`: not kept.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn kept_picture(
    card: &mut Card,
    at: u32,
    side: u16,
    key: u64,
    out: &mut [u8],
) -> Option<usize> {
    rp_hal_x51v::cardsink::settle_sd();
    let lies = art_lies(card, at)?;
    rp_today::coverart::get(card, lies, side, key, out).ok()
}

/// `pic` kept for `key` at `side`, a piece a pass; `None`: that there is
/// none.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn keep_picture(card: &mut Card, at: u32, side: u16, key: u64, pic: Option<&[u8]>) {
    rp_hal_x51v::cardsink::settle_sd();
    let r = match pic {
        Some(pic) => art_put(card, at, (side, key), &mut |from, to| {
            let from = pic.get(from..).unwrap_or(&[]);
            let n = from.len().min(to.len());
            to[..n].copy_from_slice(&from[..n]);
            n
        }),
        None => art_lies(card, at).map_or(Ok(()), |l| rp_today::coverart::none(card, l, side, key)),
    };
    if let Err(why) = r {
        let _ = rp_logln!(RunLog, "card files: a picture {side} px not kept: {why}");
    }
}

/// A finished picture's bytes taken from `body` into the room, to be written
/// a piece a pass ([`art_keep_pass`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn art_put(
    card: &mut Card,
    at: u32,
    (side, key): (u16, u64),
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<(), &'static str> {
    // (one still being written is finished first)
    art_keep(card, usize::MAX);
    let Some(room) = KEEP.with(|k| k.0.take()) else {
        return Err("no room");
    };
    let lies = ART_AT.with(|l| *l).flatten();
    let job = rp_today::coverart::Keeping::begin(&mut *card, at, lies, (side, key), room, body);
    if lies.is_none() {
        // (made just now, perhaps)
        ART_AT.with(|l| *l = None);
    }
    KEEP.with(|k| *k = (Some(room), job.ok().flatten()));
    job.map(|_| ())
}

/// The cover being kept written on: `most` bytes, or all of it
/// (`usize::MAX`). Nothing to do costs a look.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn art_keep(card: &mut Card, most: usize) {
    let Some((room, mut job)) = KEEP.with(|k| {
        let job = k.1.take()?;
        Some((k.0.take()?, job))
    }) else {
        return;
    };
    rp_hal_x51v::cardsink::settle_sd();
    let t = rt::ticks();
    let left = loop {
        match job.step(&mut *card, room, most) {
            Ok(false) if most == usize::MAX => {}
            Ok(false) => break Some(job),
            Ok(true) => break None,
            Err(why) => {
                let _ = rp_logln!(RunLog, "card files: a cover not kept: {why} (R1120)");
                break None;
            }
        }
    };
    KEEP.with(|k| *k = (Some(room), left));
    super::slow_piece("a cover being kept", t);
}

/// A piece of the cover being kept, in a pass with time for it (R1120):
/// 4 KB at most every 30 ms, the hero's frames between.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn art_keep_pass(card: &mut Option<(Card, u32)>, now_ms: u64) {
    static LAST: rt::Global<u64> = rt::Global::new(0);
    if !KEEP.with(|k| k.1.is_some()) || now_ms.wrapping_sub(LAST.with(|l| *l)) < 30 {
        return;
    }
    LAST.with(|l| *l = now_ms);
    if let Some((c, _)) = card {
        art_keep(c, 4096);
    }
}

/// Every size a cover is shown at is a size kept (Songs' was changed to 42
/// px alone, and none of its covers was kept: kit 22.1).
const _: () = {
    use rp_app::kit;
    let shown = [
        kit::MUSIC_SLEEVE,
        kit::MUSIC_ALBUM,
        kit::MUSIC_CARD,
        kit::MUSIC_ROW,
        kit::MUSIC_SONG,
        kit::PHOTO.0,
    ];
    let mut i = 0;
    while i < shown.len() {
        assert!(rp_today::coverart::SIDES[i] == shown[i]);
        i += 1;
    }
};

/// Where the kept covers' file lies on the card, once looked for (`Some`;
/// inside, that there is none: a miss is kept too, R1109): looked for again
/// as the card's list is (another card, or one back from the PC).
static ART_AT: rt::Global<Option<Option<u32>>> = rt::Global::new(None);

/// [`ART_AT`], looked for the first time it is needed.
#[inline(never)]
fn art_lies(card: &mut Card, at: u32) -> Option<u32> {
    ART_AT.with(|l| *l).unwrap_or_else(|| {
        let l = rp_today::coverart::find(&mut *card, at);
        ART_AT.with(|s| *s = Some(l));
        l
    })
}

/// [`ART_AT`] found while the OS stands still, before Music asks (R1109:
/// its first cover waited 112 ms for it on the X51v, today-0277).
pub(super) fn covers_found(card: &mut Option<(Card, u32)>) {
    if let Some((c, at)) = card {
        rp_hal_x51v::cardsink::settle_sd();
        let t0 = rt::ticks();
        let found = art_lies(c, *at).is_some();
        let _ = rp_logln!(
            RunLog,
            "card files: the kept covers looked for ahead, there {found}, in {} us",
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
    }
}

/// `CARDSONG n` (its words), `CARDCOVER n offset` (a piece of its
/// cover), `CARDKEEP length n` (a found cover kept for its album, its
/// bytes from the page through `body`). `k` is the ask's first number,
/// `rest` what follows it.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn song_ask(
    info: &mut SongInfo,
    card: &mut Card,
    at: u32,
    what: &[u8],
    k: usize,
    rest: &[u8],
    out: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<usize, &'static str> {
    let second = core::str::from_utf8(rest)
        .ok()
        .and_then(|o| o.parse::<u32>().ok());
    match what {
        b"CARDSONG" => song_of(info, card, at, k).map(|s| s.lines(out)),
        b"CARDLYRICS" => {
            rp_hal_x51v::cardsink::settle_sd();
            let s = song_of(info, card, at, k)?;
            // (its length is the player's, once it plays)
            let secs = sound::with(|p| {
                let m = p.music.as_ref()?;
                let ours = m.song.as_ref().is_some_and(|s| usize::from(s.1) == k);
                ours.then(|| m.player.secs())
            });
            let who = (s.tags.artist.get(), s.tags.title.get(), secs.unwrap_or(0));
            if crate::oslyrics::looking(who.0, who.1, who.2) {
                return Err("looking");
            }
            let room = out.len().min(rp_today::cardfiles::LYRICS_MAX);
            let out = &mut out[..room];
            // the user's own file first, whatever is found online (47)
            match rp_today::cardfiles::lyrics(&mut *card, at, &s.file, &s.tags, out)? {
                0 if rest == b"online" => crate::oslyrics::wanted(card, at, who, out),
                n => Ok(n),
            }
        }
        b"CARDCOVER" => {
            rp_hal_x51v::cardsink::settle_sd();
            let offset = second.unwrap_or(0);
            picture_piece(offset > 0, out, &mut |out| {
                cover_bytes(info, card, at, k, offset, out)
            })
        }
        _ => {
            let n = second.ok_or("no such song")? as usize;
            let (scratch, piece) = out.split_at_mut(rp_today::cardfiles::SCRATCH);
            rp_hal_x51v::cardsink::settle_sd();
            let song = *song_of(info, card, at, n)?;
            // The album has a cover now (or the try failed): the song
            // is found again when next asked about.
            // (R1067: its album's alone. Every place known was forgotten
            // here, and today-0270 shows the next five covers found all
            // over again, 23 to 83 ms each.)
            *info = None;
            if what == b"CARDPICK" {
                // (chosen by hand: over its songs' own covers too)
                covers_clear();
                rp_today::cardfiles::keep_cover_from(&mut *card, at, &song, k, scratch, piece)?;
                // (a big cover of its songs' own may still name the picture
                // it had: R1109)
                KEEP.with(|k| k.1 = None);
                return rp_today::coverart::forget(&mut *card, at).map(|()| 0);
            }
            COVERS_AT.with(|p| p.as_deref_mut().map(|p| p.album_changed(n)));
            rp_today::cardfiles::keep_cover(&mut *card, at, &song, k, scratch, piece, body)
                .map(|()| 0)
        }
    }
}

/// Whether a battery reading is one a running X51v's battery can give
/// (R750); one that is not is said once in the log.
#[inline(never)]
pub(super) fn batt_real(r: crate::osbatt::Reading, said: &mut bool) -> bool {
    let real = r.plausible();
    if !real && !*said {
        *said = true;
        let _ = rp_logln!(
            RunLog,
            "battery: a reading of {} mV is not a battery's: passed by",
            r.mv
        );
    }
    real
}

/// R763: a program button's music job (Settings' Buttons) given to the
/// player, out of the loop's own body (R749: its reach).
#[inline(never)]
#[optimize(size)]
pub(super) fn music_button(
    w: &[u8],
    music: &mut Option<Music>,
    card: &mut Option<(Card, u32)>,
    bt: Option<&mut Bt>,
    now: u32,
) {
    let (Some(m), Some((c, start))) = (music.as_mut(), card.as_mut()) else {
        return;
    };
    let mut answer = [0u8; 1024];
    pressed(now);
    let said = music_ask(m, bt, c, *start, w, now, &mut answer);
    let _ = rp_logln!(
        RunLog,
        "music: a button's {} -> {}",
        core::str::from_utf8(w).unwrap_or("?"),
        if said.is_ok() { "done" } else { "refused" }
    );
}

/// The headset's own buttons (AVRCP's pass-through: the A50's play,
/// pause, next and previous; Windows Mobile 5's Widcomm sent them to
/// Windows Media Player alone): the player's words for them, as a
/// program button's. Play and Pause follow the player's own state, so a
/// Play while it plays (a headset that lost count) changes nothing; the
/// volume keys of a headset that keeps no volume of its own step the
/// OS's.
#[inline(never)]
#[optimize(size)]
pub(super) fn headset_word(
    bt: Option<&mut Bt>,
    music: &mut Option<Music>,
    now: u32,
) -> Option<&'static [u8]> {
    use rp_bt::avrcp::Act;
    let bt = bt?;
    let key = bt.svc.headset_key()?;
    // its buttons turned off under it in Wireless: left alone
    let off = bt
        .svc
        .headset_addr()
        .and_then(|a| bt.svc.host.bonds.get(&a))
        .map_or(0, |b| b.off);
    if off & rp_bt::bonds::BUTTONS_OFF != 0 {
        let _ = rp_logln!(
            RunLog,
            "music: the headset's {key:?} left alone: its buttons are off"
        );
        return None;
    }
    let m = music.as_mut()?;
    let w: Option<&'static [u8]> = match rp_bt::avrcp::act(key, m.song.is_some(), m.paused) {
        Act::Toggle => Some(b"pause"),
        Act::Next => Some(b"next"),
        Act::Back => Some(b"back"),
        Act::Volume(by) => {
            m.volume = m.volume.saturating_add_signed(i32::from(by)).min(100);
            None
        }
        Act::Nothing => None,
    };
    let _ = rp_logln!(
        RunLog,
        "music: the headset's {key:?} at {now} ms -> {}",
        w.map_or("nothing to do", |w| core::str::from_utf8(w).unwrap_or("?"))
    );
    w
}

/// The page's word to the player (`CARDPLAY`), answered by the player
/// ([`rp_player::engine::ask`]); a pause or a stop rests the headset's
/// link.
#[allow(clippy::too_many_arguments)]
pub(super) fn music_ask(
    m: &mut Music,
    bt: Option<&mut Bt>,
    card: &mut Card,
    at: u32,
    words: &[u8],
    now: u32,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let (n, rest) = rp_player::engine::ask(m, card, at, words, now, out)?;
    if rest {
        QUIET_FROM.with(|q| *q = Some((PRESSED_MS.with(|p| *p), now)));
    }
    if let (true, Some(b)) = (rest, bt) {
        // (R1049: the headset's stream held on its next pass, not
        // [`HS_PAUSE_MS`] on: what it had been sent played on meanwhile)
        b.hs_idle = Some(now.wrapping_sub(HS_PAUSE_MS + 1));
        b.svc.music_rest();
    }
    Ok(n)
}

/// When the last key or tap for the player was let go (ms).
static PRESSED_MS: rt::Global<u32> = rt::Global::new(0);
/// A pause or a stop acted on and not yet heard: the last touch before it,
/// and when it was asked (ms). The two apart: a station tuned stops the one
/// before it as the dial settles, 700 ms after the touch, and today-0274
/// read as pauses that slow.
static QUIET_FROM: rt::Global<Option<(u32, u32)>> = rt::Global::new(None);

/// A word for the player, asked for by the key or the tap of `ms`.
pub(super) fn pressed(ms: u32) {
    PRESSED_MS.with(|p| *p = ms);
}

/// R1049: `road` silent now after a pause or a stop: how long after its
/// press, once a press.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn silent(road: &str) {
    if let Some((at, asked)) = QUIET_FROM.with(Option::take) {
        let now = music_ms();
        let _ = rp_logln!(
            RunLog,
            "music: the {road} silent {} ms after it was asked, {} ms after the last touch, at {now} ms (R1049)",
            now.wrapping_sub(asked),
            now.wrapping_sub(at)
        );
    }
}

/// The loop's sleep until `until` (ticks) with the card lent to
/// storage's worker (R779 M2), out of the loop's body (R749: its code
/// at the reach of its literals).
#[inline(never)]
pub(super) fn sleep_lent(
    card: &'static mut crate::storage::Slot,
    ahead: Option<crate::storage::Ahead>,
    until: u32,
) -> (
    &'static mut crate::storage::Slot,
    Option<crate::storage::Ahead>,
) {
    let back = crate::storage::lent(card, ahead, until, || cost::sleep_until(until));
    // O5 P6: the loop's unit of work ends at its sleep: its hosts closed
    rp_hal_pxa27x::hosts::close();
    hosts_said();
    back
}

/// O5 P6a: each thread's first opening of each driver host, named once
/// (the thread, the place in the code, what it touched): the table of
/// grants the next step enforces (R847).
#[inline(never)]
fn hosts_said() {
    let more = rp_hal_pxa27x::hosts::new_strays(&mut |r| {
        let name = rp_hal_pxa27x::hosts::ALL
            .get(usize::from(r.host))
            .map_or("?", |h| h.name());
        // (thread 255: an interrupt handler)
        let _ = rp_logln!(
            RunLog,
            "hosts: thread {} opened the {name} host, first at pc {:#010x}, address {:#010x}",
            r.who,
            r.pc,
            r.addr
        );
    });
    // P6b: each thread's grants, once (R847: which thread is which)
    if !HOSTS_GRANTS_SAID.with(|s| core::mem::replace(s, true)) {
        for who in 0..rp_hal_pxa27x::hosts::GRANTED_THREADS {
            let g = rp_hal_pxa27x::hosts::grants_of(who);
            if g != rp_hal_pxa27x::hosts::ALL_HOSTS {
                let _ = rp_logln!(RunLog, "hosts: thread {who} granted {g:#04x}");
            }
        }
    }
    // a touch outside its thread's grants, said as the count reaches the
    // 1st, 2nd, 4th, 8th ... (os-0044's replay: one said a touch filled
    // the run log); passed between two looks counts too (three touches
    // in one burst said none, 2026-12-22)
    if let (n, Some((who, pc, addr, h))) = rp_kernel_os::hosts_outside()
        && let was = HOSTS_OUTSIDE.with(|s| core::mem::replace(s, n))
        && n != was
        && (was == 0 || n.ilog2() > was.ilog2())
    {
        let _ = rp_logln!(
            RunLog,
            "hosts: OUTSIDE its grants: thread {who} (granted {:#04x}) touched the {} host at pc {pc:#010x}, address {addr:#010x} ({n} so far)",
            rp_hal_pxa27x::hosts::grants_of(usize::from(who)),
            h.name()
        );
    }
    // P6b restarted (R847): a helper's unit of work a fault ended, the
    // OS running on; said at the 1st, 2nd, 4th ...
    for (k, (unit, ended)) in [
        ("the storage worker's piece", crate::storage::faulted()),
        ("the pen thread's sample", super::pen::faulted()),
        ("the sound thread's wake", sound::faulted()),
        ("the secure connection", crate::ostls::faulted()),
        ("the film's turn", super::film::faulted()),
        ("the radio thread's look", crate::oswifi::faulted()),
    ]
    .into_iter()
    .enumerate()
    {
        if let (n, Some((kind, pc))) = ended
            && HOSTS_ENDED.with(|s| core::mem::replace(&mut s[k], n)) != n
            && n.is_power_of_two()
        {
            let _ = rp_logln!(
                RunLog,
                "hosts: {unit} ended by a fault ({kind:?} at pc {pc:#010x}), its device handed back, the OS running on ({n} so far)"
            );
        }
    }
    if more > 0 {
        HOSTS_MORE.with(|m| {
            if *m != more {
                *m = more;
                let _ = rp_logln!(RunLog, "hosts: {more} openings past the table");
            }
        });
    }
}

static HOSTS_MORE: rt::Global<u32> = rt::Global::new(0);
static HOSTS_OUTSIDE: rt::Global<u32> = rt::Global::new(0);
static HOSTS_ENDED: rt::Global<[u32; 6]> = rt::Global::new([0; 6]);
/// The wall check's one touch outside the storage worker's grants made.
static WALL_STRAY: rt::Global<bool> = rt::Global::new(false);
static HOSTS_GRANTS_SAID: rt::Global<bool> = rt::Global::new(false);

/// The wall check's card left mid-read (R847): the first two sectors read
/// and summed, a multi-block read of them begun and its piece ended by a
/// fault before it is stopped (the card still sending), then the same two
/// read again: the driver must find the card so, stop it and read the same
/// bytes. Reads only.
#[cold]
#[inline(never)]
fn wall_card(slot: &mut crate::storage::Slot) {
    use rp_drv_sdcard::{Command, Response, SdHost};
    use rp_hal_api::BlockDevice;
    static STEP: rt::Global<(u8, u32)> = rt::Global::new((0, 0));
    static SECTORS: rt::Global<[u8; 1024]> = rt::Global::new([0; 1024]);
    let Some((super::Card::Sd(c), _)) = slot.as_mut() else {
        return;
    };
    let mut read = || {
        SECTORS.with(|b| {
            b.fill(0);
            let ok = c.read_blocks(0, b).is_ok();
            let sum = b
                .iter()
                .fold(1u32, |s, &x| s.wrapping_mul(16_777_619) ^ u32::from(x));
            ok.then_some(sum)
        })
    };
    match STEP.with(|s| *s) {
        (0, _) => {
            let Some(sum) = read() else {
                return;
            };
            STEP.with(|s| *s = (1, sum));
            let _ = c.host_mut().command(Command::new(18, 0, Response::R1));
            let _ = core::hint::black_box(rt::fault_probe(core::hint::black_box(0x1000)));
        }
        (1, was) => {
            let got = read();
            STEP.with(|s| s.0 = 2);
            let _ = rp_logln!(
                RunLog,
                "hosts: the card left mid-read by a fault, read again: {}",
                match got {
                    Some(s) if s == was => "the same bytes",
                    Some(_) => "OTHER BYTES",
                    None => "NOT READ",
                }
            );
        }
        _ => {}
    }
}

/// R779 M2: storage's job in the loop's sleeps: a program's file pressed
/// (M3b) first, a piece sized to the time left, then the song read ahead
/// by one bounded piece; whether more is wanted.
pub(super) fn storage_job(
    slot: &mut crate::storage::Slot,
    ahead: &mut Option<crate::storage::Ahead>,
    left: u32,
) -> bool {
    // R847's check (the wall check's build, hosts strict): the worker's
    // first piece reads the LCD controller's first register, the display
    // host's, outside its grants: refused, the piece ended by its guard,
    // the card handed back, the OS running on (`emu-today-wall` checks)
    if super::WALL_TEST && !WALL_STRAY.with(|w| core::mem::replace(w, true)) {
        // (with the player's parts held, as a song's read ahead holds them:
        // both must be free after, or the loop waits for them for ever)
        sound::with(|_| rp_hal_pxa27x::hosts::touch(0x4400_0000));
    }
    if super::WALL_TEST {
        wall_card(slot);
    }
    // K9 (os-0037 on the X51v): a read started while the card still
    // programs the last card log sector (R795) waits out that programming
    // first, up to ~10 ms: a program piece estimated at ~1 ms held the
    // loop 4-7 ms past its wake, every time. The card busy: the sleep
    // given back (polled, never waited), the read in the next.
    // (M4's sound test: what each lend with a program's read found)
    let wanted = ahead.as_ref().is_some_and(|a| a.coming.wants());
    if wanted {
        AHEAD_SEEN.with(|s| {
            s[0] = s[0].wrapping_add(1);
            s[3] = s[3].max(left / 13 * 4);
        });
    }
    if let Some((c, _)) = slot.as_mut()
        && !c.log_ready()
    {
        log_why(1);
        if wanted {
            AHEAD_SEEN.with(|s| s[1] = s[1].wrapping_add(1));
        }
        return false;
    }
    if wanted
        && !ahead
            .as_ref()
            .is_some_and(|a| a.coming.file().fits(left, FIND_COST.with(|f| *f)))
    {
        AHEAD_SEEN.with(|s| s[2] = s[2].wrapping_add(1));
    }
    let pressed = wanted;
    // a quarter of the log's ring waiting: its sector goes before the
    // song's next piece, unless the song would run dry
    if !pressed
        && rp_hal_x51v::cardsink::pressed()
        && !sound::with(|p| {
            p.music
                .as_ref()
                .is_some_and(|m| m.song.is_some() && m.cache.urgent(m.cache.capacity() / 2))
        })
    {
        crate::storage::PIECE.with(|p| p.0 = 3);
        if cardlog_job(slot, left) {
            return true;
        }
    }
    // a piece that doesn't fit the time left waits for a longer sleep;
    // the song's smaller pieces may fit it meanwhile
    if let Some(a) = ahead.as_mut()
        && a.coming.wants()
        && a.coming.file().fits(left, FIND_COST.with(|f| *f))
        && let Some((c, start)) = slot.as_mut()
    {
        crate::storage::PIECE.with(|p| p.0 = 1);
        pack_ahead_piece(a, c, *start, left);
        return true;
    }
    crate::storage::PIECE.with(|p| p.0 = 2);
    if song_job(slot, left) {
        return true;
    }
    // the card log waits while a pressed program's file is wanted: a
    // sector sent now keeps the card programming into the next sleep,
    // the program's read's (the log is never waited on; the press's
    // file is, at the release)
    if pressed {
        return false;
    }
    crate::storage::PIECE.with(|p| p.0 = 3);
    cardlog_job(slot, left)
}

/// K9: where each program's file lies on the card (`find_runs`), in
/// `PROGRAMS`' order: `None` not looked yet, `Some(None)` looked and not
/// one run. Found once a session, at the start (the shell keeps the card it started
/// with; packs move only when the card is staged, the OS off).
pub(super) static AHEAD_SEEN: rt::Global<[u32; 4]> = rt::Global::new([0; 4]);
/// (M4's sound test) the loop's wait at the last pass a read waited
pub(super) static WAIT_SEEN: rt::Global<u32> = rt::Global::new(0);
/// (M4's sound test) the passes a read waited, by the engine's job (0
/// idle), and [9] those whose wait was over 1 ms
pub(super) static WAIT_JOBS: rt::Global<[u32; 10]> = rt::Global::new([0; 10]);

static PLACES: rt::Global<[Option<Option<(u32, u64)>>; rp_today::program::PROGRAMS.len()]> =
    rt::Global::new([None; rp_today::program::PROGRAMS.len()]);

/// The places on the card kept here forgotten (the card was out of its
/// slot, R1168): the programs' files and the songs' covers.
pub(super) fn places_gone() {
    PLACES.with(|p| p.fill(None));
    rooms::press_gone();
    covers_clear();
}

/// Program `ni`'s file to read, from its place if found (every piece one
/// read straight off the card, the first too: a press's read-ahead fits
/// the pen's 4 ms sleeps).
pub(super) fn pack_read(ni: usize, stem: [u8; 5]) -> rp_today::program::PackRead {
    let run = PLACES.with(|p| p.get(ni).copied().flatten().flatten());
    rp_today::program::PackRead::known(stem, run)
}

/// What the run log says of program `ni`'s place (K9).
pub(super) fn place_said(ni: usize) -> &'static str {
    match PLACES.with(|p| p.get(ni).copied().flatten()) {
        None => "not looked for yet",
        Some(None) => "not one run (or not on the card)",
        Some(Some(_)) => "known: read straight off the card",
    }
}

/// Every program's place, found at the shell's start (`find_runs`, one
/// mount): how many were one run.
pub(super) fn find_places(card: &mut Card, start: u32) -> usize {
    rp_hal_x51v::cardsink::settle_sd();
    let found = rp_today::program::find_runs(card, start);
    PLACES.with(|p| {
        for (slot, run) in p.iter_mut().zip(found) {
            *slot = Some(run);
        }
    });
    found.iter().flatten().count()
}

/// R563 (kit os-0032: 563 KB of the session dropped, the card log paused
/// from the OS's start to its end): the card log written by the card's
/// owner, the OS, a few sectors a sleep after the song's and the
/// programs' reads (they're waited on; the log isn't); whether more is
/// left.
fn cardlog_job(slot: &mut crate::storage::Slot, left: u32) -> bool {
    // (at rest the lines wait together: a write raises the voltage, R659)
    if !rp_hal_x51v::cardsink::behind() || rp_hal_x51v::cardsink::gathers() {
        return false;
    }
    // Locked, or another card in the slot: the lines wait. One write tried
    // and refused gave the card up for the run, its tab opened again or not.
    if slot.as_ref().is_some_and(|(c, _)| c.no_log()) {
        return false;
    }
    log_why(0);
    // An app is reading a cover: a sector sent in each sleep kept the card
    // programming into the next piece's read (5 ms a piece without, 20 to
    // 35 with, today-0137), and each piece said made the next sector.
    if COVER_AT.with(|t| t.is_some_and(|t| rt::ticks().wrapping_sub(t) < 60 * 3250))
        && !rp_hal_x51v::cardsink::pressed()
    {
        log_why(2);
        return false;
    }
    let Some((c, _)) = slot.as_mut() else {
        log_why(3);
        return false;
    };
    struct Owner<'a>(&'a mut Card);
    impl rp_hal_x51v::cardsink::LoaderCards for Owner<'_> {
        fn write(&mut self, unit: usize, lba: u32, sector: &[u8; 512]) -> bool {
            let mine = match self.0 {
                Card::Sd(_) => rp_hal_x51v::cardlog::SD,
                Card::Cf(_) => rp_hal_x51v::cardlog::CF,
            };
            // R795: sent, its programming polled before the next piece
            unit == mine && self.0.send_log(lba, sector)
        }
    }
    let unit = match c {
        Card::Sd(_) => rp_hal_x51v::cardlog::SD,
        Card::Cf(_) => rp_hal_x51v::cardlog::CF,
    };
    // only where what a sector took lately fits (`log_fits`; os-0035: at a
    // fixed 4 ms, 49 writes ran 14 ms past the loop's wake on average)
    // R795 (M2): the card still programming the last sector: the sleep
    // given back, never waited in (os-0035's fifth motion run: every one
    // of the loop's storage waits was this wait); one sector a piece, each
    // sent and left to program
    if !c.log_ready() {
        return false;
    }
    // a quarter of the log waits and nothing moves: in any sleep (the loop
    // napped a millisecond at a time for minutes on end, 47 KB lost,
    // today-0139; a sector's 4 ms past its wake show on no still screen)
    let still = LOG_STILL.with(|s| *s);
    // Something moving (a finger, an animation, a frame due) and little
    // waiting: the log holds (today-0208: one sector's write ran 14 ms past
    // the loop's wake mid-drag, the SD card's own slow moments, which no
    // estimate sees). Held at most 8 KB, a few seconds of lines, so a crash
    // still finds nearly all of the run on the card (R951).
    let hold = !still && rp_hal_x51v::cardsink::waiting() < 8 * 1024;
    let now_or_lost = still && rp_hal_x51v::cardsink::pressed();
    if hold || !now_or_lost && !rp_today::program::log_fits(left, LOG_COST.with(|c| *c)) {
        log_why(4);
        // (a hold says nothing of the sleep's length: the cost kept)
        if !hold {
            LOG_COST.with(|c| *c = rp_today::program::log_cost_waited(*c));
        }
        return false;
    }
    rp_hal_x51v::cardsink::settle_sd();
    let t0 = rt::ticks();
    rp_hal_x51v::cardsink::sync_owned(&mut Owner(c), 1 << unit, 1);
    let per = rt::ticks().wrapping_sub(t0);
    log_why(5);
    LOG_COST.with(|c| *c = rp_today::program::log_cost(*c, per));
    rp_hal_x51v::cardsink::behind()
}

/// What became of the card log's turns since the last said (today-0139: it
/// stood still from 64 KB on): a turn taken, the card still programming, a
/// cover being read, no card, a sleep too short, a sector sent.
static LOG_WHY: rt::Global<[u32; 6]> = rt::Global::new([0; 6]);

/// Nothing on the screen moves and no finger is down, as the loop lends the
/// card: the card log may then run past its wake.
pub(super) static LOG_STILL: rt::Global<bool> = rt::Global::new(false);

/// The loop's naps of a millisecond or less, by what asked for them (replays
/// only): a sample waiting, a frame shown or a fade, the network, the radar,
/// the engine, an animation, a list's cold rows, the replay's own pause, a
/// backdrop owed, the radio's set-up, anything else.
pub(super) static NAPS: rt::Global<[u32; 11]> = rt::Global::new([0; 11]);

fn log_why(k: usize) {
    LOG_WHY.with(|w| w[k] = w[k].wrapping_add(1));
}

/// [`LOG_WHY`] said (an app's start, replays only), and the cost kept.
pub(super) fn log_why_say() {
    if !REPLAY {
        return;
    }
    let w = LOG_WHY.with(core::mem::take);
    let _ = rp_logln!(
        RunLog,
        "card log: {} turns, {} the card programming, {} a cover read, {} no card, {} too short, {} sent; a sector costs {} us; {} bytes wait",
        w[0],
        w[1],
        w[2],
        w[3],
        w[4],
        w[5],
        LOG_COST.with(|c| *c) / 13 * 4,
        rp_hal_x51v::cardsink::waiting()
    );
    let _ = rp_logln!(
        RunLog,
        "naps of 1 ms (sample, shown, net, radar, engine, anim, cold, replay, backdrop, radio, else): {:?}",
        NAPS.with(core::mem::take)
    );
}

/// When an app's cover was last read from (ticks), for the card log.
pub(super) static COVER_AT: rt::Global<Option<u32>> = rt::Global::new(None);

/// What one card log sector's write took lately (ticks): 4 ms to start
/// (`log_cost`: up at once, down slowly).
static LOG_COST: rt::Global<u32> = rt::Global::new(4 * 3250);

/// The card's read rate lately (bytes per 1,000 ticks), program packs and
/// songs alike since both read straight off the card in one command a
/// piece (K9): 1.6 MB/s to start (os-0030: a 252 KB pack in 150-160 ms).
static PACK_RATE: rt::Global<u32> = rt::Global::new(490);

/// What a pack piece through the mount and the lookup took lately
/// (ticks): 8 ms to start, then halfway to each one measured (os-0035 on
/// the X51v: 27 ms for a first piece).
static FIND_COST: rt::Global<u32> = rt::Global::new(8 * 3250);

/// M3b: one piece of the pressed program's file, as much as half the time
/// left reads at the rate measured (the rest for the mount, the lookup and
/// a slow sector), 1 KB to 64 KB: a pen sampled every 5 ms leaves ~4 ms a
/// sleep, a still screen far more.
fn pack_ahead_piece(a: &mut crate::storage::Ahead, c: &mut Card, start: u32, left: u32) {
    let rate = PACK_RATE.with(|r| *r);
    let bytes =
        ((u64::from(left / 2) * u64::from(rate) / 1000) as usize).clamp(1024, 64 * 1024) & !511;
    rp_hal_x51v::cardsink::settle_sd();
    let file = a.coming.file();
    let (t0, before, found) = (rt::ticks(), file.read(), !file.direct());
    let first = before == 0;
    if let Some(n) = a.coming.program() {
        a.coming.step(
            (c, start),
            &mut a.buf[..bytes],
            rp_kernel_os::room_at(n) as u32,
            &mut rooms::Pressed(n),
        );
    }
    let (took, got) = (
        rt::ticks().wrapping_sub(t0).max(1),
        a.coming.file().read() - before,
    );
    // a piece through the mount and the lookup measures what the next such
    // needs (its own read included, so an upper bound)
    if found {
        FIND_COST.with(|f| *f = (*f + took) / 2);
    }
    // a full piece measures the rate (a part's short end says less, and
    // the first makes the program's memory too)
    if got == bytes && !first {
        let now = (got as u64 * 1000 / u64::from(took)) as u32;
        PACK_RATE.with(|r| *r = (*r * 3 + now) / 4);
    }
}

/// R779 M2: the song read ahead by one bounded piece; whether more is
/// wanted.
fn song_job(slot: &mut crate::storage::Slot, left: u32) -> bool {
    // sized to half the time left at the card's rate lately, as a program's
    // pack is (os-0035: a fixed 8 KB piece started with 1-4 ms left held
    // the loop 55-63 ms); none under 2 KB (the loop reads for itself when
    // the song's cache runs low, so a skipped piece never starves it)
    let rate = PACK_RATE.with(|r| *r);
    let bytes =
        ((u64::from(left / 2) * u64::from(rate) / 1000) as usize).min(STORAGE_PIECE * 4) & !511;
    if bytes < 2048 {
        return false;
    }
    sound::with(|p| {
        let Some(m) = p.music.as_mut() else {
            return false;
        };
        let Some((c, start)) = slot.as_mut() else {
            return false;
        };
        if m.radio || m.song.is_none() {
            return false;
        }
        let (reads, before, t0) = (m.reads, m.cache.held(), rt::ticks());
        song_ahead(m, c, *start, bytes);
        let (took, got) = (
            rt::ticks().wrapping_sub(t0).max(1),
            m.cache.held().saturating_sub(before),
        );
        if got == bytes {
            let now = (got as u64 * 1000 / u64::from(took)) as u32;
            PACK_RATE.with(|r| *r = (*r * 3 + now) / 4);
        }
        if m.reads == reads {
            return false;
        }
        m.idle_reads += 1;
        m.cache.room(1).is_some()
    })
}

/// R779 M1b-2 (docs/design/multitasking.md, 2026-12-13): the speaker
/// never left starving by a long step of the loop. What others do:
/// Windows Mobile's waveOut runs a driver thread at a high priority fed
/// by the app's buffers, Linux's PipeWire a real-time thread woken by
/// the period interrupt; both refill every period, so the app's own
/// pacing (and a player's gapless change of song) is in the thread. Ours
/// keeps the loop as the player (it reads the card ahead, changes songs
/// gaplessly, keeps the queue) and adds a thread above it that wakes
/// every half part and refills only when the loop is late (three parts
/// or fewer of sound left ahead of the engine, 279 ms): normally it
/// finds nothing to do and costs a wake; in a step like os-0030's 836 ms
/// (an app opened, a song's details read) it refills from the song cache
/// in RAM, the card never touched, and the loop's next pass carries on.
/// The player's parts are shared under a scheduler mutex (priority
/// inheritance), never an interrupt mask (USB and Bluetooth keep
/// theirs); a game parks the thread first (the shell's RAM is frozen).
pub(super) mod sound {
    use rp_hal_pxa27x::rt;
    use rp_image::crash;
    use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared};

    /// What the loop and the sound thread share, one at a time.
    pub struct Parts {
        pub music: &'static mut Option<super::Music>,
        /// The audio's DMA channel (`None`: no audio).
        pub dma: Option<rp_hal_pxa27x::dma::Dma>,
        /// The speaker's ring (the reminder's chime's too).
        pub ring: &'static mut [u8],
        /// The reminder's chime sounding on the speaker (R819).
        pub bell: Option<super::Ringing>,
        /// The OS's own sound's player, while it isn't sounding (R860).
        pub tune: Option<&'static mut rp_player::tune::Tune>,
    }

    /// The thread's priority: more urgent than the shell's loop (90;
    /// CE numbering, 0 the most urgent). It's parked while a game runs.
    const PRIORITY: u8 = 80;
    const _: () = assert!(rp_kernel_os::shell_priority_ok(PRIORITY));

    static SHARED: ShellShared<Parts> = ShellShared::new();
    /// R779 M1b-3: Bluetooth's state, shared the same way under its own
    /// lock. The loop holds it only around Bluetooth's work (never
    /// across a card read); the thread only tries it, never waits, so
    /// the two locks may be taken in either order without a deadlock.
    static BT: ShellShared<&'static mut super::Bt> = ShellShared::new();
    /// The thread's wake and its resume after a park (`None`: no
    /// thread, the loop refills alone).
    static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent)>> = rt::Global::new(None);
    /// A park asked, and the thread parked.
    static PARK: rt::Global<(bool, bool)> = rt::Global::new((false, false));
    /// The thread's counts for the run log: its passes, waits ended by
    /// their time and by a set, and the rescue's early returns (no
    /// player or DMA, no speaker ring, the song's state); then the
    /// headset's looks: Bluetooth's lock held by the loop, no stream to
    /// feed, not due yet, sent all due, the radio full, no samples.
    pub static STATS: rt::Global<[u32; 14]> = rt::Global::new([0; 14]);

    /// One more of count `k`.
    /// The sound test's record of the thread's headset looks: when (ms),
    /// how long it took (us), the buffers free and the sends queued as it
    /// began, the blocks sent, the radio's packets read, ms owed.
    pub static LOOKS: rt::Global<([[u16; 7]; KEPT], usize)> = rt::Global::new(([[0; 7]; KEPT], 0));
    /// Looks kept: the test's alone.
    const KEPT: usize = if super::SOUND_TEST { 64 } else { 0 };
    /// R863b: the thread's worst moments since the music's last line:
    /// woken late past its own deadline, waiting for the parts' lock
    /// (ticks); read and cleared by the music's 10 s line.
    pub static WORST: rt::Global<[u32; 2]> = rt::Global::new([0; 2]);
    /// R847: wakes a fault ended (the OS running on), and the last one's
    /// kind and pc.
    static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));
    /// The wall check's one touch outside the thread's hosts (planted).
    static WALL_STRAY: rt::Global<bool> = rt::Global::new(false);
    /// The next wake after one a fault ended: 5 ms (3.25 ticks a us).
    const AFTER_FAULT: u32 = 16_250;

    /// Wakes a fault ended so far, and the last one's kind and pc.
    pub fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
        FAULTED.with(|n| *n)
    }
    pub fn count(k: usize) {
        STATS.with(|s| s[k] = s[k].wrapping_add(1));
    }

    /// The parts put in, once, before the thread starts.
    pub fn put(p: Parts) {
        if SHARED.put(p).is_err() {
            crash(format_args!("the sound's parts put in twice"));
        }
    }

    /// Bluetooth's state put in, once, before the thread starts.
    pub fn put_bt(b: &'static mut super::Bt) {
        if BT.put(b).is_err() {
            crash(format_args!("Bluetooth's state put in twice"));
        }
    }

    /// `f` with Bluetooth's state, `None` when there is none (waiting
    /// for the thread to finish a headset refill).
    pub fn bt<R>(f: impl FnOnce(Option<&mut super::Bt>) -> R) -> R {
        let mut f = Some(f);
        let r = BT.with(|b| f.take().map(|f| f(Some(&mut **b))));
        match (r.flatten(), f.take()) {
            (Some(r), _) => r,
            (None, Some(f)) => f(None),
            (None, None) => crash(format_args!("Bluetooth's lock lost its answer")),
        }
    }

    /// `f` with the parts (waiting for the thread to finish a refill;
    /// it waits for the loop the same way).
    pub fn with<R>(f: impl FnOnce(&mut Parts) -> R) -> R {
        match SHARED.with(f) {
            Some(r) => r,
            None => crash(format_args!("the sound's parts not put in")),
        }
    }

    /// The thread started: the kernel's scheduler made for the shell,
    /// the lock and events, the thread on `stack` (the shell's own RAM).
    /// Why not, when any part is missing: the loop then refills alone,
    /// as before.
    pub fn start(stack: &'static mut [u32]) -> Result<(), &'static str> {
        rt::set_limit_note(rt::alarm_note);
        rp_kernel_os::shell_threads_start()?;
        let (Some(m), Some(bm), Some(w), Some(r)) = (
            ShellMutex::new(),
            ShellMutex::new(),
            ShellEvent::new(),
            ShellEvent::new(),
        ) else {
            return Err("no events for the sound's lock");
        };
        SHARED.attach(m);
        BT.attach(bm);
        EVENTS.with(|e| *e = Some((w, r)));
        rp_kernel_os::shell_spawn(
            PRIORITY,
            thread,
            0,
            stack,
            // its hosts (O5 P6b): the speaker's and the headset's radio,
            // and the decoders' program (os-slim F5: it decodes when the
            // loop is late)
            1 << rp_hal_pxa27x::hosts::Host::Audio as u8
                | 1 << rp_hal_pxa27x::hosts::Host::Radios as u8
                | 1 << rp_hal_pxa27x::hosts::Host::Program as u8,
        )
        .map(|_| ())
        .ok_or("no thread for the sound")
    }

    /// The thread parked (a game is next: the shell's RAM, its stack
    /// with it, is frozen until [`resume`]); whether it is. Never from
    /// inside `with`.
    pub fn park() -> bool {
        let Some((wake, _)) = EVENTS.with(|e| *e) else {
            return true;
        };
        PARK.with(|p| p.0 = true);
        // it outranks the loop: woken, it runs and parks before this
        // returns
        wake.set();
        PARK.with(|p| p.1)
    }

    /// The thread looks again now ([`super::super::wakes::be_calm`]).
    pub fn wake() {
        if let Some((wake, _)) = EVENTS.with(|e| *e) {
            wake.set();
        }
    }

    /// The thread back from a park.
    pub fn resume() {
        let Some((_, resume)) = EVENTS.with(|e| *e) else {
            return;
        };
        PARK.with(|p| p.0 = false);
        resume.set();
    }

    extern "C" fn thread(_: usize) -> ! {
        let Some((wake, resume)) = EVENTS.with(|e| *e) else {
            crash(format_args!("the sound thread without its events"))
        };
        loop {
            if PARK.with(|p| p.0) {
                PARK.with(|p| p.1 = true);
                let _ = resume.wait(None);
                PARK.with(|p| p.1 = false);
                continue;
            }
            // (the check's build without the safety net: the loop refills
            // alone, everything else as shipped)
            if !super::super::SOUND_THREAD {
                let _ = wake.wait(Some(rt::ticks().wrapping_add(200 * super::TICKS_MS)));
                continue;
            }
            count(0);
            let asked = rt::ticks();
            // R847 (O5 P6b): the wake one guarded unit over the parts and
            // Bluetooth's state (tried: only if the loop isn't in
            // Bluetooth's work now, M1b-3, when it feeds the headset
            // itself); a fault in it ends this wake alone, both handed
            // back, the next wake a few ms on
            let wake_work = SHARED.with_guarded_and(&BT, |p, b| {
                let w = rt::ticks().wrapping_sub(asked);
                WORST.with(|x| x[1] = x[1].max(w));
                let began = rt::ticks();
                if super::super::WALL_TEST && !WALL_STRAY.with(|s| core::mem::replace(s, true)) {
                    rp_hal_pxa27x::hosts::touch(0x4400_0000);
                }
                let spk = super::speaker_rescue(p);
                let hs = b.map(|b| super::headset_rescue(p, b));
                if hs.is_none() {
                    count(6);
                }
                super::super::draw::worked(1, rt::ticks().wrapping_sub(began));
                spk.min(hs.unwrap_or(spk))
            });
            let next = match wake_work {
                Some(Some(n)) => n,
                Some(None) => {
                    let (kind, pc) = rt::guarded_fault();
                    FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some((kind, pc))));
                    AFTER_FAULT
                }
                None => crash(format_args!("the sound's parts not put in")),
            };
            // O5 P6: a wake's work done: its hosts closed
            rp_hal_pxa27x::hosts::close();
            // nothing to keep full and nobody to begin it: no timer
            if next >= super::SPK_IDLE && super::super::wakes::calm() {
                let _ = wake.wait(None);
                count(2);
                continue;
            }
            let due = rt::ticks().wrapping_add(next);
            if wake.wait(Some(due)) {
                count(2);
            } else {
                count(1);
                let late = rt::ticks().wrapping_sub(due);
                WORST.with(|x| x[0] = x[0].max(late));
            }
        }
    }
}

/// [`SOUND_TEST_HS`]: the emulator's headset found and paired with no
/// app: the radio on at 1.5 s, a search, the first headset found paired
/// on the fixed PINs in turn; ready (stage 4) once its stream runs.
pub(super) fn hs_test_ask(
    b: &Bt,
    evs: &[Option<rp_bt_x51v::service::Event>],
    ms: u32,
) -> Option<rp_app::radio::Ask> {
    use rp_app::radio::{Ask, Hidden, PIN};
    use rp_bt_x51v::service::Event;
    const FIXED: [&[u8]; 4] = [b"0000", b"1234", b"1111", b"8888"];
    let pair = |id: u8, i: u8| {
        let mut p = [0u8; PIN];
        let f = FIXED[usize::from(i)];
        p[..f.len()].copy_from_slice(f);
        Ask::Pair {
            id,
            pin: Hidden(p),
            len: f.len() as u8,
        }
    };
    let (stage, id, pin) = HS_TEST.with(|t| *t);
    let (next, ask) = match stage {
        0 if ms >= 1_500 => ((1, 0, 0), Some(Ask::Power(true))),
        // a headset bonded already (the X51v's card): the OS calls it by
        // itself; nothing nearby is ever searched for or paired
        1 if b.port.is_some()
            && b.svc
                .host
                .bonds
                .iter()
                .any(|d| d.kind == rp_bt::bonds::Kind::Audio) =>
        {
            ((3, 0, 0), None)
        }
        1 if b.port.is_some() => ((2, 0, 0), Some(Ask::Search)),
        2 => {
            let mut found = id;
            let mut done = false;
            for e in evs.iter().flatten() {
                match *e {
                    Event::Found(i)
                        if found == 0
                            && b.svc
                                .seen(i)
                                .is_some_and(|s| s.kind == Some(rp_bt::bonds::Kind::Audio)) =>
                    {
                        found = i + 1;
                    }
                    Event::SearchDone | Event::SearchFailed(_) => done = true,
                    _ => {}
                }
            }
            match (done, found) {
                (true, 0) => ((2, 0, 0), Some(Ask::Search)),
                (true, f) => ((3, f, 0), Some(pair(f - 1, 0))),
                (false, f) => ((2, f, 0), None),
            }
        }
        3 if hs_up(b) => ((4, id, pin), None),
        3 if id > 0
            && evs
                .iter()
                .flatten()
                .any(|e| matches!(e, Event::PairFailed(_))) =>
        {
            let i = (pin + 1) % FIXED.len() as u8;
            ((3, id, i), Some(pair(id - 1, i)))
        }
        _ => ((stage, id, pin), None),
    };
    if next.0 != stage {
        let _ = rp_logln!(RunLog, "sound test: headset step {} at {ms} ms", next.0);
    }
    HS_TEST.with(|t| *t = next);
    ask
}

/// Whether the sound test's program load started (M4).
static LOAD_SEEN: rt::Global<bool> = rt::Global::new(false);

/// The sound test's chime, asked for ([`test_chime`]).
static TEST_CHIME: rt::Global<bool> = rt::Global::new(false);

/// The sound test's own reminder, if one is due (R819).
pub(super) fn test_chime() -> Option<rp_shell::apps::Sound> {
    TEST_CHIME
        .with(core::mem::take)
        .then_some(rp_shell::apps::Sound {
            tone: 1,
            level: 100,
        })
}

/// R779 M1b-2's emulator check (`SOUND_TEST`): song 0 started at 2 s,
/// the loop held 2,000 ms at 4 s into it (the CPU busy, interrupts on:
/// only the sound thread can refill meanwhile), stopped at 10 s (its
/// line has the counts) and the run ended.
/// The sound test's level on the X51v (`RP_TODAY_SOUND_TEST_VOLUME`,
/// 0-100), or the saved one.
pub(super) const TEST_VOLUME: Option<u32> = match option_env!("RP_TODAY_SOUND_TEST_VOLUME") {
    Some(v) => match u32::from_str_radix(v, 10) {
        Ok(n) if n <= 100 => Some(n),
        _ => panic!("RP_TODAY_SOUND_TEST_VOLUME: 0-100"),
    },
    None => None,
};

#[inline(never)]
#[optimize(size)]
pub(super) fn sound_test(
    step: &mut (u8, u32),
    now: u32,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    back: &mut bool,
    coming: Option<&mut rp_today::program::Coming>,
) {
    let Some(coming) = coming else {
        return;
    };
    // M4's proof (R765): an app's load on the card while the song plays,
    // the same read a press on a program starts (M3b), read by storage's
    // worker in the loop's sleeps beside the song's pieces
    // (Music's by its name: the one program the check puts on its card;
    // the last of the list was another once Videos came, never found)
    const LOAD: usize = rp_today::program::at(*b"APMUS");
    if step.0 == 1 && now.wrapping_sub(step.1) >= 1_000 && LOAD_SEEN.with(|s| !*s) {
        LOAD_SEEN.with(|s| *s = true);
        let (name, stem) = rp_today::program::PROGRAMS[LOAD];
        rooms::press_gone();
        *coming = rp_today::program::Coming::new(LOAD, pack_read(LOAD, stem));
        let _ = rp_logln!(
            RunLog,
            "sound test: {name}'s file read during play from {now} ms"
        );
    }
    match *step {
        (0, _) if now >= 120_000 && SOUND_TEST_HS && HS_TEST.with(|t| t.0) < 4 => {
            let _ = rp_logln!(RunLog, "sound test: no headset streaming by {now} ms");
            *step = (3, now);
        }
        (0, _) if now >= 2_000 && (!SOUND_TEST_HS || HS_TEST.with(|t| t.0) >= 4) => {
            if !*card_tried {
                *card_tried = true;
                *card = take_card();
            }
            let started = sound::with(|p| {
                let (Some(m), Some((c, start))) = (p.music.as_mut(), card.as_mut()) else {
                    return Err("no player or no card");
                };
                // an unattended run on the X51v plays at the test level
                // (5%: the standing rule), built with
                // RP_TODAY_SOUND_TEST_VOLUME; the emulator's check keeps
                // the saved level, its pitch read from the samples
                if let Some(v) = TEST_VOLUME {
                    m.volume = v;
                }
                m.start(c, *start, 0)
            });
            let _ = rp_logln!(
                RunLog,
                "sound test: song 0 started at {now} ms: {started:?}"
            );
            *step = if started.is_ok() { (1, now) } else { (3, now) };
        }
        (1, t) if now.wrapping_sub(t) >= 4_000 => {
            let _ = rp_logln!(RunLog, "sound test: the loop held 2000 ms from {now} ms");
            let t0 = rt::ticks();
            while rt::ticks().wrapping_sub(t0) < 2_000 * TICKS_MS {
                rt::check_in();
            }
            *step = (2, t);
        }
        (2, t) if now.wrapping_sub(t) >= 10_000 => {
            sound::with(|p| {
                if let Some(m) = p.music.as_mut() {
                    m.stop("stopped by the sound test");
                }
            });
            let r = coming.file();
            let _ = match coming.program() {
                Some(_) => rp_logln!(
                    RunLog,
                    "sound test: the program's file during play: {} bytes read, {:?}",
                    r.read(),
                    r.end()
                ),
                None => rp_logln!(
                    RunLog,
                    "sound test: the program's file during play: none started"
                ),
            };
            let st = sound::STATS.with(|s| *s);
            let sc = crate::storage::counts();
            let a = AHEAD_SEEN.with(|s| *s);
            let wj = WAIT_JOBS.with(|w| *w);
            let _ = rp_logln!(
                RunLog,
                "sound test: the passes the read waited, by the engine's job: idle {}, 2D {}, flip {}, armed {}, 3D {}, aside {}, copy {}, commit {}, compose {}; {} waited over 1 ms",
                wj[0],
                wj[1],
                wj[2],
                wj[3],
                wj[4],
                wj[5],
                wj[6],
                wj[7],
                wj[8],
                wj[9]
            );
            let _ = rp_logln!(
                RunLog,
                "sound test: the program's read: {} lends saw it, {} found the card log programming, {} too short a sleep (the most left {} us), wait {} ms (why {:#010b}, the engine's job {})",
                a[0],
                a[1],
                a[2],
                a[3],
                WAIT_SEEN.with(|w| *w & 0xFFFF),
                WAIT_SEEN.with(|w| *w >> 16 & 0xFF),
                WAIT_SEEN.with(|w| *w >> 24)
            );
            let _ = rp_logln!(
                RunLog,
                "sound test: storage: {} lends, {} pieces read in them, {} takes waited for a piece ({} us at most), {} put off for time, the worker woke {} times, {} found the card taken back",
                sc[0],
                sc[1],
                sc[2],
                sc[3],
                sc[4],
                sc[5],
                sc[6]
            );
            let (l, n) = sound::LOOKS.with(|l| *l);
            for w in &l[..n] {
                let _ = rp_logln!(
                    RunLog,
                    "sound test: look at {} ms, {} us: {} free, {} queued, {} sent, {} reads, {} ms owed",
                    w[0],
                    w[1],
                    w[2],
                    w[3],
                    w[4],
                    w[5],
                    w[6]
                );
            }
            let (cut, sc) = (rt::cut_counts(), rp_kernel_os::shell_counts());
            let _ = rp_logln!(
                RunLog,
                "sound test: interrupts into kernel mode: {} cut in, {} with preemption off, {} held off, {} from another mode; the hook ran {} times, {} switches",
                cut[0],
                cut[1],
                cut[2],
                cut[3],
                sc[0],
                sc[1]
            );
            let _ = rp_logln!(
                RunLog,
                "sound test: done at {now} ms; the thread: {} passes, {} waits timed out, {} set, early returns: {} no player or DMA, {} no speaker ring, {} the song's state; its headset looks: {} with Bluetooth's lock held, {} no stream, {} not due, {} all sent, {} the radio full, {} no samples, {} its link dozing; {} buffers free in those, summed",
                st[0],
                st[1],
                st[2],
                st[3],
                st[4],
                st[5],
                st[6],
                st[7],
                st[8],
                st[9],
                st[10],
                st[11],
                st[12],
                st[13]
            );
            if SOUND_TEST_HS {
                *step = (3, t);
                *back = true;
            } else {
                *step = (4, now);
            }
        }
        // R819: the reminder's chime (its longest tone) on the quiet
        // speaker, then over the song
        (4, t) if now.wrapping_sub(t) >= 1_000 => {
            TEST_CHIME.with(|c| *c = true);
            *step = (5, now);
        }
        (5, t) if now.wrapping_sub(t) >= 2_500 => {
            let ok = sound::with(|p| {
                let (Some(m), Some((c, start))) = (p.music.as_mut(), card.as_mut()) else {
                    return false;
                };
                m.start(c, *start, 0).is_ok()
            });
            *step = if ok { (6, now) } else { (3, now) };
        }
        (6, t) if now.wrapping_sub(t) >= 1_500 => {
            TEST_CHIME.with(|c| *c = true);
            *step = (7, now);
        }
        (7, t) if now.wrapping_sub(t) >= 3_000 => {
            sound::with(|p| {
                if let Some(m) = p.music.as_mut() {
                    m.stop("stopped after the chime's test");
                }
            });
            *step = (3, now);
        }
        (3, t) if now.wrapping_sub(t) >= 1_000 => *back = true,
        _ => {}
    }
}

/// The sound thread's look with nothing playing (ticks).
const SPK_IDLE: u32 = 200 * TICKS_MS;

/// R779 M1b-2: the sound thread's look at the speaker: the parts the
/// engine has left refilled from the song cache when the loop has
/// fallen behind ([`speaker::LOW`] parts of sound ahead), never the card;
/// the ticks until its next look.
pub(super) fn speaker_rescue(p: &mut sound::Parts) -> u32 {
    const IDLE: u32 = SPK_IDLE;
    let ring_len = p.ring.len();
    let part_len = ring_len / SPK_PARTS;
    // in 64 bits: 4,096 frames x 3,250,000 wrapped 32 (the first build
    // woke every 2 ms, not every 46)
    let part_ticks = ((part_len / 4) as u64 * 3_250_000 / 44_100) as u32;
    // looked at every two parts (46 ms): four are left when it steps in
    let look = part_ticks * 2;
    // (a chime, R819: the thread keeps it ahead too while the loop is away)
    if ring_look(p).is_some() && p.music.as_ref().is_none_or(|m| m.spk.is_none()) {
        return look;
    }
    let (Some(m), Some(dma)) = (p.music.as_mut(), p.dma.as_mut()) else {
        sound::count(3);
        return IDLE;
    };
    m.spk_looks += 1;
    let Some(mut next) = m.spk else {
        sound::count(4);
        return IDLE;
    };
    // a song ending, paused or stopped: the loop's (a station kept too,
    // R779 M4b: from what the Wi-Fi's pass already received)
    if m.song.is_none() || m.paused || m.spk_end > 0 || m.player.ended() {
        sound::count(5);
        return look;
    }
    let Some(pos) = rp_hal_api::DmaRing::position(dma) else {
        return look;
    };
    let cur = (pos / part_len).min(SPK_PARTS - 1);
    let m_radio = m.radio;
    // parts the engine has left and the loop hasn't refilled
    let stale = (cur + SPK_PARTS - next) % SPK_PARTS;
    m.spk_stalest = m.spk_stalest.max(stale as u8);
    // (a station's ring waits for its sound: looked at as before)
    let until = |next: usize| {
        if m_radio {
            look
        } else {
            part_ticks * speaker::look(speaker::ahead(next, cur)) as u32
        }
    };
    if speaker::ahead(next, cur) > speaker::LOW {
        return until(next);
    }
    let loud = m.spk_speaker;
    while next != cur && speaker::ahead(next, cur) < speaker::SAFE {
        let part = &mut p.ring[next * part_len..(next + 1) * part_len];
        if !rescue_fill(m, part, loud) {
            break;
        }
        rp_hal_api::DmaRing::filled(dma, part);
        m.spk_rescued += 1;
        next = (next + 1) % SPK_PARTS;
        m.spk_fed = fed_at(next, cur, part_ticks);
    }
    m.speaker_at(pos, p.ring.len(), next);
    until(next)
}

/// When a full ring would have been filled to be as full as this one is
/// (ticks): what the lap's count measures from ([`Music::spk_fed`]).
fn fed_at(next: usize, cur: usize, part_ticks: u32) -> u32 {
    let short = (SPK_PARTS - speaker::ahead(next, cur)) as u32;
    rt::ticks().wrapping_sub(short * part_ticks)
}

/// K1 (the first priority, R765): the clock the headset stream is paced
/// and its radio timed by, for the loop and the sound thread alike. The
/// loop's own `now_ms` (from 0 at its start) and the thread's `ticks() /
/// TICKS_MS` (from the image's timer, back to 0 every 22 minutes)
/// differed by seconds, so each hand-over of the stream between them
/// read as a stall: the pace started its count again (a lead's burst,
/// then a gap), and the radio's timers saw time jump. The loop sets it
/// each pass from its own clock (its ms and the tick that ms began at);
/// the thread reads it forward from there while the loop is away (held
/// seconds at most, far inside the timer's 22 minutes).
pub(super) static MUSIC_CLOCK: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

/// R850: the chips' handshake while music plays to the headset with
/// Wi-Fi on. today-0165 (kit 70069d4f) stepped through all four settings:
/// with combo mode or Soft Gemini off, or both, the headset freed 506-572
/// radio buffers per 10 s and the song played in real time; today-0166
/// (c109b76a) had both on throughout and freed 302-377, playing 6 s in
/// 10. today-0167 (39a76bd8) alternated the two best: combo off with Soft
/// Gemini on freed 586, both off 572-575, both in real time, 0-67 ms
/// behind. Kept: combo off, Soft Gemini on (the Bluetooth side's
/// protection stays), only while the headset plays; both on otherwise.
///
/// The handshake now: (Wi-Fi's combo mode, Soft Gemini): combo mode off
/// while music goes to a headset.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(crate) fn coex_trial() -> (bool, bool) {
    (!hs_music(), true)
}

/// R866: when the music's falling behind was last said, and when the
/// loop's music pass last ran (ms).
static LATE_AT: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

/// When the OS's music last went to a headset ([`MUSIC_CLOCK`]'s ms).
static HS_MUSIC_AT: rt::Global<Option<u32>> = rt::Global::new(None);

/// R885, R937: how Wi-Fi wakes while the headset plays card music: the
/// setting now (0 every fifth beacon, 1 every beacon, 2 awake), each
/// setting's worst 10 s lag (ms; 0 not seen to lag), and this window's
/// worst lag so far. The setting moves only when a window lags
/// (`rp_bt::a2dp::level::wake_next`); R885's turns through all three
/// every 2.5 minutes cut out under the worse ones (today-0216).
/// R937: the link's air last said in the log (`Host::air`).
#[allow(clippy::type_complexity)]
static AIR_SAID: rt::Global<(Option<(u8, u16, u16)>, Option<(u16, u8)>, Option<(u8, u8)>)> =
    rt::Global::new((None, None, None));

static WAKE: rt::Global<(u8, [u16; 3], u32)> = rt::Global::new((0, [0; 3], 0));

/// R898: what the recording last said of the music: the song (its
/// number, 0x100 set for a stream; `u16::MAX` none), playing (1) or
/// paused (2), its place (ms), and when (ms).
static MUSIC_SAID: rt::Global<(u16, u8, u32, u64)> = rt::Global::new((u16::MAX, 0, 0, 0));

/// The last song counted as played: where its file lies and its size.
static COUNTED: rt::Global<(u32, u64)> = rt::Global::new((0, 0));

/// R1103: the song playing counted as played, for Songs' Unplayed: 20 s of
/// it heard, or half of a shorter one (one skipped past isn't). Kept here
/// and not by the Music app, so a song played with it closed counts too;
/// the card is written once in a song's life, not once a play.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn played_pass(shell: &mut Shell) {
    const HEARD: u32 = 20;
    let due = sound::with(|p| {
        let m = p.music.as_ref().filter(|m| !m.radio)?;
        let (o, _) = m.song.as_ref().filter(|(o, _)| !o.path().is_empty())?;
        let file = (o.lba, o.size);
        if COUNTED.with(|c| *c == file) {
            return None;
        }
        let at = (m.player.played() / u64::from(m.player.rate().max(1))) as u32;
        let half = m.player.secs() / 2;
        (at >= HEARD || (half > 0 && at >= half))
            .then(|| (file, rp_today::cardfiles::path_key(o.path())))
    });
    let Some((file, key)) = due else { return };
    // (the organizer not read yet: at a later pass)
    let Some(store) = shell.pim().filter(|s| s.loaded()) else {
        return;
    };
    COUNTED.with(|c| *c = file);
    let mut b = [0u8; rp_today::cardfiles::LIST_MAX * 4];
    let _ = rp_app::menu::load_from(store, b"Music played", &mut b);
    let key = key.to_le_bytes();
    if !b.as_chunks::<4>().0.contains(&key) {
        // (the oldest falls out: a library has no more songs than it holds)
        b.rotate_right(4);
        b[..4].copy_from_slice(&key);
        let _ = rp_app::menu::save_to(store, b"Music played", &b);
    }
}

/// R898: the music's changes into the recording ([`rp_capture::event::MUSIC`]):
/// a new song, play or pause, a jump in its place (a seek), or its end.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn music_event(
    recording: &mut Recording,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
) {
    if !recording.to_card() {
        // not recording: the next recording says the music from its start
        MUSIC_SAID.with(|m| *m = (u16::MAX, 0, 0, 0));
        super::recorder::radio_tap(None);
        return;
    }
    super::recorder::radio_out(recording, card, now_ms, false);
    let mut data = [0u8; 6 + 200];
    let got = sound::with(|p| {
        // a station's sound copied from here on (both under the player's
        // lock: no byte is taken between its place and the tap)
        if !super::recorder::radio_tapped() {
            let pos = p
                .music
                .as_ref()
                .filter(|m| m.radio && m.film.is_none())
                .map_or(0, |m| {
                    let rate = u64::from(m.player.rate().max(1));
                    (m.player.played() * 1000 / rate) as u32 + m.player.live_ms()
                });
            super::recorder::radio_tap(Some(pos));
        }
        let m = p.music.as_ref().filter(|m| m.film.is_none())?;
        let (o, n) = m.song.as_ref()?;
        let at = (m.player.played() * 1000 / u64::from(m.player.rate().max(1))) as u32;
        let path = o.path();
        let len = path.len().min(200);
        data[6..6 + len].copy_from_slice(&path[..len]);
        let song = u16::from(*n) | if len == 0 { 0x100 } else { 0 };
        Some((song, if m.paused { 2 } else { 1 }, at, len))
    });
    let (song, state, at, len) = got.unwrap_or((u16::MAX, 0, 0, 0));
    let (s0, st0, at0, t0) = MUSIC_SAID.with(|m| *m);
    let expect = if st0 == 1 {
        at0.wrapping_add(now_ms.saturating_sub(t0) as u32)
    } else {
        at0
    };
    if song == s0 && state == st0 && (state != 1 || at.abs_diff(expect) <= 1_500) {
        return;
    }
    MUSIC_SAID.with(|m| *m = (song, state, at, now_ms));
    data[0] = state;
    data[1] = u8::from(song & 0x100 != 0) * (1 + u8::from(super::recorder::radio_hub()));
    data[2..6].copy_from_slice(&at.to_le_bytes());
    rec_event(
        recording,
        card,
        now_ms,
        rp_capture::event::MUSIC,
        &data[..6 + len],
    );
}

/// R885: Wi-Fi's wake setting under the headset's music (see [`WAKE`]).
pub(crate) fn wake_pick() -> u8 {
    WAKE.with(|w| w.0)
}

/// R937: a 10 s window of the headset's music ended: the setting kept
/// while it played clean, moved when it lagged.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn wake_window() {
    let moved = WAKE.with(|w| {
        let lag = core::mem::take(&mut w.2);
        let next = rp_bt::a2dp::level::wake_next(w.0, &mut w.1, lag);
        let from = core::mem::replace(&mut w.0, next);
        (next != from).then_some((from, lag, next))
    });
    if let Some((from, lag, next)) = moved {
        let _ = rp_logln!(
            RunLog,
            "wi-fi wake under the headset: setting {from} fell {lag} ms behind in 10 s; now {next} (0 every fifth beacon, 1 every beacon, 2 awake)"
        );
    }
}

/// Whether music plays to a Bluetooth headset now (sent within the last
/// second): the shared 2.4 GHz air is the headset's, and background
/// Wi-Fi traffic waits (R850, `rp_player::live::Sight::music`).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(crate) fn hs_music() -> bool {
    HS_MUSIC_AT.with(|t| t.is_some_and(|t| music_ms().wrapping_sub(t) < 1_000))
}

/// Now on [`MUSIC_CLOCK`] (ms).
pub(super) fn music_ms() -> u32 {
    let (ms, t) = MUSIC_CLOCK.with(|c| *c);
    ms.wrapping_add(rt::ticks().wrapping_sub(t) / TICKS_MS)
}

/// R779 M1b-3: the sound thread's look at the headset: when the loop
/// has left it half its lead (75-150 ms of sound) unfed, the radio's
/// answers read (its sends' credits come back in them; what they ask of
/// the OS kept for the loop) and the blocks due sent from the song
/// cache, never the card; the ticks until the next look.
pub(super) fn headset_rescue(p: &mut sound::Parts, b: &mut Bt) -> u32 {
    const IDLE: u32 = 200 * TICKS_MS;
    const LOOK: u32 = 40 * TICKS_MS;
    // Behind, or with sends queued, the next look is when the wire runs
    // out: the queue's next transfer starts at a look, so one a moment
    // late leaves the line idle (at 40 ms the thread gave a third of the
    // song, 211 blocks in a 2 s hold that needs 690; at 8 ms three
    // quarters, K1). Nothing on the wire and no buffer free: the radio is
    // on the air, a packet of 3-4 ms.
    const AIR: u32 = 3 * TICKS_MS;
    // R857: a chime or the volume's Ding with no song, fed here too (the
    // loop alone left it starving while the slider was dragged)
    if b.hs.is_some() && p.music.as_ref().is_none_or(|m| m.pace.is_none()) {
        hs_pass(b, music_ms());
        return LOOK;
    }
    let Some(m) = p.music.as_mut() else {
        return IDLE;
    };
    // a song the loop streams to the headset (its pace begun), playing
    let Some(mut pace) = m.pace else {
        return IDLE;
    };
    if m.song.is_none() || m.paused || m.keep_speaker || b.hs.is_some() || !hs_up(b) {
        sound::count(7);
        return IDLE;
    }
    // (the loop's clock, carried forward: one clock for the stream)
    let now = music_ms();
    let lead = music_lead(b);
    let probing = b.svc.probing();
    if probing {
        pace.hold(now);
    }
    let mut owed = pace.due(now, &mut m.cuts);
    if owed < lead / 2 && !probing {
        pace.ended(None);
        m.pace = Some(pace);
        sound::count(8);
        return LOOK;
    }
    let Some(mut port) = b.port.take() else {
        return IDLE;
    };
    // One packet a poll (the service's rule): the radio's credits for
    // sent blocks come back in its answers, so the thread reads one
    // before each block it can't send yet, up to RADIO_READS a look
    // (one a look starved the headset while the loop was held: the
    // emulator's check, 784 blocks in 10 s against 2,256 without).
    const RADIO_READS: u8 = 24;
    let at = b.scratch.len().saturating_sub(8192);
    let lost = core::cell::Cell::new(0u32);
    let mut reads = 0u8;
    let read = |b: &mut Bt, port: &mut _| {
        let (acts, evs) = (&mut b.queued_acts, &mut b.queued_evs);
        b.svc.poll(
            port,
            &mut b.scratch[at..],
            &mut rp_bt::obex::NoFiles,
            now,
            &mut |a| match acts.iter_mut().find(|s| s.is_none()) {
                Some(s) => *s = Some(a),
                None => lost.set(lost.get() + 1),
            },
            &mut |e| match evs.iter_mut().find(|s| s.is_none()) {
                Some(s) => *s = Some(e),
                None => lost.set(lost.get() + 1),
            },
        );
    };
    let g = if m.absolute {
        32_767
    } else {
        i32::from(rp_audio::level_gain_q15(out_level(m.volume)))
    };
    let mut tries = 0u8;
    let mut next = LOOK;
    let t0 = rt::ticks();
    let mut seen = [
        now as u16,
        0,
        b.svc.host.room.free(),
        port.tx.as_ref().map_or(99, |t| u16::from(t.queued())),
        0,
        0,
        (owed / (HS_RATE / 1000)) as u16,
    ];
    read(b, &mut port);
    reads += 1;
    if probing {
        // The headset's measure is fed here too: the loop alone, 240 ms
        // between passes as a page opened (today-0248), left the radio
        // empty for most of it and read the loop's pace as the air's.
        while reads < RADIO_READS {
            read(b, &mut port);
            reads += 1;
        }
        b.svc.probe(&mut port, now);
        b.port = Some(port);
        b.queue_lost += lost.get();
        m.pace = Some(pace);
        return AIR;
    }
    let mut short = None;
    while owed >= 128 {
        if !b.svc.can_play() {
            if reads >= RADIO_READS {
                short = Some(Short::Air);
                // (its buffers all out, or its link dozing)
                let free = b.svc.host.room.free();
                sound::count(if b.svc.host.awake() { 10 } else { 12 });
                sound::STATS.with(|s| s[13] = s[13].wrapping_add(u32::from(free)));
                break;
            }
            read(b, &mut port);
            reads += 1;
            continue;
        }
        m.fill += m.player.take(&mut m.pcm[2 * m.fill..]);
        if m.fill < 128 {
            // the song's end: the loop changes songs, gaplessly
            if m.player.ended() || tries >= 2 {
                if !m.player.ended() {
                    m.dry += 1;
                    short = Some(Short::Sound);
                    // (R873: a live stream run out at the headset)
                    if pace.run_dry(now) {
                        m.player.live_starved();
                    }
                }
                sound::count(11);
                break;
            }
            tries += 1;
            rescue_feed(m);
            continue;
        }
        // the volume's Ding over the song (R857): mixed into the blocks
        // the thread sends as well as the loop's (today-0172: the thread
        // sent most of them bare, and the Ding came out in scraps)
        rp_player::speaker::mix_tick_pcm(&mut m.mix, &mut m.pcm);
        m.phones.play(&mut m.pcm, g);
        b.svc.play(&mut port, &m.pcm);
        pace.sent(128);
        owed -= 128;
        seen[4] += 1;
        (m.fill, m.blocks, m.hs_rescued) = (0, m.blocks + 1, m.hs_rescued + 1);
    }
    if SOUND_TEST {
        seen[1] = (rt::ticks().wrapping_sub(t0) * 1000 / TICKS_MS) as u16;
        seen[5] = u16::from(reads);
        sound::LOOKS.with(|(l, n)| {
            // (the 2 s hold's: behind by more than a lead)
            if *n < l.len() && seen[6] > 200 {
                l[*n] = seen;
                *n += 1;
            }
        });
    }
    if owed < 128 {
        sound::count(9);
    }
    if owed >= 128 || port.tx.as_ref().is_some_and(|t| t.queued() > 0) {
        next = match port.wire_left_us() {
            0 => AIR,
            us => us * TICKS_MS / 1000 + TICKS_MS / 4,
        };
    }
    b.port = Some(port);
    b.queue_lost += lost.get();
    pace.ended(short);
    m.pace = Some(pace);
    next
}

/// Where the loop's time goes between frames (R777, 2026-12-13):
/// os-0030's movements took ~2 ms of drawing a frame yet came 33-57
/// ms apart, and nothing said where the rest went. Ticks the loop
/// spent asleep, in the music player and answering card asks, counted
/// where each happens (outside the loop's own body, which is at its
/// reach), read by each movement's line as a median-free total over
/// its frames.
pub(super) mod cost {
    use rp_hal_pxa27x::rt;
    /// How many are counted.
    pub const N: usize = 6;
    /// Ticks asleep, in the music player, in card asks; apps drawing, their
    /// other calls, and one app put out of reach for another (O5; part of
    /// the two before).
    static TICKS: rt::Global<[u32; N]> = rt::Global::new([0; N]);
    pub const SLEPT: usize = 0;
    pub const MUSIC: usize = 1;
    pub const CARD: usize = 2;
    pub const DRAWS: usize = 3;
    pub const CALLS: usize = 4;
    pub const TURNS: usize = 5;
    /// `f`'s ticks added to counter `k`.
    #[inline(always)]
    pub fn timed<R>(k: usize, f: impl FnOnce() -> R) -> R {
        let t = rt::ticks();
        let r = f();
        let d = rt::ticks().wrapping_sub(t);
        TICKS.with(|c| c[k] = c[k].wrapping_add(d));
        r
    }
    /// The counters now.
    #[inline(never)]
    pub fn now() -> [u32; N] {
        TICKS.with(|c| *c)
    }
    /// Asleep until `until` (ticks), counted.
    #[inline(never)]
    pub fn sleep_until(until: u32) {
        timed(SLEPT, || rt::sleep_until(until, crate::oswifi::calls));
    }
}

/// R755 (kit os-0025): the song to the speaker (or the wired
/// headphones, as the jack says) through the I2S ring, looping under
/// the DMA engine; each half refilled as the engine leaves it, never
/// waiting. A 64 KB ring is 372 ms: a pass of the loop up to 186 ms
/// late plays on unbroken.
#[inline(never)]
pub(super) fn music_speaker(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    ring: &mut [u8],
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    opening: bool,
) {
    cost::timed(cost::MUSIC, || {
        music_speaker_in(m, a, dma, ring, card, card_tried, opening)
    });
}

/// [`music_speaker`]'s work (its time counted for R777).
#[inline(always)]
pub(super) fn music_speaker_in(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    ring: &mut [u8],
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    opening: bool,
) {
    if m.song.is_none() || m.paused {
        if m.spk.is_some() {
            let pos = dma.position();
            dma.stop();
            // R1111: a film held up keeps what it has decoded, and so does
            // a song paused
            if let (Some(pos), true) = (pos, m.keeps()) {
                m.film_held(ring, pos / (ring.len() / SPK_PARTS));
                dma.filled(ring);
            }
            m.spk = None;
            silent("speaker");
        } else if m.keeps() && m.spk_pre > 0 {
            m.film_kept = Some(m.spk_pre);
        }
        m.spk_pre = 0;
        WANTED.with(|w| *w = None);
        return;
    }
    let n = m.song.as_ref().map_or(0, |s| s.1);
    let part_len = ring.len() / SPK_PARTS;
    let part_ticks = ((part_len / 4) as u64 * 3_250_000 / 44_100) as u32;
    // the volume (R764) in the codec: 1 dB steps at zero crossings, no
    // CPU a sample
    if m.spk.is_some() && a.level() != out_level(m.volume) {
        let _ = a.set_level(out_level(m.volume));
    }
    match m.spk {
        None => {
            WANTED.with(|w| {
                w.get_or_insert_with(music_ms);
            });
            let _ = a.set_level(out_level(m.volume));
            // (R801) a step a pass: the loop draws the record out of its
            // sleeve meanwhile
            let up = match a.up_step() {
                Ok(up) => up.is_some(),
                Err(_) => {
                    m.stop("stopped: the speaker didn't come up");
                    return;
                }
            };
            // the first parts meanwhile, one a pass, once the jack says
            // what they are made for
            let Some(to) = a.heading() else { return };
            let speaker = to == rp_audio::Output::Speaker;
            m.spk_speaker = speaker;
            // (a film or a song goes on from the parts it was held up with)
            if let Some(k) = m.film_kept.take() {
                m.spk_pre = k;
            }
            music_taken(m, a, dma, ring, None);
            let pre = usize::from(m.spk_pre);
            if pre == 0 {
                m.spk_left = 0;
            }
            if pre < speaker::PRE {
                let part = &mut ring[pre * part_len..(pre + 1) * part_len];
                // (a live stream's first parts wait for its cushion)
                if !music_fill(m, part, card, card_tried, speaker, false) {
                    return;
                }
                dma.filled(part);
                m.spk_pre += 1;
                m.spk_left += (part_len / 4) as u32;
            }
            if !up || usize::from(m.spk_pre) < speaker::PRE {
                return;
            }
            // (silence past them, should nobody come)
            let pre = usize::from(m.spk_pre).min(SPK_PARTS);
            let rest = &mut ring[pre * part_len..];
            rest.fill(0);
            dma.filled(rest);
            if !dma.start(rp_drv_pxa_i2s::TX_PORT, ring) {
                m.stop("stopped: the speaker's ring was refused");
                return;
            }
            let pre = pre % SPK_PARTS;
            m.speaker_at(0, ring.len(), pre);
            m.spk_pre = 0;
            // (its next look was reckoned from another ring)
            sound::wake();
            (m.spk_seen, m.spk_gap, m.spk_lapped, m.spk_rescued) = (rt::ticks(), 0, 0, 0);
            m.spk_fed = fed_at(pre, 0, part_ticks);
            (m.spk_pos, m.spk_moved) = (usize::MAX, m.spk_seen);
            (m.spk_looks, m.spk_stalest) = (0, 0);
            // (what it ran dry before this song isn't this song's)
            let _ = a.ran_dry();
            m.spk_dry = 0;
            let asked = WANTED.with(Option::take).unwrap_or_else(music_ms);
            let _ = rp_logln!(
                RunLog,
                "music: song {n} to the speaker, {} ms after it was wanted",
                music_ms().wrapping_sub(asked)
            );
        }
        Some(next) => {
            let speaker = a.output() == Some(rp_audio::Output::Speaker);
            m.spk_speaker = speaker;
            let Some(pos) = dma.position() else {
                dma.stop();
                m.spk = None;
                m.stop("stopped: the speaker's engine stalled");
                return;
            };
            // the loop's longest gap between looks (us), and the looks
            // that came after the engine had gone round to a part not
            // yet refilled (a sound repeated: a skip heard), judged by
            // the last refill by either the loop or the sound thread
            // (R779 M1b-2: the loop's own gap alone counted laps the
            // thread had prevented)
            let t = rt::ticks();
            // The engine standing still past two parts' time: stalled
            // where it reads a place at all (os-0038: a game's runner
            // powered the codec and its link off, the OS still held them
            // up, and every song after the game played 0 s, the ring filled
            // once and never read). Audio taken down and the ring let go:
            // the next pass brings the codec and its link up afresh.
            let ring_us = ((ring.len() / 4) as u64 * 1_000_000 / 44_100) as u32;
            // in ticks (3.25 MHz) throughout: their difference wraps clean
            if m.speaker_stalled(pos, t, ring_us / 8 / 4 * 13) {
                dma.stop();
                let _ = a.down();
                m.spk = None;
                let _ = rp_logln!(
                    RunLog,
                    "music: song {n}: the speaker's engine stood still {} ms at {pos}: audio brought down, up again next pass",
                    t.wrapping_sub(m.spk_moved) / 3250
                );
                return;
            }
            let gap = t.wrapping_sub(m.spk_seen) / 13 * 4;
            m.spk_seen = t;
            m.spk_gap = m.spk_gap.max(gap);
            let unfed = t.wrapping_sub(m.spk_fed) / 13 * 4;
            // in 64 bits: 32,768 frames x 1,000,000 wrapped 32 (the ring
            // read as 61 ms, not 743: every look over 54 ms apart was
            // counted a lap, on the device too until 2026-12-14)
            let part_us = ring_us / SPK_PARTS as u32;
            if unfed + part_us >= ring_us {
                m.spk_lapped += 1;
                let _ = rp_logln!(
                    RunLog,
                    "music: the speaker's ring lapped: {} ms unfed, the loop away {} ms, {} parts refilled by the thread, at {} ms",
                    unfed / 1000,
                    gap / 1000,
                    m.spk_rescued,
                    t / 3250
                );
            }
            // R1066: the first ones said with their time, all counted (the
            // very start's own is the ring's, not a skip)
            if a.ran_dry() {
                m.spk_dry += 1;
                if m.spk_dry <= 8 {
                    let _ = rp_logln!(
                        RunLog,
                        "music: the sound chip ran dry at {} ms, the loop away {} ms (R1066)",
                        t / 3250,
                        gap / 1000
                    );
                }
            }
            // the parts the engine has left, refilled in order, a few a pass
            let cur = (pos / part_len).min(SPK_PARTS - 1);
            music_taken(m, a, dma, ring, Some(cur));
            let mut next = next;
            let mut share = speaker::share(speaker::ahead(next, cur), opening);
            // (after a seldom look the whole ring, a part at a time)
            let whole = SLEPT_LONG.with(core::mem::take) && !m.radio && !opening;
            let mut done = 0;
            while next != cur
                && (share > 0
                    || whole
                        && rp_today::naps::fills_on(
                            done,
                            speaker::ahead(next, cur),
                            pen::pending() > 0 || pen::line_down() || pen::keys_now().1 > 0,
                        ))
            {
                share = share.saturating_sub(1);
                done += 1;
                let part = &mut ring[next * part_len..(next + 1) * part_len];
                if m.spk_end > 0 {
                    part.fill(0);
                    m.spk_end -= 1;
                } else {
                    // a live stream's part waits for its sound, unless the
                    // ring has run nearly empty (then it is silent)
                    let must = speaker::ahead(next, cur) <= speaker::LOW;
                    let filled = music_fill(m, part, card, card_tried, speaker, must);
                    if !filled && !must {
                        break;
                    }
                }
                dma.filled(part);
                next = (next + 1) % SPK_PARTS;
                if m.spk_end == 1 {
                    break;
                }
            }
            m.speaker_at(pos, ring.len(), next);
            m.spk_fed = fed_at(next, cur, part_ticks);
        }
    }
    // every song comes out at 44.1 kHz, its own rate converted (R758)
    if m.player.ended() && m.spk_end == 0 && m.spk.is_some() {
        // the last sound plays out: every part once more (silence after
        // it), then the next song
        m.spk_end = SPK_PARTS as u8 + 1;
    }
    if m.spk_end == 1 {
        dma.stop();
        m.spk = None;
        m.spk_end = 0;
        m.stop("ended");
        let next = m.queue.next(true);
        let _ = card
            .as_mut()
            .zip(next)
            .is_some_and(|((c, start), n)| m.start(c, *start, n).is_ok());
    }
}

#[inline(never)]
pub(super) fn music_pass(
    m: &mut Music,
    b: &mut Bt,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    now: u32,
) {
    let t = rt::ticks();
    cost::timed(cost::MUSIC, || music_pass_in(m, b, card, card_tried, now));
    let d = rt::ticks().wrapping_sub(t);
    PASS_COST.with(|c| {
        c.0 = c.0.wrapping_add(d);
        c.1 = c.1.wrapping_add(1);
        c.2 = c.2.max(d);
    });
}

/// R1045: the headset's music pass's CPU since the music's last 10 s
/// line: ticks in all, passes, the worst pass's ticks. Read and cleared
/// there, for the Bluetooth host's ARM against Thumb build (c61c6bf8 built
/// rp-bt and rp-bt-x51v as Thumb).
static PASS_COST: rt::Global<(u32, u32, u32)> = rt::Global::new((0, 0, 0));

/// R1207: docked or not, and the light (%), for the music's 10 s line.
static AROUND: rt::Global<(bool, u8)> = rt::Global::new((false, 0));

/// [`music_pass`]'s work (its time counted for R777).
#[inline(always)]
pub(super) fn music_pass_in(
    m: &mut Music,
    b: &mut Bt,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    now: u32,
) {
    let Some((_, n)) = m.song.as_ref() else {
        return;
    };
    let n = *n;
    if m.paused {
        return;
    }
    // (the time now, not the pass's start: a pass held before this point
    // had handed the stream a time the sound thread was already past)
    let now = now.max(music_ms());
    if b.port.is_none() || !hs_up(b) {
        // The headset gone mid-song: paused, never on to the speaker
        // aloud (docs/research/music-player.md, Android's "becoming
        // noisy"); Play goes on, on the speaker or a headset again.
        // A song begun with no headset is the speaker pass's.
        if m.pace.take().is_some() {
            m.paused = true;
            let _ = rp_logln!(
                RunLog,
                "music: song {n} paused: the headset went at {now} ms"
            );
        }
        return;
    }
    if b.hs.is_some() {
        // A chime has the stream: the music holds and goes on after it.
        m.pace = None;
        return;
    }
    // (a song paused on the speaker goes on here: what the ring kept of it
    // is never played after)
    if m.film.is_none() {
        m.film_kept = None;
    }
    HS_MUSIC_AT.with(|t| *t = Some(now));
    music_read(m, card, card_tried);
    let lead = music_lead(b);
    let Some(port) = b.port.as_mut() else { return };
    // the pace worked on here and kept after the blocks (R763: a song
    // handed over mid-block keeps the stream's pace)
    let mut pace = match m.pace {
        Some(p) => p,
        None => {
            b.hs_idle = None;
            b.svc.resume_sound(port, true);
            m.unsent0 = b.svc.host.unsent;
            rp_player::pace::Pace::new(HS_RATE, lead, now)
        }
    };
    // R764: the volume to the headset: where it keeps its own (AVRCP
    // absolute volume) the stream goes at full scale and the headset
    // makes it soft (the encoder's bits all kept), else scaled here on
    // the codec's taper; its own wheel turned moves the OS's volume
    let absolute = b.svc.sink_volume(port, out_level(m.volume).min(100) as u8);
    if let Some(v) = b.svc.headset_turned() {
        m.volume = u32::from(v);
        let _ = rp_logln!(
            RunLog,
            "music: volume {v} from the headset's own wheel at {now} ms"
        );
    }
    if absolute != m.absolute {
        m.absolute = absolute;
        let _ = rp_logln!(
            RunLog,
            "music: the headset {} the volume (AVRCP absolute volume) at {now} ms",
            if absolute { "keeps" } else { "doesn't keep" }
        );
    }
    let g = if absolute {
        32_767
    } else {
        i32::from(rp_audio::level_gain_q15(out_level(m.volume)))
    };
    if b.svc.probing() {
        pace.hold(now);
    }
    let mut owed = pace.due(now, &mut m.cuts);
    let mut dry = false;
    while owed >= 128 && b.svc.can_play() {
        m.fill += m.player.take(&mut m.pcm[2 * m.fill..]);
        if m.fill < 128 {
            if !m.player.ended() {
                // the window wants the card's next bytes first; a live
                // stream run out at the headset (R873: a quarter second,
                // or short gaps again and again) is held for a larger
                // cushion
                if pace.run_dry(now) {
                    m.player.live_starved();
                }
                m.dry += 1;
                dry = true;
                break;
            }
            // the next song finishes this block (gapless); else silence
            if m.advance(card) {
                continue;
            }
            m.pcm[2 * m.fill..].fill(0);
        }
        rp_player::speaker::mix_tick_pcm(&mut m.mix, &mut m.pcm);
        m.phones.play(&mut m.pcm, g);
        b.svc.play(port, &m.pcm);
        pace.sent(128);
        owed = owed.saturating_sub(128);
        (m.fill, m.blocks) = (0, m.blocks + 1);
        if m.player.ended() {
            break;
        }
    }
    let full = !dry && owed >= 128 && !b.svc.can_play();
    pace.ended(if dry {
        Some(Short::Sound)
    } else if full && !b.svc.probing() {
        Some(Short::Air)
    } else {
        None
    });
    // The level and Wi-Fi's wake go by the air's gaps alone (today-0248:
    // a station with nothing to play took the headset to its lowest level
    // and moved the wake three times, the radio idle)
    let air = pace.gap_of(Short::Air);
    let behind = pace.gap_ms();
    let why = if air > 0 {
        "the air"
    } else if pace.gap_of(Short::Sound) > 0 {
        "no sound ready"
    } else {
        "nobody sent"
    };
    if m.song.is_some() {
        m.pace = Some(pace);
    }
    b.svc.music_pass(port, now, full, air);
    m.full += u32::from(full);
    m.behind_max = m.behind_max.max(behind);
    // R937: this 10 s window's worst lag, for Wi-Fi's wake under it
    WAKE.with(|w| w.2 = w.2.max(air));
    // R866: the moment the music falls behind by most of its lead (the
    // A50 holds 200 ms), what held the sound thread then, once a second
    // at most: the loop's gap since its last pass here, the thread's
    // worst lateness and lock wait so far, its counts (passes, Bluetooth
    // busy, nothing to feed, not due, radio full awake, no samples,
    // radio full dozing).
    let (said, last) = LATE_AT.with(|t| core::mem::replace(t, (t.0, now)));
    if behind * 4 > lead * 3000 / HS_RATE && now.wrapping_sub(said) > 1_000 {
        LATE_AT.with(|t| t.0 = now);
        let w = sound::WORST.with(core::mem::take);
        let c = sound::STATS.with(|s| *s);
        let _ = rp_logln!(
            RunLog,
            "music: {behind} ms behind at {now} ({why}): pass gap {}, thread late {} lock {}; {} {} {} {} {} {} {}",
            now.wrapping_sub(last),
            w[0] / TICKS_MS,
            w[1] / TICKS_MS,
            c[0],
            c[6],
            c[7],
            c[8],
            c[10],
            c[11],
            c[12]
        );
    }
    // Every 10 s: the song's counts so far (R753: a run that ends
    // mid-song still says how it played).
    if now.wrapping_sub(m.logged) >= 10_000 {
        m.logged = now;
        let air = crate::oswifi::air();
        // (combo mode off for the headset's music: 0; on: 1)
        let stage = u8::from(coex_trial().0);
        let _ = rp_logln!(
            RunLog,
            "music: {} s: blk {}, rd {} ({} us), cw {}, full {}, behind {} ms ({}), drop {}, lead {}, bp {} lo {} now {} chg ({}); bufs {} ({}) freed {} in {} reports end {}; chg {} unsn {}; recl {} flush {} lost {}; wifi out {} in {} doze {} coex {} room {}",
            m.player.played() / u64::from(m.player.rate().max(1)),
            m.blocks,
            m.reads,
            m.read_us,
            m.dry,
            m.full,
            behind,
            m.behind_max,
            b.svc.host.unsent.wrapping_sub(m.unsent0),
            lead * 1000 / HS_RATE,
            b.svc.level_at(),
            b.svc.level_now().0,
            b.svc.level_now().1,
            b.svc.level_why(),
            // os-0038: the radio full 2,300 times in 10 s at bitpool 2,
            // after the volume flood: whether buffers were lost
            b.svc.host.room.free(),
            b.svc.host.reserve,
            b.svc.host.freed,
            b.svc.host.reports,
            b.svc.host.room.rescued,
            b.svc.host.modes,
            b.svc.host.unsniffed,
            b.svc.host.reclaimed,
            b.svc.host.flushes,
            b.svc.host.overran,
            air.0.wrapping_sub(m.air0.0),
            air.1.wrapping_sub(m.air0.1),
            air.2,
            stage,
            b.svc.level_room(),
        );
        m.air0 = (air.0, air.1);
        let _ = writeln!(
            RunLog,
            "music: cuts so far: {}; at volume {}, bitpool {}",
            m.cuts,
            m.volume,
            b.svc.level_now().1
        );
        // (kit 21, today-0291: a station chopping a little, its gaps under
        // the 150 ms a line needs, left no trace; and what it had in hand)
        if let Some(p) = m.pace.as_mut() {
            let _ = write!(
                RunLog,
                "music: every gap in 10 s, the short ones too: {}; ",
                p.take_shorts()
            );
            let _ = if m.radio {
                write!(RunLog, "a stream, {} ms in hand", m.player.live_ms())
            } else {
                write!(RunLog, "a song")
            };
            // R1207: what the air was like then (the dock as the battery's
            // last look had it, a minute old at most; the headset's count
            // as the radio last answered, -1 not heard)
            let (docked, light) = AROUND.with(|a| *a);
            let _ = writeln!(
                RunLog,
                "; {}, light {light}%, Wi-Fi channel {} (-1 off, 0 none), the headset on {} of 79 channels",
                if docked { "docked" } else { "off the dock" },
                b.svc.wifi_channel().map_or(-1, i32::from),
                b.svc.host.map.map_or(-1, |(_, _, used, _)| i32::from(used)),
            );
        }
        if let Some((freed, ms)) = b.svc.take_probed() {
            let _ = writeln!(
                RunLog,
                "bluetooth: the headset measured at the start: {freed} pieces in {ms} ms, bitpool {}",
                b.svc.level_now().1
            );
        }
        let p = b.svc.take_pad_air();
        if p.reports > 0 {
            let _ = writeln!(
                RunLog,
                "bluetooth: the controller beside the music: {} reports in 10 s, {} of the radio's pieces each, asked every {} ms (0: never asked)",
                p.reports, p.parts, p.set
            );
        }
        // R1045: the music pass's CPU these 10 s (ticks to us: 4/13)
        let (all, passes, worst) = PASS_COST.with(core::mem::take);
        if passes > 0 {
            let _ = writeln!(
                RunLog,
                "music: the pass's CPU in 10 s: {} us in {passes} passes, {} us a pass, worst {} us (R1045)",
                all / 13 * 4,
                all / passes / 13 * 4,
                worst / 13 * 4,
            );
        }
        // R937: the A50's hopping map as the radio has it now, asked each
        // 10 s and said at the next (the fast rhythm came with the good
        // channels only, bta2dp-0047 to -0049)
        // R937: the radio's rhythm these 10 s: pieces each report freed,
        // and the longest wait between reports while pieces waited
        let pr = core::mem::take(&mut b.svc.host.per_report);
        let _ = writeln!(
            RunLog,
            "bluetooth: the radio's reports: {} freed 1, {} freed 2, {} freed 3 or more; the longest gap between two while pieces waited {} us",
            pr[0],
            pr[1],
            pr[2],
            core::mem::take(&mut b.svc.host.report_gap_us)
        );
        if let Some((st, on, used, bits)) = b.svc.host.map.take() {
            // R1032: the map's channels, and the host's given map, as hex
            // (bit n = 2402 + n MHz): whether a song's lost channels are
            // Wi-Fi's neighbours, the radio's own checks or the headset's
            let given = b.svc.channel_map();
            let _ = writeln!(
                RunLog,
                "bluetooth: the A50's hopping map: status {st}, AFH {on}, {used} of 79 channels in use; map {} given {} ({})",
                Hex10(&bits),
                Hex10(&given),
                rp_bt::a2dp::channels::count(&given),
            );
            if b.svc.refresh_channels(used, now) {
                let _ = writeln!(
                    RunLog,
                    "bluetooth: the hopping map at {used}: every channel outside Wi-Fi's offered again, the radio's checks reset (R1032)"
                );
            }
        }
        if let Some(port) = b.port.as_mut() {
            b.svc.host.ask_map(port);
        }
        if let Some((st, svc, tok, lat)) = b.svc.host.qos.take() {
            let _ = rp_logln!(
                RunLog,
                "bluetooth: QoS asked (guaranteed, {} B/s, {} us): status {st}, service {svc}, {tok} B/s, latency {lat} us",
                rp_bt_x51v::host::QOS_TOKEN_RATE,
                rp_bt_x51v::host::QOS_LATENCY_US,
            );
        }
        // R937: the radio's word on the link's air (packet types up to
        // DH5 asked on every link; the slots and role it took), when it
        // changes
        let air = b.svc.host.air;
        if AIR_SAID.with(|a| core::mem::replace(a, air)) != air {
            // (-1: not heard yet)
            let (ps, pl, pt) = air.0.map_or((-1, -1, -1), |(a, b, c)| {
                (i32::from(a), i32::from(b), i32::from(c))
            });
            let (sl, sn) = air
                .1
                .map_or((-1, -1), |(a, b)| (i32::from(a), i32::from(b)));
            let (rs, rr) = air
                .2
                .map_or((-1, -1), |(a, b)| (i32::from(a), i32::from(b)));
            let _ = rp_logln!(
                RunLog,
                "bluetooth: the air: packet types status {ps} link {pl} types {pt:#x}; most slots link {sl} slots {sn}; role status {rs} role {rr} (0 master)"
            );
        }
        if hs_music() {
            wake_window();
        }
    }
    if m.player.ended() && m.fill == 0 {
        b.svc.music_rest();
        m.stop("ended");
        // the queue's next (R756), if there is one
        let next = card
            .as_mut()
            .is_some_and(|(c, start)| m.go_on(c, *start, true) == Some(Ok(())));
        if !next {
            b.hs_idle = Some(now);
        }
    }
}

/// R856: a connected headset that takes none of the song for three seconds
/// is said, with the speaker offered (629 refused STARTs in today-0164
/// played nothing and said nothing).
#[inline(never)]
fn headset_watch(shell: &mut Shell, m: &mut Music, b: Option<&Bt>, hs: bool, now: u32) {
    use rp_player::untaken::Told;
    // (a chime has the stream: the song isn't due till its end)
    let due = hs
        && m.song.is_some()
        && !m.paused
        && b.is_some_and(|b| b.hs.is_none() && !b.svc.can_play());
    let told = m.untaken.pass(now, due, m.blocks);
    if told == Told::Nothing {
        return;
    }
    shell.headset_silent(told == Told::Silent);
    let (again, refused, why) = b.map_or((0, 0, 0), |b| b.svc.starts());
    let _ = rp_logln!(
        RunLog,
        "music: the headset {} at {now} ms ({again} STARTs again, {refused} refused, code {why})",
        if told == Told::Silent {
            "has taken no sound for 3 s: said, the speaker offered"
        } else {
            "takes the song, or none is due: the note down"
        }
    );
}

/// The music (R708): the song's blocks due, read, decoded, sent; the
/// headset when one is connected, else the speaker (R755).
#[inline(never)]
pub(super) fn music_loop_pass(
    now_ms: u64,
    shell: &mut Shell,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    card: &mut Option<(crate::image::Card, u32)>,
    card_tried: &mut bool,
) {
    // The music (R708): the song's blocks due, read, decoded, sent.
    // The headset when one is connected, else the speaker (R755).
    AROUND.with(|a| {
        *a = (
            shell.battery().is_some_and(|b| b.docked),
            shell.backlight_level(),
        );
    });
    // (R779 M1b-2: its parts held from the sound thread meanwhile)
    sound::with(|p| {
        sound::bt(|mut bt| {
            let sound::Parts {
                music,
                dma: audio_dma,
                ring,
                bell,
                ..
            } = p;
            // (a chime with the ring to itself: a second at most, and a
            // song or a tick waits for its end)
            let ringing = bell.as_ref().is_some_and(|r| r.bell.alone());
            if ringing && music.as_ref().is_some_and(|m| m.audio_lost) {
                // (a game had the codec: nothing of it is left to hear)
                if let Some(dma) = audio_dma.as_mut() {
                    rp_hal_api::DmaRing::stop(dma);
                }
                *bell = None;
            }
            if let Some(m) = music.as_mut() {
                // R763's sleep timer: the music faded down over its last
                // 20 s (the volume's taper is in dB, so a straight ramp of
                // its level is an even fade to the ear), then stopped
                if let Some(t) = m.sleep_at {
                    let left = t.wrapping_sub(now_ms as u32);
                    m.sleep_left = left;
                    if left == 0 || left > 1 << 31 {
                        m.sleep_at = None;
                        m.stop("stopped by the sleep timer");
                        m.volume = m.sleep_volume.take().unwrap_or(m.volume);
                        if let Some(b) = bt.as_deref_mut() {
                            b.hs_idle = Some(now_ms as u32);
                            b.svc.music_rest();
                        }
                    } else if left < SLEEP_FADE_MS {
                        let full = *m.sleep_volume.get_or_insert(m.volume);
                        m.volume = full * left / SLEEP_FADE_MS;
                    }
                }
                // R778: the title bar's volume sheet: what it asked, then
                // what is so (drawn only on a change)
                while let Some(v) = shell.take_volume() {
                    match v {
                        rp_shell::volume::VolAct::Level(l) => {
                            let l = u32::from(l.min(100));
                            m.turn(l);
                            let _ = rp_logln!(
                                RunLog,
                                "music: volume {l} (the title bar) at {now_ms} ms"
                            );
                        }
                        rp_shell::volume::VolAct::Kept(l) => {
                            m.restore_volume(u32::from(l));
                            let _ = rp_logln!(RunLog, "music: volume {l} (as kept) at {now_ms} ms");
                        }
                        rp_shell::volume::VolAct::Speaker(keep) => {
                            m.keep_speaker = keep;
                            // off the headset mid-song: its stream rested,
                            // the speaker's road takes the song on where it is
                            if keep && let Some(b) = bt.as_deref_mut() {
                                if m.pace.take().is_some() {
                                    b.hs_idle = Some(now_ms as u32);
                                    b.svc.music_rest();
                                }
                            }
                            let _ = rp_logln!(
                                RunLog,
                                "music: playing on the {} (the title bar) at {now_ms} ms",
                                if keep { "speaker" } else { "headset" }
                            );
                        }
                    }
                }
                let linked = bt.as_deref().is_some_and(|b| b.port.is_some() && hs_up(b));
                let hs = linked && !m.keep_speaker;
                let level = m.sleep_volume.unwrap_or(m.volume).min(100) as u8;
                shell.set_volume_state(level, linked, hs);
                phones_sound(m, audio.as_mut(), shell.system().sounds.phones);
                if let Some((a, dma)) = audio.as_mut().zip(audio_dma.as_mut()) {
                    tick_before(m, a, dma, now_ms as u32, hs, shell.volume_open());
                }
                match (bt.as_deref_mut(), audio.as_mut().zip(audio_dma.as_mut())) {
                    (Some(b), sp) if hs => {
                        if m.spk.take().is_some()
                            && let Some((_, dma)) = sp
                        {
                            rp_hal_api::DmaRing::stop(dma);
                        }
                        // the volume's tick to the headset (R806); over the
                        // song, into its samples (R850) R857: while the
                        // volume sheet is open with no song, the headset is
                        // held unmuted by silence (the A50 mutes within
                        // moments of quiet, and a 26 ms tick was lost in its
                        // fade back in); a tick replaces the silence at once
                        if m.pace.is_none() && shell.volume_open() && b.hs.is_none() {
                            hs_notes(b, &HOLD, 0, now_ms as u32);
                        }
                        if (b.hs.is_none() || b.hs_fill) && m.take_tick() {
                            let run = b
                                .svc
                                .sink()
                                .is_some_and(|s| s.stage() == rp_bt_x51v::sink::Stage::Streaming);
                            tick_log(u8::from(m.pace.is_none()), run, now_ms as u32);
                            if m.pace.is_some() {
                                m.mix = Some(rp_audio::chime::Chime::new(
                                    &rp_audio::chime::TICK,
                                    HS_RATE,
                                    TICK_AMPLITUDE,
                                ));
                            } else {
                                hs_tick(b, out_level(level.into()), now_ms as u32);
                            }
                        }
                        music_pass(m, b, card, card_tried, now_ms as u32);
                    }
                    (_, Some(_)) if ringing => {}
                    (_, Some((a, dma))) => {
                        let opening = shell.opening_app();
                        music_speaker(m, a, dma, ring, card, card_tried, opening);
                        if m.spk.is_some() {
                            // R850: over the song, into the parts still to
                            // play (the next ones' as they are made)
                            if m.take_tick() {
                                tick_log(2, true, now_ms as u32);
                                tick_over_song(m, dma, ring);
                            }
                        } else if m.tick_on.is_none() && m.take_tick() {
                            tick_log(3, a.is_up(), now_ms as u32);
                            speaker_tick(m, a, dma, ring, now_ms as u32);
                        }
                    }
                    _ if m.song.is_some() && !m.paused => {
                        m.stop("stopped: no headset and no speaker");
                    }
                    _ => {}
                }
                headset_watch(shell, m, bt.as_deref(), hs, now_ms as u32);
            }
        })
    });
}

/// A reminder's chime on its way to the speaker (R819, [`rp_player::bell`]).
pub(super) struct Ringing {
    pub(super) bell: rp_player::bell::Bell,
    tone: u8,
    level: u8,
    /// Asked for, first heard (ms).
    asked: u32,
    heard: Option<u32>,
    /// The speaker's level before the OS's own sound took the user's (R860).
    was: Option<u32>,
    /// Looks that found the sound chip run dry, and the last one's time from
    /// when it was first heard (ms).
    dry: (u32, u32),
}

/// The drivers' test's long sound (`sound.underruns`): 20 s, four notes that
/// hardly fade.
const LONG_TONE: [rp_audio::chime::Note; 4] = {
    const fn five(at_ms: u32) -> rp_audio::chime::Note {
        rp_audio::chime::Note {
            hz: 1568,
            at_ms,
            ms: 5_000,
            level: 32_767,
            tau_ms: 20_000,
        }
    }
    [five(0), five(5_000), five(10_000), five(15_000)]
};

/// Given up this long after it was asked for, never heard (ms): the speaker
/// held by what never lets it go.
const RING_WAIT_MS: u32 = 3_000;

/// A look at the chime sounding: kept ahead of the engine, over silence or
/// the song. `None`: none is sounding; `Some(false)`: it has sounded.
fn ring_look(p: &mut sound::Parts) -> Option<bool> {
    let (r, dma) = p.bell.as_mut().zip(p.dma.as_mut())?;
    let song = p.music.as_ref().and_then(|m| m.spk);
    if song.is_none() && !r.bell.alone() {
        return None;
    }
    let part = p.ring.len() / SPK_PARTS;
    let cur = (rp_hal_api::DmaRing::position(dma)? / part).min(SPK_PARTS - 1);
    r.bell.taken = match p.music.as_ref() {
        Some(m) if song.is_some() => m.spk_taken,
        _ => 0,
    };
    Some(r.bell.look(p.ring, cur, song, |b| {
        rp_hal_api::DmaRing::filled(dma, b);
    }))
}

/// One pass of the chime: the codec brought up a step a pass, its first
/// notes made meanwhile, the engine started; then each look. `false` once it
/// is over, or failed: let go.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn ring_pass(p: &mut sound::Parts, a: &mut rp_audio_x51v::Service<'_>, now: u32) -> bool {
    let wants = p.music.as_ref().is_some_and(|m| m.sounding());
    let song = p.music.as_ref().is_some_and(|m| m.spk.is_some());
    let (Some(r), Some(dma)) = (p.bell.as_mut(), p.dma.as_mut()) else {
        return false;
    };
    let why = if song || r.bell.alone() {
        let _ = r.heard.get_or_insert(now);
        if r.bell.alone() {
            let _ = a.wake();
            if a.ran_dry() {
                r.dry = (r.dry.0 + 1, now.wrapping_sub(r.heard.unwrap_or(now)));
            }
        }
        if ring_look(p) != Some(false) {
            return true;
        }
        None
    } else {
        // (the song it was mixed into stopped: the rest on its own ring)
        if r.bell.over() {
            r.bell.let_go();
        }
        if now.wrapping_sub(r.asked) > RING_WAIT_MS && r.heard.is_none() {
            Some("the speaker never came free")
        } else if wants {
            // (a song about to start: over it, once it has)
            return true;
        } else {
            let up = a.up_step();
            if let Some(m) = p.music.as_mut() {
                m.ring_taken();
            }
            let ready = r.bell.ready(p.ring);
            match up {
                Err(_) => Some("the speaker didn't come up"),
                Ok(Some(_)) if ready => {
                    // (finding 48: the OS's own sound has 11 dB less than
                    // music above 1.5 kHz, where the small speaker sounds
                    // best: that much louder there, never in headphones,
                    // nor past a test's level)
                    if r.tone == OWN_TONE
                        && TEST_VOLUME.is_none()
                        && a.output() == Some(rp_audio::Output::Speaker)
                    {
                        r.level = out_level(own_level(u32::from(r.level))) as u8;
                        let _ = a.set_level(u32::from(r.level));
                    }
                    if rp_hal_api::DmaRing::start(dma, rp_drv_pxa_i2s::TX_PORT, p.ring) {
                        r.bell.started();
                        // (what it ran dry before isn't this sound's)
                        let _ = a.ran_dry();
                        let _ = r.heard.get_or_insert(now);
                        return true;
                    }
                    Some("the speaker's ring was refused")
                }
                _ => return true,
            }
        }
    };
    let Some(r) = p.bell.take() else { return false };
    let alone = r.bell.alone();
    if let Some(was) = r.was {
        let _ = a.set_level(was);
    }
    if alone && let Some(dma) = p.dma.as_mut() {
        rp_hal_api::DmaRing::stop(dma);
    }
    let _ = rp_logln!(
        RunLog,
        "sound: tone {} at {}% {} {} ms after it was asked for, {} ms long, ended at {now} ms{}",
        r.tone,
        r.level,
        if why.is_none() {
            "played from"
        } else {
            "FAILED"
        },
        r.heard.unwrap_or(now).wrapping_sub(r.asked),
        now.wrapping_sub(r.heard.unwrap_or(now)),
        match why {
            Some(w) => w,
            None if alone => "",
            None => " (over the song)",
        }
    );
    if super::GROUP_TEST || r.dry.0 != 0 {
        let _ = rp_logln!(
            RunLog,
            "sound: the chip ran dry {} times in it, the last {} ms in",
            r.dry.0,
            r.dry.1
        );
    }
    p.tune = r.bell.into_voice().into_tune().or(p.tune.take());
    if r.tone == OWN_TONE
        && let Some(t) = p.tune.as_ref()
    {
        // (finding 48: "played" said only that the ring ran)
        let _ = rp_logln!(
            RunLog,
            "sound: tone 7's loudest sample {} of 32768, {} frames not decoded, {} left",
            t.peak,
            t.bad,
            t.left()
        );
    }
    false
}

/// The chime dropped: the audio goes to a game, or a game took it down.
pub(super) fn ring_drop(p: &mut sound::Parts) {
    if let Some(r) = p.bell.take() {
        if r.bell.alone()
            && let Some(dma) = p.dma.as_mut()
        {
            rp_hal_api::DmaRing::stop(dma);
        }
        p.tune = r.bell.into_voice().into_tune().or(p.tune.take());
    }
}

/// The level 10 dB over `level` on the codec's taper (`40 log10`, so 1.78
/// times it), at most its 0 dB; 0 stays silent.
const fn own_level(level: u32) -> u32 {
    let l = level * 16 / 9;
    if l > 100 { 100 } else { l }
}

/// The run log's number for the OS's own sound, past the alerts' tones.
const OWN_TONE: u8 = 7;

/// The OS's own sound begun (R860: `mp3`, as it starts or as it stops) at
/// the user's volume: to the headset if one is connected, else on the
/// speaker or the wired headphones, as a chime is (nothing waits for it).
/// Not over a song. Whether it was begun.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn own_sound(mp3: &'static [u8], a: &mut rp_audio_x51v::Service<'_>, now: u32) -> bool {
    let (tune, volume) = sound::with(|p| {
        let m = p.music.as_ref();
        let quiet = m.is_none_or(|m| !m.sounding());
        ring_drop(p);
        (
            p.tune.take_if(|_| quiet && p.dma.is_some()),
            p.music.as_ref().map_or(0, |m| m.volume),
        )
    });
    let Some(tune) = tune else {
        return false;
    };
    let level = out_level(volume.min(TEST_VOLUME.unwrap_or(100)));
    let tune = sound::bt(|b| match b {
        Some(b) if hs_up(b) => {
            // (a headset that keeps its own volume is told it)
            let own = b
                .port
                .as_mut()
                .is_some_and(|port| b.svc.sink_volume(port, level as u8));
            let gain = if own {
                1 << 15
            } else {
                rp_audio::level_gain_q15(level) as u16
            };
            tune.play(mp3, gain);
            hs_voice(b, Voice::Tune(tune), now);
            None
        }
        _ => Some(tune),
    });
    if let Some(tune) = tune {
        tune.play(mp3, 1 << 15);
        let was = Some(a.level());
        let _ = a.set_level(level);
        sound::with(|p| {
            p.bell = Some(Ringing {
                bell: rp_player::bell::Bell::new(Voice::Tune(tune)),
                tone: OWN_TONE,
                level: level as u8,
                asked: now,
                heard: None,
                was,
                dry: (0, 0),
            });
        });
    } else {
        let _ = rp_logln!(
            RunLog,
            "sound: tone {OWN_TONE} at {level}% to the headset at {now} ms"
        );
    }
    true
}

/// A look at what sounds on the speaker, from outside the loop's own pass
/// (R860: while the OS's start or way out is drawn). Whether anything does.
pub(super) fn ring_step(a: &mut rp_audio_x51v::Service<'_>, now: u32) -> bool {
    sound::with(|p| p.bell.is_some() && ring_pass(p, a, now))
}

/// Whether a film with a sound is open, as [`film::sound_pass`] found it.
/// Not the player's own stream of it: that ends at every seek and turn, and
/// the codec went to sleep in each (emu-videos, 2026-12-25).
pub(super) static FILM_OPEN: rt::Global<bool> = rt::Global::new(false);
/// When the speaker was last found wanted and still (ms).
static WANTED: rt::Global<Option<u32>> = rt::Global::new(None);

/// A reminder's chime on the speaker (or the headset's stream, M6b), and
/// the codec put to sleep once quiet its idle time (never while a song
/// plays on the speaker, R755). Whether a chime is on its way or sounding.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn chime_pass(
    sound_now: &Option<rp_shell::apps::Sound>,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    recording: &mut Recording,
    card: &mut Option<(crate::image::Card, u32)>,
    dark: bool,
    now_ms: u64,
) -> bool {
    music_event(recording, card, now_ms);
    super::film::event(recording, card, now_ms);
    if let Some(at) = TICK_HEARD.with(Option::take) {
        let [lo, hi] = TICK_AMPLITUDE.to_le_bytes();
        rec_event(
            &mut *recording,
            card,
            u64::from(at),
            rp_capture::event::SOUND,
            &[TICK_TONE, lo, hi],
        );
    }
    let Some(a) = audio.as_mut() else {
        return false;
    };
    let now = now_ms as u32;
    if let Some(sound) = *sound_now {
        // The alert's own tone at its level (an alarm rises from a fifth to
        // full over 30 s, R411), under the image's level.
        let level =
            (u32::from(CHIME_AMPLITUDE) * u32::from(sound.level.clamp(1, 100)) / 100).max(1) as u16;
        // R620: the recording's sound, rebuilt by LegacySync (3 bytes;
        // through the recorder's one shared path, no copy of its own)
        let [lo, hi] = level.to_le_bytes();
        rec_event(
            &mut *recording,
            card,
            now_ms,
            rp_capture::event::SOUND,
            &[sound.tone.min(5), lo, hi],
        );
        sound::with(|p| {
            if p.dma.is_none() {
                return;
            }
            // what still sounds makes way: the last chime, a volume's tick
            // (R806)
            ring_drop(p);
            if let Some((_, was)) = p.music.as_mut().and_then(|m| m.tick_on.take()) {
                if let Some(dma) = p.dma.as_mut() {
                    rp_hal_api::DmaRing::stop(dma);
                }
                let _ = a.set_level(was);
            }
            let tone = if super::GROUP_TEST && sound.tone == 6 {
                &LONG_TONE
            } else {
                &rp_audio::chime::TONES[usize::from(sound.tone).min(5)]
            };
            p.bell = Some(Ringing {
                bell: rp_player::bell::Bell::new(Voice::notes(
                    tone,
                    rp_audio::LINK_RATE.hz(),
                    level,
                )),
                tone: sound.tone,
                level: sound.level,
                asked: now,
                heard: None,
                was: None,
                dry: (0, 0),
            });
        });
    }
    let ringing = sound::with(|p| p.bell.is_some() && ring_pass(p, a, now));
    // (The codec sleeps once it has been quiet its idle time.)
    // (Not while a song plays on the speaker, R755; and its quiet time from
    // when that ends: counted from its first part, every pause and every
    // seek in a film past 5 s put the codec to sleep at once, and the sound
    // waited for its supply, its jack and its amplifier again.)
    // (Nor in the sound test: the emulator starts its recording over when
    // the codec powers up again, R819.)
    // (A film just shut, or the light just off, with nothing to sound: now.)
    let mut look = sound::with(|p| {
        p.music
            .as_ref()
            .map_or_else(Default::default, |m| rp_audio::Look {
                sounds: m.spk.is_some(),
                wants: m.song.is_some() && !m.paused,
                ..Default::default()
            })
    });
    look.sounds |= ringing;
    look.film = FILM_OPEN.with(|o| *o);
    look.dark = dark;
    if look.sounds || !super::SOUND_TEST {
        a.look(look);
    }
    ringing
}

/// Something moves on screen as a question is answered.
pub(super) static BRISK: rt::Global<bool> = rt::Global::new(false);

/// A piece of a picture while something moves: about 8 ms of decoding, and
/// more than the longest block group a JPEG can hold (six blocks of 64
/// values of 26 bits, 1.2 KB), so each moves the picture on.
const SMALL: usize = 4 + 2048;

/// A piece of a picture read into `out` by `read`: only what the app decodes
/// of it at a go, so nothing is read off the card to be read again. The first
/// must hold every header: a small piece does (a 158 KB cover was read whole,
/// 125 ms, for its first 7 KB, today-0138), and all `out` holds is read when
/// the picture's headers are longer. While something moves on screen
/// ([`BRISK`]) a piece is [`SMALL`]: 7 KB held the loop 28-38 ms of
/// decoding, two frames missed (today-0142), and an album's cover is 6 KB
/// whole, so its first piece is small too where that holds its headers
/// (22-45 ms of one amid a drag, today-0144).
#[inline(never)]
#[optimize(size)]
fn picture_piece(
    later: bool,
    out: &mut [u8],
    read: &mut dyn FnMut(&mut [u8]) -> Result<usize, &'static str>,
) -> Result<usize, &'static str> {
    const ROOM: usize = 4 + rp_pim::jpeg::PACE + 1024;
    let first = if BRISK.with(|b| *b) { SMALL } else { ROOM };
    for room in [first, ROOM] {
        let room = out.len().min(room);
        let n = read(&mut out[..room])?;
        if later
            || n < room
            || !out[4..n].starts_with(&[0xFF, 0xD8])
            || rp_pim::jpeg::headers_whole(&out[4..n])
        {
            return Ok(n);
        }
    }
    read(out)
}

/// R1032: a 10-byte channel map as hex, channel 0's byte first.
struct Hex10<'a>(&'a [u8; 10]);
impl core::fmt::Display for Hex10<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}
