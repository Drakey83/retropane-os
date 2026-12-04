//! Game Mode from the shell (os-build.md O4b): one call, [`run_game`], that
//! suspends the shell in it, runs a game as the one user process (G7's
//! grants and checked calls, ported from the test kernel, `boot/kernel`),
//! and returns when the game has gone by any way out.
//!
//! The shell's thread is the scheduler's first thread for the call's length
//! and waits in it; the game's threads, an idle thread, and the shell's
//! wait (a watch every 100 ms: Power held, the game's run) are all there
//! is. Before the game starts its image is loaded and relocated into kernel
//! frames and the shell's RAM is frozen (`freeze`); after it ends every
//! grant is taken back, every frame of the game freed, and the shell's RAM
//! thawed into the same pages.

use rp_hal_api::DmaEngine as _;
use rp_hal_pxa27x::clocks::{self, POINTS, Point};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::rt::{self, Global};
use rp_hal_pxa27x::user::{self, Frame};
use rp_hal_pxa27x::{cpu, diag, iwmmxt, thread};
use rp_hal_user::{
    Device, GAME_THREADS, ICACHE_LOCK_MOST, PROFILE_DRAIN, PROFILE_EVENT, PROFILE_STOP,
    PROFILE_TIMER, SYS_CACHE, SYS_CLOCK, SYS_DMA, SYS_EXIT, SYS_ICACHE, SYS_LARGE_CACHE,
    SYS_PROFILE, SYS_REPORT, SYS_SLEEP, SYS_THREAD,
};
use rp_kernel_gamemode::dma::{self as gdma, CacheOp, Desc, GameMemory};
use rp_kernel_gamemode::{clock as gclock, profile as gprofile};
use rp_kernel_mm::arm::{self, Ap, Cache};
use rp_kernel_mm::domains::{self, Domains};
use rp_kernel_mm::layout;
use rp_kernel_mm::pagetable::FrameAlloc;
use rp_kernel_mm::space::{
    AddressSpace, Backing, IoError, PageCache, Prot, Region, Vm, access_for,
};
use rp_kernel_mm::zpool::ZPool;
use rp_kernel_pe::{Image, Protection, Relocations, dir};
use rp_kernel_sched::{Eid, LOWEST, Scheduler, Tid};
use rp_mode::{Failed, Manager, Mode, StepFailed, Tier};

use super::{BASE, FRAMES, KERNEL, Kernel, Mem, OS_RAM_PAGES, TABLES, XscaleMmu};
use crate::freeze;

/// Where a game's image is loaded in its slot.
const LOAD_BASE: u32 = layout::PROCESS_IMAGE_BASE;
/// The most pages an image may have (4 MiB).
pub const IMAGE_PAGES: usize = 1024;
/// The game's stacks: thread `k`'s top is `STACKS_TOP - k * STACK_SPAN`,
/// each `STACK_SPAN` long, demand-zero (only what a thread touches costs a
/// frame); the runner's first thread wants 2 MiB.
const STACKS_TOP: u32 = rp_hal_user::STACKS_TOP;
const STACK_SPAN: u32 = rp_hal_user::STACK_SPAN;
const STACKS_LEN: u32 = STACK_SPAN * GAME_THREADS;
/// The game's image as a page-cache object.
const GAME_OBJECT: u32 = 1;
/// The physical windows a game is given read only.
const OST_PHYS: u32 = 0x40A0_0000;
const DMA_PHYS: u32 = 0x4000_0000;

/// Error codes a call returns (`0xFFFFFFxx`, as the test kernel's).
const ERR: u32 = 0xFFFF_FF00;
const ERR_FAULT: u32 = ERR | 0xFE;
const ERR_NOT_YOURS: u32 = ERR | 0xFA;
const ERR_BAD_CALL: u32 = ERR | 0xF9;
const ERR_BUSY: u32 = ERR | 0xF8;

/// The priorities: the shell's thread waits in the call; a game's first
/// thread, its second one step more urgent (the screen pump pre-empts the
/// frame, as the bare image's timer interrupt did).
const SHELL_PRIORITY: u8 = 150;
const GAME_PRIORITY: u8 = 100;
/// The shell's watch over the game: every 100 ms (the OS timer's 3.25 MHz).
const WATCH_TICKS: u32 = 325_000;
/// Power held this many watches leaves the game (3 s, R366).
const POWER_WATCHES: u32 = 30;

/// What the game is and what it gets.
pub struct Game<'a> {
    /// Its PE image (read from the card by the shell; loaded before the
    /// shell's RAM is frozen, so it may lie there).
    pub image: &'a [u8],
    /// Its large region's bytes (whole MiB), mapped in sections.
    pub large: u32,
    /// The shell's devices quieted before its RAM is frozen (nothing may
    /// write into it after: its DMA idle, its card log settled); false
    /// refuses the game with nothing changed.
    pub suspend: &'a mut dyn FnMut() -> bool,
    /// The shell's devices set up again after the thaw.
    pub resume: &'a mut dyn FnMut(),
    /// The "Game not responding" question shown (true) or taken away: the
    /// manager's watchdog (5 s with no system call). Runs while the shell's
    /// RAM is frozen, as `power_held`.
    pub ask: &'a mut dyn FnMut(bool),
    /// Whether the Power button is held now (the shell's own reading; the
    /// kernel asks every 100 ms while the game runs). It runs while the
    /// shell's RAM is frozen: it may reach registers and the shell's stack,
    /// never the RAM the shell was lent.
    pub power_held: &'a mut dyn FnMut() -> bool,
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It reported (`SYS_REPORT`: four words) or exited (`SYS_EXIT`: the
    /// code first).
    Ended([u32; 4]),
    /// One of its threads faulted: the address and the PC.
    Fault {
        /// The faulting address.
        addr: u32,
        /// Where.
        pc: u32,
    },
    /// Power held 3 s.
    Power,
    /// It never started: why. The shell's RAM was never touched.
    Refused(&'static str),
}

/// What a run cost, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Costs {
    /// The shell's RAM frozen.
    pub frozen: freeze::Frozen,
    /// OS timer ticks: the freeze, the game, the thaw.
    pub freeze_ticks: u32,
    /// The game's run.
    pub game_ticks: u32,
    /// The thaw.
    pub thaw_ticks: u32,
    /// Frames free when the game started (with the shell's).
    pub free_at_start: usize,
    /// The large region's sections (the rest demand pages).
    pub sections: u32,
    /// The fewest words never written on a game thread's kernel stack (of
    /// 1024; the test kernel's G7a measured 275 and wants 128).
    pub stack_free: usize,
}

/// The game's image loaded: each page's frame and rights (all-zero when
/// empty, so it costs the image `.bss`, not loaded bytes).
struct Loaded {
    pages: [u32; IMAGE_PAGES],
    prot: [u8; IMAGE_PAGES],
    n: usize,
    /// It runs at `layout::LARGE_BASE` (linked there: the port runner,
    /// whose modules reach it with a plain branch, ADR-0039 rule 2), not
    /// at [`LOAD_BASE`] in the game's slot. A flag, not the address: an
    /// all-zero record stays zeroed RAM, not 5 KB of the OS image's file.
    in_large: bool,
}

/// A page's rights as a byte: 0 none (not mapped), else 1 | exec 2 | write
/// 4 | shared 8.
fn prot_byte(p: Option<Protection>) -> u8 {
    p.map_or(0, |q| {
        1 | u8::from(q.exec) << 1 | u8::from(q.write) << 2 | u8::from(q.shared) << 3
    })
}

impl PageCache for Loaded {
    fn get(&mut self, object: u32, page: u32) -> Result<u32, IoError> {
        match self.pages.get(page as usize) {
            Some(&phys) if object == GAME_OBJECT && phys != 0 => Ok(phys),
            _ => Err(IoError),
        }
    }
    fn release(&mut self, _: u32) {}
    fn holds(&self, phys: u32) -> bool {
        phys != 0 && self.pages[..self.n].contains(&phys)
    }
}

/// The game's state while it runs.
struct Run {
    /// The game's slot (0: no game).
    slot: u32,
    space: AddressSpace,
    large: AddressSpace,
    large_len: u32,
    domains: Domains,
    /// The thread running now, and each thread's slot (0: the kernel's).
    current: Tid,
    slots: [u8; thread::MAX_THREADS + 1],
    shell: Option<Tid>,
    idle: Option<Tid>,
    done: Option<Eid>,
    threads: [Option<Tid>; GAME_THREADS as usize],
    /// Every game thread this game had, ended or not (their kernel stacks
    /// come back from them after the game).
    ran: [Option<Tid>; GAME_THREADS as usize],
    arg: u32,
    outcome: Option<Outcome>,
    /// A system call since the last watch (the manager's watchdog).
    alive: bool,
    /// Bytes of its code locked in the I-cache.
    icache: u32,
    /// The clocks and CS3's timing as the game found them.
    clock: Option<(clocks::Raw, u32)>,
    /// Its DMA chain armed (descriptors), on its card channel.
    chain: Option<u8>,
    sink: Option<gprofile::Sink>,
    /// The kernel's own pages: a kernel stack for the idle thread and each
    /// game thread, and the profiler's sample page (taken once, kept).
    stacks: [Option<&'static mut [u32]>; GAME_THREADS as usize],
    sample_page: Option<&'static mut [u8]>,
}

static RUN: Global<Run> = Global::new(Run {
    slot: 0,
    space: AddressSpace::process(0, domains::PARKED),
    large: AddressSpace::large(domains::PARKED),
    large_len: 0,
    domains: Domains::new(),
    current: Tid(0),
    slots: [0; thread::MAX_THREADS + 1],
    shell: None,
    idle: None,
    done: None,
    threads: [None; GAME_THREADS as usize],
    ran: [None; GAME_THREADS as usize],
    arg: 0,
    outcome: None,
    alive: false,
    icache: 0,
    clock: None,
    chain: None,
    sink: None,
    stacks: [None, None],
    sample_page: None,
});
static SCHED: Global<Scheduler> = Global::new(Scheduler::new());
static LOADED: Global<Loaded> = Global::new(Loaded {
    pages: [0; IMAGE_PAGES],
    prot: [0; IMAGE_PAGES],
    n: 0,
    in_large: false,
});
static ZPOOL: Global<ZPool> = Global::new(ZPool::new());
/// The compressor's buffers and a page: the freeze's, and the VM's (one at
/// a time).
static WORK: Global<freeze::Work> = Global::new(freeze::Work::new());
/// The frozen shell's table: an entry a shell page, in the kernel's own
/// pages (`super::KERNEL_PAGES`).
static TABLE: Global<Option<&'static mut [u32]>> = Global::new(None);
/// The game's card channel (taken when a game first starts, lent to each).
static CHANNEL: Global<Option<Dma>> = Global::new(None);
/// The descriptors the channel runs.
static CHAIN: Global<gdma::Chain> = Global::new(gdma::Chain::new());
/// Whether a game runs (the preempt hook does nothing otherwise).
static IN_GAME: Global<bool> = Global::new(false);

type KernelVm<'a> = Vm<'a, Mem<'a>, rp_kernel_mm::frames::Frames<OS_RAM_PAGES>, XscaleMmu, Loaded>;

/// Runs `f` with the VM and the game's state (frames, tables, kernel,
/// loaded image, store, run: always taken in that order).
fn with_vm<R>(f: impl FnOnce(&mut KernelVm<'_>, &mut Run) -> R) -> R {
    let mut f = Some(f);
    let mut out = None;
    vm_body(&mut |vm, r| {
        if let Some(f) = f.take() {
            out = Some(f(vm, r));
        }
    });
    out.unwrap_or_else(|| unreachable!())
}

#[inline(never)]
fn vm_body(f: &mut dyn FnMut(&mut KernelVm<'_>, &mut Run)) {
    FRAMES.with(|frames| {
        TABLES.with(|tables| {
            KERNEL.with(|k: &mut Kernel| {
                LOADED.with(|cache| {
                    ZPOOL.with(|zpool| {
                        WORK.with(|work| {
                            RUN.with(|r| {
                                let mut mem = Mem { k };
                                let mut vm = Vm {
                                    tables,
                                    mem: &mut mem,
                                    frames,
                                    mmu: &mut XscaleMmu,
                                    cache,
                                    zpool,
                                    zbuf: &mut work.z,
                                };
                                f(&mut vm, r);
                            });
                        });
                    });
                });
            });
        });
    });
}

/// The frozen pages' memory for the store (its frames' bytes).
struct StorePages<'a, 'k>(&'a mut Mem<'k>);

impl rp_kernel_mm::zpool::Pages for StorePages<'_, '_> {
    fn page(&mut self, f: usize) -> &mut [u8; 4096] {
        use rp_kernel_mm::pagetable::PhysMem as _;
        let phys = self.0.frame_phys(f);
        self.0.kernel_page(phys)
    }
}

/// Runs `game` through the mode manager's one way in and one way out (G6's
/// protocol, `rp-mode`, os-build.md O6): the shell's devices suspended (its
/// own step), its RAM frozen, the game started in user mode, then watched
/// every 100 ms (its 5 s watchdog on system calls, Power held 3 s, its
/// end); everything it held taken back, the shell's RAM thawed and the
/// shell's devices resumed. Returns when the shell is whole again.
pub fn run_game(game: &mut Game<'_>) -> (Outcome, Costs) {
    if let Err(e) = prepare() {
        return (Outcome::Refused(e), Costs::default());
    }
    // The image into kernel frames first: it may lie in the shell's RAM,
    // frozen next (and its frames are never the shell's pages).
    let entry = match load_image(game.image) {
        Ok(e) => e,
        Err(e) => {
            unload_image();
            return (Outcome::Refused(e), Costs::default());
        }
    };
    let shell_pages = KERNEL.with(|k| k.ram.as_ref().map_or(0, |r| r.lent()));
    let mut steps = Steps {
        game,
        costs: Costs::default(),
        shell_pages,
        entry,
        frozen: false,
        why: None,
        outcome: None,
        started: 0,
    };
    let mut manager = Manager::new();
    let slot = match manager.enter(&mut steps, Tier::Fast, 0) {
        Ok(slot) => slot,
        Err(f) => {
            unload_image();
            let why = steps.why.unwrap_or(match f {
                Failed::Suspend => "the shell wouldn't suspend",
                Failed::Freeze => "the shell's RAM wouldn't freeze",
                Failed::Start => "the game wouldn't start",
                Failed::Busy => "a game runs already",
            });
            return (Outcome::Refused(why), steps.costs);
        }
    };
    watch(&mut manager, &mut steps, slot);
    let outcome = steps.outcome.unwrap_or(Outcome::Power);
    (outcome, steps.costs)
}

/// The mode manager's steps on this kernel: the shell's suspend and resume
/// are its own (the [`Game`]'s), the freeze and the game's process the
/// kernel's. The display, input and audio grants are G7's device grants,
/// given with the process (`start`): the hosts that would hold them for a
/// game (ADR-0016) come with O5, so `grant` and `revoke` have nothing more
/// to tell.
struct Steps<'g, 'a> {
    game: &'g mut Game<'a>,
    costs: Costs,
    shell_pages: usize,
    entry: u32,
    /// The shell's RAM is frozen now (a thaw with nothing frozen does
    /// nothing: the manager thaws after a freeze that failed, which undid
    /// itself).
    frozen: bool,
    /// Why a step of the way in failed, for the outcome.
    why: Option<&'static str>,
    /// How the game ended.
    outcome: Option<Outcome>,
    /// When the game started (OS timer).
    started: u32,
}

impl rp_mode::Steps for Steps<'_, '_> {
    fn suspend(&mut self) -> Result<(), StepFailed> {
        if (self.game.suspend)() {
            Ok(())
        } else {
            Err(StepFailed)
        }
    }

    fn freeze(&mut self, _: Tier) -> Result<(), StepFailed> {
        let t0 = rt::ticks();
        let shell_pages = self.shell_pages;
        KERNEL.with(|k| k.ram.as_mut().map(|r| r.set_frozen(true)));
        let frozen = FRAMES.with(|frames| {
            KERNEL.with(|k| {
                ZPOOL.with(|store| {
                    WORK.with(|work| {
                        TABLE.with(|table| {
                            let table = table
                                .as_deref_mut()
                                .and_then(|t| t.get_mut(..shell_pages))
                                .ok_or(freeze::Error::NoMemory.name())?;
                            let mut mem = Mem { k };
                            freeze::freeze(
                                0,
                                table,
                                &mut freeze::Parts {
                                    frames,
                                    mem: &mut StorePages(&mut mem),
                                    store,
                                    work,
                                },
                            )
                            .map_err(freeze::Error::name)
                        })
                    })
                })
            })
        });
        self.costs.freeze_ticks = rt::ticks().wrapping_sub(t0);
        match frozen {
            Ok(f) => {
                self.costs.frozen = f;
                self.frozen = true;
                Ok(())
            }
            Err(e) => {
                // Undone by the freeze itself: the pages the shell's again.
                KERNEL.with(|k| k.ram.as_mut().map(|r| r.set_frozen(false)));
                self.why = Some(e);
                Err(StepFailed)
            }
        }
    }

    fn grant(&mut self, _: rp_mode::Device, _: rp_mode::Grant) {}

    fn start(&mut self) -> Result<u8, StepFailed> {
        self.costs.free_at_start = FRAMES.with(|f| f.free_frames());
        self.started = rt::ticks();
        match start(self.entry, self.game.large) {
            Ok(sections) => {
                self.costs.sections = sections;
                Ok(RUN.with(|r| r.slot) as u8)
            }
            Err(e) => {
                // Part of the process may be made: taken back before the
                // thaw (its frames may be the shell's pages).
                if RUN.with(|r| r.slot) != 0 {
                    take_back();
                }
                self.costs.stack_free = stacks_back();
                self.why = Some(e);
                Err(StepFailed)
            }
        }
    }

    /// The game's first thread is ready since `start`; it runs as soon as
    /// the shell's thread waits (`watch`), so nothing of it ran before the
    /// grants.
    fn run(&mut self, _: u8) {}

    fn revoke(&mut self, _: rp_mode::Device) {}

    fn end(&mut self, _: u8) {
        // Threads still running (Power held, the question answered close)
        // ended first; then every grant, mapping and frame taken back.
        end_threads(None);
        if RUN.with(|r| r.slot) != 0 {
            take_back();
        }
        self.costs.stack_free = stacks_back();
        unload_image();
        self.costs.game_ticks = rt::ticks().wrapping_sub(self.started);
    }

    /// The 2700G still shows the game's last frame or the shell's; the
    /// shell draws its own on resume (it keeps its pictures' records).
    fn last_frame(&mut self) {}

    fn thaw(&mut self, _: Tier) -> Result<(), StepFailed> {
        if !self.frozen {
            return Ok(());
        }
        let t0 = rt::ticks();
        let shell_pages = self.shell_pages;
        let thawed = FRAMES.with(|frames| {
            KERNEL.with(|k| {
                ZPOOL.with(|store| {
                    WORK.with(|work| {
                        TABLE.with(|table| {
                            let Some(table) = table.as_deref().and_then(|t| t.get(..shell_pages))
                            else {
                                unreachable!("the freeze had the table")
                            };
                            let mut mem = Mem { k };
                            freeze::thaw(
                                0,
                                table,
                                &mut freeze::Parts {
                                    frames,
                                    mem: &mut StorePages(&mut mem),
                                    store,
                                    work,
                                },
                            )
                        })
                    })
                })
            })
        });
        self.costs.thaw_ticks = rt::ticks().wrapping_sub(t0);
        match thawed {
            Ok(()) => {
                KERNEL.with(|k| k.ram.as_mut().map(|r| r.set_frozen(false)));
                self.frozen = false;
                Ok(())
            }
            // A page still held: nothing changed, tried again next watch.
            Err(freeze::Error::Held(_)) => Err(StepFailed),
            // The shell can't run on a page it didn't get back: the crash
            // path names it.
            Err(e) => panic!("Game Mode: the shell's RAM didn't come back: {}", e.name()),
        }
    }

    fn resume(&mut self) {
        (self.game.resume)();
    }

    fn ask(&mut self, show: bool) {
        (self.game.ask)(show);
    }
}

/// The shell's thread waits for the game's end, watching every 100 ms: the
/// game's progress (any system call) for the manager's watchdog, Power
/// (held 3 s, the reserved way back), the game's own end. Returns when the
/// manager is back in Full Mode (the shell thawed and resumed).
fn watch(m: &mut Manager, s: &mut Steps<'_, '_>, slot: u8) {
    let done = RUN.with(|r| r.done).unwrap_or_else(|| unreachable!());
    let mut held = 0;
    // The manager's milliseconds, from the OS timer's ticks (its counter
    // wraps every 22 minutes; these wrap every 49 days).
    let (mut ms, mut last, mut rest) = (0u32, rt::ticks(), 0u32);
    let mut thaw_waits = 0;
    while m.mode() != Mode::Full {
        if matches!(m.mode(), Mode::Game { .. }) {
            let at = rt::ticks().wrapping_add(WATCH_TICKS);
            if SCHED.with(|sc| sc.wait(done, Some(at))) == Ok(None) {
                reschedule();
            }
        } else {
            // Returning: a page the thaw needs is still held (nothing of
            // the game runs now, so it never frees): the crash path rather
            // than a shell that never comes back.
            thaw_waits += 1;
            assert!(
                thaw_waits < 50,
                "Game Mode: a frozen page's frame stayed held"
            );
            nap(WATCH_TICKS);
        }
        let now = rt::ticks();
        let d = now.wrapping_sub(last) + rest;
        last = now;
        ms = ms.wrapping_add(d / 3250);
        rest = d % 3250;
        // The run limit and the hardware watchdog fed: the game's time is
        // the shell's (a game that hangs is the manager's to end).
        rt::check_in();
        if RUN.with(|r| core::mem::replace(&mut r.alive, false)) {
            m.alive(s, slot, ms);
        }
        if let Some(o) = RUN.with(|r| r.outcome)
            && s.outcome.is_none()
        {
            s.outcome = Some(o);
            m.ended(s, slot, matches!(o, Outcome::Fault { .. }));
            continue;
        }
        held = if (s.game.power_held)() { held + 1 } else { 0 };
        if held >= POWER_WATCHES && matches!(m.mode(), Mode::Game { .. }) {
            s.outcome = Some(Outcome::Power);
            m.force_back(s);
            continue;
        }
        m.tick(s, ms);
    }
}

/// The scheduler's first use: the shell's thread, the idle thread, their
/// stacks and the hooks. Kept for every later game.
fn prepare() -> Result<(), &'static str> {
    if RUN.with(|r| r.shell.is_some()) {
        return Ok(());
    }
    let own = super::take_own().ok_or("no kernel pages")?;
    let (own, table) = own.split_at_mut(super::KERNEL_PAGES * 1024);
    TABLE.with(|t| *t = Some(table));
    let mut pages = own.chunks_exact_mut(1024);
    let threads = SCHED.with(|s| -> Option<(Tid, Tid, Eid)> {
        let shell = s.create(0, SHELL_PRIORITY).ok()?;
        let _ = s.schedule(rt::ticks());
        let idle = s.create(0, LOWEST).ok()?;
        let done = s.create_event(false, false).ok()?;
        Some((shell, idle, done))
    });
    let (shell, idle, done) = threads.ok_or("no threads")?;
    let idle_stack = pages.next().ok_or("no kernel pages")?;
    thread::prepare(idle.index(), idle_stack, idle_thread, 0);
    RUN.with(|r| {
        r.shell = Some(shell);
        r.idle = Some(idle);
        r.done = Some(done);
        r.current = shell;
        for st in &mut r.stacks {
            *st = pages.next();
        }
        r.sample_page = pages.next().map(rp_hal_mem::words_as_bytes_mut);
    });
    user::set_syscall_handler(on_syscall);
    user::set_user_fault_handler(on_user_fault);
    rt::set_preempt_hook(preempt);
    rt::set_abort_handler(on_abort);
    // The media unit lent lazily (ADR-0010 rule 3): only a thread that uses
    // it pays for its state.
    iwmmxt::enable_lazy();
    Ok(())
}

/// Loads and relocates every page of `image` into kernel frames (the image
/// may lie in the shell's RAM, frozen next). The entry's address.
fn load_image(file: &[u8]) -> Result<u32, &'static str> {
    let pe = Image::parse(file).map_err(|_| "not a PE image")?;
    if pe.writable_code() || pe.pages() as usize > IMAGE_PAGES {
        return Err("image refused (writable code, or too big)");
    }
    // The relocations, read in place from the file once.
    let d = pe.dirs[dir::BASERELOC];
    let rel = if d.size == 0 {
        &[][..]
    } else {
        pe.sections()
            .find(|s| d.rva >= s.rva && d.rva - s.rva < s.raw_size)
            .and_then(|s| {
                let at = s.raw_offset.checked_add(d.rva - s.rva)? as usize;
                let len = (d.size as usize).min((s.raw_size - (d.rva - s.rva)) as usize);
                file.get(at..at.checked_add(len)?)
            })
            .ok_or("the image's relocations are outside it")?
    };
    let relocs = Relocations::new(rel).map_err(|_| "the image's relocations are damaged")?;
    // An image linked at the large region's start runs there, unmoved
    // (its span holds it); every other in the slot.
    let at = if pe.image_base == layout::LARGE_BASE {
        if pe.pages() > layout::LARGE_IMAGE_SPAN / 4096 {
            return Err("image refused (past its span in the large region)");
        }
        layout::LARGE_BASE
    } else {
        LOAD_BASE
    };
    LOADED.with(|l| l.in_large = at == layout::LARGE_BASE);
    let delta = at.wrapping_sub(pe.image_base);
    let read = |off: u32, buf: &mut [u8]| -> Result<(), ()> {
        let end = (off as usize).checked_add(buf.len()).ok_or(())?;
        buf.copy_from_slice(file.get(off as usize..end).ok_or(())?);
        Ok(())
    };
    for page in 0..pe.pages() as usize {
        let f = FRAMES
            .with(|f| FrameAlloc::alloc(f, 0))
            .ok_or("no memory for the image")?;
        let phys = BASE + f as u32 * 4096;
        LOADED.with(|l| {
            l.pages[page] = phys;
            l.prot[page] = prot_byte(pe.page_protection(page as u32));
            l.n = page + 1;
        });
        // Laid out in the work page, then into its frame (cleaned to RAM:
        // the game reads it at another address, VIVT).
        WORK.with(|w| {
            pe.load_page(page as u32, &mut w.page, &relocs, delta, read)
                .map_err(|_| "an image page wouldn't load")?;
            KERNEL.with(|k| {
                use rp_kernel_mm::pagetable::PhysMem as _;
                Mem { k }.with_page(phys, |p| p.copy_from_slice(&w.page));
            });
            Ok::<(), &'static str>(())
        })?;
    }
    Ok(at + pe.entry)
}

/// The image's frames back.
fn unload_image() {
    let n = LOADED.with(|l| core::mem::replace(&mut l.n, 0));
    for page in 0..n {
        let phys = LOADED.with(|l| core::mem::replace(&mut l.pages[page], 0));
        if phys != 0 {
            FRAMES.with(|f| FrameAlloc::free(f, ((phys - BASE) / 4096) as usize));
        }
    }
}

/// The game's process: a native slot, its image mapped with its pages'
/// rights, its stacks, the read-only windows, its large region in
/// sections, and its first thread. The sections mapped.
fn start(entry: u32, large: u32) -> Result<u32, &'static str> {
    let sections = with_vm(|vm, r| -> Result<u32, &'static str> {
        let slot = layout::FIRST_NATIVE_SLOT;
        let a = r.domains.activate(slot);
        r.large = AddressSpace::large(a.domain);
        r.large.set_pin_limit(large);
        {
            r.space
                .reset_process(&mut vm.region_pages(), slot, a.domain);
            let base = layout::slot_base(slot);
            let in_large = vm.cache.in_large;
            for page in 0..vm.cache.n {
                let q = vm.cache.prot[page];
                if q == 0 {
                    continue;
                }
                let mut rp = vm.region_pages();
                let prot = if q & 2 != 0 {
                    Prot::RX
                } else if q & 4 != 0 {
                    Prot::RW
                } else {
                    Prot::R
                };
                let region = |start| Region {
                    start,
                    len: 4096,
                    prot,
                    backing: Backing::File {
                        object: GAME_OBJECT,
                        offset: page as u32 * 4096,
                        shared: q & 8 != 0,
                    },
                };
                let at = page as u32 * 4096;
                if in_large {
                    r.large.map(&mut rp, region(layout::LARGE_BASE + at))
                } else {
                    r.space.map(&mut rp, region(base + LOAD_BASE + at))
                }
                .map_err(|e| e.name())?;
            }
            let mut rp = vm.region_pages();
            r.space
                .map(
                    &mut rp,
                    Region {
                        start: base + STACKS_TOP - STACKS_LEN,
                        len: STACKS_LEN,
                        prot: Prot::RW,
                        backing: Backing::Zero,
                    },
                )
                .map_err(|e| e.name())?;
            for (dev, phys) in [(Device::Ost, OST_PHYS), (Device::DmaStatus, DMA_PHYS)] {
                r.space
                    .map(
                        &mut rp,
                        Region {
                            start: base + dev.va() as u32,
                            len: 4096,
                            prot: Prot::R,
                            backing: Backing::Phys {
                                base: phys,
                                cache: Cache::Device,
                            },
                        },
                    )
                    .map_err(|e| e.name())?;
            }
        }
        r.slot = slot;
        r.large_len = large;
        let sections = vm
            .map_sections(
                &mut r.large,
                Region {
                    start: layout::LARGE_SECTIONS,
                    len: large,
                    prot: Prot::RW,
                    backing: Backing::Zero,
                },
            )
            .map_err(|e| e.name())?
            .sections;
        Ok(sections)
    })?;
    CHANNEL.with(|c| {
        if c.is_none() {
            *c = rt::take_dma(rp_hal_pxa27x::dma_map::SD);
        }
    });
    let stack = RUN.with(|r| r.stacks[0].take()).ok_or("no kernel stack")?;
    let slot = RUN.with(|r| r.slot) as u8;
    let t = SCHED
        .with(|s| s.create(slot, GAME_PRIORITY).ok())
        .ok_or("no thread")?;
    RUN.with(|r| {
        r.slots[t.index()] = slot;
        r.threads[0] = Some(t);
        r.ran[0] = Some(t);
        r.outcome = None;
    });
    thread::prepare(t.index(), stack, game_thread_start, entry as usize);
    IN_GAME.with(|g| *g = true);
    Ok(sections)
}

extern "C" fn idle_thread(_: usize) -> ! {
    loop {
        match SCHED.with(|s| s.next_deadline()) {
            Some(at) => rt::sleep_until(at, || SCHED.with(|s| s.has_ready())),
            None => rt::idle_until_interrupt(|| SCHED.with(|s| s.has_ready())),
        }
        reschedule();
    }
}

/// The preempt hook: a scheduling point while a game runs.
fn preempt() {
    if IN_GAME.with(|g| *g) {
        reschedule();
    }
}

/// Runs the most urgent ready thread, in its slot.
fn reschedule() {
    let (next, deadline) = SCHED.with(|s| (s.schedule(rt::ticks()), s.next_deadline()));
    if let Some(at) = deadline
        && !rt::set_alarm(at)
    {
        let _ = rt::set_alarm(rt::ticks().wrapping_add(64));
    }
    let Some(next) = next else {
        return;
    };
    let (cur, slot) = RUN.with(|r| {
        (
            core::mem::replace(&mut r.current, next),
            r.slots[next.index()],
        )
    });
    if cur != next {
        switch_to(u32::from(slot));
        thread::switch(cur.index(), next.index());
    }
}

/// Runs slot `slot` (0: the kernel's own: the shell's PID and domain).
fn switch_to(slot: u32) {
    let dacr = RUN.with(|r| {
        if slot == 0 {
            arm::dacr(1 << super::KERNEL_DOMAIN)
        } else {
            r.domains.activate(slot).dacr
        }
    });
    cpu::set_dacr(dacr);
    cpu::set_pid(slot);
}

/// The calling thread sleeps `ticks`, other threads running.
fn nap(ticks: u32) {
    let at = rt::ticks().wrapping_add(ticks);
    if SCHED.with(|s| s.sleep_until(at)).is_ok() {
        reschedule();
    }
}

fn stack_top(k: usize) -> u32 {
    STACKS_TOP - k as u32 * STACK_SPAN
}

/// A game thread's start: user mode at its entry.
extern "C" fn game_thread_start(entry: usize) -> ! {
    let (me, slot, k, arg) = RUN.with(|r| {
        let me = r.current;
        let k = r.threads.iter().position(|&t| t == Some(me)).unwrap_or(0);
        (me, r.slots[me.index()], k, if k == 0 { 0 } else { r.arg })
    });
    let _ = me;
    switch_to(u32::from(slot));
    user::enter_user_at(entry as u32, stack_top(k), arg)
}

/// Whether the running thread is the game's.
fn is_game() -> bool {
    RUN.with(|r| r.slot != 0 && r.threads.contains(&Some(r.current)))
}

fn on_syscall(f: &mut Frame) {
    RUN.with(|r| r.alive = true);
    match f.number() {
        SYS_EXIT if is_game() => end_game([f.arg(0), 0, 0, 0]),
        SYS_REPORT if is_game() => end_game([f.r[0], f.r[1], f.r[2], f.r[3]]),
        SYS_CACHE => f.set_result(game_cache(f.arg(0), f.arg(1), f.arg(2))),
        SYS_DMA => f.set_result(game_dma(f.arg(0), f.arg(1), f.arg(2))),
        SYS_SLEEP => f.set_result(sleep_call(f.arg(0))),
        SYS_ICACHE => f.set_result(game_icache(f.arg(0), f.arg(1), f.arg(2))),
        SYS_THREAD => {
            f.set_result(game_thread(f.arg(0), f.arg(1)));
            reschedule();
        }
        SYS_CLOCK => f.set_result(game_clock(f.arg(0))),
        SYS_LARGE_CACHE => f.set_result(game_large_cache(f.arg(0))),
        SYS_PROFILE => f.set_result(game_profile(f.arg(0), f.arg(1), f.arg(2), f.arg(3))),
        _ => f.set_result(ERR | 0xFF),
    }
}

/// Page faults in the game: demand paging first (its slot's pages, its
/// large region's megabytes left to pages); anything else ends it.
fn on_user_fault(f: &mut Frame, kind: rt::Fault, addr: u32) {
    let prefetch = matches!(kind, rt::Fault::PrefetchAbort);
    let (fsr, _) = cpu::fault_registers();
    let resolved = access_for(arm::classify(fsr), prefetch)
        .is_some_and(|access| with_vm(|vm, r| resolve(vm, r, addr, access)));
    if resolved {
        return;
    }
    if is_game() {
        end_outcome(Outcome::Fault { addr, pc: f.pc });
    }
    // A fault in the kernel's own code under a game thread: the crash path
    // (its log names the address).
    panic!("kernel fault at {addr:#010x} (pc {:#010x})", f.pc)
}

/// The kernel's touches of the game's memory in a call (a chain read).
fn on_abort(a: rt::Abort) -> bool {
    let Some(access) = access_for(arm::classify(a.fsr), !a.data) else {
        return false;
    };
    with_vm(|vm, r| resolve(vm, r, a.addr, access))
}

fn resolve(
    vm: &mut KernelVm<'_>,
    r: &mut Run,
    addr: u32,
    access: rp_kernel_mm::space::Access,
) -> bool {
    if r.slot == 0 {
        return false;
    }
    let mva = layout::mva(addr, r.slot);
    if (layout::LARGE_BASE..layout::LARGE_END).contains(&mva) {
        return vm.handle_fault(&r.large, mva, access).is_ok();
    }
    if layout::slot_of(mva) != Some(r.slot) {
        return false;
    }
    vm.handle_fault(&r.space, mva, access).is_ok()
}

/// The game's `va` as a modified address: in its slot or its large region.
fn game_mva(va: u32, slot: u32) -> Option<u32> {
    if va < layout::SLOT_SIZE {
        Some(layout::mva(va, slot))
    } else if (layout::LARGE_BASE..layout::LARGE_END).contains(&va) {
        Some(va)
    } else {
        None
    }
}

/// What the game reaches for its DMA and cache calls: its own memory.
struct GameView<'v, 'a> {
    vm: &'v mut KernelVm<'a>,
    slot: u32,
}

impl GameMemory for GameView<'_, '_> {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        let (pa, a) = self
            .vm
            .tables
            .translate(self.vm.mem, game_mva(va, self.slot)?)?;
        let allowed = match a.ap {
            Ap::UserWrite => true,
            Ap::UserRead => !write,
            _ => false,
        };
        (allowed && a.cache != Cache::Device).then_some(pa)
    }
    /// No window a game holds is a DMA side yet (O4c grants the runner's
    /// FIFOs).
    fn device(&mut self, _: u32) -> Option<(u32, u32)> {
        None
    }
}

#[inline(never)]
fn game_cache(op: u32, va: u32, len: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let Some(op) = CacheOp::from_u32(op) else {
        return ERR_BAD_CALL;
    };
    let slot = RUN.with(|r| r.slot);
    if !with_vm(|vm, _| gdma::check_range(&mut GameView { vm, slot }, op, va, len)) {
        return ERR_NOT_YOURS;
    }
    let mva = game_mva(va, slot).unwrap_or(0);
    match op {
        CacheOp::Clean => cpu::clean_range(mva, len),
        CacheOp::Invalidate => cpu::invalidate_range(mva, len),
        CacheOp::CleanInvalidate => cpu::clean_invalidate_range(mva, len),
        CacheOp::Drain => cpu::drain_write_buffer(),
    }
    0
}

#[inline(never)]
fn game_dma(ch: u32, chain: u32, count: u32) -> u32 {
    if !is_game() || ch != rp_hal_pxa27x::dma_map::SD {
        return ERR_NOT_YOURS;
    }
    let slot = RUN.with(|r| r.slot);
    let n = count as usize;
    if n == 0 || n > gdma::MAX_IN || !chain.is_multiple_of(4) {
        return ERR_BAD_CALL;
    }
    let mut descs = [Desc::default(); gdma::MAX_IN];
    for (k, d) in descs[..n].iter_mut().enumerate() {
        let mut w = [0u32; 3];
        for (j, x) in (0u32..).zip(w.iter_mut()) {
            let at = chain
                .checked_add(12 * k as u32 + 4 * j)
                .and_then(|va| game_mva(va, slot));
            let Some(v) = at.and_then(|mva| rt::try_read(mva as usize)) else {
                return ERR_NOT_YOURS;
            };
            *x = v;
        }
        *d = Desc {
            src: w[0],
            dst: w[1],
            cmd: w[2],
        };
    }
    let armed = RUN.with(|r| r.chain);
    let started = CHANNEL.with(|c| -> Result<u32, u32> {
        let dma = c.as_mut().ok_or(ERR_BUSY)?;
        if armed.is_some() {
            if dma.registers()[0] & 1 << 3 == 0 {
                return Err(ERR_BUSY);
            }
            dma.abort();
        }
        CHAIN.with(|out| {
            let out = &mut out.0;
            let base = out.as_ptr() as usize as u32;
            let k = with_vm(|vm, _| {
                gdma::translate(&mut GameView { vm, slot }, &descs[..n], out, base)
            })
            .map_err(|e| match e {
                gdma::DmaError::NotYours(_) | gdma::DmaError::NoGrant(_) => ERR_NOT_YOURS,
                _ => ERR_BAD_CALL,
            })?;
            if dma.arm_chain(out[..k].as_flattened()) {
                Ok(k as u32)
            } else {
                Err(ERR_BUSY)
            }
        })
    });
    match started {
        Ok(k) => {
            RUN.with(|r| r.chain = Some(k as u8));
            k
        }
        Err(e) => {
            if armed.is_some() {
                RUN.with(|r| r.chain = None);
            }
            e
        }
    }
}

#[inline(never)]
fn sleep_call(ticks: u32) -> u32 {
    if ticks == 0 || ticks > 3_250_000 {
        return ERR_BAD_CALL;
    }
    nap(ticks);
    0
}

#[inline(never)]
fn game_icache(op: u32, va: u32, len: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    match op {
        1 => {
            cpu::unlock_icache();
            RUN.with(|r| r.icache = 0);
            0
        }
        0 => {
            let (slot, total) = RUN.with(|r| (r.slot, r.icache));
            if len == 0 || total.saturating_add(len) > ICACHE_LOCK_MOST {
                return ERR_BAD_CALL;
            }
            let mine = with_vm(|vm, _| {
                gdma::check_range(&mut GameView { vm, slot }, CacheOp::Clean, va, len)
            });
            let Some(mva) = game_mva(va, slot).filter(|_| mine) else {
                return ERR_NOT_YOURS;
            };
            let mut line = mva & !(cpu::LINE - 1);
            while line < mva + len {
                cpu::lock_icache_line(line);
                line += cpu::LINE;
            }
            RUN.with(|r| r.icache = total + len);
            0
        }
        _ => ERR_BAD_CALL,
    }
}

#[inline(never)]
fn game_thread(entry: u32, arg: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    if entry >= layout::SLOT_SIZE || !entry.is_multiple_of(4) {
        return ERR_BAD_CALL;
    }
    let free = RUN.with(|r| r.threads.iter().position(Option::is_none));
    let stack = free.and_then(|i| RUN.with(|r| r.stacks[i].take()));
    let (Some(i), Some(stack)) = (free, stack) else {
        return ERR_BAD_CALL;
    };
    let slot = RUN.with(|r| r.slot) as u8;
    let Some(t) = SCHED.with(|s| s.create(slot, GAME_PRIORITY - 1).ok()) else {
        RUN.with(|r| r.stacks[i] = Some(stack));
        return ERR_BAD_CALL;
    };
    RUN.with(|r| {
        r.slots[t.index()] = slot;
        r.threads[i] = Some(t);
        r.ran[i] = Some(t);
        r.arg = arg;
    });
    thread::prepare(t.index(), stack, game_thread_start, entry as usize);
    0
}

#[inline(never)]
fn game_clock(n: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let (found, msc1) = RUN.with(|r| {
        *r.clock
            .get_or_insert_with(|| (clocks::read(), diag::msc1()))
    });
    let Some(w) = gclock::want(n, found.point().core_khz()) else {
        return ERR_BAD_CALL;
    };
    let moved = match w.cpu {
        Some(c) => clocks::change(Point {
            l: c.l,
            n2: c.n2,
            turbo: c.turbo,
            ..POINTS[6].1
        }),
        None => clocks::restore(found),
    };
    let (rdf, rdn, rrr) = w.cs3.unwrap_or(gclock::cs3_of(msc1));
    if !moved || diag::set_cs3_vlio(rdf, rdn, rrr).is_none() {
        return ERR_BAD_CALL;
    }
    clocks::read().point().core_khz()
}

#[inline(never)]
fn game_large_cache(on: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let cache = match on {
        0 => Cache::WriteBack,
        1 => Cache::WriteAllocate,
        _ => return ERR_BAD_CALL,
    };
    with_vm(|vm, r| {
        vm.tables
            .set_sections_cache(vm.mem, vm.mmu, layout::LARGE_SECTIONS, r.large_len, cache)
    })
    .unwrap_or(ERR_BAD_CALL)
}

#[inline(never)]
fn game_profile(op: u32, va: u32, len: u32, arg: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    match op & 0xFF {
        PROFILE_TIMER | PROFILE_EVENT => profile_start(op, va, len, arg),
        PROFILE_DRAIN | PROFILE_STOP if op >> 8 == 0 => {
            let Some(mut sink) = RUN.with(|r| r.sink) else {
                return ERR_BAD_CALL;
            };
            let slot = RUN.with(|r| r.slot);
            let _ = rt::drain_samples(&mut |taken| copy_samples(&mut sink, slot, taken));
            RUN.with(|r| r.sink = Some(sink));
            if op == PROFILE_STOP {
                stop_samples();
            }
            sink.samples()
        }
        _ => ERR_BAD_CALL,
    }
}

fn profile_start(op: u32, va: u32, len: u32, arg: u32) -> u32 {
    let large = RUN.with(|r| r.large_len);
    let in_large = va >= layout::LARGE_SECTIONS
        && u64::from(va) + u64::from(len) <= u64::from(layout::LARGE_SECTIONS + large);
    let Some(sink) = gprofile::Sink::new(va, len).filter(|_| in_large) else {
        return ERR_NOT_YOURS;
    };
    let event = (op >> 8) as u8;
    let ok_arg = if op & 0xFF == PROFILE_TIMER {
        op >> 8 == 0 && gprofile::HZ_RANGE.contains(&arg)
    } else {
        arg >= gprofile::EVERY_LEAST && event != 0 && op >> 16 == 0
    };
    if !ok_arg {
        return ERR_BAD_CALL;
    }
    let Some(page) = RUN.with(|r| r.sample_page.take()) else {
        return ERR_BUSY;
    };
    if op & 0xFF == PROFILE_TIMER {
        if let Err(page) = rt::start_spare_sampling(page, arg) {
            RUN.with(|r| r.sample_page = Some(page));
            return ERR_BUSY;
        }
    } else {
        let was = rt::irqs_enabled_now();
        rt::start_event_sampling(page, event, arg);
        if !was {
            rt::irq_disable();
        }
    }
    RUN.with(|r| r.sink = Some(sink));
    0
}

/// The sampler stopped (its page back) and the sink forgotten.
fn stop_samples() {
    if let Some((page, _, _)) = rt::stop_kernel_sampling() {
        RUN.with(|r| r.sample_page = Some(page));
    }
    RUN.with(|r| r.sink = None);
}

fn copy_samples(sink: &mut gprofile::Sink, slot: u32, taken: &[u8]) {
    use rp_kernel_mm::pagetable::PhysMem as _;
    let (mut to, n) = sink.place(taken.len() as u32);
    let mut from = &taken[..n as usize];
    while !from.is_empty() {
        let room = (4096 - (to & 0xFFF)) as usize;
        let (part, rest) = from.split_at(room.min(from.len()));
        let ok = with_vm(|vm, _| {
            let Some(pa) = (GameView { vm: &mut *vm, slot }).phys(to, true) else {
                return false;
            };
            cpu::clean_invalidate_range(to, part.len() as u32);
            let off = (pa & 0xFFF) as usize;
            vm.mem.with_page(pa & !0xFFF, |p| {
                p[off..off + part.len()].copy_from_slice(part);
            });
            true
        });
        if !ok {
            sink.dropped += (from.len() as u32) / gprofile::SAMPLE_BYTES;
            return;
        }
        to += part.len() as u32;
        from = rest;
    }
}

/// The game's way out from one of its own threads: the outcome kept, every
/// other thread ended, then this one.
fn end_game(report: [u32; 4]) -> ! {
    end_outcome(Outcome::Ended(report))
}

fn end_outcome(o: Outcome) -> ! {
    let me = RUN.with(|r| {
        r.outcome.get_or_insert(o);
        r.current
    });
    end_threads(Some(me));
    iwmmxt::release(me.index());
    let _ = SCHED.with(|s| s.exit(me));
    RUN.with(|r| r.slots[me.index()] = 0);
    reschedule();
    unreachable!("an ended game thread never runs again")
}

/// Ends every game thread but `keep`, gives their kernel stacks back, and
/// wakes the shell. From the shell's own thread (Power held) `keep` is
/// `None`.
fn end_threads(keep: Option<Tid>) {
    let threads = RUN.with(|r| core::mem::replace(&mut r.threads, [None; GAME_THREADS as usize]));
    for t in threads.into_iter().flatten().filter(|&t| Some(t) != keep) {
        iwmmxt::release(t.index());
        let _ = SCHED.with(|s| s.exit(t));
        RUN.with(|r| r.slots[t.index()] = 0);
    }
    IN_GAME.with(|g| *g = false);
    if let Some(done) = RUN.with(|r| r.done) {
        let _ = SCHED.with(|s| s.set_event(done));
    }
}

/// Everything the game held taken back (G6's revoke): its profiler before
/// its memory goes, its channel stopped, its locked code unlocked, the
/// session's clocks back, its large region and slot unmapped, its domain
/// freed; its kernel stacks back for the next game.
fn take_back() {
    stop_samples();
    if RUN.with(|r| r.chain.take()).is_some() {
        CHANNEL.with(|c| {
            if let Some(d) = c.as_mut() {
                d.abort();
            }
        });
    }
    if RUN.with(|r| core::mem::replace(&mut r.icache, 0)) != 0 {
        cpu::unlock_icache();
    }
    if let Some((found, msc1)) = RUN.with(|r| r.clock.take()) {
        let _ = clocks::restore(found);
        let (rdf, rdn, rrr) = gclock::cs3_of(msc1);
        let _ = diag::set_cs3_vlio(rdf, rdn, rrr);
    }
    with_vm(|vm, r| {
        let len = r.large_len;
        // The image's pages there too, if it ran there (nothing else is).
        let _ = vm.unmap(&mut r.large, layout::LARGE_BASE, layout::LARGE_IMAGE_SPAN);
        let _ = vm.unmap(&mut r.large, layout::LARGE_SECTIONS, len);
        r.large = AddressSpace::large(domains::PARKED);
        let slot = core::mem::replace(&mut r.slot, 0);
        let base = layout::slot_base(slot);
        let _ = vm.unmap(&mut r.space, base, layout::SLOT_SIZE);
        r.space
            .reset_process(&mut vm.region_pages(), slot, domains::PARKED);
        r.domains.release(slot);
    });
    switch_to(0);
}

/// The kernel stacks the game's threads ran on, back for the next game
/// (every one of them has ended: none is switched to again); the fewest
/// words any of them never wrote.
fn stacks_back() -> usize {
    let ran = RUN.with(|r| core::mem::replace(&mut r.ran, [None; GAME_THREADS as usize]));
    let mut least = 1024;
    for t in ran.into_iter().flatten() {
        if let Some(free) = thread::stack_free_words(t.index(), 1024) {
            least = least.min(free);
        }
        if let Some(stack) = thread::reclaim(t.index()) {
            RUN.with(|r| {
                if let Some(s) = r.stacks.iter_mut().find(|s| s.is_none()) {
                    *s = Some(stack);
                }
            });
        }
    }
    least
}

/// The kernel's own pages, for reporting.
#[must_use]
pub fn kernel_frames_free() -> usize {
    FRAMES.with(|f| f.free_frames())
}

/// The error code a fault gives a call (for the shell's log).
pub const FAULT_CODE: u32 = ERR_FAULT;
