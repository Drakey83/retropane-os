//! Safe, single-owner access to X51v board devices for bare-metal images.
//!
//! Like `rp_hal_pxa27x::rt::take_ffuart`, each device can be taken once, before
//! interrupts are enabled, with the MMU off (physical = virtual).

use core::ptr::NonNull;
use rp_hal_pxa27x::devmap::va;
use rp_hal_pxa27x::diag;

use rp_hal_pxa27x::Mmio;

use crate::{MBX_REG_OFFSET, MBX_REG_SIZE, MBX_VRAM_SIZE, region};

static mut MBX_TAKEN: bool = false;
static mut CPLD_TAKEN: bool = false;
static mut CF_TAKEN: bool = false;
/// The Wi-Fi socket's windows handed out ([`take_wifi`]).
static mut WIFI_TAKEN: bool = false;
static mut SCRATCH_TAKEN: bool = false;

/// Hands out the Intel 2700G once: its register block and its local memory.
pub fn take_mbx() -> Option<(Mmio, &'static mut [u8])> {
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet, so
    // nothing can race this read-modify-write of the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(MBX_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // The registers are read once nothing the previous owner left running
    // still moves data. History (docs/hw/2700g.md "After the hand-off"):
    // images that read them at once hung after HaRET's hand-off in some
    // runs, and a fixed 500 ms wait went in; 21 minutes later the cause was
    // found (images hung at random early points, not only here, only while
    // docked: Windows Mobile's USB DMA still writing RAM) and `_start` began
    // stopping all DMA and the UDC. The fixed wait stayed and every image
    // paid it. What remains to wait for is a channel finishing the
    // transfer in flight after `RUN` is cleared: microseconds, bounded.
    let stopped = rp_hal_pxa27x::rt::wait_handoff_dma(DMA_STOP_TIMEOUT_US);
    // SAFETY: single core; written once here, before anyone reads it.
    unsafe {
        core::ptr::addr_of_mut!(MBX_HANDOFF).write(Some(MbxHandoff {
            found: rp_hal_pxa27x::rt::handoff(),
            stopped,
            at: rp_hal_pxa27x::rt::since_start(),
        }));
    }
    let cs3 = va(region("cs3_2700g")?.base as usize) as u32;
    let regs = NonNull::new((cs3 + MBX_REG_OFFSET) as *mut u32)?;
    // SAFETY: the register block is a device window on CS3 (docs/hw/2700g.md),
    // identity-mapped with the MMU off, and the flag guarantees one owner.
    let regs = unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) };
    // SAFETY: CS3 starts with the 2700G's 16 MiB local memory, which nothing
    // else in RetroPane references; the flag guarantees this is the only slice.
    let vram = unsafe { core::slice::from_raw_parts_mut(cs3 as *mut u8, MBX_VRAM_SIZE as usize) };
    Some((regs, vram))
}

/// The longest [`take_mbx`] waits for the hand-off's DMA channels to stop.
/// With `RUN` cleared a channel stops once the transfer in flight is done
/// (a burst of at most 32 bytes); 10 ms is far more than that takes on any
/// peripheral. A channel still running after it won't stop by waiting: the
/// wait gives up, and [`mbx_handoff`] says so.
const DMA_STOP_TIMEOUT_US: u32 = 10_000;

/// What [`take_mbx`] found and waited for at the hand-off.
#[derive(Clone, Copy, Debug)]
pub struct MbxHandoff {
    /// What `_start` found running.
    pub found: rp_hal_pxa27x::rt::Handoff,
    /// How waiting for those DMA channels to stop went.
    pub stopped: rp_hal_pxa27x::rt::DmaStopped,
    /// When the 2700G was handed out (OS timer ticks since the image's start).
    pub at: u32,
}

static mut MBX_HANDOFF: Option<MbxHandoff> = None;

/// What [`take_mbx`] found at the hand-off, once it has run (boot-time and
/// hand-off diagnostics: the loader's `handoff` command).
#[must_use]
pub fn mbx_handoff() -> Option<MbxHandoff> {
    // SAFETY: a plain read; written once by `take_mbx` before any reader.
    unsafe { core::ptr::addr_of!(MBX_HANDOFF).read() }
}

/// The 2700G for crash reporting only, once [`take_mbx`] has handed it out
/// (so the display is known to be set up): its register block, to find the
/// plane actually on screen (`rp_drv_mbx_display::Display::on_screen`;
/// Windows Mobile leaves it at offset 0), and its local memory. The real
/// X51v has no serial port, so faults and panics are drawn on screen.
#[must_use]
pub fn emergency_mbx() -> Option<(Mmio, &'static mut [u8])> {
    // SAFETY: a plain read of the flag; single core.
    if !unsafe { core::ptr::addr_of!(MBX_TAKEN).read() } {
        return None;
    }
    let cs3 = va(region("cs3_2700g")?.base as usize) as u32;
    let regs = NonNull::new((cs3 + MBX_REG_OFFSET) as *mut u32)?;
    // SAFETY: the same register block and 16 MiB of 2700G memory as
    // `take_mbx`. These second handles alias the owner's, which is
    // acceptable only because they're used on paths that never return to
    // the owner (fault and panic handlers), like `rt::emergency_uart`.
    let regs = unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) };
    // SAFETY: as above.
    let vram = unsafe { core::slice::from_raw_parts_mut(cs3 as *mut u8, MBX_VRAM_SIZE as usize) };
    Some((regs, vram))
}

static mut FILM_TAKEN: bool = false;
/// Whether [`splash_mbx`] gave its handle out.
static mut SPLASH_TAKEN: bool = false;
/// Whether [`question_mbx`] gave its handle out.
static mut QUESTION_TAKEN: bool = false;

/// The 2700G's local memory by copies alone, beside its owner's slice
/// ([`film_mbx`]): no reference into it is ever made here.
pub struct MbxCopies {
    base: usize,
}

impl MbxCopies {
    /// The bytes at `at` copied into `out`, a word at a time where they lie
    /// so; those past the memory's end left as they were.
    pub fn read(&self, at: usize, out: &mut [u8]) {
        let end = MBX_VRAM_SIZE as usize;
        for (k, o) in out.chunks_mut(4).enumerate() {
            let from = at.saturating_add(4 * k);
            if from.is_multiple_of(4) && o.len() == 4 && from + 4 <= end {
                // SAFETY: a word inside CS3's 16 MiB of 2700G memory,
                // aligned; a volatile read of device memory through the raw
                // pointer, no reference made.
                let v = unsafe { ((self.base + from) as *const u32).read_volatile() };
                o.copy_from_slice(&v.to_le_bytes());
                continue;
            }
            for (i, b) in o.iter_mut().enumerate() {
                if from + i < end {
                    // SAFETY: as above, a byte.
                    *b = unsafe { ((self.base + from + i) as *const u8).read_volatile() };
                }
            }
        }
    }

    /// Where the `len` bytes at `at` are on the bus, as a DMA channel needs
    /// it; `None` where they don't all lie in the memory.
    #[must_use]
    pub fn bus(&self, at: usize, len: usize) -> Option<u32> {
        let end = at.checked_add(len)?;
        (end <= MBX_VRAM_SIZE as usize).then(|| rp_hal_pxa27x::devmap::pa(self.base + at) as u32)
    }

    /// `words` from `at` on, looked at once; nothing where they don't all
    /// lie in the memory.
    pub fn write_all(&mut self, at: usize, words: &[u32]) {
        let end = MBX_VRAM_SIZE as usize;
        if at.is_multiple_of(4) && at <= end && words.len() <= (end - at) / 4 {
            for (k, &v) in words.iter().enumerate() {
                // SAFETY: as in `write`, every word inside the memory
                // (checked above).
                unsafe { ((self.base + at + 4 * k) as *mut u32).write_volatile(v) }
            }
        }
    }

    /// Word `v` at `at`; nothing where that isn't a word of the memory.
    pub fn write(&mut self, at: usize, v: u32) {
        if at.is_multiple_of(4) && at + 4 <= MBX_VRAM_SIZE as usize {
            // SAFETY: as in `read`; the caller was lent the block `at` lies
            // in by the memory's owner.
            unsafe { ((self.base + at) as *mut u32).write_volatile(v) }
        }
    }
}

/// The 2700G as the film's thread needs it (ADR-0042), once, after
/// [`take_mbx`]: a second handle on its registers and its memory by copies.
///
/// The two owners never want the same thing: the decoder's registers are the
/// film's alone, the video plane's and the chip's register list whoever the
/// graphics service lent them to (`rp_graphics::Graphics::lend_plane`), and
/// the memory's blocks the ones it lent. Every access is one volatile load
/// or store on a single core, so a thread switch between two of them tears
/// nothing.
#[must_use]
pub fn film_mbx() -> Option<(Mmio, MbxCopies)> {
    // SAFETY: plain reads and a write of two flags; single core, called from
    // the start-up before any thread runs.
    unsafe {
        if !core::ptr::addr_of!(MBX_TAKEN).read()
            || core::ptr::addr_of_mut!(FILM_TAKEN).replace(true)
        {
            return None;
        }
    }
    let cs3 = va(region("cs3_2700g")?.base as usize);
    let regs = NonNull::new((cs3 + MBX_REG_OFFSET as usize) as *mut u32)?;
    // SAFETY: the register window `take_mbx` handed out, mapped for good;
    // see above for why the two handles don't disturb each other.
    let regs = unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) };
    Some((regs, MbxCopies { base: cs3 }))
}

/// The 2700G's registers for the startup screen's thread (R860), once,
/// after [`take_mbx`]: it writes the video plane's opacity and its stream's
/// switch, and reads the scan line, while the start leaves that plane alone.
#[must_use]
pub fn splash_mbx() -> Option<Mmio> {
    // SAFETY: plain reads and a write of two flags; single core, called from
    // the start-up before its thread runs.
    unsafe {
        if !core::ptr::addr_of!(MBX_TAKEN).read()
            || core::ptr::addr_of_mut!(SPLASH_TAKEN).replace(true)
        {
            return None;
        }
    }
    let cs3 = va(region("cs3_2700g")?.base as usize);
    let regs = NonNull::new((cs3 + MBX_REG_OFFSET as usize) as *mut u32)?;
    // SAFETY: the register window `take_mbx` handed out, mapped for good;
    // every access is one volatile load or store on a single core, and the
    // two owners write different registers.
    Some(unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) })
}

/// The 2700G for the question over a game that stopped answering (R482),
/// once, after [`take_mbx`]: its registers and its memory by copies. The
/// shell's own owner is frozen with the shell's RAM whenever this is used,
/// and the game's writes are other registers and other memory
/// (`rp_graphics::question::AT`).
#[must_use]
pub fn question_mbx() -> Option<(Mmio, MbxCopies)> {
    // SAFETY: plain reads and a write of two flags; single core, called from
    // the start-up or the loop, never from two threads.
    unsafe {
        if !core::ptr::addr_of!(MBX_TAKEN).read()
            || core::ptr::addr_of_mut!(QUESTION_TAKEN).replace(true)
        {
            return None;
        }
    }
    let cs3 = va(region("cs3_2700g")?.base as usize);
    let regs = NonNull::new((cs3 + MBX_REG_OFFSET as usize) as *mut u32)?;
    // SAFETY: the register window `take_mbx` handed out, mapped for good;
    // every access is one volatile load or store on a single core, and its
    // owner is frozen while this one is used.
    let regs = unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) };
    Some((regs, MbxCopies { base: cs3 }))
}

/// Where a plane the display scans out can start, as far as the beacon
/// needs to know: offset 0 (what Windows Mobile leaves, confirmed on the
/// X51v) or the conventional `0x60000` (docs/hw/2700g.md). The first MiB
/// covers a 480x640 RGB565 plane at either.
const BEACON_BYTES: usize = 1 << 20;

/// Bring-up beacon: fills the start of the 2700G's local memory (where a
/// scanned-out plane lies, [`BEACON_BYTES`]) with alternating 32 KiB bands
/// of `a` and `b` (RGB565; equal for a solid colour), so it shows without
/// knowing the plane's layout, before any display setup and with the MMU on
/// or off. It once filled all 16 MiB: 64 MiB of slow uncached writes over a
/// loader's four steps, most of its boot time (530 of 742 ms, emulator).
/// Diagnostic only: like [`emergency_mbx`], it aliases the memory
/// [`take_mbx`] hands out, so callers use it only where nothing else draws.
pub fn beacon(a: u16, b: u16) {
    let Some(r) = region("cs3_2700g") else {
        return;
    };
    let base = va(r.base as usize) as *mut u32;
    let (wa, wb) = (u32::from(a) * 0x1_0001, u32::from(b) * 0x1_0001);
    for i in 0..BEACON_BYTES / 4 {
        let w = if (i >> 13) & 1 == 0 { wa } else { wb };
        // SAFETY: CS3 starts with the 2700G's 16 MiB local memory (mapped
        // identity with the MMU off, write-combining under the bring-up map);
        // `i` stays inside it. See above for the aliasing.
        unsafe { base.add(i).write_volatile(w) };
    }
}

/// The CPLD's shared shadow table in RAM (`rp_drv_cpld::handover`):
/// Windows Mobile's at HaRET's hand-off, RetroPane's from the first program
/// that adopts it, shared by the loader and every image it starts. Public
/// for the OS's kernel, which copies it into Game Mode's board page and
/// back (os-build.md O4c-5).
pub const CPLD_TABLE: usize = 0xA800_1320;
/// The table's size in words (`rp_drv_cpld::handover::WORDS`).
pub const CPLD_TABLE_WORDS: usize = 10;

/// `MSC2` as Windows Mobile leaves it: CS4 (the CPLD) `0x7FFC`, the slowest
/// VLIO timing the PXA27x has (probe 2026-10-11).
// Only recognised, never set: ours below replaces it (docs/drivers/cpld.toml).
pub const CPLD_TIMING_WM: (u32, u32, u32) = (15, 15, 7);

/// RetroPane's CS4 timing for the CPLD (the ruling, 2026-10-24, reminder
/// R8): `RDF` 6, `RDN` and `RRR` as Windows Mobile's. On the X51v
/// (`rp-cpldbus`) a CPLD read takes 215 ns from `RDF` 6 down against 327 at
/// Windows Mobile's 15 (1.52x), and no shorter `RDF`, `RDN` or `RRR` reads
/// faster; reads and the backlight's writes were right to `RDF` 3, `RDN` 2,
/// `RRR` 0, so this keeps the most margin for other X51vs at the full speed.
pub const CPLD_TIMING: (u32, u32, u32) = (6, 15, 7);
// Both timings are legal for CS4 as Windows Mobile sets it up (16-bit
// VLIO), checked as the HAL is built.
const _: () =
    assert!(diag::cs4_vlio(0x7FF4_7FFC, CPLD_TIMING.0, CPLD_TIMING.1, CPLD_TIMING.2).is_some());
const _: () = assert!(matches!(
    diag::cs4_vlio(
        0x7FF4_7FFC,
        CPLD_TIMING_WM.0,
        CPLD_TIMING_WM.1,
        CPLD_TIMING_WM.2
    ),
    Some(0x7FF4_7FFC)
));

/// Hands out the board CPLD once: its register window and the shared table
/// of what is latched in it (its registers don't read back; pass both to
/// `rp_drv_cpld::handover::Table::adopt` and `Cpld::new`).
pub fn take_cpld() -> Option<(Mmio, &'static mut [u32; CPLD_TABLE_WORDS])> {
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    let taken = unsafe { core::ptr::addr_of_mut!(CPLD_TAKEN).replace(true) };
    if taken {
        return None;
    }
    let base = NonNull::new(va(region("cs4_cpld")?.base as usize) as *mut u32)?;
    // The CPLD's bus at RetroPane's timing, from Windows Mobile's or ours
    // only: anything else (a test that moved it) is left as found.
    let m = diag::msc2();
    let with = |(rdf, rdn, rrr)| diag::cs4_vlio(m, rdf, rdn, rrr);
    if [with(CPLD_TIMING_WM), with(CPLD_TIMING)].contains(&Some(m)) {
        let (rdf, rdn, rrr) = CPLD_TIMING;
        let _ = diag::set_cs4_vlio(rdf, rdn, rrr);
    }
    // SAFETY: CS4 holds the CPLD's 0x20-byte register window (docs/hw/cpld.md),
    // identity-mapped with the MMU off; the flag guarantees one owner.
    let regs = unsafe { Mmio::new(base, 0x20) };
    // SAFETY: 40 bytes of SDRAM that RetroPane reserves for this table
    // (below every image at 0xA8008000, above HaRET's boot tags; docs/hw/
    // memory-map.md), identity-mapped, word-aligned; the flag makes this
    // the only reference in this program. Programs run one at a time, and
    // the loader cleans the D-cache before starting the next one.
    let table = unsafe { &mut *(CPLD_TABLE as *mut [u32; CPLD_TABLE_WORDS]) };
    Some((regs, table))
}

/// The CPLD and its table for a crash path only, once [`take_cpld`] has
/// handed them out: a way out that must put back what the owner switched (the
/// panel's supplies), like [`emergency_mbx`]. `None` if no one took it.
#[must_use]
pub fn emergency_cpld() -> Option<(Mmio, &'static mut [u32; CPLD_TABLE_WORDS])> {
    // SAFETY: a plain read of the flag; single core.
    if !unsafe { core::ptr::addr_of!(CPLD_TAKEN).read() } {
        return None;
    }
    let base = NonNull::new(va(region("cs4_cpld")?.base as usize) as *mut u32)?;
    // SAFETY: the window and the table `take_cpld` gives, aliasing the
    // owner's: acceptable only because the paths that use this never return
    // to the owner (fault and panic handlers).
    let regs = unsafe { Mmio::new(base, 0x20) };
    // SAFETY: as above.
    let table = unsafe { &mut *(CPLD_TABLE as *mut [u32; CPLD_TABLE_WORDS]) };
    Some((regs, table))
}

static mut FLASH_TAKEN: bool = false;

/// Hands out the built-in flash's registers once: the DiskOnChip's 8 KiB
/// window at the start of chip select 0 (docs/hw/flash.md). For
/// `rp-drv-docg3`, which can only read it.
pub fn take_flash() -> Option<Flash> {
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    if unsafe { core::ptr::addr_of_mut!(FLASH_TAKEN).replace(true) } {
        return None;
    }
    let base = NonNull::new(va(region("cs0_flash")?.base as usize + FLASH_FROM) as *mut u32)?;
    // SAFETY: CS0 is a device window of the bring-up map (`va` panics where
    // it isn't one); the chip decodes 8 KiB; the flag guarantees one owner.
    let regs = unsafe { Mmio::new(base, 0x2000 - FLASH_FROM) };
    Some(Flash {
        regs,
        guard: crate::flashguard::Guard::new(),
    })
}

/// Where the flash's data area begins. The window itself begins at physical
/// 0, a null pointer to Rust, and nothing below this is used.
const FLASH_FROM: usize = 0x0800;

/// The built-in flash's registers, offsets from the start of its window.
/// Only a read's writes get to the chip ([`crate::flashguard`]).
#[derive(Debug)]
pub struct Flash {
    regs: Mmio,
    guard: crate::flashguard::Guard,
}

impl Flash {
    /// Whether a write was refused: nothing has reached the chip since.
    #[must_use]
    pub const fn shut(&self) -> bool {
        self.guard.shut()
    }
}

impl rp_hal_api::RegisterBus16 for Flash {
    fn read16(&mut self, offset: usize) -> u16 {
        if self.guard.shut() {
            return 0;
        }
        self.regs.read16(offset.wrapping_sub(FLASH_FROM))
    }

    fn write16(&mut self, offset: usize, value: u16) {
        if self.guard.lets(offset, value) {
            self.regs.write16(offset.wrapping_sub(FLASH_FROM), value);
        }
    }
}

/// The command line the starter passed in its ATAG list (`r2` at the
/// first instruction, `rt::handoff`), copied into `out`: its length, or
/// why there is none (R193, `crate::atags`). Meaningful at the loader's
/// first start after HaRET only (a return from an image leaves `r2` as
/// anything).
pub fn boot_cmdline(out: &mut [u8; crate::atags::LINE]) -> Result<usize, crate::atags::Bad> {
    let (addr, words) = crate::atags::window(rp_hal_pxa27x::rt::handoff().r2)?;
    // SAFETY: `window` keeps the list inside `atags::WINDOW`: SDRAM below
    // the CPLD table (HaRET's boot tags, which RetroPane never writes),
    // identity-mapped like the table, word-aligned; read only, here.
    let list = unsafe { core::slice::from_raw_parts(addr as usize as *const u32, words) };
    crate::atags::cmdline(list, out)
}

/// CompactFlash socket (PXA27x PC Card socket 1, docs/hw/cf.md): offsets of
/// its attribute and common memory windows in the socket's region.
const CF_ATTR: usize = 0x0800_0000;
const CF_COMMON: usize = 0x0C00_0000;
pub use crate::cfsocket::CF_MEM_TIMING_WM;
use crate::cfsocket::{MCMEM1, MECR};

/// The physical address of the CompactFlash socket's common memory (what
/// a DMA engine reads the card's data window from).
#[must_use]
pub fn cf_common_phys() -> Option<u32> {
    Some(region("pcmcia1_cf")?.base + CF_COMMON as u32)
}

/// Hands out the CompactFlash socket's attribute and common memory windows
/// once (enough for the CIS, the configuration registers and the ATA task
/// file), with the socket enabled (`MECR`: two sockets, card inserted) and
/// timed as Windows Mobile times it (the probe's readings). Whether a card
/// is in the slot is GPIO13's to say (low = in); touch the windows only
/// then.
pub fn take_cf() -> Option<(Mmio, Mmio)> {
    // A sector the card log sent is programmed first (quality audit C59),
    // and the card is marked the program's (R22: the PC re-reads it after).
    if cf_if_untaken().is_some() {
        crate::cardsink::taken(crate::cardlog::CF);
        crate::cardsink::settle_cf();
    }
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    let taken = unsafe { core::ptr::addr_of_mut!(CF_TAKEN).replace(true) };
    if taken {
        return None;
    }
    let mc = va(region("memory_ctrl")?.base as usize) as *mut u32;
    for (reg, value) in crate::cfsocket::AT_START {
        // SAFETY: memory controller registers (PXA27x memory map,
        // identity-mapped device memory); these four are the PC Card
        // socket's and are only written here, under the flag above.
        unsafe { mc.byte_add(reg).write_volatile(value) };
    }
    // SAFETY: the flag above guarantees one owner.
    unsafe { cf_windows() }
}

/// The CF socket's attribute and common memory windows.
///
/// # Safety
/// One owner at a time: [`take_cf`]'s, or the kernel's while that owner is
/// frozen ([`OsRam::lend_cf`]).
unsafe fn cf_windows() -> Option<(Mmio, Mmio)> {
    // Each window translated at its own address: the socket's base (its
    // I/O space) has no window under the kernel's device map.
    let base = region("pcmcia1_cf")?.base as usize;
    let attr = NonNull::new(va(base + CF_ATTR) as *mut u32)?;
    let common = NonNull::new(va(base + CF_COMMON) as *mut u32)?;
    // SAFETY: the socket's attribute and common memory windows (64 MiB
    // each; 4 KiB handed out), identity-mapped device memory; the caller
    // keeps one owner.
    Some(unsafe { (Mmio::new(attr, 0x1000), Mmio::new(common, 0x1000)) })
}

/// Socket 0's timings (the Wi-Fi chip's, docs/hw/acx100.md): read only.
const MCMEM0: usize = 0x28;
const MCATT0: usize = 0x30;
const MCIO0: usize = 0x38;

/// What [`take_wifi`] gives: the Wi-Fi socket's attribute and common
/// memory windows, and the memory controller's socket-0 timings and `MECR`
/// as found (`[MCMEM0, MCATT0, MCIO0, MECR]`).
pub type WifiWindows = (Mmio, Mmio, [u32; 4]);

/// Hands out the Wi-Fi chip's windows once (PC Card socket 0, the ACX100's
/// host interface at common memory `0x2C000000`, docs/hw/acx100.md),
/// **writing nothing**: the memory controller's socket-0 timings and
/// `MECR` are only read, so the socket stays as Windows Mobile left it
/// (Phase 6's first step, R444: the chip powered and loaded by Windows
/// Mobile, read by us). Touch the windows only while the chip is powered.
pub fn take_wifi() -> Option<WifiWindows> {
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    let taken = unsafe { core::ptr::addr_of_mut!(WIFI_TAKEN).replace(true) };
    if taken {
        return None;
    }
    let mc = va(region("memory_ctrl")?.base as usize) as *const u32;
    let mut timings = [0u32; 4];
    for (t, reg) in timings.iter_mut().zip([MCMEM0, MCATT0, MCIO0, MECR]) {
        // SAFETY: memory controller registers (PXA27x memory map,
        // identity-mapped device memory), read only.
        *t = unsafe { mc.byte_add(reg).read_volatile() };
    }
    let base = region("pcmcia0_wifi")?.base as usize;
    let attr = NonNull::new(va(base + CF_ATTR) as *mut u32)?;
    let common = NonNull::new(va(base + CF_COMMON) as *mut u32)?;
    // SAFETY: socket 0's attribute and common memory windows (4 KiB of
    // each handed out), identity-mapped device memory; the flag above
    // guarantees one owner.
    Some(unsafe { (Mmio::new(attr, 0x1000), Mmio::new(common, 0x1000), timings) })
}

/// The CompactFlash socket's common-memory timing (`MCMEM1`), once this
/// program has taken the socket ([`take_cf`]): what `rp_drv_cf`'s
/// `CfCard::tune` reads.
#[must_use]
pub fn cf_mem_timing() -> Option<u32> {
    let mc = cf_timing_reg()?;
    // SAFETY: `MCMEM1`, a memory controller register (identity-mapped
    // device memory); reading it has no effect.
    Some(unsafe { mc.read_volatile() })
}

/// Sets the CompactFlash socket's common-memory timing (`MCMEM1`, its
/// timing fields and the rest as given), once this program has taken the
/// socket ([`take_cf`]): for `CfCard::tune`, and an image's put-back step
/// ([`CF_MEM_TIMING_WM`]). The attribute and I/O timings are left alone.
pub fn set_cf_mem_timing(value: u32) -> Option<()> {
    let mc = cf_timing_reg()?;
    // SAFETY: `MCMEM1`, written only by the socket's owner (the flag
    // checked in `cf_timing_reg`), on a single core; the socket's own
    // timing, which no other device uses.
    unsafe { mc.write_volatile(value) };
    Some(())
}

/// `MCMEM1`'s address, only after [`take_cf`].
fn cf_timing_reg() -> Option<*mut u32> {
    // SAFETY: a plain read of the flag; single core.
    if !unsafe { core::ptr::addr_of!(CF_TAKEN).read() } {
        return None;
    }
    let mc = va(region("memory_ctrl")?.base as usize) as *mut u32;
    // SAFETY: an offset inside the memory controller's register block.
    Some(unsafe { mc.byte_add(MCMEM1) })
}

/// Asks whether the CF card has left its slot ([`ask_cf_left`]).
static mut CF_LEFT: Option<fn() -> bool> = None;

/// From now on the card log asks `left` before it touches the CF card: one
/// taken out is never written by its place again, since the next one in the
/// slot answers to the same (R1168). For the OS, which runs long enough for
/// a swap; an image that never calls this carries none of it (the interrupt
/// layer's record of an edge, read in shared code, cost each 240 bytes).
pub fn ask_cf_left(left: fn() -> bool) {
    // SAFETY: one word, single core; read whole by the card log.
    unsafe { core::ptr::addr_of_mut!(CF_LEFT).write(Some(left)) };
}

/// The CompactFlash socket's common memory (the task file) for the card log
/// (`crate::cardlog`), only while this program hasn't taken them
/// ([`take_cf`]), with the socket enabled as the loader left it and its
/// common-memory timing set to Windows Mobile's each call (the timing CF
/// writes are proven at; the loader may have tuned reads faster). Like
/// `rt::mmc_if_untaken`: no owner exists, each use is one sector write.
pub(crate) fn cf_if_untaken() -> Option<Mmio> {
    // SAFETY: a plain read of the flag; single core.
    if unsafe { core::ptr::addr_of!(CF_TAKEN).read() } {
        return None;
    }
    // SAFETY: as in `ask_cf_left`.
    if unsafe { core::ptr::addr_of!(CF_LEFT).read() }.is_some_and(|left| left()) {
        return None;
    }
    // The card log writes at Windows Mobile's timing, the one CF writes
    // are proven at, whatever the loader tuned the card's reads to
    // (CfCard::write_at; reminder R7).
    let mc = va(region("memory_ctrl")?.base as usize) as *mut u32;
    // SAFETY: `MCMEM1`, the CF socket's own timing; no owner exists in this
    // program (the flag above), single core.
    unsafe { mc.byte_add(MCMEM1).write_volatile(CF_MEM_TIMING_WM) };
    let base = region("pcmcia1_cf")?.base as usize;
    let common = NonNull::new(va(base + CF_COMMON) as *mut u32)?;
    // SAFETY: as in `take_cf` (its common memory window); the flag
    // (checked above) says no handle from `take_cf` exists in this program.
    Some(unsafe { Mmio::new(common, 0x1000) })
}

/// Power manager `PCFR` and its GPIO reset enable (docs/hw/README.md
/// "Software reset").
const PCFR: usize = 0x00F0_001C;
const PCFR_GPR_EN: u32 = 1 << 4;
/// `GAFR3_L` (GPIO96-111 functions): GPIO99's field is bits 7:6.
const GAFR3_L: usize = 0x00E0_006C;
const GAFR3_L_GPIO99: u32 = 3 << 6;

/// Readies the board's software reset as Windows Mobile's reboot does
/// (docs/hw/README.md "Software reset"): the PXA27x GPIO reset enabled
/// (`PCFR` GPR_EN) and GPIO99 a plain GPIO. The caller then drives GPIO15
/// low and GPIO99 high (outputs), with CPLD `0x08` bit 1 set first.
pub fn arm_board_reset() -> Option<()> {
    let p = va(region("peripherals")?.base as usize) as *mut u32;
    // SAFETY: power manager and GPIO registers (PXA27x memory map,
    // identity-mapped device memory); read-modify-write of two registers
    // on a single core with nothing else changing them meanwhile, right
    // before the board is reset.
    unsafe {
        let pcfr = p.byte_add(PCFR);
        pcfr.write_volatile(pcfr.read_volatile() | PCFR_GPR_EN);
        let gafr = p.byte_add(GAFR3_L);
        gafr.write_volatile(gafr.read_volatile() & !GAFR3_L_GPIO99);
    }
    Some(())
}

/// Where every image is loaded and started (HaRET's `ramaddr` + 32 KiB).
pub const IMAGE_BASE: usize = 0xA800_8000;
/// The most an image may occupy, zeroed RAM and stacks included: up to the
/// resident loader's home (boot/link.x; R208, 2026-12-01: 4,064 KiB, was
/// 928 KiB below the vector page).
pub const IMAGE_MAX: usize = LOADER_BASE - IMAGE_BASE;
/// The resident loader's home (ADR-0012 U3): 1 MiB reserved at 4 MiB into
/// SDRAM, clear of images, the scratch region and the kernel's RAM pool.
pub const LOADER_BASE: usize = 0xA840_0000;
/// Size of the loader's reservation (code, data, stacks).
pub const LOADER_SIZE: usize = 1024 * 1024;

static mut IMAGE_AREA_TAKEN: bool = false;

/// Hands out the image area once, for the resident loader to receive the
/// next image into. `None` when called from code that is itself running in
/// that area (any image but the loader), which would overwrite itself.
pub fn take_image_area() -> Option<&'static mut [u8]> {
    let here = take_image_area as *const () as usize;
    if (IMAGE_BASE..IMAGE_BASE + IMAGE_MAX).contains(&here) {
        return None;
    }
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    let taken = unsafe { core::ptr::addr_of_mut!(IMAGE_AREA_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: IMAGE_BASE..+IMAGE_MAX is SDRAM (identity-mapped) that holds
    // no code or data of the caller (checked above: it runs elsewhere), and
    // the flag makes this the only slice.
    Some(unsafe { core::slice::from_raw_parts_mut(IMAGE_BASE as *mut u8, IMAGE_MAX) })
}

static mut IMAGE_TAIL_TAKEN: bool = false;

/// The image area's whole megabytes past the running image's end, once,
/// as words (empty when none is left). For the OS's kernel, which runs
/// from the area: nothing else uses the rest until the image returns to
/// the loader (which loads the next image over the whole area), so Game
/// Mode lends it to a game as sections (os-build.md O4c-6b: the OS's image
/// ends about 1.3 MiB into the area's 4 MiB). RAM at its own address: the
/// slice's address is the physical one. `None` for an image not running
/// from the area, or the second time.
pub fn take_image_tail() -> Option<&'static mut [u32]> {
    unsafe extern "C" {
        static __abt_stack_top: [u8; 0];
    }
    let here = take_image_tail as *const () as usize;
    if !(IMAGE_BASE..IMAGE_BASE + IMAGE_MAX).contains(&here) {
        return None;
    }
    // SAFETY: single core; the kernel asks once, before any game runs.
    let taken = unsafe { core::ptr::addr_of_mut!(IMAGE_TAIL_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // The image's last byte: its abort stack's top (boot/link.x).
    let end = core::ptr::addr_of!(__abt_stack_top) as usize;
    let start = end.next_multiple_of(1 << 20);
    let len = LOADER_BASE.saturating_sub(start);
    // SAFETY: start..LOADER_BASE is SDRAM in the image area past every
    // section and stack of the running image (its abort stack's top, the
    // link script's last), below the loader's home; identity-mapped; the
    // flag makes this the one slice.
    Some(unsafe { core::slice::from_raw_parts_mut(start as *mut u32, len / 4) })
}

/// The run log (ADR-0012): what an image started by the loader printed,
/// kept in RAM for the loader to send to the PC when the image returns.
/// 64 KiB reserved right after the loader's home.
pub const LOG_BASE: usize = 0xA850_0000;
/// Size of the run log reservation, header included.
pub const LOG_SIZE: usize = 64 * 1024;
const LOG_MAGIC: u32 = u32::from_le_bytes(*b"RPLG");
/// Header words: magic, bytes used, flags (bit 0 overflow, bit 1 the image
/// returned to the loader, bit 2 it crashed, bit 3 a hand-over; bits 4..32
/// the start's token, C77), !magic.
const LOG_HEADER: usize = 16;
const LOG_CAPACITY: usize = LOG_SIZE - LOG_HEADER;

fn log_word(i: usize) -> *mut u32 {
    (LOG_BASE + 4 * i) as *mut u32
}

/// The log header, if a loader started this run (magic and its complement
/// intact, length in range); otherwise `None` and logging is off.
fn log_used() -> Option<usize> {
    // SAFETY: LOG_BASE..+LOG_SIZE is SDRAM reserved for the run log
    // (boot/link.x), identity-mapped; reads of plain words.
    let (magic, used, check) = unsafe {
        (
            log_word(0).read_volatile(),
            log_word(1).read_volatile() as usize,
            log_word(3).read_volatile(),
        )
    };
    (magic == LOG_MAGIC && check == !LOG_MAGIC && used <= LOG_CAPACITY).then_some(used)
}

/// Starts an empty run log (the loader, just before starting an image),
/// with the start's `token` ([`rp_hal_pxa27x::handback::token`]): the image
/// is launched with the same token in `r0`, and hands back only if the two
/// match (quality audit C77).
#[inline(never)]
pub fn log_start(token: u32) {
    // SAFETY: the run log's reserved header words (see `log_used`).
    unsafe {
        log_word(0).write_volatile(LOG_MAGIC);
        log_word(1).write_volatile(0);
        log_word(2).write_volatile(token & !0xF);
        log_word(3).write_volatile(!LOG_MAGIC);
    }
}

/// The run log's flags (bit 0 overflow, 1 returned, 2 crashed, 3 a
/// hand-over), if a run log is there: the loader reads how the last run
/// ended before [`log_take`] closes it (the card log's closing line).
#[must_use]
pub fn log_flags() -> Option<u32> {
    log_used()?;
    // SAFETY: the run log's flags word (valid: checked just above).
    Some(unsafe { log_word(2).read_volatile() })
}

/// Marks the run just started as a hand-over to a new loader (the loader,
/// before starting an image that carries [`LOADER_SIGNATURE`]): the new
/// loader then doesn't report its predecessor's run as a hang (it had: a
/// "did not return" report saved over the card's crashlog.txt, 2026-10-16).
///
/// [`LOADER_SIGNATURE`]: rp_hal_pxa27x:handoff:LOADER_SIGNATURE
#[inline(never)]
pub fn log_mark_handover() {
    if log_used().is_some() {
        // SAFETY: the run log's flags word (valid: checked just above).
        unsafe { log_word(2).write_volatile(log_word(2).read_volatile() | 8) };
    }
}

/// Appends to the run log, if this run has one. Past the end, bytes are
/// dropped and the overflow flag is set (reported by the loader: never
/// silently). With a card log on (`crate::cardlog`, every run the loader
/// starts with a card in), each line also goes onto a card as it ends, and
/// what doesn't fit in the run log still does.
#[inline(never)]
pub fn log_write(data: &[u8]) {
    if log_append(data) {
        crate::cardsink::after_write(data);
    }
}

/// [`log_write`] without the card: the card log's own notes (it is the
/// one writing), and the loader's lines (it syncs the card itself, and so
/// carries none of a program's card writes). Whether the run has a log.
///
/// No lock (2026-12-15): every lock tried around it (interrupts masked;
/// thread switches held off) took the headset's stream from 40 to 147-194
/// ms behind in emu-today-hs-sound (R793, how still open), and the race it
/// guarded was the storage worker's card-log pause note written 743 times
/// a run over the shell's lines (emu-happy, os-0033's build: the PC's view
/// of the log stopped 20 s early); that note is said once now (cardsink
/// `noted`), so the worker writes no line in a run's normal course.
#[inline(never)]
pub fn log_append(data: &[u8]) -> bool {
    log_append_now(data)
}

/// [`log_append`]'s copy, its caller holding the writer's place.
fn log_append_now(data: &[u8]) -> bool {
    let Some(used) = log_used() else { return false };
    let n = data.len().min(LOG_CAPACITY - used);
    // SAFETY: LOG_BASE + LOG_HEADER + used.. stays inside the reservation
    // (n is clamped to the capacity left); the one writer (`log_append`).
    unsafe {
        let dst = (LOG_BASE + LOG_HEADER + used) as *mut u8;
        core::ptr::copy_nonoverlapping(data.as_ptr(), dst, n);
        log_word(1).write_volatile((used + n) as u32);
        if n < data.len() {
            log_word(2).write_volatile(log_word(2).read_volatile() | 1);
        }
    }
    if n < data.len() {
        crate::cardsink::more(&data[n..]);
    }
    true
}

/// The run log's length so far (0 without one).
pub(crate) fn log_len() -> usize {
    log_used().unwrap_or(0)
}

/// The run log's text so far.
pub(crate) fn log_text() -> &'static [u8] {
    // SAFETY: the run log's `used` bytes, inside the reservation; read-only
    // (appends only add after them).
    unsafe { core::slice::from_raw_parts((LOG_BASE + LOG_HEADER) as *const u8, log_len()) }
}

/// The image's build id (`--build-id`, `boot/link.x`), empty if it has
/// none: what its run log names first so the PC finds the words of its
/// `rp_log!` records (os-slim F10).
#[must_use]
pub fn build_id() -> &'static [u8] {
    unsafe extern "C" {
        static __rp_build_id: u8;
        static __rp_build_id_end: u8;
    }
    let (at, end) = (
        core::ptr::addr_of!(__rp_build_id) as usize,
        core::ptr::addr_of!(__rp_build_id_end) as usize,
    );
    // the note's head: name size, id size, type, "GNU\0"
    if end < at + 16 {
        return &[];
    }
    // SAFETY: the linker's two symbols bound the note in the loaded image.
    let note = unsafe { core::slice::from_raw_parts(at as *const u8, end - at) };
    let size = u32::from_le_bytes([note[4], note[5], note[6], note[7]]) as usize;
    note.get(16..16 + size).unwrap_or(&[])
}

/// The log's first line in an image whose lines are `rp_log!` records:
/// `rplog: build <id>` (os-slim F10; xtask's `rplog::BUILD_LINE`).
pub fn log_build_line() {
    use core::fmt::Write;
    let mut w = RunLog;
    let _ = w.write_str("rplog: build ");
    for b in build_id() {
        let _ = write!(w, "{b:02x}");
    }
    let _ = w.write_str("\n");
}

/// A `core::fmt::Write` sink for [`log_write`].
pub struct RunLog;

impl core::fmt::Write for RunLog {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        log_write(s.as_bytes());
        Ok(())
    }
}

/// [`RunLog`] that also writes the kept log while it's on
/// ([`kept_start`]); a separate sink so images that don't keep a log don't
/// carry its code.
pub struct KeptRunLog;

impl core::fmt::Write for KeptRunLog {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        log_write(s.as_bytes());
        kept_write(s.as_bytes());
        Ok(())
    }
}

/// The internal SRAM's address while the kept log is on ([`kept_start`]),
/// else 0. Single core, written only by the main thread.
static mut KEPT_SRAM: usize = 0;

fn kept_base() -> usize {
    // SAFETY: a plain word read; single core (see KEPT_SRAM).
    unsafe { core::ptr::addr_of!(KEPT_SRAM).read_volatile() }
}

/// Takes the internal SRAM for the kept log ([`crate::kept`]) and reports
/// each copy an earlier run left there: `report(copy, text or why not)`.
/// Nothing is written yet. `false` if the SRAM was already taken.
pub fn kept_open(mut report: impl FnMut(usize, Result<&str, &'static str>)) -> bool {
    let Some(sram) = rp_hal_pxa27x::diag::take_sram() else {
        return false;
    };
    for (k, off) in crate::kept::COPIES.iter().enumerate() {
        report(k, crate::kept::parse(&sram[*off..*off + crate::kept::SIZE]));
    }
    // SAFETY: as in `kept_base`.
    unsafe { core::ptr::addr_of_mut!(KEPT_SRAM).write_volatile(sram.as_mut_ptr() as usize) };
    true
}

static mut KEPT_SPARE_TAKEN: bool = false;

/// While the kept log holds the internal SRAM ([`kept_open`]), the
/// layout's upload staging (`sram_map::STAGING`, 64 KiB between the
/// copies), which it never writes: handed out once, as words. `None`
/// without the kept log, or the second time. For staging buffers beside the
/// kept log (the performance gate's T2).
pub fn kept_spare() -> Option<&'static mut [u32]> {
    let base = kept_base() & !1;
    if base == 0 {
        return None;
    }
    // SAFETY: single core; the flag makes this the only slice.
    if unsafe { core::ptr::addr_of_mut!(KEPT_SPARE_TAKEN).replace(true) } {
        return None;
    }
    let s = rp_hal_pxa27x::sram_map::STAGING;
    // SAFETY: the staging range of the SRAM taken by `kept_open` (inside
    // its 256 KiB and apart from both copies: the layout's build check and
    // `kept`'s), on whole cache lines; the kept log writes only its copies,
    // and the flag hands this out once.
    Some(unsafe { core::slice::from_raw_parts_mut((base + s.at) as *mut u32, s.size / 4) })
}

/// Starts an empty kept log in both copies: from here every [`RunLog`]
/// write goes there too ([`KeptRunLog`]'s; each cleaned from the cache to the SRAM at once,
/// so a reset loses nothing written). Only [`KeptRunLog`] writes it.
pub fn kept_start() {
    let base = kept_base();
    if base == 0 {
        return;
    }
    for off in crate::kept::COPIES {
        kept_header(base + off, crate::kept::header(0, 0));
    }
    // Marks the log on (bit 0: the base is 256 KiB aligned).
    // SAFETY: as in `kept_base`.
    unsafe { core::ptr::addr_of_mut!(KEPT_SRAM).write_volatile(base | 1) };
}

/// Ends the kept log and clears both copies (the run came back: the
/// loader has its log).
pub fn kept_stop() {
    let base = kept_base() & !1;
    if base == 0 {
        return;
    }
    // SAFETY: as in `kept_base`.
    unsafe { core::ptr::addr_of_mut!(KEPT_SRAM).write_volatile(base) };
    for off in crate::kept::COPIES {
        kept_header(base + off, [0; 4]);
    }
}

fn kept_header(at: usize, h: [u32; 4]) {
    for (i, w) in h.iter().enumerate() {
        // SAFETY: the copy's header words, inside the SRAM taken by
        // `kept_open` (COPIES and SIZE fit its 256 KiB: host-tested).
        unsafe { ((at + 4 * i) as *mut u32).write_volatile(*w) };
    }
    rp_hal_pxa27x::cpu::clean_range(at as u32, crate::kept::HEADER as u32);
}

fn kept_write(data: &[u8]) {
    let base = kept_base();
    if base & 1 == 0 {
        return;
    }
    let base = base & !1;
    for off in crate::kept::COPIES {
        let at = base + off;
        // SAFETY: the copy's header and `used + n <= CAPACITY` text bytes
        // after it, inside the SRAM taken by `kept_open`.
        let (used, total) = unsafe {
            (
                (at as *const u32).add(1).read_volatile() as usize,
                (at as *const u32).add(2).read_volatile(),
            )
        };
        let n = data.len().min(crate::kept::CAPACITY.saturating_sub(used));
        let dst = at + crate::kept::HEADER + used;
        // SAFETY: as above.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), dst as *mut u8, n) };
        rp_hal_pxa27x::cpu::clean_range(dst as u32, n as u32);
        let total = crate::kept::sum(total, &data[..n]);
        kept_header(at, crate::kept::header(used + n, total));
    }
}

/// The previous run, as the loader finds it on start.
#[derive(Clone, Copy)]
pub struct PreviousRun {
    /// What the image printed.
    pub log: &'static [u8],
    /// Output was dropped (the log was full).
    pub overflow: bool,
    /// The image came back by itself (finished or crashed); if not, it hung
    /// and the watchdog (or a manual reset) brought the device back.
    pub returned: bool,
    /// It came back because it crashed (a fault or a panic).
    pub crashed: bool,
    /// The "image" was a new loader, which took over: it never returns, and
    /// that is no hang ([`log_mark_handover`]).
    pub handover: bool,
}

/// Takes the previous run's log (the loader, on start). The log is closed,
/// so it's reported once.
pub fn log_take() -> Option<PreviousRun> {
    let used = log_used()?;
    // SAFETY: reading the run log's header and its `used` bytes, all inside
    // the reservation; closing it (magic cleared) makes this the only taker.
    unsafe {
        let flags = log_word(2).read_volatile();
        log_word(0).write_volatile(0);
        let log = core::slice::from_raw_parts((LOG_BASE + LOG_HEADER) as *const u8, used);
        Some(PreviousRun {
            log,
            overflow: flags & 1 != 0,
            returned: flags & 2 != 0,
            crashed: flags & 4 != 0,
            handover: flags & 8 != 0,
        })
    }
}

/// Whether the resident loader is in memory and started this run: its
/// signature at home, its run log open, and that log's token the one this
/// image was started with (`r0`, C77). A loader and log left in RAM from
/// before a soft reset don't count: HaRET starts with `r0` = 0.
#[must_use]
#[inline(never)]
pub fn loader_present() -> bool {
    // SAFETY: reads 8 bytes of the loader's reserved home.
    let sig = unsafe { core::ptr::read_volatile((LOADER_BASE + 4) as *const [u8; 8]) };
    sig == rp_hal_pxa27x::handoff::LOADER_SIGNATURE
        && log_used().is_some()
        // SAFETY: the run log's flags word (valid: checked just above).
        && rp_hal_pxa27x::handback::is_ours(
            rp_hal_pxa27x::rt::handoff().r0,
            unsafe { log_word(2).read_volatile() } & !0xF,
        )
}

/// Whether the OS asks the program to end: never in a bare image (Game
/// Mode's game hears it from the board page, `udevices`).
#[must_use]
pub fn quit_asked() -> bool {
    false
}

/// Whether the program's last save is whole on the card: nobody to tell in
/// a bare image (`udevices`).
pub fn saved(_whole: bool) {}

/// Ends this run: back to the resident loader if it started it (which then
/// sends the run log to the PC); otherwise returns, and the caller halts.
#[inline(never)]
pub fn return_to_loader() {
    log_stack();
    // The loader's drivers find the cards ready (quality audit C59).
    crate::cardsink::settle();
    leave();
}

/// The deepest stack into the run log.
#[inline(never)]
fn log_stack() {
    // Every image reports its deepest stack (the class of silent overflows:
    // nothing guards the 16 KiB SVC stack).
    {
        use core::fmt::Write;
        let (used, size) = rp_hal_pxa27x::rt::stack_used();
        let warn = if used >= size {
            " - OVERFLOWED: .bss below it is corrupt"
        } else if !rp_hal_pxa27x::rt::stack_guard_intact() {
            // The guard words (C27, C90): reached even when a frame skipped
            // over some painted words.
            " - OVERFLOWED: the guard words at its bottom were written"
        } else if used * 4 > size * 3 {
            " - over 75%"
        } else {
            ""
        };
        // The words by write_str, the numbers by integer formatting: no
        // `&str` Display (and its padding code) in every image (ADR-0005
        // rule 8). Ignored results: RunLog's writes can't fail.
        let _ = write!(RunLog, "stack: deepest {used} of {size} bytes");
        let _ = RunLog.write_str(warn);
        let _ = RunLog.write_char('\n');
    }
}

/// The hand-back itself, if a loader started this run.
fn leave() {
    if loader_present() {
        // Never the loader at a lowered core voltage (ADR-0031): the last
        // place every way out passes.
        rp_hal_pxa27x::clocks::full_volts();
        rp_hal_pxa27x::rt::owner_present_over();
        // SAFETY: the run log's flags word (valid: checked just above).
        unsafe { log_word(2).write_volatile(log_word(2).read_volatile() | 2) };
        rp_hal_pxa27x::handoff::launch(LOADER_BASE as u32);
    }
}

/// A crash (fault, panic or failed setup) in an image the loader started,
/// its lines already in the run log: the run marked as crashed and straight
/// back to the loader, which sends the report to the PC and keeps it on the
/// card. No watchdog reset, so no trip through Dell's factory-restore
/// prompt. Returns only when no loader started this run (the caller then
/// stops). Images reach it through `rp-image`'s crash path (quality audit
/// C38), never directly.
#[inline(never)]
pub fn crash_return() {
    if loader_present() {
        // SAFETY: the run log's flags word (valid: checked just above).
        unsafe { log_word(2).write_volatile(log_word(2).read_volatile() | 4) };
        log_stack();
        // On the card before the hand-back: a crash's log that ends before
        // this line stopped in the program, one that ends with it stopped
        // in the loader (C126). It waits for the cards too (C59).
        crate::cardsink::flush();
        leave();
    }
}

/// The trace region (item 54): the kernel's trace ring (`rp-kernel-trace`
/// `Persistent`), right after the run log, so it outlives the program like
/// the log: the loader starts it with each program and sends it to the PC
/// afterwards (`cargo xtask trace`), even after a hang and reset.
pub const TRACE_BASE: usize = 0xA851_0000;
/// Size of the trace region (header and 255 records).
pub const TRACE_SIZE: usize = 4096;

static mut TRACE_TAKEN: bool = false;

/// Hands out the trace region once.
pub fn take_trace_area() -> Option<&'static mut [u32]> {
    // SAFETY: single core; called during setup.
    let taken = unsafe { core::ptr::addr_of_mut!(TRACE_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: TRACE_BASE..+TRACE_SIZE is SDRAM reserved for the trace ring
    // (boot/link.x), identity-mapped, word-aligned; the flag makes this the
    // only slice in this program.
    Some(unsafe { core::slice::from_raw_parts_mut(TRACE_BASE as *mut u32, TRACE_SIZE / 4) })
}

/// The board record (quality audit C39, [`crate::board`]): what the
/// resident loader found at its first start, put back after every image.
/// 4 KiB reserved after the card log's state (boot/link.x).
pub const BOARD_BASE: usize = 0xA851_2000;
/// Size of the board record's reservation.
pub const BOARD_SIZE: usize = 4096;
const _: () = assert!(crate::board::WORDS * 4 <= BOARD_SIZE);

/// The board record as kept, if one is there and intact.
#[must_use]
pub fn board_record() -> Option<crate::board::Board> {
    // SAFETY: BOARD_BASE..+BOARD_SIZE is SDRAM reserved for the record
    // (boot/link.x), identity-mapped, word-aligned; read whole.
    let w: [u32; crate::board::WORDS] = core::array::from_fn(|k| unsafe {
        core::ptr::read_volatile((BOARD_BASE + 4 * k) as *const u32)
    });
    crate::board::unpack(&w)
}

/// Keeps `b` as the board record.
pub fn set_board_record(b: &crate::board::Board) {
    for (k, w) in crate::board::pack(b).into_iter().enumerate() {
        // SAFETY: as in `board_record`.
        unsafe { core::ptr::write_volatile((BOARD_BASE + 4 * k) as *mut u32, w) };
    }
}

/// In the loader's `.data`: `true` in the image HaRET loads from the card,
/// `false` once [`loader_first_start`] has run. `_start` zeroes `.bss` only,
/// so on every return from an image (the same copy at the loader's home)
/// it stays `false`; a soft reset or a watchdog reset starts a fresh copy.
#[unsafe(link_section = ".data")]
static mut LOADER_FRESH: bool = true;

/// The card's OS across the loader's returns (R694), in its `.data` as
/// [`LOADER_FRESH`]: whether the run just started is RetroPane from the
/// card, and how many times the loader has started it again after a crash
/// since HaRET.
#[unsafe(link_section = ".data")]
static mut CARD_OS: [u32; 2] = [0, 0];

/// The most restarts after a crash, from one HaRET start: a crash that
/// comes back each time stops at the crash screen, not in a loop.
pub const CARD_OS_RESTARTS: u32 = 3;

/// Marks the run being started as the card's OS, or not (the loader, at
/// every image's start).
pub fn set_card_os_run(card: bool) {
    // SAFETY: single core; the loader's own `.data`.
    unsafe { core::ptr::addr_of_mut!(CARD_OS[0]).write_volatile(u32::from(card)) };
}

/// After a crash: whether the run that crashed was the card's OS and may be
/// started again (the restart's number, 1 to [`CARD_OS_RESTARTS`]); each
/// call that answers counts one.
pub fn card_os_restart() -> Option<u32> {
    // SAFETY: single core; the loader's own `.data`.
    unsafe {
        let card = core::ptr::addr_of!(CARD_OS[0]).read_volatile() != 0;
        let n = core::ptr::addr_of!(CARD_OS[1]).read_volatile();
        if !card || n >= CARD_OS_RESTARTS {
            return None;
        }
        core::ptr::addr_of_mut!(CARD_OS[1]).write_volatile(n + 1);
        Some(n + 1)
    }
}

/// Whether this is the resident loader's first start since HaRET loaded it
/// (Windows Mobile's board), not a return from an image. True once.
pub fn loader_first_start() -> bool {
    // SAFETY: single core; the loader calls it once, early in `main`.
    unsafe { core::ptr::addr_of_mut!(LOADER_FRESH).replace(false) }
}

/// Start of the SDRAM scratch region handed out by [`take_scratch`]: 8 MiB into
/// SDRAM, far above bare-metal images (linked at `0xA8008000`, a few tens of KiB).
pub const SCRATCH_BASE: usize = 0xA880_0000;
/// Size of the scratch region.
pub const SCRATCH_SIZE: usize = 4 * 1024 * 1024;

/// Hands out 4 MiB of otherwise unused SDRAM once (enough for a full-screen
/// ARGB8888 interface layer), for buffers in bare-metal
/// images (benchmarks, bring-up) that shouldn't grow the image itself.
/// Never beside the OS's RAM ([`take_os_ram`]), which it lies inside: the
/// two refuse each other.
pub fn take_scratch() -> Option<&'static mut [u8]> {
    // SAFETY: single core, IRQs masked by `_start` and not re-enabled yet.
    let taken = unsafe { core::ptr::addr_of_mut!(SCRATCH_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: SCRATCH_BASE..+SCRATCH_SIZE is SDRAM (64 MiB from 0xA8000000)
    // that no bare-metal image's sections or stack reach (see boot/link.x),
    // identity-mapped with the MMU off; the flag guarantees one owner.
    Some(unsafe { core::slice::from_raw_parts_mut(SCRATCH_BASE as *mut u8, SCRATCH_SIZE) })
}

/// Start of the RAM pool handed out by [`take_ram_pool`]: SDRAM from 16 MiB
/// up (above the scratch region), 16 KiB aligned so first-level page tables
/// can be carved from it.
pub const RAM_POOL_BASE: usize = 0xA900_0000;
/// Size of the RAM pool: the top 48 MiB of SDRAM.
pub const RAM_POOL_SIZE: usize = 48 * 1024 * 1024;

static mut POOL_TAKEN: bool = false;

/// Hands out the RAM pool once, as words: the kernel's physical frames
/// (page tables, process memory). Word-typed so page-table entries can be
/// read and written without casts.
pub fn take_ram_pool() -> Option<&'static mut [u32]> {
    // SAFETY: single core; called from main code with IRQs masked or before
    // any interrupt handler touches the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(POOL_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: RAM_POOL_BASE..+RAM_POOL_SIZE is SDRAM (docs/hw/memory-map.md)
    // that no image section, stack or other handout reaches (images live in
    // the first MiB, scratch at 8 MiB); word aligned; identity-mapped; the
    // flag guarantees one owner.
    Some(unsafe { core::slice::from_raw_parts_mut(RAM_POOL_BASE as *mut u32, RAM_POOL_SIZE / 4) })
}

/// Start of the port runner's pool ([`take_port_pool`]): right after the
/// scratch region, 4 MiB below [`RAM_POOL_BASE`]. Half-Life ran out of heap
/// at 35 of the X51v's 64 MiB (R298, runs 37-41) while the 4 MiB between
/// the scratch region and the pool sat unused: a port's modules and heap
/// take it (nothing else is placed there while the runner runs: the
/// loader's resident copy and its log blocks sit below 0xA8800000).
pub const PORT_POOL_BASE: usize = SCRATCH_BASE + SCRATCH_SIZE;
/// Size of the port runner's pool: from [`PORT_POOL_BASE`] to the top of
/// SDRAM (52 MiB).
pub const PORT_POOL_SIZE: usize = RAM_POOL_BASE + RAM_POOL_SIZE - PORT_POOL_BASE;

/// The port runner's pool as bytes: [`RAM_POOL_BASE`]'s pool and the 4 MiB
/// below it, under the same one-owner flag as [`take_ram_pool`] (the two
/// never both handed out).
pub fn take_port_pool() -> Option<&'static mut [u8]> {
    // SAFETY: single core; called from main code before any interrupt
    // handler touches the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(POOL_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: PORT_POOL_BASE..+PORT_POOL_SIZE is SDRAM (64 MiB from
    // 0xA8000000) past the scratch region and every image section, stack,
    // loader copy and log block (all below 0xA8800000); identity-mapped;
    // the flag guarantees one owner (the RAM pool is the same flag's).
    Some(unsafe { core::slice::from_raw_parts_mut(PORT_POOL_BASE as *mut u8, PORT_POOL_SIZE) })
}

/// Start of the OS's RAM ([`take_os_ram`], O4a): every MiB above the one
/// the runtime keeps (the loader's home, its logs, the trace ring, the card
/// log, the vectors and the cache-clean region all end by 0xA8600000).
pub const OS_RAM_BASE: usize = 0xA860_0000;
/// Size of the OS's RAM: to the top of SDRAM (58 MiB).
pub const OS_RAM_SIZE: usize = RAM_POOL_BASE + RAM_POOL_SIZE - OS_RAM_BASE;
/// Pages in the OS's RAM.
pub const OS_RAM_PAGES: usize = OS_RAM_SIZE / 4096;

/// The OS's RAM, held by the kernel (`rp-kernel-os`) and handed out page by
/// page: a token with no address of its own, so every page it gives is a
/// borrow of the token (one at a time), and the run it lends for good
/// ([`OsRam::lend`]) is marked so a page inside it is refused.
pub struct OsRam {
    /// Pages from the start lent for good (the shell's RAM).
    lent: usize,
    /// The lent pages are the kernel's for a while (Game Mode: their owner
    /// is suspended in the call, and they come back byte for byte).
    frozen: bool,
    /// A second run lent for good, `start..end` (the kernel's own pages:
    /// its stacks; `0..0` until [`OsRam::lend_kernel`]).
    kernel: (usize, usize),
    /// A run lent until given back ([`OsRam::lend_block`]), `0..0` when
    /// none is out.
    block: (usize, usize),
    /// Pages out as thread stacks ([`Self::lend_stack`]), each one's number
    /// and 1, or 0.
    stacks: [usize; STACKS],
    /// Runs of the lent pages their owner gave back for a while
    /// ([`OsRam::loan`]): the token's to hand out until
    /// [`OsRam::reclaim`]; `0..0` for a free slot.
    loans: [(usize, usize); LOANS],
}

/// Runs of the lent pages that may be given back at once (the shell's
/// radar memory: its rain, map layers and two views, os-slim R3; the cards
/// on the PC's tables; the room the startup's globe is made in, R1189;
/// the radio lists' and the station list's rooms, R1121).
pub const LOANS: usize = 8;

/// A run of the lent pages given back to the token ([`OsRam::loan`]):
/// the one way to have it again ([`OsRam::reclaim`]). Not `Clone`.
pub struct Loan {
    p: usize,
    n: usize,
}

impl Loan {
    /// Its pages, `p..p + n` (counted from [`OS_RAM_BASE`]).
    #[must_use]
    pub fn pages(&self) -> core::ops::Range<usize> {
        self.p..self.p + self.n
    }
}

/// Pages of the OS's RAM lent by [`OsRam::lend_block`] until
/// [`OsRam::block_back`]: Game Mode's chain block (the kernel builds a
/// game's checked DMA chains in it). Its words at RAM's own address, so
/// [`Block::phys`] is what a descriptor names. Not `Clone`: one handle.
pub struct Block {
    at: *mut u32,
    words: usize,
}

// SAFETY: a run of RAM only this handle reaches (the token refuses it
// while it is out); single core.
unsafe impl Send for Block {}

impl Block {
    /// Its words.
    pub fn words(&mut self) -> &mut [u32] {
        // SAFETY: the run `lend_block` checked and marked, which the token
        // refuses to anything else until `block_back` consumes this handle;
        // the borrow is of the handle.
        unsafe { core::slice::from_raw_parts_mut(self.at, self.words) }
    }

    /// Its first byte's physical address.
    #[must_use]
    pub fn phys(&self) -> u32 {
        self.at as usize as u32
    }
}

/// The OS's RAM, once (the RAM pool's flag: the two are never both out, nor
/// is the scratch region, which lies inside it: from 2026-12-10 to 12-16 the
/// OS's Bluetooth and Wi-Fi took the scratch, 2 MiB into the picture store,
/// and each wrote over the other).
pub fn take_os_ram() -> Option<OsRam> {
    // SAFETY: as below.
    if unsafe { core::ptr::addr_of_mut!(SCRATCH_TAKEN).replace(true) } {
        return None;
    }
    // SAFETY: single core; called from main code before any interrupt
    // handler touches the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(POOL_TAKEN).replace(true) };
    (!taken).then_some(OsRam {
        lent: 0,
        frozen: false,
        kernel: (0, 0),
        block: (0, 0),
        stacks: [0; STACKS],
        loans: [(0, 0); LOANS],
    })
}

/// Thread stacks [`OsRam::lend_stack`] has out at once: an old program's
/// eight threads less the two whose stacks the kernel keeps.
pub const STACKS: usize = 6;

impl OsRam {
    /// Lends the first `pages` pages for good (once): the shell's RAM, as
    /// words. `None` if lent already or too many.
    pub fn lend(&mut self, pages: usize) -> Option<&'static mut [u32]> {
        if self.lent != 0 || pages == 0 || pages > OS_RAM_PAGES {
            return None;
        }
        self.lent = pages;
        // SAFETY: OS_RAM_BASE..+OS_RAM_SIZE is SDRAM no image section, stack
        // or runtime record reaches (all below OS_RAM_BASE, boot/link.x),
        // RAM at its own address under the bring-up map and the kernel's;
        // the token is taken once (POOL_TAKEN) and lends once, and every
        // page it hands out later is outside this run (`page`) except
        // while `frozen`, when the run's owner is suspended.
        Some(unsafe { core::slice::from_raw_parts_mut(OS_RAM_BASE as *mut u32, pages * 1024) })
    }

    /// Lends pages `p..p + n` for good (once): the kernel's own pages (its
    /// threads' stacks, os-build.md O4b), as words; never again handed out
    /// by [`Self::page`] or [`Self::run`]. `None` if lent already, past the
    /// end, or inside the shell's run.
    pub fn lend_kernel(&mut self, p: usize, n: usize) -> Option<&'static mut [u32]> {
        let end = p.checked_add(n)?;
        if self.kernel.1 != 0 || n == 0 || end > OS_RAM_PAGES || p < self.lent {
            return None;
        }
        self.kernel = (p, end);
        // SAFETY: inside the OS's RAM (above, as for `lend`) and outside the
        // shell's run; lent once, and `run` refuses any page of it from now
        // on, so this is the one reference to these pages.
        Some(unsafe {
            core::slice::from_raw_parts_mut((OS_RAM_BASE + p * 4096) as *mut u32, n * 1024)
        })
    }

    /// Pages lent for good.
    #[must_use]
    pub fn lent(&self) -> usize {
        self.lent
    }

    /// Whole pages `words` (inside the lent run) given back by their owner
    /// for a while: the token's to hand out ([`Self::page`], [`Self::run`])
    /// until [`Self::reclaim`]. `words` is consumed, the one reference.
    /// `None` (and `words` gone) if it isn't whole pages of the lent run,
    /// overlaps a run already given back, or every slot is used.
    pub fn loan(&mut self, words: &'static mut [u32]) -> Option<Loan> {
        let at = words.as_ptr() as usize;
        let n = words.len() / 1024;
        let p = at.checked_sub(OS_RAM_BASE)? / 4096;
        if !at.is_multiple_of(4096) || words.len() != n * 1024 || n == 0 || p + n > self.lent {
            return None;
        }
        if self.loans.iter().any(|&(s, e)| p < e && s < p + n) {
            return None;
        }
        let slot = self.loans.iter_mut().find(|l| l.1 == 0)?;
        *slot = (p, p + n);
        Some(Loan { p, n })
    }

    /// A run given back ([`Self::loan`]) its the again: its words. The
    /// kernel takes every page of it back from wherever it lent them first
    /// (each page free in its frame allocator), so nothing else reaches
    /// them.
    pub fn reclaim(&mut self, loan: Loan) -> &'static mut [u32] {
        if let Some(l) = self
            .loans
            .iter_mut()
            .find(|l| **l == (loan.p, loan.p + loan.n))
        {
            *l = (0, 0);
        }
        // SAFETY: the run a `loan` checked (whole pages of the lent run, so
        // the OS's RAM at its own address) and consumed its the reference
        // for; `Loan` isn't `Clone` and is consumed here, so this is that
        // run's one reference again; the token no longer hands its pages
        // out (the slot is cleared), and the borrows it gave are of the
        // token, over by now.
        unsafe {
            core::slice::from_raw_parts_mut(
                (OS_RAM_BASE + loan.p * 4096) as *mut u32,
                loan.n * 1024,
            )
        }
    }

    /// The runs given back now (`0..0` for a free slot).
    #[must_use]
    pub fn loans(&self) -> [(usize, usize); LOANS] {
        self.loans
    }

    /// Whether `p..end` lies inside one run given back.
    fn loaned(&self, p: usize, end: usize) -> bool {
        self.loans.iter().any(|&(s, e)| s <= p && end <= e && s < e)
    }

    /// Makes the lent pages the kernel's (`true`, Game Mode's freeze: their
    /// owner is suspended in the call until `false`, by which time every
    /// byte is back as it was).
    pub fn set_frozen(&mut self, on: bool) {
        self.frozen = on;
    }

    /// Takes the lent run back to its first `pages` (the user gave the
    /// rest up, consuming its slice of it). Never grows it.
    pub fn shrink(&mut self, pages: usize) {
        self.lent = self.lent.min(pages);
    }

    /// Lends pages `p..p + n` until [`Self::block_back`] (one block at a
    /// time): Game Mode's chain block, a run the kernel's allocator gave it
    /// (os-build.md O4c-5). Refused by [`Self::page`] and [`Self::run`]
    /// while out. `None` with a block out, past the end, inside the
    /// kernel's own pages, or inside the shell's run unless it is frozen.
    pub fn lend_block(&mut self, p: usize, n: usize) -> Option<Block> {
        let end = p.checked_add(n)?;
        let (ks, ke) = self.kernel;
        if self.block.1 != 0
            || n == 0
            || end > OS_RAM_PAGES
            || (p < self.lent && !self.frozen && !self.loaned(p, end))
            || (p < ke && ks < end)
        {
            return None;
        }
        self.block = (p, end);
        Some(Block {
            at: (OS_RAM_BASE + p * 4096) as *mut u32,
            words: n * 1024,
        })
    }

    /// The block back: its pages the token's to hand out again.
    pub fn block_back(&mut self, b: Block) {
        if b.phys() as usize == OS_RAM_BASE + self.block.0 * 4096 {
            self.block = (0, 0);
        }
    }

    /// Lends page `p` until [`Self::stack_back`]: the kernel stack of one of
    /// an old program's threads (ADR-0043 rule 9), a page the kernel's
    /// allocator gave it. Refused by [`Self::page`] and [`Self::run`] while
    /// out. `None` where [`Self::lend_block`] would refuse it, or with
    /// [`STACKS`] out.
    pub fn lend_stack(&mut self, p: usize) -> Option<&'static mut [u32]> {
        let slot = self.stacks.iter().position(|&s| s == 0)?;
        // (every rule of `run`: no page that is anyone's)
        self.run(p, 1)?;
        self.stacks[slot] = p + 1;
        // SAFETY: a page `run` would lend, so nobody else's reference is
        // out, and refused to everyone from now on by the slot, until
        // `stack_back` consumes this one reference.
        Some(unsafe { core::slice::from_raw_parts_mut((OS_RAM_BASE + p * 4096) as *mut u32, 1024) })
    }

    /// A stack back, its thread ended: its page, the token's to hand out
    /// again; or the words themselves if they were never lent here.
    pub fn stack_back(&mut self, words: &'static mut [u32]) -> Result<usize, &'static mut [u32]> {
        let p = (words.as_ptr() as usize).wrapping_sub(OS_RAM_BASE) / 4096;
        match self.stacks.iter_mut().find(|s| **s == p + 1) {
            Some(s) => {
                *s = 0;
                Ok(p)
            }
            None => Err(words),
        }
    }

    /// The CPLD's shadow table ([`CPLD_TABLE`]) while the shell, its
    /// holder (`take_cpld`), is frozen: Game Mode's kernel copies it into a
    /// game's board page and the game's back (os-build.md O4c-5). `None`
    /// unless frozen.
    pub fn cpld_table(&mut self) -> Option<&mut [u32; CPLD_TABLE_WORDS]> {
        if !self.frozen {
            return None;
        }
        // SAFETY: the shared table's 10 words in low RAM (identity-mapped);
        // its holder is suspended in the call while frozen, and the borrow
        // is of the token, so this is the only reference in use.
        Some(unsafe { &mut *(CPLD_TABLE as *mut [u32; CPLD_TABLE_WORDS]) })
    }

    /// DMA channel `ch` lent from the shell while it is frozen (Game Mode's
    /// game drives the audio's and the 2700G feed's channels the shell
    /// holds). `None` unless frozen. The kernel halts and drops the handle
    /// before it thaws the shell.
    pub fn lend_dma(&mut self, ch: u32) -> Option<rp_hal_pxa27x::dma::Dma> {
        if !self.frozen {
            return None;
        }
        // SAFETY: the channel's owner, the shell, is suspended in the call
        // while frozen (its transfers stopped by its suspend), and the
        // kernel drops this handle before the thaw.
        unsafe { rp_hal_pxa27x::rt::lend_dma(ch) }
    }

    /// The MMC/SD controller lent from the shell while it is frozen (Game
    /// Mode's swap file: the shell's own card driver sits frozen between
    /// commands, its card log settled by its suspend). `None` unless
    /// frozen. The kernel drops the handle before it thaws the shell.
    pub fn lend_mmc(&mut self) -> Option<Mmio> {
        if !self.frozen {
            return None;
        }
        // SAFETY: the controller's owner, the shell, is suspended in the
        // call while frozen (its card log flushed by its suspend, no card
        // command in flight), and the kernel drops this before the thaw.
        unsafe { rp_hal_pxa27x::rt::lend_mmc() }
    }

    /// The CF socket's windows lent to the kernel while the shell is
    /// frozen, as [`Self::lend_mmc`] (R788: Game Mode's swap file on the
    /// CF card). `None` unless frozen; dropped before the thaw.
    pub fn lend_cf(&mut self) -> Option<(Mmio, Mmio)> {
        if !self.frozen {
            return None;
        }
        // SAFETY: the windows' owner, the shell, is suspended in the call
        // while frozen (no CF command in flight: its transfers are
        // synchronous), and the kernel drops these before the thaw.
        unsafe { cf_windows() }
    }

    /// Page `p` (counted from [`OS_RAM_BASE`]) for the kernel. `None` past
    /// the end, or inside the lent run unless it is frozen.
    pub fn page(&mut self, p: usize) -> Option<&mut [u32; 1024]> {
        self.run(p, 1)
            .and_then(|w| <&mut [u32; 1024]>::try_from(w).ok())
    }

    /// Page `src` copied onto page `dst`, each as [`Self::page`] allows:
    /// straight, with no page between (a bounce page cost the image 4 KB
    /// of RAM and the copy twice the bytes moved). False if either is
    /// refused or they are the same page.
    pub fn copy_page(&mut self, dst: usize, src: usize) -> bool {
        if dst == src {
            return false;
        }
        let Some(from) = self.page(src).map(|s| s.as_ptr()) else {
            return false;
        };
        let Some(to) = self.page(dst) else {
            return false;
        };
        // SAFETY: both pages passed `run`'s checks (the OS's RAM, not lent
        // unless frozen, not the kernel's own nor the block), and they are
        // different pages, so the read and the write don't overlap; `from`
        // points at RAM that stays mapped, and nothing else holds it while
        // the token is borrowed here.
        unsafe { core::ptr::copy_nonoverlapping(from, to.as_mut_ptr(), 1024) };
        true
    }

    /// Pages `p..p + n` as words, as [`Self::page`] (a first-level table's
    /// four pages).
    pub fn run(&mut self, p: usize, n: usize) -> Option<&mut [u32]> {
        let end = p.checked_add(n)?;
        let (ks, ke) = self.kernel;
        let (bs, be) = self.block;
        if n == 0
            || end > OS_RAM_PAGES
            || (p < self.lent && !self.frozen && !self.loaned(p, end))
            || (p < ke && ks < end)
            || (p < be && bs < end)
            || self.stacks.iter().any(|&s| p < s && s <= end)
        {
            return None;
        }
        // SAFETY: inside the OS's RAM (above); not lent (the lent run is a
        // prefix, so a run starting past it is wholly outside it), or lent
        // and frozen (its owner suspended), or inside a run its owner gave
        // back (`loan` consumed its reference; `reclaim` ends the borrow
        // first, as it takes the token); not the kernel's own pages
        // (checked above), nor the lent block or a lent stack; the borrow is of the
        // token, so this is the only reference the token has out.
        Some(unsafe {
            core::slice::from_raw_parts_mut((OS_RAM_BASE + p * 4096) as *mut u32, n * 1024)
        })
    }
}

/// [`take_ram_pool`] as bytes, for test images that need large buffers
/// (storage soaks): the same pool, the same one owner.
pub fn take_ram_pool_bytes() -> Option<&'static mut [u8]> {
    take_ram_pool().map(|w| {
        let len = w.len() * 4;
        // SAFETY: the pool's own words, reborrowed as bytes (u8 has no
        // alignment or validity requirement); `w` is consumed, so this is
        // the one reference.
        unsafe { core::slice::from_raw_parts_mut(w.as_mut_ptr().cast::<u8>(), len) }
    })
}
