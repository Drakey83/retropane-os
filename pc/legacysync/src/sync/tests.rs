use super::files::{Folder, Report, sync};
use super::{Both, Sort};
use std::path::{Path, PathBuf};

struct Pair {
    root: PathBuf,
    both: Both,
}

impl Pair {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("rp-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["x", "p", "kept"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Self {
            root,
            both: Both::Keep,
        }
    }
    fn put(&self, at: &str, text: &str) {
        let p = self.root.join(at);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        // (a change the lengths don't show is seen by its time)
        let old = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        std::fs::write(&p, text).unwrap();
        if let Some(t) = old {
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(t + std::time::Duration::from_secs(10))
                .unwrap();
        }
    }
    fn has(&self, at: &str) -> Option<String> {
        std::fs::read_to_string(self.root.join(at)).ok()
    }
    fn gone(&self, at: &str) {
        std::fs::remove_file(self.root.join(at)).unwrap();
    }
    fn go(&self) -> Report {
        self.until(usize::MAX).unwrap()
    }
    fn until(&self, n: usize) -> Result<Report, String> {
        let f = |d: &str| Folder(self.root.join(d));
        let (book, kept) = (self.root.join("book.txt"), self.root.join("kept"));
        sync(&f("x"), &f("p"), &book, &kept, self.both, &mut |k, _| {
            k <= n
        })
    }
    fn same(&self) {
        use super::Side;
        let names = |d: &Path| Folder(d.to_path_buf()).list().unwrap();
        let (x, p) = (names(&self.root.join("x")), names(&self.root.join("p")));
        assert!(x.keys().eq(p.keys()), "{x:?} {p:?}");
        for n in x.keys() {
            assert_eq!(
                self.has(&format!("x/{n}")),
                self.has(&format!("p/{n}")),
                "{n}"
            );
        }
        assert_eq!(
            self.go(),
            Report::default(),
            "a second sync has nothing to do"
        );
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn report(came: usize, went: usize, gone: usize, twice: usize) -> Report {
    Report {
        came,
        went,
        gone,
        twice,
        merged: 0,
        left: Vec::new(),
    }
}

/// New things go both ways, changes follow, deletes follow and are kept.
#[test]
fn each_side_gets_the_others_changes() {
    let t = Pair::new("both-ways");
    t.put("x/a.md", "from the X51v");
    t.put("p/Trips/b.md", "from the PC");
    t.put("x/same.txt", "same");
    t.put("p/same.txt", "same");
    assert_eq!(t.go(), report(1, 1, 0, 0));
    t.same();
    t.put("x/a.md", "changed there");
    t.put("p/same.txt", "Same");
    assert_eq!(t.go(), report(1, 1, 0, 0));
    assert_eq!(t.has("p/a.md").unwrap(), "changed there");
    assert_eq!(t.has("x/same.txt").unwrap(), "Same");
    t.same();
    t.gone("p/a.md");
    t.gone("x/Trips/b.md");
    assert_eq!(t.go(), report(0, 0, 2, 0));
    assert_eq!((t.has("x/a.md"), t.has("p/Trips/b.md")), (None, None));
    assert_eq!(t.has("kept/a.md").unwrap(), "changed there");
    assert_eq!(t.has("kept/Trips/b.md").unwrap(), "from the PC");
    t.same();
}

/// Changed on both: both kept under names that say which, or the side the
/// owner chose.
#[test]
fn changed_on_both_sides_loses_nothing() {
    let mut t = Pair::new("conflict");
    t.put("x/n.md", "one");
    t.put("x/keep me", "first");
    t.go();
    t.put("x/n.md", "the X51v's");
    t.put("p/n.md", "the PC's");
    t.put("p/n (X51v).md", "a name already taken");
    t.put("x/keep me", "X");
    t.put("p/keep me", "P");
    assert_eq!(t.go(), report(0, 1, 0, 2));
    assert_eq!(t.has("x/n.md").unwrap(), "the PC's");
    assert_eq!(t.has("p/n (X51v 2).md").unwrap(), "the X51v's");
    assert_eq!(t.has("p/keep me (X51v)").unwrap(), "X");
    t.same();
    for (both, left) in [(Both::X51v, "X"), (Both::Pc, "P")] {
        t.both = both;
        t.put("x/n.md", "X");
        t.put("p/n.md", "P");
        t.go();
        assert_eq!(t.has("x/n.md").unwrap(), left);
        t.same();
    }
}

/// Deleted on one side and changed on the other: the change wins.
#[test]
fn a_delete_never_takes_new_work() {
    let t = Pair::new("delete-change");
    t.put("x/a", "1");
    t.put("x/b", "1");
    t.go();
    t.gone("x/a");
    t.put("p/a", "new work");
    t.gone("p/b");
    t.put("x/b", "new there");
    t.go();
    assert_eq!(t.has("x/a").unwrap(), "new work");
    assert_eq!(t.has("p/b").unwrap(), "new there");
    t.same();
}

/// A new, empty card (or a moved folder) is filled, not obeyed.
#[test]
fn an_empty_card_deletes_nothing() {
    for side in ["x", "p"] {
        let t = Pair::new(&format!("empty-{side}"));
        for n in 0..4 {
            t.put(&format!("p/{n}.txt"), "text");
        }
        t.go();
        std::fs::remove_dir_all(t.root.join(side)).unwrap();
        let r = t.go();
        assert_eq!((r.gone, r.came + r.went), (0, 4));
        t.same();
    }
}

/// Stopped (or the cable pulled) anywhere, the next sync goes on and ends
/// the same.
#[test]
fn a_sync_cut_short_goes_on_from_there() {
    for at in 0..6 {
        let t = Pair::new(&format!("cut-{at}"));
        t.put("x/old", "1");
        t.put("x/old2", "1");
        t.go();
        t.put("x/a", "a");
        t.put("p/b", "b");
        t.put("x/old", "there");
        t.put("p/old", "here");
        t.gone("p/old2");
        assert_eq!(t.until(at).is_err(), at < 4, "{at}");
        t.go();
        assert_eq!(t.has("p/old (X51v)").unwrap(), "there");
        assert_eq!(t.has("x/old").unwrap(), "here");
        assert_eq!(t.has("x/old2"), None);
        t.same();
    }
}

/// No name leads out of a folder, and Explorer's and half-written files are
/// nobody's.
#[test]
fn only_the_folders_own_files_are_touched() {
    use super::Side;
    let t = Pair::new("names");
    let f = Folder(t.root.join("x"));
    for n in [
        "../a",
        "a/../../b",
        "c:/x",
        "",
        "a//b",
        "a\\b",
        "nul\0",
        "end.",
        "/a",
    ] {
        assert!(f.write(n, b"no").is_err(), "{n:?}");
        assert!(f.read(n).is_err() && f.remove(n).is_err(), "{n:?}");
    }
    t.put("x/Desktop.ini", "");
    t.put("x/.hidden", "");
    t.put("x/half.mp3.legacysync-part", "");
    assert!(f.list().unwrap().is_empty());
}

#[test]
fn every_kind_has_a_name_and_the_files_a_folder() {
    let folders: Vec<_> = Sort::ALL.iter().filter_map(|s| s.on_card()).collect();
    assert_eq!(folders, ["Pictures", "Music", "Documents"]);
    assert_eq!(Sort::ALL.map(Sort::name)[0], "Calendar");
}
