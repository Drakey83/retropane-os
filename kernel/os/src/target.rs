//! The kernel's memory under the OS image (O4a).

use rp_hal_pxa27x::mmu::{Memory, X51V_BRINGUP};
use rp_hal_pxa27x::rt::Global;
use rp_hal_pxa27x::{cpu, devmap, diag, sram_map};
use rp_hal_x51v::devices::{OS_RAM_BASE, OS_RAM_PAGES, OsRam, take_os_ram};
use rp_kernel_mm::arm::{self, Ap, Attrs, Cache};
use rp_kernel_mm::frames::Frames;
use rp_kernel_mm::layout;
use rp_kernel_mm::pagetable::{FrameAlloc, Mmu, PageTables, PhysMem};

/// The first frame's physical address.
pub const BASE: u32 = OS_RAM_BASE as u32;
/// The kernel's own ARM domain.
pub const KERNEL_DOMAIN: u32 = 0;

/// Every driver host's domain open (O5 P6): the DACR's host bits before
/// `hosts::start` closes them to every thread until it touches them.
pub const HOSTS_OPEN: u32 = rp_hal_pxa27x::hosts::HOST_MASK & 0x5555_5555;

/// The first-level table's 16 KiB while the map is built: the OS RAM's top
/// four pages (16 KiB aligned), until it moves into on-chip SRAM.
const L1_BUILD_PAGE: usize = OS_RAM_PAGES - 4;

/// The kernel's own pages, lent for good under the OS RAM's top (or under
/// the build-time table, if it stayed): a 4 KiB stack for the idle thread
/// and each game thread, the profiler's sample page, and the board page a
/// game granted the CPLD is lent (O4c-5) (os-build.md O4b;
/// the test kernel's G7a measured 275 of 1024 words never written on its
/// deepest game stack, and every game's run logs the margin again). Above
/// them, the frozen shell's table: a word a shell page, as many pages as
/// the shell keeps needs (6 for 5,564 pages; a static sized for all of the
/// OS's RAM was 59 KB of the image's RAM for good).
pub(crate) const KERNEL_PAGES: usize =
    3 + game::OLD_PROGRAMS as usize + rp_hal_user::GAME_THREADS as usize;

/// Where the first-level table lives.
enum L1 {
    /// In the OS's RAM, at page `L1_BUILD_PAGE` (while the map is built).
    Ram,
    /// In on-chip SRAM (ADR-0006 rule 1), from the switch on.
    Sram(&'static mut [u32; 4096]),
}

/// The kernel's memory: the OS's RAM and the first-level table.
pub struct Kernel {
    ram: Option<OsRam>,
    l1: L1,
    /// The pages the kernel's frames start at (the shell's run before it).
    first_frame: usize,
    /// The kernel's own pages ([`KERNEL_PAGES`]), until Game Mode takes them.
    own: Option<&'static mut [u32]>,
}

static KERNEL: Global<Kernel> = Global::new(Kernel {
    ram: None,
    l1: L1::Ram,
    first_frame: 0,
    own: None,
});
/// The frame allocator and the page tables: all-zero when empty, in their
/// own statics so they cost the image nothing but `.bss`.
static FRAMES: Global<Frames<OS_RAM_PAGES>> = Global::new(Frames::new());
static TABLES: Global<PageTables> = Global::new(PageTables::new());

/// The OS's RAM seen as physical memory by the page tables.
pub struct Mem<'a> {
    k: &'a mut Kernel,
}

impl Mem<'_> {
    fn page(&mut self, phys: u32) -> &mut [u32; 1024] {
        let p = ((phys - BASE) / 4096) as usize;
        self.k
            .ram
            .as_mut()
            .and_then(|r| r.page(p))
            .unwrap_or_else(|| panic!("kernel: page {phys:#010x} isn't the kernel's"))
    }
}

impl PhysMem for Mem<'_> {
    fn l1(&mut self) -> &mut [u32; 4096] {
        if let L1::Sram(t) = &mut self.k.l1 {
            return t;
        }
        let ram = self.k.ram.as_mut().unwrap_or_else(|| unreachable!());
        // The build-time table: four pages, reached one at a time is not
        // enough for a table, so it is reached as the run it is.
        ram.run(L1_BUILD_PAGE, 4)
            .and_then(|w| <&mut [u32; 4096]>::try_from(w).ok())
            .unwrap_or_else(|| unreachable!())
    }
    fn l1_phys(&self) -> u32 {
        match self.k.l1 {
            L1::Ram => BASE + L1_BUILD_PAGE as u32 * 4096,
            L1::Sram(_) => diag::SRAM_BASE,
        }
    }
    fn sync(&mut self, phys: u32, len: u32) {
        // RAM is at its own address in both maps; the SRAM has a window.
        let sram = diag::SRAM_BASE..diag::SRAM_BASE + diag::SRAM_SIZE as u32;
        let at = if sram.contains(&phys) {
            devmap::va(phys as usize) as u32
        } else {
            phys
        };
        cpu::clean_range(at, len);
    }
    fn l2(&mut self, phys: u32) -> &mut [u32; 256] {
        let off = ((phys % 4096) / 4) as usize;
        let page = self.page(phys & !0xFFF);
        (&mut page[off..off + 256])
            .try_into()
            .unwrap_or_else(|_| unreachable!())
    }
    fn frame_phys(&self, f: usize) -> u32 {
        BASE + f as u32 * 4096
    }
    fn phys_frame(&self, phys: u32) -> usize {
        ((phys - BASE) / 4096) as usize
    }
    fn zero(&mut self, phys: u32) {
        self.page(phys).fill(0);
        // Written at RAM's own address; a process reads it at another
        // (VIVT): to RAM, and these lines dropped.
        cpu::clean_invalidate_range(phys, 4096);
    }
    fn copy(&mut self, dst: u32, src: u32) {
        let (d, s) = (
            ((dst - BASE) / 4096) as usize,
            ((src - BASE) / 4096) as usize,
        );
        let copied = self.k.ram.as_mut().is_some_and(|r| r.copy_page(d, s));
        if !copied {
            panic!("kernel: page {src:#010x} not copied onto {dst:#010x}");
        }
        cpu::clean_invalidate_range(dst, 4096);
    }
    fn with_page<R>(&mut self, phys: u32, f: impl FnOnce(&mut [u8; 4096]) -> R) -> R {
        let page: &mut [u8; 4096] = rp_hal_mem::words_as_bytes_mut(self.page(phys))
            .try_into()
            .unwrap_or_else(|_| unreachable!());
        let r = f(page);
        cpu::clean_invalidate_range(phys, 4096);
        r
    }
    fn kernel_page(&mut self, phys: u32) -> &mut [u8; 4096] {
        rp_hal_mem::words_as_bytes_mut(self.page(phys))
            .try_into()
            .unwrap_or_else(|_| unreachable!())
    }
}

/// The XScale's caches and TLBs for the page tables.
pub struct XscaleMmu;

impl Mmu for XscaleMmu {
    fn clean_page(&mut self, mva: u32) {
        cpu::clean_invalidate_range(mva, 4096);
    }
    fn invalidate_tlb(&mut self, mva: u32) {
        cpu::invalidate_tlb_entry(mva);
    }
    fn clean_all(&mut self) {
        cpu::clean_invalidate_all();
    }
    fn invalidate_tlb_all(&mut self) {
        cpu::invalidate_tlb_all();
    }
}

fn cache_for(m: Memory) -> Cache {
    match m {
        Memory::Normal => Cache::WriteBack,
        Memory::WriteCombine => Cache::WriteCombine,
        Memory::Device => Cache::Device,
    }
}

/// What [`boot`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Booted {
    /// The first-level table's physical address.
    pub l1: u32,
    /// Whether it went into on-chip SRAM.
    pub l1_in_sram: bool,
}

/// The kernel's map built and switched to: RAM at its own address and the
/// exception vectors as the bring-up map had them, every device window at
/// its kernel address; then the first-level table moved into on-chip SRAM.
/// Call it first: after `rt::init_mmu`, before any device is taken (a
/// handle taken before keeps the identity address, which the kernel's map
/// leaves empty).
///
/// # Errors
/// The OS's RAM is out already, or a section wouldn't map.
pub fn boot() -> Result<Booted, &'static str> {
    let ram = take_os_ram().ok_or("the OS's RAM is out already")?;
    // The cycle counter from the start: every interrupt's arrival goes into
    // the timing pool (`rt::irq_pool`, ADR-0029's source A), which keys
    // Game Mode's swap file.
    rp_hal_pxa27x::rt::cycle_counter_start();
    let l1 = KERNEL.with(|k| -> Result<u32, &'static str> {
        k.ram = Some(ram);
        k.l1 = L1::Ram;
        let mut mem = Mem { k };
        mem.l1().fill(0);
        let phys = mem.l1_phys();
        cpu::clean_range(phys, 16 * 1024);
        let ram = X51V_BRINGUP
            .iter()
            .filter(|r| r.memory == Memory::Normal && r.phys >= layout::RAM_PHYS)
            .map(|r| (r.virt, r.phys, r.len, r.memory));
        let devices = devmap::KERNEL_WINDOWS
            .iter()
            .map(|w| (w.virt, w.phys, w.len, w.memory));
        for (virt, phys, len, memory) in ram.chain(devices) {
            let attrs = Attrs {
                ap: Ap::Kernel,
                cache: cache_for(memory),
            };
            let mut off = 0;
            while off < len {
                // O5 P6: a driver class's device in its host's domain
                // (open to all until `hosts::start`, after the abort
                // handler is in)
                let domain = if memory == Memory::Normal {
                    KERNEL_DOMAIN
                } else {
                    rp_hal_pxa27x::hosts::of_phys(phys + off)
                        .map_or(KERNEL_DOMAIN, rp_hal_pxa27x::hosts::Host::domain)
                };
                TABLES
                    .with(|t| t.map_section(&mut mem, virt + off, phys + off, domain, attrs))
                    .map_err(|e| e.name())?;
                off += 1 << 20;
            }
        }
        Ok(phys)
    })?;
    cpu::set_dacr(arm::dacr(1 << KERNEL_DOMAIN) | HOSTS_OPEN);
    cpu::switch_table(l1);
    devmap::use_kernel_map();
    // ADR-0006 rule 1: the table into on-chip SRAM, so TLB refills read
    // on-chip memory (5.2x cheaper misses, docs/perf.md). Reached through
    // its window, so only now.
    let moved = diag::take_sram_range(sram_map::PAGE_TABLES)
        .and_then(|w| <&mut [u32; 4096]>::try_from(&mut w[..4096]).ok())
        .map(|table| {
            diag::move_l1_table_at(table, diag::SRAM_BASE);
            KERNEL.with(|k| k.l1 = L1::Sram(table));
        })
        .is_some();
    Ok(Booted {
        l1: if moved { diag::SRAM_BASE } else { l1 },
        l1_in_sram: moved,
    })
}

/// The shell's RAM: the OS's RAM from its start (every page but the
/// first-level table's while it is still in RAM), lent for good, as words.
/// The shell carves what it needs and gives the rest back ([`give_back`]).
/// `None` before [`boot`] or a second time.
pub fn lend_shell() -> Option<&'static mut [u32]> {
    KERNEL.with(|k| {
        let most = match k.l1 {
            L1::Ram => L1_BUILD_PAGE,
            L1::Sram(_) => OS_RAM_PAGES,
        };
        k.ram.as_mut()?.lend(most)
    })
}

/// The shell's unused tail, back to the kernel: every whole page of it (and
/// any past the lent run) become the kernel's frames, but the kernel's own
/// ([`KERNEL_PAGES`], at the top). The shell's pages become frames too,
/// held (allocated, one each) while the shell runs: Game Mode's freeze
/// frees them for the game and its thaw takes them back. The pages the
/// shell keeps. `rest` must be the lent run's tail.
///
/// # Errors
/// `rest` isn't the lent run's tail, or the frames refused it.
pub fn give_back(rest: &'static mut [u32]) -> Result<usize, &'static str> {
    let start = rest.as_ptr().addr();
    let end = start + rest.len() * 4;
    KERNEL.with(|k| -> Result<usize, &'static str> {
        let ram = k.ram.as_mut().ok_or("no OS RAM")?;
        if end != OS_RAM_BASE + ram.lent() * 4096 || start < OS_RAM_BASE {
            return Err("not the lent run's tail");
        }
        let keep = (start - OS_RAM_BASE).div_ceil(4096);
        ram.shrink(keep);
        let own = KERNEL_PAGES + keep.div_ceil(1024);
        let top = match k.l1 {
            L1::Ram => L1_BUILD_PAGE,
            L1::Sram(_) => OS_RAM_PAGES,
        }
        .checked_sub(own)
        .filter(|&t| t >= keep)
        .ok_or("no room for the kernel's pages")?;
        k.own = Some(
            ram.lend_kernel(top, own)
                .ok_or("no room for the kernel's pages")?,
        );
        FRAMES.with(|f| -> Result<(), &'static str> {
            f.add_range(0, top).map_err(|e| e.name())?;
            if (0..keep).all(|p| f.take(p)) {
                Ok(())
            } else {
                Err("the shell's pages wouldn't hold")
            }
        })?;
        k.first_frame = keep;
        Ok(keep)
    })
}

/// The image's busiest code ([`rp_hal_pxa27x::rt::fast_code`]) put onto the
/// SRAM's unused ranges, page by page, at the addresses it has (ADR-0006's
/// amendment): the pages moved, and the code's bytes. After [`give_back`]
/// (a second-level table is a frame).
///
/// Rule 0: Dell's system leaves that memory nearly unused, and the textbook
/// links fast code to addresses of its own, reached by long jumps, and copies
/// it at start. Ours changes one word of the page table a page: every call
/// stays as it was, and where the SRAM ends the rest runs on from the main
/// memory.
///
/// # Errors
/// No frame for a table; what was moved until then stays moved.
#[inline(never)]
#[optimize(size)]
pub fn fast_code() -> Result<(usize, usize), &'static str> {
    let code = rp_hal_pxa27x::rt::fast_code();
    let mut at = code.start;
    let free = [
        sram_map::KERNEL_LOW,
        sram_map::KERNEL_MID,
        // (the last is the programs' busiest pages': `room_near`)
    ];
    for range in free {
        if at >= code.end {
            break;
        }
        let Some(words) = diag::take_sram_range(range) else {
            continue;
        };
        let mut to = diag::SRAM_BASE + range.at as u32;
        for page in words.as_chunks_mut::<1024>().0 {
            if at >= code.end || !rp_hal_pxa27x::rt::copy_fast_page(at, page) {
                break;
            }
            KERNEL.with(|k| {
                FRAMES.with(|frames| {
                    TABLES
                        .with(|t| t.repoint(&mut Mem { k }, frames, &mut XscaleMmu, at as u32, to))
                        .map_err(|e| e.name())
                })
            })?;
            at += 4096;
            to += 4096;
        }
    }
    Ok(((at - code.start) / 4096, code.len()))
}

/// Whole pages of the shell's RAM lent back to the kernel for a while
/// ([`pool_loan`]): the one way to have them again ([`pool_reclaim`]).
pub struct PoolLoan(rp_hal_x51v::devices::Loan);

/// `words` (whole pages of the shell's RAM, consumed) lent to the kernel
/// until [`pool_reclaim`]: its frames free for apps and games, handed out
/// after every other (`Frames::set_last`), so taking them back rarely finds
/// one held. The shell's radar memory while the radar is idle (os-slim R3).
///
/// Rule 0: Linux's CMA lends a contiguous region to movable allocations and
/// migrates them out when its the goal is it; Windows CE gives nothing back
/// once a process has it. Ours lends the run and hands it out last, so the
/// user gets it back without moving anything unless memory ran short.
///
/// # Errors
/// Not whole pages of the shell's RAM, or every loan slot in use (`words`
/// is gone either way: the caller's memory is lost until the next start,
/// which a host test rules out for the shell's own carves).
pub fn pool_loan(words: &'static mut [u32]) -> Result<PoolLoan, &'static str> {
    let loan = KERNEL.with(|k| k.ram.as_mut().and_then(|r| r.loan(words)));
    let loan = loan.ok_or("not the shell's whole pages")?;
    let last = last_run();
    FRAMES.with(|f| {
        f.set_last(last.0, last.1);
        for p in loan.pages() {
            // (each page of the shell's RAM is held alone: `give_back`)
            let _ = f.free(p);
        }
    });
    Ok(PoolLoan(loan))
}

/// A run lent with [`pool_loan`] the shell's again: its words, as they
/// were left or not (whatever the kernel lent them for wrote there).
///
/// # Errors
/// A page of it still held (an app's or a game's): nothing changed, the
/// loan handed back to try again.
pub fn pool_reclaim(loan: PoolLoan) -> Result<&'static mut [u32], PoolLoan> {
    let pages = loan.0.pages();
    let took = FRAMES.with(|f| {
        for p in pages.clone() {
            if !f.take(p) {
                for q in pages.start..p {
                    let _ = f.free(q);
                }
                return false;
            }
        }
        true
    });
    if !took {
        return Err(loan);
    }
    let words = KERNEL.with(|k| match k.ram.as_mut() {
        Some(r) => Ok(r.reclaim(loan.0)),
        None => Err(loan),
    });
    let last = last_run();
    FRAMES.with(|f| {
        f.set_last(last.0, last.1);
        if words.is_err() {
            for p in pages {
                let _ = f.free(p);
            }
        }
    });
    words
}

/// The frames handed out last: from the first run lent back to the last
/// (`0..0` for none).
fn last_run() -> (usize, usize) {
    let loans = KERNEL.with(|k| k.ram.as_ref().map(OsRam::loans));
    let runs = loans.into_iter().flatten().filter(|&(s, e)| s < e);
    let (s, e) = runs.fold((usize::MAX, 0), |(s, e), (a, b)| (s.min(a), e.max(b)));
    (s.min(e), e)
}

/// Frames free, and the largest free block's order.
#[must_use]
pub fn free_frames() -> (usize, Option<usize>) {
    FRAMES.with(|f| (f.free_frames(), f.largest_free_order()))
}

/// The kernel's own pages, once (Game Mode's stacks).
pub(crate) fn take_own() -> Option<&'static mut [u32]> {
    KERNEL.with(|k| k.own.take())
}

/// Runs `f` with the frames, the tables and the memory (O4b's VM).
pub fn with_memory<R>(
    f: impl FnOnce(&mut Frames<OS_RAM_PAGES>, &mut PageTables, &mut Mem<'_>) -> R,
) -> R {
    KERNEL.with(|k| FRAMES.with(|frames| TABLES.with(|t| f(frames, t, &mut Mem { k }))))
}

/// The frame allocator (for the VM's trait users).
pub fn allocate(order: usize) -> Option<usize> {
    FRAMES.with(|f| FrameAlloc::alloc(f, order))
}

mod app;
mod game;
mod rooms;
pub use app::*;
pub use game::*;
pub use rooms::*;
