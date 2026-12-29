//! The finder and what it keeps, on FAT and exFAT card images.

use super::*;
use rp_hal_api::BlockError;

struct Card {
    data: Vec<u8>,
    writes: usize,
    reads: usize,
}

impl BlockDevice for Card {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        self.reads += 1;
        let o = lba as usize * 512;
        let from = self.data.get(o..o + buf.len());
        buf.copy_from_slice(from.ok_or(BlockError::OutOfRange)?);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        self.writes = self.writes.checked_sub(1).ok_or(BlockError::OutOfRange)?;
        let o = lba as usize * 512;
        let to = self.data.get_mut(o..o + buf.len());
        to.ok_or(BlockError::OutOfRange)?.copy_from_slice(buf);
        Ok(())
    }
}

fn card(files: &[(&str, usize)]) -> (Card, u32) {
    let data = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (64 << 20) / 512,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let start = u32::from_le_bytes([data[454], data[455], data[456], data[457]]);
    let mut card = Card {
        data,
        writes: usize::MAX,
        reads: 0,
    };
    let mut scratch = vec![0; 32 * 1024];
    for &(path, len) in files {
        let mut vol = AnyVolume::mount(&mut card, start).unwrap();
        let st = vol.stage(path, len, &mut scratch).unwrap();
        vol.commit(path, st, &mut scratch).unwrap();
    }
    (card, start)
}

fn films() -> &'static mut Films {
    Films::make(Box::leak(Box::new_uninit()))
}

fn walked(cards: &mut [(Card, u32)]) -> &'static mut Films {
    let f = films();
    for k in 0..cards.len() {
        f.search(k as u8);
    }
    while let Some(k) = f.walks() {
        let (c, start) = &mut cards[usize::from(k)];
        f.step(c, *start);
    }
    f
}

/// Three films of one card, found, nothing known of them.
pub(crate) fn three_films() -> &'static mut Films {
    let names = [("a.avi", 900), ("b.mp4", 901), ("c.avi", 902)];
    let f = walked(&mut [card(&names)]);
    let mut c = card(&names);
    f.recall(&mut c.0, c.1);
    f
}

impl Films {
    /// What is known of film `n`, put as it is.
    pub(crate) fn know(&mut self, n: usize, known: Known) {
        self.films[n].known = known;
    }
}

fn names(f: &Films) -> Vec<String> {
    (0..f.len())
        .map(|r| String::from_utf8(f.name(f.row(r).unwrap()).to_vec()).unwrap())
        .collect()
}

const PLAYS: Known = Known::Plays(About {
    size: (480, 272),
    each: 33_366,
    length: 760_000,
    place: 0,
    tint: 0,
    seen: 0,
});

fn picture_of(seed: u8) -> Vec<u8> {
    (0..ROOM)
        .map(|k| (k as u8).wrapping_mul(7) ^ seed)
        .collect()
}

#[test]
fn films_are_found_wherever_they_lie_on_both_cards() {
    let sd = card(&[
        ("zebra.AVI", 900),
        ("Movies/2005/Trip/Harbor at Dusk.mp4", 1000),
        ("Movies/notes.txt", 10),
        ("Movies/.hidden.avi", 10),
        ("DCIM/100MEDIA/clip.3gp", 700),
        ("RPSYS/system.avi", 50),
        ("ports/game/intro.avi", 50),
        ("rp-wmdrivers/clip.wmv", 50),
        ("$RECYCLE.BIN/gone.avi", 50),
        ("Holiday.wmv", 600),
    ]);
    let cf = card(&[("Videos/aurora.mkv", 800)]);
    let f = walked(&mut [sd, cf]);
    assert_eq!(
        names(f),
        [
            "aurora.mkv",
            "clip.3gp",
            "Harbor at Dusk.mp4",
            "Holiday.wmv",
            "zebra.AVI"
        ]
    );
    let n = f.row(0).unwrap();
    assert_eq!(f.place(n).unwrap(), (1, &b"Videos/aurora.mkv"[..], 800));
    let n = f.row(2).unwrap();
    assert_eq!(
        f.place(n).unwrap(),
        (0, &b"Movies/2005/Trip/Harbor at Dusk.mp4"[..], 1000)
    );
}

#[test]
fn what_is_learned_is_kept_for_good_refusals_too() {
    let mut cards = [card(&[("a.avi", 900), ("b/b.avi", 900), ("c.avi", 900)])];
    let f = walked(&mut cards);
    assert!(f.forgetful() && f.unknown().is_none(), "the card first");
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    let mut out = vec![0; ROOM];
    for (k, known) in [(0, PLAYS), (1, Known::No(Why::Coding(*b"H264")))] {
        let n = f.unknown().unwrap();
        assert_eq!(Some(n), f.row(k));
        f.keep(c, *start, n, known, &picture_of(k as u8)).unwrap();
    }
    f.left(c, *start, f.row(0).unwrap(), 292_000).unwrap();
    // Started again.
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    let reads = c.reads;
    f.recall(c, *start);
    assert!(c.reads - reads < 40, "one look: {}", c.reads - reads);
    let a = f.row(0).unwrap();
    assert!(matches!(f.known(a), Known::Plays(a) if a.place == 292_000 && a.size == (480, 272)));
    assert_eq!(f.picture(c, *start, a, &mut out), Ok(PICTURE_BYTES));
    assert_eq!(out, picture_of(0));
    let b = f.row(1).unwrap();
    assert_eq!(f.known(b), Known::No(Why::Coding(*b"H264")));
    assert!(!f.has_picture(b) && f.picture(c, *start, b, &mut out).is_err());
    assert_eq!(f.unknown(), f.row(2), "only the one never seen");
    // Refused by another player (kit 20's list on kit 21): looked at
    // again; what plays keeps its picture and its place.
    let (c, start) = &mut cards[0];
    let at = find(c, *start).unwrap() as usize * 512 + LIST as usize * 512;
    let list = &mut c.data[at..at + LISTS as usize * 512];
    for e in list.as_chunks_mut::<ENTRY>().0 {
        if get32(e, 8) != 0 {
            put32(e, 16, 0);
        }
    }
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    assert_eq!(f.unknown(), f.row(1), "tried again");
    let a = f.row(0).unwrap();
    assert!(matches!(f.known(a), Known::Plays(a) if a.place == 292_000));
    assert_eq!(f.picture(c, *start, a, &mut out), Ok(PICTURE_BYTES));
    // The same name with other bytes in it is another film.
    let mut cards = [card(&[("a.avi", 901)])];
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    assert_eq!(f.known(0), Known::NotYet);
}

#[test]
fn a_film_an_older_kit_refused_is_asked_again() {
    let no = Known::No(Why::Kind).write(7);
    assert_eq!(Known::read(&no), Known::No(Why::Kind));
    // (as kit 20 wrote it)
    let mut old = no;
    old[16..20].fill(0);
    assert_eq!(Known::read(&old), Known::NotYet);
    // One that plays is kept, its place too.
    assert_eq!(Known::read(&PLAYS.write(7)), PLAYS);
}

#[test]
fn power_lost_at_any_write_leaves_no_half_film() {
    for writes in 0..60 {
        let mut cards = [card(&[("a.avi", 900)])];
        let f = walked(&mut cards);
        let (c, start) = &mut cards[0];
        f.recall(c, *start);
        c.writes = writes;
        let kept = f.keep(c, *start, 0, PLAYS, &picture_of(3));
        c.writes = usize::MAX;
        let f = walked(&mut cards);
        let (c, start) = &mut cards[0];
        f.recall(c, *start);
        let plays = matches!(f.known(0), Known::Plays(a) if a.tint > 0);
        assert_eq!(plays, kept.is_ok(), "{writes} writes");
        if kept.is_ok() {
            let mut out = vec![0; ROOM];
            f.picture(c, *start, 0, &mut out).unwrap();
            assert_eq!(out, picture_of(3));
            return;
        }
        f.keep(c, *start, 0, PLAYS, &picture_of(4)).unwrap();
    }
    panic!("never kept");
}

#[test]
fn a_full_file_gives_up_films_no_longer_there() {
    let mut cards = [card(&[("a.avi", 900), ("b.avi", 900)])];
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    f.keep(c, *start, 0, PLAYS, &picture_of(1)).unwrap();
    // The rest taken by films of other cards.
    let lba = find(c, *start).unwrap();
    for slot in 1..SLOTS {
        write_entry(c, lba, slot, &PLAYS.write(slot as u64 + 7)).unwrap();
    }
    f.keep(c, *start, 1, PLAYS, &picture_of(2)).unwrap();
    let mut out = vec![0; ROOM];
    for (n, seed) in [(0, 1), (1, 2)] {
        f.picture(c, *start, n, &mut out).unwrap();
        assert_eq!(out, picture_of(seed));
    }
}

#[test]
fn a_card_full_of_folders_and_films_stays_in_its_room() {
    let names: Vec<String> = (0..260)
        .map(|k| {
            format!(
                "Season {:02}/A rather long name for a film {k:03}.avi",
                k / 20
            )
        })
        .collect();
    let files: Vec<_> = names.iter().map(|n| (n.as_str(), 600)).collect();
    let mut cards = [card(&files)];
    let f = walked(&mut cards);
    assert!(f.len() <= MOST && f.len() > 150, "{}", f.len());
    let list = super::tests::names(f);
    assert!(list.is_sorted());
}

fn plain(r: u16, g: u16, b: u16) -> Vec<u8> {
    (r << 11 | g << 5 | b).to_le_bytes().repeat(ROOM / 2)
}

fn rgb(t: u16) -> [u16; 3] {
    [t >> 11, t >> 6 & 31, t & 31]
}

#[test]
fn a_film_s_tint_is_its_color_at_one_brightness() {
    // Black, gray and white: the same gray, never a color, never none.
    for v in [0, 1, 15, 31] {
        let [r, g, b] = rgb(tint_of(&plain(v, 2 * v, v)));
        assert!(
            (22..=23).contains(&r) && r.abs_diff(g) <= 1 && r == b,
            "{v}"
        );
    }
    // A strong color: that color, three quarters up.
    let [r, g, b] = rgb(tint_of(&plain(31, 0, 0)));
    assert!(r == 23 && g <= 1 && b <= 1);
    // A dim one the same way, its color weaker the darker it is.
    let dim = rgb(tint_of(&plain(8, 0, 0)));
    let dark = rgb(tint_of(&plain(1, 0, 0)));
    assert!(
        dim[0] == 23 && dark[0] == 23 && dim[1] < dark[1],
        "{dim:?} {dark:?}"
    );
    // A few lit pixels in the dark are no color of the film's.
    let mut p = plain(0, 0, 0);
    p[..100].copy_from_slice(&plain(31, 0, 0)[..100]);
    let [r, g, _] = rgb(tint_of(&p));
    assert!(r - g <= 6, "{r} {g}");
}

#[test]
fn the_film_seen_last_and_its_tint_outlive_a_restart() {
    let mut cards = [card(&[
        ("a.avi", 900),
        ("b.avi", 900),
        ("c.avi", 900),
        ("d.avi", 900),
    ])];
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    let [a, b, k, d] = [0, 1, 2, 3].map(|r| f.row(r).unwrap());
    f.keep(c, *start, a, Known::No(Why::Kind), &[]).unwrap();
    for n in [b, k, d] {
        f.keep(c, *start, n, PLAYS, &plain(0, 63, 0)).unwrap();
    }
    let order = |f: &Films| (0..4).map(|i| f.recent(i).unwrap()).collect::<Vec<_>>();
    assert_eq!(
        order(f),
        [1, 2, 3, 0],
        "none seen: by name, what can't last"
    );
    assert_eq!(f.recent(4), None);
    f.left(c, *start, k, 5_000).unwrap();
    assert_eq!(order(f), [2, 1, 3, 0], "one begun");
    for n in [b, d] {
        assert!(f.seen(n) && !f.seen(n), "once");
        f.left(c, *start, n, 9_000).unwrap();
    }
    assert!(!f.seen(a), "it can't be played");
    assert_eq!(order(f), [3, 1, 2, 0]);
    let tint = tint_of(&plain(0, 63, 0));
    // Its entry as kit 20 kept it: no tint, never seen.
    let old = |a: About| {
        Known::Plays(About {
            tint: 0,
            seen: 0,
            ..a
        })
    };
    let Known::Plays(at) = f.known(k) else {
        panic!("it plays")
    };
    f.films[k].known = old(at);
    f.rewrite(c, *start, k).unwrap();
    for start_again in 0..2 {
        let f = walked(&mut cards);
        let (c, start) = &mut cards[0];
        f.recall(c, *start);
        assert_eq!(order(f), [3, 1, 2, 0]);
        let of = |f: &Films, n| match f.known(n) {
            Known::Plays(a) => a.tint,
            _ => 0,
        };
        assert_eq!(of(f, b), tint);
        assert_eq!(of(f, k), if start_again == 0 { 0 } else { tint });
        // Worked out once, when its picture is asked for: one write.
        c.writes = usize::from(start_again == 0);
        let mut out = vec![0; ROOM];
        f.picture(c, *start, k, &mut out).unwrap();
        assert_eq!((of(f, k), c.writes), (tint, 0));
        c.writes = usize::MAX;
    }
}

/// The kept list (kit 21, 2026-12-26): two films that play had a black
/// small picture, for good.
#[test]
fn a_black_picture_from_an_earlier_kit_is_looked_at_again_once() {
    let mut cards = [card(&[("a.avi", 900), ("b.avi", 900)])];
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    let black = vec![0; ROOM];
    let (a, b) = (f.row(0).unwrap(), f.row(1).unwrap());
    f.keep(c, *start, a, PLAYS, &black).unwrap();
    f.keep(c, *start, b, PLAYS, &picture_of(9)).unwrap();
    f.left(c, *start, a, 292_000).unwrap();
    // (kits 20 and 21 kept no tint)
    let at = (find(c, *start).unwrap() + LIST) as usize * 512;
    for e in c.data[at..at + 512].as_chunks_mut::<ENTRY>().0 {
        e[12..14].fill(0);
    }
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    assert_eq!(f.unknown(), None);
    let mut out = vec![0; ROOM];
    f.picture(c, *start, b, &mut out).unwrap();
    assert_eq!(f.unknown(), None, "a good one stays");
    f.picture(c, *start, a, &mut out).unwrap();
    assert_eq!(f.unknown(), Some(a));
    assert!(matches!(f.known(a), Known::Plays(p) if p.place == 292_000));
    // It can't be opened now: it plays all the same.
    f.know_not(a, Why::Slow);
    assert!(f.plays(a) && f.unknown().is_none());
    // Looked at, and black still: not asked again.
    f.keep(c, *start, a, PLAYS, &black).unwrap();
    let f = walked(&mut cards);
    let (c, start) = &mut cards[0];
    f.recall(c, *start);
    f.picture(c, *start, a, &mut out).unwrap();
    assert_eq!(f.unknown(), None);
}
