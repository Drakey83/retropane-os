//! Tasks kept the same here and at Google (R247): its Tasks API, which is
//! JSON and knows no sync tokens, no names of ours and no word on what it
//! leaves out (a time of day, a repeat, a priority).
//!
//! Iterate, don't imitate (rule 0). The usual clients (Android's Tasks
//! adapters, Outlook add-ins) list everything each time or trust the
//! device's clock to ask for what is new, and write a task whole, so what
//! Google doesn't know is lost with it. Ours:
//!
//! - **asks from the server's own clock:** the newest change it was told
//!   of is where the next question starts ([`tag::TOKEN`]), and once a
//!   week the open tasks are gone through whole;
//! - **keeps what Google has no word for** here: the reminder's time moves
//!   with the day, and a repeating task ticked there goes on to its next
//!   day here and is opened again there;
//! - **merges part by part**, as [`crate::davsync`] does, and sends only
//!   the parts changed; a text longer than the store holds keeps its end;
//! - **is safe to cut off anywhere:** a new task whose answer was lost is
//!   known by what was sent, never sent twice.
//!
//! It does no I/O, exactly as [`crate::davsync::DavSync`].

use crate::date;
use crate::davsync::{
    Ask, Did, FILE, ITEM, Next, ROOM, SEND, Sums, UNSENT, copy_of, differ, href_of, href_parts,
    leave, saw, see, sums,
};
use crate::json::{self, Stream};
use crate::net::Short;
use crate::store::{Error, GONE, Kind, Rec, Store, tag};
use crate::todo;

/// The bytes of a title and of a note kept here (Tasks' own room for
/// them); the server's longer ones keep their end there.
const TITLE: usize = 64;
const NOTE: usize = 256;
/// Where a note starts in the room an item's texts are read into.
const NOTE_AT: usize = 4 << 10;
/// Days between two looks at all the open tasks.
const WHOLE: i32 = 7;
/// Times a task is tried again after another changed it meanwhile.
const TRIES: u8 = 3;
/// Pages of one list at most (a hundred tasks each).
const PAGES: u32 = 100;

/// The parts that change apart ([`differ`]'s bits).
mod part {
    pub const TITLE: u8 = 1;
    pub const NOTE: u8 = 2;
    pub const DUE: u8 = 4;
    pub const DONE: u8 = 8;
}

const PARTS: [(u8, u8); 4] = [
    (tag::TITLE, 0),
    (tag::NOTE, 1),
    (tag::DUE, 2),
    (tag::DONE, 3),
];

/// The sums of a task's parts; of when it was done only that it was.
fn sums_of(r: &Rec<'_>) -> Sums {
    let done: &[u8] = if r.num(tag::DONE).is_some() {
        b"1"
    } else {
        b""
    };
    let of = [tag::TITLE, tag::NOTE, tag::DUE].map(|t| (t, r.text(t)));
    sums(&PARTS, of.into_iter().chain([(tag::DONE, done)]))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    /// The account's lists.
    Lists,
    /// The next list's changes.
    Pick,
    Changes,
    /// Its open tasks, all of them.
    Whole,
    /// One of ours that wasn't among them.
    Check,
    /// What is gone there, out here.
    Sweep,
    /// The next list to send to.
    PickPush,
    Push,
    /// A task as it is there, before it is changed.
    Look,
    Patch,
    Insert,
    Move,
    Delete,
    Over(End),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum End {
    Done,
    SignIn,
    Later,
}

/// A sync of one account's tasks.
pub struct TaskSync<'w> {
    at: At,
    asked: At,
    /// Its lists' [`tag::SOURCE`] begins with this.
    account: Short<16>,
    now: i64,
    /// Minutes east of UTC.
    offset: i32,
    items: Stream<'w>,
    /// An item's title and note, whole.
    texts: &'w mut [u8],
    title_n: usize,
    note_n: usize,
    send: &'w mut [u8],
    send_n: usize,
    /// The next page's name (empty: the first, or no more).
    page: Short<200>,
    pages: u32,
    /// The list in hand, its id there.
    list: u32,
    list_id: Short<120>,
    /// Its newest change told of, before and now; the day it was last gone
    /// through whole.
    since: Short<32>,
    newest: Short<32>,
    whole: i32,
    seen: [u8; 1024],
    /// The last task looked at in this round of the list, sent and gone.
    checked: u32,
    pushed: u32,
    pushed_gone: u32,
    /// The task in hand and its sums as sent.
    rec: u32,
    sent: Sums,
    /// Whether the answer had the task in it.
    met: bool,
    tries: u8,
    status: u16,
    did: Did,
}

const HOST: &[u8] = b"tasks.googleapis.com/tasks/v1/";
const ITEM_FIELDS: &[u8] = b"id,etag,title,updated,parent,notes,status,due,completed,deleted";

/// An id of Google's: only what may stand in an address as it is.
fn id_of(item: &[u8], key: &[u8]) -> Short<120> {
    let id: Short<120> = json::short(item, key);
    let ok = |c: &u8| c.is_ascii_alphanumeric() || b"-_=.:@~".contains(c);
    if id.is_full() || !id.get().iter().all(ok) {
        return Short::new();
    }
    id
}

/// `s` as it may stand in a question's value.
fn in_url(url: &mut Short<400>, s: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &c in s {
        if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
            url.push(&[c]);
        } else {
            url.push(&[b'%', HEX[usize::from(c >> 4)], HEX[usize::from(c & 15)]]);
        }
    }
}

/// The day a time of Google's starts with ("2026-12-25T00:00:00.000Z").
fn day(v: &[u8]) -> Option<i32> {
    let num = |r: core::ops::Range<usize>| {
        v.get(r)?.iter().try_fold(0i32, |n, c| {
            c.is_ascii_digit().then(|| n * 10 + i32::from(c - b'0'))
        })
    };
    let d = date::Date {
        year: num(0..4)?,
        month: num(5..7)? as u8,
        day: num(8..10)? as u8,
    };
    (v.get(4) == Some(&b'-') && v.get(7) == Some(&b'-') && date::valid(d) && d.year >= 1970)
        .then(|| date::days_from(d))
}

/// A time of Google's as minutes UTC.
fn minute(v: &[u8]) -> Option<i64> {
    let two = |k: usize| {
        let d = v.get(k..k + 2)?;
        (d[0].is_ascii_digit() && d[1].is_ascii_digit())
            .then(|| i64::from(d[0] - b'0') * 10 + i64::from(d[1] - b'0'))
    };
    Some(i64::from(day(v)?) * 1440 + two(11)?.min(23) * 60 + two(14)?.min(59))
}

/// `s` cut to `n` bytes, never inside a character.
fn cut(s: &[u8], n: usize) -> &[u8] {
    if s.len() <= n {
        return s;
    }
    crate::icspatch::whole_letters(&s[..n])
}

/// The list a task is in: a step is in its task's.
fn list_of(store: &Store<'_>, r: &Rec<'_>) -> Option<u32> {
    match r.num(tag::PARENT) {
        Some(p) => store.get(p)?.num(tag::LIST),
        None => r.num(tag::LIST),
    }
}

/// The task `id` of Google's, wherever it is.
fn known(store: &Store<'_>, id: &[u8]) -> Option<u32> {
    store
        .all(Kind::Task)
        .filter(|r| href_parts(r.text(tag::HREF)).is_some_and(|h| h.1 == id))
        .map(|r| r.id)
        .min()
}

fn changed_here(r: &Rec<'_>) -> bool {
    differ(&sums_of(r), r.text(tag::BASE)) != 0
}

impl<'w> TaskSync<'w> {
    /// A sync of the account named `account` in its lists' [`tag::SOURCE`]
    /// (the sign-in is the caller's); `now` in minutes UTC, `offset` the
    /// device's minutes east of it, `room` at least [`ROOM`] bytes.
    ///
    /// `None`: `room` is too short.
    #[must_use]
    pub fn new(account: &[u8], now: i64, offset: i32, room: &'w mut [u8]) -> Option<Self> {
        let (item, rest) = room.get_mut(..ROOM)?.split_at_mut_checked(ITEM)?;
        let (texts, rest) = rest.split_at_mut_checked(FILE)?;
        let send = rest.get_mut(..SEND)?;
        let mut s = Self {
            at: At::Lists,
            asked: At::Lists,
            account: Short::new(),
            now,
            offset,
            items: Stream::new(item),
            texts,
            title_n: 0,
            note_n: 0,
            send,
            send_n: 0,
            page: Short::new(),
            pages: 0,
            list: 0,
            list_id: Short::new(),
            since: Short::new(),
            newest: Short::new(),
            whole: 0,
            seen: [0; 1024],
            checked: 0,
            pushed: 0,
            pushed_gone: 0,
            rec: 0,
            sent: [0; 20],
            met: false,
            tries: 0,
            status: 0,
            did: Did::default(),
        };
        s.account.push(account);
        Some(s)
    }

    /// What it did so far.
    #[must_use]
    pub const fn did(&self) -> Did {
        self.did
    }

    /// The body of what [`Self::next`] asked.
    #[must_use]
    pub fn to_send(&self) -> &[u8] {
        &self.send[..self.send_n]
    }

    fn today(&self) -> i32 {
        self.now.div_euclid(1440) as i32
    }

    fn ask(&mut self, method: &'static str, url: Short<400>, list: bool) -> Next {
        self.items.start(list);
        self.asked = self.at;
        self.status = 0;
        self.met = false;
        if url.is_full() {
            // (longer than any address Google gives: hostile)
            self.at = At::Over(End::Later);
            return Next::Later;
        }
        Next::Ask(Ask {
            method,
            url,
            depth: None,
            if_match: Short::new(),
            if_none: false,
            kind: "application/json; charset=utf-8",
        })
    }

    /// The address of the list in hand's tasks, or of one of them.
    fn tasks_url(list: &[u8], id: &[u8]) -> Short<400> {
        let mut u = Short::new();
        u.push(HOST);
        u.push(b"lists/");
        u.push(list);
        u.push(b"/tasks");
        if !id.is_empty() {
            u.push(b"/");
            u.push(id);
        }
        u
    }

    fn ask_page(&mut self) -> Next {
        let mut u;
        if self.at == At::Lists {
            u = Short::new();
            u.push(HOST);
            u.push(b"users/@me/lists?maxResults=100&fields=nextPageToken,items(id,title)");
        } else {
            u = Self::tasks_url(self.list_id.get(), &[]);
            u.push(b"?maxResults=100");
            if self.at == At::Changes {
                u.push(b"&showDeleted=true&showHidden=true&updatedMin=");
                let since = self.since;
                in_url(&mut u, since.get());
            } else {
                u.push(b"&showCompleted=false");
            }
            u.push(b"&fields=nextPageToken,items(");
            u.push(ITEM_FIELDS);
            u.push(b")");
        }
        if !self.page.is_empty() {
            u.push(b"&pageToken=");
            let page = self.page;
            in_url(&mut u, page.get());
        }
        self.pages += 1;
        self.send_n = 0;
        self.ask("GET", u, true)
    }

    /// The task `id` of the list in hand asked for alone.
    fn ask_one(&mut self, list: &[u8], id: &[u8]) -> Next {
        let mut u = Self::tasks_url(list, id);
        u.push(b"?fields=");
        u.push(ITEM_FIELDS);
        self.send_n = 0;
        self.ask("GET", u, false)
    }

    /// The step after the last one's answer.
    #[inline(never)]
    pub fn next(&mut self, store: &mut Store<'_>) -> Next {
        // A step may lead to the next with nothing to ask between: bounded,
        // since each list and each task is passed once.
        loop {
            match self.at {
                At::Lists | At::Changes | At::Whole => {
                    if self.page.is_empty() {
                        self.pages = 0;
                        self.seen = if self.at == At::Changes {
                            self.seen
                        } else {
                            [0; 1024]
                        };
                    }
                    return self.ask_page();
                }
                At::Pick => {
                    if self.pick(store) {
                        self.at = if self.since.is_empty() {
                            At::Whole
                        } else {
                            At::Changes
                        };
                    } else {
                        self.at = At::Sweep;
                    }
                }
                At::Check => {
                    if let Some(n) = self.check(store) {
                        return n;
                    }
                }
                At::Sweep => {
                    self.sweep(store);
                    self.list = 0;
                    self.at = At::PickPush;
                }
                At::PickPush => {
                    self.at = if self.pick(store) {
                        (self.pushed, self.pushed_gone, self.tries) = (0, 0, 0);
                        At::Push
                    } else {
                        At::Over(End::Done)
                    };
                }
                At::Push => {
                    if let Some(n) = self.push(store) {
                        return n;
                    }
                }
                At::Look => {
                    let Some(r) = store.get(self.rec) else {
                        self.at = At::Push;
                        continue;
                    };
                    let id = task_id(&r);
                    let list = self.list_id;
                    return self.ask_one(list.get(), id.get());
                }
                // (asked where they are made)
                At::Patch => return self.ask_patch(store),
                At::Insert | At::Move | At::Delete => self.at = At::Push,
                At::Over(e) => {
                    return match e {
                        End::Done => Next::Done,
                        End::SignIn => Next::SignIn,
                        End::Later => Next::Later,
                    };
                }
            }
        }
    }

    fn ours(&self, l: &Rec<'_>) -> bool {
        l.text(tag::SOURCE).starts_with(self.account.get()) && !self.account.is_empty()
    }

    /// The account's next list in hand, by its record's id.
    fn pick(&mut self, store: &Store<'_>) -> bool {
        let next = store
            .all(Kind::List)
            .filter(|l| l.id > self.list && self.ours(l))
            .min_by_key(|l| l.id);
        let Some(l) = next else { return false };
        self.list = l.id;
        self.list_id.clear();
        self.list_id
            .push(&l.text(tag::SOURCE)[self.account.get().len()..]);
        // The newest change's time, and the day of the last whole look.
        let t = l.text(tag::TOKEN);
        let k = t.iter().position(|&c| c == b' ').unwrap_or(0);
        self.since.clear();
        self.since.push(&t[..k]);
        self.newest = self.since;
        self.whole = t
            .get(k + 1..)
            .and_then(|d| core::str::from_utf8(d).ok())
            .and_then(|d| d.parse().ok())
            .unwrap_or(0);
        self.page.clear();
        self.checked = 0;
        true
    }

    /// The answer's status, its `ETag` and its `Location` (neither used:
    /// the task's own is in it).
    pub fn head(&mut self, status: u16, _etag: &[u8], _location: &[u8]) {
        self.status = status;
    }

    /// The answer's next bytes.
    #[inline(never)]
    pub fn body(&mut self, store: &mut Store<'_>, bytes: &[u8]) {
        if !matches!(self.status, 200..=299) {
            return;
        }
        let Self {
            asked,
            items,
            texts,
            title_n,
            note_n,
            send,
            list,
            account,
            offset,
            now,
            newest,
            seen,
            rec,
            sent,
            met,
            did,
            ..
        } = self;
        items.feed(bytes, &mut |i| {
            if *asked == At::Lists {
                if let Some(id) = a_list(i, account.get(), store) {
                    see(seen, id);
                    *met = true;
                }
                return;
            }
            let id = id_of(i, b"id");
            if id.is_empty() || *asked == At::Delete {
                return;
            }
            *met = true;
            if matches!(*asked, At::Changes | At::Whole) {
                let at: Short<32> = json::short(i, b"updated");
                if at.get() > newest.get() && minute(at.get()).is_some() {
                    *newest = at;
                }
            }
            if matches!(*asked, At::Patch | At::Insert | At::Move) {
                // What was sent is there now: its place and its sums, then
                // whatever the server made of it.
                let href = href_of(*list, id.get(), &[]);
                if store.get(*rec).is_none() {
                    // Removed here while it went: it goes there too.
                    let was = [(tag::NAME, GONE), (tag::HREF, href.get())];
                    if *asked == At::Insert {
                        let _ = store.put(Kind::Data, None, &was);
                    }
                    return;
                }
                let place = [(tag::HREF, href.get()), (tag::BASE, &sent[..])];
                // (a move sent nothing else)
                let n = if *asked == At::Move { 1 } else { 2 };
                let _ = store.change(*rec, &place[..n]);
                did.went += 1;
            }
            let (t, n) = texts.split_at_mut(NOTE_AT);
            *title_n = json::member(i, b"title").map_or(0, |r| json::text(r, t));
            *note_n = json::member(i, b"notes").map_or(0, |r| json::text(r, n));
            let item = Item {
                id: id.get(),
                etag: json::short(i, b"etag"),
                title: &t[..*title_n],
                note: &n[..*note_n],
                due: json::member(i, b"due")
                    .and_then(|v| day(v.get(1..)?))
                    .map(|d| (d as u32).to_le_bytes()),
                done: (json::member(i, b"status") == Some(b"\"completed\"")).then(|| {
                    let at: Short<32> = json::short(i, b"completed");
                    let t = minute(at.get()).unwrap_or(*now) + i64::from(*offset);
                    u32::try_from(t).unwrap_or(0)
                }),
                parent: id_of(i, b"parent"),
                gone: json::member(i, b"deleted") == Some(b"true"),
            };
            let looked = matches!(*asked, At::Look);
            match merge(store, *list, &item, looked, send, did) {
                Ok(Some((id, changed))) => {
                    see(seen, id);
                    did.came += u32::from(changed);
                }
                Ok(None) => {}
                Err(_) => did.full = true,
            }
        });
    }

    /// The answer is over; `whole`: nothing of it was lost on the way.
    #[inline(never)]
    pub fn end(&mut self, store: &mut Store<'_>, whole: bool) {
        if matches!(self.at, At::Over(_)) {
            return;
        }
        let status = self.status;
        self.at = match status {
            _ if !whole => At::Over(End::Later),
            401 => At::Over(End::SignIn),
            // (403: too many questions for now, or no right to tasks)
            0 | 300..=399 | 403 | 429 | 500..=599 => At::Over(End::Later),
            _ => self.at,
        };
        if matches!(self.at, At::Over(_)) {
            return;
        }
        let good = matches!(status, 200..=299);
        match self.asked {
            At::Lists | At::Changes | At::Whole if good => {
                self.did.too_long += self.items.left_out;
                self.page = json::short(self.items.top.get(), b"nextPageToken");
                if !self.page.is_empty() && !self.page.is_full() && self.pages < PAGES {
                    return;
                }
                let all = self.page.is_empty();
                self.page.clear();
                self.at = match self.asked {
                    At::Lists => {
                        if all && self.met {
                            self.unlisted(store);
                        }
                        self.list = 0;
                        At::Pick
                    }
                    At::Changes if self.today() - self.whole < WHOLE => {
                        self.finish(store);
                        At::Pick
                    }
                    At::Changes => At::Whole,
                    _ if all => At::Check,
                    _ => {
                        self.finish(store);
                        At::Pick
                    }
                };
            }
            // It doesn't take the time asked from: all of it.
            At::Changes if status == 400 => {
                self.page.clear();
                self.newest.clear();
                self.at = At::Whole;
            }
            At::Lists => self.at = At::Over(End::Later),
            At::Changes | At::Whole => {
                self.page.clear();
                self.at = At::Pick;
            }
            At::Check => {
                if matches!(status, 404 | 410) {
                    let _ = lost(store, self.rec);
                }
                self.at = At::Check;
            }
            At::Look => self.looked(store, status),
            At::Patch => {
                self.at = At::Push;
                match status {
                    200..=299 => {
                        self.tries = 0;
                        self.pushed = self.pushed.max(self.rec);
                    }
                    // Changed there since: looked at and tried again.
                    409 | 412 if self.tries + 1 < TRIES => self.tries += 1,
                    _ => self.pass(),
                }
            }
            At::Insert => {
                self.at = At::Push;
                self.pass();
            }
            At::Move => {
                self.at = At::Push;
                if !good {
                    self.not_moved(store, status);
                }
            }
            At::Delete => {
                self.at = At::Push;
                if good || matches!(status, 400 | 404 | 410) {
                    self.did.went += u32::from(good);
                    let _ = store.forget(self.rec);
                } else {
                    self.pushed_gone = self.pushed_gone.max(self.rec);
                }
            }
            _ => self.at = At::Over(End::Later),
        }
    }

    /// The task in hand is left to the next sync.
    fn pass(&mut self) {
        self.tries = 0;
        self.pushed = self.pushed.max(self.rec);
    }

    /// Lists the server has no more: out, with their tasks.
    fn unlisted(&mut self, store: &mut Store<'_>) {
        while let Some(l) = {
            store
                .all(Kind::List)
                .find(|l| self.ours(l) && !saw(&self.seen, l.id))
                .map(|l| l.id)
        } {
            while let Some(id) = {
                store
                    .all(Kind::Task)
                    .find(|r| list_of(store, r) == Some(l))
                    .map(|r| r.id)
            } {
                // (its steps first: they are found through it)
                let id = step_of(store, id).unwrap_or(id);
                if store.forget(id).is_err() {
                    return;
                }
                self.did.came += 1;
            }
            if store.forget(l).is_err() {
                return;
            }
        }
    }

    /// The next open task of ours the whole look didn't meet, asked for:
    /// done or gone there, or missed as the pages shifted.
    fn check(&mut self, store: &mut Store<'_>) -> Option<Next> {
        let next = store
            .all(Kind::Task)
            .filter(|r| {
                r.id > self.checked
                    && !saw(&self.seen, r.id)
                    && r.num(tag::DONE).is_none()
                    && r.text(tag::ETAG) != GONE
                    && href_parts(r.text(tag::HREF)).is_some_and(|h| h.0 == self.list)
            })
            .min_by_key(|r| r.id)
            .map(|r| (r.id, task_id(&r)));
        let Some((id, name)) = next else {
            self.whole = self.today();
            self.finish(store);
            self.at = At::Pick;
            return None;
        };
        (self.checked, self.rec) = (id, id);
        let list = self.list_id;
        Some(self.ask_one(list.get(), name.get()))
    }

    /// The list's changes are all here: its steps under their tasks, and
    /// where the next sync goes on from.
    fn finish(&mut self, store: &mut Store<'_>) {
        // (a step may be told of before its task)
        let mut after = 0;
        while let Some((id, of)) = {
            store
                .all(Kind::Task)
                .filter(|r| r.id > after && !r.text(tag::SOURCE).is_empty())
                .min_by_key(|r| r.id)
                .map(|r| (r.id, known(store, r.text(tag::SOURCE))))
        } {
            after = id;
            if let Some(p) = of.filter(|&p| p != id) {
                let p = p.to_le_bytes();
                let f = [(tag::PARENT, &p[..]), (tag::SOURCE, &[]), (tag::LIST, &[])];
                let _ = store.change(id, &f);
            }
        }
        // With no room for some, the next sync looks at all of it again.
        let mut t: Short<48> = Short::new();
        if !self.did.full && !self.newest.is_empty() {
            t.push(self.newest.get());
            t.push(b" ");
            let mut d = [0u8; 10];
            let (mut n, mut k) = (self.whole.max(0) as u32, d.len());
            loop {
                k -= 1;
                d[k] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            t.push(&d[k..]);
        }
        let _ = store.change(self.list, &[(tag::TOKEN, t.get())]);
    }

    /// What was gone there and didn't turn up in another list: out here.
    fn sweep(&mut self, store: &mut Store<'_>) {
        while let Some(id) = {
            store
                .all(Kind::Task)
                .find(|r| r.text(tag::ETAG) == GONE)
                .map(|r| r.id)
        } {
            // A step still there, or never sent, is a task of its own.
            while let Some(s) = step_of(store, id) {
                let gone = store.get(s).is_some_and(|r| r.text(tag::ETAG) == GONE);
                let list = store.get(id).and_then(|r| r.num(tag::LIST));
                let list = list.map(u32::to_le_bytes);
                let done = if gone {
                    store.forget(s)
                } else {
                    let l = list.as_ref().map_or(&[][..], |l| &l[..]);
                    store
                        .change(s, &[(tag::PARENT, &[]), (tag::LIST, l)])
                        .map(|_| ())
                };
                if done.is_err() {
                    return;
                }
            }
            if store.forget(id).is_err() {
                return;
            }
            self.did.came += 1;
        }
    }

    /// The next thing to send to the list in hand, asked; `None` when it
    /// is another step's.
    fn push(&mut self, store: &mut Store<'_>) -> Option<Next> {
        // One put in a list kept here alone is taken out there.
        while let Some(id) = {
            let alone = |r: &Rec<'_>| {
                list_of(store, r)
                    .and_then(|l| store.get(l))
                    .is_none_or(|l| l.text(tag::SOURCE).is_empty())
            };
            store
                .all(Kind::Task)
                .find(|r| {
                    href_parts(r.text(tag::HREF)).is_some_and(|h| h.0 == self.list) && alone(r)
                })
                .map(|r| r.id)
        } {
            if leave(store, id).is_err() {
                self.did.full = true;
                break;
            }
        }
        let gone = store
            .all(Kind::Data)
            .filter(|r| r.id > self.pushed_gone && r.text(tag::NAME) == GONE)
            .filter(|r| href_parts(r.text(tag::HREF)).is_some_and(|h| h.0 == self.list))
            .min_by_key(|r| r.id)
            .map(|r| (r.id, task_id(&r), etag_of(&r)));
        if let Some((id, name, etag)) = gone {
            self.rec = id;
            self.at = At::Delete;
            self.send_n = 0;
            let u = Self::tasks_url(self.list_id.get(), name.get());
            return Some(with_match(self.ask("DELETE", u, false), etag.get()));
        }
        let next = store
            .all(Kind::Task)
            .filter(|r| {
                r.id > self.pushed
                    && list_of(store, r) == Some(self.list)
                    && (href_parts(r.text(tag::HREF)).is_none_or(|h| h.0 != self.list)
                        || changed_here(r))
            })
            .min_by_key(|r| r.id)
            .map(|r| r.id);
        let Some(id) = next else {
            self.at = At::PickPush;
            return None;
        };
        self.rec = id;
        let r = store.get(id)?;
        let Some((from, name, _)) = href_parts(r.text(tag::HREF)) else {
            return self.insert(store, id);
        };
        if from == self.list {
            self.at = At::Look;
            return None;
        }
        // Put in this list here: moved there.
        let old = store
            .get(from)
            .filter(|l| self.ours(l))
            .map(|l| l.text(tag::SOURCE));
        let (Some(old), Ok(parent)) = (old, self.parent_of(store, &r)) else {
            if store.change(id, &UNSENT).is_err() {
                self.did.full = true;
                self.pass();
            }
            return None;
        };
        let mut u = Self::tasks_url(&old[self.account.get().len()..], name);
        u.push(b"/move?destinationTasklist=");
        in_url(&mut u, self.list_id.get());
        if !parent.is_empty() {
            u.push(b"&parent=");
            in_url(&mut u, parent.get());
        }
        u.push(b"&fields=");
        u.push(ITEM_FIELDS);
        self.at = At::Move;
        self.send_n = 0;
        Some(self.ask("POST", u, false))
    }

    /// The id there of the task `r` is a step of (empty: it is no step);
    /// `Err`: that one isn't there yet.
    fn parent_of(&self, store: &Store<'_>, r: &Rec<'_>) -> Result<Short<120>, ()> {
        let Some(p) = r.num(tag::PARENT) else {
            return Ok(Short::new());
        };
        let p = store.get(p).ok_or(())?;
        match href_parts(p.text(tag::HREF)) {
            Some((l, ..)) if l == self.list => Ok(task_id(&p)),
            _ => Err(()),
        }
    }

    /// A move the server wouldn't make: it went there already with its
    /// task, or it is to be made anew.
    fn not_moved(&mut self, store: &mut Store<'_>, status: u16) {
        let Some(name) = store.get(self.rec).map(|r| task_id(&r)) else {
            return;
        };
        let to = href_of(self.list, name.get(), &[]);
        if matches!(status, 400 | 404 | 410) && self.tries == 0 {
            // Looked for in this list; not there, it goes as new.
            self.tries = 1;
            if store.change(self.rec, &[(tag::HREF, to.get())]).is_ok() {
                self.at = At::Look;
                return;
            }
        }
        self.pass();
    }

    /// A task the server hasn't.
    fn insert(&mut self, store: &mut Store<'_>, id: u32) -> Option<Next> {
        let r = store.get(id)?;
        let Ok(parent) = self.parent_of(store, &r) else {
            self.pass();
            return None;
        };
        self.sent = sums_of(&r);
        // Kept before it goes: an answer that never comes can't make a
        // second one of it (`merge` knows it by them).
        let sent = self.sent;
        if r.text(tag::BASE) != sent && store.change(id, &[(tag::BASE, &sent)]).is_err() {
            self.did.full = true;
            self.pass();
            return None;
        }
        if !self.write(store, id, !0, true) {
            self.pass();
            return None;
        }
        let mut u = Self::tasks_url(self.list_id.get(), &[]);
        u.push(b"?fields=");
        u.push(ITEM_FIELDS);
        if !parent.is_empty() {
            u.push(b"&parent=");
            in_url(&mut u, parent.get());
        }
        self.at = At::Insert;
        Some(self.ask("POST", u, false))
    }

    /// The task is here as it is there, and merged: what is still changed
    /// goes.
    fn looked(&mut self, store: &mut Store<'_>, status: u16) {
        self.at = At::Push;
        let id = self.rec;
        if matches!(status, 404 | 410) {
            // Gone there and changed here: it goes as new.
            let _ = store.change(id, &UNSENT);
            self.tries = 0;
            return;
        }
        if status >= 300 || !self.met {
            self.pass();
            return;
        }
        let Some(r) = store.get(id) else { return };
        if r.text(tag::HREF).is_empty() {
            // (said to be deleted: as above)
            return;
        }
        self.sent = sums_of(&r);
        let parts = differ(&self.sent, r.text(tag::BASE));
        if parts == 0 {
            self.pass();
        } else if self.write(store, id, parts, false) {
            self.at = At::Patch;
        } else {
            self.pass();
        }
    }

    fn ask_patch(&mut self, store: &Store<'_>) -> Next {
        let (name, etag) = store.get(self.rec).map_or_else(
            || (Short::new(), Short::new()),
            |r| (task_id(&r), etag_of(&r)),
        );
        let mut u = Self::tasks_url(self.list_id.get(), name.get());
        u.push(b"?fields=");
        u.push(ITEM_FIELDS);
        with_match(self.ask("PATCH", u, false), etag.get())
    }

    /// The `parts` of a task written to be sent: whether they fit.
    fn write(&mut self, store: &Store<'_>, id: u32, parts: u8, new: bool) -> bool {
        let Some(r) = store.get(id) else { return false };
        let (mut n, mut fits) = (0, true);
        let send = &mut *self.send;
        let mut put = |s: &[u8]| match send.get_mut(n..n + s.len()) {
            Some(b) => {
                b.copy_from_slice(s);
                n += s.len();
            }
            None => fits = false,
        };
        let mut first = true;
        let mut key = |put: &mut dyn FnMut(&[u8]), k: &[u8]| {
            put(if core::mem::take(&mut first) {
                b"{\""
            } else {
                b",\""
            });
            put(k);
            put(b"\":");
        };
        let texts = [
            (
                part::TITLE,
                &b"title"[..],
                tag::TITLE,
                0,
                self.title_n,
                TITLE,
            ),
            (part::NOTE, b"notes", tag::NOTE, NOTE_AT, self.note_n, NOTE),
        ];
        for (p, k, t, at, len, room) in texts {
            let ours = r.text(t);
            if parts & p == 0 || new && ours.is_empty() {
                continue;
            }
            key(&mut put, k);
            // The end of a longer one there, never shown here, stays.
            let theirs = &self.texts[at..at + len];
            let rest = if new || len <= room {
                &[][..]
            } else {
                &theirs[cut(theirs, room).len()..]
            };
            put(b"\"");
            json::escaped(crate::icspatch::whole_letters(ours), &mut put);
            json::escaped(rest, &mut put);
            put(b"\"");
        }
        if parts & part::DUE != 0 {
            let due = r.num(tag::DUE);
            if due.is_some() || !new {
                key(&mut put, b"due");
                match due {
                    None => put(b"null"),
                    Some(d) => {
                        let d = date::date_of(d as i32);
                        let y = d.year.clamp(1970, 9999) as u16;
                        let two = |n: u8| [b'0' + n / 10, b'0' + n % 10];
                        put(b"\"");
                        put(&two((y / 100) as u8));
                        put(&two((y % 100) as u8));
                        put(b"-");
                        put(&two(d.month));
                        put(b"-");
                        put(&two(d.day));
                        put(b"T00:00:00.000Z\"");
                    }
                }
            }
        }
        if parts & part::DONE != 0 {
            let done = r.num(tag::DONE).is_some();
            if done {
                key(&mut put, b"status");
                put(b"\"completed\"");
            } else if !new {
                key(&mut put, b"status");
                put(b"\"needsAction\",\"completed\":null");
            }
        }
        put(if first { b"{}" } else { b"}" });
        self.send_n = n;
        fits
    }
}

fn with_match(n: Next, etag: &[u8]) -> Next {
    match n {
        Next::Ask(mut a) => {
            a.if_match.push(etag);
            Next::Ask(a)
        }
        n => n,
    }
}

fn task_id(r: &Rec<'_>) -> Short<120> {
    let mut s = Short::new();
    s.push(href_parts(r.text(tag::HREF)).map_or(&[], |h| h.1));
    s
}

fn etag_of(r: &Rec<'_>) -> Short<120> {
    let mut s = Short::new();
    s.push(r.text(tag::ETAG));
    s
}

fn step_of(store: &Store<'_>, id: u32) -> Option<u32> {
    store
        .all(Kind::Task)
        .find(|r| r.num(tag::PARENT) == Some(id))
        .map(|r| r.id)
}

/// A list of the account's: its record here, made if it is new.
fn a_list(i: &[u8], account: &[u8], store: &mut Store<'_>) -> Option<u32> {
    let id = id_of(i, b"id");
    if id.is_empty() {
        return None;
    }
    let mut source: Short<140> = Short::new();
    source.push(account);
    source.push(id.get());
    if let Some(l) = store
        .all(Kind::List)
        .find(|l| l.text(tag::SOURCE) == source.get())
    {
        // (its name and color are the user's here)
        return Some(l.id);
    }
    let mut name: Short<40> = json::short(i, b"title");
    if name.is_empty() {
        name.push(b"Tasks");
    }
    let used = store
        .all(Kind::List)
        .fold(0u8, |m, r| m | 1 << (r.num(tag::COLOUR).unwrap_or(0) % 8));
    let color = (0..8u32)
        .find(|&k| used & 1 << k == 0)
        .unwrap_or(4)
        .to_le_bytes();
    let f = [
        (tag::NAME, name.get()),
        (tag::COLOUR, &color[..]),
        (tag::SOURCE, source.get()),
    ];
    store.put(Kind::List, None, &f).ok()
}

/// The task `id` is gone there: marked, to go here once no other list
/// turns out to have it; changed here, it goes there as new.
fn lost(store: &mut Store<'_>, id: u32) -> Result<(), Error> {
    let Some(r) = store.get(id) else {
        return Ok(());
    };
    if changed_here(&r) {
        store.change(id, &UNSENT)?;
    } else {
        store.change(id, &[(tag::ETAG, GONE)])?;
    }
    Ok(())
}

/// One task as it is there.
struct Item<'a> {
    id: &'a [u8],
    etag: Short<120>,
    title: &'a [u8],
    note: &'a [u8],
    due: Option<[u8; 4]>,
    /// The device's minute it was done.
    done: Option<u32>,
    parent: Short<120>,
    gone: bool,
}

/// A task of the server's `list` into its record: the parts changed there
/// taken, those changed here kept. A text changed on both sides makes the
/// one here a task of its own; of two days the earlier stays, so nothing
/// is late for it. The record and whether it changed; `None`: it is none
/// of ours. `room` holds a record while both copies are kept.
#[inline(never)]
fn merge(
    store: &mut Store<'_>,
    list: u32,
    i: &Item<'_>,
    looked: bool,
    room: &mut [u8],
    did: &mut Did,
) -> Result<Option<(u32, bool)>, Error> {
    let href = href_of(list, i.id, &[]);
    let of = |title: &[u8], note: &[u8]| {
        let due = i.due.as_ref().map_or(&[][..], |d| &d[..]);
        let done: &[u8] = if i.done.is_some() { b"1" } else { b"" };
        let f = [
            (tag::TITLE, title),
            (tag::NOTE, note),
            (tag::DUE, due),
            (tag::DONE, done),
        ];
        sums(&PARTS, f.into_iter())
    };
    let id = known(store, i.id).or_else(|| {
        // One of ours sent before, its answer lost: the same task.
        let sent = of(i.title, i.note);
        store
            .all(Kind::Task)
            .find(|r| {
                r.text(tag::HREF).is_empty()
                    && r.text(tag::BASE) == sent
                    && list_of(store, r) == Some(list)
            })
            .map(|r| r.id)
    });
    let Some(id) = id else {
        if i.gone {
            return Ok(None);
        }
        // One removed here and not yet there stays removed; changed there
        // since, it comes back.
        let removed = store
            .all(Kind::Data)
            .find(|g| g.text(tag::HREF) == href.get())
            .map(|g| (g.id, g.text(tag::ETAG) == i.etag.get()));
        if let Some((g, same)) = removed {
            if same || store.get(g).is_some_and(|g| g.text(tag::ETAG).is_empty()) {
                return Ok(None);
            }
            store.forget(g)?;
        }
        // One done before it was ever here isn't brought.
        if i.done.is_some() {
            return Ok(None);
        }
        let (title, note) = (cut(i.title, TITLE), cut(i.note, NOTE));
        let base = of(title, note);
        let p = known(store, i.parent.get()).filter(|_| !i.parent.is_empty());
        let (p, l) = (p.map(u32::to_le_bytes), list.to_le_bytes());
        let mut f = [
            (tag::TITLE, title),
            (tag::NOTE, note),
            (tag::DUE, i.due.as_ref().map_or(&[], |d| &d[..])),
            (tag::HREF, href.get()),
            (tag::ETAG, i.etag.get()),
            (tag::BASE, &base),
            (tag::LIST, &l),
            (tag::SOURCE, i.parent.get()),
        ];
        if let Some(p) = &p {
            f[6] = (tag::PARENT, p);
            f[7].1 = &[];
        }
        return Ok(Some((store.put(Kind::Task, None, &f)?, true)));
    };
    let r = store.get(id).ok_or(Error::NotFound)?;
    let from = href_parts(r.text(tag::HREF)).map(|h| h.0);
    if i.gone {
        // (gone from the list it was in, not from the one it is in now)
        if from == Some(list) {
            if looked {
                store.change(id, &UNSENT)?;
            } else {
                lost(store, id)?;
            }
        }
        return Ok(Some((id, false)));
    }
    let base = r.text(tag::BASE);
    // A longer text than Tasks shows is kept whole when it is whole here
    // (one of ours that was sent), else to the length shown.
    let long = differ(&of(i.title, i.note), base);
    let title = if long & part::TITLE == 0 {
        i.title
    } else {
        cut(i.title, TITLE)
    };
    let note = if long & part::NOTE == 0 {
        i.note
    } else {
        cut(i.note, NOTE)
    };
    let theirs = of(title, note);
    let mine = sums_of(&r);
    let mut here = differ(&mine, base);
    let there = differ(&theirs, base);
    let apart = differ(&mine, &theirs);
    let both = here & there & apart;
    if both & part::DUE != 0 {
        let day = i.due.map(i32::from_le_bytes);
        let ours = r.num(tag::DUE).map(|d| d as i32);
        if day.is_some_and(|d| ours.is_none_or(|o| d < o)) {
            here &= !part::DUE;
        }
    }
    // Where it is: another list there takes it along, unless it was put in
    // another here (or its old list was removed here).
    let elsewhere = from != Some(list);
    let stays =
        from.is_some_and(|f| list_of(store, &r).is_some_and(|l| l != f && store.get(l).is_some()));
    let parent = known(store, i.parent.get())
        .filter(|&p| p != id && !i.parent.is_empty())
        .map(u32::to_le_bytes);
    let is_step = r.num(tag::PARENT).is_some() || !r.text(tag::SOURCE).is_empty();
    let same = r.text(tag::ETAG) == i.etag.get() && !elsewhere;
    if same && there == 0 {
        return Ok(Some((id, false)));
    }
    let repeats = r.num(tag::REPEAT).is_some();
    let was_done = r.num(tag::DONE).is_some();
    let logged = r.text(tag::DONE_LOG).last_chunk::<2>().copied();
    let remind = r.num(tag::REMIND_AT);
    if both & (part::TITLE | part::NOTE) != 0 {
        // Both changed the same text: the one here goes on its own.
        copy_of(store, id, room)?;
        did.both += 1;
        here = 0;
    }
    let take = |p: u8| here & p == 0;
    let l = list.to_le_bytes();
    let mut f = [(0u8, &[][..]); 11];
    let mut n = 0;
    let mut add = |t: u8, v| {
        f[n] = (t, v);
        n += 1;
    };
    add(tag::HREF, href.get());
    add(tag::ETAG, i.etag.get());
    add(tag::BASE, &theirs);
    if take(part::TITLE) {
        add(tag::TITLE, title);
    }
    if take(part::NOTE) {
        add(tag::NOTE, note);
    }
    // The reminder's time goes with it to the new day.
    let at;
    if take(part::DUE) {
        add(tag::DUE, i.due.as_ref().map_or(&[], |d| &d[..]));
        if there & part::DUE != 0
            && let Some(t) = remind
        {
            at = i
                .due
                .map(|d| (date::start_of(i32::from_le_bytes(d)) + t % date::DAY_MIN).to_le_bytes());
            add(tag::REMIND_AT, at.as_ref().map_or(&[], |a| &a[..]));
        }
    }
    let done = i.done.map(u32::to_le_bytes);
    // A repeating one done there goes on to its next day, if it didn't
    // here for the same day already.
    let rolls = repeats && !was_done && i.done.is_some() && there & part::DONE != 0;
    let day = i.done.map_or(0, date::day_of);
    let counted = logged.is_some_and(|d| i32::from(u16::from_le_bytes(d)) >= day);
    if take(part::DONE) && !rolls && !(was_done && i.done.is_some()) {
        add(tag::DONE, done.as_ref().map_or(&[], |d| &d[..]));
    }
    if !stays {
        if let Some(p) = &parent {
            add(tag::PARENT, p);
            add(tag::SOURCE, &[]);
            add(tag::LIST, &[]);
        } else if !i.parent.is_empty() || is_step || elsewhere {
            add(tag::PARENT, &[]);
            add(tag::SOURCE, i.parent.get());
            add(tag::LIST, &l);
        }
    }
    store.change(id, &f[..n])?;
    if rolls && !counted && !todo::roll(store, id, day) {
        let done = done.unwrap_or_default();
        store.change(id, &[(tag::DONE, &done)])?;
    }
    Ok(Some((id, there != 0)))
}

#[cfg(test)]
#[path = "tasksync_tests.rs"]
mod tests;
