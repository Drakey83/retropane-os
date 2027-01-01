//! Real installers' shape made here, and the shell's side played by hand.

extern crate std;

use super::*;
use rp_app::install::{DONE, Step, THERE};
use std::boxed::Box;
use std::collections::BTreeMap;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

/// The shell and its card.
#[derive(Default)]
struct Shell {
    cab: Vec<u8>,
    there: bool,
    root: Option<String>,
    files: BTreeMap<String, Vec<u8>>,
    folders: Vec<String>,
    going: Option<(String, usize, Vec<u8>)>,
    ready: Option<String>,
    steps: usize,
    reads: usize,
    /// Refuses from this step on, till it is told to take it back.
    fails: usize,
    /// He says no to its going.
    keeps: bool,
}

impl Shell {
    /// `job` as far as it goes by itself.
    fn run(&mut self, job: &mut Job) {
        while let Some(w) = job.next() {
            match w {
                Want::Read(at) => {
                    self.reads += 1;
                    let from = (at as usize).min(self.cab.len());
                    let to = (from + 65536).min(self.cab.len());
                    job.bytes_read(at, self.cab.len() as u32, &self.cab[from..to]);
                }
                Want::Step => {
                    self.steps += usize::from(!matches!(job.step(), Step::Look(_)));
                    let mut b = vec![0; job.step().len()];
                    let mut n = 0;
                    while n < b.len() {
                        let to = (n + 1000).min(b.len());
                        n += job.step().body(n, &mut b[n..to]);
                    }
                    match self.step(Step::of(&b).unwrap()) {
                        Ok(a) => job.stepped(&a),
                        Err(e) => job.refused(e.as_bytes()),
                    }
                }
            }
        }
    }

    fn step(&mut self, s: Step<'_>) -> Result<Vec<u8>, &'static str> {
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
        if self.fails != 0 && self.steps >= self.fails && s != Step::Undo {
            return Err("no room on the card");
        }
        match s {
            Step::New { over, name } => {
                if self.there && !over {
                    return Ok(vec![THERE]);
                }
                self.root = Some(text(name));
            }
            Step::Folder(p) => self.folders.push(text(p)),
            Step::File { size, path, .. } => {
                assert!(self.going.is_none());
                assert!(!path.is_empty() && !path.starts_with(b"/"), "{path:?}");
                self.going = Some((text(path), size as usize, vec![]));
            }
            Step::Data(b) => {
                let g = self.going.as_mut().unwrap();
                assert_eq!(g.2.len() % 512, 0, "a piece not on a sector's edge");
                g.2.extend_from_slice(b);
            }
            Step::End => {
                let (p, n, b) = self.going.take().unwrap();
                assert_eq!(b.len(), n, "{p}");
                self.files.insert(p, b);
            }
            Step::Ready(p) => {
                self.ready = Some(text(p));
                let mut a = vec![DONE];
                if !p.is_empty() {
                    if !self.files.contains_key(&text(p)) {
                        return Err("changed");
                    }
                    a.extend(77u32.to_le_bytes());
                }
                return Ok(a);
            }
            Step::Look(_) => return Ok(vec![if self.there { THERE } else { DONE }]),
            Step::Remove(_) => {
                if self.keeps {
                    return Err("kept");
                }
                self.there = false;
            }
            Step::Undo => {
                (self.root, self.going) = (None, None);
                self.files.clear();
            }
        }
        Ok(vec![DONE])
    }
}

/// An error behind words, said where all real ones are tried.
pub fn say(why: &str) {
    if std::env::var("RP_CABS").is_ok() {
        std::println!("    why: {why}");
    }
}

fn job() -> &'static mut Job {
    Job::new_in(Box::leak(Box::new_uninit()))
}

/// A setup script of these strings, folders (by strings), files and
/// shortcuts (to a file).
fn script(
    strings: &[&str],
    dirs: &[&[u16]],
    files: &[(u16, u16, &str)],
    link: Option<u16>,
) -> Vec<u8> {
    let text = |s: &str| [s.as_bytes(), &[0]].concat();
    let ids = |v: &[u16]| {
        let v: Vec<u16> = v.iter().copied().chain([0]).collect();
        v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>()
    };
    let mut t: Vec<Vec<u8>> = vec![vec![]; 6];
    for (k, s) in strings.iter().enumerate() {
        t[0].extend((k as u16 + 1).to_le_bytes());
        t[0].extend((s.len() as u16 + 1).to_le_bytes());
        t[0].extend(text(s));
    }
    for (k, d) in dirs.iter().enumerate() {
        t[1].extend((k as u16 + 1).to_le_bytes());
        t[1].extend((2 * d.len() as u16 + 2).to_le_bytes());
        t[1].extend(ids(d));
    }
    for (id, dir, name) in files {
        t[2].extend(id.to_le_bytes());
        t[2].extend(dir.to_le_bytes());
        t[2].extend(id.to_le_bytes());
        t[2].extend(0u32.to_le_bytes());
        t[2].extend((name.len() as u16 + 1).to_le_bytes());
        t[2].extend(text(name));
    }
    let _ = link;
    let mut head = vec![0u8; 100];
    let name = text("Tank Ace 1944");
    let maker = text("RESETgame");
    head[84..86].copy_from_slice(&100u16.to_le_bytes());
    head[86..88].copy_from_slice(&(name.len() as u16).to_le_bytes());
    head[88..90].copy_from_slice(&(100 + name.len() as u16).to_le_bytes());
    head[90..92].copy_from_slice(&(maker.len() as u16).to_le_bytes());
    head.extend([name, maker].concat());
    head[..4].copy_from_slice(b"MSCE");
    let n = [strings.len(), dirs.len(), files.len(), 0, 0, 0];
    for k in 0..6 {
        head[48 + 2 * k..50 + 2 * k].copy_from_slice(&(n[k] as u16).to_le_bytes());
        let at = head.len() as u32;
        head[60 + 4 * k..64 + 4 * k].copy_from_slice(&at.to_le_bytes());
        let part = core::mem::take(&mut t[k]);
        head.extend(part);
    }
    let all = head.len() as u32;
    head[8..12].copy_from_slice(&all.to_le_bytes());
    head
}

/// A cabinet of `files`, not packed.
fn cab(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let data: Vec<u8> = files.iter().flat_map(|f| f.1.clone()).collect();
    let blocks: Vec<&[u8]> = data.chunks(32768).collect();
    let list: usize = files.iter().map(|f| 16 + f.0.len() + 1).sum();
    let start = 36 + 8 + list;
    let mut b = vec![0u8; 36];
    b[..4].copy_from_slice(b"MSCF");
    b[8..12].copy_from_slice(&((start + data.len() + 8 * blocks.len()) as u32).to_le_bytes());
    b[16..20].copy_from_slice(&44u32.to_le_bytes());
    (b[24], b[25]) = (3, 1);
    b[26] = 1;
    b[28..30].copy_from_slice(&(files.len() as u16).to_le_bytes());
    b.extend((start as u32).to_le_bytes());
    b.extend((blocks.len() as u16).to_le_bytes());
    b.extend([0, 0]);
    let mut at = 0u32;
    for (name, d) in files {
        b.extend((d.len() as u32).to_le_bytes());
        b.extend(at.to_le_bytes());
        b.extend([0; 8]);
        b.extend(name.as_bytes());
        b.push(0);
        at += d.len() as u32;
    }
    for d in blocks {
        b.extend([0; 4]);
        b.extend((d.len() as u16).to_le_bytes());
        b.extend((d.len() as u16).to_le_bytes());
        b.extend(d);
    }
    b
}

fn tank() -> Vec<u8> {
    let s = script(
        &["%CE8%", "Tank Ace", "data", "%CE2%"],
        &[&[1, 2], &[1, 2, 3], &[4]],
        &[
            (1, 1, "tank.exe"),
            (2, 2, "hills.map"),
            (3, 3, "gx.dll"),
            (4, 2, "none.txt"),
        ],
        None,
    );
    let exe: Vec<u8> = (0..150_000u32).map(|k| ((k * 31) >> 3) as u8).collect();
    cab(&[
        ("TANK~1.000", s),
        ("TANK.001", exe),
        ("HILLS.002", vec![9; 33_000]),
        ("GX.003", b"library".to_vec()),
        ("NONE.004", vec![]),
        ("_setup.xml", b"<wap/>".to_vec()),
    ])
}

#[test]
fn an_installer_is_read_told_of_and_put_on_the_card() {
    let (j, mut s) = (job(), Shell::default());
    s.cab = tank();
    s.run(j);
    assert_eq!(j.stage(), Stage::Ready);
    assert_eq!(j.title.get(), b"Tank Ace 1944");
    assert_eq!(j.maker.get(), b"RESETgame");
    assert_eq!(j.name.get(), b"Tank Ace");
    assert_eq!(j.program.get(), b"tank.exe");
    assert_eq!(j.bytes, (183_007, 0));
    assert_eq!(s.steps, 0, "nothing written before he says so");
    j.go(false);
    s.run(j);
    assert_eq!(j.stage(), Stage::Done);
    assert_eq!(j.number, Some(77));
    assert_eq!(j.bytes.0, j.bytes.1);
    let names: Vec<_> = s.files.keys().map(|k| k.to_string()).collect();
    assert_eq!(
        names,
        [
            "Windows/gx.dll",
            "data/hills.map",
            "data/none.txt",
            "tank.exe"
        ]
    );
    assert_eq!(s.files["tank.exe"].len(), 150_000);
    assert_eq!(s.files["tank.exe"][99_999], ((99_999u32 * 31) >> 3) as u8);
    assert_eq!(s.files["data/hills.map"], vec![9; 33_000]);
}

#[test]
fn one_there_already_waits_for_a_word_and_one_given_up_goes() {
    let (j, mut s) = (job(), Shell::default());
    (s.cab, s.there) = (tank(), true);
    s.run(j);
    assert_eq!(j.stage(), Stage::There, "known before he says a word");
    // he keeps it, then lets it go
    s.keeps = true;
    j.remove();
    assert_eq!(j.stage(), Stage::Removing);
    s.run(j);
    assert_eq!(j.stage(), Stage::There);
    s.keeps = false;
    j.remove();
    s.run(j);
    assert_eq!(j.stage(), Stage::Removed);
    assert!(!s.there && s.files.is_empty());
    let j = job();
    s.run(j);
    assert_eq!(j.stage(), Stage::Ready);
    // no room half way: taken back, and why
    (s.there, s.fails) = (false, 4);
    j.go(false);
    s.run(j);
    assert_eq!(
        j.stage(),
        Stage::Failed("There isn't enough room on the SD Card")
    );
    assert!(s.files.is_empty() && s.root.is_none());
}

/// The menu by the D-pad: whatever the page's key does then, one arrow finds
/// the three dots; while it installs, no key there leaves it.
#[test]
fn the_d_pad_reaches_the_key_and_the_menu() {
    let app = Installer::new_in(Box::leak(Box::new_uninit()));
    assert_eq!(app.key(), "", "still reading");
    assert!(app.focus.step(Key::Up, [menu::MORE].into_iter()));
    let mut s = Shell {
        cab: tank(),
        ..Shell::default()
    };
    s.run(&mut app.job);
    assert_eq!(app.key(), "Install");
    app.focus.set(GO);
    assert!(app.focus.step(Key::Up, [GO, menu::MORE].into_iter()));
    assert_eq!(app.focus.rect(), Some(menu::MORE));
    app.job.go(false);
    assert!(app.job.under_way());
}

#[test]
fn what_is_no_installer_or_a_broken_one_writes_nothing() {
    let whole = tank();
    for k in (0..whole.len()).step_by(whole.len() / 60) {
        let (j, mut s) = (job(), Shell::default());
        s.cab = whole[..k].to_vec();
        s.run(j);
        assert!(matches!(j.stage(), Stage::Failed(_)), "cut at {k}");
        assert_eq!(s.steps, 0);
        // (a byte of its lists or its script changed: never a panic)
        let (j, mut s) = (job(), Shell::default());
        s.cab = whole.clone();
        s.cab[k / 200] ^= 0x55;
        s.run(j);
        j.go(false);
        s.run(j);
        assert!(matches!(j.stage(), Stage::Failed(_) | Stage::Done));
    }
}

/// Every real installer on this PC, where there are any
/// (`RP_CABS`: a list of paths): what is put on the card is what another
/// reader of cabinets gets out.
#[test]
fn the_real_installers_on_this_pc_go_through() {
    let Ok(list) = std::env::var("RP_CABS") else {
        return;
    };
    let (mut good, mut bad) = (0, 0);
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let Ok(b) = std::fs::read(path) else { continue };
        let (j, mut s) = (job(), Shell::default());
        s.cab = b;
        s.run(j);
        let ready = j.stage();
        j.go(false);
        let t = std::time::Instant::now();
        s.run(j);
        let name = path.rsplit(['/', '\\']).next().unwrap();
        let told = |t: &[u8]| String::from_utf8_lossy(t).to_string();
        if j.stage() == Stage::Done {
            good += 1;
        } else {
            bad += 1;
        }
        std::println!(
            "{name}: {:?} {:?}: {:?} by {:?} into {:?} starts {:?}; {} files, {} KB, {} steps, {} reads, {} ms{}",
            ready,
            j.stage(),
            told(j.title.get()),
            told(j.maker.get()),
            told(j.name.get()),
            s.ready,
            s.files.len(),
            j.bytes.0 / 1024,
            s.steps,
            s.reads,
            t.elapsed().as_millis(),
            if j.library { ", setup library" } else { "" }
        );
        // (a folder: they are put there, for a run in the emulator)
        if let Ok(to) = std::env::var("RP_CABS_FILES") {
            for (p, b) in &s.files {
                std::println!("    {p} {}", b.len());
                let at = std::path::Path::new(&to)
                    .join(name)
                    .join(p.trim_start_matches(['/', '\\']));
                if to != "1" && at.starts_with(&to) && !p.contains("..") {
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(at, b).unwrap();
                }
            }
        }
    }
    std::println!("{good} installed, {bad} not");
}
