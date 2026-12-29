//! The PC's end of the organizer kept the same while the X51v runs
//! (docs/design/legacysync-live.md; the messages: `rp_hublink::live`): a
//! copy of the X51v's own log here, its records made the same as this PC's
//! folders by the X51v's own code, and what that added sent back.
//!
//! The folders' books (what both sides last had) are changed in a copy and
//! put in place only once the X51v has taken everything: cut off, or
//! refused because something was written there meanwhile, the sync is done
//! again from what both sides then are, and finds the same.

use std::collections::VecDeque;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rp_hublink::live::{self, MOST, Stand};
use rp_hublink::{Do, Kind};
use rp_pim::store::{INDEX_BYTES, Place, SECTOR, SLOT_SECTORS, Store};

use super::{East, Organizer, Sort};

/// The kinds that live in the organizer.
pub const SORTS: [Sort; 4] = [Sort::Calendar, Sort::Contacts, Sort::Tasks, Sort::Notes];

/// The log's room here: more than the X51v's, so this side never packs it.
const ROOM: usize = INDEX_BYTES + 1024 * 1024;
/// More of a log than any X51v has is not one.
const LOG_MAX: usize = 512 * 1024;

/// A message for the X51v.
pub type Message = (Kind, Vec<u8>);

/// What this PC knows of the X51v's organizer.
#[derive(Debug, Default)]
pub struct Live {
    /// The X51v's log as it was last had whole, and where that stands.
    log: Vec<u8>,
    at: Stand,
    /// Where the X51v says it stands, and its card.
    there: Option<(Stand, u32)>,
    /// What comes of its log, from where.
    tail: Option<(u32, Vec<u8>)>,
    /// What goes to it: each with where it then stands. The first is on its
    /// way.
    going: VecDeque<(Stand, Vec<u8>)>,
    /// The books to put in place once all of that is taken.
    books: Option<Books>,
    /// Both have the same log, and the folders weren't looked at since.
    fresh: bool,
}

/// It, and what is said to the X51v unasked: the connection's thread and
/// the one that keeps the folders share it.
#[derive(Debug, Default)]
pub struct Shared {
    live: Mutex<Live>,
    out: Mutex<VecDeque<Message>>,
    /// The X51v's system can be asked for its screen (R827).
    knows: AtomicBool,
    /// The connection it opened for that, what came with its request, and
    /// whether the page looks.
    screen: Mutex<Option<(TcpStream, Vec<u8>)>>,
    looks: AtomicBool,
}

impl Shared {
    /// What is known of the X51v's organizer.
    pub fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn out(&self) -> MutexGuard<'_, VecDeque<Message>> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `m` goes to the X51v at its connection's next turn.
    pub fn tell(&self, m: Message) {
        self.out().push_back(m);
    }

    /// The next such message.
    pub fn more(&self) -> Option<Message> {
        self.out().pop_front()
    }

    /// The X51v said what it can be asked for ([`rp_hublink::Do::Able`]).
    pub fn able(&self, what: u8) {
        self.knows
            .store(what & rp_hublink::ABLE_SCREEN != 0, Ordering::SeqCst);
        if self.looks.load(Ordering::SeqCst) {
            self.want_screen(true);
        }
    }

    /// The page looks at the X51v's screen, or not any more.
    pub fn look(&self, on: bool) {
        if self.looks.swap(on, Ordering::SeqCst) != on {
            self.want_screen(on);
        }
    }

    fn want_screen(&self, on: bool) {
        if self.knows.load(Ordering::SeqCst) {
            self.tell((Kind::Screen, vec![on.into()]));
        }
    }

    /// The X51v's screen is here, at the end of `conn`.
    pub fn screen_came(&self, conn: TcpStream, rest: &[u8]) {
        *self.screen.lock().unwrap_or_else(PoisonError::into_inner) = Some((conn, rest.to_vec()));
    }

    /// That connection, if one waits.
    pub fn screen(&self) -> Option<(TcpStream, Vec<u8>)> {
        self.screen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// A connection began or the last one ended: all of it said again.
    pub fn afresh(&self) {
        self.live().gone();
        self.out().clear();
        self.knows.store(false, Ordering::SeqCst);
    }
}

const fn of(p: Place) -> Stand {
    [p.generation, p.used, p.crc]
}

const fn place(s: Stand) -> Place {
    Place {
        generation: s[0],
        used: s[1],
        crc: s[2],
    }
}

impl Live {
    /// The connection ended: all that was half said is said again.
    pub fn gone(&mut self) {
        (self.there, self.tail, self.books, self.fresh) = (None, None, None, false);
        self.going.clear();
    }

    /// The card whose organizer is here, whole, with nothing on its way.
    #[must_use]
    pub fn ready(&self) -> Option<u32> {
        let (at, card) = self.there?;
        (at == self.at && self.going.is_empty()).then_some(card)
    }

    /// Whether the X51v's side changed since the folders were looked at.
    #[must_use]
    pub fn fresh(&self) -> bool {
        self.fresh && self.ready().is_some()
    }

    /// What the X51v changed is being looked at: not again unless it
    /// changes more, even if it comes to nothing (a disk that refuses is
    /// not asked each second).
    pub const fn looked(&mut self) {
        self.fresh = false;
    }

    /// The log as the X51v's card would hold it, put in `dir` (its
    /// organizer before this PC first writes to it, for a backup).
    ///
    /// # Errors
    /// It isn't here whole, or couldn't be written.
    pub fn card_files(&self, dir: &Path) -> Result<(), String> {
        let e = |e: std::io::Error| format!("{}: {e}", dir.display());
        self.ready().ok_or("the X51v's organizer isn't here yet")?;
        let mut room = vec![0; ROOM];
        let mut s = Store::new(&mut room);
        s.copy_of(place(self.at), &self.log)
            .map_err(|e| format!("the X51v's organizer: {e:?}"))?;
        s.move_over();
        let mut slots = [(); 2].map(|()| vec![0u8; SLOT_SECTORS as usize * SECTOR]);
        let mut b = [0u8; SECTOR];
        while let Some(at) = s.next_write(&mut b) {
            let k = at.sector as usize * SECTOR;
            slots[usize::from(at.slot)][k..k + SECTOR].copy_from_slice(&b);
            s.written(true);
        }
        std::fs::create_dir_all(dir).map_err(e)?;
        for (n, b) in ["A.RPP", "B.RPP"].iter().zip(slots) {
            std::fs::write(dir.join(n), b).map_err(e)?;
        }
        Ok(())
    }

    /// The X51v said `ask`: what to answer.
    pub fn said(&mut self, ask: &Do<'_>) -> Option<Message> {
        match *ask {
            Do::Stand { at, card } => {
                self.there = Some((at, card));
                self.tail = None;
                if let Some((to, _)) = self.going.front() {
                    if at == *to {
                        // taken: the next, or all of it done
                        let (to, b) = self.going.pop_front().unwrap_or_default();
                        self.log.extend_from_slice(&b);
                        self.at = to;
                        if self.going.is_empty()
                            && let Some(b) = self.books.take()
                        {
                            b.keep();
                        }
                        return self.next();
                    }
                    // written to meanwhile: its own first
                    self.going.clear();
                    self.books = None;
                }
                if at == self.at {
                    self.fresh = true;
                    return None;
                }
                self.tail = Some((0, Vec::new()));
                Some((Kind::Want, live::bytes(self.at).to_vec()))
            }
            Do::Tail { from, data } => {
                let (to, _) = self.there?;
                let (start, got) = self.tail.as_mut()?;
                if got.is_empty() {
                    *start = from;
                }
                let had = got.len();
                let whole = from as usize == *start as usize + had
                    && live::unwords(data, |b| got.push(b))
                    && got.len() <= LOG_MAX;
                let end = *start as usize + got.len();
                if !whole || end > to[1] as usize {
                    // (not what was asked for: all of it again)
                    self.tail = Some((0, Vec::new()));
                    (self.log, self.at) = (Vec::new(), [0; 3]);
                    return Some((Kind::Want, live::bytes(self.at).to_vec()));
                }
                if end == to[1] as usize {
                    let (start, got) = self.tail.take()?;
                    self.log.truncate(start as usize);
                    if self.log.len() == start as usize {
                        self.log.extend_from_slice(&got);
                    }
                    let mut room = vec![0; ROOM];
                    if Store::new(&mut room).copy_of(place(to), &self.log).is_ok() {
                        (self.at, self.fresh) = (to, true);
                    } else {
                        (self.log, self.at) = (Vec::new(), [0; 3]);
                        self.tail = Some((0, Vec::new()));
                        return Some((Kind::Want, live::bytes(self.at).to_vec()));
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// The next of what goes to the X51v.
    fn next(&self) -> Option<Message> {
        let (_, b) = self.going.front()?;
        Some((Kind::Log, [&live::bytes(self.at)[..], b].concat()))
    }

    /// The organizer here made the same as the folders by `f`, given the
    /// books to use, and the first message of what that changed.
    ///
    /// # Errors
    /// `f`'s, or it can't be sent.
    pub fn sync<R>(
        &mut self,
        books: &Path,
        east: East<'_>,
        f: impl FnOnce(&Organizer<'_>, &Path) -> Result<R, String>,
    ) -> Result<(R, Option<Message>), String> {
        let card = self.ready().ok_or("the X51v's organizer isn't here yet")?;
        self.fresh = false;
        let set = Books::open(books, &format!("{card:08x}-"))?;
        let mut room = vec![0; ROOM];
        let mut s = Store::new(&mut room);
        let bad = |e| format!("the X51v's organizer: {e:?}");
        s.copy_of(place(self.at), &self.log).map_err(bad)?;
        let o = Organizer::of(s, east);
        let r = f(&o, &set.at)?;
        let s = o.into_store();
        // the added records, as many a message as it has room for
        let (mut from, mut tail) = (self.at, s.since(place(self.at)).ok_or("it was packed")?);
        let mut all = self.log.clone();
        while !tail.is_empty() {
            let mut n = 0;
            while let Some(l) = record(&tail[n..]) {
                if n > 0 && n + l > MOST {
                    break;
                }
                n += l;
            }
            let (part, rest) = tail.split_at(n);
            all.extend_from_slice(part);
            let mut room = vec![0; ROOM];
            let mut upto = Store::new(&mut room);
            upto.copy_of(
                Place {
                    generation: from[0],
                    used: all.len() as u32,
                    crc: rp_pim::store::crc32(&all[all.len().saturating_sub(512)..]),
                },
                &all,
            )
            .map_err(bad)?;
            from = of(upto.place().ok_or("it can't be read")?);
            self.going.push_back((from, part.to_vec()));
            tail = rest;
        }
        if self.going.is_empty() {
            set.keep();
        } else {
            self.books = Some(set);
        }
        Ok((r, self.next()))
    }
}

/// The length of the record at the front of `b`.
fn record(b: &[u8]) -> Option<usize> {
    let h = b.get(..8)?;
    Some(8 + usize::from(u16::from_le_bytes([h[2], h[3]])))
}

/// A card's books, changed in a copy.
#[derive(Debug)]
struct Books {
    real: PathBuf,
    at: PathBuf,
}

impl Books {
    fn open(real: &Path, card: &str) -> Result<Self, String> {
        let b = Self {
            real: real.into(),
            at: real.join("going"),
        };
        let e = |e: std::io::Error| format!("{}: {e}", real.display());
        let _ = std::fs::remove_dir_all(&b.at);
        std::fs::create_dir_all(&b.at).map_err(e)?;
        for f in std::fs::read_dir(real).map_err(e)?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if SORTS
                .iter()
                .any(|k| name.starts_with(&format!("{card}{}.", k.name())))
            {
                copy(&f.path(), &b.at.join(name)).map_err(e)?;
            }
        }
        Ok(b)
    }

    /// The changed ones put in place. (Cut off amid it, a kind's old book
    /// stands: what it then finds changed is the same on both sides.)
    fn keep(self) {
        for f in std::fs::read_dir(&self.at).into_iter().flatten().flatten() {
            let to = self.real.join(f.file_name());
            if f.path().is_dir() {
                let _ = std::fs::remove_dir_all(&to);
            }
            let _ = std::fs::rename(f.path(), to);
        }
        let _ = std::fs::remove_dir_all(&self.at);
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop);
    }
    std::fs::create_dir_all(to)?;
    for f in std::fs::read_dir(from)?.flatten() {
        copy(&f.path(), &to.join(f.file_name()))?;
    }
    Ok(())
}
