//! A generated film held against what FFmpeg 8 reads from it (`ffprobe
//! -show_packets -show_data_hash crc32`), and films written here: laced,
//! unfinished, cut, damaged, larger than 4 GB. `RP_FILMS=<folder>` writes
//! those out, to be held against FFmpeg's reading too.

use super::seek::next_cluster;
use super::*;

const FILM: &[u8] = include_bytes!("../data/film.mkv");

fn all(_: Coding) -> bool {
    true
}

/// A frame: its track, time, key and bytes.
type Frame = (u64, Option<i64>, bool, Vec<u8>);

fn frames(mkv: &Mkv, mut file: &[u8], mut walk: Walk) -> Vec<Frame> {
    let bytes = file;
    let mut out = Vec::new();
    while let Some(p) = walk.next(mkv, &mut file) {
        let own = &bytes[p.at as usize..][..p.len as usize];
        out.push((p.track, p.time, p.key, own.to_vec()));
    }
    out
}

fn film(file: &[u8]) -> (Mkv, Vec<Frame>) {
    let mkv = Mkv::open(&mut { file }, &all).unwrap();
    (mkv, frames(&mkv, file, mkv.walk()))
}

fn crc<'a>(bytes: impl IntoIterator<Item = &'a u8>) -> u32 {
    !bytes.into_iter().fold(!0, |c, b| {
        (0..8).fold(c ^ u32::from(*b), |c, _| {
            c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

#[test]
fn every_frame_is_the_one_ffmpeg_reads() {
    let (mkv, got) = film(FILM);
    let (p, s) = (mkv.pictures.unwrap(), mkv.sound.unwrap());
    assert_eq!((p.coding, p.width, p.height), (Coding::Mpeg4, 64, 48));
    assert_eq!((p.each, p.setup.len), (40_000_000, 31));
    assert_eq!((s.coding, s.rate, s.channels), (Coding::Mp3, 22_050, 1));
    assert_eq!(mkv.length, 3_050_000);
    // (its last sound, and how long that lasts)
    assert_eq!(mkv.measure(&mut { FILM }), 3_056_122);
    for (track, count, sum) in [(p.number, 75, PICTURES), (s.number, 117, SOUND)] {
        let of: Vec<_> = got.iter().filter(|f| f.0 == track).collect();
        assert_eq!(of.len(), count);
        assert_eq!(crc(of.iter().flat_map(|f| &f.3)), sum, "track {track}");
    }
    let keys: Vec<_> = (got.iter().filter(|f| f.0 == p.number && f.2))
        .map(|f| f.1)
        .collect();
    assert_eq!(keys, [0, 1_080_000, 2_040_000, 2_960_000].map(Some));
}
const PICTURES: u32 = 0x1C22_CDEA;
const SOUND: u32 = 0x0983_3E69;

/// A box, its size in `long` bytes.
fn sized(id: u32, body: &[u8], long: usize) -> Vec<u8> {
    let mut out: Vec<u8> = id
        .to_be_bytes()
        .into_iter()
        .skip_while(|b| *b == 0)
        .collect();
    out.extend(&num(body.len() as u64, long));
    out.extend(body);
    out
}

fn num(n: u64, long: usize) -> Vec<u8> {
    (n | 1 << (7 * long)).to_be_bytes()[8 - long..].to_vec()
}

fn bx(id: u32, body: &[u8]) -> Vec<u8> {
    sized(id, body, 4)
}

fn whole(id: u32, n: u64) -> Vec<u8> {
    bx(id, &n.to_be_bytes())
}

fn head(kind: &[u8]) -> Vec<u8> {
    bx(EBML, &bx(DOC_TYPE, kind))
}

fn track(number: u64, kind: u64, name: &[u8], more: &[u8]) -> Vec<u8> {
    let parts = [
        whole(0xD7, number),
        whole(0x83, kind),
        bx(0x86, name),
        more.to_vec(),
    ];
    bx(0xAE, &parts.concat())
}

fn two(more: &[u8]) -> Vec<u8> {
    let size = [whole(0xB0, 64), whole(0xBA, 48)].concat();
    let video = track(1, 1, b"V_MPEG4/ISO/ASP", &bx(0xE0, &size));
    let sound = bx(
        0xE1,
        &[bx(0xB5, &22_050f32.to_be_bytes()), whole(0x9F, 1)].concat(),
    );
    let sound = track(2, 2, b"A_MPEG/L3", &[&sound[..], more].concat());
    bx(TRACKS, &[video, sound].concat())
}

/// The film's own numbers: its length (ms).
fn says(length: f64) -> Vec<u8> {
    bx(INFO, &bx(0x4489, &length.to_be_bytes()))
}

/// A block's insides: its track, time, flags and the rest.
fn block(track: u8, time: i16, flags: u8, body: &[u8]) -> Vec<u8> {
    let [a, b] = time.to_be_bytes();
    [&[0x80 | track, a, b, flags], body].concat()
}

fn cluster(ticks: u64, blocks: &[Vec<u8>]) -> Vec<u8> {
    bx(
        CLUSTER,
        &[&whole(TIMESTAMP, ticks)[..], &blocks.concat()].concat(),
    )
}

fn segment(parts: &[Vec<u8>]) -> Vec<u8> {
    [head(b"matroska"), bx(SEGMENT, &parts.concat())].concat()
}

/// Something that looks like nothing else in the file.
fn stuff(seed: u32, len: usize) -> Vec<u8> {
    let mut n = seed.wrapping_mul(0x9E37_79B9) | 1;
    let mut next = || {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (n >> 24) as u8
    };
    (0..len).map(|_| next()).collect()
}

/// `sizes` frames in one block, their sizes written in way `how`.
fn laced(how: u8, sizes: &[usize]) -> (Vec<u8>, Vec<Vec<u8>>) {
    let frames: Vec<_> = (sizes.iter().zip(1..)).map(|(&n, k)| stuff(k, n)).collect();
    let mut body = vec![sizes.len() as u8 - 1];
    for (k, &n) in sizes[..sizes.len() - 1].iter().enumerate() {
        match how {
            1 => {
                body.extend(vec![255; n / 255]);
                body.push((n % 255) as u8);
            }
            3 if k == 0 => body.extend(num(n as u64, 2)),
            3 => {
                let step = n as i64 - sizes[k - 1] as i64;
                let long = if step.abs() < 63 { 1 } else { 3 };
                body.extend(num((step + (1 << (7 * long - 1)) - 1) as u64, long));
            }
            _ => {}
        }
    }
    body.extend(frames.concat());
    (block(2, 5, 0x80 | how << 1, &body), frames)
}

fn out(name: &str, file: &[u8]) {
    if let Ok(folder) = std::env::var("RP_FILMS") {
        std::fs::write(format!("{folder}/{name}"), file).unwrap();
    }
}

#[test]
fn frames_laced_in_any_way_come_out_one_by_one() {
    let odd: &[usize] = &[800, 500, 1000, 1, 255, 510, 254, 256, 3, 40];
    for (how, sizes) in [
        (1, odd),
        (3, odd),
        (2, &[77; 9]),
        (1, &[9, 9]),
        (3, &[9, 200]),
    ] {
        // How long one lasts said, and not.
        for each in [0, 26_122_448] {
            let (b, want) = laced(how, sizes);
            let last = block(2, 400, 0x80, b"after");
            let parts = [
                two(&whole(0x23E383, each)),
                cluster(100, &[bx(SIMPLE, &b), bx(SIMPLE, &last)]),
            ];
            let file = segment(&parts);
            out(&format!("lace{how}-{}-{each}.mkv", sizes.len()), &file);
            let (mkv, got) = film(&file);
            assert_eq!(got.len(), want.len() + 1, "{how}");
            for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(&g.3, w, "{how}: {k}");
                let at = (k as u64 * each / 1000) as i64;
                assert_eq!(g.1, (k == 0 || each > 0).then_some(at), "{how}: {k}");
            }
            assert_eq!(mkv.early, 105_000);
            assert_eq!(got.last().unwrap().1, Some(395_000));
        }
    }
}

#[test]
fn a_lace_whose_sizes_lie_costs_its_block_alone() {
    let mut wrong = vec![
        // More than the block has, less than nothing, no end of 255s.
        vec![2, 255, 255, 10, 5, 1, 2, 3],
        vec![1, 255, 255, 255],
    ];
    let mut steps = vec![2];
    steps.extend(num(5, 1));
    steps.extend(num(0, 1));
    steps.extend([1; 40]);
    wrong.push(steps);
    for (how, body) in [(1, &wrong[0]), (1, &wrong[1]), (3, &wrong[2])] {
        let good = bx(SIMPLE, &block(1, 9, 0x80, b"good"));
        let bad = bx(SIMPLE, &block(2, 0, how << 1, body));
        let file = segment(&[two(&[]), cluster(0, &[bad, good])]);
        let (_, got) = film(&file);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].3, b"good");
    }
}

/// Clusters of ten pictures and ten sounds, 400 ms each, a key picture first
/// in every other one.
fn clusters(count: u32) -> Vec<Vec<u8>> {
    let one = |c: u32| {
        let blocks = (0..10).flat_map(|k| {
            let (key, t) = (c.is_multiple_of(2) && k == 0, k as i16 * 40);
            let v = stuff(c * 100 + k, 60 + k as usize);
            let v = if k % 3 == 1 {
                // In a group, which says otherwise what it is built on.
                let b = bx(0xA1, &block(1, t, 0, &v));
                bx(GROUP, &[b, whole(0x9B, 40), bx(0xFB, &[0xD8])].concat())
            } else {
                bx(SIMPLE, &block(1, t, u8::from(key) << 7, &v))
            };
            [
                v,
                bx(SIMPLE, &block(2, t + 7, 0x80, &stuff(c * 100 + k + 50, 30))),
            ]
        });
        cluster(u64::from(c) * 400, &blocks.collect::<Vec<_>>())
    };
    (0..count).map(one).collect()
}

#[test]
fn a_block_in_a_group_is_a_key_unless_it_names_another() {
    let of = |more: &[u8]| {
        bx(
            GROUP,
            &[&bx(0xA1, &block(1, 0, 0, b"x"))[..], more].concat(),
        )
    };
    let file = segment(&[two(&[]), cluster(0, &[of(&[]), of(&bx(0xFB, &[0xD8]))])]);
    let (_, got) = film(&file);
    assert_eq!(got.iter().map(|f| f.2).collect::<Vec<_>>(), [true, false]);
}

/// The same film, its boxes' sizes not known: as a recorder leaves it that
/// was never stopped.
fn unfinished(count: u32) -> Vec<u8> {
    let open = |b: &[u8]| [&b[..4], &[0x01], &[0xFF; 7], &b[8..]].concat();
    let all = [two(&[])]
        .into_iter()
        .chain(clusters(count).into_iter().map(|c| open(&c)));
    let all: Vec<_> = all.collect();
    [head(b"matroska"), open(&bx(SEGMENT, &all.concat()))].concat()
}

#[test]
fn an_unfinished_film_is_the_same_film() {
    let done = segment(&[&[two(&[])][..], &clusters(20)].concat());
    let open = unfinished(20);
    out("done.mkv", &done);
    out("unfinished.mkv", &open);
    let ((_, want), (b, got)) = (film(&done), film(&open));
    assert_eq!(want.len(), 400);
    assert_eq!(got, want);
    // (it says no length: by its last sound)
    assert_eq!(b.length, 19 * 400_000 + 367_000);
    // A place is found in both, with no index in either.
    for file in [&done, &open] {
        let (mkv, all) = film(file);
        for t in (0..8_000_000).step_by(37_000) {
            let (walk, at) = mkv.key(&mut &file[..], 1, t).unwrap();
            assert_eq!(at, t.min(7_967_000) / 800_000 * 800_000);
            let from = frames(&mkv, file, walk);
            assert_eq!(from, all[all.len() - from.len()..]);
            assert_eq!((from[0].0, from[0].1, from[0].2), (1, Some(at), true));
        }
    }
}

#[test]
fn a_film_cut_anywhere_plays_to_its_last_whole_block() {
    for file in [
        segment(&[&[two(&[])][..], &clusters(3)].concat()),
        unfinished(3),
    ] {
        let (_, want) = film(&file);
        for cut in 0..file.len() {
            let Ok(mkv) = Mkv::open(&mut &file[..cut], &all) else {
                assert!(cut < 400, "{cut}");
                continue;
            };
            let got = frames(&mkv, &file[..cut], mkv.walk());
            assert_eq!(got, want[..got.len()], "{cut}");
            // Every block before the cut is there: none is over 90 bytes.
            let more = frames(&mkv, &file[..(cut + 90).min(file.len())], mkv.walk());
            assert!(got.len() + 2 >= more.len(), "{cut}");
        }
    }
}

/// An index of `places` (time, track, place from the segment's start).
fn cues(places: &[(u64, u64, u64)]) -> Vec<u8> {
    let one = |&(t, track, at): &_| {
        let to = [whole(0xF7, track), whole(0xF1, at)].concat();
        bx(0xBB, &[whole(0xB3, t), bx(0xB7, &to)].concat())
    };
    bx(CUES, &places.iter().map(one).collect::<Vec<_>>().concat())
}

/// A list of one place.
fn list(id: u32, at: u64) -> Vec<u8> {
    let one = [bx(0x53AB, &id.to_be_bytes()), whole(0x53AC, at)].concat();
    bx(SEEK_HEAD, &bx(0x4DBB, &one))
}

/// A film with its index at the end, `shift` added to every place in it.
fn indexed(count: u32, shift: u64) -> Vec<u8> {
    let clusters = clusters(count);
    let start = (list(CUES, 0).len() + two(&[]).len()) as u64;
    let (mut at, mut places) = (start, Vec::new());
    for (k, c) in clusters.iter().enumerate() {
        if k % 2 == 0 {
            places.push((k as u64 * 400, 1, at + shift));
        }
        at += c.len() as u64;
    }
    segment(&[&[list(CUES, at), two(&[])][..], &clusters, &[cues(&places)]].concat())
}

/// Counts what is read, and how far back.
struct Counted<'a>(&'a [u8], usize, u64);

impl Source for Counted<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.1 += 1;
        self.2 = self.2.min(at);
        self.0.read(at, out)
    }
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
}

#[test]
fn an_index_is_searched_where_it_lies() {
    let file = indexed(2000, 0);
    out("indexed.mkv", &file);
    let (mkv, all) = film(&file);
    assert_eq!(all.len(), 40_000);
    assert!(mkv.cues.is_some());
    let mut most = 0;
    for t in (0..800_000_000).step_by(7_777_777) {
        let mut f = Counted(&file, 0, 0);
        let (mut walk, at) = mkv.key(&mut f, 1, t).unwrap();
        assert_eq!(at, t / 800_000 * 800_000);
        assert_eq!(walk.next(&mkv, &mut f).unwrap().time, Some(at));
        most = most.max(f.1);
    }
    // 1,000 places in ten halvings, then the frames from the key on.
    assert!(most < 60, "{most} reads");
}

#[test]
fn an_index_that_lies_is_not_followed() {
    let file = indexed(200, 13);
    let (mkv, _) = film(&file);
    assert!(mkv.cues.is_some());
    for t in [0, 5_000_000, 41_300_000, 79_990_000] {
        let (_, at) = mkv.key(&mut &file[..], 1, t).unwrap();
        assert_eq!(at, t / 800_000 * 800_000);
    }
}

#[test]
fn an_index_of_wrong_times_costs_little() {
    // Every place in it names the film's end.
    let clusters = clusters(2000);
    let before = two(&[]).len() + clusters[..1999].concat().len();
    let places: Vec<_> = (0..1000).map(|k| (k * 800, 1, before as u64)).collect();
    let file = segment(&[&[two(&[])][..], &[cues(&places)], &clusters].concat());
    let (mut mkv, _) = film(&file);
    let shift = cues(&places).len() as u64;
    mkv.base += shift;
    let mut f = Counted(&file, 0, 0);
    assert_eq!(mkv.key(&mut f, 1, 5_000_000).unwrap().1, 4_800_000);
    assert!(f.1 < 300, "{} reads", f.1);
}

#[test]
fn an_index_may_hold_what_looks_like_a_place() {
    let clusters = clusters(100);
    let start = two(&[]).len() as u64;
    let each: Vec<_> = clusters.iter().map(Vec::len).collect();
    let point = |k: usize| {
        let at = start + each[..k].iter().sum::<usize>() as u64;
        let to = [whole(0xF7, 1), whole(0xF1, at)].concat();
        let fake = bx(0xEC, &[0xBB, 0x83, 0xB3, 0x81, 0, 0, 0]);
        let k = k as u64 * 400;
        bx(0xBB, &[whole(0xB3, k), bx(0xB7, &to), fake].concat())
    };
    let index = bx(
        CUES,
        &(0..50).flat_map(|k| point(k * 2)).collect::<Vec<_>>(),
    );
    let file = segment(&[&[two(&[])][..], &clusters, &[index]].concat());
    let (mut mkv, _) = film(&file);
    let end = file.len() as u64;
    let body = file
        .windows(4)
        .rposition(|w| w == CUES.to_be_bytes())
        .unwrap() as u64
        + 8;
    mkv.cues = Some((body, end));
    for t in (0..40_000_000).step_by(799_999) {
        let (_, time) = mkv.indexed(&mut &file[..], 1, t).unwrap();
        assert_eq!(time, t / 800_000 * 800_000);
    }
}

/// Clusters of ten 4 KB pictures; keys first in the ones `key` names.
fn heavy(count: u32, key: fn(u32) -> bool) -> Vec<u8> {
    let one = |c: u32| {
        let of = |k: u32| {
            let first = u8::from(k == 0 && key(c)) << 7;
            bx(
                SIMPLE,
                &block(1, k as i16 * 40, first, &vec![c as u8; 4096]),
            )
        };
        cluster(u64::from(c) * 400, &(0..10).map(of).collect::<Vec<_>>())
    };
    segment(&[&[two(&[])][..], &(0..count).map(one).collect::<Vec<_>>()].concat())
}

#[test]
fn a_key_far_back_is_looked_for_no_further_back_than_need_be() {
    let file = heavy(400, |c| c % 40 == 0);
    let (mkv, _) = film(&file);
    let mut f = Counted(&file, 0, u64::MAX);
    assert_eq!(mkv.key(&mut f, 1, 143_900_000).unwrap().1, 128_000_000);
    let each = file.len() as u64 / 400;
    assert!(f.2 > 250 * each, "back to {}", f.2 / each);
}

#[test]
fn without_an_index_a_place_is_found_by_halving() {
    let file = heavy(400, |c| c % 5 == 0);
    let (mkv, _) = film(&file);
    for t in (0..160_000_000).step_by(9_999_999) {
        let mut f = Counted(&file, 0, 0);
        assert_eq!(mkv.key(&mut f, 1, t).unwrap().1, t / 2_000_000 * 2_000_000);
        assert!(f.1 < 1_100, "{t}: {} reads", f.1);
    }
}

#[test]
fn clusters_before_the_place_are_passed_whole() {
    // As most films are: five seconds in one, hundreds of frames.
    let one = |c: u32| {
        let of = |k: u32| {
            bx(
                SIMPLE,
                &block(1, k as i16 * 10, u8::from(k == 0) << 7, &[5; 500]),
            )
        };
        cluster(u64::from(c) * 5000, &(0..500).map(of).collect::<Vec<_>>())
    };
    let file = segment(&[&[two(&[])][..], &(0..40).map(one).collect::<Vec<_>>()].concat());
    let (mkv, _) = film(&file);
    for c in 0..40 {
        let mut f = Counted(&file, 0, 0);
        let at = i64::from(c) * 5_000_000;
        assert_eq!(mkv.key(&mut f, 1, at + 30_000).unwrap().1, at);
        assert!(f.1 < 1_300, "{c}: {} reads", f.1);
    }
}

#[test]
fn a_film_that_ends_in_nothing_is_not_searched_to_its_end() {
    let mut file = segment(&[&[two(&[])][..], &clusters(100)].concat());
    file.resize(64 << 20, 0);
    let (mkv, _) = film(&file);
    let mut f = Counted(&file, 0, 0);
    assert_eq!(mkv.key(&mut f, 1, 30_000_000).unwrap().1, 29_600_000);
    assert_eq!(mkv.measure(&mut f), 39_967_000);
    assert!(f.1 < 80_000, "{} reads", f.1);
}

#[test]
fn the_next_cluster_is_found_wherever_it_lies() {
    let blocks = |t: u64| cluster(t, &[bx(SIMPLE, &block(1, 0, 0x80, b"good"))]);
    for gap in 0..1100 {
        // (what looks like a cluster is no more than its name)
        let fake = [&CLUSTER.to_be_bytes()[..], &[0x84, 0, 0, 0, 0]].concat();
        let lost = [vec![0; gap], fake, vec![0; 20]].concat();
        let file = segment(&[two(&[]), blocks(0), lost, blocks(40)]);
        let (mkv, _) = film(&file);
        let mut f = Counted(&file, 0, 0);
        let mut walk = mkv.walk();
        assert_eq!(walk.next(&mkv, &mut f).unwrap().time, Some(0));
        // From inside the gap, where the first byte makes no sense.
        let mut met = Vec::new();
        while let Some(p) = walk.next(&mkv, &mut f) {
            met.push(p.time);
        }
        assert_eq!(met, [Some(40_000)], "{gap}");
    }
    let name = CLUSTER.to_be_bytes();
    let real = |file: &[u8]| next_cluster(&mut { file }, 0, 600);
    assert_eq!(
        real(&[&[0; 9][..], &name, &[0x84, 0, 0, 0, 0]].concat()),
        None
    );
    assert_eq!(
        real(&[&[0; 9][..], &name, &[0x84, 0xE7, 0x81, 0, 0]].concat()),
        Some(9)
    );
}

#[test]
fn past_a_damaged_block_its_cluster_is_not_searched() {
    let bad = bx(SIMPLE, &vec![7; 300_000]);
    let blocks = [vec![0; 9], bad];
    let good = cluster(40, &[bx(SIMPLE, &block(1, 0, 0x80, b"good"))]);
    let file = segment(&[says(80.0), two(&[]), cluster(0, &blocks), good]);
    let mut f = Counted(&file, 0, 0);
    let mkv = Mkv::open(&mut f, &all).unwrap();
    assert_eq!(mkv.walk().next(&mkv, &mut f).unwrap().len, 4);
    assert!(f.1 < 200, "{} reads", f.1);
}

#[test]
fn a_place_before_the_first_key_is_the_first_key() {
    let late = |k: i16, key: bool| bx(SIMPLE, &block(1, k * 40, u8::from(key) << 7, b"picture"));
    let first = bx(SIMPLE, &block(2, 0, 0x80, b"sound"));
    let c = cluster(0, &[first, late(1, false), late(2, true), late(3, false)]);
    let file = segment(&[two(&[]), c]);
    let (mkv, _) = film(&file);
    assert_eq!(mkv.key(&mut &file[..], 1, 10_000).unwrap().1, 80_000);
}

/// A film of 1 MB clusters, 6 GB in all, its pictures all one byte.
struct Large {
    head: Vec<u8>,
    end: Vec<u8>,
    count: u64,
    reads: usize,
}

const EACH: u64 = 1 << 20;

impl Large {
    fn new(count: u64, index: bool) -> Self {
        let start = 1000;
        let end = if index {
            let place = |k| (k * 1000, 1, start + k * EACH);
            cues(&(0..count).map(place).collect::<Vec<_>>())
        } else {
            vec![]
        };
        let mut inside = [list(CUES, start + count * EACH), two(&[])].concat();
        let fill = vec![0; start as usize - inside.len() - 5];
        inside.extend(bx(0xEC, &fill));
        let head = [
            head(b"matroska"),
            sized(SEGMENT, &[], 8)[..4].to_vec(),
            num(start + count * EACH + end.len() as u64, 8),
            inside,
        ];
        Self {
            head: head.concat(),
            end,
            count,
            reads: 0,
        }
    }

    fn byte(&self, at: u64) -> u8 {
        let head = self.head.len() as u64;
        if at < head {
            return self.head[at as usize];
        }
        let (k, n) = ((at - head) / EACH, (at - head) % EACH);
        if k >= self.count {
            return self.end[(at - head - self.count * EACH) as usize];
        }
        let time = whole(TIMESTAMP, k * 1000);
        let first = 8 + time.len() as u64;
        let len = (EACH - first - 5) as usize;
        let c = [
            &CLUSTER.to_be_bytes()[..],
            &num(EACH - 8, 4),
            &time,
            &[SIMPLE as u8],
            &num(len as u64, 4),
            &block(1, 0, 0x80, &[]),
        ];
        *c.concat().get(n as usize).unwrap_or(&0x55)
    }
}

impl Source for Large {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.reads += 1;
        assert!(self.reads < 200_000);
        if at + out.len() as u64 > self.size() {
            return false;
        }
        // (that byte is most of it)
        let n = (at.saturating_sub(self.head.len() as u64)) % EACH;
        if at > self.head.len() as u64
            && n > 64
            && n + (out.len() as u64) < EACH
            && at + (out.len() as u64) < self.head.len() as u64 + self.count * EACH
        {
            out.fill(0x55);
            return true;
        }
        for (k, b) in out.iter_mut().enumerate() {
            *b = self.byte(at + k as u64);
        }
        true
    }
    fn size(&self) -> u64 {
        self.head.len() as u64 + self.count * EACH + self.end.len() as u64
    }
}

#[test]
fn a_film_of_six_gigabytes_is_read_to_its_end() {
    for index in [true, false] {
        let mut f = Large::new(6000, index);
        assert!(f.size() > 5 << 30);
        let mkv = Mkv::open(&mut f, &all).unwrap();
        assert_eq!(mkv.cues.is_some(), index);
        let (mut walk, mut count) = (mkv.walk(), 0);
        while let Some(p) = walk.next(&mkv, &mut f) {
            assert_eq!(p.time, Some(count * 1_000_000));
            count += 1;
        }
        assert_eq!(count, 6000);
        for t in [0, 700_500_000, 1_500_000_000, 5_999_000_001] {
            f.reads = 0;
            let (mut walk, at) = mkv.key(&mut f, 1, t).unwrap();
            assert_eq!(at, t / 1_000_000 * 1_000_000);
            assert!(walk.next(&mkv, &mut f).unwrap().at > t as u64 / 1_000_000 * EACH);
            assert!(f.reads < if index { 60 } else { 12_000 }, "{}", f.reads);
        }
        f.reads = 0;
        assert_eq!(mkv.measure(&mut f), 5_999_000_000);
    }
}

#[test]
fn damage_costs_its_own_cluster() {
    for open in [false, true] {
        let file = if open {
            unfinished(12)
        } else {
            segment(&[&[two(&[])][..], &clusters(12)].concat())
        };
        let (_, want) = film(&file);
        let starts = file.windows(4).enumerate();
        let starts: Vec<_> = starts
            .filter(|(_, w)| *w == CLUSTER.to_be_bytes())
            .map(|(k, _)| k)
            .collect();
        assert_eq!(starts.len(), 12);
        for (from, len) in [(0, 4), (40, 30), (300, 500)] {
            let mut bad = file.clone();
            bad[starts[5] + from..][..len].fill(0);
            let (_, got) = film(&bad);
            let near = |f: &&Frame| !(2_000_000..2_400_000).contains(&f.1.unwrap());
            let far = |all: &[Frame]| all.iter().filter(near).cloned().collect::<Vec<_>>();
            assert_eq!(far(&got), far(&want), "{open} {from}");
        }
    }
}

#[test]
fn the_sound_that_plays_is_taken_and_a_locked_film_said() {
    let sound = |n, name: &[u8], default| track(n, 2, name, &whole(0x88, default));
    let tracks = [
        sound(2, b"A_DTS", 1),
        sound(3, b"A_AC3", 0),
        sound(4, b"A_MPEG/L3", 0),
    ];
    let c = cluster(0, &[bx(SIMPLE, &block(3, 0, 0x80, b"x"))]);
    let file = segment(&[bx(TRACKS, &tracks.concat()), c.clone()]);
    let picked = |plays: &dyn Fn(Coding) -> bool| {
        let mkv = Mkv::open(&mut &file[..], plays).unwrap();
        mkv.sound.unwrap().number
    };
    assert_eq!(picked(&all), 2);
    assert_eq!(picked(&|c| c != Coding::Dts), 3);
    assert_eq!(picked(&|c| c == Coding::Mp3), 4);
    assert_eq!(picked(&|_| false), 2);
    // The one the file prefers, though another is first.
    let tracks = [sound(5, b"A_AC3", 0), sound(6, b"A_AC3", 1)];
    let other = segment(&[bx(TRACKS, &tracks.concat()), c.clone()]);
    let mkv = Mkv::open(&mut &other[..], &all).unwrap();
    assert_eq!(mkv.sound.unwrap().number, 6);

    let changed = |how: &[u8]| bx(0x6D80, &bx(0x6240, how));
    let one = |how: &[u8]| {
        let t = track(1, 1, b"V_MPEG2", &changed(how));
        let file = segment(&[bx(TRACKS, &t), c.clone()]);
        Mkv::open(&mut &file[..], &all).map(|m| m.pictures.unwrap())
    };
    assert_eq!(one(&whole(0x5033, 1)).unwrap_err(), Error::Locked);
    assert_eq!(
        one(&bx(0x5034, &whole(0x4254, 0))).unwrap().kept,
        Kept::Packed
    );
    let strip = |lead: &[u8]| bx(0x5034, &[whole(0x4254, 3), bx(0x4255, lead)].concat());
    let p = one(&strip(&[0, 0, 1])).unwrap();
    assert_eq!((p.kept, p.lead.bytes()), (Kept::Plain, &[0, 0, 1][..]));
    assert_eq!(one(&strip(&[7; 17])).unwrap().kept, Kept::Packed);
}

#[test]
fn windows_own_descriptions_say_what_a_track_is() {
    let mut picture = [0; 44];
    picture[16..20].copy_from_slice(b"DIV3");
    picture[40..].copy_from_slice(b"more");
    let video = track(1, 1, b"V_MS/VFW/FOURCC", &bx(0x63A2, &picture));
    let wave =
        b"\x61\x01\x02\x00\x44\xAC\x00\x00\x40\x1F\x00\x00\x73\x01\x10\x00\x04\x00\x01\x02\x03\x04";
    let sound = track(2, 2, b"A_MS/ACM", &bx(0x63A2, wave));
    let file = segment(&[bx(TRACKS, &[video, sound].concat()), clusters(1).remove(0)]);
    let (mkv, _) = film(&file);
    let (p, s) = (mkv.pictures.unwrap(), mkv.sound.unwrap());
    let bytes = |s: Setup| &file[s.at as usize..][..s.len as usize];
    assert_eq!(
        (p.coding, bytes(p.setup)),
        (Coding::Letters(*b"DIV3"), &b"more"[..])
    );
    assert_eq!(
        (s.coding, bytes(s.setup)),
        (Coding::Wave(0x161), &[1, 2, 3, 4][..])
    );
    assert_eq!((s.rate, s.channels, s.bits), (44_100, 2, 16));
    assert_eq!(
        s.wave,
        Wave {
            speed: 8000,
            block: 371
        }
    );
}

#[test]
fn an_old_aac_is_described_by_its_name() {
    let of = |name: &[u8]| {
        let sound = bx(
            0xE1,
            &[bx(0xB5, &48_000f64.to_be_bytes()), whole(0x9F, 2)].concat(),
        );
        let file = segment(&[
            bx(TRACKS, &track(2, 2, name, &sound)),
            clusters(1).remove(0),
        ]);
        film(&file).0.sound.unwrap().aac()
    };
    assert_eq!(of(b"A_AAC/MPEG4/LC"), Some([0x11, 0x90]));
    assert_eq!(of(b"A_AAC/MPEG2/MAIN"), Some([0x09, 0x90]));
    assert_eq!(of(b"A_AC3"), None);
}

#[test]
fn what_is_none_is_said_to_be_none() {
    let open = |f: &[u8]| Mkv::open(&mut { f }, &all).map(|_| ());
    assert_eq!(open(b""), Err(Error::Read));
    assert_eq!(open(b"RIFF....AVI LIST"), Err(Error::Kind));
    assert_eq!(
        open(&[head(b"other"), segment(&[two(&[])])].concat()),
        Err(Error::Kind)
    );
    assert_eq!(open(&head(b"matroska")), Err(Error::Broken));
    assert_eq!(open(&segment(&[clusters(1).remove(0)])), Err(Error::Broken));
    assert_eq!(
        open(&[head(b"webm"), bx(SEGMENT, &two(&[]))].concat()),
        Ok(())
    );
    assert!(Mkv::is(FILM) && !Mkv::is(b"FLV\x01"));
}

/// A film that is still coming: what has not come can't be read.
struct Coming<'a>(&'a [u8], u64);

impl Source for Coming<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        at + out.len() as u64 <= self.1 && self.0.read(at, out)
    }
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
}

#[test]
fn a_walk_waits_for_a_film_that_is_still_coming() {
    let (laced, _) = laced(3, &[300, 20, 500]);
    let more = cluster(8000, &[bx(SIMPLE, &laced)]);
    let file = segment(&[&[two(&[])][..], &clusters(3), &[more]].concat());
    let (mkv, want) = film(&file);
    let mut f = Coming(&file, 0);
    let (mut walk, mut got) = (mkv.walk(), 0);
    while f.1 < file.len() as u64 {
        f.1 += 1;
        while let Some(met) = walk.step(&mkv, &mut f) {
            if let Some(p) = met {
                assert_eq!(
                    (Some(p.time), p.len as usize),
                    (Some(want[got].1), want[got].3.len())
                );
                got += 1;
            }
        }
    }
    assert_eq!(got, want.len());
}

/// Refuses a film that is read more than it should be.
struct Held<'a>(&'a [u8], u32);

impl Source for Held<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.1 += 1;
        assert!(self.1 < 200_000, "read without end");
        assert!(out.len() <= 256);
        self.0.read(at, out)
    }
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
}

fn used(file: &[u8]) -> usize {
    let mut f = Held(file, 0);
    let Ok(mkv) = Mkv::open(&mut f, &all) else {
        return 0;
    };
    let (mut walk, mut met) = (mkv.walk(), 0);
    while let Some(p) = walk.next(&mkv, &mut f) {
        assert!(p.len > 0 && p.at + u64::from(p.len) <= file.len() as u64);
        met += 1;
    }
    for t in [-5, 0, 1_700_000, i64::MAX] {
        if let Some((mut walk, at)) = mkv.key(&mut f, 1, t) {
            assert_eq!(walk.next(&mkv, &mut f).unwrap().time, Some(at));
        }
    }
    let _ = mkv.measure(&mut f);
    met
}

#[test]
fn thousands_of_damaged_films_end() {
    let (l1, _) = laced(1, &[600, 20, 255, 9]);
    let (l3, _) = laced(3, &[300, 20, 500, 9]);
    let more = cluster(3000, &[bx(SIMPLE, &l1), bx(SIMPLE, &l3)]);
    let odd = segment(&[&[two(&[])][..], &clusters(4), &[more]].concat());
    let films = [FILM.to_vec(), indexed(6, 0), unfinished(5), odd];
    let (mut n, mut played) = (12_345u32, 0);
    let mut next = |below: usize| {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (n >> 8) as usize % below
    };
    for round in 0..8000 {
        let mut film = films[round % films.len()].clone();
        for _ in 0..=next(6) {
            // Half of it in the header, where most of the sizes are.
            let within = if next(2) == 0 { 700 } else { film.len() };
            let at = next(within.min(film.len()));
            match next(5) {
                0 => film[at] = next(256) as u8,
                1 => film[at] ^= 1 << next(8),
                2 => film[at..].iter_mut().take(8).for_each(|b| *b = 0xFF),
                3 => film.truncate(at.max(60)),
                _ => {
                    let cut = (at + 1 + next(40)).min(film.len());
                    film.drain(at..cut);
                }
            }
        }
        played += usize::from(used(&film) > 0);
    }
    // Most still play, in part or whole.
    assert!(played > 4000, "{played}");
}

#[test]
fn a_file_of_empty_boxes_ends() {
    let filled = [segment(&[two(&[])]), [0x80 | 0x6B, 0x80].repeat(200_000)].concat();
    let mut f = Held(&filled, 0);
    let mkv = Mkv::open(&mut f, &all).unwrap();
    assert_eq!(mkv.walk().next(&mkv, &mut f), None);
}

#[test]
fn an_opened_film_and_a_walk_are_small() {
    let both = size_of::<Mkv>() + size_of::<Walk>();
    assert!(both <= 512, "{both} bytes");
}

#[test]
fn a_description_is_read_from_its_place() {
    let (mkv, _) = film(FILM);
    let setup = mkv.pictures.unwrap().setup;
    let mut b = [0; 128];
    assert_eq!(setup.read(&mut { FILM }, &mut b), 31);
    assert_eq!(b[..31], FILM[setup.at as usize..][..31]);
    assert_eq!(setup.read(&mut { FILM }, &mut b[..8]), 8);
    assert_eq!(setup.read(&mut &FILM[..99], &mut b), 0);
}

#[test]
fn a_search_ends_after_a_second_or_so() {
    // A film of one key picture, and a place 20 MB after it.
    let file = heavy(500, |c| c == 0);
    let (mkv, _) = film(&file);
    let mut f = Counted(&file, 0, u64::MAX);
    assert_eq!(mkv.key(&mut f, 1, 199_000_000).map(|k| k.1), None);
    assert!(
        f.1 < 12_100 && f.2 > 1 << 20,
        "{} reads, back to {}",
        f.1,
        f.2
    );
    // From where it is, the player goes on; near the start it is found.
    assert_eq!(mkv.key(&mut f, 1, 8_000_000).unwrap().1, 0);
}

#[test]
fn an_index_that_stops_early_is_not_believed_past_its_end() {
    let clusters = clusters(400);
    let start = two(&[]).len() as u64;
    let index = cues(&[(0, 1, start)]);
    let file = segment(&[&[two(&[])][..], &clusters, std::slice::from_ref(&index)].concat());
    let (mut mkv, _) = film(&file);
    mkv.cues = Some(((file.len() - index.len() + 8) as u64, file.len() as u64));
    let find = |t| mkv.key(&mut &file[..], 1, t).unwrap().1;
    assert_eq!(find(100_000_000), 100_000_000);
    assert_eq!(find(5_000_000), 0);
}

#[test]
fn a_place_inside_a_cluster_is_gone_to_at_once() {
    // Two keys in one cluster of hundreds of frames.
    let of = |k: u32| {
        bx(
            SIMPLE,
            &block(
                1,
                k as i16 * 10,
                u8::from(k.is_multiple_of(250)) << 7,
                &[5; 90],
            ),
        )
    };
    let c = cluster(0, &(0..500).map(of).collect::<Vec<_>>());
    let inside = whole(TIMESTAMP, 0).len() + 250 * of(1).len();
    let start = two(&[]).len() as u64;
    for (inside, most) in [(inside as u64, 40), (inside as u64 + 1, 600)] {
        let to = [whole(0xF7, 1), whole(0xF1, start), whole(0xF0, inside)].concat();
        let index = bx(
            CUES,
            &bx(0xBB, &[whole(0xB3, 2500), bx(0xB7, &to)].concat()),
        );
        let file = segment(&[two(&[]), c.clone(), index.clone()]);
        let (mut mkv, _) = film(&file);
        mkv.cues = Some(((file.len() - index.len() + 8) as u64, file.len() as u64));
        let mut f = Counted(&file, 0, 0);
        let (mut walk, at) = mkv.key(&mut f, 1, 4_000_000).unwrap();
        assert_eq!(at, 2_500_000);
        assert_eq!(walk.next(&mkv, &mut f).unwrap().time, Some(at));
        assert!(f.1 < most, "{} reads", f.1);
    }
}

#[test]
fn a_sound_is_found_to_the_frame() {
    let sounds = track(2, 2, b"A_FLAC", &[]);
    let of = |k: u32| bx(SIMPLE, &block(2, k as i16 * 100, 0x80, &stuff(k, 40)));
    let c = cluster(0, &(0..50).map(of).collect::<Vec<_>>());
    let tracks = bx(TRACKS, &sounds);
    let index = cues(&[(0, 2, tracks.len() as u64)]);
    let file = segment(&[tracks, c, index.clone()]);
    let (mut mkv, _) = film(&file);
    mkv.cues = Some(((file.len() - index.len() + 8) as u64, file.len() as u64));
    let (mut walk, at) = mkv.key(&mut &file[..], 2, 3_333_000).unwrap();
    assert_eq!(at, 3_300_000);
    assert_eq!(walk.next(&mkv, &mut &file[..]).unwrap().time, Some(at));
}

#[test]
fn a_broadcast_s_length_is_its_own() {
    // Its writer counted from the broadcast's start, an hour before.
    let of = |c: u64| cluster(3_600_000 + c * 400, &[bx(SIMPLE, &block(1, 0, 0x80, b"x"))]);
    let file = segment(&[says(3_604_000.0), two(&[]), of(0), of(5), of(9)]);
    let (mkv, got) = film(&file);
    assert_eq!((got[0].1, mkv.length), (Some(0), 3_600_000));
}

/// Against the PC's own floating point.
#[test]
fn floating_point_numbers_are_read_in_integers() {
    let some = [
        0.0,
        0.04,
        0.12,
        0.5,
        1.0,
        23.976,
        29.97,
        1033.6,
        22_050.0,
        1e9,
        1e18,
        1e300,
        -3.0,
        1e-300,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
        f64::MIN_POSITIVE,
    ];
    let many = (0..20_000u32).map(|k| f64::from(k) * 0.04);
    for v in some.into_iter().chain(many) {
        for by in [1, 1000, 1_000_000] {
            let (got, want) = (crate::times(v.to_bits(), by), (v * by as f64) as u64);
            // (the PC's product may round to a hair below a whole number, as
            // for 1033.6 times 1000; past 53 bits it has gaps)
            let exact = v * by as f64;
            let near = got.abs_diff(want) <= want >> 50
                || (got == want + 1 && got as f64 - exact <= exact * f64::EPSILON);
            assert!(near, "{v} times {by}: {got}, not {want}");
        }
    }
}
