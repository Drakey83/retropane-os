//! Driver for the PXA27x's USB host controller (OHCI 1.0a, ADR-0033 R4,
//! docs/hw/uhc.md): one control transfer at a time and up to [`PIPES`]
//! interrupt endpoints, which is all keyboards, mice, controllers and hubs
//! ask for.
//!
//! Rule 0. Linux's and Windows CE's OHCI drivers map every descriptor
//! uncached (each field a bus trip), allocate one descriptor per report,
//! append to queues the controller is walking, and learn what finished from
//! the controller's "done" list in an interrupt. Here one 6 KB room holds
//! everything, in cached memory, under one rule: **the CPU never writes a
//! cache line the controller may be using.** An endpoint gets a batch of
//! [`BATCH`] report buffers at once and is written again only when the
//! controller has finished the batch or halted; lists are changed only with
//! that list stopped and a frame gone by. So no cache line has two writers,
//! nothing needs a lock, and what finished is read from the endpoint's own
//! head. The PC's `model` (feature `model`) walks the same memory as the
//! controller does and panics if the rule is broken.
//!
//! Nothing here touches a board power pin: port power on this controller is
//! set to "always on" (`NPS`), and whether the X51v puts 5 V on its
//! connector is not known (ADR-0033 P-S0).

#![cfg_attr(not(any(test, feature = "model")), no_std)]
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "model"))]
pub mod model;
pub mod port;
pub mod schedule;

use rp_drv_pxa_udc::unplug::uhc as reg;
use rp_hal_api::RegisterBus;
use schedule::{Want, cost_us, log2_of, plan};

/// The controller's further registers and bits (OHCI 1.0a chapter 7), beside
/// the ones the unplug sequence proved ([`rp_drv_pxa_udc::unplug::uhc`]).
pub mod ohci {
    /// `HcInterruptStatus` (write 1 to clear).
    pub const INT_STATUS: usize = 0x0C;
    /// `HcInterruptEnable` (write 1 to set).
    pub const INT_ENABLE: usize = 0x10;
    /// `HcControlHeadED`.
    pub const CONTROL_HEAD: usize = 0x20;
    /// `HcFmInterval`.
    pub const FM_INTERVAL: usize = 0x34;
    /// `HcFmNumber`: the frame, 16 bits.
    pub const FM_NUMBER: usize = 0x3C;
    /// `HcPeriodicStart`.
    pub const PERIODIC_START: usize = 0x40;
    /// `HcRhPortStatus` of port 1; the others follow.
    pub const RH_PORT1: usize = 0x54;

    /// `HcControl.PLE`: walk the interrupt lists.
    pub const PLE: u32 = 1 << 2;
    /// `HcControl.CLE`: walk the control list.
    pub const CLE: u32 = 1 << 4;
    /// `HcControl.HCFS`.
    pub const HCFS: u32 = 3 << 6;
    /// `HcCommandStatus.CLF`: the control list has something to do.
    pub const CLF: u32 = 1 << 1;
    /// Interrupts: a descriptor finished.
    pub const WDH: u32 = 1 << 1;
    /// Interrupts: the controller failed (a bus error).
    pub const UE: u32 = 1 << 4;
    /// Interrupts: a root port changed.
    pub const RHSC: u32 = 1 << 6;
    /// Interrupts: the master switch.
    pub const MIE: u32 = 1 << 31;

    /// 12,000 bit times a frame, and the largest full-speed packet run that
    /// still fits (6/7 of it less the overhead). The controller resets the
    /// second to 0, which would let no full-speed transfer start.
    pub const FM_INTERVAL_VALUE: u32 = 0x2778 << 16 | 0x2EDF;
    /// Interrupt endpoints go first, from 90% of the frame down.
    pub const PERIODIC_START_VALUE: u32 = 0x2A2F;

    /// Port: something is connected.
    pub const CCS: u32 = 1 << 0;
    /// Port: enabled.
    pub const PES: u32 = 1 << 1;
    /// Port: reset under way.
    pub const PRS: u32 = 1 << 4;
    /// Port: the device is low speed.
    pub const LSDA: u32 = 1 << 9;
    /// Port: the connection changed (write 1 to clear).
    pub const CSC: u32 = 1 << 16;
    /// Port: every change bit.
    pub const CHANGES: u32 = 0x1F << 16;
}

/// Interrupt endpoints at once: a hub, and seven more.
pub const PIPES: usize = 8;
/// Reports queued for an endpoint at a time.
pub const BATCH: usize = 7;
/// The largest interrupt packet (USB's own limit at full speed).
pub const PACKET: usize = 64;
/// The longest control transfer's data.
pub const CONTROL_DATA: usize = 1024;
/// A cache line: what each writer owns whole.
pub const LINE: usize = 32;

/// Where things are in the room (bytes).
pub mod room {
    use super::{BATCH, CONTROL_DATA, LINE, PACKET, PIPES};
    /// The communication area (256 bytes; the controller writes only its
    /// second half).
    pub const HCCA: usize = 0;
    /// Report buffers: 64-byte aligned, so none crosses a 4 KB page.
    pub const REPORTS: usize = 256;
    /// The control endpoint, a line.
    pub const CONTROL_ED: usize = REPORTS + PIPES * BATCH * PACKET;
    /// The interrupt endpoints, a line each.
    pub const PIPE_ED: usize = CONTROL_ED + LINE;
    /// Each endpoint's batch and its end mark.
    pub const PIPE_TD: usize = PIPE_ED + PIPES * LINE;
    /// The control transfer's descriptors and its end mark.
    pub const CONTROL_TD: usize = PIPE_TD + PIPES * (BATCH + 1) * 16;
    /// The control transfer's SETUP packet, a line.
    pub const SETUP: usize = CONTROL_TD + 4 * 16;
    /// The control transfer's data.
    pub const DATA: usize = SETUP + LINE;
    /// All of it.
    pub const SIZE: usize = DATA + CONTROL_DATA;
    const _: () = assert!(
        PIPE_TD.is_multiple_of(LINE)
            && CONTROL_TD.is_multiple_of(LINE)
            && DATA.is_multiple_of(LINE)
    );
}

/// The room shared with the controller: [`room::SIZE`] bytes of RAM, 256-byte
/// aligned, used by nothing else.
pub trait Memory {
    /// The room's address as the controller sees it.
    fn bus(&self) -> u32;
    /// Reads words from byte `at` (word aligned) as they are in RAM now, not
    /// in the CPU's cache.
    fn read(&mut self, at: usize, out: &mut [u32]);
    /// Writes whole cache lines from byte `at`, in RAM when it returns.
    fn write(&mut self, at: usize, words: &[u32]);
}

/// Why a transfer failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    /// The device refused it (STALL).
    Stall,
    /// Nothing answered, three times: unplugged, or a dead device.
    NoAnswer,
    /// Answers came damaged (CRC, bit stuffing, toggle), three times.
    Garbled,
    /// More came than was asked for.
    Overrun,
    /// It never finished in its time (a device that says "not yet" for ever).
    Timeout,
}

fn fault(cc: u32) -> Fault {
    match cc {
        4 => Fault::Stall,
        5 => Fault::NoAnswer,
        8 | 12 => Fault::Overrun,
        _ => Fault::Garbled,
    }
}

/// Where a control transfer goes: the device's default endpoint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target {
    /// Its address (0 before it has one).
    pub address: u8,
    /// Low speed.
    pub low_speed: bool,
    /// Its largest packet (8 until known).
    pub packet: u8,
}

/// An interrupt IN endpoint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Endpoint {
    /// The device's address.
    pub address: u8,
    /// The endpoint's number (1-15).
    pub number: u8,
    /// Low speed.
    pub low_speed: bool,
    /// Its largest packet (1-64).
    pub packet: u8,
    /// How often it wants asking, ms.
    pub interval_ms: u8,
}

/// A root port, as read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PortState {
    /// Something pulls a data line up. On the X51v that may be its own
    /// hard-wired pull-up (docs/hw/udc.md): a sign, not proof.
    pub connected: bool,
    /// The port passes traffic.
    pub enabled: bool,
    /// What is there is low speed.
    pub low_speed: bool,
    /// The connection changed since [`Uhc::clear_changes`].
    pub changed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PipeState {
    /// Not in the lists yet, or halted and asked for again meanwhile: armed
    /// with this toggle when the lists are next built.
    Fresh(bool),
    /// The controller has its batch; the toggle it was armed with.
    Armed(bool),
    /// Halted, its fault told.
    Halted,
}

#[derive(Clone, Copy, Debug)]
struct Pipe {
    ep: Endpoint,
    state: PipeState,
    /// Reports taken from this batch.
    taken: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Control {
    Idle,
    Busy {
        until_ms: u32,
        /// The descriptor before the end mark.
        last: u8,
        /// Data asked for.
        len: u16,
    },
    /// Given up: the controller may still use its memory this frame.
    Stopping {
        frame: u16,
        tell: bool,
    },
}

const TD_ROUND: u32 = 1 << 18;
const TD_SETUP: u32 = 0;
const TD_OUT: u32 = 1 << 19;
const TD_IN: u32 = 2 << 19;
const TD_QUIET: u32 = 7 << 21;
const TD_DATA0: u32 = 2 << 24;
const TD_DATA1: u32 = 3 << 24;
/// A descriptor the controller has not finished.
const TD_NEW: u32 = 0xF << 28;
const ED_IN: u32 = 2 << 11;
const HALTED: u32 = 1;
const CARRY: u32 = 2;
/// Port resets driven one after another: this controller times one at 10 ms,
/// and USB asks a root port for 50.
const RESETS: u8 = 5;

/// The controller, its port and its room.
pub struct Uhc<B, M> {
    bus: B,
    mem: M,
    port: usize,
    pipes: [Option<Pipe>; PIPES],
    /// The interrupt lists are stopped since this frame, to be built again.
    relink: Option<u16>,
    control: Control,
    resets: u8,
}

impl<B: RegisterBus, M: Memory> Uhc<B, M> {
    /// The controller with root port `port` (1-3), not started.
    pub fn new(bus: B, mem: M, port: usize) -> Self {
        Self {
            bus,
            mem,
            port: ohci::RH_PORT1 + 4 * (port.clamp(1, 3) - 1),
            pipes: [None; PIPES],
            relink: None,
            control: Control::Idle,
            resets: 0,
        }
    }

    /// The register window and the room back, for the next owner.
    pub fn release(self) -> (B, M) {
        (self.bus, self.mem)
    }

    /// Brings the controller up from reset, as measured on the X51v (the
    /// unplug sequence), with every list off and no interrupt enabled. Its
    /// clock is on. False when it doesn't come out of reset.
    pub fn start(&mut self, delay_us: &mut dyn FnMut(u32)) -> bool {
        self.pipes = [None; PIPES];
        self.relink = None;
        self.control = Control::Idle;
        self.resets = 0;
        let hr = self.bus.read32(reg::UHCHR);
        self.bus.write32(reg::UHCHR, hr | reg::FHR);
        delay_us(20);
        self.bus.write32(reg::UHCHR, hr & !reg::FHR);
        let awake = hr & !(reg::FHR | reg::SSE | reg::SSEP);
        self.bus.write32(reg::UHCHR, awake | reg::FSBIR);
        let mut spins = 0;
        while self.bus.read32(reg::UHCHR) & reg::FSBIR != 0 {
            if spins == 1000 {
                return false;
            }
            delay_us(10);
            spins += 1;
        }
        self.bus.write32(reg::INT_DISABLE, 0xFFFF_FFFF);
        let zero = [0u32; LINE / 4];
        for at in (0..256).step_by(LINE) {
            self.mem.write(room::HCCA + at, &zero);
        }
        self.write_ed(room::CONTROL_ED, 0, self.at(room::CONTROL_TD), 0);
        self.bus.write32(reg::HCCA, self.at(room::HCCA));
        self.bus
            .write32(ohci::CONTROL_HEAD, self.at(room::CONTROL_ED));
        let da = self.bus.read32(reg::RH_DESC_A);
        self.bus.write32(reg::RH_DESC_A, da | reg::NPS);
        self.bus.write32(reg::CONTROL, reg::OPERATIONAL);
        self.bus.write32(ohci::FM_INTERVAL, ohci::FM_INTERVAL_VALUE);
        self.bus
            .write32(ohci::PERIODIC_START, ohci::PERIODIC_START_VALUE);
        self.bus.write32(self.port, reg::SET_PORT_POWER);
        true
    }

    /// Stops the controller and holds it in reset: when this returns it
    /// writes no memory.
    pub fn stop(&mut self, delay_us: &mut dyn FnMut(u32)) {
        self.bus.write32(reg::INT_DISABLE, 0xFFFF_FFFF);
        self.bus.write32(reg::CONTROL, 0);
        self.bus.write32(reg::COMMAND, reg::HCR);
        delay_us(100);
        let hr = self.bus.read32(reg::UHCHR);
        self.bus.write32(reg::UHCHR, hr | reg::FHR);
        self.pipes = [None; PIPES];
        self.relink = None;
        self.control = Control::Idle;
    }

    /// Whether the controller still runs: false after a bus error, or when
    /// something else reset it. Stop and start it then.
    pub fn healthy(&mut self) -> bool {
        self.bus.read32(ohci::INT_STATUS) & ohci::UE == 0
            && self.bus.read32(reg::CONTROL) & ohci::HCFS == reg::OPERATIONAL
    }

    /// Interrupts for finished transfers and port changes, on or off.
    pub fn set_interrupts(&mut self, on: bool) {
        let bits = ohci::MIE | ohci::WDH | ohci::RHSC | ohci::UE;
        let to = if on {
            ohci::INT_ENABLE
        } else {
            reg::INT_DISABLE
        };
        self.bus.write32(to, bits);
    }

    /// Clears what raised the interrupt (not a failure: [`Self::healthy`]
    /// reads that).
    pub fn ack(&mut self) {
        let s = self.bus.read32(ohci::INT_STATUS);
        self.bus.write32(ohci::INT_STATUS, s & !ohci::UE);
    }

    // ------------------------------------------------------------ the port

    /// The root port now.
    pub fn port(&mut self) -> PortState {
        let s = self.bus.read32(self.port);
        PortState {
            connected: s & ohci::CCS != 0,
            enabled: s & ohci::PES != 0,
            low_speed: s & ohci::LSDA != 0,
            changed: s & ohci::CSC != 0,
        }
    }

    /// Forgets the port's changes.
    pub fn clear_changes(&mut self) {
        self.bus.write32(self.port, ohci::CHANGES);
    }

    /// Starts resetting what is on the port: ask [`Self::resetting`] until
    /// it says no.
    pub fn reset_port(&mut self) {
        self.resets = RESETS;
        self.bus.write32(self.port, reg::SET_PORT_RESET);
    }

    /// Whether the port's reset is still under way.
    pub fn resetting(&mut self) -> bool {
        if self.resets > 0 && self.bus.read32(self.port) & ohci::PRS == 0 {
            self.resets -= 1;
            if self.resets > 0 {
                self.bus.write32(self.port, reg::SET_PORT_RESET);
            }
        }
        self.resets > 0
    }

    // ------------------------------------------------------------ memory

    fn at(&self, offset: usize) -> u32 {
        self.mem.bus().wrapping_add(offset as u32)
    }

    fn frame(&mut self) -> u16 {
        self.bus.read32(ohci::FM_NUMBER) as u16
    }

    /// Whether the frame in which a list was stopped is over.
    fn passed(&mut self, since: u16) -> bool {
        self.frame().wrapping_sub(since) >= 2
    }

    fn write_ed(&mut self, at: usize, word: u32, tail: u32, next: u32) {
        self.mem.write(at, &[word, tail, tail, next, 0, 0, 0, 0]);
    }

    fn lists(&mut self, set: u32, clear: u32) {
        let c = self.bus.read32(reg::CONTROL);
        if (c | set) & !clear != c {
            self.bus.write32(reg::CONTROL, (c | set) & !clear);
        }
    }

    // ------------------------------------------------------------ control

    /// Whether a control transfer can be given now.
    #[must_use]
    pub fn control_free(&self) -> bool {
        self.control == Control::Idle
    }

    /// Gives the controller a control transfer: `setup`, then its data
    /// (`send` when it goes out; the length in `setup` when it comes in, cut
    /// to [`CONTROL_DATA`]), done within `ms` or given up. False when one is
    /// under way or `send` doesn't fit.
    pub fn control(
        &mut self,
        to: Target,
        mut setup: [u8; 8],
        send: &[u8],
        now_ms: u32,
        ms: u32,
    ) -> bool {
        if self.control != Control::Idle || send.len() > CONTROL_DATA {
            return false;
        }
        let input = setup[0] & 0x80 != 0;
        let len = if input {
            u16::from_le_bytes([setup[6], setup[7]]).min(CONTROL_DATA as u16)
        } else {
            send.len() as u16
        };
        setup[6..].copy_from_slice(&len.to_le_bytes());
        let mut line = [0u32; LINE / 4];
        line[0] = u32::from_le_bytes([setup[0], setup[1], setup[2], setup[3]]);
        line[1] = u32::from_le_bytes([setup[4], setup[5], setup[6], setup[7]]);
        self.mem.write(room::SETUP, &line);
        for (i, part) in send.chunks(LINE).enumerate() {
            let mut line = [0u32; LINE / 4];
            for (j, b) in part.iter().enumerate() {
                line[j / 4] |= u32::from(*b) << (8 * (j % 4));
            }
            self.mem.write(room::DATA + i * LINE, &line);
        }
        let td = |i: u32| self.at(room::CONTROL_TD) + 16 * i;
        let (setup_at, data_at) = (self.at(room::SETUP), self.at(room::DATA));
        let mut t = [0u32; 16];
        t[..4].copy_from_slice(&[
            TD_NEW | TD_DATA0 | TD_QUIET | TD_SETUP,
            setup_at,
            td(1),
            setup_at + 7,
        ]);
        let mut last = 1;
        if len > 0 {
            let dir = if input { TD_IN } else { TD_OUT };
            t[4..8].copy_from_slice(&[
                TD_NEW | TD_DATA1 | TD_QUIET | TD_ROUND | dir,
                data_at,
                td(2),
                data_at + u32::from(len) - 1,
            ]);
            last = 2;
        }
        // the status stage goes the other way
        let dir = if input && len > 0 { TD_OUT } else { TD_IN };
        t[4 * last..][..4].copy_from_slice(&[TD_NEW | TD_DATA1 | dir, 0, td(3), 0]);
        self.mem.write(room::CONTROL_TD, &t);
        self.aim_control(to);
        self.lists(ohci::CLE, 0);
        self.bus.write32(reg::COMMAND, ohci::CLF);
        self.control = Control::Busy {
            until_ms: now_ms.wrapping_add(ms),
            last: last as u8,
            len,
        };
        true
    }

    fn aim_control(&mut self, to: Target) {
        let word = u32::from(to.address & 0x7F)
            | u32::from(to.low_speed) << 13
            | u32::from(to.packet) << 16;
        self.point_control(word);
    }

    fn point_control(&mut self, word: u32) {
        let td = self.at(room::CONTROL_TD);
        self.mem
            .write(room::CONTROL_ED, &[word, td + 48, td, 0, 0, 0, 0, 0]);
    }

    /// What became of the control transfer: `None` while it runs (or when
    /// there is none), else the bytes of data moved ([`Self::data`] reads
    /// them) or why it failed.
    pub fn control_done(&mut self, now_ms: u32) -> Option<Result<usize, Fault>> {
        let (until_ms, last, len) = match self.control {
            Control::Idle => return None,
            Control::Stopping { frame, tell } => {
                if self.passed(frame) {
                    self.control = Control::Idle;
                    return tell.then_some(Err(Fault::Timeout));
                }
                return None;
            }
            Control::Busy {
                until_ms,
                last,
                len,
            } => (until_ms, usize::from(last), len),
        };
        let mut ed = [0u32; 4];
        self.mem.read(room::CONTROL_ED, &mut ed);
        let mut t = [0u32; 12];
        self.mem.read(room::CONTROL_TD, &mut t);
        let cc = |i: usize| t[4 * i] >> 28;
        let end = ed[2] & !0xF == ed[1] & !0xF;
        if ed[2] & HALTED != 0 {
            // (a fault not in memory yet comes with the next look)
            if let Some(i) = (0..=last).find(|&i| !matches!(cc(i), 0 | 0xF)) {
                self.control = Control::Idle;
                return Some(Err(fault(cc(i))));
            }
        } else if end && (0..=last).all(|i| cc(i) == 0) {
            self.control = Control::Idle;
            let left = t[5];
            let moved = match last {
                1 => 0,
                _ if left == 0 => usize::from(len),
                _ => (left.wrapping_sub(self.at(room::DATA)) as usize).min(usize::from(len)),
            };
            return Some(Ok(moved));
        } else if end && cc(0) == 0xF {
            // the controller wrote its old head back over the new one
            // (docs/hw/uhc.md): nothing was started, so say it again
            self.point_control(ed[0]);
        }
        if now_ms.wrapping_sub(until_ms) as i32 >= 0 {
            self.give_up(true);
        } else {
            self.bus.write32(reg::COMMAND, ohci::CLF);
        }
        None
    }

    /// Drops the control transfer under way: nothing is told of it.
    pub fn cancel_control(&mut self) {
        match self.control {
            Control::Busy { .. } => self.give_up(false),
            Control::Stopping { frame, .. } => {
                self.control = Control::Stopping { frame, tell: false };
            }
            Control::Idle => {}
        }
    }

    fn give_up(&mut self, tell: bool) {
        self.lists(0, ohci::CLE);
        let frame = self.frame();
        self.control = Control::Stopping { frame, tell };
    }

    /// The last control transfer's data, from `at`.
    pub fn data(&mut self, at: usize, out: &mut [u8]) {
        self.bytes(room::DATA + at, out);
    }

    fn bytes(&mut self, at: usize, out: &mut [u8]) {
        let mut at = at;
        let mut out = out;
        while !out.is_empty() && at < room::SIZE {
            let mut line = [0u32; LINE / 4];
            let base = at & !(LINE - 1);
            self.mem.read(base, &mut line);
            let n = (base + LINE - at).min(out.len());
            let (now, later) = out.split_at_mut(n);
            for (i, b) in now.iter_mut().enumerate() {
                let k = at - base + i;
                *b = (line[k / 4] >> (8 * (k % 4))) as u8;
            }
            out = later;
            at += n;
        }
    }

    // ------------------------------------------------------------ interrupt

    fn wants(&self, more: Option<Endpoint>) -> [Option<Want>; PIPES] {
        let want = |e: Endpoint| Want {
            log2: log2_of(e.interval_ms),
            us: cost_us(u16::from(e.packet), e.low_speed),
        };
        let mut w = self.pipes.map(|p| p.map(|p| want(p.ep)));
        if let (Some(e), Some(slot)) = (more, w.iter_mut().find(|s| s.is_none())) {
            *slot = Some(want(e));
        }
        w
    }

    /// Starts asking `ep` for reports. `None` when every pipe is taken, the
    /// frame has no time left for it, or the endpoint makes no sense.
    pub fn open(&mut self, ep: Endpoint) -> Option<u8> {
        if !(1..=PACKET as u8).contains(&ep.packet) || !(1..=15).contains(&ep.number) {
            return None;
        }
        let slot = self.pipes.iter().position(Option::is_none)?;
        plan(&self.wants(Some(ep)))?;
        self.pipes[slot] = Some(Pipe {
            ep,
            state: PipeState::Fresh(false),
            taken: 0,
        });
        self.unlink();
        Some(slot as u8)
    }

    /// Stops asking: the pipe is free at once, and its memory once the
    /// controller has left it.
    pub fn close(&mut self, pipe: u8) {
        if let Some(p) = self.pipes.get_mut(usize::from(pipe)) {
            *p = None;
            self.unlink();
        }
    }

    /// Asks a halted endpoint again: from DATA0 after its halt was cleared
    /// (`cleared`), or from where it was after a line error.
    pub fn restart(&mut self, pipe: u8, cleared: bool) {
        let i = usize::from(pipe);
        let Some(Some(p)) = self.pipes.get(i).copied() else {
            return;
        };
        if p.state != PipeState::Halted {
            return;
        }
        let mut ed = [0u32; 4];
        self.mem.read(room::PIPE_ED + i * LINE, &mut ed);
        let carry = !cleared && ed[2] & CARRY != 0;
        if self.relink.is_some() {
            self.set(i, PipeState::Fresh(carry));
        } else {
            self.arm(i, carry, ed[3]);
        }
    }

    fn set(&mut self, i: usize, state: PipeState) {
        if let Some(p) = &mut self.pipes[i] {
            p.state = state;
            p.taken = 0;
        }
    }

    /// Stops the interrupt lists for a change.
    fn unlink(&mut self) {
        self.lists(0, ohci::PLE);
        self.relink = Some(self.frame());
    }

    /// Work with no transfer of its own: builds the interrupt lists again
    /// once the controller has left them. Call it each pass.
    pub fn poll(&mut self) {
        let Some(since) = self.relink else {
            return;
        };
        if !self.passed(since) {
            return;
        }
        self.relink = None;
        let Some(plan) = plan(&self.wants(None)) else {
            return;
        };
        let ed = |i: Option<u8>| i.map_or(0, |i| self.at(room::PIPE_ED + usize::from(i) * LINE));
        let heads = plan.heads.map(ed);
        let next = plan.next.map(ed);
        for (i, &next) in next.iter().enumerate() {
            match self.pipes[i].map(|p| p.state) {
                Some(PipeState::Fresh(carry)) => self.arm(i, carry, next),
                Some(_) => {
                    let at = room::PIPE_ED + i * LINE;
                    let mut line = [0u32; LINE / 4];
                    self.mem.read(at, &mut line);
                    line[3] = next;
                    self.mem.write(at, &line);
                }
                None => {}
            }
        }
        self.mem.write(room::HCCA, &heads);
        if self.pipes.iter().any(Option::is_some) {
            self.lists(ohci::PLE, 0);
        }
    }

    fn report_at(i: usize, k: usize) -> usize {
        room::REPORTS + (i * BATCH + k) * PACKET
    }

    /// Gives pipe `i` a whole new batch. Only when the controller is done
    /// with the last one, halted, or the lists are stopped.
    fn arm(&mut self, i: usize, carry: bool, next: u32) {
        let Some(p) = self.pipes[i] else {
            return;
        };
        let td = self.at(room::PIPE_TD) + (i * (BATCH + 1) * 16) as u32;
        let mut t = [0u32; 4 * (BATCH + 1)];
        for k in 0..BATCH {
            let buf = self.at(Self::report_at(i, k));
            t[4 * k..][..4].copy_from_slice(&[
                TD_NEW | TD_IN | TD_ROUND,
                buf,
                td + 16 * (k as u32 + 1),
                buf + u32::from(p.ep.packet) - 1,
            ]);
        }
        self.mem.write(room::PIPE_TD + i * (BATCH + 1) * 16, &t);
        self.point(i, p.ep, carry, next);
        self.set(i, PipeState::Armed(carry));
    }

    fn point(&mut self, i: usize, ep: Endpoint, carry: bool, next: u32) {
        let td = self.at(room::PIPE_TD) + (i * (BATCH + 1) * 16) as u32;
        let word = u32::from(ep.address & 0x7F)
            | u32::from(ep.number) << 7
            | ED_IN
            | u32::from(ep.low_speed) << 13
            | u32::from(ep.packet) << 16;
        let head = td | if carry { CARRY } else { 0 };
        self.mem.write(
            room::PIPE_ED + i * LINE,
            &[word, td + 16 * BATCH as u32, head, next, 0, 0, 0, 0],
        );
    }

    /// The next report from `pipe`, in order: its bytes in `out` and how
    /// many, or why the endpoint halted (then [`Self::restart`] or
    /// [`Self::close`] it). `None` when nothing new came.
    pub fn take(&mut self, pipe: u8, out: &mut [u8; PACKET]) -> Option<Result<usize, Fault>> {
        let i = usize::from(pipe);
        let p = (*self.pipes.get(i)?)?;
        let PipeState::Armed(armed) = p.state else {
            return None;
        };
        let mut ed = [0u32; 4];
        self.mem.read(room::PIPE_ED + i * LINE, &mut ed);
        let td = room::PIPE_TD + i * (BATCH + 1) * 16;
        // the controller's place in the batch; anywhere else is not ours
        let done = ((ed[2] & !0xF).wrapping_sub(self.at(td)) / 16).min(BATCH as u32) as usize;
        let k = usize::from(p.taken);
        if k < done {
            let mut t = [0u32; 4];
            self.mem.read(td + 16 * k, &mut t);
            let cc = t[0] >> 28;
            if cc == 0 {
                let at = Self::report_at(i, k);
                let n = if t[1] == 0 {
                    usize::from(p.ep.packet)
                } else {
                    (t[1].wrapping_sub(self.at(at)) as usize).min(usize::from(p.ep.packet))
                };
                self.bytes(at, &mut out[..n]);
                if let Some(p) = &mut self.pipes[i] {
                    p.taken += 1;
                }
                return Some(Ok(n));
            }
            if ed[2] & HALTED != 0 && k + 1 == done && cc != 0xF {
                self.set(i, PipeState::Halted);
                return Some(Err(fault(cc)));
            }
            if k == 0 && done == BATCH && cc == 0xF && self.relink.is_none() {
                // the controller wrote its old head back over the new one
                self.point(i, p.ep, armed, ed[3]);
            }
        } else if done == BATCH && self.relink.is_none() {
            self.arm(i, ed[2] & CARRY != 0, ed[3]);
        }
        None
    }
}

#[cfg(test)]
mod tests;
