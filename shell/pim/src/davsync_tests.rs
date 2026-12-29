//! The sync against a calendar server of the test's own (the parts of
//! RFC 4791 and 6578 Google says it has), cut off anywhere.

use super::*;
use crate::store::MEMORY;
use std::collections::BTreeMap;
use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

const HOME: &str = "/dav/ada%40example.com/";

struct Server {
    /// Each event's version and file, by calendar and name.
    events: BTreeMap<(String, String), (u32, String)>,
    cals: Vec<(String, bool)>,
    /// Every change: the event's name.
    log: Vec<(String, String)>,
    n: u32,
    /// Tokens before this are forgotten.
    oldest: usize,
    /// Changes named in one answer at most.
    page: usize,
    /// Leaves the version out of a PUT's answer.
    quiet: bool,
    asks: u32,
    sent: usize,
}

impl Server {
    fn new() -> Self {
        Self {
            events: BTreeMap::new(),
            cals: vec![("work".into(), false)],
            log: vec![],
            n: 0,
            oldest: 0,
            page: 1000,
            quiet: false,
            asks: 0,
            sent: 0,
        }
    }

    fn put(&mut self, cal: &str, name: &str, ics: &str) {
        self.n += 1;
        let k = (cal.to_string(), name.to_string());
        self.events.insert(k.clone(), (self.n, ics.into()));
        self.log.push(k);
    }

    fn delete(&mut self, cal: &str, name: &str) {
        let k = (cal.to_string(), name.to_string());
        self.events.remove(&k).unwrap();
        self.log.push(k);
    }

    fn answer(&mut self, a: &Ask, body: &str) -> (u16, String, String, String) {
        self.asks += 1;
        let s = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
        let url = s(a.url.get());
        let no = String::new;
        let page = |items: &str| {
            let x = format!(
                "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">{items}</D:multistatus>"
            );
            (207, String::new(), String::new(), x)
        };
        let item = |href: &str, props: &str| {
            format!(
                "<D:response><D:href>{href}</D:href><D:propstat><D:status>HTTP/1.1 200 OK</D:status><D:prop>{props}</D:prop></D:propstat></D:response>\n"
            )
        };
        let gone = |href: &str| {
            format!(
                "<D:response><D:href>{href}</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>"
            )
        };
        let Some(path) = url.strip_prefix("cal.example/") else {
            return match url.as_str() {
                "start.example/.well-known/caldav" => {
                    (301, no(), "https://start.example/me".into(), no())
                }
                "start.example/me" => page(&item(
                    "/me",
                    "<D:current-user-principal><D:href>/who/ada/</D:href></D:current-user-principal>",
                )),
                "start.example/who/ada/" => page(&item(
                    "/who/ada/",
                    &format!(
                        "<C:calendar-home-set><D:href>https://cal.example{HOME}</D:href></C:calendar-home-set>"
                    ),
                )),
                _ => (404, no(), no(), no()),
            };
        };
        let path = format!("/{path}");
        let rest = path.strip_prefix(HOME).unwrap();
        if rest.is_empty() {
            assert_eq!((a.method, a.depth), ("PROPFIND", Some(1)));
            let mut x = item(HOME, "<D:resourcetype><D:collection/></D:resourcetype>");
            x += &item(
                &format!("{HOME}todo/"),
                "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><C:supported-calendar-component-set><C:comp name=\"VTODO\"/></C:supported-calendar-component-set>",
            );
            for (c, ro) in &self.cals {
                let w = if *ro { "read" } else { "write" };
                x += &item(
                    &format!("{HOME}{c}/"),
                    &format!(
                        "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>My {c} &amp; co</D:displayname><D:current-user-privilege-set><D:privilege><D:{w}/></D:privilege></D:current-user-privilege-set>"
                    ),
                );
            }
            return page(&x);
        }
        let (cal, name) = rest.split_once('/').unwrap();
        if !self.cals.iter().any(|c| c.0 == cal) {
            return (404, no(), no(), no());
        }
        let k = (cal.to_string(), name.to_string());
        let href = |k: &(String, String)| format!("{HOME}{}/{}", k.0, k.1);
        let etag = |v: u32| format!("&quot;v{v}&quot;");
        let token = |n: usize| format!("<D:sync-token>https://t/{n}?a=1&amp;b</D:sync-token>");
        match a.method {
            "PROPFIND" => page(&item(&path, &token(self.log.len()))),
            "REPORT" if body.contains("calendar-query") => {
                assert!(body.contains("time-range start=\"20"), "{body}");
                let mut x = String::new();
                for (k, v) in self.events.iter().filter(|(k, _)| k.0 == cal) {
                    x += &item(&href(k), &format!("<D:getetag>{}</D:getetag>", etag(v.0)));
                }
                page(&x)
            }
            "REPORT" if body.contains("sync-collection") => {
                let from = body
                    .split("https://t/")
                    .nth(1)
                    .and_then(|t| t.split("?a=1&amp;b<").next())
                    .and_then(|t| t.parse::<usize>().ok());
                let Some(from) = from.filter(|f| *f >= self.oldest) else {
                    return (
                        403,
                        no(),
                        no(),
                        "<D:error><D:valid-sync-token/></D:error>".into(),
                    );
                };
                let to = self.log.len().min(from + self.page);
                let mut named: Vec<_> = self.log[from..to].iter().filter(|k| k.0 == cal).collect();
                named.sort();
                named.dedup();
                let mut x = String::new();
                for k in named {
                    x += &match self.events.get(k) {
                        Some(v) => item(&href(k), &format!("<D:getetag>{}</D:getetag>", etag(v.0))),
                        None => gone(&href(k)),
                    };
                }
                if to < self.log.len() {
                    x += &format!(
                        "<D:response><D:href>{path}</D:href><D:status>HTTP/1.1 507 Insufficient Storage</D:status></D:response>"
                    );
                }
                page(&(x + &token(to)))
            }
            "REPORT" => {
                let mut x = String::new();
                for h in body.split("<href>").skip(1) {
                    let h = h.split('<').next().unwrap();
                    let n = h.strip_prefix(&format!("{HOME}{cal}/")).unwrap();
                    x += &match self.events.get(&(cal.to_string(), n.to_string())) {
                        Some((v, ics)) => {
                            self.sent += ics.len();
                            let t = ics.replace('&', "&amp;").replace('<', "&lt;");
                            item(
                                h,
                                &format!(
                                    "<D:getetag>{}</D:getetag><C:calendar-data>{t}</C:calendar-data>",
                                    etag(*v)
                                ),
                            )
                        }
                        None => gone(h),
                    };
                }
                page(&x)
            }
            "PUT" | "DELETE" => {
                if self.cals.iter().any(|c| c.0 == cal && c.1) {
                    return (403, no(), no(), no());
                }
                let now = self.events.get(&k).map(|v| format!("\"v{}\"", v.0));
                let want = s(a.if_match.get());
                if a.if_none && now.is_some()
                    || !want.is_empty() && now.as_ref().is_some_and(|n| *n != want)
                {
                    return (412, no(), no(), no());
                }
                if now.is_none() && (a.method == "DELETE" || !want.is_empty()) {
                    return (404, no(), no(), no());
                }
                if a.method == "DELETE" {
                    self.delete(cal, name);
                    return (204, no(), no(), no());
                }
                self.put(cal, name, body);
                let v = if self.quiet {
                    no()
                } else {
                    format!("\"v{}\"", self.n)
                };
                (201, v, no(), no())
            }
            m => panic!("{m}"),
        }
    }
}

/// Now: 25 December 2026, noon UTC.
const NOW: i64 = 20_812 * 1440 + 720;

struct Bench {
    s: Server,
    st: Store<'static>,
    room: Vec<u8>,
    seed: u64,
}

impl Bench {
    fn new() -> Self {
        let mut st = Store::new(vec![0; MEMORY].leak());
        st.load_start(None);
        Self {
            s: Server::new(),
            st,
            room: vec![0; ROOM],
            seed: 0xABCD_0123_4567_89EF,
        }
    }

    fn store<T>(&mut self, f: impl FnOnce(&mut Store<'_>) -> T) -> T {
        f(&mut self.st)
    }

    /// A sync, its answers cut to `piece` bytes; `lost` says which answer
    /// never comes (after the server did as asked).
    fn sync(&mut self, piece: usize, lost: Option<u32>) -> (Next, Did) {
        self.sync_with(piece, lost, &mut |_, _| {})
    }

    fn sync_with(
        &mut self,
        piece: usize,
        lost: Option<u32>,
        between: &mut dyn FnMut(&mut Store<'_>, &mut Server),
    ) -> (Next, Did) {
        let st = &mut self.st;
        self.seed = self.seed.wrapping_mul(0x5851_F42D_4C95_7F2D) + 1;
        let mut c = DavSync::new(
            What::Events,
            b"start.example/.well-known/caldav",
            b"dav1:",
            NOW,
            self.seed,
            &mut self.room,
        )
        .unwrap();
        let mut n = 0;
        let end = loop {
            let a = match c.next(st) {
                Next::Ask(a) => a,
                n => break n,
            };
            n += 1;
            assert!(n < 3000, "it never ends: {a:?}");
            let body = String::from_utf8(c.to_send().to_vec()).unwrap();
            let (status, etag, to, answer) = self.s.answer(&a, &body);
            between(st, &mut self.s);
            if lost == Some(n) {
                c.end(st, false);
                continue;
            }
            c.head(status, etag.as_bytes(), to.as_bytes());
            for p in answer.as_bytes().chunks(piece) {
                c.body(st, p);
            }
            c.end(st, true);
        };
        let did = c.did();
        (end, did)
    }

    fn sync_ok(&mut self) -> Did {
        let (n, d) = self.sync(700, None);
        assert!(matches!(n, Next::Done), "{n:?}");
        d
    }

    /// What each side has: titles, places, starts, days left out.
    fn here(&mut self) -> Vec<String> {
        self.store(|st| {
            let mut v: Vec<_> = st
                .all(Kind::Appointment)
                .map(|r| {
                    let t = |k| String::from_utf8_lossy(r.text(k)).to_string();
                    format!(
                        "{}|{}|{}|{:?}|{:?}|{}|{:?}",
                        t(tag::TITLE),
                        t(tag::PLACE),
                        t(tag::NOTE),
                        r.num(tag::START),
                        r.num(tag::REMIND),
                        t(tag::ZONE),
                        crate::left_out::days(r.text(tag::LEFT_OUT)).collect::<Vec<_>>()
                    )
                })
                .collect();
            v.sort();
            v
        })
    }

    fn there(&mut self) -> Vec<String> {
        let mut v = vec![];
        for (_, f) in self.s.events.values() {
            let mut zone = Short::new();
            ics::ics_each(f.as_bytes(), |e| {
                if e.instance.is_empty() {
                    zone = e.zone;
                }
                true
            });
            let days = instead(f.as_bytes(), zone.get());
            ics::ics_each(f.as_bytes(), |e| {
                let mut left: Vec<_> = e.left_out.days().collect();
                if e.instance.is_empty() {
                    left.extend(days.days().filter(|d| !e.left_out.days().any(|x| x == *d)));
                }
                let t = |k: &[u8]| String::from_utf8_lossy(k).to_string();
                v.push(format!(
                    "{}|{}|{}|{:?}|{:?}|{}|{:?}",
                    t(e.title.get()),
                    t(e.place.get()),
                    t(e.note.get()),
                    Some(e.start),
                    e.alarm,
                    t(e.zone.get()),
                    left
                ));
                true
            });
        }
        v.sort();
        v
    }

    fn agree(&mut self) {
        assert_eq!(self.here(), self.there());
        let gone = self.store(|s| s.all(Kind::Data).count());
        assert_eq!(gone, 0, "nothing waits");
    }

    fn id(&mut self, title: &str) -> u32 {
        self.store(|s| {
            s.all(Kind::Appointment)
                .find(|r| r.text(tag::TITLE) == title.as_bytes())
                .unwrap_or_else(|| panic!("{title} isn't here"))
                .id
        })
    }

    fn change(&mut self, title: &str, t: u8, v: &[u8]) {
        let id = self.id(title);
        self.store(|s| s.change(id, &[(t, v)]).unwrap());
    }
}

fn event(uid: &str, title: &str, start: &str, more: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T000000Z\r\nDTSTART:{start}\r\nDURATION:PT30M\r\nSUMMARY:{title}\r\nATTENDEE:mailto:bo@example.com\r\n{more}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

#[test]
fn a_first_sync_finds_the_calendars_and_brings_their_events() {
    let mut b = Bench::new();
    b.s.cals.push(("team".into(), true));
    for i in 0..30 {
        let e = event(
            &format!("e{i}"),
            &format!("Event {i} & more"),
            "20270104T090000Z",
            "",
        );
        b.s.put("work", &format!("e{i}.ics"), &e);
    }
    b.s.put(
        "team",
        "old.ics",
        &event("old", "Long over", "20200104T090000Z", ""),
    );
    b.s.put(
        "team",
        "t%20x.ics",
        &event("t", "Team", "20270105T100000Z", ""),
    );
    let d = b.sync_ok();
    assert_eq!((d.came, d.went, d.both, d.full), (31, 0, 0, false));
    b.store(|s| {
        let c: Vec<_> = s.all(Kind::Calendar).collect();
        assert_eq!(c.len(), 2, "not the one of tasks alone");
        assert_eq!(c[0].text(tag::NAME), b"My work & co");
        assert_eq!(c[0].num(tag::READ_ONLY), None);
        assert_eq!(c[1].num(tag::READ_ONLY), Some(1));
        assert_ne!(c[0].num(tag::COLOUR), c[1].num(tag::COLOUR));
    });
    // Nothing new: a question a calendar after the four that find them,
    // and no event's file.
    let (asks, sent) = (b.s.asks, b.s.sent);
    assert_eq!(b.sync_ok(), Did::default());
    assert_eq!((b.s.asks - asks, b.s.sent - sent), (6, 0));
    // One changed there, one gone: one file fetched.
    b.s.put(
        "work",
        "e3.ics",
        &event("e3", "Moved", "20270104T090000Z", ""),
    );
    b.s.delete("work", "e4.ics");
    assert_eq!(b.sync_ok().came, 2);
    b.s.events.remove(&("team".into(), "old.ics".into()));
    b.agree();
    // The account's calendar gone: its events with it, nothing sent.
    b.s.cals.pop();
    b.s.events.retain(|k, _| k.0 != "team");
    b.sync_ok();
    b.agree();
    assert_eq!(b.store(|s| s.all(Kind::Calendar).count()), 1);
}

#[test]
fn what_changes_here_goes_there_and_keeps_what_we_never_show() {
    let mut b = Bench::new();
    b.s.put(
        "work",
        "a.ics",
        &event("a", "Lunch", "20270104T120000Z", "COLOR:teal\r\n"),
    );
    b.sync_ok();
    let cal = b.store(|s| s.all(Kind::Calendar).next().unwrap().id);
    b.change("Lunch", tag::PLACE, b"Caf\xC3\xA9, 2nd floor");
    b.store(|s| {
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &29_980_000u32.to_le_bytes()),
                (tag::MINUTES, &45u32.to_le_bytes()),
                (tag::ZONE, b"America/Chicago"),
                (tag::CAL, &cal.to_le_bytes()),
            ],
        )
        .unwrap();
        // One of the device's own calendar never leaves it.
        s.put(Kind::Appointment, None, &[(tag::TITLE, b"Mine")])
            .unwrap();
    });
    assert_eq!(b.sync_ok().went, 2);
    let f = &b.s.events[&("work".into(), "a.ics".into())].1;
    assert!(f.contains("LOCATION:Caf\u{e9}\\, 2nd floor\r\n"));
    assert!(f.contains("COLOR:teal") && f.contains("ATTENDEE:mailto:bo@example.com"));
    assert_eq!(b.s.events.len(), 2);
    assert!(
        b.s.events
            .values()
            .any(|v| v.1.contains("TZID:America/Chicago"))
    );
    let id = b.id("Mine");
    b.store(|s| s.remove(id).unwrap());
    b.agree();
    // Our own changes are not fetched again as news.
    assert_eq!(b.sync_ok(), Did::default());
    let id = b.id("Dentist");
    b.store(|s| s.remove(id).unwrap());
    assert_eq!(b.sync_ok().went, 1);
    b.agree();
}

#[test]
fn both_sides_changed_are_merged_part_by_part_and_never_lost() {
    let mut b = Bench::new();
    b.s.put(
        "work",
        "a.ics",
        &event("a", "Lunch", "20270104T120000Z", ""),
    );
    b.sync_ok();
    // The title there, the place here: one event with both.
    b.s.put(
        "work",
        "a.ics",
        &event("a", "Brunch", "20270104T120000Z", ""),
    );
    b.change("Lunch", tag::PLACE, b"Pier 7");
    let d = b.sync_ok();
    assert_eq!((d.came, d.went, d.both), (1, 1, 0));
    assert_eq!(b.here().len(), 1);
    assert!(b.here()[0].starts_with("Brunch|Pier 7|"));
    b.sync_ok();
    b.agree();
    // The title on both sides: two events, each whole.
    b.s.put(
        "work",
        "a.ics",
        &event("a", "There", "20270104T120000Z", ""),
    );
    b.change("Brunch", tag::TITLE, b"Here");
    assert_eq!(b.sync_ok().both, 1);
    b.sync_ok();
    b.agree();
    assert_eq!(b.here().len(), 2);
    // The same change on both sides is no conflict.
    b.s.put("work", "a.ics", &event("a", "Same", "20270104T120000Z", ""));
    b.change("There", tag::TITLE, b"Same");
    assert_eq!(b.sync_ok().both, 0);
    // Changed on one side and removed on the other: the change stays.
    b.change("Same", tag::TITLE, b"Kept here");
    b.s.delete("work", "a.ics");
    b.sync_ok();
    b.sync_ok();
    b.agree();
    assert!(b.here().iter().any(|e| e.starts_with("Kept here|")));
    let (k, id) = (
        b.s.events
            .iter()
            .find(|e| e.1.1.contains("Kept here"))
            .unwrap()
            .0
            .clone(),
        b.id("Kept here"),
    );
    b.store(|s| s.remove(id).unwrap());
    b.s.put(
        "work",
        &k.1,
        &event("k", "Kept there", "20270104T120000Z", ""),
    );
    b.sync_ok();
    b.sync_ok();
    b.agree();
    assert!(b.here().iter().any(|e| e.starts_with("Kept there|")));
}

#[test]
fn a_copied_event_is_its_own_and_a_moved_one_leaves_its_calendar() {
    let mut b = Bench::new();
    b.s.cals.push(("home".into(), false));
    b.s.put(
        "work",
        "a.ics",
        &event("a", "Lunch", "20270104T120000Z", ""),
    );
    b.sync_ok();
    let id = b.id("Lunch");
    let home = b.store(|s| {
        // Every field copied, the server's place too.
        let f: Vec<_> = s
            .get(id)
            .unwrap()
            .fields()
            .map(|(t, v)| (t, v.to_vec()))
            .collect();
        let f: Vec<_> = f.iter().map(|(t, v)| (*t, &v[..])).collect();
        s.put(Kind::Appointment, None, &f).unwrap();
        s.all(Kind::Calendar).map(|c| c.id).max().unwrap()
    });
    b.store(|s| {
        let copy = s.all(Kind::Appointment).map(|r| r.id).max().unwrap();
        s.change(copy, &[(tag::TITLE, b"Copy")]).unwrap();
        s.change(id, &[(tag::CAL, &home.to_le_bytes())]).unwrap();
    });
    for _ in 0..3 {
        b.sync_ok();
    }
    b.agree();
    let names: Vec<_> =
        b.s.events
            .iter()
            .map(|(k, v)| (&k.0[..], v.1.contains("Lunch")))
            .collect();
    assert_eq!(names, [("home", true), ("work", false)]);
}

const WEEKLY: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:w\r\nDTSTART;TZID=America/Los_Angeles:20270104T090000\r\n\
DTEND;TZID=America/Los_Angeles:20270104T100000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Class\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:w\r\nRECURRENCE-ID:20270112T010000Z\r\nDTSTART;TZID=America/Los_Angeles:20270113T090000\r\n\
DTEND;TZID=America/Los_Angeles:20270113T100000\r\nSUMMARY:Class (moved)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn a_moved_occurrence_stands_on_its_new_day_alone() {
    let mut b = Bench::new();
    b.s.put("work", "w.ics", WEEKLY);
    b.sync_ok();
    b.agree();
    let left = b
        .here()
        .iter()
        .find(|e| e.starts_with("Class|"))
        .unwrap()
        .clone();
    // (01:00 UTC on the 12th is the 11th in Los Angeles)
    assert!(left.ends_with("[20829]"), "{left}");
    b.change("Class (moved)", tag::PLACE, b"Room 9");
    b.change("Class", tag::PLACE, b"Room 1");
    assert_eq!(b.sync_ok().went, 2);
    b.sync_ok();
    b.agree();
    let f = b.s.events.values().next().unwrap().1.clone();
    assert!(!f.contains("EXDATE"), "its day isn't left out: it moved");
    // The occurrence alone removed here.
    let id = b.id("Class (moved)");
    b.store(|s| s.remove(id).unwrap());
    b.sync_ok();
    b.sync_ok();
    b.agree();
    let f = b.s.events.values().next().unwrap().1.clone();
    assert!(f.contains("EXDATE:20270112T010000Z") && f.contains("Room 1"));
    assert_eq!(b.here().len(), 1);
}

#[test]
fn a_calendar_we_may_only_read_takes_its_own_back() {
    let mut b = Bench::new();
    b.s.put(
        "work",
        "a.ics",
        &event("a", "Lunch", "20270104T120000Z", ""),
    );
    b.sync_ok();
    // Refused though the list didn't say so.
    b.change("Lunch", tag::TITLE, b"Mine now");
    b.s.cals[0].1 = true;
    let ro = |b: &mut Bench| {
        b.store(|s| {
            let c = s.all(Kind::Calendar).next().unwrap().id;
            s.change(c, &[(tag::READ_ONLY, &[])]).unwrap();
        });
    };
    // (the list says it again each sync: made writable after it)
    let mut k = 0;
    b.sync_with(700, None, &mut |st, _| {
        k += 1;
        if k == 5 {
            let c = st.all(Kind::Calendar).next().unwrap().id;
            st.change(c, &[(tag::READ_ONLY, &[])]).unwrap();
        }
    });
    ro(&mut b);
    b.s.cals[0].1 = false;
    b.sync_ok();
    b.sync_ok();
    assert_eq!(b.s.events.len(), 1);
    b.agree();
}

#[test]
fn a_forgotten_token_a_long_list_and_a_refused_sign_in() {
    let mut b = Bench::new();
    for i in 0..60 {
        let e = event(
            &format!("e{i}"),
            &format!("Event {i}"),
            "20270104T090000Z",
            "",
        );
        b.s.put("work", &format!("e{i}.ics"), &e);
    }
    b.sync_ok();
    b.s.page = 7;
    for i in 0..40 {
        let e = event(
            &format!("e{i}"),
            &format!("New {i}"),
            "20270104T090000Z",
            "",
        );
        b.s.put("work", &format!("e{i}.ics"), &e);
    }
    assert_eq!(b.sync_ok().came, 40);
    b.agree();
    // The token too old: all named again, only the changed one fetched.
    b.s.delete("work", "e9.ics");
    b.s.put(
        "work",
        "e8.ics",
        &event("e8", "Newer", "20270104T090000Z", ""),
    );
    b.s.oldest = b.s.log.len();
    let sent = b.s.sent;
    assert_eq!(b.sync_ok().came, 2);
    assert!(b.s.sent - sent < 400);
    b.agree();
    // More names than there is room to note.
    let long = "n".repeat(230);
    for i in 0..150 {
        let e = event(
            &format!("l{i}"),
            &format!("Long {i}"),
            "20270104T090000Z",
            "",
        );
        b.s.put("work", &format!("{long}{i}.ics"), &e);
    }
    b.s.page = 1000;
    b.sync_ok();
    b.agree();
    // The sign-in refused.
    let mut c = DavSync::new(
        What::Events,
        b"start.example/me",
        b"dav1:",
        NOW,
        1,
        &mut b.room,
    )
    .unwrap();
    let mut mem = vec![0; MEMORY];
    let mut st = Store::new(&mut mem);
    st.load_start(None);
    assert!(matches!(c.next(&mut st), Next::Ask(_)));
    c.head(401, b"", b"");
    c.end(&mut st, true);
    assert!(matches!(c.next(&mut st), Next::SignIn));
    assert!(DavSync::new(What::Events, b"", b"", 0, 0, &mut [0; 99]).is_none());
}

/// Both sides changed at random, the way cut anywhere, changes made while
/// it runs: every change made on either side is there at the end, and both
/// sides are the same.
#[test]
fn no_change_is_ever_lost_wherever_it_is_cut() {
    let rounds: u32 = std::env::var("RP_ROUNDS").map_or(60, |r| r.parse().unwrap());
    for round in 0..rounds {
        let mut x = 0x9E37_79B9 ^ (round + 1).wrapping_mul(0x85EB_CA6B);
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let mut b = Bench::new();
        b.s.quiet = round % 3 == 0;
        for i in 0..6 {
            let e = event(&format!("e{i}"), &format!("s{i}"), "20270104T090000Z", "");
            b.s.put("work", &format!("e{i}.ics"), &e);
        }
        b.sync_ok();
        let cal = b.store(|s| s.all(Kind::Calendar).next().unwrap().id);
        let mut word = 0;
        for _ in 0..8 {
            // Each side's last word on each part of each event.
            let mut must: BTreeMap<(bool, u32, u8), String> = BTreeMap::new();
            let mut names: BTreeMap<String, u32> = BTreeMap::new();
            for _ in 0..next() % 6 {
                word += 1;
                let w = format!("w{word}x");
                let ids = b.store(|s| s.all(Kind::Appointment).map(|r| r.id).collect::<Vec<_>>());
                let pick = ids.get(next() as usize % (ids.len() + 1)).copied();
                match (next() % 5, pick) {
                    (0, Some(id)) => {
                        b.store(|s| s.remove(id).unwrap());
                        must.retain(|k, _| *k != (true, id, k.2));
                    }
                    (1 | 2, Some(id)) => {
                        let t = [tag::TITLE, tag::PLACE][next() as usize % 2];
                        b.store(|s| s.change(id, &[(t, w.as_bytes())]).unwrap());
                        must.insert((true, id, t), w);
                    }
                    _ => {
                        let f = [
                            (tag::TITLE, w.as_bytes()),
                            (tag::START, &29_980_000u32.to_le_bytes()[..]),
                            (tag::MINUTES, &30u32.to_le_bytes()[..]),
                            (tag::CAL, &cal.to_le_bytes()[..]),
                        ];
                        let id = b.store(|s| s.put(Kind::Appointment, None, &f).unwrap());
                        must.insert((true, id, tag::TITLE), w.clone());
                    }
                }
            }
            for _ in 0..next() % 6 {
                word += 1;
                let w = format!("w{word}x");
                let ks: Vec<_> = b.s.events.keys().cloned().collect();
                let Some(k) = ks.get(next() as usize % (ks.len() + 1)) else {
                    continue;
                };
                let n = names.len() as u32;
                let n = *names.entry(k.1.clone()).or_insert(n);
                if next() % 4 == 0 {
                    b.s.delete(&k.0, &k.1);
                    must.retain(|m, _| *m != (false, n, m.2));
                    continue;
                }
                let f = b.s.events[k].1.clone();
                let (key, t) =
                    [("SUMMARY", tag::TITLE), ("LOCATION", tag::PLACE)][next() as usize % 2];
                let mut out: String = f
                    .split("\r\n")
                    .filter(|l| !l.is_empty() && !l.starts_with(key))
                    .map(|l| format!("{l}\r\n"))
                    .collect();
                out = out.replace("END:VEVENT", &format!("{key}:{w}\r\nEND:VEVENT"));
                b.s.put(&k.0, &k.1, &out);
                must.insert((false, n, t), w);
            }
            for _ in 0..next() % 3 {
                let lost = 4 + next() % 9;
                b.sync(1 + next() as usize % 900, Some(lost));
            }
            for _ in 0..4 {
                b.sync_ok();
            }
            b.agree();
            let all = b.here().join("\n");
            for (k, w) in &must {
                assert!(
                    all.contains(w.as_str()),
                    "round {round}: {k:?} {w} lost:\n{all}"
                );
            }
        }
        // Changed here while it is on its way there.
        let mut k = 0;
        let mut last = String::new();
        b.sync_with(700, None, &mut |st, _| {
            k += 1;
            let Some(id) = st.all(Kind::Appointment).map(|r| r.id).max() else {
                return;
            };
            last = format!("during{k}x");
            st.change(id, &[(tag::TITLE, last.as_bytes())]).unwrap();
        });
        for _ in 0..3 {
            b.sync_ok();
        }
        b.agree();
        assert!(last.is_empty() || b.here().iter().any(|e| e.starts_with(&last)));
    }
}
