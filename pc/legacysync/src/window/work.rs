//! The window's work, on a thread of its own: the X51v's card looked for,
//! synced as it comes, its folders listed and copied. The window only ever
//! reads what this last wrote, so it never waits for a card.

use crate::capture::crop::Cut;
use crate::capture::smaller::To;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{Places, explorer, shell};
use crate::desk::{Backs, Plays, Settings, Video, folder};
use crate::spotify::{auth::now, player};
use crate::stream::{home, outputs, process};
use crate::sync::live::{SORTS, Shared};
use crate::sync::{self, Folder, How, Only, Organizer, Side, Sort, backup};

/// Something to do.
pub(super) enum Job {
    /// Every kind, now.
    Sync,
    /// The X51v's card kept here as it is.
    BackUp,
    /// The card put back as it was then (backed up first).
    PutBack(u64),
    /// That day's backup dropped.
    Drop(u64),
    /// The backups' password set (empty: none).
    Lock(String),
    /// Their password, given to this PC.
    Unlock(String),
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
    /// Every recording here made a video again (R842).
    Render,
    /// The videos picked made again from their recordings (R1079).
    Remake(Vec<String>),
    /// A part of a video saved as a copy (R1077): the video by name, and
    /// what of it.
    Crop(String, Cut),
    /// The videos here listed again (R894: one made from a recording that
    /// came over the link).
    Videos,
}

/// What the window reads.
#[derive(Clone, Default)]
pub(super) struct Look {
    pub(super) kinds: Vec<How>,
    /// The card's root, its free bytes and all its bytes.
    pub(super) card: Option<(PathBuf, (u64, u64))>,
    pub(super) videos: Vec<Video>,
    pub(super) wrong: String,
    pub(super) backs: Backs,
    pub(super) soloist: bool,
    /// Its program is known on this PC.
    pub(super) soloist_found: bool,
    pub(super) soloist_here: bool,
    /// The output Soloist plays into unheard, when the X51v alone plays
    /// (R861); `None` with X51v chosen: this PC has none, so it is heard
    /// here too.
    pub(super) quiet: Option<String>,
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
    /// A message for the page (JSON), sent at the next tick.
    pub(super) fn say(&self, json: String) {
        self.lock().said.push(json);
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
    videos: PathBuf,
}

/// How often the card is looked for.
const EVERY: Duration = Duration::from_secs(2);

impl Work {
    pub(super) fn start(places: Places, set: &Settings, live: Arc<Shared>) -> Self {
        let share = Share::default();
        let videos = places.videos.clone();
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
            live,
            started: std::cell::Cell::new(None),
        };
        std::thread::spawn(move || {
            // how this PC's folders were as they were last made the same
            let mut last: Option<u64> = None;
            let mut seen = 0;
            let mut had_card = false;
            let mut waiting = crate::recordings::Waiting::default();
            hand.videos();
            hand.backs("");
            loop {
                hand.look();
                let job = match todo.recv_timeout(EVERY) {
                    Ok(j) => Some(j),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let by_itself = hand.share.lock().set.auto;
                // R894 (2026-12-19): the card's coming back (the X51v on
                // its loader, a link send cut halfway) is always new, so
                // its recordings are looked at again; before, the live
                // link's sync left `last` the same and the card's new
                // recording waited unseen
                let has_card = hand.card().is_some();
                if has_card && !had_card {
                    last = None;
                    seen = 0;
                }
                had_card = has_card;
                // (2026-12-24, a video replaced while the window was open:
                // the folder listed again as it is, and the page asks for
                // a changed video by a new address)
                if job.is_none() {
                    hand.videos();
                    hand.films(&mut waiting);
                }
                match job {
                    Some(j) => hand.job(j),
                    None if hand.card().is_none() => {
                        let ready = hand.live.live().ready().is_some();
                        let now = if ready && by_itself { hand.here() } else { 0 };
                        let theirs = hand.live.live().fresh();
                        if !(ready && by_itself) {
                            last = None;
                        } else if theirs || last != Some(now) && (last.is_none() || seen == now) {
                            hand.sync_live();
                            last = Some(hand.here());
                        }
                        seen = now;
                    }
                    // as it comes, and as anything here changes: once it
                    // is the same twice, so no file is taken half saved
                    None if by_itself => {
                        let now = hand.here();
                        if last.is_none() || last != Some(now) && seen == now {
                            hand.sync();
                            last = Some(hand.here());
                        }
                        seen = now;
                    }
                    None => {}
                }
            }
        });
        Self {
            share,
            jobs,
            videos,
        }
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

    /// The video `name` made smaller as a copy beside it (R1270), on a
    /// thread of its own: it takes minutes, and what is kept the same with
    /// the X51v never waits on it.
    pub(super) fn smaller(&self, name: String, to: To) {
        let (at, share) = (self.videos.clone(), self.share.clone());
        std::thread::spawn(move || {
            if !share.lock().videos.iter().any(|v| v.file == name) {
                return share.wrong("That video isn't here any more");
            }
            let r = crate::recordings::smaller_copy(&at.join(&name), to);
            list_videos(&at, &share);
            share.wrong(&r.err().unwrap_or_default());
        });
    }
}

/// The videos there are, the newest first.
fn list_videos(at: &Path, share: &Share) {
    let mut v: Vec<Video> = Vec::new();
    let all = std::fs::read_dir(at);
    for e in all.into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let low = file.to_lowercase();
        let Ok(m) = e.metadata() else { continue };
        if m.is_file() && (low.ends_with(".mp4") || low.ends_with(".avi")) {
            let at = m.modified().ok();
            let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            v.push(Video {
                lacks: crate::recordings::lacks(&file),
                file,
                at: at.map_or(0, |d| d.as_secs()),
                size: m.len(),
            });
        }
    }
    v.sort_by_key(|v| std::cmp::Reverse(v.at));
    share.lock().videos = v;
}

/// The backups' key, on this PC.
const KEY: &str = "backups-key";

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
    /// The organizer of the X51v that runs, over its connection.
    live: Arc<Shared>,
    /// When Soloist was last started by us (once a minute at most).
    started: std::cell::Cell<Option<std::time::Instant>>,
}

/// The file that keeps where Soloist runs from (R836: it was found on the
/// PATH alone, and the wasn't there).
const SOLOIST_AT: &str = "soloist-path.txt";
/// The Soloist this LegacySync started: its process and its options, so
/// one started by hand, by another LegacySync or before the switch moved is
/// started again with the options wanted now (R861).
const SOLOIST_RUN: &str = "soloist-run.txt";

/// The kept line for a Soloist started as `pid` with `args`.
fn run_line(pid: u32, args: &[String]) -> String {
    format!("{pid} {}", args.join(" "))
}

/// `soloist.exe` where it is put: a folder on the PATH, the Downloads
/// folder or a folder in it (its release unpacked), or a program folder.
fn find_soloist() -> Option<PathBuf> {
    let exe = home::PROGRAM;
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for (var, sub) in [("USERPROFILE", "Downloads"), ("LOCALAPPDATA", "Programs")] {
        if let Some(base) = std::env::var_os(var) {
            let d = PathBuf::from(base).join(sub);
            dirs.push(d.clone());
            dirs.extend(
                std::fs::read_dir(&d)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir()),
            );
        }
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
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
        let pid = process::find(home::PROGRAM);
        let runs = pid.is_some();
        self.keep_soloist(pid, here);
        let found = runs || self.soloist_program().is_file();
        let mut l = self.share.lock();
        l.soloist_found = found;
        l.card = card;
        (l.soloist, l.soloist_here) = (runs, here || runs);
    }

    /// Soloist kept running (R836): where it runs from is kept the first
    /// time it is seen, and once it has been set up (its data folder) it
    /// is started again with the hub's options whenever it isn't
    /// running, once a minute at most.
    fn keep_soloist(&self, pid: Option<u32>, set_up: bool) {
        let at = self.places.own.join(SOLOIST_AT);
        let recent = self
            .started
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        if let Some(pid) = pid {
            if let Some(path) = process::path_of(pid) {
                let path = path.to_string_lossy().into_owned();
                if std::fs::read_to_string(&at).ok().as_deref() != Some(path.as_str()) {
                    let _ = std::fs::write(&at, path);
                }
            }
            // started with other options than the switch wants: again
            let kept = std::fs::read_to_string(self.places.own.join(SOLOIST_RUN));
            if kept.ok() != Some(run_line(pid, &self.soloist_args())) && !recent {
                self.started.set(Some(std::time::Instant::now()));
                if process::stop(pid) {
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = self.start_soloist();
                }
            }
            return;
        }
        if pid.is_none() && set_up && !recent && self.soloist_program().is_file() {
            self.started.set(Some(std::time::Instant::now()));
            let _ = self.start_soloist();
        }
    }

    /// Soloist's program: where it was seen running, else found where its
    /// download lands (kept then), else its name (the PATH's). The user's,
    /// 2026-12-17: in Downloads, never seen running by this LegacySync, and
    /// not on the PATH, so Start did nothing.
    fn soloist_program(&self) -> PathBuf {
        let at = self.places.own.join(SOLOIST_AT);
        if let Ok(p) = std::fs::read_to_string(&at)
            && Path::new(p.trim()).is_file()
        {
            return PathBuf::from(p.trim());
        }
        match find_soloist() {
            Some(p) => {
                let _ = std::fs::write(&at, p.to_string_lossy().as_bytes());
                p
            }
            None => PathBuf::from(home::PROGRAM),
        }
    }

    /// Soloist's options as the switch wants them now (R861): the X51v
    /// alone, into the output nobody hears where this PC has one.
    fn soloist_args(&self) -> Vec<String> {
        let plays = self.share.lock().set.plays;
        let quiet = if plays == Plays::X51v {
            let all = outputs::all();
            outputs::unheard(&all).cloned()
        } else {
            None
        };
        let args = home::soloist_args(quiet.as_ref().map(|o| o.id.as_str()));
        self.share.lock().quiet = quiet.map(|o| o.name);
        args
    }

    fn start_soloist(&self) -> Result<(), String> {
        use std::os::windows::process::CommandExt as _;
        // (a console program: no window of its own on the owner's desktop)
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let args = self.soloist_args();
        let child = std::process::Command::new(self.soloist_program())
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Soloist wouldn't start: {e}"))?;
        let _ = std::fs::write(
            self.places.own.join(SOLOIST_RUN),
            run_line(child.id(), &args),
        );
        Ok(())
    }

    fn job(&self, j: Job) {
        let card = self.card().ok_or("The X51v's card isn't here".to_string());
        let done = match j {
            Job::Sync if card.is_err() && self.live.live().ready().is_some() => {
                self.sync_live();
                Ok(())
            }
            Job::Sync => card.map(|_| self.sync()),
            Job::List(at) => card.and_then(|c| self.list(&c, &at)),
            Job::Get(at) => card.and_then(|c| self.get(&c, &at)),
            Job::Put(at, files) => card.and_then(|c| self.put(&c, &at, &files)),
            Job::BackUp => card.and_then(|c| self.back_up(&c).map(|()| self.backs("Backed up"))),
            Job::PutBack(when) => card.and_then(|c| self.put_back(&c, when)),
            Job::Drop(when) => self.store().drop_day(when).map(|()| self.backs("")),
            Job::Lock(word) => self.lock(&word),
            Job::Unlock(word) => backup::unlock(&self.kept(), &word)
                .and_then(|k| self.keep_key(Some(k)))
                .map(|()| self.backs("")),
            Job::Start => {
                let on = !self.share.lock().start;
                let is = started(Some(on));
                self.share.lock().start = is;
                Ok(())
            }
            Job::Soloist => self.start_soloist(),
            Job::Render => self.render(card.as_ref().ok().map(PathBuf::as_path), None),
            Job::Remake(names) => {
                self.render(card.as_ref().ok().map(PathBuf::as_path), Some(&names))
            }
            Job::Crop(name, cut) => self.crop(&name, cut),
            Job::Videos => {
                self.videos();
                Ok(())
            }
        };
        self.share.wrong(&done.err().unwrap_or_default());
        self.share.lock().backs.doing = None;
    }

    /// Where the backups lie: beside what is kept the same, the owner's to
    /// copy anywhere.
    fn kept(&self) -> PathBuf {
        self.places.docs.join("Backups")
    }

    fn store(&self) -> backup::Store {
        let key = std::fs::read(self.places.own.join(KEY)).ok();
        backup::Store::new(&self.kept(), key.and_then(|k| k.try_into().ok()))
    }

    /// The backups' key kept on this PC, so they need no password typed
    /// here: it guards the folder where it is copied to.
    fn keep_key(&self, k: Option<backup::Key>) -> Result<(), String> {
        let f = self.places.own.join(KEY);
        match k {
            Some(k) => std::fs::write(&f, k).map_err(|e| format!("{}: {e}", f.display())),
            None => {
                let _ = std::fs::remove_file(&f);
                Ok(())
            }
        }
    }

    /// The backups looked at again, `said` of the last thing done.
    fn backs(&self, said: &str) {
        let days = self.store().days();
        let locked = backup::locked(&self.kept());
        let shut = locked && !self.places.own.join(KEY).is_file();
        self.share.lock().backs = Backs {
            days,
            locked,
            shut,
            doing: None,
            said: said.into(),
        };
    }

    fn going(&self, what: &'static str) -> impl FnMut(usize, usize) -> bool + '_ {
        self.share.lock().stop = false;
        move |k, n| {
            let mut l = self.share.lock();
            l.backs.doing = Some((what, k, n));
            !l.stop
        }
    }

    /// What this PC's folders hold, as one number.
    fn here(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let set = self.share.lock().set.clone();
        let mut h = DefaultHasher::new();
        for k in Sort::ALL.iter().filter(|k| !set.off.contains(k)) {
            let all = Folder(self.places.docs.join(k.name())).list();
            for (path, i) in all.unwrap_or_default() {
                (path, i.size, i.when).hash(&mut h);
            }
        }
        h.finish()
    }

    /// A card LegacySync never wrote to: what it may write to kept first,
    /// so its first sync can be undone whole.
    fn before_first(&self, card: &Path) -> Result<(), String> {
        let mark = self
            .places
            .own
            .join("books")
            .join(format!("{:08x}-kept", shell::serial(card)));
        if mark.is_file() {
            return Ok(());
        }
        const MINE: [&str; 3] = ["RPPIM", "Pictures", "Documents"];
        let of = |d: &str| MINE.contains(&d);
        if MINE.iter().any(|d| card.join(d).is_dir()) {
            self.kept_of(card, &of)?;
            self.backs("Kept before the first sync");
        }
        let _ = std::fs::create_dir_all(self.places.own.join("books"));
        std::fs::write(&mark, b"").map_err(|e| format!("{}: {e}", mark.display()))
    }

    fn back_up(&self, card: &Path) -> Result<(), String> {
        let set = self.share.lock().set.clone();
        // songs and recordings this PC has already aren't kept twice
        let not = [Sort::Music, Sort::Recordings];
        let of = |d: &str| !not.iter().any(|k| k.name() == d && !set.off.contains(k));
        self.kept_of(card, &of)
    }

    fn kept_of(&self, card: &Path, of: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if self.share.lock().backs.shut {
            return Err("Type the backups' password first".into());
        }
        let mut said = self.going("Backing up");
        self.store()
            .take(&Folder(card.into()), of, now(), &mut said)
            .map(drop)
    }

    fn put_back(&self, card: &Path, when: u64) -> Result<(), String> {
        self.back_up(card)?;
        let mut said = self.going("Restoring");
        let n = self
            .store()
            .put_back(when, &Folder(card.into()), &mut said)?;
        self.backs(&match n {
            0 => "Nothing was different".into(),
            1 => "Restored, 1 file changed".into(),
            n => format!("Restored, {n} files changed"),
        });
        Ok(())
    }

    fn lock(&self, word: &str) -> Result<(), String> {
        if self.share.lock().backs.shut {
            return Err("Type the backups' password first".into());
        }
        self.share.lock().backs.doing = Some(("Changing the password", 0, 1));
        let mut salt = [0; 16];
        crate::stream::random::fill(&mut salt)?;
        let key = self.store().lock(word, salt, backup::ROUNDS)?;
        self.keep_key(key)?;
        self.backs(if word.is_empty() {
            "The password is off"
        } else {
            "The password is on"
        });
        Ok(())
    }

    /// The organizer's kinds with the X51v that runs, over its connection
    /// (its other folders are its card's: [`Self::sync`]).
    fn sync_live(&self) {
        let set = self.share.lock().set.clone();
        let on: Vec<(usize, Sort)> = Sort::ALL.into_iter().enumerate().collect();
        let on = on
            .into_iter()
            .filter(|(_, k)| SORTS.contains(k) && !set.off.contains(k));
        let on: Vec<(usize, Sort)> = on.collect();
        let mut live = self.live.live();
        let Some(card) = live.ready() else { return };
        live.looked();
        self.share.lock().stop = false;
        let books = self.places.own.join("books");
        let mut how = vec![(0, 0); on.len()];
        let done = self.live_first(&live, &books, card).and_then(|()| {
            live.sync(&books, &shell::east, |o, books| {
                for ((i, k), how) in on.iter().zip(&mut how) {
                    let one = books.join(format!("{card:08x}-{}", k.name()));
                    *how = self.records(o, *k, &one, &set, *i)?;
                }
                Ok(())
            })
        });
        let why = match done {
            Ok(((), m)) => {
                if let Some(m) = m {
                    self.live.tell(m);
                }
                None
            }
            Err(why) => Some(why),
        };
        drop(live);
        let mut l = self.share.lock();
        l.backs.doing = None;
        for ((i, _), (came, went)) in on.iter().zip(how) {
            l.kinds[*i] = match &why {
                None => How::Same {
                    at: now(),
                    came,
                    went,
                },
                Some(why) => How::No(why.clone()),
            };
        }
        drop(l);
        self.keep_times();
    }

    /// [`Self::before_first`] for the organizer of an X51v that runs.
    fn live_first(&self, live: &sync::live::Live, books: &Path, card: u32) -> Result<(), String> {
        let e = |e: std::io::Error| format!("{}: {e}", books.display());
        // (its own mark: the card in this PC is kept with its pictures and
        // documents too, before those are first written)
        let mark = books.join(format!("{card:08x}-kept-live"));
        if mark.is_file() {
            return Ok(());
        }
        let made = books.join("before");
        std::fs::create_dir_all(books).map_err(e)?;
        live.card_files(&made.join("RPPIM"))?;
        let done = self.kept_of(&made, &|_| true);
        let _ = std::fs::remove_dir_all(&made);
        done.map_err(|why| format!("Not backed up first: {why}"))?;
        self.backs("Kept before the first sync");
        std::fs::write(&mark, b"").map_err(e)
    }

    /// Each wanted kind, in turn.
    fn sync(&self) {
        let Some(card) = self.card() else { return };
        if let Err(why) = self.before_first(&card) {
            // (nothing is written to a card that couldn't be kept)
            let mut l = self.share.lock();
            l.backs.doing = None;
            let off = l.set.off.clone();
            for (k, h) in Sort::ALL.iter().zip(&mut l.kinds) {
                if !off.contains(k) {
                    *h = How::No(format!("Not backed up first: {why}"));
                }
            }
            return;
        }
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
        self.keep_times();
    }

    /// When each kind was last made the same, for the next start.
    fn keep_times(&self) {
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
                let r = sync::sync(&there, &here, &book, &kept, set.both, &mut said)?;
                if k == Sort::Music {
                    // R939: each new song's loudness, so it plays at
                    // Spotify's level; a failure leaves the songs as
                    // mastered and the sync as it went
                    let _ = crate::levels::refresh(&there.0, &mut |a, n| {
                        said(a, n);
                    });
                }
                r
            }
            (None, Some(_)) => {
                return sync::organizer(card, &shell::east, |o| self.records(o, k, &one, set, i))?;
            }
            (None, None) => return Err("not files".into()),
        };
        done(&r)
    }

    /// One kind of the organizer's in `o`, its book `one`: what came and
    /// what went.
    fn records(
        &self,
        o: &Organizer<'_>,
        k: Sort,
        one: &Path,
        set: &Settings,
        i: usize,
    ) -> Result<(usize, usize), String> {
        let mut said = |a: usize, n: usize| {
            let mut l = self.share.lock();
            l.kinds[i] = How::Doing(a, n);
            !l.stop
        };
        let here = Only {
            at: Folder(self.places.docs.join(k.name())),
            end: k.ending().ok_or("not files")?,
        };
        let kept = self.places.own.join("taken away").join(k.name());
        let there = o.view(k, &one.with_extension("names"));
        let book = one.with_extension("txt");
        let r = sync::sync(&there, &here, &book, &kept, set.both, &mut said)?;
        for (name, b) in there.ink() {
            if here.at.read(&name).ok().as_ref() != Some(&b) {
                here.at.write(&name, &b)?;
            }
        }
        done(&r)
    }

    /// Every recording here made a video again (`only`: those of the videos
    /// picked), said on the Recordings row.
    fn render(&self, card: Option<&Path>, only: Option<&[String]>) -> Result<(), String> {
        let i = Sort::ALL.iter().position(|k| *k == Sort::Recordings);
        let mut said = |a: usize, n: usize| {
            let mut l = self.share.lock();
            if let Some(i) = i {
                l.kinds[i] = if a < n {
                    How::Doing(a, n)
                } else {
                    How::Same {
                        at: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs()),
                        came: a,
                        went: 0,
                    }
                };
            }
            !l.stop
        };
        let r = crate::recordings::render_again(&self.places.videos, card, only, &mut said);
        self.videos();
        // (R894: a Render that found nothing said nothing, and looked dead)
        match r {
            Ok(0) if only.is_some_and(|o| o.iter().all(|n| crate::recordings::is_copy(n))) => Err("A copy is made from its video: make it from that video again instead".into()),
            Ok(0) if only.is_some() => Err("The recording this video was made from isn't on this PC any more, so it can't be made again".into()),
            Ok(0) if crate::recordings::making() > 0 => Err("A video is being made now: it shows here when it's done".into()),
            Ok(0) => Err("Every recording here has its video. To make one again, select it and press Remake".into()),
            r => r.map(|_| ()),
        }
    }

    /// The videos that waited for a film which is here now, made again. (A
    /// try-out has no drives of the to look at.)
    fn films(&self, waiting: &mut crate::recordings::Waiting) {
        if self.places.tried.is_some() || crate::recordings::making() > 0 {
            return;
        }
        let come = waiting.come(&self.places.videos);
        if !come.is_empty()
            && let Err(e) = self.render(self.card().as_deref(), Some(&come))
        {
            self.share.wrong(&e);
        }
    }

    /// The part `cut` of the video `name` saved as a copy beside it: one
    /// the page was shown, by its name alone.
    fn crop(&self, name: &str, cut: Cut) -> Result<(), String> {
        if !self.share.lock().videos.iter().any(|v| v.file == name) {
            return Err("That video isn't here any more".into());
        }
        crate::capture::progress(1);
        let r = crate::recordings::crop_copy(&self.places.videos.join(name), cut, &|k| {
            crate::capture::progress(600 + k * 2 / 5);
        });
        crate::capture::rendered();
        self.videos();
        r.map(|_| ())
            .map_err(|e| format!("The copy couldn't be saved: {e}"))
    }

    fn videos(&self) {
        list_videos(&self.places.videos, &self.share);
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

/// What a sync did, as came and went; what was left is said.
fn done(r: &sync::Report) -> Result<(usize, usize), String> {
    if let Some(why) = r.left.first() {
        let more = match r.left.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        return Err(format!("{why}{more}"));
    }
    let both = r.twice + r.merged;
    Ok((r.came + both, r.went + both))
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

/// What deleting the videos `names` takes from `dir`: each one the page
/// was shown (a name it wasn't shown, another folder's or `..`, is left
/// alone), with the recording it was made from (`<name>.rpcap`, and a
/// half-received `.rpcap.part`) and that recording's game files
/// (`rec-<date>-<time>.dem`, `.rpin`, `.rpop`) when no video kept is made from it,
/// so Render now can't bring it back. `files` lists what is in `dir`.
fn drop_list(dir: &Path, shown: &[Video], names: &[String], files: &[String]) -> Vec<PathBuf> {
    let gone: Vec<&Video> = shown.iter().filter(|v| names.contains(&v.file)).collect();
    let kept: Vec<&Video> = shown.iter().filter(|v| !names.contains(&v.file)).collect();
    let mut out: Vec<String> = Vec::new();
    for v in &gone {
        out.push(v.file.clone());
        let stem = v.file.rsplit_once('.').map_or(v.file.as_str(), |s| s.0);
        // a kept video made from the same recording ("<stem> with game.avi")
        if kept.iter().any(|k| k.file.starts_with(stem)) {
            continue;
        }
        out.push(format!("{stem}.rpcap"));
        out.push(format!("{stem}.rpcap.part"));
        // "Screen Recording 2026-12-12 145008" -> "rec-20261212-145008"
        if let Some((day, time)) = stem
            .strip_prefix("Screen Recording ")
            .and_then(|s| s.split_once(' '))
        {
            let id = format!("rec-{}-{time}", day.replace('-', ""));
            // (each game after the first has a letter more: `b`, `c`, ...)
            let games = core::iter::once(String::new()).chain(('b'..='z').map(String::from));
            for game in games {
                for end in ["dem", "rpin", "rpop"] {
                    out.push(format!("{id}{game}.{end}"));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out.into_iter()
        .filter(|f| files.contains(f))
        .map(|f| dir.join(f))
        .collect()
}

impl Share {
    /// The videos `names` moved to the Recycle Bin at once (not queued
    /// behind a sync), with their recordings ([`drop_list`]), and the
    /// page's list without them; what went wrong said on the page.
    pub(super) fn drop_videos(&self, dir: &Path, names: &[String]) {
        let shown = self.lock().videos.clone();
        let files: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let list = drop_list(dir, &shown, names, &files);
        if list.is_empty() {
            return;
        }
        match shell::recycle(&list) {
            Ok(()) => {
                let mut l = self.lock();
                l.videos.retain(|v| !names.contains(&v.file));
                l.wrong.clear();
            }
            Err(e) => self.wrong(&e),
        }
    }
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

    /// Only videos the page shows are deleted, with the recording each
    /// was made from unless a kept video is made from it too; a name it
    /// wasn't shown, or one reaching out of the folder, is left alone.
    #[test]
    fn a_deleted_video_takes_its_recording_and_nothing_else() {
        let v = |f: &str| Video {
            file: f.into(),
            at: 0,
            size: 0,
            lacks: String::new(),
        };
        let s = "Screen Recording 2026-12-12 145008";
        let t = "Screen Recording 2026-12-08 155835";
        let shown = [
            v(&format!("{s}.mp4")),
            v(&format!("{t}.mp4")),
            v(&format!("{t} with game.avi")),
        ];
        let files: Vec<String> = [
            format!("{s}.mp4"),
            format!("{s}.rpcap"),
            "rec-20261212-145008.dem".into(),
            "rec-20261212-145008.rpin".into(),
            "rec-20261212-145008.rpop".into(),
            "rec-20261212-145008b.rpop".into(),
            format!("{t}.mp4"),
            format!("{t}.rpcap"),
            format!("{t} with game.avi"),
            "rec-20261208-155835.dem".into(),
            "other.mp4".into(),
        ]
        .into();
        let dir = Path::new("videos");
        let names = [
            format!("{s}.mp4"),
            format!("{t}.mp4"),
            "..\\x.mp4".into(),
            "other.mp4".into(),
        ];
        let mut want: Vec<PathBuf> = [
            format!("{s}.mp4"),
            format!("{s}.rpcap"),
            "rec-20261212-145008.dem".into(),
            "rec-20261212-145008.rpin".into(),
            "rec-20261212-145008.rpop".into(),
            "rec-20261212-145008b.rpop".into(),
            format!("{t}.mp4"),
        ]
        .iter()
        .map(|f| dir.join(f))
        .collect();
        want.sort();
        assert_eq!(drop_list(dir, &shown, &names, &files), want);
        assert!(drop_list(dir, &shown, &[], &files).is_empty());
    }
}
