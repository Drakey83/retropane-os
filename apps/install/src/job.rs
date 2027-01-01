//! An installer read and carried out, a question at a time.
//!
//! Rule 0. Windows Mobile unpacked the whole `.cab` into its RAM's temporary
//! folder and then copied each file where it goes: a 12 MB game needed 24 MB
//! free. Ours reads a piece, unpacks one block of it and hands that on, so
//! a program of any size goes through the same 330 KB, and what is on the
//! card is right before it has a name.

#[cfg(test)]
use crate::tests;
use rp_app::Text;
use rp_app::install::{PATH, PIECE, Step};
use rp_cab::{Cabinet, Error as CabError, MAX_BLOCK, Scratch, Source, Unpack};
use rp_ce_setup::{CePath, Item, MAX_SCRIPT, RegData, Root, Script, pocket_pc_folder};

/// The files an installer may have.
pub const FILES: usize = 2048;
/// The installer's bytes held at once.
const HELD: usize = 64 * 1024;
/// The file's first bytes, held apart: its list of folders is there, and
/// each program file is a folder of its own.
///
/// Iterate: one buffer that follows the reading is the plain way, and it was
/// ours: it went back to the file's start for every program file and lost
/// what it held. With this kept a real installer of 819 KB takes 22 reads,
/// not 34, and the 104 on this PC 18,081, not 19,833.
const HEAD: usize = 4096;
/// What stays held before the place asked for: a block's head.
const BEFORE: u64 = 1024;
/// The program's settings, beside it, as the runner keeps them.
pub const SETTINGS: &[u8] = b"registry.rp";

/// Its own setup library, beside it: the runner runs it before the program's
/// first start.
pub const SETUP: &[u8] = b"rp-setup.dll";
/// Which file of an installer that is.
const SETUP_ID: u16 = 999;

type No = &'static str;
const DAMAGED: No = "This installer is damaged";
const NOT_ONE: No = "This isn't a Windows Mobile installer";

/// A piece of the installer's file.
struct Held {
    buf: [u8; HELD],
    head: [u8; HEAD],
    head_n: usize,
    at: u64,
    len: usize,
    /// The file's size, once a piece has told it.
    size: u64,
    /// The place that was looked for and isn't held.
    want: Option<u64>,
}

impl Source for Held {
    fn len(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), CabError> {
        let end = offset + buf.len() as u64;
        if end > self.size {
            return Err(CabError::Truncated);
        }
        if end <= self.head_n as u64 {
            let from = offset as usize;
            buf.copy_from_slice(&self.head[from..from + buf.len()]);
            return Ok(());
        }
        if offset < self.at || end > self.at + self.len as u64 {
            self.want = Some(offset);
            return Err(CabError::Io);
        }
        let from = (offset - self.at) as usize;
        buf.copy_from_slice(&self.buf[from..from + buf.len()]);
        Ok(())
    }
}

/// A file in the installer.
#[derive(Clone, Copy)]
struct Member {
    size: u32,
    offset: u32,
    folder: u16,
    id: u16,
    at: [u16; 2],
}

const NO_MEMBER: Member = Member {
    size: 0,
    offset: 0,
    folder: 0,
    id: 0,
    at: [0; 2],
};

/// How far it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// The installer's lists being read.
    Reading,
    /// All of it known: waits for the word to begin.
    Ready,
    /// Its folder being made.
    Making,
    /// A program of that folder's name is there: waits for a word.
    There,
    /// Its files.
    Files,
    /// Its folders that have none, and its settings.
    Rest,
    /// All there.
    Done,
    /// Being taken back.
    Undoing,
    /// The one there being removed: the shell asks him first.
    Removing,
    /// Off the card.
    Removed,
    /// Not installed; why.
    Failed(No),
}

/// What is asked for next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    /// The installer's bytes from here.
    Read(u64),
    /// [`Job::step`] done.
    Step,
}

/// The step under way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Doing {
    New,
    Folder,
    File,
    Data,
    End,
    Ready,
    Undo,
    Look,
    Remove,
}

/// An install.
pub struct Job {
    held: Held,
    stage: Stage,
    cab: Option<Cabinet>,
    /// Where the list of files is read on.
    list: (u16, u64),
    members: [Member; FILES],
    n: usize,
    script: [u8; MAX_SCRIPT],
    script_n: usize,
    unpack: Option<(u16, Unpack)>,
    scratch: Scratch,
    /// The block unpacked last, and where in its folder it lies.
    block: [u8; MAX_BLOCK],
    block_at: (u64, usize),
    /// A file's bytes till they are a whole piece.
    piece: [u8; PIECE],
    piece_n: usize,
    /// The file under way (`members`), whether it is begun, its bytes taken.
    file: (usize, bool, u32),
    /// The folder (the script's) looked at next; its settings sent.
    folder: usize,
    settings: usize,
    settings_n: usize,
    doing: Doing,
    asked: bool,
    over: bool,
    path: Text<PATH>,
    /// The program's folder as its installer has it.
    root: Text<PATH>,
    /// Its name here.
    pub name: Text<80>,
    /// The installer's own words for it.
    pub title: Text<80>,
    /// Who made it.
    pub maker: Text<80>,
    /// The program to start, from the program's folder.
    pub program: Text<PATH>,
    why: No,
    /// The files' bytes, and those done.
    pub bytes: (u64, u64),
    /// Its number, once it is there.
    pub number: Option<u32>,
    /// It has a setup library of its own, run at its first start.
    pub library: bool,
}

/// `path` with its folder's short name written out, from the root on, and
/// `/` between names.
fn whole(path: &[u8]) -> Text<PATH> {
    let mut b = [0u8; 300];
    let mut n = 0;
    let mut put = |s: &[u8]| {
        for &c in s {
            // (the script's letters are Windows' own Latin ones)
            let (c, more) = match c {
                b'\\' => (b'/', None),
                0..0x80 => (c, None),
                0x80..0xA0 => (b'_', None),
                _ => (0xC0 | c >> 6, Some(0x80 | c & 0x3F)),
            };
            for c in core::iter::once(c).chain(more) {
                if n < b.len() {
                    b[n] = c;
                    n += 1;
                }
            }
        }
    };
    let rest = path
        .strip_prefix(b"%CE")
        .and_then(|p| {
            let k = p.iter().position(|&c| c == b'%')?;
            let of = core::str::from_utf8(&p[..k]).ok()?.parse().ok()?;
            // (a folder with no name here: with the programs)
            let of = pocket_pc_folder(of).unwrap_or("\\Program Files");
            put(&of.as_bytes()[1..]);
            Some(&p[k + 1..])
        })
        .unwrap_or(path);
    put(rest);
    let all = &b[..n];
    let all = all.strip_prefix(b"/").unwrap_or(all);
    let all = match all.get(..17) {
        Some(s) if s.eq_ignore_ascii_case(b"built-in storage/") => &all[17..],
        _ => all,
    };
    // (longer than any path may be: refused where it is used)
    Text::of(all)
}

/// `path` from folder `root` on, if it lies there.
fn under<'p>(path: &'p [u8], root: &[u8]) -> Option<&'p [u8]> {
    if root.is_empty() {
        return None;
    }
    let (a, b) = path.split_at_checked(root.len())?;
    a.eq_ignore_ascii_case(root).then_some(())?;
    b.strip_prefix(b"/")
}

fn is_program(p: &[u8]) -> bool {
    p.last_chunk::<4>()
        .is_some_and(|e| e.eq_ignore_ascii_case(b".exe"))
}

fn folder_of(p: &[u8]) -> &[u8] {
    &p[..p.iter().rposition(|&c| c == b'/').unwrap_or(0)]
}

/// Whether `root` is one of Windows Mobile's own folders, not a program's.
fn common(root: &[u8]) -> bool {
    root.is_empty()
        || root.eq_ignore_ascii_case(b"my documents")
        || root.eq_ignore_ascii_case(b"windows")
        || under(root, b"windows").is_some()
        || (1..=10).any(|k| {
            pocket_pc_folder(k)
                .is_some_and(|f| root.eq_ignore_ascii_case(whole(f.as_bytes()).get()))
        })
}

/// `name` as a card may have it.
fn card_name(name: &[u8]) -> Text<80> {
    let mut b = [0; 80];
    let mut n = 0;
    for &c in name {
        let bad = c < b' ' || b"/\\:*?\"<>|".contains(&c);
        if n < b.len() && !(n == 0 && c == b' ') {
            b[n] = if bad { b'_' } else { c };
            n += 1;
        }
    }
    while n > 0 && matches!(b[n - 1], b' ' | b'.') {
        n -= 1;
    }
    Text::of(if n == 0 { b"Program" } else { &b[..n] })
}

macro_rules! start {
    ($slot:expr) => {
        rp_hal_mem::in_place!($slot, Job {
            held: @with new_held,
            stage: Stage::Reading,
            cab: None,
            list: (0, 0),
            members: @each NO_MEMBER,
            n: 0,
            script: @each 0,
            script_n: 0,
            unpack: None,
            scratch: Scratch::new(),
            block: @each 0,
            block_at: (0, 0),
            piece: @each 0,
            piece_n: 0,
            file: (0, false, 0),
            folder: 0,
            settings: 0,
            settings_n: 0,
            doing: Doing::New,
            asked: false,
            over: false,
            path: Text::EMPTY,
            root: Text::EMPTY,
            name: Text::EMPTY,
            title: Text::EMPTY,
            maker: Text::EMPTY,
            program: Text::EMPTY,
            why: "",
            bytes: (0, 0),
            number: None,
            library: false,
        })
    };
}

fn new_held(slot: &mut core::mem::MaybeUninit<Held>) -> &mut Held {
    rp_hal_mem::in_place!(slot, Held {
        buf: @each 0,
        head: @each 0,
        head_n: 0,
        at: 0,
        len: 0,
        size: 0,
        want: Some(0),
    })
}

/// What an error of the installer's file is to him.
fn words(e: CabError) -> No {
    #[cfg(test)]
    tests::say(e.name());
    match e {
        CabError::NotCabinet => NOT_ONE,
        CabError::Unsupported(_) => "This installer is packed in a way not read here",
        _ => DAMAGED,
    }
}

/// One more pass, or what is asked for.
type Next = Result<Option<Want>, No>;

impl Job {
    /// Nothing read yet, made in `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        start!(slot)
    }

    /// How far it is.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// Whether something of it is on the card, not whole.
    #[must_use]
    pub const fn under_way(&self) -> bool {
        matches!(
            self.stage,
            Stage::Making | Stage::Files | Stage::Rest | Stage::Undoing
        )
    }

    /// The word to begin; `over` the program that is there.
    pub fn go(&mut self, over: bool) {
        if matches!(self.stage, Stage::Ready | Stage::There) {
            (self.over, self.doing, self.stage) = (over, Doing::New, Stage::Making);
        }
    }

    /// The word to give it up.
    pub fn stop(&mut self) {
        if self.under_way() {
            // (the files that were there are there, some of them newer)
            self.give_up(if self.over {
                "Stopped part way: install it again"
            } else {
                "Not installed"
            });
        } else if self.stage == Stage::There {
            self.stage = Stage::Ready;
        }
    }

    /// The word to take the one that is there off the card.
    pub fn remove(&mut self) {
        if self.stage == Stage::There {
            (self.doing, self.stage) = (Doing::Remove, Stage::Removing);
        }
    }

    fn give_up(&mut self, why: No) {
        self.why = why;
        self.stage = if self.under_way() {
            self.doing = Doing::Undo;
            Stage::Undoing
        } else {
            Stage::Failed(why)
        };
    }

    /// What to ask now; `None`: an answer is awaited, or a word of his.
    #[expect(
        clippy::should_implement_trait,
        reason = "an answer is awaited between two, so it is no iterator"
    )]
    pub fn next(&mut self) -> Option<Want> {
        while !self.asked {
            let got = match self.stage {
                Stage::Reading => self.read(),
                Stage::Making | Stage::Undoing | Stage::Removing => Ok(Some(Want::Step)),
                Stage::Files => self.files(),
                Stage::Rest => self.rest(),
                _ => return None,
            };
            match got {
                Ok(None) => {}
                Ok(Some(w)) => {
                    self.asked = true;
                    return Some(w);
                }
                Err(why) => self.give_up(why),
            }
        }
        None
    }

    /// The step asked for.
    #[must_use]
    pub fn step(&self) -> Step<'_> {
        let m = self.members[self.file.0.min(FILES - 1)];
        match self.doing {
            Doing::New => Step::New {
                over: self.over,
                name: self.name.get(),
            },
            Doing::Folder => Step::Folder(self.path.get()),
            Doing::File if self.stage == Stage::Rest => Step::File {
                size: self.settings_n as u32,
                at: [0; 2],
                path: self.path.get(),
            },
            Doing::File => Step::File {
                size: m.size,
                at: m.at,
                path: self.path.get(),
            },
            Doing::Data if self.stage == Stage::Rest => {
                let end = self.settings_n.min(self.settings + PIECE);
                Step::Data(&self.held.buf[self.settings..end])
            }
            Doing::Data => Step::Data(&self.piece[..self.piece_n]),
            Doing::End => Step::End,
            Doing::Ready => Step::Ready(self.program.get()),
            Doing::Undo => Step::Undo,
            Doing::Look => Step::Look(self.name.get()),
            Doing::Remove => Step::Remove(self.name.get()),
        }
    }

    /// The installer's bytes from `at` on, and its whole size.
    pub fn bytes_read(&mut self, at: u64, size: u32, b: &[u8]) {
        self.asked = false;
        let n = b.len().min(HELD);
        self.held.buf[..n].copy_from_slice(&b[..n]);
        (self.held.at, self.held.len, self.held.size) = (at, n, size.into());
        if at == 0 {
            let h = n.min(HEAD);
            self.held.head[..h].copy_from_slice(&b[..h]);
            self.held.head_n = h;
        }
        // (nothing where something was asked for: no way on)
        if n == 0 {
            self.give_up(DAMAGED);
        }
    }

    /// The installer's file couldn't be read.
    pub fn unread(&mut self) {
        self.asked = false;
        self.give_up("The installer can't be read");
    }

    /// The question couldn't be answered: `why`, in the shell's words.
    pub fn refused(&mut self, why: &[u8]) {
        self.asked = false;
        if self.stage == Stage::Removing && why == b"kept" {
            self.stage = Stage::There;
            return;
        }
        let why = match why {
            b"no room on the card" => "There isn't enough room on the SD Card",
            b"changed" | b"no install under way" => "The SD Card was taken out",
            b"the card didn't keep it" => "The SD Card didn't keep what was written",
            _ if self.stage == Stage::Removing => "Not all of it could be removed",
            b"writing is off" => "Installing is switched off in this build",
            _ => "The SD Card couldn't be written",
        };
        if self.stage == Stage::Undoing {
            // (it can't be taken back: the shell goes on with that)
            self.stage = Stage::Failed(self.why);
        } else {
            self.give_up(why);
        }
    }

    /// The step's answer.
    pub fn stepped(&mut self, answer: &[u8]) {
        use rp_app::install::{DONE, MORE, THERE};
        self.asked = false;
        let (Some(&how), rest) = (answer.first(), answer.get(1..).unwrap_or(&[])) else {
            return self.refused(b"");
        };
        if how == MORE {
            return;
        }
        // (given up while the answer came: that is the next step)
        if self.stage == Stage::Undoing && self.doing != Doing::Undo {
            self.doing = Doing::Undo;
            return;
        }
        match self.doing {
            Doing::New | Doing::Look if how == THERE => self.stage = Stage::There,
            _ if how != DONE => self.refused(b""),
            Doing::Look => self.stage = Stage::Ready,
            Doing::Remove => self.stage = Stage::Removed,
            Doing::New => self.stage = Stage::Files,
            Doing::Folder => self.folder += 1,
            Doing::File => self.file.1 = true,
            Doing::Data if self.stage == Stage::Rest => {
                self.settings = self.settings_n.min(self.settings + PIECE);
            }
            Doing::Data => {
                self.bytes.1 += self.piece_n as u64;
                self.piece_n = 0;
            }
            Doing::End if self.stage == Stage::Rest => {
                self.file.1 = false;
                self.settings_n = 0;
                self.folder = usize::MAX;
            }
            Doing::End => self.file = (self.file.0 + 1, false, 0),
            Doing::Ready => {
                self.number = rest.first_chunk::<4>().map(|b| u32::from_le_bytes(*b));
                self.stage = Stage::Done;
            }
            Doing::Undo => self.stage = Stage::Failed(self.why),
        }
    }

    /// `e`, or the bytes it lacked asked for.
    fn lacked(&mut self, e: CabError) -> Next {
        match self.held.want.take() {
            Some(at) if e == CabError::Io => Ok(Some(Want::Read(at.saturating_sub(BEFORE) & !511))),
            _ => Err(words(e)),
        }
    }

    /// The installer's lists and its script.
    fn read(&mut self) -> Next {
        if let Some(at) = self.held.want.take() {
            return Ok(Some(Want::Read(at)));
        }
        let Some(cab) = self.cab else {
            let cab = Cabinet::open(&mut self.held).map_err(words)?;
            if usize::from(cab.file_count()) > FILES {
                return Err("This installer has too many files");
            }
            self.cab = Some(cab);
            let list = cab.files(&mut self.held).place();
            self.list = list;
            return Ok(None);
        };
        if self.n < usize::from(cab.file_count()) {
            let mut files = cab.files_from(&mut self.held, self.list);
            while self.n < FILES {
                match files.next() {
                    Some(Ok(f)) => {
                        let id = rp_ce_setup::member_id(f.name());
                        self.members[self.n] = Member {
                            size: f.size,
                            offset: f.offset,
                            folder: f.folder,
                            id: id.unwrap_or(u16::MAX),
                            at: [f.date, f.time],
                        };
                        self.n += 1;
                        self.list = files.place();
                    }
                    Some(Err(e)) => return self.lacked(e),
                    None => break,
                }
            }
            if self.n < usize::from(cab.file_count()) {
                return Err(DAMAGED);
            }
            self.members[..self.n].sort_unstable_by_key(|m| (m.folder, m.offset, m.id));
            self.library = self.members[..self.n].iter().any(|m| m.id == SETUP_ID);
            return Ok(None);
        }
        let all = &self.members[..self.n];
        let Some(at) = all.iter().position(|m| m.id == 0) else {
            return Err(NOT_ONE);
        };
        let m = self.members[at];
        if m.size as usize > MAX_SCRIPT {
            return Err(DAMAGED);
        }
        if self.script_n < m.size as usize {
            let from = u64::from(m.offset) + self.script_n as u64;
            if let Some(w) = self.reach(m.folder, from)? {
                return Ok(Some(w));
            }
            let k = (from - self.block_at.0) as usize;
            let to = self.block_at.1.min(k + m.size as usize - self.script_n);
            self.script[self.script_n..self.script_n + to - k].copy_from_slice(&self.block[k..to]);
            self.script_n += to - k;
            return Ok(None);
        }
        if self.doing != Doing::Look {
            self.understand()?;
            self.doing = Doing::Look;
        }
        // (what the page offers depends on whether it is there)
        Ok(Some(Want::Step))
    }

    /// The block that holds byte `at` of `folder` unpacked; what to ask for
    /// if the installer's bytes for it aren't held.
    fn reach(&mut self, folder: u16, at: u64) -> Next {
        loop {
            let on = match &self.unpack {
                Some((f, _)) if *f == folder && at >= self.block_at.0 => true,
                _ => {
                    let cab = self.cab.ok_or(DAMAGED)?;
                    match cab.unpack(&mut self.held, folder) {
                        Ok(u) => self.unpack = Some((folder, u)),
                        Err(e) => return self.lacked(e),
                    }
                    self.block_at = (0, 0);
                    false
                }
            };
            if on && at < self.block_at.0 + self.block_at.1 as u64 {
                return Ok(None);
            }
            let Some((_, u)) = &mut self.unpack else {
                return Err(DAMAGED);
            };
            match u.next(&mut self.held, &mut self.scratch) {
                Ok(Some((from, b))) => {
                    self.block[..b.len()].copy_from_slice(b);
                    self.block_at = (from, b.len());
                }
                Ok(None) => return Err(DAMAGED),
                Err(e) => return self.lacked(e),
            }
        }
    }

    fn plan(&self) -> Result<Script<'_>, No> {
        Script::again(&self.script[..self.script_n]).map_err(|_| DAMAGED)
    }

    /// What the script says of the program: its folder, its name, what
    /// starts it.
    fn understand(&mut self) -> Result<(), No> {
        let s = Script::parse(&self.script[..self.script_n]).map_err(|e| {
            #[cfg(test)]
            tests::say(e.name());
            let _ = e;
            DAMAGED
        })?;
        // (its largest program that a shortcut opens, else its largest: the
        // small ones beside it are its settings, its updater, its key list)
        let size = |id: u16| {
            let of = self.members[..self.n].iter().find(|m| m.id == id);
            of.map(|m| m.size)
        };
        let mut best: [Option<(u32, Text<PATH>)>; 3] = [None; 3];
        let _ = s.plan(|i| {
            if let Item::File { id, dest, .. } = i
                && let (d, Some(size)) = (whole(dest.as_bytes()), size(id))
                && is_program(d.get())
            {
                // (one put in Start itself is its own shortcut)
                let mut linked = under(d.get(), b"windows/start menu").is_some();
                let _ = s.plan(|l| {
                    if let Item::Shortcut { target, .. } = l {
                        let t = whole(target.as_bytes());
                        linked |= t.get().eq_ignore_ascii_case(d.get());
                    }
                    Ok(())
                });
                let k = match (linked, common(folder_of(d.get()))) {
                    (true, _) => 0,
                    (false, false) => 1,
                    (false, true) => 2,
                };
                if best[k].is_none_or(|b| size > b.0) {
                    best[k] = Some((size, d));
                }
            }
            Ok(())
        });
        let program = best[0].or(best[1]).or(best[2]).map(|b| b.1);
        let mut root = program.map_or(Text::EMPTY, |p| Text::of(folder_of(p.get())));
        if program.is_none() {
            // (nothing to start: a game's levels, a skin)
            let _ = s.plan(|i| {
                if let Item::File { dest, .. } = i {
                    let d = whole(dest.as_bytes());
                    let of = folder_of(d.get());
                    if root.get().is_empty() && !common(of) {
                        root = Text::of(of);
                    }
                }
                Ok(())
            });
        }
        let title = card_name(s.app_name());
        let last = root.get().rsplit(|&c| c == b'/').next().unwrap_or(b"");
        self.name = if common(root.get()) {
            title
        } else {
            card_name(last)
        };
        self.title = title;
        self.maker = Text::of(s.provider());
        self.root = root;
        self.program = program.map_or(Text::EMPTY, |p| {
            Text::of(under(p.get(), root.get()).unwrap_or(p.get()))
        });
        let mut bytes = 0;
        for m in &self.members[..self.n] {
            if s.file(m.id).is_some() || m.id == SETUP_ID {
                bytes += u64::from(m.size);
            }
        }
        self.bytes = (bytes, 0);
        Ok(())
    }

    /// Where `path` goes in the program's folder here.
    fn place(&self, path: &CePath) -> Option<Text<PATH>> {
        let p = whole(path.as_bytes());
        let to = under(p.get(), self.root.get()).unwrap_or(p.get());
        (!to.is_empty()).then(|| Text::of(to))
    }

    /// `name` beside the program, wherever in its folder that is.
    fn beside(&self, name: &[u8]) -> Option<Text<PATH>> {
        let p = self.program.get();
        let k = p.iter().rposition(|&c| c == b'/').map_or(0, |k| k + 1);
        let mut b = [0; PATH];
        b.get_mut(..k)?.copy_from_slice(&p[..k]);
        b.get_mut(k..k + name.len())?.copy_from_slice(name);
        Some(Text::of(&b[..k + name.len()]))
    }

    /// The files, one after another.
    fn files(&mut self) -> Next {
        let (k, begun, taken) = self.file;
        if k >= self.n {
            self.stage = Stage::Rest;
            return Ok(None);
        }
        let m = self.members[k];
        if !begun {
            let to = if m.id == SETUP_ID {
                self.beside(SETUP)
            } else {
                self.plan()?.file(m.id).and_then(|d| self.place(&d))
            };
            match to {
                Some(p) => {
                    (self.path, self.doing) = (p, Doing::File);
                    return Ok(Some(Want::Step));
                }
                None => self.file.0 += 1,
            }
            return Ok(None);
        }
        if self.piece_n == PIECE || taken == m.size && self.piece_n > 0 {
            self.doing = Doing::Data;
            return Ok(Some(Want::Step));
        }
        if taken == m.size {
            self.doing = Doing::End;
            return Ok(Some(Want::Step));
        }
        let from = u64::from(m.offset) + u64::from(taken);
        if let Some(w) = self.reach(m.folder, from)? {
            return Ok(Some(w));
        }
        let k = (from - self.block_at.0) as usize;
        let n = (self.block_at.1 - k)
            .min(PIECE - self.piece_n)
            .min((m.size - taken) as usize);
        self.piece[self.piece_n..self.piece_n + n].copy_from_slice(&self.block[k..k + n]);
        self.piece_n += n;
        self.file.2 += n as u32;
        Ok(None)
    }

    /// The folders, the settings, the end.
    fn rest(&mut self) -> Next {
        if self.settings_n > 0 {
            self.doing = match (self.file.1, self.settings < self.settings_n) {
                (false, _) => {
                    self.path = self.beside(SETTINGS).ok_or(DAMAGED)?;
                    Doing::File
                }
                (true, true) => Doing::Data,
                (true, false) => Doing::End,
            };
            return Ok(Some(Want::Step));
        }
        if self.folder == usize::MAX {
            self.doing = Doing::Ready;
            return Ok(Some(Want::Step));
        }
        let (mut k, mut found) = (0, None);
        let _ = self.plan()?.plan(|i| {
            if let Item::Directory { path } = i {
                if k == self.folder {
                    found = Some(whole(path.as_bytes()));
                }
                k += 1;
            }
            Ok(())
        });
        match found {
            Some(p) => match under(p.get(), self.root.get()) {
                Some(p) if !p.is_empty() => {
                    (self.path, self.doing) = (Text::of(p), Doing::Folder);
                    return Ok(Some(Want::Step));
                }
                _ => self.folder += 1,
            },
            None => {
                self.settings_n = self.settings_made()?;
                self.settings = 0;
                self.file.1 = false;
                if self.settings_n == 0 {
                    self.folder = usize::MAX;
                }
            }
        }
        Ok(None)
    }

    /// The registry's values as the runner reads them (`registry.rp`), in
    /// the room the installer's bytes had. How long; 0: it sets none.
    fn settings_made(&mut self) -> Result<usize, No> {
        let s = Script::again(&self.script[..self.script_n]).map_err(|_| DAMAGED)?;
        self.held.len = 0;
        let mut o = Out(&mut self.held.buf, 0);
        let mut any = false;
        o.put(b"RPR1");
        let root = self.root;
        let r = s.plan(|i| {
            let Item::RegValue {
                root: of,
                key,
                name,
                data,
                ..
            } = i
            else {
                return Ok(());
            };
            any = true;
            let digit = match of {
                Root::ClassesRoot => b'0',
                Root::CurrentUser => b'1',
                Root::LocalMachine => b'2',
                Root::Users => b'3',
            };
            let key = key.as_bytes();
            let key = key.strip_prefix(b"\\").unwrap_or(key);
            o.count(2 + key.len());
            o.wide(&[digit, b'\\']);
            o.wide(key);
            o.count(name.len());
            o.wide(name);
            match data {
                RegData::String(t) => {
                    o.put(&1u32.to_le_bytes());
                    let at = o.1;
                    o.put(&[0; 4]);
                    o.told(t, &root);
                    o.wide(&[0]);
                    o.length(at);
                }
                RegData::MultiString(t) => {
                    o.put(&7u32.to_le_bytes());
                    let at = o.1;
                    o.put(&[0; 4]);
                    o.wide(t);
                    o.wide(&[0, 0]);
                    o.length(at);
                }
                RegData::Dword(n) => {
                    o.put(&4u32.to_le_bytes());
                    o.put(&4u32.to_le_bytes());
                    o.put(&n.to_le_bytes());
                }
                RegData::Binary(b) => {
                    o.put(&3u32.to_le_bytes());
                    o.put(&(b.len() as u32).to_le_bytes());
                    o.put(b);
                }
            }
            if o.1 > o.0.len() {
                Err(rp_ce_setup::Error::Sink)
            } else {
                Ok(())
            }
        });
        r.map_err(|_| "This installer has too many settings")?;
        Ok(if any { o.1 } else { 0 })
    }
}

/// Bytes being put in order, and how many (more than there is room for:
/// not all of them are there).
struct Out<'a>(&'a mut [u8], usize);

impl Out<'_> {
    fn put(&mut self, b: &[u8]) {
        if let Some(to) = self.0.get_mut(self.1..self.1 + b.len()) {
            to.copy_from_slice(b);
        }
        self.1 += b.len();
    }

    fn count(&mut self, n: usize) {
        self.put(&(n as u16).to_le_bytes());
    }

    fn wide(&mut self, s: &[u8]) {
        for &c in s {
            self.put(&u16::from(c).to_le_bytes());
        }
    }

    /// The length of what was put since, at `at`.
    fn length(&mut self, at: usize) {
        let n = (self.1 - at - 4) as u32;
        if let Some(to) = self.0.get_mut(at..at + 4) {
            to.copy_from_slice(&n.to_le_bytes());
        }
    }

    /// `t` with the installer's words for folders written out.
    fn told(&mut self, mut t: &[u8], root: &Text<PATH>) {
        while let Some(k) = t.iter().position(|&c| c == b'%') {
            self.wide(&t[..k]);
            t = &t[k..];
            let end = t[1..].iter().position(|&c| c == b'%').map(|e| e + 2);
            let word = end.and_then(|e| t.get(..e)).unwrap_or(b"");
            if word.eq_ignore_ascii_case(b"%InstallDir%") {
                self.wide(b"\\");
                for &c in root.get() {
                    self.wide(&[if c == b'/' { b'\\' } else { c }]);
                }
            } else if let Some(f) = word
                .strip_prefix(b"%CE")
                .and_then(|w| core::str::from_utf8(&w[..w.len() - 1]).ok()?.parse().ok())
                .and_then(pocket_pc_folder)
            {
                self.wide(f.as_bytes());
            } else {
                self.wide(b"%");
                t = &t[1..];
                continue;
            }
            t = &t[word.len()..];
        }
        self.wide(t);
    }
}
