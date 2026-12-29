//! The player's commands and reads on a card image, the OS a fake one
//! (R787a: the image's player, tested on the PC for the first time).

use super::*;
use rp_hal_api::BlockError;
use std::string::String;
use std::vec::Vec;

extern crate std;

/// A card in RAM.
struct Card(Vec<u8>);

impl BlockDevice for Card {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        let o = lba as usize * 512;
        let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
        buf.copy_from_slice(src);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        let o = lba as usize * 512;
        let dst = self
            .0
            .get_mut(o..o + buf.len())
            .ok_or(BlockError::OutOfRange)?;
        dst.copy_from_slice(buf);
        Ok(())
    }
}

/// A card holding `songs` songs of `len` bytes each, and its volume's start.
fn card(songs: usize, len: usize) -> (Card, u32) {
    card_with(songs, len, &[])
}

/// [`card`] with files of its own after its songs.
fn card_with(songs: usize, len: usize, more: &[(&str, &[u8])]) -> (Card, u32) {
    let names: Vec<String> = (0..songs).map(|k| std::format!("SONG{k}.MP3")).collect();
    let data: Vec<Vec<u8>> = (0..songs)
        .map(|k| (0..len).map(|i| (i * 7 + k) as u8).collect())
        .collect();
    let files: Vec<_> = names
        .iter()
        .zip(&data)
        .map(|(name, data)| rp_fat::format::Entry { name, data })
        .chain(
            more.iter()
                .map(|(name, data)| rp_fat::format::Entry { name, data }),
        )
        .collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: 16 * 1024 * 1024 / 512,
        sectors_per_cluster: 8,
        files: &files,
        blocked_clusters: &[],
        ballast: 0,
    });
    let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
    (Card(img), start)
}

/// The OS: a log, a clock, the card to lend, Wi-Fi on or off, no station.
#[derive(Default)]
struct Pc {
    log: String,
    card: Option<(Card, u32)>,
    worker: bool,
    wifi: bool,
    opened: u32,
    /// A station opens (else its name isn't found), and its sound comes.
    radio_ok: bool,
    radio_playing: bool,
    /// A station's sound, and how much of it has come and been read.
    sound: Vec<u8>,
    came: usize,
    read: usize,
}

impl Write for Pc {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.log.push_str(s);
        Ok(())
    }
}

impl Os for Pc {
    type Card = Card;
    fn ticks(&self) -> u32 {
        0
    }
    fn settle_card(&mut self) {}
    fn take_card(&mut self) -> Option<(Card, u32)> {
        self.card.take()
    }
    fn worker(&self) -> bool {
        self.worker
    }
    fn wifi_on(&self) -> bool {
        self.wifi
    }
    fn radio_open(&mut self, _: &[u8]) -> Result<(), Why> {
        self.opened += 1;
        if self.radio_ok {
            Ok(())
        } else {
            Err(Why::Lookup)
        }
    }
    fn radio_close(&mut self) {}
    fn radio_hold(&mut self, _: bool) {}
    fn radio_now(&self) -> Now {
        if self.radio_playing {
            Now::Playing
        } else {
            Now::Connecting
        }
    }
    fn radio_names(&self, _: &mut [u8; 48], _: &mut [u8; TITLE_MAX]) -> (usize, usize) {
        (0, 0)
    }
    fn radio_read(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.came.min(self.sound.len()) - self.read);
        out[..n].copy_from_slice(&self.sound[self.read..self.read + n]);
        self.read += n;
        n
    }
    fn film_read(&mut self, out: &mut [u8]) -> usize {
        self.radio_read(out)
    }
}

/// A player in the fake OS, its decoder, queue and a 64 KB cache leaked
/// (the image's are statics).
fn player(pc: Pc) -> Music<Pc> {
    let p = std::boxed::Box::leak(std::boxed::Box::new(crate::music::Player::new()));
    let q = std::boxed::Box::leak(std::boxed::Box::new(crate::queue::Queue::new()));
    let cache = std::vec![0u8; 65_536].leak();
    Music::new(pc, 22, p, q, cache)
}

/// The player's answer to `words`: its state's lines, and whether the
/// headset was told to rest.
fn say(m: &mut Music<Pc>, c: &mut (Card, u32), words: &str, now: u32) -> (Vec<String>, bool) {
    let mut out = [0u8; 1024];
    let (n, rest) = ask(m, &mut c.0, c.1, words.as_bytes(), now, &mut out).unwrap();
    let lines = core::str::from_utf8(&out[..n])
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    (lines, rest)
}

#[test]
fn a_song_plays_and_the_queue_steps_through_the_card() {
    let mut c = card(3, 5000);
    let mut m = player(Pc::default());
    let (s, _) = say(&mut m, &mut c, "1", 0);
    assert!(s[0].starts_with("P 1 "), "{s:?}");
    // a song outside the queue makes the card's list the queue
    assert_eq!(s[1], "Q 1 000102");
    assert_eq!(s.last().unwrap(), "V 22");
    let (s, _) = say(&mut m, &mut c, "next", 0);
    assert!(s[0].starts_with("P 2 "), "{s:?}");
    // the start of a song: back is the one before
    let (s, _) = say(&mut m, &mut c, "back", 0);
    assert!(s[0].starts_with("P 1 "), "{s:?}");
    let (s, _) = say(&mut m, &mut c, "next", 0);
    assert!(s[0].starts_with("P 2 "));
    // past the queue's end with repeat off: stopped
    let (s, _) = say(&mut m, &mut c, "next", 0);
    assert!(s[0].starts_with('S'), "{s:?}");
    assert!(m.os.log.contains("music: song 2 skipped"));
    // repeat all: the queue goes round
    let (s, _) = say(&mut m, &mut c, "repeat all", 0);
    assert_eq!(s[0], "S 0 1");
    let (s, _) = say(&mut m, &mut c, "shuffle on", 0);
    assert_eq!(s[0], "S 1 1");
}

#[test]
fn a_pause_and_a_stop_rest_the_headset_and_nothing_else_does() {
    let mut c = card(2, 5000);
    let mut m = player(Pc::default());
    assert!(!say(&mut m, &mut c, "0", 0).1);
    let (s, rest) = say(&mut m, &mut c, "pause", 10);
    assert!(rest && s[0].starts_with("H 0 "), "{s:?}");
    assert!(m.paused);
    // played on: the headset is wanted again, not rested
    let (s, rest) = say(&mut m, &mut c, "pause", 20);
    assert!(!rest && s[0].starts_with("P 0 "));
    for w in ["volume 40", "seek 2", "shuffle on", "sound 13", "add 1 0"] {
        assert!(!say(&mut m, &mut c, w, 30).1, "{w} rested the headset");
    }
    let (s, rest) = say(&mut m, &mut c, "stop", 40);
    assert!(rest && s[0].starts_with('S'));
    // a pause with nothing playing is no word at all
    assert!(!say(&mut m, &mut c, "pause", 50).1);
}

#[test]
fn the_volume_the_sleep_timer_and_the_queue_s_edits() {
    let mut c = card(4, 3000);
    let mut m = player(Pc::default());
    say(&mut m, &mut c, "0", 0);
    assert_eq!(
        say(&mut m, &mut c, "volume 140", 0).0.last().unwrap(),
        "V 100"
    );
    let (s, _) = say(&mut m, &mut c, "sleep 2", 1000);
    assert_eq!(s.last().unwrap(), "Z 2");
    assert_eq!(m.sleep_at, Some(121_000));
    // a fade under way: the volume asked is kept for after it
    m.sleep_volume = Some(100);
    m.volume = 30;
    let (s, _) = say(&mut m, &mut c, "volume 50", 1000);
    assert_eq!((m.volume, m.sleep_volume), (30, Some(50)));
    assert!(s.contains(&String::from("V 50")), "{s:?}");
    // the timer off gives the fade's volume back
    let (s, _) = say(&mut m, &mut c, "sleep 0", 2000);
    assert_eq!((m.volume, m.sleep_at), (50, None));
    assert!(!s.iter().any(|l| l.starts_with('Z')));
    // Queue Up, Remove, Clear, Move Up
    say(&mut m, &mut c, "drop 2", 0);
    assert_eq!(say(&mut m, &mut c, "after 3 0", 0).0[1], "Q 0 000301");
    assert_eq!(say(&mut m, &mut c, "up 1", 0).0[1], "Q 0 000103");
    assert_eq!(say(&mut m, &mut c, "clear", 0).0[1], "Q 0 00");
    assert!(m.os.log.contains("music: song 3 to play next"));
    // ReplayGain by album, the second equalizer, the speaker's curve
    say(&mut m, &mut c, "sound 22", 0);
    assert_eq!(m.level, 1);
}

#[test]
fn a_station_without_wi_fi_never_opens_and_says_why() {
    let mut c = card(1, 3000);
    let mut m = player(Pc::default());
    m.radio(b"http://radio.example/stream");
    assert_eq!(
        (m.os.opened, m.radio, m.radio_why),
        (0, false, Some(Why::NoWifi))
    );
    let (s, _) = say(&mut m, &mut c, "volume 22", 0);
    assert!(s.contains(&String::from("R f 0 0")), "{s:?}");
    // with Wi-Fi the station is asked for; its refusal is kept for the app
    m.os.wifi = true;
    m.radio(b"http://radio.example/stream");
    assert_eq!((m.os.opened, m.radio_why), (1, Some(Why::Lookup)));
    assert_eq!(radio_code(Why::Refused(404)), (5, 404));
}

#[test]
fn the_loop_reads_the_song_ahead_itself_only_without_storage_s_worker() {
    for worker in [false, true] {
        let (card_img, start) = card(1, 200_000);
        let mut c = card(1, 200_000);
        let mut m = player(Pc {
            card: Some((card_img, start)),
            worker,
            ..Pc::default()
        });
        say(&mut m, &mut c, "0", 0);
        let mut lent = None;
        let mut tried = false;
        music_read(&mut m, &mut lent, &mut tried);
        // the card taken from the OS once, kept for the next pass
        assert!(tried && lent.is_some() && m.os.card.is_none());
        // an empty cache is under its half: the loop reads either way
        assert!(m.reads >= 1, "worker {worker}: {} reads", m.reads);
        // a cache over half full: the worker's to fill, not the loop's
        while m.cache.held() <= m.cache.capacity() / 2 {
            let (c0, s0) = lent.as_mut().unwrap();
            song_ahead(&mut m, c0, *s0, SONG_PIECE);
        }
        let before = m.reads;
        music_read(&mut m, &mut lent, &mut tried);
        assert_eq!(m.reads > before, !worker, "worker {worker}");
    }
}

/// os-0038 (kit, 2026-12-15): after Half-Life every song to the speaker
/// played 0 s: the game's runner had powered the codec and its link off,
/// the ring filled once and the engine never read it again. An engine
/// standing still past two parts' time is a stall; one that moves, or a
/// ring just started, is not; the clock wrapping is no stall either.
#[test]
fn a_speaker_engine_standing_still_is_a_stall() {
    let mut m = player(Pc::default());
    let part = 185_000; // a part of the ring (us)
    // a ring just started: its first look notes the place
    assert!(!m.speaker_stalled(0, 1_000, part));
    // the engine reads on: never a stall, however long the song
    for k in 1..100u32 {
        assert!(!m.speaker_stalled(k as usize * 64, 1_000 + k * 50_000, part));
    }
    let at = 1_000 + 99 * 50_000;
    // standing still: not yet at one part, still not at two
    assert!(!m.speaker_stalled(99 * 64, at + part, part));
    assert!(!m.speaker_stalled(99 * 64, at + 2 * part, part));
    // past two parts: a stall
    assert!(m.speaker_stalled(99 * 64, at + 2 * part + 1, part));
    // the clock wrapping while the engine reads on is no stall
    let mut m = player(Pc::default());
    assert!(!m.speaker_stalled(10, u32::MAX - 100, part));
    assert!(!m.speaker_stalled(20, 200, part));
    assert!(!m.speaker_stalled(20, 300, part));
}

/// kit os-0042: a station still connecting (Spotify's stream that never
/// answered) is nothing heard, so the volume ticks; once its sound
/// comes, it doesn't.
#[test]
fn a_station_not_yet_heard_lets_the_volume_tick() {
    let mut m = player(Pc {
        wifi: true,
        radio_ok: true,
        ..Pc::default()
    });
    m.radio(b"http://radio.example/stream");
    assert!(m.song.is_some() && !m.sounding());
    m.turn(40);
    assert!(m.take_tick(), "connecting: the tick heard");
    m.os.radio_playing = true;
    assert!(m.sounding());
    m.turn(60);
    assert!(m.take_tick(), "R850: heard over its sound too");
}

/// R806 (os-0038): a tick at each step of the slider's travel, from any
/// slider; none at 0; over a song too (R850).
#[test]
fn the_volume_ticks_at_each_step_over_a_song_too() {
    let mut c = card(1, 5000);
    let mut m = player(Pc::default());
    // a drag a point at a time, 22 to 62: eight steps
    let mut ticks = 0;
    for v in 23..=62 {
        say(&mut m, &mut c, &format!("volume {v}"), 0);
        ticks += u32::from(m.take_tick());
    }
    assert_eq!((m.volume, ticks), (62, 8));
    // a step too small is silent, a key's step is not
    m.turn(60);
    assert!(!m.take_tick());
    m.turn(65);
    assert!(m.take_tick() && !m.take_tick(), "once");
    // the same level again, and silence, are no tick
    m.turn(65);
    assert!(!m.take_tick());
    m.turn(0);
    assert!(!m.take_tick());
    m.turn(40);
    assert!(m.take_tick(), "unmuted");
    // R850 (os-0043, the user, a song playing): the tick sounds over
    // a song too, mixed into it
    m.turn(50);
    say(&mut m, &mut c, "0", 0);
    assert!(m.sounding());
    assert!(m.take_tick(), "owed before the song, still heard");
    m.turn(70);
    assert!(m.take_tick(), "over the song");
    m.paused = true;
    m.turn(75);
    assert!(m.take_tick());
}

/// Kit b2fd0b5d: a live stream to the speaker is read by
/// `music_fill` itself, even while each part waits for its whole
/// sound; the first parts fill once the cushion has come, and are
/// sound, not silence.
#[test]
fn a_station_on_the_speaker_is_read_while_its_parts_wait() {
    let one = include_bytes!("../../../lib/aac/data/transient48.aac");
    let sound: Vec<u8> = one.iter().copied().cycle().take(one.len() * 40).collect();
    let mut m = player(Pc {
        wifi: true,
        radio_ok: true,
        radio_playing: true,
        sound,
        ..Pc::default()
    });
    m.radio(b"http://hub.example/stream");
    let (mut card, mut tried) = (None, false);
    let mut part = std::vec![0u8; 4096];
    let (mut filled, mut loud) = (0, false);
    // passes 10 ms apart, the stream coming at its rate (about 1.1 KB
    // each: 20 seconds of it in 14 KB here, 16 frames a 0.34 s file)
    let per_pass = one.len() * 10 / 341;
    for _ in 0..400 {
        m.os.came += per_pass;
        if music_fill(&mut m, &mut part, &mut card, &mut tried, true, false) {
            filled += 1;
            loud |= part.iter().any(|&b| b != 0);
        }
    }
    assert!(m.os.read > 0, "the stream was read");
    assert!(filled > 20, "parts filled: {filled}");
    assert!(loud, "the parts are sound");
}

/// Kit 21 (today-0291: a station paused at 1,438 s, then thousands of
/// passes with no sound ready): let go on with nothing in hand, it waits
/// for its cushion again and then plays through the network's jitter.
#[test]
fn a_station_let_go_on_has_its_cushion_first() {
    let one = include_bytes!("../../../lib/aac/data/transient48.aac");
    let sound: Vec<u8> = one.iter().copied().cycle().take(one.len() * 90).collect();
    let mut m = player(Pc {
        wifi: true,
        radio_ok: true,
        radio_playing: true,
        sound,
        ..Pc::default()
    });
    let mut c = card(1, 5000);
    m.radio(b"http://hub.example/stream");
    let per_ms = |ms: usize| one.len() * ms / 341;
    let mut out = [0i16; 2 * 441];
    let mut pass = |m: &mut Music<Pc>, came: usize| {
        m.os.came += per_ms(came);
        radio_read(m);
        m.player.take(&mut out)
    };
    for _ in 0..300 {
        pass(&mut m, 10);
    }
    // the network quiet until nothing is in hand
    while pass(&mut m, 0) > 0 {}
    say(&mut m, &mut c, "pause", 0);
    assert!(m.paused);
    say(&mut m, &mut c, "pause", 0);
    assert!(!m.paused);
    // its sound 400 ms at a time
    let (mut begun, mut gaps) = (false, 0);
    for k in 0..1_000 {
        let n = pass(&mut m, if k % 40 == 0 { 400 } else { 0 });
        gaps += u32::from(begun && n < 441);
        begun |= n > 0;
    }
    assert!(begun, "it plays again");
    assert_eq!(gaps, 0, "passes short of sound once it plays");
    // (no dry spell of the station's: the cushion doesn't grow)
    assert_eq!(m.player.cushion(), (crate::music::LIVE_START_MS, 0));
}

/// R1111: a film's sound (samples behind a WAV header, as an AVI's come):
/// it starts with its small cushion measured in its own rate, a hold keeps
/// what the ring still has and goes on from it with no sample lost, and it
/// is no song of Music's.
#[test]
fn a_film_held_up_goes_on_from_the_sample_it_stopped_at() {
    use crate::speaker::{PARTS, PRE, ahead};
    const PART: usize = 1_024 * 4;
    let mut wav = b"RIFF\xFF\xFF\xFF\x7FWAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    wav.extend(44_100u32.to_le_bytes());
    wav.extend((44_100u32 * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data\xDB\xFF\xFF\x7F");
    // Each frame its own number, small enough to pass any gain unchanged.
    wav.extend((0..200_000u32).flat_map(|n| (n % 60_000 + 1).to_le_bytes()));
    let mut m = player(Pc {
        came: usize::MAX,
        sound: wav,
        ..Pc::default()
    });
    let mut c = card(2, 60_000);
    m.film(7);
    assert!(m.sounding() && m.film == Some(7));
    assert!(say(&mut m, &mut c, "state", 0).0[0].starts_with('S'));
    let mut none = None;
    let mut ring = std::vec![0u8; PART * PARTS];
    let mut next = 0;
    while next < 20 {
        let part = &mut ring[next * PART..(next + 1) * PART];
        if music_fill(&mut m, part, &mut none, &mut true, false, false) {
            next += 1;
        }
    }
    let frame = |ring: &[u8], k: usize| {
        u32::from_le_bytes([
            ring[4 * k],
            ring[4 * k + 1],
            ring[4 * k + 2],
            ring[4 * k + 3],
        ])
    };
    let first = frame(&ring, 0);
    // Held up 5 parts and 100 frames in.
    m.spk = Some(next);
    let heard = m.film_heard(5 * PART + 400, ring.len()).unwrap();
    assert!((heard - (5 * 1_024 + 100) * 1_000_000 / 44_100).abs() < 30);
    assert!(say(&mut m, &mut c, "pause", 0).1 || m.film_key);
    m.paused = true;
    m.film_held(&mut ring, 5);
    assert_eq!((m.film_kept, m.spk), (Some(15), None));
    assert_eq!(frame(&ring, 0), first + 5 * 1_024, "the part it was in");
    // On from there: the parts kept, then new ones.
    m.paused = false;
    let kept = usize::from(m.film_kept.take().unwrap());
    assert!(kept >= PRE && ahead(kept, 0) == kept);
    let part = &mut ring[kept * PART..(kept + 1) * PART];
    assert!(music_fill(&mut m, part, &mut none, &mut true, false, false));
    for k in 0..(kept + 1) * 1_024 {
        assert_eq!(frame(&ring, k), first + (5 * 1_024 + k) as u32, "{k}");
    }
    // A volume's tick in the ring: the film has to find its place again.
    m.film_kept = Some(15);
    m.ring_taken();
    assert_eq!(m.film_kept, Some(0));
    // A song asked for takes the sound; no station is closed for it.
    say(&mut m, &mut c, "1", 0);
    assert!(m.film.is_none() && !m.radio && m.song.unwrap().1 == 1);
}

/// A song that can't be played says why when it is asked for, and is passed
/// over in the queue, which goes on with the next.
#[test]
fn a_song_that_cant_be_played_is_passed_over() {
    let wma = &include_bytes!("../../../lib/asf/data/tones.wma")[..];
    let coding = wma
        .windows(3)
        .position(|w| w == [0x61, 1, 2] || w == [0x61, 1, 1]);
    let mut pro = wma.to_vec();
    pro[coding.unwrap()] = 0x62;
    pro[coding.unwrap() + 2] = 6;
    let files = [("X.WMA", &pro[..]), ("Y.WMA", &pro[..]), ("Z.WMA", wma)];
    let mut c = card_with(1, 4_000, &files);
    let mut m = player(Pc::default());
    let mut out = [0u8; 1024];
    let refused = ask(&mut m, &mut c.0, c.1, b"1", 0, &mut out);
    assert_eq!(refused.err(), Some("it is surround or studio sound"));
    say(&mut m, &mut c, "0", 0);
    let (lines, _) = say(&mut m, &mut c, "next", 0);
    assert!(lines[0].starts_with("P 3 "), "{lines:?}");
    // the only songs left can't be: the queue stops, never goes round them
    let mut c = card_with(0, 0, &files[..2]);
    let mut m = player(Pc::default());
    let _ = ask(&mut m, &mut c.0, c.1, b"repeat all", 0, &mut out);
    assert!(ask(&mut m, &mut c.0, c.1, b"0", 0, &mut out).is_err());
    assert!(ask(&mut m, &mut c.0, c.1, b"next", 0, &mut out).is_err());
}

/// A song paused and played on: not a sample of it lost (0.7 s were, the
/// ring's, at every pause), and the place told is the one heard, by what the
/// ring holds: half a second ahead of the sound until 2026-12-26, so the
/// lyrics' words ran early and jumped after a pause.
#[test]
fn a_song_paused_goes_on_from_what_was_heard_and_says_that_place() {
    use crate::speaker::PARTS;
    const PART: usize = 1_024 * 4;
    let mut wav = b"RIFF\xFF\xFF\xFF\x7FWAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    wav.extend(44_100u32.to_le_bytes());
    wav.extend((44_100u32 * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data\xDB\xFF\xFF\x7F");
    wav.extend((0..200_000u32).flat_map(|n| (n % 60_000 + 1).to_le_bytes()));
    let mut m = player(Pc {
        came: usize::MAX,
        sound: wav,
        ..Pc::default()
    });
    let mut c = card(2, 60_000);
    // (its samples come as a film's do: the fake card's songs are noise)
    m.film(7);
    let mut none = None;
    let mut ring = std::vec![0u8; PART * PARTS];
    let mut next = 0;
    while next < 20 {
        let part = &mut ring[next * PART..(next + 1) * PART];
        if music_fill(&mut m, part, &mut none, &mut true, false, false) {
            next += 1;
        }
    }
    (m.film, m.radio) = (None, false);
    m.song = Some((crate::cardfiles::Opened::stream(), 1));
    let place = |m: &mut Music<Pc>, c: &mut (Card, u32), words: &str| {
        let (s, _) = say(m, c, words, 0);
        let w: Vec<String> = s[0].split(' ').skip(8).map(String::from).collect();
        (s[0].starts_with('P'), w.join(" "))
    };
    // 5 parts and 100 frames in: 5,220 frames of the 20,480 decoded
    m.speaker_at(5 * PART + 400, ring.len(), next);
    assert_eq!(place(&mut m, &mut c, "state"), (true, "118".into()));
    assert_eq!(place(&mut m, &mut c, "pause"), (false, "118".into()));
    let part_5 = ring[5 * PART..6 * PART].to_vec();
    m.film_held(&mut ring, 5);
    assert_eq!((m.film_kept, m.spk), (Some(15), None));
    assert!(ring[..PART] == part_5[..], "the part it was in, first");
    assert_eq!(place(&mut m, &mut c, "state"), (false, "116".into()));
    assert_eq!(place(&mut m, &mut c, "pause"), (true, "116".into()));
    // the ring played over meanwhile: on without those parts, said so
    m.ring_taken();
    assert_eq!(place(&mut m, &mut c, "state"), (true, "464".into()));
    // a song just decoded behind the end of another: its first note's wait
    say(&mut m, &mut c, "1", 0);
    m.speaker_at(0, ring.len(), 0);
    let (_, w) = place(&mut m, &mut c, "state");
    assert_eq!(w, "0 743");
    // a station goes on from now, keeping nothing
    (m.radio, m.spk) = (true, Some(4));
    m.film_held(&mut ring, 0);
    assert!(m.film_kept.is_none());
}
