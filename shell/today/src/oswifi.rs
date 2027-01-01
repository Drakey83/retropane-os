//! The OS's Wi-Fi (ADR-0041 S3, R681): the Wireless app's switch powers
//! the ACX100 by the OS's own sequence, the OS listens for networks a
//! channel at a time from its own loop, and joins the saved network's
//! strongest access point once a pass has heard every channel.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile powers Wi-Fi only from
//! its Wireless Manager, and its scan held the caller for the whole
//! dwell; Linux's mac80211 scans from a work queue and joins the first
//! good match. Here, measured on the X51v (wifinet-8, 2026-12-10): our
//! power-up takes 155 ms and the chip's bring-up 359 ms, done once at the
//! switch; the scan then never waits (each pass takes what the ring holds,
//! [`DWELL_MS`] a channel, one beacon interval and a margin), so the screen
//! keeps moving through all 11 channels (1.2 s); and the join goes to the
//! strongest access point of the saved network, heard on that pass,
//! instead of the first. The passphrase is read from the card only for the
//! join's secret and wiped at once; only the name and the passphrase's
//! length are ever logged.
//!
//! The parts proven on the X51v are `rp-wifinet`'s (the session, the
//! radio, the power sequences); this file is the order the OS runs them
//! in, the shell's loop calling [`Wifi::pass`] each time round.

use rp_app::radio::{Ask, Doze, Hop, Lock, Note};
use rp_drv_acx100::frame::{Bss, Protection};
use rp_drv_acx100::{Image, MAX_FRAME, Window, reg};
use rp_hal_pxa27x::{Mmio, rt};
use rp_hal_x51v::devices::RunLog;
use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared};
use rp_wifi::pool::Pool;
use rp_wifi::radio::{self, Beacons, Counts, Event, Out, Radio};
use rp_wifi::session::{Secret, Session};
use rp_wifi_x51v as board;

/// A channel's listen: one beacon interval (102.4 ms) and a margin. The
/// test images' 215 ms (two intervals) held the processor; this one
/// doesn't, so a channel missed is heard on the next pass.
pub const DWELL_MS: u64 = 110;
/// The join, the keys and the address must finish in this.
const UP_MS: u64 = 20_000;
/// The drivers' test, where every one of these is on: the X51v's run of it
/// is what switches them on in the OS.
const TEST: bool = option_env!("RP_TODAY_DRIVERS").is_some();
/// The last join's channel first (ADR-0041 R16, R1343). Off until the X51v
/// has joined right three times of three.
const LAST_FIRST: bool = TEST || option_env!("RP_TODAY_WIFI_LAST_FIRST").is_some();
/// The radio's own thread (R20). Off until the X51v has shown its line
/// wakes it; the emulator's build has it on, by the clock ([`LOOK`]).
pub const THREAD: bool = TEST || LOOK.is_some() || option_env!("RP_TODAY_WIFI_THREAD").is_some();
/// The goodbye waited for before the power goes (R17). Off until the X51v
/// has shown it heard.
const GOODBYE_WAITS: bool = TEST || option_env!("RP_TODAY_WIFI_GOODBYE").is_some();
/// Awake through a transfer coming in, whatever the setting (R18). Off until
/// the X51v has shown what it brings and costs.
const STAY_AWAKE: bool = TEST || option_env!("RP_TODAY_WIFI_STAY_AWAKE").is_some();
/// The most the goodbye is waited for: 60 ms (the chip tries a frame for
/// far less).
const GOODBYE: u32 = rt::TICK_HZ / 1000 * 60;
/// A beacon interval, 102.4 ms: a chip that dozes sends when it next wakes.
const BEACON: u32 = rt::TICK_HZ / 10_000 * 1024;
/// How long after a power-up the green light's pin is watched (R738),
/// and the most lines the watch writes: 30 s holds a scan and a join,
/// so both an idle chip and one with traffic are seen.
const LIGHT_WATCH_MS: u64 = 30_000;
/// The watch's switches counted at most (kit os-0041's log: a line each,
/// 90 lines of 94 Wi-Fi ones; now one line at the watch's end).
const LIGHT_LINES: u8 = 250;
/// Wi-Fi on and the saved network not heard: listen again after this
/// (Windows Mobile's preferred-network rescan is 60 s).
const RESCAN_MS: u64 = 60_000;
/// A join that failed: tried again after this.
const RETRY_MS: u64 = 5_000;
/// Joins of one access point tried again without a new scan (refused for
/// now, or a chip that fell silent) before the 5 s rest and a scan.
const AGAIN: u8 = 3;
/// The chip that failed to start, or to start again, is powered off and on
/// at most this many times in a row (an address since starts the count
/// again).
const CYCLES: u8 = 3;
/// Access points told to the app once a pass.
const HEARD: usize = 24;

/// The room the service takes from the OS's scratch: the two firmwares,
/// the download's read-back, the network file and the frames.
pub const ROOM: usize = 160 * 1024;
/// The end of it, for the frames the radio's thread takes off the chip
/// ([`rp_wifi::pool`]): never used before by anything but the store of
/// saved networks as it is read.
const POOL: usize = 64 * 1024;
const MAC_ROOM: usize = 64 * 1024;
const RADIO_ROOM: usize = 8 * 1024;
const BACK_WORDS: usize = 1024;
const NET_ROOM: usize = 1024;
// the network files read whole into it, one more byte to see one too long
const _: () = assert!(
    rp_wifi::manual::FILE < NET_ROOM
        && rp_wifi::proxy::FILE < NET_ROOM
        && rp_wifi::last::FILE < NET_ROOM
);
/// The joined network's level told to the app again once it has moved this
/// much (dBm): under half the width of a bar.
const LEVEL_STEP: u8 = 4;
/// Wi-Fi's power save kept on the card: one byte ([`Doze::byte`]).
const DOZE_PATH: &str = "RetroPane/wifi/power.bin";
/// The frame telling the access point to keep ours is gone this long after
/// it was given to the chip (the X51v's slices waited as long:
/// night-radios-rp-radios-5).
const HUSH_MS: u64 = 10;
/// *Auto* dozes this long after the OS's last exchange (a check, a ping)
/// or the address coming (wireless.md "Power save": each change is three
/// firmware commands and a frame, so a weather fetch's whole exchange
/// stays awake while every idle second dozes).
const DOZE_AFTER_MS: u64 = 2_000;
/// Kept awake this long by one thing: the log says by what.
const HELD_MS: u64 = 10_000;
/// Between the log's sums of what a joined Wi-Fi did (joined time).
const TALLY_MS: u32 = 60_000;
/// R866: the beacons each wake while a headset plays music Wi-Fi isn't
/// carrying (half a second; the access point keeps our frames for the 10
/// agreed at the join).
const DEEP_EVERY: u8 = 5;
// never past the listen interval the access point agreed to keep for
const _: () = assert!(DEEP_EVERY as u16 <= rp_drv_acx100::join::LISTEN);

/// Where the service is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// The chip powered down.
    Off,
    /// Listening on `ch` since `at` (ms).
    Scan { ch: u8, at: u64 },
    /// Joining since `at`.
    Join { at: u64 },
    /// Joined, with its address.
    Up,
    /// Nothing under way; listen again at `until` (`u64::MAX`: only when
    /// asked).
    Rest { until: u64 },
}

/// The OS's Wi-Fi.
pub struct Wifi {
    /// The chip's window while the chip is down.
    bus: Option<Mmio>,
    radio: Option<Radio<Mmio>>,
    session: Option<Session<'static>>,
    /// The network joined or joining.
    bss: Option<Bss>,
    /// The saved network's strongest access point heard this pass, and
    /// its level.
    best: Option<(Bss, u8)>,
    phase: Phase,
    room: &'static mut [u8],
    /// The frames' room while the radio is down (the radio has it else).
    pool: Option<Pool>,
    /// The saved networks' names (never a passphrase): `network.txt`'s,
    /// then the sealed store's (the app's JOIN).
    saved: [u32; SAVED],
    /// The firmware's revision, as its image names it (Wireless' details).
    firmware: [u8; 16],
    /// The power-up under way, a step a pass (R879): the next step, when
    /// it is due (ms), the fresh bytes for the address, and its start
    /// (ticks).
    powering: Option<(usize, u64, [u8; 32], u32)>,
    /// The loop's time in the power-up so far (us).
    power_held: u64,
    /// A network the app joined, kept until the generator seals it on the
    /// card (its passphrase wiped then).
    pending: Option<board::saved::Net>,
    /// A network the app forgot, until the card has it removed.
    forget: Option<([u8; 32], u8)>,
    /// The network joined first when heard (the one the app just joined).
    prefer: u32,
    /// The hidden network kept (the newest marked so): asked for by name on
    /// each channel of a pass, the only network ever probed for by name.
    hidden: Option<([u8; 32], u8)>,
    /// The channel this pass began on, if not 1, and the network last joined
    /// there: heard well on it, no other is listened to (ADR-0041 R16).
    first: Option<(u8, u32)>,
    /// The app waits for its list: the first pass is whole.
    whole: bool,
    /// Access points told to the app this pass.
    told: [[u8; 6]; HEARD],
    told_n: usize,
    sta: [u8; 6],
    counts: Counts,
    /// The green light's watch (R738): until when (ms), the pin word
    /// last seen and the lines left, so one run's log says whether the
    /// firmware blinks its pin.
    light: (u64, u32, u8),
    /// The watch's first and last switch (ms).
    light_at: (u64, u64),
    xid: u32,
    /// The join's seed for the rate chooser.
    seed: u32,
    /// When the join was answered, for the log.
    joined_at: Option<u64>,
    /// The joined network's web proxy, for the station once it's up.
    proxy: Option<rp_player::stream::Proxy>,
    /// When the join began.
    join_at: u64,
    /// The address the network gave (while [`Phase::Up`]).
    addr: [u8; 4],
    /// What the chip was told of Bluetooth on the air (R673; `None`
    /// since its bring-up).
    bt_air: Option<bool>,
    /// A Bluetooth search wants the air (R673); and the access point told
    /// to keep our frames for it, since when (ms).
    hush: bool,
    hushed: Option<u64>,
    /// R850's trial: the receive filter set to our network only.
    rx_ours: bool,
    /// The lease while [`Phase::Up`] (the connection check's router and
    /// name server).
    lease: Option<rp_net::dhcp::Lease>,
    /// The connection check under way ([`Ask::WifiCheck`]).
    check: Option<rp_net::check::Check>,
    /// The ping under way ([`Ask::WifiPing`]) and its last told replies.
    ping: Option<(
        rp_net::ping::Ping,
        [rp_net::ping::Reply; rp_net::ping::COUNT],
    )>,
    /// The joined access point's level when heard (the scan's).
    level: u8,
    /// The bars' level last told to the app, dBm (0: none).
    told_dbm: i8,
    /// The two firmware files' lengths in the room (the chip started again
    /// needs them, and the card may be busy).
    images: (u32, u32),
    /// Times the chip was powered off and on for not starting.
    cycles: u8,
    /// The strongest access point is joined from this time on (ms), and
    /// its joins tried again since the last address ([`AGAIN`]).
    not_before: u64,
    again: u8,
    /// The chip was started again because a whole pass heard nothing.
    deaf: bool,
    /// When the address was granted or last renewed (ms).
    up_at: u64,
    /// Power save as kept (read at power-up and on [`Ask::WifiDoze`]).
    doze: Doze,
    /// The association ID (power save gives it to the firmware).
    aid: u16,
    /// The address was granted: kept for the next join when the pass has
    /// the card (R888).
    keep_last: bool,
    /// When the OS's own exchange last ran or the address came (ms):
    /// *Auto* dozes [`DOZE_AFTER_MS`] after.
    busy_at: u64,
    /// Data coming in too fast to doze through.
    burst: radio::Burst,
    /// What keeps the radio awake, since when (ms), and whether the log
    /// said so.
    held: (&'static str, u64, bool),
    /// The minute's sums for the log.
    tally: Tally,
}

/// What Wi-Fi did while joined, since the log's last line (R1151).
#[derive(Default)]
struct Tally {
    last: u64,
    ms: u32,
    dozed: u32,
    /// The frames counted before it.
    taken: u32,
    ticks: u32,
}

impl Wifi {
    /// Wi-Fi as Today's Wireless card shows it (R665).
    #[optimize(size)]
    pub fn now(&self) -> rp_app::radio::WifiNow {
        use rp_app::radio::WifiNow;
        match (&self.bss, self.phase) {
            _ if !is_on() => WifiNow::Off,
            (Some(b), Phase::Up) => {
                let mut name = [0u8; 32];
                let n = b.name().len().min(32);
                name[..n].copy_from_slice(&b.name()[..n]);
                WifiNow::Joined {
                    name,
                    len: n as u8,
                    addr: self.addr,
                }
            }
            _ => WifiNow::Looking,
        }
    }
}

/// A poll's pause inside a chip command.
#[optimize(size)]
fn pause() {
    rt::delay_us(20);
    rt::check_in();
}

/// The card's files, as the OS reads and writes them (its own card
/// session): the Bluetooth bonds' trait, the same device key sealing both.
pub use rp_bt::bonds::Keep as Files;

/// Saved networks known: `network.txt`'s and the sealed store's.
const SAVED: usize = 1 + board::saved::MAX;

/// `(name, len)` as a name.
#[optimize(size)]
fn named(n: &([u8; 32], u8)) -> &[u8] {
    &n.0[..usize::from(n.1).min(32)]
}

/// `name` as `(name, len)`.
#[optimize(size)]
fn name_of(name: &[u8]) -> ([u8; 32], u8) {
    let mut s = [0u8; 32];
    let n = name.len().min(32);
    s[..n].copy_from_slice(&name[..n]);
    (s, n as u8)
}

/// A saved name's mark: FNV-1a, never 0 (an empty slot). The saved list
/// keeps marks, not names (R690: 297 B of the shell's RAM to 36): a mark
/// shared by a network not saved only has the OS try it and find no
/// passphrase for it (the store and `network.txt` are read by name).
#[optimize(size)]
fn tag(name: &[u8]) -> u32 {
    name.iter().fold(0x811C_9DC5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    }) | 1
}

/// The revision a firmware image names: "Rev " and the printable text after
/// it, 16 bytes at most, zero-padded; zeros if it names none.
#[optimize(size)]
fn revision(img: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    if let Some(at) = img.windows(4).position(|w| w == b"Rev ") {
        for (o, &b) in out.iter_mut().zip(&img[at..]) {
            if !(0x20..0x7F).contains(&b) {
                break;
            }
            *o = b;
        }
    }
    out
}

/// Whether `name` is saved.
#[optimize(size)]
fn is_saved(saved: &[u32], name: &[u8]) -> bool {
    saved.contains(&tag(name))
}

/// The sealed store opened with the device key, read into `room` and the
/// room wiped: `None` with no key or no file (nothing saved), or a file
/// that isn't ours.
#[optimize(size)]
fn open_store(files: &mut dyn Files, room: &mut [u8]) -> Option<board::saved::Store> {
    let key = rp_bt::bonds::device_key_read(files)?;
    let room = room.get_mut(..board::saved::FILE + 1)?;
    // decrypted in place (no copy on the join's deep path to the card)
    let got = files
        .read(board::saved::PATH, room)
        .and_then(|n| board::saved::Store::open_in(&key, &mut room[..n]));
    room.fill(0);
    got
}

/// More urgent than the loop (90) and the startup screen (88), less than a
/// film (86), the pen (85) and the sound (80): a frame waits on the chip for
/// a few milliseconds without harm, a picture's or a sound's time doesn't.
const PRIORITY: u8 = 87;
const _: () = assert!(rp_kernel_os::shell_priority_ok(PRIORITY));
/// The thread's stack: a frame's copy and nothing deeper.
pub const STACK_WORDS: usize = 1024;
/// The most frames the thread takes before it lets go of the lock.
const A_GO: u32 = 8;
/// The emulator's chip raises no line: its build looks this often instead,
/// so the thread, the pool and the lock run there as on the X51v.
const LOOK: Option<u32> = if option_env!("RP_TODAY_FILM_TWIN").is_some() {
    Some(rt::TICK_HZ / 200)
} else {
    None
};

/// The service, the loop's and its thread's by turns.
static SHARED: ShellShared<&'static mut Wifi> = ShellShared::new();
/// Whether the thread runs.
static RUNS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// The thread's wakes, and the frames it took off the chip.
static WOKEN: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

/// Frames wait in the pool the loop hasn't been called for, and when the
/// loop last found some (ticks; `None`: not since the radio came up).
static NEWS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static SERVED: rt::Global<Option<u32>> = rt::Global::new(None);
/// While frames keep coming the loop is back this often (ms), and goes on so
/// for [`FLOWS_MS`] after the last.
///
/// Rule 0. Windows CE wakes its network stack for each packet. Ours is woken
/// at once by the first after a quiet spell, so an answer isn't kept
/// waiting, and in a transfer takes what 5 ms brought in one round: one to
/// two full frames, the rate a window's acknowledgements go out at anyway.
/// Until 2026-12-31 it looked every 50 ms, where the chip holds 16 ms of a
/// download.
const FLOW_MS: u32 = 5;
const FLOWS_MS: u32 = 20;

/// Whether frames have come within [`FLOWS_MS`].
fn flows() -> bool {
    SERVED
        .with(|s| *s)
        .is_some_and(|at| rt::ticks().wrapping_sub(at) < FLOWS_MS * (rt::TICK_HZ / 1000))
}

/// Joined and dozing with nothing under way, its thread listening: the loop
/// needn't look for frames ([`still`]).
static STILL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Whether a joined Wi-Fi leaves the loop alone: a frame calls it
/// ([`calls`]), and the timers left (the beacon wanted every 1.4 s, the
/// address's renewal) are long.
///
/// Rule 0. The loop looked every 50 ms while Wi-Fi was on, 3 to 4 ms of the
/// processor each, for frames that mostly weren't there: Windows Mobile's
/// loop sleeps to the interrupt, and drew 33 mA less joined and idle. With a
/// line that calls it ours looks as seldom as with the radio off.
#[must_use]
pub fn still() -> bool {
    STILL.load(core::sync::atomic::Ordering::Relaxed)
}

/// The loop looking at what came, by itself or called: whether anything had.
fn seen() -> bool {
    let any = NEWS.swap(false, core::sync::atomic::Ordering::Relaxed);
    if any {
        SERVED.with(|s| *s = Some(rt::ticks()));
    }
    any
}

/// Whether the loop's sleep ends for a frame just come in: said once, so a
/// loop that can't serve it (Wi-Fi's turn resting after a fault) sleeps on.
#[must_use]
pub fn calls() -> bool {
    !flows() && seen()
}

/// How soon the loop is wanted back for frames (ms).
#[must_use]
pub fn soon() -> u32 {
    if flows() { FLOW_MS } else { u32::MAX }
}

/// The thread's looks a fault ended, and the last one's kind and pc (R847).
static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));

/// [`FAULTED`].
#[must_use]
pub fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
    FAULTED.with(|f| *f)
}

/// The service put in, before its thread starts.
pub fn put(w: &'static mut Wifi) {
    let _ = SHARED.put(w);
}

/// `f` with the service (`None`: a device without it), its thread kept out
/// meanwhile. Never from inside itself.
#[inline(always)]
pub fn with<R>(f: impl FnOnce(&mut Option<&mut Wifi>) -> R) -> R {
    let mut f = Some(f);
    match SHARED.with(|w| f.take().map(|f| f(&mut Some(&mut **w)))) {
        Some(Some(r)) => r,
        _ => match f.take() {
            Some(f) => f(&mut None),
            None => rp_image::crash(format_args!("wi-fi's service asked for twice")),
        },
    }
}

/// The radio's thread started on `stack`: woken by the chip's line, it takes
/// what has come in off the chip while the loop draws. Why not, when a part
/// is missing: the loop takes the frames itself, as before.
pub fn start(stack: &'static mut [u32]) -> Result<(), &'static str> {
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    let (Some(m), Some(line)) = (ShellMutex::new(), ShellEvent::new()) else {
        return Err("no events for it");
    };
    SHARED.attach(m);
    LINE.with(|l| *l = Some(line));
    if !rp_kernel_os::shell_line(board::WIFI_IRQ, line) {
        return Err("its line is taken");
    }
    rp_kernel_os::shell_spawn(
        PRIORITY,
        thread,
        0,
        stack,
        // its host: the radios' alone (the chip's socket)
        1 << rp_hal_pxa27x::hosts::Host::Radios as u8,
    )
    .map(|_| RUNS.store(true, core::sync::atomic::Ordering::Relaxed))
    .ok_or("no thread for it")
}

/// The chip's line, as its thread waits for it.
static LINE: rt::Global<Option<ShellEvent>> = rt::Global::new(None);

extern "C" fn thread(_: usize) -> ! {
    let Some(line) = LINE.with(|l| *l) else {
        rp_image::crash(format_args!("the radio's thread without its line"))
    };
    loop {
        // (a guarded unit, R847: a fault ends this look, not the thread; the
        // frames then wait for the loop)
        let n = match SHARED.with_guarded(|w| w.fetch()) {
            Some(Some(n)) => n,
            Some(None) => {
                let what = rt::guarded_fault();
                FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some(what)));
                0
            }
            None => 0,
        };
        rp_hal_pxa27x::hosts::close();
        WOKEN.with(|w| *w = (w.0.wrapping_add(1), w.1.wrapping_add(n)));
        if n > 0 {
            NEWS.store(true, core::sync::atomic::Ordering::Relaxed);
        }
        if n < A_GO {
            let _ = line.wait(LOOK.map(|t| rt::ticks().wrapping_add(t)));
        }
    }
}

impl Wifi {
    /// What has come in, off the chip and into the pool: how many frames.
    fn fetch(&mut self) -> u32 {
        self.radio.as_mut().map_or(0, |r| r.fetch(A_GO))
    }

    /// What the radio's thread did since the last line, for the run log.
    #[inline(never)]
    #[optimize(size)]
    fn tell_pool(r: &Radio<Mmio>) {
        let Some(p) = r.pool() else {
            return;
        };
        let (woken, took) = WOKEN.with(core::mem::take);
        let _ = rp_logln!(
            RunLog,
            "wi-fi: its thread woke {woken} times and took {took} frames; the pool held {} at most, {} looks found it full",
            p.most,
            p.full
        );
    }

    /// The service, the chip down, with `room` ([`ROOM`] bytes) and the
    /// chip's window `bus`.
    #[optimize(size)]
    pub fn new(room: &'static mut [u8], bus: Mmio) -> Self {
        let (room, pool) = room.split_at_mut(room.len().saturating_sub(POOL));
        Self {
            pool: Pool::new(pool),
            bus: Some(bus),
            radio: None,
            session: None,
            bss: None,
            best: None,
            phase: Phase::Off,
            room,
            saved: [0; SAVED],
            firmware: [0; 16],
            powering: None,
            first: None,
            whole: false,
            power_held: 0,
            pending: None,
            forget: None,
            prefer: 0,
            hidden: None,
            told: [[0; 6]; HEARD],
            told_n: 0,
            sta: [0; 6],
            counts: Counts::default(),
            xid: 0,
            seed: 0,
            joined_at: None,
            proxy: None,
            join_at: 0,
            addr: [0; 4],
            bt_air: None,
            hush: false,
            hushed: None,
            rx_ours: false,
            light: (0, 0, 0),
            light_at: (0, 0),
            lease: None,
            check: None,
            ping: None,
            level: 0,
            told_dbm: 0,
            images: (0, 0),
            cycles: 0,
            not_before: 0,
            again: 0,
            deaf: false,
            up_at: 0,
            doze: Doze::Auto,
            aid: 0,
            keep_last: false,
            busy_at: 0,
            burst: radio::Burst::default(),
            held: ("", 0, false),
            tally: Tally {
                last: 0,
                ms: 0,
                dozed: 0,
                taken: 0,
                ticks: 0,
            },
        }
    }

    /// Power save as kept on the card (none or damaged: *Auto*).
    fn doze_kept(files: &mut dyn Files) -> Doze {
        let mut b = [0u8; 2];
        match files.read(DOZE_PATH, &mut b) {
            Some(1) => Doze::of(b[0]),
            _ => Doze::Auto,
        }
    }

    /// Wi-Fi on the band, for Bluetooth's coexistence (R673): `None` off,
    /// `Some(0)` on and looking on every channel, `Some(c)` joining or
    /// joined on channel `c`.
    #[optimize(size)]
    pub fn air(&self) -> Option<u8> {
        if self.radio.is_none() {
            return None;
        }
        match (self.phase, &self.bss) {
            (Phase::Join { .. } | Phase::Up, Some(b)) => Some(b.channel),
            _ => Some(0),
        }
    }

    /// Looking for a network it knows, or joining one: the air is wanted
    /// (R815).
    pub fn joining(&self) -> bool {
        self.radio.is_some()
            && match self.phase {
                Phase::Join { .. } => true,
                Phase::Scan { .. } => self.saved.iter().any(|&s| s != 0),
                // heard, waiting for the generator
                Phase::Rest { .. } => self.best.is_some(),
                Phase::Off | Phase::Up => false,
            }
    }

    /// R850's trial: the receive filter to our network only, or the
    /// firmware's own; set once per change.
    #[inline(never)]
    #[optimize(size)]
    pub fn trial_rx(&mut self, ours: bool) {
        if self.rx_ours == ours {
            return;
        }
        let Some(r) = self.radio.as_mut() else {
            return;
        };
        self.rx_ours = ours;
        let got = r.rx_ours_only(ours);
        let _ = rp_logln!(RunLog, "wi-fi: ours-only {ours}: {}", got.is_ok());
    }

    /// A Bluetooth search wants the air or not (R673), every pass: while it
    /// does, the access point keeps our frames and nothing of ours is sent
    /// (a data frame says awake).
    pub fn hush(&mut self, on: bool) {
        self.hush = on;
    }

    /// Whether joined, and whether quiet for a search at `now` (the frame
    /// that said so gone).
    pub fn quiet(&self, now: u64) -> (bool, bool) {
        let up = self.phase == Phase::Up;
        let quiet = self
            .hushed
            .is_some_and(|t| now.saturating_sub(t) >= HUSH_MS);
        (up, up && quiet)
    }

    /// Bluetooth's radio powered or not (R673): the chip's combo mode
    /// follows, set once per change. (Out of line: the loop and a game's
    /// start share one copy, Game Mode's line.)
    #[inline(never)]
    #[optimize(size)]
    pub fn bluetooth(&mut self, on: bool) {
        if self.bt_air == Some(on) {
            return;
        }
        let Some(r) = self.radio.as_mut() else {
            return;
        };
        self.bt_air = Some(on);
        let got = r.share_air(on);
        let _ = rp_logln!(
            RunLog,
            "wi-fi: combo mode {} for Bluetooth on the air: {got:?}",
            if on { "on" } else { "off" }
        );
    }

    /// The address file read into the network scratch (`None`: not on
    /// the card).
    fn read_manual<'r>(
        room: &'r mut [u8],
        files: &mut dyn Files,
    ) -> (&'r mut [u8; rp_wifi::manual::FILE], Option<usize>) {
        let r = &mut room[MAC_ROOM + RADIO_ROOM..MAC_ROOM + RADIO_ROOM + NET_ROOM];
        let n = files.read(rp_wifi::manual::PATH, &mut r[..=rp_wifi::manual::FILE]);
        let f = <&mut [u8; rp_wifi::manual::FILE]>::try_from(&mut r[..rp_wifi::manual::FILE]);
        let Ok(f) = f else {
            unreachable!("NET_ROOM holds the file")
        };
        if n.is_none() {
            f.fill(0);
        }
        (f, n)
    }

    /// The proxies' file read into the network scratch (`None`: not on
    /// the card).
    fn read_proxies<'r>(
        room: &'r mut [u8],
        files: &mut dyn Files,
    ) -> (&'r mut [u8; rp_wifi::proxy::FILE], Option<usize>) {
        let r = &mut room[MAC_ROOM + RADIO_ROOM..MAC_ROOM + RADIO_ROOM + NET_ROOM];
        let n = files.read(rp_wifi::proxy::PATH, &mut r[..=rp_wifi::proxy::FILE]);
        let f = <&mut [u8; rp_wifi::proxy::FILE]>::try_from(&mut r[..rp_wifi::proxy::FILE]);
        let Ok(f) = f else {
            unreachable!("NET_ROOM holds the file")
        };
        if n.is_none() {
            f.fill(0);
        }
        (f, n)
    }

    /// The last joins' file read into the network scratch (`None`: not on
    /// the card, or not whole: started again).
    #[inline(never)]
    fn read_last<'r>(
        room: &'r mut [u8],
        files: &mut dyn Files,
    ) -> &'r mut [u8; rp_wifi::last::FILE] {
        use rp_wifi::last::{FILE, PATH};
        let r = &mut room[MAC_ROOM + RADIO_ROOM..MAC_ROOM + RADIO_ROOM + NET_ROOM];
        let n = files.read(PATH, &mut r[..=FILE]);
        let Ok(f) = <&mut [u8; FILE]>::try_from(&mut r[..FILE]) else {
            unreachable!("NET_ROOM holds the file")
        };
        if n != Some(FILE) {
            f.fill(0);
        }
        f
    }

    /// The network just joined kept for the next join (R888): the address
    /// it gave, ours on it, the channel. The card is written only when one
    /// of them changed.
    #[inline(never)]
    #[optimize(size)]
    fn note_last(&mut self, files: &mut dyn Files) {
        self.keep_last = false;
        let Some(b) = self.bss.as_ref() else { return };
        let l = rp_wifi::last::Last {
            tag: tag(b.name()),
            addr: self.addr,
            sta: self.sta,
            channel: b.channel,
        };
        let f = Self::read_last(&mut self.room, files);
        if rp_wifi::last::put(f, l) && !files.write(rp_wifi::last::PATH, f) {
            let _ = rp_logln!(RunLog, "wi-fi: the join NOT kept: the card refused");
        }
    }

    /// Our own address on network `name`, and the one to ask it for: as at
    /// the last join, else a fresh one of ours (never one another network
    /// knows) and any.
    #[inline(never)]
    #[optimize(size)]
    fn as_last(
        &mut self,
        name: &[u8],
        files: &mut dyn Files,
        draw: &mut dyn FnMut() -> [u8; 32],
    ) -> Option<[u8; 4]> {
        let f = Self::read_last(&mut self.room, files);
        let (sta, ask) = match rp_wifi::last::find(f, tag(name)) {
            Some(l) => (l.sta, l.ask()),
            None => {
                let b = draw();
                ([0x02, b[0], b[1], b[2], b[3], b[4]], None)
            }
        };
        if sta != self.sta {
            let told = self.radio.as_mut().map(|r| r.station(sta));
            if told.is_some_and(|t| t.is_ok()) {
                self.sta = sta;
            } else {
                let _ = rp_logln!(RunLog, "wi-fi: our address not taken: {told:?}");
                return None;
            }
        }
        ask
    }

    /// Network `name`'s web proxy kept on the card.
    #[inline(never)]
    fn proxy_of(&mut self, files: &mut dyn Files, name: &[u8]) -> rp_app::radio::WifiProxy {
        let (f, n) = Self::read_proxies(&mut self.room, files);
        let found =
            n.and_then(|n| rp_wifi::proxy::find(&f[..n.min(rp_wifi::proxy::FILE)], tag(name)));
        found.map_or_else(Default::default, |(host, len, port)| {
            rp_app::radio::WifiProxy { host, len, port }
        })
    }

    /// Network `name`'s address and name servers kept on the card.
    #[inline(never)]
    fn manual_of(&mut self, files: &mut dyn Files, name: &[u8]) -> rp_wifi::session::Manual {
        let (f, n) = Self::read_manual(&mut self.room, files);
        n.map_or_else(Default::default, |n| {
            rp_wifi::manual::find(&f[..n.min(rp_wifi::manual::FILE)], tag(name))
        })
    }

    /// Whether the chip is powered and up.
    #[optimize(size)]
    pub fn on(&self) -> bool {
        self.radio.is_some()
    }

    /// Whether the chip is up or its power-up under way (what the switch
    /// shows: on from the owner's press, not from the chip's answer).
    #[optimize(size)]
    pub fn on_or_coming(&self) -> bool {
        self.radio.is_some() || self.powering.is_some()
    }

    /// An ask from the Wireless app.
    #[allow(clippy::too_many_arguments)]
    #[optimize(size)]
    pub fn ask(
        &mut self,
        a: Ask,
        gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
        cpld: &mut board::BoardCpld,
        files: &mut dyn Files,
        fresh: [u8; 32],
        now: u64,
        note: &mut dyn FnMut(Note),
    ) {
        let _ = rp_logln!(RunLog, "wi-fi: asked {a:?}");
        match a {
            Ask::WifiPower(true) => {
                if self.radio.is_none() && self.powering.is_none() {
                    self.whole = false;
                    self.power_up(gpio, cpld, files, fresh, now);
                }
            }
            Ask::WifiPower(false) => self.power_down(gpio, cpld, note),
            Ask::WifiScan => {
                if self.radio.is_some() && self.phase != Phase::Up {
                    self.scan(now);
                }
                self.whole = self.powering.is_some();
            }
            Ask::WifiLeave => {
                self.leave(note);
                self.phase = Phase::Rest { until: u64::MAX };
            }
            Ask::WifiSave {
                name,
                len,
                pass,
                plen,
                hidden,
            } => {
                let name = &name[..usize::from(len).min(32)];
                let pass = &pass[..usize::from(plen).min(rp_app::radio::PASS)];
                match board::saved::Net::new(name, pass).map(|n| n.with_hidden(hidden)) {
                    Some(n) => {
                        if hidden {
                            self.hidden = Some(name_of(name));
                        }
                        let _ = rp_logln!(RunLog, "wi-fi: joining {n:?}, from the app");
                        // sealed on the card once the generator gives a nonce
                        self.pending = Some(n);
                        self.prefer = tag(name);
                        if self.phase == Phase::Up || matches!(self.phase, Phase::Join { .. }) {
                            self.leave(note);
                        }
                        if self.radio.is_some() {
                            self.phase = Phase::Rest { until: now };
                        }
                    }
                    None => note(Note::WifiRefused(rp_app::radio::WifiWhy::Passphrase)),
                }
            }
            Ask::WifiForget { name, len } => {
                let n = name_of(&name[..usize::from(len).min(32)]);
                // its address settings forgotten with it
                let (f, got) = Self::read_manual(&mut self.room, files);
                if got == Some(rp_wifi::manual::FILE) && rp_wifi::manual::remove(f, tag(named(&n)))
                {
                    let _ = files.write(rp_wifi::manual::PATH, f);
                }
                // and what its last join left
                let f = Self::read_last(&mut self.room, files);
                if rp_wifi::last::remove(f, tag(named(&n))) {
                    let _ = files.write(rp_wifi::last::PATH, f);
                }
                if self.bss.as_ref().is_some_and(|b| b.name() == named(&n)) {
                    self.leave(note);
                    self.phase = Phase::Rest { until: u64::MAX };
                }
                let t = tag(named(&n));
                for s in self.saved.iter_mut().filter(|s| **s == t) {
                    *s = 0;
                }
                if self.prefer == tag(named(&n)) {
                    self.prefer = 0;
                }
                if self.hidden.is_some_and(|h| named(&h) == named(&n)) {
                    self.hidden = None;
                }
                self.forget = Some(n);
            }
            // left by the app: listened for again now, joined when heard
            Ask::WifiJoin => {
                if self.radio.is_some() && matches!(self.phase, Phase::Rest { .. }) {
                    self.phase = Phase::Rest { until: now };
                }
            }
            Ask::WifiInfo => {
                if let Some(i) = self.info(now) {
                    note(Note::WifiInfo(i));
                }
            }
            Ask::WifiPing(to) => match self.lease.filter(|_| self.phase == Phase::Up) {
                Some(l) => {
                    let id = u16::from_le_bytes([fresh[0], fresh[1]]);
                    let p = rp_net::ping::Ping::new(self.sta, l, to, id);
                    let r = p.replies();
                    self.ping = Some((p, r));
                    let _ = rp_logln!(
                        RunLog,
                        "wi-fi: pinging {}.{}.{}.{}",
                        to[0],
                        to[1],
                        to[2],
                        to[3]
                    );
                }
                None => note(Note::WifiPinged {
                    replies: [rp_app::radio::Echo::NoRoute; 4],
                    done: true,
                }),
            },
            Ask::WifiAddressOf { name, len } => {
                let name = &name[..usize::from(len).min(32)];
                let m = self.manual_of(files, name);
                let mut a = address_of(m);
                a.proxy = self.proxy_of(files, name);
                note(Note::WifiAddress(a));
            }
            Ask::WifiAddress { name, len, set } => {
                let name = &name[..usize::from(len).min(32)];
                let (f, n) = Self::read_manual(&mut self.room, files);
                // a file of the wrong length is started again, not kept
                if n.is_some_and(|n| n != rp_wifi::manual::FILE) {
                    f.fill(0);
                }
                rp_wifi::manual::put(f, tag(name), manual_from(set));
                // (the ask itself is logged above, by hand or not)
                let mut kept = files.write(rp_wifi::manual::PATH, f);
                let (f, n) = Self::read_proxies(&mut self.room, files);
                if n.is_some_and(|n| n != rp_wifi::proxy::FILE) {
                    f.fill(0);
                }
                let p = set.proxy;
                rp_wifi::proxy::put(f, tag(name), p.host(), p.port);
                kept &= files.write(rp_wifi::proxy::PATH, f);
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: web proxy {}:{}",
                    core::str::from_utf8(p.host()).unwrap_or("?"),
                    p.port
                );
                if !kept {
                    let _ = rp_logln!(RunLog, "wi-fi: the address NOT kept: the card refused");
                    note(Note::WifiRefused(rp_app::radio::WifiWhy::NotKept));
                }
                // joined to it (or joining): joined again, so it takes hold
                // at once (Windows Mobile asked for a soft reset)
                if self.bss.as_ref().is_some_and(|b| b.name() == name) {
                    self.leave(note);
                    if self.radio.is_some() {
                        self.phase = Phase::Rest { until: now };
                    }
                }
            }
            Ask::WifiDoze(d) => {
                if let Some(d) = d {
                    self.doze = d;
                    if !files.write(DOZE_PATH, &[d.byte()]) {
                        let _ = rp_logln!(RunLog, "wi-fi: power save NOT kept: the card refused");
                        note(Note::WifiRefused(rp_app::radio::WifiWhy::NotKept));
                    }
                } else {
                    self.doze = Self::doze_kept(files);
                }
                note(Note::WifiDoze(self.doze));
            }
            Ask::WifiRenew => {
                if let (Some(r), Some(s)) = (self.radio.as_mut(), self.session.as_mut()) {
                    let at = self.room.len() - MAX_FRAME;
                    if let rp_wifi::session::Act::Send(n) = s.renew(now, &mut self.room[at..]) {
                        let _ = rp_wifi::radio::Air::send(r, &self.room[at..at + n]);
                        let _ = rp_logln!(RunLog, "wi-fi: renewing the address");
                    }
                }
            }
            Ask::WifiCheck => match self.lease.filter(|_| self.phase == Phase::Up) {
                Some(l) => {
                    let id = u16::from_le_bytes([fresh[0], fresh[1]]);
                    let port = u16::from_le_bytes([fresh[2], fresh[3]]);
                    let mut case = [0u8; 8];
                    case.copy_from_slice(&fresh[4..12]);
                    self.check = Some(rp_net::check::Check::new(
                        self.sta,
                        l,
                        (id, u64::from_le_bytes(case), port),
                    ));
                }
                // not joined: every question skipped
                None => note(Note::WifiChecked {
                    router: Hop::Skipped,
                    lookup: Hop::Skipped,
                    internet: Hop::Skipped,
                }),
            },
            _ => {}
        }
    }

    /// The power-up begun (R879): found running, the chip brought up at
    /// once; else our sequence a step a pass ([`Self::power_pass`]), the
    /// screen drawn through its waits (today-0178: the sequence and the
    /// bring-up in one pass held the screen 797 ms).
    #[inline(never)]
    #[optimize(size)]
    fn power_up(
        &mut self,
        gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
        cpld: &mut board::BoardCpld,
        files: &mut dyn Files,
        fresh: [u8; 32],
        now: u64,
    ) {
        self.doze = Self::doze_kept(files);
        if board::running(|r| cpld.shadow(r), gpio.read(board::WIFI_RESET)) {
            self.bring_up(gpio, cpld, files, fresh, now, (0, 0), true);
            return;
        }
        self.powering = Some((0, now, fresh, rt::ticks()));
        let _ = self.power_pass(gpio, cpld, files, now);
    }

    /// Once round the loop while powering: the steps now due, then their
    /// wait left to later passes. True when it ended (the chip up, or
    /// left down).
    #[inline(never)]
    #[optimize(size)]
    pub fn power_pass(
        &mut self,
        gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
        cpld: &mut board::BoardCpld,
        files: &mut dyn Files,
        now: u64,
    ) -> bool {
        let Some((at, due, fresh, t0)) = self.powering else {
            return false;
        };
        if now < due {
            return false;
        }
        let t = rt::ticks();
        if let Some((next, us)) = board::power_step(at, gpio, cpld) {
            self.powering = Some((next, now + u64::from(us.div_ceil(1_000)), fresh, t0));
            self.power_held += us_since(t);
            return false;
        }
        self.powering = None;
        let ok = board::power_finish(gpio, cpld);
        self.power_held += us_since(t);
        let held = core::mem::take(&mut self.power_held);
        if !ok {
            let _ = rp_logln!(RunLog, "wi-fi: our power-up left the chip NOT running");
            board::power_down(gpio, cpld);
            return true;
        }
        self.bring_up(gpio, cpld, files, fresh, now, (us_since(t0), held), false);
        true
    }

    /// Both firmwares read and the chip brought up; then a scan.
    /// `powered`: the power-up's time in all and the loop's time in it.
    #[inline(never)]
    #[optimize(size)]
    #[allow(clippy::too_many_arguments)]
    fn bring_up(
        &mut self,
        gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
        cpld: &mut board::BoardCpld,
        files: &mut dyn Files,
        fresh: [u8; 32],
        now: u64,
        powered: (u64, u64),
        was: bool,
    ) {
        let t_files = rt::ticks();
        let Some(bus) = self.bus.take() else {
            return;
        };
        let (mac_room, rest) = self.room.split_at_mut(MAC_ROOM);
        let (radio_room, rest) = rest.split_at_mut(RADIO_ROOM);
        let (net_room, rest) = rest.split_at_mut(NET_ROOM);
        // the saved networks' names; their passphrases wiped at once
        self.saved = [0; SAVED];
        self.saved[0] = files
            .read(board::NETWORK_FILE, net_room)
            .and_then(|n| board::network(&net_room[..n]))
            .map(|(ssid, pass)| {
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: the saved network \"{}\", a passphrase of {} characters",
                    core::str::from_utf8(ssid).unwrap_or("?"),
                    pass.len()
                );
                tag(ssid)
            })
            .unwrap_or(0);
        net_room.fill(0);
        if let Some(mut st) = open_store(files, &mut rest[..]) {
            for (slot, n) in self.saved[1..].iter_mut().zip(st.iter()) {
                *slot = tag(n.name());
            }
            // the newest hidden one is asked for by name
            self.hidden = st
                .iter()
                .filter(|n| n.hidden())
                .last()
                .map(|n| name_of(n.name()));
            let _ = rp_logln!(
                RunLog,
                "wi-fi: {} networks joined here before",
                st.iter().count()
            );
            st.wipe();
        }
        let mac_len = files.read(board::MAC_FILE, mac_room);
        let radio_len = files.read(board::RADIO_FILE, radio_room);
        let images = match (mac_len, radio_len) {
            (Some(m), Some(r)) => Image::parse(&mac_room[..m])
                .ok()
                .zip(Image::parse(&radio_room[..r]).ok()),
            _ => None,
        };
        // the revision the firmware's image names ("Rev 1.10.7.0" in the
        // X51v's): read from the bytes uploaded, so it is what the chip runs
        self.firmware = mac_len.map_or([0; 16], |m| revision(&mac_room[..m]));
        let Some((mac, radio_fw)) = images else {
            let _ = rp_logln!(
                RunLog,
                "wi-fi: the firmware files are missing or damaged ({} and {}): Wi-Fi stays off",
                board::MAC_FILE,
                board::RADIO_FILE
            );
            self.bus = Some(bus);
            board::power_down(gpio, cpld);
            return;
        };
        let Some(back) = rp_hal_mem::bytes_as_words_mut(&mut rest[..BACK_WORDS * 4]) else {
            self.bus = Some(bus);
            return;
        };
        // locally administered, unicast, random each power-up; each network
        // joined then has its own, kept (R888, `as_last`): no tracking from
        // one to another, and its router knows us again
        self.sta = [0x02, fresh[0], fresh[1], fresh[2], fresh[3], fresh[4]];
        self.xid = u32::from_le_bytes([fresh[5], fresh[6], fresh[7], fresh[8]]);
        self.seed = self.xid;
        self.images = (mac_len.unwrap_or(0) as u32, radio_len.unwrap_or(0) as u32);
        let files_us = us_since(t_files);
        let t1 = rt::ticks();
        let mut chip = Some(Window::new(bus, board::DIRECT_BELOW));
        match Radio::bring_up(&mut chip, (&mac, &radio_fw), back, self.sta, pause) {
            Ok(mut r) => {
                let oe_was = r.oe_was;
                let c = r.chip();
                let out = c.read(reg::GPIO_OUT);
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: light pin (bit 5): dir {oe_was:04X} -> {:04X}; in {:04X}, out {out:04X}, 0x2A0 {:04X}, 0x288 {:08X}",
                    c.read(reg::GPIO_OE),
                    c.read(reg::GPIO_IN),
                    c.read(reg::GPIO_2A0),
                    c.read(0x288)
                );
                self.light = (now + LIGHT_WATCH_MS, out, LIGHT_LINES);
                if let Some(p) = self.pool.take() {
                    r.keep_in(p);
                }
                self.radio = Some(r);
                // its option word as the bring-up left it: combo off
                self.bt_air = Some(false);
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: powered in {} us ({}, loop held {} us), files {files_us} us, chip up {} us",
                    powered.0,
                    if was { "found on" } else { "stepped" },
                    powered.1,
                    us_since(t1)
                );
                let last =
                    rp_wifi::last::newest(Self::read_last(&mut self.room, files)).filter(|l| {
                        LAST_FIRST && !self.whole && (1..=board::CHANNELS).contains(&l.channel)
                    });
                self.scan(now);
                if let Some(l) = last {
                    self.first = Some((l.channel, l.tag));
                    self.tune(l.channel, now);
                }
            }
            Err((stage, e)) => {
                let _ = rp_logln!(RunLog, "wi-fi: the chip stopped at {stage:?}: {e:?}");
                // the window kept: powered off, then on again by itself
                self.bus = chip.map(Window::into_inner);
                board::power_down(gpio, cpld);
                self.cycle(false);
            }
        }
    }

    /// The chip powered off (when `on`) and on again, asked of the service
    /// itself as the battery's hold asks: the switch as the user left it.
    /// At most [`CYCLES`] in a row.
    #[optimize(size)]
    fn cycle(&mut self, on: bool) {
        if self.cycles >= CYCLES {
            let _ = rp_logln!(
                RunLog,
                "wi-fi: {CYCLES} power cycles and the chip still won't start: left off"
            );
            return;
        }
        self.cycles += 1;
        let _ = rp_logln!(RunLog, "wi-fi: power cycle {} of {CYCLES}", self.cycles);
        if on {
            queue(Ask::WifiPower(false));
        }
        queue(Ask::WifiPower(true));
    }

    /// The chip started again under whatever it was doing (ADR-0041 R8):
    /// its firmware restarts itself when the loop leaves its ring unread
    /// (R652), and knows no network after it. The firmware files are still
    /// in the room; the keys and the address never left the host, so a
    /// joined network goes on with no handshake (wifistart-85..90 on the
    /// X51v). A chip that won't is powered off and on.
    #[inline(never)]
    #[optimize(size)]
    fn revive(&mut self, now: u64, why: &str) {
        let t0 = rt::ticks();
        let Some(r) = self.radio.as_mut() else { return };
        let (mac_room, rest) = self.room.split_at_mut(MAC_ROOM);
        let (radio_room, rest) = rest.split_at_mut(RADIO_ROOM);
        let (m, n) = (self.images.0 as usize, self.images.1 as usize);
        let images = mac_room
            .get(..m)
            .and_then(|b| Image::parse(b).ok())
            .zip(radio_room.get(..n).and_then(|b| Image::parse(b).ok()));
        let back = rp_hal_mem::bytes_as_words_mut(&mut rest[NET_ROOM..NET_ROOM + BACK_WORDS * 4]);
        let (Some((mac, radio)), Some(back)) = (images, back) else {
            let _ = rp_logln!(RunLog, "wi-fi: {why}, and no firmware to start it with");
            self.cycle(true);
            return;
        };
        let got = r.reload((&mac, &radio), back, self.sta, self.bss.as_ref());
        // the receive filter as the firmware has it; the loop sets ours
        // again when it wants it
        self.rx_ours = false;
        let _ = rp_logln!(
            RunLog,
            "wi-fi: {why}: the chip started again in {} us: {got:?}",
            us_since(t0)
        );
        if got.is_err() {
            self.cycle(true);
            return;
        }
        if let Some(s) = self.session.as_mut() {
            s.chip_restarted(now);
            // awake now, whatever the access point was last told
            let at = self.room.len() - MAX_FRAME;
            if let Some(n) = s.doze_frame(false, &mut self.room[at..]) {
                let _ = rp_wifi::radio::Air::send(r, &self.room[at..at + n]);
            }
        }
    }

    /// The session left, the chip's window kept, the power down by our
    /// sequence.
    #[inline(never)]
    #[optimize(size)]
    fn power_down(
        &mut self,
        gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
        cpld: &mut board::BoardCpld,
        note: &mut dyn FnMut(Note),
    ) {
        self.leave(note);
        // a power-up under way stopped where it was
        if self.powering.take().is_some() {
            self.power_held = 0;
            board::power_down(gpio, cpld);
            let _ = rp_logln!(RunLog, "wi-fi: its power-up stopped, powered down");
        }
        if let Some(mut r) = self.radio.take() {
            self.pool = r.pool_back();
            self.bus = Some(r.into_chip().into_inner());
            board::power_down(gpio, cpld);
            let _ = rp_logln!(RunLog, "wi-fi: powered down");
        }
        // a chip powered up again starts taking every frame
        self.rx_ours = false;
        self.phase = Phase::Off;
    }

    /// R950 (2026-12-21): the radio powered down as a game starts;
    /// whether it was on (the game's end turns it on again, the saved
    /// network joined by itself; the switch on the card untouched).
    #[optimize(size)]
    #[inline(never)]
    pub fn off_for_game(
        &mut self,
        gpio: &core::cell::RefCell<rp_drv_pxa_gpio::Gpio<Mmio>>,
        cpld: Option<&mut board::BoardCpld>,
    ) -> bool {
        let Some(c) = cpld.filter(|_| self.on_or_coming()) else {
            return false;
        };
        let _ = rp_logln!(RunLog, "wi-fi: off for the game (R950)");
        // (the screen is the game's: the switch is told as Wi-Fi comes
        // back after it)
        self.power_down(&mut gpio.borrow_mut(), c, &mut |_| {});
        true
    }

    /// A scan from channel 1.
    #[optimize(size)]
    fn scan(&mut self, now: u64) {
        self.best = None;
        self.not_before = 0;
        self.told_n = 0;
        self.first = None;
        self.tune(1, now);
    }

    #[optimize(size)]
    fn tune(&mut self, ch: u8, now: u64) {
        let Some(r) = self.radio.as_mut() else { return };
        if let Err(e) = r.tune(ch) {
            let _ = rp_logln!(RunLog, "wi-fi: channel {ch} not taken: {e:?}");
        } else if let Some(h) = self.hidden {
            // a hidden network's access points answer only a probe naming
            // it (the X51v's 802.11b rates offered, as the test image's
            // probes on the X51v were answered)
            let at = self.room.len() - MAX_FRAME;
            let out = &mut self.room[at..];
            if let Some(n) = rp_drv_acx100::frame::probe_request(
                &self.sta,
                named(&h),
                &[0x82, 0x84, 0x8B, 0x96],
                u16::from(ch),
                out,
            ) {
                let _ = rp_wifi::radio::Air::send(r, &out[..n]);
            }
        }
        self.phase = Phase::Scan { ch, at: now };
    }

    /// The network joined left (a sealed goodbye under WPA3; off the air
    /// before this returns with [`GOODBYE_WAITS`]), the app told.
    #[optimize(size)]
    fn leave(&mut self, note: &mut dyn FnMut(Note)) {
        if let Some(mut s) = self.session.take() {
            let at = self.room.len() - MAX_FRAME;
            let out = &mut self.room[at..];
            // Waited for: the power went off microseconds after it was
            // queued, the access point never heard it and put the next join
            // off a second (2026-12-28).
            let t0 = rt::ticks();
            let mut heard = None;
            let (mut dozed, mut asleep, mut left, mut late) = (false, false, 0, false);
            if !GOODBYE_WAITS {
                if let Some(n) = s.leave(out)
                    && let Some(r) = self.radio.as_mut()
                {
                    let _ = rp_wifi::radio::Air::send(r, &out[..n]);
                }
            } else if let Some(n) = s.leave(out)
                && let Some(r) = self.radio.as_mut()
            {
                // Awake first, as before any exchange: joined and idle it
                // dozes, and the goodbye was still waiting when the 60 ms
                // were over, three times of three (2026-12-28).
                dozed = r.dozing();
                let mut most = GOODBYE;
                if dozed {
                    // The firmware puts its radio on inside this command
                    // (`FUN_00005f1c`, docs/hw/acx100.md). Refused, the chip
                    // sends at the beacon it next wakes for.
                    let every = u32::from(r.every().clamp(1, 5));
                    asleep = r.power_save_every(self.aid, false, 0).is_err();
                    if asleep {
                        most += every * BEACON;
                    }
                }
                // (the wait is the frame's own, not the command's)
                let from = rt::ticks();
                heard = rp_wifi::radio::send_last(r, &out[..n], &mut || {
                    rt::sleep_until(rt::ticks().wrapping_add(rt::TICK_HZ / 5_000), || false);
                    rt::ticks().wrapping_sub(from) < most
                });
                left = rp_wifi::radio::Air::waiting(r);
                if left != 0 {
                    // Time was up: one look at the ring itself, past the gate
                    // that waits for the chip's interrupt bit. A frame found
                    // sent here did leave; the gate was what hid it.
                    r.chip().wait_for_interrupts(false);
                    while let Some(a) = rp_wifi::radio::Air::sent(r) {
                        (heard, late) = (Some(a), true);
                    }
                    if rp_wifi::radio::Air::waiting(r) != 0 {
                        heard = None;
                    }
                    r.chip().wait_for_interrupts(true);
                }
            }
            note(Note::WifiLeft);
            if !GOODBYE_WAITS {
                let _ = rp_logln!(RunLog, "wi-fi: left");
            } else {
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: left, {} in {} us; dozing before {dozed}{}, {left} sends still waiting{}",
                    match heard {
                        Some(true) => "the goodbye heard",
                        Some(false) => "the goodbye not acknowledged",
                        None => "no goodbye sent",
                    },
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    if asleep { " and not woken" } else { "" },
                    if late {
                        ", found sent past the gate"
                    } else {
                        ""
                    }
                );
            }
        }
        self.bss = None;
        self.lease = None;
        self.check = None;
        self.ping = None;
        crate::osradio::link(self.sta, None);
    }

    /// The light's pin read while its watch runs, a line each time the
    /// firmware switches it (a read of one register a pass, for
    /// [`LIGHT_WATCH_MS`] after each power-up, then nothing).
    fn light_watch(&mut self, now: u64) {
        let (until, was, left) = self.light;
        if left == 0 {
            return;
        }
        let Some(r) = self.radio.as_mut() else {
            self.light.2 = 0;
            return;
        };
        let out = r.chip().read(reg::GPIO_OUT);
        if (out ^ was) & reg::LIGHT != 0 && left > 1 {
            if left == LIGHT_LINES {
                self.light_at.0 = now;
            }
            self.light_at.1 = now;
            self.light = (until, out, left - 1);
        } else if now >= until || left == 1 {
            // one line: how often the firmware switched it, and how fast
            let n = u64::from(LIGHT_LINES - left);
            let (first, last) = self.light_at;
            let every = if n > 1 { (last - first) / (n - 1) } else { 0 };
            let _ = rp_logln!(
                RunLog,
                "wi-fi: light pin switched {n}x (first {first}, last {last}, every {every} ms), {} at {now} ms (out {out:04X})",
                if out & reg::LIGHT != 0 { "high" } else { "low" }
            );
            self.light.2 = 0;
        }
    }

    /// Once round the shell's loop: the scan's channel heard and moved on,
    /// or the session served. `draw` gives the generator's bytes for a
    /// join (`None`: not seeded yet, the join waits).
    #[inline(never)]
    #[optimize(size)]
    pub fn pass(
        &mut self,
        now: u64,
        files: &mut dyn Files,
        draw: Option<&mut dyn FnMut() -> [u8; 32]>,
        note: &mut dyn FnMut(Note),
    ) {
        let mut draw = draw;
        let _ = seen();
        STILL.store(false, core::sync::atomic::Ordering::Relaxed);
        self.light_watch(now);
        if self.radio.as_mut().is_some_and(Radio::restarted) {
            self.revive(now, "its firmware restarted itself");
        }
        if (self.pending.is_some() || self.forget.is_some())
            && let Some(d) = draw.as_deref_mut()
        {
            self.keep(files, d, note);
        }
        match self.phase {
            Phase::Off => {}
            Phase::Scan { ch, at } => self.hear(ch, at, now, note),
            Phase::Rest { until } => {
                if now >= until && self.radio.is_some() {
                    self.scan(now);
                }
            }
            Phase::Join { at } => {
                self.serve(now, note);
                if self.phase == (Phase::Join { at }) && now.saturating_sub(at) > UP_MS {
                    let _ = rp_logln!(RunLog, "wi-fi: not up after {UP_MS} ms: {:?}", self.counts);
                    self.leave(note);
                    self.phase = Phase::Rest {
                        until: now + RETRY_MS,
                    };
                }
            }
            Phase::Up => self.serve(now, note),
        }
        if self.keep_last {
            self.note_last(files);
        }
        // R763: the station's lookup, connection, head or reconnect
        match draw.as_mut() {
            Some(d) => {
                let d: &mut dyn FnMut() -> [u8; 32] = &mut **d;
                crate::osradio::step(now, Some(d));
            }
            None => crate::osradio::step(now, None),
        }
        if let Phase::Rest { .. } = self.phase
            && now >= self.not_before
            && let Some((bss, level)) = self.best.take()
        {
            match draw {
                Some(d) => {
                    self.level = level;
                    self.join(bss, now, files, d);
                }
                // the generator still seeding: the join next pass
                None => {
                    self.best = Some((bss, level));
                }
            }
        }
    }

    /// The joined network's details for the app (`None`: not joined).
    #[optimize(size)]
    fn info(&self, now: u64) -> Option<rp_app::radio::WifiInfo> {
        let (l, b) = (self.lease?, self.bss.as_ref()?);
        let ip = |a: Option<[u8; 4]>| a.unwrap_or([0; 4]);
        let link = self
            .session
            .as_ref()
            .and_then(|s| s.link())
            .map(|k| k.stats);
        let held = (now.saturating_sub(self.up_at) / 1000) as u32;
        Some(rp_app::radio::WifiInfo {
            mac: self.sta,
            bssid: b.bssid,
            mask: l.mask,
            router: ip(l.router),
            dns: [ip(l.dns[0]), ip(l.dns[1])],
            channel: b.channel,
            dbm: if self.level > 0 {
                rp_drv_acx100::level_dbm(self.level).clamp(-128, 0) as i8
            } else {
                0
            },
            // the X51v is 802.11b: 11 Mbit/s at most, whatever the network offers
            rate: b.top_rate.min(22),
            lease: l.secs,
            left: l.secs.saturating_sub(held),
            sent: link.map_or(self.counts.sent, |k| k.sent),
            got: link.map_or(self.counts.delivered, |k| k.delivered),
            dropped: link.map_or(0, |k| k.dropped),
            refused: self.counts.refused,
            firmware: self.firmware,
        })
    }

    /// The joined access point's level as its frames arrive (R635), told to
    /// the app when it has moved by [`LEVEL_STEP`]: bars that follow the
    /// user across the house, for no scan and no more notes than changes.
    #[optimize(size)]
    fn live_level(&mut self, now: u64, note: &mut dyn FnMut(Note)) {
        let Some(l) = self.radio.as_ref().and_then(Radio::level) else {
            return;
        };
        self.level = l;
        let dbm = rp_drv_acx100::level_dbm(l).clamp(-128, 0) as i8;
        if self.phase == Phase::Up
            && dbm.abs_diff(self.told_dbm) >= LEVEL_STEP
            && let Some(i) = self.info(now)
        {
            self.told_dbm = dbm;
            note(Note::WifiInfo(i));
        }
    }

    /// The app's JOIN and FORGET kept on the card: the sealed store opened
    /// (the device key made once if there is none), changed, sealed under
    /// a fresh nonce and written; `network.txt` emptied when its network
    /// is forgotten. Every passphrase wiped after.
    #[inline(never)]
    #[optimize(size)]
    fn keep(
        &mut self,
        files: &mut dyn Files,
        draw: &mut dyn FnMut() -> [u8; 32],
        note: &mut dyn FnMut(Note),
    ) {
        use board::saved::{FILE, PATH};
        let fresh = draw();
        let key = rp_bt::bonds::device_key(
            files,
            Some(&mut |k: &mut [u8]| {
                let n = k.len().min(32);
                k[..n].copy_from_slice(&fresh[..n]);
            }),
        );
        let Some(key) = key else {
            let _ = rp_logln!(RunLog, "wi-fi: no device key: the network not kept");
            if self.pending.take().is_some() {
                note(Note::WifiRefused(rp_app::radio::WifiWhy::NoKey));
            }
            self.forget = None;
            return;
        };
        // the sealed file edited where it is read (no store on the stack:
        // this path goes on to the card's write, R681's stack rule)
        let at = self.room.len() - 2 * MAX_FRAME;
        let (head, room) = self.room.split_at_mut(at);
        let Some(file) = room.get_mut(..FILE + 1) else {
            return;
        };
        let len = files.read(PATH, file);
        let Ok(file) = <&mut [u8; FILE]>::try_from(&mut file[..FILE]) else {
            return;
        };
        let mut st = board::saved::Edit::open(&key, file, len);
        if let Some(f) = self.forget.take() {
            let was = st.remove(named(&f));
            // the owner's own file: emptied, so it isn't joined again
            let net_room = &mut head[MAC_ROOM + RADIO_ROOM..MAC_ROOM + RADIO_ROOM + NET_ROOM];
            let in_file = files
                .read(board::NETWORK_FILE, net_room)
                .and_then(|n| board::network(&net_room[..n]))
                .is_some_and(|(name, _)| name == named(&f));
            net_room.fill(0);
            if in_file {
                let _ = files.write(board::NETWORK_FILE, b"");
            }
            let _ = rp_logln!(
                RunLog,
                "wi-fi: forgot \"{}\" ({}{})",
                core::str::from_utf8(named(&f)).unwrap_or("?"),
                if was { "the sealed store" } else { "" },
                if in_file { " network.txt" } else { "" }
            );
        }
        if let Some(n) = self.pending.take() {
            st.put(&n);
            let t = tag(n.name());
            if let Some(slot) = self.saved.iter_mut().skip(1).find(|s| **s == 0 || **s == t) {
                *slot = t;
            }
        }
        let nonce: [u8; 12] = draw()[..12].try_into().unwrap_or([0; 12]);
        let ok = files.write(PATH, st.seal(&key, &nonce));
        self.room[at..].fill(0);
        let _ = rp_logln!(
            RunLog,
            "wi-fi: the saved networks {}",
            if ok {
                "kept on the card, sealed"
            } else {
                "NOT kept: the card refused"
            }
        );
        if !ok {
            note(Note::WifiRefused(rp_app::radio::WifiWhy::NotKept));
        }
    }

    /// The scan's channel: what the ring holds told; at the dwell's end
    /// the next channel, or the pass done.
    #[optimize(size)]
    fn hear(&mut self, ch: u8, at: u64, now: u64, note: &mut dyn FnMut(Note)) {
        let Some(r) = self.radio.as_mut() else { return };
        let at_end = self.room.len() - 2 * MAX_FRAME;
        let buf = &mut self.room[at_end..at_end + MAX_FRAME];
        let prefer = self.prefer;
        let (saved, told, told_n, best) = (
            &self.saved,
            &mut self.told,
            &mut self.told_n,
            &mut self.best,
        );
        let _ = r.hear(buf, &mut |b, level| {
            // the network just joined from the app first, then the
            // strongest saved one
            let rank = |n: &[u8], l: u8| (prefer != 0 && tag(n) == prefer, l);
            if is_saved(saved, b.name())
                && b.b_joins
                && best
                    .as_ref()
                    .is_none_or(|(o, l)| rank(b.name(), level) > rank(o.name(), *l))
            {
                *best = Some((*b, level));
            }
            if told[..*told_n].contains(&b.bssid) {
                return;
            }
            if let Some(t) = told.get_mut(*told_n) {
                *t = b.bssid;
                *told_n += 1;
            }
            let mut name = [0u8; 32];
            let n = b.name().len().min(32);
            name[..n].copy_from_slice(&b.name()[..n]);
            note(Note::Net {
                name,
                len: n as u8,
                dbm: rp_drv_acx100::level_dbm(level).clamp(-128, 0) as i8,
                lock: lock(b),
                b_joins: b.b_joins,
                saved: is_saved(saved, b.name()),
            });
        });
        if now.saturating_sub(at) < DWELL_MS {
            return;
        }
        // the network last joined, strong where it was (R16): the pass ends
        if let (Some((c, last)), Some((b, level))) = (self.first, &self.best)
            && c == ch
            && tag(b.name()) == last
            && (self.prefer == 0 || self.prefer == last)
            && rp_drv_acx100::level_dbm(*level) >= rp_wifi::last::GOOD_DBM
        {
            let _ = rp_logln!(
                RunLog,
                "wi-fi: heard on its last channel, {ch}, at {} dBm: joining it",
                rp_drv_acx100::level_dbm(*level)
            );
            self.deaf = false;
            self.phase = Phase::Rest { until: u64::MAX };
            return;
        }
        let first = self.first.map(|f| f.0);
        if let Some(next) = rp_wifi::last::next_channel(first, ch, board::CHANNELS) {
            self.tune(next, now);
            return;
        }
        // a whole pass with not one access point heard: the receiver may be
        // the one that's gone, so the chip is started again and listens
        // once more before it is believed
        if self.told_n > 0 {
            self.deaf = false;
        } else if !self.deaf {
            self.deaf = true;
            self.revive(now, "a scan heard nothing at all");
            self.scan(now);
            return;
        }
        note(Note::ScanDone);
        let _ = rp_logln!(
            RunLog,
            "wi-fi: a scan heard {} access points; the saved network {}",
            self.told_n,
            match (self.saved.iter().any(|&s| s != 0), &self.best) {
                (false, _) => "none on the card",
                (true, Some(_)) => "heard: joining its strongest",
                (true, None) => "not heard",
            }
        );
        self.phase = Phase::Rest {
            until: if self.saved.iter().any(|&s| s != 0) && self.best.is_none() {
                now + RESCAN_MS
            } else {
                u64::MAX
            },
        };
    }

    /// Access point `of` joined again in `ms`, the chip started again first
    /// if it may have stopped (`stuck`: a command or a request with no
    /// answer; the X51v 2026-12-25, night-radios-0001: the firmware met a
    /// full ring, gave 32 frames more and then nothing, twice in 8 joins).
    /// After [`AGAIN`] of them, the rest and the scan as for any failure.
    #[inline(never)]
    #[optimize(size)]
    fn join_again(&mut self, of: (Bss, u8), now: u64, ms: u64, stuck: bool) {
        if self.again >= AGAIN {
            self.again = 0;
            self.phase = Phase::Rest {
                until: now + RETRY_MS,
            };
            return;
        }
        self.again += 1;
        self.best = Some(of);
        self.not_before = now + ms;
        self.phase = Phase::Rest { until: u64::MAX };
        let _ = rp_logln!(
            RunLog,
            "wi-fi: joined again in {ms} ms (try {})",
            self.again
        );
        if stuck {
            self.revive(now, "no answer to a join");
        }
    }

    /// The saved network's secret for `bss`: the network file read into
    /// the room and wiped there. Its own frame: the card's read (FAT's
    /// mount under it) and the SAE commit's curve work are not under the
    /// session being built (the stack rule, CI 2026-12-11).
    #[inline(never)]
    #[optimize(size)]
    fn secret(
        &mut self,
        bss: &Bss,
        files: &mut dyn Files,
        draw: &mut dyn FnMut() -> [u8; 32],
    ) -> Option<Result<(Secret, &'static [u8]), board::Refused>> {
        // the sealed store's one passphrase, read where the file lies (no
        // store made on the stack: this path goes on to the card, R681's
        // stack rule)
        let at = self.room.len() - 2 * MAX_FRAME;
        let sta = self.sta;
        if let Some(key) = rp_bt::bonds::device_key_read(files) {
            let room = &mut self.room[at..];
            let made = room.get_mut(..board::saved::FILE + 1).and_then(|room| {
                let n = files.read(board::saved::PATH, room)?;
                let pass = board::saved::Store::find(&key, &mut room[..n], bss.name())?;
                Some(board::secret(
                    bss,
                    (!pass.is_empty()).then_some(pass),
                    sta,
                    draw,
                ))
            });
            room.fill(0);
            if made.is_some() {
                return made;
            }
        }
        let net_room = &mut self.room[MAC_ROOM + RADIO_ROOM..MAC_ROOM + RADIO_ROOM + NET_ROOM];
        let made = files
            .read(board::NETWORK_FILE, net_room)
            .and_then(|n| board::network(&net_room[..n]))
            .filter(|(name, _)| *name == bss.name())
            .map(|(_, pass)| board::secret(bss, Some(pass), self.sta, draw));
        net_room.fill(0);
        made
    }

    /// The saved network joined at `bss`: its passphrase read for the
    /// secret and wiped, the session started.
    #[inline(never)]
    #[optimize(size)]
    fn join(
        &mut self,
        bss: Bss,
        now: u64,
        files: &mut dyn Files,
        draw: &mut dyn FnMut() -> [u8; 32],
    ) {
        let t0 = rt::ticks();
        // before the secret: WPA3's is made for our address
        let ask = self.as_last(bss.name(), files, draw);
        let (secret, our_rsn) = match self.secret(&bss, files, draw) {
            Some(Ok(s)) => s,
            Some(Err(why)) => {
                let _ = rp_logln!(RunLog, "wi-fi: not joined: {why:?}");
                self.phase = Phase::Rest { until: u64::MAX };
                return;
            }
            None => {
                let _ = rp_logln!(RunLog, "wi-fi: the network file is gone: not joined");
                self.phase = Phase::Rest { until: u64::MAX };
                return;
            }
        };
        let kind = match secret {
            Secret::Open => "open",
            Secret::Psk(_) => "WPA2 (PSK)",
            Secret::Sae(_) => "WPA3 (SAE)",
        };
        let snonce = draw();
        let Some(r) = self.radio.as_mut() else { return };
        // the channel's receiver and transmitter first: a chip just started
        // again sends nothing on a JOIN alone (wifistart-83)
        if let Err(e) = r.tune(bss.channel).and_then(|()| r.join(&bss)) {
            let _ = rp_logln!(RunLog, "wi-fi: JOIN refused: {e:?}");
            self.join_again((bss, self.level), now, 0, true);
            return;
        }
        let _ = rp_logln!(
            RunLog,
            "wi-fi: joining \"{}\" on channel {} by {kind} (the secret made in {} us)",
            core::str::from_utf8(bss.name()).unwrap_or("?"),
            bss.channel,
            us_since(t0)
        );
        self.counts = Counts::default();
        let at_end = self.room.len() - MAX_FRAME;
        let out = &mut self.room[at_end..];
        let first = Session::start_in(
            &mut self.session,
            (self.sta, &bss, our_rsn),
            secret,
            (snonce, self.xid, ask),
            now,
            out,
        );
        // its address and name servers set by hand, if any (taken when
        // the keys are agreed: before any frame of the address's)
        let m = self.manual_of(files, bss.name());
        if let Some(s) = self.session.as_mut() {
            s.set_manual(m);
        }
        // and its web proxy, for the station once the address comes
        let p = self.proxy_of(files, bss.name());
        self.proxy = rp_player::stream::Proxy::new(p.host(), p.port);
        self.bss = Some(bss);
        self.joined_at = None;
        self.hushed = None;
        self.join_at = now;
        self.phase = Phase::Join { at: now };
        if let Some(r) = self.radio.as_mut() {
            radio::first(
                r,
                first,
                &self.room[at_end..],
                &mut |_| {},
                &mut self.counts,
            );
        }
    }

    /// The session served: every finished send, the ring to empty, the
    /// clock; what changed told.
    #[optimize(size)]
    /// Joined, with an address.
    pub fn is_up(&self) -> bool {
        self.phase == Phase::Up
    }

    /// The drivers' group test: the PC's knock answered, so its datagrams
    /// come only while they are counted; with the seconds here (0: no date
    /// yet), whose change tells the PC how far the clock is out.
    #[inline(never)]
    #[optimize(size)]
    pub fn trial_answer(&mut self, (to, port): ([u8; 4], u16), now: u64) {
        use rp_wifi::radio::Air as _;
        if let Some(r) = &self.radio {
            Self::tell_pool(r);
        }
        let at = self.room.len() - 2 * MAX_FRAME;
        let (rx, out) = self.room[at..].split_at_mut(MAX_FRAME);
        let (Some(r), Some(s), Some(l)) = (self.radio.as_mut(), self.session.as_mut(), self.lease)
        else {
            return;
        };
        let who = (self.sta, l, to);
        let Some(mac) = mac_of(r, s, who, now, (&mut *rx, &mut *out), &mut self.counts) else {
            return;
        };
        let from = (l.addr, crate::image::GROUP_PORT);
        let mut say = *b"rp!\0\0\0\0";
        let secs = crate::ostls::utc_now().and_then(|t| u32::try_from(t).ok());
        say[3..].copy_from_slice(&secs.unwrap_or(0).to_le_bytes());
        if let Some(p) = rp_net::ip::udp(rx, from, (to, port), 1, &say)
            && let Some(n) = s.send(mac, 0x0800, &rx[..p], out)
        {
            let _ = r.send(&out[..n]);
        }
    }

    /// The drivers' group test (R1330): 1,400-byte datagrams to the router's
    /// discard port for 2 s, as fast as the ring takes them, as `rp-wmudp`
    /// sends them under Windows Mobile; counted when acknowledged, where
    /// Windows Mobile counts what it queued.
    #[inline(never)]
    #[optimize(size)]
    ///
    /// `share`: whether the chip makes room for Bluetooth in this round, where
    /// Bluetooth's radio is on; as it was after it.
    pub fn trial_send(&mut self, now: u64, share: bool) {
        use rp_wifi::radio::Air as _;
        const SIZE: usize = 1400;
        static ROOM: rt::Slot<[u8; 2 * MAX_FRAME]> = rt::Slot::new();
        let (Some(r), Some(s), Some(l)) = (self.radio.as_mut(), self.session.as_mut(), self.lease)
        else {
            return;
        };
        let Some(gw) = l.router else {
            let _ = rp_logln!(RunLog, "group: wi-fi send: no router named");
            return;
        };
        // (once a run: the room is the test's for good)
        static KEPT: rt::Global<Option<&'static mut [u8; 2 * MAX_FRAME]>> = rt::Global::new(None);
        let Some(room) = KEPT
            .with(Option::take)
            .or_else(|| ROOM.put_with(|| [0; 2 * MAX_FRAME]))
        else {
            return;
        };
        let (pkt, tx) = room.split_at_mut(MAX_FRAME);
        let at = self.room.len() - 2 * MAX_FRAME;
        let (rx, out) = self.room[at..].split_at_mut(MAX_FRAME);
        // awake, as before any exchange of the OS's
        if r.dozing()
            && r.power_save_every(self.aid, false, 0).is_ok()
            && let Some(n) = s.doze_frame(false, out)
        {
            let _ = r.send(&out[..n]);
        }
        self.busy_at = now;
        let bt = r.bt_on_air();
        if bt != (bt && share) {
            let _ = r.share_air(false);
        }
        let t0 = rt::ticks();
        let ms = || rt::ticks().wrapping_sub(t0) / 13 * 4 / 1_000;
        let mac = mac_of(
            r,
            s,
            (self.sta, l, gw),
            now,
            (&mut *rx, &mut *out),
            &mut self.counts,
        );
        if let Some(mac) = mac {
            while r.sent().is_some() {}
            let start = ms();
            let (mut sent, mut id) = (0u32, 0u16);
            // (counted where they are taken: `serve` took a fifth of them,
            // and the X51v's figures of 2026-12-28 left those out)
            let was = (self.counts.acked, self.counts.unacked);
            let (went, missed) = r.went();
            let (mut acked, mut failed) = (0, 0);
            let mut waiting = None;
            let mut end = start;
            loop {
                rt::check_in();
                let ended = (
                    self.counts.acked.wrapping_sub(was.0),
                    self.counts.unacked.wrapping_sub(was.1),
                );
                if ended != (acked, failed) {
                    (acked, failed) = ended;
                    end = ms();
                }
                let gone = ms() - start;
                if gone >= 2_000 && (acked + failed >= sent || gone >= 2_500) {
                    break;
                }
                radio::serve(
                    r,
                    s,
                    now + u64::from(ms()),
                    (&mut *rx, &mut *out),
                    &mut |_| {},
                    &mut self.counts,
                );
                if gone >= 2_000 {
                    continue;
                }
                let n = waiting.take().or_else(|| {
                    id = id.wrapping_add(1);
                    let p = rp_net::ip::udp(pkt, (l.addr, 5250), (gw, 9), id, &[0x5A; SIZE])?;
                    s.send(mac, 0x0800, &pkt[..p], tx)
                });
                let Some(n) = n else { break };
                if r.send(&tx[..n]) {
                    sent += 1;
                } else {
                    waiting = Some(n);
                }
            }
            let took = (end - start).max(1);
            let _ = rp_logln!(
                RunLog,
                "group: wi-fi send: {acked} of {sent} datagrams of {SIZE} bytes acknowledged ({failed} not) in {took} ms: {} kbit/s; {} tries unanswered, at 1/2/5.5/11 went {:?}; room made for Bluetooth {}",
                acked * SIZE as u32 * 8 / took,
                r.went().1.wrapping_sub(missed),
                core::array::from_fn::<u32, 4, _>(|i| r.went().0[i].wrapping_sub(went[i])),
                r.bt_on_air()
            );
        } else {
            let _ = rp_logln!(RunLog, "group: wi-fi send: the router never answered");
        }
        if r.bt_on_air() != bt {
            let _ = r.share_air(bt);
        }
        KEPT.with(|k| *k = Some(room));
    }

    fn serve(&mut self, now: u64, note: &mut dyn FnMut(Note)) {
        let (Some(r), Some(s)) = (self.radio.as_mut(), self.session.as_mut()) else {
            return;
        };
        let at = self.room.len() - 2 * MAX_FRAME;
        let (rx, out) = self.room[at..].split_at_mut(MAX_FRAME);
        // power save (wireless.md "Power save"): awake before the OS's own
        // exchange sends, dozing as the setting says once up; a stream
        // playing holds the radio awake in Auto and On alike (Android's
        // Wi-Fi lock for a streaming app: dozing, each frame would wait a
        // beacon, about 100 ms, and the music would starve)
        // (sound coming in, not a connection open in silence: today-0162's
        // organizer connection held the radio awake for good, taking the
        // shared air from the headset's music)
        // R894: a recording sending to LegacySync holds it awake too (Android's
        // Wi-Fi lock in a photo backup: dozing, each bite waited for a
        // beacon and a recording came at 6 KB/s), but never under a
        // headset's music (`rx_ours`: R866's shared air)
        let busy = if crate::osradio::playing() {
            "a stream"
        } else if crate::osdir::fetching() {
            "a station list"
        } else if crate::osstreets::fetching() {
            "a street map"
        } else if crate::oscover::fetching()
            || crate::ossong::fetching()
            || crate::oslogo::fetching()
        {
            "a cover"
        } else if crate::osstreets::fetching() {
            "a street map"
        } else if crate::osdays::fetching() {
            "the days' hours"
        } else if crate::oslyrics::fetching() {
            "a song's lyrics"
        } else if !self.rx_ours && crate::osradio::sending(now) {
            "a recording"
        } else {
            ""
        };
        let streaming = !busy.is_empty();
        let checking = self.check.is_some() || self.ping.is_some();
        STILL.store(
            RUNS.load(core::sync::atomic::Ordering::Relaxed)
                && r.dozing()
                && !(streaming || checking || crate::osradio::active()),
            core::sync::atomic::Ordering::Relaxed,
        );
        if checking || streaming {
            self.busy_at = now;
        }
        // R1151 (kit 20: joined and still for hours, the radio never dozed,
        // and nothing in the log said why)
        let held = if streaming {
            busy
        } else if checking {
            "a check"
        } else if self.doze == Doze::Off {
            "the Power save setting, OFF"
        } else {
            ""
        };
        if held != self.held.0 {
            self.held = (held, now, false);
        } else if !held.is_empty() && !self.held.2 && now.saturating_sub(self.held.1) >= HELD_MS {
            self.held.2 = true;
            let _ = rp_logln!(RunLog, "wi-fi: kept awake {} s by {held}", HELD_MS / 1_000);
        }
        AIR.with(|a| *a = (self.counts.sent, self.counts.taken, r.dozing()));
        let doze = s.up()
            && !streaming
            && match self.doze {
                Doze::Auto => now.saturating_sub(self.busy_at) >= DOZE_AFTER_MS,
                Doze::On => true,
                Doze::Off => false,
            }
            && !(STAY_AWAKE && self.burst.on(now));
        // R885, R937: under a headset's card music, how Wi-Fi wakes
        // (`image::wake_pick`): every fifth beacon, kept while the music
        // plays clean, moved to every beacon or awake only after a 10 s
        // window lagged (today-0180 lagged at every fifth; today-0216's
        // trial of awake cut out)
        let pick = crate::image::wake_pick();
        let doze = if self.rx_ours && s.up() && !streaming {
            pick != 2
        } else {
            doze
        };
        let every = if doze && self.rx_ours && pick == 0 {
            DEEP_EVERY
        } else {
            0
        };
        // R673: a search's slice: told to keep our frames (dozing already, it
        // does), and awake behind it
        let hush = self.hush && s.up();
        if hush != self.hushed.is_some() {
            self.hushed = hush.then_some(now);
            if !r.dozing()
                && let Some(n) = s.doze_frame(hush, out)
            {
                let _ = rp_wifi::radio::Air::send(r, &out[..n]);
            }
        }
        if !hush && (doze != r.dozing() || every != r.every()) {
            let was = r.dozing();
            let told = r.power_save_every(self.aid, doze, every);
            if told.is_ok()
                && doze != was
                && let Some(n) = s.doze_frame(doze, out)
            {
                let _ = rp_wifi::radio::Air::send(r, &out[..n]);
            }
            let _ = rp_logln!(
                RunLog,
                "wi-fi: power save {doze}, waking every {} beacons: {told:?}",
                every.max(1)
            );
        }
        // R1151: once joined no beacon but the one of ours that is due
        if !hush {
            let see = match (s.up(), s.beacon_due(now)) {
                (false, _) => Beacons::All,
                (true, true) => Beacons::Ours,
                (true, false) => Beacons::None,
            };
            if let Err(e) = r.beacons(see) {
                let _ = rp_logln!(RunLog, "wi-fi: the beacons' filter {see:?} refused: {e:?}");
            }
        }
        if s.up() {
            let dt = now.saturating_sub(self.tally.last).min(1_000) as u32;
            self.tally.last = now;
            if r.dozing() {
                self.tally.dozed += dt;
            }
            self.tally.ms += dt;
            if self.tally.ms >= TALLY_MS {
                let t = core::mem::take(&mut self.tally);
                let taken = self.counts.taken;
                let _ = rp_logln!(
                    RunLog,
                    "wi-fi: joined {} s: dozed {} s, {} frames taken, served in {} us",
                    t.ms / 1_000,
                    t.dozed / 1_000,
                    taken.wrapping_sub(t.taken),
                    t.ticks / 13 * 4
                );
                Self::tell_pool(r);
                (self.tally.last, self.tally.taken) = (now, taken);
            }
        }
        let t_serve = rt::ticks();
        let mut ev = [None; 4];
        let mut k = 0;
        let check = &mut self.check;
        let ping = &mut self.ping;
        // R763's internet radio: the stack served only while a station is
        // wanted or playing
        let station = crate::osradio::active();
        let mut exchange = false;
        let burst = &mut self.burst;
        radio::serve(
            r,
            s,
            now,
            (&mut *rx, &mut *out),
            &mut |o| match o {
                Out::Event(e) => {
                    if let Some(slot) = ev.get_mut(k) {
                        *slot = Some(e);
                        k += 1;
                    }
                }
                Out::Payload(et, p) => {
                    burst.took(p.len(), now);
                    if let Some(c) = check.as_mut() {
                        c.input(et, p, now);
                    }
                    if let Some((pg, _)) = ping.as_mut() {
                        pg.input(et, p, now);
                    }
                    if station {
                        crate::osradio::input(et, p, now);
                    }
                    if crate::image::GROUP_TEST && crate::image::group_heard(et, p) {
                        exchange = true;
                    }
                }
            },
            &mut self.counts,
        );
        self.tally.ticks = self
            .tally
            .ticks
            .wrapping_add(rt::ticks().wrapping_sub(t_serve));
        if exchange {
            self.busy_at = now;
        }
        if station && !hush {
            while let Some((to, et, n)) = crate::osradio::poll(now, rx) {
                if let Some(m) = s.send(to, et, &rx[..n], out) {
                    let _ = rp_wifi::radio::Air::send(r, &out[..m]);
                }
            }
        }
        if let Some(c) = check.as_mut() {
            while !hush && let Some((to, et, n)) = c.poll(now, rx) {
                if let Some(m) = s.send(to, et, &rx[..n], out) {
                    let _ = rp_wifi::radio::Air::send(r, &out[..m]);
                }
            }
            if c.done() {
                let a = c.answers();
                let _ = rp_logln!(RunLog, "wi-fi: the check: {a:?}");
                note(Note::WifiChecked {
                    router: hop(a.router),
                    lookup: hop(a.lookup),
                    internet: hop(a.internet),
                });
                *check = None;
            }
        }
        if let Some((pg, told)) = ping.as_mut() {
            while !hush && let Some((to, et, n)) = pg.poll(now, rx) {
                if let Some(m) = s.send(to, et, &rx[..n], out) {
                    let _ = rp_wifi::radio::Air::send(r, &out[..m]);
                }
            }
            let now_r = pg.replies();
            let done = pg.done();
            if now_r != *told || done {
                *told = now_r;
                let replies = now_r.map(|e| match e {
                    rp_net::ping::Reply::Waiting => rp_app::radio::Echo::Waiting,
                    rp_net::ping::Reply::Ms(ms) => {
                        rp_app::radio::Echo::Ms(ms.min(u32::from(u16::MAX)) as u16)
                    }
                    rp_net::ping::Reply::None => rp_app::radio::Echo::NoAnswer,
                    rp_net::ping::Reply::NoRoute => rp_app::radio::Echo::NoRoute,
                });
                note(Note::WifiPinged { replies, done });
                if done {
                    // element by element: the array's own printer was 808 B
                    // more (os-slim F3)
                    let [a, b, c, d] = now_r;
                    let _ = rp_logln!(RunLog, "wi-fi: the ping: [{a:?}, {b:?}, {c:?}, {d:?}]");
                    *ping = None;
                }
            }
        }
        self.live_level(now, note);
        for e in ev.into_iter().flatten() {
            match e {
                Event::Joined(aid) => {
                    self.aid = aid;
                    if let (Some(r), Some(b)) = (self.radio.as_mut(), self.bss.as_ref()) {
                        r.joined(b, self.seed);
                    }
                    self.joined_at = Some(now);
                }
                Event::Up(lease) => {
                    self.busy_at = now;
                    let Some(b) = self.bss.as_ref() else { continue };
                    let mut name = [0u8; 32];
                    let n = b.name().len().min(32);
                    name[..n].copy_from_slice(&b.name()[..n]);
                    note(Note::WifiJoined {
                        name,
                        len: n as u8,
                        addr: lease.addr,
                    });
                    let _ = rp_logln!(
                        RunLog,
                        "wi-fi: up: joined at {:?} ms, address {}.{}.{}.{} at {} ms",
                        self.joined_at.map(|j| j.saturating_sub(self.join_at)),
                        lease.addr[0],
                        lease.addr[1],
                        lease.addr[2],
                        lease.addr[3],
                        now.saturating_sub(self.join_at)
                    );
                    (self.cycles, self.again) = (0, 0);
                    self.addr = lease.addr;
                    self.lease = Some(lease);
                    self.keep_last = true;
                    crate::osradio::proxy(self.proxy);
                    crate::osradio::link(self.sta, Some(lease));
                    self.up_at = now;
                    if let Some(i) = self.info(now) {
                        note(Note::WifiInfo(i));
                    }
                    self.phase = Phase::Up;
                }
                Event::Down(d) => {
                    let _ = rp_logln!(RunLog, "wi-fi: down: {d:?}; {:?}", self.counts);
                    crate::osradio::link(self.sta, None);
                    self.session = None;
                    let of = self.bss.take().map(|b| (b, self.level));
                    self.lease = None;
                    self.check = None;
                    self.ping = None;
                    note(Note::WifiLeft);
                    // the wrong password: said, and not tried every 5 s
                    // until the app asks again (Windows Mobile's "cannot
                    // connect" stopped too)
                    let wrong = matches!(
                        d,
                        rp_wifi::session::Down::Keys
                            | rp_wifi::session::Down::Join(rp_drv_acx100::join::Why::SaeFailed)
                    );
                    if wrong {
                        note(Note::WifiRefused(rp_app::radio::WifiWhy::WrongPassword));
                    }
                    // the address set by hand is another device's: said,
                    // and not taken again every 5 s
                    let clash = d == rp_wifi::session::Down::Clash;
                    if clash {
                        note(Note::WifiRefused(rp_app::radio::WifiWhy::Clash));
                    }
                    let wrong = wrong || clash;
                    self.phase = Phase::Rest {
                        until: match d {
                            _ if wrong => u64::MAX,
                            // the access point went, not the network: its
                            // strongest one looked for at once
                            rp_wifi::session::Down::Lost => now,
                            _ => now + RETRY_MS,
                        },
                    };
                    // the same access point again, with no scan first
                    use rp_drv_acx100::join::Why;
                    if let (rp_wifi::session::Down::Join(why), Some(of)) = (d, of) {
                        match why {
                            // when it says (its hold on our last
                            // association ends by then)
                            Why::Later(ms) => {
                                self.join_again(of, now, u64::from(ms), false);
                            }
                            // no answer at all: heard a moment ago, so our
                            // own chip is suspected first
                            Why::NoAuthAnswer | Why::NoAssocAnswer => {
                                self.join_again(of, now, 0, true);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
}

/// The drivers' group test: who has `target`'s address, by the ping the
/// Wireless app sends (3 s at most).
#[inline(never)]
#[optimize(size)]
fn mac_of(
    r: &mut Radio<Mmio>,
    s: &mut Session<'_>,
    (me, l, target): ([u8; 6], rp_net::dhcp::Lease, [u8; 4]),
    now: u64,
    (rx, out): (&mut [u8], &mut [u8]),
    counts: &mut Counts,
) -> Option<[u8; 6]> {
    use rp_wifi::radio::Air as _;
    let t0 = rt::ticks();
    let mut ping = rp_net::ping::Ping::new(me, l, target, 0x5250);
    loop {
        let ms = rt::ticks().wrapping_sub(t0) / 13 * 4 / 1_000;
        if ms > 3_000 {
            return None;
        }
        rt::check_in();
        let t = now + u64::from(ms);
        radio::serve(
            r,
            s,
            t,
            (&mut *rx, &mut *out),
            &mut |o| {
                if let Out::Payload(et, p) = o {
                    ping.input(et, p, t);
                }
            },
            counts,
        );
        while let Some((to, et, n)) = ping.poll(t, rx) {
            if et == 0x0800 {
                return Some(to);
            }
            if let Some(m) = s.send(to, et, &rx[..n], out) {
                let _ = r.send(&out[..m]);
            }
        }
    }
}

/// A check's answer as the app names it.
#[optimize(size)]
fn hop(a: rp_net::check::Answer) -> Hop {
    use rp_net::check::Answer;
    match a {
        Answer::Ms(ms) => Hop::Ms(ms.min(u32::from(u16::MAX)) as u16),
        Answer::None | Answer::Waiting => Hop::NoAnswer,
        Answer::Skipped => Hop::Skipped,
    }
}

/// A network's lock as the app names it.
#[optimize(size)]
fn lock(b: &Bss) -> Lock {
    match b.protection {
        Protection::Open => Lock::Open,
        Protection::Wep => Lock::Wep,
        Protection::Wpa => Lock::Wpa,
        Protection::Rsn if b.sae_ccmp => Lock::Wpa3,
        Protection::Rsn if b.psk_ccmp => Lock::Wpa2,
        Protection::Rsn => Lock::Other,
    }
}

#[optimize(size)]
fn us_since(t0: u32) -> u64 {
    u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
}

/// The Wireless app's Wi-Fi asks, taken from the shell's one queue by
/// whichever service reads it and kept here for [`Wifi::ask`].
static ASKS: rt::Global<[Option<Ask>; 4]> = rt::Global::new([None; 4]);

/// Wi-Fi's frames sent and taken in so far, and whether it dozes (the
/// music's log, R850: what Wi-Fi did on the air while a headset played).
static AIR: rt::Global<(u32, u32, bool)> = rt::Global::new((0, 0, false));

/// Wi-Fi's frames sent and taken in so far, and whether it dozes now.
pub(crate) fn air() -> (u32, u32, bool) {
    AIR.with(|a| *a)
}
/// Whether Wi-Fi is on, for the radios' note Bluetooth sends.
static ON: rt::Global<bool> = rt::Global::new(false);
/// The low battery's hold on the radio (`rp_wifi::low`).
static LOW: rt::Global<rp_wifi::low::Guard> = rt::Global::new(rp_wifi::low::Guard::NEW);
/// The last switch of Wi-Fi, to be kept on the card.
static WANTED: rt::Global<Option<bool>> = rt::Global::new(None);
/// The kept switch read back (once, after start).
static RESTORED: rt::Global<bool> = rt::Global::new(false);

/// Where the Wi-Fi switch is kept: one byte, 1 on, 0 off (kit os-0041:
/// Wi-Fi started off every time; once on, it rejoined by itself). Windows
/// Mobile keeps the radio's state in its registry across resets; ours
/// keeps the switch only, never the battery's turning it off for the
/// user.
pub const ON_PATH: &str = "RetroPane/wifi/on.bin";

/// The open program's ask, noted when it is the Wi-Fi switch.
pub fn remember(a: Ask) {
    if let Ask::WifiPower(on) = a {
        WANTED.with(|w| *w = Some(on));
    }
}

/// The switch to keep on the card, if one came since.
pub fn take_wanted() -> Option<bool> {
    WANTED.with(Option::take)
}

/// Whether the kept switch is due to be read back (3 s after start, past
/// the first screen; once).
pub fn restore_due(now_ms: u64) -> bool {
    now_ms > 3_000 && RESTORED.with(|r| !core::mem::replace(r, true))
}

/// A battery reading for the low battery's hold: Wi-Fi turned off at 5%
/// off the dock, back on by itself when docked or at 10% if it was on.
#[optimize(size)]
pub fn battery(level: u8, docked: bool) {
    use rp_wifi::low::Do;
    match LOW.with(|g| g.battery(level, docked, is_on())) {
        Do::Off => {
            let _ = rp_logln!(RunLog, "wi-fi: off, the battery at {level}%");
            queue(Ask::WifiPower(false));
        }
        Do::On => {
            let _ = rp_logln!(
                RunLog,
                "wi-fi: back on, the battery at {level}% (docked {docked})"
            );
            queue(Ask::WifiPower(true));
        }
        Do::Nothing => {}
    }
}

/// Whether ask `a` goes ahead: a switch-on is refused while the battery
/// holds the radio off (its reason told); a switch-off then means it
/// stays off.
#[optimize(size)]
pub fn low_allows(a: Ask) -> bool {
    LOW.with(|g| match a {
        Ask::WifiPower(true) => g.allows_on(),
        Ask::WifiPower(false) => {
            if !g.allows_on() {
                g.forget();
            }
            true
        }
        _ => true,
    })
}

/// Whether `a` is Wi-Fi's.
#[optimize(size)]
pub fn is_wifi(a: Ask) -> bool {
    matches!(
        a,
        Ask::WifiPower(_)
            | Ask::WifiScan
            | Ask::WifiLeave
            | Ask::WifiJoin
            | Ask::WifiCheck
            | Ask::WifiSave { .. }
            | Ask::WifiForget { .. }
            | Ask::WifiInfo
            | Ask::WifiRenew
            | Ask::WifiPing(_)
            | Ask::WifiAddress { .. }
            | Ask::WifiAddressOf { .. }
            | Ask::WifiDoze(_)
    )
}

/// Settings kept, as the app reads them (both flat, zeros none).
fn address_of(m: rp_wifi::session::Manual) -> rp_app::radio::WifiAddress {
    rp_app::radio::WifiAddress {
        by_hand: m.by_hand(),
        addr: m.addr,
        mask: m.mask,
        router: m.router,
        dns: m.dns,
        proxy: rp_app::radio::WifiProxy::default(),
    }
}

/// The app's settings as kept: by DHCP, the address part zeroed.
fn manual_from(a: rp_app::radio::WifiAddress) -> rp_wifi::session::Manual {
    let h = |ip: [u8; 4]| if a.by_hand { ip } else { [0; 4] };
    rp_wifi::session::Manual {
        addr: h(a.addr),
        mask: h(a.mask),
        router: h(a.router),
        dns: a.dns,
    }
}

/// `a` kept for Wi-Fi.
#[optimize(size)]
pub fn queue(a: Ask) {
    ASKS.with(|q| {
        if let Some(s) = q.iter_mut().find(|s| s.is_none()) {
            *s = Some(a);
        }
    });
}

/// The oldest Wi-Fi ask.
#[optimize(size)]
pub fn take() -> Option<Ask> {
    ASKS.with(|q| rp_app::radio::take_ask(q))
}

/// Whether Wi-Fi is on.
#[optimize(size)]
pub fn is_on() -> bool {
    ON.with(|o| *o)
}

/// Wi-Fi's on-state recorded (after each ask).
#[optimize(size)]
pub fn set_on(on: bool) {
    ON.with(|o| *o = on);
}
