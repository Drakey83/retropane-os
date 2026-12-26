//! The PC's model of the controller and of what hangs on it, for tests: it
//! walks the room as the OHCI specification says the controller does, one
//! frame at a time, against made-up keyboards, mice and hubs that can be
//! slow, rude, broken or unplugged at any moment.
//!
//! It is stricter than the hardware. It panics when the CPU writes a cache
//! line the controller may be using (the driver's one rule), when an
//! address outside the room is followed, when two devices answer one
//! address, and when a write is not whole cache lines: on the X51v each of
//! those is a fault that shows once a week.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rp_hal_api::RegisterBus;

use crate::{CARRY, HALTED, LINE, Memory, ohci, reg, room};

/// Where the model's room is on its bus: 256-byte aligned and not page
/// aligned, so a buffer that crosses a page is exercised.
const BASE: u32 = 0xA03F_ED00;

/// How a made-up device misbehaves.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mood {
    /// Answers nothing at all.
    pub dead: bool,
    /// Says "not yet" for ever on its default endpoint.
    pub stuck: bool,
    /// Refuses SET_IDLE (many mice do).
    pub no_idle: bool,
    /// Refuses its report descriptor.
    pub no_report: bool,
    /// Refuses SET_PROTOCOL.
    pub no_protocol: bool,
    /// Answers the first address-0 descriptor read only when asked for 64
    /// bytes, as devices tested only on Windows do.
    pub windows_only: bool,
    /// Answers this many transactions, then vanishes from the bus.
    pub leaves_after: Option<u32>,
    /// Its next this many interrupt answers are damaged on the wire.
    pub garbled: u32,
    /// Its interrupt endpoint refuses once.
    pub stall_once: bool,
}

/// One port of a made-up hub.
#[derive(Clone, Copy, Debug, Default)]
struct HubPort {
    child: Option<usize>,
    power: bool,
    enabled: bool,
    /// The child is low speed.
    low: bool,
    /// Frames of reset left.
    reset: u8,
    /// Change bits (as in the port's status, 16 up).
    changes: u32,
}

/// A made-up device.
#[derive(Clone, Debug, Default)]
pub struct Gadget {
    /// Its device descriptor.
    pub device: Vec<u8>,
    /// Its configuration, whole.
    pub config: Vec<u8>,
    /// Its report descriptors, an interface each.
    pub reports: Vec<Vec<u8>>,
    /// Low speed.
    pub low_speed: bool,
    /// What it will say on each interrupt endpoint: (endpoint, bytes).
    pub says: VecDeque<(u8, Vec<u8>)>,
    /// How it misbehaves.
    pub mood: Mood,
    /// Every SETUP it got.
    pub setups: Vec<[u8; 8]>,
    /// Data it was sent: its lights.
    pub sent: Vec<Vec<u8>>,
    /// Its address.
    pub address: u8,
    /// Configured.
    pub configured: bool,
    ports: Vec<HubPort>,
    stage: VecDeque<u8>,
    stage_in: bool,
    taken: Vec<u8>,
    refuse: bool,
    new_address: Option<u8>,
    toggles: u16,
    halted: u16,
    gone: bool,
}

/// What a device answers to one transaction.
enum Reply {
    Ack,
    Nak,
    Stall,
    Nothing,
    Garbage,
    /// Data and its toggle.
    Data(Vec<u8>, bool),
}

/// A device descriptor.
#[must_use]
pub fn device(class: u8, packet: u8, vendor: u16, product: u16) -> Vec<u8> {
    let (v, p) = (vendor.to_le_bytes(), product.to_le_bytes());
    vec![
        18, 1, 0x10, 0x01, class, 0, 0, packet, v[0], v[1], p[0], p[1], 0, 1, 1, 2, 0, 1,
    ]
}

/// One interface for [`config`]: class, subclass, protocol, the interrupt
/// endpoint, its packet and interval, and the report descriptor's length
/// (0: no HID descriptor).
#[derive(Clone, Copy, Debug)]
pub struct Face(pub u8, pub u8, pub u8, pub u8, pub u8, pub u8, pub u16);

/// A configuration with these interfaces.
#[must_use]
pub fn config(faces: &[Face]) -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, faces.len() as u8, 1, 0, 0xA0, 50];
    for (i, f) in faces.iter().enumerate() {
        c.extend([9, 4, i as u8, 0, 1, f.0, f.1, f.2, 0]);
        if f.6 > 0 {
            let l = f.6.to_le_bytes();
            c.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, l[0], l[1]]);
        }
        c.extend([7, 5, 0x80 | f.3, 3, f.4, 0, f.5]);
    }
    let n = (c.len() as u16).to_le_bytes();
    c[2..4].copy_from_slice(&n);
    c
}

/// The specification's boot keyboard's report descriptor, lights and all.
pub const KEYBOARD_REPORT: [u8; 63] = [
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01,
    0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x03, 0x95, 0x05, 0x75, 0x01,
    0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x03, 0x95, 0x06,
    0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xC0,
];

/// A wheel mouse's report descriptor.
pub const MOUSE_REPORT: [u8; 52] = [
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
    0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x03,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03,
    0x81, 0x06, 0xC0, 0xC0,
];

impl Gadget {
    /// A full-speed device with these descriptors.
    #[must_use]
    pub fn made(device: Vec<u8>, config: Vec<u8>, reports: Vec<Vec<u8>>) -> Self {
        Self {
            device,
            config,
            reports,
            ..Self::default()
        }
    }

    /// A low-speed keyboard.
    #[must_use]
    pub fn keyboard() -> Self {
        Self {
            device: device(0, 8, 0x1234, 0x0001),
            config: config(&[Face(3, 1, 1, 1, 8, 10, KEYBOARD_REPORT.len() as u16)]),
            reports: vec![KEYBOARD_REPORT.to_vec()],
            low_speed: true,
            ..Self::default()
        }
    }

    /// A low-speed wheel mouse.
    #[must_use]
    pub fn mouse() -> Self {
        Self {
            device: device(0, 8, 0x1234, 0x0002),
            config: config(&[Face(3, 1, 2, 1, 4, 10, MOUSE_REPORT.len() as u16)]),
            reports: vec![MOUSE_REPORT.to_vec()],
            low_speed: true,
            ..Self::default()
        }
    }

    /// A full-speed hub with `ports` ports.
    #[must_use]
    pub fn hub(ports: usize) -> Self {
        Self {
            device: device(9, 64, 0x1234, 0x0003),
            config: config(&[Face(9, 0, 0, 1, 1, 255, 0)]),
            ports: vec![HubPort::default(); ports],
            ..Self::default()
        }
    }

    fn reset(&mut self) {
        self.address = 0;
        self.configured = false;
        self.new_address = None;
        self.stage.clear();
        self.refuse = false;
        self.toggles = 0;
        self.halted = 0;
        for p in &mut self.ports {
            *p = HubPort {
                child: p.child,
                low: p.low,
                ..HubPort::default()
            };
        }
    }

    fn setup(&mut self, s: [u8; 8]) {
        self.setups.push(s);
        self.stage.clear();
        self.taken.clear();
        self.refuse = false;
        self.new_address = None;
        self.stage_in = s[0] & 0x80 != 0;
        let value = u16::from_le_bytes([s[2], s[3]]);
        let index = usize::from(s[4]);
        let len = usize::from(u16::from_le_bytes([s[6], s[7]]));
        let kids = |g: &Self| 1 + g.ports.len();
        let answer: Option<Vec<u8>> = match (s[0], s[1]) {
            (0x80, 6) if value == 0x0100 => {
                if self.mood.windows_only && self.address == 0 && len != 64 {
                    None
                } else {
                    Some(self.device.clone())
                }
            }
            (0x80, 6) if value == 0x0200 => Some(self.config.clone()),
            (0x81, 6) if value == 0x2200 && !self.mood.no_report => {
                self.reports.get(index).cloned()
            }
            (0x00, 5) => {
                self.new_address = Some(value as u8);
                Some(vec![])
            }
            (0x00, 9) => {
                self.configured = value != 0;
                self.toggles = 0;
                Some(vec![])
            }
            (0x02, 1) => {
                let bit = 1 << (s[4] & 0xF);
                self.halted &= !bit;
                self.toggles &= !bit;
                Some(vec![])
            }
            (0x21, 0x0A) if !self.mood.no_idle => Some(vec![]),
            (0x21, 0x0B) if !self.mood.no_protocol => Some(vec![]),
            (0x21, 0x09) => Some(vec![]),
            (0xA0, 6) if !self.ports.is_empty() => {
                Some(vec![9, 0x29, self.ports.len() as u8, 0, 0, 50, 0, 0, 0xFF])
            }
            (0xA3, 0) if index > 0 && index < kids(self) => {
                let p = self.ports[index - 1];
                let v = u32::from(p.child.is_some() && p.power)
                    | u32::from(p.enabled) << 1
                    | u32::from(p.reset > 0) << 4
                    | u32::from(p.power) << 8
                    | u32::from(p.low) << 9
                    | p.changes;
                Some(v.to_le_bytes().to_vec())
            }
            (0x23, 3) if index > 0 && index < kids(self) => {
                let p = &mut self.ports[index - 1];
                match value {
                    4 => p.reset = 10,
                    8 => {
                        if !p.power && p.child.is_some() {
                            p.changes |= 1 << 16;
                        }
                        p.power = true;
                    }
                    _ => {}
                }
                Some(vec![])
            }
            (0x23, 1) if index > 0 && index < kids(self) => {
                let p = &mut self.ports[index - 1];
                match value {
                    1 => p.enabled = false,
                    16..=20 => p.changes &= !(1 << value),
                    _ => {}
                }
                Some(vec![])
            }
            _ => None,
        };
        match answer {
            Some(mut a) => {
                a.truncate(len);
                self.stage = a.into();
            }
            None => self.refuse = true,
        }
    }

    fn token(&mut self, pid: u32, ep: u8, packet: usize, data: &[u8], toggle: bool) -> Reply {
        if let Some(n) = &mut self.mood.leaves_after {
            if *n == 0 {
                self.gone = true;
            } else {
                *n -= 1;
            }
        }
        if self.gone || self.mood.dead {
            return Reply::Nothing;
        }
        if ep == 0 {
            if pid == 0 {
                let mut s = [0; 8];
                s.copy_from_slice(data);
                self.setup(s);
                return Reply::Ack;
            }
            if self.mood.stuck {
                return Reply::Nak;
            }
            if self.refuse {
                return Reply::Stall;
            }
            if pid == 2 {
                if !self.stage_in {
                    // the status stage of a write
                    if !self.taken.is_empty() {
                        self.sent.push(core::mem::take(&mut self.taken));
                    }
                    if let Some(a) = self.new_address.take() {
                        self.address = a;
                    }
                    return Reply::Data(vec![], toggle);
                }
                let n = self.stage.len().min(packet);
                return Reply::Data(self.stage.drain(..n).collect(), toggle);
            }
            self.taken.extend(data);
            return Reply::Ack;
        }
        assert!(
            self.configured,
            "an endpoint asked before SET_CONFIGURATION"
        );
        assert_eq!(pid, 2, "only interrupt IN endpoints here");
        let bit = 1u16 << ep;
        if self.mood.stall_once {
            self.mood.stall_once = false;
            self.halted |= bit;
        }
        if self.halted & bit != 0 {
            return Reply::Stall;
        }
        let bytes = if self.ports.is_empty() {
            let at = self.says.iter().position(|s| s.0 == ep);
            match at.and_then(|i| self.says.get(i)) {
                Some(s) => s.1.clone(),
                None => return Reply::Nak,
            }
        } else {
            let map = self
                .ports
                .iter()
                .enumerate()
                .fold(0u8, |m, (i, p)| m | u8::from(p.changes != 0) << (i + 1));
            if map == 0 {
                return Reply::Nak;
            }
            vec![map]
        };
        if self.mood.garbled > 0 {
            // damaged: the host sends no ACK, so the same is said again
            self.mood.garbled -= 1;
            return Reply::Garbage;
        }
        if let Some(i) = self.says.iter().position(|s| s.0 == ep) {
            self.says.remove(i);
        }
        let t = self.toggles & bit != 0;
        self.toggles ^= bit;
        Reply::Data(bytes, t)
    }
}

#[derive(Default)]
struct World {
    ram: Vec<u32>,
    regs: [u32; 0x70 / 4],
    done: u32,
    devs: Vec<Gadget>,
    root: Option<usize>,
    root_reset: u8,
    root_enabled: bool,
    root_changes: u32,
    /// The port's own pull-up, as on the X51v: always "connected".
    pull_up: bool,
    /// The lists the controller may be in: this frame's.
    live: u32,
    /// The next endpoint write loses its head to the controller's own.
    clobber: bool,
    /// Transactions on the wire so far.
    transactions: u64,
}

/// The model: both the controller's registers and the room, shared by its
/// clones.
#[derive(Clone)]
pub struct Sim(Rc<RefCell<World>>);

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    /// A controller in reset with nothing plugged in.
    #[must_use]
    pub fn new() -> Self {
        let mut w = World {
            // whatever was in RAM before
            ram: vec![0xDEAD_BEEF; room::SIZE / 4],
            ..World::default()
        };
        w.regs[reg::UHCHR / 4] = reg::FHR;
        Self(Rc::new(RefCell::new(w)))
    }

    /// The port reads "connected" with nothing there, as the X51v's own
    /// pull-up makes it.
    pub fn set_pull_up(&self) {
        self.0.borrow_mut().pull_up = true;
    }

    /// The next endpoint the CPU writes gets the controller's old head back
    /// over the new one (what QEMU's controller can do).
    pub fn clobber_next(&self) {
        self.0.borrow_mut().clobber = true;
    }

    /// Plugs a device into the root port, or port `at.1` of hub `at.0`;
    /// returns its handle.
    pub fn plug(&self, g: Gadget, at: Option<(usize, usize)>) -> usize {
        let mut w = self.0.borrow_mut();
        w.devs.push(g);
        let id = w.devs.len() - 1;
        w.join(Some(id), at);
        id
    }

    /// Unplugs what is there.
    pub fn unplug(&self, at: Option<(usize, usize)>) {
        self.0.borrow_mut().join(None, at);
    }

    /// Looks at or changes a device.
    pub fn with<T>(&self, id: usize, f: impl FnOnce(&mut Gadget) -> T) -> T {
        f(&mut self.0.borrow_mut().devs[id])
    }

    /// Transactions on the wire so far.
    #[must_use]
    pub fn transactions(&self) -> u64 {
        self.0.borrow().transactions
    }

    /// A register, without counting as the driver's read.
    #[must_use]
    pub fn peek(&self, offset: usize) -> u32 {
        self.0.borrow().regs[offset / 4]
    }

    /// Breaks the controller: a bus error.
    pub fn fail(&self) {
        let mut w = self.0.borrow_mut();
        w.regs[ohci::INT_STATUS / 4] |= ohci::UE;
        w.regs[reg::CONTROL / 4] &= !ohci::HCFS;
    }

    /// One millisecond of the controller's life.
    pub fn frame(&self) {
        self.0.borrow_mut().step();
    }
}

impl World {
    fn join(&mut self, id: Option<usize>, at: Option<(usize, usize)>) {
        if let Some(i) = id {
            self.devs[i].reset();
        }
        match at {
            None => {
                self.root = id;
                self.root_enabled = false;
                self.root_changes |= ohci::CSC;
            }
            Some((hub, port)) => {
                let low = id.is_some_and(|i| self.devs[i].low_speed);
                let p = &mut self.devs[hub].ports[port - 1];
                p.child = id;
                p.low = low;
                p.enabled = false;
                if p.power {
                    p.changes |= 1 << 16;
                }
            }
        }
    }

    fn operational(&self) -> bool {
        self.regs[reg::UHCHR / 4] & reg::FHR == 0
            && self.regs[reg::CONTROL / 4] & ohci::HCFS == reg::OPERATIONAL
    }

    fn word(&self, at: u32) -> u32 {
        let o = at.wrapping_sub(BASE) as usize;
        assert!(
            o < room::SIZE && o.is_multiple_of(4),
            "the controller read {at:#x}"
        );
        self.ram[o / 4]
    }

    fn put(&mut self, at: u32, v: u32) {
        let o = at.wrapping_sub(BASE) as usize;
        assert!(
            o < room::SIZE && o.is_multiple_of(4),
            "the controller wrote {at:#x}"
        );
        self.ram[o / 4] = v;
    }

    fn quad(&self, at: u32) -> [u32; 4] {
        assert_eq!(at % 16, 0, "a descriptor at {at:#x}");
        [0, 4, 8, 12].map(|o| self.word(at + o))
    }

    fn step(&mut self) {
        if !self.operational() {
            self.live = 0;
            return;
        }
        let f = (self.regs[ohci::FM_NUMBER / 4] + 1) & 0xFFFF;
        self.regs[ohci::FM_NUMBER / 4] = f;
        let hcca = self.regs[reg::HCCA / 4];
        assert_eq!(hcca, BASE, "the communication area");
        self.put(hcca + 0x80, f);
        if self.root_reset > 0 {
            self.root_reset -= 1;
            if self.root_reset == 0 && self.root.is_some() | self.pull_up {
                self.root_enabled = true;
                self.root_changes |= 1 << 20;
                if let Some(r) = self.root {
                    self.devs[r].reset();
                }
            }
        }
        for h in 0..self.devs.len() {
            for p in 0..self.devs[h].ports.len() {
                let q = &mut self.devs[h].ports[p];
                if q.reset > 0 {
                    q.reset -= 1;
                    if q.reset == 0 {
                        q.changes |= 1 << 20;
                        q.enabled = q.child.is_some();
                        if let Some(c) = q.child {
                            self.devs[c].reset();
                        }
                    }
                }
            }
        }
        self.live = self.regs[reg::CONTROL / 4] & (ohci::PLE | ohci::CLE);
        if self.live & ohci::PLE != 0 {
            let mut at = self.word(hcca + 4 * (f & 31));
            let mut n = 0;
            while at != 0 {
                n += 1;
                assert!(n < 64, "an interrupt list that loops");
                self.endpoint(at, 1);
                at = self.word(at + 12);
            }
        }
        if self.live & ohci::CLE != 0 && self.regs[reg::COMMAND / 4] & ohci::CLF != 0 {
            let at = self.regs[ohci::CONTROL_HEAD / 4];
            if !self.endpoint(at, 12) {
                self.regs[reg::COMMAND / 4] &= !ohci::CLF;
            }
        }
        if self.done != 0 && self.regs[ohci::INT_STATUS / 4] & ohci::WDH == 0 {
            let d = self.done;
            self.put(hcca + 0x84, d);
            self.done = 0;
            self.regs[ohci::INT_STATUS / 4] |= ohci::WDH;
        }
    }

    /// Serves an endpoint, up to `most` transactions; false when it had
    /// nothing to do.
    fn endpoint(&mut self, at: u32, most: usize) -> bool {
        let mut any = false;
        for _ in 0..most {
            let ed = self.quad(at);
            if ed[2] & HALTED != 0 || ed[0] & 1 << 14 != 0 || ed[2] & !0xF == ed[1] & !0xF {
                break;
            }
            any = true;
            if !self.transaction(at, ed) {
                break;
            }
        }
        any
    }

    /// Who answers `address` at this speed.
    fn listener(&self, address: u8, low: bool) -> Option<usize> {
        let mut found = None;
        let mut look = vec![];
        if self.root_enabled {
            look.extend(self.root);
        }
        while let Some(i) = look.pop() {
            let g = &self.devs[i];
            if g.address == address && !g.gone {
                assert!(found.is_none(), "two devices at address {address}");
                found = Some(i);
            }
            if g.configured && !g.gone {
                look.extend(g.ports.iter().filter(|p| p.enabled).filter_map(|p| p.child));
            }
        }
        found.filter(|&i| {
            let g = &self.devs[i];
            // a low-speed plug straight in the X51v's port fights the
            // board's own pull-up
            g.low_speed == low && !(low && self.pull_up && self.root == Some(i))
        })
    }

    /// One transaction of the endpoint's first descriptor; true when it
    /// moved on.
    fn transaction(&mut self, at: u32, ed: [u32; 4]) -> bool {
        self.transactions += 1;
        let td_at = ed[2] & !0xF;
        let mut t = self.quad(td_at);
        let (address, ep) = ((ed[0] & 0x7F) as u8, (ed[0] >> 7 & 0xF) as u8);
        let packet = (ed[0] >> 16 & 0x7FF) as usize;
        let pid = match ed[0] >> 11 & 3 {
            0 | 3 => t[0] >> 19 & 3,
            d => d,
        };
        let toggle = if t[0] & 2 << 24 != 0 {
            t[0] & 1 << 24 != 0
        } else {
            ed[2] & CARRY != 0
        };
        let left = if t[1] == 0 {
            0
        } else {
            (t[3] - t[1] + 1) as usize
        };
        let n = left.min(packet);
        let mut data = vec![];
        if pid != 2 {
            for i in 0..n as u32 {
                let a = t[1] + i;
                data.push((self.word(a & !3) >> (8 * (a % 4))) as u8);
            }
        }
        let who = self.listener(address, ed[0] & 1 << 13 != 0);
        let reply = match who {
            Some(i) => self.devs[i].token(pid, ep, packet, &data, toggle),
            None => Reply::Nothing,
        };
        // (error, bytes moved)
        let (cc, moved) = match reply {
            Reply::Nak => return false,
            Reply::Ack => (0, n),
            Reply::Stall => (4, 0),
            Reply::Nothing => (5, 0),
            Reply::Garbage => (1, 0),
            Reply::Data(_, t) if t != toggle => (3, 0),
            Reply::Data(d, _) if d.len() > n => (8, 0),
            Reply::Data(d, _) => {
                for (i, b) in d.iter().enumerate() {
                    let a = t[1] + i as u32;
                    let s = 8 * (a % 4);
                    let v = self.word(a & !3) & !(0xFF << s) | u32::from(*b) << s;
                    self.put(a & !3, v);
                }
                (0, d.len())
            }
        };
        let mut carry = toggle;
        let retire;
        if cc == 0 {
            carry = !toggle;
            t[0] = t[0] & !(0xFF << 24) | (2 | u32::from(carry)) << 24;
            retire = moved == left || moved < packet;
            assert!(
                moved == left || moved == packet || t[0] & 1 << 18 != 0,
                "a short packet with no rounding"
            );
            t[1] = if moved == left {
                0
            } else {
                t[1] + moved as u32
            };
        } else {
            let ec = (t[0] >> 26 & 3) + 1;
            t[0] = t[0] & !(0x3F << 26) | cc << 28 | ec << 26;
            retire = ec == 3 || matches!(cc, 4 | 8);
        }
        if retire {
            let next = t[2] & !0xF;
            let head = next | if carry { CARRY } else { 0 } | if cc != 0 { HALTED } else { 0 };
            t[2] = self.done;
            self.done = td_at;
            self.put(at + 8, head);
        }
        for (i, v) in t.iter().enumerate() {
            self.put(td_at + 4 * i as u32, *v);
        }
        cc == 0
    }

    /// The cache lines (byte offsets) the controller may be using.
    fn busy_lines(&self) -> Vec<usize> {
        let mut lines = vec![];
        if !self.operational() {
            return lines;
        }
        let on = self.live | self.regs[reg::CONTROL / 4];
        let mut eds = vec![];
        if on & ohci::PLE != 0 {
            lines.extend((0..128).step_by(LINE));
            for s in 0..32 {
                let mut at = self.word(BASE + 4 * s);
                while at != 0 {
                    eds.push(at);
                    at = self.word(at + 12);
                }
            }
        }
        if on & ohci::CLE != 0 {
            eds.push(self.regs[ohci::CONTROL_HEAD / 4]);
        }
        for at in eds {
            let ed = self.quad(at);
            if ed[2] & HALTED != 0 || ed[2] & !0xF == ed[1] & !0xF {
                continue;
            }
            let line = |a: u32| (a - BASE) as usize & !(LINE - 1);
            lines.push(line(at));
            let mut td = ed[2] & !0xF;
            while td != ed[1] & !0xF {
                lines.push(line(td));
                let t = self.quad(td);
                if t[1] != 0 {
                    lines.extend((line(t[1])..=line(t[3])).step_by(LINE));
                }
                td = t[2] & !0xF;
            }
        }
        lines
    }
}

impl RegisterBus for Sim {
    fn read32(&mut self, offset: usize) -> u32 {
        let w = self.0.borrow();
        if (ohci::RH_PORT1..ohci::RH_PORT1 + 12).contains(&offset) {
            if offset != reg::RH_PORT2 {
                return 1 << 8;
            }
            let low = w.root.is_some_and(|r| w.devs[r].low_speed) && !w.pull_up;
            return u32::from(w.root.is_some() || w.pull_up)
                | u32::from(w.root_enabled) << 1
                | u32::from(w.root_reset > 0) << 4
                | 1 << 8
                | u32::from(low) << 9
                | w.root_changes;
        }
        w.regs[offset / 4]
    }

    fn write32(&mut self, offset: usize, v: u32) {
        let mut w = self.0.borrow_mut();
        let i = offset / 4;
        match offset {
            reg::RH_PORT2 => {
                w.root_changes &= !(v & ohci::CHANGES);
                if v & reg::SET_PORT_RESET != 0 && (w.root.is_some() || w.pull_up) {
                    w.root_reset = 10;
                    w.root_enabled = false;
                }
            }
            ohci::INT_STATUS => w.regs[i] &= !v,
            ohci::INT_ENABLE => w.regs[i] |= v,
            reg::INT_DISABLE => w.regs[ohci::INT_ENABLE / 4] &= !v,
            reg::COMMAND if v & reg::HCR != 0 => {
                let hr = w.regs[reg::UHCHR / 4];
                w.regs = [0; 0x70 / 4];
                w.regs[reg::UHCHR / 4] = hr;
            }
            reg::COMMAND => w.regs[i] |= v,
            reg::UHCHR => {
                if v & reg::FHR != 0 {
                    w.regs = [0; 0x70 / 4];
                    w.root_enabled = false;
                }
                w.regs[i] = v & !reg::FSBIR;
            }
            _ => w.regs[i] = v,
        }
    }
}

impl Memory for Sim {
    fn bus(&self) -> u32 {
        BASE
    }

    fn read(&mut self, at: usize, out: &mut [u32]) {
        out.copy_from_slice(&self.0.borrow().ram[at / 4..][..out.len()]);
    }

    fn write(&mut self, at: usize, words: &[u32]) {
        assert!(
            at.is_multiple_of(LINE) && (4 * words.len()).is_multiple_of(LINE),
            "a write of part of a cache line at {at:#x}"
        );
        let mut w = self.0.borrow_mut();
        for busy in w.busy_lines() {
            assert!(
                busy + LINE <= at || busy >= at + 4 * words.len(),
                "the CPU wrote {at:#x} while the controller had {busy:#x}"
            );
        }
        let old = w.ram[at / 4 + 2];
        w.ram[at / 4..][..words.len()].copy_from_slice(words);
        if (room::CONTROL_ED..room::PIPE_TD).contains(&at) && w.clobber {
            w.clobber = false;
            w.ram[at / 4 + 2] = old;
        }
    }
}
