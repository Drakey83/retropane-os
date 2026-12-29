//! LegacySync's window (R786, ADR-0028): the picked look, B opening on the
//! drawn X51v, its function and design after ActiveSync's.
//!
//! The page is one text in this program, drawn by Windows' own web engine;
//! it holds no state but which page is open. Everything it shows comes from
//! `desk::page`, and everything pressed comes back as one line.

mod ball;
mod frame;
pub(crate) mod shell;
mod webview;
mod work;

use std::path::PathBuf;
use std::sync::Arc;

use crate::capture::crop::Cut;
use crate::capture::smaller::To;
use crate::desk::{self, Play, Seen, Settings, Soloist};
use crate::dock::Docked;
use crate::screen::Screen;
use crate::spotify::auth::{self, Kept};
use crate::spotify::player;
use crate::spotify::service::Service;
use crate::stream::home;
use crate::sync::{How, Sort};
use frame::Window;
use rp_hublink::{Do, State};
pub use shell::tell_owner;
use work::{Job, Work};

/// The page.
const PAGE: &str = include_str!("page.html");
const SETTINGS: &str = "settings.txt";

/// Where everything of LegacySync's is.
#[derive(Clone)]
struct Places {
    /// Its own files (the settings, the sign-in, how each side was left).
    own: PathBuf,
    /// The folders kept the same as the X51v's.
    docs: PathBuf,
    /// The videos.
    videos: PathBuf,
    /// A try-out in a folder of its own: no network, no real card.
    tried: Option<PathBuf>,
}

impl Places {
    fn find() -> Result<Self, String> {
        let made = |p: PathBuf| {
            std::fs::create_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok::<_, String>(p)
        };
        if let Some(t) = std::env::var_os("LEGACYSYNC_TRY").map(PathBuf::from) {
            return Ok(Self {
                own: made(t.join("own"))?,
                docs: made(t.join("docs"))?,
                videos: made(t.join("videos"))?,
                tried: Some(t),
            });
        }
        let own = std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?;
        Ok(Self {
            own: made(PathBuf::from(own).join("LegacySync"))?,
            docs: made(shell::documents()?.join("X51v"))?,
            videos: made(crate::recordings::videos()?.join("RetroPane"))?,
            tried: None,
        })
    }
}

/// The window, shown (`hidden`: its ball by the clock alone, as Windows
/// starts it) until it is told to end.
///
/// # Errors
/// This PC can't show it: why.
pub fn run(hidden: bool) -> Result<(), String> {
    let places = Places::find()?;
    let text = std::fs::read_to_string(places.own.join(SETTINGS)).unwrap_or_default();
    let set = Settings::read(&text);
    let soloist = player::soloist_folder().ok_or("no LOCALAPPDATA")?;
    let hub = Arc::new(Service::new(places.own.clone(), soloist));
    hub.set_kbps(set.kbps);
    hub.set_plays(set.plays as u8);
    // The Axim opens in Tiles in Explorer (R66).
    crate::tiles::watch();
    let data = places.own.join("page");
    let tried = places.tried.is_some();
    let docked = Arc::new(Docked::default());
    if !tried {
        // (before the page, and whether or not it ever shows: the dock's
        // internet is nothing's but the cable's to wait on, R1141)
        let (own, docked) = (places.own.clone(), docked.clone());
        std::thread::spawn(move || crate::dock::run(&own, &docked));
    }
    let desk = Desk {
        work: Work::start(places.clone(), &set, hub.live().clone()),
        hub,
        places,
        set,
        told: String::new(),
        ball: None,
        here: false,
        ask_id: false,
        serving: false,
        docked,
        screen: Arc::default(),
        looks: true,
    };
    frame::run(PAGE.to_string(), &data, Box::new(desk), hidden, tried)
}

/// The window's side of everything.
struct Desk {
    places: Places,
    set: Settings,
    hub: Arc<Service>,
    work: Work,
    /// What the page was told last.
    told: String,
    ball: Option<(bool, &'static str)>,
    here: bool,
    ask_id: bool,
    serving: bool,
    /// The X51v on the dock's cable.
    docked: Arc<Docked>,
    /// R827: the X51v's screen as it comes, and whether the page that shows
    /// it is the one open.
    screen: Arc<Screen>,
    looks: bool,
}

/// A page of the web's, or a file, shown by what the owner opens it with.
fn browse(url: &str) -> Result<(), String> {
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A folder (or a file in it, picked) shown in Explorer.
fn explorer(at: &std::path::Path, picked: bool) {
    let mut c = std::process::Command::new("explorer.exe");
    if picked {
        c.arg(format!("/select,{}", at.display()));
    } else {
        c.arg(at);
    }
    let _ = c.spawn();
}

impl Desk {
    /// Spotify served to the X51v, its word of failure kept for the page.
    fn serve(&mut self, to: &Window) {
        if self.serving || self.places.tried.is_some() {
            return;
        }
        self.serving = true;
        let (hub, own) = (self.hub.clone(), self.places.own.clone());
        let share = self.work.share();
        let (live, screen, h) = (
            self.hub.live().clone(),
            self.screen.clone(),
            to.handle() as usize,
        );
        std::thread::spawn(move || screen.run(&live, &|_| frame::hail(h)));
        std::thread::spawn(move || {
            let served = home::key(&own).and_then(|key| {
                home::address(&own, &key, None)?;
                home::run(&hub, &key, home::PORT, home::PROGRAM)
            });
            if let Err(why) = served {
                share.wrong(&format!("The X51v can't be served: {why}"));
            }
        });
    }

    fn seen(&self) -> Seen {
        let w = self.work.look();
        let kept = Kept::read(&self.places.own).ok();
        let (line, _) = self.hub.state();
        let inc = self.hub.receiving();
        let p = State::read(&line).unwrap_or_default();
        let kinds = Sort::ALL.iter().zip(&w.kinds).map(|(&k, how)| {
            let how = if self.set.off.contains(&k) {
                How::Off
            } else {
                how.clone()
            };
            let at = match k {
                Sort::Recordings => self.places.videos.clone(),
                k => self.places.docs.join(k.name()),
            };
            (how, at.display().to_string())
        });
        Seen {
            heard: if self.docked.here() {
                Some(0)
            } else {
                self.hub.heard()
            },
            app: kept.is_some(),
            days: kept.map(|k| k.days_left(auth::now())),
            soloist: match (w.soloist, w.soloist_here, w.soloist_found) {
                (true, ..) => Soloist::Running,
                (false, true, true) => Soloist::Stopped,
                (false, true, false) => Soloist::Lost,
                (false, false, _) => Soloist::Missing,
            },
            play: Play {
                name: p.name.into(),
                by: p.by.into(),
                album: p.album.into(),
                cover: p.cover.into(),
                at: p.at,
                when: player::now_ms() as u64,
                long: p.long,
                playing: p.playing,
            },
            away: home::away(&self.places.own),
            card: w.card.map(|c| c.1),
            kinds: kinds.collect(),
            videos: w.videos,
            start: w.start,
            set: self.set.clone(),
            quiet: w.quiet,
            ask_id: self.ask_id,
            wrong: w.wrong,
            backs: w.backs,
            battery: self.hub.battery(),
            receiving: inc.0,
            making: inc.1,
            render: crate::capture::rendering(),
        }
    }

    /// The settings used from now on, and kept.
    fn chosen(&self) {
        self.hub.set_kbps(self.set.kbps);
        // the switch moved: Soloist is started again on the other output
        // by the worker, and the song goes on from it
        let plays = self.set.plays as u8;
        if self.hub.plays() != plays {
            self.hub.set_plays(plays);
            if State::read(&self.hub.state().0).is_some_and(|p| p.playing) {
                self.hub.resume_after_restart();
            }
        }
        self.work.set(&self.set);
        let f = self.places.own.join(SETTINGS);
        if let Err(e) = std::fs::write(&f, self.set.text()) {
            self.work.share().wrong(&format!("{}: {e}", f.display()));
        }
    }

    /// The user signs in, in the browser; `id` is the Spotify app's.
    fn sign_in(&mut self, id: String) {
        let share = self.work.share();
        self.ask_id = id.len() != 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric());
        if self.ask_id {
            share.wrong("A client ID is 32 letters and digits, on your app's page");
            return;
        }
        let (own, hub) = (self.places.own.clone(), self.hub.clone());
        share.wrong("Sign in on the page that opened in your browser");
        std::thread::spawn(move || match auth::sign_in(&own, &id, browse) {
            Ok(()) => {
                hub.signed_in();
                share.wrong("");
            }
            Err(e) => share.wrong(&format!("Not signed in: {e}")),
        });
    }

    fn play(&self, d: &Do<'_>) {
        // (said back in the state, which the page shows)
        drop(self.hub.answer(d));
    }
}

impl frame::Desk for Desk {
    fn heard(&mut self, line: &str, to: &Window) {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "min" | "max" | "close" | "drag" | "top" => to.bar(verb),
            "ready" => {
                self.told.clear();
                self.serve(to);
            }
            "looks" => self.looks = rest == "1",
            "play" => self.play(&Do::Resume),
            "pause" => self.play(&Do::Pause),
            "next" => self.play(&Do::Next),
            "prev" => self.play(&Do::Prev),
            "sync" => self.work.ask(Job::Sync),
            "stop" => self.work.share().stop(),
            "backup" => self.work.ask(Job::BackUp),
            "putback" | "dropday" => {
                if let Ok(when) = rest.parse() {
                    self.work.ask(match verb {
                        "putback" => Job::PutBack(when),
                        _ => Job::Drop(when),
                    });
                }
            }
            "lock" => self.work.ask(Job::Lock(rest.into())),
            "unlock" => self.work.ask(Job::Unlock(rest.into())),
            "backups" => explorer(&self.places.docs.join("Backups"), false),
            "dir" => self.work.ask(Job::List(rest.into())),
            "get" => self.work.ask(Job::Get(rest.into())),
            "put" => {
                let files = shell::pick(to);
                if !files.is_empty() {
                    self.work.ask(Job::Put(rest.into(), files));
                }
            }
            "explorer" => {
                if let Some((card, _)) = self.work.look().card {
                    explorer(&card, false);
                }
            }
            "videos" => explorer(&self.places.videos, false),
            "place" => explorer(&self.places.docs, false),
            "video" => {
                let v = self.work.look().videos;
                if let Some(v) = rest.parse::<usize>().ok().and_then(|i| v.get(i)) {
                    let _ = browse(&self.places.videos.join(&v.file).display().to_string());
                }
            }
            "devsite" => drop(browse("https://developer.spotify.com/dashboard")),
            "getsoloist" => drop(browse(GET_SOLOIST)),
            "soloist" => self.work.ask(Job::Soloist),
            "render" => self.work.ask(Job::Render),
            // R1077: "from to left top width height name"
            "crop" => {
                let mut w = rest.splitn(7, ' ');
                let mut n = || w.next()?.parse::<u32>().ok();
                if let (Some(from), Some(to), Some(l), Some(t), Some(wide), Some(high)) =
                    (n(), n(), n(), n(), n(), n())
                    && let Some(name) = w.next()
                {
                    let cut = Cut {
                        from: from.into(),
                        to: to.into(),
                        window: [l, t, wide, high],
                    };
                    self.work.ask(Job::Crop(name.into(), cut));
                }
            }
            // R1270: "<MB, or best> <name>"
            "smaller" => {
                if let Some((to, name)) = rest.split_once(' ')
                    && let Some(to) = To::read(to)
                {
                    self.work.smaller(name.into(), to);
                }
            }
            // R1079: the videos ticked, by name
            "remake" => {
                let names: Vec<String> = rest
                    .split('|')
                    .filter(|n| !n.is_empty())
                    .map(Into::into)
                    .collect();
                if !names.is_empty() {
                    self.work.ask(Job::Remake(names));
                }
            }
            // the videos ticked on the page, by name ('|' is in no file's)
            "dropvideos" => {
                let names: Vec<String> = rest
                    .split('|')
                    .filter(|n| !n.is_empty())
                    .map(Into::into)
                    .collect();
                if !names.is_empty() {
                    self.work.share().drop_videos(&self.places.videos, &names);
                }
            }
            "askid" => {
                self.ask_id = true;
                to.tell("{\"page\":1}");
            }
            // R870: Spotify browsed on this PC, the same pages the X51v asks
            "spot" => {
                let (hub, share, q) = (self.hub.clone(), self.work.share(), rest.to_string());
                std::thread::spawn(move || {
                    let said = match hub.page(&q) {
                        Ok(t) => format!("\"text\":{}", desk::json_text(&t)),
                        Err(e) => format!("\"wrong\":{}", desk::json_text(&e)),
                    };
                    share.say(format!(
                        "{{\"spot\":{{\"q\":{},{said}}}}}",
                        desk::json_text(&q)
                    ));
                });
            }
            "spotplay" => {
                let (uri, of) = rest.split_once(' ').unwrap_or((rest, ""));
                self.play(&Do::Play { uri, of });
            }
            "signid" => self.sign_in(rest.into()),
            "signin" => match Kept::read(&self.places.own) {
                Ok(k) => self.sign_in(k.client().into()),
                Err(_) => self.ask_id = true,
            },
            "set" => {
                if let Some((k, v)) = rest.split_once(' ')
                    && self.set.set(k, v)
                {
                    self.chosen();
                }
            }
            "want" => {
                if let Some(&k) = Sort::ALL.iter().find(|k| k.name() == rest) {
                    self.set.turn(k);
                    self.chosen();
                }
            }
            "toggle" if rest == "open" => {
                self.set.open = !self.set.open;
                self.chosen();
            }
            "toggle" if rest == "start" => self.work.ask(Job::Start),
            _ => {}
        }
    }

    fn tick(&mut self, to: &Window) {
        for said in self.work.share().said() {
            to.tell(&said);
        }
        // R894 (2026-12-19): each recording taken whole and done with,
        // said in Windows' notice; the page's list of videos read again
        let done = self.hub.recordings_done();
        if let Some(text) = recordings_notice(&done) {
            to.notice(text.0, &text.1);
            self.work.ask(work::Job::Videos);
        }
        let s = self.seen();
        let here = s.heard == Some(0) || s.card.is_some();
        if here && !self.here && self.set.open && self.places.tried.is_none() {
            to.show();
        }
        self.here = here;
        let doing = s.kinds.iter().any(|k| matches!(k.0, How::Doing(..)));
        let tip = match (here, doing) {
            (_, true) => "LegacySync: synchronizing",
            (true, _) => "LegacySync: your X51v is connected",
            _ => "LegacySync: not connected",
        };
        if self.ball != Some((here, tip)) {
            to.ball(here, tip);
            self.ball = Some((here, tip));
        }
        // R827: the X51v sends its screen while this page shows it, no more
        self.hub.live().look(self.looks && to.open());
        if !to.seen() {
            return;
        }
        // (a song going on changes nothing but the clock, which the page
        // keeps by itself: told again when anything else does, or it jumps)
        let mut still = s.clone();
        let p = &mut still.play;
        (p.at, p.when) = if p.playing {
            (0, p.when.saturating_sub(p.at.into()) / 1500)
        } else {
            (p.at, 0)
        };
        let key = desk::page(&still);
        if key != self.told {
            to.tell(&desk::page(&s));
            self.told = key;
        }
    }

    fn live(&mut self, to: &Window) {
        if let Some(url) = self.screen.take() {
            to.tell(&format!("{{\"live\":\"{url}\"}}"));
        }
    }

    fn folders(&self) -> Vec<(&'static str, PathBuf)> {
        vec![("videos.legacysync", self.places.videos.clone())]
    }
}

/// Where Spotify gives its player out.
const GET_SOLOIST: &str = "https://developer.spotify.com/documentation";

/// Windows' notice for the recordings `done` (R894): its title, and its
/// words; none when there are none. A recording whose video couldn't be
/// made waits for Render.
fn recordings_notice(done: &[(String, bool)]) -> Option<(&'static str, String)> {
    let made: Vec<&str> = done.iter().filter(|d| d.1).map(|d| d.0.as_str()).collect();
    let left = done.len() - made.len();
    let name = |n: &str| n.trim_end_matches(".rpcap").to_string();
    match (made.as_slice(), left) {
        ([], 0) => None,
        ([one], 0) => Some((
            "Your recording's video is ready",
            format!(
                "{} came over from the X51v and was made a video. Open LegacySync to watch it",
                name(one)
            ),
        )),
        (m, 0) => Some((
            "Your recordings' videos are ready",
            format!(
                "{} recordings came over from the X51v and were made videos. Open LegacySync to watch them",
                m.len()
            ),
        )),
        (m, l) => Some((
            "A recording is here, ready to render",
            format!(
                "{l} recording{} came over from the X51v{}. Press Render now in Recordings to make {}",
                if l == 1 { "" } else { "s" },
                if m.is_empty() {
                    String::new()
                } else {
                    format!(", and {} made a video", m.len())
                },
                if l == 1 { "its video" } else { "their videos" }
            ),
        )),
    }
}

#[cfg(test)]
mod notice_tests {
    /// R894: what the user is told as a recording lands.
    #[test]
    fn a_recording_done_is_told_and_one_left_points_to_render() {
        assert_eq!(super::recordings_notice(&[]), None);
        let one =
            super::recordings_notice(&[("Screen Recording 2026-12-19 155919.rpcap".into(), true)])
                .unwrap();
        assert_eq!(one.0, "Your recording's video is ready");
        assert!(
            one.1
                .starts_with("Screen Recording 2026-12-19 155919 came over"),
            "{}",
            one.1
        );
        let left = super::recordings_notice(&[("a.rpcap".into(), false)]).unwrap();
        assert!(left.1.contains("Render now"), "{}", left.1);
    }
}
