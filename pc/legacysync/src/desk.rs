//! What LegacySync's window shows (R786, ADR-0028): everything known this
//! moment as one text for the page, and what its settings are.
//!
//! ActiveSync's window is the model: the X51v's state on top, then each
//! kind of thing with its status. It kept that state in the window, showed
//! "Not connected" without saying what to do, and left the owner to work
//! out what was wrong. Here the window is a drawing of [`page`] alone, with
//! no state of its own to go stale; a part that needs something says what,
//! with the one button that does it; and every case is tested with no
//! window.

use crate::sync::backup::Day;
use crate::sync::{Both, How, Sort};

/// Soloist, Spotify's own player for this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Soloist {
    /// Never run here.
    Missing,
    /// Not running now.
    Stopped,
    /// Set up, but its program is nowhere it is looked for.
    Lost,
    /// Running.
    Running,
}

/// What plays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Play {
    /// The song.
    pub name: String,
    /// Its artists.
    pub by: String,
    /// Its album.
    pub album: String,
    /// Its cover's address.
    pub cover: String,
    /// Ms into it, at `when` (ms since 1970).
    pub at: u32,
    /// See [`Self::at`].
    pub when: u64,
    /// Its length, ms.
    pub long: u32,
    /// Whether it goes on.
    pub playing: bool,
}

/// A recording made a video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Video {
    /// Its file's name.
    pub file: String,
    /// When it was recorded or made (s since 1970).
    pub at: u64,
    /// Its length in bytes.
    pub size: u64,
}

/// What the owner chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The sound's kbit/s.
    pub kbps: u32,
    /// Synced as the X51v comes and as anything changes (else by hand).
    pub auto: bool,
    /// Changed on both sides.
    pub both: Both,
    /// The window shown when the X51v comes.
    pub open: bool,
    /// The kinds not wanted.
    pub off: Vec<Sort>,
    /// Where Spotify is heard (R861, R870).
    pub plays: Plays,
}

/// Where Spotify is heard (R861, the owner 2026-12-18: "there should be a
/// toggle on legacysync to play the music on the heaset or on pc").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plays {
    /// The X51v alone: Soloist plays into an output nobody hears.
    #[default]
    X51v = 0,
    /// This PC alone: the X51v gets no sound.
    Pc = 1,
    /// Both.
    Both = 2,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            kbps: 160,
            auto: true,
            both: Both::Keep,
            open: true,
            // (a card of songs is gigabytes: copied here once he says so)
            off: vec![Sort::Music],
            plays: Plays::X51v,
        }
    }
}

impl Settings {
    /// Read from their file's text; a line not known, or wrong, is left at
    /// what it starts as.
    #[must_use]
    pub fn read(text: &str) -> Self {
        let mut s = Self::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let _ = s.set(k.trim(), v.trim());
        }
        s
    }

    /// Their file's text.
    #[must_use]
    pub fn text(&self) -> String {
        let off: Vec<_> = self.off.iter().map(|s| s.name()).collect();
        format!(
            "kbps={}\nauto={}\nboth={}\nopen={}\noff={}\nplays={}\n",
            self.kbps,
            u8::from(self.auto),
            self.both as u8,
            u8::from(self.open),
            off.join(","),
            self.plays as u8
        )
    }

    /// One of them set; whether it was one, and could be.
    #[must_use]
    pub fn set(&mut self, k: &str, v: &str) -> bool {
        let n = v.parse::<u32>().ok();
        match (k, n) {
            ("kbps", Some(n @ (96 | 128 | 160 | 192))) => self.kbps = n,
            ("auto", Some(n @ 0..=1)) => self.auto = n == 1,
            ("both", Some(n @ 0..=2)) => {
                self.both = [Both::Keep, Both::X51v, Both::Pc][n as usize];
            }
            ("open", Some(n @ 0..=1)) => self.open = n == 1,
            ("plays", Some(n @ 0..=2)) => {
                self.plays = [Plays::X51v, Plays::Pc, Plays::Both][n as usize];
            }
            ("off", _) => {
                self.off = Sort::ALL
                    .into_iter()
                    .filter(|s| v.split(',').any(|w| w == s.name()))
                    .collect();
            }
            _ => return false,
        }
        true
    }

    /// `kind` wanted, or no longer.
    pub fn turn(&mut self, kind: Sort) {
        match self.off.iter().position(|&s| s == kind) {
            Some(i) => drop(self.off.remove(i)),
            None => self.off.push(kind),
        }
    }
}

/// What is known this moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The X51v's connection: seconds since it was here (0: it is).
    pub heard: Option<u64>,
    /// The Spotify app's id is kept (given once).
    pub app: bool,
    /// The sign-in's days left.
    pub days: Option<u64>,
    /// Soloist.
    pub soloist: Soloist,
    /// What plays.
    pub play: Play,
    /// The X51v finds this PC away from home too.
    pub away: bool,
    /// Its card in this PC: bytes free, and in all.
    pub card: Option<(u64, u64)>,
    /// Each kind, in [`Sort::ALL`]'s order, and its folder here.
    pub kinds: Vec<(How, String)>,
    /// Recordings made into videos, the newest first.
    pub videos: Vec<Video>,
    /// Started with Windows.
    pub start: bool,
    /// The settings.
    pub set: Settings,
    /// The output Soloist plays into unheard (R861), by its name.
    pub quiet: Option<String>,
    /// The id is being asked for.
    pub ask_id: bool,
    /// What went wrong last.
    pub wrong: String,
    /// The backups.
    pub backs: Backs,
    /// The X51v's battery, in percent, and whether it charges, if it said.
    pub battery: Option<(u8, bool)>,
    /// Its screen, as a picture's address, if it sent it.
    pub screen: Option<String>,
    /// A recording coming over the link (R894).
    pub receiving: Option<crate::recordings::Receiving>,
    /// Videos being made from recordings just received.
    pub making: u32,
    /// R894: the video being made now: per-mille done, seconds left.
    pub render: Option<(u32, Option<u64>)>,
}

/// The backups, as the page shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Backs {
    /// Each day kept, the newest first.
    pub days: Vec<Day>,
    /// They have a password.
    pub locked: bool,
    /// And this PC doesn't have it.
    pub shut: bool,
    /// What is being done, and how far it is.
    pub doing: Option<(&'static str, usize, usize)>,
    /// What was done last.
    pub said: String,
}

/// A row's lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    /// Working.
    On,
    /// Fine, nothing going on.
    Off,
    /// Needs the owner.
    Need,
}

/// One part of Spotify's on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its name.
    pub name: &'static str,
    /// The page's picture for it.
    icon: &'static str,
    /// Its state, in words.
    pub said: String,
    /// Its lamp.
    pub lamp: Lamp,
    /// Its button: what it asks, and its words.
    pub button: Option<(&'static str, &'static str)>,
}

/// The sign-in asked for again this many days before it ends.
pub const SOON: u64 = 14;

/// Spotify's parts, each with what it needs next.
#[must_use]
pub fn rows(s: &Seen) -> [Row; 3] {
    use Lamp::{Need, Off, On};
    let sign_in = (if s.app { "signin" } else { "askid" }, "Sign in");
    let (said, lamp, button) = match s.days {
        Some(0) => ("Sign-in ended".into(), Need, Some(sign_in)),
        Some(d) if d <= SOON => (
            format!(
                "Sign in again within {d} day{}",
                if d == 1 { "" } else { "s" }
            ),
            Need,
            Some(sign_in),
        ),
        Some(_) => ("Signed in".into(), On, None),
        None => ("Not signed in".into(), Need, Some(sign_in)),
    };
    let account = Row {
        name: "Account",
        icon: "con",
        said,
        lamp,
        button,
    };
    let (said, lamp, button) = match s.soloist {
        Soloist::Missing => (
            "Needs Spotify Soloist",
            Need,
            Some(("getsoloist", "Get it")),
        ),
        Soloist::Stopped => ("Soloist isn't running", Need, Some(("soloist", "Start"))),
        Soloist::Lost => (
            "soloist.exe not found: put it in Downloads",
            Need,
            Some(("getsoloist", "Get it")),
        ),
        Soloist::Running => ("Running on this PC", On, None),
    };
    [
        account,
        Row {
            name: "Player",
            icon: "mus",
            said: said.into(),
            lamp,
            button,
        },
        Row {
            name: "Away",
            icon: "clk",
            said: if s.away {
                "On, through Tailscale"
            } else {
                "Off"
            }
            .into(),
            lamp: if s.away { On } else { Off },
            button: None,
        },
    ]
}

/// `s` as a text of JSON's, its quotes with it.
/// `s` as a JSON string, for the window's messages.
#[must_use]
pub fn json_text(s: &str) -> String {
    text(s)
}

fn text(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            c if c < ' ' || ('\u{2028}'..='\u{2029}').contains(&c) => {
                o += &format!("\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn or_null(s: Option<String>) -> String {
    s.unwrap_or_else(|| "null".into())
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

/// A folder's names and sizes (a folder in it: -1) as the page takes them.
#[must_use]
pub fn folder(at: &str, items: &[(String, i64)]) -> String {
    let dir = list(items.iter().map(|(n, s)| format!("[{},{s}]", text(n))));
    format!("{{\"at\":{},\"dir\":{dir}}}", text(at))
}

/// What to do to have the X51v here, while it isn't.
fn how_to(s: &Seen) -> &'static str {
    match s.heard {
        None | Some(1..) => "Put the X51v in its dock, or turn its Wi-Fi on",
        Some(0) => "",
    }
}

/// Everything the page shows.
#[must_use]
pub fn page(s: &Seen) -> String {
    let here = s.heard == Some(0) || s.card.is_some();
    let kinds = list(Sort::ALL.iter().zip(&s.kinds).map(|(k, (how, place))| {
        let (word, more) = match how {
            How::Never => ("never", String::new()),
            How::Waiting => ("waiting", String::new()),
            How::Doing(k, n) => ("doing", format!(",\"k\":{k},\"n\":{n}")),
            How::Same { at, came, went } => (
                "same",
                format!(",\"at\":{at},\"came\":{came},\"went\":{went}"),
            ),
            How::No(why) => ("no", format!(",\"why\":{}", text(why))),
            How::Off => ("off", String::new()),
        };
        format!(
            "{{\"name\":\"{}\",\"how\":\"{word}\",\"place\":{}{more}}}",
            k.name(),
            text(place)
        )
    }));
    let rows = list(rows(s).iter().map(|r| {
        let button = r.button.map_or(String::new(), |(d, w)| {
            format!(",\"button\":\"{d}\",\"word\":\"{w}\"")
        });
        let lamp = match r.lamp {
            Lamp::On => "on",
            Lamp::Off => "off",
            Lamp::Need => "need",
        };
        format!(
            "{{\"name\":\"{}\",\"icon\":\"{}\",\"said\":{},\"lamp\":\"{lamp}\"{button}}}",
            r.name,
            r.icon,
            text(&r.said)
        )
    }));
    let videos = list(s.videos.iter().map(|v| {
        let f = text(&v.file);
        format!("{{\"file\":{f},\"at\":{},\"size\":{}}}", v.at, v.size)
    }));
    let p = &s.play;
    let play = format!(
        "{{\"name\":{},\"by\":{},\"album\":{},\"cover\":{},\"at\":{},\"when\":{},\"long\":{},\"playing\":{}}}",
        text(&p.name),
        text(&p.by),
        text(&p.album),
        text(&p.cover),
        p.at,
        p.when,
        p.long,
        p.playing
    );
    let o = &s.set;
    let set = format!(
        "{{\"kbps\":{},\"auto\":{},\"both\":{},\"open\":{},\"start\":{},\"plays\":{},\"quiet\":{}}}",
        o.kbps,
        u8::from(o.auto),
        o.both as u8,
        o.open,
        s.start,
        o.plays as u8,
        s.quiet.as_deref().map_or_else(|| "null".to_string(), text)
    );
    let card = s
        .card
        .map(|(free, all)| format!("{{\"free\":{free},\"all\":{all}}}"));
    // (R894) a recording coming over the link
    let inc = or_null(s.receiving.as_ref().map(|r| {
        format!(
            "{{\"name\":{},\"held\":{},\"size\":{},\"rate\":{},\"quiet\":{}}}",
            text(&r.name),
            r.held,
            r.size,
            r.rate,
            r.quiet
        )
    }));
    let b = &s.backs;
    let days = list(
        b.days
            .iter()
            .map(|d| format!("[{},{},{}]", d.when, d.files, d.size)),
    );
    let doing = b.doing.map_or(String::new(), |(w, k, n)| {
        format!(",\"doing\":\"{w}\",\"k\":{k},\"n\":{n}")
    });
    let backs = format!(
        "{{\"days\":{days},\"locked\":{},\"shut\":{},\"said\":{}{doing}}}",
        b.locked,
        b.shut,
        text(&b.said)
    );
    format!(
        "{{\"here\":{here},\"said\":{},\"battery\":{},\"screen\":{},\"card\":{},\"kinds\":{kinds},\"rows\":{rows},\"videos\":{videos},\"play\":{play},\"set\":{set},\"askid\":{},\"redirect\":{},\"wrong\":{},\"backs\":{backs},\"inc\":{inc},\"making\":{},\"render\":{}}}",
        text(how_to(s)),
        or_null(s.battery.map(|(b, dock)| format!("[{b},{dock}]"))),
        or_null(s.screen.as_deref().map(text)),
        or_null(card),
        s.ask_id,
        text(&crate::spotify::auth::redirect()),
        text(&s.wrong),
        s.making,
        or_null(
            s.render
                .map(|(p, left)| format!("[{p},{}]", left.map_or(-1, |l| l as i64)))
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spotify::json::Json;

    fn new_pc() -> Seen {
        Seen {
            heard: None,
            app: false,
            days: None,
            soloist: Soloist::Missing,
            play: Play::default(),
            away: false,
            card: None,
            backs: Backs::default(),
            kinds: vec![(How::Never, String::new()); 8],
            videos: vec![],
            start: false,
            set: Settings::default(),
            quiet: None,
            ask_id: false,
            wrong: String::new(),
            battery: None,
            screen: None,
            receiving: None,
            making: 0,
            render: None,
        }
    }

    /// A PC just set up: each part says what it needs, with its button; all
    /// set up, nothing is asked of the owner.
    /// The owner, 2026-12-17: "pressing start doesnt start soloist" (set
    /// up, but its program nowhere LegacySync looked): it says so and
    /// offers the download, not a Start that does nothing.
    #[test]
    fn a_soloist_that_cant_be_found_says_so_instead_of_start() {
        let s = Seen {
            soloist: Soloist::Lost,
            ..new_pc()
        };
        let player = &rows(&s)[1];
        assert!(player.said.contains("not found"), "{}", player.said);
        assert_eq!(player.button.unwrap().0, "getsoloist");
        let s = Seen {
            soloist: Soloist::Stopped,
            ..new_pc()
        };
        assert_eq!(rows(&s)[1].button.unwrap().0, "soloist");
    }

    #[test]
    fn each_part_says_what_it_needs() {
        let r = rows(&new_pc());
        assert_eq!(r[0].button.unwrap().0, "askid");
        assert_eq!(r[1].button.unwrap().0, "getsoloist");
        // the id known, the same button goes straight to the browser
        let s = Seen {
            app: true,
            ..new_pc()
        };
        assert_eq!(rows(&s)[0].button.unwrap().0, "signin");
        let s = Seen {
            app: true,
            days: Some(150),
            soloist: Soloist::Running,
            ..new_pc()
        };
        let r = rows(&s);
        assert!(r.iter().all(|r| r.lamp != Lamp::Need && r.button.is_none()));
    }

    /// The sign-in's last days, and its end.
    #[test]
    fn the_sign_in_is_asked_for_before_it_ends() {
        let days = |d| {
            rows(&Seen {
                days: Some(d),
                app: true,
                ..new_pc()
            })[0]
                .clone()
        };
        assert_eq!(days(SOON + 1).button, None);
        assert_eq!(days(SOON).button.unwrap().0, "signin");
        assert_eq!(days(1).said, "Sign in again within 1 day");
        assert_eq!(days(0).said, "Sign-in ended");
    }

    /// The page's text reads back as what was put in, whatever a song or a
    /// file is called.
    #[test]
    fn the_page_reads_back_whatever_the_names() {
        let odd = "a \"b\" \\ </script> \u{1}\n\u{2028} \u{e9}";
        let mut s = Seen {
            heard: Some(0),
            battery: Some((82, true)),
            card: Some((5, 9)),
            wrong: odd.into(),
            ..new_pc()
        };
        s.play.name = odd.into();
        s.kinds[3].0 = How::No(odd.into());
        s.kinds[4].0 = How::Doing(2, 7);
        s.kinds[5].0 = How::Same {
            at: 77,
            came: 1,
            went: 2,
        };
        s.videos.push(Video {
            file: odd.into(),
            at: 5,
            size: 6,
        });
        let t = page(&s);
        assert!(t.bytes().all(|b| b >= b' '));
        let j = Json::parse(&t).expect("the page's own reading of it");
        assert_eq!(j.get("play").unwrap().text("name"), odd);
        assert_eq!(j.text("wrong"), odd);
        assert!(page(&s).contains("\"battery\":[82,true]"));
        let k = j.list("kinds");
        assert_eq!(k.len(), 8);
        assert_eq!((k[3].text("why"), k[4].count("n")), (odd, 7));
        assert_eq!((k[5].text("name"), k[5].count("went")), ("Music", 2));
        assert_eq!(j.list("videos")[0].text("file"), odd);
        let j = Json::parse(&folder(odd, &[(odd.into(), -1), ("b".into(), 3)])).unwrap();
        assert_eq!((j.text("at"), j.list("dir").len()), (odd, 2));
    }

    /// Settings come back as they were; a damaged file is the first ones.
    #[test]
    fn settings_are_kept() {
        let mut s = Settings::default();
        s.turn(Sort::Music);
        s.turn(Sort::Tasks);
        for (k, v) in [
            ("kbps", "96"),
            ("auto", "0"),
            ("both", "1"),
            ("open", "0"),
            ("plays", "2"),
        ] {
            assert!(s.set(k, v), "{k}");
        }
        assert_eq!(Settings::read(&s.text()), s);
        assert_eq!(s.off, [Sort::Tasks]);
        for (k, v) in [
            ("kbps", "999"),
            ("auto", "3"),
            ("both", "-1"),
            ("what", "1"),
            ("open", "yes"),
            ("plays", "3"),
        ] {
            assert!(!s.set(k, v), "{k}={v}");
        }
        assert_eq!(Settings::read("kbps=\n\u{0}=\nauto"), Settings::default());
    }
}
