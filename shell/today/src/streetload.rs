//! The street tiles brought to the map (R477, the pick B): from the memory,
//! else the card, else the network, drawn, and kept; and an area kept whole
//! when the user asks for it.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone's map app has a thread for the network, one for
//!   its database and one for the drawing, and asks for a dozen tiles at
//!   once.
//! - **Ours.** One small step a pass of the shell's loop, one tile at a
//!   time: a few kilobytes read, 32 KB written, one tile drawn. A tile is
//!   cut down as its bytes come ([`rp_weather::streetkeep::Slim`]) and lies
//!   in the memory the radar's rain is composed in, idle while a program's
//!   map is up, as the very file the card keeps.
//! - **Why it wins.** No thread, no new memory, nothing on the screen ever
//!   waits, and one tile serves three zooms, both looks and the card.
//!
//! The card and the network are given each pass, so the whole of it runs
//! on the PC in the tests below.

use rp_fat::{AnyVolume, Staged};
use rp_hal_api::BlockDevice;
use rp_shell::street_view::{Drawing, View};
use rp_weather::streetkeep::{
    AREAS, Area, HEAD, Kept, RECORD, RECORD_PATH, SOURCE, Slim, TILE_MAX, Tile, base,
};
use rp_weather::streetmap::At;

/// The network, one answer at a time.
pub trait Net {
    /// Whether there is one now.
    fn online(&self) -> bool;
    /// Asks for `url`; `false`: something else has the connection.
    fn ask(&mut self, url: &[u8]) -> bool;
    /// What has come of the answer since the last call.
    fn read(&mut self, out: &mut [u8]) -> Came;
    /// Lets the answer go.
    fn done(&mut self);
    /// The status the last answer was refused with, once it ended.
    fn refused(&self) -> Option<u16> {
        None
    }
}

/// See [`Net::read`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Came {
    /// This many bytes.
    Bytes(usize),
    /// None yet.
    Wait,
    /// It ended, or was refused or lost.
    End,
}

/// What a pass works with.
pub struct With<'a, D, N> {
    /// The tiles' memory (the same one every pass, or [`Loader::forget`]).
    pub room: &'a mut [u8],
    /// The map's layers.
    pub layers: &'a mut [u8],
    /// [`rp_shell::street_view::STRIP`] words.
    pub strip: &'a mut [i32],
    /// What the card's free space is looked for with (32 KB).
    pub scratch: &'a mut [u8],
    /// The names' letters.
    pub font: &'static rp_draw::Font,
    /// The card and where its volume starts.
    pub card: Option<(&'a mut D, u32)>,
    /// The network.
    pub net: &'a mut N,
    /// The stylus is down: nothing is written.
    pub busy: bool,
    /// Milliseconds.
    pub now: u64,
}

/// What a pass came to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Did {
    /// Nothing to say.
    Nothing,
    /// The view wanted is in the layers, with this many names.
    Drawn(usize),
    /// The view wanted can't be had whole: a tile of it isn't on the card,
    /// and there is no network (or no answer from it).
    None,
}

/// How an area under a view stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// None kept there; `true`: one can be.
    Free(bool),
    /// Being kept: this many of its tiles so far, of this many.
    Part(usize, usize),
    /// Kept.
    Whole,
    /// Being let go.
    Going,
}

/// Tiles in the memory at most.
const HELD: usize = 16;
/// An answer waited for before it is given up.
const WAIT_MS: u64 = 20_000;
/// The connection waited for while something else has it.
const TAKEN_MS: u64 = 15_000;
/// An area's keeping rests this long after a tile that didn't come.
const REST_MS: u64 = 30_000;
/// The bytes written to the card in a pass.
const PIECE: usize = 32 * 1024;
/// Reads of the network in a pass, 2 KB each.
const READS: usize = 16;

#[derive(Clone, Copy)]
struct Held {
    t: Tile,
    /// Its file (the header, then the tile) in the memory.
    at: usize,
    len: usize,
}

#[derive(Clone, Copy)]
enum Job {
    Idle,
    /// Where the day's tiles are is being asked.
    Source {
        since: u64,
        asked: bool,
        n: usize,
    },
    /// A tile is coming, for the view or (`true`) for an area.
    Tile {
        t: Tile,
        since: u64,
        asked: bool,
        area: bool,
        slim: Slim,
        n: usize,
    },
    /// The tile at the memory's end goes to the card.
    Write {
        area: bool,
        run: Option<Staged>,
        at: u32,
    },
}

/// The loader.
pub struct Loader {
    /// What the card keeps.
    kept: Kept,
    read_record: bool,
    base: [u8; 120],
    base_n: u8,
    held: [Option<Held>; HELD],
    /// The memory's end.
    end: usize,
    job: Job,
    want: Option<View>,
    /// The view's tiles that can't be had, a bit each.
    lacks: u16,
    /// The view's drawing, under way while `draws`: kept here for good, as
    /// it is too big to be made on the stack.
    drawing: Drawing,
    draws: bool,
    shown: bool,
    /// The area being kept, how far, and when it goes on after a rest.
    area: (usize, usize),
    rest: u64,
    /// The area being let go, and how far.
    going: Option<(usize, usize)>,
}

/// Whole sectors.
const fn sectors(n: usize) -> usize {
    n.next_multiple_of(512)
}

impl Loader {
    /// Before anything is wanted, made in `slot` itself (3.6 KB: made on
    /// the stack and moved it was most of a 6 KB frame in the shell's loop).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Loader {
            kept: Kept::new(),
            read_record: false,
            base: @each 0,
            base_n: 0,
            held: @each None,
            end: 0,
            job: Job::Idle,
            want: None,
            lacks: 0,
            drawing: Drawing::IDLE,
            draws: false,
            shown: false,
            area: (0, 0),
            rest: 0,
            going: None,
        })
    }

    /// The memory was taken away: what lay in it is gone, and what was
    /// under way starts again.
    pub fn forget(&mut self, net: &mut impl Net) {
        if matches!(
            self.job,
            Job::Source { asked: true, .. } | Job::Tile { asked: true, .. }
        ) {
            net.done();
        }
        self.job = Job::Idle;
        self.held = [None; HELD];
        self.end = 0;
        self.want = None;
        self.draws = false;
    }

    /// Whether the card's record is still to be read.
    #[must_use]
    pub const fn is_new(&self) -> bool {
        !self.read_record
    }

    /// The card's record read, once: an area a restart cut short goes on
    /// with no map opened.
    pub fn read_kept<D: BlockDevice>(&mut self, card: Option<(&mut D, u32)>) {
        self.read_record = true;
        let mut b = [0; RECORD];
        if let Some((d, start)) = card
            && read(d, start, RECORD_PATH, &mut b) == Some(RECORD)
            && let Some(k) = Kept::of(&b)
        {
            self.kept = k;
        }
    }

    /// Whether the connection is this loader's now.
    #[must_use]
    pub fn asking(&self) -> bool {
        matches!(
            self.job,
            Job::Source { asked: true, .. } | Job::Tile { asked: true, .. }
        )
    }

    /// Whether an area is still being kept or let go (`online`: there is a
    /// network to keep it from), so the memory is wanted with no map up.
    #[must_use]
    pub fn keeping(&self, online: bool, now: u64) -> bool {
        self.going.is_some()
            || !matches!(self.job, Job::Idle)
            || online && now >= self.rest && self.unfinished().is_some()
    }

    fn unfinished(&self) -> Option<usize> {
        (0..AREAS).find(|&i| self.kept.areas[i].is_some() && self.kept.whole >> i & 1 == 0)
    }

    /// The area under `v`, if any.
    fn under(&self, v: View) -> Option<usize> {
        let v = area(v);
        (0..AREAS).find(|&i| self.kept.areas[i].is_some_and(|a| a.covers(v)))
    }

    /// How the area under `v` stands.
    #[must_use]
    pub fn standing(&self, v: View) -> Standing {
        match self.under(v) {
            Some(i) if self.going.is_some_and(|g| g.0 == i) => Standing::Going,
            Some(i) if self.kept.whole >> i & 1 != 0 => Standing::Whole,
            Some(i) => {
                let so_far = if self.area.0 == i { self.area.1 } else { 0 };
                let of = self.kept.areas[i].map_or(0, Area::tiles);
                Standing::Part(so_far.min(of), of)
            }
            None => Standing::Free(
                v.zoom >= rp_weather::streetkeep::AREA_FROM
                    && self.read_record
                    && self.kept.areas.iter().any(Option::is_none),
            ),
        }
    }

    /// Keeps the area `v` shows, or lets go the one kept there.
    pub fn keep_or_let_go<D: BlockDevice>(
        &mut self,
        v: View,
        card: Option<(&mut D, u32)>,
        scratch: &mut [u8],
    ) {
        match self.standing(v) {
            Standing::Free(true) => {
                let Some(i) = self.kept.areas.iter().position(Option::is_none) else {
                    return;
                };
                self.kept.areas[i] = Some(area(v));
                self.kept.whole &= !(1 << i);
                self.area = (i, 0);
                self.rest = 0;
                self.save(card, scratch);
            }
            Standing::Part(..) | Standing::Whole if self.going.is_none() => {
                self.going = self.under(v).map(|i| (i, 0));
            }
            _ => {}
        }
    }

    fn save<D: BlockDevice>(&self, card: Option<(&mut D, u32)>, scratch: &mut [u8]) {
        if let Some((d, start)) = card
            && let Ok(mut vol) = AnyVolume::mount(d, start)
        {
            // (not written: the tiles stay found by name, and the next
            // change writes it again)
            let _ = vol.put(RECORD_PATH, &self.kept.bytes(), scratch);
        }
    }

    /// One step, for the view wanted now (`None`: no map of streets is up).
    pub fn pass<D: BlockDevice, N: Net>(
        &mut self,
        want: Option<View>,
        w: &mut With<'_, D, N>,
    ) -> Did {
        if !self.read_record {
            self.read_kept(w.card.as_mut().map(|(d, start)| (&mut **d, *start)));
        }
        if want != self.want {
            self.want = want;
            (self.lacks, self.draws, self.shown) = (0, false, false);
            // An answer nobody waits for any more is let go.
            if let Job::Tile {
                t,
                asked,
                area: false,
                ..
            } = self.job
                && !self.wanted(t)
            {
                if asked {
                    w.net.done();
                }
                self.job = Job::Idle;
            }
        }
        match self.job {
            Job::Idle => {}
            Job::Source { .. } => {
                self.source(w);
                return Did::Nothing;
            }
            Job::Tile { .. } => {
                self.coming(w);
                return Did::Nothing;
            }
            Job::Write { .. } => {
                if !w.busy {
                    self.write(w);
                }
                return Did::Nothing;
            }
        }
        if let Some(v) = self.want.filter(|_| !self.shown) {
            return self.view(v, w);
        }
        if self.going.is_some() {
            if !w.busy {
                self.let_go(w);
            }
        } else if w.now >= self.rest && w.card.is_some() {
            self.area(w);
        }
        Did::Nothing
    }

    /// Whether the view wanted shows `t`.
    fn wanted(&self, t: Tile) -> bool {
        self.want
            .is_some_and(|v| v.tiles().any(|(x, y, _)| tile(v, x, y) == Some(t)))
    }

    fn find(&self, t: Tile) -> Option<Held> {
        self.held.iter().flatten().find(|h| h.t == t).copied()
    }

    /// The view: each of its tiles found, then drawn a step a pass.
    #[inline(never)]
    fn view<D: BlockDevice, N: Net>(&mut self, v: View, w: &mut With<'_, D, N>) -> Did {
        if !self.draws {
            for (k, (x, y, _)) in v.tiles().enumerate() {
                let Some(t) = tile(v, x, y) else {
                    continue;
                };
                if self.lacks >> k & 1 != 0 || self.find(t).is_some() {
                    continue;
                }
                if !self.off_card(t, w) {
                    if w.net.online() {
                        self.begin(t, false, w);
                    } else {
                        self.lacks |= 1 << k;
                    }
                }
                return Did::Nothing;
            }
            // All of it or none: a square with no streets beside one with
            // them would be a wrong map, not a part of one.
            if self.lacks != 0 {
                self.shown = true;
                return Did::None;
            }
            self.drawing.start(v);
            self.draws = true;
        }
        let (held, room) = (&self.held, &*w.room);
        let bytes = |x, y| {
            let t = tile(v, x, y)?;
            let h = held.iter().flatten().find(|h| h.t == t)?;
            room.get(h.at + HEAD..h.at + h.len)
        };
        let done = self.drawing.step(bytes, w.font, w.layers, w.strip);
        done.map_or(Did::Nothing, |names| {
            (self.shown, self.draws) = (true, false);
            Did::Drawn(names)
        })
    }

    /// Room for `need` bytes more: the tiles the view doesn't show are let
    /// go of, if they must be.
    fn make_room(&mut self, need: usize, room: &mut [u8]) -> bool {
        let full = |l: &Self| l.held.iter().all(Option::is_some) || room.len() < l.end + need;
        if !full(self) {
            return true;
        }
        let mut keep = self.held;
        for h in &mut keep {
            *h = h.filter(|h| self.wanted(h.t));
        }
        keep.sort_unstable_by_key(|h| h.map_or(usize::MAX, |h| h.at));
        self.end = 0;
        for h in keep.iter_mut().flatten() {
            let whole = sectors(h.len);
            room.copy_within(h.at..h.at + whole, self.end);
            h.at = self.end;
            self.end += whole;
        }
        self.held = keep;
        !(self.held.iter().all(Option::is_some) || room.len() < self.end + need)
    }

    fn hold(&mut self, t: Tile, len: usize) {
        if let Some(h) = self.held.iter_mut().find(|h| h.is_none()) {
            *h = Some(Held {
                t,
                at: self.end,
                len,
            });
            self.end += sectors(len);
        }
    }

    /// The tile read off the card into the memory.
    fn off_card<D: BlockDevice, N: Net>(&mut self, t: Tile, w: &mut With<'_, D, N>) -> bool {
        let Some((d, start)) = &mut w.card else {
            return false;
        };
        let p = t.path();
        let Ok(path) = core::str::from_utf8(&p) else {
            return false;
        };
        let mut head = [0; HEAD];
        let Some(len) = read(&mut **d, *start, path, &mut head)
            .filter(|n| (HEAD..=HEAD + TILE_MAX).contains(n))
        else {
            return false;
        };
        if !self.make_room(sectors(len), w.room) {
            return false;
        }
        let to = &mut w.room[self.end..self.end + len];
        if read(&mut **d, *start, path, to) != Some(len) || t.body(to).is_none() {
            return false;
        }
        self.hold(t, len);
        true
    }

    /// The tile asked of the network, once it is known where tiles are.
    fn begin<D, N>(&mut self, t: Tile, area: bool, w: &mut With<'_, D, N>) {
        self.make_room(TILE_MAX, w.room);
        self.job = if self.base_n == 0 {
            Job::Source {
                since: w.now,
                asked: false,
                n: 0,
            }
        } else {
            Job::Tile {
                t,
                since: w.now,
                asked: false,
                area,
                slim: Slim::new(),
                n: HEAD,
            }
        };
    }

    /// The network didn't give it: the view does without, an area rests.
    fn lost<N: Net>(&mut self, t: Option<Tile>, area: bool, asked: bool, net: &mut N, now: u64) {
        if asked {
            net.done();
        }
        self.job = Job::Idle;
        // (its address may be of a day no longer served: asked for again)
        self.base_n = 0;
        if area {
            self.rest = now + REST_MS;
        } else if let Some(v) = self.want {
            for (k, (x, y, _)) in v.tiles().enumerate() {
                if t.is_none() || tile(v, x, y) == t {
                    self.lacks |= 1 << k;
                }
            }
        }
        if t.is_none() {
            self.rest = now + REST_MS;
        }
    }

    /// Where the day's tiles are, as it comes.
    fn source<D, N: Net>(&mut self, w: &mut With<'_, D, N>) {
        let Job::Source { since, asked, n } = self.job else {
            return;
        };
        let late = |ms| w.now.saturating_sub(since) > ms;
        if !asked {
            if w.net.ask(SOURCE) {
                self.job = Job::Source {
                    since: w.now,
                    asked: true,
                    n: 0,
                };
            } else if late(TAKEN_MS) || !w.net.online() {
                self.lost(None, false, false, w.net, w.now);
            }
            return;
        }
        // (its first bytes say it; the rest is never read)
        let from = self.end;
        let Some(room) = w.room.get_mut(from..from + 2048) else {
            return self.lost(None, false, true, w.net, w.now);
        };
        match w.net.read(&mut room[n..]) {
            Came::Bytes(got) => {
                let n = (n + got).min(room.len());
                if let Some(b) = base(&room[..n]) {
                    self.base[..b.len()].copy_from_slice(b);
                    self.base_n = b.len() as u8;
                    w.net.done();
                    self.job = Job::Idle;
                } else if n == room.len() {
                    self.lost(None, false, true, w.net, w.now);
                } else {
                    self.job = Job::Source {
                        since: w.now,
                        asked,
                        n,
                    };
                }
            }
            Came::Wait if !late(WAIT_MS) => {}
            Came::Wait | Came::End => self.lost(None, false, true, w.net, w.now),
        }
    }

    /// The tile's bytes, cut down as they come.
    #[inline(never)]
    fn coming<D, N: Net>(&mut self, w: &mut With<'_, D, N>) {
        let Job::Tile {
            t,
            mut since,
            asked,
            area,
            mut slim,
            mut n,
        } = self.job
        else {
            return;
        };
        if !asked {
            let mut url = [0; 200];
            let len = t.url(&self.base[..usize::from(self.base_n)], &mut url);
            if w.net.ask(&url[..len]) {
                (since, n, slim) = (w.now, HEAD, Slim::new());
                self.job = Job::Tile {
                    t,
                    since,
                    asked: true,
                    area,
                    slim,
                    n,
                };
            } else if w.now.saturating_sub(since) > TAKEN_MS || !w.net.online() {
                self.lost(Some(t), area, false, w.net, w.now);
            }
            return;
        }
        let at = self.end;
        // (the card's own working space: nothing of it is read meanwhile)
        let Some(buf) = w.scratch.get_mut(..2048) else {
            return;
        };
        for _ in 0..READS {
            match w.net.read(buf) {
                Came::Bytes(got) => {
                    since = w.now;
                    let room = &mut *w.room;
                    slim.feed(&buf[..got], &mut |b| {
                        // (whole sectors: it goes to the card from here)
                        let fits = n + b.len() <= HEAD + TILE_MAX
                            && at + sectors(n + b.len()) <= room.len();
                        if fits {
                            room[at + n..at + n + b.len()].copy_from_slice(b);
                            n += b.len();
                        }
                        fits
                    });
                    if slim.refused() {
                        return self.lost(Some(t), area, true, w.net, w.now);
                    }
                }
                Came::Wait if w.now.saturating_sub(since) <= WAIT_MS => break,
                Came::Wait => return self.lost(Some(t), area, true, w.net, w.now),
                Came::End => {
                    if n == HEAD || !slim.whole() {
                        return self.lost(Some(t), area, true, w.net, w.now);
                    }
                    w.net.done();
                    let head = t.head(&w.room[at + HEAD..at + n]);
                    w.room[at..at + HEAD].copy_from_slice(&head);
                    w.room[at + n..at + sectors(n)].fill(0);
                    self.hold(t, n);
                    self.job = Job::Write {
                        area,
                        run: None,
                        at: 0,
                    };
                    return;
                }
            }
        }
        self.job = Job::Tile {
            t,
            since,
            asked,
            area,
            slim,
            n,
        };
    }

    /// The last tile that came, a piece to the card.
    #[inline(never)]
    fn write<D: BlockDevice, N>(&mut self, w: &mut With<'_, D, N>) {
        let Job::Write { area, run, at } = self.job else {
            return;
        };
        self.job = Job::Idle;
        let last = self.held.iter().flatten().max_by_key(|h| h.at).copied();
        let (Some(h), Some((d, start))) = (last, &mut w.card) else {
            return;
        };
        let (p, start) = (h.t.path(), *start);
        let Ok(path) = core::str::from_utf8(&p) else {
            return;
        };
        let mut step = || {
            let mut vol = AnyVolume::mount(&mut **d, start)?;
            let Some(run) = run else {
                let run = vol.stage(path, h.len, w.scratch)?;
                return Ok::<_, rp_fat::Error>(Some((run, 0)));
            };
            if at < run.sectors {
                let n = (run.sectors - at).min(PIECE as u32 / 512);
                let from = h.at + at as usize * 512;
                vol.stage_write(&run, at, &w.room[from..from + n as usize * 512])?;
                return Ok(Some((run, at + n)));
            }
            vol.commit(path, run, w.scratch)?;
            Ok(None)
        };
        match step() {
            Ok(Some((run, at))) => {
                self.job = Job::Write {
                    area,
                    run: Some(run),
                    at,
                };
            }
            Ok(None) => {
                if !area {
                    if let Some(old) = self.kept.looked_at(h.t) {
                        remove(&mut **d, start, old);
                    }
                    self.save(Some((&mut **d, start)), w.scratch);
                }
            }
            // (a full or a locked card: the tile is in the memory all the
            // same; an area can't go on)
            Err(_) if area => self.rest = w.now + 10 * REST_MS,
            Err(_) => {}
        }
        if area && matches!(self.job, Job::Idle) && !self.wanted(h.t) {
            self.end = h.at;
            for o in &mut self.held {
                *o = o.filter(|o| o.t != h.t);
            }
        }
    }

    /// The area being kept: its next tile looked for on the card, or asked
    /// of the network.
    #[inline(never)]
    fn area<D: BlockDevice, N: Net>(&mut self, w: &mut With<'_, D, N>) {
        let Some(i) = self.unfinished() else {
            return;
        };
        if self.area.0 != i {
            self.area = (i, 0);
        }
        let Some(a) = self.kept.areas[i] else {
            return;
        };
        let Some((d, start)) = &mut w.card else {
            return;
        };
        let Some(t) = a.tile(self.area.1) else {
            self.kept.whole |= 1 << i;
            self.save(Some((&mut **d, *start)), w.scratch);
            return;
        };
        let (p, mut head) = (t.path(), [0; HEAD]);
        let on_card = core::str::from_utf8(&p)
            .ok()
            .and_then(|p| read(&mut **d, *start, p, &mut head))
            .is_some_and(|len| {
                head[4..8] == t.number().to_le_bytes()
                    && head[8..12] == ((len - HEAD.min(len)) as u32).to_le_bytes()
            });
        if on_card {
            self.area.1 += 1;
        } else if w.net.online() {
            self.begin(t, true, w);
        }
    }

    /// The area being let go: a tile a pass.
    fn let_go<D: BlockDevice, N>(&mut self, w: &mut With<'_, D, N>) {
        let (Some((i, k)), Some((d, start))) = (self.going, &mut w.card) else {
            self.going = None;
            return;
        };
        if let Some(t) = self.kept.areas[i].and_then(|a| a.tile(k)) {
            if !self.kept.else_kept(i, t) {
                remove(&mut **d, *start, t);
            }
            self.going = Some((i, k + 1));
            return;
        }
        self.going = None;
        self.kept.areas[i] = None;
        self.kept.whole &= !(1 << i);
        self.save(Some((&mut **d, *start)), w.scratch);
    }
}

/// A view as an area.
const fn area(v: View) -> Area {
    Area {
        zoom: v.zoom,
        left: v.left,
        top: v.top,
    }
}

fn tile(v: View, x: i32, y: i32) -> Option<Tile> {
    Tile::at(At::tiles_of(v.zoom), x, y)
}

/// The start of the file at `path` into `out`: the file's length.
fn read<D: BlockDevice>(d: &mut D, start: u32, path: &str, out: &mut [u8]) -> Option<usize> {
    let mut vol = AnyVolume::mount(d, start).ok()?;
    crate::cardread::with(|scratch| {
        let (mut at, want) = (0, out.len() as u64);
        let (size, _) = vol
            .read_range(path, 0, want, scratch, &mut |c| {
                if let Some(o) = out.get_mut(at..at + c.len()) {
                    o.copy_from_slice(c);
                }
                at += c.len();
            })
            .ok()?;
        usize::try_from(size).ok().filter(|_| at == out.len())
    })
}

fn remove<D: BlockDevice>(d: &mut D, start: u32, t: Tile) {
    let p = t.path();
    if let (Ok(mut vol), Ok(p)) = (AnyVolume::mount(d, start), core::str::from_utf8(&p)) {
        // (not there: as wanted)
        let _ = vol.remove(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::{Card, card, exfat_card};
    use rp_shell::street_view::STRIP;
    use rp_weather::maplayers::BYTES;

    /// A layer of a tile: its name and `n` bytes no reader looks at.
    fn layer(name: &str, n: usize) -> Vec<u8> {
        let number = |mut v: usize, out: &mut Vec<u8>| {
            while v >= 0x80 {
                out.push(v as u8 | 0x80);
                v >>= 7;
            }
            out.push(v as u8);
        };
        let mut l = vec![0x0A, name.len() as u8];
        l.extend(name.bytes());
        l.push(0x7A);
        number(n, &mut l);
        l.extend((0..n).map(|k| (k * 7) as u8));
        let mut t = vec![0x1A];
        number(l.len(), &mut t);
        t.extend(l);
        t
    }

    /// The server, its answers and how it fails.
    #[derive(Default)]
    struct Server {
        up: bool,
        /// Something else has the connection.
        taken: bool,
        /// Answers are cut off after this many bytes.
        cut: Option<usize>,
        silent: bool,
        /// The streets' bytes in a tile, if not 40,000.
        streets: Option<usize>,
        asked: Vec<String>,
        answer: Option<(Vec<u8>, usize)>,
        open: bool,
    }

    impl Net for Server {
        fn online(&self) -> bool {
            self.up
        }
        fn ask(&mut self, url: &[u8]) -> bool {
            assert!(!self.open, "one answer at a time");
            if self.taken {
                return false;
            }
            let url = String::from_utf8(url.to_vec()).unwrap();
            let mut a = if url.as_bytes() == SOURCE {
                br#"{"tilejson":"3.0.0","tiles":["https://tiles.openfreemap.org/planet/1_pt/{z}/{x}/{y}.pbf"],"more":""#.to_vec()
            } else {
                assert!(url.starts_with("https://tiles.openfreemap.org/planet/1_pt/"));
                [
                    layer("poi", 90_000),
                    layer("transportation", self.streets.unwrap_or(40_000)),
                    layer("water", 300),
                ]
                .concat()
            };
            if url.ends_with(".pbf") {
                a.truncate(self.cut.unwrap_or(a.len()));
            }
            self.asked.push(url);
            (self.answer, self.open) = (Some((a, 0)), true);
            true
        }
        fn read(&mut self, out: &mut [u8]) -> Came {
            assert!(self.open);
            if self.silent {
                return Came::Wait;
            }
            let (a, at) = self.answer.as_mut().unwrap();
            let n = (a.len() - *at).min(out.len()).min(1460);
            out[..n].copy_from_slice(&a[*at..*at + n]);
            *at += n;
            if n == 0 { Came::End } else { Came::Bytes(n) }
        }
        fn done(&mut self) {
            assert!(self.open, "let go once");
            self.open = false;
        }
    }

    /// One made as the X51v makes it.
    fn loader() -> &'static mut Loader {
        Loader::new_in(Box::leak(Box::new(core::mem::MaybeUninit::uninit())))
    }

    struct Bench {
        l: &'static mut Loader,
        c: Card,
        start: u32,
        net: Server,
        room: Vec<u8>,
        layers: Vec<u8>,
        now: u64,
        busy: bool,
    }

    impl Bench {
        fn new((c, start): (Card, u32)) -> Self {
            Self {
                l: loader(),
                c,
                start,
                net: Server {
                    up: true,
                    ..Server::default()
                },
                room: vec![0; 820 * 1024],
                layers: vec![0; BYTES],
                now: 1000,
                busy: false,
            }
        }

        fn pass(&mut self, want: Option<View>) -> Did {
            self.now += 10;
            self.l.pass(
                want,
                &mut With {
                    room: &mut self.room,
                    layers: &mut self.layers,
                    strip: &mut vec![0; STRIP],
                    scratch: &mut vec![0; 32 * 1024],
                    font: &crate::fonts::LABEL,
                    card: Some((&mut self.c, self.start)),
                    net: &mut self.net,
                    busy: self.busy,
                    now: self.now,
                },
            )
        }

        /// Passes until the view is drawn or refused.
        fn until(&mut self, v: View) -> Did {
            for _ in 0..5000 {
                match self.pass(Some(v)) {
                    Did::Nothing => {}
                    d => return d,
                }
            }
            panic!("never an answer");
        }

        fn toggle(&mut self, v: View) {
            let mut s = vec![0; 32 * 1024];
            self.l
                .keep_or_let_go(v, Some((&mut self.c, self.start)), &mut s);
        }

        /// A restart: only the card's left.
        fn restart(&mut self) {
            (self.l, self.net.open) = (loader(), false);
        }
    }

    fn view(zoom: u8) -> View {
        View::of(rp_app::MapAsk {
            lat: 47_606_000,
            lon: -122_332_000,
            zoom,
        })
    }

    #[test]
    fn streets_seen_once_come_again_with_no_network_on_either_card() {
        for (c, start) in [card(), exfat_card()] {
            let mut b = Bench::new((c, start));
            assert!(matches!(b.until(view(15)), Did::Drawn(_)));
            let asked = b.net.asked.len();
            assert_eq!(
                asked,
                1 + view(15).tiles().count(),
                "each once, and where they are"
            );
            assert!(!b.net.open);
            // Closer: the same tiles, nothing asked. The look changed (the
            // view wanted again): nothing asked.
            assert!(matches!(b.until(view(16)), Did::Drawn(_)));
            b.pass(None);
            assert!(matches!(b.until(view(15)), Did::Drawn(_)));
            assert_eq!(b.net.asked.len(), asked);
            // Off the network and started again: from the card.
            b.net.up = false;
            b.restart();
            assert!(matches!(b.until(view(15)), Did::Drawn(_)));
            assert_eq!(b.until(view(12)), Did::None, "never seen: said at once");
            assert_eq!(b.net.asked.len(), asked);
        }
    }

    /// Hostile: a tile past the most one takes, from the network or as a
    /// file on the card whose header says all is well.
    #[test]
    fn a_tile_past_its_most_is_refused_from_either() {
        let mut b = Bench::new(card());
        b.net.streets = Some(TILE_MAX);
        assert_eq!(b.until(view(16)), Did::None);
        assert!(!b.net.open);
        let v = view(16);
        b.net.up = false;
        for n in [TILE_MAX + 1, 400_000, 12] {
            for (x, y, _) in v.tiles() {
                let t = tile(v, x, y).unwrap();
                let body = vec![0; n];
                let mut file = t.head(&body).to_vec();
                file.extend(&body);
                file.truncate(if n == 12 { 12 } else { file.len() });
                let mut vol = AnyVolume::mount(&mut b.c, b.start).unwrap();
                let path = String::from_utf8(t.path().to_vec()).unwrap();
                vol.put(&path, &file, &mut vec![0; 32 * 1024]).unwrap();
            }
            b.restart();
            assert_eq!(b.until(v), Did::None, "{n}");
        }
    }

    #[test]
    fn a_tile_cut_short_or_silent_or_refused_is_never_kept() {
        // Nothing, a layer's middle, and just past the first layer's end.
        for cut in [0, 100_000, 90_013] {
            let mut b = Bench::new(card());
            b.net.cut = Some(cut);
            assert_eq!(b.until(view(16)), Did::None, "{cut}");
            b.net.cut = None;
            assert_eq!(b.pass(None), Did::Nothing);
            assert!(matches!(b.until(view(16)), Did::Drawn(_)), "asked again");
        }
        let mut b = Bench::new(card());
        b.net.silent = true;
        assert_eq!(b.until(view(16)), Did::None);
        (b.net.silent, b.net.taken) = (false, true);
        b.pass(None);
        assert_eq!(b.until(view(16)), Did::None, "the connection never free");
        assert!(!b.net.open);
    }

    #[test]
    fn a_map_left_or_its_memory_taken_lets_the_answer_go() {
        let mut b = Bench::new(card());
        for _ in 0..6 {
            b.pass(Some(view(16)));
        }
        assert!(b.net.open && b.l.asking());
        b.pass(None);
        assert!(!b.net.open);
        for _ in 0..6 {
            b.pass(Some(view(14)));
        }
        assert!(b.net.open);
        b.l.forget(&mut b.net);
        b.room.fill(0xEE);
        assert!(!b.net.open);
        assert!(matches!(b.until(view(14)), Did::Drawn(_)));
    }

    #[test]
    fn nothing_is_written_under_the_stylus() {
        let mut b = Bench::new(card());
        b.busy = true;
        for _ in 0..400 {
            b.pass(Some(view(16)));
        }
        b.restart();
        (b.net.up, b.busy) = (false, false);
        assert_eq!(b.until(view(16)), Did::None, "no tile on the card");
    }

    #[test]
    fn an_area_is_kept_whole_over_a_restart_and_let_go() {
        let mut b = Bench::new(card());
        let v = view(15);
        assert_eq!(
            b.l.standing(v),
            Standing::Free(false),
            "the card not read yet"
        );
        assert!(matches!(b.until(v), Did::Drawn(_)));
        assert_eq!(b.l.standing(v), Standing::Free(true));
        assert_eq!(b.l.standing(view(11)), Standing::Free(false), "too wide");
        b.toggle(v);
        let Standing::Part(0, all) = b.l.standing(v) else {
            panic!("being kept")
        };
        // Part way, the X51v is switched off; then no network for a while.
        for _ in 0..60 {
            b.pass(None);
        }
        assert!(matches!(b.l.standing(v), Standing::Part(n, _) if n > 0 && n < all));
        b.restart();
        assert!(b.l.is_new() && !b.l.keeping(true, b.now));
        b.l.read_kept(Some((&mut b.c, b.start)));
        assert!(b.l.keeping(true, b.now) && !b.l.keeping(false, b.now));
        for _ in 0..5000 {
            b.pass(None);
        }
        assert_eq!(b.l.standing(v), Standing::Whole);
        assert!(!b.l.keeping(true, b.now));
        let mut once = b.net.asked.clone();
        once.retain(|u| u.ends_with(".pbf"));
        once.sort();
        let n = once.len();
        once.dedup();
        assert!(
            n - once.len() <= 1,
            "only what the restart cut off comes twice"
        );
        // Every zoom of it with no network.
        b.net.up = false;
        b.restart();
        for z in 11..=16 {
            assert!(matches!(b.until(view(z)), Did::Drawn(_)), "{z}");
        }
        // Let go: its tiles go, those looked at stay.
        b.toggle(v);
        assert_eq!(b.l.standing(v), Standing::Going);
        for _ in 0..200 {
            b.pass(None);
        }
        assert_eq!(b.l.standing(v), Standing::Free(true));
        b.restart();
        assert!(
            matches!(b.until(v), Did::Drawn(_)),
            "looked at before it was kept"
        );
    }

    /// What a real view's steps look at, the longest first of all:
    /// `RP_STREETS=<folder of z_x_y.pbf>` `RP_VIEW="zoom left top"`.
    #[test]
    #[ignore = "needs real tiles: RP_STREETS, RP_VIEW"]
    fn a_real_views_steps() {
        use rp_weather::streetmap::At;
        let env = |k: &str| std::env::var(k).expect("set");
        let v: Vec<i32> = env("RP_VIEW")
            .split(' ')
            .map(|n| n.parse().unwrap())
            .collect();
        let view = View {
            zoom: v[0] as u8,
            left: v[1],
            top: v[2],
        };
        let z = At::tiles_of(view.zoom);
        let tiles: std::collections::HashMap<_, _> = view
            .tiles()
            .filter_map(|(x, y, _)| {
                let f = std::fs::read(std::format!("{}/{z}_{x}_{y}.pbf", env("RP_STREETS")));
                Some(((x, y), f.ok()?))
            })
            .collect();
        let mut layers = std::vec![0u8; rp_weather::maplayers::BYTES];
        let mut strip = std::vec![0; rp_shell::street_view::STRIP];
        let mut d = Drawing::IDLE;
        d.start(view);
        let (mut steps, mut points, mut most, mut slowest) = (0, 0u64, 0, 0);
        loop {
            let t0 = std::time::Instant::now();
            let done = d.step(
                |x, y| tiles.get(&(x, y)).map(Vec::as_slice),
                &crate::fonts::LABEL,
                &mut layers,
                &mut strip,
            );
            slowest = slowest.max(t0.elapsed().as_micros());
            steps += 1;
            points += u64::from(d.looked_at);
            most = most.max(d.looked_at);
            if let Some(names) = done {
                std::println!(
                    "zoom {}: {} tiles, {steps} steps, {points} points, {most} the most in one ({slowest} us here), {names} names",
                    view.zoom,
                    tiles.len()
                );
                return;
            }
        }
    }
}
