//! Two generated films held against what FFmpeg 8 reads from them, and
//! films written here: cut, damaged, larger than 4 GB, with an index that
//! lies. `RP_FILMS=<folder>` writes some out, to be held against FFmpeg's
//! reading too.

use super::*;

const FILM: &[u8] = include_bytes!("../data/film.flv");
const OLD: &[u8] = include_bytes!("../data/old.flv");

/// A frame: its stream, time, key and bytes.
type Frame = (Stream, i64, bool, Vec<u8>);

fn frames(flv: &Flv, mut file: &[u8], mut walk: Walk) -> Vec<Frame> {
    let bytes = file;
    let mut out = Vec::new();
    while let Some(p) = walk.next(flv, &mut file) {
        let own = &bytes[p.at as usize..][..p.len as usize];
        out.push((p.stream, p.time, p.key, own.to_vec()));
    }
    out
}

fn film(file: &[u8]) -> (Flv, Vec<Frame>) {
    let flv = Flv::open(&mut { file }).unwrap();
    (flv, frames(&flv, file, flv.walk()))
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
    for (file, sums, counts, first) in [
        (FILM, [0x0ACA_0A07, 0x303A_DD2C], [75, 66], 0),
        (OLD, [0x88DA_459F, 0x0983_3E69], [75, 117], 50_000),
    ] {
        let (_, got) = film(file);
        for (k, stream) in [Stream::Video, Stream::Sound].into_iter().enumerate() {
            let of: Vec<_> = got.iter().filter(|f| f.0 == stream).collect();
            assert_eq!(of.len(), counts[k]);
            assert_eq!(crc(of.iter().flat_map(|f| &f.3)), sums[k]);
        }
        let keys = got.iter().filter(|f| f.0 == Stream::Video && f.2);
        assert_eq!(
            keys.map(|f| f.1).collect::<Vec<_>>(),
            [0, 1_000_000, 2_000_000].map(|t| t + first)
        );
    }
    let (new, _) = film(FILM);
    let (p, s) = (new.pictures.unwrap(), new.sound.unwrap());
    assert_eq!(
        (p.coding, p.width, p.height, p.each),
        (Coding::Avc, 64, 48, 40_000)
    );
    let setup = &FILM[p.setup.at as usize..][..p.setup.len as usize];
    assert_eq!((setup[0], p.setup.len), (1, 45));
    assert_eq!((s.coding, s.setup.len), (Coding::Aac, 5));
    assert_eq!((new.length, new.told.places.1), (3_080_000, 3));
    let (old, _) = film(OLD);
    let (p, s) = (old.pictures.unwrap(), old.sound.unwrap());
    assert_eq!((p.coding, s.coding), (Coding::Sorenson, Coding::Mp3));
    assert_eq!((s.rate, s.channels, s.bits), (22_050, 1, 16));
    assert_eq!((old.length, old.told.places.1), (3_050_000, 0));
}

fn tag(kind: u8, time: u32, body: &[u8]) -> Vec<u8> {
    let len = body.len() as u32;
    let [high, t @ ..] = time.to_be_bytes();
    let head = [&[kind], &len.to_be_bytes()[1..], &t, &[high, 0, 0, 0]].concat();
    [&head, body, &(len + 11).to_be_bytes()].concat()
}

fn start() -> Vec<u8> {
    b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec()
}

fn stuff(seed: u32, len: usize) -> Vec<u8> {
    let mut n = seed.wrapping_mul(0x9E37_79B9) | 1;
    let mut next = || {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (n >> 24) as u8
    };
    (0..len).map(|_| next()).collect()
}

/// Pictures 40 ms apart, a key in every 20, and a sound with each.
fn tags(count: u32) -> Vec<Vec<u8>> {
    let of = |k: u32| {
        let first = if k.is_multiple_of(20) { 0x12 } else { 0x22 };
        let video = [&[first], &stuff(k, 50 + k as usize % 40)[..]].concat();
        let sound = [&[0x2A], &stuff(k + 9000, 30)[..]].concat();
        [tag(VIDEO, k * 40, &video), tag(SOUND, k * 40 + 7, &sound)].concat()
    };
    (0..count).map(of).collect()
}

fn plain(count: u32) -> Vec<u8> {
    [start(), tags(count).concat()].concat()
}

fn name(n: &str) -> Vec<u8> {
    [&(n.len() as u16).to_be_bytes(), n.as_bytes()].concat()
}

fn number(v: f64) -> Vec<u8> {
    [&[0], &v.to_be_bytes()[..]].concat()
}

fn list(of: &[f64]) -> Vec<u8> {
    let all = of.iter().flat_map(|v| number(*v)).collect::<Vec<_>>();
    [&[10], &(of.len() as u32).to_be_bytes()[..], &all].concat()
}

/// What a film's maker says of it, every kind of value among it.
fn note(places: &[f64], times: &[f64]) -> Vec<u8> {
    const END: [u8; 3] = [0, 0, 9];
    let body = [
        &[2],
        &name("onMetaData")[..],
        &[8, 0, 0, 0, 9],
        &name("hasVideo"),
        &[1, 1],
        &name("a name longer than any that is known"),
        &number(5.0),
        &name("creator"),
        &[2, 0, 3, b'a', b'b', b'c'],
        &name("nothing"),
        &[5],
        &name("made"),
        &[&[11], &[0; 10][..]].concat(),
        &name("words"),
        &[12, 0, 0, 0, 2, b'a', b'b'],
        &name("keyframes"),
        &[3],
        &name("filepositions"),
        &list(places),
        &name("times"),
        &list(times),
        &END,
        &name("width"),
        &number(320.0),
        &name("height"),
        &number(240.0),
        &name("framerate"),
        &number(25.0),
        &name("duration"),
        &number(80.0),
        &END,
    ];
    tag(SCRIPT, 0, &body.concat())
}

fn indexed(count: u32, shift: f64) -> Vec<u8> {
    let tags = tags(count);
    let keys = count.div_ceil(20) as usize;
    let mut at = (13 + note(&vec![0.0; keys], &vec![0.0; keys]).len()) as f64;
    let (mut places, mut times) = (vec![], vec![]);
    for (k, t) in tags.iter().enumerate() {
        if k % 20 == 0 {
            places.push(at + shift);
            times.push(k as f64 * 0.04);
        }
        at += t.len() as f64;
    }
    [start(), note(&places, &times), tags.concat()].concat()
}

fn out(name: &str, file: &[u8]) {
    if let Ok(folder) = std::env::var("RP_FILMS") {
        std::fs::write(format!("{folder}/{name}"), file).unwrap();
    }
}

struct Counted<'a>(&'a [u8], usize);

impl Source for Counted<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.1 += 1;
        self.0.read(at, out)
    }
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
}

#[test]
fn an_index_is_searched_where_it_lies() {
    let file = indexed(20_000, 0.0);
    out("indexed.flv", &file);
    let (flv, all) = film(&file);
    assert_eq!(
        (all.len(), flv.told.places.1, flv.told.times.1),
        (40_000, 1000, 1000)
    );
    let p = flv.pictures.unwrap();
    assert_eq!(
        (p.width, p.height, p.each, flv.length),
        (320, 240, 40_000, 80_000_000)
    );
    let mut most = 0;
    for t in (0..800_000_000).step_by(7_777_777) {
        let mut f = Counted(&file, 0);
        let (mut walk, at) = flv.key(&mut f, t).unwrap();
        assert_eq!(at, t / 800_000 * 800_000);
        let p = walk.next(&flv, &mut f).unwrap();
        assert_eq!((p.time, p.key, p.stream), (at, true, Stream::Video));
        most = most.max(f.1);
    }
    assert!(most < 40, "{most} reads");
}

#[test]
fn an_index_that_lies_or_is_none_is_done_without() {
    for file in [
        indexed(2000, 13.0),
        indexed(2000, 1e300),
        indexed(2000, -1e9),
        plain(2000),
    ] {
        let (flv, _) = film(&file);
        for t in (0..80_000_000).step_by(1_234_567) {
            let (_, at) = flv.key(&mut &file[..], t).unwrap();
            assert_eq!(at, t / 800_000 * 800_000);
        }
    }
}

#[test]
fn a_film_that_says_no_length_is_measured() {
    let file = plain(500);
    out("plain.flv", &file);
    let (flv, _) = film(&file);
    assert_eq!(flv.length, 499 * 40_000 + 7_000);
}

#[test]
fn a_recording_that_starts_hours_in_starts_at_nothing() {
    // (past what 24 bits of a time hold)
    let late = |k: u32| tag(VIDEO, 0x0123_4567 + k * 40, &[0x12, 1, 2, 3]);
    let file = [start(), note(&[], &[]), (0..50).flat_map(late).collect()].concat();
    let (flv, got) = film(&file);
    assert_eq!(flv.early, 0x0123_4567);
    assert_eq!((got[0].1, got[49].1), (0, 1_960_000));
    assert_eq!(flv.length, 1_960_000);
    assert_eq!(flv.key(&mut &file[..], 1_000_000).unwrap().1, 1_000_000);
}

#[test]
fn a_picture_is_up_later_than_it_is_read() {
    let avc = |time, kind: u8, key: u8, later: i32, body: &[u8]| {
        let l = later.to_be_bytes();
        tag(
            VIDEO,
            time,
            &[&[key << 4 | 7, kind, l[1], l[2], l[3]], body].concat(),
        )
    };
    let tags = [
        avc(0, 0, 1, 0, b"setup"),
        avc(0, 1, 1, 80, b"I"),
        avc(40, 1, 2, 120, b"P"),
        avc(80, 1, 3, -40, b"B"),
        avc(80, 2, 1, 0, b"end"),
        tag(VIDEO, 90, &[0x57, 1, 0, 0, 0, 9]),
        tag(VIDEO, 95, &[0x27, 1, 0, 0, 0]),
    ];
    let file = [start(), tags.concat()].concat();
    let (flv, got) = film(&file);
    let times: Vec<_> = got.iter().map(|f| (f.1, f.2, &f.3[..])).collect();
    let want: [(i64, bool, &[u8]); 3] = [
        (0, true, b"I"),
        (80_000, false, b"P"),
        (-40_000, false, b"B"),
    ];
    assert_eq!(times, want);
    let s = flv.pictures.unwrap().setup;
    assert_eq!(&file[s.at as usize..][..s.len as usize], b"setup");
}

#[test]
fn every_kind_is_named_and_its_frame_starts_after_its_name() {
    let video = |first: &[u8]| {
        let file = [start(), tag(VIDEO, 0, &[first, b"frame"].concat())].concat();
        let (flv, got) = film(&file);
        assert_eq!(got[0].3, b"frame");
        flv.pictures.unwrap().coding
    };
    assert_eq!(video(&[0x12]), Coding::Sorenson);
    assert_eq!(video(&[0x13]), Coding::Screen);
    assert_eq!(video(&[0x16]), Coding::Screen);
    assert_eq!(video(&[0x14, 0]), Coding::Vp6);
    assert_eq!(video(&[0x15, 0]), Coding::Vp6Alpha);
    assert_eq!(video(&[0x17, 1, 0, 0, 0]), Coding::Avc);
    assert_eq!(video(b"\x91avc1\0\0\0"), Coding::Avc);
    assert_eq!(video(b"\x91hvc1\0\0\0"), Coding::Letters(*b"hvc1"));
    assert_eq!(video(b"\x93hvc1"), Coding::Letters(*b"hvc1"));
    assert_eq!(video(b"\x91av01"), Coding::Letters(*b"av01"));
    assert_eq!(video(&[0x19]), Coding::Other(9));
    let sound = |first: &[u8]| {
        let file = [start(), tag(SOUND, 0, &[first, b"frame"].concat())].concat();
        let (flv, got) = film(&file);
        assert_eq!(got[0].3, b"frame");
        let s = flv.sound.unwrap();
        (s.coding, s.rate, s.channels, s.bits)
    };
    assert_eq!(sound(&[0x3F]), (Coding::Pcm, 44_100, 2, 16));
    assert_eq!(sound(&[0x01]), (Coding::Pcm, 5_512, 2, 8));
    assert_eq!(sound(&[0x1A]), (Coding::Adpcm, 22_050, 1, 16));
    assert_eq!(sound(&[0x26]), (Coding::Mp3, 11_025, 1, 16));
    assert_eq!(sound(&[0xE2]), (Coding::Mp3, 8_000, 1, 16));
    assert_eq!(sound(&[0x4F]), (Coding::Nellymoser, 16_000, 1, 16));
    assert_eq!(sound(&[0x5F]), (Coding::Nellymoser, 8_000, 1, 16));
    assert_eq!(sound(&[0x6E]), (Coding::Nellymoser, 44_100, 1, 16));
    assert_eq!(sound(&[0x72]), (Coding::ALaw, 8_000, 1, 16));
    assert_eq!(sound(&[0x82]), (Coding::MuLaw, 8_000, 1, 16));
    assert_eq!(sound(&[0xB6]), (Coding::Speex, 16_000, 1, 16));
    assert_eq!(sound(&[0xAF, 1]), (Coding::Aac, 44_100, 2, 16));
    assert_eq!(sound(&[0xFE]).0, Coding::Other(15));
}

#[test]
fn a_film_cut_anywhere_plays_to_its_last_whole_tag() {
    let file = plain(30);
    let (_, want) = film(&file);
    for cut in 0..file.len() {
        let Ok(flv) = Flv::open(&mut &file[..cut]) else {
            assert!(cut < 80, "{cut}");
            continue;
        };
        let got = frames(&flv, &file[..cut], flv.walk());
        assert_eq!(got, want[..got.len()], "{cut}");
        let more = frames(&flv, &file[..(cut + 100).min(file.len())], flv.walk());
        assert!(got.len() + 3 >= more.len(), "{cut}");
    }
}

#[test]
fn damage_costs_the_tags_it_touches() {
    let file = plain(100);
    let (_, want) = film(&file);
    let at: usize = 13 + tags(50).concat().len();
    for (from, len) in [(0, 1), (1, 3), (8, 3), (0, 60), (30, 200)] {
        let mut bad = file.clone();
        bad[at + from..][..len].fill(0xEE);
        let (_, got) = film(&bad);
        let far = |all: &[Frame]| {
            let of = all
                .iter()
                .filter(|f| !(2_000_000..2_120_000).contains(&f.1));
            of.cloned().collect::<Vec<_>>()
        };
        assert_eq!(far(&got), far(&want), "{from} {len}");
        assert!(got.len() + 5 >= want.len());
    }
}

#[test]
fn the_next_tag_is_found_wherever_it_lies() {
    let good = |t| tag(VIDEO, t, b"\x12good").repeat(3);
    for gap in 0..600 {
        // (what looks like a tag has nothing after it that does)
        let fake = tag(VIDEO, 20, b"\x12fake");
        let lost = [vec![0xEE; gap + 1], fake, vec![0xEE; 40]].concat();
        let file = [start(), good(0), lost, good(40)].concat();
        let (_, got) = film(&file);
        let times: Vec<_> = got.iter().map(|f| f.1).collect();
        assert_eq!(times, [0, 0, 0, 40_000, 40_000, 40_000], "{gap}");
    }
}

/// Tags of 200 KB, 5 GB in all, their insides one byte.
struct Large(u64, usize);
const EACH: u64 = 200_000;

impl Source for Large {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.1 += 1;
        assert!(self.1 < 400_000);
        if at + out.len() as u64 > self.size() {
            return false;
        }
        let (head, len) = (start(), (EACH - 15) as u32);
        for (k, b) in out.iter_mut().enumerate() {
            let at = at + k as u64;
            let Some(n) = at.checked_sub(13) else {
                *b = head[at as usize];
                continue;
            };
            let time = (n / EACH * 1000) as u32;
            let n = n % EACH;
            *b = match n as usize {
                0 => VIDEO,
                k @ 1..4 => len.to_be_bytes()[k],
                k @ 4..7 => time.to_be_bytes()[k - 3],
                7 => time.to_be_bytes()[0],
                11 => 0x12,
                _ if n >= EACH - 4 => (len + 11).to_be_bytes()[(n + 4 - EACH) as usize],
                8..11 => 0,
                _ => 0x55,
            };
        }
        true
    }
    fn size(&self) -> u64 {
        13 + self.0 * EACH
    }
}

#[test]
fn a_film_of_five_gigabytes_is_read_to_its_end() {
    let mut f = Large(25_000, 0);
    assert!(f.size() > 4 << 30);
    let flv = Flv::open(&mut f).unwrap();
    let (mut walk, mut count) = (flv.walk(), 0);
    while let Some(p) = walk.next(&flv, &mut f) {
        assert_eq!(p.time, count * 1_000_000);
        count += 1;
    }
    assert_eq!(count, 25_000);
    for t in [0, 700_500_000, 24_000_000_000] {
        f.1 = 0;
        let (mut walk, at) = flv.key(&mut f, t).unwrap();
        assert_eq!(at, t / 1_000_000 * 1_000_000);
        assert!(walk.next(&flv, &mut f).unwrap().at > at as u64 / 1_000_000 * EACH);
    }
    f.1 = 0;
    assert_eq!(flv.measure(&mut f), 24_999_000_000);
}

#[test]
fn what_is_none_is_said_to_be_none() {
    let open = |f: &[u8]| Flv::open(&mut { f }).map(|_| ());
    assert_eq!(open(b""), Err(Error::Read));
    assert_eq!(open(b"RIFF....AVI LIST"), Err(Error::Kind));
    assert_eq!(open(&start()), Err(Error::Broken));
    let locked = tag(0x20 | VIDEO, 0, b"\x17\x01\0\0\0frame");
    assert_eq!(open(&[start(), locked].concat()), Err(Error::Locked));
    assert!(Flv::is(FILM) && !Flv::is(b"RIFF"));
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
    let file = plain(20);
    let (flv, want) = film(&file);
    let mut f = Coming(&file, 0);
    let (mut walk, mut got) = (flv.walk(), 0);
    while f.1 < file.len() as u64 {
        f.1 += 1;
        while let Some(met) = walk.step(&flv, &mut f) {
            if let Some(p) = met {
                assert_eq!((p.time, p.len as usize), (want[got].1, want[got].3.len()));
                got += 1;
            }
        }
    }
    assert_eq!(got, want.len());
}

/// Refuses a film that is read more than it should be.
struct Bound<'a>(&'a [u8], u32);

impl Source for Bound<'_> {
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
    let mut f = Bound(file, 0);
    let Ok(flv) = Flv::open(&mut f) else {
        return 0;
    };
    let (mut walk, mut met) = (flv.walk(), 0);
    while let Some(p) = walk.next(&flv, &mut f) {
        assert!(p.len > 0 && p.at + u64::from(p.len) <= file.len() as u64);
        met += 1;
    }
    for t in [-5, 0, 1_700_000, i64::MAX] {
        if let Some((mut walk, at)) = flv.key(&mut f, t) {
            assert_eq!(walk.next(&flv, &mut f).unwrap().time, at);
        }
    }
    let _ = flv.measure(&mut f);
    met
}

#[test]
fn thousands_of_damaged_films_end() {
    let films = [FILM.to_vec(), OLD.to_vec(), indexed(100, 0.0), plain(60)];
    let (mut n, mut played) = (54_321u32, 0);
    let mut next = |below: usize| {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (n >> 8) as usize % below
    };
    for round in 0..8000 {
        let mut film = films[round % films.len()].clone();
        for _ in 0..=next(6) {
            let within = if next(2) == 0 { 800 } else { film.len() };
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
    assert!(played > 5000, "{played}");
}

#[test]
fn a_file_of_empty_tags_ends() {
    let filled = [
        start(),
        tag(VIDEO, 0, b"\x12frame"),
        tag(SCRIPT, 0, b"").repeat(250_000),
    ]
    .concat();
    let mut f = Bound(&filled, 0);
    let flv = Flv::open(&mut f).unwrap();
    let mut walk = flv.walk();
    assert!(walk.next(&flv, &mut f).is_some());
    assert_eq!(walk.next(&flv, &mut f), None);
}

#[test]
fn an_opened_film_and_a_walk_are_small() {
    let both = size_of::<Flv>() + size_of::<Walk>();
    assert!(both <= 512, "{both} bytes");
}

#[test]
fn a_search_ends_after_a_second_or_so() {
    let of = |k: u32| {
        tag(
            VIDEO,
            k * 40,
            &[&[if k == 0 { 0x12 } else { 0x22 }], &[7; 4000][..]].concat(),
        )
    };
    let file = [start(), (0..5000).flat_map(of).collect()].concat();
    let (flv, _) = film(&file);
    let mut f = Counted(&file, 0);
    assert_eq!(flv.key(&mut f, 199_000_000).map(|k| k.1), None);
    assert!(f.1 < 12_100, "{} reads", f.1);
    assert_eq!(flv.key(&mut f, 8_000_000).unwrap().1, 0);
}

#[test]
fn an_index_that_stops_early_is_not_believed_past_its_end() {
    let len = note(&[0.0], &[0.0]).len() as f64;
    let head = [start(), note(&[13.0 + len], &[0.0])].concat();
    let file = [head, tags(2500).concat()].concat();
    let (flv, _) = film(&file);
    let find = |t| flv.key(&mut &file[..], t).unwrap().1;
    assert_eq!(find(80_000_000), 80_000_000);
    assert_eq!(find(5_000_000), 0);
}

#[test]
fn a_film_that_ends_in_nothing_is_not_searched_to_its_end() {
    let mut file = plain(5000);
    file.resize(64 << 20, 0);
    let (flv, _) = film(&file);
    let mut f = Counted(&file, 0);
    assert_eq!(flv.key(&mut f, 150_000_000).unwrap().1, 149_600_000);
    assert!(f.1 < 12_000, "{} reads", f.1);
}

#[test]
fn a_film_that_ends_in_one_large_picture_is_measured() {
    let large = tag(VIDEO, 8000, &[&[0x22], &[7; 600_000][..]].concat());
    let file = [plain(200), large].concat();
    assert_eq!(film(&file).0.length, 8_000_000);
}

#[test]
fn a_time_just_before_an_index_entry_s_picture_is_the_place_before() {
    // The index has when the picture is read; it is up 80 ms after.
    let mut f = Counted(FILM, 0);
    let flv = Flv::open(&mut f).unwrap();
    for (t, at) in [(999_000, 0), (1_000_000, 1_000_000), (1_990_000, 1_000_000)] {
        f.1 = 0;
        assert_eq!(flv.key(&mut f, t).unwrap().1, at);
        assert!(f.1 < 20, "{t}: {} reads", f.1);
    }
}

#[test]
fn a_guess_is_nearer_than_a_half() {
    let of = |k: u32| {
        tag(
            VIDEO,
            k * 40,
            &[
                &[if k.is_multiple_of(25) { 0x12 } else { 0x22 }],
                &[7; 4000][..],
            ]
            .concat(),
        )
    };
    let file = [start(), (0..10_000).flat_map(of).collect()].concat();
    let (flv, _) = film(&file);
    let mut most = 0;
    for t in (0..400_000_000).step_by(17_000_000) {
        let mut f = Counted(&file, 0);
        assert_eq!(flv.key(&mut f, t).unwrap().1, t);
        most = most.max(f.1);
    }
    // (halves alone take twice as many)
    assert!(most < 100, "{most} reads");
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
            let (got, want) = (crate::told::times(v.to_bits(), by), (v * by as f64) as u64);
            // (the PC's product may round to a hair below a whole number, as
            // for 1033.6 times 1000; past 53 bits it has gaps)
            let exact = v * by as f64;
            let near = got.abs_diff(want) <= want >> 50
                || (got == want + 1 && got as f64 - exact <= exact * f64::EPSILON);
            assert!(near, "{v} times {by}: {got}, not {want}");
        }
    }
}
