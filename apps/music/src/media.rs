//! The card pipeline the ring and the Music app share (R787c step 6): the
//! card's file lists, the pictures being read (one JPEG reader), the
//! player's link and Music itself, its covers' finder, and the questions
//! the program asks the OS's card and network for them. Its own part so
//! the Music app can hold it without the ring's pages; `here` is the page
//! (or app) shown, which decides what is asked first.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::did;
use rp_pim::jpeg_out::Writer;

/// See the module.
pub struct Media {
    pub icons: [Option<Pic>; ICONS],
    pub icons_got: Got,
    /// Songs, then pictures ([`KINDS`]).
    pub files: [Files; 2],
    pub thumbs: [Thumb; THUMBS],
    /// The picture being read: its decoder and its sums' slot.
    pub dec: rp_pim::jpeg::Decoder,
    pub acc: Option<Pic>,
    /// The offset of the picture's next piece, and whether its reading
    /// has started.
    pub reading: u64,
    pub started: bool,
    pub asking: Option<Ask>,
    pub fetched: Option<(Pic, u32)>,
    /// R880: the card song whose cover the next piece is (set by the
    /// card's answers only), the song whose cover is being read to be
    /// kept small, the one whose small copy waits in `fetched`, and the
    /// albums already kept small this time (never twice).
    pub card_song: Option<u8>,
    pub shrink: Option<u8>,
    pub shrunk_wait: Option<u8>,
    pub shrunk: [u32; 8],
    /// The small copy itself, in the app's own memory (kit 38243dec: a
    /// copy left in a picture slot read back empty in the OS's later
    /// calls for the bytes, so the card refused it as "not a picture").
    pub small: [u8; SMALL_MAX],
    pub small_len: usize,
    /// The small copy being written.
    writing: Option<Small>,
    /// A picture chosen as the album's cover: the picture, the song, and
    /// how it stands (asking, kept: `Idle`, or `NotKept`).
    pub picked: Option<(u8, u8, Find)>,
    pub m: music_app::Music,
    /// The playing song's cover from LegacySync (K12): its address, asked
    /// for, to be looked for now, its bytes being read; when it was asked
    /// for and last looked for; another answer on its way over the same
    /// connection.
    pub cover_at: Text<160>,
    pub cover_told: bool,
    pub cover_look: bool,
    pub cover_in: bool,
    pub cover_ms: Option<(u32, u32)>,
    /// R1051: a radio song's cover on its way while the last picture
    /// (the station's sleeve, or the song before's) stays on the hero
    /// until it is in.
    pub song_swap: bool,
    /// R1050: the tuned station's logo, found by the X51v itself
    /// (`logo:<id>`): its sleeve with no LegacySync, and whenever a song of
    /// its has no cover.
    logo_at: Text<48>,
    /// The song before's cover, to free at the next tick.
    let_go: Option<Pic>,
    /// R923: when the deck's and the cover's pictures were last looked
    /// at ([`Self::heal`]); a piece refused for want of room, retried.
    pub healed_at: u32,
    /// (a bit a picture: the deck's pieces, and [`COVER_ROOM`]; R1089).
    pub roomless: u32,
    /// R1049: a word for the player on its way ([`Self::player_ask`]), and
    /// the question it went before, taken up again at its answer.
    pub worded: bool,
    parked: Option<Ask>,
    pub hub_busy: bool,
    /// R1067: the cover last asked of the card's kept ones and not there
    /// (its slot, its song or album, its name's hash), and the key it is
    /// kept by once decoded; that picture waiting to be kept; and the card
    /// refusing them (no room), so no more are offered.
    pub art_key: Option<((u8, u8, u64), u64)>,
    pub art_put: Option<(Pic, u64)>,
    /// A big cover's own key while its small copy is read in its place:
    /// the finished picture is kept by both, or each start found the big
    /// one, made it small and kept it again (emu-covers, 2026-12-24).
    pub art_big: Option<((u8, u8, u64), u64)>,
    pub art_full: bool,
    /// The row of Spotify's page whose cover is on its way (one at a time:
    /// the connection keeps one answer).
    pub row: Option<RowCover>,
    /// The page shown (the host's, set before each question or answer).
    pub here: u8,
    /// R1060: the bar's small cover found no room (said once).
    pub dock_roomless: bool,
    /// Which of the card's icons the host draws (only those are cut).
    pub wanted: fn(u8) -> bool,
}

/// A row's cover on its way from LegacySync (K12). Rule 0: a streaming app
/// asks for every picture of a list at once and keeps them all; ours asks for
/// those on the screen alone, the 64 px ones (2 KB each), behind every list
/// and key, and drops one under way the moment a tap wants the connection.
pub struct RowCover {
    /// Its picture's slot, its row, and which page that is of.
    pub k: u8,
    pub n: u8,
    pub epoch: u8,
    pub at: Text<160>,
    /// The card was asked for it, finished, first (ADR-0044); what it is to
    /// be kept by.
    kept: bool,
    key: Option<u64>,
    told: bool,
    look: bool,
    reading: bool,
    /// When it was asked for and last looked for (ms).
    when: Option<(u32, u32)>,
}

/// A cover's key on the card by its address.
fn key_at(at: &[u8]) -> u64 {
    at.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// How often a row's cover is looked for (ms), and how long it may take.
const ROW_POLL_MS: u32 = 40;
/// R880: a card cover bigger than this (bytes) is kept small for its
/// album once read: 176 pixels at quality 90 is 7-15 KB, so a cover
/// already under it gains little.
/// (R896: the card's `BIG_COVER` reads the kept copy over this: the same.)
const SHRINK_OVER: u32 = 32 * 1024;
/// The small copy's room (bytes): a 176-pixel sleeve at quality 90 is
/// 6-14 KB (kit 38243dec: 5,767 and 13,510).
const SMALL_MAX: usize = 16 * 1024;
/// How many of its 121 squares are written a tick (R880): half a row, about
/// 600,000 instructions of the whole's 11 million.
const SLICE: usize = 6;
/// The qualities tried until it fits that.
const QUALITIES: [u8; 3] = [90, 80, 70];

/// An album's small copy being written ([`Media::keep_small`]): the song it
/// was read for, the bytes it was read from, which quality it is at.
struct Small {
    song: u8,
    from: u64,
    tries: u8,
    w: Writer,
}
const ROW_WAIT_MS: u32 = 8_000;

/// How often a tick asks the playing song's state again (ms): its place
/// and its end. os-0038: every tick asked it, at the frame rate while
/// anything moved, 5,821 round trips through the OS in a 38-minute run
/// (each a line on the card), where Windows Mobile's player moves its
/// progress once a second. A key or a tap still asks at once.
pub const STATE_EVERY_MS: u32 = 1_000;

/// The deck's motion's own pace: a step a refresh at 60 fps.
pub const STEP_MS: u32 = 16;

/// [`Media::roomless`]'s bit for the song's cover.
const COVER_ROOM: u32 = 1 << 31;

/// The bit slot `n`'s cover waits for room under (a row's or an album's is
/// asked for again as it is shown: none).
const fn cover_bit(n: u8) -> u32 {
    if n == COVER { COVER_ROOM } else { 0 }
}

/// Whether a slot was there (given back at once).
fn room(pics: &rp_app::Pics<'static>, slot: Option<Pic>) -> bool {
    slot.inspect(|&p| pics.free(p)).is_some()
}

impl Media {
    /// A tick at `ms` while a song plays: its state asked again once
    /// [`STATE_EVERY_MS`] has passed since the last.
    pub fn ticked(&mut self, ms: u32) {
        // R1051: a station playing alone (no card song: `live`) asked
        // after too, its song's title and cover following each song
        if (self.m.deck_playing().is_some() || self.connecting())
            && ms.wrapping_sub(self.m.state_at) >= STATE_EVERY_MS
        {
            self.m.state_at = ms;
            self.m.asked_player = false;
        }
        self.row_step(ms);
        if self.cover_waits() && !self.cover_in {
            let (asked, looked) = *self.cover_ms.get_or_insert((ms, ms));
            if ms.wrapping_sub(asked) >= crate::cloud::WAIT_MS {
                self.cover_lost();
                self.cover_told = false;
                // R902 (2026-12-19: Spotify's Now Playing with an empty
                // case, nothing in the card log): the wait's end was the
                // one loss that said nothing
                self.m.said =
                    Text::of(b"Spotify's cover: not in 30 s after LegacySync took the ask");
            } else if ms.wrapping_sub(looked) >= crate::cloud::POLL_MS {
                (self.cover_ms, self.cover_look) = (Some((asked, ms)), true);
            }
        }
    }

    /// A picture refused for want of room (R923): asked again a second on,
    /// said in the log. Out of line: its words kept out of the reader's
    /// frame (`cargo xtask ci`'s stack rule).
    #[inline(never)]
    fn no_room(&mut self, bit: u32, said: &[&[u8]]) {
        self.roomless |= bit;
        let mut t = Text::EMPTY;
        said.iter().for_each(|w| t.push(w));
        self.m.said = t;
    }

    /// R923 (2026-12-20: the hero): the deck's pieces and the cover held
    /// as read while their pictures were gone (taken back while the
    /// program was away, its warm copy's frozen pictures not all put back,
    /// the shell short of room): the deck drew empty glass that never
    /// moved and the sleeve bare, and nothing read them again. Once a
    /// second each is looked at (the OS maps the picture, nothing copied)
    /// and one gone is read again; a piece refused for want of room is
    /// asked again too, never left failed for good (a file of the wrong
    /// size still is: an old card).
    pub fn heal(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        if self.writing.is_some() {
            self.keep_small_step(pics);
        }
        if let Some(p) = self.let_go.take() {
            pics.free(p);
        }
        if cx.ms.wrapping_sub(self.healed_at) < 1000 {
            return;
        }
        self.healed_at = cx.ms;
        let gone = |t: Thumb| matches!(t, Thumb::Made(p) if pics.read(p, |_| ()).is_none());
        // (a tonearm piece is read again at the place the arm is at)
        let mut lost = 0u32;
        for a in &mut self.m.art {
            if gone(*a) {
                *a = Thumb::No;
                lost += 1;
            }
        }
        for i in 0..self.m.arm_in.len() {
            if gone(self.m.arm_in[i]) {
                self.m.arm_in = [Thumb::No; 2];
                self.m.arm_in_at = ARM_NONE;
                lost += 1;
                break;
            }
        }
        if gone(self.m.cover) && self.reading == 0 && !self.started {
            self.m.cover = Thumb::No;
            (
                self.cover_told,
                self.cover_look,
                self.cover_in,
                self.cover_ms,
            ) = (false, false, false, None);
            lost += 1;
        }
        // R1089 (2026-12-24, the emulator's station: a cover too big was
        // searched for and read again every second for as long as another
        // picture had no room, and that one's file read off the card
        // again each time): only the one that had no room is asked again,
        // once there is a slot for it
        for (k, a) in self.m.art.iter_mut().enumerate() {
            let (_, w, h, _) = ART[k];
            if self.roomless & 1 << k != 0
                && (*a != Thumb::Failed || room(pics, pics.alloc_exact(w, h)))
            {
                self.roomless &= !(1 << k);
                if *a == Thumb::Failed {
                    *a = Thumb::No;
                }
            }
        }
        if self.roomless & COVER_ROOM != 0
            && self.reading == 0
            && !self.started
            && room(
                pics,
                pics.alloc_exact(kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE),
            )
            && room(pics, pics.alloc(kit::MUSIC_SLEEVE, kit::MUSIC_SLEEVE))
        {
            self.roomless &= !COVER_ROOM;
            if self.m.cover == Thumb::Failed {
                self.m.cover = Thumb::No;
                (
                    self.cover_told,
                    self.cover_look,
                    self.cover_in,
                    self.cover_ms,
                ) = (false, false, false, None);
            }
        }
        if lost > 0 {
            self.say(&[
                Bit::T(b"the deck's pictures: "),
                Bit::N(u64::from(lost)),
                Bit::T(b" gone, read again (R923)"),
            ]);
        }
    }

    /// A row's cover on its way looked for at `ms`, or given up.
    fn row_step(&mut self, ms: u32) {
        let Some(r) = self.row.as_mut().filter(|r| r.told && !r.reading) else {
            return;
        };
        let (asked, looked) = *r.when.get_or_insert((ms, ms));
        if ms.wrapping_sub(asked) >= ROW_WAIT_MS {
            self.row_done(false);
        } else if ms.wrapping_sub(looked) >= ROW_POLL_MS {
            (r.when, r.look) = (Some((asked, ms)), true);
        }
    }

    /// Whether a row's cover can be asked for: nothing else is half read,
    /// asked for over the connection, or wanted of it first.
    #[must_use]
    pub fn row_free(&self) -> bool {
        let deck = self.m.song.n == Some(RADIO_SONG)
            && self.m.song.kind == b'J'
            && self.m.cover == Thumb::No;
        self.row.is_none() && !self.started && !self.hub_busy && !deck
    }

    /// The slot and the row a cover is wanted for.
    #[must_use]
    pub fn row_want(&self) -> Option<(u8, u8)> {
        // (a page's fifty, or Spotify's own page's few)
        let mut shown = self.m.shown.iter().copied();
        let n = shown.find(|&n| n < 64 || (crate::tiles::ROW0..u8::MAX).contains(&n))?;
        let k = self.m.sleeves.iter().position(|t| *t == Thumb::No)?;
        Some((k as u8, n))
    }

    /// Row `n`'s cover begun, into slot `k`, from `at`.
    pub fn row_begin(&mut self, k: u8, n: u8, epoch: u8, at: &[u8]) {
        self.row = Some(RowCover {
            k,
            n,
            epoch,
            at: Text::of(at),
            kept: false,
            key: None,
            told: false,
            look: false,
            reading: false,
            when: None,
        });
        // (an address cut short would be another's)
        if at.is_empty() || at.len() > 160 {
            self.row_done(false);
        }
    }

    /// The cover under way left: something else wants the connection, or its
    /// page is gone.
    pub fn row_drop(&mut self) {
        if self.row.take().is_some_and(|r| r.reading) {
            (self.reading, self.started) = (0, false);
        }
    }

    /// It is in (`true`), or it has none.
    fn row_done(&mut self, made: bool) {
        let Some(r) = self.row.take() else { return };
        let k = usize::from(r.k);
        if made {
            self.m.sleeve_of[k] = r.n;
        } else {
            self.m.row_bare |= 1u64 << (r.n % 64);
            if self.m.sleeves[k] == Thumb::Failed {
                self.m.sleeves[k] = Thumb::No;
            }
        }
        for w in self.m.shown.iter_mut().filter(|w| **w == r.n) {
            *w = u8::MAX;
        }
    }

    /// What the row's cover is kept by on the card, or `None`: LegacySync
    /// may draw a station's better another day ([`Self::art_name`]).
    fn row_key(&self) -> Option<u64> {
        let at = self.row.as_ref()?.at.get();
        (!at.is_empty() && !at.starts_with(b"radio:")).then(|| key_at(at))
    }

    /// The card's answer for a row's cover: the finished picture, shown as it
    /// is, or none, and it comes over the connection.
    #[inline(never)]
    #[optimize(size)]
    fn row_kept(&mut self, body: &[u8], cx: &Ctx) {
        let Some(k) = self.row.as_mut().map(|r| {
            r.kept = true;
            r.key = body.as_array::<8>().map(|k| u64::from_le_bytes(*k));
            r.k
        }) else {
            return;
        };
        let slot = music_app::SLEEVE0 + k;
        if let Some((out, pics)) = self.finished(slot, body, cx) {
            self.cover_made(slot, out, pics);
            self.row_done(true);
        }
    }

    /// Slot `n`'s finished picture (`body`, whole) in the store; `None`: not
    /// one, or no room.
    fn finished<'p>(
        &mut self,
        n: u8,
        body: &[u8],
        cx: &Ctx<'p, '_>,
    ) -> Option<(Pic, &'p rp_app::Pics<'static>)> {
        let side = self.slot_side(n);
        let pics = cx
            .pics
            .filter(|_| body.len() == usize::from(side) * usize::from(side) * 2)?;
        self.make_way(n, pics);
        let out = pics.alloc_exact(side / 2, side)?;
        pics.write(out, |px| {
            for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                *p = u32::from_le_bytes(*b);
            }
        });
        Some((out, pics))
    }

    /// The next step of a row's cover.
    fn row_next(&self) -> Option<Ask> {
        use crate::cloud::Hub;
        let r = self.row.as_ref()?;
        if !r.kept && self.row_key().is_some() {
            return Some(Ask::RowKept);
        }
        if !r.told {
            return Some(Ask::Hub(Hub::Row));
        }
        (r.reading || r.look).then_some(Ask::Hub(Hub::RowTaken))
    }

    /// A row's piece, or why there is none.
    fn row_piece(&mut self, ok: bool, body: &[u8], cx: &Ctx) {
        // (dropped while it was asked: nobody's)
        let Some(r) = self.row.as_mut() else { return };
        r.look = false;
        let slot = music_app::SLEEVE0 + r.k;
        match body.split_first() {
            Some((b'-', _)) if ok => {}
            Some((b'+', b)) if ok => {
                r.reading = true;
                let r_key = r.key;
                self.thumb_piece(slot, true, b, cx);
                if !self.started {
                    let made = match *self.slot(slot) {
                        Thumb::Made(pic) => Some(pic),
                        _ => None,
                    };
                    // (kept finished: never fetched or decoded again)
                    if let (Some(pic), Some(key), None, false) =
                        (made, r_key, self.art_put, self.art_full)
                    {
                        self.art_put = Some((pic, key));
                    }
                    self.row_done(made.is_some());
                }
            }
            _ => {
                self.thumb_piece(slot, false, b"", cx);
                self.row_done(false);
            }
        }
    }

    /// A station asked for and not heard yet: its state is asked as a
    /// playing song's is (it was asked once, and its card said Connecting
    /// until a key or a tap).
    fn connecting(&self) -> bool {
        self.m.station.is_some_and(|s| s.phase == b'c')
    }

    /// R1087: the wait for a cover ended with no answer begun, so the
    /// connection is free for a page: still wanted (`again`), it is asked
    /// for after it; else (the dial has left its station) it is let go.
    pub fn cover_yields(&mut self, again: bool) {
        if self.cover_told && !self.cover_in && !self.started {
            (self.cover_told, self.cover_look, self.cover_ms) = (false, false, None);
            if !again {
                self.logo_at = Text::EMPTY;
                self.cover_lost();
            }
        }
    }

    /// Whether the playing song's cover is on its way from LegacySync.
    #[must_use]
    pub fn cover_waits(&self) -> bool {
        self.cover_told && (self.m.cover == Thumb::No || self.song_swap)
    }

    /// A cover lost: the made sleeve shows. The picture a radio song's was
    /// swapping in for is the song's before it: let go, never kept as
    /// this one's; the station's own sleeve stays, or is asked for (R1050).
    fn cover_lost(&mut self) {
        let logo = self.logo_at;
        let was_song = self.cover_at.get().starts_with(b"song:");
        if core::mem::take(&mut self.song_swap) && self.shows_logo() {
            self.cover_at = Text::of(logo.get());
            return;
        }
        // (one with no room yet is asked for again itself: `heal`)
        if was_song && !logo.is_empty() && self.roomless & COVER_ROOM == 0 {
            if let Thumb::Made(p) = core::mem::replace(&mut self.m.cover, Thumb::No) {
                self.let_go = Some(p);
            }
            self.cover_at = Text::of(logo.get());
            self.m.song.kind = b'J';
            (self.reading, self.started) = (0, false);
            (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
            self.cover_ms = None;
            return;
        }
        if let Thumb::Made(p) = core::mem::replace(&mut self.m.cover, Thumb::Failed) {
            self.let_go = Some(p);
        }
    }

    /// Whether the picture up is the tuned station's sleeve, no song's.
    fn shows_logo(&self) -> bool {
        matches!(self.m.cover, Thumb::Made(_)) && !self.m.song_art && !self.logo_at.is_empty()
    }

    /// R1051: one of the X51v's own stations is up (connecting or
    /// playing), holding the one connection LegacySync's would take.
    #[must_use]
    pub fn station_holds_link(&self) -> bool {
        self.m.hub_song.is_empty()
            && self
                .m
                .station
                .is_some_and(|s| matches!(s.phase, b'c' | b'p'))
    }

    /// The station played last as the store has it, where another than ours:
    /// Today's Radio widget played it (R1146), and its name is on the deck.
    #[optimize(size)]
    #[inline(never)]
    fn played_elsewhere(&mut self, cx: &Ctx) {
        let mut r = [0u8; 320];
        if !rp_app::menu::load(cx, b"Music station", &mut r) {
            return;
        }
        let n = r.iter().position(|&c| c == 0).unwrap_or(r.len());
        let rec = crate::tuner::Rec::of(&r[..n]);
        let url = crate::tuner::Station::read(rec.get()).url;
        if !url.is_empty() && url != self.m.url.get() {
            self.m.url = Text::of(url);
            self.m.tune.tuned = rec;
        }
    }

    /// R1051: a station found on the deck with another song's words (tuned
    /// elsewhere, or as a card song played on): its own words, no cover
    /// yet (its song's asked for by its title), the card song's let go.
    #[optimize(size)]
    #[inline(never)]
    fn adopt_station(&mut self, name: &[u8], cx: &Ctx) {
        self.m.song = Song {
            n: Some(RADIO_SONG),
            title: Text::of(name),
            artist: Text::EMPTY,
            album: Text::EMPTY,
            kind: b'-',
        };
        if let (Thumb::Made(old), Some(pics)) = (self.m.cover, cx.pics) {
            pics.free(old);
        }
        self.m.cover = Thumb::Failed;
        (self.cover_at, self.logo_at) = (Text::EMPTY, Text::EMPTY);
        (self.reading, self.started) = (0, false);
        (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
        (self.cover_ms, self.song_swap, self.m.song_art) = (None, false, false);
        self.m.said = Text::of(b"radio: a station on the deck with another's words: its own now");
    }

    /// R1051 (2026-12-24, and fast): a station's new song (its title,
    /// `Artist - Song` as stations say it) has its own cover asked for,
    /// found by the X51v itself (`ask cover song:`), LegacySync or not;
    /// the hero's picture stays until it is in.
    #[optimize(size)]
    #[inline(never)]
    pub fn song_cover(&mut self, title: &[u8]) {
        let title = title.trim_ascii();
        if title.is_empty() || self.m.song.n != Some(RADIO_SONG) || !self.m.hub_song.is_empty() {
            return;
        }
        let (artist, song) = match title.windows(3).position(|w| w == b" - ") {
            Some(i) => (title[..i].trim_ascii(), title[i + 3..].trim_ascii()),
            None => (&b""[..], title),
        };
        if song.is_empty() {
            return;
        }
        let mut at = Text::of(b"song:");
        at.push(artist);
        at.push(b"\t");
        at.push(song);
        self.cover_at = at;
        self.m.song.kind = b'J';
        self.song_swap = matches!(self.m.cover, Thumb::Made(_));
        if !self.song_swap {
            self.m.cover = Thumb::No;
        }
        (self.reading, self.started) = (0, false);
        (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
        self.cover_ms = None;
        let mut t = Text::of(b"radio: the song's cover asked for, ");
        t.push(if self.song_swap {
            b"the picture before kept till it comes"
        } else {
            b"none shown till it comes"
        });
        self.m.said = t;
    }

    /// Whether an album's small copy is being written, a slice a tick.
    #[must_use]
    pub const fn writes(&self) -> bool {
        self.writing.is_some()
    }

    /// Whether a step of the clock has something to look for.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.writes()
            || self.here == MUSIC && (self.connecting() || self.cover_waits() || self.row.is_some())
    }

    /// The player's answer about LegacySync's song (its `L` line, K12): on
    /// the deck as a song of the card's is, its cover asked for when it is
    /// another.
    pub(crate) fn hub_plays(&mut self, body: &[u8], cx: &Ctx) {
        let line = body
            .split(|&c| c == b'\n')
            .find_map(|l| l.strip_prefix(b"L "));
        let s = line
            .and_then(|l| rp_hublink::State::read(core::str::from_utf8(l).ok()?))
            .filter(|s| !s.uri.is_empty());
        let radio = playing_of(body).filter(|p| p.n == RADIO_SONG);
        let (Some(s), Some(p)) = (s, radio) else {
            // (R889: an answer without LegacySync's line is no new song)
            if radio.is_none() {
                self.m.hub_song = Text::EMPTY;
            }
            return;
        };
        self.m.playing = Some(Playing {
            held: p.held || !s.playing,
            secs: s.at / 1000,
            part: (u64::from(s.at.min(s.long)) * 1000 / u64::from(s.long.max(1))) as u16,
            ms: s.at,
            ..p
        });
        // R1022: a station LegacySync plays is a station here too (its
        // card, the tuner's needle): the station its artist, the song its
        // stream named the title
        self.m.station = s.uri.starts_with("radio:").then(|| {
            let title: &[u8] = if s.name == s.by {
                b""
            } else {
                s.name.as_bytes()
            };
            Station {
                phase: b'p',
                held: p.held || !s.playing,
                name: Text::of(s.by.as_bytes()),
                title: Text::of(title),
                why: 0,
                status: 0,
            }
        });
        self.m.hub_secs = s.long / 1000;
        self.m.modes = (s.shuffle, s.repeat);
        // (what comes next is the PC's player's to know)
        (self.m.qlen, self.m.qat) = (0, 0);
        // (an address cut short would be another's: none then)
        let cover = s.cover.as_bytes();
        let whole = !cover.is_empty() && cover.len() <= 160;
        if self.m.hub_song.get() == s.uri.as_bytes() && self.m.song.n == Some(RADIO_SONG) {
            // R977 (2026-12-22; today-0218): Soloist names a song that
            // follows on by itself before it knows its cover, and
            // LegacySync says the same song again once it does. The
            // cover come late is taken then; the song stays as it is.
            if whole && self.m.song.kind != b'J' {
                self.cover_at = Text::of(cover);
                self.m.song.kind = b'J';
                if self.m.song.album.is_empty() {
                    self.m.song.album = Text::of(s.album.as_bytes());
                }
                (self.reading, self.started) = (0, false);
                (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
                self.m.said = Text::of(b"Spotify's song: its cover named late (R977)");
            }
            return;
        }
        self.m.hub_song = Text::of(s.uri.as_bytes());
        self.logo_at = Text::EMPTY;
        self.m.song_art = false;
        self.cover_at = Text::of(if whole { cover } else { b"" });
        // in the card log: what came with it (kit os-0041: no cover and no
        // length, and nothing said where they were lost)
        self.say(&[
            Bit::T(b"Spotify's song, "),
            Bit::N(u64::from(s.long / 1000)),
            Bit::T(b" s long, "),
            Bit::T(if whole {
                b"its cover named"
            } else if cover.is_empty() {
                b"no cover named"
            } else {
                b"its cover's address too long"
            }),
        ]);
        self.m.song = Song {
            n: Some(RADIO_SONG),
            title: Text::of(s.name.as_bytes()),
            artist: Text::of(s.by.as_bytes()),
            album: Text::of(s.album.as_bytes()),
            kind: if whole { b'J' } else { b'-' },
        };
        if let (Thumb::Made(old), Some(pics)) = (self.m.cover, cx.pics) {
            pics.free(old);
        }
        self.m.cover = Thumb::No;
        (self.reading, self.started) = (0, false);
        (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
    }

    /// R1013: a station's words on the deck and its sleeve (`radio:<id>`,
    /// made by LegacySync) asked for the way a Spotify song's cover is,
    /// before the station plays (once it does, the one connection is its).
    /// `far`: LegacySync there to make it; else the X51v makes it itself of
    /// the station's logo (R1050), beside the station, which never waits.
    #[optimize(size)]
    #[inline(never)]
    pub fn tune_sleeve(&mut self, st: &crate::tuner::Station<'_>, far: bool, cx: &Ctx) {
        let whole = !st.cover.is_empty() && st.cover.len() <= 160;
        self.m.song = Song {
            n: Some(RADIO_SONG),
            title: Text::of(st.name),
            artist: Text::of(st.by),
            album: Text::of(st.how),
            kind: if whole { b'J' } else { b'-' },
        };
        self.m.hub_song = Text::EMPTY;
        if let (Thumb::Made(old), Some(pics)) = (self.m.cover, cx.pics) {
            pics.free(old);
        }
        // (none to ask for: as good as read)
        self.m.cover = if whole { Thumb::No } else { Thumb::Failed };
        self.logo_at = Text::EMPTY;
        if let Some(id) = st.cover.strip_prefix(b"radio:").filter(|i| i.len() <= 40) {
            self.logo_at = Text::of(b"logo:");
            self.logo_at.push(id);
        }
        self.cover_at = if far || self.logo_at.is_empty() {
            Text::of(if whole { st.cover } else { b"" })
        } else {
            Text::of(self.logo_at.get())
        };
        (self.reading, self.started) = (0, false);
        (self.cover_told, self.cover_look, self.cover_in) = (false, false, false);
        self.cover_ms = None;
        self.song_swap = false;
        self.m.song_art = false;
    }

    /// The next step of that cover, if it is its turn: no other picture half
    /// read (one reader), no other answer on the connection.
    fn cover_next(&self) -> Option<Ask> {
        use crate::cloud::Hub;
        if (self.m.cover != Thumb::No && !self.song_swap) || self.m.song.kind != b'J' {
            return None;
        }
        if self.cover_in {
            return Some(Ask::Hub(Hub::CoverTaken));
        }
        // R1067: one seen before is on the card, finished
        if !self.cover_told
            && let Some(a) = self.kept_first(COVER, RADIO_SONG)
        {
            return Some(a);
        }
        if self.started || self.hub_busy || self.row.is_some() {
            return None;
        }
        if !self.cover_told {
            return Some(Ask::Hub(Hub::Cover));
        }
        self.cover_look.then_some(Ask::Hub(Hub::CoverTaken))
    }

    /// R1067: what slot `n`'s cover of `id` is known by, or `None` if it is
    /// no picture kept: a size not kept, or a station's logo LegacySync
    /// draws (it may draw a better one another day).
    fn art_name(&self, n: u8, id: u8) -> Option<(u8, u8, u64)> {
        const SIDES: [u16; 5] = [
            THUMB,
            kit::MUSIC_SLEEVE,
            kit::MUSIC_ALBUM,
            kit::MUSIC_CARD,
            kit::MUSIC_SONG,
        ];
        let named = n == COVER && id == RADIO_SONG;
        let at = if named { self.cover_at.get() } else { b"" };
        if !SIDES.contains(&self.slot_side(n))
            || (named && (at.is_empty() || at.starts_with(b"radio:")))
        {
            return None;
        }
        Some((n, id, key_at(at)))
    }

    /// The card's kept picture asked for before slot `n`'s cover is read,
    /// once.
    fn kept_first(&self, n: u8, id: u8) -> Option<Ask> {
        let name = self.art_name(n, id)?;
        let asked = self.art_key.is_some_and(|(a, _)| a == name);
        (!asked && self.reading == 0 && !self.started).then_some(Ask::Kept(n, id))
    }

    /// The card's answer: the finished picture, shown as it is; its key (8
    /// bytes), to be read and decoded this once; or no cover at all.
    #[inline(never)]
    #[optimize(size)]
    fn kept_answer(&mut self, n: u8, id: u8, ok: bool, body: &[u8], cx: &Ctx) {
        let side = self.slot_side(n);
        let whole = usize::from(side) * usize::from(side) * 2;
        let named = id == RADIO_SONG && n == COVER;
        if ok && body.len() == whole {
            match self.finished(n, body, cx) {
                Some((out, pics)) => self.cover_made(n, out, pics),
                None => {
                    self.no_room(cover_bit(n), &[b"a cover: no room for it yet (R923)"]);
                    *self.slot(n) = Thumb::Failed;
                }
            }
        } else if let (true, 8 | 16, ([k, big @ ..], _)) = (ok, body.len(), body.as_chunks::<8>()) {
            let name = self.art_name(n, id);
            self.art_key = name.map(|a| (a, u64::from_le_bytes(*k)));
            // (its big cover's too: kept by both)
            if let Some(b) = big.first() {
                self.art_big = name.map(|a| (a, u64::from_le_bytes(*b)));
            }
            return;
        } else if named {
            // (nothing read of the card: it comes over the connection)
            self.art_key = self.art_name(n, id).map(|a| (a, 0));
            return;
        } else {
            self.thumb_piece(n, false, b"", cx);
        }
        self.art_key = None;
        if n >= music_app::SLEEVE0 && n != COVER {
            self.m.sleeve_read(false, n - music_app::SLEEVE0, id);
        }
    }

    /// The hero's picture given back for the one just read, which takes its
    /// place before anything is drawn: the store has one slot of its size
    /// (62 KB), so a radio song's cover never took over from the one kept
    /// till it came, and the hero kept the last song's (found 2026-12-24).
    fn make_way(&mut self, n: u8, pics: &rp_app::Pics<'static>) {
        if n == COVER
            && let Thumb::Made(old) = self.m.cover
        {
            pics.free(old);
        }
    }

    /// Slot `n`'s picture in, whole.
    fn cover_made(&mut self, n: u8, out: Pic, pics: &rp_app::Pics<'static>) {
        // R1051: the picture it swaps in for let go now
        if n == COVER {
            if let Thumb::Made(old) = self.m.cover {
                pics.free(old);
            }
            self.song_swap = false;
            self.m.song_art = self.cover_at.get().starts_with(b"song:");
        }
        *self.slot(n) = Thumb::Made(out);
        // R902: the playing song's cover in, at its side (the deck
        // draws only one the sleeve's size)
        if n == COVER {
            self.cover_said(out.w, out.h);
        }
    }

    /// Made in its place (the Music state is large: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Media {
            icons: @each None,
            icons_got: Got::No,
            files: @each Files::new(),
            thumbs: @each Thumb::No,
            dec: rp_pim::jpeg::Decoder::new(),
            acc: None,
            reading: 0,
            started: false,
            asking: None,
            fetched: None,
            card_song: None,
            shrink: None,
            shrunk_wait: None,
            shrunk: [0; 8],
            small: @each 0,
            small_len: 0,
            writing: None,
            picked: None,
            cover_at: Text::EMPTY,
            logo_at: Text::EMPTY,
            cover_told: false,
            cover_look: false,
            cover_in: false,
            cover_ms: None,
            song_swap: false,
            let_go: None,
            healed_at: 0,
            roomless: 0,
            parked: None,
            worded: false,
            hub_busy: false,
            art_key: None,
            art_put: None,
            art_big: None,
            art_full: false,
            row: None,
            m: @with music_app::Music::make,
            here: 0,
            dock_roomless: false,
            wanted: music_icons,
        })
    }
    /// The card's answer to a list, as the shell hands it (tests, the
    /// previews: "n|name" lines).
    pub fn take_list(&mut self, kind: u8, body: &[u8]) {
        let Some(f) = self.files.get_mut(usize::from(kind)) else {
            return;
        };
        f.n = 0;
        for line in body.split(|&c| c == b'\n') {
            let Some(bar) = line.iter().position(|&c| c == b'|') else {
                continue;
            };
            if usize::from(f.n) < FILES {
                f.names[usize::from(f.n)] = FileName::of(&line[bar + 1..]);
                f.n += 1;
            }
        }
        f.got = Got::Yes;
    }

    /// The icons as the card's `DKI48` holds them (tests, the previews).
    pub fn take_icons(&mut self, body: &[u8], cx: &Ctx) {
        self.icons_got = Got::Failed;
        let Some(pics) = cx.pics else { return };
        let each = usize::from(ICON) * usize::from(ICON) * 4;
        for (i, slot) in self.icons.iter_mut().enumerate() {
            if !(self.wanted)(i as u8) || slot.is_some() {
                continue;
            }
            let Some(from) = body.get(i * each..(i + 1) * each) else {
                continue;
            };
            let Some(p) = pics.alloc(ICON, ICON) else {
                continue;
            };
            pics.write(p, |px| {
                for (o, b) in px.iter_mut().zip(from.as_chunks::<4>().0) {
                    *o = u32::from_le_bytes(*b);
                }
            });
            *slot = Some(p);
        }
        self.icons_got = Got::Yes;
    }

    /// The next word for the player, in its own lane (R1049): a key
    /// pressed, the word after a queue sent, a station to play, then its
    /// state (the deck's time and bar).
    #[must_use]
    pub fn player_next(&self) -> Option<Ask> {
        if self.worded {
            return None;
        }
        if let Some(w) = self.m.want {
            return Some(Ask::Player(w));
        }
        if self.here != MUSIC {
            return None;
        }
        if let Some(w) = self.m.after_queue {
            return Some(Ask::Player(w));
        }
        if self.m.radio_go && self.m.app().is_some() {
            return Some(Ask::Radio);
        }
        (!self.m.asked_player).then_some(Ask::Player(Want::State))
    }

    /// [`Self::player_next`], taken: a question already on its way (the
    /// PC's address, a cover looked for) is parked, never waited for (R1049:
    /// a Pause pressed while one was out waited for its answer, up to 20 s).
    pub fn player_ask(&mut self) -> Option<NetAsk> {
        let a = self.player_next()?;
        self.parked = self.asking.take();
        self.worded = true;
        Some(self.put(a))
    }

    pub fn next_ask(&self) -> Option<Ask> {
        // a word for the player first: a key pressed is answered at once
        if let Some(w) = self.m.want {
            return Some(Ask::Player(w));
        }
        // R1013: a station's sleeve, while the tuner waits on it
        if self.m.tune.step == crate::tuner::Step::Sleeve
            && let Some(a) = self.cover_next()
        {
            return Some(a);
        }
        // R1089: in the app, after its deck's and its dock's pieces. Home,
        // kept behind it, holds every 48 px slot, so these two took the
        // next size up, the dock's own three, and its Pause was a word and
        // its record missing for as long as Music was open; the slots
        // after those are to spare.
        if self.icons_got == Got::No && !(self.m.alone && self.m.art_wanted().is_some()) {
            return Some(Ask::Icons);
        }
        if matches!(self.here, MUSIC | PICTURES) {
            let k = u8::from(self.here == PICTURES);
            if self.files[usize::from(k)].got == Got::No {
                return Some(Ask::List(k));
            }
        }
        // the player's state first only while nothing is known of it; once
        // a song is known its refresh waits behind the song's own asks
        // below (R767: every tick asks the state again, and on a busy
        // screen the ticks came faster than the answers, so the song's
        // words and cover waited 13 refreshes, until a view changed)
        if self.here == MUSIC && !self.m.asked_player && self.m.playing.is_none() {
            return Some(Ask::Player(Want::State));
        }
        // System's Sound row (R764): the volume as the player keeps it
        if self.here == SYSTEM && !self.m.asked_player && self.m.volume.is_none() {
            return Some(Ask::Player(Want::State));
        }
        // a word that follows a queue sent (shuffle as Play or Shuffle chose)
        if let (Some(w), None) = (self.m.after_queue, self.m.want) {
            return Some(Ask::Player(w));
        }
        // the Music deck's baked art read ahead on any page (R755), so the
        // deck is whole the first time Music shows; on Music itself after
        // the song's own asks below
        if self.here != MUSIC
            && let Some(k) = self.m.art_wanted()
        {
            return Some(Ask::Art(k as u8));
        }
        // R1014 (2026-12-23: a station's sleeve never showed; run
        // today-0240: a card song still playing as the station was tuned,
        // its words read again over the station's and the sleeve's pieces
        // let go 45 times as): a station tuned or up keeps the deck, its
        // sleeve asked
        let station = self.m.song.n == Some(RADIO_SONG)
            && self.m.hub_song.is_empty()
            && (self.m.station.is_some_and(|s| s.phase != b'f')
                || self.m.radio_go
                // (any step of a tuning: with the card's asks first, R896,
                // a card song's words came between its sleeve and its play)
                || self.m.tune.step != crate::tuner::Step::Idle);
        if self.here == MUSIC && station {
            if let Some(a) = self.cover_next() {
                return Some(a);
            }
        } else if let (MUSIC, Some(p)) = (self.here, self.m.playing.or_else(|| self.m.cued())) {
            // (R1030: at rest, the last song played, its words and cover
            // as when it plays)
            // the song's own words, a found cover to the card, its cover
            if self.m.song.n != Some(p.n) {
                return Some(Ask::Song(p.n));
            }
            if p.n == RADIO_SONG {
                if let Some(a) = self.cover_next() {
                    return Some(a);
                }
            } else if self.m.song.kind == b'J' && self.m.cover == Thumb::No {
                return self.kept_first(COVER, p.n).or(Some(Ask::Cover(p.n)));
            }
            // R1062: its synced lyrics, once a song (none: asked no more),
            // after its cover; the Music app's alone (Today's card shows
            // none: no card read spent on them)
            let l = &self.m.lyrics;
            let words = l.of != Some(p.n) || l.due;
            if p.n != RADIO_SONG && self.m.app().is_some() && words {
                return Some(Ask::Lyrics(p.n));
            }
        }
        if self.here == MUSIC && !self.m.asked_player {
            return Some(Ask::Player(Want::State));
        }
        // the page's own baked art, once: after the player's and the song's
        // asks, so a key pressed is answered first
        if self.here == MUSIC
            && let Some(k) = self.m.art_wanted()
        {
            return Some(Ask::Art(k as u8));
        }
        // the tonearm's next place, read ahead of the arm drawn (once one
        // is: nothing to keep on the deck before, and an old card has none)
        if self.here == MUSIC
            && self.m.arm_in_at != ARM_NONE
            && ARM.iter().all(|&k| matches!(self.m.art[k], Thumb::Made(_)))
            && let Some(k) = self.m.arm_in.iter().position(|a| *a == Thumb::No)
        {
            return Some(Ask::ArmIn(k as u8, self.m.arm_in_at));
        }
        // the Music app's library, a page at a time, while Music is up
        // (so the app opens on it whole); after the song's own asks and the deck's art
        if self.here == MUSIC && self.files[0].got == Got::Yes {
            match self.m.lib.got {
                Got::No => return Some(Ask::Lib(0)),
                Got::Yes if self.m.lib.next > 0 => return Some(Ask::Lib(self.m.lib.next)),
                _ => {}
            }
        }
        // R763's playlists: a save or a delete first, then the card's
        // list (once the library is whole), then the one opened
        if self.here == MUSIC && self.m.app().is_some() {
            if let Some(s) = self.m.deleting {
                return Some(Ask::Del(s));
            }
            if self.m.pls_save {
                return Some(Ask::PlsSave);
            }
            if self.m.radio_go {
                return Some(Ask::Radio);
            }
            if let Some(k) = self.m.pls_drop {
                return Some(Ask::PlsDrop(k));
            }
            if self.m.lib.got == Got::Yes && self.m.lib.next == 0 && self.m.pls_got == Got::No {
                return Some(Ask::Pls);
            }
            if let (Some(k), Got::No) = (self.m.pls_for, self.m.pls_read) {
                return Some(Ask::PlsOpen(k));
            }
        }
        // a row's of Spotify's page
        if self.here == MUSIC
            && let Some(a) = self.row_next()
        {
            return Some(a);
        }
        // R880: a big cover's small copy kept before the next cover is
        // read (a sleeve waiting for it reads the small one)
        if let Some(n) = self.shrunk_wait {
            return Some(Ask::Shrink(n));
        }
        // (nor another picture while it is written: it is made of the last
        // one's pixels)
        if self.writing.is_some() {
            return None;
        }
        // R1095: Albums' row under the finger or on its way has the frame's
        // time to itself: keeping a cover took the card 75 ms (today-0274),
        // and one flown past is never looked at. Both once it rests.
        let row = match self.m.app() {
            _ if self.here != MUSIC || self.m.detail.is_some() => None,
            Some(music_app::Tab::Albums) => Some(&self.m.flow),
            Some(music_app::Tab::Artists) => Some(&self.m.who),
            _ => None,
        };
        // R1067: a cover just decoded, kept finished
        if self.art_put.is_some() {
            return (!row.is_some_and(crate::flow::Flow::busy)).then_some(Ask::KeepArt);
        }
        // the album covers on the screen, the app's and the card's
        if self.here == MUSIC
            && !row.is_some_and(crate::flow::Flow::flying)
            && let Some(a) = self.m.sleeve_ask()
        {
            return match a {
                Ask::Sleeve(k, al) => self.kept_first(music_app::SLEEVE0 + k, al),
                _ => None,
            }
            .or(Some(a));
        }
        // "Find all missing covers": after the playing song's own asks
        if self.here == MUSIC
            && let Some(s) = self.m.sweep
            && s.at < s.of
        {
            if s.find == Find::Keeping && self.fetched.is_some() {
                return Some(Ask::KeepAll(s.at));
            }
            if s.find == Find::Idle {
                return Some(Ask::SweepSong(s.at));
            }
        }
        if let Some((pic, n, Find::Asking)) = self.picked {
            return Some(Ask::Pick(pic, n));
        }
        if self.here == PICTURES && self.files[1].got == Got::Yes {
            let n = usize::from(self.files[1].n).min(THUMBS);
            if let Some(k) = self.thumbs[..n].iter().position(|t| *t == Thumb::No) {
                // (one made before is on the card, finished)
                let k = k as u8;
                return self.kept_first(k, k).or(Some(Ask::Thumb(k)));
            }
        }
        None
    }

    /// R902: the playing song's cover in, at its side (0 x 0: its JPEG not
    /// read), in the card log
    /// (out of [`Self::thumb_piece`]'s frame: the stack rule).
    #[inline(never)]
    fn cover_said(&mut self, w: u16, h: u16) {
        if w == 0 {
            self.m.said = Text::of(b"Spotify's cover: its JPEG not read");
            return;
        }
        self.say(&[
            Bit::T(if self.m.song.n == Some(RADIO_SONG) {
                b"Spotify"
            } else {
                b"the card song"
            }),
            Bit::T(b"'s cover: in, "),
            Bit::N(u64::from(w)),
            Bit::T(b" x "),
            Bit::N(u64::from(h)),
        ]);
    }

    pub fn thumb_piece(&mut self, n: u8, ok: bool, body: &[u8], cx: &Ctx) {
        let Some(pics) = cx.pics else {
            *self.slot(n) = Thumb::Failed;
            return;
        };
        let fail = |this: &mut Self| {
            if let Some(a) = this.acc.take() {
                pics.free(a);
            }
            if n == COVER {
                this.cover_lost();
            } else {
                *this.slot(n) = Thumb::Failed;
            }
            this.reading = 0;
            this.started = false;
        };
        let (true, Some(size)) = (ok, body.get(..4)) else {
            return fail(self);
        };
        if !self.started {
            self.started = true;
            self.keep_small_not();
            // A new picture: the reader's sums in a slot of their own.
            // The playing song's cover at the sleeve's size (R708), a
            // picture at the Pictures page's.
            let mut side = self.slot_side(n);
            // R880: a big cover of a card song read once at the sleeve's
            // size, to be kept small for its album
            let whole = u32::from_le_bytes([size[0], size[1], size[2], size[3]]);
            self.shrink = self.card_song.filter(|&song| {
                let al = self.m.lib.songs.get(usize::from(song)).map(|x| x.album);
                whole > SHRINK_OVER
                    && self.shrunk_wait.is_none()
                    && self.m.sweep.is_none()
                    && al.is_some_and(|al| self.shrunk[usize::from(al / 32)] & 1 << (al % 32) == 0)
            });
            if self.shrink.is_some() {
                side = kit::MUSIC_SLEEVE;
            }
            self.dec = rp_pim::jpeg::Decoder::sized(side, side);
            self.dec.pace();
            if let Some(a) = self.acc.filter(|a| a.w != side) {
                pics.free(a);
                self.acc = None;
            }
            if self.acc.is_none() {
                self.acc = pics.alloc(side, side);
            }
            let Some(a) = self.acc else {
                // no room: asked again a second on (R923)
                self.no_room(cover_bit(n), &[b"a cover: no room for it yet (R923)"]);
                return fail(self);
            };
            pics.write(a, |px| px.fill(0));
        }
        let Some(acc) = self.acc else {
            return fail(self);
        };
        let size = u64::from(u32::from_le_bytes([size[0], size[1], size[2], size[3]]));
        let data = &body[4..];
        let last = self.reading + data.len() as u64 >= size;
        let mut got = Ok(rp_pim::jpeg::Progress::Done);
        let dec = &mut self.dec;
        if !pics.write(acc, |px| got = dec.feed(data, last, px)) {
            // (nothing decoded: never taken as a picture made)
            self.no_room(cover_bit(n), &[b"a cover: its room gone (R923)"]);
            return fail(self);
        }
        match got {
            Ok(rp_pim::jpeg::Progress::More(k)) if k > 0 || !data.is_empty() => {
                self.reading += k as u64;
            }
            Ok(rp_pim::jpeg::Progress::Done) => {
                self.reading = 0;
                self.started = false;
                if let Some(song) = self.shrink.take() {
                    self.keep_small(song, size);
                    // read at the sleeve's size for its keeping: a slot
                    // shown smaller reads the small one once it is kept
                    if acc.w != self.slot_side(n) {
                        // (R1067: the small one is another file, known by
                        // its own bytes)
                        self.art_big = self.art_key.take();
                        *self.slot(n) = Thumb::No;
                        return;
                    }
                }
                // (a radio song's cover found for it, never the user's own)
                // (nor the station's own logo: mostly dark glass, it is small)
                if n == COVER
                    && self.m.song.n == Some(RADIO_SONG)
                    && !self.cover_at.get().starts_with(b"logo:")
                    && poor(&self.dec, acc, pics)
                {
                    self.art_key = None;
                    self.art_big = None;
                    self.m.said =
                        Text::of(b"radio: a cover too low in detail: the station's sleeve");
                    return fail(self);
                }
                // Kept at 16 bits, two pixels a word (`Cmd::Pic16`), the
                // 2 x 2 ordered dither hiding the steps.
                self.make_way(n, pics);
                let Some(out) = pics.alloc_exact(acc.w / 2, acc.w) else {
                    return fail(self);
                };
                let dec = self.dec.pixels();
                pics.write(acc, |sums| {
                    pics.write(out, |words| {
                        let side = usize::from(acc.w);
                        for (i, w) in words.iter_mut().enumerate().take(side * side / 2) {
                            let (x, y) = (i * 2 % side, i * 2 / side);
                            let px = |x: usize| {
                                let (r, g, b) = dec.rgb(sums, x, y);
                                u32::from(to565(r, g, b, x, y))
                            };
                            *w = px(x) | px(x + 1) << 16;
                        }
                    });
                });
                // R1067: kept finished on the card, by the key it was
                // asked by (one still waiting is only decoded again)
                let big = self.art_big.take();
                if let Some((name, key)) = self.art_key.take_if(|((slot, ..), _)| *slot == n)
                    && key != 0
                    && !self.art_full
                {
                    self.art_put = Some((out, key));
                    self.art_big = big.filter(|(b, _)| *b == name);
                }
                self.cover_made(n, out, pics);
            }
            _ => {
                if n == COVER {
                    self.cover_said(0, 0);
                }
                fail(self);
            }
        }
    }

    /// The side slot `n`'s picture is read at: the playing song's cover at
    /// the sleeve's (R708), the app's sleeves at their own, a picture at
    /// the Pictures page's.
    fn slot_side(&self, n: u8) -> u16 {
        match n {
            COVER => kit::MUSIC_SLEEVE,
            music_app::SLEEVE0.. => self.m.sleeve_side(),
            _ => THUMB,
        }
    }

    /// R880: song `song`'s cover, just read at the sleeve's size in `acc`
    /// from `from` bytes, to be written as a small JPEG into a waiting slot
    /// ([`Ask::Shrink`] keeps it for the album), a slice a tick
    /// ([`Self::keep_small_step`]). Its album is marked either way, so a
    /// cover that won't shrink is never read twice for it.
    fn keep_small(&mut self, song: u8, from: u64) {
        self.mark_small(song, true);
        self.writing = self
            .acc
            .and_then(|a| Writer::start(usize::from(a.w), QUALITIES[0], &mut self.small[..]))
            .map(|w| Small {
                song,
                from,
                tries: 0,
                w,
            });
    }

    /// Whether song `song`'s album is taken as having its small copy.
    fn mark_small(&mut self, song: u8, kept: bool) {
        if let Some(al) = self.m.lib.songs.get(usize::from(song)).map(|x| x.album) {
            let (word, bit) = (&mut self.shrunk[usize::from(al / 32)], 1 << (al % 32));
            *word = if kept { *word | bit } else { *word & !bit };
        }
    }

    /// The small copy being written let go, its pixels wanted for another
    /// picture: its album's is made when its cover is next read.
    fn keep_small_not(&mut self) {
        if let Some(s) = self.writing.take() {
            self.mark_small(s.song, false);
        }
    }

    /// A slice more of the small copy: a few of its squares,
    /// so a frame keeps its time. Whole it was one job, and it came as a new song
    /// began: frames lost just as its page moves.
    #[inline(never)]
    #[optimize(size)]
    fn keep_small_step(&mut self, pics: &rp_app::Pics<'static>) {
        let Some(acc) = self.acc else {
            return self.keep_small_not();
        };
        let Some(mut s) = self.writing.take() else {
            return;
        };
        let dec = self.dec.pixels();
        let small = &mut self.small;
        let mut whole = false;
        let there = pics.write(acc, |sums| {
            let px = |x: usize, y: usize| dec.rgb(sums, x, y);
            whole = s.w.go(&px, &mut small[..], SLICE);
        });
        if !there {
            return self.mark_small(s.song, false);
        }
        if !whole {
            self.writing = Some(s);
            return;
        }
        let len = s.w.written();
        // the first quality that fits the copy's room
        if len.is_none()
            && let Some(&q) = QUALITIES.get(usize::from(s.tries) + 1)
            && let Some(w) = Writer::start(usize::from(acc.w), q, &mut small[..])
        {
            (s.w, s.tries) = (w, s.tries + 1);
            self.writing = Some(s);
            return;
        }
        self.say(&[
            Bit::T(b"a cover of "),
            Bit::N(s.from),
            Bit::T(b" bytes kept small for its album: "),
            Bit::N(len.unwrap_or(0) as u64),
        ]);
        if let Some(n) = len.filter(|&n| n as u64 * 2 < s.from) {
            self.small_len = n;
            self.shrunk_wait = Some(s.song);
        }
    }

    pub fn card_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() {
            return None;
        }
        let a = self.next_ask()?;
        Some(self.put(a))
    }

    /// `a` on its way: what it asks, in the OS's words.
    #[inline(never)]
    // (a question at a time, about one a second as a song plays: 78 of a
    // pass's 13,000 instructions more, for the room, ADR-0005)
    #[optimize(size)]
    fn put(&mut self, a: Ask) -> NetAsk {
        self.asking = Some(a);
        match a {
            Ask::Icons => self.icons_got = Got::Asking,
            Ask::List(k) => self.files[usize::from(k)].got = Got::Asking,
            Ask::Lib(_) => self.m.lib.got = Got::Asking,
            Ask::Sleeve(k, al) => {
                self.m.sleeve_of[usize::from(k)] = al;
                self.m.sleeving = Some(k);
            }
            Ask::Kept(n, al) if n != COVER && n >= music_app::SLEEVE0 => {
                let k = n - music_app::SLEEVE0;
                self.m.sleeve_of[usize::from(k)] = al;
                self.m.sleeving = Some(k);
            }
            Ask::Pls => self.m.pls_got = Got::Asking,
            Ask::PlsOpen(_) => self.m.pls_read = Got::Asking,
            Ask::PlsSave => self.m.pls_save = false,
            Ask::Shrink(_) => self.shrunk_wait = None,
            Ask::Radio => {
                self.m.radio_go = false;
                // (finding 28: Spotify's song before it stayed the deck's,
                // said once more between the tuning and this, and R889
                // keeps it while no line replaces it: the station never
                // gave way to Spotify's pages, which were refused as, nor
                // had its own song's cover)
                self.m.hub_song = Text::EMPTY;
            }
            Ask::PlsDrop(_) => self.m.pls_drop = None,
            Ask::Del(_) => self.m.deleting = None,
            Ask::Thumb(_)
            | Ask::Song(_)
            | Ask::Lyrics(_)
            | Ask::Cover(_)
            | Ask::Kept(..)
            | Ask::RowKept
            | Ask::KeepArt
            | Ask::Art(_)
            | Ask::ArmIn(..)
            | Ask::SweepSong(_)
            | Ask::FindAll
            | Ask::Hub(_)
            | Ask::Dock
            | Ask::KeepAll(_)
            | Ask::Pick(..) => {}
            Ask::Player(_) => {
                self.m.want = None;
                self.m.asked_player = true;
            }
        }
        let mut a4 = [0u8; 4];
        let mut o20 = [0u8; 20];
        let mut words = [0u8; 32];
        match a {
            Ask::Song(n) | Ask::SweepSong(n) => NetAsk {
                what: b"CARDSONG",
                arg: Text::of(num(usize::from(n), &mut a4)),
            },
            Ask::Lyrics(n) => NetAsk {
                what: b"CARDLYRICS",
                arg: {
                    let mut t = Text::of(num(usize::from(n), &mut a4));
                    if self.m.mprefs[crate::music_app::SET_LYRICS] == 0 {
                        t.push(b" online");
                    }
                    t
                },
            },
            Ask::Lib(n) => NetAsk {
                what: b"CARDLIB",
                arg: Text::of(num(usize::from(n), &mut a4)),
            },
            Ask::Player(Want::Queue(n)) => {
                let mut b4 = [0u8; 4];
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(n), &mut a4),
                        b" ",
                        num(2 * usize::from(self.m.qn), &mut b4),
                    ],
                );
                NetAsk {
                    what: b"CARDQUEUE",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Sleeve(_, al) => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(self.m.lib.album_first(al)), &mut a4),
                        b" ",
                        digits(self.reading, &mut o20),
                    ],
                );
                NetAsk {
                    what: b"CARDCOVER",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Cover(n) => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(n), &mut a4),
                        b" ",
                        digits(self.reading, &mut o20),
                    ],
                );
                NetAsk {
                    what: b"CARDCOVER",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Kept(..) | Ask::RowKept | Ask::KeepArt => self.art_ask(a),
            Ask::KeepAll(n) | Ask::Shrink(n) => {
                let len = if matches!(a, Ask::Shrink(_)) {
                    self.small_len as u64
                } else {
                    self.fetched.map_or(0, |(_, len)| u64::from(len))
                };
                let k = join(
                    &mut words,
                    &[digits(len, &mut o20), b" ", num(usize::from(n), &mut a4)],
                );
                NetAsk {
                    what: b"CARDKEEP",
                    arg: Text::of(&words[..k]),
                }
            }
            // The network's, never the card's ([`Program::net_ask`]).
            // (never asked through here: neither `next_ask` nor
            // `player_next` gives one; the player's state is harmless)
            Ask::FindAll | Ask::Dock => NetAsk {
                what: b"CARDPLAY",
                arg: Text::of(b"state"),
            },
            Ask::Hub(_) => NetAsk {
                what: b"CARDHUB",
                arg: Text::of(num(self.hub_words(a, &mut [0; 200]), &mut a4)),
            },
            Ask::Pick(pic, n) => {
                let mut b4 = [0u8; 4];
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(pic), &mut a4),
                        b" ",
                        num(usize::from(n), &mut b4),
                    ],
                );
                NetAsk {
                    what: b"CARDPICK",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Icons => NetAsk {
                what: b"CARDPACK",
                arg: Text::of(&ICON_FILE),
            },
            Ask::Art(k) => {
                let mut stem = *ART[usize::from(k)].0;
                if ARM.contains(&usize::from(k)) {
                    stem[3] = ARM_PLACES[usize::from(self.m.arm_at)];
                }
                NetAsk {
                    what: b"CARDPACK",
                    arg: Text::of(&stem),
                }
            }
            Ask::ArmIn(k, at) => {
                let mut stem = *ART[ARM[usize::from(k) & 1]].0;
                stem[3] = ARM_PLACES[usize::from(at) % ARM_PLACES.len()];
                NetAsk {
                    what: b"CARDPACK",
                    arg: Text::of(&stem),
                }
            }
            Ask::List(k) => NetAsk {
                what: b"CARDFILES",
                arg: Text::of(KINDS[usize::from(k)]),
            },
            Ask::Pls => NetAsk {
                what: b"CARDFILES",
                arg: Text::of(b"pls"),
            },
            Ask::PlsOpen(k) => NetAsk {
                what: b"CARDPLS",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::PlsDrop(k) => NetAsk {
                what: b"CARDPLSDROP",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::Del(k) => NetAsk {
                what: b"CARDDEL",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::Radio => NetAsk {
                what: b"CARDRADIO",
                arg: Text::of(num(self.m.url.get().len(), &mut a4)),
            },
            Ask::PlsSave => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(self.m.qlen), &mut a4),
                        b" ",
                        &self.m.pl_name[..self.m.pl_name_n],
                        b".m3u8",
                    ],
                );
                NetAsk {
                    what: b"CARDPLSSAVE",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Player(w) => {
                let mut d = [0u8; 4];
                NetAsk {
                    what: b"CARDPLAY",
                    arg: Text::of(match w {
                        Want::Song(n) => num(usize::from(n), &mut d),
                        Want::Pause => b"pause",
                        Want::State => b"state",
                        Want::Next => b"next",
                        Want::Back => b"back",
                        Want::Seek(p) => {
                            let k = join(&mut words, &[b"seek ", num(usize::from(p), &mut d)]);
                            &words[..k]
                        }
                        Want::Shuffle(true) => b"shuffle on",
                        Want::Shuffle(false) => b"shuffle off",
                        Want::Repeat(1) => b"repeat all",
                        Want::Repeat(2) => b"repeat one",
                        Want::Repeat(_) => b"repeat off",
                        Want::Queue(_) => b"state",
                        Want::Stop => b"stop",
                        Want::Volume(v) => {
                            let k = join(&mut words, &[b"volume ", num(usize::from(v), &mut d)]);
                            &words[..k]
                        }
                        Want::After(n, a) | Want::Add(n, a) => {
                            let mut e = [0u8; 4];
                            let verb: &[u8] = if matches!(w, Want::After(..)) {
                                b"after "
                            } else {
                                b"add "
                            };
                            let k = join(
                                &mut words,
                                &[
                                    verb,
                                    num(usize::from(n), &mut d),
                                    b" ",
                                    num(usize::from(a), &mut e),
                                ],
                            );
                            &words[..k]
                        }
                        Want::Drop(n) => {
                            let k = join(&mut words, &[b"drop ", num(usize::from(n), &mut d)]);
                            &words[..k]
                        }
                        Want::Clear => b"clear",
                        Want::Sound(l) => {
                            let k = join(&mut words, &[b"sound ", num(usize::from(l), &mut d)]);
                            &words[..k]
                        }
                        Want::Shift(n, up) => {
                            let k = join(
                                &mut words,
                                &[
                                    if up { &b"up "[..] } else { b"down " },
                                    num(usize::from(n), &mut d),
                                ],
                            );
                            &words[..k]
                        }
                        Want::Sleep(m) => {
                            let k = join(&mut words, &[b"sleep ", num(usize::from(m), &mut d)]);
                            &words[..k]
                        }
                    }),
                }
            }
            Ask::Thumb(n) => {
                let mut a = [0u8; 4];
                let mut o = [0u8; 20];
                let mut line = [0u8; 32];
                let k = join(
                    &mut line,
                    &[
                        num(usize::from(n), &mut a),
                        b" pic ",
                        digits(self.reading, &mut o),
                    ],
                );
                NetAsk {
                    what: b"CARDFILE",
                    arg: Text::of(&line[..k]),
                }
            }
        }
    }

    /// R1067's two questions in their words: side song or "side xNAME";
    /// "side xKEY".
    #[inline(never)]
    #[optimize(size)]
    fn art_ask(&self, a: Ask) -> NetAsk {
        let hex = |v: u64| {
            let mut b = [b'x'; 17];
            for (i, c) in b[1..].iter_mut().enumerate() {
                *c = b"0123456789abcdef"[(v >> (60 - 4 * i)) as usize & 15];
            }
            b
        };
        let (mut a4, mut b4, mut words) = ([0u8; 4], [0u8; 4], [0u8; 32]);
        let name;
        let (what, side, which): (&'static [u8], u16, &[u8]) = match a {
            Ask::Kept(COVER, RADIO_SONG) => {
                name = hex(self.art_name(COVER, RADIO_SONG).map_or(0, |(.., h)| h));
                (b"CARDART", self.slot_side(COVER), &name)
            }
            Ask::RowKept => {
                name = hex(self.row_key().unwrap_or(0));
                let k = self.row.as_ref().map_or(0, |r| r.k);
                (b"CARDART", self.slot_side(music_app::SLEEVE0 + k), &name)
            }
            Ask::Kept(n, id) if n < music_app::SLEEVE0 => {
                b4[0] = b'p';
                let mut d = [0u8; 4];
                let d = num(usize::from(id), &mut d);
                b4[1..=d.len()].copy_from_slice(d);
                (b"CARDART", self.slot_side(n), &b4[..=d.len()])
            }
            Ask::Kept(n, id) => {
                let song = if n == COVER {
                    id
                } else {
                    self.m.lib.album_first(id)
                };
                (
                    b"CARDART",
                    self.slot_side(n),
                    num(usize::from(song), &mut b4),
                )
            }
            _ => {
                let (pic, key) = self.art_put.map_or((0, 0), |(p, k)| (p.h, k));
                name = hex(key);
                (b"CARDARTPUT", pic, &name)
            }
        };
        let k = join(&mut words, &[num(usize::from(side), &mut a4), b" ", which]);
        NetAsk {
            what,
            arg: Text::of(&words[..k]),
        }
    }

    pub fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let Some(a) = self.asking.take() else {
            return Reply::Nothing;
        };
        // (the question a word went before, still out)
        if core::mem::take(&mut self.worded) {
            self.asking = self.parked.take();
        }
        match a {
            Ask::Icons if ok => self.take_icons(body, cx),
            Ask::Icons => self.icons_got = Got::Failed,
            Ask::List(k) if ok => self.take_list(k, body),
            Ask::List(k) => self.files[usize::from(k)].got = Got::Failed,
            Ask::Thumb(n) => self.thumb_piece(n, ok, body, cx),
            // no card or no player: nothing plays
            Ask::Dock => {}
            // R917: a Spotify cover that comes in after its song gave way
            // (a card song chosen while it was on its way) is let go: it
            // was taken as the card song's, at Spotify's size, and the
            // deck showed the bare sleeve with no record's motion
            // (2026-12-20, today-0182: Tribute after The Thunder Rolls)
            Ask::Hub(crate::cloud::Hub::Cover | crate::cloud::Hub::CoverTaken)
                if self.m.song.n != Some(RADIO_SONG) =>
            {
                (self.cover_told, self.cover_look, self.cover_ms) = (false, false, None);
                self.cover_in = false;
                if self.reading > 0 || self.started {
                    (self.reading, self.started) = (0, false);
                }
                self.m.said = Text::of(b"Spotify's cover: in after its song, let go (R917)");
            }
            Ask::Hub(crate::cloud::Hub::Cover) => {
                // refused: the connection isn't there any more
                if ok && body.first() == Some(&b'1') {
                    (self.cover_told, self.cover_look, self.cover_ms) = (true, false, None);
                } else {
                    self.cover_lost();
                    // R871 (the user: Spotify's covers): each lost cover
                    // in the card log, and where
                    self.m.said = Text::of(if ok {
                        b"Spotify's cover: LegacySync refused the ask"
                    } else {
                        b"Spotify's cover: the ask went unanswered"
                    });
                }
            }
            Ask::Hub(crate::cloud::Hub::CoverTaken) => {
                self.cover_look = false;
                match body.split_first() {
                    Some((b'-', _)) if ok => {}
                    Some((b'+', b)) if ok => {
                        self.thumb_piece(COVER, true, b, cx);
                        self.cover_in = self.started;
                    }
                    other => {
                        // R1060 (2026-12-24; today-0270): the finder
                        // said this song has none, so the song before's
                        // picture, kept only while it was looked for, goes;
                        // the station's sleeve shows, never another song's
                        // (the station's own sleeve stays: R1050)
                        if ok && !self.shows_logo() && core::mem::take(&mut self.song_swap) {
                            if let (Thumb::Made(old), Some(pics)) = (self.m.cover, cx.pics) {
                                pics.free(old);
                            }
                            self.m.cover = Thumb::No;
                        }
                        self.thumb_piece(COVER, false, b"", cx);
                        self.cover_in = false;
                        // R871: a cover lost, and LegacySync's why ("!" and
                        // its reason) in the card log
                        let mut said = [0u8; 96];
                        let head: &[u8] = if ok {
                            b"Spotify's cover: LegacySync said "
                        } else {
                            b"Spotify's cover: lost while it was read"
                        };
                        let mut n = head.len();
                        said[..n].copy_from_slice(head);
                        if ok {
                            // (no reason: the answer was past the room,
                            // `rp_player::hub`'s cut, as today-0176's)
                            let why = match other.map_or(&b""[..], |(_, w)| w) {
                                b"" => &b"an answer past the X51v's room"[..],
                                w => w,
                            };
                            let k = why.len().min(said.len() - n);
                            said[n..n + k].copy_from_slice(&why[..k]);
                            n += k;
                        }
                        self.m.said = Text::of(&said[..n]);
                    }
                }
            }
            Ask::Hub(crate::cloud::Hub::Row) => match self.row.as_mut() {
                Some(r) if ok && body.first() == Some(&b'1') => r.told = true,
                _ => self.row_done(false),
            },
            Ask::Hub(crate::cloud::Hub::RowTaken) => self.row_piece(ok, body, cx),
            Ask::Hub(q) if q != crate::cloud::Hub::Sound => {}
            Ask::Player(_) | Ask::Radio | Ask::Hub(_) => {
                let w = match a {
                    Ask::Player(w) => w,
                    _ => Want::State,
                };
                // the player's own yes, not the key's press (R689)
                if ok && self.m.alone() {
                    match w {
                        Want::Pause | Want::Next | Want::Back | Want::Song(_) => {
                            did::did(did::w(3));
                        }
                        Want::Seek(_) => did::did(did::w(13)),
                        Want::Shuffle(_) | Want::Repeat(_) => did::did(did::w(4)),
                        Want::Stop => did::did(did::w(8)),
                        Want::Volume(v) => {
                            did::did(did::w(if v == 0 { 7 } else { 6 }));
                            did::did(did::b(3));
                        }
                        Want::Sleep(m) if m > 0 => did::did(did::b(8)),
                        Want::After(..) | Want::Add(..) => did::did(did::w(18)),
                        Want::Drop(_) | Want::Clear => did::did(did::w(14)),
                        Want::Shift(..) => did::did(did::w(15)),
                        _ => {}
                    }
                    if a == Ask::Radio {
                        did::did(did::w(25));
                    }
                }
                let was = self.m.playing;
                let phase_was = self.m.station.map_or(b'-', |s| s.phase);
                let title_was = self.m.station.map(|s| s.title);
                self.m.playing = if ok { playing_of(body) } else { None };
                // R1086, R1048: the place said now, run on by the clock from
                // here, or from the first note on its way
                let wait = if ok { crate::shared::wait_of(body) } else { 0 };
                self.m.placed_at = cx.ms.wrapping_add(wait);
                // R1060: a station's seconds as the player counts them
                if let Some(p) = self.m.playing.filter(|p| p.n == RADIO_SONG) {
                    self.m.live_secs = p.secs;
                }
                // R763: a station is no card song: kept apart, every song
                // path left alone
                // (between two stations, the dial turned, the one tuned to
                // stands in, coming on ([`TUNED_NEXT`]): the bar and the
                // hero never blink to what played before the radio)
                self.m.station = if ok {
                    station_of(body).or_else(|| self.m.next_station())
                } else {
                    self.m.station
                };
                // R1059 (2026-12-24: the hero; today-0266 had no line to
                // tell why): each change of the station's phase in the
                // log, with what the deck turns by
                let phase = self.m.station.map_or(b'-', |s| s.phase);
                if phase != phase_was && matches!(phase, b'c' | b'p') && !self.m.tuning() {
                    self.played_elsewhere(cx);
                }
                // R1051 (today-0268: a station played with a card song's
                // words still held, "another's words", so its song's cover
                // was never asked for and the card song's showed): a
                // station on the deck with no card song playing takes the
                // deck's words, wherever it was tuned
                if let Some(st) = self.m.station.filter(|s| matches!(s.phase, b'c' | b'p'))
                    && self.m.playing.is_none_or(|p| p.n == RADIO_SONG)
                    && self.m.song.n != Some(RADIO_SONG)
                    && self.m.hub_song.is_empty()
                {
                    self.adopt_station(st.name.get(), cx);
                }
                // R1051: the station's new song, its cover asked for
                if let Some(st) = self.m.station.filter(|s| s.phase == b'p')
                    && title_was.is_none_or(|t| t.get() != st.title.get())
                {
                    self.song_cover(st.title.get());
                }
                if phase != phase_was {
                    let mut t = Text::of(b"station on the deck: ");
                    t.push(&[phase_was, b'>', phase]);
                    t.push(if playing_of(body).is_some() {
                        b", a song playing too"
                    } else {
                        b", no song playing"
                    });
                    t.push(if self.m.song.n == Some(RADIO_SONG) {
                        b", the station's words"
                    } else {
                        b", another's words"
                    });
                    self.m.said = t;
                }
                if let Some(p) = self.m.playing.filter(|p| p.n == RADIO_SONG) {
                    // R889: LegacySync's song stays as its last line said
                    // until the next (today-0179: an answer without the
                    // line slid the record into its sleeve every second
                    // or two), held or not and its meters as now
                    // R1059 (today-0267: a card song playing as a station was
                    // tuned stayed on the deck in the station's place, its
                    // record never the station's): only a station's own
                    // line is kept, never a card song's
                    self.m.playing = was
                        .filter(|q| q.n == RADIO_SONG && self.m.song.n == Some(RADIO_SONG))
                        .map(|q| Playing {
                            held: p.held,
                            meters: p.meters,
                            ..q
                        });
                } else if self.m.playing.is_some() {
                    self.m.station = None;
                }
                // a song asked for and refused: the reason kept to show
                // (the player's own words); a song playing clears it
                if !ok && matches!(w, Want::Song(_) | Want::Queue(_) | Want::Next | Want::Back) {
                    self.m.failed = Some(Text::of(if body.is_empty() {
                        b"the card did not answer"
                    } else {
                        body
                    }));
                } else if self.m.playing.is_some() {
                    self.m.failed = None;
                }
                if ok {
                    if let Some(m) = modes_of(body) {
                        self.m.modes = m;
                    }
                    self.m.sleep = sleep_of(body);
                    // a resumed song playing: the needle to where it was
                    if let (Some((n, part)), Some(p)) = (self.m.resume_seek, playing_of(body))
                        && p.n == n
                    {
                        self.m.resume_seek = None;
                        if self.m.alone() {
                            did::did(did::b(11));
                        }
                        if part > 0 {
                            self.m.want = Some(Want::Seek(part));
                        }
                    }
                    let (n, at) = queue_of(body, &mut self.m.queue);
                    (self.m.qlen, self.m.qat) = (n, at);
                    self.hub_plays(body, cx);
                    // the volume's own line (R764), unless the pen holds
                    // the slider
                    if let Some(v) = volume_of(body).filter(|_| !self.m.voluming) {
                        self.m.volume = Some(v);
                    }
                }
                if self.m.after_queue == Some(w) {
                    self.m.after_queue = None;
                }
                self.follow_arm(cx);
            }
            Ask::Lib(from) => {
                if ok {
                    self.m.lib.add(from, body);
                } else {
                    self.m.lib.got = Got::Failed;
                }
            }
            Ask::Pls => {
                self.m.npls = 0;
                for line in body.split(|&c| c == b'\n').filter(|_| ok) {
                    if let Some(bar) = line.iter().position(|&c| c == b'|')
                        && usize::from(self.m.npls) < music_app::PLS
                    {
                        self.m.pls[usize::from(self.m.npls)] = FileName::of(&line[bar + 1..]);
                        self.m.npls += 1;
                    }
                }
                self.m.pls_got = if ok { Got::Yes } else { Got::Failed };
            }
            Ask::PlsOpen(k) => {
                self.m.pls_n = 0;
                if ok && self.m.pls_for == Some(k) {
                    for w in body.split(|&c| c == b'\n') {
                        let v = w.iter().try_fold(0usize, |v, &c| {
                            c.is_ascii_digit().then(|| v * 10 + usize::from(c - b'0'))
                        });
                        if let Some(v) =
                            v.filter(|&v| !w.is_empty() && v < usize::from(self.m.lib.n))
                            && usize::from(self.m.pls_n) < FILES
                        {
                            self.m.pls_songs[usize::from(self.m.pls_n)] = v as u8;
                            self.m.pls_n += 1;
                        }
                    }
                }
                self.m.pls_read = if ok { Got::Yes } else { Got::Failed };
                if self.m.pls_n > 0 && self.m.alone() {
                    did::did(did::w(17));
                }
            }
            // a song deleted: the library and the player's queue read
            // again (the card's list renumbered); refused, the reason shown
            Ask::Del(_) if ok => {
                did::did(did::w(22));
                did::kept(did::w(22));
                self.m.lib.got = Got::No;
                self.files[0].got = Got::No;
                self.m.pls_got = Got::No;
                self.m.detail = None;
                self.m.asked_player = false;
            }
            // kept or taken away: the card's list read again
            Ask::Del(_) | Ask::PlsSave | Ask::PlsDrop(_) => {
                if ok {
                    let row = did::w(if a == Ask::PlsSave { 16 } else { 17 });
                    did::did(row);
                    did::kept(row);
                }
                self.m.pls_got = Got::No;
                if !ok {
                    self.m.failed = Some(Text::of(if body.is_empty() {
                        b"the card did not answer"
                    } else {
                        body
                    }));
                }
            }
            // R1062: the song's `.lrc` (none, or the card refusing: no
            // lyrics, not asked again for this song)
            Ask::Lyrics(n) if !ok && matches!(body, b"looking" | b"away") => {
                let l = &mut self.m.lyrics;
                let news = l.of != Some(n) || l.looking != (body == b"looking");
                l.wait(n, body, cx.ms);
                if news {
                    let mut t = Text::of(b"lyrics: none on the card; online: ");
                    t.push(body);
                    self.m.said = t;
                }
            }
            Ask::Lyrics(n) => {
                self.m.lyrics.take(n, if ok { body } else { b"" });
                let mut t = Text::of(b"lyrics: ");
                let mut d = [0u8; 4];
                t.push(crate::shared::num(self.m.lyrics.count(), &mut d));
                t.push(b" timed lines for the song");
                self.m.said = t;
            }
            Ask::Song(n) => {
                // A new song: its words, and the last one's cover let go.
                self.m.song = if ok {
                    Song::of(n, body)
                } else {
                    Song::none(Some(n))
                };
                if let (Thumb::Made(old), Some(pics)) = (self.m.cover, cx.pics) {
                    pics.free(old);
                }
                self.m.cover = Thumb::No;
                self.logo_at = Text::EMPTY;
                (self.reading, self.started) = (0, false);
                // R944 (2026-12-21: from a Spotify song to a card song the
                // deck kept the old cover; today-0189: Spotify's cover wait
                // ran on 30 s into the card song, marked its cover failed,
                // and the card's own was never asked): the last stream's
                // wait ends with its song
                (
                    self.cover_told,
                    self.cover_look,
                    self.cover_in,
                    self.cover_ms,
                ) = (false, false, false, None);
                self.m.said = Text::of(b"the card song: Spotify's cover wait ended (R944)");
            }
            Ask::Kept(n, id) => self.kept_answer(n, id, ok, body, cx),
            Ask::RowKept => self.row_kept(if ok { body } else { b"" }, cx),
            // (refused: no room on the card, so none is offered again)
            Ask::KeepArt => {
                let big = self.art_big.take().filter(|_| ok);
                self.art_put = self.art_put.zip(big).map(|((p, _), (_, k))| (p, k));
                self.art_full |= !ok;
            }
            Ask::Cover(n) => {
                self.card_song = Some(n);
                self.thumb_piece(COVER, ok, body, cx);
                self.card_song = None;
            }
            Ask::Sleeve(k, al) => {
                self.card_song = Some(self.m.lib.album_first(al));
                self.thumb_piece(music_app::SLEEVE0 + k, ok, body, cx);
                self.card_song = None;
                self.m.sleeve_read(self.started, k, al);
            }
            Ask::Art(k) => {
                let (_, w, h, _) = ART[usize::from(k)];
                let words = usize::from(w) * usize::from(h);
                // Exactly its size, or not taken (an old card's file).
                let made = cx
                    .pics
                    .filter(|_| ok && body.len() == words * 4)
                    .and_then(|pics| {
                        let pic = pics.alloc_exact(w, h)?;
                        pics.write(pic, |px| {
                            for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                                *p = u32::from_le_bytes(*b);
                            }
                        });
                        Some(pic)
                    });
                // (a right-sized file with no room for it: asked again,
                // R923; a wrong-sized one is an old card's, failed)
                if made.is_none() && ok && body.len() == words * 4 {
                    let stem = &ART[usize::from(k)].0[..];
                    self.no_room(
                        1 << k,
                        &[b"the deck's piece ", stem, b": no room for it yet (R923)"],
                    );
                }
                self.m.art[usize::from(k)] = made.map_or(Thumb::Failed, Thumb::Made);
            }
            Ask::ArmIn(k, at) => {
                let (_, w, h, _) = ART[ARM[usize::from(k) & 1]];
                let words = usize::from(w) * usize::from(h);
                // A place no longer wanted (the song moved on, a seek): not
                // taken; exactly its size, or not taken (an old card's file).
                let made = cx
                    .pics
                    .filter(|_| ok && at == self.m.arm_in_at && body.len() == words * 4)
                    .and_then(|pics| {
                        let pic = pics.alloc_exact(w, h)?;
                        pics.write(pic, |px| {
                            for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                                *p = u32::from_le_bytes(*b);
                            }
                        });
                        Some(pic)
                    });
                if at == self.m.arm_in_at {
                    self.m.arm_in[usize::from(k) & 1] = made.map_or(Thumb::Failed, Thumb::Made);
                    // landed whole while the song is already there: in now
                    self.follow_arm(cx);
                }
            }
            Ask::SweepSong(n) => self.swept(n, ok, body),
            Ask::Pick(pic, n) => {
                self.picked = Some((pic, n, if ok { Find::Idle } else { Find::NotKept }));
                // the song read again: its album has this cover now
                if ok && self.m.song.n == Some(n) {
                    self.m.song.n = None;
                }
            }
            Ask::FindAll => {
                let got = self.found(ok, body, cx);
                if let Some(s) = self.m.sweep.as_mut() {
                    match got {
                        Find::Keeping | Find::NoLink => s.find = got,
                        // none for this album: on to the next one's (R1067:
                        // each of its songs asked the network the same
                        // words again, six in today-0270)
                        _ => {
                            s.last = got;
                            let songs = &self.m.lib.songs[..usize::from(self.m.lib.n)];
                            let al = |n: u8| songs.get(usize::from(n)).map(|x| x.album);
                            let was = al(s.at);
                            s.at += 1;
                            while got == Find::NotFound
                                && s.at < s.of
                                && was.is_some()
                                && al(s.at) == was
                            {
                                s.at += 1;
                            }
                            s.find = Find::Idle;
                        }
                    }
                }
            }
            // R880: kept or not, the waiting copy let go; a sleeve left to
            // read reads the small one now (the OS found the album again)
            Ask::Shrink(_) => self.small_len = 0,
            Ask::KeepAll(_) => {
                if let (Some((pic, _)), Some(pics)) = (self.fetched.take(), cx.pics) {
                    pics.free(pic);
                }
                if let Some(s) = self.m.sweep.as_mut() {
                    s.found += u8::from(ok);
                    s.last = if ok { Find::Idle } else { Find::NotKept };
                    // its album's sleeve asked of the card again
                    let song = self.m.lib.songs.get(usize::from(s.at));
                    if let Some(al) = song.filter(|_| ok).map(|x| x.album) {
                        self.m.bare[usize::from(al / 32)] &= !(1 << (al % 32));
                    }
                    s.at += 1;
                    s.find = Find::Idle;
                }
                // the playing song's album may be the one just kept
                if ok && self.m.song.kind == b'-' {
                    self.m.song.n = None;
                }
            }
        }
        // a song begun, or the deck's art come: the record moves
        if self.deck_wants() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    /// The cover's questions of LegacySync, in its words: how many.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    fn hub_words(&self, a: Ask, out: &mut [u8; 200]) -> usize {
        use crate::cloud::Hub;
        match a {
            Ask::Hub(Hub::Cover) => join(out, &[b"ask cover ", self.cover_at.get()]),
            Ask::Hub(Hub::Row) => {
                let at = self.row.as_ref().map_or(&b""[..], |r| r.at.get());
                join(out, &[b"ask cover ", at])
            }
            Ask::Hub(Hub::RowTaken) => join(out, &[b"take ", digits(self.reading, &mut [0; 20])]),
            Ask::Hub(Hub::CoverTaken) => join(out, &[b"take ", digits(self.reading, &mut [0; 20])]),
            _ => 0,
        }
    }

    pub fn net_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() || self.here != MUSIC {
            return None;
        }
        // only while the one waiting slot is free
        let s = self
            .m
            .sweep
            .filter(|s| s.find == Find::Asking && self.fetched.is_none())?;
        self.asking = Some(Ask::FindAll);
        let words = s.words;
        // "COVER <length>": the artist and album follow as the body, a
        // line each, so names of any script and length go whole.
        let mut d = [0u8; 4];
        let len = words.artist.get().len() + words.album.get().len() + 2;
        Some(NetAsk {
            what: b"COVER",
            arg: Text::of(num(len, &mut d)),
        })
    }

    pub fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        match self.asking {
            // the list sent as the OS's queue (R756): song and artist pairs
            Some(Ask::Player(Want::Queue(_))) => {
                let all = self.m.qsend[..usize::from(self.m.qn)].as_flattened();
                let from = all.get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(a @ Ask::Hub(_)) => {
                let mut b = [0; 200];
                let n = self.hub_words(a, &mut b);
                let from = b[..n].get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            // the station's URL (R763)
            Some(Ask::Radio) => {
                let from = self.m.url.get().get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            // the queue kept as a playlist: its songs' numbers in order
            Some(Ask::PlsSave) => {
                let all = &self.m.queue[..usize::from(self.m.qlen)];
                let from = all.get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(Ask::FindAll) => {
                let Some(w) = self.m.sweep.map(|s| s.words) else {
                    return 0;
                };
                let mut names = [0u8; 200];
                let n = join(&mut names, &[w.artist.get(), b"\n", w.album.get(), b"\n"]);
                let from = names[..n].get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            // R1067: the finished picture's pixels
            Some(Ask::KeepArt) => {
                let (Some((pic, _)), Some(pics)) = (self.art_put, cx.pics) else {
                    return 0;
                };
                let got = pics.read(pic, |px| {
                    let k = (px.len() * 4).saturating_sub(at).min(out.len());
                    for (i, o) in out[..k].iter_mut().enumerate() {
                        *o = (px[(at + i) / 4] >> (8 * ((at + i) % 4))) as u8;
                    }
                    k
                });
                got.unwrap_or(0)
            }
            Some(Ask::Shrink(_)) => {
                let from = self.small[..self.small_len].get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(Ask::KeepAll(_)) => {
                let (Some((pic, len)), Some(pics)) = (self.fetched, cx.pics) else {
                    return 0;
                };
                let k = (len as usize).saturating_sub(at).min(out.len());
                pics.write(pic, |px| {
                    for (i, o) in out[..k].iter_mut().enumerate() {
                        *o = (px[(at + i) / 4] >> (8 * ((at + i) % 4))) as u8;
                    }
                });
                k
            }
            _ => 0,
        }
    }

    /// The network's answer to a cover's search: a JPEG to keep (it
    /// waits in a picture slot for the card), or why there is none.
    pub fn found(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Find {
        let room = usize::from(FETCH.0) * usize::from(FETCH.1) * 4;
        match (ok, cx.pics) {
            (false, _) if body == rp_app::NO_LINK => Find::NoLink,
            (true, Some(pics)) if body.starts_with(&[0xFF, 0xD8, 0xFF]) && body.len() <= room => {
                match pics.alloc(FETCH.0, FETCH.1) {
                    Some(pic) => {
                        pics.write(pic, |px| {
                            for (w, c) in px.iter_mut().zip(body.chunks(4)) {
                                let mut four = [0u8; 4];
                                four[..c.len()].copy_from_slice(c);
                                *w = u32::from_le_bytes(four);
                            }
                        });
                        self.fetched = Some((pic, body.len() as u32));
                        Find::Keeping
                    }
                    None => Find::NotKept,
                }
            }
            _ => Find::NotFound,
        }
    }

    /// A sweep's song read: looked up if it has no cover and names an
    /// album, else passed.
    pub fn swept(&mut self, n: u8, ok: bool, body: &[u8]) {
        let Some(s) = self.m.sweep.as_mut() else {
            return;
        };
        let w = if ok {
            Song::of(n, body)
        } else {
            Song::none(Some(n))
        };
        if ok && w.kind == b'-' && !w.album.get().is_empty() {
            s.words = w;
            s.find = Find::Asking;
        } else {
            s.last = if w.kind == b'J' {
                Find::Idle
            } else {
                Find::NotFound
            };
            s.at += 1;
        }
    }

    /// The decoder's slot `n`: a Pictures thumbnail, or the song's cover.
    pub fn slot(&mut self, n: u8) -> &mut Thumb {
        if n == COVER {
            &mut self.m.cover
        } else if n >= music_app::SLEEVE0 {
            &mut self.m.sleeves[usize::from(n - music_app::SLEEVE0)]
        } else {
            &mut self.thumbs[usize::from(n)]
        }
    }

    /// The tonearm follows the song's sixteenth (R708). Rule 0: a place's
    /// layers freed and then read leave the deck armless while the card
    /// answers (os-0030: the arm vanished at each step, the card busy with
    /// the song); a sixteen-place strip would hold 560 KB. Ours: the drawn
    /// pair stays, the next place is read ahead into a second pair (35 KB)
    /// and swapped in the frame the song reaches it; a seek reads its place
    /// first, the old arm drawn until it lands.
    pub fn follow_arm(&mut self, cx: &Ctx) {
        let place = self.m.playing.map_or(0, |p| {
            (u32::from(p.part) * ARM_PLACES.len() as u32 / 1001) as u8
        });
        let free = |t: &mut Thumb| {
            if let (Thumb::Made(old), Some(pics)) = (*t, cx.pics) {
                pics.free(old);
            }
            *t = Thumb::No;
        };
        if place != self.m.arm_at
            && self.m.arm_in_at == place
            && self.m.arm_in.iter().all(|t| matches!(t, Thumb::Made(_)))
        {
            for (i, k) in ARM.into_iter().enumerate() {
                free(&mut self.m.art[k]);
                self.m.art[k] = self.m.arm_in[i];
                self.m.arm_in[i] = Thumb::No;
            }
            (self.m.arm_at, self.m.arm_in_at) = (place, ARM_NONE);
        }
        // the place the song is at first (a seek), else the next ahead
        let want = if place != self.m.arm_at {
            place
        } else if usize::from(place) + 1 < ARM_PLACES.len() {
            place + 1
        } else {
            ARM_NONE
        };
        if want != self.m.arm_in_at {
            self.m.arm_in.iter_mut().for_each(free);
            self.m.arm_in_at = want;
        }
    }

    /// Whether any of the deck's motion is still under way: the record not
    /// where the song wants it, the needle not, the record turning, or a
    /// meter or its cap still falling.
    pub fn deck_unsettled(&self) -> bool {
        let playing = self.m.deck_playing();
        let turning = playing.is_some_and(|p| !p.held);
        let out = if playing.is_some() { 100 } else { 0 };
        let land = if self.m.out == 100 && turning { 100 } else { 0 };
        self.m.out != out
            || self.m.land != land
            || turning
            || self.m.bars.iter().chain(&self.m.peaks).any(|&b| b > 0)
    }

    /// Whether the deck moves on its own (a song begun, the deck's art
    /// come): only where the deck is shown.
    pub fn deck_wants(&self) -> bool {
        self.here == MUSIC && self.m.deck_ready() && self.deck_unsettled()
    }

    /// Whether that motion is seen: the lyrics' page covers the deck, and a
    /// frame for the record under it drew the whole page for nothing (R1064).
    fn deck_seen(&self) -> bool {
        self.deck_wants() && self.m.detail != Some(crate::music_app::Detail::Lyrics)
    }

    /// Whether what moves here moves by the clock (a flicked list, the
    /// albums' row, the dial, the deck): stepped as often as the screen
    /// shows ([`rp_app::Program::quick`]). Whatever is left out steps every
    /// 30 ms, 33 fps at best however fast it draws. The page's own list is
    /// its program's to add (its `s.list`).
    pub fn quick(&self) -> bool {
        // (the lyrics roll by the clock too, R1062)
        let rolls = self.m.detail == Some(crate::music_app::Detail::Lyrics)
            && self.m.playing.is_some_and(|p| !p.held);
        self.m.mscroll.moving()
            || self.m.flow.moving()
            || self.m.tune.spin.is_some()
            || self.deck_seen()
            || rolls
    }

    /// The deck's motion brought to `ms`: the record eased out of its
    /// sleeve as a song plays and back in when none does; whether it still
    /// moves (sliding, or turning while a song plays). By the clock, a step
    /// each [`STEP_MS`] gone, never a step a frame (R813: a frame that came
    /// late slowed the slide, the needle and the meters as well as being
    /// late, so a busy moment showed twice).
    ///
    /// `levels`: the song's meters as they are now (`Ctx::levels`), in place
    /// of those its last state came with.
    pub fn deck_moves(&mut self, ms: u32, levels: Option<u32>) -> bool {
        if let (Some(v), Some(p)) = (levels, self.m.playing.as_mut()) {
            p.meters = core::array::from_fn(|k| (v >> (4 * k) & 15) as u8);
        }
        // R1013: a station's meters, its record turning on the deck
        if let Some(v) = levels.filter(|_| self.m.live().is_some()) {
            self.m.live_meters = core::array::from_fn(|k| (v >> (4 * k) & 15) as u8);
        }
        if !self.deck_seen() {
            self.m.moved_at = None;
            return false;
        }
        // (at rest until now, or away a while: from here, a step; the
        // rest's own time is no part of the motion)
        let steps = match self.m.moved_at {
            Some(at) if ms.wrapping_sub(at) <= 250 => {
                let n = ms.wrapping_sub(at) / STEP_MS;
                self.m.moved_at = Some(at.wrapping_add(n * STEP_MS));
                n
            }
            _ => {
                self.m.moved_at = Some(ms);
                1
            }
        };
        for _ in 0..steps {
            self.deck_step();
        }
        let more = self.deck_unsettled();
        if !more {
            self.m.moved_at = None;
        }
        more
    }

    /// One [`STEP_MS`] of the deck's motion.
    fn deck_step(&mut self) {
        let playing = self.m.deck_playing();
        let want = if playing.is_some() { 100 } else { 0 };
        // a sixth of the way left each step, at least two: eased in and out
        let ease = |at: &mut u8, want: u8| {
            let gap = i16::from(want) - i16::from(*at);
            if gap != 0 {
                let step = (gap / 6).abs().max(2).min(gap.abs());
                *at = (i16::from(*at) + step * gap.signum()) as u8;
            }
        };
        ease(&mut self.m.out, want);
        // the needle lowers once the record is out and turning, and lifts
        // when the song is held or ends
        let down = self.m.out == 100 && playing.is_some_and(|p| !p.held);
        ease(&mut self.m.land, if down { 100 } else { 0 });
        self.step_meters();
    }

    /// The meters a tick on: a bar rises at once to the decoder's level
    /// and falls a step in three ticks (a VU meter's release); a peak cap
    /// rides the bar's top, holds, then falls slower. Sixteenths of a step.
    pub fn step_meters(&mut self) {
        let want = self
            .m
            .deck_playing()
            .filter(|p| !p.held)
            .map_or([0; 8], |p| p.meters.map(|m| m * 16));
        for k in 0..8 {
            let b = &mut self.m.bars[k];
            *b = if want[k] >= *b {
                want[k]
            } else {
                b.saturating_sub(6).max(want[k])
            };
            let p = &mut self.m.peaks[k];
            *p = if *b >= *p { *b } else { p.saturating_sub(3) };
        }
    }
}

/// Whether the picture just read is too poor for the hero (2026-12-24):
/// under 100 pixels a side read of it, or a small picture blown up. Phones
/// look at the file's size alone; the four covers of that run were 250
/// pixels each, so ours looks at what is in it: how much brightness changes
/// from one pixel to the next against eight pixels on, over every fourth
/// row. A cover blown up from 32 pixels has under 1/22 of it, the softest
/// of 92 real covers 1/17; one from 48 pixels is caught about 85 times in
/// 100 (measured 2026-12-24 through this decoder and this check).
#[optimize(size)]
#[inline(never)]
fn poor(dec: &rp_pim::jpeg::Decoder, acc: Pic, pics: &rp_app::Pics<'static>) -> bool {
    // (R1142: of what is read of the file, not the file's own size)
    let (w, h) = dec.detail();
    if w.min(h) < 100 {
        return true;
    }
    let side = usize::from(acc.w);
    let px = dec.pixels();
    let (mut near, mut far) = (0u32, 0u32);
    // (`write`, as the reader's own passes: once a picture is read it can't
    // be written, and the reader's is used again for the next cover)
    pics.write(acc, |sums| {
        for y in (0..side).step_by(4) {
            let mut last = [0i32; 8];
            for x in 0..side {
                let (r, g, b) = px.rgb(sums, x, y);
                let l = (i32::from(r) + 2 * i32::from(g) + i32::from(b)) / 4;
                if x >= 8 {
                    near += (l - last[(x + 7) & 7]).pow(2) as u32;
                    far += (l - last[x & 7]).pow(2) as u32;
                }
                last[x & 7] = l;
            }
        }
    });
    // (a picture of one color has no detail to lack)
    far > 0 && near.saturating_mul(20) < far
}

/// A piece of a line [`Media::say`] writes: words, or a number in decimal.
pub(crate) enum Bit<'a> {
    T(&'a [u8]),
    N(u64),
}

impl Media {
    /// The line `bits` said (`m.said`), its numbers in decimal. Written by
    /// hand: `format_args!` brought in `core::fmt`, about 4.5 KB of Music's
    /// 320 KB file, for these four lines (R1024 needed the room).
    #[optimize(size)]
    #[inline(never)]
    pub(crate) fn say(&mut self, bits: &[Bit]) {
        let mut out = [0u8; 96];
        let mut k = 0;
        let mut put = |c: u8| {
            if let Some(o) = out.get_mut(k) {
                *o = c;
                k += 1;
            }
        };
        for b in bits {
            match *b {
                Bit::T(t) => t.iter().for_each(|&c| put(c)),
                Bit::N(n) => {
                    let mut d = [0u8; 20];
                    let (mut i, mut v) = (d.len(), n);
                    loop {
                        i -= 1;
                        d[i] = b'0' + (v % 10) as u8;
                        v /= 10;
                        if v == 0 {
                            break;
                        }
                    }
                    d[i..].iter().for_each(|&c| put(c));
                }
            }
        }
        self.m.said = Text::of(&out[..k]);
    }
}
