//! The host's link layer for the Bluetooth images (ADR-0033 P-S3, P-S4):
//! the radio's ACL buffers counted, a device found by its Class of Device,
//! paged and paired, its link authenticated and encrypted before any
//! channel, L2CAP's signalling answered, frames sent in the radio's pieces
//! and put back together, echo answers counted. Moved out of `rp-bthid`
//! so the keyboard, controller and headset images use one copy.

use core::fmt::Write;

/// A match this strong (dBm) is beside the X51v and ends a search at
/// once (the PS4 controller paired at -54 on the X51v, 2026-12-10).
const NEAR_DBM: i16 = -60;

/// How the emulator's devices are named (docs/hw/emulator.md).
const EMULATED: &str = "RetroPane ";

use rp_bt::Addr;
use rp_bt::acl::{self, Reassembly};
use rp_bt::allow::Transport;
use rp_bt::conn::{self, Links, Note, Pairing};
use rp_bt::inquiry::{Do, Inquiry};
use rp_bt::l2cap::{self, Link};
use rp_bt::room::Room;
use rp_drv_brf6150::{Error, Port, h4, hci};
use rp_hal_pxa27x::rt;

use crate::{PACKET, PAGES, REPEATED_ATTEMPTS, Shown, Uart, ask, retry_page, us_since, wrong_pin};

/// One L2CAP frame put back together (the BRF6150's ACL packets are far
/// smaller; L2CAP's default MTU is 672).
pub const FRAME: usize = 1024;
/// ADR-0033 P3's notice (the fix 5), shown before every PIN pairing
/// on the built-in radio.
pub const PIN_NOTICE: &str = "Pair somewhere private. Anyone who recorded this pairing can read everything this device ever sends over it: your typing, your passwords and your voice calls.";
/// HCI_Read_Buffer_Size.
const READ_BUFFER_SIZE: u16 = 0x1005;
use rp_bt::conn::link::{
    EXIT_SNIFF, FLUSH_SLOTS, POLICY_DOZE, POLICY_ROLE_SWITCH, SNIFF, SNIFF_PARAMS,
    WRITE_FLUSH_TIMEOUT, WRITE_LINK_POLICY, mode_change,
};

/// HCI_QoS_Setup (Bluetooth 1.2, Vol 2 Part E 7.2.6).
const QOS_SETUP: u16 = 0x0807;
/// R885: the sound's rate asked for (bytes a second): SBC at bitpool 53,
/// 44.1 kHz joint stereo, its headers counted, with room over it.
pub const QOS_TOKEN_RATE: u32 = 48_000;
/// R885: the latency asked for (us): a piece every 10 ms at most.
pub const QOS_LATENCY_US: u32 = 10_000;
/// HCI_Create_Connection_Cancel: a page under way stopped.
const CREATE_CONNECTION_CANCEL: u16 = 0x0408;
/// HCI_Disconnect's reason: the user ended the connection.
const USER_ENDED: u8 = 0x13;
/// HCI_Read_AFH_Channel_Map (Bluetooth 1.2, Vol 2 Part E 7.5.8).
const READ_AFH_MAP: u16 = 0x1406;

/// A device found by [`Host::find`].
#[derive(Clone, Copy, Debug)]
pub struct Found<K> {
    /// Its address.
    pub addr: Addr,
    /// Its page-scan repetition mode, for a short page.
    pub scan_mode: u8,
    /// Its clock offset, for a short page.
    pub clock: u16,
    /// What the caller's `pick` made of its class.
    pub kind: K,
    /// Its name as its inquiry answered (cut at a character's end to 32
    /// bytes; empty if it gave none).
    pub name: [u8; 32],
    /// Its name's length in `name`.
    pub name_len: u8,
}

impl<K> Found<K> {
    fn new(f: &rp_bt::event::Found, kind: K, name: Option<&str>) -> Self {
        let mut n = [0u8; 32];
        let mut len = 0;
        for c in name.unwrap_or("").chars() {
            let w = c.len_utf8();
            if len + w > n.len() {
                break;
            }
            c.encode_utf8(&mut n[len..]);
            len += w;
        }
        Self {
            addr: f.addr,
            scan_mode: f.scan_mode,
            clock: f.clock,
            kind,
            name: n,
            name_len: len as u8,
        }
    }

    /// Its name's bytes.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }
}

/// The emulated headset (02:52:50:53): no HF indicators and no AVRCP, in
/// [`rp_devdb::quirks_in`]'s form. Only the Bluetooth test images hold it.
static HEADSET_ROW: [u8; 10] = {
    let b = (rp_devdb::quirk::NO_ABSOLUTE_VOLUME | rp_devdb::quirk::NO_HF_INDICATORS).to_le_bytes();
    [1, b[0], b[1], b[2], 3, 0x02, 0x52, 0x50, 0x53, 0]
};

/// The quirks Android's interop list knows for `f` (and its Device ID
/// `ids`, where read), each named in the log; 0 with none known. Android
/// reads the same list at pairing; ours carries only its classic Bluetooth
/// rows. For the test images: the emulated headset's own row too.
#[inline(never)]
pub fn quirks<K>(out: &mut dyn Write, f: &Found<K>, ids: Option<(u16, u16)>) -> u32 {
    let mut addr = f.addr;
    // ours least significant byte first (HCI's order), the list's most
    addr.reverse();
    let known = rp_devdb::Known {
        addr: Some(addr),
        name: Some(f.name()).filter(|n| !n.is_empty()),
        ids,
        maker: None,
    };
    let bits = rp_devdb::quirks(&known) | rp_devdb::quirks_in(&HEADSET_ROW, &known);
    if bits == 0 {
        let _ = writeln!(out, "  no known quirks (Android's list)");
        return 0;
    }
    let _ = write!(out, "  known quirks (Android's list):");
    for (i, n) in rp_devdb::quirk::NAMES.iter().enumerate() {
        if bits & 1 << i != 0 {
            let _ = write!(out, " {n};");
        }
    }
    let _ = writeln!(out);
    bits
}

/// What one packet from the radio brought.
#[derive(Default)]
pub struct Polled {
    /// The links' notes (connected, bonded, secure, refused, gone).
    pub notes: [Option<Note>; 4],
    /// L2CAP's channel notes (opened, closed, refused).
    pub channels: [Option<l2cap::Note>; 4],
    /// A whole frame on a channel other than signalling: its CID and
    /// length (the bytes are in the caller's frame buffer).
    pub data: Option<(u16, usize)>,
    /// The link an ACL packet came on.
    pub link: Option<u16>,
    /// The radio's buffers this packet freed.
    pub completed: u16,
    /// A voice (SCO) packet came: [`Host::voice`] reads it (P-S5).
    pub voice: bool,
}

/// Links at once (`rp_bt::conn::Links`' room).
const LINES: usize = 2;

/// Pieces out this long with no report of any sent (µs) are counted free
/// again ([`Host::check_stall`]), the radio first told to flush them: past
/// four of a dozing link's sniff wakes (500 ms apart), and long enough
/// that only a link truly stuck loses music.
pub const STALL_US: u64 = 2_000_000;

/// One link: its handle and device, its channels (numbered apart from the
/// other's, so a channel's number says its link) and its frames' pieces.
struct Line {
    handle: Option<u16>,
    addr: Addr,
    /// (8 channels: kit 91a5e181's controller asked for a channel when
    /// SDP's, the X51v's two HID ones and its own were open, the 4 a link
    /// had: refused for no room, and it went silent)
    l2cap: Link<8>,
    frames: Reassembly<FRAME>,
    /// The radio's pieces of the frame arriving.
    parts: u8,
}

/// Each line's first channel number.
const BASES: [u16; LINES] = [l2cap::FIRST_CID, l2cap::FIRST_CID + 0x20];

impl Line {
    const fn new(base: u16) -> Self {
        Self {
            handle: None,
            addr: [0; 6],
            l2cap: Link::numbered(Transport::BuiltIn, base),
            frames: Reassembly::new(),
            parts: 0,
        }
    }
}

/// The host's state for its links.
pub struct Host {
    /// The links (pairing, authentication, encryption).
    pub links: Links<2>,
    /// The bonds (ADR-0033 R6's store: loaded from the card and saved by
    /// the caller, [`rp_bt::bonds::load`] and [`rp_bt::bonds::save`]).
    pub bonds: rp_bt::bonds::Store,
    /// The links: a headset and a controller (or keyboard) at once.
    lines: [Line; LINES],
    /// The last packet from the radio.
    pub pkt: [u8; PACKET],
    out: [u8; 300],
    /// The last packet `poll` read, when an event: its length in `pkt`
    /// (0 otherwise), for an inquiry beside the links.
    last: usize,
    /// One ACL piece on its way to the radio: H4's byte, ACL's header and
    /// up to [`ACL_MAX`] bytes. It was 300 bytes until 2026-12-10, under
    /// the BRF6150's 339-byte pieces: every L2CAP frame past 295 bytes
    /// was silently never sent (no music packet ever reached the A50,
    /// bta2dp-0006 to -0015; long echoes unanswered, bthid-0003 to -0007).
    acl: [u8; 5 + ACL_MAX],
    /// The headset's link: the one that dozes, wakes and is kept awake
    /// for sound.
    sound: Option<u16>,
    /// The radio's ACL payload size.
    pub acl_max: usize,
    /// The radio's ACL buffers: how many are free, whose the others are.
    pub room: Room,
    /// Free buffers a send leaves the radio (0: it may fill all of them).
    /// A stream that keeps every buffer full can drive the radio into a
    /// slower rhythm (bta2dp-0032, -0034: at 223 kbps the A50's link fell
    /// to about 200 kbps in spells, each report freeing two buffers; at
    /// 195 kbps, never full, it never did, bta2dp-0035): the music keeps
    /// some back, as a router's queue limit against bufferbloat.
    pub reserve: u16,
    /// Echo answers seen.
    pub echo_back: u32,
    /// Their bytes.
    pub echo_bytes: u64,
    /// Signalling commands the device refused.
    pub echo_refused: u32,
    /// Packets that came while a send waited for a free buffer, kept for
    /// `poll` in order (each after its 2-byte length): until 2026-12-10
    /// they were dropped, so a headset's question during music went
    /// unanswered (the A50, bta2dp-0006 to -0012).
    held: [u8; HELD],
    held_len: usize,
    /// Packets that didn't fit `held` (each one logged by its caller).
    pub held_lost: u32,
    /// L2CAP frames that couldn't be cut into ACL pieces and went unsent
    /// (callers show it: never silent again).
    pub unsent: u32,
    /// Where sends spend their time (R670, bta2dp-0021: the link carried
    /// 230 of its 723 kbps): waiting for a free radio buffer (all, and
    /// the longest), on the serial line, and the radio's reports of sent
    /// pieces (how many, and the pieces they freed).
    pub wait_us: u64,
    /// The longest single wait for a buffer (µs).
    pub wait_max_us: u32,
    /// Time on the serial line (µs).
    pub line_us: u64,
    /// The radio's sent-piece reports.
    pub reports: u32,
    /// The pieces those reports freed.
    pub freed: u32,
    /// The link's mode changes the radio reported (R743).
    pub modes: u32,
    /// The last one's mode (0 active, 1 hold, 2 sniff, 3 park) and
    /// interval in slots.
    pub mode: (u8, u16),
    /// The times the link was taken out of sniff.
    pub unsniffed: u32,
    /// R945: ACL pieces read from the radio, and those refused (unread,
    /// for no link, or broken in reassembly): the log's test of whether a
    /// controller that went quiet stopped sending or was lost here.
    pub acl_in: (u32, u32),
    /// R945: radio events read (with `acl_in`, whether the radio's line
    /// went quiet as a whole: kit 0041a87a's controller ignored seven
    /// Disconnects).
    pub events_in: u32,
    /// R945: the links' events as they came (the last 8): a call (0x04,
    /// its kind), a link made (0x03), lost (0x05), a key or PIN asked
    /// (0x17, 0x16), a key given (0x18), authentication (0x06) and
    /// encryption (0x08), each its code << 8 and its first byte (the
    /// status, or the call's kind): auto-connect's failures say where
    /// (kit 7aacd6fc's controller never reconnected, nothing logged).
    pub link_log: [u16; 8],
    /// Such events so far.
    pub link_n: u32,
    /// R945: authentications asked again (or half-made links let go).
    pub auth_again: u32,
    /// R945 (kit 6b961e70: 19 pieces came in 5 s and made 1 report, none
    /// refused): the last 8 pieces as read, each its length, bit 15 set
    /// for a frame's first piece, and the frames they made and to which
    /// channel (`frames_in`, the last 8 channels): where the reports went.
    pub pieces: [u16; 8],
    /// Whole frames made, and the last 8 frames' channels (as `pieces`).
    pub frames_in: (u32, [u16; 8]),
    /// The radio's pieces the last whole frame came in (a controller's
    /// report in one-slot packets takes four: today-0244).
    pub frame_parts: u8,
    /// R885: the radio's answer to the sound link's QoS Setup (status,
    /// service type, token rate in bytes/s, latency in us), once, for the
    /// run's log ([`QOS_TOKEN_RATE`]).
    pub qos: Option<(u8, u8, u32, u32)>,
    /// R937: the radio's word on a link's air, for the run's log: the
    /// packet types it changed to (status, handle, types; Connection
    /// Packet Type Changed), the most slots a packet may take (handle,
    /// slots; Max Slots Change) and the role this side took (status,
    /// role, 0 master; Role Change), each the last one heard.
    pub air: (Option<(u8, u16, u16)>, Option<(u16, u8)>, Option<(u8, u8)>),
    /// R937: the sound link's hopping map as the radio last read it
    /// (Read AFH Channel Map): status, AFH on (1), channels in use of 79,
    /// and the map's bits (R1032: which channels a song loses, against
    /// the map the host gave). The test images' fast rhythm came with the
    /// good channels only (bta2dp-0047 to -0049).
    pub map: Option<(u8, u8, u8, [u8; 10])>,
    /// R937: the radio's completion reports since the log last took them:
    /// how many freed 1, 2 and 3 or more pieces, and the longest gap
    /// between two (us) while pieces waited. One a report every ~6 ms is
    /// the link's fast rhythm; two every ~33 ms its slow one
    /// (bta2dp-0032 to -0049), the A50's first tries lost and resent.
    pub per_report: [u32; 3],
    pub report_gap_us: u32,
    report_at: u32,
    /// Sniff asked for while no sound plays (R745): the time the link was
    /// told to doze, `None` while it is kept awake for sound.
    dozing: Option<u32>,
    /// The time a dozing link was told to wake, until it reports awake.
    waking: Option<u32>,
    /// The times the link dozed and woke (R745's log line).
    pub dozes: u32,
    /// Bytes the radio reported sent (each piece's L2CAP bytes, kept
    /// until its report): the link's delivery rate for `rp_bt::a2dp::Rate`.
    pub delivered: u64,
    /// Time the radio had pieces to send (handed over, not yet reported
    /// sent; µs): the link's rate is `delivered` over this, so a pause of
    /// this side's, the radio left idle, never reads as a slow link
    /// (bta2dp-0024). See [`Host::busy_us`].
    busy_us: u64,
    busy_from: u32,
    /// The last report of pieces sent, or the first piece out after an
    /// idle radio (ticks): [`Host::check_stall`]'s clock.
    landed_at: u32,
    /// Pieces counted free again by [`Host::check_stall`] (the radio held
    /// them past [`STALL_US`] and reported none).
    pub reclaimed: u32,
    /// Times a stuck link was told to flush (HCI_Flush, [`Host::check_stall`]).
    pub flushes: u32,
    /// HCI_Flush sent for this stall, waiting its reports.
    flush_asked: bool,
    /// Sends dropped rather than overrun the radio's buffers
    /// ([`Host::send`]).
    pub overran: u32,
}

/// HCI Read and Write Class of Device.
const READ_CLASS_OF_DEVICE: u16 = 0x0C23;
const WRITE_CLASS_OF_DEVICE: u16 = 0x0C24;
/// This device's class: services Audio (bit 21) and Capturing (bit 19, a
/// source), major class Computer (1), minor Handheld PDA (5).
pub const CLASS_OF_DEVICE: u32 = 1 << 21 | 1 << 19 | 1 << 8 | 5 << 2;

/// The largest ACL piece this host sends: a radio offering more is used
/// at this size (the BRF6150 offers 339).
pub const ACL_MAX: usize = 1021;

/// Room for packets that came during a send's wait.
const HELD: usize = 2048;

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "none")]
impl Host {
    /// Made straight into `slot` (its 3 KB of buffers never on the stack:
    /// the OS's service, R667).
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Host {
            links: Links::new(),
            bonds: rp_bt::bonds::Store::new(),
            lines: [Line::new(BASES[0]), Line::new(BASES[1])],
            pkt: @each 0,
            out: @each 0,
            last: 0,
            acl: @each 0,
            sound: None,
            acl_max: 0,
            room: Room::new(),
            reserve: 0,
            echo_back: 0,
            echo_bytes: 0,
            echo_refused: 0,
            held: @each 0,
            held_len: 0,
            held_lost: 0,
            unsent: 0,
            wait_us: 0,
            wait_max_us: 0,
            line_us: 0,
            reports: 0,
            freed: 0,
            modes: 0,
            mode: (0, 0),
            unsniffed: 0,
            acl_in: (0, 0),
            events_in: 0,
            link_log: [0; 8],
            link_n: 0,
            auth_again: 0,
            pieces: [0; 8],
            frames_in: (0, [0; 8]),
            frame_parts: 0,
            qos: None,
            air: (None, None, None),
            map: None,
            per_report: [0; 3],
            report_gap_us: 0,
            report_at: 0,
            dozing: None,
            waking: None,
            dozes: 0,
            delivered: 0,
            busy_us: 0,
            busy_from: 0,
            landed_at: 0,
            reclaimed: 0,
            flushes: 0,
            flush_asked: false,
            overran: 0,
        })
    }

    /// Back to nothing connected, the bonds and buffers kept.
    pub fn reset(&mut self) {
        self.links = Links::new();
        for i in 0..LINES {
            self.clear(i);
        }
        self.last = 0;
        self.sound = None;
        self.mode = (0, 0);
        self.dozing = None;
        self.waking = None;
        self.acl_max = 0;
        self.room = Room::new();
        self.echo_back = 0;
        self.echo_bytes = 0;
        self.echo_refused = 0;
        self.held_len = 0;
        self.held_lost = 0;
        self.unsent = 0;
    }
}

impl Host {
    /// Nothing connected (built at compile time: its buffers belong in a
    /// `static`).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            links: Links::new(),
            bonds: rp_bt::bonds::Store::new(),
            lines: [Line::new(BASES[0]), Line::new(BASES[1])],
            pkt: [0; PACKET],
            out: [0; 300],
            last: 0,
            acl: [0; 5 + ACL_MAX],
            sound: None,
            acl_max: 0,
            room: Room::new(),
            reserve: 0,
            echo_back: 0,
            echo_bytes: 0,
            echo_refused: 0,
            held: [0; HELD],
            held_len: 0,
            held_lost: 0,
            unsent: 0,
            wait_us: 0,
            wait_max_us: 0,
            line_us: 0,
            reports: 0,
            freed: 0,
            modes: 0,
            mode: (0, 0),
            unsniffed: 0,
            acl_in: (0, 0),
            events_in: 0,
            link_log: [0; 8],
            link_n: 0,
            auth_again: 0,
            pieces: [0; 8],
            frames_in: (0, [0; 8]),
            frame_parts: 0,
            qos: None,
            air: (None, None, None),
            map: None,
            per_report: [0; 3],
            report_gap_us: 0,
            report_at: 0,
            dozing: None,
            waking: None,
            dozes: 0,
            delivered: 0,
            busy_us: 0,
            busy_from: 0,
            landed_at: 0,
            reclaimed: 0,
            flushes: 0,
            flush_asked: false,
            overran: 0,
        }
    }

    /// The radio's address and ACL buffers, reported; false if either
    /// isn't read or the buffers can't carry L2CAP's signalling.
    #[inline(never)]
    pub fn start(&mut self, out: &mut dyn Write, port: &mut Uart) -> bool {
        match ask(port, hci::READ_BD_ADDR, &mut self.pkt) {
            Ok(b) if b.len() >= 6 => {
                let mut a = [0u8; 6];
                a.copy_from_slice(&b[..6]);
                let _ = writeln!(out, "  the radio's address {}", Shown(&a));
            }
            other => {
                let _ = writeln!(out, "  no address: {other:?}");
                return false;
            }
        }
        match ask(port, READ_BUFFER_SIZE, &mut self.pkt) {
            Ok(b) if b.len() >= 7 => {
                self.acl_max = usize::from(u16::from_le_bytes([b[0], b[1]])).min(ACL_MAX);
                self.room.set(u16::from_le_bytes([b[3], b[4]]));
                let _ = writeln!(
                    out,
                    "  ACL: {} buffers of {} bytes",
                    self.room.free(),
                    self.acl_max
                );
            }
            other => {
                let _ = writeln!(out, "  no buffer size: {other:?}");
                return false;
            }
        }
        if self.acl_max < 48 || self.room.free() == 0 {
            let _ = writeln!(out, "  too small to carry L2CAP's signalling");
            return false;
        }
        // what this device is, for others to see: it was never set (all
        // zeros, an unknown device: the A50 accepted music from it and
        // played none, bta2dp-0006 to -0013); a handheld PDA (computer,
        // PDA) whose services are audio and capturing (a source of sound)
        let was = ask(port, READ_CLASS_OF_DEVICE, &mut self.pkt)
            .ok()
            .and_then(|b| {
                b.get(..3)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0]))
            });
        let [a, b, c, _] = CLASS_OF_DEVICE.to_le_bytes();
        let set = crate::ask_with(port, WRITE_CLASS_OF_DEVICE, &[a, b, c], &mut self.pkt).is_ok();
        let _ = writeln!(
            out,
            "  device class {:06X} -> {CLASS_OF_DEVICE:06X} (a PDA that sends audio){}",
            was.unwrap_or(0),
            if set { "" } else { ": refused" }
        );
        true
    }

    /// Up to `looks` inquiries (5.12 s each) until `pick` takes a class:
    /// the nearest such device (each one `pick` takes is listed as
    /// `label` names it).
    #[inline(never)]
    pub fn find<K: Copy>(
        out: &mut dyn Write,
        port: &mut Uart,
        looks: u32,
        pick: &dyn Fn(u32) -> Option<K>,
        label: &dyn Fn(K) -> &'static str,
        named: &[&str],
    ) -> Option<Found<K>> {
        let mut buf = [0u8; 260];
        let mut cmd = [0u8; 16];
        // the strongest match over every look, and its signal: a device
        // being paired is held beside the X51v, so one within arm's reach
        // ends the search at once, and a farther one (a neighbor's speaker
        // answering first, the X51v 2026-12-10) is never paired
        let mut best: Option<(Found<K>, i16)> = None;
        for look in 1..=looks {
            let mut q = Inquiry::new();
            let mut events = 0u32;
            let t0 = rt::ticks();
            let ms = || (us_since(t0) / 1000) as u32;
            let mut d = q.start(&mut cmd);
            loop {
                match d {
                    Do::Send(n) => {
                        if let Err(e) = port.send(&cmd[..n]) {
                            // R937: why the send failed, and the radio's
                            // ready line (CTS) then
                            let _ = writeln!(
                                out,
                                "  the radio is gone: {e:?}, CTS {}, {} bytes heard in all, sleep bytes {}, its sleep state {:?}, wakes past CTS {}",
                                u8::from(port.uart.modem_status() & (1 << 4) != 0),
                                port.heard,
                                port.slept,
                                port.link.state(),
                                port.cts_wakes
                            );
                            return None;
                        }
                    }
                    Do::Done => break,
                    Do::Failed(s) => {
                        let _ = writeln!(out, "  the inquiry refused: status {s:#04x}");
                        return None;
                    }
                    Do::Changed | Do::Wait => {}
                }
                if ms() > 20_000 {
                    // R937: what the radio still has under way taken back,
                    // its answer read, before the next look
                    if let Some(n) = q.cancel(&mut cmd) {
                        let _ = port.send(&cmd[..n]);
                        let t1 = rt::ticks();
                        while us_since(t1) < 1_000_000 {
                            if port.packet(&mut buf, 50).is_ok() {
                                events += 1;
                            }
                        }
                    }
                    break;
                }
                d = match port.packet(&mut buf, 50) {
                    Ok(n) => {
                        events += 1;
                        q.on_event(&buf[..n], ms(), &mut cmd)
                    }
                    Err(Error::Port) => q.on_tick(ms(), &mut cmd),
                    Err(e) => {
                        let _ = writeln!(out, "  receive: {e:?}");
                        return None;
                    }
                };
            }
            for dv in q.devices() {
                let f = &dv.found;
                let Some(kind) = pick(f.class) else { continue };
                let _ = writeln!(
                    out,
                    "  a {}: {} \"{}\" class {:06X} {} dBm",
                    label(kind),
                    Shown(&f.addr),
                    dv.name().unwrap_or(""),
                    f.class,
                    f.rssi.map_or(0, i16::from)
                );
                let rssi = f.rssi.map_or(-127, i16::from);
                // a test's own device, by its name: taken at once, however
                // far (the A50 answered at -66 to -73 dBm, a neighbor's
                // speaker at -73 to -82: signal alone can't tell them
                // apart, the X51v 2026-12-10) the emulator's made-up
                // devices ("RetroPane Keyboard", "RetroPane Headset",
                // docs/hw/emulator.md) stand in for the test's own: a list
                // naming only the devices left emu-bta2dp and emu-bthid
                // finding nothing
                if dv
                    .name()
                    .is_some_and(|n| named.contains(&n) || n.starts_with(EMULATED))
                {
                    let _ = writeln!(out, "  that's the one asked for: taken");
                    return Some(Found::new(f, kind, dv.name()));
                }
                if !named.is_empty() {
                    continue;
                }
                if best.as_ref().is_none_or(|(_, r)| rssi > *r) {
                    best = Some((Found::new(f, kind, dv.name()), rssi));
                }
            }
            if let Some((_, r)) = &best
                && *r >= NEAR_DBM
            {
                return best.map(|(f, _)| f);
            }
            // R937: how long the look ran and the radio's events in it: a
            // look of 0 devices that ended at once is the radio refusing,
            // one that ran its 5 s with no events is the radio deaf
            // (bta2dp 2026-12-22: 0 devices from look 5, then a send failed)
            let _ = writeln!(
                out,
                "  look {look} of {looks}: {} devices, none near yet ({} ms, {} events)",
                q.devices().count(),
                ms(),
                events
            );
            // what each one was, so a miss says why (not in pairing mode,
            // or a class the pick doesn't know); classes and signal only,
            // no addresses or names of other people's devices
            for dv in q.devices() {
                let f = &dv.found;
                let _ = writeln!(
                    out,
                    "    class {:06X} {} dBm",
                    f.class,
                    f.rssi.map_or(0, i16::from)
                );
            }
        }
        // a farther match is never paired: a device being paired is beside
        // the X51v, and a neighbor's speaker was taken in its place when
        // the A50 wasn't in pairing mode (bthfp-0002, 2026-12-10)
        if let Some((_, r)) = best {
            let _ = writeln!(
                out,
                "  the nearest answered at {r} dBm, farther than a device beside the X51v ({NEAR_DBM}): not paired"
            );
        }
        let _ = writeln!(out, "  none found beside the X51v: is it in pairing mode?");
        None
    }

    /// Pages `f` and pairs with the first of `pins`, serving the radio
    /// until the link is authenticated and encrypted (true) or `limit_ms`
    /// passes, the link goes or the device refuses (false). A PIN the
    /// device refuses (authentication failed) is followed by the next of
    /// `pins`, paged afresh ([`FIXED_PINS`](crate:FIXED_PINS): the common
    /// fixed PINs of headsets and controllers, so none has to be typed);
    /// "repeated attempts" waits and tries the same PIN again. `frame`
    /// takes any channel data meanwhile (there is none before the link is
    /// secure).
    #[inline(never)]
    pub fn pair<K>(
        &mut self,
        out: &mut dyn Write,
        port: &mut Uart,
        f: &Found<K>,
        pins: &[&[u8]],
        limit_ms: u64,
        frame: &mut [u8; FRAME],
    ) -> bool {
        let _ = writeln!(out, "  {PIN_NOTICE}");
        let Some(&first) = pins.first() else {
            return false;
        };
        let mut pin = first;
        let mut tried = 1usize;
        if let Err(why) = self.page_to_pair(port, &f.addr, f.scan_mode, f.clock, pin) {
            let _ = writeln!(out, "  {why}");
            return false;
        }
        let t0 = rt::ticks();
        let mut pages = 1u32;
        while us_since(t0) / 1000 < limit_ms {
            let Some(got) = self.poll(port, 50, frame) else {
                continue;
            };
            for note in got.notes.into_iter().flatten() {
                match note {
                    Note::Connected(handle, a) => {
                        let _ = writeln!(
                            out,
                            "  connected to {} (handle {handle:#05x}): authenticating",
                            Shown(&a)
                        );
                    }
                    Note::Bonded(a) => {
                        let _ = writeln!(
                            out,
                            "  paired with {}: a link key kept (in memory only)",
                            Shown(&a)
                        );
                    }
                    Note::Secure(..) => {
                        let _ = writeln!(out, "  the link is authenticated and encrypted");
                        return true;
                    }
                    // no answer to the page, or the link not made: a
                    // headset busy with its own base station or a phone,
                    // or just leaving pairing mode, misses pages (the A50,
                    // bta2dp-0023: found, then page timeout 0x04 at once);
                    // paged again a second later, a refusal never is
                    // the PIN refused: the next common one, paged afresh
                    // once the refused link has gone
                    // (our own disconnect's Gone after a refusal is read
                    // in the wait below; a Gone for a wrong PIN here is
                    // the device's own)
                    Note::Refused(_, why) | Note::Gone(_, why)
                        if wrong_pin(why) && tried < pins.len() =>
                    {
                        let next = pins[tried];
                        tried += 1;
                        fn shown(p: &[u8]) -> &str {
                            core::str::from_utf8(p).unwrap_or("?")
                        }
                        let _ = writeln!(
                            out,
                            "  PIN {} refused by {}: trying {}, PIN {tried} of {}",
                            shown(pin),
                            Shown(&f.addr),
                            shown(next),
                            pins.len()
                        );
                        pin = next;
                        let t = rt::ticks();
                        while us_since(t) < 1_000_000 {
                            let _ = self.poll(port, 50, frame);
                        }
                        if let Err(e) = self.page_to_pair(port, &f.addr, f.scan_mode, f.clock, pin)
                        {
                            let _ = writeln!(out, "  {e}");
                            return false;
                        }
                    }
                    Note::Refused(a, why) if retry_page(why) && pages < PAGES => {
                        pages += 1;
                        // too many tries too fast: the device's own wait
                        // (it doubles at each try) before the same PIN
                        let wait = if why == REPEATED_ATTEMPTS {
                            5_000_000
                        } else {
                            1_000_000
                        };
                        let _ = writeln!(
                            out,
                            "  no answer from {} (reason {why:#04x}): paging again, try {pages} of {PAGES}; keep it in pairing mode",
                            Shown(&a)
                        );
                        let t = rt::ticks();
                        while us_since(t) < wait {
                            let _ = self.poll(port, 50, frame);
                        }
                        if let Err(e) = self.page_to_pair(port, &f.addr, f.scan_mode, f.clock, pin)
                        {
                            let _ = writeln!(out, "  {e}");
                            return false;
                        }
                    }
                    Note::Refused(a, why) => {
                        let _ = writeln!(out, "  {} turned away: reason {why:#04x}", Shown(&a));
                        return false;
                    }
                    Note::Gone(handle, why) => {
                        let _ = writeln!(
                            out,
                            "  the link went (handle {handle:#05x}, reason {why:#04x})"
                        );
                        return false;
                    }
                }
            }
        }
        let _ = writeln!(
            out,
            "  not paired in {} s (a wrong PIN, or it left pairing mode)",
            us_since(t0) / 1_000_000
        );
        false
    }

    /// Pages `addr` to pair with `pin`, without waiting: the link's
    /// progress (connected, bonded, secure, refused, gone) comes through
    /// [`Host::poll`]'s notes. Pairing stays open to `addr` alone until
    /// [`Host::end_pairing`].
    pub fn page_to_pair(
        &mut self,
        port: &mut Uart,
        addr: &Addr,
        scan_mode: u8,
        clock: u16,
        pin: &[u8],
    ) -> Result<(), &'static str> {
        let mut p = [0u8; 16];
        let len = pin.len().min(16);
        p[..len].copy_from_slice(&pin[..len]);
        self.links.pair(Some(Pairing {
            addr: Some(*addr),
            pin: p,
            len: len as u8,
        }));
        let n = self
            .links
            .connect(addr, scan_mode, Some(clock), &mut self.out)
            .map_err(|_| "could not page it")?;
        port.send(&self.out[..n]).map_err(|_| "the radio is gone")
    }

    /// Pages bonded device `addr` to connect, without waiting (M6: a
    /// headset the OS plays to): its link made secure with the kept key,
    /// its progress through [`Host::poll`]'s notes as a pairing's. No
    /// inquiry came first, so the page uses the usual scan mode (R1) and no
    /// clock offset; a headset that missed it is paged again by the caller.
    pub fn page_bonded(&mut self, port: &mut Uart, addr: &Addr) -> Result<(), &'static str> {
        if self.bonds.get(addr).is_none() {
            return Err("not bonded");
        }
        let n = self
            .links
            .connect(addr, 1, None, &mut self.out)
            .map_err(|_| "could not page it")?;
        port.send(&self.out[..n]).map_err(|_| "the radio is gone")
    }

    /// Sends `payload` on this host's channel `ours` only if the radio has
    /// a free buffer for every piece now; `false` (nothing sent) when it
    /// would have to wait. The OS's loop never waits on the radio (M6):
    /// the caller keeps the samples and tries again next pass.
    pub fn try_send_on(&mut self, port: &mut Uart, ours: u16, payload: &[u8]) -> bool {
        let Some((handle, remote)) = self.remote(ours) else {
            return false;
        };
        // pieces: L2CAP's 4-byte header and the payload, cut to the radio's size
        let max = self.acl_max.max(1);
        let pieces = (payload.len() + 4).div_ceil(max) as u16;
        if self.room.free() < self.reserve.saturating_add(pieces)
            || acl::piece(handle, remote, payload, self.acl_max, 0, &mut self.acl).is_none()
        {
            return false;
        }
        self.send(port, handle, remote, payload);
        true
    }

    /// Pairing closed: only bonded devices are taken again.
    pub fn end_pairing(&mut self) {
        self.links.pair(None);
    }

    /// The last packet [`Host::poll`] read, when it was an event (H4 `04`
    /// first): an inquiry under way reads its results from it.
    #[must_use]
    pub fn last_event(&self) -> Option<&[u8]> {
        (self.last > 0 && self.pkt[0] == h4::EVENT).then(|| &self.pkt[..self.last])
    }

    /// The voice packet the last poll read (without H4's type byte: its
    /// handle, length and samples; `rp_bt::sco::read`), P-S5.
    #[must_use]
    pub fn voice(&self) -> Option<&[u8]> {
        (self.last > 0 && self.pkt[0] == h4::SCO).then(|| &self.pkt[1..self.last])
    }

    /// Sends one voice packet (`rp_bt::sco::packet`'s bytes), P-S5. The
    /// BRF6150 keeps no SCO flow control by default: the caller paces the
    /// packets at the voice's own rate.
    pub fn send_voice(&mut self, port: &mut Uart, packet: &[u8]) {
        let n = packet.len().min(self.acl.len() - 1);
        self.acl[0] = h4::SCO;
        self.acl[1..=n].copy_from_slice(&packet[..n]);
        let _ = port.send(&self.acl[..=n]);
    }

    /// Sends an HCI command (its answer comes through [`poll`](Self:poll)
    /// and [`last_event`](Self:last_event)). R937: the sound link's
    /// hopping map asked of the radio, for the log ([`Host::map`]).
    pub fn ask_map(&mut self, port: &mut Uart) {
        if let Some(h) = self.sound {
            self.command(port, READ_AFH_MAP, &h.to_le_bytes());
        }
    }

    pub fn command(&mut self, port: &mut Uart, opcode: u16, params: &[u8]) {
        if let Some(n) = rp_drv_brf6150::command(opcode, params, &mut self.out) {
            let _ = port.send(&self.out[..n]);
        }
    }

    /// A new link kept awake for sound (R743, the kit os-0023: the
    /// headset's chime and Half-Life's sound stalled after a few packets
    /// once the link had been quiet; the radio freed each piece it was
    /// given, then nothing came back). A headset asks for sniff when the
    /// link goes quiet: in sniff the link wakes for a few slots each
    /// interval, too few for a stream, and the radio's buffers fill. Our
    /// side's policy allows a role switch only, so the radio refuses sniff,
    /// hold and park on the link; and its flush timeout is set to never
    /// ([`FLUSH_SLOTS`]: a flushed piece is a cut-out, os-0044), a piece
    /// stuck for good freed by [`Host::check_stall`] instead.
    fn stay_active(&mut self, port: &mut Uart, h: u16) {
        let mut p = [0u8; 4];
        p[..2].copy_from_slice(&h.to_le_bytes());
        // R937: no Change Connection Packet Type here. 4de50d25 asked DH5
        // on every secure link: today-0218 showed the radio at 5 slots on
        // both, the A50's room no different (592 pieces/s against
        // today-0178's 596), and the game's headset at 10 buffers a second
        // with the controller's link (93 reports a second) given 5 slots
        // too, so it is taken out; the radio's own slots and role are
        // still logged (`Host::air`).
        p[2..].copy_from_slice(&POLICY_ROLE_SWITCH.to_le_bytes());
        self.command(port, WRITE_LINK_POLICY, &p);
        p[2..].copy_from_slice(&FLUSH_SLOTS.to_le_bytes());
        self.command(port, WRITE_FLUSH_TIMEOUT, &p);
        // R885: guaranteed service asked for the sound's rate and a short
        // latency (HCI_QoS_Setup, Vol 2 Part E 7.2.6): the radio's
        // scheduler told the music's needs, tried because nothing else on
        // the air settings was left (policy, flush, role, DH5, AFH, Soft
        // Gemini, combo mode, Wi-Fi's wake: all measured, docs/hw/bluetooth.md)
        let mut q = [0u8; 20];
        q[..2].copy_from_slice(&h.to_le_bytes());
        q[3] = 0x02; // guaranteed
        q[4..8].copy_from_slice(&QOS_TOKEN_RATE.to_le_bytes());
        q[12..16].copy_from_slice(&QOS_LATENCY_US.to_le_bytes());
        q[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        self.command(port, QOS_SETUP, &q);
    }

    /// No sound for a while (the stream paused): the link may sniff, so
    /// the radio sleeps between its wakes instead of listening every slot
    /// (R745; WM's headset stack does the same between sounds). Taken
    /// back by [`Host::wake`] before the next sound.
    pub fn doze(&mut self, port: &mut Uart) {
        let Some(h) = self.sound else { return };
        if self.dozing.is_some() {
            return;
        }
        self.dozing = Some(rt::ticks());
        self.waking = None;
        self.dozes = self.dozes.saturating_add(1);
        let mut p = [0u8; 4];
        p[..2].copy_from_slice(&h.to_le_bytes());
        p[2..].copy_from_slice(&POLICY_DOZE.to_le_bytes());
        self.command(port, WRITE_LINK_POLICY, &p);
        let mut q = [0u8; 10];
        q[..2].copy_from_slice(&h.to_le_bytes());
        for (k, v) in SNIFF_PARAMS.iter().enumerate() {
            q[2 + 2 * k..4 + 2 * k].copy_from_slice(&v.to_le_bytes());
        }
        self.command(port, SNIFF, &q);
    }

    /// A sound to play: the link kept awake again (sniff refused, left if
    /// it sniffs). Samples wait in the caller until [`Host::awake`].
    pub fn wake(&mut self, port: &mut Uart) {
        let Some(h) = self.sound else { return };
        if self.dozing.take().is_none() {
            return;
        }
        self.stay_active(port, h);
        if self.mode.0 == 2 {
            self.waking = Some(rt::ticks());
            self.unsniffed = self.unsniffed.saturating_add(1);
            self.command(port, EXIT_SNIFF, &h.to_le_bytes());
        }
    }

    /// Whether the link listens every slot, so a stream's packets go out
    /// as fast as they come. A wake not answered in 600 ms (a lost Mode
    /// Change) counts as awake: the sound goes out, slower, rather than
    /// never.
    #[must_use]
    pub fn awake(&self) -> bool {
        self.dozing.is_none()
            && (self.mode.0 != 2 || self.waking.is_none_or(|t| us_since(t) > 600_000))
    }

    /// The link read for its signal: the headset's, else the first.
    #[must_use]
    pub fn handle(&self) -> Option<u16> {
        self.sound
            .or_else(|| self.lines.iter().find_map(|l| l.handle))
    }

    /// Whether every line is taken.
    #[must_use]
    pub fn full(&self) -> bool {
        self.lines.iter().all(|l| l.handle.is_some())
    }

    /// `addr`'s link, if it is connected.
    #[must_use]
    pub fn handle_of(&self, addr: &Addr) -> Option<u16> {
        self.lines
            .iter()
            .find(|l| l.handle.is_some() && l.addr == *addr)
            .and_then(|l| l.handle)
    }

    /// Link `h` carries the sound: it dozes between sounds and is kept
    /// awake for them.
    pub fn set_sound(&mut self, h: u16) {
        if self.sound != Some(h) {
            (self.sound, self.mode) = (Some(h), (0, 0));
            (self.dozing, self.waking) = (None, None);
        }
    }

    /// The line this host's channel `cid` is on.
    fn line_of(cid: u16) -> usize {
        usize::from(cid >= BASES[1])
    }

    /// The device's end of this host's channel `ours`: its link and number.
    #[must_use]
    pub fn remote(&self, ours: u16) -> Option<(u16, u16)> {
        let l = &self.lines[Self::line_of(ours)];
        Some((l.handle?, l.l2cap.remote(ours)?.0))
    }

    /// Line `i` empty: its channels and half-read frame forgotten (until
    /// 2026-12-15 a link that dropped left its channels open for good, and
    /// the next connection found the table full).
    fn clear(&mut self, i: usize) {
        let l = &mut self.lines[i];
        l.handle = None;
        l.l2cap = Link::numbered(Transport::BuiltIn, BASES[i]);
        l.frames.clear();
    }

    /// Link `h` ended: its line empty, its waiting pieces' buffers (never
    /// reported by the radio) taken back.
    pub fn dropped(&mut self, h: u16) {
        let was = self.room.idle();
        let _ = self.room.gone(h);
        if !was && self.room.idle() {
            self.busy_us += us_since(self.busy_from);
        }
        if let Some(i) = self.lines.iter().position(|l| l.handle == Some(h)) {
            self.clear(i);
        }
        if self.sound == Some(h) {
            (self.sound, self.mode) = (None, (0, 0));
            (self.dozing, self.waking) = (None, None);
        }
    }

    /// Asks the device on link `h` for a channel to `psm`: this host's CID.
    pub fn open(&mut self, port: &mut Uart, h: u16, psm: u16) -> Result<u16, l2cap::Error> {
        let l = self
            .lines
            .iter_mut()
            .find(|l| l.handle == Some(h))
            .ok_or(l2cap::Error::NoChannel)?;
        let (cid, n) = l.l2cap.connect(psm, &mut self.out)?;
        let sig = self.out;
        self.send(port, h, l2cap::SIGNALLING, &sig[..n]);
        Ok(cid)
    }

    /// As [`Host::open`] on the one link of a test image.
    pub fn open_first(&mut self, port: &mut Uart, psm: u16) -> Result<u16, l2cap::Error> {
        let h = self.handle().ok_or(l2cap::Error::NoChannel)?;
        self.open(port, h, psm)
    }

    /// Closes this host's channel `cid`.
    pub fn close(&mut self, port: &mut Uart, cid: u16) {
        let l = &mut self.lines[Self::line_of(cid)];
        if let Some(h) = l.handle
            && let Ok(n) = l.l2cap.disconnect(cid, &mut self.out)
        {
            let sig = self.out;
            self.send(port, h, l2cap::SIGNALLING, &sig[..n]);
        }
    }

    /// Sends `payload` on the device's channel `cid` of this host's
    /// channel `ours` (nothing if it isn't open).
    pub fn send_on(&mut self, port: &mut Uart, ours: u16, payload: &[u8]) {
        if let Some((h, remote)) = self.remote(ours) {
            self.send(port, h, remote, payload);
        }
    }

    /// Sends one L2CAP frame on link `handle` (to the device's `cid`), in as
    /// many ACL packets as the radio's size needs, each waiting up to a
    /// second for a free buffer. Packets read while waiting count their
    /// freed buffers and echo answers; anything else in them is lost, so
    /// callers keep their sends inside the radio's buffers.
    pub fn send(&mut self, port: &mut Uart, handle: u16, cid: u16, payload: &[u8]) {
        let mut k = 0;
        // a frame that can't be cut (too long for L2CAP's length, or a
        // piece past this host's room) is counted, never dropped quietly
        if acl::piece(handle, cid, payload, self.acl_max, 0, &mut self.acl).is_none() {
            self.unsent = self.unsent.saturating_add(1);
            return;
        }
        while let Some(n) = acl::piece(handle, cid, payload, self.acl_max, k, &mut self.acl) {
            let t0 = rt::ticks();
            while self.room.free() <= self.reserve && us_since(t0) < 1_000_000 {
                if let Ok(Some(m)) = port.framed(&mut self.pkt, 10) {
                    if self.landed(m) == 0 {
                        // anything else is kept for `poll`, in order
                        self.hold(m);
                    }
                }
            }
            let waited = us_since(t0);
            self.wait_us += waited;
            self.wait_max_us = self.wait_max_us.max(waited as u32);
            if self.room.free() == 0 {
                // a second and still no buffer: dropped, never sent past
                // the radio's room (HCI's flow control, Core 4.1.1): an
                // overrun piece is lost in the radio and its buffer was
                // counted out for good (os-0043: 1 of 6 free for minutes,
                // the music at bitpool 2, the game handed 0)
                self.overran = self.overran.saturating_add(1);
                self.unsent = self.unsent.saturating_add(1);
                return;
            }
            let t1 = rt::ticks();
            let _ = port.send(&self.acl[..n]);
            self.line_us += us_since(t1);
            self.flew(handle, n.saturating_sub(5));
            k += 1;
        }
    }

    /// R945: an authentication the radio left unanswered asked again, or
    /// the half-made link let go (its end comes as a Disconnection), at
    /// `now` (ms, the clock: [`Host::poll`]'s `ms` is how long it waits).
    pub fn stalled(&mut self, port: &mut Uart, now: u32) {
        if let Ok(m) = self.links.stalled(now, &mut self.out, &mut |_| {})
            && m > 0
        {
            let _ = port.send(&self.out[..m]);
            self.auth_again = self.auth_again.wrapping_add(1);
        }
    }

    /// Reads one packet (waiting up to `ms`): events to the links (their
    /// answers sent), signalling to L2CAP once the link is secure, any
    /// other whole frame into `frame` for the caller. `None` when nothing
    /// came.
    #[inline(never)]
    pub fn poll(&mut self, port: &mut Uart, ms: u32, frame: &mut [u8; FRAME]) -> Option<Polled> {
        self.check_stall(port);
        let n = match self.unhold() {
            Some(n) => n,
            None => match port.framed(&mut self.pkt, ms) {
                Ok(Some(n)) => n,
                _ => return None,
            },
        };
        let mut got = Polled::default();
        self.last = 0;
        match self.pkt[0] {
            h4::EVENT => {
                self.last = n;
                self.events_in = self.events_in.wrapping_add(1);
                if let [
                    _,
                    code @ (0x03 | 0x04 | 0x05 | 0x06 | 0x08 | 0x0f | 0x12 | 0x16 | 0x17 | 0x18),
                    _,
                    d @ ..,
                ] = &self.pkt[..n]
                    && (*code != 0x0f
                        || d.first().is_some_and(|s| *s != 0)
                        || d.get(2..4) == Some(&[0x11, 0x04]))
                {
                    let first = if *code == 0x04 { d.get(9) } else { d.first() };
                    self.link_log[self.link_n as usize % 8] =
                        u16::from(*code) << 8 | u16::from(first.copied().unwrap_or(0));
                    self.link_n = self.link_n.wrapping_add(1);
                }
                got.completed = self.landed(n);
                let mut k = 0;
                let pkt = self.pkt;
                let notes = &mut got.notes;
                let m = self
                    .links
                    .event(&pkt[..n], &mut self.bonds, &mut self.out, &mut |note| {
                        if let Some(s) = notes.get_mut(k) {
                            *s = Some(note);
                            k += 1;
                        }
                    })
                    .unwrap_or(0);
                if m > 0 {
                    let _ = port.send(&self.out[..m]);
                }
                for note in got.notes.iter().flatten() {
                    match *note {
                        Note::Connected(h, a) => {
                            let free = self.lines.iter().position(|l| l.handle.is_none());
                            if let Some(i) = free {
                                self.clear(i);
                                (self.lines[i].handle, self.lines[i].addr) = (Some(h), a);
                            } else {
                                // a third link: no room, let go
                                self.end_link(port, h);
                            }
                        }
                        // R945: the link's sound settings once it is secure,
                        // not as it is made. QoS Setup (R885, f2cb7cd2,
                        // 2026-12-19 21:09) asks the device over the air,
                        // and the BRF6150, one command at a time, held the
                        // authentication behind it: no bonded device came
                        // back at start-up from today-0182 on (the A50 had
                        // in every run to today-0180), pairing unharmed.
                        Note::Secure(h, _) => self.stay_active(port, h),
                        Note::Gone(h, _) => self.dropped(h),
                        _ => {}
                    }
                }
                // R885: the QoS Setup's answer, kept for the log
                if let [
                    0x04,
                    0x0D,
                    _,
                    status,
                    _,
                    _,
                    _,
                    svc,
                    t0,
                    t1,
                    t2,
                    t3,
                    _,
                    _,
                    _,
                    _,
                    l0,
                    l1,
                    l2,
                    l3,
                    ..,
                ] = self.pkt[..n]
                {
                    self.qos = Some((
                        status,
                        svc,
                        u32::from_le_bytes([t0, t1, t2, t3]),
                        u32::from_le_bytes([l0, l1, l2, l3]),
                    ));
                }
                // R937: the link's packet types, slots and role, for the log
                match self.pkt[..n] {
                    [0x04, 0x1D, _, status, h0, h1, t0, t1, ..] => {
                        self.air.0 = Some((
                            status,
                            u16::from_le_bytes([h0, h1]) & 0x0FFF,
                            u16::from_le_bytes([t0, t1]),
                        ));
                    }
                    // Read AFH Channel Map's answer: the 79 channels' bits
                    [
                        0x04,
                        0x0E,
                        _,
                        _,
                        0x06,
                        0x14,
                        status,
                        _,
                        _,
                        mode,
                        ref bits @ ..,
                    ] if bits.len() >= 10 => {
                        let used = bits[..10].iter().map(|b| b.count_ones()).sum::<u32>();
                        let mut m = [0u8; 10];
                        m.copy_from_slice(&bits[..10]);
                        self.map = Some((status, mode, used as u8, m));
                    }
                    [0x04, 0x1B, _, h0, h1, slots, ..] => {
                        self.air.1 = Some((u16::from_le_bytes([h0, h1]) & 0x0FFF, slots));
                    }
                    [0x04, 0x12, _, status, _, _, _, _, _, _, role, ..] => {
                        self.air.2 = Some((status, role));
                    }
                    _ => {}
                }
                // the link's mode (R743): sniff on our link is left at once
                if let Some((h, mode, interval)) = mode_change(&self.pkt[..n]) {
                    let sound = self.sound == Some(h);
                    self.modes = self.modes.saturating_add(1);
                    if sound {
                        self.mode = (mode, interval);
                        if mode != 2 {
                            self.waking = None;
                        }
                    }
                    // sniff we asked for while silent is kept (R745)
                    if mode == 2 && !(sound && self.dozing.is_some()) {
                        self.unsniffed = self.unsniffed.saturating_add(1);
                        self.command(port, EXIT_SNIFF, &h.to_le_bytes());
                    }
                }
            }
            h4::SCO => {
                self.last = n;
                got.voice = true;
            }
            h4::ACL => {
                let pkt = self.pkt;
                self.acl_in.0 = self.acl_in.0.wrapping_add(1);
                let Ok(a) = acl::read(&pkt[..n]) else {
                    self.acl_in.1 += 1;
                    return Some(got);
                };
                let Some(line) = self.lines.iter_mut().find(|l| l.handle == Some(a.handle)) else {
                    self.acl_in.1 += 1;
                    return Some(got);
                };
                got.link = Some(a.handle);
                self.pieces[self.acl_in.0 as usize % 8] =
                    (a.data.len() as u16 & 0x7FFF) | u16::from(a.first) << 15;
                line.parts = if a.first {
                    1
                } else {
                    line.parts.saturating_add(1)
                };
                let (cid, payload) = match line.frames.push(&a) {
                    Ok(Some(f)) => {
                        self.frame_parts = line.parts;
                        self.frames_in.1[self.frames_in.0 as usize % 8] = f.0;
                        self.frames_in.0 = self.frames_in.0.wrapping_add(1);
                        f
                    }
                    Ok(None) => return Some(got),
                    Err(_) => {
                        self.acl_in.1 += 1;
                        return Some(got);
                    }
                };
                let len = payload.len().min(FRAME);
                frame[..len].copy_from_slice(&payload[..len]);
                if cid != l2cap::SIGNALLING {
                    got.data = Some((cid, len));
                    return Some(got);
                }
                // no channel before the link is secure
                if !self.links.secure(a.handle) {
                    return Some(got);
                }
                count_echoes(
                    &mut self.echo_back,
                    &mut self.echo_bytes,
                    &mut self.echo_refused,
                    &frame[..len],
                );
                let mut k = 0;
                let chans = &mut got.channels;
                let m = line
                    .l2cap
                    .signal(&frame[..len], &mut self.out, &mut |note| {
                        if let Some(s) = chans.get_mut(k) {
                            *s = Some(note);
                            k += 1;
                        }
                    })
                    .unwrap_or(0);
                if m > 0 {
                    let sig = self.out;
                    self.send(port, a.handle, l2cap::SIGNALLING, &sig[..m]);
                }
            }
            _ => {}
        }
        Some(got)
    }

    /// A piece of `bytes` handed to the radio on `handle`.
    fn flew(&mut self, handle: u16, bytes: usize) {
        if self.room.idle() {
            self.busy_from = rt::ticks();
            self.landed_at = self.busy_from;
        }
        self.room.sent(handle, bytes);
    }

    /// The time the radio has had pieces to send, to now (µs).
    #[must_use]
    pub fn busy_us(&self) -> u64 {
        self.busy_us
            + if !self.room.idle() {
                us_since(self.busy_from)
            } else {
                0
            }
    }

    /// A link with pieces out and no report for [`STALL_US`]: first told to
    /// flush them (HCI_Flush, Core 7.3.4: the radio really frees its
    /// buffers and reports them sent); if [`STALL_US`] more pass with still
    /// no report, the count is put right by hand. The link never flushes
    /// music by itself ([`FLUSH_SLOTS`]), so this is the one net for a
    /// piece stuck for good or a report that was lost: os-0043 held 5 of
    /// the radio's 6 buffers for over 200 s with the link up, the music's
    /// sends refused the whole time. Linux ends the link after 45 s of
    /// this (`hci_link_tx_to`); ours keeps the link and the music, logged.
    pub fn check_stall(&mut self, port: &mut Uart) {
        if self.room.idle() || us_since(self.landed_at) < STALL_US {
            self.flush_asked &= !self.room.idle();
            return;
        }
        if !self.flush_asked
            && let Some(h) = self.sound
        {
            self.flush_asked = true;
            self.flushes = self.flushes.saturating_add(1);
            self.command(port, rp_bt::conn::link::HCI_FLUSH, &h.to_le_bytes());
            self.landed_at = rt::ticks();
            return;
        }
        self.flush_asked = false;
        let back = self.room.reclaim();
        if !self.room.idle() || back == 0 {
            return;
        }
        self.busy_us += us_since(self.busy_from);
        self.reclaimed = self.reclaimed.saturating_add(u32::from(back));
        self.landed_at = rt::ticks();
    }

    /// The first `m` bytes of `pkt`, if they report pieces sent: their
    /// buffers free and their bytes delivered; how many pieces.
    fn landed(&mut self, m: usize) -> u16 {
        let was = self.room.idle();
        let mut n = 0u16;
        for (handle, count) in rp_bt::room::completed(&self.pkt[..m]) {
            self.delivered += self.room.done(handle, count);
            n = n.saturating_add(count);
        }
        if n > 0 {
            // R937: the report's size and its gap since the last, while
            // pieces waited (an idle radio's gaps are the sender's)
            if !was && self.report_at != 0 {
                let gap = u32::try_from(us_since(self.report_at)).unwrap_or(u32::MAX);
                self.report_gap_us = self.report_gap_us.max(gap);
            }
            self.report_at = rt::ticks() | 1;
            self.per_report[usize::from(n.min(3) - 1)] += 1;
            self.landed_at = rt::ticks();
            self.flush_asked = false;
            self.reports = self.reports.saturating_add(1);
            self.freed = self.freed.saturating_add(u32::from(n));
            if !was && self.room.idle() {
                self.busy_us += us_since(self.busy_from);
            }
        }
        n
    }

    /// The first `m` bytes of `pkt` kept for `poll`, or counted lost.
    fn hold(&mut self, m: usize) {
        let at = self.held_len;
        match (u16::try_from(m), self.held.get_mut(at..at + 2 + m)) {
            (Ok(len), Some(to)) => {
                to[..2].copy_from_slice(&len.to_le_bytes());
                to[2..].copy_from_slice(&self.pkt[..m]);
                self.held_len = at + 2 + m;
            }
            _ => self.held_lost = self.held_lost.saturating_add(1),
        }
    }

    /// Whether packets read while sending wait for [`Self::poll`].
    #[must_use]
    pub const fn has_held(&self) -> bool {
        self.held_len >= 2
    }

    /// The oldest kept packet into `pkt`: its length, or `None`.
    fn unhold(&mut self) -> Option<usize> {
        if self.held_len < 2 {
            return None;
        }
        let m = usize::from(u16::from_le_bytes([self.held[0], self.held[1]]));
        let end = (2 + m).min(self.held_len);
        let n = (end - 2).min(self.pkt.len());
        self.pkt[..n].copy_from_slice(&self.held[2..2 + n]);
        self.held.copy_within(end..self.held_len, 0);
        self.held_len -= end;
        Some(n)
    }

    /// Ends link `h` (HCI Disconnect, the user's reason); its
    /// [`Note::Gone`] follows.
    pub fn end_link(&mut self, port: &mut Uart, h: u16) {
        let [lo, hi] = h.to_le_bytes();
        self.command(port, conn::op::DISCONNECT, &[lo, hi, USER_ENDED]);
    }

    /// Ends every link.
    pub fn disconnect(&mut self, out: &mut dyn Write, port: &mut Uart) {
        for i in 0..LINES {
            if let Some(h) = self.lines[i].handle {
                self.end_link(port, h);
                self.dropped(h);
                let _ = writeln!(out, "  the link closed");
            }
        }
    }

    /// The page to `addr` under way stopped (its [`Note::Refused`] follows).
    pub fn stop_page(&mut self, port: &mut Uart, addr: &Addr) {
        self.command(port, CREATE_CONNECTION_CANCEL, addr);
    }

    /// An echo request of `n` bytes (at most [`FRAME`] less its header)
    /// sent on signalling with `id`.
    pub fn echo(&mut self, port: &mut Uart, id: u8, n: usize, buf: &mut [u8; FRAME]) {
        let n = n.min(FRAME - 4);
        buf[0] = l2cap::code::ECHO_REQ;
        buf[1] = id;
        buf[2..4].copy_from_slice(&(n as u16).to_le_bytes());
        for (i, x) in buf[4..4 + n].iter_mut().enumerate() {
            *x = i as u8;
        }
        if let Some(h) = self.handle() {
            self.send(port, h, l2cap::SIGNALLING, &buf[..4 + n]);
        }
    }
}

/// Echo answers and refusals in a signalling frame, counted.
fn count_echoes(back: &mut u32, bytes: &mut u64, refused: &mut u32, mut p: &[u8]) {
    while let [code, _, lo, hi, rest @ ..] = p {
        let len = usize::from(u16::from_le_bytes([*lo, *hi]));
        match *code {
            l2cap::code::ECHO_RSP => {
                *back += 1;
                *bytes += len as u64;
            }
            l2cap::code::REJECT => *refused += 1,
            _ => {}
        }
        p = rest.get(len..).unwrap_or(&[]);
    }
}

/// The stream measurement (ADR-0033 P-S4's question before a headset):
/// L2CAP echoes sent back to back for `ms`, at most `in_flight`
/// unanswered, at the largest of `sizes` the device answers; reported
/// against `need_kbps`. `frame` is the caller's frame buffer.
#[inline(never)]
pub fn stream(
    out: &mut dyn Write,
    port: &mut Uart,
    h: &mut Host,
    (ms, in_flight, sizes, need_kbps): (u64, u32, &[usize], u64),
    frame: &mut [u8; FRAME],
    req: &mut [u8; FRAME],
) {
    let mut id = 0x80u8;
    let next = |id: &mut u8| {
        *id = id.wrapping_add(1).max(0x80);
        *id
    };
    let mut size = 0;
    for &n in sizes {
        let (back, refused) = (h.echo_back, h.echo_refused);
        let i = next(&mut id);
        h.echo(port, i, n, req);
        let t0 = rt::ticks();
        while h.echo_back == back && h.echo_refused == refused && us_since(t0) < 1_000_000 {
            let _ = h.poll(port, 20, frame);
        }
        if h.echo_back > back {
            size = n;
            break;
        }
        let _ = writeln!(
            out,
            "  a {n}-byte echo {}",
            if h.echo_refused > refused {
                "refused"
            } else {
                "not answered"
            }
        );
    }
    if size == 0 {
        let _ = writeln!(out, "  no echo answered: not measured");
        return;
    }
    let (back0, bytes0) = (h.echo_back, h.echo_bytes);
    let mut sent = 0u32;
    let t0 = rt::ticks();
    while us_since(t0) / 1000 < ms && h.handle().is_some() {
        if sent - (h.echo_back - back0) < in_flight {
            let i = next(&mut id);
            h.echo(port, i, size, req);
            sent += 1;
        }
        let _ = h.poll(port, 2, frame);
    }
    let us = us_since(t0).max(1);
    let back = h.echo_back - back0;
    let out_kbps = u64::from(sent) * size as u64 * 8 * 1000 / us;
    let back_kbps = (h.echo_bytes - bytes0) * 8 * 1000 / us;
    let _ = writeln!(
        out,
        "  {size}-byte echoes: {sent} sent, {back} answered in {} ms: {out_kbps} kbps out, {back_kbps} kbps back",
        us / 1000
    );
    let _ = writeln!(
        out,
        "  headphones need about {need_kbps} kbps out: {} (the answers share the line, so a stream alone gets more)",
        if out_kbps >= need_kbps {
            "enough"
        } else {
            "short of it"
        }
    );
}
