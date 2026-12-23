//! What the X51v asks of Spotify, done on the PC: library pages, covers,
//! and what to play, through whichever of Spotify's two doors does it (the
//! Web API or Soloist on this PC).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rp_hublink::{Do, Kind};

use super::auth::{self, Account};
use super::http;
use super::library::{self, Find, List, Row};
use crate::sync::live::Shared;

use super::player::{Playing, Socket, commands, now_ms, safe_uri};

/// An answer for the X51v: its kind and its bytes.
pub type Said = Option<(Kind, Vec<u8>)>;

/// Spotify for one X51v. Asks come from threads of their own (a page takes
/// its time; a pause never waits for it).
pub struct Service {
    /// LegacySync's folder (the sign-in).
    dir: PathBuf,
    /// Soloist's folder (its port).
    soloist: PathBuf,
    account: Mutex<Option<Account>>,
    /// The pages last handed over: a song tapped in a list without a URI
    /// of its own (liked songs, a search) plays on through that list.
    pages: Mutex<Vec<Vec<Row>>>,
    /// The owner's playlists and when they were read (a search of playlists
    /// looks in them first).
    own: Mutex<Option<(Instant, Vec<Row>)>>,
    /// Commands for Soloist's thread.
    to: Mutex<Vec<String>>,
    playing: Mutex<(Playing, u32)>,
    /// The X51v's connections open now, and when the last one ended (s
    /// since 1970; 0: none yet).
    links: AtomicU32,
    left: AtomicU64,
    /// The sound's kbit/s.
    /// Where Spotify is heard (R861).
    plays: std::sync::atomic::AtomicU8,
    /// The switch moved while it played: 1 asked, 2 the old Soloist gone.
    again: std::sync::atomic::AtomicU8,
    kbps: AtomicU32,
    /// The organizer, kept the same as the X51v runs.
    live: Arc<Shared>,
    /// The X51v's battery as it said it last, and on the dock's power.
    battery: Mutex<Option<(u8, bool)>>,
    /// The X51v's screen recordings coming over the link (R842).
    incoming: Mutex<crate::recordings::Incoming>,
    /// Internet radio's stations and their sleeves (R1013, R1014).
    radio: crate::radio::Directory,
    /// R1022: the station played here for the X51v, if one is.
    station: Arc<crate::radio::play::Radio>,
}

/// Pages remembered.
const PAGES: usize = 8;

/// The most of the owner's playlists looked in, and for how long they are
/// kept.
const OWN: u32 = 400;
const OWN_FOR: Duration = Duration::from_secs(300);

/// The longest cover fetched from Spotify (its 300 px files run 10-70 KB).
const COVER: usize = 1 << 20;
/// The longest cover handed to the X51v: its answers fit 32 KB with the
/// part headers (R871).
pub const COVER_SENT: usize = 30_000;

/// The hosts a cover is fetched from: Spotify's own, so the X51v's
/// connection is never a way to anything else.
const COVERS: [&str; 4] = [
    "i.scdn.co",
    "mosaic.scdn.co",
    "image-cdn-ak.spotifycdn.com",
    "image-cdn-fa.spotifycdn.com",
];

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// The service over LegacySync's folder and Soloist's.
    #[must_use]
    pub fn new(dir: PathBuf, soloist: PathBuf) -> Self {
        let videos = crate::recordings::videos()
            .map(|v| v.join("RetroPane"))
            .unwrap_or_else(|_| dir.join("videos"));
        Self {
            dir,
            soloist,
            account: Mutex::new(None),
            pages: Mutex::new(Vec::new()),
            own: Mutex::new(None),
            to: Mutex::new(Vec::new()),
            playing: Mutex::new((Playing::default(), 0)),
            links: AtomicU32::new(0),
            left: AtomicU64::new(0),
            kbps: AtomicU32::new(160),
            plays: std::sync::atomic::AtomicU8::new(0),
            again: std::sync::atomic::AtomicU8::new(0),
            live: Arc::default(),
            battery: Mutex::new(None),
            incoming: Mutex::new(crate::recordings::Incoming::new(videos)),
            radio: crate::radio::Directory::default(),
            station: Arc::default(),
        }
    }

    /// An X51v's connection opened, or ended.
    pub fn here(&self, on: bool) {
        if on {
            self.links.fetch_add(1, Ordering::SeqCst);
            // (it says where its organizer stands at each connection)
            self.live.afresh();
        } else {
            self.left.store(auth::now(), Ordering::SeqCst);
            if self.links.fetch_sub(1, Ordering::SeqCst) == 1 {
                self.live.afresh();
            }
        }
    }

    /// The organizer's side of the connection.
    #[must_use]
    pub const fn live(&self) -> &Arc<Shared> {
        &self.live
    }

    /// The recordings taken whole and done with since last asked (R894's
    /// notice), and whether each one's video was made.
    #[must_use]
    pub fn recordings_done(&self) -> Vec<(String, bool)> {
        lock(&self.incoming).take_done()
    }

    /// A recording coming over the link from the X51v (R894), and how
    /// many videos are being made from recordings taken whole.
    #[must_use]
    pub fn receiving(&self) -> (Option<crate::recordings::Receiving>, u32) {
        let i = lock(&self.incoming);
        (i.receiving(), crate::recordings::making())
    }

    /// The battery of the X51v that is here, in percent, and whether it is on
    /// the dock's power.
    #[must_use]
    pub fn battery(&self) -> Option<(u8, bool)> {
        (self.heard() == Some(0)).then(|| *lock(&self.battery))?
    }

    /// Seconds since an X51v was here (0: it is now; `None`: not yet).
    #[must_use]
    pub fn heard(&self) -> Option<u64> {
        if self.links.load(Ordering::SeqCst) > 0 {
            return Some(0);
        }
        match self.left.load(Ordering::SeqCst) {
            0 => None,
            t => Some(auth::now().saturating_sub(t)),
        }
    }

    /// The sound's kbit/s.
    #[must_use]
    pub fn kbps(&self) -> Option<u32> {
        Some(self.kbps.load(Ordering::SeqCst))
    }

    /// The sound from now on at `kbps`.
    pub fn set_kbps(&self, kbps: u32) {
        self.kbps.store(kbps, Ordering::SeqCst);
    }

    /// Where Spotify is heard ([`Plays`](crate::desk::Plays) as a number).
    #[must_use]
    pub fn plays(&self) -> u8 {
        self.plays.load(Ordering::SeqCst)
    }

    /// Spotify heard from now on where `plays` says (R861).
    pub fn set_plays(&self, plays: u8) {
        self.plays.store(plays, Ordering::SeqCst);
    }

    /// Soloist is about to be started again with other options while it
    /// plays (the switch moved): the song goes on from the new one, which
    /// would otherwise come up silent and not Spotify's active device.
    pub fn resume_after_restart(&self) {
        self.again.store(1, Ordering::SeqCst);
    }

    /// The sign-in read again at the next ask (a new one was made).
    pub fn signed_in(&self) {
        *lock(&self.account) = None;
    }

    /// `f` with the signed-in account.
    fn with<T>(&self, f: impl FnOnce(&mut Account) -> Result<T, String>) -> Result<T, String> {
        let mut a = lock(&self.account);
        let mut acc = match a.take() {
            Some(acc) => acc,
            None => Account::open(&self.dir)?,
        };
        // (kept only if it worked: after a refusal the next ask reads the
        // sign-in again, and a new one may be there)
        let r = f(&mut acc);
        if r.is_ok() {
            *a = Some(acc);
        }
        r
    }

    /// The library page `query` names, as the X51v's lines.
    ///
    /// # Errors
    /// No such list, not signed in, or Spotify refused.
    pub fn page(&self, query: &str) -> Result<String, String> {
        // the radio's (R1014): no Spotify sign-in needed
        if query.starts_with("r=") {
            return self.radio.page(query);
        }
        let (list, from) = List::asked(query).ok_or("no such list")?;
        self.list(&list, from)
    }

    /// `uri` added to `to`, and the page of that list it is on: seen there,
    /// not only said to be (a playlist grows at its end, the liked songs at
    /// their top).
    fn add(&self, uri: &str, to: &str) -> Result<String, String> {
        let (how, path, body, list) = library::added(uri, to).ok_or("not a song to keep")?;
        self.with(|a| match how {
            "PUT" => a.put(&path, &body),
            _ => a.post(&path, &body),
        })?;
        let from = if matches!(list, List::Playlist(_)) {
            let j = self.with(|a| a.get(&list.path(0)))?;
            library::last_page(list.rows(&j).1)
        } else {
            0
        };
        self.list(&list, from)
    }

    /// `list`'s page from row `from`, as the X51v's lines.
    fn list(&self, list: &List, from: u32) -> Result<String, String> {
        let j = self.with(|a| a.get(&list.path(from)))?;
        let (mut rows, mut total) = list.rows(&j);
        if let (List::Search(Find::Playlists, words), 0) = (list, from) {
            // (the search's own are worth showing without them)
            let mut all = library::mine(&self.own_playlists().unwrap_or_default(), words);
            total += all.len() as u32;
            rows.retain(|r| !all.iter().any(|m| m.uri == r.uri));
            all.append(&mut rows);
            rows = all;
        }
        let text = library::lines(&rows, total, from, list.next(&j, from));
        let mut p = lock(&self.pages);
        if p.len() == PAGES {
            p.remove(0);
        }
        p.push(rows);
        Ok(text)
    }

    /// The owner's playlists, all of them (to [`OWN`]), read again once
    /// they are [`OWN_FOR`] old.
    fn own_playlists(&self) -> Result<Vec<Row>, String> {
        if let Some((at, rows)) = &*lock(&self.own)
            && at.elapsed() < OWN_FOR
        {
            return Ok(rows.clone());
        }
        let (mut all, mut from) = (Vec::new(), Some(0));
        while let Some(n) = from.filter(|&n| n < OWN) {
            let j = self.with(|a| a.get(&List::Playlists.path(n)))?;
            all.extend(List::Playlists.rows(&j).0);
            from = List::Playlists.next(&j, n);
        }
        *lock(&self.own) = Some((Instant::now(), all.clone()));
        Ok(all)
    }

    /// A cover's JPEG.
    ///
    /// # Errors
    /// Not a cover of Spotify's, or not to be had.
    fn cover(url: &str) -> Result<Vec<u8>, String> {
        let (host, path) = cover_at(url).ok_or("not a cover of Spotify's")?;
        let (status, b) = http::ask("GET", host, path, "", "")?;
        if status != 200 {
            return Err(format!("Spotify answered {status} for it"));
        }
        if b.len() > COVER || !b.starts_with(&[0xFF, 0xD8]) {
            return Err(format!("not a JPEG Music reads ({} bytes)", b.len()));
        }
        fitted_cover(&b)
    }

    /// `ask` done: what to send back (`None`: the state says it).
    #[must_use]
    pub fn answer(&self, ask: &Do<'_>) -> Said {
        let said = match *ask {
            Do::Page(q) => self.page(q).map(|t| Some((Kind::Page, t.into_bytes()))),
            Do::Cover(u) => match u.strip_prefix("radio:") {
                Some(id) => self.radio.sleeve(id),
                None => Self::cover(u),
            }
            .map(|b| Some((Kind::Cover, b))),
            // R1022: a station of the dial's, played here down the link
            Do::Play { uri, .. } if uri.starts_with("radio:") => {
                self.play_station(&uri["radio:".len()..]).map(|()| None)
            }
            Do::Play { uri, of } => {
                self.station.tune(None);
                self.play(uri, of).map(|()| None)
            }
            // (a station is live: no next, back, seek or modes; held and
            // let go by the X51v's own sound, which the link follows)
            Do::Pause
            | Do::Resume
            | Do::Next
            | Do::Prev
            | Do::Seek(_)
            | Do::Shuffle(_)
            | Do::Repeat(_)
                if self.station.on() =>
            {
                Ok(None)
            }
            Do::Add { uri, to } => self
                .add(uri, to)
                .map(|t| Some((Kind::Page, t.into_bytes()))),
            // (a damaged line is asked for again by what is known here)
            Do::Battery { level, dock } => {
                *lock(&self.battery) = Some((level, dock));
                return None;
            }
            Do::Stand { .. } | Do::Tail { .. } => return self.live.live().said(ask),
            // R842: a recording offered, and its bytes: what is held of it
            // (refused: all of it, so it isn't offered again)
            Do::Rec { name, size } => {
                let held = lock(&self.incoming).offered(name, size).unwrap_or(u32::MAX);
                return Some((Kind::Have, held.to_le_bytes().to_vec()));
            }
            Do::Bit { from, data } => {
                let held = lock(&self.incoming).bit(from, data)?;
                return Some((Kind::Have, held.to_le_bytes().to_vec()));
            }
            _ => {
                lock(&self.to).extend(commands(ask));
                Ok(None)
            }
        };
        said.unwrap_or_else(|why| Some((Kind::No, why.into_bytes())))
    }

    /// R1022: station `id` played here for the X51v, Spotify paused.
    fn play_station(&self, id: &str) -> Result<(), String> {
        let s = self.radio.station(id)?;
        lock(&self.to).extend(commands(&Do::Pause));
        log(&format!("radio: {} played here for the X51v", s.name));
        self.station.tune(Some(crate::radio::play::Tuned {
            id: s.id,
            url: s.url,
            name: s.name,
            ..crate::radio::play::Tuned::default()
        }));
        Ok(())
    }

    /// The station's sound for the link, if one is asked for (R1022).
    #[must_use]
    pub fn station_sound(&self) -> Option<crate::radio::play::Stream> {
        self.station.sound()
    }

    /// A count that moves when the link's sound is to come from elsewhere.
    #[must_use]
    pub fn sound_turn(&self) -> u32 {
        self.station.turn()
    }

    /// `uri` played, then on through `of` (an album's or a playlist's URI),
    /// or through the page it was on.
    fn play(&self, uri: &str, of: &str) -> Result<(), String> {
        if !safe_uri(uri) || !(of.is_empty() || safe_uri(of)) {
            return Err("not a song of Spotify's".into());
        }
        // a whole album or playlist: Soloist's own command
        let song = uri.starts_with("spotify:track:");
        let alone = |why: String| {
            let c = commands(&Do::Play { uri, of });
            if c.is_empty() { Err(why) } else { Ok(c) }
        };
        let cmds = if song {
            let body = play_body(uri, of, &lock(&self.pages));
            // R903 (the owner 2026-12-19: Garth Brooks picked, Tenacious D
            // played first): Soloist is made the active device only when
            // Spotify doesn't list it yet; "activate" on a listed Soloist
            // went on with what it last played before the Web API's play
            let listed = self
                .with(|a| Ok(soloist_id(&a.get("/v1/me/player/devices")?)))
                .ok()
                .flatten();
            if listed.is_none() {
                lock(&self.to).extend(
                    commands(&Do::Resume)
                        .into_iter()
                        .filter(|c| c.contains("activate")),
                );
                std::thread::sleep(Duration::from_millis(1500));
            }
            match self.with(|a| {
                let path = match soloist_id(&a.get("/v1/me/player/devices")?) {
                    Some(id) => format!("/v1/me/player/play?device_id={id}"),
                    None => return Err(not_a_device(lock(&self.playing).0.signed_in()).into()),
                };
                a.put(&path, &body)
            }) {
                Ok(()) => {
                    self.check_song(uri);
                    vec![]
                }
                // (the song in its album or playlist through Soloist is
                // better than silence; why said, R903)
                Err(why) => {
                    log(&format!(
                        "Spotify's play refused ({why}): {uri} in {of} through Soloist"
                    ));
                    // R929: Soloist's own play started the list at its top
                    // (the owner: "only able to select the top song"): the
                    // song asked for played by itself and the page after
                    let first = alone(why)?;
                    lock(&self.to).extend(first);
                    self.check_song(uri);
                    vec![]
                }
            }
        } else {
            alone("not playable".into())?
        };
        lock(&self.to).extend(cmds);
        Ok(())
    }

    /// R929: the song asked for is what plays: if Spotify plays another a
    /// moment after (the list from its top, the owner 2026-12-21), the song
    /// is played again by itself, with the songs after it on its page.
    fn check_song(&self, uri: &str) {
        std::thread::sleep(Duration::from_millis(1500));
        let now = self.with(|a| a.get("/v1/me/player/currently-playing"));
        let Ok(j) = now else {
            log(&format!("{uri}: what plays not read"));
            return;
        };
        if !playing_other(&j, uri) {
            log(&format!("{uri}: plays as asked"));
            return;
        }
        log(&format!(
            "{uri}: {} played instead; the song asked for played by itself",
            j.get("item").map_or("", |i| i.text("uri"))
        ));
        let body = play_body(uri, "", &lock(&self.pages));
        let r = self.with(|a| {
            let id = soloist_id(&a.get("/v1/me/player/devices")?).ok_or("Soloist not listed")?;
            a.put(&format!("/v1/me/player/play?device_id={id}"), &body)
        });
        if let Err(why) = r {
            log(&format!("{uri}: played again, refused ({why})"));
        }
    }

    /// What plays, as the X51v's line, and a count that moves as it
    /// changes.
    #[must_use]
    pub fn state(&self) -> (String, u32) {
        let p = lock(&self.playing);
        // R1022: a station played here is what plays
        let moved = p.1.wrapping_add(self.station.changes());
        match self.station.line() {
            Some(line) => (line, moved),
            None => (p.0.line(now_ms()), moved),
        }
    }

    fn set(&self, f: impl FnOnce(&mut Playing) -> bool) {
        let mut p = lock(&self.playing);
        if f(&mut p.0) {
            p.1 = p.1.wrapping_add(1);
        }
    }

    /// What Soloist left out of the song playing (its length, cover or
    /// album), asked of the Web API once a song (kit os-0041: no cover and
    /// no length on the X51v).
    fn fill_in(&self) {
        let (asked, uri) = {
            let mut p = lock(&self.playing);
            (p.0.to_look_up(), p.0.uri().to_string())
        };
        if let Some(path) = asked
            && let Ok(j) = self.with(|a| a.get(&path))
        {
            self.set(|p| p.looked_up(&uri, &j));
        }
    }

    /// Soloist's connection kept while `on` says so: its events taken in,
    /// the commands sent, opened again after it goes (a new port each
    /// start).
    pub fn run(&self, on: impl Fn() -> bool) {
        while on() {
            if let Ok(mut s) = Socket::soloist(&self.soloist) {
                // the Soloist started again for the switch: on with the song
                // (1: asked, the old one still here; 2: the old one gone)
                if self
                    .again
                    .compare_exchange(2, 0, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
                {
                    lock(&self.to).extend(commands(&Do::Resume));
                }
                // its own volume full: the X51v's sets the loudness (R872)
                lock(&self.to).insert(0, super::player::FULL_VOLUME.to_string());
                while on() {
                    let cmds = std::mem::take(&mut *lock(&self.to));
                    if cmds.iter().any(|c| s.send(c).is_err()) {
                        break;
                    }
                    match s.next(Duration::from_millis(30)) {
                        Ok(Some(m)) => {
                            if let Some(j) = super::json::Json::parse(&m) {
                                if super::player::turned_down(&j) {
                                    lock(&self.to).push(super::player::FULL_VOLUME.to_string());
                                }
                                self.set(|p| p.take(&j));
                                self.fill_in();
                            }
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
                self.set(|p| std::mem::take(p) != Playing::default());
                let _ = self
                    .again
                    .compare_exchange(1, 2, Ordering::SeqCst, Ordering::SeqCst);
            }
            // (nothing said to a Soloist that isn't there is kept for the
            // next one: a pause minutes late would surprise)
            lock(&self.to).clear();
            for _ in 0..20 {
                if on() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}

/// What the X51v shows when Spotify doesn't list Soloist (kit os-0041:
/// play did nothing while Soloist waited for its sign-in, which is one
/// pick of "LegacySync" in Spotify's own app).
#[must_use]
pub fn not_a_device(signed_in: bool) -> &'static str {
    if signed_in {
        "Soloist isn't among your Spotify devices"
    } else {
        "Sign Soloist in: pick LegacySync in Spotify on the PC"
    }
}

/// A cover's host and path, if it is Spotify's.
#[must_use]
pub fn cover_at(url: &str) -> Option<(&'static str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    let host = COVERS.iter().find(|h| **h == host)?;
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"/-_.".contains(&b);
    (path.bytes().all(safe) && !path.contains("..")).then_some((host, path))
}

/// The Web API's play: `uri` in its place in `of`, or with the songs after
/// it on the newest page that holds it.
#[must_use]
pub fn play_body(uri: &str, of: &str, pages: &[Vec<Row>]) -> String {
    if !of.is_empty() {
        return format!(r#"{{"context_uri":"{of}","offset":{{"uri":"{uri}"}}}}"#);
    }
    let rest = pages
        .iter()
        .rev()
        .find_map(|p| Some(&p[p.iter().position(|r| r.uri == uri)?..]))
        .unwrap_or(&[]);
    let mut uris: Vec<String> = rest
        .iter()
        .filter(|r| r.kind == 'S')
        .map(|r| format!("\"{}\"", r.uri))
        .collect();
    if uris.is_empty() {
        uris.push(format!("\"{uri}\""));
    }
    format!(r#"{{"uris":[{}]}}"#, uris.join(","))
}

/// R929: whether Spotify's "currently playing" `j` names a song other than
/// `uri` (nor `uri` relinked: its `linked_from`); nothing playing is not.
#[must_use]
pub fn playing_other(j: &super::json::Json, uri: &str) -> bool {
    j.get("item").is_some_and(|i| {
        let now = i.text("uri");
        !now.is_empty() && now != uri && i.get("linked_from").is_none_or(|l| l.text("uri") != uri)
    })
}

/// A line of what Spotify's plays did, in LegacySync's folder
/// (`spotify-log.txt`, started again past 1 MB): the window's own errors
/// are seen by no one.
pub(crate) fn log(line: &str) {
    use std::io::Write;
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let p = PathBuf::from(dir)
        .join("LegacySync")
        .join("spotify-log.txt");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
    {
        let _ = writeln!(f, "{} {line}", now_ms());
    }
}

/// Soloist's id among the account's devices: the one named LegacySync.
fn soloist_id(j: &super::json::Json) -> Option<String> {
    let id = j
        .list("devices")
        .iter()
        .find(|d| d.text("name") == DEVICE)?
        .text("id");
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_string())
}

/// Soloist's name in Spotify (`--device-name`).
pub const DEVICE: &str = "LegacySync";

/// A cover made the size Music shows it (`rp_app::kit::MUSIC_SLEEVE`,
/// 176 px) and under [`COVER_SENT`] (R871, the owner 2026-12-18: Spotify's
/// covers "dont always show up").
///
/// Rule 0. Spotify's 300 px files ran 10-70 KB and were handed over whole:
/// past the X51v's 32 KB answer they were cut and the cover lost, about
/// one song in three. A streaming client usually asks the server for a
/// size; Spotify offers only 64, 300 and 640. Ours makes it here, with the
/// X51v's own decoder (its area-averaging scale: the picture the X51v
/// would have made, at the PC's leisure) and the recorder's baseline
/// encoder in full colour (4:4:4: a cover's lettering keeps its colour
/// edges): every cover arrives, in about a third of the bytes over Wi-Fi,
/// and the X51v decodes a picture already its size.
///
/// # Errors
/// The JPEG didn't decode.
pub fn fitted_cover(jpeg: &[u8]) -> Result<Vec<u8>, String> {
    let side = rp_app::kit::MUSIC_SLEEVE;
    let mut d = rp_pim::jpeg::Decoder::sized(side, side);
    let mut acc = vec![0u32; d.words()];
    let mut at = 0;
    loop {
        match d.feed(&jpeg[at..], true, &mut acc) {
            Ok(rp_pim::jpeg::Progress::Done) => break,
            Ok(rp_pim::jpeg::Progress::More(n)) if n > 0 || at == 0 => at += n,
            Ok(rp_pim::jpeg::Progress::More(_)) => return Err("its JPEG ended early".into()),
            Err(e) => return Err(format!("its JPEG didn't decode ({e:?})")),
        }
    }
    let n = usize::from(side);
    let mut rgb = Vec::with_capacity(n * n * 3);
    for y in 0..n {
        for x in 0..n {
            let (r, g, b) = d.rgb(&acc, x, y);
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    // In full colour at quality 92: 1.7-2.5 levels off on average in
    // 10-16 KB (measured on the decoder's test pictures), under a quarter
    // of the X51v's 16-bit panel step (8 levels red and blue, 4 green);
    // 4:2:0, the encoder's video way, stayed 5 off even at quality 100
    Ok(jpeg_of(&rgb, n))
}

/// `rgb`, `n` by `n`, as the JPEG Music takes: the best quality that fits
/// [`COVER_SENT`] (a station's sleeve too, R1013).
#[must_use]
pub fn jpeg_of(rgb: &[u8], n: usize) -> Vec<u8> {
    let mut q = 92u8;
    loop {
        let out = crate::capture::jpeg::encode_full(rgb, n, n, q);
        if out.len() <= COVER_SENT || q <= 40 {
            return out;
        }
        q -= 8;
    }
}
