//! The music's play queue (R756): what plays next, kept by the OS so a
//! song goes on to the next while the Music app is closed, the next as
//! the app ordered it (its Songs by title, an album by track, an artist's
//! albums), with shuffle and repeat.
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Media Player Mobile and the iPod** shuffle by a plain random
//!   order, so three songs by one artist can come in a row (the complaint
//!   that made Spotify change its shuffle in 2014). **Ours spreads each
//!   artist's songs over the queue**: each artist's songs are laid at even
//!   steps across it from a random start, each nudged a little, and the
//!   queue sorted by those places, so an artist comes back only as often as
//!   their share of the library says; still a random order, never a pattern.
//! - Shuffle turned off goes back to the order the app gave, on from the
//!   song playing (the iPod's way, which WMP Mobile lost: it restarted the
//!   list).
//! - Back within the first three seconds goes to the song before; later,
//!   to this song's start (every player since the CD's).
//! - Host-tested; no allocation; about 1 KB.

/// Songs a queue holds: the card's list at most
/// ([`crate::cardfiles::LIST_MAX`]).
pub const MAX: usize = crate::cardfiles::LIST_MAX;

/// What happens at the queue's end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repeat {
    /// The queue plays once.
    Off,
    /// The queue begins again (a shuffled one shuffled anew).
    All,
    /// The song plays again.
    One,
}

/// The play queue.
#[derive(Clone)]
pub struct Queue {
    /// The songs in the order the app gave, with each one's artist (any
    /// number the app gives a song's artist; songs of one share it).
    given: [u8; MAX],
    artist: [u8; MAX],
    /// The order playing (the given one, or shuffled).
    order: [u8; MAX],
    len: usize,
    at: usize,
    shuffle: bool,
    repeat: Repeat,
    seed: u32,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            given: [0; MAX],
            artist: [0; MAX],
            order: [0; MAX],
            len: 0,
            at: 0,
            shuffle: false,
            repeat: Repeat::Off,
            seed: 0x6D2B_79F5,
        }
    }

    /// The queue the app gave: `songs` as (song, artist) pairs, in its
    /// order, playing from `start` (a song of them; their first if it
    /// isn't one). Shuffled from there when shuffle is on, `start` first.
    pub fn set(&mut self, songs: &[[u8; 2]], start: u8, seed: u32) {
        self.len = songs.len().min(MAX);
        for (k, s) in songs.iter().take(self.len).enumerate() {
            (self.given[k], self.artist[k]) = (s[0], s[1]);
        }
        self.order[..self.len].copy_from_slice(&self.given[..self.len]);
        self.at = self.order[..self.len]
            .iter()
            .position(|&n| n == start)
            .unwrap_or(0);
        self.seed |= 1;
        self.seed ^= seed;
        if self.shuffle {
            self.shuffled();
        }
    }

    /// The song playing, if the queue has one.
    #[must_use]
    pub fn current(&self) -> Option<u8> {
        (self.at < self.len).then(|| self.order[self.at])
    }

    /// On to song `n` where the queue has it (`false`: it hasn't).
    pub fn go_to(&mut self, n: u8) -> bool {
        match self.order[..self.len].iter().position(|&k| k == n) {
            Some(i) => {
                self.at = i;
                true
            }
            None => false,
        }
    }

    /// The songs in play order and the place of the one playing.
    #[must_use]
    pub fn order(&self) -> (&[u8], usize) {
        (&self.order[..self.len], self.at)
    }

    /// Shuffle and repeat as they are.
    #[must_use]
    pub const fn modes(&self) -> (bool, Repeat) {
        (self.shuffle, self.repeat)
    }

    /// Whether a song follows this one at its end ([`Self::next`] with
    /// `ended` would give one): R763's gapless hands over only then.
    #[must_use]
    pub fn has_next(&self) -> bool {
        self.len > 0 && (self.repeat != Repeat::Off || self.at + 1 < self.len)
    }

    /// The song after this one: at a song's end (`ended`) Repeat One plays
    /// it again; the queue's end begins it again under Repeat All (a
    /// shuffled one in a new order) and is the end under Off.
    pub fn next(&mut self, ended: bool) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        if ended && self.repeat == Repeat::One {
            return self.current();
        }
        if self.at + 1 < self.len {
            self.at += 1;
        } else if self.repeat == Repeat::Off {
            self.at = self.len;
            return None;
        } else {
            self.at = 0;
            if self.shuffle {
                let last = self.order[self.len - 1];
                self.shuffled();
                // the song just heard never first again
                if self.len > 1 && self.order[0] == last {
                    self.order.swap(0, self.len - 1);
                }
            }
        }
        self.current()
    }

    /// The song before this one (the first song itself at the queue's
    /// start, unless Repeat All goes round).
    pub fn back(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        if self.at > 0 {
            self.at = (self.at - 1).min(self.len - 1);
        } else if self.repeat == Repeat::All {
            self.at = self.len - 1;
        }
        self.current()
    }

    /// Shuffle on or off. On, the songs after this one are spread by
    /// artist in a random order, this one first; off, the given order on
    /// from this one.
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.shuffled();
        } else if let Some(now) = self.current() {
            self.order[..self.len].copy_from_slice(&self.given[..self.len]);
            self.at = self.order[..self.len]
                .iter()
                .position(|&n| n == now)
                .unwrap_or(0);
        } else {
            self.order[..self.len].copy_from_slice(&self.given[..self.len]);
        }
    }

    /// Song `n` (by `artist`) to play after this one (Windows Media
    /// Player's Queue Up put it last; today's players offer both, Play
    /// next and Add to queue, R763). Moved there if the queue has it
    /// (never the one playing); the queue of one if empty. In the given
    /// order too, after the one playing, so shuffle off keeps it next.
    pub fn play_next(&mut self, n: u8, artist: u8) {
        if self.current() == Some(n) {
            return;
        }
        if self.len == 0 || self.at >= self.len {
            self.set(&[[n, artist]], n, 0);
            return;
        }
        self.remove(n);
        if self.len >= MAX {
            return;
        }
        let now = self.order[self.at];
        Self::insert(&mut self.order, self.len, self.at + 1, n);
        let g = self.given[..self.len]
            .iter()
            .position(|&k| k == now)
            .map_or(self.len, |i| i + 1);
        Self::insert(&mut self.given, self.len, g, n);
        Self::insert(&mut self.artist, self.len, g, artist);
        self.len += 1;
    }

    /// Song `n` (by `artist`) at the queue's end, unless it holds it (Add
    /// to queue); the queue of one if empty (nothing starts: the caller
    /// starts a song only on Play).
    pub fn add(&mut self, n: u8, artist: u8) {
        if self.order[..self.len].contains(&n) {
            return;
        }
        if self.len == 0 {
            self.set(&[[n, artist]], n, 0);
            return;
        }
        if self.len >= MAX {
            return;
        }
        self.order[self.len] = n;
        self.given[self.len] = n;
        self.artist[self.len] = artist;
        self.len += 1;
    }

    /// Song `n` out of the queue (Remove from queue), never the one
    /// playing: whether it was there.
    pub fn remove(&mut self, n: u8) -> bool {
        let Some(i) = self.order[..self.len].iter().position(|&k| k == n) else {
            return false;
        };
        if i == self.at && self.at < self.len {
            return false;
        }
        self.order.copy_within(i + 1..self.len, i);
        if i < self.at {
            self.at -= 1;
        }
        if let Some(g) = self.given[..self.len].iter().position(|&k| k == n) {
            self.given.copy_within(g + 1..self.len, g);
            self.artist.copy_within(g + 1..self.len, g);
        }
        self.len -= 1;
        true
    }

    /// Song `n` one place earlier (`up`) or later in the order playing
    /// (Windows Media Player's Move Up and Move Down), never past the one
    /// playing nor moving it; the given order swapped alike, so shuffle
    /// turned off keeps the move. Whether it moved.
    pub fn shift(&mut self, n: u8, up: bool) -> bool {
        let Some(i) = self.order[..self.len].iter().position(|&k| k == n) else {
            return false;
        };
        let j = if up {
            i.checked_sub(1)
        } else {
            Some(i + 1).filter(|&j| j < self.len)
        };
        let Some(j) = j else { return false };
        if i == self.at || j == self.at {
            return false;
        }
        let other = self.order[j];
        self.order.swap(i, j);
        let g = |k: u8| self.given[..self.len].iter().position(|&x| x == k);
        if let (Some(a), Some(b)) = (g(n), g(other)) {
            self.given.swap(a, b);
            self.artist.swap(a, b);
        }
        true
    }

    /// Song `n` gone from the card (R763's delete): out of the queue, and
    /// every later song's number one less (the card's list renumbered).
    pub fn forget(&mut self, n: u8) {
        if let Some(i) = self.order[..self.len].iter().position(|&k| k == n) {
            self.order.copy_within(i + 1..self.len, i);
            if i < self.at || (i == self.at && self.at + 1 >= self.len && self.at > 0) {
                self.at -= 1;
            }
            if let Some(g) = self.given[..self.len].iter().position(|&k| k == n) {
                self.given.copy_within(g + 1..self.len, g);
                self.artist.copy_within(g + 1..self.len, g);
            }
            self.len -= 1;
        }
        for k in self.order[..self.len]
            .iter_mut()
            .chain(self.given[..self.len].iter_mut())
        {
            if *k > n {
                *k -= 1;
            }
        }
    }

    /// Every song but the one playing out of the queue (Clear queue).
    pub fn clear_rest(&mut self) {
        match self.current() {
            Some(now) => {
                let a = self.given[..self.len]
                    .iter()
                    .position(|&k| k == now)
                    .map_or(0, |g| self.artist[g]);
                (self.order[0], self.given[0], self.artist[0]) = (now, now, a);
                (self.len, self.at) = (1, 0);
            }
            None => (self.len, self.at) = (0, 0),
        }
    }

    fn insert(a: &mut [u8; MAX], len: usize, at: usize, v: u8) {
        let at = at.min(len);
        a.copy_within(at..len, at + 1);
        a[at] = v;
    }

    /// Repeat's next mode, as the key steps it: Off, All, One.
    pub fn set_repeat(&mut self, r: Repeat) {
        self.repeat = r;
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }

    /// The order shuffled with each artist's songs spread across it, the
    /// one playing (if any) first. Each song gets a place in 0..1 (in
    /// 1/65536ths): its artist's k-th song of n at (k + offset) / n, the
    /// offset one random start per artist, plus a nudge under a tenth of
    /// the step; the songs sorted by place (an insertion sort: 250 songs,
    /// once a shuffle).
    fn shuffled(&mut self) {
        let now = self.current();
        let mut place = [0u32; MAX];
        let mut songs = [0u8; MAX];
        let mut arts = [0u8; MAX];
        let mut n = 0;
        // every song but the one playing (its first time, if given twice)
        let mut left_out = now.is_none();
        for k in 0..self.len {
            if !left_out && Some(self.given[k]) == now {
                left_out = true;
                continue;
            }
            songs[n] = self.given[k];
            arts[n] = self.artist[k];
            n += 1;
        }
        // each artist's songs: their count, a random start, and a random
        // order among themselves
        let mut done = [false; MAX];
        for i in 0..n {
            if done[i] {
                continue;
            }
            let a = arts[i];
            let count = arts[..n].iter().filter(|&&x| x == a).count() as u32;
            let step = 65_536 / count;
            let start = self.rand() % step;
            // the artist's songs dealt in a random order
            let mut mine = [0usize; MAX];
            let mut m = 0;
            for (j, &x) in arts.iter().enumerate().take(n).skip(i) {
                if x == a {
                    mine[m] = j;
                    m += 1;
                }
            }
            for j in (1..m).rev() {
                let r = (self.rand() as usize) % (j + 1);
                mine.swap(j, r);
            }
            for (k, &j) in mine[..m].iter().enumerate() {
                let nudge = self.rand() % (step / 10 + 1);
                place[j] = start + k as u32 * step + nudge;
                done[j] = true;
            }
        }
        // sorted by place
        for i in 1..n {
            let (p, s) = (place[i], songs[i]);
            let mut j = i;
            while j > 0 && place[j - 1] > p {
                place[j] = place[j - 1];
                songs[j] = songs[j - 1];
                j -= 1;
            }
            place[j] = p;
            songs[j] = s;
        }
        let mut k = 0;
        if let Some(c) = now {
            self.order[0] = c;
            k = 1;
        }
        self.order[k..k + n].copy_from_slice(&songs[..n]);
        self.len = k + n;
        self.at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R763: Play next puts a song after the one playing (moved if the
    /// queue had it), Add to queue at its end once; shuffle off keeps the
    /// played-next song next.
    #[test]
    fn play_next_and_add_to_queue_place_the_song() {
        let mut q = Queue::new();
        q.set(&songs(5, 3), 1, 7);
        q.play_next(4, 1);
        assert_eq!(q.order(), (&[0, 1, 4, 2, 3][..], 1));
        q.add(9, 0);
        q.add(9, 0);
        assert_eq!(q.order().0, &[0, 1, 4, 2, 3, 9]);
        q.play_next(1, 1);
        assert_eq!(q.order().0, &[0, 1, 4, 2, 3, 9], "the one playing stays");
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert_eq!(q.order(), (&[0, 1, 4, 2, 3, 9][..], 1));
        assert_eq!(q.next(false), Some(4));
        // an empty queue: the song is the queue
        let mut e = Queue::new();
        e.add(3, 0);
        assert_eq!(e.order(), (&[3][..], 0));
        let mut e = Queue::new();
        e.play_next(6, 0);
        assert_eq!(e.current(), Some(6));
    }

    /// R763: Remove from queue takes a song out (never the one playing),
    /// the place kept; Clear queue leaves only the one playing.
    #[test]
    fn remove_and_clear_keep_the_song_playing() {
        let mut q = Queue::new();
        q.set(&songs(5, 3), 2, 7);
        assert!(q.remove(0));
        assert_eq!(q.order(), (&[1, 2, 3, 4][..], 1));
        assert!(!q.remove(2), "the one playing stays");
        assert!(!q.remove(8));
        assert!(q.remove(4));
        assert_eq!(q.next(false), Some(3));
        q.clear_rest();
        assert_eq!(q.order(), (&[3][..], 0));
        assert_eq!(q.next(false), None);
    }
    extern crate std;
    use std::vec::Vec;

    fn songs(n: u8, artists: u8) -> Vec<[u8; 2]> {
        (0..n).map(|k| [k, k % artists]).collect()
    }

    #[test]
    fn the_queue_plays_in_the_app_s_order_and_ends() {
        let mut q = Queue::new();
        q.set(&songs(4, 2), 1, 7);
        assert_eq!(q.current(), Some(1));
        assert_eq!(q.next(true), Some(2));
        assert_eq!(q.next(true), Some(3));
        assert_eq!(q.next(true), None);
        assert_eq!(q.current(), None);
        assert!(q.go_to(0) && q.current() == Some(0));
        assert!(!q.go_to(9));
        assert!(q.go_to(3));
        assert_eq!(q.next(true), None);
        // back from the end: the last song
        assert_eq!(q.back(), Some(3));
    }

    #[test]
    fn repeat_one_plays_the_song_again_and_all_goes_round() {
        let mut q = Queue::new();
        q.set(&songs(3, 1), 2, 7);
        q.set_repeat(Repeat::One);
        assert_eq!(q.next(true), Some(2));
        // the Next key still moves on under Repeat One
        q.set_repeat(Repeat::All);
        assert_eq!(q.next(true), Some(0));
        assert_eq!(q.back(), Some(2));
    }

    #[test]
    fn shuffle_keeps_the_song_first_and_every_song_once() {
        let mut q = Queue::new();
        q.set(&songs(50, 5), 17, 99);
        q.set_shuffle(true);
        let (order, at) = q.order();
        assert_eq!((order[0], at), (17, 0));
        let mut seen: Vec<u8> = order.to_vec();
        seen.sort_unstable();
        assert_eq!(seen, (0..50).collect::<Vec<_>>());
        assert_ne!(order, (0..50).collect::<Vec<_>>().as_slice());
        // off: the given order, on from the song playing
        q.next(false);
        let now = q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(now));
        assert_eq!(q.order().1, usize::from(now));
    }

    /// The shuffle spreads an artist: with ten artists of five songs, no
    /// artist plays twice running, over many shuffles (a plain random
    /// order does so in most shuffles of 50: ~99%).
    #[test]
    fn shuffle_spreads_each_artist() {
        let mut runs = 0;
        for seed in 0..200 {
            let mut q = Queue::new();
            let s = songs(50, 10);
            q.set(&s, 0, seed);
            q.set_shuffle(true);
            let (order, _) = q.order();
            runs += order.windows(2).filter(|w| w[0] % 10 == w[1] % 10).count();
        }
        // a plain shuffle averages ~4.9 such pairs in 50; ours far fewer
        assert!(runs < 200, "{runs} back-to-back pairs in 200 shuffles");
    }

    #[test]
    fn repeat_all_reshuffles_and_never_repeats_the_last_song_first() {
        let mut q = Queue::new();
        q.set(&songs(6, 3), 0, 5);
        q.set_shuffle(true);
        q.set_repeat(Repeat::All);
        for _ in 0..5 {
            q.next(true);
        }
        let last = q.current().unwrap();
        let first = q.next(true).unwrap();
        assert_ne!(first, last);
        let mut seen = q.order().0.to_vec();
        seen.sort_unstable();
        assert_eq!(seen, (0..6).collect::<Vec<_>>());
    }

    /// R763: Move Up and Move Down: a song one place either way, never
    /// past the song playing nor moving it; shuffle off keeps the move.
    #[test]
    fn a_song_moves_up_and_down_but_never_past_the_one_playing() {
        let mut q = Queue::new();
        q.set(&songs(5, 5), 1, 0);
        assert_eq!(q.order(), (&[0, 1, 2, 3, 4][..], 1));
        assert!(q.shift(3, true));
        assert_eq!(q.order().0, &[0, 1, 3, 2, 4]);
        assert!(!q.shift(3, true), "not past the one playing");
        assert!(!q.shift(1, false), "the one playing stays");
        assert!(q.shift(2, false));
        assert_eq!(q.order().0, &[0, 1, 3, 4, 2]);
        assert!(!q.shift(2, false), "the last stays last");
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert_eq!(&q.order().0[2..], &[3, 4, 2], "the given order moved too");
    }

    /// R763: a song deleted from the card leaves the queue, and the later
    /// songs' numbers follow the card's list down by one.
    #[test]
    fn a_deleted_song_leaves_and_the_later_numbers_shift() {
        let mut q = Queue::new();
        q.set(&songs(5, 5), 3, 0);
        q.forget(1);
        assert_eq!(
            q.order(),
            (&[0, 1, 2, 3][..], 2),
            "song 3 now 2, still playing"
        );
        assert_eq!(q.current(), Some(2));
        q.forget(9);
        assert_eq!(q.order().0, &[0, 1, 2, 3]);
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert_eq!(q.order().0, &[0, 1, 2, 3], "the given order renumbered too");
    }

    /// R763's gapless: a following song is known exactly when `next` at a
    /// song's end gives one.
    #[test]
    fn has_next_agrees_with_next() {
        for repeat in [Repeat::Off, Repeat::All, Repeat::One] {
            let mut q = Queue::new();
            assert!(!q.has_next());
            q.set(&songs(3, 3), 0, 0);
            q.set_repeat(repeat);
            for _ in 0..5 {
                let said = q.has_next();
                let got = q.next(true);
                assert_eq!(said, got.is_some(), "{repeat:?}");
                if got.is_none() {
                    break;
                }
            }
        }
    }
}
