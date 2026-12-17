//! The organizer's records as files, both ways, on a card made here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rp_pim::store::{Kind, MEMORY, SECTOR, SLOT_SECTORS, Store, tag};

use super::organizer::{Only, organizer};
use super::{Both, Folder, Report, Side, Sort, sync};

fn east(_: u32) -> i32 {
    -360
}

struct Desk {
    dir: PathBuf,
}

impl Desk {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ls-org-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("card/RPPIM")).unwrap();
        for n in ["A.RPP", "B.RPP"] {
            let at = dir.join("card/RPPIM").join(n);
            std::fs::write(at, vec![0; SECTOR * SLOT_SECTORS as usize]).unwrap();
        }
        Self { dir }
    }

    /// The card's store changed as the X51v does it.
    fn device<R>(&self, f: impl FnOnce(&mut Store<'_>) -> R) -> R {
        let at = ["A.RPP", "B.RPP"].map(|n| self.dir.join("card/RPPIM").join(n));
        let mut slots = at.clone().map(|p| std::fs::read(p).unwrap());
        let mut m = vec![0; MEMORY];
        let mut s = Store::new(&mut m);
        let heads = [0, 1].map(|i| slots[i][..SECTOR].try_into().unwrap());
        s.load_start(rp_pim::store::pick([&heads[0], &heads[1]]));
        while let Some(w) = s.load_want() {
            let k = w.sector as usize * SECTOR;
            let b = slots[usize::from(w.slot)].get(k..k + SECTOR);
            s.load_sector(b.and_then(|b| b.try_into().ok()));
        }
        let r = f(&mut s);
        let mut b = [0; SECTOR];
        while let Some(w) = s.next_write(&mut b) {
            let k = w.sector as usize * SECTOR;
            slots[usize::from(w.slot)][k..k + SECTOR].copy_from_slice(&b);
            s.written(true);
        }
        for (p, b) in at.iter().zip(&slots) {
            std::fs::write(p, b).unwrap();
        }
        r
    }

    fn pc(&self, sort: Sort) -> PathBuf {
        self.dir.join("pc").join(sort.name())
    }

    fn sync(&self, sort: Sort) -> Result<Report, String> {
        let end = match sort {
            Sort::Contacts => ".vcf",
            Sort::Notes => ".md",
            _ => ".ics",
        };
        organizer(&self.dir.join("card"), &east, |o| {
            let x = o.view(sort, &self.dir.join(format!("{}-names", sort.name())));
            let p = Only {
                at: Folder(self.pc(sort)),
                end,
            };
            let book = self.dir.join(sort.name());
            let kept = self.dir.join("kept");
            sync(&x, &p, &book, &kept, Both::Keep, &mut |_, _| true)
        })?
    }

    fn files(&self, sort: Sort) -> BTreeMap<String, String> {
        let f = Folder(self.pc(sort));
        let all = f.list().unwrap();
        all.keys()
            .map(|n| (n.clone(), String::from_utf8(f.read(n).unwrap()).unwrap()))
            .collect()
    }

    fn save(&self, sort: Sort, name: &str, text: &str) {
        Folder(self.pc(sort)).write(name, text.as_bytes()).unwrap();
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn nothing(r: &Report) -> bool {
    *r == Report::default()
}

fn four(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// An appointment goes over, comes back changed, and keeps what its file
/// doesn't say (its calendar, its tone).
#[test]
fn an_appointment_both_ways() {
    let d = Desk::new("event");
    let cal = Sort::Calendar;
    let start = 20_000 * 1440 + 9 * 60;
    let (id, c) = d.device(|s| {
        let c = s
            .put(Kind::Calendar, None, &[(tag::NAME, b"Work")])
            .unwrap();
        let web = [(tag::NAME, &b"Web"[..]), (tag::SOURCE, b"https://x")];
        let web = s.put(Kind::Calendar, None, &web).unwrap();
        let e = |t: &'static [u8], c: u32| {
            [
                (tag::TITLE, t.to_vec()),
                (tag::START, four(start).to_vec()),
                (tag::MINUTES, four(45).to_vec()),
                (tag::CAL, four(c).to_vec()),
                (tag::TONE, four(3).to_vec()),
                (tag::ZONE, b"America/Chicago".to_vec()),
            ]
        };
        let mut put = |t, c| {
            let e = e(t, c);
            let f: Vec<_> = e.iter().map(|(t, d)| (*t, &d[..])).collect();
            s.put(Kind::Appointment, None, &f).unwrap()
        };
        put(b"Online", web);
        (put(b"Dentist: 2/3", c), c)
    });
    assert_eq!(d.sync(cal).unwrap().came, 1);
    let f = d.files(cal);
    assert_eq!(f.keys().collect::<Vec<_>>(), ["2024-10-04 Dentist 2 3.ics"]);
    assert!(nothing(&d.sync(cal).unwrap()));
    // moved on the PC
    let (n, t) = f.iter().next().unwrap();
    assert!(
        t.contains("DTSTART;TZID=America/Chicago:20241004T090000"),
        "{t}"
    );
    d.save(
        cal,
        n,
        &t.replace("T090000", "T100000")
            .replace("T094500", "T104500"),
    );
    assert_eq!(d.sync(cal).unwrap().went, 1);
    d.device(|s| {
        let r = s.get(id).unwrap();
        assert_eq!(r.num(tag::START), Some(start + 60));
        assert_eq!((r.num(tag::CAL), r.num(tag::TONE)), (Some(c), Some(3)));
        s.change(id, &[(tag::PLACE, b"Main St")]).unwrap();
    });
    assert!(nothing(&Report {
        came: 0,
        ..d.sync(cal).unwrap()
    }));
    assert!(d.files(cal)[n].contains("LOCATION:Main St"));
    // renamed on the PC: the same record, with all it had
    let t = d.files(cal)[n].clone();
    d.save(cal, "A dentist.ics", &t);
    std::fs::remove_file(d.pc(cal).join(n)).unwrap();
    d.sync(cal).unwrap();
    d.device(|s| {
        assert_eq!(s.get(id).unwrap().num(tag::TONE), Some(3));
        assert_eq!(s.all(Kind::Appointment).count(), 2);
    });
    assert!(nothing(&d.sync(cal).unwrap()));
    // taken away on the X51v
    d.device(|s| s.remove(id).unwrap());
    assert_eq!(d.sync(cal).unwrap().gone, 1);
    assert!(d.files(cal).is_empty());
    assert!(d.dir.join("kept/A dentist.ics").is_file());
}

/// A contact made on the PC, its picture never lost, a long note whole.
#[test]
fn a_contact_both_ways() {
    let d = Desk::new("contact");
    let con = Sort::Contacts;
    let long = "note ".repeat(150);
    let v = format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Reed;Ana;;;\r\nFN:Ana Reed\r\nTEL;TYPE=CELL:+13125550142\r\nNOTE:{}\r\nPHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\n BBBB\r\nUID:ana-1\r\nEND:VCARD\r\n",
        long.trim()
    );
    d.save(con, "ana.vcf", &v);
    d.save(con, "two.vcf", &(v.clone() + &v));
    d.save(con, "readme.txt", "not a contact");
    let r = d.sync(con).unwrap();
    assert_eq!((r.went, r.left.len()), (1, 1), "{r:?}");
    let id = d.device(|s| {
        let r = s.all(Kind::Contact).next().unwrap();
        assert_eq!(r.text(tag::FIRST), b"Ana");
        assert_eq!(r.text(tag::NOTE), long.trim().as_bytes());
        s.all(Kind::Contact).next().unwrap().id
    });
    d.device(|s| {
        let f = [(tag::COMPANY, &b"Lakeside"[..]), (tag::FAVOURITE, &four(1))];
        s.change(id, &f).unwrap();
    });
    assert_eq!(d.sync(con).unwrap().came, 1);
    let f = &d.files(con)["ana.vcf"];
    assert!(f.contains("ORG:Lakeside"), "{f}");
    assert!(f.contains("TYPE=JPEG:AAAA\r\n BBBB\r\n"), "{f}");
    assert_eq!(d.sync(con).unwrap().came, 0);
}

/// A task done on one side is done on the other, at the same moment, and a
/// step stays its task's.
#[test]
fn a_task_and_its_step() {
    let d = Desk::new("task");
    let t = Sort::Tasks;
    let done = 20_000 * 1440 + 600;
    let (a, b) = d.device(|s| {
        let a = s.put(Kind::Task, None, &[(tag::TITLE, b"Paint")]).unwrap();
        let f = [
            (tag::TITLE, &b"Buy brushes"[..]),
            (tag::PARENT, &four(a)),
            (tag::DONE, &four(done)),
        ];
        (a, s.put(Kind::Task, None, &f).unwrap())
    });
    assert_eq!(d.sync(t).unwrap().came, 2);
    let f = d.files(t);
    let step = &f["Buy brushes.ics"];
    assert!(step.contains("COMPLETED:20241004T160000Z"), "{step}");
    d.save(
        t,
        "Buy brushes.ics",
        &step.replace("Buy brushes", "Buy 2 brushes"),
    );
    assert_eq!(d.sync(t).unwrap().went, 1);
    d.device(|s| {
        let r = s.get(b).unwrap();
        assert_eq!(r.text(tag::TITLE), b"Buy 2 brushes");
        assert_eq!(
            (r.num(tag::PARENT), r.num(tag::DONE)),
            (Some(a), Some(done))
        );
    });
    assert!(nothing(&d.sync(t).unwrap()));
}

/// A note of any length line for line, its ink kept through an edit and a
/// new name.
#[test]
fn a_note_and_its_ink() {
    let d = Desk::new("note");
    let t = Sort::Notes;
    let id = d.device(|s| {
        let ink = [0u8, 0, 2, 10, 0, 10, 0, 20, 0, 20, 0];
        let f = [
            (tag::TITLE, &b"Trip"[..]),
            (tag::TEXT, b"Trip\n[x] tickets\n\x01\nbye"),
            (tag::INK, &ink),
            (tag::PINNED, &four(1)),
        ];
        s.put(Kind::Note, None, &f).unwrap()
    });
    assert_eq!(d.sync(t).unwrap().came, 1);
    let was = "Trip\n- [x] tickets\n![Ink 1](Trip-1.svg)\nbye\n";
    assert_eq!(d.files(t)["Trip.md"], was);
    // a great deal written on the PC, and the file named anew
    let more: String = (0..900).map(|i| format!("line {i}\n\n")).collect();
    let long = format!("{was}{more}{}\n", "w".repeat(5000));
    d.save(t, "Trip.md", &long);
    assert_eq!(d.sync(t).unwrap().went, 1);
    assert!(nothing(&d.sync(t).unwrap()));
    std::fs::rename(d.pc(t).join("Trip.md"), d.pc(t).join("Lake.md")).unwrap();
    d.sync(t).unwrap();
    d.device(|s| {
        let r = s.get(id).expect("the same note");
        assert_eq!(r.num(tag::PINNED), Some(1));
        assert!(!r.text(tag::INK).is_empty());
        assert_eq!(s.all(Kind::Note).count(), 1);
    });
    // a fresh PC gets back every line
    std::fs::remove_file(d.dir.join("Notes")).unwrap();
    std::fs::remove_dir_all(d.pc(t)).unwrap();
    assert_eq!(d.sync(t).unwrap().came, 1);
    let back = d.files(t)["Lake.md"].replace("Lake-1.svg", "Trip-1.svg");
    assert!(back == long, "{} of {}", back.len(), long.len());
    // and not a text file: left, the rest done
    d.save(t, "bad.md", "a\u{1}b");
    d.save(t, "good.md", "# Hello\nyou");
    let r = d.sync(t).unwrap();
    assert_eq!((r.went, r.left.len()), (1, 1));
}

/// LegacySync's own records lost: what is the same on both stays single.
#[test]
fn a_lost_book_makes_no_doubles() {
    let d = Desk::new("book");
    let cal = Sort::Calendar;
    let e = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:q\r\nDTSTAMP:20240101T000000Z\r\nDTSTART:20241004T090000\r\nDTEND:20241004T100000\r\nSUMMARY:Lunch\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    d.save(cal, "lunch.ics", e);
    assert_eq!(d.sync(cal).unwrap().went, 1);
    std::fs::remove_file(d.dir.join("Calendar")).unwrap();
    assert!(nothing(&d.sync(cal).unwrap()));
    assert_eq!(d.files(cal).len(), 1);
}

/// A sync cut off at any write of the store's leaves it as it was, or whole.
#[test]
fn a_store_half_written_is_the_old_one() {
    let d = Desk::new("cut");
    let t = Sort::Tasks;
    d.device(|s| {
        for i in 0..40u32 {
            let n = format!("Task {i}");
            s.put(Kind::Task, None, &[(tag::TITLE, n.as_bytes())])
                .unwrap();
        }
    });
    let slot = |n: &str| d.dir.join("card/RPPIM").join(n);
    let before = ["A.RPP", "B.RPP"].map(|n| std::fs::read(slot(n)).unwrap());
    d.save(
        t,
        "New.ics",
        "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:n\r\nSUMMARY:New\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
    );
    d.sync(t).unwrap();
    let after = ["A.RPP", "B.RPP"].map(|n| std::fs::read(slot(n)).unwrap());
    assert!(before[0] == after[0], "the slot in use is never touched");
    assert_eq!(d.device(|s| s.all(Kind::Task).count()), 41);
    // all but the header there
    let mut half = after[1].clone();
    half[..SECTOR].copy_from_slice(&before[1][..SECTOR]);
    std::fs::write(slot("B.RPP"), &half).unwrap();
    assert_eq!(d.device(|s| s.all(Kind::Task).count()), 40);
}

/// A card with no organizer, or a damaged one, is left alone.
#[test]
fn a_damaged_store_is_never_started_again() {
    let d = Desk::new("bad");
    let at = d.dir.join("card/RPPIM/A.RPP");
    let mut b = std::fs::read(&at).unwrap();
    b[3] = 9;
    std::fs::write(&at, &b).unwrap();
    assert!(d.sync(Sort::Notes).is_err());
    assert!(std::fs::read(&at).unwrap() == b);
    assert!(organizer(Path::new("Z:\\none"), &east, |_| ()).is_err());
}

/// Changed on both sides in different parts: one thing with both changes,
/// on both sides; in the same part, kept twice.
#[test]
fn two_changes_to_one_thing_are_put_together() {
    let d = Desk::new("merge");
    let start = 12_000 * 1440 + 600;
    let (s, m) = (four(start), four(60));
    let id = d.device(|st| {
        let f = [
            (tag::TITLE, &b"Dentist"[..]),
            (tag::START, &s),
            (tag::MINUTES, &m),
            (tag::PLACE, b"Main St"),
        ];
        st.put(Kind::Appointment, None, &f).unwrap()
    });
    d.sync(Sort::Calendar).unwrap();
    let (name, text) = d.files(Sort::Calendar).pop_first().unwrap();
    // the X51v moves it, the PC says where
    let later = four(start + 90);
    d.device(|st| st.change(id, &[(tag::START, &later)]).unwrap());
    d.save(Sort::Calendar, &name, &text.replace("Main St", "Elm Road"));
    let r = d.sync(Sort::Calendar).unwrap();
    assert_eq!((r.merged, r.twice), (1, 0), "{r:?}");
    d.device(|st| {
        let r = st.get(id).unwrap();
        assert_eq!(r.num(tag::START), Some(start + 90));
        assert_eq!(r.text(tag::PLACE), b"Elm Road");
        assert_eq!(r.text(tag::TITLE), b"Dentist");
        assert_eq!(st.all(Kind::Appointment).count(), 1);
    });
    let files = d.files(Sort::Calendar);
    assert!(files.len() == 1 && files[&name].contains("Elm Road"));
    assert!(nothing(&d.sync(Sort::Calendar).unwrap()), "not settled");
    // a part taken away on one side goes, beside the other's change
    let text = files[&name].replace("LOCATION:Elm Road\r\n", "");
    assert_ne!(text, files[&name]);
    d.save(Sort::Calendar, &name, &text);
    d.device(|st| st.change(id, &[(tag::TITLE, b"Dentist again")]).unwrap());
    assert_eq!(d.sync(Sort::Calendar).unwrap().merged, 1);
    d.device(|st| {
        let r = st.get(id).unwrap();
        assert_eq!(r.text(tag::TITLE), b"Dentist again");
        assert!(r.text(tag::PLACE).is_empty());
    });
    // the same part two ways: nobody's is lost
    let text = d.files(Sort::Calendar)[&name].replace("Dentist again", "Tooth man");
    d.save(Sort::Calendar, &name, &text);
    d.device(|st| st.change(id, &[(tag::TITLE, b"Dr. Lee")]).unwrap());
    let r = d.sync(Sort::Calendar).unwrap();
    assert_eq!((r.merged, r.twice), (0, 1), "{r:?}");
    let all: String = d.files(Sort::Calendar).into_values().collect();
    assert!(all.contains("Tooth man") && all.contains("Dr. Lee"));
    assert!(nothing(&d.sync(Sort::Calendar).unwrap()), "not settled");
}

/// A note written in at both ends is one note; in one line, two.
#[test]
fn a_note_written_in_on_both_sides_is_one() {
    let d = Desk::new("weave");
    d.save(Sort::Notes, "Trip.md", "Trip\npack\nmap\nhome\n");
    d.sync(Sort::Notes).unwrap();
    d.save(Sort::Notes, "Trip.md", "Trip\npack\nmap\nhome\ncat\n");
    let line = |from: &'static str, to: &'static str| {
        // (as the X51v's own editor leaves it: through its file)
        organizer(&d.dir.join("card"), &east, |o| {
            let x = o.view(Sort::Notes, &d.dir.join("Notes-names"));
            x.list().unwrap();
            let t = String::from_utf8(x.read("Trip.md").unwrap()).unwrap();
            x.write("Trip.md", t.replace(from, to).as_bytes()).unwrap();
            x.settle()
        })
        .unwrap()
        .unwrap();
    };
    line("pack", "pack the tent");
    let r = d.sync(Sort::Notes).unwrap();
    assert_eq!((r.merged, r.twice), (1, 0), "{r:?}");
    let want = "Trip\npack the tent\nmap\nhome\ncat\n";
    assert_eq!(d.files(Sort::Notes)["Trip.md"], want);
    assert!(nothing(&d.sync(Sort::Notes).unwrap()), "not settled");
    line("map", "a map");
    d.save(Sort::Notes, "Trip.md", &want.replace("map", "two maps"));
    let r = d.sync(Sort::Notes).unwrap();
    assert_eq!((r.merged, r.twice), (0, 1), "{r:?}");
}
