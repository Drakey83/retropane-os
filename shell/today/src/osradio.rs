//! Internet radio over the OS's Wi-Fi (R763, Windows Media Player's Open
//! URL; ADR-0041 S3c's sockets in the shell, as `rp-wifinet` proved them
//! on the X51v): [`rp_today::stream::Station`], host-tested, in one
//! `static` built at compile time (no stack frame ever holds its sockets'
//! buffers), reached from the Wi-Fi's pass (payloads in, packets out,
//! [`step`]) and from the music loop ([`read`]) without either holding
//! the other.

use rp_hal_pxa27x::rt;
pub use rp_today::stream::{Now, Why};
use rp_today::stream::{Station, TITLE_MAX};

use rp_app::synced::{self, Facts, Synced};
use rp_player::hub::Source;
use rp_player::live::{Do, Line as Hub, Live, Sight, When};

use crate::ostls::Line;

/// One connection's 16 KiB received: a second of a 128 kbit/s station
/// (the Wi-Fi's pass may come late by a loop's longest pass and the
/// stream plays on).
type Radio = Source<16384, Line>;
/// R1051: the side connection beside the station's (a cover, a list while
/// a station plays): the same client, a smaller window, the dock's second
/// pipe; what it sends is up to 4 KB a pass (R827: 512 bytes a pass
/// was 30 KB/s on any link). It has TLS only while the station doesn't want it (one session).
type Side =
    Station<{ if SPEED { 16_384 } else { 4096 } }, Line, { if SPEED { 8192 } else { 4096 } }>;
/// R1165: the speed test has the side connection, with room both ways.
const SPEED: bool = crate::osspeed::ON;
/// The room for one answer of LegacySync's (K12): a library page (about 8
/// KB), or a cover at the size the X51v shows.
const BODY_WORDS: usize = 8 * 1024;
/// R1051: the side connection's answer room (a song's cover: Deezer's
/// 250-pixel JPEGs are 8 to 20 KB).
const SIDE_BODY_WORDS: usize = 6 * 1024;
/// The words of the RAM pool [`give`] takes: the station, the answers' room
/// and TLS's relay (69 KB). In the pool, not the image's zeroed RAM: the
/// image must end a megabyte before the loader, where a game is read
/// (`xtask/src/size.rs` IMAGE_TAIL), and TLS's code took it past that.
pub const WORDS: usize = BODY_WORDS
    + SIDE_BODY_WORDS
    + (core::mem::size_of::<Radio>()
        + core::mem::size_of::<Side>()
        + core::mem::size_of::<rp_tls_relay::relay::Relay>())
        / 4
    + 12;
/// The answers' room ([`give`]). Never locked but inside [`R`]'s lock.
static BODY: rt::Global<&'static mut [u8]> = rt::Global::new(&mut []);
static R: Rad = Rad(rt::Global::new(None));

/// The station made in `words`, once, before the Wi-Fi's first pass.
/// `false`: too few of them.
// R1051 (kit 8's stack check: 78% of rp-today's stack, main's frame
// holding the side's station as it was made): its own frame, used once at
// the start and never under the loop's deepest path
#[inline(never)]
pub fn give(words: &'static mut [u32]) -> bool {
    let Some((body, rest)) = words.split_at_mut_checked(BODY_WORDS) else {
        return false;
    };
    let Some((side_body, rest)) = rest.split_at_mut_checked(SIDE_BODY_WORDS) else {
        return false;
    };
    SIDE_BODY.with(|b| *b = rp_hal_mem::words_as_bytes_mut(side_body));
    let rest = rp_hal_mem::words_as_bytes_mut(rest);
    let Some((radio, rest)) = rp_hal_mem::uninit_in::<Radio>(rest) else {
        return false;
    };
    let Some((side, rest)) = rp_hal_mem::uninit_in::<Side>(rest) else {
        return false;
    };
    let Some((relay, _)) = rp_hal_mem::uninit_in(rest) else {
        return false;
    };
    crate::ostls::give(relay);
    BODY.with(|b| *b = rp_hal_mem::words_as_bytes_mut(body));
    make_radio(radio);
    make_side(side);
    true
}

/// The station's connection made in its room ([`give`]): a frame of its
/// own, apart from the side's, so the two are never on the stack at once.
#[inline(never)]
fn make_radio(radio: &'static mut core::mem::MaybeUninit<Radio>) {
    let radio = Source::make(radio, Line::new());
    R.0.with(|r| *r = Some(radio));
}

/// R1051: the side connection made in its room ([`give`]).
#[inline(never)]
fn make_side(side: &'static mut core::mem::MaybeUninit<Side>) {
    let side = Station::make(side, Line::new(), true);
    S.with(|s| *s = Some(side));
}

/// R1051: the side connection's answer room ([`give`]).
static SIDE_BODY: rt::Global<&'static mut [u8]> = rt::Global::new(&mut []);

/// R1051: the side's answer room lent to `f` (a song's cover read into it
/// and handed out from it); taken out for `f`, put back after.
pub fn with_side_body<T>(f: impl FnOnce(&mut [u8]) -> T) -> T {
    let b = SIDE_BODY.with(core::mem::take);
    let r = f(b);
    SIDE_BODY.with(|x| *x = b);
    r
}

/// R1051: the side connection ([`Side`]), made with the station's.
static S: rt::Global<Option<&'static mut Side>> = rt::Global::new(None);
/// R1051: which pipe the relay's answer in flight is for (the side's).
static SIDE_ASKED: rt::Global<bool> = rt::Global::new(false);

fn side<T>(f: impl FnOnce(&mut Side) -> T) -> Option<T> {
    S.with(|s| s.as_deref_mut().map(f))
}

/// R1051: `url` read over the side connection, beside whatever the
/// station's has: the side's count as it opened ([`side_fetched`] reads
/// only that one), or `None` (it is busy, or `url` wants TLS while the
/// station has it).
#[must_use]
pub fn side_fetch(url: &[u8]) -> Option<u32> {
    // (the live screen goes on after: R827)
    crate::image::live::give_way();
    let tls = url.starts_with(b"https:");
    if tls && R.with(|r| r.station.wants_tls()) {
        return None;
    }
    side(|s| (!s.active() && s.open(url).is_ok()).then(|| s.connections())).flatten()
}

/// R1051: the side read's next bytes into `out` while it is still the one
/// [`side_fetch`] opened (`links`): how many, and where it stands; `None`:
/// let go, or taken by another.
pub fn side_fetched(links: u32, out: &mut [u8]) -> Option<(usize, Now)> {
    side(|s| {
        let now = s.now();
        let ours = s.connections() <= links.wrapping_add(1);
        (ours && now != Now::Idle).then(|| (s.read(out), now))
    })
    .flatten()
}

/// R1051: the side read let go of.
pub fn side_done() {
    let _ = side(Station::close);
}

/// R1051: whether the side connection is reading something.
#[must_use]
pub fn side_busy() -> bool {
    side(|s| s.active()).unwrap_or(false)
}

/// R827: the side connection's next bytes; a piece of at most 512 sent,
/// whole or not at all; where it stands and its count; whether it goes over
/// the dock.
pub fn side_read(out: &mut [u8]) -> usize {
    side(|s| s.read(out)).unwrap_or(0)
}

/// (as above)
pub fn side_tell(b: &[u8]) -> bool {
    side(|s| s.tell(b)).unwrap_or(false)
}

/// (as above)
pub fn side_at() -> (Now, u32) {
    side(|s| (s.now(), s.connections())).unwrap_or((Now::Idle, 0))
}

/// (as above)
pub fn side_docked() -> bool {
    side(|s| s.by_dock()).unwrap_or(false)
}

/// LegacySync's link (0: not up).
pub fn link_there() -> u32 {
    R.with(|r| Hub::there(r))
}

/// R827: whether its page wants the screen, when it said so anew.
pub fn screen_wanted() -> Option<bool> {
    ORG.with(|o| o.live.take_screen())
}

/// R827: the side connection opened on LegacySync's plain stream
/// `name`: its count.
pub fn raw_open(name: &str) -> Option<u32> {
    let mut to = [0u8; 240];
    let n = ORG.with(|o| {
        let n = o.url.iter().position(|&c| c == 0).unwrap_or(o.url.len());
        rp_player::plain::address(&o.url[..n], name, &mut to)
    })?;
    side(|s| (!s.active() && s.open(&to[..n]).is_ok()).then(|| s.connections())).flatten()
}

/// The station's one owner, lent under the lock.
struct Rad(rt::Global<Option<&'static mut Radio>>);

impl Rad {
    fn with<T>(&self, f: impl FnOnce(&mut Radio) -> T) -> T {
        self.0.with(|r| match r.as_deref_mut() {
            Some(st) => f(st),
            // given as the OS starts, or it never starts ([`give`])
            None => panic!("the station's room"),
        })
    }
}

/// The link's address and lease (Wi-Fi up), or none (Wi-Fi down).
pub fn link(mac: [u8; 6], lease: Option<rp_net::dhcp::Lease>) {
    if STATIONS.is_some() {
        CHECK.with(|c| c.linked = lease.is_some());
    }
    if SPEED {
        crate::osspeed::linked(lease.is_some());
    }
    R.with(|r| r.station.link(mac, lease));
    let _ = side(|s| s.link(mac, lease));
}

/// The joined network's web proxy (`None`: none), for the connections
/// after this one.
pub fn proxy(p: Option<rp_player::stream::Proxy>) {
    R.with(|r| r.station.set_proxy(p));
    let _ = side(|s| s.set_proxy(p));
}

/// A payload from the link into the stack. Never inlined: the stack's
/// frames are live only while it runs (rp-wifinet's measured rule).
#[inline(never)]
pub fn input(et: u16, p: &[u8], now: u64) {
    R.with(|r| r.station.input(et, p, now));
    // (each stack drops what isn't its own connection's: no reset sent)
    let _ = side(|s| s.input(et, p, now));
}

/// The stack's next packet into `pkt`: its link address, type, length.
#[inline(never)]
pub fn poll(now: u64, pkt: &mut [u8]) -> Option<([u8; 6], u16, usize)> {
    R.with(|r| r.station.poll(now, pkt))
        .or_else(|| side(|s| s.poll(now, pkt)).flatten())
}

/// What the stream's connection heard (R873/R875; `afresh`: counted
/// from now).
pub fn heard(afresh: bool) -> Option<rp_net::tcp::Heard> {
    R.with(|r| r.station.heard(afresh))
}

/// H1: the dock's relay link up or down: LegacySync's connection goes over
/// the cable while it is up (one open over it ends when it goes).
pub fn docked(up: bool) {
    let set = |p: &mut rp_player::dock::Pipe| {
        if up {
            p.docked = true;
        } else if p.docked {
            p.gone();
        }
    };
    R.with(|r| set(r.station.pipe()));
    let _ = side(|s| set(s.pipe()));
}

/// H1: whether the dock's link is up (LegacySync reachable without Wi-Fi).
#[must_use]
pub fn is_docked() -> bool {
    R.with(|r| r.station.pipe().docked)
}

/// H1: the pipe's next question for the relay into `out` (`poll`: a
/// stream's bytes asked for with none to send): its length.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn pipe_ask(out: &mut [u8], poll: bool) -> Option<usize> {
    // R1051: the two take turns (`rp_player::dock::take_turns`)
    let mut since = SINCE_SIDE.with(|l| *l);
    let behind = pipe_behind();
    let got = rp_player::dock::take_turns(
        &mut since,
        behind,
        out,
        |o| R.with(|r| r.station.pipe().ask(o, poll)),
        |o| side(|s| s.pipe().ask(o, poll)).flatten(),
    );
    SINCE_SIDE.with(|l| *l = since);
    let (n, was_side) = got?;
    SIDE_ASKED.with(|a| *a = was_side);
    Some(n)
}

/// R1098: more of the station waits at the PC than its last answer held
/// (asked for again at once, and before the side's).
#[must_use]
pub fn pipe_behind() -> bool {
    if SPEED && side(|s| s.pipe().behind()).unwrap_or(false) {
        return true;
    }
    R.with(|r| r.station.pipe().behind())
}

/// R1051: the station's questions to the relay since the side's last
/// (`rp_player::dock::take_turns`); [`SIDE_ASKED`] says whose answer is
/// awaited.
static SINCE_SIDE: rt::Global<u8> = rt::Global::new(1);

/// H1: the relay's answer to the pipe's question.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn pipe_answered(ok: bool, body: &[u8]) {
    if SIDE_ASKED.with(|a| core::mem::take(a)) {
        let _ = side(|s| s.pipe().answered(ok, body));
    } else {
        R.with(|r| r.station.pipe().answered(ok, body));
    }
}

/// Whether a station is wanted or playing.
#[must_use]
pub fn active() -> bool {
    R.with(|r| r.station.active()) || SPEED && side_busy()
}

/// Whether a station's sound plays (the Wi-Fi radio kept awake for it;
/// a connection open in silence, LegacySync's library or organizer, isn't).
#[must_use]
pub fn playing() -> bool {
    R.with(|r| r.playing())
}

/// Whether a screen recording's bites are going to LegacySync now (R894:
/// the Wi-Fi radio held awake for them, as for a stream, but never under a
/// headset's music).
#[must_use]
pub fn sending(now: u64) -> bool {
    ORG.with(|o| o.up.going(now)) || crate::osspeed::on_air() || crate::image::live::busy()
}

/// R1165: the side connection opened on LegacySync's plain stream for the
/// speed test's `way`, over Wi-Fi though docked if `air`. `false`: it is
/// busy, or LegacySync's address isn't known.
pub fn speed_open(way: rp_player::speed::Way, air: bool) -> bool {
    let mut to = [0u8; 240];
    let n = ORG.with(|o| {
        let n = o.url.iter().position(|&c| c == 0).unwrap_or(o.url.len());
        rp_player::speed::Speed::address(way, &o.url[..n], &mut to)
    });
    let Some(n) = n else { return false };
    side(|s| {
        let ok = !s.active() && s.open(&to[..n]).is_ok();
        if ok && air {
            s.by_air();
        }
        ok
    })
    .unwrap_or(false)
}

/// R1165: where the test's connection stands, which of the side's it is,
/// and whether it goes over the dock.
pub fn speed_at() -> (Now, u32, bool) {
    side(|s| (s.now(), s.connections(), s.by_dock())).unwrap_or((Now::Idle, 0, false))
}

/// R1165: a piece of the test's each way ([`rp_player::speed::Speed::step`]).
pub fn speed_piece(t: &mut rp_player::speed::Speed, now: u64) -> bool {
    side(|s| t.step(s, now)).unwrap_or(false)
}

/// Station `url` asked for, in place of any before.
///
/// # Errors
/// The URL can't be streamed.
pub fn open(url: &[u8]) -> Result<(), Why> {
    R.with(|r| r.open(url))
}

/// R1020: the directory's address `url` read over the connection, if
/// nobody has it (no station, no LegacySync): the connection's count as it
/// opened ([`fetched`] reads only that one), or `None`.
///
/// The organizer steps aside for it: refused now, the next ask finds the
/// connection let go (finding 44: LegacySync linked for seven minutes kept
/// Weather's hours, covers and the street map out, and nothing said so).
#[must_use]
pub fn fetch(url: &[u8]) -> Option<u32> {
    let (links, spare) = R.with(|r| {
        let links = (r.free() && !r.station.active() && r.station.open(url).is_ok())
            .then(|| r.station.connections());
        (links, r.spare())
    });
    if links.is_some() || spare {
        let was = READ.with(|x| x.replace(rt::ticks()));
        if links.is_none() && was.is_none() {
            let _ = rp_logln!(
                rp_hal_x51v::devices::RunLog,
                "legacysync: its connection asked for by a page: the organizer steps aside"
            );
        }
    }
    links
}

/// When a page or a picture last wanted the connection ([`fetch`]), or was
/// done with it: the organizer keeps off for [`APART`] after.
static READ: rt::Global<Option<u32>> = rt::Global::new(None);
/// Longer than the slowest asker's rest (2 s), so it finds the connection
/// free, and than the gap between a map's tiles, so the two never take
/// turns connecting (4 s, in ticks).
const APART: u32 = 13_000_000;

/// Whether the organizer keeps off the connection now.
fn read_first() -> bool {
    READ.with(|x| {
        *x = x.filter(|t| rt::ticks().wrapping_sub(*t) < APART);
        x.is_some()
    })
}

/// R1020: the directory's next bytes into `out` while the connection is
/// still the one [`fetch`] opened (`links`) and nobody else took it: how
/// many (0 while none came), and where it stands; `None`: it was taken,
/// dropped and asked again, or let go.
pub fn fetched(links: u32, out: &mut [u8]) -> Option<(usize, Now)> {
    R.with(|r| {
        let now = r.station.now();
        // (a second connection answered is a retry: the answer from its
        // start again, not ours to read on)
        let ours = r.free() && r.station.connections() <= links.wrapping_add(1);
        if !ours || now == Now::Idle {
            return None;
        }
        Some((r.station.read(out), now))
    })
}

/// R1040: the answers' room lent while nobody has the connection (no
/// LegacySync answers into it then): the cover the OS's finder reads.
/// Taken out for `f` (interrupts on meanwhile: Music's answer is read
/// in it), put back after.
pub fn with_body<T>(f: impl FnOnce(&mut [u8]) -> T) -> T {
    let b = BODY.with(core::mem::take);
    let r = f(b);
    BODY.with(|x| *x = b);
    r
}

/// R1020: the directory's read let go of (only while nobody else took
/// the connection).
pub fn fetch_done() {
    R.with(|r| {
        if r.free() {
            r.station.close();
            READ.with(|x| *x = Some(rt::ticks()));
        }
    });
}

/// The station stopped.
pub fn close() {
    R.with(Source::close);
}

/// Where the station is.
#[must_use]
pub fn now() -> Now {
    R.with(|r| r.station.now())
}

/// The station's name and its last song title into `name` and `title`:
/// their lengths.
pub fn names(name: &mut [u8; 48], title: &mut [u8; TITLE_MAX]) -> (usize, usize) {
    R.with(|r| {
        // LegacySync's song, where a station says its name and its song: the
        // artists and the title (the card, the lock and the notices show
        // these), cut where a letter begins
        if let Some(s) = r.song() {
            let cut = |s: &str, max: usize| s.floor_char_boundary(max);
            let (a, b) = (cut(s.by, name.len()), cut(s.name, title.len()));
            name[..a].copy_from_slice(&s.by.as_bytes()[..a]);
            title[..b].copy_from_slice(&s.name.as_bytes()[..b]);
            return (a, b);
        }
        // (the PC's own name is no station's: R940)
        if r.there() != 0 {
            return (0, 0);
        }
        let (n, t) = r.station.names();
        name[..n.len()].copy_from_slice(n);
        title[..t.len()].copy_from_slice(t);
        (n.len(), t.len())
    })
}

/// What the standby clock's line says of what streams (R136): LegacySync's
/// song's title, else the station's own name; its length.
pub fn shown(out: &mut [u8; TITLE_MAX]) -> usize {
    R.with(|r| {
        let s = match r.song() {
            Some(s) => s.name.as_bytes(),
            None if r.there() != 0 => b"",
            None => r.station.names().0,
        };
        let n = rp_app::words::cut(s, out.len());
        out[..n].copy_from_slice(&s[..n]);
        n
    })
}

/// LegacySync's connection opened for Music's library (K12), or let go
/// (`None`).
///
/// # Errors
/// The URL isn't its, or a station plays.
pub fn hub_open(url: Option<&[u8]>) -> Result<(), Why> {
    R.with(|r| match url {
        Some(u) => r.app_open(u),
        None => {
            r.app_close();
            Ok(())
        }
    })
}

/// The organizer kept the same as LegacySync's while this runs
/// (docs/design/legacysync-live.md).
struct Organizer {
    live: Live,
    when: When,
    /// LegacySync's address, as Music keeps it among the records, and the
    /// count of changes it was read at.
    url: [u8; 200],
    read: Option<u32>,
    open: bool,
    /// The battery as the connection of this number was told it.
    told: (u32, Option<(u8, bool)>),
    /// The connection told what this X51v can be asked for (R827).
    able: u32,
    /// The card's screen recordings sent to LegacySync (R842).
    up: rp_player::upload::Upload,
    /// R1119: the longest pass of the sending, and of its card reads' parts
    /// ([`Recs::most`]), ticks, since the last recording sent whole.
    up_pass: u32,
    up_most: [u32; 2],
    up_place: rp_today::program::FilePlace,
    /// A screen recording was being made at the last pass.
    recording: bool,
    /// R940, LegacySync's app: its setting (syncs only when asked), a sync
    /// asked for by hand and not done, the PC's name, when both were last
    /// the same, and what the app was last told of.
    by_hand: bool,
    asked: bool,
    name: rp_app::Text<{ synced::NAME }>,
    was_sure: bool,
    at: Option<(i32, u16)>,
    said: Option<Synced>,
    /// What waits, and the records and the PC's place it was counted at.
    waits: (
        Option<(u32, Option<rp_pim::store::Place>)>,
        Option<[u16; 4]>,
    ),
}

/// The card's `Recordings` folder, as [`rp_player::upload`] reads it:
/// the recording being made (`live`, its path) left out.
/// Where a game's demos lie on the card (the port's write folder's game).
const GAME_DEMOS: &str = "rp-xash/game/valve";
/// Where a game's input tapes lie (R624: beside the runner).
const GAME_TAPES: &str = "rp-xash";

struct Recs<'a> {
    card: &'a mut crate::image::Card,
    start: u32,
    live: Option<&'a [u8]>,
    /// The card's number, and where the recording being sent lies on it.
    id: u32,
    place: &'a mut rp_today::program::FilePlace,
    /// R1119: the longest of each part of a read, ticks: the card's own
    /// log settled, the bytes read.
    most: &'a mut [u32; 2],
}

impl rp_player::upload::Files for Recs<'_> {
    #[inline(never)]
    fn each(&mut self, f: &mut dyn FnMut(&[u8], u32)) {
        let live = self.live;
        let Ok(mut v) = rp_fat::AnyVolume::mount(&mut *self.card, self.start) else {
            return;
        };
        // a game's demo and tape first: they are on the PC before the
        // recording that names them, which is made a video as it lands
        // (one listing for all: one copy of its code in the image)
        // (the recordings' folder twice: an old program's tape lies there
        // too, and goes before the recording, R1351)
        let recs = rp_today::rec::FOLDER;
        for (k, folder) in [GAME_DEMOS, GAME_TAPES, recs, recs].into_iter().enumerate() {
            let _ = v.list(folder, &mut |name, dir, size| {
                let is_live = live.is_some_and(|l| {
                    l.ends_with(name) && l.len() > name.len() && l[l.len() - name.len() - 1] == b'/'
                });
                let tape = name.len() > 5 && name[name.len() - 5..].eq_ignore_ascii_case(b".rpop");
                if !dir
                    && !is_live
                    && (k < 2 || tape == (k == 2))
                    && rp_player::upload::sent_kind(name)
                {
                    f(name, u32::try_from(size).unwrap_or(0));
                }
            });
        }
    }

    #[inline(never)]
    fn read(&mut self, name: &[u8], at: u32, out: &mut [u8]) -> usize {
        let Ok(name) = core::str::from_utf8(name) else {
            return 0;
        };
        let mut path = [0u8; rp_player::upload::NAME + 24];
        let low = |x: &[u8]| {
            name.len() >= x.len() && name.as_bytes()[name.len() - x.len()..].eq_ignore_ascii_case(x)
        };
        let f = if low(b".dem") {
            GAME_DEMOS
        } else if low(b".rpin") {
            GAME_TAPES
        } else {
            rp_today::rec::FOLDER
        }
        .as_bytes();
        let n = f.len() + 1 + name.len();
        if n > path.len() {
            return 0;
        }
        path[..f.len()].copy_from_slice(f);
        path[f.len()] = b'/';
        path[f.len() + 1..n].copy_from_slice(name.as_bytes());
        let Ok(path) = core::str::from_utf8(&path[..n]) else {
            return 0;
        };
        let t0 = rt::ticks();
        rp_hal_x51v::cardsink::settle_sd();
        let t1 = rt::ticks();
        let got = self.place.read(
            &mut *self.card,
            self.start,
            self.id,
            path,
            u64::from(at),
            out,
        );
        let t2 = rt::ticks();
        for (m, t) in self
            .most
            .iter_mut()
            .zip([t1.wrapping_sub(t0), t2.wrapping_sub(t1)])
        {
            *m = (*m).max(t);
        }
        got
    }
}

static ORG: rt::Global<Organizer> = rt::Global::new(Organizer {
    live: Live::new(),
    when: When::new(),
    url: [0; 200],
    read: None,
    open: false,
    told: (0, None),
    able: 0,
    up: rp_player::upload::Upload::new(),
    up_pass: 0,
    up_most: [0; 2],
    up_place: rp_today::program::FilePlace::new(),
    recording: false,
    by_hand: false,
    asked: false,
    name: rp_app::Text::EMPTY,
    was_sure: false,
    at: None,
    said: None,
    waits: (None, None),
});

/// R940: how the records stand with the PC now.
fn synced_now(o: &mut Organizer, store: &rp_pim::store::Store<'_>) -> Synced {
    let (way, taken, linked) = R.with(|r| {
        (
            r.way(),
            r.elsewhere(),
            r.station.linked() || r.station.pipe().docked,
        )
    });
    let t = o.live.tally;
    let at = Some((store.changes(), t.had));
    if o.waits.0 != at {
        o.waits = (at, t.had.and_then(|h| store.moved_since(h)));
    }
    Synced {
        stage: synced::stage(&Facts {
            met: o.url[0] != 0,
            way,
            taken,
            net: linked,
            missed: o.when.missed(),
            waits: o.by_hand && !o.asked,
        }),
        sure: way.is_some() && o.live.sure(),
        waiting: o.waits.1,
        came: t.came,
        went: t.went,
        at: o.at,
        name: o.name,
    }
}

/// R940: after the organizer's pass: whether how it stands changed since
/// the app was last told (`clock`: the day and its minute). What waits is
/// counted only when the records changed.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn sync_news(store: &rp_pim::store::Store<'_>, clock: (i32, u16)) -> bool {
    ORG.with(|o| {
        let sure = o.live.sure();
        if core::mem::replace(&mut o.was_sure, sure) != sure && sure {
            o.at = Some(clock);
        }
        if o.asked && (sure || o.when.missed()) {
            o.asked = false;
        }
        R.with(|r| {
            // (a name only from the connection that is LegacySync's)
            if r.there() != 0 {
                let n = r.station.names().0;
                if n != o.name.get() {
                    o.name = rp_app::Text::of(&n[..n.len().min(synced::NAME)]);
                }
            }
        });
        let now = synced_now(o, store);
        let news = o.said != Some(now);
        o.said = Some(now);
        news
    })
}

/// R1225: the name of the PC LegacySync is on, as its page has it; empty
/// till it has said it.
pub fn pc_name() -> rp_app::Text<{ synced::NAME }> {
    ORG.with(|o| o.name)
}

/// R940: the app's question answered into `out`; `go`: sync now.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn sync_asked(go: bool, out: &mut [u8]) -> Option<usize> {
    let said = ORG.with(|o| {
        if go {
            o.asked = true;
            o.live.again();
            o.when.soon();
        }
        // (nothing told yet: the records are still being read)
        o.said.unwrap_or_default()
    });
    out.get_mut(..synced::LEN)?.copy_from_slice(&said.record());
    Some(synced::LEN)
}

/// The organizer's pass, its records loaded: the connection opened and let
/// go as [`When`] says, what came taken and what is asked sent. `card`: the
/// card's number; `battery`: its level, and whether on the dock's power.
/// `true`: LegacySync changed records.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn organizer(
    now: u64,
    battery: Option<(u8, bool)>,
    awake: bool,
    store: &mut rp_pim::store::Store<'_>,
    card: u32,
    recs: (&mut crate::image::Card, u32, Option<&[u8]>, bool),
) -> bool {
    ORG.with(|o| {
        if o.read != Some(store.changes()) {
            o.read = Some(store.changes());
            let was = core::mem::replace(&mut o.url, [0; 200]);
            rp_app::menu::load_from(store, b"Music link", &mut o.url);
            if o.url != was {
                o.up.forget();
            }
            let mut set = [0];
            rp_app::menu::load_from(store, b"LegacySync", &mut set);
            o.by_hand = set[0] == 1;
        }
        let n = o.url.iter().position(|&c| c == 0).unwrap_or(o.url.len());
        if n == 0 {
            return false;
        }
        let url = &o.url[..n];
        R.with(|r| {
            // R940: set to sync only when asked, it is opened only for that
            let wanted = !o.by_hand || o.asked;
            let open = wanted && o.when.step(Sight {
                now,
                net: r.station.linked(),
                dock: battery.is_some_and(|b| b.1),
                awake,
                open: r.live(),
                there: r.live() && r.there() != 0,
                settled: o.live.settled()
                    && o.up.sending().is_none()
                    && !crate::image::live::busy(),
                changes: store.changes(),
            });
            // R1046: the radio's station list first: the organizer gives
            // way while it is read (its records keep: it opens after)
            // (and any page's or picture's read, begun or asked for: opened
            // over one it cut it off, which was the hours' first miss)
            let open = open
                && !crate::osdir::wants()
                && !read_first()
                && (r.live() || !r.elsewhere());
            let t = rt::ticks();
            if open && !r.live() {
                let _ = r.live_open(url);
            } else if !open && r.live() {
                r.live_close();
            }
            if r.live() != o.open {
                o.open = r.live();
                let _ = rp_logln!(
                    rp_hal_x51v::devices::RunLog,
                    "legacysync: the organizer's connection {} at {now} ms",
                    if o.open { "opened" } else { "let go" }
                );
            }
            // (Music's or the player's connection serves as well)
            crate::image::slow_piece("LegacySync's connection opened or let go", t);
            let t = rt::ticks();
            if wanted {
                o.live.step(r, store, card, now);
            }
            crate::image::slow_piece("the organizer's records", t);
            // R895 (kit 61ca29de: Spotify cutting out on the speaker and the
            // headset while a recording came over the same connection, its
            // bites beside the stream's): a recording waits while a stream
            // plays, music first; it goes on from where it stood after.
            // And while music goes to a headset (today-0180: a card song on
            // the A50 at level 17, 0.5-0.7 s behind again and again, while
            // 155919 came over Wi-Fi in the same minutes)
            let (c, start, live, rest) = recs;
            // (one just made: offered at the next chance, no wait)
            if core::mem::replace(&mut o.recording, live.is_some()) && live.is_none() {
                o.up.look();
            }
            // R1119: its bites only while nothing but the living sky moves
            // and no pen is down (`rest`): never in a movement's frame
            if rest && !r.playing() && !crate::image::hs_music() {
                let have = o.live.take_have();
                let t0 = rt::ticks();
                o.up.step(
                    r,
                    have,
                    &mut Recs {
                        card: c,
                        start,
                        live,
                        id: card,
                        place: &mut o.up_place,
                        most: &mut o.up_most,
                    },
                    now,
                );
                o.up_pass = o.up_pass.max(rt::ticks().wrapping_sub(t0));
                crate::image::slow_piece("a recording's sending", t0);
                if o.up.taken() > 0 {
                    // R1119: 41 ms of each pass went here (kit 18), and
                    // nothing said on what
                    let us = |t: u32| u64::from(t) * 4 / 13;
                    let [settle, read] = core::mem::take(&mut o.up_most).map(us);
                    let pass = us(core::mem::take(&mut o.up_pass));
                    let _ = rp_logln!(
                        rp_hal_x51v::devices::RunLog,
                        "legacysync: its longest pass {pass} us; at most {settle} us the log's writes settled, {read} us the card read (R1119)"
                    );
                    let _ = rp_logln!(
                        rp_hal_x51v::devices::RunLog,
                        "legacysync: a screen recording sent whole to the PC at {now} ms (R842)"
                    );
                }
            }
            let to = (r.there(), battery);
            if to.0 != 0 && to.0 != o.able && Hub::ask(r, &Do::Able(rp_player::ABLE_SCREEN)) {
                o.able = to.0;
            }
            if to.0 != 0
                && to != o.told
                && let Some((level, dock)) = battery
                && Hub::ask(r, &Do::Battery { level, dock })
            {
                o.told = to;
            }
        });
        o.live.changed()
    })
}

/// LegacySync asked, in `rp_hublink`'s words; `false`: it can't be.
pub fn hub_ask(words: &str) -> bool {
    R.with(|r| r.ask(words))
}

/// The answer waited for, once it is in: its length (four bytes) and its
/// bytes from `from` as far as `out` has room, or why not. `None`: none
/// waited for, or not in yet.
pub fn hub_answer(from: usize, out: &mut [u8]) -> Option<Result<usize, usize>> {
    R.with(|r| {
        let (a, n, head) = match r.answer()? {
            Ok(n) => (Ok(()), n, 4),
            Err(n) => (Err(()), n, 0),
        };
        let from = if head == 0 { 0 } else { from.min(n) };
        let k = (n - from).min(out.len().saturating_sub(head));
        if head > 0 {
            // (an answer is at most BODY's 32 KB)
            out.get_mut(..4)?.copy_from_slice(&(n as u32).to_le_bytes());
        }
        BODY.with(|b| out[head..head + k].copy_from_slice(&b[from..from + k]));
        Some(a.map(|()| head + k).map_err(|()| k))
    })
}

/// A player key while LegacySync plays ([`Source::key`]).
pub fn key(k: rp_player::hub::Key) -> bool {
    R.with(|r| r.key(k))
}

/// What LegacySync plays into `out`: how much, and whether it has paused.
pub fn song(out: &mut [u8]) -> (usize, bool) {
    R.with(|r| {
        r.song().map_or((0, false), |s| {
            (s.line(out).unwrap_or(0), s.there && !s.playing)
        })
    })
}

/// What plays, if it was said since last asked: its line into `out`.
pub fn hub_state(out: &mut [u8]) -> Option<usize> {
    R.with(|r| {
        let s = r.state()?.as_bytes();
        out.get_mut(..s.len())?.copy_from_slice(s);
        Some(s.len())
    })
}

/// The station held (paused) or let go on.
pub fn hold(on: bool) {
    R.with(|r| r.hold(on));
}

/// The station's next sound into `out`: how much.
#[inline(never)]
pub fn read(out: &mut [u8]) -> usize {
    R.with(|r| BODY.with(|b| r.read(out, b)))
}

/// The station moved on (the Wi-Fi's pass, each time round).
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn step(now: u64, mut draw: Option<&mut dyn FnMut() -> [u8; 32]>) {
    crate::ostls::tick(now);
    // R1051: the one TLS session is the station's when it wants it: a
    // side read over TLS gives way (asked again by its owner later)
    if R.with(|r| r.station.wants_tls()) && side(|s| s.wants_tls()).unwrap_or(false) {
        let _ = rp_logln!(
            rp_hal_x51v::devices::RunLog,
            "radio: the side read gave TLS to the station at {now} ms (R1051)"
        );
        side_done();
    }
    R.with(|r| {
        BODY.with(|b| {
            let d = draw
                .as_mut()
                .map(|f| &mut **f as &mut dyn FnMut() -> [u8; 32]);
            r.step(now, d, b);
        });
    });
    if R.with(|r| r.station.went_plain()) {
        let _ = rp_logln!(
            rp_hal_x51v::devices::RunLog,
            "radio: the station goes on without TLS at {now} ms (R1084, R1106)"
        );
    }
    let _ = side(|s| {
        let d = draw
            .as_mut()
            .map(|f| &mut **f as &mut dyn FnMut() -> [u8; 32]);
        s.step(now, d);
    });
    // R943: an ask to LegacySync gone unanswered and its connection made
    // again, said (today-0189's failed search said only didn't answer)
    // (the dock and Wi-Fi said by their own lines around it)
    static STALLS: rt::Global<u16> = rt::Global::new(0);
    let n = R.with(|r| r.stalls());
    if STALLS.with(|s| core::mem::replace(s, n)) != n {
        let _ = rp_logln!(
            rp_hal_x51v::devices::RunLog,
            "hub: unanswered 8 s, made again ({n})"
        );
    }
    // R1033 (today-0243: the dial's pages asked five times and none came,
    // with nothing in the log to say whether the link was ever up): the
    // link's state said each time it changes
    static LINK: rt::Global<u8> = rt::Global::new(0);
    let l = R.with(|r| r.link());
    if LINK.with(|s| core::mem::replace(s, l)) != l {
        let _ = rp_logln!(
            rp_hal_x51v::devices::RunLog,
            "hub: link {l:#x} at {now} ms (1 LegacySync's, 2 connected, 4 asked, 8 answered)"
        );
    }
    if STATIONS.is_some() {
        check(now);
    }
    if SPEED {
        crate::osspeed::step(now);
    }
}

/// The device's stream check, unattended (`RP_TODAY_STATION_TEST`, test
/// images only): these stations, by spaces, 30 s each once Wi-Fi has an
/// address, their sound read and dropped (silent), and each one's times,
/// bytes and end written to the log. The saved network is joined as any
/// day (Wi-Fi turned on by the check).
const STATIONS: Option<&str> = option_env!("RP_TODAY_STATION_TEST");

/// A check's station: its place in [`STATIONS`], when it was asked for,
/// when its first sound came, the bytes so far.
struct Check {
    at: usize,
    asked: u64,
    first: Option<u64>,
    bytes: u32,
    linked: bool,
    /// Wi-Fi asked for.
    powered: bool,
}

/// Whether the check wants Wi-Fi turned on now (once, 8 s after start).
pub fn check_wants_wifi(now_ms: u64) -> bool {
    CHECKING && now_ms > 8_000 && CHECK.with(|c| !core::mem::replace(&mut c.powered, true))
}

/// Whether this is the stations' test build.
pub const CHECKING: bool = STATIONS.is_some() || SPEED;

/// Whether the check is done at `now_ms`: every station had its turn, or no
/// network came in four minutes (said). The image goes back to the loader:
/// nobody is there to press it (an unattended test ends by itself).
pub fn check_over(now_ms: u64) -> bool {
    const NO_NETWORK_MS: u64 = 240_000;
    if crate::osspeed::over() {
        return true;
    }
    let Some(all) = STATIONS else { return false };
    CHECK.with(|c| {
        if !c.linked && now_ms > NO_NETWORK_MS {
            let _ = rp_logln!(
                rp_hal_x51v::devices::RunLog,
                "station check: no network by {now_ms} ms"
            );
            return true;
        }
        all.split(' ').nth(c.at).is_none()
    })
}

static CHECK: rt::Global<Check> = rt::Global::new(Check {
    at: 0,
    asked: 0,
    first: None,
    bytes: 0,
    linked: false,
    powered: false,
});

#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
fn check(now: u64) {
    const EACH_MS: u64 = 30_000;
    let mut buf = [0u8; 512];
    CHECK.with(|c| {
        let Some(url) = STATIONS.and_then(|s| s.split(' ').nth(c.at)) else {
            return;
        };
        if !c.linked {
            return;
        }
        if c.asked == 0 {
            c.asked = now.max(1);
            let got = open(url.as_bytes());
            let _ = rp_logln!(
                rp_hal_x51v::devices::RunLog,
                "station check {}: {url} asked at {now} ms: {got:?}",
                c.at
            );
            return;
        }
        // (a pass's worth: four times a 320 kbit/s stream's rate)
        for _ in 0..8 {
            let n = read(&mut buf);
            if n == 0 {
                break;
            }
            c.bytes = c.bytes.saturating_add(n as u32);
            c.first.get_or_insert(now);
        }
        let state = self::now();
        let failed = matches!(state, Now::Failed(_));
        if failed || now.wrapping_sub(c.asked) > EACH_MS {
            let _ = rp_logln!(
                rp_hal_x51v::devices::RunLog,
                "station check {}: {} B, first sound after {:?} ms, in {} ms, ended {state:?}",
                c.at,
                c.bytes,
                c.first.map(|t| t - c.asked),
                now - c.asked
            );
            close();
            *c = Check {
                at: c.at + 1,
                asked: 0,
                first: None,
                bytes: 0,
                linked: true,
                powered: true,
            };
        }
    });
}
