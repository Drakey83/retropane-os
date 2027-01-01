extern crate std;
use super::*;
use rp_hal_api::BlockError;
use std::vec::Vec;
use std::{format, vec};

/// A card in memory; writes to the sectors `loses` are taken and not kept.
#[derive(Clone)]
struct Mem(Vec<u8>, Option<core::ops::Range<u32>>);

impl BlockDevice for Mem {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        let o = lba as usize * 512;
        buf.copy_from_slice(self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        for (k, s) in buf.chunks(512).enumerate() {
            let lba = lba + k as u32;
            if self.1.as_ref().is_some_and(|r| r.contains(&lba)) {
                continue;
            }
            let o = lba as usize * 512;
            let to = self.0.get_mut(o..o + s.len());
            to.ok_or(BlockError::OutOfRange)?.copy_from_slice(s);
        }
        Ok(())
    }
}

fn vol(ex: bool) -> AnyVolume<Mem> {
    let img = if ex {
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
    let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
    AnyVolume::mount(Mem(img, None), start).unwrap()
}

fn ask(
    i: &mut Installs,
    v: &mut AnyVolume<Mem>,
    s: Step<'_>,
) -> Result<(u8, std::string::String), No> {
    let mut path = [0; 260];
    // (no time left after each piece: as often as it can be cut)
    i.step(
        1,
        v,
        s,
        &mut Tools {
            time: &mut || false,
            buf: &mut [0; 1024],
            scratch: &mut [0; 8192],
            fresh: &mut || {},
            now: None,
        },
        &mut path,
    )
    .map(|(a, p)| (a, p.into()))
}

fn till_done(i: &mut Installs, v: &mut AnyVolume<Mem>, s: Step<'_>) -> Result<(), No> {
    for _ in 0..10_000 {
        if ask(i, v, s)?.0 == DONE {
            return Ok(());
        }
    }
    panic!("no end to {s:?}");
}

fn put(i: &mut Installs, v: &mut AnyVolume<Mem>, path: &str, b: &[u8]) -> Result<(), No> {
    let size = b.len() as u32;
    let at = [(40 << 9) | (12 << 5) | 30, 2 << 11];
    let path = path.as_bytes();
    ask(i, v, Step::File { size, at, path })?;
    for piece in b.chunks(1536) {
        ask(i, v, Step::Data(piece))?;
    }
    till_done(i, v, Step::End)
}

fn read(v: &mut AnyVolume<Mem>, path: &str) -> Option<Vec<u8>> {
    let mut all = vec![];
    v.read_range(path, 0, 1 << 20, &mut [0; 8192], &mut |b| {
        all.extend_from_slice(b);
    })
    .ok()?;
    Some(all)
}

/// Whether the folder `path` is there.
fn there(v: &mut AnyVolume<Mem>, path: &str) -> bool {
    let mut dir = ROOT;
    path.split('/').all(|part| {
        let (w, n) = wide(part.as_bytes()).unwrap();
        let got = child(v, dir, &w[..n]).unwrap().filter(|f| f.folder);
        dir = got.map_or(dir, |f| f.loc);
        got.is_some()
    })
}

fn new(over: bool) -> Step<'static> {
    let name = b"Tank Ace 1944";
    Step::New { over, name }
}

#[test]
fn a_program_is_put_there_whole_and_can_be_started() {
    for ex in [false, true] {
        let (mut v, mut i) = (vol(ex), Installs::new());
        let exe: Vec<u8> = (0..70_001u32).map(|k| (k * 7 + k / 512) as u8).collect();
        assert_eq!(ask(&mut i, &mut v, new(false)).unwrap().0, DONE);
        put(&mut i, &mut v, "tank.exe", &exe).unwrap();
        put(&mut i, &mut v, "data/maps/1.map", b"hills").unwrap();
        put(&mut i, &mut v, "data/empty.txt", b"").unwrap();
        ask(&mut i, &mut v, Step::Folder(b"saves")).unwrap();
        // (the same name twice in one installer: the first stays)
        put(&mut i, &mut v, "data/maps/1.MAP", b"other").unwrap();
        let (a, path) = ask(&mut i, &mut v, Step::Ready(b"tank.exe")).unwrap();
        assert_eq!((a, &*path), (DONE, "Program Files/Tank Ace 1944/tank.exe"));
        assert!(!i.busy());
        assert_eq!(read(&mut v, &path).unwrap(), exe);
        let at = |p: &str| format!("Program Files/Tank Ace 1944/{p}");
        assert_eq!(read(&mut v, &at("data/maps/1.map")).unwrap(), b"hills");
        assert_eq!(read(&mut v, &at("data/empty.txt")).unwrap(), b"");
        assert!(there(&mut v, &at("saves")));
    }
}

#[test]
fn one_there_already_is_asked_about_and_what_it_saved_stays() {
    for ex in [false, true] {
        let (mut v, mut i) = (vol(ex), Installs::new());
        ask(&mut i, &mut v, new(false)).unwrap();
        put(&mut i, &mut v, "tank.exe", b"first").unwrap();
        put(&mut i, &mut v, "registry.rp", b"his name").unwrap();
        ask(&mut i, &mut v, Step::Ready(b"")).unwrap();
        v.put(
            "Program Files/Tank Ace 1944/save.dat",
            b"level 9",
            &mut [0; 8192],
        )
        .unwrap();
        assert_eq!(ask(&mut i, &mut v, new(false)).unwrap().0, THERE);
        assert!(!i.busy());
        assert_eq!(ask(&mut i, &mut v, new(true)).unwrap().0, DONE);
        put(&mut i, &mut v, "tank.exe", b"the second").unwrap();
        put(&mut i, &mut v, "registry.rp", b"none").unwrap();
        // given up half way: what was there before is never taken away
        till_done(&mut i, &mut v, Step::Undo).unwrap();
        let at = |p: &str| format!("Program Files/Tank Ace 1944/{p}");
        assert_eq!(read(&mut v, &at("tank.exe")).unwrap(), b"the second");
        assert_eq!(read(&mut v, &at("save.dat")).unwrap(), b"level 9");
        assert_eq!(read(&mut v, &at("registry.rp")).unwrap(), b"his name");
    }
}

#[test]
fn one_given_up_leaves_the_card_as_it_was() {
    for ex in [false, true] {
        let (mut v, mut i) = (vol(ex), Installs::new());
        let name = b"Other";
        ask(&mut i, &mut v, Step::New { over: false, name }).unwrap();
        put(&mut i, &mut v, "a.txt", b"his").unwrap();
        ask(&mut i, &mut v, Step::Ready(b"")).unwrap();
        let free = v.node_space(&mut [0; 8192]).unwrap();
        ask(&mut i, &mut v, new(false)).unwrap();
        for k in 0..20 {
            put(&mut i, &mut v, &format!("a/b{}/{k}.dat", k % 3), &[k; 3000]).unwrap();
        }
        let path = b"half.dat";
        let (size, at) = (9000, [0; 2]);
        ask(&mut i, &mut v, Step::File { size, at, path }).unwrap();
        ask(&mut i, &mut v, Step::Data(&[1; 1024])).unwrap();
        till_done(&mut i, &mut v, Step::Undo).unwrap();
        assert!(there(&mut v, "Program Files/Other"));
        assert!(!there(&mut v, "Program Files/Tank Ace 1944"));
        assert_eq!(v.node_space(&mut [0; 8192]).unwrap(), free);
        assert_eq!(read(&mut v, "Program Files/Other/a.txt").unwrap(), b"his");
    }
}

#[test]
fn nothing_leads_out_of_its_folder_and_nothing_is_out_of_turn() {
    let (mut v, mut i) = (vol(false), Installs::new());
    for s in [Step::Folder(b"a"), Step::End, Step::Undo, Step::Data(b"x")] {
        assert_eq!(ask(&mut i, &mut v, s), Err(NOTHING));
    }
    for name in [
        &b".."[..],
        b"",
        b"a/b",
        b"a\\b",
        b"RPSYS:",
        b"\xFF",
        &[b'a'; 81],
    ] {
        assert!(ask(&mut i, &mut v, Step::New { over: true, name }).is_err());
        assert!(!i.busy());
    }
    ask(&mut i, &mut v, new(false)).unwrap();
    for path in [
        "../x",
        "a/../../x",
        "/x",
        "a//x",
        "",
        "a/",
        "..",
        "x\\y",
        "a:b",
    ] {
        let path = path.as_bytes();
        let (size, at) = (1, [0; 2]);
        assert!(
            ask(&mut i, &mut v, Step::File { size, at, path }).is_err(),
            "{path:?}"
        );
    }
    assert!(ask(&mut i, &mut v, Step::Folder(&[b'a'; 300])).is_err());
    assert!(ask(&mut i, &mut v, Step::Folder(&b"a/".repeat(40)[..79])).is_err());
    assert!(ask(&mut i, &mut v, Step::Ready(b"../../RPSYS/x.exe")).is_err());
    let path = b"x";
    let (size, at) = (600, [0; 2]);
    ask(&mut i, &mut v, Step::File { size, at, path }).unwrap();
    assert_eq!(ask(&mut i, &mut v, Step::End), Err(ORDER));
    assert_eq!(ask(&mut i, &mut v, Step::Data(&[0; 601])), Err(ORDER));
    // (another card: the install isn't this one's)
    let mut path = [0; 260];
    let mut t = Tools {
        time: &mut || true,
        buf: &mut [0; 1024],
        scratch: &mut [0; 8192],
        fresh: &mut || {},
        now: None,
    };
    let got = i.step(2, &mut v, Step::End, &mut t, &mut path);
    assert_eq!(got, Err(CHANGED));
    assert!(!i.busy());
}

#[test]
fn what_the_card_didnt_keep_gets_no_name() {
    let (mut v, mut i) = (vol(false), Installs::new());
    ask(&mut i, &mut v, new(false)).unwrap();
    let path = b"tank.exe";
    let (size, at) = (4096, [0; 2]);
    ask(&mut i, &mut v, Step::File { size, at, path }).unwrap();
    // (every write from here on is taken and lost)
    v.device_mut().1 = Some(0..u32::MAX);
    for _ in 0..4 {
        ask(&mut i, &mut v, Step::Data(&[0x5A; 1024])).unwrap();
    }
    v.device_mut().1 = None;
    let mut last = Ok((MORE, "".into()));
    while matches!(last, Ok((MORE, _))) {
        last = ask(&mut i, &mut v, Step::End);
    }
    assert_eq!(last, Err(DIFFERS));
    assert!(v.found("Program Files/Tank Ace 1944/tank.exe").is_err());
}

fn removed(
    i: &mut Installs,
    v: &mut AnyVolume<Mem>,
    name: &[u8],
    said: Option<bool>,
) -> Result<u8, No> {
    let mut t = Tools {
        time: &mut || false,
        buf: &mut [0; 1024],
        scratch: &mut [0; 8192],
        fresh: &mut || {},
        now: None,
    };
    i.remove(1, v, name, said, &mut t)
}

/// Counted, asked about, and gone with all that is in it only at a yes; what
/// is beside it stays.
#[test]
fn a_program_goes_only_at_a_yes_and_then_all_of_it() {
    for ex in [false, true] {
        let (mut v, mut i) = (vol(ex), Installs::new());
        let other = Step::New {
            over: false,
            name: b"Other",
        };
        ask(&mut i, &mut v, other).unwrap();
        put(&mut i, &mut v, "a.txt", b"his").unwrap();
        ask(&mut i, &mut v, Step::Ready(b"")).unwrap();
        let free = v.node_space(&mut [0; 8192]).unwrap();
        let name = b"Tank Ace 1944";
        let look = ask(&mut i, &mut v, Step::Look(name)).unwrap().0;
        assert_eq!(look, DONE);
        assert_eq!(removed(&mut i, &mut v, name, None), Err(CHANGED));
        ask(&mut i, &mut v, new(false)).unwrap();
        for k in 0..20 {
            put(&mut i, &mut v, &format!("a/b{}/{k}.dat", k % 3), &[k; 3000]).unwrap();
        }
        ask(&mut i, &mut v, Step::Ready(b"")).unwrap();
        let look = ask(&mut i, &mut v, Step::Look(name)).unwrap().0;
        assert_eq!(look, THERE);
        // (a yes before he was asked counts for nothing)
        let asked = |i: &mut Installs, v: &mut AnyVolume<Mem>| {
            for _ in 0..100 {
                assert_eq!(removed(i, v, name, Some(true)), Ok(MORE));
                if let Some(q) = i.question() {
                    return *q;
                }
            }
            panic!("never asked");
        };
        let q = asked(&mut i, &mut v);
        assert_eq!((q.items, q.files, q.folders, q.bytes), (1, 20, 5, 60_000));
        assert_eq!(q.name.get(), name);
        assert_eq!(ask(&mut i, &mut v, Step::Folder(b"x")), Err(ORDER));
        assert_eq!(removed(&mut i, &mut v, b"Other", Some(true)), Err(ORDER));
        assert_eq!(removed(&mut i, &mut v, name, None), Ok(MORE));
        assert_eq!(removed(&mut i, &mut v, name, Some(false)), Err(KEPT));
        assert!(!i.busy() && read(&mut v, "Program Files/Tank Ace 1944/a/b0/0.dat").is_some());
        // the Installer closed while the question is up: nothing goes
        asked(&mut i, &mut v);
        till_done(&mut i, &mut v, Step::Undo).unwrap();
        assert!(!i.busy() && read(&mut v, "Program Files/Tank Ace 1944/a/b0/0.dat").is_some());
        // closed after the yes: it goes on to its end
        asked(&mut i, &mut v);
        assert_eq!(removed(&mut i, &mut v, name, Some(true)), Ok(MORE));
        assert!(i.question().is_none());
        till_done(&mut i, &mut v, Step::Undo).unwrap();
        assert!(!i.busy() && !there(&mut v, "Program Files/Tank Ace 1944"));
        assert_eq!(v.node_space(&mut [0; 8192]).unwrap(), free);
        assert_eq!(read(&mut v, "Program Files/Other/a.txt").unwrap(), b"his");
    }
}
