//! Bluetooth input as an OS service (ADR-0033 P-S3 in the OS, R667): a
//! keyboard, mouse or game controller paired once (`rp-bthid` today; the
//! Settings screen later) works in every program with nothing to install.
//! Polled from the OS's own loop, never blocking: each [`Service::poll`]
//! takes at most one packet from the radio.
//!
//! The radio is connectable to its bonded devices only (page scan on,
//! inquiry scan off: never discoverable, ADR-0033 R6); a bonded device
//! that wakes connects to us, as HID devices do. Its link is
//! authenticated with the kept key and encrypted before any channel opens
//! (`rp_bt::conn`); a device not in the bond store is refused at the
//! connection request. Its reports become the OS's actions through
//! `rp-hid`: a keyboard's keys and a mouse's motion through its keymap
//! (ADR-0033 P4, P5); a controller's stick and buttons as the D-pad's.
//!
//! Rule 0. Windows Mobile's Widcomm HID profile keeps the radio
//! discoverable while Bluetooth is "on" and asks the user to accept each
//! reconnection's HID service; ours is never discoverable outside pairing,
//! takes bonded devices without a prompt and refuses everything else
//! before a parser runs. A controller's layout comes from its bond (read
//! once at pairing), so a reconnecting controller works at once.

use rp_bt::allow::{Transport, psm};
use rp_bt::bonds::Kind;
use rp_bt::conn::{Note, reason};
use rp_bt::event::Found;
use rp_bt::inquiry::{Do, Inquiry};
use rp_bt::{Addr, hidp, l2cap};
use rp_devdb::Target;
use rp_drv_brf6150::Port;
use rp_hid::Layout;
use rp_hid::keymap::{Action, Keys};

use crate::host::{FRAME, Host};
use crate::{Uart, ask_with};

/// R1032: the hopping map offered every channel again when the radio has
/// it at this many or fewer (the specification's floor is 20).
pub const REFRESH_AT: u8 = 22;
/// R1032: at most one refresh a minute.
pub const REFRESH_GAP_MS: u32 = 60_000;
/// R1032's switch: the refresh on (the next kit measures it, the log
/// saying each one and the map after).
const CHANNEL_REFRESH: bool = true;
/// HCI_Write_Scan_Enable.
const WRITE_SCAN_ENABLE: u16 = 0x0C1A;
/// R941: Write Page Scan Activity and Write Page Scan Type (HCI 7.3.20,
/// 7.3.52).
const WRITE_PAGE_SCAN_ACTIVITY: u16 = 0x0C1C;
/// R945: R941's interlaced page scan every 640 ms asked of the radio.
/// Off from R945: since c0329fe5 set it, no bonded device had reconnected;
/// today-0208 cleared it (the hang was R945's QoS command, both bonds
/// came back with the scan off). R1031: on again. today-0241: the
/// controller turned on while the A50 streamed never got a Connection
/// Request through (none in the link events until 252 s), the radio's
/// own scan (11.25 ms each 1.28 s) leaving a 5 s call few windows.
const INTERLACED_SCAN: bool = true;
const WRITE_PAGE_SCAN_TYPE: u16 = 0x0C47;
/// R941 (2026-12-21, kit c8a72c78): the chip's default page scan (11.25 ms
/// each 1.28 s, standard) gave a bonded controller's call few slots once
/// the headset's sound took the radio, and it gave up (a PS4 controller
/// pages for about 5 s). BlueZ's fast-connectable mode scans interlaced
/// every 160 ms; here interlaced every 640 ms: two trains a window, a call
/// heard well inside one second, at 3.5% of the radio's time (BlueZ's 14%:
/// the battery's rule). In 0.625 ms slots, little-endian: interval,
/// window.
const PAGE_SCAN_ACTIVITY: [u8; 4] = [0x00, 0x04, 0x12, 0x00];
/// Page scan only: connectable, never discoverable.
const PAGE_SCAN: u8 = 0x02;

/// A stick's travel from centre (of 0-255) that counts as a direction.
const STICK: i32 = 64;
/// A held direction repeats after this long, then this often (ms).
const STICK_FIRST: u32 = 400;
const STICK_EVERY: u32 = 150;

/// The controller's buttons as the OS's (Claude's call, the PS4
/// controller's order, which most DirectInput controllers share: 1
/// Square, 2 Cross, 3 Circle, 4 Triangle, 9 Share, 10 Options, 13 PS):
/// Cross is Enter, Circle Back, Options Start, PS the program
/// switcher.
const BUTTONS: [(u32, Action); 4] = [
    (1 << 1, Action::Enter),
    (1 << 2, Action::Back),
    (1 << 9, Action::Start),
    (1 << 12, Action::SwitchApps),
];

/// What the service reports for the OS's log.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A bonded device connected and its link is secure.
    Connected(Addr, Kind),
    /// Its link closed.
    Gone(Addr),
    /// A connection refused (not bonded, or no room): its reason.
    Refused(Addr, u8),
    /// A report passed over (malformed for its layout).
    BadReport,
    /// A device found by the search, or its name come: its number
    /// ([`Service::seen`]).
    Found(u8),
    /// The search ended.
    SearchDone,
    /// The search refused by the radio: its status.
    SearchFailed(u8),
    /// The pairing asked bonded with this device, its link secure (the
    /// caller saves the store).
    Paired(Addr),
    /// The pairing asked ended without a bond.
    PairFailed(Fail),
    /// A controller paired just now: its report descriptor read by SDP
    /// and kept in its bond (the caller saves the store again).
    Described(Addr),
    /// A headset that refused its kept key paired again with a new one
    /// (R1018): the caller saves the store.
    Rekeyed(Addr),
    /// A headset's stream runs: the OS's sound goes to it (M6).
    Streaming(Addr),
    /// A headset's session ended: why, in words.
    SinkOver(Addr, &'static str),
    /// A phone or a PC offers a file (R677): its name is
    /// [`Service::offered`], its length if said; the user answers by
    /// [`Service::share_decide`] (30 s with no answer is a no).
    Offered(Addr, Option<u32>),
    /// A file received whole and kept in the shared folder: its bytes.
    Received(Addr, u32),
    /// A file taken whole by the peer.
    Sent(Addr),
    /// The peer changed the shared folder (deleted, moved or made).
    FilesChanged(Addr),
    /// A transfer stopped: nothing of it kept.
    TransferStopped(Addr),
    /// The link's signal moved ([`rp_bt::signal`]): its percent, and the
    /// raw reads it came from (for the mapping's check on the X51v).
    Signal {
        /// 0 to 100.
        percent: u8,
        /// Read RSSI's dB from the golden range, if this read was it.
        rssi: Option<i8>,
        /// Get Link Quality's 0 to 255, if this read was it.
        quality: Option<u8>,
    },
}

use crate::Hex;

/// An event as the run log writes it: its name, the device's address in
/// hex (written by hand: R690's room).
impl core::fmt::Debug for Event {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (name, a): (&str, Option<Addr>) = match *self {
            Event::Connected(a, k) => return write!(f, "Connected({}, {k:?})", Hex(a)),
            Event::Gone(a) => ("Gone", Some(a)),
            Event::Refused(a, why) => return write!(f, "Refused({}, {why:#04x})", Hex(a)),
            Event::BadReport => ("BadReport", None),
            Event::Found(i) => return write!(f, "Found({i})"),
            Event::SearchDone => ("SearchDone", None),
            Event::SearchFailed(s) => return write!(f, "SearchFailed({s:#04x})"),
            Event::Paired(a) => ("Paired", Some(a)),
            Event::PairFailed(why) => return write!(f, "PairFailed({why:?})"),
            Event::Described(a) => ("Described", Some(a)),
            Event::Rekeyed(a) => ("Rekeyed", Some(a)),
            Event::Streaming(a) => ("Streaming", Some(a)),
            Event::SinkOver(a, why) => return write!(f, "SinkOver({}, {why})", Hex(a)),
            Event::Offered(a, len) => return write!(f, "Offered({}, {len:?})", Hex(a)),
            Event::Received(a, n) => return write!(f, "Received({}, {n})", Hex(a)),
            Event::Sent(a) => ("Sent", Some(a)),
            Event::FilesChanged(a) => ("FilesChanged", Some(a)),
            Event::TransferStopped(a) => ("TransferStopped", Some(a)),
            Event::Signal {
                percent,
                rssi,
                quality,
            } => {
                // the raw reads as numbers (none: 0x80 and 0x100), not
                // Option's Debug (the image's room)
                let r = rssi.map_or(-128, i16::from);
                let q = quality.map_or(0x100, u16::from);
                return write!(f, "Signal({percent}%, rssi {r}, quality {q})");
            }
        };
        match a {
            Some(a) => write!(f, "{name}({})", Hex(a)),
            None => f.write_str(name),
        }
    }
}

/// R948: a PS4 controller asked for its full reports (the touchpad's):
/// off until the full reports stream on the X51v (today-0188 to today-0197:
/// every run that asked died in seconds or crawled at 4 reports a second).
const FULL_REPORTS: bool = true;

/// File transfer on this radio (ADR-0033 P3: not on the built-in radio's
/// PIN pairing): a constant, so this image carries none of its code while
/// it is off (29 KB), and every path below it falls away.
pub const FILES: bool = rp_bt::allow::files_allowed(Transport::BuiltIn);

/// How long the owner has to answer a file offered (Android's and our
/// design's 30 s; no answer is a no).
const OFFER_MS: u32 = 30_000;

/// The session's news as the service's event for peer `a`.
fn share_event(a: Addr, e: rp_bt::obex::Event) -> Event {
    use rp_bt::obex::Event as E;
    match e {
        E::Offer { len, .. } => Event::Offered(a, len),
        E::Received { len, .. } => Event::Received(a, len),
        E::Sent { .. } => Event::Sent(a),
        E::Changed => Event::FilesChanged(a),
        E::Stopped => Event::TransferStopped(a),
    }
}

/// Why a pairing ended without a bond.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fail {
    /// The device refused the PIN (authentication failed).
    WrongPin,
    /// No answer, the link gone or the radio refused the page.
    TimedOut,
}

/// A device the search found, as the app knows it.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// What it answered.
    pub found: Found,
    /// Its name (the first `len` bytes; empty while unknown).
    pub name: [u8; 32],
    /// The name's length.
    pub len: u8,
    /// Its kind, where this X51v has a profile for it.
    pub kind: Option<Kind>,
}

/// Devices a search keeps numbers for.
pub const SEEN: usize = 16;

/// A pairing gives up after this long (ms): a keyboard's PIN typed slowly
/// included.
pub const PAIR_MS: u32 = 60_000;

/// The pairing under way.
#[derive(Clone, Copy)]
struct Paging {
    addr: Addr,
    /// Its link, once connected.
    link: Option<u16>,
    kind: Kind,
    since: u32,
    /// The page's scan mode and clock, and the PIN: a page that met
    /// silence is sent again (the A50 missed its first, bta2dp-0023).
    scan_mode: u8,
    clock: u16,
    pin: [u8; 16],
    len: u8,
    pages: u32,
}

/// The device on the link.
struct Dev {
    addr: Addr,
    /// Its link.
    link: u16,
    kind: Kind,
    layout: Layout,
    keys: Keys,
    control: Option<u16>,
    interrupt: Option<u16>,
    /// R945 (kit 0eafa71e, proven: 153 full reports came to channel
    /// 0x0040 while `interrupt` was 0x0043): a second interrupt channel,
    /// the one the controller opened to us as we opened ours to it. Its
    /// reports are read as the first's.
    interrupt_too: Option<u16>,
    /// R945 (today-0195: the controller opened its own HID channels while
    /// its record was read, the X51v opened a second pair after, and the
    /// pad slowed to 4 reports a second and stopped): the HID channels this
    /// host asked for. One the device opened is kept; ours on the same
    /// protocol is closed, never two sessions at once.
    mine: [Option<u16>; 2],
    /// The controller's buttons and stick direction held, and when the
    /// direction next repeats.
    buttons: u32,
    dir: Option<(Action, u32)>,
    /// R941: when its link was secured (its HID channels opened by this
    /// host if the device hasn't 2 s after), and its full report asked for
    /// (R938: once its first report came, not as its channels open: kit
    /// de482bca's controller dropped 2.5 s after the early ask, twice).
    since: u32,
    asked_full: bool,
    /// R945: HID's control channel asked for on this link (once: beside
    /// SDP for a controller just paired, else after it).
    hid_asked: bool,
    /// R945: its layout asked by SDP on a reconnect (once a link), its
    /// bond holding none.
    layout_asked: bool,
    /// Paired just now: this host opens HID's channels (a device opens
    /// them itself only when it reconnects).
    opens: bool,
    /// A controller paired just now: SDP's channel, the bytes of its
    /// record read so far (in the caller's room) and the request's id.
    sdp: Option<u16>,
    have: usize,
    tid: u16,
    /// Its Device ID record asked for (after the HID record).
    asking_ids: bool,
}

/// A listed controller's map ([`Service::set_map`]), the axes its layout
/// has, and the mapped buttons held: kept in the service (in its slot),
/// not in [`Dev`], which `on_secure` builds in its frame (the stack
/// rule).
struct Mapped {
    pad: rp_devdb::Pad,
    axes: rp_hid::Axes,
    held: u32,
}

/// A PS4 controller's reports beside a headset's sound
/// (`rp_bt::padover::beside_sound_ms`).
#[derive(Clone, Copy, Debug)]
pub struct PadAir {
    /// The radio's pieces its last full report came in (0: none yet).
    pub parts: u8,
    /// The interval it was last asked for (ms; 0: never asked).
    pub set: u8,
    /// Its reports since the log last took the count.
    pub reports: u16,
    /// Its longer packets asked for on this link.
    asked: bool,
    /// When the OS's music last passed (ms), if it has.
    music_at: Option<u32>,
}

impl PadAir {
    const NEW: Self = Self {
        parts: 0,
        set: 0,
        reports: 0,
        asked: false,
        music_at: None,
    };
}

/// HCI_Change_Connection_Packet_Type (Bluetooth 1.2, Vol 2 Part E 7.1.14).
const CHANGE_PACKET_TYPE: u16 = 0x040F;

/// The music over this long gives the controller its own pace back (ms).
const PAD_ALONE_MS: u32 = 5_000;

/// The service: the host, its frame and the device on the link.
pub struct Service {
    /// The host (its bonds loaded by the caller from the card).
    pub host: Host,
    frame: [u8; FRAME],
    dev: Option<Dev>,
    /// R938: a controller's touchpad as the mouse.
    touch: rp_bt::padover::Touch,
    /// The controller's share of the air under music.
    pad_air: PadAir,
    /// Reports read.
    pub reports: u32,
    /// R945, for the log: the controller's full reports read, and the
    /// pointer moves its touchpad gave.
    pub fulls: u32,
    pub points: u32,
    /// R945 (kit c8a72c78 froze on the controller's connecting, an Up
    /// repeating for a minute): its reports refused, when the last was
    /// read, whether it sends without stopping (two reports under 50 ms
    /// apart: a PS4 controller does), and its first full report's first
    /// bytes as they came (0 kept: none yet), for the log.
    pub bad: u32,
    pub last_rep: u32,
    /// R937: the longest gap (ms) between two reports a second or less
    /// apart, since the run log last took it: the controller's
    /// responsiveness under sniff.
    pub rep_gap: u32,
    streams: bool,
    pub first_full: [u8; 16],
    pub first_full_n: u8,
    /// R946: pages a search stopped (for the log).
    pub stopped_pages: u8,
    /// R945 (kit c8a72c78's controller went 3 s after its records were
    /// read, 0 reports sent): its HID channels as they went, for the log:
    /// bit 0 control opened, 1 interrupt opened, 2 control refused, 3
    /// interrupt refused, 4 one closed, 5 SDP refused.
    pub hid_ch: u8,
    /// R945: the link's channel notes as they came (the last 8): each
    /// kind (1 opened by us, 2 opened by the device, 3 closed, 4 refused)
    /// << 48, its PSM << 32, then its CID or the refusal's result.
    pub chan_log: [u64; 8],
    /// Channel notes so far.
    pub chan_n: u32,
    /// The search: its inquiry, whether it runs, the devices numbered.
    inq: Inquiry,
    searching: bool,
    seen: [Option<Seen>; SEEN],
    cmd: [u8; 32],
    /// The pairing asked.
    paging: Option<Paging>,
    /// The connected controller's map, if listed.
    map: Option<Mapped>,
    /// The headset the OS plays to (M6), from its page to its stream.
    sink: Option<crate::sink::Sink>,
    /// A headset paired again just now, its key refused (R1018): told
    /// as [`Event::Rekeyed`] once the notes are read.
    rekeyed: Option<Addr>,
    /// The headset's stream reported running (once per start).
    told_streaming: bool,
    /// A headset's learned level changed in its bond (M6c): the caller
    /// saves the bonds.
    levels_changed: bool,
    /// Wi-Fi joined on a channel (R866: the headset's busy-air level).
    busy_air: bool,
    /// The file-sharing session (R677), made by the caller in Bluetooth's
    /// scratch ([`give_share`](Self:give_share)): only a pointer here.
    share: Option<&'static mut rp_bt::share::Share>,
    /// The phone or PC it serves: its link's handle and address.
    peer: Option<(u16, Addr)>,
    /// When a file was offered (the 30 s).
    offer_at: Option<u32>,
    /// What the radio knows of Wi-Fi on the same band (R673).
    coex: rp_bt::coex::Coex,
    /// R1032: when the hopping map was last offered every channel again.
    refreshed: Option<u32>,
    /// The link's signal, read once a second while quiet.
    signal: rp_bt::signal::Signal,
}

impl Default for Service {
    fn default() -> Self {
        Self::new()
    }
}

impl Service {
    /// Nothing connected; no bonds until the caller loads them.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            host: Host::new(),
            frame: [0; FRAME],
            dev: None,
            touch: rp_bt::padover::Touch::new(),
            pad_air: PadAir::NEW,
            reports: 0,
            fulls: 0,
            points: 0,
            bad: 0,
            last_rep: 0,
            rep_gap: 0,
            streams: false,
            first_full: [0; 16],
            first_full_n: 0,
            stopped_pages: 0,
            hid_ch: 0,
            chan_log: [0; 8],
            chan_n: 0,
            inq: Inquiry::new(),
            searching: false,
            seen: [None; SEEN],
            cmd: [0; 32],
            paging: None,
            map: None,
            sink: None,
            told_streaming: false,
            rekeyed: None,
            refreshed: None,
            levels_changed: false,
            busy_air: false,
            share: None,
            peer: None,
            offer_at: None,
            coex: rp_bt::coex::Coex::new(),
            signal: rp_bt::signal::Signal::new(),
        }
    }

    /// Made straight into `slot` (8 KB: never on the OS's stack).
    #[cfg(target_os = "none")]
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Service {
            host: @with Host::make,
            frame: @each 0,
            dev: None,
            touch: rp_bt::padover::Touch::new(),
            pad_air: PadAir::NEW,
            reports: 0,
            fulls: 0,
            points: 0,
            bad: 0,
            last_rep: 0,
            rep_gap: 0,
            streams: false,
            first_full: [0; 16],
            first_full_n: 0,
            stopped_pages: 0,
            hid_ch: 0,
            chan_log: [0; 8],
            chan_n: 0,
            inq: Inquiry::new(),
            searching: false,
            seen: [None; SEEN],
            cmd: @each 0,
            paging: None,
            map: None,
            sink: None,
            told_streaming: false,
            rekeyed: None,
            refreshed: None,
            levels_changed: false,
            busy_air: false,
            share: None,
            peer: None,
            offer_at: None,
            coex: rp_bt::coex::Coex::new(),
            signal: rp_bt::signal::Signal::new(),
        })
    }

    /// R850's trial: Soft Gemini as normal, or told Wi-Fi is off.
    pub fn trial_gemini(&mut self, on: bool) {
        self.coex.trial_gemini(on);
    }

    /// Wi-Fi's state on the shared band (R673): `None` off, `Some(0)` on
    /// and looking, `Some(c)` joined on channel `c`. The radio is told
    /// from [`Service::poll`], one command at a time.
    pub fn wifi_air(&mut self, air: Option<u8>) {
        self.coex.set(air);
        self.busy_air = matches!(air, Some(c) if c > 0);
        if let Some(s) = self.sink.as_mut() {
            s.set_busy(self.busy_air);
        }
    }

    /// The channel scores kept on the card (`rp_bt::coex::SCORES_PATH`):
    /// the radio's map starts from the channels they call good.
    pub fn channel_scores(&mut self, scores: [u8; rp_bt::a2dp::channels::N]) {
        self.coex.set_scores(scores);
    }

    /// R1032: the sound link's map down to `used` channels at `now` (ms):
    /// at [`REFRESH_AT`] or fewer, and [`REFRESH_GAP_MS`] since the last,
    /// every channel outside Wi-Fi's band offered again and the radio's
    /// own verdicts dropped ([`rp_bt::coex::Coex::refresh`]). Whether it
    /// was.
    pub fn refresh_channels(&mut self, used: u8, now: u32) -> bool {
        let due = self
            .refreshed
            .is_none_or(|t| now.wrapping_sub(t) >= REFRESH_GAP_MS);
        if !CHANNEL_REFRESH || used > REFRESH_AT || !due {
            return false;
        }
        self.refreshed = Some(now);
        self.coex.refresh();
        true
    }

    /// The channel map the radio is given now (the run's log).
    #[must_use]
    pub fn channel_map(&self) -> [u8; 10] {
        self.coex.map()
    }

    /// Wi-Fi's channel as the headset's map was made for it (`None` off,
    /// `Some(0)` on no one channel).
    #[must_use]
    pub const fn wifi_channel(&self) -> Option<u8> {
        self.coex.air()
    }

    /// The air ordered between the two radios (R815): while Wi-Fi is
    /// `joining`, a headset being called waits, its page stopped
    /// (`rp_bt::airtime`). Called every pass; what it did, for the log.
    pub fn give_air(&mut self, port: &mut Uart, joining: bool, now: u32) -> rp_bt::airtime::Do {
        use rp_bt::airtime::Do;
        let Some(s) = self
            .sink
            .as_mut()
            .filter(|s| s.link.is_none() && s.stage() == crate::sink::Stage::Connecting)
        else {
            return Do::Nothing;
        };
        let what = s.air.step(joining, now);
        let a = s.addr;
        match what {
            Do::Nothing => {}
            Do::Stop => self.host.stop_page(port, &a),
            Do::Call => {
                // refused while the page before it is still ending: the
                // next pass asks again
                if self.host.page_bonded(port, &a).is_err() {
                    if !s.air.again(now) {
                        s.give_up("the radio refused the page");
                    }
                    return Do::Nothing;
                }
            }
        }
        what
    }

    /// The radio knows Wi-Fi's state now.
    #[must_use]
    pub fn wifi_told(&self) -> bool {
        self.coex.settled()
    }

    /// The file-sharing session's room (made once by the caller in a
    /// scratch region); without it a phone or PC connects and is offered
    /// nothing.
    pub fn give_share(&mut self, s: &'static mut rp_bt::share::Share) {
        self.share = Some(s);
    }

    /// The file a phone or PC offers, while the user is asked.
    #[must_use]
    pub fn offered(&self) -> Option<&rp_bt::obex::Name> {
        self.share.as_deref().and_then(rp_bt::share::Share::offered)
    }

    /// The phone or PC connected for files, if one is.
    #[must_use]
    pub fn peer(&self) -> Option<Addr> {
        self.peer.map(|(_, a)| a)
    }

    /// The owner's answer to [`Event::Offered`] (`files`: the shared
    /// folder's storage).
    #[inline(never)]
    pub fn share_decide(
        &mut self,
        port: &mut Uart,
        accept: bool,
        files: &mut dyn rp_bt::obex::Files,
        note: &mut dyn FnMut(Event),
    ) {
        self.offer_at = None;
        if !FILES {
            return;
        }
        let (Some(s), Some((_, a))) = (self.share.as_deref_mut(), self.peer) else {
            return;
        };
        let host = &mut self.host;
        let e = s.decide(accept, files, &mut |cid, b| host.send_on(port, cid, b));
        if let Some(e) = e {
            note(share_event(a, e));
        }
    }

    /// The next coexistence command, if one is due (R673).
    #[inline(never)]
    fn coex_step(&mut self, port: &mut Uart, now: u32, completed: Option<u16>) {
        let mut b = [0u8; 32];
        if let Some(n) = self.coex.next(now, completed, &mut b) {
            let _ = port.send(&b[..n]);
        }
    }

    /// The link's signal read, if one is due and the radio is quiet: no
    /// search, no pairing, the coexistence commands settled (one command
    /// in flight: the BRF6150 grants one credit).
    #[inline(never)]
    fn signal_step(&mut self, port: &mut Uart, now: u32) {
        self.signal.link(self.host.handle());
        let quiet = !self.searching && self.paging.is_none() && self.coex.settled();
        let mut b = [0u8; 8];
        if let Some(n) = self.signal.next(now, quiet, &mut b) {
            let _ = port.send(&b[..n]);
        }
    }

    /// The link's signal as a percent, if a read came.
    #[must_use]
    pub fn signal(&self) -> Option<u8> {
        self.signal.percent()
    }

    /// A phone's or PC's link secure: its file session started.
    #[inline(never)]
    fn peer_secure(&mut self, h: u16, a: Addr, now: u32) {
        if !FILES {
            return;
        }
        if let Some(s) = self.share.as_deref_mut() {
            s.start(true, now ^ 0x4F42_4558);
        }
        self.peer = Some((h, a));
        self.offer_at = None;
    }

    /// A frame on the peer's file channels.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn share_data(
        &mut self,
        port: &mut Uart,
        cid: u16,
        len: usize,
        now: u32,
        files: &mut dyn rp_bt::obex::Files,
        note: &mut dyn FnMut(Event),
    ) {
        let (Some(s), Some((_, a))) = (self.share.as_deref_mut(), self.peer) else {
            return;
        };
        let host = &mut self.host;
        let got = s.on_data(cid, &self.frame[..len], files, &mut |c, b| {
            host.send_on(port, c, b);
        });
        match got {
            rp_bt::share::Got::Event(e) => {
                self.offer_at = matches!(e, rp_bt::obex::Event::Offer { .. }).then_some(now);
                note(share_event(a, e));
            }
            rp_bt::share::Got::Close(c) => self.host.close(port, c),
            rp_bt::share::Got::Nothing => {}
        }
    }

    /// The headset's plays since the last time judged and its learned
    /// level kept in its bond (M6c), with the game's play if one was
    /// handed back: at a pause, the session's end, the game's return.
    fn learn_level(&mut self, game: Option<rp_bt::a2dp::level::Play>) {
        let Some(s) = self.sink.as_mut() else { return };
        let Some((next, busy)) = s.learned(game) else {
            return;
        };
        if let Some(mut b) = self.host.bonds.get(&s.addr).copied()
            && (if busy { b.level_busy } else { b.level }) != next
        {
            if busy {
                b.level_busy = next;
            } else {
                b.level = next;
            }
            self.host.bonds.add(b);
            self.levels_changed = true;
        }
    }

    /// Whether a headset's learned level changed since the last call: the
    /// bonds to save (sealed, on the card or in flash as installed).
    pub fn take_levels_changed(&mut self) -> bool {
        core::mem::take(&mut self.levels_changed)
    }

    /// A pass of the OS's music to the headset (M6c's judge): `full` if
    /// the radio had no buffer for music that was due, `behind` the
    /// music's lag (ms).
    pub fn music_pass(&mut self, port: &mut Uart, now: u32, full: bool, behind: u32) {
        if let Some(s) = self.sink.as_mut()
            && !s.probe_pass(&mut self.host, port, now)
        {
            s.music_pass(now, full, behind, self.host.freed);
        }
        self.pad_air.music_at = Some(now);
        let ms = rp_bt::padover::beside_sound_ms(self.pad_air.parts, false);
        self.pace_pad(port, ms);
    }

    /// The controller asked to report every `ms`, if it sends full reports
    /// (only a PS4 controller's have that setting) and isn't asked that
    /// already. A radio with no buffer to spare: the next pass.
    #[inline(never)]
    fn pace_pad(&mut self, port: &mut Uart, ms: u8) {
        if self.pad_air.parts == 0 || self.pad_air.set == ms {
            return;
        }
        let pad = self.dev.as_ref().filter(|d| d.kind == Kind::Controller);
        if self.pad_air.parts > 1
            && !self.pad_air.asked
            && let Some(d) = pad
        {
            self.pad_air.asked = true;
            let [h0, h1] = d.link.to_le_bytes();
            let [t0, t1] = rp_bt::padover::REPORT_PACKETS.to_le_bytes();
            self.host
                .command(port, CHANGE_PACKET_TYPE, &[h0, h1, t0, t1]);
        }
        if let Some(c) = pad.and_then(|d| d.interrupt.or(d.interrupt_too))
            && self
                .host
                .try_send_on(port, c, &rp_bt::padover::rate_report(ms))
        {
            self.pad_air.set = ms;
        }
    }

    /// The controller's pace for a game about to take it, with a headset's
    /// sound beside it; without one, its own.
    pub fn pad_for_game(&mut self, port: &mut Uart) {
        let ms = if self.sink.is_some() {
            rp_bt::padover::beside_sound_ms(self.pad_air.parts, true)
        } else if self.pad_air.set != 0 {
            rp_bt::padover::RATE_MS
        } else {
            return;
        };
        self.pace_pad(port, ms);
    }

    /// The controller's reports since the last call, for the log.
    pub fn take_pad_air(&mut self) -> PadAir {
        let p = self.pad_air;
        self.pad_air.reports = 0;
        p
    }

    /// R878's measure fed from the sound thread as well as the loop.
    pub fn probe(&mut self, port: &mut Uart, now: u32) {
        if let Some(s) = self.sink.as_mut() {
            s.probe_pass(&mut self.host, port, now);
        }
    }

    /// The last measure (pieces freed, ms), once.
    pub fn take_probed(&mut self) -> Option<(u32, u32)> {
        self.sink.as_mut()?.measured.take()
    }

    /// The OS's volume (0-100) for the connected headset (R764): `true`
    /// if the headset keeps it itself (AVRCP absolute volume: send the
    /// sound at full scale), `false` to scale the sound.
    pub fn sink_volume(&mut self, port: &mut Uart, level: u8) -> bool {
        match self.sink.as_mut() {
            Some(s) => s.set_volume(&mut self.host, port, level),
            None => false,
        }
    }

    /// A volume set on the headset itself since the last call (0-100).
    pub fn headset_turned(&mut self) -> Option<u8> {
        self.sink.as_mut().and_then(crate::sink::Sink::take_turned)
    }

    /// The headset playing the OS's sound, if one is.
    #[must_use]
    pub fn headset_addr(&self) -> Option<rp_bt::Addr> {
        self.sink.as_ref().map(|s| s.addr)
    }

    /// A button pressed on the headset since the last call (play, pause,
    /// next, previous, its volume keys).
    pub fn headset_key(&mut self) -> Option<rp_bt::avrcp::Key> {
        self.sink.as_mut().and_then(crate::sink::Sink::take_pressed)
    }

    /// The OS's music ended (a sound over).
    pub fn music_rest(&mut self) {
        if let Some(s) = self.sink.as_mut() {
            s.music_rest();
        }
    }

    /// The headset's learned level and clean run (its bond's), if one is
    /// connected.
    #[must_use]
    pub fn learned_level(&self) -> Option<(u8, u8)> {
        self.sink
            .as_ref()
            .map(|s| if s.play_busy() { s.kept_busy } else { s.kept })
    }

    /// The headset's own store of sound, as its AVDTP delay report says
    /// (ms), if it said.
    #[must_use]
    pub fn sink_delay_ms(&self) -> Option<u16> {
        self.sink.as_ref().and_then(crate::sink::Sink::delay_ms)
    }

    /// The headset's STARTs sent again, its refusals of START or
    /// SUSPEND and its error code on the last (the run's log, R850).
    #[must_use]
    pub fn starts(&self) -> (u16, u16, u8) {
        self.sink
            .as_ref()
            .map_or((0, 0, 0), |s| (s.restarts, s.refusals(), s.refused_why()))
    }

    /// Why the headset's stream is at its level ("" with none).
    #[must_use]
    pub fn level_why(&self) -> &'static str {
        self.sink.as_ref().map_or("", crate::sink::Sink::steer_why)
    }

    /// The link's room measured this play (pieces a second, in tenths; 0
    /// until measured): the next play's level fits it (R866).
    #[must_use]
    pub fn level_room(&self) -> u32 {
        self.sink.as_ref().map_or(0, crate::sink::Sink::room_x10)
    }

    /// The headset's stream's level now and its changes this play (the
    /// run's log; the log's other level is the play's lowest).
    #[must_use]
    pub fn level_now(&self) -> (u8, u16) {
        self.sink
            .as_ref()
            .map_or((0, 0), |s| (s.bitpool_now(), s.changes))
    }

    /// The level the headset's stream plays at (0 with none).
    #[must_use]
    pub fn level_at(&self) -> u8 {
        self.sink.as_ref().map_or(0, crate::sink::Sink::level_at)
    }

    /// Back to nothing connected, the bonds kept (the radio powered down
    /// or about to come up again): the small state reset where it is.
    #[cfg(target_os = "none")]
    #[inline(never)]
    pub fn reset(&mut self) {
        self.host.reset();
        // a powered-up radio knows nothing of Wi-Fi: told again
        self.coex.reset();
        self.dev = None;
        self.inq = Inquiry::new();
        self.searching = false;
        self.seen = [None; SEEN];
        self.paging = None;
        self.learn_level(None);
        self.sink = None;
        self.told_streaming = false;
    }

    /// Connects bonded headset `addr` to play the OS's sound to (M6),
    /// without waiting: [`Event::Streaming`] or [`Event::SinkOver`] from
    /// [`Service::poll`]. A device already on the link is left alone.
    #[inline(never)]
    pub fn connect_sink(&mut self, port: &mut Uart, addr: &Addr, quirks: u32, now: u32) -> bool {
        // this headset already on its way or on the link: nothing to do,
        // and no failure to tell (R725)
        if self.sink_for(addr) {
            return true;
        }
        // (beside a controller or a keyboard, the radio paging one at a time)
        if self.sink.is_some()
            || self.paging.is_some()
            || self.host.full()
            || self.host.handle_of(addr).is_some()
        {
            return false;
        }
        if self.host.page_bonded(port, addr).is_err() {
            return false;
        }
        let ssrc = now ^ u32::from_le_bytes([addr[0], addr[1], addr[2], addr[3]]);
        // its known quirks (Android's list on the card, read by the OS,
        // which owns the card)
        let mut s = crate::sink::Sink::new(*addr, ssrc, now);
        s.quirks = quirks;
        (s.kept, s.kept_busy) = self
            .host
            .bonds
            .get(addr)
            .map_or(((0, 0), (0, 0)), |d| (d.level, d.level_busy));
        s.busy = self.busy_air;
        self.sink = Some(s);
        self.told_streaming = false;
        true
    }

    /// A page to a headset under way stopped (the radio pages one device at
    /// a time, and what the user asks now comes first).
    fn stop_calling(&mut self, port: &mut Uart, why: &'static str) {
        if let Some(s) = self.sink.as_mut()
            && s.link.is_none()
            && s.stage() == crate::sink::Stage::Connecting
        {
            let a = s.addr;
            s.give_up(why);
            self.host.stop_page(port, &a);
        }
    }

    /// As [`Service::stop_calling`], for `addr` alone.
    fn stop_calling_one(&mut self, port: &mut Uart, addr: &Addr) {
        if self.sink.as_ref().is_some_and(|s| s.addr == *addr) {
            self.stop_calling(port, "let go");
        }
    }

    /// Whether `addr`'s headset session is under way or open (paging,
    /// agreeing, paused or streaming).
    #[must_use]
    pub fn sink_for(&self, addr: &Addr) -> bool {
        self.sink
            .as_ref()
            .is_some_and(|s| s.addr == *addr && s.stage() != crate::sink::Stage::Over)
    }

    /// R945: the connected device's HID channels so far (as
    /// `hid_ch`), whether its SDP channel is open, and the record bytes
    /// read: the log's account of a controller that says nothing.
    #[must_use]
    pub fn hid_trace(&self) -> (u8, bool, usize, (u32, u32, u32)) {
        // (the pieces and frames, `host.pieces` and `host.frames_in`, are
        // read by the log from `Service::host_trace`)
        let (sdp, have) = self
            .dev
            .as_ref()
            .map_or((false, 0), |d| (d.sdp.is_some(), d.have));
        let (a, r) = self.host.acl_in;
        (self.hid_ch, sdp, have, (a, r, self.host.events_in))
    }

    /// R945: the last 8 radio pieces (length, bit 15 a frame's first),
    /// the frames made and their last 8 channels, and the controller's
    /// interrupt and control channels: where a quiet pad's reports went.
    #[must_use]
    pub fn host_trace(&self) -> ([u16; 8], (u32, [u16; 8]), Option<u16>, Option<u16>) {
        let (i, c) = self
            .dev
            .as_ref()
            .map_or((None, None), |d| (d.interrupt, d.control));
        (self.host.pieces, self.host.frames_in, i, c)
    }

    /// A headset that connected to us: its known quirks, read by the OS
    /// when [`Event::Connected`] named it.
    pub fn set_sink_quirks(&mut self, addr: &Addr, quirks: u32) {
        if let Some(s) = self.sink.as_mut().filter(|s| s.addr == *addr) {
            s.quirks = quirks;
        }
    }

    /// The headset's session, if one runs.
    #[must_use]
    pub fn sink(&self) -> Option<&crate::sink::Sink> {
        self.sink.as_ref()
    }

    /// R878: the headset's silent measure runs (the music's clock held).
    #[must_use]
    pub fn probing(&self) -> bool {
        self.sink.as_ref().is_some_and(crate::sink::Sink::probing)
    }

    /// Whether the headset can take a chunk of sound now.
    #[must_use]
    pub fn can_play(&self) -> bool {
        self.sink.as_ref().is_some_and(|s| s.can_take(&self.host))
    }

    /// `pcm` (interleaved stereo at the agreed rate) to the headset; the
    /// caller checks [`Service::can_play`] first.
    pub fn play(&mut self, port: &mut Uart, pcm: &[i16]) {
        if let Some(s) = self.sink.as_mut() {
            s.take(&mut self.host, port, pcm);
        }
    }

    /// The headset's stream started again (a sound to play: `music`, or a
    /// chime, which never waits for a measure).
    pub fn resume_sound(&mut self, port: &mut Uart, music: bool) {
        if let Some(s) = self.sink.as_mut() {
            s.resume(&mut self.host, port, music);
        }
    }

    /// The headset's running stream handed to Game Mode's game (M7b,
    /// `rp_bt::handover`): the record's bytes, `None` unless it streams.
    #[must_use]
    pub fn hand_out(&self) -> Option<[u8; rp_bt::handover::LEN]> {
        self.sink
            .as_ref()?
            .hand_out(&self.host)
            .map(|h| h.to_bytes())
    }

    /// R925: the connected controller for Game Mode's game
    /// (`rp_bt::padover`): its link, its interrupt channel and where its
    /// report holds each stick, trigger, the D-pad and the buttons; `None`
    /// without a controller whose channel is open.
    #[must_use]
    pub fn pad_out(&self) -> Option<[u8; rp_bt::padover::LEN]> {
        let d = self.dev.as_ref().filter(|d| d.kind == Kind::Controller)?;
        let cid = d.interrupt?;
        let mut f = d.layout.fields().iter().map(|f| {
            (
                f.id,
                f.page,
                f.usage,
                f.usage_max,
                f.at,
                f.size,
                f.count,
                f.array,
            )
        });
        rp_bt::padover::Pad::from_fields(d.link, cid, &mut f).map(|p| p.to_bytes())
    }

    /// Why no controller goes to a game (R945, for the log): 0 none on
    /// the link, 1 another kind, 2 its input channel not open, 3 its
    /// layout unread.
    pub fn pad_why(&self) -> u8 {
        match self.dev.as_ref() {
            None => 0,
            Some(d) if d.kind != Kind::Controller => 1,
            Some(d) if d.interrupt.is_none() => 2,
            _ => 3,
        }
    }

    /// The stream back from the game (its record's bytes as the game
    /// left them); false if they don't read as a record (the stream then
    /// closed: nothing is guessed).
    pub fn hand_back(&mut self, port: &mut Uart, bytes: &[u8]) -> bool {
        let Some(s) = self.sink.as_mut() else {
            return false;
        };
        match rp_bt::handover::Handed::from_bytes(bytes) {
            Some(back) => {
                s.hand_back(&mut self.host, port, &back);
                self.learn_level(back.play);
                true
            }
            None => {
                s.close(&mut self.host, port);
                false
            }
        }
    }

    /// The headset let go: its stream closed and its link ended (the
    /// sound back to the speaker), reported as [`Event::SinkOver`].
    pub fn disconnect_sink(&mut self, out: &mut dyn core::fmt::Write, port: &mut Uart) {
        if let Some(s) = self.sink.as_mut() {
            s.close(&mut self.host, port);
            if let Some(h) = s.link.take() {
                self.host.end_link(port, h);
                let _ = writeln!(out, "  the headset's link closed");
            }
        }
    }

    /// `addr` let go, whatever it is: a headset's session closed first,
    /// any other device's link just ended (os-0038: Disconnect and Forget
    /// let go of headsets only, so a controller stayed). `false`: it has no
    /// link and no session.
    pub fn let_go(&mut self, out: &mut dyn core::fmt::Write, port: &mut Uart, addr: &Addr) -> bool {
        self.stop_calling_one(port, addr);
        if self.sink.as_ref().is_some_and(|s| s.addr == *addr) {
            self.disconnect_sink(out, port);
            return true;
        }
        let Some(h) = self.host.handle_of(addr) else {
            return false;
        };
        self.host.end_link(port, h);
        true
    }

    /// The headset's stream paused (nothing to play for a while).
    pub fn pause_sound(&mut self, port: &mut Uart) {
        self.learn_level(None);
        if let Some(s) = self.sink.as_mut() {
            s.pause(&mut self.host, port);
            self.told_streaming = false;
        }
    }

    /// Looks for devices in pairing mode (an inquiry, 6.4 s, then their
    /// names): each one as [`Event::Found`] from [`Service::poll`], then
    /// [`Event::SearchDone`]. The X51v stays connectable only: searching
    /// never makes it discoverable. `false` if the radio refused at once.
    #[inline(never)]
    pub fn search(&mut self, port: &mut Uart) -> bool {
        self.stop_calling(port, "a search asked");
        // R946 (2026-12-21, kit c8a72c78 until Bluetooth was turned off
        // and on): every page still under way stopped, not only the
        // headset session's; the radio refuses an inquiry while it pages,
        // and the inquiry's refusals are asked again inside its search
        let mut stopped = [None; 2];
        for (s, a) in stopped.iter_mut().zip(self.host.links.paging()) {
            *s = Some(a);
        }
        for a in stopped.iter().flatten() {
            self.host.stop_page(port, a);
        }
        self.stopped_pages = stopped.iter().flatten().count() as u8;
        // R937: a search still under way (a name being asked) taken back
        // before the new one
        if let Some(n) = self.inq.cancel(&mut self.cmd) {
            let _ = port.send(&self.cmd[..n]);
        }
        self.inq = Inquiry::new();
        self.seen = [None; SEEN];
        self.searching = true;
        let d = self.inq.start(&mut self.cmd);
        self.act_inquiry(port, d, &mut |_| {})
    }

    /// The search or the pairing under way stopped (the app's Cancel, or
    /// the app closed).
    #[inline(never)]
    pub fn stop(&mut self, out: &mut dyn core::fmt::Write, port: &mut Uart) {
        if self.searching {
            self.searching = false;
            // R937: the inquiry or the name asked taken back (an Inquiry
            // Cancel alone left a name request paging under what came next)
            if let Some(n) = self.inq.cancel(&mut self.cmd) {
                let _ = port.send(&self.cmd[..n]);
            }
        }
        if let Some(paged) = self.paging.take() {
            self.host.end_pairing();
            if let Some(h) = paged.link {
                self.host.end_link(port, h);
            } else {
                self.host.stop_page(port, &paged.addr);
            }
            let _ = writeln!(out, "  the pairing stopped");
        }
    }

    /// Pairs with device `id` of the search using `pin`, without waiting:
    /// [`Event::Paired`] or [`Event::PairFailed`] from [`Service::poll`].
    #[inline(never)]
    /// Why not, when not (os-0038: pair taps went unanswered, 4 to 6 in a
    /// row, and the log said nothing of why).
    pub fn pair(
        &mut self,
        port: &mut Uart,
        id: u8,
        pin: &[u8],
        now: u32,
    ) -> Result<(), &'static str> {
        let Some(s) = self.seen(id).copied() else {
            return Err("no such device in the search");
        };
        let Some(kind) = s.kind else {
            return Err("its class names no kind the OS pairs");
        };
        // a phone or PC: files only where ADR-0033 lets them (not this
        // built-in radio's PIN pairing, P3)
        if kind == Kind::Peer && !FILES {
            return Err("a phone or PC (no files over this radio yet)");
        }
        if self.searching {
            self.searching = false;
            // R937: the inquiry or the name asked taken back (an Inquiry
            // Cancel alone left a name request paging under what came next)
            if let Some(n) = self.inq.cancel(&mut self.cmd) {
                let _ = port.send(&self.cmd[..n]);
            }
        }
        self.stop_calling(port, "a pairing asked");
        let f = s.found;
        if self
            .host
            .page_to_pair(port, &f.addr, f.scan_mode, f.clock, pin)
            .is_err()
        {
            return Err("the radio refused the page");
        }
        let mut kept = [0u8; 16];
        let len = pin.len().min(kept.len());
        kept[..len].copy_from_slice(&pin[..len]);
        self.paging = Some(Paging {
            addr: f.addr,
            link: None,
            kind,
            since: now,
            scan_mode: f.scan_mode,
            clock: f.clock,
            pin: kept,
            len: len as u8,
            pages: 1,
        });
        Ok(())
    }

    /// Device `id` of the search.
    #[must_use]
    pub fn seen(&self, id: u8) -> Option<&Seen> {
        self.seen.get(usize::from(id))?.as_ref()
    }

    /// Whether a search runs.
    #[must_use]
    pub fn searching(&self) -> bool {
        self.searching
    }

    /// Wi-Fi's state for a search's slices (R673), every pass: joined, and
    /// quiet now. Whether the search wants it quiet.
    pub fn search_beside(&mut self, joined: bool, quiet: bool) -> bool {
        self.inq.beside_wifi(joined, quiet);
        self.searching && self.inq.wants_quiet()
    }

    /// The last search's slices beside Wi-Fi, and the time looked in them
    /// (ms).
    #[must_use]
    pub fn sliced(&self) -> (u16, u32) {
        (self.inq.slices, self.inq.looked)
    }

    /// Whether a pairing is under way.
    #[must_use]
    pub fn pairing(&self) -> bool {
        self.paging.is_some()
    }

    /// What the inquiry asked done; `false` when it failed.
    #[inline(never)]
    fn act_inquiry(&mut self, port: &mut Uart, d: Do, note: &mut dyn FnMut(Event)) -> bool {
        match d {
            Do::Send(n) => {
                if port.send(&self.cmd[..n]).is_err() {
                    self.searching = false;
                    note(Event::SearchFailed(0xFF));
                    return false;
                }
                // a name asked: the one before it may have come
                self.report_found(note);
            }
            Do::Done => {
                self.searching = false;
                self.report_found(note);
                note(Event::SearchDone);
            }
            Do::Failed(s) => {
                self.searching = false;
                note(Event::SearchFailed(s));
                return false;
            }
            Do::Changed => self.report_found(note),
            Do::Wait => {}
        }
        true
    }

    /// Each device new to the list, or newly named, numbered and noted.
    #[inline(never)]
    fn report_found(&mut self, note: &mut dyn FnMut(Event)) {
        for dv in self.inq.devices() {
            let f = dv.found;
            let name = dv.name().map_or(&[][..], str::as_bytes);
            let at = self
                .seen
                .iter()
                .position(|s| s.is_some_and(|s| s.found.addr == f.addr));
            let id = match at {
                Some(i) => {
                    let Some(s) = self.seen[i].as_mut() else {
                        continue;
                    };
                    if usize::from(s.len) == name.len() {
                        continue;
                    }
                    let n = name.len().min(32);
                    s.name[..n].copy_from_slice(&name[..n]);
                    s.len = n as u8;
                    i
                }
                None => {
                    let Some(i) = self.seen.iter().position(Option::is_none) else {
                        continue;
                    };
                    let mut s = Seen {
                        found: f,
                        name: [0; 32],
                        len: 0,
                        kind: Kind::of_class(f.class),
                    };
                    let n = name.len().min(32);
                    s.name[..n].copy_from_slice(&name[..n]);
                    s.len = n as u8;
                    self.seen[i] = Some(s);
                    i
                }
            };
            note(Event::Found(id as u8));
        }
    }

    /// The pairing's end, from a link's note.
    #[inline(never)]
    fn pair_note(&mut self, port: &mut Uart, n: &Note, note: &mut dyn FnMut(Event)) {
        let Some(p) = self.paging else { return };
        match *n {
            // no answer (silence, never a refusal): paged again at once,
            // within the pairing's minute (the radio's page is 5.12 s)
            Note::Refused(a, why)
                if a == p.addr && crate::retry_page(why) && p.pages < crate::PAGES =>
            {
                let pin = &p.pin[..usize::from(p.len)];
                if self
                    .host
                    .page_to_pair(port, &a, p.scan_mode, p.clock, pin)
                    .is_ok()
                {
                    if let Some(q) = self.paging.as_mut() {
                        q.pages += 1;
                    }
                } else {
                    self.paging = None;
                    self.host.end_pairing();
                    note(Event::PairFailed(Fail::TimedOut));
                }
            }
            Note::Secure(_, a) if a == p.addr => {
                self.paging = None;
                self.host.end_pairing();
                // the bond kept as its kind (conn kept it as a keyboard),
                // with the name its search answered
                if let Some(mut b) = self.host.bonds.get(&a).copied() {
                    b.kind = p.kind;
                    if let Some(s) = self.seen.iter().flatten().find(|s| s.found.addr == a) {
                        b.set_name(&s.name[..usize::from(s.len)]);
                    }
                    self.host.bonds.add(b);
                }
                note(Event::Paired(a));
            }
            Note::Refused(a, why) if a == p.addr => {
                self.paging = None;
                self.host.end_pairing();
                note(Event::PairFailed(if why == reason::AUTH_FAILED {
                    Fail::WrongPin
                } else {
                    Fail::TimedOut
                }));
            }
            Note::Connected(h, a) if a == p.addr => {
                if let Some(q) = self.paging.as_mut() {
                    q.link = Some(h);
                }
            }
            // (another device's link going is no end of this pairing)
            Note::Gone(h, why) if p.link == Some(h) => {
                self.paging = None;
                self.host.end_pairing();
                note(Event::PairFailed(if why == reason::AUTH_FAILED {
                    Fail::WrongPin
                } else {
                    Fail::TimedOut
                }));
            }
            _ => {}
        }
    }

    /// The radio, set up by `bring_up_on`, made connectable to its bonds
    /// (page scan only). `false` once the reason is on `out`.
    pub fn start(&mut self, out: &mut dyn core::fmt::Write, port: &mut Uart) -> bool {
        if !self.host.start(out, port) {
            return false;
        }
        let mut buf = [0u8; 16];
        // R941: answered or not, the scan goes on (a chip that refuses
        // keeps its default); said either way
        if INTERLACED_SCAN {
            let act = ask_with(
                port,
                WRITE_PAGE_SCAN_ACTIVITY,
                &PAGE_SCAN_ACTIVITY,
                &mut buf,
            )
            .is_ok();
            let kind = ask_with(port, WRITE_PAGE_SCAN_TYPE, &[1], &mut buf).is_ok();
            let _ = writeln!(
                out,
                "  page scan every 640 ms, interlaced: {act} {kind} (R941)"
            );
        } else {
            let _ = writeln!(out, "  page scan the radio's own (R941's off, R945)");
        }
        // R945: one command a credit from here on (docs/hw/bluetooth.md)
        (port.credits, port.gated) = (1, true);
        match ask_with(port, WRITE_SCAN_ENABLE, &[PAGE_SCAN], &mut buf) {
            Ok(_) => {
                let _ = writeln!(
                    out,
                    "  connectable to {} bonded devices, not discoverable",
                    self.host.bonds.iter().count()
                );
                true
            }
            Err(e) => {
                let _ = writeln!(out, "  page scan refused: {e:?}");
                false
            }
        }
    }

    /// One packet from the radio, if any, at `now` (ms): the OS's actions
    /// to `act`, what happened to `note`. Also repeats a held stick. Whether
    /// there was one: another may wait behind it.
    #[inline(never)]
    pub fn poll(
        &mut self,
        port: &mut Uart,
        room: &mut [u8],
        files: &mut dyn rp_bt::obex::Files,
        now: u32,
        act: &mut dyn FnMut(Action),
        note: &mut dyn FnMut(Event),
    ) -> bool {
        self.repeat(now, act);
        // (every pass: a headset gone quiet sends no packet)
        if let Some(s) = self.sink.as_mut() {
            s.tick(&mut self.host, port, now);
        }
        self.sink_page_due(port, now);
        if let Some(p) = self.paging
            && now.wrapping_sub(p.since) > PAIR_MS
        {
            self.paging = None;
            self.host.end_pairing();
            note(Event::PairFailed(Fail::TimedOut));
        }
        // a file offered and not answered in time: a no
        if FILES
            && self
                .offer_at
                .is_some_and(|t| now.wrapping_sub(t) > OFFER_MS)
        {
            self.share_decide(port, false, files, note);
        }
        self.host.stalled(port, now);
        let Some(got) = self.host.poll(port, 0, &mut self.frame) else {
            self.coex_step(port, now, None);
            self.signal_step(port, now);
            if self.searching {
                let d = self.inq.on_tick(now, &mut self.cmd);
                self.act_inquiry(port, d, note);
            }
            return false;
        };
        let completed = match self.host.last_event().and_then(rp_bt::event::parse) {
            Some(rp_bt::event::Event::Complete(_, op, r)) => {
                if let Some(rd) = self.signal.on_complete(op, r)
                    && let Some(percent) = rd.percent
                {
                    note(Event::Signal {
                        percent,
                        rssi: rd.rssi,
                        quality: rd.quality,
                    });
                }
                Some(op)
            }
            _ => None,
        };
        self.coex_step(port, now, completed);
        self.signal_step(port, now);
        if self.searching
            && let Some(e) = self.host.last_event()
        {
            let d = self.inq.on_event(e, now, &mut self.cmd);
            self.act_inquiry(port, d, note);
        }
        let mut just_paired = None;
        if let Some(s) = self.sink.as_mut() {
            s.completed(got.completed, now);
        }
        for n in got.notes.into_iter().flatten() {
            if self.sink_note(port, &n, now) {
                continue;
            }
            if let (Note::Secure(_, a), Some(p)) = (n, self.paging)
                && a == p.addr
            {
                just_paired = Some(a);
            }
            self.pair_note(port, &n, note);
            if let Some(a) = self.rekeyed.take() {
                note(Event::Rekeyed(a));
            }
            match n {
                // a headset (paged by the OS, connecting to us, or paired
                // just now): its session, not HID's device
                Note::Secure(h, a)
                    if self
                        .host
                        .bonds
                        .get(&a)
                        .is_some_and(|b| b.kind == Kind::Audio) =>
                {
                    self.headset_secure(port, a, h, now);
                    note(Event::Connected(a, Kind::Audio));
                }
                // a phone or PC: its file session (R677), not HID's device
                Note::Secure(h, a)
                    if self
                        .host
                        .bonds
                        .get(&a)
                        .is_some_and(|b| b.kind == Kind::Peer) =>
                {
                    self.peer_secure(h, a, now);
                    note(Event::Connected(a, Kind::Peer));
                }
                Note::Gone(h, _) if FILES && self.peer.is_some_and(|(p, _)| p == h) => {
                    if let Some(s) = self.share.as_deref_mut() {
                        s.end(files);
                    }
                    self.offer_at = None;
                    if let Some((_, a)) = self.peer.take() {
                        note(Event::Gone(a));
                    }
                }
                Note::Secure(h, a) => {
                    // one keyboard or controller at a time: the new one
                    if let Some(old) = self.dev.as_ref().filter(|d| d.link != h) {
                        let (old, was) = (old.link, old.addr);
                        self.host.end_link(port, old);
                        note(Event::Gone(was));
                    }
                    let kind = self.on_secure(a, h, just_paired == Some(a), now);
                    // R937: no sniff for a controller: today-0221 put it in
                    // sniff at 18 slots and the A50's room fell from ~50
                    // pieces a second to 7, its link lost 15 s into the song
                    // (the BRF6150 schedules a sniffing link badly beside a
                    // streaming one); every link stays awake
                    note(Event::Connected(a, kind));
                }
                Note::Gone(h, _) => {
                    if let Some(d) = self.dev.take_if(|d| d.link == h) {
                        note(Event::Gone(d.addr));
                    }
                }
                Note::Refused(a, why) => note(Event::Refused(a, why)),
                _ => {}
            }
        }
        // paired just now: a controller's SDP record first (its report
        // descriptor, kept in the bond: it never needs SDP again), then
        // HID's control channel, then (once it is open) the interrupt one
        if let Some(d) = self.dev.as_ref()
            && d.opens
            && just_paired.is_some()
        {
            let first = if d.kind == Kind::Controller {
                psm::SDP
            } else {
                psm::HID_CONTROL
            };
            let on = d.link;
            let _ = self.host.open(port, on, first);
            // (kit 0041a87a opened HID beside SDP here: the controller then
            // sat connected 47 s with no record read, no report and no
            // answer to a disconnect; HID waits for SDP again)
            if first != psm::SDP
                && let Some(d) = self.dev.as_mut()
            {
                d.hid_asked = true;
            }
        }
        // R941: a controller whose link came back with no HID channel 2 s
        // on: opened from here (its first report then asks its full one)
        if let Some(d) = self.dev.as_mut()
            && d.kind == Kind::Controller
            && !d.opens
            && d.control.is_none()
            && d.sdp.is_none()
            && now.wrapping_sub(d.since) > 2000
        {
            d.opens = true;
            let on = d.link;
            d.mine[0] = self.host.open(port, on, psm::HID_CONTROL).ok();
        }
        // R945: a controller back whose bond holds no layout (kept before
        // 2026-12-21, when a long one kept nothing): its record asked by
        // SDP beside its own HID channels, so its buttons read without a
        // pairing again; the record's reading keeps it in the bond
        if let Some(d) = self.dev.as_mut()
            && d.kind == Kind::Controller
            && !d.opens
            && !d.layout_asked
            && d.sdp.is_none()
            && now.wrapping_sub(d.since) > 2000
            && self
                .host
                .bonds
                .get(&d.addr)
                .is_some_and(|b| b.descriptor().is_empty())
        {
            d.layout_asked = true;
            let on = d.link;
            let _ = self.host.open(port, on, psm::SDP);
        }
        for c in got.channels.into_iter().flatten() {
            if FILES
                && self.peer.is_some()
                && let Some(s) = self.share.as_deref_mut()
                && s.on_channel(c, files)
            {
                continue;
            }
            // each link's channels to its own session
            if let Some(s) = self.sink.as_mut().filter(|s| s.link == got.link) {
                let _ = s.on_channel(&mut self.host, port, c);
                continue;
            }
            if self.dev.as_ref().is_some_and(|d| got.link == Some(d.link)) {
                self.on_channel(port, c);
            }
        }
        if FILES
            && let Some((cid, len)) = got.data
            && self.peer.is_some()
            && self.share.as_deref().is_some_and(|s| s.owns(cid))
        {
            self.share_data(port, cid, len, now, files, note);
            return true;
        }
        if let Some((cid, len)) = got.data
            && let Some(s) = self.sink.as_mut()
            && s.on_data(&mut self.host, port, cid, &self.frame[..len], room, now)
        {
            self.sink_report(port, note);
            return true;
        }
        self.sink_report(port, note);
        if let Some((cid, len)) = got.data {
            if self.dev.as_ref().is_some_and(|d| d.sdp == Some(cid)) {
                self.sdp_piece(port, room, len, note);
            } else {
                self.on_data(port, cid, len, now, act, note);
            }
        }
        true
    }

    /// A headset's link secure: its session (a new one for a new
    /// headset), told. Its own frame: the session is built here, not in
    /// [`poll`](Self:poll)'s (the stack rule, CI 2026-12-11).
    #[inline(never)]
    fn headset_secure(&mut self, port: &mut Uart, a: Addr, h: u16, now: u32) {
        if self.sink.as_ref().is_none_or(|s| s.addr != a) {
            // one headset at a time: the one before it let go
            if let Some(old) = self.sink.as_ref().and_then(|s| s.link) {
                self.host.end_link(port, old);
            }
            let mut s = crate::sink::Sink::new(a, now ^ 0x5249_5450, now);
            (s.kept, s.kept_busy) = self
                .host
                .bonds
                .get(&a)
                .map_or(((0, 0), (0, 0)), |d| (d.level, d.level_busy));
            s.busy = self.busy_air;
            self.sink = Some(s);
            self.told_streaming = false;
        }
        if let Some(s) = self.sink.as_mut() {
            s.link = Some(h);
            s.on_secure(&mut self.host, port, now);
        }
    }

    /// The headset that missed a page, paged again once its listening gap
    /// has passed ([`Airtime::due`](rp_bt:airtime:Airtime:due)).
    fn sink_page_due(&mut self, port: &mut Uart, now: u32) {
        // (never inside a search, whole or in slices: the search ended the
        // call as it began, and one begun since waits for its end)
        if self.searching {
            return;
        }
        let Some(s) = self.sink.as_mut() else { return };
        if !s.air.due(now) || s.stage() != crate::sink::Stage::Connecting || s.link.is_some() {
            return;
        }
        let a = s.addr;
        if self.host.page_bonded(port, &a).is_err() {
            s.give_up("the radio refused the page");
        }
    }

    /// A link note that is the headset's (its link secure, a page it
    /// missed, its link gone); `true` when it was.
    #[inline(never)]
    fn sink_note(&mut self, port: &mut Uart, n: &Note, now: u32) -> bool {
        let Some(s) = self.sink.as_mut() else {
            return false;
        };
        match *n {
            // stopped for Wi-Fi (R815): called again when it has joined
            Note::Refused(a, _) if a == s.addr && s.air.waiting() => true,
            // R1018 (today-0239: the A50 refused the OS's kept key at every
            // call, paired since under the A2DP test, and the OS called it
            // again and again as one that "didn't answer"): its key refused,
            // it is paired again once, with the headsets' fixed PIN, as the
            // user would by hand; the old key stays until a new one is made
            // (paged once its refused link has gone: the radio holds one
            // link to a device)
            Note::Refused(a, reason::KEY_REFUSED) if a == s.addr && s.rekeyed == 0 => {
                s.rekeyed = 1;
                true
            }
            Note::Refused(a, reason::KEY_REFUSED) if a == s.addr => {
                self.host.end_pairing();
                s.give_up("it refused this X51v's key: pair it again");
                true
            }
            // (a search begun since its key was refused comes first)
            Note::Gone(h, _) if s.link == Some(h) && s.rekeyed == 1 && self.searching => {
                s.give_up("a search asked");
                true
            }
            Note::Gone(h, _) if s.link == Some(h) && s.rekeyed == 1 => {
                s.rekeyed = 2;
                s.link = None;
                let a = s.addr;
                if self
                    .host
                    .page_to_pair(port, &a, 1, 0, crate::FIXED_PINS[0])
                    .is_err()
                {
                    self.host.end_pairing();
                    s.give_up("the radio refused the page");
                }
                true
            }
            // paired again: pairing closed, the new key saved by the caller
            Note::Bonded(a) if a == s.addr && s.rekeyed == 2 => {
                self.host.end_pairing();
                self.rekeyed = Some(a);
                false
            }
            // no answer: paged again, as a pairing is (the A50 missed its
            // first page, bta2dp-0023)
            Note::Refused(a, why)
                if a == s.addr && crate::retry_page(why) && s.pages < crate::PAGES =>
            {
                // paged again after a listening gap, not at once
                s.pages += 1;
                s.air.missed(now);
                true
            }
            Note::Refused(a, _) if a == s.addr => {
                s.give_up("it didn't answer (off, or out of range)");
                true
            }
            Note::Connected(h, a) if a == s.addr => {
                s.link = Some(h);
                false
            }
            // its own link: the session over, and told (the app's row kept
            // "connected" before, os-0038)
            Note::Gone(h, _) if s.link == Some(h) => {
                s.give_up("its link went");
                true
            }
            _ => false,
        }
    }

    /// The headset's stream reported once it is open (paused or running),
    /// and its end. Open is connected to the user: told at Paused too
    /// (R725: kit os-0020's headset connected at 198.7 s, its stream open
    /// and paused, and the Wireless row said not connected for the 19 s
    /// until a sound played, so the user tapped CONNECT again and again).
    fn sink_report(&mut self, port: &mut Uart, note: &mut dyn FnMut(Event)) {
        let Some(s) = self.sink.as_ref() else { return };
        match s.stage() {
            crate::sink::Stage::Streaming | crate::sink::Stage::Paused if !self.told_streaming => {
                self.told_streaming = true;
                note(Event::Streaming(s.addr));
            }
            crate::sink::Stage::Over => {
                note(Event::SinkOver(s.addr, s.why()));
                // its link, if still up, ended too: a link with no session
                // kept the headset from ever being called again (R804)
                if let Some(h) = s.link
                    && self.host.handle_of(&s.addr) == Some(h)
                {
                    self.host.end_link(port, h);
                }
                self.learn_level(None);
                self.sink = None;
                self.told_streaming = false;
            }
            _ => {}
        }
    }

    /// Asks the device's SDP server for its HID record, then its Device ID
    /// record (`cont` empty at first, then the continuation it gave), as
    /// rp-bthid does.
    #[inline(never)]
    fn ask_sdp(&mut self, port: &mut Uart, cont: &[u8]) {
        let Some(d) = self.dev.as_mut() else { return };
        let Some(c) = d.sdp else { return };
        d.tid = d.tid.wrapping_add(1);
        let class = if d.asking_ids {
            rp_bt::sdp::uuid::DEVICE_ID
        } else {
            rp_bt::sdp::uuid::HID
        };
        let mut req = [0u8; 40];
        if let Ok(n) = rp_bt::sdp::request(d.tid, class, 600, cont, &mut req) {
            self.host.send_on(port, c, &req[..n]);
        }
    }

    /// One SDP answer (in the frame): its piece kept in `room`, the next
    /// asked for, or the whole record read: the report descriptor into the
    /// bond and the layout, SDP closed and HID opened. A record too big for
    /// `room` or malformed leaves the boot protocol's layout.
    #[inline(never)]
    fn sdp_piece(
        &mut self,
        port: &mut Uart,
        room: &mut [u8],
        len: usize,
        note: &mut dyn FnMut(Event),
    ) {
        let Some(d) = self.dev.as_mut() else { return };
        let mut cont = [0u8; 17];
        let mut cn = 0;
        let mut whole = false;
        match rp_bt::sdp::response(&self.frame[..len], d.tid) {
            Ok((piece, c)) if d.have + piece.len() <= room.len() && c.len() <= cont.len() => {
                room[d.have..d.have + piece.len()].copy_from_slice(piece);
                d.have += piece.len();
                cont[..c.len()].copy_from_slice(c);
                cn = c.len();
                whole = cn == 0;
            }
            _ => d.have = 0,
        }
        if cn > 0 {
            self.ask_sdp(port, &cont[..cn]);
            return;
        }
        let (addr, have, asking_ids) = (d.addr, d.have, d.asking_ids);
        if asking_ids {
            // its Device ID record: the IDs (the controller list's key)
            // into the bond, kept for reconnects; none, the PS4's order
            let ids = if whole {
                rp_bt::sdp::records(&room[..have]).find_map(rp_bt::sdp::device_ids)
            } else {
                None
            };
            if let Some(mut b) = self.host.bonds.get(&addr).copied() {
                b.ids = ids;
                self.host.bonds.add(b);
            }
            note(Event::Described(addr));
        } else if whole
            && let Some(desc) =
                rp_bt::sdp::records(&room[..have]).find_map(rp_bt::sdp::hid_report_descriptor)
        {
            if let Some(mut b) = self.host.bonds.get(&addr).copied() {
                b.kind = Kind::Controller;
                let _ = b.set_descriptor(desc);
                self.host.bonds.add(b);
            }
            if let (Ok(l), Some(d)) = (Layout::parse(desc), self.dev.as_mut()) {
                d.layout = l;
            }
            // then its Device ID record, on the same channel
            if let Some(d) = self.dev.as_mut() {
                d.asking_ids = true;
                d.have = 0;
            }
            self.ask_sdp(port, &[]);
            return;
        }
        let cid = self.dev.as_mut().and_then(|d| d.sdp.take());
        if let Some(c) = cid {
            self.host.close(port, c);
        }
        // (not again if it was asked beside SDP: R945; nor if the device
        // opened its own while its record was read: today-0195)
        if let Some(d) = self.dev.as_mut().filter(|d| !d.hid_asked) {
            d.hid_asked = true;
            if d.control.is_none() && d.interrupt.is_none() {
                d.mine[0] = self.host.open(port, d.link, psm::HID_CONTROL).ok();
            }
        }
    }

    /// A bonded device's link secure: it becomes the device on the link,
    /// its kind given back. Its own frame: a device with its layout is
    /// 2 KB, kept out of the poll's (the stack rule).
    #[inline(never)]
    fn on_secure(&mut self, a: Addr, link: u16, opens: bool, now: u32) -> Kind {
        let kind = self.host.bonds.get(&a).map_or(Kind::Keyboard, |b| b.kind);
        // one layout in this frame: the record made with the boot
        // keyboard's, then the bond's descriptor parsed into it in place
        // (two copies, 2.3 KB each, broke the stack rule)
        self.dev = Some(Dev {
            addr: a,
            link,
            kind,
            layout: Layout::boot_keyboard(),
            keys: Keys::new(),
            control: None,
            interrupt: None,
            interrupt_too: None,
            mine: [None; 2],
            buttons: 0,
            dir: None,
            opens,
            since: now,
            asked_full: false,
            hid_asked: false,
            layout_asked: false,
            sdp: None,
            have: 0,
            tid: 0,
            asking_ids: false,
        });
        self.map = None;
        (self.streams, self.first_full_n, self.hid_ch) = (false, 0, 0);
        self.fill_layout(&a, kind);
        kind
    }

    /// The controller list's map for the controller on the link at `a`
    /// (the caller found it on the card by the bond's IDs; `None`: not in
    /// the list, its buttons read in the PS4's order).
    pub fn set_map(&mut self, a: &Addr, map: Option<rp_devdb::Pad>) {
        if let Some(d) = self.dev.as_ref().filter(|d| d.addr == *a) {
            let axes = d.layout.axes();
            self.map = map.map(|pad| Mapped { pad, axes, held: 0 });
        }
    }

    /// The device's layout, in place: the bond's descriptor (a
    /// controller), else the boot protocol by kind (a descriptor that won't
    /// parse leaves the boot protocol's).
    #[inline(never)]
    fn fill_layout(&mut self, a: &Addr, kind: Kind) {
        let Some(d) = self.dev.as_mut() else { return };
        // (a descriptor cut at the bond's room: what it read before the
        // cut is the layout, R945)
        if let Some(b) = self
            .host
            .bonds
            .get(a)
            .filter(|b| !b.descriptor().is_empty())
            && (d.layout.parse_into(b.descriptor()).is_ok()
                || b.descriptor().len() == rp_bt::bonds::DESC_MAX && !d.layout.fields().is_empty())
        {
            return;
        }
        d.layout = match kind {
            Kind::Mouse => Layout::boot_mouse(),
            _ => Layout::boot_keyboard(),
        };
    }

    #[inline(never)]
    fn on_channel(&mut self, port: &mut Uart, c: l2cap::Note) {
        self.hid_ch |= match c {
            l2cap::Note::Opened { psm, .. } if psm == psm::HID_CONTROL => 1,
            l2cap::Note::Opened { psm, .. } if psm == psm::HID_INTERRUPT => 2,
            l2cap::Note::Refused { psm, .. } if psm == psm::HID_CONTROL => 4,
            l2cap::Note::Refused { psm, .. } if psm == psm::HID_INTERRUPT => 8,
            l2cap::Note::Closed { .. } => 16,
            l2cap::Note::Refused { psm, .. } if psm == psm::SDP => 32,
            _ => 0,
        };
        let mine = self.dev.as_ref().is_some_and(
            |d| matches!(c, l2cap::Note::Opened { cid, .. } if d.mine.contains(&Some(cid))),
        );
        let e: u64 = match c {
            l2cap::Note::Opened { cid, psm, .. } => {
                (if mine { 1 } else { 2 }) << 48 | u64::from(psm) << 32 | u64::from(cid)
            }
            l2cap::Note::Closed { cid } => 3 << 48 | u64::from(cid),
            l2cap::Note::Refused { psm, result } => {
                4 << 48 | u64::from(psm) << 32 | u64::from(result)
            }
        };
        self.chan_log[self.chan_n as usize % 8] = e;
        self.chan_n = self.chan_n.wrapping_add(1);
        let Some(d) = self.dev.as_mut() else { return };
        match c {
            // R945: ours opened beside the device's own on the same
            // protocol is closed (one HID session); the device's own kept
            l2cap::Note::Opened { cid, psm, .. }
                if (psm == psm::HID_CONTROL && d.control.is_some_and(|c| c != cid)
                    || psm == psm::HID_INTERRUPT && d.interrupt.is_some_and(|c| c != cid))
                    && d.mine.contains(&Some(cid)) =>
            {
                self.host.close(port, cid);
                return;
            }
            l2cap::Note::Opened { cid, psm, .. } if psm == psm::HID_CONTROL => {
                if let Some(old) = d.control.filter(|&o| d.mine.contains(&Some(o))) {
                    self.host.close(port, old);
                }
                d.control = Some(cid);
                if d.opens {
                    d.opens = false;
                    if d.interrupt.is_none() {
                        d.mine[1] = self.host.open(port, d.link, psm::HID_INTERRUPT).ok();
                    }
                }
                // a keyboard or mouse with no descriptor kept speaks the
                // boot protocol, which every one must
                if d.kind != Kind::Controller {
                    self.host.send_on(port, cid, &[hidp::set_protocol(true)]);
                }
            }
            l2cap::Note::Opened { cid, psm, .. } if psm == psm::HID_INTERRUPT => {
                // the device's own after ours: ours closed (one session);
                // kept beside it only if closing fails to land
                if let Some(old) = d.interrupt.filter(|&o| o != cid) {
                    d.interrupt_too = Some(old);
                    if d.mine.contains(&Some(old)) {
                        self.host.close(port, old);
                    }
                }
                d.interrupt = Some(cid);
            }
            _ => {}
        }
        match c {
            l2cap::Note::Opened { cid, psm, .. } if psm == psm::SDP => {
                d.sdp = Some(cid);
                d.have = 0;
                self.ask_sdp(port, &[]);
            }
            // no SDP: the boot protocol's layout stands, HID opened
            l2cap::Note::Refused { psm, .. } if psm == psm::SDP && !d.hid_asked => {
                d.hid_asked = true;
                if d.control.is_none() {
                    d.mine[0] = self.host.open(port, d.link, psm::HID_CONTROL).ok();
                }
            }
            l2cap::Note::Closed { cid } => {
                if d.sdp == Some(cid) {
                    d.sdp = None;
                }
                if d.control == Some(cid) {
                    d.control = None;
                }
                if d.interrupt == Some(cid) {
                    d.interrupt = d.interrupt_too.take();
                }
                if d.interrupt_too == Some(cid) {
                    d.interrupt_too = None;
                }
            }
            _ => {}
        }
    }

    #[inline(never)]
    fn on_data(
        &mut self,
        port: &mut Uart,
        cid: u16,
        len: usize,
        now: u32,
        act: &mut dyn FnMut(Action),
        note: &mut dyn FnMut(Event),
    ) {
        let Some(d) = self.dev.as_mut() else { return };
        if d.interrupt != Some(cid) && d.interrupt_too != Some(cid) {
            if d.control == Some(cid) && hidp::control(&self.frame[..len]) == hidp::Msg::Unplug {
                // the device ended its bond: forgotten (the caller saves)
                let a = d.addr;
                self.host.bonds.remove(&a);
            }
            return;
        }
        // R945: a controller's reports while its SDP still runs (its HID
        // channels open beside it) wait for its descriptor: read by the
        // boot keyboard's layout they would be keys
        if d.kind == Kind::Controller && d.sdp.is_some() {
            return;
        }
        // R938: a PS4 controller's full report (its ID after HIDP's byte):
        // its touchpad as the mouse after; its basic part read in place by
        // its descriptor (the ID 1 written over the two bytes before it)
        if self.first_full_n == 0 && self.frame[..len.min(2)] == [0xA1, rp_bt::padover::FULL] {
            let n = len.min(16);
            self.first_full[..n].copy_from_slice(&self.frame[..n]);
            self.first_full_n = n as u8;
        }
        let full = d.kind == Kind::Controller
            && self.frame[0] == 0xA1
            && self.frame.get(1..len).is_some_and(rp_bt::padover::is_full);
        let st = if full {
            self.frame[3] = 1;
            rp_hid::read_held(&d.layout, &self.frame[3..13], d.keys.last())
        } else {
            let hidp::Msg::Report(r) = hidp::interrupt(&self.frame[..len]) else {
                return;
            };
            // R1127: a media key's report says nothing of the keys held
            rp_hid::read_held(&d.layout, r, d.keys.last())
        };
        let st = match st {
            Ok(s) => s,
            Err(rp_hid::Skip::Rollover) => return,
            Err(rp_hid::Skip::Malformed) => {
                self.bad += 1;
                note(Event::BadReport);
                return;
            }
        };
        self.reports += 1;
        let gap = now.wrapping_sub(self.last_rep);
        if gap <= 1_000 {
            self.rep_gap = self.rep_gap.max(gap);
        }
        // (a full report always streams, however slowly it was asked to)
        self.streams = gap < 50 || full;
        if full {
            self.pad_air.parts = self.host.frame_parts;
            self.pad_air.reports = self.pad_air.reports.saturating_add(1);
        }
        self.last_rep = now;
        // R938: a controller's first report: its full one asked for
        // (feature report 5 read: a PS4 controller's touchpad comes only in
        // it; another controller answers no and keeps its own)
        if d.kind == Kind::Controller
            && !d.asked_full
            && let Some(c) = d.control
        {
            d.asked_full = true;
            self.touch = rp_bt::padover::Touch::new();
            // (a new link: the controller's own pace until asked)
            self.pad_air = PadAir {
                music_at: self.pad_air.music_at,
                ..PadAir::NEW
            };
            // (0x05, its calibration as Linux's hid-playstation reads it over
            // Bluetooth: kit de482bca's 0x02, the USB one's ID, came just
            // before both drops)
            // R945 (today-0188 to today-0197): asked, the pad switched to
            // full reports and died in seconds or crawled at 4 a second in
            // every run; left in its basic report (today-0188) it streamed
            // 13150. Not asked until R948 finds why: sticks and buttons
            // first, the touchpad after.
            if FULL_REPORTS {
                self.host.send_on(port, c, &hidp::get_feature(0x05));
            }
            // (its pace no longer set: R945, the reports fell to 4 a second
            // after the rate report in every run since 79290268 and then
            // stopped; today-0188, with no report sent to it, read 13150)
        }
        self.fulls += u32::from(full);
        let alone = self
            .pad_air
            .music_at
            .is_none_or(|t| now.wrapping_sub(t) > PAD_ALONE_MS);
        let give_back = alone && self.pad_air.set > rp_bt::padover::RATE_MS;
        // R945: an unset report (all four sticks at 0, the PS4 controller's
        // first) is no push up-left: kit c8a72c78 read it as Up
        let axes = if full {
            &self.frame[4..8]
        } else {
            &self.frame[2..6]
        };
        let unset = d.kind == Kind::Controller && crate::unset_sticks(axes);
        if full
            && let Some((dx, dy, wheel, buttons)) = self
                .touch
                .step(&self.frame[1..len], st.buttons & 1 << 13 != 0)
        {
            self.points += 1;
            act(Action::Pointer {
                dx,
                dy,
                wheel,
                buttons,
            });
        }
        if d.kind == Kind::Controller && !unset {
            d.keys.hold(&st);
        }
        if unset {
        } else if let (Kind::Controller, Some(m)) = (d.kind, self.map.as_mut()) {
            mapped(d, m, &st, now, act);
        } else if d.kind == Kind::Controller {
            pad(d, &st, now, act);
        } else {
            d.keys.report(&st, now, act);
        }
        if give_back {
            self.pace_pad(port, rp_bt::padover::RATE_MS);
        }
    }

    /// Held keys and a held stick repeat.
    fn repeat(&mut self, now: u32, act: &mut dyn FnMut(Action)) {
        let Some(d) = self.dev.as_mut() else { return };
        if d.kind != Kind::Controller {
            d.keys.tick(now, act);
            return;
        }
        // R945: a controller that sends without stopping and has gone
        // quiet holds nothing: its last direction stops (kit c8a72c78's
        // Up repeated a minute after its reports stopped being read)
        if crate::gone_quiet(self.streams, self.last_rep, now) {
            d.dir = None;
            return;
        }
        if let Some((a, at)) = d.dir
            && now.wrapping_sub(at) < u32::MAX / 2
        {
            act(a);
            d.dir = Some((a, now.wrapping_add(STICK_EVERY)));
        }
    }

    /// Whether a device is connected.
    #[must_use]
    pub fn connected(&self) -> Option<(Addr, Kind)> {
        self.dev.as_ref().map(|d| (d.addr, d.kind))
    }
}

/// The standard controls the OS acts on (Claude's call: as the PS4 order
/// above, by the controller list's names, so any listed controller's own A
/// is Enter whatever its button number): A Enter, B Back, Start Start,
/// Guide the program switcher.
const MAPPED: [(Target, Action); 4] = [
    (Target::A, Action::Enter),
    (Target::B, Action::Back),
    (Target::Start, Action::Start),
    (Target::Guide, Action::SwitchApps),
];

/// A listed controller's report through its map: the D-pad, or else the
/// left stick, as a direction (once, then repeating while held), and each
/// standard button pressed.
fn mapped(d: &mut Dev, m: &mut Mapped, st: &rp_hid::State, now: u32, act: &mut dyn FnMut(Action)) {
    let g = m.pad.apply(&m.axes, st);
    // the stick's travel past a quarter of its range counts (as `STICK`)
    let (x, y) = (i32::from(g.axes[0]), i32::from(g.axes[1]));
    let far = |v: i32| v.abs() >= 16384;
    let dir = if g.held(Target::DpUp) {
        Some(Action::Up)
    } else if g.held(Target::DpDown) {
        Some(Action::Down)
    } else if g.held(Target::DpLeft) {
        Some(Action::Left)
    } else if g.held(Target::DpRight) {
        Some(Action::Right)
    } else if !far(x) && !far(y) {
        None
    } else if x.abs() > y.abs() {
        Some(if x < 0 { Action::Left } else { Action::Right })
    } else {
        Some(if y < 0 { Action::Up } else { Action::Down })
    };
    held_direction(d, dir, now, act);
    let pressed = g.buttons & !m.held;
    for (t, a) in MAPPED {
        if pressed & (1 << t as u32) != 0 {
            act(a);
        }
    }
    m.held = g.buttons;
}

/// A direction's first action, then its repeat timer (both kinds of pad).
fn held_direction(d: &mut Dev, dir: Option<Action>, now: u32, act: &mut dyn FnMut(Action)) {
    match (dir, d.dir) {
        (None, _) => d.dir = None,
        (Some(a), Some((b, _))) if a == b => {}
        (Some(a), _) => {
            act(a);
            d.dir = Some((a, now.wrapping_add(STICK_FIRST)));
        }
    }
}

/// A controller's report as the D-pad's actions: the left stick's
/// direction (once, then repeating while held) and each button pressed.
fn pad(d: &mut Dev, st: &rp_hid::State, now: u32, act: &mut dyn FnMut(Action)) {
    let (x, y) = (st.dx - 128, st.dy - 128);
    let dir = if x.abs() < STICK && y.abs() < STICK {
        None
    } else if x.abs() > y.abs() {
        Some(if x < 0 { Action::Left } else { Action::Right })
    } else {
        Some(if y < 0 { Action::Up } else { Action::Down })
    };
    held_direction(d, dir, now, act);
    let pressed = st.buttons & !d.buttons;
    for (bit, a) in BUTTONS {
        if pressed & bit != 0 {
            act(a);
        }
    }
    d.buttons = st.buttons;
}
