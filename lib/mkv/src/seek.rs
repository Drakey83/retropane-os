//! Places by time: by the index where it lies, or by a guess where in the
//! file a time would be, made better by each cluster met.

use super::{
    CLUSTER, Limited, Mkv, Part, Parts, Source, TIMESTAMP, Walk, be, empty, number, peek, share,
    sync,
};

/// How far back a key picture is looked for first (bytes).
const SHORT: u64 = 1 << 18;
/// A place in the index, the most bytes one takes, and the most looked
/// through for one.
const POINT: u8 = 0xBB;
const LONG: usize = 64;
const WIDE: u64 = 1 << 14;
/// A cluster is looked for in so many bytes: few are longer.
const NEAR: u64 = 1 << 21;
/// Guesses, clusters passed by their sizes after them, and how close (us) a
/// guess has to come first.
const GUESSES: u32 = 12;
const HOPS: usize = 64;
const CLOSE: i64 = 30_000_000;
/// An index whose last place is this long (us) before the time is not whole.
const STALE: i64 = 20_000_000;

/// A cluster: its time (us and ticks), its insides, and its end if it says.
pub(super) struct Cluster {
    pub time: i64,
    ticks: u64,
    body: u64,
    end: Option<u64>,
}

impl Mkv {
    /// The last frame of `track` that needs none before it and is up at
    /// `time` (microseconds) or before, else the first there is: a walk that
    /// tells it first, and its time. A whole index is believed to name every
    /// such frame. None: none was found in a second's reading or so.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn key(&self, file: &mut dyn Source, track: u64, time: i64) -> Option<(Walk, i64)> {
        let file = &mut Limited::new(file);
        if let Some(key) = self.indexed(file, track, time) {
            return Some(key);
        }
        let mut from = self.find(file, time);
        let (mut end, mut span) = (u64::MAX, SHORT);
        loop {
            if let Some(key) = self.key_in(file, track, time, from, end) {
                return Some(key);
            }
            if from <= self.first {
                break;
            }
            // None there: from further back, twice as far with every try.
            end = from;
            from = loop {
                let back = end.saturating_sub(span).max(self.first);
                span *= 2;
                if back == self.first {
                    break back;
                }
                if let Some(at) = next_cluster(file, back, end) {
                    break at;
                }
            };
        }
        // Before the first there is: that one.
        let mut walk = self.walk();
        loop {
            let before = walk;
            let p = walk.next(self, file)?;
            if let Some(at) = p.time.filter(|_| p.track == track && p.key) {
                return Some((before, at));
            }
        }
    }

    /// [`Self::key`] among the clusters from `from` to `end`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn key_in(
        &self,
        file: &mut dyn Source,
        track: u64,
        time: i64,
        from: u64,
        end: u64,
    ) -> Option<(Walk, i64)> {
        let (mut walk, mut found) = (Walk::at(from), None);
        loop {
            let before = walk;
            let Some(p) = walk.next(self, file).filter(|p| p.at < end) else {
                return found;
            };
            if let Some(at) = p.time.filter(|_| p.track == track) {
                // (whatever comes after a picture in the file and needs none
                // before it is shown after it)
                if at > time {
                    return found;
                }
                if p.key {
                    found = Some((before, at));
                }
            }
        }
    }

    /// The film's length in microseconds by its last frames; 0: not found.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub(super) fn measure(&self, file: &mut dyn Source) -> i64 {
        let file = &mut Limited::new(file);
        let (size, mut span) = (file.size(), SHORT);
        loop {
            let from = size.saturating_sub(span).max(self.first);
            let mut last = None;
            if let Some(at) = next_cluster(file, from, size) {
                let mut walk = Walk::at(at);
                while let Some(p) = walk.next(self, file) {
                    last = last.max(p.time.map(|t| t + (self.each(p.track) / 1000) as i64));
                }
            }
            if last.is_some() || from <= self.first {
                return last.unwrap_or(0);
            }
            span *= 4;
        }
    }

    /// The cluster at `at`, if there is one.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub(super) fn cluster(&self, file: &mut dyn Source, at: u64) -> Option<Cluster> {
        let mut b = [0; 12];
        let n = peek(file, at, &mut b)?;
        let p = Part::parse(&b[..n], at).filter(|p| p.id == CLUSTER)?;
        let size = file.size();
        let mut parts = Parts::of(p.body, p.end(size).unwrap_or(size));
        // (its first, but for a check sum or a place)
        for _ in 0..4 {
            let (id, at, n) = parts.next(file)?;
            if id == TIMESTAMP {
                let ticks = number(file, at, n)?;
                return Some(Cluster {
                    time: self.time(i64::try_from(ticks).ok()?),
                    ticks,
                    body: p.body,
                    end: p.end(size),
                });
            }
        }
        None
    }

    /// The last cluster that starts at `time` or before, or one a little
    /// before it: without an index.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn find(&self, file: &mut dyn Source, time: i64) -> u64 {
        // Where the place is after, and before; their times.
        let (mut low, mut high) = ((self.first, 0), (file.size(), self.length));
        for n in 0..GUESSES {
            let wide = high.0.saturating_sub(low.0);
            if wide <= SHORT || time - low.1 <= CLOSE {
                break;
            }
            // Films are uneven: every third is the middle. The others aim a
            // little early, for a cluster has to begin after the guess.
            let guess = low.0
                + if n % 3 == 2 || high.1 <= low.1 {
                    wide / 2
                } else {
                    share(wide, time - low.1 - CLOSE / 3, high.1 - low.1)
                };
            let met = next_cluster(file, guess, high.0);
            let met = met.and_then(|at| Some((at, self.cluster(file, at)?.time)));
            match met {
                Some((at, t)) if t <= time => low = (at, t),
                Some((_, t)) => high = (guess, t),
                None => high = (guess, 0),
            }
        }
        for _ in 0..HOPS {
            let end = self.cluster(file, low.0).and_then(|c| c.end);
            match end.and_then(|end| Some((end, self.cluster(file, end)?.time))) {
                Some((end, t)) if t <= time => low = (end, t),
                _ => break,
            }
        }
        low.0
    }

    /// The frame the index names for `time`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub(super) fn indexed(
        &self,
        file: &mut dyn Source,
        track: u64,
        time: i64,
    ) -> Option<(Walk, i64)> {
        let (mut low, end) = self.cues?;
        let (mut high, mut best) = (end, None);
        // Every place that starts before `low` is at `time` or before, every
        // one from `high` on after it.
        while low < high {
            let middle = low + (high - low) / 2;
            match point(file, middle, high, end) {
                Some((at, next, ticks)) if self.time(ticks) <= time => {
                    (best, low) = (Some((at, next, self.time(ticks))), next);
                }
                _ => high = middle,
            }
        }
        let (at, next, aim) = best.filter(|b| time.saturating_sub(b.2) < STALE)?;
        let (mut parts, mut place, mut inside) = (Parts::of(at, next), None, None);
        while let Some((id, at, n)) = parts.next(file) {
            if id != 0xB7 || place.is_some() {
                continue;
            }
            let (mut inner, mut own) = (Parts::of(at, at + n), false);
            while let Some((id, at, n)) = inner.next(file) {
                match id {
                    0xF7 => own = number(file, at, n)? == track,
                    0xF1 => place = number(file, at, n),
                    0xF0 => inside = number(file, at, n),
                    _ => {}
                }
            }
            if !own {
                (place, inside) = (None, None);
            }
        }
        // (one that names no cluster, or one after the time, is wrong)
        let place = place?.checked_add(self.base)?;
        let c = self.cluster(file, place).filter(|c| c.time <= aim)?;
        if self.pictures.is_none_or(|p| p.number != track) {
            // (a sound can start at every frame: an index names a few)
            return self.key_in(file, track, time, place, u64::MAX);
        }
        if let Some(at) = inside.and_then(|n| c.body.checked_add(n)) {
            // The very block: it has to be what it is said to be.
            let walk = Walk {
                at,
                ticks: Some(c.ticks),
                end: c.end.unwrap_or(u64::MAX),
                ..Walk::at(at)
            };
            let met = { walk }.next(self, file);
            if met.is_some_and(|p| p.track == track && p.key && p.time == Some(aim)) {
                return Some((walk, aim));
            }
        }
        self.key_in(file, track, aim, place, u64::MAX)
    }
}

/// The first place of an index that starts in `from..high`: its insides, its
/// end and its time in ticks. `end`: the index's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn point(file: &mut dyn Source, from: u64, high: u64, end: u64) -> Option<(u64, u64, i64)> {
    let mut at = from;
    while at < high && at - from < WIDE {
        let mut b = [0; 2 * LONG];
        let n = peek(file, at, &mut b)?;
        for k in 0..n.min(LONG).min((high - at) as usize) {
            // It holds its time first, and another or the end follows it.
            if b[k] == POINT
                && let Some(found) = whole(file, &b[k..n], at + k as u64, end)
            {
                return Some(found);
            }
        }
        at += LONG as u64;
    }
    None
}

/// The place whose first bytes are `b`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn whole(file: &mut dyn Source, b: &[u8], at: u64, end: u64) -> Option<(u64, u64, i64)> {
    let p = Part::parse(b, at)?;
    let next = p.end(end)?;
    let inside = b.get((p.body - at) as usize..)?;
    let time = Part::parse(inside, p.body).filter(|t| t.id == 0xB3)?;
    let from = (time.body - p.body) as usize;
    let long = time.size.filter(|&n| n <= 8)? as usize;
    let ticks = inside.get(from..from + long)?;
    let mut after = [0];
    let follows = next == end || file.read(next, &mut after) && [POINT, 0xEC].contains(&after[0]);
    follows.then_some(())?;
    Some((p.body, next, i64::try_from(be(ticks)).ok()?))
}

/// The first cluster that starts in `from..end`, if it is not far off.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub(super) fn next_cluster(file: &mut dyn Source, from: u64, end: u64) -> Option<u64> {
    if empty(file, from) {
        return None;
    }
    let mut at = from;
    while at < end && at - from < NEAR {
        let (found, next) = sync(file, at)?;
        if found {
            return (next < end).then_some(next);
        }
        at = next;
    }
    None
}
