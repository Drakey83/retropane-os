//! The music player and the sound thread (R787a, out of main.rs): the
//! song the OS plays, its card reads and the song cache, the speaker's
//! and the headset's feeds, storage's job in the loop's sleeps, and the
//! sound thread that steps in when the loop is late (R779 M1b).

#[allow(clippy::wildcard_imports)]
use super::*;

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
        let _ = writeln!(RunLog, "bluetooth: the search ended for the game's sound");
    }
    b.svc.resume_sound(port);
    let t0 = rt::ticks();
    let at = b.scratch.len().saturating_sub(8192);
    while !b
        .svc
        .sink()
        .is_some_and(|s| s.stage() == rp_bt_x51v::sink::Stage::Streaming)
        && rt::ticks().wrapping_sub(t0) < 400 * 3250
    {
        let ms = rt::ticks() / 3250;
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
        let _ = writeln!(
            RunLog,
            "game: the headset's stream didn't start: the speaker plays"
        );
        return 0;
    };
    *out = r;
    let _ = writeln!(
        RunLog,
        "game: the headset's stream handed to the game ({} ms to start)",
        rt::ticks().wrapping_sub(t0) / 3250
    );
    r.len()
}

/// M7b: the headset's stream back from the game: its numbers carried
/// on, or closed as the game's record says.
#[inline(never)]
pub(super) fn hs_from_game(b: &mut Bt, back: &[u8], now: u32) {
    let Some(port) = b.port.as_mut() else { return };
    let ok = b.svc.hand_back(port, back);
    let stop = rp_bt::handover::Handed::from_bytes(back).and_then(|h| h.stop);
    let _ = writeln!(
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
    let tone = &rp_audio::chime::TONES[tone.min(5)];
    b.hs = Some((rp_audio::chime::Chime::new(tone, HS_RATE, level), now, 0));
    b.hs_idle = None;
    if let Some(port) = b.port.as_mut() {
        b.svc.resume_sound(port);
    }
}

/// One pass of the headset's sound: the frames due by now (plus the
/// lead) encoded and sent while the radio has room, never waiting; the
/// stream paused once quiet for [`HS_PAUSE_MS`].
#[inline(never)]
pub(super) fn hs_pass(b: &mut Bt, now: u32) {
    let Some(port) = b.port.as_mut() else { return };
    let Some((chime, start, sent)) = b.hs.as_mut() else {
        if let Some(t) = b.hs_idle
            && now.wrapping_sub(t) > HS_PAUSE_MS
        {
            b.svc.pause_sound(port);
            b.hs_idle = None;
        }
        return;
    };
    let due = now.wrapping_sub(*start).saturating_mul(HS_RATE / 1000) + HS_LEAD;
    let mut pcm = [0i16; 2 * 128];
    let mut ended = false;
    while *sent < due && b.svc.can_play() {
        for f in pcm.chunks_exact_mut(2) {
            let v = chime.next().unwrap_or_else(|| {
                ended = true;
                0
            });
            f[0] = v as i16;
            f[1] = (v >> 16) as i16;
        }
        b.svc.play(port, &pcm);
        *sent += 128;
        if ended {
            break;
        }
    }
    // the play judged for the headset's learned level (M6c): the radio
    // full while music was due, how far the music is behind
    let behind = due.saturating_sub(HS_LEAD + *sent) / (HS_RATE / 1000);
    let full = *sent < due && !ended && !b.svc.can_play();
    b.svc.music_pass(now, full, behind);
    if ended {
        b.svc.music_rest();
        let (dma, faults) = port.tx.as_ref().map_or((0, 0), |t| (t.sent, t.faults));
        let _ = writeln!(
            RunLog,
            "bluetooth: the chime sent to the headset, {sent} frames (sends by DMA: {dma} packets, {faults} faults; {} sends stuck with the radio ready and given up, {} ms waited on its CTS; the link's mode changed {} times, last {:?} (mode, slots), {} times taken out of sniff, {} times let doze between sounds; a queued send waited {} us at most between looks at the queue, {} pieces freed)",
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

/// The music player's part in the OS's loop (R708 step 5): the song
/// open, its pace to the headset, the block being filled, and what the
/// run's log says of it.
pub(super) struct Music {
    pub(super) player: &'static mut rp_today::music::Player,
    /// The song read ahead into RAM (R779 M1b).
    pub(super) cache: rp_today::songcache::SongCache<'static>,
    /// The song playing and its number in the card's list.
    pub(super) song: Option<(rp_today::cardfiles::Opened, u8)>,
    pub(super) paused: bool,
    /// None until the stream's first block (and after a hold: a chime,
    /// a pause), so the count starts from then.
    pub(super) pace: Option<rp_today::music::Pace>,
    pub(super) pcm: [i16; 2 * 128],
    pub(super) fill: usize,
    /// The song's log: card reads and the longest (us), passes with
    /// sound owed and none decoded (the card late), blocks sent.
    pub(super) reads: u32,
    pub(super) read_us: u32,
    pub(super) dry: u32,
    pub(super) blocks: u32,
    /// R753's music mode: passes that found the radio's buffers full
    /// with sound owed, the most behind real time (ms), the packets the
    /// radio dropped since the song began (the host's count then), and
    /// when the song's counts were last written.
    pub(super) full: u32,
    pub(super) behind_max: u32,
    pub(super) unsent0: u32,
    pub(super) logged: u32,
    /// R755's speaker road: the ring's half filled next while the
    /// speaker plays (None: it doesn't), and the halves still to play
    /// out once the song has ended (0: not ending).
    pub(super) spk: Option<usize>,
    pub(super) spk_end: u8,
    /// R778: the sound kept on the speaker with a headset connected
    /// (the title bar's PLAYING ON).
    pub(super) keep_speaker: bool,
    /// R769: the speaker's last look (ticks), the longest gap between
    /// looks (us), and the looks after the engine had lapped the ring.
    pub(super) spk_seen: u32,
    pub(super) spk_gap: u32,
    pub(super) spk_lapped: u32,
    /// R779 M1b-2: the sound thread's rescues (parts it refilled with
    /// the loop away), and whether the ring goes to the speaker (its
    /// tuning applies: the loop's audio service says, each look).
    pub(super) spk_rescued: u32,
    /// (R779 M1b-2) the sound thread's looks at the speaker, and the most
    /// parts it saw stale
    pub(super) spk_looks: u32,
    pub(super) spk_stalest: u8,
    /// R779 M1b-3: blocks the sound thread sent to the headset with
    /// the loop away, this song
    pub(super) hs_rescued: u32,
    /// R779 M2: the song's card reads done by storage's worker in the
    /// loop's sleeps (the rest the loop's, when the player would wait)
    pub(super) idle_reads: u32,
    /// When the ring was last refilled, by the loop or the thread.
    pub(super) spk_fed: u32,
    pub(super) spk_speaker: bool,
    /// What plays next (R756: the Music app's order, shuffle, repeat),
    /// kept here so songs go on while the app is closed.
    pub(super) queue: &'static mut rp_today::queue::Queue,
    /// The music's volume (R764), 0-100 on the codec's taper: the
    /// speaker's codec level, a headset's sample gain the same loudness.
    pub(super) volume: u32,
    /// The headset keeps the volume itself (AVRCP absolute volume).
    pub(super) absolute: bool,
    /// R763's sleep timer: when the music stops (ms), its last
    /// [`SLEEP_FADE_MS`] faded down.
    pub(super) sleep_at: Option<u32>,
    /// The volume before the sleep timer's fade (given back after).
    pub(super) sleep_volume: Option<u32>,
    /// The sleep timer's ms left at the last pass (for the state).
    pub(super) sleep_left: u32,
    /// R763's volume leveling (ReplayGain): 0 by song, 1 by album,
    /// 2 off (the Music app's Settings, told by `level n`).
    pub(super) level: u8,
    /// R763's speaker tuning: the X51v speaker's curve, on that road
    /// alone (the headphones' jack and a headset never hear it).
    pub(super) spk_eq: rp_today::music::Eq,
    /// R763's internet radio: a station plays (song number
    /// [`RADIO`]), or why the last one stopped, for the app.
    pub(super) radio: bool,
    pub(super) radio_why: Option<crate::osradio::Why>,
}

/// R753's music mode: the loop's longest sleep while a song plays (a
/// 128-sample block is 2.9 ms at 44.1 kHz: the radio's buffers are
/// refilled about as fast as it frees them).
pub(super) const MUSIC_WAKE_MS: u32 = 4;

pub(super) static MUSIC: rt::Slot<rp_today::music::Player> = rt::Slot::new();
pub(super) static QUEUE: rt::Slot<rp_today::queue::Queue> = rt::Slot::new();

impl Music {
    pub(super) fn new(
        player: &'static mut rp_today::music::Player,
        queue: &'static mut rp_today::queue::Queue,
        cache: &'static mut [u8],
    ) -> Self {
        Self {
            player,
            cache: rp_today::songcache::SongCache::new(cache),
            song: None,
            paused: false,
            pace: None,
            pcm: [0; 2 * 128],
            fill: 0,
            reads: 0,
            read_us: 0,
            dry: 0,
            blocks: 0,
            full: 0,
            behind_max: 0,
            unsent0: 0,
            logged: 0,
            spk: None,
            keep_speaker: false,
            spk_end: 0,
            spk_seen: 0,
            spk_gap: 0,
            spk_lapped: 0,
            spk_rescued: 0,
            spk_looks: 0,
            spk_stalest: 0,
            hs_rescued: 0,
            idle_reads: 0,
            spk_fed: 0,
            spk_speaker: false,
            queue,
            volume: CHIME_LEVEL,
            absolute: false,
            sleep_at: None,
            sleep_volume: None,
            sleep_left: 0,
            level: 0,
            spk_eq: rp_today::music::Eq::OFF,
            radio: false,
            radio_why: None,
        }
    }

    /// Song `n` of the card's list from its start.
    pub(super) fn start(&mut self, card: &mut Card, at: u32, n: u8) -> Result<(), &'static str> {
        self.end_radio();
        self.radio_why = None;
        rp_hal_x51v::cardsink::settle_sd();
        let song = rp_today::cardfiles::open(&mut *card, at, b"mus", usize::from(n))?;
        self.player.open(song.size);
        self.cache.begin(u64::from(song.size));
        // R763: ReplayGain as Settings asks (0 by song, 1 by album,
        // 2 off), from the song's tags read once here
        let g = if self.level >= 2 {
            4096
        } else {
            rp_today::cardfiles::gain_of(&mut *card, at, &song).q12(self.level == 1)
        };
        self.player.set_gain(g);
        let _ = writeln!(
            RunLog,
            "music: song {n} opened, {} bytes, gain {}/4096",
            song.size, g
        );
        self.song = Some((song, n));
        (self.paused, self.pace, self.fill) = (false, None, 0);
        (self.reads, self.read_us, self.dry, self.blocks) = (0, 0, 0, 0);
        (self.full, self.behind_max, self.logged, self.spk_end) = (0, 0, 0, 0);
        Ok(())
    }

    /// R763's gapless playback: the song ended and the queue has one
    /// after it, started in its place at once, so the speaker's ring and
    /// the headset's stream never stop or drain between songs (the
    /// block being filled and the stream's pace kept). Whether it did.
    pub(super) fn advance(&mut self, card: &mut Option<(Card, u32)>) -> bool {
        // a station has no next: the queue waits for its own Play
        if self.radio || !self.queue.has_next() {
            return false;
        }
        let (fill, pace) = (self.fill, self.pace);
        self.stop("ended");
        let next = self.queue.next(true);
        let ok = card
            .as_mut()
            .zip(next)
            .is_some_and(|((c, start), n)| self.start(c, *start, n).is_ok());
        if ok {
            (self.fill, self.pace) = (fill, pace);
        }
        ok
    }

    /// The song over or stopped: what its play was, in the run's log.
    pub(super) fn stop(&mut self, why: &str) {
        if let Some((_, n)) = self.song.take() {
            let _ = writeln!(
                RunLog,
                "music: song {n}'s cache (R779 M1b): {} served from RAM, {} waited on the card",
                self.cache.served, self.cache.missed
            );
            let _ = writeln!(
                RunLog,
                "music: song {n} {why}: {} s played from {} Hz, {} blocks sent, {} card reads (longest {} us), {} passes waited on the card, {} found the radio full, {} ms behind at most, {} frames skipped; the speaker's longest gap between looks {} us, {} looks after its ring had lapped, {} parts refilled by the sound thread ({} looks, {} parts stale at most), {} headset blocks sent by it; {} of the card reads in the loop's sleeps (storage's worker)",
                self.player.played() / u64::from(self.player.rate().max(1)),
                self.player.source_rate(),
                self.blocks,
                self.reads,
                self.read_us,
                self.dry,
                self.full,
                self.behind_max,
                self.player.skipped(),
                self.spk_gap,
                self.spk_lapped,
                self.spk_rescued,
                self.spk_looks,
                self.spk_stalest,
                self.hs_rescued,
                self.idle_reads
            );
        }
        (
            self.paused,
            self.pace,
            self.fill,
            self.hs_rescued,
            self.idle_reads,
        ) = (false, None, 0, 0, 0);
        self.end_radio();
    }

    /// R763: station `url` played in place of any song (the app's Open
    /// URL); a refusal kept for the app to say.
    pub(super) fn radio(&mut self, url: &[u8]) {
        self.stop("changed");
        self.radio_why = None;
        if !crate::oswifi::is_on() {
            self.radio_why = Some(crate::osradio::Why::NoWifi);
            return;
        }
        if let Err(w) = crate::osradio::open(url) {
            self.radio_why = Some(w);
            return;
        }
        self.player.open(u64::MAX);
        self.player.set_gain(4096);
        self.song = Some((rp_today::cardfiles::Opened::stream(), RADIO));
        self.radio = true;
        (self.reads, self.read_us, self.dry, self.blocks) = (0, 0, 0, 0);
        (self.full, self.behind_max, self.logged, self.spk_end) = (0, 0, 0, 0);
        let _ = writeln!(
            RunLog,
            "music: a station asked for ({} bytes of URL)",
            url.len()
        );
    }

    /// The station's connection let go, if one played.
    pub(super) fn end_radio(&mut self) {
        if core::mem::take(&mut self.radio) {
            crate::osradio::close();
        }
    }

    /// The state as the page reads it: `P` playing, `H` held (paused)
    /// or `S` stopped; the song's number; seconds played; thousandths
    /// of the file gone.
    pub(super) fn state(&self, out: &mut [u8]) -> usize {
        let mut w = rp_app::Bytes::new(out);
        let _ = match self.song.as_ref() {
            Some((_, n)) => {
                // the meters as eight hex digits (R708), silent held
                let m = if self.paused {
                    [0; 8]
                } else {
                    self.player.meters()
                };
                let mut hex = [b'0'; 8];
                for (h, v) in hex.iter_mut().zip(m) {
                    *h = b"0123456789abcdef"[usize::from(v & 15)];
                }
                let (shuffle, repeat) = self.queue.modes();
                writeln!(
                    w,
                    "{} {n} {} {} {} {} {} {}",
                    if self.paused { 'H' } else { 'P' },
                    self.player.played() / u64::from(self.player.rate().max(1)),
                    self.player.part(),
                    core::str::from_utf8(&hex).unwrap_or("00000000"),
                    u8::from(shuffle),
                    repeat as u8,
                    self.player.secs()
                )
            }
            None => {
                let (shuffle, repeat) = self.queue.modes();
                writeln!(w, "S {} {}", u8::from(shuffle), repeat as u8)
            }
        };
        // R756: the queue as the second line, "Q at" and each song's
        // number in two hex digits, for the app's Up Next.
        let (order, at) = self.queue.order();
        let _ = write!(w, "Q {at} ");
        for n in order {
            let _ = write!(w, "{n:02x}");
        }
        let _ = writeln!(w);
        // R763: a station's line: `R c` connecting, `R p name<TAB>title`
        // playing, `R f why status` stopped
        if self.radio {
            let (mut name, mut title) = ([0u8; 48], [0u8; rp_today::stream::TITLE_MAX]);
            let (nn, tn) = crate::osradio::names(&mut name, &mut title);
            let _ = match crate::osradio::now() {
                crate::osradio::Now::Playing => writeln!(
                    w,
                    "R p {}\t{}",
                    core::str::from_utf8(&name[..nn]).unwrap_or(""),
                    core::str::from_utf8(&title[..tn]).unwrap_or("")
                ),
                _ => writeln!(w, "R c"),
            };
        } else if let Some(why) = self.radio_why {
            let (k, status) = radio_code(why);
            let _ = writeln!(w, "R f {k} {status}");
        }
        // R764: the volume, a line of its own
        let _ = writeln!(w, "V {}", self.sleep_volume.unwrap_or(self.volume));
        // R763: the sleep timer's minutes left, rounded up
        if self.sleep_at.is_some() {
            let _ = writeln!(w, "Z {}", self.sleep_left.div_ceil(60_000));
        }
        w.len()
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
        let song = rp_today::cardfiles::song(&mut *card, at, n)?;
        let _ = writeln!(
            RunLog,
            "music: song {n} says {} + {} + {} bytes of title, artist and album; a cover of {} bytes; found in {} us",
            song.tags.title.get().len(),
            song.tags.artist.get().len(),
            song.tags.album.get().len(),
            song.cover().map_or(0, |c| c.0),
            rt::ticks().wrapping_sub(t0) / 13 * 4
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
pub(super) static SONG_INFO: rt::Slot<SongInfo> = rt::Slot::new();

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

/// [`card_asked`]'s work (its time counted for R777).
#[inline(always)]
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
        (b"CARDPLSDROP", Some(k)) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::playlist_drop(&mut *c, start, k).map(|()| 0)
        }
        // The Music app's library (R756): "from", a page of songs' words.
        (b"CARDLIB", _) => {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::library(&mut *c, start, number.unwrap_or(0), out)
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
            rp_today::cardfiles::read(&mut *c, start, kind, k, offset, out)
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
        (b"CARDSONG" | b"CARDCOVER" | b"CARDKEEP" | b"CARDPICK", Some(k)) => {
            song_ask(info, c, start, what, k, rest, out, body)
        }
        (b"CARDPACK", _) => {
            // One of the system's own picture files (O3b: Settings'
            // wallpaper tiles, a desktop's icons), by stem; any other
            // stem refused, so no app reads another's file this way
            // (security.md).
            match <[u8; 5]>::try_from(words) {
                Ok(stem) if rp_today::system_pack(&stem) => match read_pack(c, start, stem, out) {
                    Some(n) => {
                        game_icons(c, start, stem, out, n, room);
                        Ok(n)
                    }
                    None => Err("not on the card"),
                },
                _ => Err("not a system picture"),
            }
        }
        (b"CARDPUT", _) => {
            // The body a piece at a time from the app, each staged on
            // the card and linked whole at the end
            // (cardfiles::put_from): no file need fit the pool.
            let (scratch, piece) = out.split_at_mut(rp_today::cardfiles::SCRATCH);
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::cardfiles::put_from(&mut *c, start, rest, len, scratch, piece, body)
                .map(|()| 0)
        }
        _ => Err("not a card question"),
    }
}

/// The page's asks about a song (R749), out of the loop's own body:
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
        b"CARDCOVER" => {
            rp_hal_x51v::cardsink::settle_sd();
            let s = song_of(info, card, at, k)?;
            rp_today::cardfiles::cover_piece(&mut *card, at, s, second.unwrap_or(0), out)
        }
        _ => {
            let n = second.ok_or("no such song")? as usize;
            let (scratch, piece) = out.split_at_mut(rp_today::cardfiles::SCRATCH);
            rp_hal_x51v::cardsink::settle_sd();
            let song = *song_of(info, card, at, n)?;
            // The album has a cover now (or the try failed): the song
            // is found again when next asked about.
            *info = None;
            if what == b"CARDPICK" {
                return rp_today::cardfiles::keep_cover_from(
                    &mut *card, at, &song, k, scratch, piece,
                )
                .map(|()| 0);
            }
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
        let _ = writeln!(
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
    let said = music_ask(m, bt, c, *start, w, now, &mut answer);
    let _ = writeln!(
        RunLog,
        "music: a button's {} -> {}",
        core::str::from_utf8(w).unwrap_or("?"),
        if said.is_ok() { "done" } else { "refused" }
    );
}

/// The page's word to the player (`CARDPLAY`): a number plays that
/// song of the card's list, `pause` holds or goes on, `stop` stops,
/// anything else only asks; the answer is [`Music::state`].
#[inline(never)]
#[optimize(size)]
pub(super) fn music_ask(
    m: &mut Music,
    bt: Option<&mut Bt>,
    card: &mut Card,
    at: u32,
    words: &[u8],
    now: u32,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let number = core::str::from_utf8(words)
        .ok()
        .and_then(|w| w.parse::<u8>().ok());
    let (verb, arg) = match words.iter().position(|&c| c == b' ') {
        Some(i) => (&words[..i], &words[i + 1..]),
        None => (words, &[][..]),
    };
    let arg_n = core::str::from_utf8(arg)
        .ok()
        .and_then(|w| w.parse::<u16>().ok());
    match (number, verb) {
        (Some(n), _) => {
            m.stop("changed");
            // The headset when one is connected, else the speaker
            // (R755: kit os-0026 refused every Play here with "no
            // headset is connected", a check left from before the
            // speaker's road; the loop picks the road each pass).
            // A song outside the queue makes the card's list the queue.
            if !m.queue.go_to(n) {
                let count = rp_today::cardfiles::count(&mut *card, at, b"mus")?;
                let all: [[u8; 2]; rp_today::queue::MAX] = core::array::from_fn(|k| [k as u8, 0]);
                m.queue.set(&all[..count], n, now);
            }
            m.start(card, at, n)?;
        }
        // R756's queue keys: the next song, the one before (this one's
        // start after its first three seconds), the needle moved.
        (_, b"next") => {
            m.stop("skipped");
            if let Some(n) = m.queue.next(false) {
                m.start(card, at, n)?;
            }
        }
        (_, b"back") => {
            let secs = m.player.played() / u64::from(m.player.rate().max(1));
            if m.song.is_some() && secs >= 3 && !m.radio {
                m.player.seek(0);
                m.pace = None;
            } else {
                m.stop("back");
                if let Some(n) = m.queue.back() {
                    m.start(card, at, n)?;
                }
            }
        }
        (_, b"seek") if m.song.is_some() && !m.radio => {
            if m.player.seek(arg_n.unwrap_or(0).min(999)) {
                // the stream's count begins again from here
                m.pace = None;
            }
        }
        (_, b"shuffle") => m.queue.set_shuffle(arg == b"on"),
        (_, b"repeat") => m.queue.set_repeat(match arg {
            b"all" => rp_today::queue::Repeat::All,
            b"one" => rp_today::queue::Repeat::One,
            _ => rp_today::queue::Repeat::Off,
        }),
        (_, b"pause") if m.song.is_some() => {
            m.paused = !m.paused;
            m.pace = None;
            if m.radio {
                crate::osradio::hold(m.paused);
            }
            if let (true, Some(b)) = (m.paused, bt) {
                b.hs_idle = Some(now);
                b.svc.music_rest();
            }
        }
        // R764: "volume n", 0-100 (the speaker's codec follows on its
        // next pass; a headset's gain on its next block)
        // R763's queue editing (Windows Media Player's Queue Up and
        // its Now Playing list's Remove and Clear): "after n a" plays
        // song n (by artist a) next, "add n a" at the end, "drop n"
        // takes it out, "clear" leaves the song playing alone
        (_, b"after" | b"add" | b"drop") => {
            let mut it = arg.split(|&c| c == b' ').map(|w| {
                core::str::from_utf8(w)
                    .ok()
                    .and_then(|w| w.parse::<u8>().ok())
            });
            if let Some(n) = it.next().flatten() {
                let a = it.next().flatten().unwrap_or(0);
                match verb {
                    b"after" => m.queue.play_next(n, a),
                    b"add" => m.queue.add(n, a),
                    _ => {
                        let _ = m.queue.remove(n);
                    }
                }
                let _ = writeln!(
                    RunLog,
                    "music: song {n} {} at {now} ms, the queue {} long",
                    match verb {
                        b"after" => "to play next",
                        b"add" => "added to the queue",
                        _ => "out of the queue",
                    },
                    m.queue.order().0.len()
                );
            }
        }
        (_, b"clear") => m.queue.clear_rest(),
        // R763: "sound n": volume leveling (ReplayGain, from the next
        // song) + 3 x (the equalizer + 4 x the speaker's tuning)
        (_, b"sound") => {
            let n = arg_n.unwrap_or(0).min(23) as u8;
            m.level = n % 3;
            m.player.set_eq(n / 3 % 4);
            m.spk_eq.set(if n / 12 == 1 {
                rp_today::music::SPEAKER_CURVE
            } else {
                0
            });
        }
        // R763: "up n" / "down n", the Now Playing list's Move Up and
        // Move Down
        (_, b"up" | b"down") => {
            if let Some(n) = arg_n.and_then(|n| u8::try_from(n).ok()) {
                let _ = m.queue.shift(n, verb == b"up");
            }
        }
        // R763: the sleep timer, minutes (0 off)
        (_, b"sleep") => {
            let mins = u32::from(arg_n.unwrap_or(0)).min(600);
            m.sleep_at = (mins > 0).then(|| now.wrapping_add(mins * 60_000));
            m.sleep_left = mins * 60_000;
            // a fade under way given back its volume
            if let Some(v) = m.sleep_volume.take() {
                m.volume = v;
            }
            let _ = writeln!(RunLog, "music: the sleep timer {mins} min at {now} ms");
        }
        (_, b"volume") if m.sleep_volume.is_some() => {
            m.sleep_volume = Some(u32::from(arg_n.unwrap_or(22)).min(100));
        }
        (_, b"volume") => {
            if let Some(v) = core::str::from_utf8(arg)
                .ok()
                .and_then(|a| a.parse::<u32>().ok())
            {
                m.volume = v.min(100);
                let _ = writeln!(RunLog, "music: volume {} at {now} ms", m.volume);
            }
        }
        (_, b"stop") => {
            m.stop("stopped");
            if let Some(b) = bt {
                b.hs_idle = Some(now);
                b.svc.music_rest();
            }
        }
        _ => {}
    }
    Ok(m.state(out))
}

/// One pass of the music: the file's next bytes read when the player's
/// window wants them (one read a pass, so the loop is never held for
/// more), the blocks owed by now decoded and sent while the radio has
/// room, never waiting; the next song when this one ends.
#[inline(never)]
/// The song's next bytes from the card, when the player wants them.
pub(super) fn music_read(m: &mut Music, card: &mut Option<(Card, u32)>, card_tried: &mut bool) {
    if m.radio {
        return radio_read(m);
    }
    if m.song.is_none() {
        return;
    }
    if !*card_tried {
        *card_tried = true;
        *card = take_card();
    }
    let Some((c, start)) = card.as_mut() else {
        return;
    };
    // The song read ahead into RAM, a bounded piece, then the player
    // served from RAM only (R779 M1b). Storage's worker reads ahead in
    // the loop's sleeps (M2); the loop reads here only when the player
    // would wait (a jump, the cache under a quarter) or there is no
    // worker. A place not held (a seek, an MP4 table) is read on the
    // second round.
    let urgent = !crate::storage::on() || m.cache.urgent(SONG_LOW);
    for _ in 0..2 {
        if urgent {
            song_ahead(m, c, *start, SONG_PIECE);
        }
        // (an empty read given the player only at the file's end:
        // `Player::fed_from`, os-0030's crash)
        match m.player.fed_from(&mut m.cache) {
            Some(0) => {}
            _ => break,
        }
    }
}

/// R779 M1b: the song cache filled from the card by one bounded piece
/// ([`SONG_PIECE`]), its time kept as the song's card reads.
#[inline(never)]
pub(super) fn song_ahead(m: &mut Music, c: &mut Card, start: u32, most: usize) {
    let Some((song, _)) = m.song.as_ref() else {
        return;
    };
    let Some((at, room)) = m.cache.room(most) else {
        return;
    };
    rp_hal_x51v::cardsink::settle_sd();
    let t0 = rt::ticks();
    let got = rp_today::cardfiles::part(&mut *c, start, song, at, room).unwrap_or(0);
    m.reads += 1;
    m.read_us = m.read_us.max(rt::ticks().wrapping_sub(t0) / 13 * 4);
    m.cache.wrote(got);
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
    crate::storage::lent(card, ahead, until, || cost::sleep_until(until))
}

/// R779 M2: storage's job in the loop's sleeps: a program's file pressed
/// (M3b) first, a piece sized to the time left, then the song read ahead
/// by one bounded piece; whether more is wanted.
pub(super) fn storage_job(
    slot: &mut crate::storage::Slot,
    ahead: &mut Option<crate::storage::Ahead>,
    left: u32,
) -> bool {
    if let Some(a) = ahead.as_mut()
        && a.read.end().is_none()
        && let Some((c, start)) = slot.as_mut()
    {
        pack_ahead_piece(a, c, *start, left);
        return true;
    }
    song_job(slot)
}

/// The card's read rate for program files lately (bytes per 1,000 ticks):
/// 1.6 MB/s to start (os-0030: a 252 KB pack in 150-160 ms).
static PACK_RATE: rt::Global<u32> = rt::Global::new(490);

/// M3b: one piece of the pressed program's file, as much as half the time
/// left reads at the rate measured (the rest for the mount, the lookup and
/// a slow sector), 1 KB to 64 KB: a pen sampled every 5 ms leaves ~4 ms a
/// sleep, a still screen far more.
fn pack_ahead_piece(a: &mut crate::storage::Ahead, c: &mut Card, start: u32, left: u32) {
    let rate = PACK_RATE.with(|r| *r);
    let bytes =
        ((u64::from(left / 2) * u64::from(rate) / 1000) as usize).clamp(1024, 64 * 1024) & !511;
    rp_hal_x51v::cardsink::settle_sd();
    let (t0, before) = (rt::ticks(), a.read.read());
    a.read.step(c, start, a.buf, bytes);
    let (took, got) = (rt::ticks().wrapping_sub(t0).max(1), a.read.read() - before);
    // a full piece measures the rate (a part's short end says less)
    if got == bytes {
        let now = (got as u64 * 1000 / u64::from(took)) as u32;
        PACK_RATE.with(|r| *r = (*r * 3 + now) / 4);
    }
}

/// R779 M2: the song read ahead by one bounded piece; whether more is
/// wanted.
fn song_job(slot: &mut crate::storage::Slot) -> bool {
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
        let reads = m.reads;
        song_ahead(m, c, *start, STORAGE_PIECE);
        if m.reads == reads {
            return false;
        }
        m.idle_reads += 1;
        m.cache.room(1).is_some()
    })
}

/// R763: a station's sound into the player as it asks; a station that
/// stopped (and didn't come back) stops the player, its reason kept.
#[inline(never)]
pub(super) fn radio_read(m: &mut Music) {
    if let crate::osradio::Now::Failed(w) = crate::osradio::now() {
        m.radio_why = Some(w);
        m.stop("the station stopped");
        return;
    }
    if let Some((_, room)) = m.player.wants() {
        let got = crate::osradio::read(room);
        // Nothing come yet is not the station's end (that is `Failed`,
        // above): an empty read would end the player's stream.
        if got > 0 {
            m.reads += 1;
            m.player.got(got);
        }
    }
}

/// R755: `out` (whole stereo frames for the I2S ring) filled with the
/// song's next sound at the music's level, the card read as the player
/// asks; silence where the song has ended or the card is late.
pub(super) fn music_fill(
    m: &mut Music,
    out: &mut [u8],
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    speaker: bool,
) {
    let frames = out.as_chunks_mut::<4>().0;
    let (mut i, mut tries) = (0usize, 0u8);
    while i < frames.len() {
        let want = (frames.len() - i).min(128);
        let got = m.player.take(&mut m.pcm[..2 * want]);
        // R763's speaker tuning: the speaker's own road only
        if speaker {
            m.spk_eq.run(&mut m.pcm[..2 * got]);
        }
        // Full scale: the codec's own level makes the test kit's 5%
        // (`CHIME_LEVEL`), as it does the chime's (R766: the owner, kit
        // os-0028, heard nothing from the speaker; the samples were cut
        // to 5% here as well, about -52 dB in all).
        for (f, lr) in frames[i..i + got].iter_mut().zip(m.pcm.chunks_exact(2)) {
            let (l, r) = (lr[0] as u16, lr[1] as u16);
            *f = (u32::from(r) << 16 | u32::from(l)).to_le_bytes();
        }
        i += got;
        if got < want {
            if m.player.ended() {
                // the next song straight on in the same part (gapless)
                if m.advance(card) {
                    // its first reads are its own tries
                    tries = 0;
                    continue;
                }
                break;
            }
            if tries >= 6 {
                m.dry += 1;
                break;
            }
            tries += 1;
            music_read(m, card, card_tried);
        }
    }
    for f in &mut frames[i..] {
        *f = [0; 4];
    }
    m.blocks += (i / 128) as u32;
}

/// R779 M1b-2 (docs/design/multitasking.md, the owner 2026-12-13: "REAL
/// cleverly done, smart rule 0 multitasking"): the speaker never left
/// starving by a long step of the loop. What others do: Windows Mobile's
/// waveOut runs a driver thread at a high priority fed by the app's
/// buffers, Linux's PipeWire a real-time thread woken by the period
/// interrupt; both refill every period, so the app's own pacing (and a
/// player's gapless change of song) is in the thread. Ours keeps the
/// loop as the player (it reads the card ahead, changes songs gaplessly,
/// keeps the queue) and adds a thread above it that wakes every half
/// part and refills only when the loop is late (three parts or fewer of
/// sound left ahead of the engine, 279 ms): normally it finds nothing to
/// do and costs a wake; in a step like os-0030's 836 ms (an app opened,
/// a song's details read) it refills from the song cache in RAM, the
/// card never touched, and the loop's next pass carries on. The
/// player's parts are shared under a scheduler mutex (priority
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
    /// player or DMA, no speaker ring, the song's state).
    pub static STATS: rt::Global<[u32; 6]> = rt::Global::new([0; 6]);

    /// One more of count `k`.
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
        rp_kernel_os::shell_spawn(PRIORITY, thread, 0, stack)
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
            count(0);
            let next = with(|p| {
                let spk = super::speaker_rescue(p);
                // the headset (M1b-3): only if the loop isn't in
                // Bluetooth's work now (it then feeds it itself)
                let hs = BT.try_with(|b| super::headset_rescue(p, b));
                spk.min(hs.unwrap_or(spk))
            });
            if wake.wait(Some(rt::ticks().wrapping_add(next))) {
                count(2);
            } else {
                count(1);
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
        3 if evs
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
        let _ = writeln!(RunLog, "sound test: headset step {} at {ms} ms", next.0);
    }
    HS_TEST.with(|t| *t = next);
    ask
}

/// R779 M1b-2's emulator check (`SOUND_TEST`): song 0 started at 2 s,
/// the loop held 2,000 ms at 4 s into it (the CPU busy, interrupts on:
/// only the sound thread can refill meanwhile), stopped at 10 s (its
/// line has the counts) and the run ended.
#[inline(never)]
#[optimize(size)]
pub(super) fn sound_test(
    step: &mut (u8, u32),
    now: u32,
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
    back: &mut bool,
) {
    match *step {
        (0, _) if now >= 120_000 && SOUND_TEST_HS && HS_TEST.with(|t| t.0) < 4 => {
            let _ = writeln!(RunLog, "sound test: no headset streaming by {now} ms");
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
                m.start(c, *start, 0)
            });
            let _ = writeln!(
                RunLog,
                "sound test: song 0 started at {now} ms: {started:?}"
            );
            *step = if started.is_ok() { (1, now) } else { (3, now) };
        }
        (1, t) if now.wrapping_sub(t) >= 4_000 => {
            let _ = writeln!(RunLog, "sound test: the loop held 2000 ms from {now} ms");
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
            let st = sound::STATS.with(|s| *s);
            let sc = crate::storage::counts();
            let _ = writeln!(
                RunLog,
                "sound test: storage: {} lends, {} pieces read in them, {} takes waited for a piece ({} us at most), {} put off for time, the worker woke {} times, {} found the card taken back",
                sc[0], sc[1], sc[2], sc[3], sc[4], sc[5], sc[6]
            );
            let (cut, sc) = (rt::cut_counts(), rp_kernel_os::shell_counts());
            let _ = writeln!(
                RunLog,
                "sound test: interrupts into kernel mode: {} cut in, {} with preemption off, {} held off, {} from another mode; the hook ran {} times, {} switches",
                cut[0], cut[1], cut[2], cut[3], sc[0], sc[1]
            );
            let _ = writeln!(
                RunLog,
                "sound test: done at {now} ms; the thread: {} passes, {} waits timed out, {} set, early returns: {} no player or DMA, {} no speaker ring, {} the song's state",
                st[0], st[1], st[2], st[3], st[4], st[5]
            );
            *step = (3, t);
            *back = true;
        }
        (3, t) if now.wrapping_sub(t) >= 1_000 => *back = true,
        _ => {}
    }
}

/// R779 M1b-2: the sound thread's look at the speaker: the parts the
/// engine has left refilled from the song cache when the loop has
/// fallen behind (three parts or fewer of sound ahead), never the card;
/// the ticks until its next look (half a part while a song plays).
pub(super) fn speaker_rescue(p: &mut sound::Parts) -> u32 {
    const IDLE: u32 = 200 * TICKS_MS;
    let ring_len = p.ring.len();
    let part_len = ring_len / SPK_PARTS;
    // in 64 bits: 4,096 frames x 3,250,000 wrapped 32 (the first build
    // woke every 2 ms, not every 46)
    let part_ticks = ((part_len / 4) as u64 * 3_250_000 / 44_100) as u32;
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
        return part_ticks / 2;
    }
    let Some(pos) = rp_hal_api::DmaRing::position(dma) else {
        return part_ticks / 2;
    };
    let cur = (pos / part_len).min(SPK_PARTS - 1);
    // parts the engine has left and the loop hasn't refilled
    let stale = (cur + SPK_PARTS - next) % SPK_PARTS;
    m.spk_stalest = m.spk_stalest.max(stale as u8);
    if SPK_PARTS - stale > 3 {
        return part_ticks / 2;
    }
    let speaker = m.spk_speaker;
    while next != cur {
        let part = &mut p.ring[next * part_len..(next + 1) * part_len];
        if !rescue_fill(m, part, speaker) {
            break;
        }
        rp_hal_api::DmaRing::filled(dma, part);
        m.spk_rescued += 1;
        m.spk_fed = rt::ticks();
        next = (next + 1) % SPK_PARTS;
    }
    m.spk = Some(next);
    part_ticks / 2
}

/// R779 M1b-3: the sound thread's look at the headset: when the loop
/// has left it half its lead (75-150 ms of sound) unfed, the radio's
/// answers read (its sends' credits come back in them; what they ask of
/// the OS kept for the loop) and the blocks due sent from the song
/// cache, never the card; the ticks until the next look.
pub(super) fn headset_rescue(p: &mut sound::Parts, b: &mut Bt) -> u32 {
    const IDLE: u32 = 200 * TICKS_MS;
    const LOOK: u32 = 40 * TICKS_MS;
    let Some(m) = p.music.as_mut() else {
        return IDLE;
    };
    // a song the loop streams to the headset (its pace begun), playing
    let Some(mut pace) = m.pace else {
        return IDLE;
    };
    if m.song.is_none() || m.paused || m.keep_speaker || b.hs.is_some() || !hs_up(b) {
        return IDLE;
    }
    let now = rt::ticks() / TICKS_MS;
    let lead = music_lead(b);
    let mut owed = pace.owed(now);
    if owed < lead / 2 {
        m.pace = Some(pace);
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
        i32::from(rp_audio::level_gain_q15(m.volume))
    };
    let mut tries = 0u8;
    read(b, &mut port);
    reads += 1;
    while owed >= 128 {
        if !b.svc.can_play() {
            if reads >= RADIO_READS {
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
                }
                break;
            }
            tries += 1;
            rescue_feed(m);
            continue;
        }
        for v in &mut m.pcm {
            *v = ((i32::from(*v) * g) >> 15) as i16;
        }
        b.svc.play(&mut port, &m.pcm);
        pace.sent(128);
        owed -= 128;
        (m.fill, m.blocks, m.hs_rescued) = (0, m.blocks + 1, m.hs_rescued + 1);
    }
    b.port = Some(port);
    b.queue_lost += lost.get();
    m.pace = Some(pace);
    LOOK
}

/// R779 M4b: the player fed while the loop is away: a song from its RAM
/// cache, a station from the bytes the Wi-Fi's pass already received (16
/// KiB, a second of a 128 kbit/s station: an app's 450 ms opening plays
/// through), never the card or the network. A station that stopped is
/// the loop's to say and stop.
fn rescue_feed(m: &mut Music) {
    if !m.radio {
        let _ = m.player.fed_from(&mut m.cache);
        return;
    }
    if matches!(crate::osradio::now(), crate::osradio::Now::Failed(_)) {
        return;
    }
    if let Some((_, room)) = m.player.wants() {
        let got = crate::osradio::read(room);
        // nothing come yet is not the station's end (an empty read would
        // end the player's stream)
        if got > 0 {
            m.reads += 1;
            m.player.got(got);
        }
    }
}

/// [`music_fill`] from the song cache alone (the sound thread's: the
/// card is the loop's); false when the song has ended first (the loop
/// changes songs, gaplessly).
pub(super) fn rescue_fill(m: &mut Music, out: &mut [u8], speaker: bool) -> bool {
    if m.player.ended() {
        return false;
    }
    let frames = out.as_chunks_mut::<4>().0;
    let (mut i, mut tries) = (0usize, 0u8);
    while i < frames.len() {
        let want = (frames.len() - i).min(128);
        let got = m.player.take(&mut m.pcm[..2 * want]);
        if speaker {
            m.spk_eq.run(&mut m.pcm[..2 * got]);
        }
        for (f, lr) in frames[i..i + got].iter_mut().zip(m.pcm.chunks_exact(2)) {
            let (l, r) = (lr[0] as u16, lr[1] as u16);
            *f = (u32::from(r) << 16 | u32::from(l)).to_le_bytes();
        }
        i += got;
        if got < want {
            if m.player.ended() || tries >= 2 {
                if !m.player.ended() {
                    m.dry += 1;
                }
                break;
            }
            tries += 1;
            rescue_feed(m);
        }
    }
    for f in &mut frames[i..] {
        *f = [0; 4];
    }
    m.blocks += (i / 128) as u32;
    true
}

/// Where the loop's time goes between frames (R777, the owner
/// 2026-12-13: "is this os still running 60-30 fps?"): os-0030's
/// movements took ~2 ms of drawing a frame yet came 33-57 ms apart,
/// and nothing said where the rest went. Ticks the loop spent asleep,
/// in the music player and answering card asks, counted where each
/// happens (outside the loop's own body, which is at its reach), read
/// by each movement's line as a median-free total over its frames.
pub(super) mod cost {
    use rp_hal_pxa27x::rt;
    /// Ticks asleep, in the music player, in card asks.
    static TICKS: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);
    pub const SLEPT: usize = 0;
    pub const MUSIC: usize = 1;
    pub const CARD: usize = 2;
    /// `f`'s ticks added to counter `k`.
    #[inline(always)]
    pub fn timed<R>(k: usize, f: impl FnOnce() -> R) -> R {
        let t = rt::ticks();
        let r = f();
        let d = rt::ticks().wrapping_sub(t);
        TICKS.with(|c| c[k] = c[k].wrapping_add(d));
        r
    }
    /// The three counters now.
    #[inline(never)]
    pub fn now() -> [u32; 3] {
        TICKS.with(|c| *c)
    }
    /// Asleep until `until` (ticks), counted.
    #[inline(never)]
    pub fn sleep_until(until: u32) {
        timed(SLEPT, || rt::sleep_until(until, || false));
    }
}

/// R755 (the owner, kit os-0025: "the music player should be playable
/// with a headset or on speakers"): the song to the speaker (or the
/// wired headphones, as the jack says) through the I2S ring, looping
/// under the DMA engine; each half refilled as the engine leaves it,
/// never waiting. A 64 KB ring is 372 ms: a pass of the loop up to
/// 186 ms late plays on unbroken.
#[inline(never)]
pub(super) fn music_speaker(
    m: &mut Music,
    a: &mut rp_audio_x51v::Service<'_>,
    dma: &mut dyn rp_hal_api::DmaRing,
    ring: &mut [u8],
    card: &mut Option<(Card, u32)>,
    card_tried: &mut bool,
) {
    cost::timed(cost::MUSIC, || {
        music_speaker_in(m, a, dma, ring, card, card_tried)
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
) {
    if m.song.is_none() || m.paused {
        if m.spk.take().is_some() {
            dma.stop();
        }
        return;
    }
    let n = m.song.as_ref().map_or(0, |s| s.1);
    let part_len = ring.len() / SPK_PARTS;
    // the volume (R764) in the codec: 1 dB steps at zero crossings, no
    // CPU a sample
    if m.spk.is_some() && a.level() != m.volume {
        let _ = a.set_level(m.volume);
    }
    match m.spk {
        None => {
            let _ = a.set_level(m.volume);
            if a.up().is_err() {
                m.stop("stopped: the speaker didn't come up");
                return;
            }
            let speaker = a.output() == Some(rp_audio::Output::Speaker);
            m.spk_speaker = speaker;
            music_fill(m, ring, card, card_tried, speaker);
            dma.filled(ring);
            if !dma.start(rp_drv_pxa_i2s::TX_PORT, ring) {
                m.stop("stopped: the speaker's ring was refused");
                return;
            }
            m.spk = Some(0);
            (m.spk_seen, m.spk_gap, m.spk_lapped, m.spk_rescued) = (rt::ticks(), 0, 0, 0);
            m.spk_fed = m.spk_seen;
            (m.spk_looks, m.spk_stalest) = (0, 0);
            let _ = writeln!(RunLog, "music: song {n} to the speaker");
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
            let gap = t.wrapping_sub(m.spk_seen) / 13 * 4;
            m.spk_seen = t;
            m.spk_gap = m.spk_gap.max(gap);
            let unfed = t.wrapping_sub(m.spk_fed) / 13 * 4;
            // in 64 bits: 32,768 frames x 1,000,000 wrapped 32 (the ring
            // read as 61 ms, not 743: every look over 54 ms apart was
            // counted a lap, on the device too until 2026-12-14)
            let ring_us = ((ring.len() / 4) as u64 * 1_000_000 / 44_100) as u32;
            let part_us = ring_us / SPK_PARTS as u32;
            if unfed + part_us >= ring_us {
                m.spk_lapped += 1;
                let _ = writeln!(
                    RunLog,
                    "music: the speaker's ring lapped: {} ms unfed, the loop away {} ms, {} parts refilled by the thread, at {} ms",
                    unfed / 1000,
                    gap / 1000,
                    m.spk_rescued,
                    t / 3250
                );
            }
            // every part the engine has left, refilled in order
            let cur = (pos / part_len).min(SPK_PARTS - 1);
            let mut next = next;
            while next != cur {
                let part = &mut ring[next * part_len..(next + 1) * part_len];
                if m.spk_end > 0 {
                    part.fill(0);
                    m.spk_end -= 1;
                } else {
                    music_fill(m, part, card, card_tried, speaker);
                }
                dma.filled(part);
                next = (next + 1) % SPK_PARTS;
                if m.spk_end == 1 {
                    break;
                }
            }
            m.spk = Some(next);
            m.spk_fed = rt::ticks();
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
    cost::timed(cost::MUSIC, || music_pass_in(m, b, card, card_tried, now));
}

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
    if b.port.is_none() || !hs_up(b) {
        // The headset gone mid-song: paused, never on to the speaker
        // aloud (docs/research/music-player.md, Android's "becoming
        // noisy"); Play goes on, on the speaker or a headset again.
        // A song begun with no headset is the speaker pass's.
        if m.pace.take().is_some() {
            m.paused = true;
            let _ = writeln!(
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
    music_read(m, card, card_tried);
    let lead = music_lead(b);
    let Some(port) = b.port.as_mut() else { return };
    // the pace worked on here and kept after the blocks (R763: a song
    // handed over mid-block keeps the stream's pace)
    let mut pace = match m.pace {
        Some(p) => p,
        None => {
            b.hs_idle = None;
            b.svc.resume_sound(port);
            m.unsent0 = b.svc.host.unsent;
            rp_today::music::Pace::new(HS_RATE, lead, now)
        }
    };
    // R764: the volume to the headset: where it keeps its own (AVRCP
    // absolute volume) the stream goes at full scale and the headset
    // makes it soft (the encoder's bits all kept), else scaled here on
    // the codec's taper; its own wheel turned moves the OS's volume
    let absolute = b.svc.sink_volume(port, m.volume.min(100) as u8);
    if let Some(v) = b.svc.headset_turned() {
        m.volume = u32::from(v);
        let _ = writeln!(
            RunLog,
            "music: volume {v} from the headset's own wheel at {now} ms"
        );
    }
    if absolute != m.absolute {
        m.absolute = absolute;
        let _ = writeln!(
            RunLog,
            "music: the headset {} the volume (AVRCP absolute volume) at {now} ms",
            if absolute { "keeps" } else { "doesn't keep" }
        );
    }
    let g = if absolute {
        32_767
    } else {
        i32::from(rp_audio::level_gain_q15(m.volume))
    };
    let mut owed = pace.owed(now);
    while owed >= 128 && b.svc.can_play() {
        m.fill += m.player.take(&mut m.pcm[2 * m.fill..]);
        if m.fill < 128 {
            if !m.player.ended() {
                // the window wants the card's next bytes first
                m.dry += 1;
                break;
            }
            // the next song finishes this block (gapless); else silence
            if m.advance(card) {
                continue;
            }
            m.pcm[2 * m.fill..].fill(0);
        }
        for v in &mut m.pcm {
            *v = ((i32::from(*v) * g) >> 15) as i16;
        }
        b.svc.play(port, &m.pcm);
        pace.sent(128);
        owed = owed.saturating_sub(128);
        (m.fill, m.blocks) = (0, m.blocks + 1);
        if m.player.ended() {
            break;
        }
    }
    if m.song.is_some() {
        m.pace = Some(pace);
    }
    let behind = pace.behind_ms(now);
    let full = owed >= 128 && !b.svc.can_play();
    b.svc.music_pass(now, full, behind);
    m.full += u32::from(full);
    m.behind_max = m.behind_max.max(behind);
    // Every 10 s: the song's counts so far (R753: a run that ends
    // mid-song still says how it played).
    if now.wrapping_sub(m.logged) >= 10_000 {
        m.logged = now;
        let _ = writeln!(
            RunLog,
            "music: at {} s: {} blocks sent, {} card reads (longest {} us), {} passes waited on the card, {} found the radio full, {} ms behind now ({} at most), {} packets dropped, lead {} ms, bitpool {}",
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
            b.svc.level_at()
        );
    }
    if m.player.ended() && m.fill == 0 {
        b.svc.music_rest();
        m.stop("ended");
        // the queue's next (R756), if there is one
        let after = m.queue.next(true);
        let next = card
            .as_mut()
            .zip(after)
            .is_some_and(|((c, start), n)| m.start(c, *start, n).is_ok());
        if !next {
            b.hs_idle = Some(now);
        }
    }
}
