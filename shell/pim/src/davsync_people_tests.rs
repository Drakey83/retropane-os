//! Contacts against address-book servers of the test's own: one as Google
//! says its is (RFC 6352 in part: a new contact is POSTed and named, and
//! given a UID, by the server; its book's address has no slash at its
//! end), one as the standard has it. Cut off anywhere.

use super::*;
use crate::store::MEMORY;
use std::boxed::Box;
use std::collections::BTreeMap;
use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

const NOW: i64 = 20_812 * 1440 + 720;

struct Server {
    google: bool,
    /// A POST's answer says the new name.
    says: bool,
    cards: BTreeMap<String, (u32, String)>,
    log: Vec<String>,
    n: u32,
    oldest: usize,
    gone: bool,
    /// Its list of changes hasn't caught up yet.
    late: bool,
}

type Answer = (u16, String, String, String);

fn s(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

impl Server {
    fn host(&self) -> &'static str {
        if self.google {
            "www.googleapis.com"
        } else {
            "card.example"
        }
    }
    fn book(&self) -> &'static str {
        // (spelled apart from the home's on purpose)
        if self.google {
            "/carddav/v1/principals/ada%40example.com/lists/default"
        } else {
            "/dav/ada/people/"
        }
    }
    fn put(&mut self, name: &str, card: &str) {
        self.n += 1;
        self.cards.insert(name.into(), (self.n, card.into()));
        self.log.push(name.into());
    }
    fn delete(&mut self, name: &str) {
        self.cards.remove(name).unwrap();
        self.log.push(name.into());
    }

    fn answer(&mut self, a: &Ask, body: &str) -> Answer {
        let no = String::new;
        let url = s(a.url.get());
        let path = url.strip_prefix(self.host()).unwrap().to_string();
        let page = |items: &str| -> Answer {
            let x = format!(
                "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:carddav\">{items}</d:multistatus>"
            );
            (207, String::new(), String::new(), x)
        };
        let item = |href: &str, props: &str| {
            format!(
                "<d:response><d:href>{href}</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop>{props}</d:prop></d:propstat></d:response>"
            )
        };
        let etag = |v: u32| format!("<d:getetag>\"{v}\"</d:getetag>");
        let book = self.book();
        let bare = book.trim_end_matches('/');
        let token = format!("<d:sync-token>t{}</d:sync-token>", self.log.len());
        if path == "/.well-known/carddav" {
            return (301, no(), "/start".into(), no());
        }
        if path == "/start" {
            assert!(body.contains("addressbook-home-set"));
            return page(&item(
                "/start",
                "<c:addressbook-home-set><d:href>/home/</d:href></c:addressbook-home-set>",
            ));
        }
        if path == "/home/" {
            let mut x = item("/home/", "<d:resourcetype><d:collection/></d:resourcetype>");
            if !self.gone {
                x += &item(
                    book,
                    "<d:resourcetype><d:collection/><c:addressbook/></d:resourcetype><d:displayname>Address Book</d:displayname>",
                );
            } else {
                x += &item(
                    "/home/b/",
                    "<d:resourcetype><c:addressbook/></d:resourcetype>",
                );
            }
            return page(&x);
        }
        if path == "/home/b/" {
            return page(&item("/home/b/", "<d:sync-token>z</d:sync-token>"));
        }
        assert!(path.starts_with(bare), "{path}");
        let name = path[bare.len()..].trim_start_matches('/').to_string();
        if name.is_empty() {
            assert_eq!(path, book, "the book as the server spells it");
        }
        match a.method {
            "PROPFIND" if a.depth == Some(0) => page(&item(book, &token)),
            "PROPFIND" => {
                let mut x = item(book, &etag(9999));
                for (n, c) in &self.cards {
                    x += &item(&format!("{bare}/{n}"), &etag(c.0));
                }
                page(&x)
            }
            "REPORT" if body.contains("sync-collection") => {
                let from = body.split("<sync-token>t").nth(1);
                let from = from.and_then(|t| t.split('<').next()?.parse::<usize>().ok());
                let Some(from) = from.filter(|f| *f >= self.oldest) else {
                    return (403, no(), no(), no());
                };
                if self.late {
                    return page(&format!("<d:sync-token>t{from}</d:sync-token>"));
                }
                let mut named = self.log[from..].to_vec();
                named.sort();
                named.dedup();
                let mut x = String::new();
                for n in named {
                    let h = format!("{bare}/{n}");
                    x += &match self.cards.get(&n) {
                        Some(c) => item(&h, &etag(c.0)),
                        None => format!(
                            "<d:response><d:href>{h}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>"
                        ),
                    };
                }
                page(&(x + &token))
            }
            "REPORT" => {
                assert!(body.contains("addressbook-multiget"));
                let mut x = String::new();
                for h in body.split("<href>").skip(1) {
                    let h = h.split('<').next().unwrap();
                    let n = h.strip_prefix(&format!("{bare}/")).unwrap();
                    x += &match self.cards.get(n) {
                        Some((v, c)) => {
                            let t = c.replace('&', "&amp;").replace('<', "&lt;");
                            item(
                                h,
                                &(etag(*v) + &format!("<c:address-data>{t}</c:address-data>")),
                            )
                        }
                        None => format!(
                            "<d:response><d:href>{h}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>"
                        ),
                    };
                }
                page(&x)
            }
            "POST" => {
                assert!(self.google && name.is_empty());
                assert_eq!(a.kind, "text/vcard; charset=utf-8");
                let id = format!("c{:x}", self.n + 1);
                // Its own UID, and its own line beside the rest.
                let mut card = String::new();
                for l in body.lines().filter(|l| !l.starts_with("UID:")) {
                    if l == "END:VCARD" {
                        card += &format!("UID:{id}\r\nX-GOOGLE:{id}\r\n");
                    }
                    card += l;
                    card += "\r\n";
                }
                self.put(&id, &card);
                let to = format!("https://{}{bare}/{id}", self.host());
                (201, no(), if self.says { to } else { no() }, no())
            }
            "PUT" | "DELETE" => {
                let now = self.cards.get(&name).map(|c| format!("\"{}\"", c.0));
                let want = s(a.if_match.get());
                if a.if_none && now.is_some()
                    || !want.is_empty() && now.as_ref().is_some_and(|n| *n != want)
                {
                    return (412, no(), no(), no());
                }
                if now.is_none() && (self.google || a.method == "DELETE" || !want.is_empty()) {
                    return (404, no(), no(), no());
                }
                if a.method == "DELETE" {
                    self.delete(&name);
                    return (204, no(), no(), no());
                }
                self.put(&name, body);
                (201, format!("\"{}\"", self.n), no(), no())
            }
            m => panic!("{m}"),
        }
    }
}

struct Bench {
    s: Server,
    st: Store<'static>,
    room: Vec<u8>,
    cards: Box<Cards>,
    seed: u64,
}

impl Bench {
    fn new(google: bool, says: bool) -> Self {
        let mut st = Store::new(vec![0; MEMORY].leak());
        st.load_start(None);
        Self {
            s: Server {
                google,
                says,
                cards: BTreeMap::new(),
                log: vec![],
                n: 0,
                oldest: 0,
                gone: false,
                late: false,
            },
            st,
            room: vec![0; ROOM],
            cards: Box::new(Cards::new()),
            seed: 0xABCD_0123_4567_89EF,
        }
    }

    fn sync(&mut self, piece: usize, lost: Option<u32>) -> (Next, Did, Vec<String>) {
        self.seed = self.seed.wrapping_mul(0x5851_F42D_4C95_7F2D) + 1;
        let start = format!("{}/.well-known/carddav", self.s.host());
        let home = crate::phone::plan(*b"US").unwrap();
        let mut c = DavSync::new(
            What::People(home, &mut self.cards),
            start.as_bytes(),
            b"dav1:",
            NOW,
            self.seed,
            &mut self.room,
        )
        .unwrap();
        let mut asked = vec![];
        let end = loop {
            let a = match c.next(&mut self.st) {
                Next::Ask(a) => a,
                n => break n,
            };
            asked.push(a.method.to_string());
            assert!(asked.len() < 3000, "it never ends: {a:?}");
            let body = s(c.to_send());
            let (status, etag, to, answer) = self.s.answer(&a, &body);
            if lost == Some(asked.len() as u32) {
                c.end(&mut self.st, false);
                continue;
            }
            c.head(status, etag.as_bytes(), to.as_bytes());
            for p in answer.as_bytes().chunks(piece) {
                c.body(&mut self.st, p);
            }
            c.end(&mut self.st, true);
        };
        (end, c.did(), asked)
    }

    fn ok(&mut self) -> Did {
        let (n, d, _) = self.sync(700, None);
        assert!(matches!(n, Next::Done), "{n:?}");
        d
    }

    fn book(&self) -> u32 {
        let b = self.st.all(Kind::Data).find(|r| r.text(tag::NAME) == BOOK);
        b.unwrap().id
    }

    fn add(&mut self, first: &str, phone: &str, book: Option<u32>) -> u32 {
        let cal = book.map(u32::to_le_bytes);
        let f = [
            (tag::FIRST, first.as_bytes()),
            (tag::MOBILE, phone.as_bytes()),
            (tag::CAL, cal.as_ref().map_or(&[][..], |c| &c[..])),
        ];
        self.st.put(Kind::Contact, None, &f).unwrap()
    }

    fn here(&self) -> Vec<String> {
        let mut v: Vec<_> = self
            .st
            .all(Kind::Contact)
            .filter(|r| r.num(tag::CAL).is_some())
            .map(|r| shown(&vcard::card_of(&r)))
            .collect();
        v.sort();
        v
    }

    fn there(&self) -> Vec<String> {
        let mut c = Card::new();
        let mut v = vec![];
        for (_, t) in self.s.cards.values() {
            assert_eq!(vcard::each(t.as_bytes(), &mut c, |_| false), 1, "{t}");
            v.push(shown(&c));
        }
        v.sort();
        v
    }

    fn find(&self, first: &str) -> u32 {
        let mut all = self.st.all(Kind::Contact);
        all.find(|r| r.text(tag::FIRST) == first.as_bytes())
            .unwrap()
            .id
    }
}

fn shown(c: &Card) -> String {
    let home = crate::phone::plan(*b"US").unwrap();
    let mut t = format!(
        "{} {}|{}|{}|{}|",
        s(c.first.get()),
        s(c.last.get()),
        s(c.company.get()),
        s(c.note.get()),
        s(c.address[1].get()),
    );
    let mut n: Vec<_> = c.phones[..c.n_phones]
        .iter()
        .map(|p| s(crate::phone::e164(p.value.get(), home).get()))
        .collect();
    n.sort();
    t += &n.join(",");
    t
}

fn card(first: &str, phone: &str, more: &str) -> String {
    format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lovelace;{first};;;\r\nFN:{first} Lovelace\r\nTEL;TYPE=CELL:{phone}\r\n{more}PHOTO;VALUE=URI:https://p.example/{first}\r\nEND:VCARD\r\n"
    )
}

#[test]
fn contacts_come_change_and_go_both_ways() {
    for (google, says) in [(true, true), (true, false), (false, true)] {
        let mut b = Bench::new(google, says);
        b.s.put(
            "a1",
            &card(
                "Ada",
                "(202) 555-0100",
                "ADR;TYPE=HOME:;;1 A St;Rome;;;\r\n",
            ),
        );
        b.s.put("a2", &card("Bea", "202 555 0101", ""));
        let mine = b.add("Private", "+12025550199", None);
        assert_eq!(b.ok().came, 2);
        assert_eq!(b.here(), b.there());
        let r =
            b.st.all(Kind::Data)
                .find(|r| r.text(tag::NAME) == BOOK)
                .unwrap();
        assert_eq!(r.text(tag::TITLE), b"Address Book");
        // Nothing changed: the way there and one question.
        let (_, d, asked) = b.sync(1, None);
        assert_eq!((d, asked.len()), (Did::default(), 4));
        // Changed here: the server's own lines stay.
        let ada = b.find("Ada");
        b.st.change(ada, &[(tag::NOTE, b"Countess")]).unwrap();
        assert_eq!(b.ok().went, 1);
        let t = b.s.cards["a1"].1.clone();
        assert!(
            t.contains("NOTE:Countess\r\n") && t.contains("CELL:(202) 555-0100"),
            "{t}"
        );
        assert!(t.contains("https://p.example/Ada"));
        // New here.
        let book = b.book();
        b.add("Cy", "+12025550102", Some(book));
        assert_eq!(b.ok().went, 1);
        assert_eq!(b.s.cards.len(), 3);
        for _ in 0..3 {
            b.ok();
            assert_eq!((b.s.cards.len(), b.here()), (3, b.there()));
        }
        let cy = b.find("Cy");
        assert!(!b.st.get(cy).unwrap().text(tag::HREF).is_empty());
        b.st.change(cy, &[(tag::NOTE, b"New")]).unwrap();
        b.ok();
        assert_eq!((b.s.cards.len(), b.here()), (3, b.there()));
        // Its map's place goes with the old address.
        b.st.change(ada, &[(tag::GEO, &[1; 8])]).unwrap();
        let t = b.s.cards["a1"].1.replace("Rome", "Oslo");
        b.s.put("a1", &t);
        b.ok();
        assert!(b.st.get(ada).unwrap().text(tag::GEO).is_empty());
        // Gone on either side, its picture here too.
        let p = ada.to_le_bytes();
        b.st.put(Kind::Ink, None, &[(tag::PARENT, &p), (tag::TEXT, b"x")])
            .unwrap();
        b.s.delete("a1");
        b.st.remove(cy).unwrap();
        b.ok();
        assert_eq!((b.s.cards.len(), b.here()), (1, b.there()));
        assert_eq!(b.st.all(Kind::Ink).count(), 0);
        // One kept here alone never went, and outlives the book.
        b.s.gone = true;
        b.ok();
        assert!(b.here().is_empty() && b.st.get(mine).is_some());
    }
}

#[test]
fn both_sides_changed_are_merged_or_both_kept() {
    let mut b = Bench::new(true, true);
    b.s.put("a1", &card("Ada", "202 555 0100", ""));
    b.ok();
    let id = b.find("Ada");
    b.st.change(id, &[(tag::NOTE, b"here")]).unwrap();
    b.s.put("a1", &card("Ada", "202 555 0177", ""));
    assert_eq!(b.ok().both, 0);
    assert_eq!(b.here(), ["Ada Lovelace||here||+12025550177"]);
    assert_eq!(b.here(), b.there());
    b.st.change(id, &[(tag::MOBILE, b"+12025550111")]).unwrap();
    let t = b.s.cards["a1"].1.replace("0177", "0122");
    b.s.put("a1", &t);
    assert_eq!(b.ok().both, 1);
    b.ok();
    assert_eq!((b.here().len(), b.here()), (2, b.there()));
}

#[test]
fn two_made_one_keeps_its_place_on_the_server() {
    let mut b = Bench::new(true, true);
    let mine = b.add("Ada", "+12025550100", None);
    b.s.put("a1", &card("Ada", "202 555 0100", ""));
    b.ok();
    let theirs = b.st.all(Kind::Contact).find(|r| r.id != mine).unwrap().id;
    // (what Contacts' "Merge" does)
    b.st.change(mine, &[(tag::NOTE, b"both")]).unwrap();
    b.st.remove_into(theirs, mine).unwrap();
    b.ok();
    assert_eq!(b.s.cards.len(), 1);
    assert!(b.s.cards["a1"].1.contains("NOTE:both"));
    assert_eq!(b.here(), b.there());
}

#[test]
fn a_contact_its_server_lists_late_is_sent_once() {
    let mut b = Bench::new(true, false);
    b.s.put("a1", &card("Ada", "202 555 0100", ""));
    b.ok();
    let book = b.book();
    let cy = b.add("Cy", "+12025550102", Some(book));
    b.s.late = true;
    for _ in 0..3 {
        b.ok();
        assert_eq!(b.s.cards.len(), 2);
    }
    // Changed here meanwhile: that goes once it is found.
    b.st.change(cy, &[(tag::NOTE, b"later")]).unwrap();
    b.s.late = false;
    b.ok();
    assert_eq!((b.s.cards.len(), b.here()), (2, b.there()));
    assert!(b.here()[1].contains("later"));
}

/// Edits at random on both sides, answers lost at random: at the end both
/// have the same, nobody is lost and nobody is there twice.
#[test]
fn no_contact_is_lost_or_doubled_wherever_it_is_cut() {
    let rounds = std::env::var("RP_ROUNDS").map_or(60, |v| v.parse().unwrap());
    for round in 0..rounds {
        let mut x =
            0x9E37_79B9_7F4A_7C15u64 ^ (round as u64 + 1).wrapping_mul(0xD134_2543_DE82_EF95);
        let mut dice = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) % n
        };
        let mut b = Bench::new(round % 3 < 2, round % 3 == 0);
        for k in 0..4 {
            b.s.put(
                &format!("a{k}"),
                &card(&format!("P{k}"), &format!("202 555 010{k}"), ""),
            );
        }
        b.ok();
        let book = b.book();
        // Everybody ever made, and those removed on purpose.
        let mut made: Vec<String> = (0..4).map(|k| format!("P{k}")).collect();
        let mut out: Vec<String> = vec![];
        let mut both = 0;
        for step in 0..12 {
            let ids: Vec<u32> = b.st.all(Kind::Contact).map(|r| r.id).collect();
            match dice(7) {
                0 => {
                    let n = format!("N{step}");
                    b.add(&n, &format!("+120255502{step:02}"), Some(book));
                    made.push(n);
                }
                1 | 2 if !ids.is_empty() => {
                    let id = ids[dice(ids.len() as u64) as usize];
                    let v = format!("h{step}");
                    let t = if dice(2) == 0 {
                        tag::NOTE
                    } else {
                        tag::COMPANY
                    };
                    b.st.change(id, &[(t, v.as_bytes())]).unwrap();
                }
                3 if !ids.is_empty() => {
                    let id = ids[dice(ids.len() as u64) as usize];
                    out.push(s(b.st.get(id).unwrap().text(tag::FIRST)));
                    b.st.remove(id).unwrap();
                }
                4 | 5 if !b.s.cards.is_empty() => {
                    let k = dice(b.s.cards.len() as u64) as usize;
                    let (n, t) =
                        b.s.cards
                            .iter()
                            .nth(k)
                            .map(|(n, c)| (n.clone(), c.1.clone()))
                            .unwrap();
                    let key = if dice(2) == 0 { "NOTE:" } else { "ORG:" };
                    let mut t: String = t
                        .lines()
                        .filter(|l| !l.starts_with(key) && *l != "END:VCARD")
                        .map(|l| format!("{l}\r\n"))
                        .collect();
                    t += &format!("{key}t{step}\r\nEND:VCARD\r\n");
                    b.s.put(&n, &t);
                }
                6 if dice(4) == 0 => b.s.oldest = b.s.log.len(),
                _ => {}
            }
            if dice(2) == 0 {
                let lost = (dice(3) > 0).then(|| dice(14) as u32 + 1);
                both += b.sync([1, 7, 100, 4000][dice(4) as usize], lost).1.both;
            }
        }
        for _ in 0..4 {
            both += b.ok().both;
        }
        assert_eq!(b.here(), b.there(), "round {round}");
        let all = b.here();
        for n in made.iter().filter(|n| !out.contains(n)) {
            let k = all
                .iter()
                .filter(|a| a.starts_with(&format!("{n} ")))
                .count();
            // (two only where both sides changed one part apart)
            assert!(k >= 1, "round {round}: {n} is lost: {all:?}");
        }
        // (one more only for each time both sides changed one part)
        let more: usize = made
            .iter()
            .map(|n| {
                let n = format!("{n} ");
                all.iter()
                    .filter(|a| a.starts_with(&n))
                    .count()
                    .saturating_sub(1)
            })
            .sum();
        assert!(
            more <= both as usize,
            "round {round}: {more} more, {both}: {all:?}"
        );
        let mut one = all.clone();
        one.dedup();
        assert_eq!(one, all, "round {round}: twice");
        for (n, t) in b.s.cards.values().filter(|c| c.1.contains("FN:P")) {
            let _ = n;
            let copy = t.contains("X-GOOGLE") || t.contains("UID:");
            assert!(
                copy || t.contains("https://p.example/"),
                "round {round}: {t}"
            );
        }
    }
}
