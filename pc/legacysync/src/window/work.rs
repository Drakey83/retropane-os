//! The window's work, on a thread of its own: the X51v's card looked for,
//! synced as it comes, its folders listed and copied. The window only ever
//! reads what this last wrote, so it never waits for a card.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{Places, explorer, shell};
use crate::desk::{Settings, Video, folder};
use crate::spotify::{auth::now, player};
use crate::stream::{home, process};
use crate::sync::{self, Folder, How, Only, Side, Sort};

/// Something to do.
pub(super) enum Job {
    /// Every kind, now.
    Sync,
    /// The X51v's own files kept here as they are.
    BackUp,
    /// A folder of the card's listed.
    List(String),
    /// A file of the card's copied here.
    Get(String),
    /// Files copied into a folder of the card's.
    Put(String, Vec<PathBuf>),
    /// Started with Windows, or no longer.
    Start,
    /// Spotify's player started.
    Soloist,
}

/// What the window reads.
#[derive(Clone, Default)]
pub(super) struct Look {
    pub(super) kinds: Vec<How>,
    /// The card's root, its free bytes and all its bytes.
    pub(super) card: Option<(PathBuf, (u64, u64))>,
    pub(super) videos: Vec<Video>,
    pub(super) wrong: String,
    pub(super) soloist: bool,
    pub(super) soloist_here: bool,
    pub(super) start: bool,
    said: Vec<String>,
    stop: bool,
    set: Settings,
}

/// What the threads share.
#[derive(Clone, Default)]
pub(super) struct Share(Arc<Mutex<Look>>);

impl Share {
    fn lock(&self) -> MutexGuard<'_, Look> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// What went wrong, for the page ("" : nothing now).
    pub(super) fn wrong(&self, why: &str) {
        self.lock().wrong = why.into();
    }
    /// What is being done ends at its next file.
    pub(super) fn stop(&self) {
        self.lock().stop = true;
    }
    /// What was said for the page since the last time.
    pub(super) fn said(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().said)
    }
}

/// The worker.
pub(super) struct Work {
    share: Share,
    jobs: Sender<Job>,
}

/// How often the card is looked for.
const EVERY: Duration = Duration::from_secs(2);
/// A card that stays is synced again this often, when it syncs by itself.
const AGAIN: Duration = Duration::from_secs(60);

impl Work {
    pub(super) fn start(places: Places, set: &Settings) -> Self {
        let share = Share::default();
        {
            let mut l = share.lock();
            l.kinds = kept(&places);
            l.set = set.clone();
            l.start = started(None);
        }
        let (jobs, todo) = mpsc::channel();
        let hand = Hand {
            places,
            share: share.clone(),
        };
        std::thread::spawn(move || {
            let mut last: Option<Instant> = None;
            hand.videos();
            loop {
                hand.look();
                let job = match todo.recv_timeout(EVERY) {
                    Ok(j) => Some(j),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let by_itself = hand.share.lock().set.dock;
                match job {
                    Some(j) => hand.job(j),
                    None if hand.card().is_none() => last = None,
                    None if by_itself && last.is_none_or(|t| t.elapsed() > AGAIN) => {
                        hand.sync();
                        last = Some(Instant::now());
                    }
                    None => {}
                }
            }
        });
        Self { share, jobs }
    }

    pub(super) fn share(&self) -> Share {
        self.share.clone()
    }
    pub(super) fn look(&self) -> Look {
        self.share.lock().clone()
    }
    pub(super) fn set(&self, s: &Settings) {
        self.share.lock().set = s.clone();
    }
    pub(super) fn ask(&self, j: Job) {
        let _ = self.jobs.send(j);
    }
}

/// When each kind was last synced, kept between runs.
const TIMES: &str = "synced.txt";

fn kept(places: &Places) -> Vec<How> {
    let t = std::fs::read_to_string(places.own.join(TIMES)).unwrap_or_default();
    let at = |k: Sort| -> Option<u64> {
        let mut lines = t.lines().filter_map(|l| l.split_once('='));
        lines.find(|l| l.0 == k.name())?.1.parse().ok()
    };
    let same = |at| How::Same {
        at,
        came: 0,
        went: 0,
    };
    let all = Sort::ALL.iter();
    all.map(|&k| at(k).map_or(How::Never, same)).collect()
}

/// Whether Windows starts LegacySync; `on` sets it.
fn started(on: Option<bool>) -> bool {
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "RetroPane LegacySync";
    let reg = |args: &[&str]| {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        std::process::Command::new("reg.exe")
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    match on {
        Some(true) => {
            let exe = std::env::current_exe().unwrap_or_default();
            let v = format!("\"{}\" --hidden", exe.display());
            reg(&["add", RUN, "/v", NAME, "/t", "REG_SZ", "/d", &v, "/f"]);
        }
        Some(false) => {
            reg(&["delete", RUN, "/v", NAME, "/f"]);
        }
        None => {}
    }
    reg(&["query", RUN, "/v", NAME])
}

struct Hand {
    places: Places,
    share: Share,
}

impl Hand {
    fn card(&self) -> Option<PathBuf> {
        self.share.lock().card.clone().map(|c| c.0)
    }

    /// The card looked for, and Soloist.
    fn look(&self) {
        let card = match &self.places.tried {
            Some(t) => Some(t.join("card")).filter(|c| c.is_dir()),
            // the X51v's, by its own files: never a camera's or a stick
            None => (b'D'..=b'Z')
                .map(|l| PathBuf::from(format!("{}:\\", l as char)))
                .find(|r| r.join("RPPIM").is_dir()),
        };
        let card = card.and_then(|c| shell::room(&c).map(|r| (c, r)));
        let here = player::soloist_folder().is_some_and(|p| p.parent().is_some_and(Path::is_dir));
        let runs = process::find(home::PROGRAM).is_some();
        let mut l = self.share.lock();
        l.card = card;
        (l.soloist, l.soloist_here) = (runs, here || runs);
    }

    fn job(&self, j: Job) {
        let card = self.card().ok_or("The X51v's card isn't here".to_string());
        let done = match j {
            Job::Sync => card.map(|_| self.sync()),
            Job::List(at) => card.and_then(|c| self.list(&c, &at)),
            Job::Get(at) => card.and_then(|c| self.get(&c, &at)),
            Job::Put(at, files) => card.and_then(|c| self.put(&c, &at, &files)),
            Job::BackUp => Err("Back up isn't built yet".into()),
            Job::Start => {
                let on = !self.share.lock().start;
                let is = started(Some(on));
                self.share.lock().start = is;
                Ok(())
            }
            Job::Soloist => std::process::Command::new(home::PROGRAM)
                .spawn()
                .map(drop)
                .map_err(|e| format!("Soloist wouldn't start: {e}")),
        };
        self.share.wrong(&done.err().unwrap_or_default());
    }

    /// Each wanted kind, in turn.
    fn sync(&self) {
        let Some(card) = self.card() else { return };
        let before = kept(&self.places);
        let set = {
            let mut l = self.share.lock();
            l.stop = false;
            let set = l.set.clone();
            for (k, h) in Sort::ALL.iter().zip(&mut l.kinds) {
                if !set.off.contains(k) {
                    *h = How::Waiting;
                }
            }
            set
        };
        for (i, &k) in Sort::ALL.iter().enumerate() {
            if set.off.contains(&k) {
                continue;
            }
            let stopped = || self.share.lock().stop;
            let how = if stopped() {
                before[i].clone()
            } else {
                match self.one(k, &card, &set, i) {
                    Ok((came, went)) => How::Same {
                        at: now(),
                        came,
                        went,
                    },
                    Err(_) if stopped() => before[i].clone(),
                    Err(why) => How::No(why),
                }
            };
            self.share.lock().kinds[i] = how;
        }
        let mut t = String::new();
        for (k, h) in Sort::ALL.iter().zip(&self.share.lock().kinds) {
            if let How::Same { at, .. } = h {
                t += &format!("{}={at}\n", k.name());
            }
        }
        let _ = std::fs::write(self.places.own.join(TIMES), t);
    }

    /// One kind: what came and what went.
    fn one(
        &self,
        k: Sort,
        card: &Path,
        set: &Settings,
        i: usize,
    ) -> Result<(usize, usize), String> {
        let mut said = |a: usize, n: usize| {
            let mut l = self.share.lock();
            l.kinds[i] = How::Doing(a, n);
            !l.stop
        };
        said(0, 0);
        if k == Sort::Recordings {
            if !card.join("Recordings").is_dir() {
                return Ok((0, 0));
            }
            let said = |a, n| self.share.lock().kinds[i] = How::Doing(a, n);
            let n = crate::recordings::receive_from(card, &self.places.videos, &said)?;
            self.videos();
            return Ok((n, 0));
        }
        let books = self.places.own.join("books");
        std::fs::create_dir_all(&books).map_err(|e| e.to_string())?;
        // (a card is known by its number: another one starts its own)
        let one = books.join(format!("{:08x}-{}", shell::serial(card), k.name()));
        let book = one.with_extension("txt");
        let kept = self.places.own.join("taken away").join(k.name());
        let here = Folder(self.places.docs.join(k.name()));
        let r = match (k.on_card(), k.ending()) {
            (Some(there), _) => {
                let there = Folder(card.join(there));
                sync::sync(&there, &here, &book, &kept, set.both, &mut said)?
            }
            (None, Some(end)) => {
                let here = Only { at: here, end };
                sync::organizer(card, &shell::east, |o| {
                    let there = o.view(k, &one.with_extension("names"));
                    let r = sync::sync(&there, &here, &book, &kept, set.both, &mut said)?;
                    for (name, b) in there.ink() {
                        if here.at.read(&name).ok().as_ref() != Some(&b) {
                            here.at.write(&name, &b)?;
                        }
                    }
                    Ok::<_, String>(r)
                })??
            }
            (None, None) => return Err("not files".into()),
        };
        if let Some(why) = r.left.first() {
            let more = match r.left.len() {
                1 => String::new(),
                n => format!(" (and {} more)", n - 1),
            };
            return Err(format!("{why}{more}"));
        }
        Ok((r.came + r.twice, r.went + r.twice))
    }

    /// The videos there are, the newest first.
    fn videos(&self) {
        let mut v: Vec<Video> = Vec::new();
        let all = std::fs::read_dir(&self.places.videos);
        for e in all.into_iter().flatten().flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            let low = file.to_lowercase();
            let Ok(m) = e.metadata() else { continue };
            if m.is_file() && (low.ends_with(".mp4") || low.ends_with(".avi")) {
                let at = m.modified().ok();
                let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                v.push(Video {
                    file,
                    at: at.map_or(0, |d| d.as_secs()),
                    size: m.len(),
                });
            }
        }
        v.sort_by_key(|v| std::cmp::Reverse(v.at));
        self.share.lock().videos = v;
    }

    /// A folder of the card's, its folders first, for the page.
    fn list(&self, card: &Path, at: &str) -> Result<(), String> {
        let dir = inside(card, at)?;
        let mut v: Vec<(String, i64)> = Vec::new();
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(m) = e.metadata() else { continue };
            if !hidden(&m) {
                let size = i64::try_from(m.len()).unwrap_or(i64::MAX);
                v.push((name, if m.is_dir() { -1 } else { size }));
            }
        }
        v.sort_by_key(|(n, s)| (*s >= 0, n.to_lowercase()));
        self.share.lock().said.push(folder(at, &v));
        Ok(())
    }

    fn get(&self, card: &Path, at: &str) -> Result<(), String> {
        let from = inside(card, at)?;
        let name = from.file_name().ok_or("not a file")?.to_string_lossy();
        let to = Folder(self.places.docs.join("Copied"));
        let b = std::fs::read(&from).map_err(|e| format!("{at}: {e}"))?;
        to.write(&name, &b)?;
        explorer(&to.0.join(&*name), true);
        Ok(())
    }

    fn put(&self, card: &Path, at: &str, files: &[PathBuf]) -> Result<(), String> {
        let dir = inside(card, at)?;
        let done = files.iter().try_for_each(|f| {
            let name = f.file_name().ok_or("not a file")?.to_string_lossy();
            if dir.join(&*name).exists() {
                return Err(format!("{name} is on the X51v already"));
            }
            let b = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
            Folder(dir.clone()).write(&name, &b).map(drop)
        });
        self.list(card, at)?;
        done
    }
}

/// `at` in the card, never out of it.
fn inside(card: &Path, at: &str) -> Result<PathBuf, String> {
    let name = |p: &str| !matches!(p, "" | "." | "..") && !p.contains(['\\', ':']);
    if at.is_empty() {
        Ok(card.into())
    } else if at.split('/').all(name) {
        Ok(at.split('/').fold(card.into(), |p: PathBuf, n| p.join(n)))
    } else {
        Err(format!("{at}: not a place on the card"))
    }
}

fn hidden(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & (2 | 4) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leads_out_of_the_card() {
        let c = Path::new(r"C:\card");
        assert_eq!(inside(c, "a/b.txt").unwrap(), c.join("a").join("b.txt"));
        assert_eq!(inside(c, "").unwrap(), c);
        for n in ["../x", "a/../../x", "a//b", "C:/x", r"a\..\..\x", "/x"] {
            assert!(inside(c, n).is_err(), "{n}");
        }
    }
}
