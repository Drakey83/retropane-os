//! The store's tests: a card of two slot files in memory, power cuts at
//! every write, slots and arenas filled, junk on the card.

extern crate std;
use super::*;
use std::vec;
use std::vec::Vec;

/// A card: two slot files of `sectors` each, and how writes go.
struct Card {
    slots: [Vec<[u8; SECTOR]>; 2],
    writes: usize,
    /// Stop taking writes after this many (a power cut).
    cut_after: Option<usize>,
}

impl Card {
    fn new(sectors: u32) -> Self {
        Self {
            // Old junk, not zeros: a slot is never assumed clean.
            slots: [
                vec![[0xA5; SECTOR]; sectors as usize],
                vec![[0x5A; SECTOR]; sectors as usize],
            ],
            writes: 0,
            cut_after: None,
        }
    }

    /// Writes everything the store has, a sector at a time.
    fn flush(&mut self, s: &mut Store) {
        let mut out = [0u8; SECTOR];
        while let Some(at) = s.next_write(&mut out) {
            if self.cut_after.is_some_and(|n| self.writes >= n) {
                return;
            }
            self.slots[usize::from(at.slot)][at.sector as usize] = out;
            self.writes += 1;
            s.written(true);
        }
    }

    fn load(&self, s: &mut Store) {
        s.load_start(pick([&self.slots[0][0], &self.slots[1][0]]));
        while let Some(at) = s.load_want() {
            s.load_sector(self.slots[usize::from(at.slot)].get(at.sector as usize));
        }
    }
}

fn memory(arena: usize) -> Vec<u8> {
    vec![0xEE; arena + INDEX_BYTES]
}

fn fresh(m: &mut [u8], sectors: u32) -> Store<'_> {
    let mut s = Store::sized(m, sectors);
    s.load_start(None);
    s
}

fn titles(s: &Store, kind: Kind) -> Vec<std::string::String> {
    let mut v: Vec<_> = s
        .all(kind)
        .map(|r| std::string::String::from_utf8_lossy(r.text(tag::TITLE)).into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_record_is_put_read_replaced_and_removed() {
    let mut m = memory(4096);
    let mut s = fresh(&mut m, 64);
    let n = 600u32.to_le_bytes();
    let a = s
        .put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &n),
                (tag::PLACE, b""),
            ],
        )
        .unwrap();
    let b = s
        .put(Kind::Task, None, &[(tag::TITLE, b"Pay rent")])
        .unwrap();
    assert_ne!(a, b);
    let r = s.get(a).unwrap();
    assert_eq!(
        (r.kind, r.text(tag::TITLE), r.num(tag::START)),
        (Kind::Appointment, &b"Dentist"[..], Some(600))
    );
    // An empty field isn't stored; an absent one reads empty or None.
    assert_eq!(r.text(tag::PLACE), b"");
    assert_eq!(r.num(tag::MINUTES), None);
    assert_eq!(
        s.put(Kind::Appointment, Some(a), &[(tag::TITLE, b"Doctor")]),
        Ok(a)
    );
    assert_eq!(s.get(a).unwrap().text(tag::TITLE), b"Doctor");
    assert_eq!(s.get(a).unwrap().num(tag::START), None);
    assert_eq!(s.len(), 2);
    assert_eq!(s.remove(a), Ok(()));
    assert!(s.get(a).is_none());
    assert_eq!(s.remove(a), Err(Error::NotFound));
    assert_eq!(s.put(Kind::Task, Some(999), &[]), Err(Error::NotFound));
    assert_eq!(titles(&s, Kind::Task), ["Pay rent"]);
    assert!(titles(&s, Kind::Appointment).is_empty());
}

#[test]
fn what_is_written_is_read_back_the_same_and_ids_go_on() {
    let mut card = Card::new(64);
    let mut m = memory(8192);
    let mut s = fresh(&mut m, 64);
    let mut ids = Vec::new();
    for i in 0..20 {
        let t = std::format!("task {i}");
        ids.push(
            s.put(Kind::Task, None, &[(tag::TITLE, t.as_bytes())])
                .unwrap(),
        );
        if i % 3 == 0 {
            card.flush(&mut s);
        }
    }
    s.remove(ids[4]).unwrap();
    s.put(Kind::Task, Some(ids[7]), &[(tag::TITLE, b"changed")])
        .unwrap();
    assert!(s.dirty());
    card.flush(&mut s);
    assert!(!s.dirty());
    let want = titles(&s, Kind::Task);
    let mut m2 = memory(8192);
    let mut t = Store::sized(&mut m2, 64);
    assert!(!t.loaded());
    assert_eq!(
        t.put(Kind::Task, None, &[(tag::TITLE, b"early")]),
        Err(Error::Loading)
    );
    card.load(&mut t);
    assert!(t.loaded() && !t.dirty());
    assert_eq!(titles(&t, Kind::Task), want);
    assert_eq!(want.len(), 19);
    // A new record's id is past every id the log ever held.
    let next = t.put(Kind::Note, None, &[(tag::TEXT, b"n")]).unwrap();
    assert!(ids.iter().all(|&i| next > i));
}

#[test]
fn a_power_cut_loses_only_the_change_being_written() {
    // A long note takes four sectors: cut after each write in turn.
    let long = vec![b'x'; 1500];
    for cut in 0..8 {
        let mut card = Card::new(64);
        let mut m = memory(8192);
        let mut s = fresh(&mut m, 64);
        s.put(Kind::Note, None, &[(tag::TEXT, b"kept")]).unwrap();
        card.flush(&mut s);
        let before = card.writes;
        s.put(Kind::Note, None, &[(tag::TEXT, &long)]).unwrap();
        card.cut_after = Some(before + cut);
        card.flush(&mut s);
        let mut m2 = memory(8192);
        let mut t = Store::sized(&mut m2, 64);
        card.load(&mut t);
        let texts: Vec<usize> = t.all(Kind::Note).map(|r| r.text(tag::TEXT).len()).collect();
        // The first note always; the long one only when all of it landed.
        assert!(texts.contains(&4), "cut {cut}: {texts:?}");
        assert_eq!(texts.len(), if cut >= 3 { 2 } else { 1 }, "cut {cut}");
        // And the store goes on from there: a new change lands whole.
        card.cut_after = None;
        t.put(Kind::Note, None, &[(tag::TEXT, b"after")]).unwrap();
        card.flush(&mut t);
        let mut m3 = memory(8192);
        let mut u = Store::sized(&mut m3, 64);
        card.load(&mut u);
        assert_eq!(u.len(), t.len(), "cut {cut}");
    }
}

#[test]
fn a_full_slot_moves_the_live_records_to_the_other_and_back() {
    let mut card = Card::new(16);
    let mut m = memory(4096);
    let mut s = fresh(&mut m, 16);
    let id = s.put(Kind::Task, None, &[(tag::TITLE, b"v0")]).unwrap();
    let keep = s.put(Kind::Contact, None, &[(tag::FIRST, b"Ada")]).unwrap();
    // Each change is a sector: 15 fill a slot, 100 cross it six times.
    for i in 1..=100 {
        let t = std::format!("v{i}");
        s.put(Kind::Task, Some(id), &[(tag::TITLE, t.as_bytes())])
            .unwrap();
        card.flush(&mut s);
        let mut m2 = memory(4096);
        let mut t2 = Store::sized(&mut m2, 16);
        card.load(&mut t2);
        assert_eq!(
            t2.get(id).unwrap().text(tag::TITLE),
            t.as_bytes(),
            "after change {i}"
        );
        assert_eq!(t2.get(keep).unwrap().text(tag::FIRST), b"Ada");
        assert_eq!(t2.len(), 2);
    }
}

#[test]
fn a_cut_during_the_move_keeps_the_old_slot_the_truth() {
    for cut in 0..6 {
        let mut card = Card::new(8);
        let mut m = memory(4096);
        let mut s = fresh(&mut m, 8);
        let id = s.put(Kind::Task, None, &[(tag::TITLE, b"v0")]).unwrap();
        card.flush(&mut s);
        for i in 1..=5 {
            let t = std::format!("v{i}");
            s.put(Kind::Task, Some(id), &[(tag::TITLE, t.as_bytes())])
                .unwrap();
            card.flush(&mut s);
        }
        // The slot is full: the next change moves everything.
        let before = card.writes;
        s.put(Kind::Task, Some(id), &[(tag::TITLE, b"moved")])
            .unwrap();
        card.cut_after = Some(before + cut);
        card.flush(&mut s);
        let mut m2 = memory(4096);
        let mut t = Store::sized(&mut m2, 8);
        card.load(&mut t);
        let got = t.get(id).unwrap().text(tag::TITLE);
        assert!(
            got == b"v5" || got == b"moved",
            "cut {cut}: {:?}",
            core::str::from_utf8(got)
        );
        if cut == 0 {
            assert_eq!(got, b"v5");
        }
    }
}

#[test]
fn a_full_arena_packs_and_then_says_full() {
    let mut card = Card::new(64);
    let mut m = memory(1024);
    let mut s = fresh(&mut m, 64);
    let id = s
        .put(Kind::Note, None, &[(tag::TEXT, &[b'a'; 200])])
        .unwrap();
    // Replacing it over and over fills the arena with dead versions.
    for _ in 0..50 {
        s.put(Kind::Note, Some(id), &[(tag::TEXT, &[b'b'; 200])])
            .unwrap();
        card.flush(&mut s);
    }
    assert_eq!(s.len(), 1);
    // Live records to the brim, then no more.
    let mut n = 1;
    while s
        .put(Kind::Note, None, &[(tag::TEXT, &[b'c'; 200])])
        .is_ok()
    {
        n += 1;
    }
    assert_eq!(n, 1024 / 211);
    assert_eq!(
        s.put(Kind::Note, None, &[(tag::TEXT, &[b'c'; 200])]),
        Err(Error::Full)
    );
    // Removing one makes room again (its tombstone fits after packing).
    s.remove(id).unwrap();
    s.put(Kind::Note, None, &[(tag::TEXT, &[b'd'; 150])])
        .unwrap();
    card.flush(&mut s);
    let mut m2 = memory(1024);
    let mut t = Store::sized(&mut m2, 64);
    card.load(&mut t);
    assert_eq!(t.len(), s.len());
    assert_eq!(
        s.put(Kind::Note, None, &[(tag::TEXT, &[b'e'; TEXT_MAX + 1])]),
        Err(Error::TooLong)
    );
}

#[test]
fn a_log_longer_than_the_arena_loads_packed() {
    // Written with a big arena, read with a small one: only the live
    // record has to fit.
    let mut card = Card::new(64);
    let mut m = memory(16 * 1024);
    let mut s = fresh(&mut m, 64);
    let id = s
        .put(Kind::Note, None, &[(tag::TEXT, &[b'a'; 300])])
        .unwrap();
    for _ in 0..20 {
        s.put(Kind::Note, Some(id), &[(tag::TEXT, &[b'z'; 300])])
            .unwrap();
        card.flush(&mut s);
    }
    let mut m2 = memory(1024);
    let mut t = Store::sized(&mut m2, 64);
    card.load(&mut t);
    assert_eq!(t.get(id).unwrap().text(tag::TEXT), &[b'z'; 300][..]);
    // It rewrites the card packed, and that loads too.
    assert!(t.dirty());
    card.flush(&mut t);
    let mut m3 = memory(1024);
    let mut u = Store::sized(&mut m3, 64);
    card.load(&mut u);
    assert_eq!(u.get(id).unwrap().text(tag::TEXT), &[b'z'; 300][..]);
    assert!(!u.dirty());
}

#[test]
fn junk_and_stale_groups_never_load_and_never_panic() {
    // Nothing valid: the store starts empty and writes its first header.
    let card = Card::new(16);
    let mut m = memory(2048);
    let mut s = Store::sized(&mut m, 16);
    card.load(&mut s);
    assert!(s.loaded() && s.is_empty() && s.dirty());
    // A valid header, then a group that is wrong in one way at a time.
    let mut card = Card::new(16);
    let mut m = memory(2048);
    let mut s = fresh(&mut m, 16);
    s.put(Kind::Task, None, &[(tag::TITLE, b"real")]).unwrap();
    card.flush(&mut s);
    let good = card.slots[0][1];
    type Spoil<'a> = &'a dyn Fn(&mut [u8; SECTOR]);
    let cases: [(&str, Spoil); 5] = [
        ("another generation", &|g| g[4] ^= 1),
        ("a length past the slot", &|g| {
            g[8..12].copy_from_slice(&4000u32.to_le_bytes());
        }),
        ("a zero length", &|g| {
            g[8..12].copy_from_slice(&0u32.to_le_bytes())
        }),
        ("a damaged byte", &|g| g[20] ^= 0x40),
        ("no magic", &|g| g[0] = 0),
    ];
    for (what, f) in cases {
        let mut bad = good;
        f(&mut bad);
        card.slots[0][1] = bad;
        let mut m2 = memory(2048);
        let mut t = Store::sized(&mut m2, 16);
        card.load(&mut t);
        assert!(t.loaded() && t.is_empty(), "{what}");
    }
    // A group with a right CRC over a record that lies about its length.
    let mut bad = [0u8; SECTOR];
    let payload = [3u8, 0, 0xFF, 0x7F, 1, 0, 0, 0, 1, 2, 3, 4];
    bad[..4].copy_from_slice(&GROUP_MAGIC.to_le_bytes());
    bad[4..8].copy_from_slice(&1u32.to_le_bytes());
    bad[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    bad[12..16].copy_from_slice(&crc32(&payload).to_le_bytes());
    bad[16..16 + payload.len()].copy_from_slice(&payload);
    card.slots[0][1] = bad;
    let mut m2 = memory(2048);
    let mut t = Store::sized(&mut m2, 16);
    card.load(&mut t);
    assert!(t.loaded() && t.is_empty());
    // Every byte pattern in a header or a group sector: never a panic.
    for seed in 0..200u32 {
        let mut h = [0u8; SECTOR];
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        for b in &mut h {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        let _ = pick([&h, &good]);
        card.slots[0][1] = h;
        let mut m3 = memory(2048);
        let mut u = Store::sized(&mut m3, 16);
        card.load(&mut u);
        assert!(u.loaded());
    }
}

#[test]
fn the_newer_generation_wins_and_a_refusing_card_stalls_then_recovers() {
    let mut a = [0u8; SECTOR];
    let mut b = [0u8; SECTOR];
    for (h, generation) in [(&mut a, 7u32), (&mut b, 8)] {
        h[..8].copy_from_slice(SLOT_MAGIC);
        h[8..12].copy_from_slice(&generation.to_le_bytes());
        let c = crc32(&h[..12]);
        h[12..16].copy_from_slice(&c.to_le_bytes());
    }
    assert_eq!(pick([&a, &b]), Some((1, 8)));
    assert_eq!(pick([&b, &a]), Some((0, 8)));
    assert_eq!(pick([&a, &[0; SECTOR]]), Some((0, 7)));
    assert_eq!(pick([&[0; SECTOR], &[0xFF; SECTOR]]), None);
    let mut m = memory(2048);
    let mut s = fresh(&mut m, 16);
    s.put(Kind::Task, None, &[(tag::TITLE, b"t")]).unwrap();
    let mut out = [0u8; SECTOR];
    for _ in 0..3 {
        assert!(s.next_write(&mut out).is_some());
        s.written(false);
    }
    assert!(s.stalled() && s.next_write(&mut out).is_none());
    // The record is still there, and a retry writes it.
    assert_eq!(s.len(), 1);
    s.retry();
    let mut card = Card::new(16);
    card.flush(&mut s);
    assert!(!s.dirty());
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn a_change_keeps_every_field_it_doesnt_name_and_survives_a_reload() {
    let mut m = memory(8 * 1024);
    let mut s = fresh(&mut m, 64);
    let paper = 2u32.to_le_bytes();
    // A field no caller of `change` names (a later program's tag, 99).
    let id = s
        .put(
            Kind::Note,
            None,
            &[
                (tag::TITLE, b"Shop"),
                (tag::TEXT, b"eggs"),
                (tag::PAPER, &paper),
                (99, b"future"),
            ],
        )
        .unwrap();
    let other = s.put(Kind::Note, None, &[(tag::TITLE, b"Other")]).unwrap();
    // The text changed, the title removed, a colour added.
    let colour = 3u32.to_le_bytes();
    assert_eq!(
        s.change(
            id,
            &[
                (tag::TEXT, b"eggs, milk"),
                (tag::TITLE, b""),
                (tag::COLOUR, &colour)
            ]
        ),
        Ok(id)
    );
    let check = |s: &Store| {
        let r = s.get(id).unwrap();
        assert_eq!(r.kind, Kind::Note);
        assert_eq!(r.text(tag::TEXT), b"eggs, milk");
        assert_eq!(r.text(tag::TITLE), b"");
        assert_eq!(r.num(tag::PAPER), Some(2));
        assert_eq!(r.num(tag::COLOUR), Some(3));
        assert_eq!(r.text(99), b"future");
        assert_eq!(s.get(other).unwrap().text(tag::TITLE), b"Other");
    };
    check(&s);
    // Through the card and back.
    let mut card = Card::new(64);
    card.flush(&mut s);
    let mut m2 = memory(8 * 1024);
    let mut back = Store::sized(&mut m2, 64);
    card.load(&mut back);
    check(&back);
}

#[test]
fn a_change_packs_when_the_arena_is_full_and_refuses_what_cannot_fit() {
    let mut m = memory(4 * 1024);
    let mut s = fresh(&mut m, 64);
    let id = s
        .put(
            Kind::Note,
            None,
            &[(tag::TITLE, b"T"), (tag::TEXT, &[b'a'; 900])],
        )
        .unwrap();
    // Each change leaves the old copy behind until a pack: many of them
    // fill the arena many times over, and every one still lands.
    for k in 0..40u8 {
        let text = [b'a' + k % 26; 900];
        assert_eq!(s.change(id, &[(tag::TEXT, &text)]), Ok(id), "change {k}");
        assert_eq!(s.get(id).unwrap().text(tag::TITLE), b"T");
        assert_eq!(s.get(id).unwrap().text(tag::TEXT)[0], b'a' + k % 26);
    }
    assert_eq!(
        s.change(id, &[(tag::TEXT, &[0u8; TEXT_MAX + 1])]),
        Err(Error::TooLong)
    );
    assert_eq!(
        s.change(id + 100, &[(tag::TEXT, b"x")]),
        Err(Error::NotFound)
    );
    let many: Vec<(u8, &[u8])> = (100..100 + FIELDS_MAX as u8 + 1)
        .map(|t| (t, &b"x"[..]))
        .collect();
    assert_eq!(
        s.change(id, &many),
        Err(Error::TooLong),
        "over FIELDS_MAX fields"
    );
    assert_eq!(
        s.get(id).unwrap().text(tag::TITLE),
        b"T",
        "a refused change changes nothing"
    );
}

/// O5: an app changes the records through a store lent it, the shell takes
/// five numbers back, and the card gets the same as if it had changed them
/// itself.
#[test]
fn a_lent_store_s_changes_are_taken_and_written() {
    let mut mem = memory(4 * SECTOR);
    let mut s = fresh(&mut mem, 64);
    let mut card = Card::new(64);
    let kept = s
        .put(Kind::Task, None, &[(tag::TITLE, b"kept")])
        .expect("kept");
    card.flush(&mut s);
    let before = s.changes();
    // many changes, packing on the way
    for k in 0..200u32 {
        let mut l = s.lend();
        let id = l
            .put(Kind::Task, None, &[(tag::TITLE, &k.to_le_bytes())])
            .expect("room");
        if k > 2 {
            l.remove(id - 2).expect("the one before last");
        }
        let m = l.marks();
        assert!(s.adopt(m), "{m:?}");
        card.flush(&mut s);
    }
    assert!(s.changes() > before);
    assert_eq!(s.get(kept).expect("still").text(tag::TITLE), b"kept");
    let mut again = memory(4 * SECTOR);
    let mut t = Store::sized(&mut again, 64);
    card.load(&mut t);
    assert_eq!(t.all(Kind::Task).count(), s.all(Kind::Task).count());
    assert_eq!(t.get(kept).expect("on the card").text(tag::TITLE), b"kept");
}

/// Numbers no change could leave are refused, and any bytes at all in the
/// records read without a panic.
#[test]
fn a_lent_store_that_went_wrong_is_refused_or_harmless() {
    let mut mem = memory(4 * SECTOR);
    let mut s = fresh(&mut mem, 64);
    for k in 0..8u32 {
        s.put(Kind::Task, None, &[(tag::TITLE, &k.to_le_bytes())])
            .expect("room");
    }
    let good = s.marks();
    let changed = |f: fn(&mut Marks)| {
        let mut m = good;
        m[3] += 1;
        f(&mut m);
        m
    };
    for bad in [
        changed(|m| m[0] = u32::MAX),
        changed(|m| m[0] = 4 * SECTOR as u32 + 1),
        changed(|m| m[0] -= 1),
        changed(|m| m[1] = INDEX_MAX as u32 + 1),
        changed(|m| m[2] = 0),
    ] {
        assert!(!s.adopt(bad), "{bad:?}");
        assert_eq!(s.marks(), good);
    }
    let mut seed = 7u32;
    for _ in 0..2_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let (at, n) = (seed as usize >> 8, s.buf.len());
        s.buf[at % n] = seed as u8;
        let _ = s
            .all(Kind::Task)
            .map(|r| r.text(tag::TITLE).len())
            .sum::<usize>();
        for id in 0..12 {
            let _ = s.get(id);
        }
        let _ = s.put(Kind::Task, Some(seed % 9), &[(tag::TITLE, b"again")]);
        let mut out = [0u8; SECTOR];
        if s.next_write(&mut out).is_some() {
            s.written(true);
        }
    }
}

/// An app failing half way through a change costs that change alone: the
/// records are read from the card again, and nothing of it is written.
#[test]
fn a_failed_app_s_half_change_never_reaches_the_card() {
    let mut mem = memory(4 * SECTOR);
    let mut s = fresh(&mut mem, 64);
    let mut card = Card::new(64);
    let id = s
        .put(Kind::Task, None, &[(tag::TITLE, b"mine")])
        .expect("room");
    card.flush(&mut s);
    s.put(Kind::Task, None, &[(tag::TITLE, b"not yet written")])
        .expect("room");
    // (the app wrote over everything, then died)
    s.buf.fill(0xEE);
    s.doubt();
    let before = card.writes;
    card.flush(&mut s);
    assert_eq!(card.writes, before, "nothing written in doubt");
    card.load(&mut s);
    assert!(!s.doubtful());
    assert_eq!(titles(&s, Kind::Task), ["mine"]);
    assert_eq!(s.get(id).expect("there").text(tag::TITLE), b"mine");
}

/// Two copies of one log kept the same by what each adds, with the X51v's
/// packing, a race and damage in between.
/// R940: what changed since a place, by kind, each record once.
#[test]
fn what_moved_since_a_place_is_counted_once_by_kind() {
    let mut m = memory(8192);
    let mut s = fresh(&mut m, 40);
    let old = s.put(Kind::Note, None, &[(tag::TEXT, b"old")]).unwrap();
    let gone = s.put(Kind::Contact, None, &[(tag::FIRST, b"A")]).unwrap();
    let at = s.place().unwrap();
    assert_eq!(s.moved_since(at), Some([0; 4]));
    for k in 0..5u8 {
        s.change(old, &[(tag::TEXT, &[b'a' + k])]).unwrap();
    }
    s.put(Kind::Task, None, &[(tag::TITLE, b"t")]).unwrap();
    s.put(Kind::Task, None, &[(tag::TITLE, b"u")]).unwrap();
    s.put(Kind::Data, None, &[(tag::NAME, b"settings:x")])
        .unwrap();
    s.remove(gone).unwrap();
    assert_eq!(s.moved_since(at), Some([0, 1, 2, 1]));
    assert_eq!(s.moved_since(s.place().unwrap()), Some([0; 4]));
    // another log's place, or none of this one's: not known
    let odd = Place {
        generation: at.generation + 1,
        ..at
    };
    assert_eq!(s.moved_since(odd), None);
    let odd = Place { crc: !at.crc, ..at };
    assert_eq!(s.moved_since(odd), None);
}

#[test]
fn a_log_is_kept_the_same_over_a_link_by_its_tail() {
    let (mut a, mut b) = (vec![0; INDEX_BYTES + 4096], vec![0; INDEX_BYTES + 65536]);
    let (mut x, mut pc) = (Store::new(&mut a), Store::new(&mut b));
    assert_eq!(x.place(), None, "not read yet");
    x.load_start(None);
    let same = |x: &Store<'_>, pc: &Store<'_>| {
        let all = |s: &Store<'_>| {
            let mut v: Vec<_> = [Kind::Note, Kind::Task]
                .into_iter()
                .flat_map(|k| s.all(k))
                .map(|r| (r.id, r.body.to_vec()))
                .collect();
            v.sort();
            v
        };
        assert_eq!(all(x), all(pc));
    };
    let id = x.put(Kind::Note, None, &[(tag::TEXT, b"one")]).unwrap();
    let at = x.place().unwrap();
    pc.copy_of(at, x.log()).unwrap();
    same(&x, &pc);
    let mut seen = at;
    let mut packed = 0;
    for round in 0..400u32 {
        // the X51v's own change, then what it added
        let t = vec![b'a' + (round % 26) as u8; (round % 90) as usize + 1];
        x.change(id, &[(tag::TEXT, &t)]).unwrap();
        if let Some(more) = x.since(seen) {
            assert!(more.len() < 400, "only the tail goes");
            pc.take(seen, more).unwrap();
        } else {
            packed += 1;
            pc.copy_of(x.place().unwrap(), x.log()).unwrap();
        }
        same(&x, &pc);
        // the PC's, sent back from where both stood
        seen = pc.place().unwrap();
        assert_eq!(Some(seen), x.place());
        if round % 3 == 0 {
            let new = pc.put(Kind::Task, None, &[(tag::TITLE, &t)]).unwrap();
            if round % 2 == 0 {
                pc.remove(new).unwrap();
            }
        }
        let old = pc.all(Kind::Task).next().map(|r| r.id);
        if let Some(r) = old.filter(|_| round > 30 && round % 3 == 0) {
            pc.remove(r).unwrap();
        }
        let more = pc.since(seen).unwrap().to_vec();
        if round % 7 == 0 && !more.is_empty() {
            // something was written on the X51v meanwhile: refused whole
            let before = x.log().to_vec();
            x.change(id, &[(tag::TITLE, b"mine")]).unwrap();
            let moved = x.place() != Some(seen) && x.log() != before;
            assert!(moved);
            assert_eq!(x.take(seen, &more), Err(Error::NotFound));
            pc.copy_of(x.place().unwrap(), x.log()).unwrap();
        } else {
            match x.take(seen, &more) {
                Ok(()) => {}
                Err(Error::Full) => {
                    packed += 1;
                    assert!(x.since(seen).is_none());
                    pc.copy_of(x.place().unwrap(), x.log()).unwrap();
                }
                e => panic!("{e:?}"),
            }
        }
        same(&x, &pc);
        seen = x.place().unwrap();
    }
    assert!(packed > 2, "the small arena was packed {packed} times");
    // damage: every cut and every flipped byte is taken whole or not at all
    let at = x.place().unwrap();
    pc.put(
        Kind::Note,
        None,
        &[(tag::TEXT, b"words"), (tag::PAPER, b"1")],
    )
    .unwrap();
    pc.put(Kind::Task, None, &[(tag::TITLE, b"more")]).unwrap();
    let more = pc.since(at).unwrap().to_vec();
    let held = x.log().to_vec();
    for k in 0..more.len() {
        let mut bad = more.clone();
        bad[k] ^= 0x80;
        for b in [&more[..k], &bad[..]] {
            let mut room = vec![0; INDEX_BYTES + 4096];
            let mut y = Store::new(&mut room);
            y.copy_of(at, &held).unwrap();
            if y.take(at, b).is_err() {
                assert_eq!(y.place(), Some(at));
                assert_eq!(y.log(), held);
            }
        }
    }
    // another card's log of the same length isn't this one
    let mut room = vec![0; INDEX_BYTES + 4096];
    let mut y = Store::new(&mut room);
    let mut other = held.clone();
    *other.last_mut().unwrap() ^= 1;
    assert!(y.copy_of(at, &other).is_err());
}

/// Kit os-0041: Pages may only read the records, and the Music card inside
/// it saved into them: six DataAborts at `Store::put`. A store lent to
/// read only refuses every change, leaves the records as they were, and
/// still reads.
#[test]
fn a_store_lent_to_read_refuses_every_change() {
    let mut mem = memory(4 * SECTOR);
    let mut s = fresh(&mut mem, 64);
    let kept = s
        .put(Kind::Data, None, &[(tag::NAME, b"settings:Music lately")])
        .expect("kept");
    let before = (s.changes(), s.marks());
    let mut l = s.lend_to_read();
    assert!(l.read_only());
    assert_eq!(
        l.get(kept).expect("read").text(tag::NAME),
        b"settings:Music lately"
    );
    assert_eq!(
        l.put(Kind::Data, Some(kept), &[(tag::TEXT, b"x")]),
        Err(Error::ReadOnly)
    );
    assert_eq!(
        l.put(Kind::Data, None, &[(tag::TEXT, b"x")]),
        Err(Error::ReadOnly)
    );
    assert_eq!(l.change(kept, &[(tag::TEXT, b"x")]), Err(Error::ReadOnly));
    assert_eq!(l.remove(kept), Err(Error::ReadOnly));
    let m = l.marks();
    assert!(s.adopt(m));
    assert_eq!(
        (s.changes(), s.marks()),
        before,
        "a refused change changed it"
    );
    assert!(!s.lend().read_only(), "a writer's lend writes");
}

/// Whether `c` still holds the log `s` goes on from, as the image asks.
fn stands(c: &Card, s: &Store) -> bool {
    let picked = pick([&c.slots[0][0], &c.slots[1][0]]);
    let slot = &c.slots[usize::from(picked.map_or(0, |p| p.0))];
    let [last, next] = s.ends();
    s.stands(picked, &slot[last as usize], slot.get(next as usize))
}

/// R1168: the card back in its slot is gone on with only while its log is
/// the one in memory; one another device added to, or an older copy put
/// back, would lose records.
#[test]
fn a_card_whose_log_moved_on_or_back_is_told_from_ours() {
    let (mut m, mut m2) = (memory(4096), memory(4096));
    let mut c = Card::new(12);
    let mut s = fresh(&mut m, 12);
    assert!(stands(&c, &s), "a new card, nothing written yet");
    let note = |s: &mut Store, t: &[u8]| {
        s.put(Kind::Note, None, &[(tag::TEXT, t)]).unwrap();
    };
    let mut older = Vec::new();
    // through more than one packing of the 12-sector slot
    for k in 0..40u8 {
        let id = s.all(Kind::Note).next().map(|r| r.id);
        s.put(Kind::Note, id, &[(tag::TEXT, &[k; 300])]).unwrap();
        assert!(stands(&c, &s), "a change waiting, {k}");
        c.flush(&mut s);
        assert!(stands(&c, &s), "saved, {k}");
        older.push(c.slots.clone());
    }
    for (k, old) in older.iter().rev().skip(1).enumerate() {
        let now = core::mem::replace(&mut c.slots, old.clone());
        assert!(!stands(&c, &s), "a copy {k} changes older");
        c.slots = now;
    }
    // another device reads it and adds one note
    let mut other = Store::sized(&mut m2, 12);
    c.load(&mut other);
    assert!(stands(&c, &other), "as loaded");
    note(&mut other, b"theirs");
    c.flush(&mut other);
    assert!(stands(&c, &other));
    assert!(!stands(&c, &s), "more on it than ours");
}

/// The card pulled at every write of ours, the write landing or not: it is
/// still ours, and a group a power cut tore before this start is not taken
/// for another device's.
#[test]
fn a_card_pulled_mid_write_and_a_torn_group_are_still_ours() {
    let (mut m, mut m2) = (memory(8192), memory(8192));
    let mut c = Card::new(12);
    let mut s = fresh(&mut m, 12);
    let mut out = [0u8; SECTOR];
    for k in 0..30u8 {
        let id = s.all(Kind::Note).next().map(|r| r.id);
        s.put(Kind::Note, id, &[(tag::TEXT, &[k; 900])]).unwrap();
        while let Some(at) = s.next_write(&mut out) {
            for landed in [false, true] {
                if landed {
                    c.slots[usize::from(at.slot)][at.sector as usize] = out;
                }
                assert!(stands(&c, &s), "{k}, {at:?}, landed {landed}");
            }
            s.written(true);
        }
    }
    // a group's first sector only, then a restart
    s.put(Kind::Note, None, &[(tag::TEXT, &[9; 900])]).unwrap();
    let at = s.next_write(&mut out).unwrap();
    c.slots[usize::from(at.slot)][at.sector as usize] = out;
    let mut again = Store::sized(&mut m2, 12);
    c.load(&mut again);
    assert!(stands(&c, &again));
}
