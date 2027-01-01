//! Changes tried on card images of both formats, on cards that lose a
//! write, fill up, fail, or lose their power at any one write.

use super::*;
use rp_app::Text;
use rp_fat::node::ROOT;
use rp_hal_api::BlockError;
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

/// A card in RAM.
#[derive(Clone)]
struct Mem {
    b: Vec<u8>,
    /// Writes till its power goes; none after.
    left: Option<u32>,
    wrote: u32,
    /// Writes to these sectors are taken and not kept.
    loses: Option<core::ops::Range<u32>>,
}

impl BlockDevice for Mem {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        let o = lba as usize * 512;
        buf.copy_from_slice(self.b.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        for (k, s) in buf.chunks(512).enumerate() {
            if self.left == Some(0) {
                return Err(BlockError::OutOfRange);
            }
            self.left = self.left.map(|n| n - 1);
            self.wrote += 1;
            let lba = lba + k as u32;
            if self.loses.as_ref().is_some_and(|l| l.contains(&lba)) {
                continue;
            }
            let o = lba as usize * 512;
            self.b[o..o + 512].copy_from_slice(s);
        }
        Ok(())
    }
}

fn image(ex: bool, files: &[(&str, &[u8])]) -> Mem {
    let b = if ex {
        rp_fat::exfat::format::build(32 * 2048, 3, &[])
    } else {
        rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 32 * 2048,
            sectors_per_cluster: 2,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        })
    };
    let mut v = mounted(Mem {
        b,
        left: None,
        wrote: 0,
        loses: None,
    });
    for (name, data) in files {
        v.put(name, data, &mut [0; 4096]).unwrap();
    }
    let mut m = v.into_inner();
    m.wrote = 0;
    m
}

fn mounted(m: Mem) -> AnyVolume<Mem> {
    let s = &m.b[454..458];
    let start = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    AnyVolume::mount(m, start).unwrap()
}

/// The same, kept for good.
fn kept(m: Mem) -> &'static mut AnyVolume<Mem> {
    Box::leak(Box::new(mounted(m)))
}

/// The two cards, the door, and the changes, as the device has them.
struct Rig {
    cards: Cards<'static, Mem>,
    door: Door,
    edits: Edits,
    /// The owner's answer, when asked.
    says: Option<bool>,
    /// One piece an ask.
    slow: bool,
    fresh: u32,
}

impl Rig {
    fn new(sd: Mem, cf: Mem) -> Self {
        let mut door = Door::new();
        door.give_key([5; 32]);
        Self {
            cards: Cards {
                on: [Some((77, kept(sd))), Some((88, kept(cf)))],
            },
            door,
            edits: Edits::new(),
            says: None,
            slow: false,
            fresh: 0,
        }
    }

    /// The ticket of `path` on `card` ("": the card's root).
    fn at(&mut self, card: u8, path: &str) -> Ticket {
        let (serial, vol) = self.cards.on[usize::from(card)].as_mut().unwrap();
        let mut on = On {
            card,
            serial: *serial,
            vol,
        };
        let mut t = self.door.root(card, on.serial).unwrap();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            self.door.list(&mut on, 0, &t).unwrap();
            let mut found = None;
            while self.door.going(0).is_some() {
                let mut b = vec![0; 4096];
                let n = self.door.more(&mut on, 0, &mut b, &mut || true).unwrap();
                for r in rp_app::door::Rows::of(&b[..n]).unwrap() {
                    if r.name == part.as_bytes() {
                        found = Some(r.ticket);
                    }
                }
            }
            t = found.unwrap_or_else(|| panic!("no {path}"));
        }
        t
    }

    fn ask(&mut self, e: Edit) -> Result<Far, No> {
        let slow = self.slow;
        let fresh = &mut self.fresh;
        self.edits.asked(
            &self.door,
            &mut self.cards,
            Edit::of(e.words().get()).unwrap(),
            self.says.take(),
            &mut Tools {
                time: &mut || !slow,
                buf: &mut [0; 2048],
                scratch: &mut [0; 4096],
                fresh: &mut || *fresh += 1,
                now: None,
            },
        )
    }

    fn mark(&mut self, m: Mark, card: u8, path: &str) {
        let t = self.at(card, path);
        self.ask(Edit::Mark(m, t)).unwrap();
    }

    /// `c` begun and gone on with till it ends.
    fn run(&mut self, c: Change) -> Result<Far, No> {
        let mut far = self.ask(Edit::Go(c))?;
        for _ in 0..100_000 {
            if far.part == Part::Done {
                return Ok(far);
            }
            far = self.ask(Edit::Step)?;
        }
        panic!("it never ends");
    }

    /// `c` with the item, its folder and where to, by their paths.
    fn on(&mut self, c: Change, item: (u8, &str), to: (u8, &str)) -> Result<Far, No> {
        let from = item.1.rsplit_once('/').map_or("", |p| p.0);
        self.mark(Mark::Item, item.0, item.1);
        self.mark(Mark::From, item.0, from);
        self.mark(Mark::To, to.0, to.1);
        self.run(c)
    }

    fn name(&mut self, name: &str) {
        self.ask(Edit::Name(true, Text::EMPTY)).unwrap();
        for p in name.as_bytes().chunks(7) {
            self.ask(Edit::Name(false, Text::of(p))).unwrap();
        }
    }

    fn all(&mut self, card: u8) -> Vec<String> {
        all(self.cards.on[usize::from(card)].as_mut().unwrap().1)
    }

    fn free(&mut self, card: u8) -> u64 {
        let v = &mut self.cards.on[usize::from(card)].as_mut().unwrap().1;
        v.node_space(&mut [0; 4096]).unwrap().1
    }

    fn device(&mut self, card: u8) -> &mut Mem {
        self.cards.on[usize::from(card)]
            .as_mut()
            .unwrap()
            .1
            .device_mut()
    }
}

/// Everything on a card, each file with its bytes' sum.
fn all(v: &mut AnyVolume<Mem>) -> Vec<String> {
    let mut out = vec![];
    let mut dirs = vec![(ROOT, String::new())];
    while let Some((dir, at)) = dirs.pop() {
        let (mut cur, mut n) = (0, Node::default());
        while v.node_child(dir, &mut cur, &mut n).unwrap() {
            let path = format!("{at}/{}", String::from_utf16_lossy(n.name()));
            if n.folder {
                out.push(format!("{path}/"));
                dirs.push((n.loc, path));
            } else {
                let mut b = vec![0; n.size as usize];
                if n.size > 0 {
                    let got = v.node_read(&n, 0, &mut b, &mut [0; 4096]).unwrap();
                    assert_eq!(got, b.len(), "{path}");
                }
                out.push(format!("{path} {} {:x}", n.size, sum(0, &b)));
            }
        }
    }
    out.sort();
    out
}

/// Bytes no two places have alike.
fn bytes(n: usize) -> Vec<u8> {
    (0..n as u32)
        .flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes())
        .take(n)
        .collect()
}

/// Both formats against both.
fn pairs(mut f: impl FnMut(bool, bool)) {
    for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
        f(a, b);
    }
}

fn tree() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Trip/one.bin", bytes(9000)),
        ("Trip/none.txt", vec![]),
        ("Trip/Deep/two.bin", bytes(2048)),
        ("Trip/Deep/Deeper/three.txt", b"three".to_vec()),
        ("stays.txt", b"stays".to_vec()),
    ]
}

fn sd(ex: bool) -> Mem {
    let t = tree();
    let t: Vec<(&str, &[u8])> = t.iter().map(|(n, b)| (*n, &b[..])).collect();
    image(ex, &t)
}

/// What a card holds under `top`, that part of the path taken off.
fn under(all: &[String], top: &str) -> Vec<String> {
    let of = |s: &String| s.strip_prefix(top).map(ToString::to_string);
    all.iter().filter_map(of).collect()
}

#[test]
fn a_folder_is_copied_whole_and_the_original_stays() {
    pairs(|a, b| {
        for slow in [false, true] {
            let mut r = Rig::new(sd(a), image(b, &[("Backup/x.txt", b"x")]));
            r.slow = slow;
            let before = r.all(0);
            let far = r.on(Change::Copy, (0, "Trip"), (1, "Backup")).unwrap();
            assert_eq!((far.files, far.folders, far.total), (7, 3, 11_053));
            assert_eq!(r.all(0), before);
            let got = r.all(1);
            assert_eq!(under(&got, "/Backup/Trip/"), under(&before, "/Trip/"));
            assert!(r.fresh > 0, "read back from the card, not from RAM");
        }
    });
}

#[test]
fn a_taken_name_gets_a_number_and_nothing_is_written_over() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[("one.bin", b"other")]));
        for want in ["/one (2).bin", "/one (3).bin"] {
            r.on(Change::Copy, (0, "Trip/one.bin"), (1, "")).unwrap();
            assert!(r.all(1).iter().any(|f| f.starts_with(want)));
        }
        assert!(r.all(1).iter().any(|f| f.starts_with("/one.bin 5 ")));
        // a folder beside itself
        r.on(Change::Copy, (0, "Trip"), (0, "")).unwrap();
        let got = r.all(0);
        assert_eq!(under(&got, "/Trip (2)/"), under(&got, "/Trip/"));
        // moved where its name is taken
        r.on(Change::Move, (1, "one (2).bin"), (0, "Trip")).unwrap();
        r.on(Change::Copy, (0, "stays.txt"), (0, "Trip")).unwrap();
        r.on(Change::Move, (0, "stays.txt"), (0, "Trip")).unwrap();
        let got = r.all(0);
        for f in ["/Trip/stays.txt 5", "/Trip/stays (2).txt 5"] {
            assert!(got.iter().any(|g| g.starts_with(f)), "{f}: {got:?}");
        }
    }
}

#[test]
fn a_move_leaves_one_of_it() {
    pairs(|a, b| {
        let mut r = Rig::new(sd(a), image(b, &[("Backup/x.txt", b"x")]));
        let before = r.all(0);
        r.on(Change::Move, (0, "Trip"), (1, "Backup")).unwrap();
        assert_eq!(under(&r.all(1), "/Backup/Trip/"), under(&before, "/Trip/"));
        assert_eq!(under(&r.all(0), "/Trip"), [""; 0]);
        assert!(r.all(0).iter().any(|f| f.starts_with("/stays.txt")));
        // on one card its entry alone goes: no byte of it is written
        let wrote = r.device(1).wrote;
        r.on(Change::Move, (1, "Backup/Trip"), (1, "")).unwrap();
        assert_eq!(under(&r.all(1), "/Trip/"), under(&before, "/Trip/"));
        assert!(r.device(1).wrote - wrote < 16);
        assert_eq!(
            r.on(Change::Move, (1, "Trip"), (1, "")),
            Err("it is there already")
        );
    });
}

#[test]
fn a_folder_never_goes_into_itself() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[]));
        let before = r.all(0);
        for c in [Change::Copy, Change::Move] {
            for to in ["Trip", "Trip/Deep", "Trip/Deep/Deeper"] {
                assert_eq!(r.on(c, (0, "Trip"), (0, to)), Err(INTO_ITSELF), "{to}");
            }
        }
        assert_eq!(r.all(0), before);
    }
}

#[test]
fn a_lost_write_is_seen_and_the_original_kept() {
    pairs(|a, b| {
        // where the copy lies on a card that keeps all of it
        let mut good = Rig::new(sd(a), image(b, &[]));
        let empty = good.device(1).b.clone();
        good.on(Change::Copy, (0, "Trip"), (1, "")).unwrap();
        let full = good.device(1).b.clone();
        let changed: Vec<u32> = (0..empty.len() as u32 / 512)
            .filter(|&s| {
                let r = s as usize * 512..(s as usize + 1) * 512;
                empty[r.clone()] != full[r]
            })
            .collect();
        assert!(changed.len() > 20);
        for s in changed {
            let mut m = image(b, &[]);
            m.loses = Some(s..s + 1);
            let mut r = Rig::new(sd(a), m);
            let before = r.all(0);
            let got = r.on(Change::Move, (0, "Trip"), (1, ""));
            if got.is_ok() {
                // (a sector the card only counts its free room by, or one of
                // the two copies of its table: the files are whole)
                assert_eq!(under(&r.all(1), "/Trip/"), under(&before, "/Trip/"));
            } else {
                assert_eq!(r.all(0), before, "sector {s}: {got:?}");
            }
        }
    });
}

#[test]
fn a_battery_out_at_any_write_loses_nothing() {
    pairs(|a, b| {
        let start = |sd_left, cf_left| {
            let (mut s, mut c) = (sd(a), image(b, &[]));
            (s.left, c.left) = (sd_left, cf_left);
            Rig::new(s, c)
        };
        let mut whole = start(None, None);
        let want = under(&whole.all(0), "/Trip/");
        whole.on(Change::Move, (0, "Trip"), (1, "")).unwrap();
        let wrote = [whole.device(0).wrote, whole.device(1).wrote];
        for (card, n) in [(0, wrote[0]), (1, wrote[1])] {
            for k in 0..n {
                let left = [0, 1].map(|c| (c == card).then_some(k));
                let mut r = start(left[0], left[1]);
                let got = r.on(Change::Move, (0, "Trip"), (1, ""));
                assert!(got.is_err() || card == 0, "{card} {k}");
                // started again: what a cut left half done is cleaned
                let mut now = [0u8, 1].map(|c| {
                    let mut m = r.device(c).clone();
                    m.left = None;
                    let mut v = mounted(m);
                    v.node_recover().unwrap();
                    under(&all(&mut v), "/Trip/")
                });
                now[1].sort();
                assert!(
                    now[0] == want || now[1] == want,
                    "card {card}, write {k}: {got:?} {now:?}"
                );
            }
        }
    });
}

#[test]
fn a_full_card_is_left_as_it_was() {
    pairs(|a, b| {
        let big = bytes(20 << 20);
        let s = image(a, &[("Trip/a.txt", b"a"), ("Trip/big.bin", &big)]);
        let mut r = Rig::new(s, image(b, &[("full.bin", &big)]));
        let (before, free) = (r.all(1), r.free(1));
        assert_eq!(r.on(Change::Copy, (0, "Trip"), (1, "")), Err(FULL));
        assert_eq!((r.all(1), r.free(1)), (before, free));
    });
}

#[test]
fn stopped_it_takes_away_what_it_made() {
    pairs(|a, b| {
        let mut asks = 0;
        loop {
            let mut r = Rig::new(sd(a), image(b, &[("x.txt", b"x")]));
            r.slow = true;
            let (before, free) = ([r.all(0), r.all(1)], r.free(1));
            r.mark(Mark::Item, 0, "Trip");
            r.mark(Mark::To, 1, "");
            let mut far = r.ask(Edit::Go(Change::Copy)).unwrap();
            for _ in 0..asks {
                if far.part != Part::Done {
                    far = r.ask(Edit::Step).unwrap();
                }
            }
            if far.part == Part::Done {
                assert!(asks > 20);
                break;
            }
            let mut got = r.ask(Edit::Stop);
            while let Ok(f) = got {
                assert_eq!(f.part, Part::Undoing);
                got = r.ask(Edit::Step);
            }
            assert_eq!(got, Err(STOPPED));
            assert_eq!(([r.all(0), r.all(1)], r.free(1)), (before, free), "{asks}");
            assert!(!r.edits.busy());
            asks += 1;
        }
    });
}

#[test]
fn nothing_goes_but_what_the_owner_said_yes_to() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[]));
        let before = r.all(0);
        r.mark(Mark::Item, 0, "Trip");
        assert_eq!(r.run(Change::Ask), Err(NOT_OURS), "nothing counted");
        let trip = r.run(Change::Weigh).unwrap();
        assert_eq!((trip.files, trip.folders), (7, 3));
        // counted, not asked (and what was counted is then to be counted again)
        assert_eq!(r.run(Change::Delete(trip.permit)), Err(NO_WORD));
        assert_eq!(r.run(Change::Ask), Err(NOT_OURS));
        r.mark(Mark::Item, 0, "Trip");
        let trip = r.run(Change::Weigh).unwrap();
        r.mark(Mark::Item, 0, "stays.txt");
        let text = r.run(Change::Weigh).unwrap();
        // asked: the shell's own words, whatever the program shows
        assert_eq!(r.ask(Edit::Go(Change::Ask)).unwrap().part, Part::Asking);
        let q = *r.edits.question().unwrap();
        assert_eq!(q.name.get(), b"Trip");
        assert_eq!((q.items, q.files, q.folders, q.bytes), (2, 5, 3, 11_058));
        // waited for; nothing else goes on meanwhile, however it is asked
        assert_eq!(r.ask(Edit::Step).unwrap().part, Part::Asking);
        for c in [Change::Delete(trip.permit), Change::Weigh, Change::Ask] {
            assert!(r.ask(Edit::Go(c)).is_err());
        }
        // no
        r.says = Some(false);
        assert_eq!(r.ask(Edit::Step), Err(KEPT));
        assert_eq!(r.run(Change::Delete(text.permit)), Err(NO_WORD));
        assert_eq!(r.all(0), before);
        // yes, to both; and to nothing counted after
        let weighed = |r: &mut Rig| {
            ["Trip", "stays.txt"].map(|f| {
                r.mark(Mark::Item, 0, f);
                r.run(Change::Weigh).unwrap().permit
            })
        };
        let yes = |r: &mut Rig| {
            r.ask(Edit::Go(Change::Ask)).unwrap();
            r.says = Some(true);
            assert_eq!(r.ask(Edit::Step).unwrap().part, Part::Done);
        };
        weighed(&mut r);
        yes(&mut r);
        let again = weighed(&mut r);
        r.mark(Mark::Item, 0, "Trip");
        assert_eq!(r.run(Change::Delete(again[0])), Err(NO_WORD));
        let [a, b] = weighed(&mut r);
        yes(&mut r);
        // (an older number, one made up, one of something else's)
        for p in [again[0], [0; PERMIT], b] {
            r.mark(Mark::Item, 0, "Trip");
            assert_eq!(r.run(Change::Delete(p)), Err(CHANGED));
        }
        r.mark(Mark::Item, 0, "Trip");
        r.run(Change::Delete(a)).unwrap();
        r.mark(Mark::Item, 0, "stays.txt");
        r.run(Change::Delete(b)).unwrap();
        assert_eq!(r.all(0), [""; 0]);
    }
}

#[test]
fn a_folder_with_more_in_it_than_was_asked_about_stays() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[]));
        r.mark(Mark::Item, 0, "Trip");
        let p = r.run(Change::Weigh).unwrap().permit;
        r.ask(Edit::Go(Change::Ask)).unwrap();
        r.says = Some(true);
        r.ask(Edit::Step).unwrap();
        let vol = &mut r.cards.on[0].as_mut().unwrap().1;
        vol.put("Trip/Deep/new.txt", b"new", &mut [0; 4096])
            .unwrap();
        let before = r.all(0);
        assert_eq!(r.run(Change::Delete(p)), Err(CHANGED));
        assert_eq!(r.all(0), before);
        // another file in one's place, of the same name length and size
        let vol = &mut r.cards.on[0].as_mut().unwrap().1;
        vol.remove("Trip/Deep/new.txt").unwrap();
        r.mark(Mark::Item, 0, "Trip");
        let p = r.run(Change::Weigh).unwrap().permit;
        r.ask(Edit::Go(Change::Ask)).unwrap();
        r.says = Some(true);
        r.ask(Edit::Step).unwrap();
        let vol = &mut r.cards.on[0].as_mut().unwrap().1;
        vol.remove("Trip/Deep/two.bin").unwrap();
        vol.put("Trip/Deep/new.bin", &[7; 2048], &mut [0; 4096])
            .unwrap();
        let before = r.all(0);
        r.mark(Mark::Item, 0, "Trip");
        assert_eq!(r.run(Change::Delete(p)), Err(CHANGED), "a swap");
        assert_eq!(r.all(0), before);
        // and a yes is gone with File Explorer
        r.mark(Mark::Item, 0, "Trip");
        let p = r.run(Change::Weigh).unwrap().permit;
        r.ask(Edit::Go(Change::Ask)).unwrap();
        r.says = Some(true);
        r.ask(Edit::Step).unwrap();
        r.edits.let_go();
        assert_eq!(r.run(Change::Delete(p)), Err(NO_WORD));
        assert_eq!(r.all(0), before);
    }
}

#[test]
fn names_are_given_and_refused() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[]));
        r.name("Caf\u{e9} photos of the long summer");
        r.mark(Mark::To, 0, "Trip");
        r.run(Change::Folder).unwrap();
        let has = |r: &mut Rig, f: &str| r.all(0).iter().any(|g| g.starts_with(f));
        assert!(has(&mut r, "/Trip/Caf\u{e9} photos of the long summer/"));
        assert_eq!(r.run(Change::Folder), Err(TAKEN));
        r.name("First.bin");
        r.on(Change::Rename, (0, "Trip/one.bin"), (0, "")).unwrap();
        assert!(has(&mut r, "/Trip/First.bin 9000") && !has(&mut r, "/Trip/one"));
        // its case alone
        r.name("first.bin");
        r.on(Change::Rename, (0, "Trip/First.bin"), (0, ""))
            .unwrap();
        assert!(has(&mut r, "/Trip/first.bin 9000"));
        let before = r.all(0);
        for bad in ["", "a/b", "..", "a:b", "x\u{7}"] {
            r.name(bad);
            let got = r.on(Change::Rename, (0, "Trip/first.bin"), (0, ""));
            assert_eq!(got, Err(BAD_NAME), "{bad:?}");
        }
        r.name("none.txt");
        let got = r.on(Change::Rename, (0, "Trip/first.bin"), (0, ""));
        assert_eq!(got, Err(TAKEN));
        assert_eq!(r.all(0), before);
    }
}

#[test]
fn what_the_device_starts_from_is_never_touched_or_made() {
    let own: &[(&str, &[u8])] = &[
        ("RPSYS/x.txt", b"x"),
        ("RetroPane/wifi/net.txt", b"n"),
        ("RetroPane/bt/device.key", b"k"),
        ("RetroPane/next year/x.bin", b"x"),
        ("rplog/log-01.txt", b"l"),
        ("RetroPane/mine.txt", b"m"),
        ("STARTUP.TXT", b"s"),
        ("APCALA.PAK", b"a"),
        ("mine.txt", b"m"),
        ("Folder/retropane.bin", b"r"),
        ("Folder/RPSYS/y.txt", b"y"),
    ];
    for ex in [false, true] {
        let mut r = Rig::new(image(ex, own), image(ex, &[]));
        let before = r.all(0);
        for f in [
            "RPSYS",
            "RPSYS/x.txt",
            "RetroPane",
            "RetroPane/wifi",
            "RetroPane/wifi/net.txt",
            "RetroPane/bt",
            "RetroPane/bt/device.key",
            "RetroPane/next year",
            "rplog",
            "rplog/log-01.txt",
            "STARTUP.TXT",
            "APCALA.PAK",
        ] {
            r.name("new");
            for c in [Change::Rename, Change::Move, Change::Weigh] {
                assert_eq!(r.on(c, (0, f), (1, "")), Err(NEVER), "{f}");
            }
            assert_eq!(r.on(Change::Copy, (0, f), (1, "")), Err(NEVER), "{f}");
        }
        // nothing put among them, or called as they are
        for to in ["RPSYS", "RetroPane/wifi"] {
            for c in [Change::Copy, Change::Move] {
                assert_eq!(r.on(c, (0, "mine.txt"), (0, to)), Err(NEVER), "{to}");
            }
        }
        for name in ["startup.txt", "RetroPane.BIN", "APNEWA.PAK"] {
            r.name(name);
            let got = r.on(Change::Rename, (0, "mine.txt"), (0, ""));
            assert_eq!(got, Err(NEVER), "{name}");
        }
        for f in ["Folder/retropane.bin", "Folder/RPSYS"] {
            for c in [Change::Copy, Change::Move] {
                assert_eq!(r.on(c, (0, f), (1, "")), Err(NEVER), "{f}");
            }
        }
        assert_eq!((r.all(0), r.all(1)), (before, vec![]));
        // (the same names elsewhere are anyone's)
        r.on(Change::Copy, (0, "RetroPane/mine.txt"), (1, ""))
            .unwrap();
        r.on(Change::Move, (0, "Folder"), (1, "")).unwrap();
    }
}

#[test]
fn another_card_in_its_place_is_never_written_to() {
    for ex in [false, true] {
        let mut r = Rig::new(sd(ex), image(ex, &[]));
        r.slow = true;
        r.mark(Mark::Item, 0, "Trip");
        r.mark(Mark::To, 1, "");
        r.ask(Edit::Go(Change::Copy)).unwrap();
        for _ in 0..15 {
            r.ask(Edit::Step).unwrap();
        }
        let other = image(ex, &[("theirs.txt", b"theirs")]);
        r.cards.on[1] = Some((99, kept(other.clone())));
        let mut got = r.ask(Edit::Step);
        while got.is_ok() {
            got = r.ask(Edit::Step);
        }
        assert_eq!(got, Err(PARTLY));
        assert!(!r.edits.busy());
        assert!(r.device(1).b == other.b, "not a byte of it");
    }
}

#[test]
fn numbered_names_fit() {
    let mut out = [0; NAME_UNITS];
    let mut n = |s: &str, folder, k| {
        let u: Vec<u16> = s.encode_utf16().collect();
        let len = numbered(&u, folder, k, &mut out);
        String::from_utf16(&out[..len]).unwrap()
    };
    assert_eq!(n("a.txt", false, 2), "a (2).txt");
    assert_eq!(n("v1.5", true, 12), "v1.5 (12)");
    assert_eq!(n(".hidden", false, 2), ".hidden (2)");
    let long = format!("{}.txt", "x".repeat(251));
    assert_eq!(n(&long, false, 99).len(), 255);
    let emoji = "\u{1F600}".repeat(127);
    assert!(n(&emoji, false, 2).ends_with(" (2)"));
}
