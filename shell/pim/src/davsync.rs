//! Calendars and address books kept the same here and on a server (R247):
//! CalDAV (RFC 4791) and CardDAV (RFC 6352) with only the changes fetched
//! (RFC 6578), so Google, iCloud, Fastmail and Nextcloud are one engine
//! with another address, and events and contacts one with another
//! [`Sort`].
//!
//! Iterate, don't imitate (rule 0). ActiveSync compared the whole calendar
//! on the PC and asked the user to settle what changed on both sides;
//! DAVx5 lets the server win, so the change made on the phone is lost.
//! Both need every app to mark what it changed. Ours:
//!
//! - **knows a change by itself:** each event keeps 20 bytes of sums of
//!   its parts as the server last had them ([`tag::BASE`]), so a change
//!   made by any app, or by LegacySync, is seen with nothing marked;
//! - **merges part by part:** a new title there and a new time here are
//!   both kept. Only the same part changed on both sides makes two events
//!   of it, and nothing is lost;
//! - **writes into the server's own file** ([`crate::icspatch`],
//!   [`crate::vcard::patch`]): guests, calls and colors, pictures and
//!   second addresses stay;
//! - **is safe to cut off anywhere:** what is done is in the store as it
//!   is done, and an answer that never came is asked again without a
//!   second copy of anything.
//!
//! It does no I/O: [`DavSync::next`] says what to ask, the caller asks it
//! (over its own TLS, with its own sign-in) and hands the answer back
//! ([`DavSync::head`], [`DavSync::body`], [`DavSync::end`]).

use crate::date;
use crate::dav::{self, Answers, Item};
use crate::ics::{self, Fields, Out};
use crate::icspatch::{self, Change, part};
use crate::left_out::LeftOut;
use crate::net::Short;
use crate::phone::Plan;
use crate::repeat::Rule;
use crate::store::{BOOK, Error, GONE, Kind, Rec, Store, tag};
use crate::vcard::{self, Card, Scratch};
use crate::zone;

/// The memory a sync works in: an answer's longest item, an event's file,
/// what is sent, and the names waiting to be fetched.
pub const ROOM: usize = ITEM + FILE + SEND + WANT;
pub(crate) const ITEM: usize = 40 << 10;
pub(crate) const FILE: usize = 32 << 10;
pub(crate) const SEND: usize = 36 << 10;
const WANT: usize = 20 << 10;

/// Events asked for at once.
const AT_ONCE: usize = 8;
/// Days back the first sync reaches.
const BACK: i64 = 90;
/// Events the server is asked again for after another changed them
/// meanwhile, before they are left to the next sync.
const TRIES: u8 = 3;

/// What to ask the server.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    /// `PROPFIND`, `REPORT`, `PUT` or `DELETE`.
    pub method: &'static str,
    /// The address, without `https://`.
    pub url: Short<400>,
    /// The `Depth` header, if one goes.
    pub depth: Option<u8>,
    /// The `If-Match` header (empty: none).
    pub if_match: Short<120>,
    /// `If-None-Match: *`: only if nothing is there.
    pub if_none: bool,
    /// The `Content-Type`.
    pub kind: &'static str,
}

/// What comes next.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant)] // handed over once an ask, on the stack
pub enum Next {
    /// Ask this ([`DavSync::to_send`] is its body).
    Ask(Ask),
    /// All of it is done.
    Done,
    /// The server refused the sign-in.
    SignIn,
    /// The server or the way to it failed: go on another time.
    Later,
}

/// What a sync did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Did {
    /// Events new, changed or gone here.
    pub came: u32,
    /// Events sent there.
    pub went: u32,
    /// Events changed on both sides at once, both kept.
    pub both: u32,
    /// The store had no room for some.
    pub full: bool,
    /// Events left out: longer than the room to read them in.
    pub too_long: u32,
}

/// What a sync keeps the same.
pub enum What<'w> {
    /// An account's calendars.
    Events,
    /// Its address books: the plan a number without a country is read in,
    /// and the room a card is worked on in.
    People(&'static Plan, &'w mut Cards),
}

/// The server's card, the one here, and the fields made of one.
pub struct Cards {
    theirs: Card,
    ours: Card,
    fields: Scratch,
}

impl Default for Cards {
    fn default() -> Self {
        Self::new()
    }
}

impl Cards {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            theirs: Card::new(),
            ours: Card::new(),
            fields: Scratch::new(),
        }
    }
}

/// The words and records of a [`What`].
struct Sort {
    item: Kind,
    folder: Kind,
    /// Which part a tag belongs to.
    parts: &'static [(u8, u8)],
    who: &'static [u8],
    list: &'static [u8],
    fetch: (&'static [u8], &'static [u8]),
    /// The properties and elements: the home, a folder's kind, a file.
    home: &'static [u8],
    kind: &'static [u8],
    data: &'static [u8],
    ext: &'static [u8],
    mime: &'static str,
}

static EVENTS: Sort = Sort {
    item: Kind::Appointment,
    folder: Kind::Calendar,
    parts: &PARTS,
    who: b"<propfind xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><prop><current-user-principal/><c:calendar-home-set/></prop></propfind>",
    list: b"<propfind xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><prop><resourcetype/><displayname/><current-user-privilege-set/><c:supported-calendar-component-set/></prop></propfind>",
    fetch: (b"<c:calendar-multiget xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><prop><getetag/><c:calendar-data/></prop>", b"</c:calendar-multiget>"),
    home: b"calendar-home-set",
    kind: b"calendar",
    data: b"calendar-data",
    ext: b".ics",
    mime: "text/calendar; charset=utf-8",
};

static PEOPLE: Sort = Sort {
    item: Kind::Contact,
    folder: Kind::Data,
    parts: &CARD_PARTS,
    who: b"<propfind xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:carddav\"><prop><current-user-principal/><c:addressbook-home-set/></prop></propfind>",
    list: b"<propfind xmlns=\"DAV:\"><prop><resourcetype/><displayname/><current-user-privilege-set/></prop></propfind>",
    fetch: (b"<c:addressbook-multiget xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:carddav\"><prop><getetag/><c:address-data/></prop>", b"</c:addressbook-multiget>"),
    home: b"addressbook-home-set",
    kind: b"addressbook",
    data: b"address-data",
    ext: b".vcf",
    mime: "text/vcard; charset=utf-8",
};

/// The parts of a contact ([`vcard::patch::part`]'s bits).
const CARD_PARTS: [(u8, u8); 21] = [
    (tag::FIRST, 0),
    (tag::LAST, 0),
    (tag::PREFIX, 0),
    (tag::MIDDLE, 0),
    (tag::SUFFIX, 0),
    (tag::COMPANY, 1),
    (tag::DEPARTMENT, 1),
    (tag::JOB, 1),
    (tag::MOBILE, 2),
    (tag::HOME, 2),
    (tag::WORK, 2),
    (tag::EMAIL, 2),
    (tag::MORE, 2),
    (tag::ADDRESS, 3),
    (tag::ADDRESS_KIND, 3),
    (tag::BIRTHDAY, 4),
    (tag::ANNIVERSARY, 4),
    (tag::WEBSITE, 5),
    (tag::NICKNAME, 5),
    (tag::NOTE, 6),
    (tag::CATEGORIES, 7),
];

/// The parts that tell a contact sent from another: its name, and its
/// numbers and mails.
const SAME_CARD: u8 = vcard::patch::part::NAME | vcard::patch::part::REACH;

/// The version of a contact its server took in without saying its name:
/// not sent again until it is found there.
const NAMELESS: &[u8] = b"sent";

/// Whether a new contact is POSTed to its book there (Google names it
/// itself, and takes a PUT for one it has only).
fn names_itself(url: &[u8]) -> bool {
    let host = url.split(|&c| c == b'/').next().unwrap_or(url);
    host.ends_with(b".googleapis.com")
}

/// Which calendar event parts a tag belongs to.
const PARTS: [(u8, u8); 13] = [
    (tag::TITLE, 0),
    (tag::PLACE, 1),
    (tag::NOTE, 2),
    (tag::START, 3),
    (tag::MINUTES, 3),
    (tag::ALL_DAY, 3),
    (tag::ZONE, 3),
    (tag::REPEAT, 3),
    (tag::LEFT_OUT, 3),
    (tag::REMIND, 4),
    (tag::CATEGORIES, 5),
    (tag::PRIVATE, 6),
    (tag::BUSY, 7),
];

pub(crate) type Sums = [u8; 20];

/// The sums of a record's parts, whatever order its fields are in: two
/// bytes each, then four of them all.
pub(crate) fn sums<'f>(parts: &[(u8, u8)], fields: impl Iterator<Item = (u8, &'f [u8])>) -> Sums {
    let (mut each, mut all) = ([0u32; 8], 0u32);
    for (t, v) in fields {
        let Some(&(_, p)) = parts.iter().find(|p| p.0 == t) else {
            continue;
        };
        if v.is_empty() {
            continue;
        }
        let h = v.iter().fold(0x811C_9DC5 ^ u32::from(t), |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        // (mixed again: the last byte reaches every bit)
        let h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
        let h = h ^ h >> 13;
        each[usize::from(p)] ^= h;
        all = all.wrapping_add(h.wrapping_mul(2 * u32::from(p) + 1));
    }
    let mut out = [0; 20];
    for (k, h) in each.iter().enumerate() {
        out[2 * k..2 * k + 2].copy_from_slice(&((h ^ h >> 16) as u16).to_le_bytes());
    }
    out[16..].copy_from_slice(&all.to_le_bytes());
    out
}

/// The parts that differ between two sums, as [`part`]'s bits.
pub(crate) fn differ(a: &[u8], b: &[u8]) -> u8 {
    if a == b {
        return 0;
    }
    let (Some(a), Some(b)) = (a.get(..20), b.get(..20)) else {
        return !0;
    };
    let bits = (0..8).fold(0, |m, k| {
        m | u8::from(a[2 * k..2 * k + 2] != b[2 * k..2 * k + 2]) << k
    });
    // The whole differs and no part shows it: all of them, to be safe.
    if bits == 0 { !0 } else { bits }
}

fn sums_of(r: &Rec<'_>) -> Sums {
    let of = if r.kind == Kind::Contact {
        &PEOPLE
    } else {
        &EVENTS
    };
    sums(of.parts, r.fields())
}

/// A [`tag::HREF`]'s calendar, name and occurrence.
pub(crate) fn href_parts(h: &[u8]) -> Option<(u32, &[u8], &[u8])> {
    let (cal, rest) = h.split_first_chunk::<4>()?;
    let n = rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len());
    Some((
        u32::from_le_bytes(*cal),
        &rest[..n],
        rest.get(n + 1..).unwrap_or(&[]),
    ))
}

pub(crate) fn href_of(cal: u32, name: &[u8], instance: &[u8]) -> Short<260> {
    let mut h = Short::new();
    h.push(&cal.to_le_bytes());
    h.push(name);
    if !instance.is_empty() {
        h.push(b"\n");
        h.push(instance);
    }
    h
}

/// `link` as the server gave it in an answer from `from`: an address
/// without `https://`.
fn joined(from: &[u8], link: &[u8]) -> Short<400> {
    let mut out = Short::new();
    if let Some(l) = link.strip_prefix(b"https://") {
        out.push(l);
    } else if link.starts_with(b"/") {
        let host = from.split(|&c| c == b'/').next().unwrap_or(from);
        out.push(host);
        out.push(link);
    }
    // (anything else, plain http too, is no address of ours)
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    /// Who the account is, and where its calendars are.
    Principal,
    Home,
    List,
    /// The next calendar.
    Pick,
    Token,
    Query,
    Changes,
    /// The names wanted.
    Fetch,
    /// Everything fetched: what the calendar's token becomes.
    Fetched,
    /// What goes there.
    Push,
    /// A record's server file, before it is changed.
    Look,
    Put,
    /// A new contact, named by its server.
    Post,
    Delete,
    Over(Next2),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Next2 {
    Done,
    SignIn,
    Later,
}

/// A sync of one account's calendars.
pub struct DavSync<'w> {
    of: &'static Sort,
    what: What<'w>,
    at: At,
    /// The step the answer under way was asked by.
    asked: At,
    /// Where the account's calendars are found, or their home.
    url: Short<400>,
    /// Its calendars' [`tag::SOURCE`] begins with this.
    account: Short<16>,
    now: i64,
    seed: u64,
    answers: Answers<'w>,
    file: &'w mut [u8],
    file_n: usize,
    send: &'w mut [u8],
    send_n: usize,
    want: &'w mut [u8],
    want_n: usize,
    /// The names in the fetch under way.
    asked_n: usize,
    /// Names there was no room to note.
    more: bool,
    /// The server has more changes than it named.
    again: bool,
    /// A contact went whose name there isn't known; it was looked for.
    nameless: bool,
    looked_for: bool,
    /// Rounds of the whole calendar, and what came in this one.
    rounds: u8,
    round_came: u32,
    /// The calendar in hand, its address, and the last one done.
    cal: u32,
    cal_url: Short<400>,
    done_cal: u32,
    read_only: bool,
    /// The token its changes were taken up to.
    token: Short<200>,
    /// Whether every event there was named (what isn't is gone).
    whole: bool,
    seen: [u8; 1024],
    /// The calendars met in the list, by the same.
    listed: u32,
    /// The last record looked at for what goes there, and the last of
    /// those that stand for a removed one.
    pushed: u32,
    pushed_gone: u32,
    tries: u8,
    /// The record in hand, its sums as sent, its file's version.
    rec: u32,
    sent: Sums,
    etag: Short<120>,
    status: u16,
    hops: u8,
    did: Did,
}

const XML: &str = "application/xml; charset=utf-8";

impl<'w> DavSync<'w> {
    /// A sync of `what` of the account whose folders are found from `url` (without
    /// `https://`): `account` names it in its folders' [`tag::SOURCE`],
    /// `now` is in minutes UTC, `seed` is random (new items' names), and
    /// `room` at least [`ROOM`] bytes.
    ///
    /// `None`: `room` is too short.
    #[must_use]
    pub fn new(
        what: What<'w>,
        url: &[u8],
        account: &[u8],
        now: i64,
        seed: u64,
        room: &'w mut [u8],
    ) -> Option<Self> {
        let (item, rest) = room.split_at_mut_checked(ITEM)?;
        let (file, rest) = rest.split_at_mut_checked(FILE)?;
        let (send, want) = rest.split_at_mut_checked(SEND)?;
        let mut s = Self {
            of: match what {
                What::Events => &EVENTS,
                What::People(..) => &PEOPLE,
            },
            what,
            at: At::Principal,
            asked: At::Principal,
            url: Short::new(),
            account: Short::new(),
            now,
            seed,
            answers: Answers::new(item),
            file,
            file_n: 0,
            send,
            send_n: 0,
            want: want.get_mut(..WANT)?,
            want_n: 0,
            asked_n: 0,
            more: false,
            again: false,
            nameless: false,
            looked_for: false,
            rounds: 0,
            round_came: 0,
            cal: 0,
            cal_url: Short::new(),
            done_cal: 0,
            read_only: false,
            token: Short::new(),
            whole: false,
            seen: [0; 1024],
            listed: 0,
            pushed: 0,
            pushed_gone: 0,
            tries: 0,
            rec: 0,
            sent: [0; 20],
            etag: Short::new(),
            status: 0,
            hops: 0,
            did: Did::default(),
        };
        s.url.push(url);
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

    fn say(&mut self, s: &[u8]) {
        if let Some(b) = self.send.get_mut(self.send_n..self.send_n + s.len()) {
            b.copy_from_slice(s);
            self.send_n += s.len();
        }
    }

    fn say_xml(&mut self, s: &[u8]) {
        let (send, n) = (&mut *self.send, &mut self.send_n);
        dav::escaped(s, &mut |b| {
            if let Some(o) = send.get_mut(*n..*n + b.len()) {
                o.copy_from_slice(b);
                *n += b.len();
            }
        });
    }

    fn ask(
        &mut self,
        method: &'static str,
        url: Short<400>,
        depth: Option<u8>,
        body: &[u8],
    ) -> Next {
        self.answers.start();
        self.asked = self.at;
        self.status = 0;
        self.etag.clear();
        if !body.is_empty() {
            self.send_n = 0;
            self.say(b"<?xml version=\"1.0\" encoding=\"utf-8\"?>");
            self.say(body);
        }
        Next::Ask(Ask {
            method,
            url,
            depth,
            if_match: Short::new(),
            if_none: false,
            kind: XML,
        })
    }

    /// The step after the last one's answer.
    #[inline(never)]
    pub fn next(&mut self, store: &mut Store<'_>) -> Next {
        const TOKEN: &[u8] = b"<propfind xmlns=\"DAV:\"><prop><sync-token/></prop></propfind>";
        // A step may lead to the next with nothing to ask between: bounded,
        // since each calendar and each record is passed once.
        loop {
            match self.at {
                At::Principal | At::Home => {
                    return self.ask("PROPFIND", self.url, Some(0), self.of.who);
                }
                At::List => {
                    self.seen = [0; 1024];
                    self.listed = 0;
                    return self.ask("PROPFIND", self.url, Some(1), self.of.list);
                }
                At::Pick => {
                    if !self.pick(store) {
                        self.at = At::Over(Next2::Done);
                    }
                }
                At::Token => return self.ask("PROPFIND", self.cal_url, Some(0), TOKEN),
                At::Query => {
                    self.whole = true;
                    self.seen = [0; 1024];
                    self.round_came = 0;
                    self.rounds += 1;
                    if self.of.item == Kind::Contact {
                        return self.ask(
                            "PROPFIND",
                            self.cal_url,
                            Some(1),
                            b"<propfind xmlns=\"DAV:\"><prop><getetag/></prop></propfind>",
                        );
                    }
                    let mut from = [0u8; 20];
                    let mut n = 0;
                    let mut put = |s: &[u8]| {
                        from[n..n + s.len()].copy_from_slice(s);
                        n += s.len();
                    };
                    let mut f = crate::vcard::Folder {
                        out: &mut put,
                        col: 0,
                    };
                    ics::put_time(&mut f, self.now - BACK * 1440, true);
                    let next = self.ask("REPORT", self.cal_url, Some(1), b"<c:calendar-query xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><prop><getetag/></prop><c:filter><c:comp-filter name=\"VCALENDAR\"><c:comp-filter name=\"VEVENT\"><c:time-range start=\"");
                    self.say(&from[..n]);
                    self.say(
                        b"Z\"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>",
                    );
                    return next;
                }
                At::Changes => {
                    self.whole = false;
                    let next = self.ask(
                        "REPORT",
                        self.cal_url,
                        Some(0),
                        b"<sync-collection xmlns=\"DAV:\"><sync-token>",
                    );
                    let t = self.token;
                    self.say_xml(t.get());
                    self.say(b"</sync-token><sync-level>1</sync-level><prop><getetag/></prop></sync-collection>");
                    return next;
                }
                At::Fetch => {
                    if self.want_n == 0 {
                        self.at = At::Fetched;
                        continue;
                    }
                    return self.ask_events();
                }
                At::Fetched => self.fetched(store),
                At::Push => {
                    if let Some(n) = self.push(store) {
                        return n;
                    }
                }
                At::Look => {
                    // The record's name alone is wanted.
                    return self.ask_events();
                }
                At::Put => return self.put_waiting(),
                At::Post | At::Delete => self.at = At::Push,
                At::Over(n) => {
                    return match n {
                        Next2::Done => Next::Done,
                        Next2::SignIn => Next::SignIn,
                        Next2::Later => Next::Later,
                    };
                }
            }
        }
    }

    /// The next calendar of the account in hand, by its record's id.
    fn pick(&mut self, store: &Store<'_>) -> bool {
        let next = store
            .all(self.of.folder)
            .filter(|c| c.id > self.done_cal && self.ours(c))
            .min_by_key(|c| c.id);
        let Some(c) = next else {
            return false;
        };
        self.cal = c.id;
        self.done_cal = c.id;
        self.cal_url.clear();
        self.cal_url
            .push(&c.text(tag::SOURCE)[self.account.get().len()..]);
        self.read_only = c.num(tag::READ_ONLY).is_some();
        self.token.clear();
        self.token.push(c.text(tag::TOKEN));
        (self.rounds, self.tries, self.want_n) = (0, 0, 0);
        (self.pushed, self.pushed_gone) = (0, 0);
        (self.more, self.again) = (false, false);
        (self.nameless, self.looked_for) = (false, false);
        self.at = if self.token.is_empty() {
            At::Token
        } else {
            At::Changes
        };
        true
    }

    fn ours(&self, c: &Rec<'_>) -> bool {
        is_folder(self.of, c) && c.text(tag::SOURCE).starts_with(self.account.get())
    }

    /// The next names wanted, asked for at once.
    fn ask_events(&mut self) -> Next {
        let next = self.ask("REPORT", self.cal_url, Some(1), self.of.fetch.0);
        let url = self.cal_url;
        let path = url
            .get()
            .iter()
            .position(|&c| c == b'/')
            .map_or(&[][..], |k| &url.get()[k..]);
        let (mut at, mut n) = (0, 0);
        while at < self.want_n && n < AT_ONCE {
            let l = usize::from(self.want[at]);
            let mut name: Short<255> = Short::new();
            name.push(&self.want[at + 1..at + 1 + l]);
            self.say(b"<href>");
            self.say_xml(path);
            if !path.ends_with(b"/") {
                self.say(b"/");
            }
            self.say_xml(name.get());
            self.say(b"</href>");
            at += 1 + l;
            n += 1;
        }
        self.asked_n = at;
        self.say(self.of.fetch.1);
        next
    }

    fn wanted(want: &mut [u8], n: &mut usize, name: &[u8]) -> bool {
        let Ok(l) = u8::try_from(name.len()) else {
            return true; // (longer than any name kept: left out)
        };
        let Some(b) = want.get_mut(*n..*n + 1 + name.len()) else {
            return false;
        };
        b[0] = l;
        b[1..].copy_from_slice(name);
        *n += 1 + name.len();
        true
    }

    /// The answer's status, its `ETag` and its `Location` (empty: none).
    pub fn head(&mut self, status: u16, etag: &[u8], location: &[u8]) {
        self.status = status;
        self.etag.clear();
        self.etag.push(etag);
        if self.asked == At::Post && matches!(status, 200..=299) {
            // The new contact's name, if it is said here.
            self.want_n = 0;
            let name = name_in(self.cal_url.get(), location);
            if !name.is_empty() {
                Self::wanted(self.want, &mut self.want_n, name);
            }
        }
        if matches!(status, 301 | 302 | 307 | 308) {
            let to = joined(self.url.get(), location);
            let first = matches!(self.asked, At::Principal | At::Home | At::List);
            if first && !to.is_empty() && self.hops < 5 {
                self.hops += 1;
                self.url = to;
            } else {
                self.at = At::Over(Next2::Later);
            }
        }
    }

    /// The answer's next bytes.
    #[inline(never)]
    pub fn body(&mut self, store: &mut Store<'_>, bytes: &[u8]) {
        if self.status != 207 {
            return;
        }
        let Self {
            at,
            asked: step,
            url,
            account,
            answers,
            file,
            file_n,
            want,
            want_n,
            asked_n,
            more,
            again,
            cal,
            seen,
            listed,
            now,
            did,
            send,
            round_came,
            etag,
            token,
            of,
            what,
            cal_url,
            ..
        } = self;
        answers.feed(bytes, &mut |i: Item<'_>| match *step {
            At::Principal | At::Home if at == step => {
                let home: Short<400> = i.link(of.home);
                let who: Short<400> = i.link(b"current-user-principal");
                if !home.is_empty() {
                    *url = joined(url.get(), home.get());
                    *at = At::List;
                } else if !who.is_empty() && *step == At::Principal {
                    *url = joined(url.get(), who.get());
                    *at = At::Home;
                }
            }
            At::List => {
                if let Some(id) = a_folder(of, &i, url.get(), account.get(), store) {
                    see(seen, id);
                    *listed += 1;
                }
            }
            At::Token => *token = i.text(b"sync-token"),
            At::Query | At::Changes => {
                let href: Short<400> = i.text(b"href");
                let name = name_in(cal_url.get(), href.get());
                if i.status() == 507 {
                    // There is more: asked for with the new token.
                    *again = true;
                } else if name.is_empty() {
                    // (the calendar itself)
                } else if i.status() == 404 {
                    did.came += gone(of, store, *cal, name);
                } else {
                    let tag: Short<120> = i.text(b"getetag");
                    let mut same = false;
                    let here = |r: &Rec<'_>| {
                        href_parts(r.text(tag::HREF)).is_some_and(|h| (h.0, h.1) == (*cal, name))
                    };
                    for r in store.all(of.item).filter(here) {
                        see(seen, r.id);
                        same |= r.text(tag::ETAG) == tag.get();
                    }
                    if !same && !Self::wanted(want, want_n, name) {
                        *more = true;
                    }
                }
            }
            At::Fetch | At::Look => {
                let href: Short<400> = i.text(b"href");
                let name = name_in(cal_url.get(), href.get());
                if name.is_empty() || !asked(&want[..*asked_n], name) {
                    return;
                }
                if i.status() == 404 {
                    did.came += gone(of, store, *cal, name);
                    return;
                }
                let tag: Short<120> = i.text(b"getetag");
                if let Some(n) = dav::text(i.raw(of.data), file)
                    && n > 0
                {
                    let e = Place {
                        cal: *cal,
                        name,
                        etag: tag.get(),
                        since: *now - BACK * 1440,
                    };
                    let k = match what {
                        What::Events => take(store, &e, &file[..n], send, did),
                        What::People(home, c) => {
                            take_card(store, &e, &file[..n], (home, c), send, did)
                        }
                    };
                    *round_came += k;
                    if *step == At::Look {
                        *file_n = n;
                        *etag = tag;
                    }
                }
            }
            _ => {}
        });
    }

    /// The answer is over; `whole`: nothing of it was lost on the way.
    #[inline(never)]
    pub fn end(&mut self, store: &mut Store<'_>, whole: bool) {
        self.answers.end();
        if matches!(self.at, At::Over(_)) {
            return;
        }
        let over = |n| At::Over(n);
        match self.status {
            _ if !whole => {
                self.at = over(Next2::Later);
                return;
            }
            401 => {
                self.at = over(Next2::SignIn);
                return;
            }
            0 | 429 | 500..=599 => {
                self.at = over(Next2::Later);
                return;
            }
            // (followed: the same step at the new address)
            301 | 302 | 307 | 308 => return,
            _ => {}
        }
        let good = self.status == 207;
        match self.asked {
            // (`body` moved on if the account said where its calendars are)
            At::Principal | At::Home if good && self.at != self.asked => {}
            At::List if good && self.listed > 0 => {
                self.unlisted(store);
                self.at = At::Pick;
            }
            At::Token if good => self.at = At::Query,
            At::Query if good => {
                if self.answers.left_out > 0 {
                    self.more = true;
                }
                if !self.more {
                    self.unseen(store);
                }
                self.at = At::Fetch;
            }
            At::Changes if good && self.answers.left_out == 0 => {
                self.token = self.answers.token;
                self.at = At::Fetch;
            }
            // The server forgot that token (29 days at Google): all of it.
            At::Changes => {
                (self.more, self.again) = (false, false);
                self.want_n = 0;
                self.at = At::Token;
            }
            At::Fetch if good => {
                self.did.too_long += self.answers.left_out;
                self.want.copy_within(self.asked_n..self.want_n, 0);
                self.want_n -= self.asked_n;
            }
            At::Look if good => self.looked(store),
            At::Look => {
                self.at = At::Push;
                self.pass(store, self.rec);
            }
            At::Put | At::Post => {
                self.at = At::Push;
                self.was_put(store);
            }
            At::Delete => {
                self.at = At::Push;
                self.was_deleted(store);
            }
            // Refused: this calendar is left for the next sync.
            At::Token | At::Query | At::Fetch => self.at = At::Pick,
            _ => self.at = over(Next2::Later),
        }
    }

    /// Calendars the server has no more: out, with their events.
    fn unlisted(&mut self, store: &mut Store<'_>) {
        while let Some(id) = {
            store
                .all(self.of.folder)
                .find(|c| self.ours(c) && !saw(&self.seen, c.id))
                .map(|c| c.id)
        } {
            while let Some(e) = {
                store
                    .all(self.of.item)
                    .find(|r| r.num(tag::CAL) == Some(id))
                    .map(|r| r.id)
            } {
                if out(store, e).is_err() {
                    return;
                }
                self.did.came += 1;
            }
            if store.forget(id).is_err() {
                return;
            }
        }
    }

    /// The calendar's events its server didn't name: gone there, unless
    /// changed here (then sent as new).
    fn unseen(&mut self, store: &mut Store<'_>) {
        while let Some((id, changed)) = {
            store
                .all(self.of.item)
                .find(|r| {
                    let h = r.text(tag::HREF);
                    !saw(&self.seen, r.id) && href_parts(h).is_some_and(|h| h.0 == self.cal)
                })
                .map(|r| (r.id, differ(&sums_of(&r), r.text(tag::BASE)) != 0))
        } {
            let did = if changed {
                store.change(id, &UNSENT).map(|_| ())
            } else {
                self.did.came += 1;
                out(store, id)
            };
            if did.is_err() {
                self.did.full = true;
                return;
            }
        }
    }

    /// Everything named was fetched: the calendar's token, or another
    /// round for what there was no room to note.
    fn fetched(&mut self, store: &mut Store<'_>) {
        if core::mem::take(&mut self.more) {
            if !self.whole {
                // More changes than could be noted: the whole calendar.
                self.at = At::Token;
                return;
            }
            // (a round that brought nothing would bring nothing again)
            if self.round_came > 0 && self.rounds < 40 {
                self.at = At::Query;
                return;
            }
        }
        if core::mem::take(&mut self.again) && self.rounds < 40 {
            self.rounds += 1;
            self.at = At::Changes;
            return;
        }
        // All of it was looked at: what went without a name and isn't there
        // goes again.
        while self.whole
            && let Some(id) = {
                store
                    .all(self.of.item)
                    .find(|r| nameless(r) && r.num(tag::CAL) == Some(self.cal))
                    .map(|r| r.id)
            }
        {
            if store.change(id, &UNSENT).is_err() {
                break;
            }
        }
        // With no room for some, the next sync looks at all of it again.
        let t = if self.did.full {
            Short::new()
        } else {
            self.token
        };
        let _ = store.change(self.cal, &[(tag::TOKEN, t.get())]);
        self.at = At::Push;
    }

    /// The next thing to send, asked; `None` when it is another step's.
    fn push(&mut self, store: &mut Store<'_>) -> Option<Next> {
        if self.read_only {
            self.at = At::Pick;
            return None;
        }
        // One put in a folder kept here alone is taken out there.
        while let Some(id) = {
            store
                .all(self.of.item)
                .find(|r| {
                    r.num(tag::CAL) != Some(self.cal)
                        && href_parts(r.text(tag::HREF)).is_some_and(|h| h.0 == self.cal)
                        && r.num(tag::CAL)
                            .and_then(|c| store.get(c))
                            .is_none_or(|c| c.text(tag::SOURCE).is_empty())
                })
                .map(|r| r.id)
        } {
            if leave(store, id).is_err() {
                self.did.full = true;
                break;
            }
        }
        // What was removed here first.
        let gone = store
            .all(Kind::Data)
            .filter(|r| r.id > self.pushed_gone && r.text(tag::NAME) == GONE)
            .filter(|r| href_parts(r.text(tag::HREF)).is_some_and(|h| h.0 == self.cal))
            .min_by_key(|r| r.id)
            .map(|r| r.id);
        if let Some(id) = gone {
            return self.push_gone(store, id);
        }
        let next = store
            .all(self.of.item)
            .filter(|r| {
                let h = r.text(tag::HREF);
                r.id > self.pushed
                    && r.num(tag::CAL) == Some(self.cal)
                    && !nameless(r)
                    && (h.is_empty()
                        || href_parts(h).is_none_or(|h| h.0 != self.cal)
                        || differ(&sums_of(r), r.text(tag::BASE)) != 0)
            })
            .min_by_key(|r| r.id)
            .map(|r| r.id);
        let Some(id) = next else {
            // One sent whose name wasn't said: looked for once.
            let look = core::mem::take(&mut self.nameless)
                && !core::mem::replace(&mut self.looked_for, true)
                && !self.token.is_empty();
            self.at = if look { At::Changes } else { At::Pick };
            return None;
        };
        self.rec = id;
        let r = store.get(id)?;
        let h: Short<260> = {
            let mut s = Short::new();
            s.push(r.text(tag::HREF));
            s
        };
        let Some((cal, name, _)) = href_parts(h.get()) else {
            return self.push_new(store, id);
        };
        let twin = store
            .all(self.of.item)
            .any(|o| o.id < id && o.text(tag::HREF) == h.get());
        if cal != self.cal || twin {
            // Moved from another calendar: taken out there, new here. Or a
            // copy an app made with every field: an event of its own.
            if !twin {
                let etag: Short<120> = {
                    let mut s = Short::new();
                    s.push(r.text(tag::ETAG));
                    s
                };
                let was = [
                    (tag::NAME, GONE),
                    (tag::HREF, h.get()),
                    (tag::ETAG, etag.get()),
                ];
                if store.put(Kind::Data, None, &was).is_err() {
                    self.did.full = true;
                    self.pushed = id;
                    return None;
                }
                // (that calendar's turn may be over: it goes next time)
            }
            let [a, b, c] = UNSENT;
            let own = [a, b, c, (tag::UID, &[][..])];
            // (a copy gets a name of its own too)
            let as_new = if twin { &own[..] } else { &UNSENT[..] };
            if store.change(id, as_new).is_err() {
                self.did.full = true;
                self.pushed = id;
            }
            return None;
        }
        // Its server's file as it is now, then changed.
        self.look(name);
        None
    }

    fn look(&mut self, name: &[u8]) {
        self.want_n = 0;
        self.file_n = 0;
        Self::wanted(self.want, &mut self.want_n, name);
        self.at = At::Look;
    }

    /// An event the server hasn't: sent under a name of its own.
    fn push_new(&mut self, store: &mut Store<'_>, id: u32) -> Option<Next> {
        let r = store.get(id)?;
        // Its name and what is sent are kept before it goes: an answer that
        // never comes can't make a second one of it (`merge` knows it).
        let base = sums_of(&r);
        if r.text(tag::BASE) != base && store.change(id, &[(tag::BASE, &base)]).is_err() {
            self.did.full = true;
            self.pushed = id;
            return None;
        }
        if store.get(id)?.text(tag::UID).is_empty() {
            let mut uid: Short<40> = Short::new();
            for k in (0..16).rev() {
                let d = (self.seed >> (4 * k) & 15) as u8;
                uid.push(&[if d < 10 { b'0' + d } else { b'a' + d - 10 }]);
            }
            uid.push(b"-");
            for k in (0..8).rev() {
                let d = (id >> (4 * k) & 15) as u8;
                uid.push(&[if d < 10 { b'0' + d } else { b'a' + d - 10 }]);
            }
            if store.change(id, &[(tag::UID, uid.get())]).is_err() {
                self.did.full = true;
                self.pushed = id;
                return None;
            }
        }
        let r = store.get(id)?;
        self.sent = sums_of(&r);
        let mut n = 0;
        let mut fits = true;
        {
            let send = &mut *self.send;
            let mut put = |s: &[u8]| match send.get_mut(n..n + s.len()) {
                Some(b) => {
                    b.copy_from_slice(s);
                    n += s.len();
                }
                None => fits = false,
            };
            match &mut self.what {
                What::Events => {
                    let o = out_of(&r, r.text(tag::LEFT_OUT));
                    ics::head(&[o.zone], &mut put);
                    ics::event(&o, self.now, &mut put);
                    ics::tail(&mut put);
                }
                What::People(_, c) => {
                    vcard::read_into(&r, &mut c.ours);
                    vcard::write(&c.ours, None, vcard::Version::V3, &mut put);
                }
            }
        }
        self.send_n = n;
        if !fits {
            self.pushed = id;
            return None;
        }
        if self.of.item == Kind::Contact && names_itself(self.cal_url.get()) {
            self.want_n = 0;
            self.at = At::Post;
            let Next::Ask(mut a) = self.ask("POST", self.cal_url, None, &[]) else {
                return None;
            };
            a.kind = self.of.mime;
            return Some(Next::Ask(a));
        }
        let name = name_for(r.text(tag::UID), self.of.ext);
        Some(self.ask_put(name.get(), &[], true))
    }

    fn ask_put(&mut self, name: &[u8], etag: &[u8], new: bool) -> Next {
        let url = inside(&self.cal_url, name);
        // The name, for the answer.
        self.want_n = 0;
        Self::wanted(self.want, &mut self.want_n, name);
        self.at = At::Put;
        let Next::Ask(mut a) = self.ask("PUT", url, None, &[]) else {
            return Next::Later;
        };
        a.if_match.push(etag);
        a.if_none = new;
        a.kind = self.of.mime;
        Next::Ask(a)
    }

    /// The record's file is here and merged: what is still changed goes
    /// into it.
    fn looked(&mut self, store: &mut Store<'_>) {
        self.at = At::Push;
        let id = self.rec;
        let Some(r) = store.get(id) else { return };
        let Some((_, _, instance)) = href_parts(r.text(tag::HREF)) else {
            // Gone there meanwhile, and changed here: it goes as new.
            return;
        };
        if self.file_n == 0 {
            if r.kind == Kind::Data {
                let _ = store.forget(id);
            } else {
                self.pass(store, id);
            }
            return;
        }
        let file = &self.file[..self.file_n];
        let send = &mut *self.send;
        let (mut n, mut fits) = (0, true);
        let mut put = |s: &[u8]| match send.get_mut(n..n + s.len()) {
            Some(b) => {
                b.copy_from_slice(s);
                n += s.len();
            }
            None => fits = false,
        };
        let found = if r.kind == Kind::Data {
            self.sent = [0; 20];
            icspatch::patch(file, instance, Change::Drop, self.now, &mut put)
        } else {
            self.sent = sums_of(&r);
            let parts = differ(&self.sent, r.text(tag::BASE));
            if parts == 0 {
                // The merge left nothing to send.
                return;
            }
            match &mut self.what {
                What::Events => {
                    // The days its moved occurrences stand on are theirs, not left
                    // out.
                    let mut left = LeftOut::new();
                    let theirs = instead(file, r.text(tag::ZONE));
                    for d in crate::left_out::days(r.text(tag::LEFT_OUT)) {
                        if parts & part::WHEN == 0 || !theirs.days().any(|t| t == d) {
                            left.leave_out(d);
                        }
                    }
                    let o = out_of(&r, left.bytes());
                    icspatch::patch(file, instance, Change::Parts(parts, &o), self.now, &mut put)
                }
                What::People(home, c) => {
                    vcard::read_into(&r, &mut c.ours);
                    if vcard::each(file, &mut c.theirs, |_| false) == 0 {
                        self.pass(store, id);
                        return;
                    }
                    vcard::patch::patch(file, &c.theirs, &c.ours, parts, home, &mut put)
                }
            }
        };
        if found && fits {
            self.send_n = n;
            self.at = At::Put;
        } else {
            self.pass(store, id);
        }
    }

    /// The file made by [`Self::looked`] sent, when there is one.
    fn put_waiting(&mut self) -> Next {
        let mut name: Short<255> = Short::new();
        name.push(&self.want[1..1 + usize::from(self.want[0])]);
        let etag = self.etag;
        self.ask_put(name.get(), etag.get(), false)
    }

    /// The server's word on a file sent.
    fn was_put(&mut self, store: &mut Store<'_>) {
        let id = self.rec;
        let mut name: Short<255> = Short::new();
        if self.want_n > 0 {
            name.push(&self.want[1..1 + usize::from(self.want[0])]);
        }
        let etag = self.etag;
        if name.is_empty() {
            // A contact its server named and didn't say how.
            if matches!(self.status, 200..=299) {
                self.did.went += 1;
                let sent = self.sent;
                let _ = store.change(id, &[(tag::ETAG, NAMELESS), (tag::BASE, &sent)]);
                self.nameless = true;
            }
            self.pushed = id;
            return;
        }
        let Some(r) = store.get(id) else {
            // Removed here while it went: what is there now goes too,
            // whatever its version.
            if matches!(self.status, 200..=299) {
                let h = href_of(self.cal, name.get(), &[]);
                let stands = store
                    .all(Kind::Data)
                    .find(|r| r.text(tag::HREF) == h.get())
                    .map(|r| r.id);
                let _ = match stands {
                    Some(g) => store.change(g, &[(tag::ETAG, &[])]),
                    None => store.put(Kind::Data, None, &[(tag::NAME, GONE), (tag::HREF, h.get())]),
                };
            }
            return;
        };
        if r.kind == Kind::Data {
            // An occurrence taken out of its repeat.
            if matches!(self.status, 200..=299 | 403 | 404 | 410) {
                self.did.went += u32::from(self.status < 300);
                let _ = store.forget(id);
            } else {
                self.once_more(store, id);
            }
            return;
        }
        let new = r.text(tag::HREF).is_empty();
        let mut h: Short<260> = Short::new();
        if new {
            h = href_of(self.cal, name.get(), &[]);
        } else {
            h.push(r.text(tag::HREF));
        }
        match self.status {
            200..=299 => {
                self.did.went += 1;
                self.tries = 0;
                let sent = self.sent;
                // (its version is unknown when the server didn't say: the
                // next sync fetches it once)
                self.settle(store, name.get(), etag.get());
                let _ = store.change(
                    id,
                    &[
                        (tag::HREF, h.get()),
                        (tag::ETAG, etag.get()),
                        (tag::BASE, &sent),
                    ],
                );
                self.pushed = id;
            }
            // It is there already (the answer to the last try was lost):
            // the same event, looked at again.
            412 if new => {
                let _ = store.change(id, &[(tag::HREF, h.get())]);
                self.once_more(store, id);
            }
            // Changed there since: merged and tried again.
            409 | 412 => self.once_more(store, id),
            404 | 410 if !new => {
                let _ = store.change(id, &UNSENT);
                self.once_more(store, id);
            }
            // Not ours to change (an invitation, a full calendar): the
            // server's own comes back.
            403 if !new => {
                let base = sums_of(&r);
                let _ = store.change(id, &[(tag::ETAG, &[]), (tag::BASE, &base)]);
                self.pushed = id;
                self.look(name.get());
            }
            _ => self.pushed = id,
        }
    }

    /// The other records of one file (a repeat's moved occurrences) are of
    /// its new version too.
    fn settle(&mut self, store: &mut Store<'_>, name: &[u8], etag: &[u8]) {
        let mut after = 0;
        while let Some(id) = {
            store
                .all(self.of.item)
                .filter(|r| {
                    r.id > after
                        && href_parts(r.text(tag::HREF))
                            .is_some_and(|h| (h.0, h.1) == (self.cal, name))
                })
                .map(|r| r.id)
                .min()
        } {
            let _ = store.change(id, &[(tag::ETAG, etag)]);
            after = id;
        }
    }

    /// The record is tried again now, a few times at most.
    fn once_more(&mut self, store: &Store<'_>, id: u32) {
        self.tries += 1;
        if self.tries >= TRIES {
            self.pass(store, id);
        }
    }

    /// The record is left to the next sync.
    fn pass(&mut self, store: &Store<'_>, id: u32) {
        self.tries = 0;
        if store.get(id).is_some_and(|r| r.kind == Kind::Data) {
            self.pushed_gone = self.pushed_gone.max(id);
        } else {
            self.pushed = self.pushed.max(id);
        }
    }

    fn push_gone(&mut self, store: &mut Store<'_>, id: u32) -> Option<Next> {
        self.rec = id;
        let r = store.get(id)?;
        let mut h: Short<260> = Short::new();
        h.push(r.text(tag::HREF));
        let mut etag: Short<120> = Short::new();
        etag.push(r.text(tag::ETAG));
        let (_, name, instance) = href_parts(h.get())?;
        if !instance.is_empty() {
            self.look(name);
            return None;
        }
        let url = inside(&self.cal_url, name);
        self.send_n = 0;
        self.at = At::Delete;
        let Next::Ask(mut a) = self.ask("DELETE", url, None, &[]) else {
            return None;
        };
        a.if_match = etag;
        Some(Next::Ask(a))
    }

    fn was_deleted(&mut self, store: &mut Store<'_>) {
        // Changed there after it was removed here (412): the change wins,
        // and comes back as the calendar's token is taken from the start.
        if self.status == 412 {
            let _ = store.change(self.cal, &[(tag::TOKEN, &[])]);
        }
        if matches!(self.status, 200..=299 | 403 | 404 | 410 | 412) {
            self.did.went += u32::from(self.status < 300);
            let _ = store.forget(self.rec);
        } else {
            self.pass(store, self.rec);
        }
    }
}

/// A record's place on a server emptied: it goes there as new.
pub(crate) const UNSENT: [(u8, &[u8]); 3] = [(tag::HREF, &[]), (tag::ETAG, &[]), (tag::BASE, &[])];

pub(crate) fn see(seen: &mut [u8; 1024], id: u32) {
    let k = id as usize % 8192;
    seen[k / 8] |= 1 << (k % 8);
}

pub(crate) fn saw(seen: &[u8; 1024], id: u32) -> bool {
    let k = id as usize % 8192;
    seen[k / 8] & 1 << (k % 8) != 0
}

/// An item's name in its address: what follows the folder's own (empty:
/// the folder itself, or a folder in it). The two may be spelled apart
/// (`@` and `%40`), so it is the count of their parts that tells.
fn name_in<'h>(folder: &[u8], href: &'h [u8]) -> &'h [u8] {
    let path = |u: &[u8]| {
        let u = u.strip_prefix(b"https://").unwrap_or(u);
        let from = u.iter().position(|&c| c == b'/').unwrap_or(u.len());
        let u = &u[from..];
        let u = u.strip_suffix(b"/").unwrap_or(u);
        u.iter().filter(|&&c| c == b'/').count()
    };
    if href.ends_with(b"/") || path(href) != path(folder) + 1 {
        return &[];
    }
    href.rsplit(|&c| c == b'/').next().unwrap_or(&[])
}

/// The address of `name` in the folder `url`.
fn inside(url: &Short<400>, name: &[u8]) -> Short<400> {
    let mut u = *url;
    if !u.get().ends_with(b"/") {
        u.push(b"/");
    }
    u.push(name);
    u
}

/// Whether `c` is a folder of a sort (an address book is a named record).
fn is_folder(of: &Sort, c: &Rec<'_>) -> bool {
    of.folder == Kind::Calendar || c.text(tag::NAME) == BOOK
}

fn nameless(r: &Rec<'_>) -> bool {
    r.text(tag::HREF).is_empty() && r.text(tag::ETAG) == NAMELESS
}

/// A record out here alone, a contact's picture with it.
fn out(store: &mut Store<'_>, id: u32) -> Result<(), Error> {
    if store.get(id).is_some_and(|r| r.kind == Kind::Contact) {
        while let Some(page) = {
            store
                .all(Kind::Ink)
                .find(|p| p.num(tag::PARENT) == Some(id))
                .map(|p| p.id)
        } {
            store.forget(page)?;
        }
    }
    store.forget(id)
}

/// Whether `name` is among the names asked for.
fn asked(mut names: &[u8], name: &[u8]) -> bool {
    while let [l, rest @ ..] = names {
        let l = usize::from(*l).min(rest.len());
        if &rest[..l] == name {
            return true;
        }
        names = &rest[l..];
    }
    false
}

/// An event's name on the server from its UID: the plain characters of it.
fn name_for(uid: &[u8], ext: &[u8]) -> Short<120> {
    let mut n = Short::new();
    for &c in uid.iter().take(100) {
        let ok = c.is_ascii_alphanumeric() || b"-_.".contains(&c);
        n.push(&[if ok { c } else { b'-' }]);
    }
    n.push(ext);
    n
}

/// A record as an event to write.
fn out_of<'a>(r: &Rec<'a>, left_out: &'a [u8]) -> Out<'a> {
    let start = r.num(tag::START).unwrap_or(0);
    Out {
        id: r.id,
        title: r.text(tag::TITLE),
        place: r.text(tag::PLACE),
        note: r.text(tag::NOTE),
        start,
        minutes: r.num(tag::MINUTES).unwrap_or(60),
        all_day: r.num(tag::ALL_DAY).is_some_and(|v| v != 0),
        rule: r
            .num(tag::REPEAT)
            .and_then(|v| Rule::unpack(v, date::day_of(start))),
        zone: r.text(tag::ZONE),
        alarm: r.num(tag::REMIND),
        uid: r.text(tag::UID),
        categories: r.text(tag::CATEGORIES),
        private: r.num(tag::PRIVATE).is_some(),
        busy: r.num(tag::BUSY).map(|b| b as u8),
        keep: r.text(tag::KEEP),
        left_out,
    }
}

/// A calendar or address book in the server's list: its record here, made if it is new.
fn a_folder(
    of: &Sort,
    i: &Item<'_>,
    from: &[u8],
    account: &[u8],
    store: &mut Store<'_>,
) -> Option<u32> {
    if !i.has(b"resourcetype", of.kind) {
        return None;
    }
    // One of tasks alone (iCloud's reminders) is no calendar.
    let comps = i.raw(b"supported-calendar-component-set");
    if !comps.is_empty() && !comps.windows(6).any(|w| w == b"VEVENT") {
        return None;
    }
    let href: Short<400> = i.text(b"href");
    let url = joined(from, href.get());
    if url.is_empty() {
        return None;
    }
    let mut source: Short<420> = Short::new();
    source.push(account);
    source.push(url.get());
    let privs = b"current-user-privilege-set";
    let read_only = !i.raw(privs).is_empty()
        && ![&b"write"[..], b"write-content", b"all"]
            .iter()
            .any(|p| i.has(privs, p));
    let one = 1u32.to_le_bytes();
    let ro: &[u8] = if read_only { &one } else { &[] };
    let known = store
        .all(of.folder)
        .filter(|c| is_folder(of, c))
        .find(|c| c.text(tag::SOURCE) == source.get())
        .map(|c| (c.id, c.num(tag::READ_ONLY).is_some()));
    if let Some((id, was)) = known {
        // (its name and color are the user's here)
        if was != read_only {
            let _ = store.change(id, &[(tag::READ_ONLY, ro)]);
        }
        return Some(id);
    }
    let mut name: Short<40> = i.text(b"displayname");
    if name.is_empty() {
        name.push(if of.folder == Kind::Calendar {
            b"Calendar"
        } else {
            b"Contacts"
        });
    }
    if of.folder != Kind::Calendar {
        let book = [
            (tag::NAME, BOOK),
            (tag::TITLE, name.get()),
            (tag::SOURCE, source.get()),
            (tag::READ_ONLY, ro),
        ];
        return store.put(of.folder, None, &book).ok();
    }
    // The first color no calendar has yet.
    let used = store
        .all(Kind::Calendar)
        .fold(0u8, |m, r| m | 1 << (r.num(tag::COLOUR).unwrap_or(0) % 8));
    let color = (0..8u32)
        .find(|&k| used & (1 << k) == 0)
        .unwrap_or(5)
        .to_le_bytes();
    store
        .put(
            Kind::Calendar,
            None,
            &[
                (tag::NAME, name.get()),
                (tag::COLOUR, &color),
                (tag::SOURCE, source.get()),
                (tag::READ_ONLY, ro),
            ],
        )
        .ok()
}

/// The item `name` is gone from the server: out here, unless it was
/// changed here (then it goes there as new). How many records changed.
fn gone(of: &Sort, store: &mut Store<'_>, cal: u32, name: &[u8]) -> u32 {
    let mut n = 0;
    while let Some((id, changed)) = {
        store
            .all(of.item)
            .find(|r| href_parts(r.text(tag::HREF)).is_some_and(|h| (h.0, h.1) == (cal, name)))
            .map(|r| (r.id, differ(&sums_of(&r), r.text(tag::BASE)) != 0))
    } {
        let did = if changed {
            store.change(id, &UNSENT).map(|_| ())
        } else {
            out(store, id)
        };
        if did.is_err() {
            break;
        }
        n += 1;
    }
    n
}

/// Where a file came from.
struct Place<'a> {
    cal: u32,
    name: &'a [u8],
    etag: &'a [u8],
    /// Events over before this (minutes UTC) aren't kept.
    since: i64,
}

/// The days of a repeat (in `zone`) its file's other events stand on.
fn instead(file: &[u8], zone: &[u8]) -> LeftOut {
    let mut days = LeftOut::new();
    let rule = zone::find(zone).map(zone::Zone::rule);
    ics::ics_each(file, |e| {
        if !e.instance.is_empty() {
            let mut t = i64::from(e.instead_of);
            // (named in UTC: its day in the repeat's own zone)
            if e.instance.get().ends_with(b"Z")
                && let Some(r) = &rule
            {
                t = zone::UTC.to(t, r);
            }
            days.leave_out(t.div_euclid(1440) as i32);
        }
        true
    });
    days
}

/// A server's file taken in: its event, and each occurrence it moved as an
/// event of its own (its day left out of the repeat). How many records
/// changed. `room` holds a record while both copies are kept.
#[inline(never)]
fn take(store: &mut Store<'_>, at: &Place<'_>, file: &[u8], room: &mut [u8], did: &mut Did) -> u32 {
    let mut zone: Short<40> = Short::new();
    ics::ics_each(file, |e| {
        if e.instance.is_empty() {
            zone = e.zone;
        }
        e.instance.is_empty()
    });
    let days = instead(file, zone.get());
    let mut n = 0;
    let mut met = [0u32; 64];
    let mut met_n = 0;
    let mut kept_all = true;
    ics::ics_each(file, |e| {
        let day = |m: u32| i64::from(m);
        let over = e.rule.is_none() && day(e.start) + day(e.minutes) < at.since;
        // Called off: no event (an occurrence's day is left out already).
        if over || e.cancelled {
            return true;
        }
        let href = href_of(at.cal, at.name, e.instance.get());
        let mut left = e.left_out;
        if e.instance.is_empty() {
            for d in days.days() {
                left.leave_out(d);
            }
        }
        let f = Fields::of(e, at.cal);
        let mut list = f.list();
        for l in &mut list {
            match l.0 {
                tag::LEFT_OUT => l.1 = left.bytes(),
                // The server's file keeps those.
                tag::KEEP => l.1 = &[],
                _ => {}
            }
        }
        // (an occurrence has its repeat's UID)
        let uid = if e.instance.is_empty() {
            e.uid.get()
        } else {
            &[]
        };
        match merge(&EVENTS, store, at, href.get(), &list, uid, room, did) {
            Ok((id, changed)) => {
                n += u32::from(changed);
                if let Some(m) = met.get_mut(met_n) {
                    *m = id;
                    met_n += 1;
                }
            }
            Err(_) => kept_all = false,
        }
        true
    });
    // What the file has no more (an occurrence put back in its repeat).
    while kept_all
        && met_n < met.len()
        && let Some(id) = {
            store
                .all(Kind::Appointment)
                .find(|r| {
                    !met[..met_n].contains(&r.id)
                        && href_parts(r.text(tag::HREF))
                            .is_some_and(|h| (h.0, h.1) == (at.cal, at.name))
                })
                .map(|r| r.id)
        }
    {
        if store.forget(id).is_err() {
            break;
        }
        n += 1;
    }
    did.full |= !kept_all;
    did.came += n;
    n
}

/// A server's card taken in: how many records changed.
#[inline(never)]
fn take_card(
    store: &mut Store<'_>,
    at: &Place<'_>,
    file: &[u8],
    (home, c): (&Plan, &mut Cards),
    room: &mut [u8],
    did: &mut Did,
) -> u32 {
    if vcard::each(file, &mut c.theirs, |_| false) == 0 {
        return 0;
    }
    // (the server's file keeps what isn't shown)
    c.theirs.keep.clear();
    c.fields.fill(&c.theirs, home);
    let cal = at.cal.to_le_bytes();
    let href = href_of(at.cal, at.name, &[]);
    let mut list = [(0u8, &[][..]); vcard::FIELDS + 1];
    list[..vcard::FIELDS].copy_from_slice(&c.fields.fields(&c.theirs));
    list[vcard::FIELDS] = (tag::CAL, &cal);
    let uid = c.theirs.uid.get();
    match merge(&PEOPLE, store, at, href.get(), &list, uid, room, did) {
        Ok((_, changed)) => {
            did.came += u32::from(changed);
            u32::from(changed)
        }
        Err(_) => {
            did.full = true;
            0
        }
    }
}

/// The record `id` stays here and goes from its server: its place there
/// is kept to be taken out.
pub(crate) fn leave(store: &mut Store<'_>, id: u32) -> Result<(), Error> {
    let r = store.get(id).ok_or(Error::NotFound)?;
    let (mut h, mut e): (Short<260>, Short<120>) = (Short::new(), Short::new());
    h.push(r.text(tag::HREF));
    e.push(r.text(tag::ETAG));
    let was = [
        (tag::NAME, GONE),
        (tag::HREF, h.get()),
        (tag::ETAG, e.get()),
    ];
    store.put(Kind::Data, None, &was)?;
    store.change(id, &UNSENT).map(|_| ())
}

/// Another record of all `id` has but its place on a server.
pub(crate) fn copy_of(store: &mut Store<'_>, id: u32, room: &mut [u8]) -> Result<u32, Error> {
    let r = store.get(id).ok_or(Error::NotFound)?;
    let mut k = 0;
    for (t, v) in r.fields() {
        if [tag::HREF, tag::ETAG, tag::BASE, tag::UID].contains(&t) {
            continue;
        }
        let b = room.get_mut(k..k + 3 + v.len()).ok_or(Error::TooLong)?;
        b[0] = t;
        b[1..3].copy_from_slice(&(v.len() as u16).to_le_bytes());
        b[3..].copy_from_slice(v);
        k += 3 + v.len();
    }
    let mut copy = [(0u8, &[][..]); crate::store::FIELDS_MAX];
    let (mut n, mut b) = (0, &room[..k]);
    while let [t, l0, l1, rest @ ..] = b {
        let (v, after) = rest.split_at(usize::from(u16::from_le_bytes([*l0, *l1])));
        copy[n] = (*t, v);
        n += 1;
        b = after;
    }
    let kind = r.kind;
    store.put(kind, None, &copy[..n])
}

/// One item of a server's file into its record: the parts changed there
/// taken, those changed here kept; the same part changed on both sides
/// makes the one here a record of its own. The record, and whether it
/// changed. `fields` is all it has; `uid` its own (empty: none, or it
/// isn't alone in having it).
#[allow(clippy::too_many_arguments)]
fn merge(
    of: &Sort,
    store: &mut Store<'_>,
    at: &Place<'_>,
    href: &[u8],
    fields: &[(u8, &[u8])],
    uid: &[u8],
    room: &mut [u8],
    did: &mut Did,
) -> Result<(u32, bool), Error> {
    let theirs = sums(of.parts, fields.iter().copied());
    let mut list = [(0u8, &[][..]); crate::store::FIELDS_MAX];
    let mut n = fields.len();
    list[..n].copy_from_slice(fields);
    for f in [
        (tag::HREF, href),
        (tag::ETAG, at.etag),
        (tag::BASE, &theirs[..]),
    ] {
        list[n] = f;
        n += 1;
    }
    let known = store
        .all(of.item)
        .filter(|r| r.text(tag::HREF) == href)
        .min_by_key(|r| r.id)
        .or_else(|| {
            // One of ours sent before, its answer lost: the same event.
            store.all(of.item).find(|r| {
                r.text(tag::HREF).is_empty()
                    && r.num(tag::CAL) == Some(at.cal)
                    && (!uid.is_empty() && r.text(tag::UID) == uid
                        // A contact's server may give it a UID of its own:
                        // then the name and numbers sent tell.
                        || of.item == Kind::Contact
                            && r.text(tag::BASE).len() == 20
                            && differ(&theirs, r.text(tag::BASE)) & SAME_CARD == 0)
            })
        });
    let Some(r) = known else {
        // One removed here and not yet there stays removed (asked by its
        // version: changed there since, it comes back).
        let moved = href_parts(href).is_some_and(|h| !h.2.is_empty());
        let removed = store.all(Kind::Data).any(|g| {
            let v = g.text(tag::ETAG);
            g.text(tag::HREF) == href && (v == at.etag || v.is_empty() || moved)
        });
        if removed {
            return Ok((0, false));
        }
        return Ok((store.put(of.item, None, &list[..n])?, true));
    };
    let id = r.id;
    let mine = sums_of(&r);
    let base = r.text(tag::BASE);
    let here = differ(&mine, base);
    let there = differ(&theirs, base);
    let apart = differ(&mine, &theirs);
    if r.text(tag::ETAG) == at.etag && there == 0 {
        return Ok((id, false));
    }
    if of.item == Kind::Contact && there & !here & vcard::patch::part::ADDRESS != 0 {
        // (the map's place was the old address's)
        list[n] = (tag::GEO, &[]);
        n += 1;
    }
    if here & there & apart != 0 {
        // Both changed the same part: the one here goes on its own.
        copy_of(store, id, room)?;
        did.both += 1;
    } else if here != 0 {
        // The parts changed here stay as they are, and still differ from
        // what the server has: they go there next.
        let mut k = 0;
        for i in 0..n {
            let p = of.parts.iter().find(|p| p.0 == list[i].0);
            if p.is_none_or(|p| here & 1 << p.1 == 0) {
                list[k] = list[i];
                k += 1;
            }
        }
        store.change(id, &list[..k])?;
        return Ok((id, there != 0));
    }
    store.change(id, &list[..n])?;
    Ok((id, there != 0))
}

#[cfg(test)]
#[path = "davsync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "davsync_people_tests.rs"]
mod people_tests;
