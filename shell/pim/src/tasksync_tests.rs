//! Tasks against a server of the test's own that answers as Google's
//! Tasks API says it does, cut off anywhere.

use super::*;
use crate::store::MEMORY;
use std::collections::BTreeMap;
use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

/// Now: 25 December 2026, noon UTC; the device five hours west.
const NOW: i64 = 20_812 * 1440 + 720;
const WEST: i32 = -300;

#[derive(Clone, Default, Debug)]
struct T {
    list: String,
    title: String,
    notes: String,
    due: String,
    done: bool,
    parent: String,
    gone: bool,
    n: u32,
}

struct Server {
    lists: Vec<(String, String)>,
    tasks: BTreeMap<String, T>,
    n: u32,
    /// Tasks on a page.
    page: usize,
    /// Heeds `If-Match`.
    matches: bool,
    /// A task moved to another list takes its steps along.
    along: bool,
    asks: Vec<String>,
}

fn s(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

/// The server's clock: a tick a change.
fn time(n: u32) -> String {
    format!(
        "2026-12-2{}T{:02}:{:02}:{:02}.000Z",
        n / 86400,
        n / 3600 % 24,
        n / 60 % 60,
        n % 60
    )
}

fn quoted(t: &str) -> String {
    let mut o = Vec::new();
    json::escaped(t.as_bytes(), &mut |b| o.extend_from_slice(b));
    // (a server may write any character as its number)
    format!("\"{}\"", s(&o).replace('é', "\\u00e9"))
}

impl Server {
    fn set(&mut self, id: &str, t: T) {
        self.n += 1;
        self.tasks.insert(id.into(), T { n: self.n, ..t });
    }
    fn edit(&mut self, id: &str, f: impl FnOnce(&mut T)) {
        let mut t = self.tasks[id].clone();
        f(&mut t);
        self.set(id, t);
    }
    fn add(&mut self, list: &str, id: &str, title: &str) {
        let t = T {
            list: list.into(),
            title: title.into(),
            ..T::default()
        };
        self.set(id, t);
    }

    fn json(&self, id: &str) -> String {
        let t = &self.tasks[id];
        let mut o = format!(
            "{{\"id\":{},\"etag\":\"\\\"e{}\\\"\",\"title\":{},\"updated\":\"{}\"",
            quoted(id),
            t.n,
            quoted(&t.title),
            time(t.n)
        );
        for (k, v) in [("parent", &t.parent), ("notes", &t.notes)] {
            if !v.is_empty() {
                o += &format!(",\"{k}\":{}", quoted(v));
            }
        }
        if !t.due.is_empty() {
            o += &format!(",\"due\":\"{}T00:00:00.000Z\"", t.due);
        }
        o += if t.done {
            ",\"status\":\"completed\",\"completed\":\"2026-12-25T03:10:00.000Z\""
        } else {
            ",\"status\":\"needsAction\""
        };
        if t.gone {
            o += ",\"deleted\":true";
        }
        o + "}"
    }

    fn read(t: &mut T, body: &str) {
        let b = body.as_bytes();
        let get = |k: &str| {
            json::member(b, k.as_bytes()).map(|v| {
                let mut o = vec![0; 40000];
                let n = json::text(v, &mut o);
                s(&o[..n])
            })
        };
        if let Some(v) = get("title") {
            t.title = v.trim_end().into();
        }
        if let Some(v) = get("notes") {
            t.notes = v;
        }
        if let Some(v) = get("due") {
            t.due = v.chars().take(10).collect();
        }
        if let Some(v) = get("status") {
            t.done = v == "completed";
        }
    }

    fn answer(&mut self, a: &Ask, body: &str) -> (u16, String) {
        let url = s(a.url.get());
        self.asks.push(format!("{} {url}", a.method));
        let rest = url.strip_prefix("tasks.googleapis.com/tasks/v1/").unwrap();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let q = |k: &str| {
            query.split('&').find_map(|p| {
                p.strip_prefix(&format!("{k}=")).map(|v| {
                    v.replace("%3A", ":")
                        .replace("%2B", "+")
                        .replace("%2F", "/")
                })
            })
        };
        let from: usize =
            q("pageToken").map_or(0, |t| t.strip_prefix("p+/").unwrap().parse().unwrap());
        let pages = |all: Vec<String>, size: usize| {
            let next = if from + size < all.len() {
                format!("\"nextPageToken\":\"p+/{}\",", from + size)
            } else {
                String::new()
            };
            let items: Vec<_> = all.into_iter().skip(from).take(size).collect();
            // (an empty list has no items at all)
            if items.is_empty() {
                return (200, format!("{{{}}}", next.trim_end_matches(',')));
            }
            (
                200,
                format!("{{{next}\n \"items\": [{}]}}", items.join(",\n")),
            )
        };
        if path == "users/@me/lists" {
            let all = self
                .lists
                .iter()
                .map(|(i, t)| format!("{{\"id\":\"{i}\",\"title\":{}}}", quoted(t)))
                .collect();
            return pages(all, 100);
        }
        let mut p = path.strip_prefix("lists/").unwrap().split('/');
        let list = p.next().unwrap().to_string();
        assert_eq!(p.next(), Some("tasks"));
        let (id, verb) = (p.next().unwrap_or("").to_string(), p.next());
        if !self.lists.iter().any(|l| l.0 == list) {
            return (404, "{}".into());
        }
        if id.is_empty() {
            if a.method == "POST" {
                let parent = q("parent").unwrap_or_default();
                if !parent.is_empty()
                    && self
                        .tasks
                        .get(&parent)
                        .is_none_or(|t| t.list != list || t.gone)
                {
                    return (400, "{}".into());
                }
                let id = format!("g{}", self.n + 1);
                let mut t = T {
                    list,
                    parent,
                    ..T::default()
                };
                Self::read(&mut t, body);
                self.set(&id, t);
                return (200, self.json(&id));
            }
            let since = q("updatedMin").unwrap_or_default();
            let all = q("showDeleted").is_some();
            let ids: Vec<_> = self
                .tasks
                .iter()
                .filter(|(_, t)| {
                    t.list == list && time(t.n) >= since && (all || !t.gone && !t.done)
                })
                .map(|(i, _)| i.clone())
                .collect();
            let all = ids.iter().map(|i| self.json(i)).collect();
            return pages(all, self.page);
        }
        if self.tasks.get(&id).is_none_or(|t| t.list != list) {
            return (404, "{}".into());
        }
        let want = s(a.if_match.get());
        if self.matches && !want.is_empty() && want != format!("\"e{}\"", self.tasks[&id].n) {
            return (412, "{}".into());
        }
        match (a.method, verb) {
            ("GET", None) => (200, self.json(&id)),
            _ if self.tasks[&id].gone => (404, "{}".into()),
            ("PATCH", None) => {
                self.edit(&id, |t| Self::read(t, body));
                (200, self.json(&id))
            }
            ("DELETE", None) => {
                let steps: Vec<_> = self.steps(&id);
                for i in steps.iter().chain([&id]) {
                    self.edit(i, |t| t.gone = true);
                }
                (204, String::new())
            }
            ("POST", Some("move")) => {
                let to = q("destinationTasklist").unwrap();
                let parent = q("parent").unwrap_or_default();
                if !parent.is_empty() && self.tasks.get(&parent).is_none_or(|t| t.list != to) {
                    return (400, "{}".into());
                }
                for i in self.steps(&id) {
                    let along = self.along;
                    self.edit(&i, |t| {
                        if along {
                            t.list = to.clone();
                        } else {
                            t.parent.clear();
                        }
                    });
                }
                self.edit(&id, |t| (t.list, t.parent) = (to, parent));
                (200, self.json(&id))
            }
            m => panic!("{m:?}"),
        }
    }

    fn steps(&self, id: &str) -> Vec<String> {
        let of = self.tasks.iter().filter(|(_, t)| t.parent == id && !t.gone);
        of.map(|(i, _)| i.clone()).collect()
    }
}

struct Bench {
    s: Server,
    st: Store<'static>,
    room: Vec<u8>,
    now: i64,
}

impl Bench {
    fn new() -> Self {
        let mut st = Store::new(vec![0; MEMORY].leak());
        st.load_start(None);
        Self {
            s: Server {
                lists: vec![
                    ("L-1_a".into(), "My Tasks".into()),
                    ("L2".into(), "Work".into()),
                ],
                tasks: BTreeMap::new(),
                n: 0,
                page: 3,
                matches: true,
                along: true,
                asks: vec![],
            },
            st,
            room: vec![0; ROOM],
            now: NOW,
        }
    }

    fn sync(&mut self, piece: usize, lost: Option<usize>) -> (Next, Did) {
        self.sync_with(piece, lost, &mut |_, _| {})
    }

    fn sync_with(
        &mut self,
        piece: usize,
        lost: Option<usize>,
        between: &mut dyn FnMut(&mut Store<'_>, &mut Server),
    ) -> (Next, Did) {
        self.s.asks.clear();
        let mut c = TaskSync::new(b"goog:", self.now, WEST, &mut self.room).unwrap();
        let end = loop {
            let a = match c.next(&mut self.st) {
                Next::Ask(a) => a,
                n => break n,
            };
            assert!(self.s.asks.len() < 2000, "it never ends: {a:?}");
            let body = s(c.to_send());
            let (status, answer) = self.s.answer(&a, &body);
            between(&mut self.st, &mut self.s);
            if lost == Some(self.s.asks.len()) {
                // (some of it may have come)
                c.head(status, b"", b"");
                c.body(&mut self.st, &answer.as_bytes()[..answer.len() / 2]);
                c.end(&mut self.st, false);
                continue;
            }
            c.head(status, b"", b"");
            for p in answer.as_bytes().chunks(piece) {
                c.body(&mut self.st, p);
            }
            c.end(&mut self.st, true);
        };
        (end, c.did())
    }

    fn ok(&mut self) -> Did {
        let (n, d) = self.sync(700, None);
        assert!(matches!(n, Next::Done), "{n:?}");
        d
    }

    fn list(&self, name: &str) -> u32 {
        let mut all = self.st.all(Kind::List);
        all.find(|l| l.text(tag::NAME) == name.as_bytes())
            .unwrap()
            .id
    }

    fn task(&self, title: &str) -> u32 {
        let mut all = self.st.all(Kind::Task);
        all.find(|l| l.text(tag::TITLE) == title.as_bytes())
            .unwrap_or_else(|| panic!("{title}"))
            .id
    }

    fn put(&mut self, title: &str, list: Option<u32>, parent: Option<u32>) -> u32 {
        let (l, p) = (list.map(u32::to_le_bytes), parent.map(u32::to_le_bytes));
        let f = [
            (tag::TITLE, title.as_bytes()),
            (tag::LIST, l.as_ref().map_or(&[][..], |l| &l[..])),
            (tag::PARENT, p.as_ref().map_or(&[][..], |l| &l[..])),
        ];
        self.st.put(Kind::Task, None, &f).unwrap()
    }

    fn change(&mut self, id: u32, t: u8, v: &[u8]) {
        self.st.change(id, &[(t, v)]).unwrap();
    }

    /// Every task of a synced list: its list, texts, day, whether done,
    /// and its task's title.
    fn here(&self) -> Vec<String> {
        let title = |id| s(self.st.get(id).unwrap().text(tag::TITLE));
        let mut v: Vec<_> = self
            .st
            .all(Kind::Task)
            .filter_map(|r| {
                let l = self.st.get(list_of(&self.st, &r)?)?;
                if l.text(tag::SOURCE).is_empty() {
                    return None;
                }
                Some(format!(
                    "{}|{}|{}|{}|{}|{}",
                    s(l.text(tag::NAME)),
                    s(r.text(tag::TITLE)),
                    s(r.text(tag::NOTE)),
                    r.num(tag::DUE).map_or(String::new(), |d| d.to_string()),
                    r.num(tag::DONE).is_some(),
                    r.num(tag::PARENT).map_or(String::new(), title)
                ))
            })
            .collect();
        v.sort();
        v
    }

    fn there(&self) -> Vec<String> {
        let mut v: Vec<_> = self
            .s
            .tasks
            .iter()
            .filter(|(_, t)| !t.gone)
            // (one done before it was ever here is not brought)
            .filter(|(i, t)| !t.done || known(&self.st, i.as_bytes()).is_some())
            .map(|(_, t)| {
                let l = self.s.lists.iter().find(|l| l.0 == t.list).unwrap();
                format!(
                    "{}|{}|{}|{}|{}|{}",
                    l.1,
                    s(cut(t.title.as_bytes(), TITLE)),
                    s(cut(t.notes.as_bytes(), NOTE)),
                    day(t.due.as_bytes()).map_or(String::new(), |d| d.to_string()),
                    t.done,
                    self.s
                        .tasks
                        .get(&t.parent)
                        // (a task done before it was here isn't)
                        .filter(|p| !p.gone && known(&self.st, t.parent.as_bytes()).is_some())
                        .map_or("", |p| p.title.as_str())
                )
            })
            .collect();
        v.sort();
        v
    }

    fn agree(&self, when: &str) {
        assert_eq!(self.here(), self.there(), "{when}");
    }
}

fn le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

#[test]
fn a_first_sync_brings_the_open_tasks_their_steps_and_lists() {
    let mut b = Bench::new();
    b.s.add("L-1_a", "z9", "Trip \"é\"");
    // (its step is listed before it)
    b.s.add("L-1_a", "a1", "Pack");
    b.s.edit("a1", |t| t.parent = "z9".into());
    b.s.edit("z9", |t| {
        (t.due, t.notes) = ("2026-12-31".into(), "a\nb\\".into())
    });
    for k in 0..7 {
        b.s.add("L2", &format!("w{k}"), &format!("Work {k}"));
    }
    b.s.add("L2", "old", "Long done");
    b.s.edit("old", |t| t.done = true);
    let mine = b.put("Mine alone", None, None);
    assert_eq!(b.ok().came, 9);
    b.agree("first");
    let trip = b.task("Trip \"é\"");
    assert_eq!(
        b.st.get(b.task("Pack")).unwrap().num(tag::PARENT),
        Some(trip)
    );
    assert!(
        b.st.all(Kind::Task)
            .all(|r| r.text(tag::TITLE) != b"Long done")
    );
    // Nothing new: the lists, and one question for each.
    let (_, d) = b.sync(1, None);
    assert_eq!((d, b.s.asks.len()), (Did::default(), 3), "{:?}", b.s.asks);
    assert!(
        b.s.asks[1].contains("updatedMin=2026-12-20T00%3A00%3A"),
        "{:?}",
        b.s.asks
    );
    // What is here alone never goes.
    assert!(b.st.get(mine).unwrap().text(tag::HREF).is_empty());
    assert_eq!(b.s.tasks.len(), 10);
    // A list gone there goes here, one of the user's own stays.
    b.s.lists.pop();
    b.ok();
    assert_eq!(b.st.all(Kind::Task).count(), 3);
}

#[test]
fn what_changes_here_goes_there_part_by_part() {
    let mut b = Bench::new();
    let long = format!("{}é tail", "n".repeat(255));
    b.s.add("L2", "a", "Milk");
    b.s.edit("a", |t| t.notes.clone_from(&long));
    b.ok();
    let (id, work) = (b.task("Milk"), b.list("Work"));
    assert_eq!(b.st.get(id).unwrap().text(tag::NOTE).len(), 255);
    b.change(id, tag::DUE, &le(20_820));
    b.change(id, tag::PRIORITY, &le(3));
    b.change(id, tag::REMIND_AT, &le(20_820 * 1440 + 600));
    b.ok();
    assert_eq!(b.s.tasks["a"].due, "2027-01-02");
    assert_eq!(b.s.tasks["a"].notes, long, "what wasn't changed isn't sent");
    // A longer note's end, never shown here, stays.
    b.change(id, tag::NOTE, b"short");
    b.ok();
    assert_eq!(b.s.tasks["a"].notes, "shorté tail");
    b.ok();
    // Its day moved there: the reminder goes along, the flag stays.
    b.s.edit("a", |t| t.due = "2027-01-05".into());
    b.ok();
    let r = b.st.get(id).unwrap();
    assert_eq!(r.num(tag::REMIND_AT), Some(20_823 * 1440 + 600));
    assert_eq!(r.num(tag::PRIORITY), Some(3));
    b.s.edit("a", |t| t.due.clear());
    b.ok();
    assert_eq!(b.st.get(id).unwrap().num(tag::REMIND_AT), None);
    // New here, with a step; done, and opened again.
    let trip = b.put("Trip ", Some(work), None);
    b.put("Pack", None, Some(trip));
    assert_eq!(b.ok().went, 2);
    b.ok();
    b.agree("new");
    assert!(
        b.here().contains(&"Work|Pack|||false|Trip".into()),
        "{:?}",
        b.here()
    );
    b.change(trip, tag::DONE, &le(20_812 * 1440));
    b.ok();
    assert!(b.s.tasks.values().any(|t| t.title == "Trip" && t.done));
    b.change(trip, tag::DONE, &[]);
    b.ok();
    b.agree("opened");
    // Removed here, its step with it.
    let pack = b.task("Pack");
    b.st.remove(pack).unwrap();
    b.st.remove(trip).unwrap();
    b.ok();
    b.agree("removed");
    assert_eq!(b.here().len(), 1);
}

#[test]
fn both_sides_changed_lose_nothing() {
    for matches in [true, false] {
        let mut b = Bench::new();
        b.s.matches = matches;
        b.s.add("L2", "a", "Milk");
        b.ok();
        let id = b.task("Milk");
        b.change(id, tag::DUE, &le(20_830));
        b.s.edit("a", |t| t.title = "Oat milk".into());
        b.ok();
        assert_eq!(b.here(), ["Work|Oat milk||20830|false|"]);
        b.agree("apart");
        // The same day on both: the earlier.
        b.change(id, tag::DUE, &le(20_840));
        b.s.edit("a", |t| t.due = "2027-01-02".into());
        b.ok();
        assert_eq!(b.st.get(id).unwrap().num(tag::DUE), Some(20_820));
        b.change(id, tag::DUE, &le(20_815));
        b.s.edit("a", |t| t.due = "2027-01-09".into());
        b.ok();
        assert_eq!(b.s.tasks["a"].due, "2026-12-28");
        // The same title on both: two tasks.
        b.change(id, tag::TITLE, b"Soy milk");
        b.s.edit("a", |t| t.title = "Rice milk".into());
        assert_eq!(b.ok().both, 1);
        b.ok();
        b.agree("two");
        assert_eq!(b.here().len(), 2);
        // Gone there, changed here: it goes back.
        let id = b.task("Rice milk");
        b.change(id, tag::NOTE, b"buy it");
        b.s.edit("a", |t| t.gone = true);
        b.ok();
        b.ok();
        b.agree("back");
        assert_eq!(b.here().len(), 2);
    }
}

#[test]
fn a_repeating_task_done_there_goes_on_to_its_next_day() {
    let mut b = Bench::new();
    b.s.add("L2", "a", "Plants");
    b.s.edit("a", |t| t.due = "2026-12-24".into());
    b.ok();
    let id = b.task("Plants");
    let daily = crate::repeat::phrase(&[b"day"]).unwrap().0;
    b.change(id, tag::REPEAT, &le(daily.pack(20_811)));
    // Done at 10 in the evening here on the 24th (the 25th in UTC).
    b.s.edit("a", |t| t.done = true);
    b.ok();
    let r = b.st.get(id).unwrap();
    assert_eq!((r.num(tag::DUE), r.num(tag::DONE)), (Some(20_812), None));
    assert_eq!(r.text(tag::DONE_LOG), 20_811u16.to_le_bytes());
    let t = &b.s.tasks["a"];
    assert_eq!((t.due.as_str(), t.done), ("2026-12-25", false));
    b.ok();
    b.agree("rolled");
    // Done on both sides for one day: one day on.
    assert!(todo::roll(&mut b.st, id, 20_812));
    b.s.edit("a", |t| t.done = true);
    b.ok();
    b.ok();
    assert_eq!(b.st.get(id).unwrap().num(tag::DUE), Some(20_813));
    b.agree("once");
}

#[test]
fn tasks_move_between_lists_on_either_side() {
    for along in [true, false] {
        let mut b = Bench::new();
        b.s.along = along;
        b.s.add("L2", "a", "Trip");
        b.s.add("L2", "b", "Pack");
        b.s.edit("b", |t| t.parent = "a".into());
        b.ok();
        let (id, home) = (b.task("Trip"), b.list("My Tasks"));
        b.change(id, tag::PRIORITY, &le(2));
        b.change(id, tag::LIST, &le(home));
        b.ok();
        b.ok();
        b.agree("here");
        assert_eq!(
            b.here(),
            ["My Tasks|Pack|||false|Trip", "My Tasks|Trip|||false|"]
        );
        assert_eq!(b.s.tasks.len(), 2, "moved, not made anew");
        // Moved there: the same task here, with what is only here.
        for t in ["a", "b"] {
            b.s.edit(t, |t| t.list = "L2".into());
        }
        b.ok();
        b.agree("there");
        assert_eq!(b.st.get(id).unwrap().num(tag::PRIORITY), Some(2));
        // Put in a list of the device's own: it leaves Google.
        let own = b.st.put(Kind::List, None, &[(tag::NAME, b"Own")]).unwrap();
        b.change(id, tag::LIST, &le(own));
        b.ok();
        assert!(b.s.tasks.values().all(|t| t.gone));
        assert_eq!(b.st.all(Kind::Task).count(), 2);
        b.ok();
        assert_eq!(b.st.all(Kind::Task).count(), 2);
    }
}

#[test]
fn a_list_removed_here_keeps_its_tasks_where_they_were_put() {
    let mut b = Bench::new();
    b.s.add("L2", "a", "Report");
    b.ok();
    let (id, work, home) = (b.task("Report"), b.list("Work"), b.list("My Tasks"));
    // (what Tasks does)
    b.change(id, tag::LIST, &le(home));
    b.st.remove(work).unwrap();
    for _ in 0..2 {
        b.ok();
    }
    b.agree("moved");
    assert_eq!(b.here(), ["My Tasks|Report|||false|"]);
    assert_eq!(b.st.all(Kind::Task).count(), 1);
}

#[test]
fn a_whole_look_each_week_finds_what_was_missed() {
    let mut b = Bench::new();
    for k in 0..5 {
        b.s.add("L2", &format!("w{k}"), &format!("Work {k}"));
    }
    b.ok();
    // Forgotten by the server altogether, and one it never told of.
    b.s.tasks.remove("w1");
    let missed = T {
        list: "L2".into(),
        title: "Missed".into(),
        ..T::default()
    };
    b.s.tasks.insert("m".into(), missed);
    b.ok();
    assert_eq!(b.here().len(), 5);
    b.now += 8 * 1440;
    b.ok();
    b.agree("whole");
    // Refused, and gone away.
    let mut c = TaskSync::new(b"goog:", NOW, 0, &mut b.room).unwrap();
    for (status, want) in [(401, "SignIn"), (503, "Later"), (403, "Later")] {
        let Next::Ask(_) = c.next(&mut b.st) else {
            panic!()
        };
        c.head(status, b"", b"");
        c.end(&mut b.st, true);
        assert_eq!(format!("{:?}", c.next(&mut b.st)), want);
        c = TaskSync::new(b"goog:", NOW, 0, &mut b.room).unwrap();
    }
    assert!(TaskSync::new(b"goog:", 0, 0, &mut [0; 99]).is_none());
}

/// Edits at random on both sides, answers lost at random: in the end both
/// have the same, each side's last word on a part stands, and nothing is
/// there twice.
#[test]
fn no_task_is_lost_or_doubled_wherever_it_is_cut() {
    let rounds: u32 = std::env::var("RP_ROUNDS").map_or(60, |v| v.parse().unwrap());
    for round in 0..rounds {
        let mut x =
            0x9E37_79B9_7F4A_7C15u64 ^ u64::from(round + 1).wrapping_mul(0xD134_2543_DE82_EF95);
        let mut dice = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) % n
        };
        let mut b = Bench::new();
        b.s.matches = round % 2 == 0;
        b.s.along = round % 3 == 0;
        for k in 0..5 {
            b.s.add(["L-1_a", "L2"][k % 2], &format!("s{k}"), &format!("w{k}x"));
        }
        b.ok();
        let lists = [b.list("My Tasks"), b.list("Work")];
        let (mut word, mut both, mut made) = (10, 0, 5usize);
        for _ in 0..6 {
            let mut trace: Vec<String> = vec![];
            let mut must: BTreeMap<(bool, String, bool), String> = BTreeMap::new();
            for _ in 0..dice(6) {
                word += 1;
                let w = format!("w{word}x");
                let ids: Vec<u32> = b.st.all(Kind::Task).map(|r| r.id).collect();
                let id = ids.get(dice(ids.len() as u64 + 1) as usize).copied();
                let what = dice(8);
                trace.push(format!(
                    "here {what} {id:?} {w} {:?}",
                    id.map(|i| s(b.st.get(i).unwrap().text(tag::HREF).get(4..).unwrap_or(&[])))
                ));
                match (what, id) {
                    (0, Some(id)) => {
                        while let Some(s) = step_of(&b.st, id) {
                            b.st.remove(s).unwrap();
                        }
                        b.st.remove(id).unwrap();
                        must.clear();
                    }
                    (1..=3, Some(id)) => {
                        let title = dice(2) == 0;
                        let t = if title { tag::TITLE } else { tag::NOTE };
                        b.change(id, t, w.as_bytes());
                        must.insert((true, id.to_string(), title), w);
                    }
                    (4, Some(id)) => b.change(id, tag::DUE, &le(20_800 + word)),
                    (5, Some(id)) if b.st.get(id).unwrap().num(tag::PARENT).is_none() => {
                        b.change(id, tag::LIST, &le(lists[dice(2) as usize]));
                    }
                    (6, Some(p)) if b.st.get(p).unwrap().num(tag::PARENT).is_none() => {
                        let id = b.put(&w, None, Some(p));
                        made += 1;
                        must.insert((true, id.to_string(), true), w);
                    }
                    _ => {
                        let id = b.put(&w, Some(lists[dice(2) as usize]), None);
                        made += 1;
                        must.insert((true, id.to_string(), true), w);
                    }
                }
            }
            for _ in 0..dice(5) {
                word += 1;
                let w = format!("w{word}x");
                let open = b.s.tasks.iter().filter(|(_, t)| !t.gone);
                let ids: Vec<String> = open.map(|(i, _)| i.clone()).collect();
                let Some(id) = ids.get(dice(ids.len() as u64 + 1) as usize).cloned() else {
                    continue;
                };
                let what = dice(6);
                trace.push(format!("there {what} {id} {w}"));
                match what {
                    0 => {
                        for i in b.s.steps(&id).into_iter().chain([id]) {
                            b.s.edit(&i, |t| t.gone = true);
                        }
                        must.clear();
                    }
                    1 => b.s.edit(&id, |t| t.done = !t.done),
                    k => {
                        let title = k < 4;
                        b.s.edit(&id, |t| {
                            *(if title { &mut t.title } else { &mut t.notes }) = w.clone();
                        });
                        must.insert((false, id, title), w);
                    }
                }
            }
            for _ in 0..dice(3) {
                let lost = 1 + dice(16) as usize;
                both += b.sync(1 + dice(900) as usize, Some(lost)).1.both;
                trace.push(format!("lost {lost}: {:#?}", b.s.asks));
            }
            for _ in 0..5 {
                both += b.ok().both;
                trace.push(format!("{:#?}", b.s.asks));
            }
            b.agree(&format!("round {round}"));
            let all = b.here().join("\n");
            for (k, w) in &must {
                // (one done before it was here isn't brought, and a task
                // removed takes its steps with it)
                let done = b.s.tasks.values().any(|t| {
                    let under = b.s.tasks.get(&t.parent).is_some_and(|p| p.gone);
                    (t.done || t.gone && under) && (t.title == *w || t.notes == *w)
                });
                if !(all.contains(w.as_str()) || done) {
                    for (i, t) in &b.s.tasks {
                        std::eprintln!("{i} {t:?}");
                    }
                    for l in &trace {
                        std::eprintln!("{l}");
                    }
                }
                assert!(
                    all.contains(w.as_str()) || done,
                    "round {round}: {k:?} {w} lost:\n{all}"
                );
            }
        }
        let there = b.s.tasks.values().filter(|t| !t.gone).count();
        assert!(
            there <= made + both as usize,
            "round {round}: {there} of {made}, {both}"
        );
        // Changed here while it is on its way there.
        let (mut k, mut last) = (0, String::new());
        b.sync_with(700, None, &mut |st, _| {
            k += 1;
            if let Some(id) = st.all(Kind::Task).map(|r| r.id).max() {
                last = format!("during{k}x");
                st.change(id, &[(tag::TITLE, last.as_bytes())]).unwrap();
            }
        });
        for _ in 0..3 {
            b.ok();
        }
        b.agree("during");
        assert!(last.is_empty() || b.here().iter().any(|t| t.contains(&last)));
    }
}
