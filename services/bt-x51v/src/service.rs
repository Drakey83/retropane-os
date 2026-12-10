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

use rp_bt::allow::psm;
use rp_bt::bonds::Kind;
use rp_bt::conn::Note;
use rp_bt::{Addr, hidp, l2cap};
use rp_hid::Layout;
use rp_hid::keymap::{Action, Keys};

use crate::host::{FRAME, Host};
use crate::{Uart, ask_with};

/// HCI_Write_Scan_Enable.
const WRITE_SCAN_ENABLE: u16 = 0x0C1A;
/// Page scan only: connectable, never discoverable.
const PAGE_SCAN: u8 = 0x02;

/// A stick's travel from centre (of 0-255) that counts as a direction.
const STICK: i32 = 64;
/// A held direction repeats after this long, then this often (ms).
const STICK_FIRST: u32 = 400;
const STICK_EVERY: u32 = 150;

/// The controller's buttons as the OS's (Claude's call, the owner's
/// delegation 2026-11-30, his PS4 controller's order, which most
/// DirectInput controllers share: 1 Square, 2 Cross, 3 Circle, 4
/// Triangle, 9 Share, 10 Options, 13 PS): Cross is Enter, Circle Back,
/// Options Start, PS the program switcher.
const BUTTONS: [(u32, Action); 4] = [
    (1 << 1, Action::Enter),
    (1 << 2, Action::Back),
    (1 << 9, Action::Start),
    (1 << 12, Action::SwitchApps),
];

/// What the service reports for the OS's log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A bonded device connected and its link is secure.
    Connected(Addr, Kind),
    /// Its link closed.
    Gone(Addr),
    /// A connection refused (not bonded, or no room): its reason.
    Refused(Addr, u8),
    /// A report passed over (malformed for its layout).
    BadReport,
}

/// The device on the link.
struct Dev {
    addr: Addr,
    kind: Kind,
    layout: Layout,
    keys: Keys,
    control: Option<u16>,
    interrupt: Option<u16>,
    /// The controller's buttons and stick direction held, and when the
    /// direction next repeats.
    buttons: u32,
    dir: Option<(Action, u32)>,
}

/// The service: the host, its frame and the device on the link.
pub struct Service {
    /// The host (its bonds loaded by the caller from the card).
    pub host: Host,
    frame: [u8; FRAME],
    dev: Option<Dev>,
    /// Reports read.
    pub reports: u32,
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
            reports: 0,
        }
    }

    /// The radio, set up by `bring_up_on`, made connectable to its bonds
    /// (page scan only). `false` once the reason is on `out`.
    pub fn start(&mut self, out: &mut dyn core::fmt::Write, port: &mut Uart) -> bool {
        if !self.host.start(out, port) {
            return false;
        }
        let mut buf = [0u8; 16];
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
    /// to `act`, what happened to `note`. Also repeats a held stick.
    pub fn poll(
        &mut self,
        port: &mut Uart,
        now: u32,
        act: &mut dyn FnMut(Action),
        note: &mut dyn FnMut(Event),
    ) {
        self.repeat(now, act);
        let Some(got) = self.host.poll(port, 0, &mut self.frame) else {
            return;
        };
        for n in got.notes.into_iter().flatten() {
            match n {
                Note::Secure(_, a) => {
                    let kind = self.host.bonds.get(&a).map_or(Kind::Keyboard, |b| b.kind);
                    let layout = self.layout(&a, kind);
                    self.dev = Some(Dev {
                        addr: a,
                        kind,
                        layout,
                        keys: Keys::new(),
                        control: None,
                        interrupt: None,
                        buttons: 0,
                        dir: None,
                    });
                    note(Event::Connected(a, kind));
                }
                Note::Gone(..) => {
                    if let Some(d) = self.dev.take() {
                        note(Event::Gone(d.addr));
                    }
                }
                Note::Refused(a, why) => note(Event::Refused(a, why)),
                _ => {}
            }
        }
        for c in got.channels.into_iter().flatten() {
            self.on_channel(port, c);
        }
        if let Some((cid, len)) = got.data {
            self.on_data(cid, len, now, act, note);
        }
    }

    /// Its layout: the bond's descriptor (a controller), else the boot
    /// protocol by kind.
    fn layout(&self, a: &Addr, kind: Kind) -> Layout {
        if let Some(l) = self
            .host
            .bonds
            .get(a)
            .filter(|b| !b.descriptor().is_empty())
            .and_then(|b| Layout::parse(b.descriptor()).ok())
        {
            return l;
        }
        match kind {
            Kind::Mouse => Layout::boot_mouse(),
            _ => Layout::boot_keyboard(),
        }
    }

    fn on_channel(&mut self, port: &mut Uart, c: l2cap::Note) {
        let Some(d) = self.dev.as_mut() else { return };
        match c {
            l2cap::Note::Opened { cid, psm, .. } if psm == psm::HID_CONTROL => {
                d.control = Some(cid);
                // a keyboard or mouse with no descriptor kept speaks the
                // boot protocol, which every one must
                if d.kind != Kind::Controller {
                    self.host.send_on(port, cid, &[hidp::set_protocol(true)]);
                }
            }
            l2cap::Note::Opened { cid, psm, .. } if psm == psm::HID_INTERRUPT => {
                d.interrupt = Some(cid);
            }
            l2cap::Note::Closed { cid } => {
                if d.control == Some(cid) {
                    d.control = None;
                }
                if d.interrupt == Some(cid) {
                    d.interrupt = None;
                }
            }
            _ => {}
        }
    }

    fn on_data(
        &mut self,
        cid: u16,
        len: usize,
        now: u32,
        act: &mut dyn FnMut(Action),
        note: &mut dyn FnMut(Event),
    ) {
        let Some(d) = self.dev.as_mut() else { return };
        if d.interrupt != Some(cid) {
            if d.control == Some(cid) && hidp::control(&self.frame[..len]) == hidp::Msg::Unplug {
                // the device ended its bond: forgotten (the caller saves)
                let a = d.addr;
                self.host.bonds.remove(&a);
            }
            return;
        }
        let hidp::Msg::Report(r) = hidp::interrupt(&self.frame[..len]) else {
            return;
        };
        let st = match rp_hid::read(&d.layout, r) {
            Ok(s) => s,
            Err(rp_hid::Skip::Rollover) => return,
            Err(rp_hid::Skip::Malformed) => {
                note(Event::BadReport);
                return;
            }
        };
        self.reports += 1;
        if d.kind == Kind::Controller {
            pad(d, &st, now, act);
        } else {
            d.keys.report(&st, now, act);
        }
    }

    /// Held keys and a held stick repeat.
    fn repeat(&mut self, now: u32, act: &mut dyn FnMut(Action)) {
        let Some(d) = self.dev.as_mut() else { return };
        if d.kind != Kind::Controller {
            d.keys.tick(now, act);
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
    match (dir, d.dir) {
        (None, _) => d.dir = None,
        (Some(a), Some((b, _))) if a == b => {}
        (Some(a), _) => {
            act(a);
            d.dir = Some((a, now.wrapping_add(STICK_FIRST)));
        }
    }
    let pressed = st.buttons & !d.buttons;
    for (bit, a) in BUTTONS {
        if pressed & bit != 0 {
            act(a);
        }
    }
    d.buttons = st.buttons;
}
