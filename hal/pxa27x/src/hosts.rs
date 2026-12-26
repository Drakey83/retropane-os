//! O5 P6 (ADR-0016 decision 5, docs/design/app-processes.md "P6: a host is
//! a domain"): each driver class's devices in an ARM domain of their own,
//! closed to every thread, opened for a thread by its first touch in a unit
//! of work (the domain fault, [`fault`]) and closed at the unit's end
//! ([`close`]).
//!
//! Rule 0: Windows Mobile ran every driver in one process that reached every
//! device; Linux lets any driver write any register; MINIX 3 and its kind
//! pay a message a request for a process per driver. Ours tags each class's
//! device megabytes with a domain and opens it in one register write, in
//! the abort handler, the first time a thread touches that class in a unit
//! of work: a register access costs nothing (a check in every access cost
//! the OS 44 KB of code, measured), an opening one abort (a few us), and a
//! touch of a host the thread isn't granted faults.
//!
//! P6a (this) is permissive: any thread may open any host, and each
//! thread's first opening of each host is recorded ([`Strays`]), so a run's
//! log is the table of grants P6b enforces (R847).

/// A driver class: its devices share one domain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Host {
    /// The SD card's controller and the CF card's socket.
    Storage = 0,
    /// The 2700G's registers, the LCD controller, the keypad, the SSPs (the
    /// touch screen's).
    Input = 1,
    /// I2S and AC97.
    Audio = 2,
    /// The UARTs (Bluetooth's), USB, Wi-Fi's socket.
    Radios = 3,
    /// The PWMs (the backlight) and I2C.
    Power = 4,
    /// Not a device: the room of a program the shell calls (os-slim F5:
    /// the music decoders, from its loop and its sound thread), open only
    /// for the length of a call ([`open_for`], then [`shut`]), never by a
    /// fault, so no app the shell calls meanwhile reaches its memory.
    Program = 5,
}

/// How many hosts.
pub const HOSTS: usize = 6;

/// The hosts, in order.
pub const ALL: [Host; HOSTS] = [
    Host::Storage,
    Host::Input,
    Host::Audio,
    Host::Radios,
    Host::Power,
    Host::Program,
];

/// The first host's domain (Game Mode's processes keep 2-8; 9-13 the
/// devices' hosts, 14 [`Host::Program`]'s room, 15 parked). The hosts
/// started at 10, with 2-9 the processes', until the program's room took
/// a domain (os-slim F5): a port runs one or two processes, and the eighth
/// would only be parked, as the 63rd always was.
pub const FIRST_DOMAIN: u32 = 9;

impl Host {
    /// Its ARM domain.
    #[must_use]
    pub const fn domain(self) -> u32 {
        FIRST_DOMAIN + self as u32
    }

    /// Its domain's bits in the DACR, as a client.
    #[must_use]
    pub const fn bits(self) -> u32 {
        0b01 << (2 * self.domain())
    }

    /// Its name, for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Storage => "storage",
            Self::Input => "display and input",
            Self::Audio => "audio",
            Self::Radios => "connectivity",
            Self::Power => "power",
            Self::Program => "a program's room",
        }
    }
}

/// Every host's domain bits.
pub const HOST_MASK: u32 = {
    let mut m = 0;
    let mut i = 0;
    while i < HOSTS {
        m |= 0b11 << (2 * (FIRST_DOMAIN + i as u32));
        i += 1;
    }
    m
};

/// The host of the device at physical address `phys`, by its megabyte;
/// `None` for RAM and for the units every class shares, which stay the
/// kernel's (DMA, interrupts, the OS timer, GPIO, clocks, the power
/// manager, the memory controller, the CPLD, the 2700G's memory).
#[must_use]
pub const fn of_phys(phys: u32) -> Option<Host> {
    match phys >> 20 {
        // SD/MMC; CF in socket 1 (attribute, common)
        0x411 | 0x380 | 0x3C0 => Some(Host::Storage),
        // 2700G registers, LCD controller, keypad, SSP1-3
        0x0FF | 0x440 | 0x415 | 0x410 | 0x417 | 0x419 => Some(Host::Input),
        // I2S, AC97
        0x404 | 0x405 => Some(Host::Audio),
        // FFUART, BTUART, STUART, USB client, USB host, Wi-Fi in socket 0
        0x401 | 0x402 | 0x407 | 0x406 | 0x4C0 | 0x280 | 0x2C0 => Some(Host::Radios),
        // PWM0/2, PWM1/3, I2C
        0x40B | 0x40C | 0x403 => Some(Host::Power),
        _ => None,
    }
}

/// The host of a device address as a handle holds it: physical (the
/// bring-up map) or the kernel map's window over it
/// ([`crate::devmap::KERNEL_WINDOWS`]).
#[must_use]
pub const fn of_addr(addr: usize) -> Option<Host> {
    let a = addr as u32;
    let w = crate::devmap::KERNEL_WINDOWS;
    let mut i = 0;
    while i < w.len() {
        if a >= w[i].virt && a - w[i].virt < w[i].len {
            return of_phys(w[i].phys + (a - w[i].virt));
        }
        i += 1;
    }
    of_phys(a)
}

/// The DACR bits a handle at `addr` opens (0: the kernel's, nothing to
/// open).
#[must_use]
pub const fn bits_of(addr: usize) -> u32 {
    match of_addr(addr) {
        Some(h) => h.bits(),
        None => 0,
    }
}

/// Open hosts' DACR bits as a byte (bit `i`: host `i`), as a thread's
/// record keeps them (255 threads: 255 bytes, not 1 KB of words).
#[must_use]
pub const fn pack(bits: u32) -> u8 {
    let mut b = 0;
    let mut i = 0;
    while i < HOSTS {
        if bits & ALL[i].bits() != 0 {
            b |= 1 << i;
        }
        i += 1;
    }
    b
}

/// [`pack`] undone.
#[must_use]
pub const fn unpack(b: u8) -> u32 {
    let mut bits = 0;
    let mut i = 0;
    while i < HOSTS {
        if b & (1 << i) != 0 {
            bits |= ALL[i].bits();
        }
        i += 1;
    }
    bits
}

/// The host whose domain is `domain`.
#[must_use]
pub const fn of_domain(domain: u32) -> Option<Host> {
    match domain.wrapping_sub(FIRST_DOMAIN) {
        0 => Some(Host::Storage),
        1 => Some(Host::Input),
        2 => Some(Host::Audio),
        3 => Some(Host::Radios),
        4 => Some(Host::Power),
        5 => Some(Host::Program),
        _ => None,
    }
}

/// [`Stray::who`] for an opening from an interrupt handler.
pub const IN_IRQ: u8 = 0xFF;

/// A thread's grant that holds every host (the shell's loop, and any
/// thread not given one: P6b grants only the helpers it spawns).
pub const ALL_HOSTS: u8 = 0xFF;

/// Threads a grant is kept for (the kernel's slots; any past them hold
/// every host).
pub const GRANTED_THREADS: usize = 16;

/// Whether `host` lies outside `grants` (bit `i` [`ALL`]`[i]`): a touch
/// P6b refuses, or (on the X51v) lets through and counts. An interrupt
/// handler's ([`IN_IRQ`]) never is: it runs under whichever thread it cut.
#[must_use]
pub const fn outside(who: u8, grants: u8, host: Host) -> bool {
    if matches!(host, Host::Program) {
        // never to an interrupt handler
        return who == IN_IRQ || grants & (1 << host as u8) == 0;
    }
    who != IN_IRQ && grants & (1 << host as u8) == 0
}

/// A thread's openings of a host: the first's place in the code and
/// address, and how many times.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stray {
    /// The touching instruction.
    pub pc: u32,
    /// The address touched (the first time).
    pub addr: u32,
    /// The host's index in [`ALL`].
    pub host: u8,
    /// The thread's index ([`IN_IRQ`]: an interrupt handler's).
    pub who: u8,
    /// Its openings.
    pub count: u32,
}

/// Rows at most (a full table counts the rest in [`Strays::more`]).
pub const STRAYS: usize = 16;

/// The openings: each thread and host once, counted.
pub struct Strays {
    rows: [Stray; STRAYS],
    n: usize,
    /// Touches from places past the table's room.
    pub more: u32,
    /// Rows said already ([`Strays::new_since`]).
    said: usize,
}

impl Default for Strays {
    fn default() -> Self {
        Self::new()
    }
}

impl Strays {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rows: [Stray {
                pc: 0,
                addr: 0,
                host: 0,
                who: 0,
                count: 0,
            }; STRAYS],
            n: 0,
            more: 0,
            said: 0,
        }
    }

    /// Thread `who` opened `host` by a touch at `pc` of `addr`: whether
    /// it is the thread's first of that host.
    pub fn note(&mut self, who: u8, pc: u32, addr: u32, host: Host) -> bool {
        let hi = host as u8;
        if let Some(r) = self.rows[..self.n]
            .iter_mut()
            .find(|r| r.who == who && r.host == hi)
        {
            r.count = r.count.saturating_add(1);
            return false;
        }
        if self.n == STRAYS {
            self.more = self.more.saturating_add(1);
            return false;
        }
        self.rows[self.n] = Stray {
            pc,
            addr,
            host: hi,
            who,
            count: 1,
        };
        self.n += 1;
        true
    }

    /// Every row.
    #[must_use]
    pub fn rows(&self) -> &[Stray] {
        &self.rows[..self.n]
    }

    /// The rows recorded since this was last asked.
    pub fn new_since(&mut self) -> &[Stray] {
        let from = self.said;
        self.said = self.n;
        &self.rows[from..self.n]
    }
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
mod target {
    use super::{ALL_HOSTS, GRANTED_THREADS, HOST_MASK, Host, IN_IRQ, Stray, Strays};

    /// 1 once the hosts are on (the kernel's map tags their devices and the
    /// abort handler asks [`fault`]).
    static mut LIVE: u32 = 0;
    /// Whether a thread may open any host (P6a); P6b's grants after (R847).
    static mut LAX: bool = true;
    /// The running thread's open hosts (DACR bits): opened by its touches
    /// since its unit of work began.
    static mut OPEN: u32 = 0;
    /// The running thread's index (the kernel's switch sets it).
    static mut WHO: u8 = 0;
    /// Hosts opened by a fault, all told.
    static mut FAULTS: u32 = 0;
    /// The last opening: pc, address, host.
    static mut LAST: Option<(u32, u32, Host)> = None;
    /// Each thread's first opening of each host.
    static mut STRAYS: Strays = Strays::new();
    /// Each thread's hosts (P6b, R847): bit `i` the host [`super::ALL`]`[i]`.
    static mut GRANTS: [u8; GRANTED_THREADS] = [ALL_HOSTS; GRANTED_THREADS];
    /// A touch outside its thread's grants refused (the emulator's wall
    /// check), not let through and counted (the X51v: a missed grant never
    /// stops the owner's device; the log grader fails the run instead).
    static mut STRICT: bool = false;
    /// Touches outside their thread's grants, and the last (who, pc,
    /// address, host).
    static mut OUTSIDE: (u32, Option<(u8, u32, u32, Host)>) = (0, None);

    /// Thread `who`'s hosts from now (P6b): `grants`, bit `i` the host
    /// [`super::ALL`]`[i]`. The kernel's spawn gives each helper its own.
    pub fn grant(who: usize, grants: u8) {
        if who < GRANTED_THREADS {
            // SAFETY: a byte written before the thread first runs.
            unsafe { core::ptr::addr_of_mut!(GRANTS[who]).write_volatile(grants) };
        }
    }

    /// Thread `who`'s grants (every host past the table).
    #[must_use]
    pub fn grants_of(who: usize) -> u8 {
        if who < GRANTED_THREADS {
            // SAFETY: a byte read.
            unsafe { core::ptr::addr_of!(GRANTS[who]).read_volatile() }
        } else {
            ALL_HOSTS
        }
    }

    /// Touches outside the grants refused from now (`true`) or counted.
    pub fn strict(on: bool) {
        // SAFETY: a byte the abort handler reads.
        unsafe { core::ptr::addr_of_mut!(STRICT).write_volatile(on) };
    }

    /// A crash's report may reach every host: a touch outside the cut
    /// thread's grants let through again. (Not volatile: an image that is
    /// never strict stores only what is there, and the compiler drops it.)
    pub fn lift() {
        // SAFETY: a byte the abort handler reads.
        unsafe {
            if core::ptr::addr_of!(STRICT).read() {
                core::ptr::addr_of_mut!(STRICT).write(false);
            }
        }
    }

    /// Touches outside their grants so far, and the last (who, pc,
    /// address, host).
    #[must_use]
    pub fn outsides() -> (u32, Option<(u8, u32, u32, Host)>) {
        // SAFETY: read under masked interrupts by the caller's log pass;
        // a torn read only mis-says one line.
        unsafe { core::ptr::addr_of!(OUTSIDE).read_volatile() }
    }

    fn open_now() -> u32 {
        // SAFETY: a word read; written by this CPU only, with the thread's
        // switches and the abort handler under masked interrupts.
        unsafe { core::ptr::addr_of!(OPEN).read_volatile() }
    }

    fn live() -> bool {
        // SAFETY: a plain word read.
        unsafe { core::ptr::addr_of!(LIVE).read_volatile() != 0 }
    }

    /// Host `h` opened for the running thread now, if it is given it
    /// (os-slim F5: a program's room for the length of its call, which a
    /// fault can't open: a user-mode fault ends the call). Whether it is
    /// open; [`close`] shuts it with the unit of work.
    pub fn open_for(h: super::Host) -> bool {
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: interrupts masked: the switch and the abort handler,
        // these words' other users, can't run meanwhile.
        let ok = unsafe {
            let who = core::ptr::addr_of!(WHO).read_volatile();
            let grants = if usize::from(who) < GRANTED_THREADS {
                core::ptr::addr_of!(GRANTS[usize::from(who)]).read_volatile()
            } else {
                super::ALL_HOSTS
            };
            let ok = !super::outside(who, grants, h);
            if ok {
                core::ptr::addr_of_mut!(OPEN).write_volatile(open_now() | h.bits());
                if live() {
                    crate::cpu::set_dacr(crate::cpu::dacr() | h.bits());
                }
            }
            ok
        };
        if was {
            crate::rt::irq_enable();
        }
        ok
    }

    /// Host `h` shut for the running thread (a program's call over: its room
    /// out of reach of what the thread runs next).
    pub fn shut(h: super::Host) {
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: as in `open_now`, interrupts masked.
        unsafe { core::ptr::addr_of_mut!(OPEN).write_volatile(open_now() & !h.bits()) };
        if live() {
            crate::cpu::set_dacr(crate::cpu::dacr() & !h.bits());
        }
        if was {
            crate::rt::irq_enable();
        }
    }

    /// The running thread's unit of work ended: its hosts closed (the next
    /// touch of each opens it again, by [`fault`]).
    pub fn close() {
        if open_now() == 0 {
            return;
        }
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: as in `open_now`, interrupts masked.
        unsafe { core::ptr::addr_of_mut!(OPEN).write_volatile(0) };
        if live() {
            crate::cpu::set_dacr(crate::cpu::dacr() & !HOST_MASK);
        }
        if was {
            crate::rt::irq_enable();
        }
    }

    /// The hosts on: their domains closed to every thread until it touches
    /// them; `permissive` (P6a): any thread may open any host, each first
    /// opening recorded. Call once the kernel's map tags the devices and its
    /// abort handler asks [`fault`].
    pub fn start(permissive: bool) {
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: as in `open_now`, interrupts masked.
        unsafe {
            core::ptr::addr_of_mut!(LAX).write_volatile(permissive);
            core::ptr::addr_of_mut!(LIVE).write_volatile(1);
            crate::cpu::set_dacr(
                (crate::cpu::dacr() & !HOST_MASK) | core::ptr::addr_of!(OPEN).read_volatile(),
            );
        }
        if was {
            crate::rt::irq_enable();
        }
    }

    /// Whether the hosts are on, and permissive.
    #[must_use]
    pub fn on() -> (bool, bool) {
        // SAFETY: a plain read.
        (live(), unsafe { core::ptr::addr_of!(LAX).read_volatile() })
    }

    /// `dacr` (a switch's, hosts aside) with the running thread's open
    /// hosts; before [`start`], with every host open.
    #[must_use]
    pub fn dacr_for(dacr: u32) -> u32 {
        if live() {
            (dacr & !HOST_MASK) | open_now()
        } else {
            dacr | (HOST_MASK & 0x5555_5555)
        }
    }

    /// A thread switch (interrupts masked) to thread `who`: the leaving
    /// thread's open hosts, to keep with it; `next`'s set (into the DACR the
    /// switch sets, `dacr` without hosts): the DACR to load.
    #[must_use]
    pub fn switch(who: u8, next: u32, dacr: u32) -> (u32, u32) {
        let mine = open_now();
        // SAFETY: the caller masks interrupts.
        unsafe {
            core::ptr::addr_of_mut!(OPEN).write_volatile(next);
            core::ptr::addr_of_mut!(WHO).write_volatile(who);
        }
        (mine, dacr_for(dacr))
    }

    /// Whether the abort came from an interrupt handler (abort mode: the
    /// SPSR is the interrupted mode's). ARM in a Thumb image too: Thumb-1
    /// has no `mrs`.
    #[instruction_set(arm::a32)]
    fn from_irq() -> bool {
        let spsr: u32;
        // SAFETY: reads the SPSR; called from the abort handler, in abort
        // mode.
        unsafe {
            core::arch::asm!("mrs {}, spsr", out(reg) spsr, options(nomem, nostack));
        }
        matches!(spsr & 0x1F, 0x11 | 0x12)
    }

    /// The abort handler's question (abort mode, interrupts masked): a
    /// domain fault (its FSR `fsr`, whose bits 7:4 name the domain: no
    /// lookup of the address) at `addr` by the instruction at `pc`. Whether it is a
    /// host's device the thread may open (P6a: any): then opened for the
    /// rest of the thread's unit, each thread's first opening of each host
    /// recorded, and the touch is retried.
    #[inline(never)]
    #[optimize(size)]
    pub fn fault(fsr: u32, pc: u32, addr: u32) -> bool {
        let (on, permissive) = on();
        let Some(h) = super::of_domain((fsr >> 4) & 0xF).filter(|_| on) else {
            return false;
        };
        // a program's room is opened by its call alone ([`open_for`]): a
        // touch of it by anything else (an app, the shell) is a fault, even
        // while touches of the devices are let through
        if h == super::Host::Program {
            return false;
        }
        // SAFETY: abort mode with interrupts masked: nothing else runs, and
        // none of these is borrowed anywhere it could be re-entered.
        unsafe {
            let who = if from_irq() {
                IN_IRQ
            } else {
                core::ptr::addr_of!(WHO).read_volatile()
            };
            (*core::ptr::addr_of_mut!(STRAYS)).note(who, pc, addr, h);
            let grants = if usize::from(who) < GRANTED_THREADS {
                core::ptr::addr_of!(GRANTS[usize::from(who)]).read_volatile()
            } else {
                ALL_HOSTS
            };
            if super::outside(who, grants, h) {
                let (n, _) = core::ptr::addr_of!(OUTSIDE).read_volatile();
                core::ptr::addr_of_mut!(OUTSIDE)
                    .write_volatile((n.saturating_add(1), Some((who, pc, addr, h))));
                if core::ptr::addr_of!(STRICT).read_volatile() {
                    return false;
                }
            }
            core::ptr::addr_of_mut!(LAST).write_volatile(Some((pc, addr, h)));
            let n = core::ptr::addr_of!(FAULTS).read_volatile();
            core::ptr::addr_of_mut!(FAULTS).write_volatile(n.wrapping_add(1));
            if !permissive {
                return false;
            }
            core::ptr::addr_of_mut!(OPEN).write_volatile(open_now() | h.bits());
        }
        crate::cpu::set_dacr(crate::cpu::dacr() | h.bits());
        true
    }

    /// Hosts opened by a fault so far, and the last opening (pc, address,
    /// host).
    #[must_use]
    pub fn faults() -> (u32, Option<(u32, u32, Host)>) {
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: interrupts masked; the abort handler, their writer, runs
        // only on a device touch, and none happens here.
        let r = unsafe {
            (
                core::ptr::addr_of!(FAULTS).read_volatile(),
                core::ptr::addr_of!(LAST).read_volatile(),
            )
        };
        if was {
            crate::rt::irq_enable();
        }
        r
    }

    /// The wall check's read of a device register (physical `phys`, under
    /// the kernel's map): what it read. Only a register whose read changes
    /// nothing (a status).
    pub fn touch(phys: u32) -> u32 {
        let at = crate::devmap::va(phys as usize);
        // SAFETY: a device register the kernel maps, read once; the caller
        // passes one whose read has no effect.
        unsafe { core::ptr::with_exposed_provenance::<u32>(at).read_volatile() }
    }

    /// The openings recorded since the last asked, given to `f`; then how
    /// many came past the table's room.
    pub fn new_strays(f: &mut dyn FnMut(&Stray)) -> u32 {
        let was = crate::rt::irqs_enabled_now();
        crate::rt::irq_disable();
        // SAFETY: interrupts masked, and nothing here touches a device: the
        // abort handler, the table's other writer, can't run meanwhile.
        let s = unsafe { &mut *core::ptr::addr_of_mut!(STRAYS) };
        for r in s.new_since() {
            f(r);
        }
        let more = s.more;
        if was {
            crate::rt::irq_enable();
        }
        more
    }
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub use target::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devmap::KERNEL_WINDOWS;

    /// Every megabyte of the kernel's device map is one host's at most, the
    /// shared units none, and a handle's host is the same by its physical
    /// address and by its window.
    #[test]
    fn every_device_megabyte_is_one_host_s_and_shared_units_none() {
        // the kernel's alone: DMA, the OS timer, interrupts, GPIO, the
        // power manager, clocks, memory controller, internal memory, SRAM,
        // the CPLD, the 2700G's memory
        for mib in [
            0x400u32, 0x40A, 0x40D, 0x40E, 0x40F, 0x413, 0x480, 0x580, 0x5C0, 0x100, 0x0C0, 0x0FE,
        ] {
            assert_eq!(of_phys(mib << 20), None, "{mib:#x}");
        }
        let mut seen = 0;
        for w in KERNEL_WINDOWS {
            let mut off = 0;
            while off < w.len {
                let by_phys = of_phys(w.phys + off);
                assert_eq!(of_addr((w.virt + off + 0x40) as usize), by_phys);
                assert_eq!(of_addr((w.phys + off + 0x40) as usize), by_phys);
                seen += usize::from(by_phys.is_some());
                off += 1 << 20;
            }
        }
        // every host's devices are in the map
        assert_eq!(seen, 21);
        for h in ALL.into_iter().filter(|&h| h != Host::Program) {
            assert!(
                KERNEL_WINDOWS
                    .iter()
                    .any(|w| { (0..w.len >> 20).any(|m| of_phys(w.phys + (m << 20)) == Some(h)) })
            );
            assert_eq!(h.bits() & HOST_MASK, h.bits());
        }
        for h in ALL {
            assert_eq!(h.bits() & HOST_MASK, h.bits());
            assert!(h.domain() > 8 && h.domain() < 15);
            assert_eq!(of_domain(h.domain()), Some(h));
            assert_eq!(unpack(pack(h.bits())), h.bits());
        }
        // the program's room, the last before the parked domain, and no
        // device in it
        assert_eq!(Host::Program.domain(), 14);
        assert_eq!(bits_of(0x90A0_0010), 0);
        assert_eq!(bits_of(0x9110_0000), Host::Storage.bits());
        assert_eq!(bits_of(0x4020_0000), Host::Radios.bits());
        // the domains don't reach the parked one (15) or the processes' (2-8)
        assert_eq!(HOST_MASK & (0b11 << 30), 0);
        let all = ALL.iter().fold(0, |m, h| m | h.bits());
        assert_eq!(pack(all), 0x3F);
        assert_eq!(unpack(0x3F), all);
        for d in [0, 1, 8, 15] {
            assert_eq!(of_domain(d), None);
        }
        assert_eq!(HOST_MASK & ((1 << 18) - 1), 0);
    }

    /// A thread's openings of a host are one row, counted, keeping the
    /// first's place; another thread's or host's another row; past the
    /// table's room only counted; each row said once.
    #[test]
    fn a_thread_s_grants_hold_its_hosts_and_no_other() {
        // the pen's thread: the display and input host alone
        let pen = 1 << Host::Input as u8;
        assert!(!outside(6, pen, Host::Input));
        for h in [Host::Storage, Host::Audio, Host::Radios, Host::Power] {
            assert!(outside(6, pen, h), "{h:?}");
        }
        // no grant: nothing; every host: every device's; an interrupt
        // handler never (it runs under whichever thread it cut)
        for h in ALL.into_iter().filter(|&h| h != Host::Program) {
            assert!(outside(3, 0, h));
            assert!(!outside(3, ALL_HOSTS, h));
            assert!(!outside(IN_IRQ, 0, h));
        }
        // a program's room: to a thread given it (the shell's loop holds
        // every host), never to an interrupt handler
        let sound = 1 << Host::Audio as u8 | 1 << Host::Program as u8;
        assert!(!outside(7, sound, Host::Program));
        assert!(!outside(7, ALL_HOSTS, Host::Program));
        assert!(outside(7, 1 << Host::Audio as u8, Host::Program));
        assert!(outside(IN_IRQ, sound, Host::Program));
        assert!(outside(IN_IRQ, ALL_HOSTS, Host::Program));
    }

    #[test]
    fn openings_are_kept_once_a_thread_and_host() {
        let mut s = Strays::new();
        assert!(s.note(1, 0x100, 0x9110_0000, Host::Storage));
        assert!(!s.note(1, 0x200, 0x9110_0004, Host::Storage));
        assert_eq!(s.rows()[0].count, 2);
        assert_eq!(s.rows()[0].pc, 0x100);
        assert!(s.note(1, 0x200, 0x9040_0000, Host::Audio));
        assert!(s.note(IN_IRQ, 0x200, 0x9110_0000, Host::Storage));
        assert_eq!(s.new_since().len(), 3);
        assert_eq!(s.new_since().len(), 0);
        for who in 2..=STRAYS as u8 {
            s.note(who, 0x1000, 0, Host::Audio);
        }
        assert_eq!(s.rows().len(), STRAYS);
        assert_eq!(s.more, 2);
        assert_eq!(s.new_since().len(), STRAYS - 3);
    }
}
