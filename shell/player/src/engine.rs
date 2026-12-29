//! The player's state and its commands (R787a, R779 M1): what plays,
//! its queue, its cache, its counts and its answers to the Music app,
//! the OS around it behind [`Os`] so the PC runs it on a card image.
//! The image keeps the device's part: the speaker's ring and its thread,
//! the headset's stream, storage's worker.

use crate::hub::Key;
use crate::stream::{Now, TITLE_MAX, Why};
use core::fmt::Write;
use rp_hal_api::BlockDevice;

/// The OS the player runs in: its log (`Write`), its clock, the card and
/// the internet radio's station. The image's is a unit type over its
/// services; the tests' a card image in RAM.
pub trait Os: Write {
    /// The card the songs are read from.
    type Card: BlockDevice;
    /// The clock, in its 3.25 MHz ticks.
    fn ticks(&self) -> u32;
    /// The card's bus settled before a read (the X51v's SD controller).
    fn settle_card(&mut self);
    /// The card and its volume's start, when it can be had.
    fn take_card(&mut self) -> Option<(Self::Card, u32)>;
    /// Whether storage's worker reads ahead in the loop's sleeps (R779 M2).
    fn worker(&self) -> bool;
    /// Whether Wi-Fi is on.
    fn wifi_on(&self) -> bool;
    /// A station opened by its URL.
    fn radio_open(&mut self, url: &[u8]) -> Result<(), Why>;
    /// The station let go.
    fn radio_close(&mut self);
    /// The station held (paused) or let go on.
    fn radio_hold(&mut self, on: bool);
    /// How the station is doing.
    fn radio_now(&self) -> Now;
    /// The station's name and the song's title: their lengths.
    fn radio_names(&self, name: &mut [u8; 48], title: &mut [u8; TITLE_MAX]) -> (usize, usize);
    /// The station's next bytes into `out`: how many.
    fn radio_read(&mut self, out: &mut [u8]) -> usize;
    /// The film's next sound into `out` (R1111): how many bytes.
    fn film_read(&mut self, _out: &mut [u8]) -> usize {
        0
    }
    /// A key for LegacySync's player while that is what plays; `false`: a
    /// station, which has no next song.
    fn radio_key(&mut self, _: Key) -> bool {
        false
    }
    /// What LegacySync plays (`rp_hublink::State`'s line) into `out`: how
    /// much (0: a station, or nothing said yet), and whether it has paused.
    fn radio_song(&self, _out: &mut [u8]) -> (usize, bool) {
        (0, false)
    }
    /// What the station's connection heard since the stream began
    /// (`afresh`: counted from now), if one is open (R873/R875).
    fn radio_heard(&mut self, _afresh: bool) -> Option<rp_net::tcp::Heard> {
        None
    }
    /// The decoders there to be called (os-slim F5: on the X51v, their
    /// program loaded and open); not, they are asked for, and the song's
    /// bytes wait (every byte the player decodes comes through
    /// [`music_read`], so none is decoded before they are).
    fn decoders(&mut self) -> bool {
        true
    }
}

/// R763: the song number a station plays as (the card's list holds 255
/// at most below it).
pub const RADIO: u8 = 255;

/// R1111: the song number a film's sound plays as.
pub const FILM: u8 = 254;

/// The most the song cache is filled by in one pass (a bounded card read).
pub const SONG_PIECE: usize = 32_768;

/// A station's refusal as the app reads it: its number, and the station's
/// HTTP status where it gave one.
#[must_use]
pub const fn radio_code(w: Why) -> (u8, u16) {
    match w {
        Why::NoWifi => (0, 0),
        Why::Secure => (1, 0),
        Why::BadUrl => (2, 0),
        Why::Lookup => (3, 0),
        Why::NoAnswer => (4, 0),
        Why::Refused(s) => (5, s),
        Why::Lost => (6, 0),
        Why::Untrusted => (7, 0),
    }
}

/// The music player's part in the OS's loop (R708 step 5): the song
/// open, its pace to the headset, the block being filled, and what the
/// run's log says of it.
pub struct Music<O: Os> {
    /// The OS around the player: its log, clock, card and station.
    pub os: O,
    /// The decoders' front: the song's sound as it is taken.
    pub player: &'static mut crate::music::Player,
    /// The song read ahead into RAM (R779 M1b).
    pub cache: crate::songcache::SongCache<'static>,
    /// The song playing and its number in the card's list.
    pub song: Option<(crate::cardfiles::Opened, u8)>,
    /// Held (the app's Pause).
    pub paused: bool,
    /// None until the stream's first block (and after a hold: a chime,
    /// a pause), so the count starts from then.
    pub pace: Option<crate::pace::Pace>,
    /// One block of stereo samples, being filled.
    pub pcm: [i16; 2 * 128],
    /// How much of [`Self::pcm`] is filled.
    pub fill: usize,
    /// The song's log: card reads and the longest (us), passes with
    /// sound owed and none decoded (the card late), blocks sent.
    pub reads: u32,
    /// The longest card read (us).
    pub read_us: u32,
    /// Passes with sound owed and none decoded (the card late).
    pub dry: u32,
    /// Blocks sent.
    pub blocks: u32,
    /// R753's music mode: passes that found the radio's buffers full
    /// with sound owed, the most behind real time (ms), the packets the
    /// radio dropped since the song began (the host's count then), and
    /// when the song's counts were last written.
    pub full: u32,
    /// The longest gap past what the headset holds (ms).
    pub behind_max: u32,
    /// This song's cuts at the headset, by cause.
    pub cuts: crate::pace::Cuts,
    /// Wi-Fi's frames sent and taken in at the last log line (R850: what
    /// Wi-Fi did on the air while the headset played).
    pub air0: (u32, u32),
    /// The radio's count of dropped packets as the song began.
    pub unsent0: u32,
    /// When the song's counts were last written (ms).
    pub logged: u32,
    /// R755's speaker road: the ring's half filled next while the
    /// speaker plays (None: it doesn't), and the halves still to play
    /// out once the song has ended (0: not ending).
    pub spk: Option<usize>,
    /// The ring's parts decoded ahead of the first note
    /// ([`crate::speaker::PRE`] of them).
    pub spk_pre: u8,
    /// The halves still to play out once the song has ended.
    pub spk_end: u8,
    /// The song's frames in the ring decoded and not heard yet, as of the
    /// speaker's last look ([`Self::speaker_at`]).
    pub spk_left: u32,
    /// R778: the sound kept on the speaker with a headset connected
    /// (the title bar's PLAYING ON).
    pub keep_speaker: bool,
    /// R856: whether the headset takes the song (its silence said).
    pub untaken: crate::untaken::Untaken,
    /// R769: the speaker's last look (ticks), the longest gap between
    /// looks (us), and the looks after the engine had lapped the ring.
    pub spk_seen: u32,
    /// The longest gap between the speaker's looks (us).
    pub spk_gap: u32,
    /// Looks after the engine had lapped the ring.
    pub spk_lapped: u32,
    /// R779 M1b-2: the sound thread's rescues (parts it refilled with
    /// the loop away), and whether the ring goes to the speaker (its
    /// tuning applies: the loop's audio service says, each look).
    pub spk_rescued: u32,
    /// (R779 M1b-2) the sound thread's looks at the speaker, and the most
    /// parts it saw stale
    pub spk_looks: u32,
    /// The most parts the sound thread saw stale.
    pub spk_stalest: u8,
    /// R1066: the looks that found the sound chip had run dry since the
    /// one before (its engine held off the memory: heard as a skip, and
    /// counted nowhere else).
    pub spk_dry: u32,
    /// R779 M1b-3: blocks the sound thread sent to the headset with
    /// the loop away, this song
    pub hs_rescued: u32,
    /// R779 M2: the song's card reads done by storage's worker in the
    /// loop's sleeps (the rest the loop's, when the player would wait)
    pub idle_reads: u32,
    /// When the ring was last refilled, by the loop or the thread.
    pub spk_fed: u32,
    /// The speaker engine's place in the ring at the last look, and when
    /// (ticks) it last moved: an engine standing still is a stall
    /// (os-0038: the codec powered off by a game's runner, every song
    /// after it 0 s played).
    pub spk_pos: usize,
    /// When `spk_pos` last changed (the caller's clock).
    pub spk_moved: u32,
    /// Whether the ring goes to the speaker (its tuning applies).
    pub spk_speaker: bool,
    /// What the ring's samples have had taken off for a strong headphone
    /// boost (dB, [`rp_audio::phones::take`]); 0 on the speaker.
    pub spk_taken: u8,
    /// What plays next (R756: the Music app's order, shuffle, repeat),
    /// kept here so songs go on while the app is closed.
    pub queue: &'static mut crate::queue::Queue,
    /// The music's volume (R764), 0-100 on the codec's taper: the
    /// speaker's codec level, a headset's sample gain the same loudness.
    pub volume: u32,
    /// A volume's tick owed ([`Music::turn`], R806).
    tick: bool,
    /// The level last ticked at.
    ticked: u32,
    /// A volume's tick mixed over the song on its way to the headset
    /// ([`crate::speaker::mix_tick`]), until it ends.
    pub mix: Option<rp_audio::chime::Sound>,
    /// The speaker's tick sounding now: when it started (ms) and the
    /// codec's level before it (given back after).
    pub tick_on: Option<(u32, u32)>,
    /// R857: the Ding left in the speaker's ring by its last tick, eight
    /// of its words as a mark: still there, it plays again unmade (12
    /// partials for 600 ms cost the loop ~25 ms; the slider's frames
    /// don't wait for it).
    pub tick_mark: [u32; 8],
    /// The title bar's volume sheet: when it was first seen down (ms), and
    /// whether the codec has been woken for its ticks.
    pub sheet: Option<(u32, bool)>,
    /// A game had the audio: the OS's codec and link are not as it left
    /// them (taken down, so the next sound brings them up).
    pub audio_lost: bool,
    /// The headset keeps the volume itself (AVRCP absolute volume).
    pub absolute: bool,
    /// R763's sleep timer: when the music stops (ms), its last
    /// `SLEEP_FADE_MS` (the image's) faded down.
    pub sleep_at: Option<u32>,
    /// The volume before the sleep timer's fade (given back after).
    pub sleep_volume: Option<u32>,
    /// The sleep timer's ms left at the last pass (for the state).
    pub sleep_left: u32,
    /// R763's volume leveling (ReplayGain): 0 by song, 1 by album,
    /// 2 off (the Music app's Settings, told by `level n`).
    pub level: u8,
    /// R763's speaker tuning: the X51v speaker's curve, on that road
    /// alone (the headphones' jack and a headset never hear it).
    pub spk_eq: crate::music::Eq,
    /// The user's bass, treble and 3D sound on a Bluetooth headset's road
    /// (Settings > Headphones, R740); the codec does a wire's.
    pub phones: rp_audio::phones::Phones,
    /// The setting [`Self::phones`] was last given.
    pub phones_set: rp_app::system::Phones,
    /// What that setting raises past the chip's own room (dB).
    pub phones_past: u8,
    /// R763's internet radio: a station plays (song number
    /// [`RADIO`]), or why the last one stopped, for the app.
    pub radio: bool,
    /// Why the last station stopped, for the app.
    pub radio_why: Option<Why>,
    /// Why the last song asked for can't be played, its file being of a
    /// kind that isn't.
    cant: Option<&'static str>,
    /// R1111: a film's sound plays ([`FILM`]): which of its streams.
    pub film: Option<u32>,
    /// A button's Play or Pause for the film, for it to take.
    pub film_key: bool,
    /// A film or a card's song was held up and its sound is still in the
    /// ring: the parts there ([`Music::film_held`]). `Some(0)`: something
    /// else took the ring, so a film has to find its place again (a song
    /// goes on without those parts).
    pub film_kept: Option<u8>,
    /// The card's song's title, read once as it starts.
    pub title: rp_mp3::id3::Text,
    /// The stream's dry spells already in the log, and when it began
    /// (ticks): each new one logged with what the connection heard.
    dry_logged: (u32, u32),
}

/// A film's sound in hand before it starts (ms): two of its packets, and
/// more than a part of the speaker's ring.
const FILM_CUSHION_MS: u32 = 60;

/// The volume's travel between ticks (the sheet's - and + step).
pub const TICK_STEP: u32 = 5;

impl<O: Os> Music<O> {
    /// A player over its decoder, queue and cache, at `volume`.
    pub fn new(
        os: O,
        volume: u32,
        player: &'static mut crate::music::Player,
        queue: &'static mut crate::queue::Queue,
        cache: &'static mut [u8],
    ) -> Self {
        Self {
            os,
            player,
            cache: crate::songcache::SongCache::new(cache),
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
            cuts: crate::pace::Cuts::NONE,
            air0: (0, 0),
            unsent0: 0,
            logged: 0,
            spk: None,
            keep_speaker: false,
            untaken: crate::untaken::Untaken::new(),
            spk_end: 0,
            spk_left: 0,
            spk_seen: 0,
            spk_gap: 0,
            spk_lapped: 0,
            spk_rescued: 0,
            spk_looks: 0,
            spk_stalest: 0,
            spk_dry: 0,
            hs_rescued: 0,
            idle_reads: 0,
            spk_fed: 0,
            spk_pre: 0,
            spk_pos: usize::MAX,
            spk_moved: 0,
            spk_speaker: false,
            spk_taken: 0,
            queue,
            volume,
            tick: false,
            ticked: volume,
            mix: None,
            tick_on: None,
            tick_mark: [0; 8],
            sheet: None,
            audio_lost: false,
            absolute: false,
            sleep_at: None,
            sleep_volume: None,
            sleep_left: 0,
            level: 0,
            spk_eq: crate::music::Eq::OFF,
            phones: rp_audio::phones::Phones::default(),
            phones_set: rp_app::system::Phones::default(),
            phones_past: 0,
            radio: false,
            radio_why: None,
            cant: None,
            film: None,
            film_key: false,
            film_kept: None,
            title: rp_mp3::id3::Text::EMPTY,
            dry_logged: (0, 0),
        }
    }

    /// Song `n` of the card's list from its start.
    pub fn start(&mut self, card: &mut O::Card, at: u32, n: u8) -> Result<(), &'static str> {
        self.end_radio();
        self.radio_why = None;
        self.os.settle_card();
        let song = crate::cardfiles::open(&mut *card, at, b"mus", usize::from(n))?;
        self.cant = crate::cardfiles::unplayable(&mut *card, at, &song);
        if let Some(why) = self.cant {
            let _ = writeln!(self.os, "music: song {n} can't be played: {why}");
            return Err(why);
        }
        self.player.open(song.size);
        self.cache.begin(song.size);
        // R763: ReplayGain as Settings asks (0 by song, 1 by album,
        // 2 off), from the song's tags read once here
        let (title, gain) = crate::cardfiles::name_and_gain(&mut *card, at, &song, self.level < 2);
        self.title = title;
        let g = if self.level >= 2 {
            4096
        } else {
            gain.q12(self.level == 1)
        };
        self.player.set_gain(g);
        let _ = writeln!(
            self.os,
            "music: song {n} opened, {} bytes, gain {}/4096",
            song.size, g
        );
        self.song = Some((song, n));
        self.spk_pre = 0;
        (self.paused, self.pace, self.fill) = (false, None, 0);
        (self.reads, self.read_us, self.dry, self.blocks) = (0, 0, 0, 0);
        (self.full, self.behind_max, self.logged, self.spk_end) = (0, 0, 0, 0);
        self.cuts = crate::pace::Cuts::NONE;
        Ok(())
    }

    /// R763's gapless playback: the song ended and the queue has one
    /// after it, started in its place at once, so the speaker's ring and
    /// the headset's stream never stop or drain between songs (the
    /// block being filled and the stream's pace kept). Whether it did.
    pub fn advance(&mut self, card: &mut Option<(O::Card, u32)>) -> bool {
        // a station has no next: the queue waits for its own Play
        if self.radio || !self.queue.has_next() {
            return false;
        }
        let (fill, pace) = (self.fill, self.pace);
        self.stop("ended");
        let ok = card
            .as_mut()
            .is_some_and(|(c, start)| self.go_on(c, *start, true) == Some(Ok(())));
        if ok {
            (self.fill, self.pace) = (fill, pace);
        }
        ok
    }

    /// The queue's next song started ([`crate::queue::Queue::next`]), those
    /// of a kind that isn't played passed over; `None` at the queue's end.
    pub fn go_on(
        &mut self,
        card: &mut O::Card,
        at: u32,
        ended: bool,
    ) -> Option<Result<(), &'static str>> {
        let mut first = None;
        loop {
            let n = self.queue.next(ended)?;
            let started = self.start(card, at, n);
            if self.cant.is_none() || first == Some(n) {
                return Some(started);
            }
            first = first.or(Some(n));
        }
    }

    /// The speaker engine at `pos` in its ring at `now` (any clock, its
    /// difference wrapping): whether it has stood still past two parts'
    /// time (`part` each, the same clock), a stall
    /// (os-0038: a game's runner powered the codec and its link off; the
    /// OS held them up and every song after the game played 0 s). A ring
    /// just started has no place yet: its first look only notes one.
    pub fn speaker_stalled(&mut self, pos: usize, now: u32, part: u32) -> bool {
        if pos != self.spk_pos {
            (self.spk_pos, self.spk_moved) = (pos, now);
            return false;
        }
        now.wrapping_sub(self.spk_moved) > 2 * part
    }

    /// Whether a song is sounding.
    #[must_use]
    /// A song heard: one open and not paused, and a station only once its
    /// sound comes (kit os-0042; a Spotify stream that never answered held
    /// the tick back for minutes, though nothing was heard).
    pub fn sounding(&self) -> bool {
        self.song.is_some() && !self.paused && (!self.radio || matches!(self.now(), Now::Playing))
    }

    /// How what streams is doing: a film's sound is there whenever it is
    /// asked for.
    fn now(&self) -> Now {
        if self.film.is_some() {
            Now::Playing
        } else {
            self.os.radio_now()
        }
    }

    /// The stream's next bytes into the player as it asks.
    fn source_read(&mut self) {
        if let Some((_, room)) = self.player.wants() {
            let got = if self.film.is_some() {
                self.os.film_read(room)
            } else {
                self.os.radio_read(room)
            };
            // Nothing come yet is not the station's end (that is `Failed`):
            // an empty read would end the player's stream.
            if got > 0 {
                self.reads += 1;
                self.player.got(got);
            }
        }
    }

    /// R1111: a film's sound, its stream `number`, played in place of any
    /// song: as a station's (ADTS, MP3 or samples as they come), with the
    /// smallest cushion, since it comes from the card and not the air.
    pub fn film(&mut self, number: u32) {
        if self.film.is_none() {
            self.stop("changed");
            self.radio_why = None;
        }
        self.film_off();
        self.player.open(u64::MAX);
        self.player.live_from(FILM_CUSHION_MS);
        self.player.set_gain(4096);
        self.song = Some((crate::cardfiles::Opened::stream(), FILM));
        (self.radio, self.film) = (true, Some(number));
        self.dry_logged = (0, self.os.ticks());
        (self.paused, self.pace, self.fill, self.spk_pre) = (false, None, 0, 0);
        (self.reads, self.read_us, self.dry, self.blocks) = (0, 0, 0, 0);
        (self.full, self.behind_max, self.logged, self.spk_end) = (0, 0, 0, 0);
        self.cuts = crate::pace::Cuts::NONE;
    }

    /// The film's sound let go, without a word in the log: a seek does it
    /// at every place a finger passes.
    pub fn film_off(&mut self) {
        if self.film.take().is_some() {
            self.song = None;
            self.radio = false;
            (self.paused, self.pace, self.fill) = (false, None, 0);
            (self.film_key, self.film_kept) = (false, None);
        }
    }

    /// Whether what is held up keeps its parts in the ring: a film, or a
    /// song of the card's (a pause threw away the 0.7 s of it decoded and
    /// not heard, so each Play went on that much further in). A live
    /// station goes on from now.
    #[must_use]
    pub fn keeps(&self) -> bool {
        self.film.is_some() || (self.song.is_some() && !self.radio)
    }

    /// What plays held up ([`Self::keeps`]) with the engine in the ring's
    /// part `cur` of `part` bytes: the parts not heard yet moved to the
    /// ring's start, so it goes on from them (a film's sound can't be asked
    /// for again without going back to its last whole picture, seconds of
    /// decoding away). The engine is stopped, the ring the caller's to clean.
    pub fn film_held(&mut self, ring: &mut [u8], cur: usize) {
        if self.keeps()
            && let Some(next) = self.spk.take()
        {
            let part = ring.len() / crate::speaker::PARTS;
            ring.rotate_left(cur.min(crate::speaker::PARTS - 1) * part);
            let kept = crate::speaker::ahead(next, cur).saturating_sub(self.silent_parts());
            self.film_kept = Some(crate::speaker::ahead(next, cur) as u8);
            self.spk_left = (kept * part / 4) as u32;
        }
    }

    /// The ring's parts filled with silence behind a song that has ended.
    fn silent_parts(&self) -> usize {
        match self.spk_end {
            0 => 0,
            n => (crate::speaker::PARTS + 1).saturating_sub(usize::from(n)),
        }
    }

    /// The speaker plays, its engine at `pos` of a ring of `len` bytes and
    /// `next` the part to refill next: what of the song is still to be
    /// heard is counted from it.
    pub fn speaker_at(&mut self, pos: usize, len: usize, next: usize) {
        let part = len / crate::speaker::PARTS;
        let cur = (pos / part).min(crate::speaker::PARTS - 1);
        let parts = crate::speaker::ahead(next, cur).saturating_sub(self.silent_parts());
        self.spk = Some(next);
        self.spk_left = ((parts * part).saturating_sub(pos - cur * part) / 4) as u32;
    }

    /// Where the song is heard (ms), and how long until its first note is
    /// (0 once it sounds): what is decoded less what the ring still holds.
    /// The ring can hold more than the song's own: the end of the one
    /// before it.
    fn heard_ms(&self) -> (u64, u64) {
        let rate = u64::from(self.player.rate().max(1));
        let decoded = self.player.played() * 1000 / rate;
        let ring = self.spk.is_some() || self.film_kept.is_some() || self.spk_pre > 0;
        let left = if ring {
            // (the ring's own rate: the player's is 0 before a first frame)
            u64::from(self.spk_left) * 1000 / crate::speaker::RATE
        } else {
            crate::speaker::BEHIND_MS
        };
        (decoded.saturating_sub(left), left.saturating_sub(decoded))
    }

    /// Something else is to use the ring.
    pub const fn ring_taken(&mut self) {
        if self.film_kept.is_some() {
            (self.film_kept, self.spk_left) = (Some(0), 0);
        }
    }

    /// How long the film's stream has been heard on the speaker (us), the
    /// engine at byte `pos` of a ring of `len`: what was decoded less what
    /// is still in the ring.
    #[must_use]
    pub fn film_heard(&self, pos: usize, len: usize) -> Option<i64> {
        let next = self.film.and(self.spk)?;
        let part = len / crate::speaker::PARTS;
        let left = crate::speaker::ahead(next, pos / part) * part - pos % part;
        Some(self.film_played(left / 4))
    }

    /// The film's sound decoded less `left` samples of it not heard (us).
    #[must_use]
    pub fn film_played(&self, left: usize) -> i64 {
        let rate = i64::from(self.player.rate().max(1));
        (self.player.played() as i64 - left as i64) * 1_000_000 / rate
    }

    /// The volume turned to `v` by hand (any slider; a sleep timer's fade
    /// keeps it for the end). A tick is owed at each [`TICK_STEP`] of
    /// travel, so the level is heard as it is set (R806); none at 0. Over a
    /// song too (R850, the user twice, os-0042 and os-0043, the song
    /// playing): mixed into it, as Windows Mobile's click sounds over its
    /// media player.
    pub fn turn(&mut self, v: u32) {
        let v = v.min(100);
        let held = match self.sleep_volume.as_mut() {
            Some(s) => core::mem::replace(s, v),
            None => core::mem::replace(&mut self.volume, v),
        };
        if v.abs_diff(self.ticked) >= TICK_STEP || v.abs_diff(held) >= TICK_STEP {
            (self.tick, self.ticked) = (v > 0, v);
        }
    }

    /// The volume as it was kept, at start (R807): no tick, as nobody
    /// turned it.
    pub fn restore_volume(&mut self, v: u32) {
        let v = v.min(100);
        (self.volume, self.ticked, self.tick) = (v, v, false);
    }

    /// Whether a tick is owed, taken: one at most waits, so a fast drag
    /// never queues a tail of them.
    pub fn take_tick(&mut self) -> bool {
        core::mem::take(&mut self.tick)
    }

    /// The song over or stopped: what its play was, in the run's log.
    pub fn stop(&mut self, why: &str) {
        if let Some((_, n)) = self.song.take() {
            let _ = writeln!(
                self.os,
                "music: song {n}'s cache (R779 M1b): {} served from RAM, {} waited on the card",
                self.cache.served, self.cache.missed
            );
            let _ = writeln!(
                self.os,
                "music: song {n} {why}: {} s played from {} Hz, {} blocks sent, {} card reads (longest {} us), {} passes waited on the card, {} found the radio full, {} ms behind at most, {} frames skipped; the speaker's longest gap between looks {} us, {} looks after its ring had lapped, {} parts refilled by the sound thread ({} looks, {} parts stale at most), the sound chip ran dry in {} looks (R1066), {} headset blocks sent by it; {} of the card reads in the loop's sleeps (storage's worker)",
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
                self.spk_dry,
                self.hs_rescued,
                self.idle_reads
            );
            if self.hs_rescued > 0 || self.cuts != crate::pace::Cuts::NONE {
                let _ = writeln!(
                    self.os,
                    "music: song {n}'s cuts at the headset: {}",
                    self.cuts
                );
            }
        }
        if self.radio && self.film.is_none() {
            let (ms, n) = self.player.cushion();
            let _ = writeln!(
                self.os,
                "music: the stream's cushion {ms} ms at the end, it ran dry {n} times (R873)"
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
    pub fn radio(&mut self, url: &[u8]) {
        self.stop("changed");
        self.radio_why = None;
        if !self.os.wifi_on() {
            self.radio_why = Some(Why::NoWifi);
            return;
        }
        if let Err(w) = self.os.radio_open(url) {
            self.radio_why = Some(w);
            return;
        }
        self.player.open(u64::MAX);
        self.player.set_gain(4096);
        self.song = Some((crate::cardfiles::Opened::stream(), RADIO));
        self.radio = true;
        self.dry_logged = (0, self.os.ticks());
        let _ = self.os.radio_heard(true);
        (self.reads, self.read_us, self.dry, self.blocks) = (0, 0, 0, 0);
        (self.full, self.behind_max, self.logged, self.spk_end) = (0, 0, 0, 0);
        self.cuts = crate::pace::Cuts::NONE;
        let _ = writeln!(
            self.os,
            "music: a station asked for ({} bytes of URL)",
            url.len()
        );
    }

    /// The station's connection let go, if one played.
    pub fn end_radio(&mut self) {
        let film = self.film.take().is_some();
        (self.film_key, self.film_kept) = (false, None);
        if core::mem::take(&mut self.radio) && !film {
            self.os.radio_close();
        }
    }

    /// The state as the page reads it: `P` playing, `H` held (paused)
    /// or `S` stopped; the song's number; seconds played; thousandths
    /// of the song gone; its meters, shuffle, repeat and length; the
    /// place being heard in ms (R1086: a second is too coarse for lyrics);
    /// and, before its first note, how many ms until that is heard.
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn state(&self, out: &mut [u8]) -> usize {
        let mut w = rp_app::Bytes::new(out);
        // (a film's sound is no song of Music's)
        let _ = match self.song.as_ref().filter(|_| self.film.is_none()) {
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
                let (ms, wait) = self.heard_ms();
                let _ = write!(
                    w,
                    "{} {n} {} {} {} {} {} {} {ms}",
                    if self.paused { 'H' } else { 'P' },
                    self.player.played() / u64::from(self.player.rate().max(1)),
                    self.player.part(),
                    core::str::from_utf8(&hex).unwrap_or("00000000"),
                    u8::from(shuffle),
                    repeat as u8,
                    self.player.secs()
                );
                if wait > 0 {
                    let _ = write!(w, " {wait}");
                }
                writeln!(w)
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
        if self.radio && self.film.is_none() {
            let (mut name, mut title) = ([0u8; 48], [0u8; crate::stream::TITLE_MAX]);
            let (nn, tn) = self.os.radio_names(&mut name, &mut title);
            let _ = match self.os.radio_now() {
                Now::Playing => writeln!(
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
        let n = w.len();
        // K12: what LegacySync plays, `L ` and its line: written where the
        // answer lies (it is up to 1 KB: no copy of it on the stack)
        if self.radio
            && self.film.is_none()
            && let Some(rest) = out.get_mut(n..)
            && let Some((head, line)) = rest.split_at_mut_checked(2)
        {
            let (k, _) = self.os.radio_song(line);
            if k > 0 && k < line.len() {
                head.copy_from_slice(b"L ");
                line[k] = b'\n';
                return n + k + 3;
            }
        }
        n
    }
}

/// The page's word to the player (`CARDPLAY`): a number plays that
/// song of the card's list, `pause` holds or goes on, `stop` stops,
/// anything else only asks; the answer is [`Music::state`].
#[inline(never)]
#[optimize(size)]
pub fn ask<O: Os>(
    m: &mut Music<O>,
    card: &mut O::Card,
    at: u32,
    words: &[u8],
    now: u32,
    out: &mut [u8],
) -> Result<(usize, bool), &'static str> {
    let number = core::str::from_utf8(words)
        .ok()
        .and_then(|w| w.parse::<u8>().ok());
    let (verb, arg) = match words.iter().position(|&c| c == b' ') {
        Some(i) => (&words[..i], &words[i + 1..]),
        None => (words, &[][..]),
    };
    // the headset told to rest (a pause, a stop): the image's link to it
    let mut rest = false;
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
                let count = crate::cardfiles::count(&mut *card, at, b"mus")?;
                let all: [[u8; 2]; crate::queue::MAX] = core::array::from_fn(|k| [k as u8, 0]);
                m.queue.set(&all[..count], n, now);
            }
            m.start(card, at, n)?;
        }
        // R1111: a film's sound: Play and Pause are the film's own, and it
        // has no next.
        (_, b"pause") if m.film.is_some() => m.film_key = !m.film_key,
        (_, b"next" | b"back" | b"seek") if m.film.is_some() => {}
        // R756's queue keys: the next song, the one before (this one's
        // start after its first three seconds), the needle moved.
        (_, b"next") if m.radio && m.os.radio_key(Key::Next) => {}
        (_, b"back") if m.radio && m.os.radio_key(Key::Back) => {}
        (_, b"seek") if m.radio => {
            let _ = m.os.radio_key(Key::Seek(arg_n.unwrap_or(0)));
        }
        (_, b"shuffle") if m.radio && m.os.radio_key(Key::Shuffle(arg == b"on")) => {}
        (_, b"repeat")
            if m.radio
                && m.os.radio_key(Key::Repeat(match arg {
                    b"all" => 1,
                    b"one" => 2,
                    _ => 0,
                })) => {}
        (_, b"next") => {
            m.stop("skipped");
            m.go_on(card, at, false).transpose()?;
        }
        (_, b"back") => {
            let secs = m.player.played() / u64::from(m.player.rate().max(1));
            if m.song.is_some() && secs >= 3 && !m.radio {
                m.player.seek(0);
                (m.pace, m.film_kept) = (None, None);
            } else {
                m.stop("back");
                if let Some(n) = m.queue.back() {
                    m.start(card, at, n)?;
                }
            }
        }
        (_, b"seek") if m.song.is_some() => {
            if m.player.seek(arg_n.unwrap_or(0).min(999)) {
                // the stream's count begins again from here, and what a
                // pause kept of the old place is let go
                (m.pace, m.film_kept) = (None, None);
            }
        }
        (_, b"shuffle") => m.queue.set_shuffle(arg == b"on"),
        (_, b"repeat") => m.queue.set_repeat(match arg {
            b"all" => crate::queue::Repeat::All,
            b"one" => crate::queue::Repeat::One,
            _ => crate::queue::Repeat::Off,
        }),
        // (paused on the PC or a phone: Play here goes on, not holds)
        (_, b"pause") if m.radio && !m.paused && m.os.radio_song(&mut []).1 => {
            m.os.radio_hold(false);
            m.player.live_again();
        }
        (_, b"pause") if m.song.is_some() => {
            m.paused = !m.paused;
            m.pace = None;
            if m.radio {
                m.os.radio_hold(m.paused);
                if !m.paused {
                    m.player.live_again();
                }
            }
            rest = m.paused;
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
                    m.os,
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
                crate::music::SPEAKER_CURVE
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
            let _ = writeln!(m.os, "music: the sleep timer {mins} min at {now} ms");
        }
        (_, b"volume") => {
            if let Some(v) = core::str::from_utf8(arg)
                .ok()
                .and_then(|a| a.parse::<u32>().ok())
            {
                m.turn(v);
                let _ = writeln!(m.os, "music: volume {} at {now} ms", v.min(100));
            }
        }
        (_, b"stop") => {
            m.stop("stopped");
            rest = true;
        }
        _ => {}
    }
    Ok((m.state(out), rest))
}

/// One pass of the music: the file's next bytes read when the player's
/// window wants them (one read a pass, so the loop is never held for
/// more), the blocks owed by now decoded and sent while the radio has
/// room, never waiting; the next song when this one ends.
#[inline(never)]
/// The song's next bytes from the card, when the player wants them.
pub fn music_read<O: Os>(
    m: &mut Music<O>,
    card: &mut Option<(O::Card, u32)>,
    card_tried: &mut bool,
) {
    if m.song.is_some() && !m.os.decoders() {
        return;
    }
    if m.radio {
        return radio_read(m);
    }
    if m.song.is_none() {
        return;
    }
    if !*card_tried {
        *card_tried = true;
        *card = m.os.take_card();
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
    // Under half the cache held, the loop reads for itself rather than
    // leave it to storage's worker in its sleeps. Half, not a quarter:
    // what's held is what rides out a stall of the loop (a quarter, 64 KB,
    // was 1.3 s of the check's song, and its 2 s hold ran the speaker dry
    // 720 ms); the worker keeps the rest full.
    let urgent = !m.os.worker() || m.cache.urgent(m.cache.capacity() / 2);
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
pub fn song_ahead<O: Os>(m: &mut Music<O>, c: &mut O::Card, start: u32, most: usize) {
    let Some((song, _)) = m.song.as_ref() else {
        return;
    };
    let Some((at, room)) = m.cache.room(most) else {
        return;
    };
    m.os.settle_card();
    let t0 = m.os.ticks();
    let got = crate::cardfiles::part(&mut *c, start, song, at, room).unwrap_or(0);
    m.reads += 1;
    m.read_us = m.read_us.max(m.os.ticks().wrapping_sub(t0) / 13 * 4);
    m.cache.wrote(got);
}

/// R763: a station's sound into the player as it asks; a station that
/// stopped (and didn't come back) stops the player, its reason kept.
#[inline(never)]
pub fn radio_read<O: Os>(m: &mut Music<O>) {
    if let Now::Failed(w) = m.now() {
        m.radio_why = Some(w);
        // why, in the log too (R1012: a stream that reconnected, proved
        // its name and then stopped said nothing of the reason)
        let _ = writeln!(m.os, "music: the station failed: {w:?}");
        m.stop("the station stopped");
        return;
    }
    m.source_read();
    if m.film.is_some() {
        return;
    }
    // R873/R875: each dry spell in the log with what the connection heard
    // till then: segments lost on the air (past a hole), resent by the PC,
    // cut for a full buffer, and its longest quiet: which of the air, the
    // PC or this side stopped the sound
    let (ms, n) = m.player.cushion();
    if n > m.dry_logged.0 {
        m.dry_logged.0 = n;
        let at = m.os.ticks().wrapping_sub(m.dry_logged.1) / 3250;
        // (its counts from the stream's start: the last spell's line is the
        // song's whole)
        let h = m.os.radio_heard(false).unwrap_or_default();
        let _ = writeln!(
            m.os,
            "music: the stream ran dry ({n}) {at} ms in, cushion {ms} ms; heard {} past a hole, {} resent, {} cut, quiet {} ms at most ({} past 250)",
            h.past_hole, h.again, h.cut, h.quiet_ms, h.quiets
        );
    }
}

/// R755: `out` (whole stereo frames for the I2S ring) filled with the
/// song's next sound at the music's level, the card read as the player
/// asks; silence where the song has ended or the card is late.
///
/// A live stream (a station, Spotify from the PC) fills the part only
/// when the whole of it is in hand: false, and nothing filled, if not.
/// `must` (the ring nearly empty: the speaker has run out) fills it with
/// silence instead and holds the stream for a larger cushion (R873).
pub fn music_fill<O: Os>(
    m: &mut Music<O>,
    out: &mut [u8],
    card: &mut Option<(O::Card, u32)>,
    card_tried: &mut bool,
    speaker: bool,
    must: bool,
) -> bool {
    // a live stream read first: the speaker's only reader is here, so a
    // part waiting for its sound must still take what came (kit b2fd0b5d
    // waited for sound it never read: Spotify silent on the speaker)
    if m.radio {
        music_read(m, card, card_tried);
    }
    if !live_part(m, out, must) {
        return false;
    }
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
        // (`CHIME_LEVEL`), as it does the chime's (R766: kit os-0028,
        // heard nothing from the speaker; the samples were cut to 5%
        // here as well, about -52 dB in all).
        for (f, lr) in frames[i..i + got].iter_mut().zip(m.pcm.as_chunks::<2>().0) {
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
    crate::speaker::mix_tick(&mut m.mix, frames);
    rp_audio::phones::take(frames, 0, m.spk_taken);
    m.blocks += (i / 128) as u32;
    true
}

/// Whether a part of the speaker's ring is filled from the player now: a
/// live stream's only with the part's whole sound in hand. Before
/// (today-e6f4914a-0001), every short take marked the stream dry, held it
/// for a larger cushion and padded the part with silence, while the
/// speaker's ring (743 ms) still had most of a second to play: on a clean
/// network the speaker paused 7 times in 19 s. Now the ring waits for the
/// sound, and only a ring run nearly empty (`must`) is a dry spell: that
/// part silent (a gap is a gap) and the stream held for a larger cushion.
#[inline(never)]
fn live_part<O: Os>(m: &mut Music<O>, out: &mut [u8], must: bool) -> bool {
    if !m.radio || m.player.ended() {
        return true;
    }
    // the part's length (ms), rounded up
    let ms = ((out.len() / 4) as u32 * 1000).div_ceil(44_100);
    if m.player.live_ready(ms) {
        return true;
    }
    if !must {
        return false;
    }
    m.player.live_starved();
    out.fill(0);
    crate::speaker::mix_tick(&mut m.mix, out.as_chunks_mut::<4>().0);
    rp_audio::phones::take(out.as_chunks_mut::<4>().0, 0, m.spk_taken);
    false
}

/// R779 M4b: the player fed while the loop is away: a song from its RAM
/// cache, a station from the bytes the Wi-Fi's pass already received (16
/// KiB, a second of a 128 kbit/s station: an app's 450 ms opening plays
/// through), never the card or the network. A station that stopped is
/// the loop's to say and stop.
pub fn rescue_feed<O: Os>(m: &mut Music<O>) {
    if !m.radio {
        let _ = m.player.fed_from(&mut m.cache);
        return;
    }
    if !matches!(m.now(), Now::Failed(_)) {
        m.source_read();
    }
}

/// [`music_fill`] from the song cache alone (the sound thread's: the
/// card is the loop's); false when the song has ended first (the loop
/// changes songs, gaplessly).
pub fn rescue_fill<O: Os>(m: &mut Music<O>, out: &mut [u8], speaker: bool) -> bool {
    if m.player.ended() {
        return false;
    }
    // (the thread steps in with the ring nearly empty: the part is due;
    // what the Wi-Fi's pass received taken first)
    if m.radio {
        rescue_feed(m);
    }
    if !live_part(m, out, true) {
        return true;
    }
    let frames = out.as_chunks_mut::<4>().0;
    let (mut i, mut tries) = (0usize, 0u8);
    while i < frames.len() {
        let want = (frames.len() - i).min(128);
        let got = m.player.take(&mut m.pcm[..2 * want]);
        if speaker {
            m.spk_eq.run(&mut m.pcm[..2 * got]);
        }
        for (f, lr) in frames[i..i + got].iter_mut().zip(m.pcm.as_chunks::<2>().0) {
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
    crate::speaker::mix_tick(&mut m.mix, frames);
    rp_audio::phones::take(frames, 0, m.spk_taken);
    m.blocks += (i / 128) as u32;
    true
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
