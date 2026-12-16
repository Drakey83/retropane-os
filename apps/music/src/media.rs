//! The card pipeline the ring and the Music app share (R787c step 6): the
//! card's file lists, the pictures being read (one JPEG reader), the
//! player's link and Music itself, its covers' finder, and the questions
//! the program asks the OS's card and network for them. Its own part so
//! the Music app can hold it without the ring's pages; `here` is the page
//! (or app) shown, which decides what is asked first.

#[allow(clippy::wildcard_imports)]
use super::*;

/// See the module.
pub struct Media {
    pub icons: [Option<Pic>; ICONS],
    pub icons_got: Got,
    pub files: [Files; 3],
    pub thumbs: [Thumb; THUMBS],
    /// The picture being read: its decoder and its sums' slot.
    pub dec: rp_pim::jpeg::Decoder,
    pub acc: Option<Pic>,
    /// The offset of the picture's next piece, and whether its reading
    /// has started.
    pub reading: u64,
    pub started: bool,
    pub asking: Option<Ask>,
    pub find: Find,
    pub fetched: Option<(Pic, u32)>,
    /// "Find all missing covers", while it runs or once it is done.
    pub sweep: Option<Sweep>,
    /// A picture chosen as the album's cover: the picture, the song, and
    /// how it stands (asking, kept: `Idle`, or `NotKept`).
    pub picked: Option<(u8, u8, Find)>,
    pub m: music_app::Music,
    /// The page shown (the host's, set before each question or answer).
    pub here: u8,
    /// Which of the card's icons the host draws (only those are cut).
    pub wanted: fn(u8) -> bool,
}

/// How often a tick asks the playing song's state again (ms): its place
/// and its end. os-0038: every tick asked it, at the frame rate while
/// anything moved, 5,821 round trips through the OS in a 38-minute run
/// (each a line on the card), where Windows Mobile's player moves its
/// progress once a second. A key or a tap still asks at once.
pub const STATE_EVERY_MS: u32 = 1_000;

/// The deck's motion's own pace: a step a refresh at 60 fps.
pub const STEP_MS: u32 = 16;

impl Media {
    /// A tick at `ms` while a song plays: its state asked again once
    /// [`STATE_EVERY_MS`] has passed since the last.
    pub fn ticked(&mut self, ms: u32) {
        if self.m.playing.is_some() && ms.wrapping_sub(self.m.state_at) >= STATE_EVERY_MS {
            self.m.state_at = ms;
            self.m.asked_player = false;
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
            find: Find::Idle,
            fetched: None,
            sweep: None,
            picked: None,
            m: @with music_app::Music::make,
            here: 0,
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

    pub fn next_ask(&self) -> Option<Ask> {
        // a word for the player first: a key pressed is answered at once
        if let Some(w) = self.m.want {
            return Some(Ask::Player(w));
        }
        if self.icons_got == Got::No {
            return Some(Ask::Icons);
        }
        if (MUSIC..=PICTURES).contains(&self.here) {
            let k = self.here - MUSIC;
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
            && let Some(k) = self.m.art.iter().position(|a| *a == Thumb::No)
        {
            return Some(Ask::Art(k as u8));
        }
        if let (MUSIC, Some(p)) = (self.here, self.m.playing) {
            // the song's own words, a found cover to the card, its cover
            if self.m.song.n != Some(p.n) {
                return Some(Ask::Song(p.n));
            }
            if self.find == Find::Keeping && self.fetched.is_some() {
                return Some(Ask::Keep(p.n));
            }
            if self.m.song.kind == b'J' && self.m.cover == Thumb::No {
                return Some(Ask::Cover(p.n));
            }
        }
        if self.here == MUSIC && !self.m.asked_player {
            return Some(Ask::Player(Want::State));
        }
        // the page's own baked art, once: after the player's and the song's
        // asks, so a key pressed is answered first
        if self.here == MUSIC
            && let Some(k) = self.m.art.iter().position(|a| *a == Thumb::No)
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
        // the Music app's album covers, the ones on the screen
        if self.here == MUSIC
            && self.m.app().is_some()
            && let Some(a) = self.m.sleeve_ask()
        {
            return Some(a);
        }
        // "Find all missing covers": after the playing song's own asks
        if self.here == MUSIC
            && let Some(s) = self.sweep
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
        if self.here == PICTURES && self.files[2].got == Got::Yes {
            let n = usize::from(self.files[2].n).min(THUMBS);
            if let Some(k) = self.thumbs[..n].iter().position(|t| *t == Thumb::No) {
                return Some(Ask::Thumb(k as u8));
            }
        }
        None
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
            *this.slot(n) = Thumb::Failed;
            this.reading = 0;
            this.started = false;
        };
        let (true, Some(size)) = (ok, body.get(..4)) else {
            return fail(self);
        };
        if !self.started {
            self.started = true;
            // A new picture: the reader's sums in a slot of their own.
            // The playing song's cover at the sleeve's size (R708), a
            // picture at the Pictures page's.
            let side = match n {
                COVER => kit::MUSIC_SLEEVE,
                music_app::SLEEVE0.. => kit::MUSIC_ALBUM,
                _ => THUMB,
            };
            self.dec = rp_pim::jpeg::Decoder::sized(side, side);
            self.dec.pace();
            if let Some(a) = self.acc.filter(|a| a.w != side) {
                pics.free(a);
                self.acc = None;
            }
            if self.acc.is_none() {
                self.acc = pics.alloc(side, side);
            }
            let Some(a) = self.acc else { return fail(self) };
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
        pics.write(acc, |px| got = dec.feed(data, last, px));
        match got {
            Ok(rp_pim::jpeg::Progress::More(k)) if k > 0 || !data.is_empty() => {
                self.reading += k as u64;
            }
            Ok(rp_pim::jpeg::Progress::Done) => {
                self.reading = 0;
                self.started = false;
                // Kept at 16 bits, two pixels a word (`Cmd::Pic16`), the
                // 2 x 2 ordered dither hiding the steps.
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
                *self.slot(n) = Thumb::Made(out);
            }
            _ => fail(self),
        }
    }

    pub fn card_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() {
            return None;
        }
        let a = self.next_ask()?;
        self.asking = Some(a);
        match a {
            Ask::Icons => self.icons_got = Got::Asking,
            Ask::List(k) => self.files[usize::from(k)].got = Got::Asking,
            Ask::Lib(_) => self.m.lib.got = Got::Asking,
            Ask::Sleeve(k, al) => {
                self.m.sleeve_of[usize::from(k)] = al;
                self.m.sleeving = Some(k);
            }
            Ask::Pls => self.m.pls_got = Got::Asking,
            Ask::PlsOpen(_) => self.m.pls_read = Got::Asking,
            Ask::PlsSave => self.m.pls_save = false,
            Ask::Radio => self.m.radio_go = false,
            Ask::PlsDrop(_) => self.m.pls_drop = None,
            Ask::Del(_) => self.m.deleting = None,
            Ask::Thumb(_)
            | Ask::Song(_)
            | Ask::Cover(_)
            | Ask::Keep(_)
            | Ask::Find
            | Ask::Art(_)
            | Ask::ArmIn(..)
            | Ask::SweepSong(_)
            | Ask::FindAll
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
        Some(match a {
            Ask::Song(n) | Ask::SweepSong(n) => NetAsk {
                what: b"CARDSONG",
                arg: Text::of(num(usize::from(n), &mut a4)),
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
            Ask::Keep(n) | Ask::KeepAll(n) => {
                let len = self.fetched.map_or(0, |(_, len)| u64::from(len));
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
            Ask::Find | Ask::FindAll => return None,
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
        })
    }

    pub fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let Some(a) = self.asking.take() else {
            return Reply::Nothing;
        };
        match a {
            Ask::Icons if ok => self.take_icons(body, cx),
            Ask::Icons => self.icons_got = Got::Failed,
            Ask::List(k) if ok => self.take_list(k, body),
            Ask::List(k) => self.files[usize::from(k)].got = Got::Failed,
            Ask::Thumb(n) => self.thumb_piece(n, ok, body, cx),
            // no card or no player: nothing plays
            Ask::Player(_) | Ask::Radio => {
                let w = match a {
                    Ask::Player(w) => w,
                    _ => Want::State,
                };
                self.m.playing = if ok { playing_of(body) } else { None };
                // R763: a station is no card song: kept apart, every song
                // path left alone
                self.m.station = if ok { station_of(body) } else { self.m.station };
                if self.m.playing.is_some_and(|p| p.n == RADIO_SONG) {
                    self.m.playing = None;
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
                        if part > 0 {
                            self.m.want = Some(Want::Seek(part));
                        }
                    }
                    let (n, at) = queue_of(body, &mut self.m.queue);
                    (self.m.qlen, self.m.qat) = (n, at);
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
            }
            // a song deleted: the library and the player's queue read
            // again (the card's list renumbered); refused, the reason shown
            Ask::Del(_) if ok => {
                self.m.lib.got = Got::No;
                self.files[0].got = Got::No;
                self.m.pls_got = Got::No;
                self.m.detail = None;
                self.m.asked_player = false;
            }
            // kept or taken away: the card's list read again
            Ask::Del(_) | Ask::PlsSave | Ask::PlsDrop(_) => {
                self.m.pls_got = Got::No;
                if !ok {
                    self.m.failed = Some(Text::of(if body.is_empty() {
                        b"the card did not answer"
                    } else {
                        body
                    }));
                }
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
                self.find = Find::Idle;
                (self.reading, self.started) = (0, false);
            }
            Ask::Cover(_) => self.thumb_piece(COVER, ok, body, cx),
            Ask::Sleeve(k, al) => {
                self.thumb_piece(music_app::SLEEVE0 + k, ok, body, cx);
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
            Ask::Find => self.find = self.found(ok, body, cx),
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
                if let Some(s) = self.sweep.as_mut() {
                    match got {
                        Find::Keeping | Find::NoLink => s.find = got,
                        // none for this album: on to the next song
                        _ => {
                            s.at += 1;
                            s.find = Find::Idle;
                        }
                    }
                }
            }
            Ask::KeepAll(_) => {
                if let (Some((pic, _)), Some(pics)) = (self.fetched.take(), cx.pics) {
                    pics.free(pic);
                }
                if let Some(s) = self.sweep.as_mut() {
                    s.found += u8::from(ok);
                    s.at += 1;
                    s.find = Find::Idle;
                }
                // the playing song's album may be the one just kept
                if ok && self.m.song.kind == b'-' {
                    self.m.song.n = None;
                }
            }
            Ask::Keep(_) => {
                if let (Some((pic, _)), Some(pics)) = (self.fetched.take(), cx.pics) {
                    pics.free(pic);
                }
                if ok {
                    // Asked of the card again: the kept cover is its own now.
                    self.find = Find::Idle;
                    self.m.song.n = None;
                } else {
                    self.find = Find::NotKept;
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

    pub fn net_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() || self.here != MUSIC {
            return None;
        }
        // the playing song's own search first; a sweep's only while the
        // one waiting slot is free
        let words = if self.find == Find::Asking {
            self.asking = Some(Ask::Find);
            self.m.song
        } else {
            let s = self.sweep.filter(|s| {
                s.find == Find::Asking && self.fetched.is_none() && self.find != Find::Keeping
            })?;
            self.asking = Some(Ask::FindAll);
            s.words
        };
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
            Some(a @ (Ask::Find | Ask::FindAll)) => {
                let w = match (a, self.sweep) {
                    (Ask::FindAll, Some(s)) => s.words,
                    _ => self.m.song,
                };
                let mut names = [0u8; 200];
                let n = join(&mut names, &[w.artist.get(), b"\n", w.album.get(), b"\n"]);
                let from = names[..n].get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(Ask::Keep(_) | Ask::KeepAll(_)) => {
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
        let Some(s) = self.sweep.as_mut() else {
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
        let turning = self.m.playing.is_some_and(|p| !p.held);
        let out = if self.m.playing.is_some() { 100 } else { 0 };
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

    /// Whether what moves here moves by the clock (a flicked list, the
    /// deck): stepped as often as the screen shows ([`rp_app::Program::quick`]).
    pub fn quick(&self) -> bool {
        self.m.mscroll.moving() || self.deck_wants()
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
        if !self.deck_wants() {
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
        let want = if self.m.playing.is_some() { 100 } else { 0 };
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
        let down = self.m.out == 100 && self.m.playing.is_some_and(|p| !p.held);
        ease(&mut self.m.land, if down { 100 } else { 0 });
        self.step_meters();
    }

    /// The meters a tick on: a bar rises at once to the decoder's level
    /// and falls a step in three ticks (a VU meter's release); a peak cap
    /// rides the bar's top, holds, then falls slower. Sixteenths of a step.
    pub fn step_meters(&mut self) {
        let want = self
            .m
            .playing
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
