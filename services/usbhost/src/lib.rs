//! USB keyboards, mice, controllers and hubs (ADR-0033 R4), from a bare
//! port to the shell's actions ([`rp_hid::keymap::Action`]), over the
//! PXA27x's host controller ([`rp_drv_pxa_uhc`]).
//!
//! One state machine, polled: [`Host::poll`] does what can be done now and
//! returns. One request is on the wire at a time and one device joins at a
//! time, so two devices are never at address 0 together.
//!
//! Rule 0. Windows and Linux bring a device up in threads that sleep, read
//! its name strings, ask for reports it hasn't got, and then carry long
//! lists of devices that break on it. Here a device is asked only for what
//! is used: its descriptors, its configuration, its report layout. A first
//! try is the shortest one; a second is Windows' own order (a 64-byte first
//! read, a second reset), which is what cheap devices were tested on; a
//! third is that with long pauses. And because the X51v's port reads
//! "connected" whatever is on it (its own hard-wired pull-up), being there
//! is proven by answers and being gone by silence, not by the port's word.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod desc;
pub mod nav;

use desc::{Config, FACES as INTERFACES, HUB, Interface};
use nav::Nav;
use rp_devdb::Pad;
use rp_devdb::usb::{Usb, flag};
use rp_drv_pxa_uhc::{CONTROL_DATA, Endpoint, Fault, Memory, PACKET, PIPES, Target, Uhc};
use rp_hal_api::RegisterBus;
use rp_hid::keymap::{Action, KeyMap, Keys};
use rp_hid::lights::Lights;
use rp_hid::{Axes, Layout, State, page};

/// Devices at once, hubs included: one for each of the controller's pipes.
pub const DEVICES: usize = PIPES;
/// HID interfaces at once.
pub const FACES: usize = 6;

/// What came to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A key, a button or the mouse.
    Action(Action),
    /// A device is ready.
    Joined {
        /// Its vendor and product.
        ids: (u16, u16),
        /// What it is.
        kind: Kind,
    },
    /// A ready device is gone; what it held is let go of.
    Left {
        /// Its vendor and product.
        ids: (u16, u16),
    },
    /// Something answered, and nothing here can use it.
    Unusable {
        /// Its vendor and product, when it said them.
        ids: Option<(u16, u16)>,
    },
    /// The controller failed: [`Host::start`] it again.
    Failed,
}

/// What a device is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Keys, a mouse, or both.
    Input,
    /// A game controller.
    Controller,
    /// A hub.
    Hub,
}

/// The device database, as the host asks it (once for each device).
pub trait Book {
    /// What this device needs, if it's listed.
    fn device(&mut self, _vendor: u16, _product: u16) -> Option<Usb> {
        None
    }
    /// This controller's buttons and axes, if it's listed.
    fn pad(&mut self, _vendor: u16, _product: u16) -> Option<Pad> {
        None
    }
    /// What this country's keyboards type (0: the keyboard didn't say).
    fn keys(&mut self, _country: u8) -> Option<KeyMap> {
        None
    }
}

/// No database: every device as it says, US keys.
impl Book for () {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Root,
    Hub { hub: u8, port: u8 },
}

/// An interrupt endpoint and its troubles.
#[derive(Clone, Copy, Debug)]
struct Line {
    pipe: u8,
    endpoint: u8,
    /// Faults since the last report.
    faults: u8,
    /// It refused: its halt is to be cleared.
    halt: bool,
}

#[derive(Clone, Copy, Debug)]
struct Hub {
    line: Line,
    ports: u8,
    /// Ports to look at, ports with something to join, ports to switch
    /// off, ports whose device was given up (bit 0 port 1).
    check: u8,
    ready: u8,
    off: u8,
    failed: u8,
}

#[derive(Clone, Copy, Debug)]
struct Dev {
    place: Place,
    low_speed: bool,
    packet: u8,
    ids: (u16, u16),
    /// Told as joined.
    ready: bool,
    hub: Option<Hub>,
    /// When it is next asked whether it's there (a device with no pipe).
    beat_ms: u32,
}

#[derive(Debug)]
struct Face {
    dev: u8,
    interface: u8,
    line: Line,
    last: State,
    keys: Keys,
    map: Option<KeyMap>,
    lights: Option<Lights>,
    /// Its lights are to be sent.
    dark: bool,
    pad: Option<(Pad, Axes)>,
    nav: Nav,
}

/// A request on the wire, for whom its answer is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    Join,
    Status,
    Clear,
    Off,
    Halt { hub: bool, index: u8 },
    Lights,
    Beat(u8),
}

/// A hub's port being looked at.
#[derive(Clone, Copy, Debug)]
struct Check {
    hub: u8,
    port: u8,
    /// Its status and changes, once read.
    seen: Option<(u16, u16)>,
    /// Changes left to clear.
    left: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Reset,
    Resetting,
    /// The hub's port is reset; this change is to be cleared.
    ResetSeen,
    First,
    Address,
    Device,
    Head,
    Config,
    Choose,
    HubInfo,
    HubPower(u8),
    HubOpen,
    Report,
    Protocol,
    Idle,
    Open,
}

/// The device on its way in.
#[derive(Clone, Copy, Debug)]
struct Join {
    place: Place,
    step: Step,
    /// The step waits until then.
    due_ms: u32,
    tries: u8,
    /// It answered something.
    heard: bool,
    /// The second reset is behind it.
    again: bool,
    /// Looks at its hub's port since the reset.
    looks: u8,
    low_speed: bool,
    packet: u8,
    address: u8,
    ids: Option<(u16, u16)>,
    book: Usb,
    config: Config,
    total: u16,
    /// The interface being set up, and whether its layout is read (into
    /// the free face's).
    face: usize,
    layout: bool,
    lights: Option<Lights>,
    /// Hub: its ports, and its power's settling time, ms.
    ports: u8,
    settle_ms: u32,
    /// A face opened: it is of use.
    kind: Option<Kind>,
}

/// Tries at a device before it's given up.
const TRIES: u8 = 3;
/// A connector's contacts settle (USB 2.0, 7.1.7.3).
const DEBOUNCE_MS: u32 = 100;
/// After a reset, before the first request.
const RECOVER_MS: u32 = 10;
/// The long pauses of a third try or a listed slow device.
const SLOW_MS: u32 = 100;
/// The port asked again when nothing answered on it.
const LOOK_AGAIN_MS: u32 = 1_000;
/// And when what answered couldn't be used: it may be a slow starter.
const GIVEN_UP_MS: u32 = 10_000;
/// A request's time.
const ASK_MS: u32 = 1_000;
/// Faults in a row before a device counts as gone.
const FAULTS: u8 = 3;

fn due(now: u32, at: u32) -> bool {
    now.wrapping_sub(at) as i32 >= 0
}

/// The host: the controller, and everything on it.
pub struct Host<B, M> {
    hc: Uhc<B, M>,
    devs: [Option<Dev>; DEVICES],
    faces: [Option<Face>; FACES],
    /// Each face's report layout, beside it: 1.5 KB each, read in place
    /// and never copied.
    layouts: [Layout; FACES],
    join: Option<Join>,
    check: Option<Check>,
    asked: Option<Asked>,
    root_ms: u32,
    failed: bool,
    buf: [u8; CONTROL_DATA],
}

impl<B: RegisterBus, M: Memory> Host<B, M> {
    /// A host on `hc`, not started.
    pub fn new(hc: Uhc<B, M>) -> Self {
        Self {
            hc,
            devs: [None; DEVICES],
            faces: [const { None }; FACES],
            layouts: [const { Layout::empty() }; FACES],
            join: None,
            check: None,
            asked: None,
            root_ms: 0,
            failed: true,
            buf: [0; CONTROL_DATA],
        }
    }

    /// [`Self::new`] made straight into `slot` (14 KB: never on the OS's
    /// stack).
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>, hc: Uhc<B, M>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Host {
            hc: hc,
            devs: @each None,
            faces: @each None,
            layouts: @each Layout::empty(),
            join: None,
            check: None,
            asked: None,
            root_ms: 0,
            failed: true,
            buf: @each 0,
        })
    }

    /// Starts the controller, or starts it again after [`Event::Failed`];
    /// false when it doesn't come up.
    pub fn start(&mut self, now_ms: u32, delay_us: &mut dyn FnMut(u32)) -> bool {
        self.failed = !self.hc.start(delay_us);
        self.root_ms = now_ms.wrapping_add(DEBOUNCE_MS);
        !self.failed
    }

    /// Stops it: everything held is let go of, every device is gone, and
    /// the controller writes no memory.
    pub fn stop(&mut self, delay_us: &mut dyn FnMut(u32), out: &mut dyn FnMut(Event)) {
        self.hc.stop(delay_us);
        self.drop_all(out);
        self.failed = true;
    }

    /// The controller, for its interrupts.
    pub fn controller(&mut self) -> &mut Uhc<B, M> {
        &mut self.hc
    }

    /// Devices ready now.
    #[must_use]
    pub fn devices(&self) -> usize {
        self.devs.iter().flatten().filter(|d| d.ready).count()
    }

    /// When [`Self::poll`] is next worth calling, ms from now, when no
    /// interrupt comes first: soon while something is under way.
    #[must_use]
    pub fn quiet_ms(&self) -> u32 {
        if self.asked.is_some() || self.join.is_some() || self.check.is_some() {
            1
        } else if self.faces.iter().any(Option::is_some) {
            // a report interrupts; only a held key's repeats don't
            rp_hid::keymap::REPEAT_EVERY
        } else {
            100
        }
    }

    /// Everything that can be done now, at `now_ms`; what came of it goes
    /// to `out`.
    pub fn poll(&mut self, now_ms: u32, book: &mut dyn Book, out: &mut dyn FnMut(Event)) {
        if self.failed {
            return;
        }
        if !self.hc.healthy() {
            self.failed = true;
            self.drop_all(out);
            out(Event::Failed);
            return;
        }
        self.hc.poll();
        self.reports(now_ms, out);
        for f in self.faces.iter_mut().flatten() {
            let mut act = |a| out(Event::Action(a));
            f.keys.tick(now_ms, &mut act);
            f.nav.tick(now_ms, &mut act);
        }
        self.root(now_ms, out);
        if let Some(r) = self.hc.control_done(now_ms)
            && let Some(a) = self.asked.take()
        {
            self.answered(a, r, now_ms, book, out);
        }
        if self.asked.is_none() && self.hc.control_free() {
            self.next(now_ms, book, out);
        }
    }

    // ------------------------------------------------------------- leaving

    fn drop_all(&mut self, out: &mut dyn FnMut(Event)) {
        for i in 0..DEVICES {
            self.gone(i, out);
        }
        self.join = None;
        self.check = None;
        self.asked = None;
    }

    /// Device `i` is no more: what it held let go of, what hung on it gone
    /// with it.
    fn gone(&mut self, i: usize, out: &mut dyn FnMut(Event)) {
        let Some(d) = self.devs[i].take() else {
            return;
        };
        let on_it = |p: Place| matches!(p, Place::Hub { hub, .. } if usize::from(hub) == i);
        if let Some(h) = d.hub {
            self.hc.close(h.line.pipe);
            // (a hub is at most 5 deep: USB's own limit is 7 tiers, and
            // there are 8 devices)
            for k in 0..DEVICES {
                if self.devs[k].is_some_and(|k| on_it(k.place)) {
                    self.gone(k, out);
                }
            }
            if self.join.is_some_and(|j| on_it(j.place)) {
                self.join = None;
            }
            if self.check.is_some_and(|c| usize::from(c.hub) == i) {
                self.check = None;
            }
        }
        for f in &mut self.faces {
            if f.as_ref().is_some_and(|f| usize::from(f.dev) == i)
                && let Some(mut f) = f.take()
            {
                self.hc.close(f.line.pipe);
                // no key is pressed by letting go of others: only a
                // mouse's buttons are said (and a lone Windows key,
                // which was not let go of by anyone)
                f.keys.report(&State::default(), 0, &mut |a| {
                    if matches!(a, Action::Pointer { .. }) {
                        out(Event::Action(a));
                    }
                });
            }
        }
        if let Place::Hub { hub, port } = d.place
            && let Some(h) = self.hub(hub)
        {
            // it may still be there at its address, silent only to us
            h.off |= 1 << (port - 1);
        }
        if d.ready {
            out(Event::Left { ids: d.ids });
        }
    }

    /// Device `i` stopped working for `why`: gone, and its place looked at
    /// again: at once after silence (it was unplugged), only after a new
    /// plug or a long wait when it is there and refuses.
    fn lost(&mut self, i: usize, why: Fault, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let place = self.devs[i].map(|d| d.place);
        self.gone(i, out);
        let refuses = matches!(why, Fault::Stall | Fault::Overrun);
        match place {
            Some(Place::Hub { hub, port }) => {
                if let Some(h) = self.hub(hub) {
                    let bit = 1 << (port - 1);
                    h.check |= bit;
                    if refuses {
                        h.failed |= bit;
                    }
                }
            }
            _ => {
                let wait = if refuses { GIVEN_UP_MS } else { DEBOUNCE_MS };
                self.root_ms = now_ms.wrapping_add(wait);
            }
        }
    }

    fn hub(&mut self, hub: u8) -> Option<&mut Hub> {
        self.devs.get_mut(usize::from(hub))?.as_mut()?.hub.as_mut()
    }

    // ------------------------------------------------------------- reports

    fn reports(&mut self, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let mut b = [0u8; PACKET];
        for i in 0..FACES {
            while let Some(pipe) = self.faces[i].as_ref().map(|f| f.line.pipe) {
                let Some(r) = self.hc.take(pipe, &mut b) else {
                    break;
                };
                let Some(f) = &mut self.faces[i] else {
                    break;
                };
                match r {
                    Ok(n) => {
                        f.line.faults = 0;
                        f.report(&self.layouts[i], &b[..n], now_ms, out);
                    }
                    Err(e) => {
                        let dev = usize::from(f.dev);
                        match f.line.fault(e) {
                            Trouble::Again => self.hc.restart(pipe, false),
                            Trouble::Halt => {}
                            Trouble::Over => {
                                self.lost(dev, e, now_ms, out);
                            }
                        }
                        break;
                    }
                }
            }
        }
        for i in 0..DEVICES {
            let Some(pipe) = self.devs[i].and_then(|d| d.hub).map(|h| h.line.pipe) else {
                continue;
            };
            let Some(r) = self.hc.take(pipe, &mut b) else {
                continue;
            };
            let Some(h) = self.hub(i as u8) else {
                continue;
            };
            match r {
                Ok(n) => {
                    h.line.faults = 0;
                    if n > 0 {
                        h.check |= (b[0] >> 1) & h.all();
                    }
                }
                Err(e) => match h.line.fault(e) {
                    Trouble::Again => self.hc.restart(pipe, false),
                    Trouble::Halt => {}
                    Trouble::Over => self.lost(i, e, now_ms, out),
                },
            }
        }
    }

    // ------------------------------------------------------------ the root

    fn root(&mut self, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let p = self.hc.port();
        let on_it = |d: &Option<Dev>| d.is_some_and(|d| d.place == Place::Root);
        if p.changed {
            self.hc.clear_changes();
        }
        // unplugged, or unplugged and plugged in between two looks (our own
        // reset changes nothing while the device stays)
        if p.changed || !p.connected {
            if let Some(i) = self.devs.iter().position(on_it) {
                self.gone(i, out);
            }
            if self.join.is_some_and(|j| j.place == Place::Root) {
                self.join = None;
            }
            self.root_ms = now_ms.wrapping_add(DEBOUNCE_MS);
        }
        if p.connected
            && self.join.is_none()
            && due(now_ms, self.root_ms)
            && !self.devs.iter().any(on_it)
        {
            self.join = Some(Join::new(Place::Root, now_ms));
        }
    }

    // ------------------------------------------------------------ requests

    fn ask(&mut self, who: Asked, to: Target, setup: [u8; 8], send: &[u8], now_ms: u32) {
        if self.hc.control(to, setup, send, now_ms, ASK_MS) {
            self.asked = Some(who);
        }
    }

    fn target(&self, dev: u8) -> Option<Target> {
        let d = (*self.devs.get(usize::from(dev))?)?;
        Some(Target {
            address: dev + 1,
            low_speed: d.low_speed,
            packet: d.packet,
        })
    }

    /// The next thing to ask for, the most pressing first.
    fn next(&mut self, now_ms: u32, book: &mut dyn Book, out: &mut dyn FnMut(Event)) {
        // a port to switch off comes before anything can take the address
        // of what may still be on it
        for i in 0..DEVICES as u8 {
            let Some(h) = self.hub(i) else { continue };
            if h.off != 0 {
                let port = h.off.trailing_zeros() as u8 + 1;
                h.off &= h.off - 1;
                if let Some(t) = self.target(i) {
                    self.ask(Asked::Off, t, [0x23, 1, 1, 0, port, 0, 0, 0], &[], now_ms);
                }
                return;
            }
        }
        if let Some(c) = self.check {
            self.look(c, now_ms, out);
            return;
        }
        if let Some(j) = self.join
            && due(now_ms, j.due_ms)
        {
            self.join_step(j, now_ms, book, out);
            return;
        }
        for i in 0..DEVICES as u8 {
            let joining = self.join.map(|j| j.place);
            let Some(h) = self.hub(i) else { continue };
            // (the port of a device on its way in is its own to watch)
            let mine = match joining {
                Some(Place::Hub { hub, port }) if hub == i => 1 << (port - 1),
                _ => 0,
            };
            let look = h.check & !mine;
            if look != 0 {
                let port = look.trailing_zeros() as u8 + 1;
                h.check &= !(1 << (port - 1));
                let c = Check {
                    hub: i,
                    port,
                    seen: None,
                    left: 0,
                };
                self.check = Some(c);
                self.look(c, now_ms, out);
                return;
            }
            if h.ready != 0 && joining.is_none() {
                let port = h.ready.trailing_zeros() as u8 + 1;
                h.ready &= !(1 << (port - 1));
                self.join = Some(Join::new(Place::Hub { hub: i, port }, now_ms));
                return;
            }
        }
        self.chores(now_ms);
    }

    /// Halts to clear, lights to send, silent devices to ask after.
    fn chores(&mut self, now_ms: u32) {
        let clear = |endpoint: u8| [2, 1, 0, 0, 0x80 | endpoint, 0, 0, 0];
        for i in 0..FACES {
            let Some(f) = &self.faces[i] else { continue };
            let Some(t) = self.target(f.dev) else {
                continue;
            };
            let endpoint = f.line.endpoint;
            if f.line.halt {
                let who = Asked::Halt {
                    hub: false,
                    index: i as u8,
                };
                self.ask(who, t, clear(endpoint), &[], now_ms);
                return;
            }
            if let (true, Some(l)) = (f.dark, f.lights) {
                let (b, n) = l.report(f.keys.leds());
                let setup = [0x21, 9, l.id, 2, f.interface, 0, n as u8, 0];
                if let Some(f) = &mut self.faces[i] {
                    f.dark = false;
                }
                self.ask(Asked::Lights, t, setup, &b[..n], now_ms);
                return;
            }
        }
        for i in 0..DEVICES as u8 {
            let Some(d) = self.devs[usize::from(i)] else {
                continue;
            };
            let Some(t) = self.target(i) else { continue };
            if let Some(h) = d.hub {
                if h.line.halt {
                    let who = Asked::Halt {
                        hub: true,
                        index: i,
                    };
                    self.ask(who, t, clear(h.line.endpoint), &[], now_ms);
                    return;
                }
            } else if d.place == Place::Root
                && due(now_ms, d.beat_ms)
                && !self.faces.iter().flatten().any(|f| f.dev == i)
            {
                // nothing is asked of it, so only this shows it leaving
                self.ask(Asked::Beat(i), t, [0x80, 0, 0, 0, 0, 0, 2, 0], &[], now_ms);
                return;
            }
        }
    }

    fn answered(
        &mut self,
        who: Asked,
        r: Result<usize, Fault>,
        now_ms: u32,
        book: &mut dyn Book,
        out: &mut dyn FnMut(Event),
    ) {
        match who {
            Asked::Join => {
                if let Some(j) = self.join {
                    self.join_answer(j, r, now_ms, book, out);
                }
            }
            Asked::Status => {
                let mut b = [0; 4];
                let whole = r == Ok(4);
                if whole {
                    self.hc.data(0, &mut b);
                }
                if let Some(c) = &mut self.check {
                    if whole {
                        let changes = u16::from_le_bytes([b[2], b[3]]) & 0x1F;
                        c.seen = Some((u16::from_le_bytes([b[0], b[1]]), changes));
                        c.left = changes;
                    } else {
                        // the hub itself will say if it's gone
                        self.check = None;
                    }
                }
            }
            Asked::Halt { hub, index } => {
                let line = if hub {
                    self.hub(index).map(|h| &mut h.line)
                } else {
                    self.faces[usize::from(index)].as_mut().map(|f| &mut f.line)
                };
                if let Some(l) = line {
                    l.halt = false;
                    let pipe = l.pipe;
                    // refused or not, asking it again shows how it is
                    self.hc.restart(pipe, r.is_ok());
                }
            }
            Asked::Beat(i) => {
                if let Some(d) = &mut self.devs[usize::from(i)] {
                    d.beat_ms = now_ms.wrapping_add(LOOK_AGAIN_MS);
                    // (a refusal is an answer too)
                    if let Err(e) = r
                        && e != Fault::Stall
                    {
                        self.lost(usize::from(i), e, now_ms, out);
                    }
                }
            }
            Asked::Clear | Asked::Off | Asked::Lights => {}
        }
    }

    // ---------------------------------------------------------- hub ports

    /// One more request of a look at a hub's port, or what it comes to.
    fn look(&mut self, c: Check, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let Some(t) = self.target(c.hub) else {
            self.check = None;
            return;
        };
        let Some((status, changes)) = c.seen else {
            self.ask(Asked::Status, t, port_status(c.port), &[], now_ms);
            return;
        };
        if c.left != 0 {
            let which = 16 + c.left.trailing_zeros() as u8;
            if let Some(c) = &mut self.check {
                c.left &= c.left - 1;
            }
            let setup = [0x23, 1, which, 0, c.port, 0, 0, 0];
            self.ask(Asked::Clear, t, setup, &[], now_ms);
            return;
        }
        self.check = None;
        let (bit, here) = (
            1u8 << (c.port - 1),
            Place::Hub {
                hub: c.hub,
                port: c.port,
            },
        );
        let on_it = |d: &Option<Dev>| d.is_some_and(|d| d.place == here);
        let connected = status & 1 != 0;
        let enabled = status & 2 != 0;
        let old = self.devs.iter().position(on_it);
        // a new plug, or a port the hub switched off for an error
        let new = changes & 1 != 0;
        let stale = !connected || new || !enabled;
        if let Some(i) = old.filter(|_| stale) {
            self.gone(i, out);
        }
        let empty = old.is_none() || stale;
        if let Some(h) = self.hub(c.hub) {
            if new || !connected {
                h.failed &= !bit;
            }
            if connected && empty && h.failed & bit == 0 {
                h.ready |= bit;
            } else {
                h.ready &= !bit;
            }
        }
    }

    // ------------------------------------------------------------- joining

    fn join_step(
        &mut self,
        mut j: Join,
        now_ms: u32,
        book: &mut dyn Book,
        out: &mut dyn FnMut(Event),
    ) {
        let slow = j.tries + 1 >= TRIES || j.book.flags & flag::SLOW != 0;
        let recover = if slow { SLOW_MS } else { RECOVER_MS };
        let mine = Target {
            address: if matches!(j.step, Step::First | Step::Address) {
                0
            } else {
                j.address
            },
            low_speed: j.low_speed,
            packet: j.packet,
        };
        let at_hub = match j.place {
            Place::Hub { hub, port } => match self.target(hub) {
                Some(t) => Some((t, port)),
                None => {
                    self.join = None;
                    return;
                }
            },
            Place::Root => None,
        };
        let (to, setup): (Target, [u8; 8]) = match (j.step, at_hub) {
            (Step::Reset, None) => {
                self.hc.reset_port();
                j.step = Step::Resetting;
                self.join = Some(j);
                return;
            }
            (Step::Resetting | Step::ResetSeen, None) => {
                if self.hc.resetting() {
                    return;
                }
                let p = self.hc.port();
                if !p.enabled {
                    self.refuse(j, now_ms, out);
                    return;
                }
                j.low_speed = p.low_speed;
                j.step = j.after_reset();
                j.due_ms = now_ms.wrapping_add(recover);
                self.join = Some(j);
                return;
            }
            (Step::Reset, Some((t, port))) => (t, [0x23, 3, 4, 0, port, 0, 0, 0]),
            (Step::Resetting, Some((t, port))) => (t, port_status(port)),
            (Step::ResetSeen, Some((t, port))) => (t, [0x23, 1, 20, 0, port, 0, 0, 0]),
            (Step::First, _) => (mine, descriptor(0x80, 1, 0, j.first_len())),
            (Step::Address, _) => {
                let Some(free) = self.devs.iter().position(Option::is_none) else {
                    // no room: left alone until something is unplugged
                    self.give_up(j, now_ms, out);
                    return;
                };
                j.address = free as u8 + 1;
                self.join = Some(j);
                (mine, [0, 5, j.address, 0, 0, 0, 0, 0])
            }
            (Step::Device, _) => (mine, descriptor(0x80, 1, 0, 18)),
            (Step::Head, _) => (mine, descriptor(0x80, 2, 0, 9)),
            (Step::Config, _) => (mine, descriptor(0x80, 2, 0, j.total)),
            (Step::Choose, _) => (mine, [0, 9, j.config.value, 0, 0, 0, 0, 0]),
            (Step::HubInfo, _) => (mine, descriptor(0xA0, 0x29, 0, 9)),
            (Step::HubPower(port), _) => (mine, [0x23, 3, 8, 0, port, 0, 0, 0]),
            (Step::HubOpen, _) => {
                self.open_hub(j, now_ms, out);
                return;
            }
            (step, _) => {
                let Some(i) = j.interface() else {
                    self.finish(j, now_ms, out);
                    return;
                };
                match step {
                    Step::Report => {
                        let len = i.report.min(CONTROL_DATA as u16);
                        (mine, descriptor(0x81, 0x22, i.number, len))
                    }
                    Step::Protocol => {
                        let report = u8::from(j.layout);
                        (mine, [0x21, 0x0B, report, 0, i.number, 0, 0, 0])
                    }
                    Step::Idle => (mine, [0x21, 0x0A, 0, 0, i.number, 0, 0, 0]),
                    _ => {
                        self.open_face(&mut j, i, book);
                        j.next_face();
                        self.join = Some(j);
                        return;
                    }
                }
            }
        };
        self.ask(Asked::Join, to, setup, &[], now_ms);
    }

    fn join_answer(
        &mut self,
        mut j: Join,
        r: Result<usize, Fault>,
        now_ms: u32,
        book: &mut dyn Book,
        out: &mut dyn FnMut(Event),
    ) {
        let slow = j.tries + 1 >= TRIES || j.book.flags & flag::SLOW != 0;
        let pause = |ms: u32| now_ms.wrapping_add(if slow { SLOW_MS } else { ms });
        let to_hub = matches!(j.step, Step::Reset | Step::Resetting | Step::ResetSeen);
        j.heard |= !to_hub && matches!(r, Ok(_) | Err(Fault::Stall | Fault::Timeout));
        // what a device may refuse and still work
        let optional = matches!(j.step, Step::Report | Step::Protocol | Step::Idle);
        let n = match r {
            Ok(n) => n,
            Err(Fault::Stall) if optional => 0,
            Err(_) => {
                self.refuse(j, now_ms, out);
                return;
            }
        };
        self.hc.data(0, &mut self.buf[..n]);
        let b = &self.buf[..n];
        j.due_ms = now_ms;
        let ok = match j.step {
            Step::Reset => {
                j.step = Step::Resetting;
                j.looks = 0;
                j.due_ms = now_ms.wrapping_add(10);
                true
            }
            Step::Resetting => {
                let status = b.first_chunk::<4>().map_or(0, |b| u32::from_le_bytes(*b));
                j.low_speed = status & 1 << 9 != 0;
                if status & 1 << 20 != 0 {
                    j.step = Step::ResetSeen;
                    status & 2 != 0
                } else {
                    j.looks += 1;
                    j.due_ms = now_ms.wrapping_add(10);
                    j.looks < 50
                }
            }
            Step::ResetSeen => {
                j.step = j.after_reset();
                j.due_ms = pause(RECOVER_MS);
                true
            }
            Step::First => match desc::packet(b) {
                Some(p) => {
                    j.packet = p;
                    // Windows' order from the second try on
                    j.step = if j.tries > 0 && !j.again {
                        j.again = true;
                        Step::Reset
                    } else {
                        Step::Address
                    };
                    true
                }
                None => false,
            },
            Step::Address => {
                j.step = Step::Device;
                j.due_ms = pause(2);
                true
            }
            Step::Device => match desc::ids(b) {
                Some((v, p)) => {
                    j.ids = Some((v, p));
                    j.book = book.device(v, p).unwrap_or_default();
                    j.step = Step::Head;
                    if j.book.flags & flag::IGNORE != 0 {
                        self.settle(j, now_ms, out);
                        return;
                    }
                    true
                }
                None => false,
            },
            Step::Head => match desc::total(b) {
                Some(t) => {
                    j.total = t.min(CONTROL_DATA as u16);
                    j.step = Step::Config;
                    true
                }
                None => false,
            },
            Step::Config => match Config::read(b) {
                Some(c) => {
                    j.config = c;
                    j.step = Step::Choose;
                    if c.faces.iter().all(Option::is_none) {
                        self.settle(j, now_ms, out);
                        return;
                    }
                    true
                }
                None => false,
            },
            Step::Choose => {
                j.due_ms = pause(0);
                j.face = 0;
                let first = j.interface().map(|i| i.class);
                j.step = if first == Some(HUB) {
                    Step::HubInfo
                } else {
                    j.face_start()
                };
                true
            }
            Step::HubInfo => match *b {
                [_, 0x29, ports, _, _, good, ..] if ports > 0 => {
                    // (a hub's first 7 ports: its changes' first byte)
                    j.ports = ports.min(7);
                    j.settle_ms = (2 * u32::from(good)).max(100);
                    j.step = Step::HubPower(1);
                    true
                }
                _ => false,
            },
            Step::HubPower(p) if p < j.ports => {
                j.step = Step::HubPower(p + 1);
                true
            }
            Step::HubPower(_) => {
                j.step = Step::HubOpen;
                j.due_ms = now_ms.wrapping_add(j.settle_ms);
                true
            }
            Step::Report => {
                j.lights = Lights::find(b);
                let free = self.faces.iter().position(Option::is_none);
                j.layout = free.is_some_and(|i| {
                    let l = &mut self.layouts[i];
                    l.parse_into(b).is_ok() && usable(l)
                });
                j.after_report()
            }
            Step::Protocol => {
                j.step = Step::Idle;
                true
            }
            Step::Idle => {
                j.step = Step::Open;
                true
            }
            Step::HubOpen | Step::Open => true,
        };
        if ok {
            self.join = Some(j);
        } else {
            self.refuse(j, now_ms, out);
        }
    }

    /// This try is over: another, or given up.
    fn refuse(&mut self, mut j: Join, now_ms: u32, out: &mut dyn FnMut(Event)) {
        self.close_faces(j.address);
        j.tries += 1;
        // nothing on the port at all is not worth three tries
        let nobody = j.place == Place::Root && !j.heard;
        if j.tries < TRIES && !nobody {
            let mut again = Join::new(j.place, now_ms.wrapping_add(SLOW_MS));
            again.tries = j.tries;
            again.heard = j.heard;
            again.ids = j.ids;
            self.join = Some(again);
            return;
        }
        self.give_up(j, now_ms, out);
    }

    fn give_up(&mut self, j: Join, now_ms: u32, out: &mut dyn FnMut(Event)) {
        self.join = None;
        match j.place {
            Place::Root => {
                let wait = if j.heard { GIVEN_UP_MS } else { LOOK_AGAIN_MS };
                self.root_ms = now_ms.wrapping_add(wait);
            }
            Place::Hub { hub, port } => {
                if let Some(h) = self.hub(hub) {
                    let bit = 1 << (port - 1);
                    h.off |= bit;
                    h.failed |= bit;
                }
            }
        }
        if j.heard {
            out(Event::Unusable { ids: j.ids });
        }
    }

    fn enter(&mut self, j: &Join, now_ms: u32, hub: Option<Hub>, ready: bool) {
        if let Some(slot) = self.devs.get_mut(usize::from(j.address.wrapping_sub(1))) {
            *slot = Some(Dev {
                place: j.place,
                low_speed: j.low_speed,
                packet: j.packet,
                ids: j.ids.unwrap_or_default(),
                ready,
                hub,
                beat_ms: now_ms.wrapping_add(LOOK_AGAIN_MS),
            });
        }
        self.join = None;
    }

    /// Nothing to use on it: it keeps its address, so its port isn't asked
    /// again and again.
    fn settle(&mut self, j: Join, now_ms: u32, out: &mut dyn FnMut(Event)) {
        self.enter(&j, now_ms, None, false);
        out(Event::Unusable { ids: j.ids });
    }

    /// Every interface is dealt with.
    fn finish(&mut self, j: Join, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let Some(kind) = j.kind else {
            self.settle(j, now_ms, out);
            return;
        };
        self.enter(&j, now_ms, None, true);
        out(Event::Joined {
            ids: j.ids.unwrap_or_default(),
            kind,
        });
    }

    fn open(&mut self, j: &Join, i: &Interface) -> Option<Line> {
        let pipe = self.hc.open(Endpoint {
            address: j.address,
            number: i.endpoint,
            low_speed: j.low_speed,
            packet: i.packet,
            interval_ms: i.interval,
        })?;
        Some(Line {
            pipe,
            endpoint: i.endpoint,
            faults: 0,
            halt: false,
        })
    }

    fn open_hub(&mut self, j: Join, now_ms: u32, out: &mut dyn FnMut(Event)) {
        let Some(line) = j.interface().and_then(|i| self.open(&j, &i)) else {
            self.settle(j, now_ms, out);
            return;
        };
        let mut h = Hub {
            line,
            ports: j.ports,
            check: 0,
            ready: 0,
            off: 0,
            failed: 0,
        };
        // what was plugged in before it had power may not count as a change
        h.check = h.all();
        self.enter(&j, now_ms, Some(h), true);
        out(Event::Joined {
            ids: j.ids.unwrap_or_default(),
            kind: Kind::Hub,
        });
    }

    fn open_face(&mut self, j: &mut Join, i: Interface, book: &mut dyn Book) {
        if !j.layout && !i.boot {
            return;
        }
        let Some(slot) = self.faces.iter().position(Option::is_none) else {
            return;
        };
        let Some(line) = self.open(j, &i) else {
            return;
        };
        if !j.layout {
            self.layouts[slot] = match i.protocol {
                2 => Layout::boot_mouse(),
                _ => Layout::boot_keyboard(),
            };
        }
        let layout = &self.layouts[slot];
        let (v, p) = j.ids.unwrap_or_default();
        let has = |page: u16| layout.fields().iter().any(|f| f.page == page);
        let pad = is_pad(layout).then(|| {
            let pad = book.pad(v, p).unwrap_or_else(Pad::standard);
            (pad, layout.axes())
        });
        let country = if j.book.country != 0 {
            j.book.country
        } else {
            i.country
        };
        let keys = has(page::KEYS);
        let kind = if pad.is_some() {
            Kind::Controller
        } else {
            Kind::Input
        };
        self.faces[slot] = Some(Face {
            dev: j.address - 1,
            interface: i.number,
            line,
            map: if keys { book.keys(country) } else { None },
            lights: if j.layout {
                j.lights
            } else {
                Some(Lights::BOOT)
            }
            .filter(|_| keys),
            // put out whatever its last owner left lit
            dark: keys,
            last: State::default(),
            keys: Keys::new(),
            pad,
            nav: Nav::default(),
        });
        // (a controller with a keyboard's face is told as what types)
        if j.kind != Some(Kind::Input) {
            j.kind = Some(kind);
        }
    }

    /// Undoes [`Self::open_face`] for a device that then failed.
    fn close_faces(&mut self, address: u8) {
        for f in &mut self.faces {
            if f.as_ref().is_some_and(|f| f.dev + 1 == address)
                && let Some(f) = f.take()
            {
                self.hc.close(f.line.pipe);
            }
        }
    }
}

fn port_status(port: u8) -> [u8; 8] {
    [0xA3, 0, 0, 0, port, 0, 4, 0]
}

fn descriptor(kind: u8, which: u8, index: u8, len: u16) -> [u8; 8] {
    let l = len.to_le_bytes();
    [kind, 6, 0, which, index, 0, l[0], l[1]]
}

/// Whether a layout has anything the shell takes.
fn usable(l: &Layout) -> bool {
    is_pad(l)
        || l.fields().iter().any(|f| match f.page {
            page::KEYS | page::CONSUMER => true,
            page::DESKTOP => f.relative,
            _ => false,
        })
}

/// A game controller: buttons, and sticks or a D-pad that say where they
/// are, not how they moved.
fn is_pad(l: &Layout) -> bool {
    let has = |u: u16| {
        l.fields()
            .iter()
            .any(|f| f.page == page::DESKTOP && !f.relative && (f.usage..=f.usage_max).contains(&u))
    };
    let buttons = l.fields().iter().any(|f| f.page == page::BUTTONS);
    let keys = l.fields().iter().any(|f| f.page == page::KEYS);
    // (a tablet or a touch screen has X and Y alone)
    buttons && !keys && has(0x30) && (has(0x39) || has(0x32) || has(0x33) || has(0x35))
}

impl Hub {
    /// Every port's bit.
    const fn all(&self) -> u8 {
        ((1u16 << self.ports) - 1) as u8
    }
}

/// What to do about a fault.
enum Trouble {
    /// Ask again.
    Again,
    /// Clear its halt first.
    Halt,
    /// Enough: it's gone or broken.
    Over,
}

impl Line {
    fn fault(&mut self, f: Fault) -> Trouble {
        self.faults += 1;
        if self.faults >= FAULTS {
            Trouble::Over
        } else if matches!(f, Fault::Stall | Fault::Overrun) {
            self.halt = true;
            Trouble::Halt
        } else {
            Trouble::Again
        }
    }
}

impl Face {
    fn report(&mut self, l: &Layout, b: &[u8], now_ms: u32, out: &mut dyn FnMut(Event)) {
        // (a rollover or a damaged report: the last state stands)
        let Ok(mut s) = rp_hid::read(l, b) else {
            return;
        };
        rp_hid::keep(l, b, &self.last, &mut s);
        self.last = s;
        let mut act = |a| out(Event::Action(a));
        if let Some((pad, axes)) = &self.pad {
            self.nav.report(&pad.apply(axes, &s), now_ms, &mut act);
            return;
        }
        if l.fields()
            .iter()
            .any(|f| f.page == page::DESKTOP && !f.relative && matches!(f.usage, 0x30 | 0x31))
        {
            // a place, not a motion: not a mouse's
            (s.dx, s.dy) = (0, 0);
        }
        if self.keys.report_in(self.map.as_ref(), &s, now_ms, &mut act) {
            self.dark = true;
        }
    }
}

impl Join {
    fn new(place: Place, due_ms: u32) -> Self {
        Self {
            place,
            step: Step::Reset,
            due_ms,
            tries: 0,
            heard: false,
            again: false,
            looks: 0,
            low_speed: false,
            packet: 8,
            address: 0,
            ids: None,
            book: Usb::default(),
            config: Config::default(),
            total: 0,
            face: 0,
            layout: false,
            lights: None,
            ports: 0,
            settle_ms: 0,
            kind: None,
        }
    }

    /// The first read's length: 8 bytes are all it needs, and 64 is what
    /// Windows asks.
    const fn first_len(&self) -> u16 {
        if self.tries == 0 { 8 } else { 64 }
    }

    fn after_reset(&mut self) -> Step {
        if self.again {
            return Step::Address;
        }
        // enough for any device's first packet, but never past a low-speed
        // one's
        self.packet = if self.tries == 0 || self.low_speed {
            8
        } else {
            64
        };
        Step::First
    }

    fn interface(&self) -> Option<Interface> {
        // (a hub's own interface is only ever its first)
        let i = (*self.config.faces.get(self.face)?)?;
        (i.class != HUB || self.face == 0).then_some(i)
    }

    fn next_face(&mut self) {
        self.face = (self.face + 1).min(INTERFACES);
        self.layout = false;
        self.lights = None;
        self.step = self.face_start();
    }

    fn face_start(&self) -> Step {
        match self.interface() {
            // a listed device's layout is not to be believed
            Some(i) if i.report == 0 || self.book.flags & flag::BOOT != 0 => {
                if i.boot {
                    Step::Protocol
                } else {
                    Step::Open
                }
            }
            _ => Step::Report,
        }
    }

    /// Where a read (or refused) layout leads. Always goes on.
    fn after_report(&mut self) -> bool {
        let boot = self.interface().is_some_and(|i| i.boot);
        if boot {
            self.step = Step::Protocol;
        } else if self.layout {
            self.step = Step::Idle;
        } else {
            // no layout and no boot protocol: nothing to read it by
            self.next_face();
        }
        true
    }
}

#[cfg(test)]
mod tests;
