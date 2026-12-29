//! Both ends of the live organizer against each other: the X51v's own code
//! and store, a line that loses its connection, changes on both sides as
//! messages go.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rp_hublink::{Do, Kind, LINE};
use rp_pim::store::{Kind as Rec, MEMORY, Store, tag};
use rp_today::live::{Line, Live as X51v, SETTLE_MS};

use super::live::{Live, SORTS};
use super::{Both, Folder, Only, Side, Sort, sync};

/// The connection: what goes each way, and how many lines it takes a pass.
#[derive(Default)]
struct Wire {
    link: u32,
    up: VecDeque<String>,
    down: VecDeque<(Kind, Vec<u8>)>,
    now: Option<(Kind, Vec<u8>)>,
    room: usize,
}

impl Line for Wire {
    fn there(&self) -> u32 {
        self.link
    }
    fn said(&mut self) -> Option<(Kind, &[u8])> {
        self.now = self.down.pop_front();
        self.now.as_ref().map(|(k, b)| (*k, &b[..]))
    }
    fn ask(&mut self, ask: &Do<'_>) -> bool {
        if self.room == 0 {
            return false;
        }
        self.room -= 1;
        let mut b = [0; LINE];
        let n = ask.line(1, &mut b).expect("it fits a line");
        self.up
            .push_back(String::from_utf8(b[..n - 1].to_vec()).unwrap());
        true
    }
}

/// The folders under `dir` and the X51v's organizer made the same: what is
/// to be told it.
fn both(pc: &mut Live, dir: &Path) -> Option<(Kind, Vec<u8>)> {
    let east = |_| -360;
    let (_, m) = pc
        .sync(&dir.join("books"), &east, |o, books| {
            for k in SORTS {
                let one = books.join(format!("000000c4-{}", k.name()));
                let x = o.view(k, &one.with_extension("names"));
                let p = Only {
                    at: folder(dir, k),
                    end: k.ending().unwrap(),
                };
                let kept = dir.join("kept");
                let r = sync(
                    &x,
                    &p,
                    &one.with_extension("txt"),
                    &kept,
                    Both::Keep,
                    &mut |_, _| true,
                )?;
                assert!(r.left.is_empty(), "{r:?}");
            }
            Ok(())
        })
        .unwrap();
    m
}

struct Desk {
    dir: PathBuf,
    wire: Wire,
    x: X51v,
    pc: Live,
    now: u64,
    seed: u32,
    sent: usize,
}

impl Desk {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ls-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("books")).unwrap();
        let wire = Wire {
            link: 1,
            ..Wire::default()
        };
        Self {
            dir,
            wire,
            x: X51v::new(),
            pc: Live::default(),
            now: 0,
            seed: 7,
            sent: 0,
        }
    }

    fn folder(&self, k: Sort) -> Folder {
        folder(&self.dir, k)
    }

    fn rnd(&mut self, n: u32) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.seed >> 16) % n
    }

    /// The connection lost, whatever was on it with it.
    fn drop_line(&mut self) {
        let link = self.wire.link + 1;
        self.wire = Wire {
            link,
            ..Wire::default()
        };
        self.pc.gone();
    }

    /// A pass of both; `look`: the PC's folders changed.
    fn pass(&mut self, s: &mut Store<'_>, look: bool) {
        self.now += 50;
        self.wire.room = 3;
        self.x.step(&mut self.wire, s, 0xC4, self.now);
        while let Some(l) = self.wire.up.pop_front() {
            self.sent += l.len();
            let (_, ask) = Do::read(&l).unwrap();
            let m = self.pc.said(&ask);
            self.wire.down.extend(m);
        }
        if self.pc.fresh() || look && self.pc.ready().is_some() {
            let m = both(&mut self.pc, &self.dir);
            self.wire.down.extend(m);
        }
    }

    /// Passes until both are the same.
    fn settle(&mut self, s: &mut Store<'_>) {
        self.pass(s, true);
        let mut still = 0;
        for _ in 0..4000 {
            let quiet = self.wire.down.is_empty() && self.x.settled() && self.pc.ready().is_some();
            still = if quiet && !self.pc.fresh() {
                still + 1
            } else {
                0
            };
            if still > (SETTLE_MS / 50) as usize + 2 {
                return;
            }
            self.pass(s, false);
        }
        panic!("never settled");
    }
}

fn folder(dir: &std::path::Path, k: Sort) -> Folder {
    Folder(dir.join("pc").join(k.name()))
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn four(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// A task from each side, changed and removed, over a line.
#[test]
fn the_running_x51v_and_the_pc_are_the_same() {
    let mut d = Desk::new("both");
    let mut m = vec![0; MEMORY];
    let mut s = Store::new(&mut m);
    s.load_start(None);
    let a = s
        .put(
            Rec::Contact,
            None,
            &[(tag::FIRST, b"Ann"), (tag::MOBILE, b"555 0100")],
        )
        .unwrap();
    d.folder(Sort::Notes)
        .write("Trip.md", b"Trip\npack\n")
        .unwrap();
    d.settle(&mut s);
    assert!(d.x.changed() && !d.x.changed());
    assert_eq!(s.all(Rec::Note).count(), 1);
    let people = d.folder(Sort::Contacts).list().unwrap();
    assert_eq!(people.len(), 1);
    // only what changed goes over
    let before = d.sent;
    s.change(a, &[(tag::MOBILE, b"555 0199")]).unwrap();
    d.settle(&mut s);
    assert!(
        d.sent - before < 400,
        "{} bytes for a number",
        d.sent - before
    );
    let name = people.keys().next().unwrap();
    let b = d.folder(Sort::Contacts).read(name).unwrap();
    assert!(String::from_utf8(b).unwrap().contains("555 0199"));
    // gone there, gone here
    s.remove(a).unwrap();
    d.settle(&mut s);
    assert!(d.folder(Sort::Contacts).list().unwrap().is_empty());
    // nothing to do: nothing said but where it stands
    let before = (d.sent, s.changes());
    d.settle(&mut s);
    assert_eq!((d.sent, s.changes()), before);
}

/// R940: what LegacySync's app on the X51v says: what waits while the PC is
/// away, what a sync took and brought, and nothing before it is known.
#[test]
fn what_waits_and_what_moved_is_known() {
    let mut d = Desk::new("tally");
    let mut m = vec![0; MEMORY];
    let mut s = Store::new(&mut m);
    s.load_start(None);
    let waits = |d: &Desk, s: &Store<'_>| d.x.tally.had.and_then(|h| s.moved_since(h));
    let name = [(tag::FIRST, &b"Ann"[..]), (tag::MOBILE, b"555 0100")];
    let ann = s.put(Rec::Contact, None, &name).unwrap();
    assert_eq!(waits(&d, &s), None, "never met: no number");
    let sure = |d: &mut Desk, s: &mut Store<'_>| {
        d.settle(s);
        for _ in 0..80 {
            d.pass(s, false);
        }
        assert!(d.x.sure());
    };
    d.folder(Sort::Notes).write("Trip.md", b"Trip\n").unwrap();
    sure(&mut d, &mut s);
    assert_eq!(waits(&d, &s), Some([0; 4]));
    assert_eq!(d.x.tally.came, [0, 0, 0, 1]);
    // away, two changes of one contact and a new task: two records wait
    d.wire.link = 0;
    s.change(ann, &[(tag::MOBILE, b"555 0199")]).unwrap();
    d.now += 120_000;
    d.pass(&mut s, false);
    assert!(!d.x.sure(), "nobody there to have it");
    s.change(ann, &[(tag::MOBILE, b"555 0142")]).unwrap();
    s.put(Rec::Task, None, &[(tag::TITLE, b"Call")]).unwrap();
    assert_eq!(waits(&d, &s), Some([0, 1, 1, 0]));
    // back: gone over, and that is what the last sync did
    d.pc.gone();
    d.wire.link = 9;
    sure(&mut d, &mut s);
    assert_eq!(waits(&d, &s), Some([0; 4]));
    assert_eq!((d.x.tally.came, d.x.tally.went), ([0; 4], [0, 1, 1, 0]));
    // asked for by hand: told again, nothing sent twice, and sure again
    d.x.again();
    assert!(!d.x.sure());
    let before = s.changes();
    sure(&mut d, &mut s);
    assert_eq!((s.changes(), d.x.tally.went), (before, [0, 1, 1, 0]));
}

/// Changes on both sides at any moment, the line lost at any moment, the
/// X51v's log packed: it ends the same on both, and nothing is lost or
/// doubled.
#[test]
fn nothing_is_lost_or_doubled_whenever_it_is_cut() {
    for seed in 0..4 {
        let mut d = Desk::new(&format!("cut{seed}"));
        d.seed = seed * 7919 + 1;
        // (a small arena: it packs)
        let mut m = vec![0; rp_pim::store::INDEX_BYTES + 12 * 1024];
        let mut s = Store::new(&mut m);
        s.load_start(None);
        let (mut mine, mut theirs) = (Vec::new(), Vec::new());
        for k in 0..60u32 {
            let start = four(12_000 * 1440 + k * 60);
            match d.rnd(4) {
                0 => {
                    let t = format!("there {k}");
                    let f = [(tag::TITLE, t.as_bytes()), (tag::START, &start)];
                    mine.push((s.put(Rec::Appointment, None, &f).unwrap(), t));
                }
                1 => {
                    let t = format!("here {k}");
                    let b = format!("{t}\nwords {}\n", "more ".repeat(d.rnd(40) as usize));
                    let name = format!("{t}.md");
                    d.folder(Sort::Notes).write(&name, b.as_bytes()).unwrap();
                    theirs.push(t);
                }
                2 if !mine.is_empty() => {
                    let i = d.rnd(mine.len() as u32) as usize;
                    let t = format!("again {k}");
                    s.change(mine[i].0, &[(tag::TITLE, t.as_bytes())]).unwrap();
                    mine[i].1 = t;
                }
                _ => {}
            }
            for _ in 0..d.rnd(9) {
                let look = d.rnd(3) == 0;
                d.pass(&mut s, look);
            }
            if d.rnd(5) == 0 {
                d.drop_line();
            }
        }
        d.settle(&mut s);
        let mut want: Vec<String> = mine.into_iter().map(|m| m.1).collect();
        let mut got: Vec<String> = s
            .all(Rec::Appointment)
            .map(|r| String::from_utf8(r.text(tag::TITLE).to_vec()).unwrap())
            .collect();
        want.sort();
        got.sort();
        assert_eq!(got, want, "seed {seed}: the X51v's");
        assert_eq!(d.folder(Sort::Calendar).list().unwrap().len(), want.len());
        assert_eq!(s.all(Rec::Note).count(), theirs.len(), "seed {seed}");
        assert_eq!(d.folder(Sort::Notes).list().unwrap().len(), theirs.len());
    }
}

/// The connection as it is: LegacySync's own service at a socket, the
/// X51v's own code at the other end of it (the service, `stream`, is
/// Windows' alone).
#[cfg(windows)]
#[test]
fn over_the_service_s_own_connection() {
    use crate::spotify::service::Service;
    use crate::stream::serve::{serve, tests as far};

    struct Link(far::Far, Option<(Kind, Vec<u8>)>);
    impl Line for Link {
        fn there(&self) -> u32 {
            1
        }
        fn said(&mut self) -> Option<(Kind, &[u8])> {
            self.1 = loop {
                let (kind, _, b) = self.0.any()?;
                if matches!(kind, Kind::Want | Kind::Log) {
                    break Some((kind, b));
                }
            };
            self.1.as_ref().map(|(k, b)| (*k, &b[..]))
        }
        fn ask(&mut self, ask: &Do<'_>) -> bool {
            use std::io::Write as _;
            let mut b = [0; LINE];
            let n = ask.line(1, &mut b).unwrap();
            self.0.0.write_all(&b[..n]).unwrap();
            true
        }
    }

    let d = Desk::new("socket");
    let hub: &'static Service = Box::leak(Box::new(Service::new(d.dir.clone(), d.dir.clone())));
    let (l, port) = far::listener();
    std::thread::spawn(move || serve(&l, far::KEY, (48_000, 2, 160), hub, || Ok(far::Tone(0))));
    let mut link = Link(far::Far::open(port, ""), None);
    let few = std::time::Duration::from_millis(5);
    link.0.0.set_read_timeout(Some(few)).unwrap();

    let mut m = vec![0; MEMORY];
    let mut s = Store::new(&mut m);
    s.load_start(None);
    let start = four(12_000 * 1440);
    s.put(
        Rec::Appointment,
        None,
        &[(tag::TITLE, b"there"), (tag::START, &start)],
    )
    .unwrap();
    d.folder(Sort::Notes)
        .write("here.md", b"here\nwords\n")
        .unwrap();

    let mut x = X51v::new();
    let mut now = 0;
    // Passes of the X51v's until it is as wanted (the service answers from a
    // thread of its own, as late as a busy PC makes it; an answer lost is
    // one that never comes).
    let mut until = |s: &mut Store<'_>, x: &mut X51v, what: &str, notes: usize| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            now += 50;
            x.step(&mut link, s, 0xC4, now);
            if hub.live().live().fresh() {
                let mut pc = hub.live().live();
                if pc.ready().is_some()
                    && let Some(m) = both(&mut pc, &d.dir)
                {
                    hub.live().tell(m);
                }
            }
            // (the service has heard the X51v's last word too: its thread is
            // late on a busy PC, and the next step asks for its organizer)
            if s.all(Rec::Note).count() == notes
                && d.folder(Sort::Calendar).list().unwrap().len() == 1
                && x.settled()
                && hub.live().live().ready().is_some()
            {
                return;
            }
            assert!(
                std::time::Instant::now() < end,
                "{what}: {} notes there, {} appointments here, settled {}",
                s.all(Rec::Note).count(),
                d.folder(Sort::Calendar).list().unwrap().len(),
                x.settled()
            );
        }
    };
    until(&mut s, &mut x, "what each had", 1);
    d.folder(Sort::Notes).write("later.md", b"later\n").unwrap();
    {
        // (the window's look at the folders finds it)
        let mut pc = hub.live().live();
        if let Some(m) = both(&mut pc, &d.dir) {
            hub.live().tell(m);
        }
    }
    until(&mut s, &mut x, "one made while it is open", 2);
}
