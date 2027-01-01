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

use rp_crypto::chacha::ChaCha12;
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_sdcard::{Identity, SdCard};
use rp_hal_api::{DmaEngine as _, DmaRing, Port, RingEnd, Width};
use rp_hal_pxa27x::Mmio;
use rp_hal_pxa27x::clocks::{self, POINTS, Point};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::rt::{self, Global};
use rp_hal_pxa27x::user::{self, Frame};
use rp_hal_pxa27x::{cpu, diag, dma_map, iwmmxt, thread};
use rp_hal_user::{
    BOARD_LARGE_WORD, BOARD_QUIT_WORD, BOARD_VA, DMA_ABORT, DMA_RING_BASE, DMA_RING_END_AT,
    DMA_RING_START, DMA_RING_STOP, DMA_RING_STOPPED, Device, FAULT_END, FAULT_READ, FAULT_REFUSED,
    FAULT_RESUME, FAULT_UNDEFINED, FAULT_WRITE, FILE_BLOCK, FILE_LIST, FILE_MOST, FILE_READ,
    GAME_THREADS, GRANT_VA, GRANT_VA_BEFORE, HANDED_MOST, HANDED_READ, HANDED_WORDS, HANDED_WRITE,
    ICACHE_LOCK_MOST, LOG_MOST, PICTURE_HELD, PROFILE_DRAIN, PROFILE_EVENT, PROFILE_STOP,
    PROFILE_TIMER, PROGRAM_BOTH, PROGRAM_CODE, PROGRAM_CONST, PROGRAM_FAULTS, PROGRAM_PAGES,
    PROGRAM_TIME, PROGRAM_VA, SLEEP_GPU_LINE, SPACE_READ, SPACE_UNITS, SPACE_WRITE, SYS_CACHE,
    SYS_CLOCK, SYS_DMA, SYS_DMA_CHAIN, SYS_DMA_CTL, SYS_EXIT, SYS_HANDED, SYS_ICACHE,
    SYS_LARGE_CACHE, SYS_LOG, SYS_PROFILE, SYS_PROGRAM, SYS_REPORT, SYS_SAVED, SYS_SLEEP,
    SYS_THREAD, TAPE_BLOCKS, TAPE_READY, TAPE_WRITE, THREAD_END, THREAD_PARK, THREAD_START,
    THREAD_URGENCY, THREAD_WAKE, VIEW_PUT, VIEW_STEP, VIEW_TAKE, VIEWS, VIEWS_END, grants,
};
use rp_hal_x51v::board::{CF_DETECT, SD_DETECT};
use rp_hal_x51v::devices;
use rp_kernel_gamemode::dma::{self as gdma, CacheOp, Desc, GameMemory};
use rp_kernel_gamemode::files::List;
use rp_kernel_gamemode::tier::{self as gtier, CardError, RUN_FRAMES, TierError, TierMap};
use rp_kernel_gamemode::{clock as gclock, profile as gprofile};
use rp_kernel_mm::arm::{self, Ap, Cache};
use rp_kernel_mm::domains::{self, Domains};
use rp_kernel_mm::frames::Frames;
use rp_kernel_mm::layout;
use rp_kernel_mm::pagetable::FrameAlloc;
use rp_kernel_mm::space::{
    AddressSpace, Backing, IoError, PageCache, Prot, Region, Vm, access_for,
};
use rp_kernel_mm::zpool::{Moves, Pages, ZPool};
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
/// Whether old programs can run in this build (ADR-0043). Until there is a
/// screen to start one from, only the checks' own build has it, so the OS
/// carries nothing for what nobody can start; every build still compiles it.
pub const OLD_PROGRAMS: bool = option_env!("RP_TODAY_OLD_PROGRAMS").is_some();
/// The threads there is room to note: an old program's (ADR-0043 rule 9).
const PLACES: usize = if OLD_PROGRAMS {
    rp_hal_user::PROGRAM_THREADS as usize
} else {
    GAME_THREADS as usize
};
/// The game's image as a page-cache object.
const GAME_OBJECT: u32 = 1;
const MIB: u32 = 1 << 20;

/// [`Game::large`] for a region as large as the memory free at the game's
/// start allows (O4c-6b): the image area's tail first, then every whole
/// megabyte of free frames past [`GAME_RESERVE`]. The port runner asks for
/// this; its heap is what its modules leave of it (the board page's
/// `BOARD_LARGE_WORD` tells it the length).
pub const LARGE_ALL: u32 = 0;
/// The frames a [`LARGE_ALL`] region leaves free for the rest of the
/// game's needs, which come as it runs: its stacks' touched pages (the
/// runner's deepest measured 645 KiB, emu-xash 2026-11-29), its slot's
/// second-level tables and the image pages it writes. Claude's call: what
/// a frame short costs is the game's end (a fault with no frame), so the
/// reserve is the measured deepest stack with 2.4x room, not a guess at
/// the average.
const GAME_RESERVE: u32 = 1536 << 10;

/// The kernel's chains for a game's `SYS_DMA_CHAIN`: one order-6 block
/// (256 KiB, 16,384 descriptors), taken from the kernel's frames at the
/// game's start and given back at its end.
const BULK_ORDER: usize = 6;
const BULK_DESCS: usize = (4096 << BULK_ORDER) / 16;
/// The card's part of the block (descriptors; a card transfer's chain is
/// at most 64): the rest is the 2700G feed's (the bare runner's frame
/// chain at most 12,288, `gdma::BULK_MOST`, split where its pages break).
const BULK_SD: usize = 128;
/// The BTUART's sends' part (M7b: a buffer of packets, at most 2,112
/// bytes, one descriptor; four leave room for its page split).
const BULK_BT: usize = 4;

/// Which part of the chain block channel `ch` builds in: its first
/// descriptor and how many. The audio's ring runs in the channel's own
/// slots (`DMA_RING_START`), never a chain.
const fn bulk_part(ch: u32) -> Option<(usize, usize)> {
    match ch {
        dma_map::SD => Some((0, BULK_SD)),
        dma_map::BTUART => Some((BULK_SD, BULK_BT)),
        dma_map::UDC => Some((BULK_SD + BULK_BT, BULK_DESCS - BULK_SD - BULK_BT)),
        _ => None,
    }
}

/// Whether a game's chain on channel `ch` may be paced by `request` (the
/// line's `DRCMR` mapped to the channel): the card's two FIFOs on the
/// card's channel, nothing on the 2700G's (memory to memory into its
/// window). The audio channel takes only its ring.
const fn chain_allowed(ch: u32, request: Option<u8>) -> bool {
    matches!(
        (ch, request),
        (dma_map::SD, None | Some(MMC_RX_REQUEST | MMC_TX_REQUEST))
            | (dma_map::UDC, None)
            | (dma_map::BTUART, Some(BTUART_TX_REQUEST))
    )
}
/// The card's DMA request lines (PXA27x `DRCMR21`, `DRCMR22`;
/// `rp_drv_pxa_mmc::DREQ_RX`, `DREQ_TX`).
const MMC_RX_REQUEST: u8 = 21;
const MMC_TX_REQUEST: u8 = 22;
/// The BTUART's transmit request line (`DRCMR5`): a headset's media
/// handed to the game (M7b).
const BTUART_TX_REQUEST: u8 = 5;
/// The I2S controller's transmit request line (`DRCMR3`;
/// `rp_drv_pxa_i2s`'s port): the only one the audio's ring takes.
const I2S_TX_REQUEST: u8 = 3;

/// Error codes a call returns (`0xFFFFFFxx`, as the test kernel's).
const ERR: u32 = 0xFFFF_FF00;
const ERR_FAULT: u32 = ERR | 0xFE;
const ERR_NOT_YOURS: u32 = ERR | 0xFA;
const ERR_BAD_CALL: u32 = ERR | 0xF9;
const ERR_BUSY: u32 = ERR | 0xF8;

/// The priorities: a game's first thread, its second one step more urgent
/// (the screen pump pre-empts the frame, as the bare image's timer
/// interrupt did), and the shell's thread more urgent than both: it waits
/// in the call and wakes every 100 ms to watch (the run limit's check-in,
/// the 5 s watchdog, Power held 3 s), microseconds of work. Below the game
/// (150, until 2026-12-04) it never ran while the game was busy: on the
/// X51v the game's menu ran 30 s with no check-in and the loader's run
/// limit ended the OS (`FAULT RunLimit` in the game's code), with Power
/// and the watchdog as deaf.
const SHELL_PRIORITY: u8 = 90;
const GAME_PRIORITY: u8 = 100;
// The watcher outranks every game thread (the second is `GAME_PRIORITY - 1`).
const _: () = assert!(SHELL_PRIORITY < GAME_PRIORITY - 1);
/// The shell's watch over the game: every 100 ms (the OS timer's 3.25 MHz).
const WATCH_TICKS: u32 = 325_000;
/// Power held this long leaves the game, ms (R366). By the clock: 30
/// watches were taken for 3 s, and a busy game's take longer than their
/// 100 ms (8 to 9 s in the emulator, 2026-12-28).
const POWER_MS: u32 = 3_000;
/// Looks at the person's answer a watch, while the question is up (R482:
/// 20 ms apart, so no press is missed and the light moves at once).
const ANSWER_LOOKS: u32 = 5;
/// Once Power has asked the game to end (R570), the ms it has to end
/// itself before the way back is forced: 8 s, room for Half-Life's own
/// shutdown (its demo's last piece, head and name to the card, its
/// settings written) many times over. Rule 0: Windows Mobile's Power key
/// suspends a game where it stands, and a PC's task kill takes a game's
/// unsaved files with it; Android asks an app to stop (`onStop`) and kills
/// it only if it doesn't. Ours asks the same way, through the game's own
/// input (`RP_SYS_QUIT`), so a game that writes (the engine's demo beside
/// the screen recording) closes its files; the 3 s hold stays the person's
/// way back, and a game that ignores the ask still ends.
const QUIT_GRACE_MS: u32 = 8_000;
/// An old program's: what it writes is the kernel's as it is written, so
/// nothing is lost by a shorter wait. Four of the ten the owner closed on
/// the X51v (2026-12-30) don't end when asked (they put up a question of
/// their own), and each kept him 11 s; Heretic, which does, is out in one.
const OLD_GRACE_MS: u32 = 2_000;

/// What the game is and what it gets.
pub struct Game<'a> {
    /// Its PE image (read from the card by the shell; loaded before the
    /// shell's RAM is frozen, so it may lie there).
    pub image: GameImage<'a>,
    /// Its large region's bytes (whole MiB), mapped in sections, or
    /// [`LARGE_ALL`].
    pub large: u32,
    /// The device windows it is granted (`rp_hal_user::grants`): each
    /// mapped at its fixed place, its clock on, and its DMA side open to
    /// the game's chains, for the game's run only.
    pub grants: &'a [Device],
    /// The shell's devices quieted before its RAM is frozen (nothing may
    /// write into it after: its DMA idle, its card log settled); false
    /// refuses the game with nothing changed.
    pub suspend: &'a mut dyn FnMut() -> bool,
    /// The shell's devices set up again after the thaw.
    pub resume: &'a mut dyn FnMut(),
    /// The "has stopped answering" question shown (`Some`: whether the
    /// game's last save is known to be whole, `SYS_SAVED`) or taken away
    /// (`None`): the manager's watchdog (5 s with no system call). Runs
    /// while the shell's RAM is frozen, as `power_held`.
    pub ask: &'a mut dyn FnMut(Option<bool>),
    /// The person's answer while the question is up: wait (true), close
    /// the game (false), none yet. Asked every 20 ms, as `power_held` is.
    pub answer: &'a mut dyn FnMut() -> Option<bool>,
    /// Whether the Power button is held now (the shell's own reading; the
    /// kernel asks every 100 ms while the game runs). It runs while the
    /// shell's RAM is frozen: it may reach registers and the shell's stack,
    /// never the RAM the shell was lent.
    pub power_held: &'a mut dyn FnMut() -> bool,
    /// A record the OS hands the game (a headset's running stream, M7b;
    /// at most `HANDED_MOST` bytes, a whole number of words; empty for
    /// none): copied into the kernel before the shell's RAM is frozen,
    /// read by the game through `SYS_HANDED`, and copied back here, as the
    /// game left it, after the thaw.
    pub handed: &'a mut [u8],
    /// The swap file for Game Mode's full tier (the shell finds or makes it
    /// on the card): the shell's compressed RAM written there for the
    /// game's run, its frames the game's. `None`: the fast tier only (the
    /// store stays in RAM).
    pub swap: Option<Swap>,
    /// The files an old program may read (ADR-0043 rule 8); `None` for
    /// every other game.
    pub files: Option<ProgramFiles<'a>>,
}

/// What an old program may read, and the card it is on.
#[derive(Clone, Copy)]
pub struct ProgramFiles<'a> {
    /// The list (`rp_kernel_gamemode::files`), copied before the freeze.
    pub list: FileList<'a>,
    /// The memory its file says the program takes for itself, in bytes: the
    /// frames kept for it, whatever its heap would like.
    pub program: u32,
    /// The SD card as the shell drives it, for `cf` 0.
    pub card: Identity,
    /// The CF card's sectors when they are on it.
    pub cf: u32,
    /// The SD card, when `space` and `tape` are on it and the files are on
    /// the CF card, which is only read; `None`: all on the one card.
    pub aside: Option<Identity>,
    /// The space it may write (`rp_kernel_gamemode::space`), on the same
    /// card unless `aside`: its first block and its units.
    pub space: Option<(u32, u32)>,
    /// The run a recording of it goes in, where `space` is: its first block
    /// and how many. It writes there and never reads.
    pub tape: Option<(u32, u32)>,
    /// What the real-time clock's count is short of the local time in
    /// seconds since 1970; `None`: that isn't known.
    pub clock: Option<u32>,
}

/// Where the list of an old program's files lies.
#[derive(Clone, Copy, Debug)]
pub enum FileList<'a> {
    /// In the shell's own memory.
    Own(&'a [u32]),
    /// In the megabytes lent for the game's file ([`with_game_file`]), past
    /// it: from word `at`, `words` of them.
    Lent {
        /// Its first word.
        at: usize,
        /// How many.
        words: usize,
    },
}

/// Where a game's PE file lies for [`run_game`].
#[derive(Clone, Copy, Debug)]
pub enum GameImage<'a> {
    /// In the shell's own buffer.
    Bytes(&'a [u8]),
    /// Its first `n` bytes of the megabytes the kernel lent for it
    /// ([`with_game_file`]).
    Lent(usize),
}

/// The image area's tail lent to the shell as bytes for `read` to put a
/// game's file in (os-build.md O4c-7): a game's PE larger than the shell's
/// own file buffer (the runner's 534 KiB against its 192 KiB) is read
/// there, then run with [`GameImage::Lent`]. `None` when the image area
/// has no tail (an image not running from it).
///
/// **Rule 0:** CE and Linux read an executable through the page cache, a
/// page at a time as it faults. The runner's image is copied whole into
/// its pages before the shell freezes, so it needs one contiguous file in
/// RAM for a moment. Ours borrows the megabytes Game Mode already keeps
/// outside the frame allocator (free between games, the swap's staging
/// after the load, the game's own memory while it runs): no buffer the
/// shell carries, no frames taken from the game, no copy beyond the card's
/// own read. The lend is a closure, so no slice of it outlives the read
/// into the kernel's later use of the same megabytes.
pub fn with_game_file<R>(read: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
    let _ = image_tail();
    let mut read = Some(read);
    TAIL.with(|t| {
        // (an image grown over its last megabyte leaves an empty slice,
        // never a buffer: xtask's size check refuses that image)
        let words = t.as_deref_mut().filter(|w| !w.is_empty())?;
        let read = read.take()?;
        Some(read(rp_hal_mem::words_as_bytes_mut(words)))
    })
}

/// Game Mode's swap file (design B's full tier, G8; os-build.md O4c-6c):
/// one run of blocks on the card, found or made by the shell, and the card
/// as the shell drives it (the kernel takes it over while the shell is
/// frozen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swap {
    /// Its first block.
    pub lba: u32,
    /// Its blocks (whole megabytes count: a run is 2,048).
    pub blocks: u32,
    /// The card.
    pub card: Identity,
    /// R788: the file is on the CF card, of these sectors (0: on the SD
    /// card, `card`). CF first when one is in (2026-12-14).
    pub cf: u32,
    /// The CF socket's timings the shell runs the card at: reads', and the
    /// data phase of writes (`None`: every card's, for both).
    pub cf_timing: Option<(u32, u32)>,
}

/// What the full tier did, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TierCosts {
    /// Store frames written out (0: the tier didn't go out).
    pub frames: u32,
    /// Runs (1 MiB DMA transfers) each way.
    pub runs: u32,
    /// OS timer ticks out (keying, encrypting, writing).
    pub out_ticks: u32,
    /// OS timer ticks back (starting the card, reading, decrypting,
    /// checking), every try.
    pub back_ticks: u32,
    /// Frames that came back elsewhere (their handles rehomed).
    pub moved: u32,
    /// Runs read twice before their hash agreed.
    pub retried: u32,
    /// Why it didn't go out (the game then ran on the fast tier), or the
    /// last reason it didn't come back at a try.
    pub why: Option<&'static str>,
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
    /// Power held 3 s, and the game didn't end itself in the grace after
    /// it was asked (or had no board page to be asked through).
    Power,
    /// Power held 3 s, and the game ended itself when asked (R570: its
    /// files closed): what it reported or exited with, as [`Self::Ended`].
    Asked([u32; 4]),
    /// It stopped answering and the person closed it (R482).
    Closed,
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
    /// Which way an old program's picture was held, as it last said
    /// (`rp_hal_user::PICTURE_HELD`); 0: it didn't.
    pub held: u8,
    /// Game Mode's full tier.
    pub tier: TierCosts,
    /// The card as the kernel left it, when it started it afresh to read
    /// the tier back (the game may have started it again, at another
    /// address): the shell drives it as this from then on.
    pub card: Option<Identity>,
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
    /// Pieces of it may be in the views' window too ([`program_view`]).
    views: bool,
    /// The bytes at [`PROGRAM_VA`] the game asked for (`SYS_PROGRAM`).
    program: u32,
    /// Where its faults go (0: they end it), and each thread's registers
    /// while one is served.
    fault_code: u32,
    faulted: [Option<Faulted>; PLACES],
    /// What an old program's threads sleep on ([`THREAD_PARK`]), made at
    /// its first thread, kept.
    parks: [Option<Eid>; PLACES],
    /// The wakes page ([`WAKES_VA`]), and the places whose threads may leave
    /// a wake there (a bit each).
    wakes: Option<&'static mut [u32]>,
    leaves: u8,
    /// The thread that woke another by a call last, and whom.
    woke: Option<(Tid, u8)>,
    domains: Domains,
    /// The thread running now, and each thread's slot (0: the kernel's).
    current: Tid,
    slots: [u8; thread::MAX_THREADS + 1],
    /// O5 P6: each thread's open driver hosts while it isn't running
    /// ([`rp_hal_pxa27x::hosts::switch`]; a byte, [`rp_hal_pxa27x::hosts::pack`]).
    open: [u8; thread::MAX_THREADS + 1],
    /// Switches between threads made, for the run log ([`shell_counts`]).
    switches: u32,
    shell: Option<Tid>,
    idle: Option<Tid>,
    done: Option<Eid>,
    threads: [Option<Tid>; PLACES],
    /// Every game thread this game had, ended or not (their kernel stacks
    /// come back from them after the game).
    ran: [Option<Tid>; PLACES],
    args: [u32; PLACES],
    outcome: Option<Outcome>,
    /// A system call since the last watch (the manager's watchdog).
    alive: bool,
    /// Its last save is whole on the card, by its own word (`SYS_SAVED`).
    saved: bool,
    /// [`PICTURE_HELD`].
    held: u8,
    /// Bytes of its code locked in the I-cache.
    icache: u32,
    /// The clocks and CS3's timing as the game found them.
    clock: Option<(clocks::Raw, u32)>,
    /// Its DMA channels with a chain armed (bit `ch`).
    armed: u8,
    /// The audio's ring running: its physical base (`DMA_RING_BASE`).
    ring: Option<u32>,
    /// Its grants (bit `Device as u32`).
    granted: u16,
    /// The clock enables (`CKEN`) as the game found them.
    cken: Option<u32>,
    /// The SDRAM's automatic power-down as the game found it (on: put back
    /// at the end).
    apd: Option<bool>,
    /// The chain block: its first frame and the token's lend of it.
    bulk: Option<(usize, devices::Block)>,
    /// The image area's tail mapped first in the large region (bytes).
    tail: u32,
    /// The board page: one of the kernel's own pages, lent to a game
    /// granted the CPLD at `BOARD_VA`.
    board: Option<&'static mut [u32]>,
    sink: Option<gprofile::Sink>,
    /// The kernel's own pages: a kernel stack for the idle thread and each
    /// game thread, and the profiler's sample page (taken once, kept).
    stacks: [Option<&'static mut [u32]>; PLACES],
    sample_page: Option<&'static mut [u8]>,
}

static RUN: Global<Run> = Global::new(Run {
    slot: 0,
    space: AddressSpace::process(0, domains::PARKED),
    large: AddressSpace::large(domains::PARKED),
    large_len: 0,
    views: false,
    program: 0,
    fault_code: 0,
    faulted: [None; PLACES],
    parks: [None; PLACES],
    wakes: None,
    leaves: 0,
    woke: None,
    // (O5 P6: 10-14 are the driver hosts')
    domains: Domains::up_to(rp_hal_pxa27x::hosts::FIRST_DOMAIN - 1),
    current: Tid(0),
    slots: [0; thread::MAX_THREADS + 1],
    open: [0; thread::MAX_THREADS + 1],
    switches: 0,
    shell: None,
    idle: None,
    done: None,
    threads: [None; PLACES],
    ran: [None; PLACES],
    args: [0; PLACES],
    outcome: None,
    alive: false,
    saved: false,
    held: 0,
    icache: 0,
    clock: None,
    armed: 0,
    ring: None,
    granted: 0,
    cken: None,
    apd: None,
    bulk: None,
    tail: 0,
    board: None,
    sink: None,
    stacks: [const { None }; PLACES],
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
/// The game's channels by number: the card's taken when a game first
/// starts and kept (the shell drives the card without DMA); the audio's
/// and the 2700G feed's lent from the frozen shell for each game
/// (`rt::lend_dma`), halted and dropped at its end; the BTUART's too
/// (M7b), for a headset's stream handed over.
static CHANNELS: Global<[Option<Dma>; CHANNELS_N]> = Global::new([const { None }; CHANNELS_N]);
/// The channels a game may hold: `dma_map`'s 0 to 5 (the BTUART's last).
const CHANNELS_N: usize = dma_map::BTUART as usize + 1;
/// The VM is held (inside [`with_vm`]): a fault then can't be resolved
/// (resolving takes the VM), so the kernel's touch of the game's memory
/// fails instead (`rt::try_read` gives `None`, the call refuses).
static VM_HELD: Global<bool> = Global::new(false);
/// The image area's tail (`devices::take_image_tail`): taken at the first
/// game, lent to each (RAM at its own address: the words' address is the
/// physical one).
static TAIL: Global<Option<&'static mut [u32]>> = Global::new(None);
/// The descriptors the channel runs.
static CHAIN: Global<gdma::Chain> = Global::new(gdma::Chain::new());
/// Whether a game runs (the preempt hook does nothing otherwise).
static IN_GAME: Global<bool> = Global::new(false);
/// Game Mode's full tier: the frozen shell's store on the card (its page
/// map and each run's hash: the hashes never leave RAM).
static TIER: Global<TierMap> = Global::new(TierMap::new());
/// The tier's cipher while it is out (keyed fresh for each game, wiped once
/// the store is back).
static SWAP_CIPHER: Global<Option<ChaCha12>> = Global::new(None);
/// The swap file the tier went out to: its runs and first block.
static SWAP_FILE: Global<(u32, u32)> = Global::new((0, 0));
/// Swaps since boot: each one's nonce.
static SWAPS: Global<u32> = Global::new(0);

type KernelVm<'a> = Vm<'a, Mem<'a>, rp_kernel_mm::frames::Frames<OS_RAM_PAGES>, XscaleMmu, Loaded>;

/// Runs `f` with the VM and the game's state (frames, tables, kernel,
/// loaded image, store, run: always taken in that order).
fn with_vm<R>(f: impl FnOnce(&mut KernelVm<'_>, &mut Run) -> R) -> R {
    let mut f = Some(f);
    let mut out = None;
    let was = VM_HELD.with(|h| core::mem::replace(h, true));
    vm_body(&mut |vm, r| {
        if let Some(f) = f.take() {
            out = Some(f(vm, r));
        }
    });
    VM_HELD.with(|h| *h = was);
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

/// The record handed to the game (`SYS_HANDED`), in words, and how many.
static HANDED: Global<([u32; HANDED_MOST / 4], usize)> = Global::new(([0; HANDED_MOST / 4], 0));

/// Runs `game` through the mode manager's one way in and one way out (G6's
/// protocol, `rp-mode`, os-build.md O6): the shell's devices suspended (its
/// own step), its RAM frozen, the game started in user mode, then watched
/// every 100 ms (its 5 s watchdog on system calls, Power held 3 s, its
/// end); everything it held taken back, the shell's RAM thawed and the
/// shell's devices resumed. Returns when the shell is whole again. The
/// record `game.handed` is the game's to read (`SYS_HANDED`), and what it
/// wrote back is in it afterwards (M7b).
pub fn run_game(game: &mut Game<'_>) -> (Outcome, Costs) {
    // the record in before anything is frozen, back out after the thaw
    let words = if game.handed.len() <= HANDED_MOST && game.handed.len() % 4 == 0 {
        game.handed.len() / 4
    } else {
        0
    };
    HANDED.with(|h| {
        h.1 = words;
        for (w, b) in h.0.iter_mut().zip(game.handed.as_chunks::<4>().0) {
            *w = u32::from_le_bytes(*b);
        }
    });
    let preempting = shell_threads_on() && rt::set_kernel_preemption(false);
    // The shell's own threads frozen for the game (R779 M2): their stacks
    // are the shell's RAM, frozen next, so not one may run until it is back
    // (emu-happy, 2026-12-14: storage's worker, preempted by the loop the
    // moment it said parked and before it blocked, was still ready, and ran
    // on its frozen stack as the game's threads first waited). The parks
    // still come first (each stops at a clean point); this makes a late one
    // harmless, by the scheduler's own group freeze.
    let held = SCHED.with(|s| s.freeze(HELPERS, rt::ticks())).held;
    // (O5) a game must not read the shell's memory through the apps' rights
    let wall = super::app::apps_wall_down();
    let r = if held > 0 {
        (
            Outcome::Refused("a shell thread holds a lock"),
            Costs::default(),
        )
    } else {
        run_game_in(game)
    };
    if wall && let Err(e) = super::app::apps_wall() {
        panic!("the apps' wall after a game: {e}");
    }
    SCHED.with(|s| s.thaw(HELPERS));
    if preempting {
        rt::set_kernel_preemption(true);
    }
    HANDED.with(|h| {
        for (w, b) in h.0.iter().zip(game.handed.as_chunks_mut::<4>().0).take(h.1) {
            *b = w.to_le_bytes();
        }
        *h = ([0; HANDED_MOST / 4], 0);
    });
    r
}

/// [`run_game`] with the record in place.
fn run_game_in(game: &mut Game<'_>) -> (Outcome, Costs) {
    let ready = prepare().and_then(|()| match &game.files {
        Some(files) if OLD_PROGRAMS => keep_files(files),
        _ => Ok(()),
    });
    let r = match ready {
        Ok(()) => run_game_image(game),
        Err(e) => (Outcome::Refused(e), Costs::default()),
    };
    // (after the thaw: taken before the freeze, they were never the shell's)
    if OLD_PROGRAMS {
        files_back();
    }
    r
}

/// An old program's files while it runs: the list and the card's reads'
/// buffer, in frames of their own.
struct Kept {
    list: usize,
    order: usize,
    words: usize,
    program: u32,
    stage: usize,
    card: Identity,
    cf: u32,
    aside: Option<Identity>,
    space: Option<(u32, u32)>,
    tape: Option<(u32, u32)>,
    clock: Option<u32>,
}

static FILES: Global<Option<Kept>> = Global::new(None);

/// The buffer: [`FILE_MOST`].
const STAGE_ORDER: usize = 3;
const _: () = assert!(FILE_MOST as usize == 4096 << STAGE_ORDER);

fn keep_files(files: &ProgramFiles<'_>) -> Result<(), &'static str> {
    const NO_ROOM: &str = "no memory for the program's files";
    let words = match files.list {
        FileList::Own(l) => l.len(),
        FileList::Lent { words, .. } => words,
    };
    if words == 0 {
        return Ok(());
    }
    let order = words.div_ceil(1024).next_power_of_two().trailing_zeros() as usize;
    let list = FRAMES
        .with(|f| FrameAlloc::alloc(f, order))
        .ok_or(NO_ROOM)?;
    let Some(stage) = FRAMES.with(|f| FrameAlloc::alloc(f, STAGE_ORDER)) else {
        FRAMES.with(|f| FrameAlloc::free(f, list));
        return Err(NO_ROOM);
    };
    FILES.with(|k| {
        *k = Some(Kept {
            list,
            order,
            words,
            program: files.program,
            stage,
            card: files.card,
            cf: files.cf,
            aside: files.aside,
            space: files.space,
            tape: files.tape,
            clock: files.clock,
        });
    });
    KERNEL.with(|k| {
        let to = k.ram.as_mut().and_then(|r| r.run(list, 1 << order));
        let to = to.and_then(|w| w.get_mut(..words)).ok_or(NO_ROOM)?;
        match files.list {
            FileList::Own(l) => to.copy_from_slice(l),
            FileList::Lent { at, .. } => TAIL.with(|t| {
                let from = t.as_deref().and_then(|t| t.get(at..)?.get(..words));
                to.copy_from_slice(from.ok_or("the program's files aren't where they were lent")?);
                Ok::<(), &'static str>(())
            })?,
        }
        Ok(())
    })
}

fn files_back() {
    // (the card free again for whoever is next)
    stored(true);
    LOST.with(|l| *l = false);
    if let Some(k) = FILES.with(Option::take) {
        for (first, pages) in [(k.list, 1 << k.order), (k.stage, 1 << STAGE_ORDER)] {
            cpu::clean_invalidate_range(BASE + first as u32 * 4096, pages * 4096);
            FRAMES.with(|f| FrameAlloc::free(f, first));
        }
    }
}

/// `f` with the list's words.
fn with_list<R>(f: impl FnOnce(&Kept, &[u32]) -> Option<R>) -> Option<R> {
    FILES.with(|kept| {
        let kept = kept.as_ref()?;
        KERNEL.with(|k| {
            let all = k.ram.as_mut()?.run(kept.list, 1 << kept.order)?;
            f(kept, all.get(..kept.words)?)
        })
    })
}

/// The SD card's controller as Game Mode drives it: reads by DMA, writes by
/// the FIFO, as the shell's own (its `SD_WRITES_BY_DMA`, R1272): the driver
/// left to itself writes by DMA too, a way not proven on every card.
fn card_host(mmc: Mmio, dma: Option<Dma>) -> CardHost {
    let mut host = PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ);
    host.set_dma(true, false);
    host
}

/// The SD card, given a piece of a recording and left storing it.
static STORING: Global<Option<Identity>> = Global::new(None);
/// It couldn't store one.
static LOST: Global<bool> = Global::new(false);

/// Whether the SD card has stored what it was left with; `wait`: until it has.
///
/// Rule 0. Windows Mobile's driver waits out the card's own pauses, 17 to
/// 471 ms on the X51v's cards (docs/hw/sd.md), with the program standing. The
/// card needs nobody for them: it is asked, and the program goes on.
#[inline(never)]
#[optimize(size)]
fn stored(wait: bool) -> bool {
    let Some(card) = STORING.with(|s| *s) else {
        return true;
    };
    let done = KERNEL.with(|k| {
        let mmc = k.ram.as_mut()?.lend_mmc()?;
        let mut sd = SdCard::adopt(card_host(mmc, None), card);
        if wait {
            sd.settle().ok().map(|()| true)
        } else {
            sd.programmed().ok()
        }
    });
    if done == Some(false) {
        return false;
    }
    if done.is_none() {
        LOST.with(|l| *l = true);
    }
    STORING.with(|s| *s = None);
    true
}

/// `n` of the card's blocks from `lba` into the buffer, or (`write`) the
/// buffer's into them, the card left storing them (`leave`, [`stored`]);
/// `aside`: of the card the space set aside is on.
#[inline(never)]
#[optimize(size)]
fn blocks(lba: u32, n: usize, write: bool, aside: bool, leave: bool) -> bool {
    let card = |k: &Kept| match k.aside.filter(|_| aside) {
        Some(sd) => (k.stage, sd, 0),
        None => (k.stage, k.card, k.cf),
    };
    let Some((stage, card, cf)) = FILES.with(|k| k.as_ref().map(card)) else {
        return false;
    };
    // (a card changed under the program: another in the CF slot answers at
    // the same place, and what is on it isn't ours, R1168)
    if rt::gpio_moved(if cf == 0 { SD_DETECT } else { CF_DETECT }) {
        return false;
    }
    let mut dma = None;
    if cf == 0 {
        // (the CF card is read while the other stores)
        stored(true);
        dma = CHANNELS.with(|c| {
            let ch = &mut c[dma_map::SD as usize];
            if ch.is_none() {
                *ch = sd_channel();
            }
            ch.take()
        });
    }
    let done = KERNEL.with(|k| {
        let ram = k.ram.as_mut()?;
        let mut disk = if cf == 0 {
            let host = card_host(ram.lend_mmc()?, dma.take());
            SwapDisk::Sd(SdCard::adopt(host, card))
        } else {
            let (attr, common) = ram.lend_cf()?;
            let mut cf = rp_drv_cf::CfCard::adopt(attr, common, cf);
            let _ = cf.take_multiple();
            // (no DMA channel: a file's blocks are few, read by the CPU)
            SwapDisk::Cf(cf.with_dma(None, 0))
        };
        let to = ram.run(stage, 1 << STAGE_ORDER)?;
        let to = rp_hal_mem::words_as_bytes_mut(to).get_mut(..n * FILE_BLOCK as usize);
        let ok = to.is_some_and(|b| match &mut disk {
            SwapDisk::Sd(sd) if write && leave => {
                let ok = sd.send_many(lba, b).is_ok();
                STORING.with(|s| *s = ok.then_some(card));
                ok
            }
            disk if write => disk.write(lba, b).is_ok(),
            disk => disk.read(lba, b).is_ok(),
        });
        if let SwapDisk::Sd(sd) = &mut disk {
            dma = sd.host_mut().engine_mut().take();
        }
        ok.then_some(())
    });
    if cf == 0 {
        CHANNELS.with(|c| c[dma_map::SD as usize] = dma);
    }
    done.is_some()
}

/// Whether `va..va + len` is the game's own memory, there and its to read or
/// (`write`) write, each page brought in as its own access would.
fn reaches(va: u32, len: u32, write: bool) -> bool {
    use rp_kernel_mm::space::Access;
    let access = if write { Access::Write } else { Access::Read };
    let Some(end) = va.checked_add(len) else {
        return false;
    };
    let mut page = va & !0xFFF;
    while page < end {
        let at = page.max(va);
        let ok = with_vm(|vm, r| {
            let Some(mva) = game_mva(at, r.slot) else {
                return false;
            };
            let may = |vm: &mut KernelVm<'_>| {
                vm.tables
                    .translate(vm.mem, mva)
                    .is_some_and(|(_, a)| user_may(a, write))
            };
            may(vm) || (resolve(vm, r, at, access) && may(vm))
        });
        if !ok {
            return false;
        }
        page += 4096;
    }
    true
}

/// `SYS_PROGRAM`'s calls about files (ADR-0043 rule 8): what is on the list,
/// by its place there, and no other block of the card.
#[inline(never)]
#[optimize(size)]
fn program_files(op: u32, at: u32, va: u32, len: u32) -> u32 {
    if !is_game() || RUN.with(|r| r.fault_code == 0) {
        return ERR_NOT_YOURS;
    }
    if op == PROGRAM_TIME {
        let clock = FILES.with(|k| k.as_ref().and_then(|k| k.clock));
        return clock.map_or(0, |c| c.wrapping_add(rp_hal_pxa27x::rtc::seconds()));
    }
    if op == SPACE_UNITS {
        let space = FILES.with(|k| k.as_ref().and_then(|k| k.space));
        return space.map_or(0, |(_, units)| units);
    }
    if op == TAPE_BLOCKS {
        let tape = FILES.with(|k| k.as_ref().and_then(|k| k.tape));
        return tape.map_or(0, |(_, blocks)| blocks);
    }
    if op == TAPE_READY {
        return if stored(false) { 0 } else { ERR_BUSY };
    }
    if len == 0 || len > FILE_MOST || (va | len) & 3 != 0 {
        return ERR_BAD_CALL;
    }
    if !reaches(va, len, !matches!(op, SPACE_WRITE | TAPE_WRITE)) {
        return ERR_NOT_YOURS;
    }
    let Some(to) = game_mva(va, RUN.with(|r| r.slot)) else {
        return ERR_NOT_YOURS;
    };
    // (each store checked by the processor too: a page gone since fails it)
    let put = |k: usize, w: u32| rt::try_write(to as usize + 4 * k, w);
    let words = len as usize / 4;
    if op == FILE_LIST {
        let n = with_list(|_, all| {
            let part = all.get(at as usize..)?;
            let part = &part[..part.len().min(words)];
            part.iter()
                .enumerate()
                .all(|(k, &w)| put(k, w))
                .then_some(4 * part.len() as u32)
        });
        return n.unwrap_or(0);
    }
    if matches!(op, SPACE_READ | SPACE_WRITE | TAPE_WRITE) {
        let run = FILES.with(|k| {
            k.as_ref().and_then(|k| match op {
                TAPE_WRITE => k.tape,
                _ => k.space.map(|(first, units)| (first, units * 8)),
            })
        });
        return run.map_or(ERR_NOT_YOURS, |run| program_space(run, op, at, to, len));
    }
    if op & 0xFF != FILE_READ || !at.is_multiple_of(FILE_BLOCK) {
        return ERR_BAD_CALL;
    }
    let file = (op >> 8) as usize;
    let Some(size) = with_list(|_, all| {
        let f = List::new(|i| all.get(i).copied())?.file(file)?;
        (!f.folder).then_some(f.size)
    }) else {
        return ERR_BAD_CALL;
    };
    let real = size.saturating_sub(at).min(len);
    let mut done = 0;
    while done < real {
        let found = with_list(|_, all| {
            let l = List::new(|i| all.get(i).copied())?;
            l.place(&l.file(file)?, (at + done) / FILE_BLOCK)
        });
        let Some((lba, run)) = found else {
            return ERR_BAD_CALL;
        };
        let blocks = run.min((real - done).div_ceil(FILE_BLOCK));
        if !self::blocks(lba, blocks as usize, false, false, false) {
            return ERR_BUSY;
        }
        // What the last block holds past the file's end is some other
        // file's old data: never handed over.
        let mine = (blocks * FILE_BLOCK).min(real - done);
        let given = FILES.with(|k| {
            let stage = k.as_ref()?.stage;
            KERNEL.with(|k| {
                let from = k.ram.as_mut()?.run(stage, 1 << STAGE_ORDER)?;
                let first = done as usize / 4;
                (0..(mine as usize).div_ceil(4))
                    .all(|i| {
                        let left = mine - 4 * i as u32;
                        let keep = if left < 4 { (1 << (8 * left)) - 1 } else { !0 };
                        put(first + i, from[i] & keep)
                    })
                    .then_some(())
            })
        });
        if given.is_none() {
            return ERR_NOT_YOURS;
        }
        done += mine;
    }
    for k in (real as usize).div_ceil(4)..words {
        if !put(k, 0) {
            return ERR_NOT_YOURS;
        }
    }
    real
}

/// `SYS_PROGRAM`'s reads and writes of a run set aside, `room` blocks from
/// `first`: `len` bytes at its block `at`, to or from `mva`, the program's own
/// memory (checked).
fn program_space((first, room): (u32, u32), op: u32, at: u32, mva: u32, len: u32) -> u32 {
    let (write, tape) = (op != SPACE_READ, op == TAPE_WRITE);
    let n = len / FILE_BLOCK;
    let inside = at.checked_add(n).is_some_and(|end| end <= room);
    if !len.is_multiple_of(FILE_BLOCK) || !inside {
        return ERR_BAD_CALL;
    }
    let Some(lba) = first.checked_add(at) else {
        return ERR_BAD_CALL;
    };
    if !write && !blocks(lba, n as usize, false, true, false) {
        return ERR_BUSY;
    }
    // (each word checked by the processor too, as every other copy)
    let copied = FILES.with(|k| {
        let stage = k.as_ref()?.stage;
        KERNEL.with(|k| {
            let stage = k.ram.as_mut()?.run(stage, 1 << STAGE_ORDER)?;
            let stage = stage.get_mut(..len as usize / 4)?;
            for (i, w) in stage.iter_mut().enumerate() {
                let at = mva as usize + 4 * i;
                if write {
                    *w = rt::try_read(at)?;
                } else if !rt::try_write(at, *w) {
                    return None;
                }
            }
            Some(())
        })
    });
    if copied.is_none() {
        return ERR_NOT_YOURS;
    }
    if write && !blocks(lba, n as usize, true, true, tape) {
        return ERR_BUSY;
    }
    // (what was there before this one is lost: the recording ends)
    if tape && LOST.with(core::mem::take) {
        return ERR_BUSY;
    }
    0
}

fn run_game_image(game: &mut Game<'_>) -> (Outcome, Costs) {
    // The image into kernel frames first: it may lie in the shell's RAM,
    // frozen next (and its frames are never the shell's pages).
    let loaded = match game.image {
        GameImage::Bytes(file) => load_image(file),
        GameImage::Lent(n) => TAIL.with(|t| {
            t.as_deref()
                .map(|w| rp_hal_mem::words_as_bytes(w))
                .and_then(|b| b.get(..n))
                .map_or(Err("the game's file isn't where it was lent"), load_image)
        }),
    };
    let entry = match loaded {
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
    let tier = if steps.game.swap.is_some() {
        Tier::Full
    } else {
        Tier::Fast
    };
    let slot = match manager.enter(&mut steps, tier, 0) {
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

    fn freeze(&mut self, tier: Tier) -> Result<(), StepFailed> {
        // The card log off the card until it is the shell's again (the
        // suspend put everything logged so far on it): the game drives the
        // card, the kernel writes the swap; lines meanwhile wait in RAM.
        rp_hal_x51v::cardsink::hold(true);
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
                            let lent = lent_pages(k);
                            let mut mem = Mem { k };
                            freeze::freeze(
                                0,
                                table,
                                &|p| lent.iter().any(|r| r.contains(&p)),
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
                // The full tier: the store to the card, its frames the
                // game's. A card that fails leaves the store in RAM, as it
                // was: the game runs on the fast tier with less memory.
                if tier == Tier::Full
                    && let Some(swap) = self.game.swap
                {
                    let t1 = rt::ticks();
                    match tier_out(&swap) {
                        Ok(m) => {
                            self.costs.tier.frames = m.frames;
                            self.costs.tier.runs = m.runs;
                        }
                        Err(e) => self.costs.tier.why = Some(e),
                    }
                    self.costs.tier.out_ticks = rt::ticks().wrapping_sub(t1);
                }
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
        match start(self.entry, self.game.large, self.game.grants) {
            Ok(sections) => {
                self.costs.sections = sections;
                Ok(RUN.with(|r| r.slot) as u8)
            }
            Err(e) => {
                // Part of the process may be made: taken back before the
                // thaw (its frames may be the shell's pages); with no slot
                // yet, only the chain block may be out.
                if RUN.with(|r| r.slot) != 0 {
                    take_back();
                } else {
                    block_back();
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
        self.costs.held = RUN.with(|r| r.held);
    }

    /// The 2700G still shows the game's last frame or the shell's; the
    /// shell draws its own on resume (it keeps its pictures' records).
    fn last_frame(&mut self) {}

    fn thaw(&mut self, _: Tier) -> Result<(), StepFailed> {
        if !self.frozen {
            rp_hal_x51v::cardsink::hold(false);
            return Ok(());
        }
        // The store back from the card first (the thaw reads it).
        if TIER.with(|t| t.out) {
            let t1 = rt::ticks();
            let back = tier_in(self.shell_pages);
            let took = rt::ticks().wrapping_sub(t1);
            self.costs.tier.back_ticks = self.costs.tier.back_ticks.wrapping_add(took);
            match back {
                Ok((m, id)) => {
                    self.costs.tier.moved = m.moved;
                    self.costs.tier.retried = m.retried;
                    self.costs.card = id;
                }
                // Nothing changed: tried again at the next watch (the
                // map still names the file).
                Err(e) => {
                    self.costs.tier.why = Some(e);
                    return Err(StepFailed);
                }
            }
        }
        // A game that held the card may have started it again, at another
        // address: started afresh here too (the tier's read did already),
        // so the shell and the card log drive it as it is.
        if self.costs.card.is_none() && self.game.grants.contains(&Device::Mmc) {
            self.costs.card = card_restart();
        }
        if let Some(id) = self.costs.card {
            rp_hal_x51v::cardsink::sd_restarted(id.rca, id.high_capacity, id.wide, id.blocks);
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
                            let lent = lent_pages(k);
                            let mut mem = Mem { k };
                            freeze::thaw(
                                0,
                                table,
                                &|p| lent.iter().any(|r| r.contains(&p)),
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
                rp_hal_x51v::cardsink::hold(false);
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
        (self.game.ask)(show.then(|| RUN.with(|r| r.saved)));
    }
}

/// The shell's thread waits for the game's end, watching every 100 ms: the
/// game's progress (any system call) for the manager's watchdog, Power
/// (held 3 s, the reserved way back), the game's own end. Returns when the
/// manager is back in Full Mode (the shell thawed and resumed).
fn watch(m: &mut Manager, s: &mut Steps<'_, '_>, slot: u8) {
    let done = RUN.with(|r| r.done).unwrap_or_else(|| unreachable!());
    // When Power went down, by `ms`.
    let mut held: Option<u32> = None;
    // When Power asked the game to end (R570), by `ms`.
    let mut asked: Option<u32> = None;
    // The manager's milliseconds, from the OS timer's ticks (its counter
    // wraps every 22 minutes; these wrap every 49 days).
    let (mut ms, mut last, mut rest) = (0u32, rt::ticks(), 0u32);
    let mut thaw_waits = 0;
    while m.mode() != Mode::Full {
        let mut answer = None;
        if let Mode::Game { asking, .. } = m.mode() {
            // (the question up: its keys looked at five times a watch)
            let looks = if asking { ANSWER_LOOKS } else { 1 };
            for _ in 0..looks {
                let at = rt::ticks().wrapping_add(WATCH_TICKS / looks);
                if SCHED.with(|sc| sc.wait(done, Some(at))) == Ok(None) {
                    reschedule();
                }
                if asking {
                    answer = answer.or_else(|| (s.game.answer)());
                }
            }
        } else {
            // Returning: a page the thaw needs is still held (nothing of
            // the game runs now, so it never frees): the crash path rather
            // than a shell that never comes back.
            thaw_waits += 1;
            assert!(
                thaw_waits < 50,
                "Game Mode: the shell's RAM didn't come back: {}",
                s.costs
                    .tier
                    .why
                    .unwrap_or("a frozen page's frame stayed held")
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
            // Ended itself after Power asked it to (R570).
            let o = match o {
                Outcome::Ended(r) if asked.is_some() => Outcome::Asked(r),
                // (one that trips over itself while closing is closed: the
                // person asked for that, and is told of no failure)
                Outcome::Fault { .. } if asked.is_some() => Outcome::Power,
                o => o,
            };
            s.outcome = Some(o);
            m.ended(s, slot, matches!(o, Outcome::Fault { .. }));
            continue;
        }
        if let Some(wait) = answer {
            if !wait {
                s.outcome = Some(Outcome::Closed);
            }
            m.answer(s, wait, ms);
            if !wait {
                continue;
            }
        }
        held = (s.game.power_held)().then(|| held.unwrap_or(ms));
        let since = |from: u32| ms.wrapping_sub(from);
        if matches!(m.mode(), Mode::Game { .. }) {
            let force = match asked {
                // Asked already: the game's time to end itself.
                Some(at) => {
                    let old = s.game.files.is_some();
                    since(at) >= if old { OLD_GRACE_MS } else { QUIT_GRACE_MS }
                }
                None if held.is_some_and(|at| since(at) >= POWER_MS) => {
                    if ask_to_end() {
                        asked = Some(ms);
                        devices::log_append(
                            b"\nGame Mode: Power held 3 s: the game asked to end (its files closed), the way back forced soon if it hasn't\n",
                        );
                        false
                    } else {
                        // No board page to ask through.
                        true
                    }
                }
                None => false,
            };
            if force {
                if asked.is_some() {
                    devices::log_append(
                        b"\nGame Mode: the game didn't end in its time since it was asked: the way back forced\n",
                    );
                }
                s.outcome = Some(Outcome::Power);
                m.force_back(s);
                continue;
            }
        }
        m.tick(s, ms);
    }
}

/// Asks the game to end (R570): the board page's `BOARD_QUIT_WORD` set and
/// written back from every cache (the page is the kernel's at one address
/// and the game's at another, and the XScale's data cache is virtually
/// indexed: the game's line for the word, read at its every input poll,
/// must go). False for a game with no board page (not granted the CPLD).
fn ask_to_end() -> bool {
    let asked = RUN.with(|r| {
        r.board.as_deref_mut().map(|page| {
            page[BOARD_QUIT_WORD] = 1;
        })
    });
    if asked.is_some() {
        cpu::clean_invalidate_all();
    }
    asked.is_some()
}

/// The card's host: the controller with an engine that may be absent
/// (the shell's card is the same type, driven without DMA, so the image
/// holds one copy of the card driver; the tier puts the card's channel in
/// for its runs and takes it out after).
pub type CardHost = PxaMmc<Mmio, Option<Dma>>;
/// The card as the tier drives it.
type SwapSd = SdCard<CardHost>;

/// The swap file behind the tier (`gtier::Card`): each run's frames
/// encrypted into one megabyte of the image area's tail as they are
/// gathered, then written by one DMA command; read back the same way.
///
/// Rule 0: Linux's swap (and zswap's writeback) writes pages in the clear
/// unless the whole disk is encrypted; Android's Adiantum encrypts storage
/// on CPUs without AES instructions with ChaCha12. Ours encrypts with
/// ChaCha12 under a key made for each game from the interrupt-timing pool
/// and forgotten when the store is back, so a card taken out of the device
/// holds nothing readable of the shell's RAM; and the encryption is the
/// gather's copy (the keystream XORed in on the way into the staging
/// megabyte), so the gather costs no pass of its own and the frames,
/// scattered as the store took them, go out in one 1 MiB command (the
/// card's fastest, G8's 5.0 MB/s) without a scatter-gather chain. The
/// staging megabyte is the tail no game holds between games, outside the
/// frame allocator, so it never stands in a store frame's way back.
struct SwapCard<'a> {
    disk: SwapDisk,
    lba: u32,
    /// Runs the file holds.
    runs: u32,
    cipher: &'a ChaCha12,
    stage: &'a mut [u32],
}

/// `RP_TODAY_CF_DMA`, the shell's flag of that name: off until the OS's own
/// first run of it.
const CF_DMA: bool = option_env!("RP_TODAY_CF_DMA").is_some();

/// The card the swap file is on (R788: CF first, SD else).
enum SwapDisk {
    Sd(SwapSd),
    /// The CF card adopted from its windows (the shell's driver sits in
    /// frozen RAM), in MULTIPLE mode if it offers it, reads by the shell's
    /// DMA channel (the same type as the shell's: one copy of the driver).
    Cf(rp_drv_cf::CfCard<Mmio, Mmio, Option<rp_hal_pxa27x::dma::Dma>>),
}

impl SwapDisk {
    fn write(&mut self, lba: u32, bytes: &[u8]) -> Result<(), CardError> {
        match self {
            Self::Sd(sd) => sd.write_many(lba, bytes).map_err(|_| CardError),
            Self::Cf(cf) => {
                rp_hal_api::BlockDevice::write_blocks(cf, lba, bytes).map_err(|_| CardError)
            }
        }
    }
    fn read(&mut self, lba: u32, bytes: &mut [u8]) -> Result<(), CardError> {
        match self {
            Self::Sd(sd) => sd.read_many(lba, bytes).map_err(|_| CardError),
            Self::Cf(cf) => {
                rp_hal_api::BlockDevice::read_blocks(cf, lba, bytes).map_err(|_| CardError)
            }
        }
    }
}

/// Blocks a run.
const RUN_BLOCKS: u32 = (RUN_FRAMES * 8) as u32;

/// The keystream's first block for frame `k` of run `run` (64 blocks a
/// page: every page of the file its own stretch of the stream).
fn page_counter(run: u32, k: usize) -> u32 {
    (run * RUN_FRAMES as u32 + k as u32) * 64
}

impl SwapCard<'_> {
    /// Run `run`'s first block and its words, if the file and the staging
    /// megabyte hold it.
    fn place(&self, run: u32, frames: &[u16]) -> Result<(u32, usize), CardError> {
        let words = frames.len() * 1024;
        if run >= self.runs || frames.is_empty() || words > self.stage.len() {
            return Err(CardError);
        }
        Ok((self.lba + run * RUN_BLOCKS, words))
    }
}

impl gtier::Card for SwapCard<'_> {
    fn write_run<P: Pages>(
        &mut self,
        mem: &mut P,
        run: u32,
        frames: &[u16],
    ) -> Result<(), CardError> {
        let (lba, words) = self.place(run, frames)?;
        for (k, (&f, out)) in frames
            .iter()
            .zip(self.stage.chunks_exact_mut(1024))
            .enumerate()
        {
            let page = rp_hal_mem::bytes_as_words_mut(mem.page(usize::from(f))).ok_or(CardError)?;
            self.cipher.xor_words(page_counter(run, k), page, out);
        }
        let bytes = rp_hal_mem::words_as_bytes(&self.stage[..words]);
        self.disk.write(lba, bytes)
    }

    fn read_run<P: Pages>(
        &mut self,
        mem: &mut P,
        run: u32,
        frames: &[u16],
    ) -> Result<(), CardError> {
        let (lba, words) = self.place(run, frames)?;
        let bytes = rp_hal_mem::words_as_bytes_mut(&mut self.stage[..words]);
        self.disk.read(lba, bytes)?;
        for (k, (&f, sealed)) in frames.iter().zip(self.stage.chunks_exact(1024)).enumerate() {
            let page = rp_hal_mem::bytes_as_words_mut(mem.page(usize::from(f))).ok_or(CardError)?;
            self.cipher.xor_words(page_counter(run, k), sealed, page);
        }
        Ok(())
    }
}

/// A key for swap `n`: SHA-256 over the interrupt-timing pool (every IRQ's
/// arrival since boot, ADR-0029's source A), its count, the OS timer, the
/// cycle counter, the real-time clock and `n`; the nonce is `n` (no key
/// serves two swaps either way).
#[inline(never)]
#[optimize(size)]
fn swap_cipher(n: u32) -> ChaCha12 {
    let (pool, samples) = rt::irq_pool();
    let mut h = rp_crypto::Sha256::new();
    h.update(b"RetroPane Game Mode swap v1");
    for w in pool {
        h.update(&w.to_le_bytes());
    }
    for w in [
        samples,
        rt::ticks(),
        rt::cycles(),
        rp_hal_pxa27x::rtc::seconds(),
        n,
    ] {
        h.update(&w.to_le_bytes());
    }
    let mut key = h.finish();
    let mut nonce = [0u8; 12];
    nonce[..4].copy_from_slice(&n.to_le_bytes());
    let c = ChaCha12::new(&key, &nonce);
    key.fill(0);
    core::hint::black_box(&key);
    c
}

fn tier_error(e: TierError) -> &'static str {
    match e {
        TierError::Card(_) => "the card failed a swap run",
        TierError::Damaged(_) => "a swap run read back damaged",
        TierError::Occupied(_) => "too many of the store's frames were held",
        TierError::Busy => "the store wasn't empty",
        TierError::State => "the swap was in the wrong state",
        TierError::BadMap => "the swap's page map didn't hold together",
    }
}

/// What a tier step gets: the swap card and the kernel's frames, memory,
/// store and page map.
type TierStep<'s, R> = &'s mut dyn FnMut(
    &mut SwapCard<'_>,
    &mut Frames<OS_RAM_PAGES>,
    &mut Mem<'_>,
    &mut ZPool,
    &mut TierMap,
) -> Result<R, &'static str>;

/// How a tier step gets its card from the host: taken over as the shell
/// left it, or started afresh (the host back on failure, so the channel
/// in it comes back).
type StartCard = fn(CardHost) -> Result<SwapSd, (&'static str, CardHost)>;

/// The SD card's DMA channel for the kernel's card work in Game Mode:
/// taken if free, else borrowed from the shell, which owns it for its own
/// card reads (K9) and is frozen while a game runs, its reads done (each
/// waits for its transfer's end).
fn sd_channel() -> Option<Dma> {
    rt::take_dma(dma_map::SD)
        .or_else(|| KERNEL.with(|k| k.ram.as_mut().and_then(|r| r.lend_dma(dma_map::SD))))
}

/// `step` with the swap card: the controller lent from the frozen shell
/// and made a card by `start`, the card's DMA channel put in (and taken
/// back out, whatever happens), the staging megabyte (the image area's
/// tail), the cipher. Returns the card as it was driven.
#[inline(never)]
#[optimize(size)]
fn with_swap_card<R>(
    start: StartCard,
    step: TierStep<'_, R>,
) -> Result<(R, Identity), &'static str> {
    stored(true);
    let (runs, lba) = SWAP_FILE.with(|f| *f);
    // The tail taken and the card's channel the kernel's (the first game
    // takes both), out of its place while the card has it.
    let _ = image_tail();
    let dma = CHANNELS.with(|c| {
        if c[dma_map::SD as usize].is_none() {
            c[dma_map::SD as usize] = sd_channel();
        }
        c[dma_map::SD as usize].take()
    });
    let mut back = None;
    let out = with_card_parts(dma, start, step, runs, lba, &mut back);
    CHANNELS.with(|c| c[dma_map::SD as usize] = back);
    out
}

/// [`with_swap_card`]'s body; the channel left in `back`.
#[inline(never)]
#[optimize(size)]
fn with_card_parts<R>(
    dma: Option<Dma>,
    start: StartCard,
    step: TierStep<'_, R>,
    runs: u32,
    lba: u32,
    back: &mut Option<Dma>,
) -> Result<(R, Identity), &'static str> {
    let Some(dma) = dma else {
        return Err("the card's DMA channel is out");
    };
    *back = Some(dma);
    SWAP_CIPHER.with(|cipher| {
        let cipher = cipher.as_ref().ok_or("the swap has no key")?;
        FRAMES.with(|frames| {
            KERNEL.with(|k| {
                let mmc = k
                    .ram
                    .as_mut()
                    .and_then(devices::OsRam::lend_mmc)
                    .ok_or("the card's controller isn't the kernel's to lend")?;
                ZPOOL.with(|store| {
                    TIER.with(|map| {
                        TAIL.with(|tail| {
                            let stage = tail
                                .as_deref_mut()
                                .and_then(|w| w.get_mut(..RUN_FRAMES * 1024))
                                .ok_or("no room to stage the swap")?;
                            let host = card_host(mmc, back.take());
                            let sd = match start(host) {
                                Ok(sd) => sd,
                                Err((e, mut host)) => {
                                    *back = host.engine_mut().take();
                                    return Err(e);
                                }
                            };
                            let id = sd.identity();
                            let mut card = SwapCard {
                                disk: SwapDisk::Sd(sd),
                                lba,
                                runs,
                                cipher,
                                stage,
                            };
                            let mut mem = Mem { k };
                            let r = step(&mut card, frames, &mut mem, store, map);
                            if let SwapDisk::Sd(sd) = &mut card.disk {
                                *back = sd.host_mut().engine_mut().take();
                            }
                            Ok((r?, id))
                        })
                    })
                })
            })
        })
    })
}

/// R788: `step` with the swap file on the CF card of `sectors`: its
/// windows lent from the frozen shell, the card adopted (as the shell
/// left it: no reset) in MULTIPLE mode if it offers it, the staging
/// megabyte, the cipher. With [`CF_DMA`], reads by the CF card's DMA
/// channel, lent with the windows; both ways at the timings the shell found
/// (R1151: 16-bit loads at every card's timing brought the shell back at
/// 2.2 MB/s).
#[inline(never)]
#[optimize(size)]
fn with_cf_swap<R>(sectors: u32, step: TierStep<'_, R>) -> Result<R, &'static str> {
    let (runs, lba) = SWAP_FILE.with(|f| *f);
    let _ = image_tail();
    SWAP_CIPHER.with(|cipher| {
        let cipher = cipher.as_ref().ok_or("the swap has no key")?;
        FRAMES.with(|frames| {
            KERNEL.with(|k| {
                let ((attr, common), dma) = k
                    .ram
                    .as_mut()
                    .and_then(|r| {
                        let w = r.lend_cf()?;
                        let dma = if CF_DMA {
                            r.lend_dma(dma_map::CF)
                        } else {
                            None
                        };
                        Some((w, dma))
                    })
                    .ok_or("the CF card's windows aren't the kernel's to lend")?;
                ZPOOL.with(|store| {
                    TIER.with(|map| {
                        TAIL.with(|tail| {
                            let stage = tail
                                .as_deref_mut()
                                .and_then(|w| w.get_mut(..RUN_FRAMES * 1024))
                                .ok_or("no room to stage the swap")?;
                            let mut cf = rp_drv_cf::CfCard::adopt(attr, common, sectors);
                            let _ = cf.take_multiple();
                            if CF_DMA {
                                cf.prove_window();
                            }
                            let phys = devices::cf_common_phys().unwrap_or(0);
                            let mut cf = cf.with_dma(dma, phys);
                            if let Some((read, data)) = SWAP_CF_TIMING.with(|t| *t) {
                                let whole = devices::CF_MEM_TIMING_WM;
                                cf.write_data_at(set_cf_timing, read, whole, data);
                            }
                            let mut card = SwapCard {
                                disk: SwapDisk::Cf(cf),
                                lba,
                                runs,
                                cipher,
                                stage,
                            };
                            let mut mem = Mem { k };
                            step(&mut card, frames, &mut mem, store, map)
                        })
                    })
                })
            })
        })
    })
}

/// The CF card's sectors when the swap file is on it (0: on the SD card).
static SWAP_CF: Global<u32> = Global::new(0);

/// The timings the shell runs the CF card at ([`Swap::cf_timing`]).
static SWAP_CF_TIMING: Global<Option<(u32, u32)>> = Global::new(None);

fn set_cf_timing(value: u32) {
    let _ = devices::set_cf_mem_timing(value);
}

/// The card the shell drove, taken over as it left it.
static SWAP_ID: Global<Option<Identity>> = Global::new(None);

/// The full tier out: a fresh key, then every store frame encrypted and
/// written in 1 MiB runs, and freed. On any failure nothing is freed (the
/// store as it was; the key forgotten).
#[inline(never)]
#[optimize(size)]
fn tier_out(swap: &Swap) -> Result<gtier::Moved, &'static str> {
    let n = SWAPS.with(|s| {
        *s = s.wrapping_add(1);
        *s
    });
    SWAP_FILE.with(|f| *f = (swap.blocks / RUN_BLOCKS, swap.lba));
    SWAP_ID.with(|i| *i = Some(swap.card));
    SWAP_CF.with(|c| *c = swap.cf);
    SWAP_CF_TIMING.with(|t| *t = swap.cf_timing);
    SWAP_CIPHER.with(|c| *c = Some(swap_cipher(n)));
    let out = if swap.cf != 0 {
        with_cf_swap(swap.cf, &mut |card, frames, mem, store, map| {
            map.swap_out(store, frames, &mut StorePages(mem), card)
                .map_err(tier_error)
        })
    } else {
        with_swap_card(
            |host| match SWAP_ID.with(|i| *i) {
                Some(id) => Ok(SdCard::adopt(host, id)),
                None => Err(("no card", host)),
            },
            &mut |card, frames, mem, store, map| {
                map.swap_out(store, frames, &mut StorePages(mem), card)
                    .map_err(tier_error)
            },
        )
        .map(|(m, _)| m)
    };
    if out.is_err() {
        forget_cipher();
    }
    out
}

/// The full tier back: the card started afresh (the game may have started
/// it again, at another address), every run read, decrypted and checked,
/// each frame back at the frame it left (those a kernel allocation kept
/// meanwhile elsewhere, their handles in the frozen table rehomed), the
/// key forgotten. On failure nothing changed (tried again at the next
/// watch).
#[inline(never)]
#[optimize(size)]
fn tier_in(shell_pages: usize) -> Result<(gtier::Moved, Option<Identity>), &'static str> {
    let mut moves = Moves::new();
    let cf = SWAP_CF.with(|c| *c);
    // (on the CF card the SD card wasn't touched by the tier: its restart,
    // if the game held it, is card_restart's)
    let back = if cf != 0 {
        with_cf_swap(cf, &mut |card, frames, mem, store, map| {
            map.swap_in(store, frames, &mut StorePages(mem), card, &mut moves)
                .map_err(tier_error)
        })
        .map(|m| (m, None))?
    } else {
        with_swap_card(
            |host| {
                SdCard::try_init(host).map_err(|(_, h)| ("the card didn't start after the game", h))
            },
            &mut |card, frames, mem, store, map| {
                map.swap_in(store, frames, &mut StorePages(mem), card, &mut moves)
                    .map_err(tier_error)
            },
        )
        .map(|(m, id)| (m, Some(id)))?
    };
    TABLE.with(|t| {
        if let Some(table) = t.as_deref_mut().and_then(|t| t.get_mut(..shell_pages)) {
            for e in table
                .iter_mut()
                .filter(|e| **e != freeze::ZERO && **e & freeze::WHOLE == 0)
            {
                if let Some(q) = moves.rehome(*e) {
                    *e = q;
                }
            }
        }
    });
    forget_cipher();
    Ok(back)
}

/// The card started afresh after a game that held it (no swap to read):
/// the controller lent from the frozen shell, the card identified again.
#[inline(never)]
#[optimize(size)]
fn card_restart() -> Option<Identity> {
    stored(true);
    let mmc = KERNEL.with(|k| k.ram.as_mut().and_then(devices::OsRam::lend_mmc))?;
    let sd = SdCard::try_init(card_host(mmc, None)).ok()?;
    Some(sd.identity())
}

/// The swap's key wiped.
fn forget_cipher() {
    SWAP_CIPHER.with(|c| {
        if let Some(c) = c.as_mut() {
            c.wipe();
        }
        *c = None;
    });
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
    // (none left: the pump sleeps its beat, as before R960)
    let gpu = SCHED.with(|s| s.create_event(false, false).ok());
    GPU_EVENT.with(|e| *e = gpu);
    let idle_stack = pages.next().ok_or("no kernel pages")?;
    thread::prepare(idle.index(), idle_stack, idle_thread, 0);
    RUN.with(|r| {
        r.shell = Some(shell);
        // (it runs already: what it has open is its own from the first switch)
        rp_hal_pxa27x::hosts::runs_as(host_who(shell));
        r.idle = Some(idle);
        r.done = Some(done);
        r.current = shell;
        for st in &mut r.stacks[..GAME_THREADS as usize] {
            *st = pages.next();
        }
        r.sample_page = pages.next().map(rp_hal_mem::words_as_bytes_mut);
        r.board = pages.next();
        r.wakes = if OLD_PROGRAMS { pages.next() } else { None };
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

/// Where a device's page window at `va` is shown: there, and where a port
/// built before 2026-12-29 looks for it, unless this is the program that runs
/// old ones (`host`): what it loads may lie there.
fn windows(va: u32, host: bool) -> impl Iterator<Item = u32> {
    let before = va - (GRANT_VA - GRANT_VA_BEFORE) as u32;
    core::iter::once(va).chain((!host).then_some(before))
}

/// The game's process: a native slot, its image mapped with its pages'
/// rights, its stacks, its grants (windows, sections, the board page, their
/// clocks and channels), its large region in sections, and its first
/// thread. The sections mapped.
fn start(entry: u32, large: u32, granted: &[Device]) -> Result<u32, &'static str> {
    // M7b: the radio's line only to a game the shell handed a headset's
    // stream (ADR-0039 rule 10: a game parsing untrusted data gets no
    // radio it wasn't given a reason for).
    let handed = HANDED.with(|h| h.1 > 0);
    let keep = |d: &&Device| **d != Device::BtUart || handed;
    let mask = granted
        .iter()
        .filter(keep)
        .fold(0u16, |m, d| m | 1 << *d as u32);
    let has = |d: Device| mask & 1 << d as u32 != 0;
    // The chain block first: what a LARGE_ALL region leaves is counted
    // after it.
    if has(Device::Mmc) || has(Device::MbxRegs) {
        let first = FRAMES
            .with(|f| FrameAlloc::alloc(f, BULK_ORDER))
            .ok_or("no room for the DMA chains")?;
        let lent = KERNEL.with(|k| {
            k.ram
                .as_mut()
                .and_then(|ram| ram.lend_block(first, 1 << BULK_ORDER))
        });
        let Some(block) = lent else {
            FRAMES.with(|f| FrameAlloc::free(f, first));
            return Err("the DMA chains' block wasn't lent");
        };
        RUN.with(|r| r.bulk = Some((first, block)));
    }
    let top = if has(Device::Vram) {
        grants::LARGE_TOP
    } else {
        layout::LARGE_END
    };
    let room = top - layout::LARGE_SECTIONS;
    let (tail_at, tail_len) = image_tail();
    let large = if large == LARGE_ALL {
        let free = FRAMES.with(|f| f.free_frames()) as u32 * 4096;
        // (an old program's own memory comes page by page as it is loaded:
        // Duke Nukem's 3.8 MB ran the reserve dry before it had started)
        let program = FILES.with(|k| k.as_ref().map_or(0, |k| k.program));
        let keep = GAME_RESERVE.saturating_add(program);
        (tail_len + (free.saturating_sub(keep) & !(MIB - 1))).min(room)
    } else if large > room || !large.is_multiple_of(MIB) {
        return Err("the game asks for a large region past its room");
    } else {
        large
    };
    let tail = tail_len.min(large);
    if tail > 0 {
        // A run of whole megabytes of RAM no image or stack uses (its
        // handout's slice): what the last game left there zeroed, and the
        // lines written here dropped, so the game's mapping (another
        // address: VIVT) reads zeros from RAM.
        TAIL.with(|t| {
            if let Some(w) = t.as_deref_mut() {
                w[..(tail / 4) as usize].fill(0);
            }
        });
        cpu::clean_invalidate_all();
    }
    let board = if has(Device::Cpld) {
        // The shadow table as the frozen shell left it (the token lends it
        // only while frozen).
        let table = KERNEL
            .with(|k| k.ram.as_mut().and_then(|ram| ram.cpld_table().map(|t| *t)))
            .ok_or("the CPLD's table isn't the kernel's to lend")?;
        RUN.with(|r| {
            r.board.as_deref_mut().map(|page| {
                page.fill(0);
                page[..devices::CPLD_TABLE_WORDS].copy_from_slice(&table);
                page[BOARD_LARGE_WORD] = large;
                let at = page.as_ptr() as usize as u32;
                cpu::clean_invalidate_range(at, 4096);
                at
            })
        })
    } else {
        None
    };
    // (nothing left by the program before it)
    let wakes = RUN.with(|r| {
        (r.leaves, r.woke) = (0, None);
        r.wakes.as_deref_mut().map(|page| {
            page.fill(0);
            let at = page.as_ptr() as usize as u32;
            cpu::clean_invalidate_range(at, 4096);
            at
        })
    });
    let sections = with_vm(|vm, r| -> Result<u32, &'static str> {
        let slot = layout::FIRST_NATIVE_SLOT;
        let a = r.domains.activate(slot);
        r.large = AddressSpace::large(a.domain);
        r.large.set_pin_limit(large);
        r.granted = mask;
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
            drop(rp);
            // The grants (G7's table, one for both sides): a page window in
            // the slot, uncached; the 2700G's megabytes as sections at the
            // large region's top, its memory write-combining (as the bare
            // image's map and Dell's driver had it), its registers device.
            for d in granted.iter().filter(keep) {
                let g = d.grant();
                let prot = if g.write { Prot::RW } else { Prot::R };
                if g.sections() {
                    let cache = if g.device == Device::Vram {
                        Cache::WriteCombine
                    } else {
                        Cache::Device
                    };
                    vm.map_phys_sections(
                        &mut r.large,
                        Region {
                            start: g.va(),
                            len: g.len,
                            prot,
                            backing: Backing::Phys {
                                base: g.phys,
                                cache,
                            },
                        },
                    )
                    .map_err(|e| e.name())?;
                } else {
                    for at in windows(g.va(), in_large) {
                        r.space
                            .map(
                                &mut vm.region_pages(),
                                Region {
                                    start: base + at,
                                    len: 4096,
                                    prot,
                                    backing: Backing::Phys {
                                        base: g.phys,
                                        cache: Cache::Device,
                                    },
                                },
                            )
                            .map_err(|e| e.name())?;
                    }
                }
            }
            if let Some(page) = board {
                // (a game uses the one its build knows: never two at once)
                for at in windows(BOARD_VA as u32, in_large) {
                    r.space
                        .map(
                            &mut vm.region_pages(),
                            Region {
                                start: base + at,
                                len: 4096,
                                prot: Prot::RW,
                                backing: Backing::Phys {
                                    base: page,
                                    cache: Cache::WriteBack,
                                },
                            },
                        )
                        .map_err(|e| e.name())?;
                }
            }
        }
        if let Some(page) = wakes {
            r.space
                .map(
                    &mut vm.region_pages(),
                    Region {
                        start: layout::slot_base(slot) + rp_hal_user::WAKES_VA as u32,
                        len: 4096,
                        prot: Prot::RW,
                        backing: Backing::Phys {
                            base: page,
                            cache: Cache::WriteBack,
                        },
                    },
                )
                .map_err(|e| e.name())?;
        }
        r.slot = slot;
        r.large_len = large;
        r.program = 0;
        r.fault_code = 0;
        r.faulted = [None; PLACES];
        r.tail = tail;
        if tail > 0 {
            vm.map_phys_sections(
                &mut r.large,
                Region {
                    start: layout::LARGE_SECTIONS,
                    len: tail,
                    prot: Prot::RW,
                    backing: Backing::Phys {
                        base: tail_at,
                        cache: Cache::WriteBack,
                    },
                },
            )
            .map_err(|e| e.name())?;
        }
        let rest = large - tail;
        let zeroed = if rest > 0 {
            vm.map_sections(
                &mut r.large,
                Region {
                    start: layout::LARGE_SECTIONS + tail,
                    len: rest,
                    prot: Prot::RW,
                    backing: Backing::Zero,
                },
            )
            .map_err(|e| e.name())?
            .sections
        } else {
            0
        };
        Ok(zeroed + tail / MIB)
    })?;
    // The grants' clocks (the session's enables kept, put back whole at
    // the end), then the channels.
    let found = rt::clock_enables();
    for d in granted.iter().filter(keep) {
        let c = d.grant().cken;
        if c != grants::NO_CLOCK {
            rt::enable_clock(u32::from(c));
        }
    }
    // The SDRAM's automatic power-down off while the game runs (ADR-0040
    // step 7g6's measured lever, the bare runner's default): the memory
    // controller is never granted, so Game Mode does it for the game.
    let apd = clocks::sdram_auto_power_down(false);
    RUN.with(|r| {
        r.cken = Some(found);
        r.apd = Some(apd);
    });
    CHANNELS.with(|c| {
        if c[dma_map::SD as usize].is_none() {
            c[dma_map::SD as usize] = sd_channel();
        }
        // The shell, these channels' owner, is frozen (the token lends
        // them only then): its audio ring runs only inside a chime's call
        // and its 2700G queue was run dry by its suspend, so neither runs
        // now; `take_back` halts and drops both before the shell thaws.
        let lend = |ch: u32| KERNEL.with(|k| k.ram.as_mut().and_then(|ram| ram.lend_dma(ch)));
        if has(Device::I2s) {
            c[dma_map::AUDIO as usize] = lend(dma_map::AUDIO);
        }
        if has(Device::MbxRegs) {
            c[dma_map::UDC as usize] = lend(dma_map::UDC);
        }
        // M7b: the BTUART's sends, for a headset's stream the shell
        // handed over (its port's sends finished before the game).
        if has(Device::BtUart) {
            c[dma_map::BTUART as usize] = lend(dma_map::BTUART);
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
        r.saved = false;
        r.held = 0;
    });
    thread::prepare(t.index(), stack, game_thread_start, entry as usize);
    IN_GAME.with(|g| *g = true);
    Ok(sections)
}

/// The image area's tail for a game's large region: taken from the board
/// at the first game, kept for every later one; `(0, 0)` when this image
/// has none (a test image elsewhere in RAM).
fn image_tail() -> (u32, u32) {
    TAIL.with(|t| {
        if t.is_none() {
            *t = devices::take_image_tail();
        }
        t.as_deref()
            .map_or((0, 0), |w| (w.as_ptr() as usize as u32, 4 * w.len() as u32))
    })
}

extern "C" fn idle_thread(_: usize) -> ! {
    loop {
        // The shell napping (R779 M2): the idle thread never idles under
        // it. Its one page can't take the shell's interrupts, so it hands
        // the CPU straight back (the shell's nap ends, its sleep idles in
        // place on its own stack). shell_nap's own check leaves only the
        // moment a thread it napped for blocks some other way (a lock).
        if let (Some(e), true) = NAP.with(|n| *n) {
            SCHED.with(|s| {
                let _ = s.set_event(e);
            });
            reschedule();
            continue;
        }
        match SCHED.with(|s| s.next_deadline()) {
            Some(at) => rt::sleep_until(at, || SCHED.with(|s| s.has_ready())),
            None => rt::idle_until_interrupt(|| SCHED.with(|s| s.has_ready())),
        }
        reschedule();
    }
}

/// The 2700G's interrupt line (GPIO85, claimed by the shell; 1 when quiet).
const GPU_LINE: u8 = 85;

/// Set at each edge of [`GPU_LINE`] while a game runs (R960).
static GPU_EVENT: Global<Option<Eid>> = Global::new(None);

/// The GPIO whose falls wake a thread of the shell's, and its event
/// ([`shell_line`]).
static LINE: Global<Option<(u8, ShellEvent)>> = Global::new(None);

/// GPIO `pin`'s falls set `e` from now on, the edge armed again as each is
/// seen: a chip's interrupt served by a thread of the shell's, more urgent
/// than the loop, on the way out of the interrupt itself. One line; whether
/// it is watched (false: the pin claimed already, or another line is).
///
/// Rule 0. Windows CE hands a chip's interrupt to its driver's thread
/// through an event as well, and leaves the line shut until the thread says
/// it is done (`InterruptDone`), two trips through the kernel a frame. Ours
/// arms it at once: a fall while the thread works wakes it once more, and
/// it says nothing back.
#[must_use]
pub fn shell_line(pin: u8, e: ShellEvent) -> bool {
    if LINE.with(|l| l.is_some()) || rt::take_gpio_irq(pin, rt::Edge::Falling).is_none() {
        return false;
    }
    LINE.with(|l| *l = Some((pin, e)));
    true
}

/// The preempt hook: a scheduling point while a game runs, or between
/// the shell's own threads once they are on (R779 M1b-2).
fn preempt() {
    SHELL_COUNTS.with(|c| c[0] = c[0].wrapping_add(1));
    // the shell napping (R779 M2): any interrupt wakes it
    if let (Some(e), true) = NAP.with(|n| *n) {
        SCHED.with(|s| {
            let _ = s.set_event(e);
        });
    }
    // the 2700G's line, for the game's pump asleep on it (R960): the event
    // set and the edge armed again, nothing of the chip touched here
    if let (Some(e), true) = (GPU_EVENT.with(|e| *e), IN_GAME.with(|g| *g))
        && rt::gpio_edge_again(GPU_LINE, rt::Edge::Falling)
    {
        SCHED.with(|s| {
            let _ = s.set_event(e);
        });
    }
    // a chip's line, for the shell's thread that serves it: the same, and
    // never under a game (the shell's memory is frozen, its chips off)
    if let (Some((pin, e)), false) = (LINE.with(|l| *l), IN_GAME.with(|g| *g))
        && rt::gpio_edge_again(pin, rt::Edge::Falling)
    {
        SCHED.with(|s| {
            let _ = s.set_event(e.0);
        });
    }
    if OLD_PROGRAMS && !take_wake_left() && RUN.with(|r| r.leaves != 0) {
        let now = rt::switch_ticks();
        if SCHED.with(|s| s.left_none(now))
            && let Some(k) = RUN.with(|r| game_thread_place(r))
        {
            no_more_leaving(1 << k);
        }
    }
    if IN_GAME.with(|g| *g) || SHELL_THREADS.with(|t| *t) {
        reschedule();
    }
}

/// (R779 M1b-2) the preempt hook's calls and the switches between threads
/// it and the shell's waits made, for the run log.
/// (the second one is [`Run::switches`]: the switch holds that table already)
static SHELL_COUNTS: Global<[u32; 1]> = Global::new([0; 1]);

/// [`SHELL_COUNTS`] read.
#[must_use]
pub fn shell_counts() -> [u32; 2] {
    [SHELL_COUNTS.with(|c| c[0]), RUN.with(|r| r.switches)]
}

/// The threads that had the CPU since the last call, the longest first: each
/// one's number, priority and ticks (a build that measures, [`rp_kernel_sched::RAN`]).
#[must_use]
pub fn shell_ran() -> [(u8, u8, u32); 6] {
    static WAS: Global<[u32; if rp_kernel_sched::RAN { 256 } else { 0 }]> =
        Global::new([0; if rp_kernel_sched::RAN { 256 } else { 0 }]);
    let mut top = [(0, 0, 0); 6];
    reschedule();
    SCHED.with(|s| {
        WAS.with(|was| {
            for (i, (now, was)) in s.ran().iter().zip(was.iter_mut()).enumerate() {
                let d = now.wrapping_sub(*was);
                *was = *now;
                if let Some(at) = top.iter().position(|t| t.2 < d) {
                    top[at..].rotate_right(1);
                    top[at] = (i as u8, s.priority(Tid(i as u8)), d);
                }
            }
        });
    });
    top
}

/// R779 M2: the shell's nap: its event, and whether the shell waits on it
/// now. Before, the loop's sleep idled the CPU inside the shell's own
/// thread, so to the scheduler the shell never slept and a thread less
/// urgent than it (storage's worker) never ran: the emulator's check,
/// 3,897 lends and 0 pieces read.
static NAP: Global<(Option<Eid>, bool)> = Global::new((None, false));

/// `rt::sleep_until`'s nap: the shell's thread waits in the scheduler
/// until `until` or any interrupt (the preempt hook sets its event), a less
/// urgent thread running meanwhile; false for any other caller or during a
/// game (the CPU then idles in place, as before).
fn shell_nap(until: u32) -> bool {
    let Some(e) = NAP.with(|n| n.0) else {
        return false;
    };
    if IN_GAME.with(|g| *g) {
        return false;
    }
    let shell = RUN.with(|r| r.shell);
    if shell.is_none() || SCHED.with(|s| s.running()) != shell {
        return false;
    }
    // Only for a thread to run (one more urgent than the idle thread
    // ready): otherwise the CPU idles in place, on the shell's own stack.
    // Napping to the idle thread ran every interrupt on its one-page
    // stack (emu-happy, 2026-12-14: "kernel stack overflowed (switching
    // to)" as Today came up).
    if !SCHED
        .with(|s| s.best_ready_priority())
        .is_some_and(|p| p < LOWEST)
    {
        return false;
    }
    NAP.with(|n| n.1 = true);
    let _ = ShellEvent(e).wait(Some(until));
    NAP.with(|n| n.1 = false);
    true
}

/// The shell's own threads are on (R779 M1b-2, docs/design/multitasking.md):
/// the scheduler made at the shell's start, kernel-mode preemption on
/// outside a game.
static SHELL_THREADS: Global<bool> = Global::new(false);

/// R779 M1b-2: the shell's own threads, on the kernel's scheduler as Game
/// Mode's are (ADR-0010): the shell runs as its thread (`SHELL_PRIORITY`),
/// threads it spawns run in the kernel's slot beside it, and kernel-mode
/// preemption (M1a) lets a more urgent one cut into the shell's loop on an
/// interrupt's return. Linux gives a desktop's sound server a real-time
/// priority and the kernel preempts for it; ours is the same on a deadline
/// scheduler with priority inheritance, so the loop never needs to know.
///
/// # Errors
/// No kernel pages or threads for the scheduler.
pub fn shell_threads_start() -> Result<(), &'static str> {
    prepare()?;
    if NAP.with(|n| n.0.is_none()) {
        let e = SCHED
            .with(|s| s.create_event(false, false).ok())
            .ok_or("no event for the shell's nap")?;
        NAP.with(|n| n.0 = Some(e));
    }
    rt::set_idle_hook(Some(shell_nap));
    SHELL_THREADS.with(|t| *t = true);
    rt::set_kernel_preemption(true);
    Ok(())
}

/// A touch outside its thread's grants refused from now (`true`: the
/// emulator's wall check) or let through and counted (the X51v).
pub fn hosts_strict(on: bool) {
    rp_hal_pxa27x::hosts::strict(on);
}

/// Touches outside their thread's grants so far, and the last (thread,
/// pc, address, host).
#[must_use]
pub fn hosts_outside() -> (u32, Option<(u8, u32, u32, rp_hal_pxa27x::hosts::Host)>) {
    rp_hal_pxa27x::hosts::outsides()
}

/// O5 P6 (docs/design/app-processes.md "P6: a host is a domain"): the
/// driver hosts' domains closed to every thread until it touches them;
/// `permissive` (P6a): a thread may open a host it touches, each first
/// opening recorded, held to its grants as [`hosts_strict`] says (P6b). After
/// [`shell_threads_start`] (its abort handler asks the hosts first).
///
/// # Errors
/// The shell's threads aren't on.
pub fn hosts_start(permissive: bool) -> Result<(), &'static str> {
    if !shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    rp_hal_pxa27x::hosts::start(permissive);
    Ok(())
}

/// The running thread, if it is the shell's loop or one of the threads the
/// shell spawned (its sound thread, its workers), and no game runs: the
/// threads that may call an app's code (os-slim F5: the decoders as a
/// program of their own, called from the sound thread).
pub(super) fn shell_thread_running() -> Option<usize> {
    if IN_GAME.with(|g| *g) {
        return None;
    }
    let shell = RUN.with(|r| r.shell)?;
    SCHED.with(|s| {
        let t = s.running()?;
        (t == shell || s.slot(t) == HELPERS).then(|| t.index())
    })
}

/// Whether [`shell_threads_start`] ran.
#[must_use]
pub fn shell_threads_on() -> bool {
    SHELL_THREADS.with(|t| *t)
}

/// Whether `priority` suits a shell thread that cuts into the loop: more
/// urgent than the shell's (CE numbering, ADR-0010: **0 is the most
/// urgent**). R779 M1b-2's first sound thread took 95, read as "above 90",
/// and so never ran beside the loop (the emulator's `emu-today-sound`:
/// 3,819 cut-ins, 0 switches): a caller asserts this at compile time.
#[must_use]
pub const fn shell_priority_ok(priority: u8) -> bool {
    priority < SHELL_PRIORITY
}

/// Whether `priority` suits a shell thread that works only in the loop's
/// idle time (R779 M2's storage worker, M3's background jobs): less urgent
/// than the shell's, more than the idle thread's. Below the games' (100)
/// too, so it must be parked before a game as the sound thread is (the
/// shell's RAM, its stack with it, is frozen then). A caller asserts this
/// at compile time, as [`shell_priority_ok`]'s do.
#[must_use]
pub const fn shell_background_ok(priority: u8) -> bool {
    priority > SHELL_PRIORITY && priority < LOWEST
}

/// A thread of the shell's at `priority` (more urgent than the loop:
/// [`shell_priority_ok`]; or in its idle time: [`shell_background_ok`]),
/// running `entry(arg)` on `stack`
/// (the shell's own memory: frozen with it while a game runs, when the
/// thread must be parked). `None`: the threads aren't on, or none left.
pub fn shell_spawn(
    priority: u8,
    entry: extern "C" fn(usize) -> !,
    arg: usize,
    stack: &'static mut [u32],
    grants: u8,
) -> Option<usize> {
    if !shell_threads_on() || !(shell_priority_ok(priority) || shell_background_ok(priority)) {
        return None;
    }
    let t = SCHED.with(|s| s.create(HELPERS, priority).ok())?;
    RUN.with(|r| r.slots[t.index()] = 0);
    // its driver hosts (O5 P6b): only these open for it
    rp_hal_pxa27x::hosts::grant(usize::from(host_who(t)), grants);
    thread::prepare(t.index(), stack, entry, arg);
    Some(t.index())
}

/// The scheduler's process for the threads the shell spawns (its loop and
/// the idle thread are process 0): one group, frozen whole while a game
/// runs (`run_game`), their stacks being the shell's RAM.
const HELPERS: u8 = 255;

/// A scheduler event for the shell's threads (auto-reset): one waits on
/// it, another (or the shell's loop) sets it.
#[derive(Clone, Copy)]
pub struct ShellEvent(Eid);

/// A scheduler mutex for the shell's threads (priority inheritance: a
/// thread waiting on it lends its priority to the one holding it).
#[derive(Clone, Copy)]
pub struct ShellMutex(Eid);

/// The switch point from a shell thread: IRQs masked from choosing the next
/// thread to switching stacks, this thread's own mask back when it runs
/// again (M1a: an interrupt between the two saved the CPU as the wrong
/// thread).
fn reschedule_masked() {
    let was = rt::irqs_enabled_now();
    rt::irq_disable();
    reschedule();
    if was {
        rt::irq_enable();
    }
}

impl ShellEvent {
    /// A new event, not set. `None`: none left.
    #[must_use]
    pub fn new() -> Option<Self> {
        SCHED.with(|s| s.create_event(false, false).ok()).map(Self)
    }

    /// Wakes one waiter (or the next to wait).
    #[inline(never)]
    #[optimize(size)]
    pub fn set(self) {
        let woke = SCHED.with(|s| s.set_event(self.0).unwrap_or(0));
        // a more urgent thread woken runs now, not at the next interrupt
        if woke > 0 && shell_threads_on() {
            reschedule_masked();
        }
    }

    /// The calling thread waits until set or until `deadline` (ticks);
    /// whether it was set.
    #[inline(never)]
    #[optimize(size)]
    pub fn wait(self, deadline: Option<u32>) -> bool {
        let was = rt::irqs_enabled_now();
        rt::irq_disable();
        // A shell thread about to block while the shell naps (R779 M2):
        // the shell woken first, so it, not the idle thread, has the CPU
        // once no thread is left to run (it idles in place on its own
        // stack; the idle thread's one page can't take the interrupts).
        if let (Some(e), true) = NAP.with(|n| *n)
            && e != self.0
            && SCHED.with(|s| s.running()) != RUN.with(|r| r.shell)
        {
            SCHED.with(|s| {
                let _ = s.set_event(e);
            });
        }
        let r = match SCHED.with(|s| s.wait(self.0, deadline)) {
            Ok(Some(r)) => r,
            Ok(None) => {
                reschedule();
                SCHED
                    .with(|s| s.running().map(|t| s.wait_result(t)))
                    .unwrap_or(rp_kernel_sched::WaitResult::TimedOut)
            }
            Err(_) => rp_kernel_sched::WaitResult::TimedOut,
        };
        if was {
            rt::irq_enable();
        }
        r == rp_kernel_sched::WaitResult::Signalled
    }
}

/// A value the shell's threads share, one at a time (R779 M1b-2): put in
/// by the loop before any thread runs, then reached only through
/// [`with`](Self:with), under a [`ShellMutex`] once one is attached (the
/// HAL's [`rt::Lend`] makes a second taker a panic; the mutex makes it
/// wait instead).
pub struct ShellShared<T> {
    cell: rt::Lend<T>,
    lock: Global<Option<ShellMutex>>,
}

impl<T> ShellShared<T> {
    /// Empty, no mutex.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cell: rt::Lend::new(),
            lock: Global::new(None),
        }
    }

    /// `v` put in; refused (given back) once a mutex is attached.
    ///
    /// # Errors
    /// The value, when threads may already share it.
    pub fn put(&self, v: T) -> Result<(), T> {
        if self.lock.with(|l| l.is_some()) {
            return Err(v);
        }
        self.cell.put(v)
    }

    /// From now on `with` holds `m` (attached once, before the threads
    /// that share the value start).
    pub fn attach(&self, m: ShellMutex) {
        self.lock.with(|l| {
            if l.is_none() {
                *l = Some(m);
            }
        });
    }

    /// `f` with the value (`None`: nothing put in). Waits for the mutex
    /// when another thread holds it.
    #[inline(always)]
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let m = self.enter();
        let r = self.cell.with(f);
        Self::leave(m);
        r
    }

    /// [`with`](Self:with) only if no other thread holds the value now
    /// (`None` then, or with nothing put in): never waits.
    #[inline(always)]
    pub fn try_with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let m = self.lock.with(|l| *l);
        if let Some(m) = m
            && !m.try_lock()
        {
            return None;
        }
        let r = self.cell.with(f);
        Self::leave(m);
        r
    }

    /// The mutex held, if one is attached (out of line: once for every
    /// caller).
    #[inline(never)]
    #[optimize(size)]
    fn enter(&self) -> Option<ShellMutex> {
        let m = self.lock.with(|l| *l);
        if let Some(m) = m {
            m.lock();
        }
        m
    }

    /// [`with`](Self:with) as a guarded unit of work (R847, O5 P6b: a
    /// helper's piece): `Some(None)` when a fault ended `f`; the value and
    /// its mutex given back either way ([`rt::Lend::with_guarded`]).
    pub fn with_guarded<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<Option<R>> {
        let m = self.enter();
        let held = holds();
        let r = self.cell.with_guarded(f);
        if matches!(r, Some(None)) {
            let_go(held);
        }
        Self::leave(m);
        r
    }

    /// [`with_guarded`](Self:with_guarded) with `other` lent too when no
    /// other thread holds it now (its mutex tried, never waited for): one
    /// guarded unit over both, each value and mutex given back whatever
    /// ends it ([`rt::Lend::with_guarded_and`]; R847, the sound thread's
    /// wake: a fault in the headset's part never leaves Bluetooth held).
    pub fn with_guarded_and<U, R>(
        &self,
        other: &ShellShared<U>,
        f: impl FnOnce(&mut T, Option<&mut U>) -> R,
    ) -> Option<Option<R>> {
        let m = self.enter();
        let o = other.lock.with(|l| *l);
        let free = o.is_none_or(ShellMutex::try_lock);
        let held = holds();
        let r = if free {
            self.cell.with_guarded_and(&other.cell, f)
        } else {
            self.cell.with_guarded(|v| f(v, None))
        };
        if matches!(r, Some(None)) {
            let_go(held);
        }
        if free {
            Self::leave(o);
        }
        Self::leave(m);
        r
    }

    /// The mutex given back.
    #[inline(never)]
    #[optimize(size)]
    fn leave(m: Option<ShellMutex>) {
        if let Some(m) = m {
            m.unlock();
        }
    }
}

/// The shell's mutexes the running thread holds now, for [`let_go`].
#[inline(never)]
#[optimize(size)]
pub(super) fn holds() -> u64 {
    SCHED.with(|s| s.holds())
}

/// `f` as a guarded unit of work of the running thread's (R694, R847:
/// a driver class's turn in the shell's loop): whether it returned. A fault
/// or a panic in it ends it alone; every mutex and value it held is free
/// again (`rt::guarded_fault` says what it was).
///
/// # Panics
/// The fault was in the scheduler's own code.
#[inline(never)]
#[optimize(size)]
pub fn guarded_unit(f: &mut dyn FnMut()) -> bool {
    let held = holds();
    let ran = rt::guarded(f);
    if !ran {
        let_go(held);
    }
    ran
}

/// The running thread's guarded unit of work ended by a fault (R847): the
/// mutexes it took since `before` given back, or the next thread to ask
/// for one waits for ever (storage's worker reads a song with the player's
/// parts held). What they guard is free by its own mark ([`rt::Lend`]).
///
/// # Panics
/// The fault was in the scheduler's own code: its queues may be half
/// changed, so the OS starts again instead of running on them.
#[inline(never)]
#[optimize(size)]
pub(super) fn let_go(before: u64) {
    assert!(!SCHED.taken(), "a fault inside the scheduler");
    if SCHED.with(|s| s.let_go(before)) {
        reschedule_masked();
    }
}

impl ShellMutex {
    /// A new mutex, free. `None`: none left.
    #[must_use]
    pub fn new() -> Option<Self> {
        SCHED.with(|s| s.create_mutex(false).ok()).map(Self)
    }

    /// `f` with the mutex held (waiting for it, the holder lent this
    /// thread's priority meanwhile).
    #[inline(always)]
    pub fn with<R>(self, f: impl FnOnce() -> R) -> R {
        self.lock();
        let r = f();
        self.unlock();
        r
    }

    /// Held (waiting for it); one out-of-line path for every caller.
    #[inline(never)]
    #[optimize(size)]
    fn lock(self) {
        let _ = ShellEvent(self.0).wait(None);
    }

    /// Held if no thread holds it, else false at once (R779 M1b-3: the
    /// sound thread's try at Bluetooth's lock, so the loop may take the
    /// player's lock under Bluetooth's and no order can deadlock). Between
    /// the look and the lock nothing else runs: the caller is the most
    /// urgent thread and interrupts never take a mutex.
    #[inline(never)]
    #[optimize(size)]
    fn try_lock(self) -> bool {
        if SCHED.with(|s| s.mutex_owner_of(self.0)).is_some() {
            return false;
        }
        self.lock();
        true
    }

    /// Given back, its most urgent waiter run at once.
    #[inline(never)]
    #[optimize(size)]
    fn unlock(self) {
        let woke = SCHED.with(|s| s.release_mutex(self.0).unwrap_or(false));
        if woke {
            reschedule_masked();
        }
    }
}

/// A thread's number for the driver hosts (O5 P6): the one its grants are
/// kept under and the switch names it by, so the two can't differ (the
/// replay of 2026-12-17: grants kept by `Tid::index`, 0-based, the switch
/// naming `Tid.0`, 1-based; every helper was checked against the next
/// one's grants). The scheduler's own number, as the log says it.
const fn host_who(t: Tid) -> u8 {
    t.0
}

/// Runs the most urgent ready thread, in its slot.
fn reschedule() {
    let now = rt::switch_ticks();
    let (next, deadline) = SCHED.with(|s| (s.schedule(now), s.next_deadline()));
    if let Some(at) = deadline {
        rt::set_alarm_from(at, now);
    }
    if let Some(next) = next {
        run_next(next);
    }
}

/// `next` has the CPU from here: the switch itself, none if it has it.
fn run_next(next: Tid) {
    let masked = rt::Masked::now();
    run_next_masked(&masked, next);
    masked.done();
}

/// [`run_next`] with IRQs masked once for all of it (the switch gives them
/// back masked too), and the table of threads taken once.
fn run_next_masked(m: &rt::Masked, next: Tid) {
    let (cur, slot, was, open) = RUN.with_masked(m, |r| {
        let cur = core::mem::replace(&mut r.current, next);
        if cur == next {
            return (cur, 0, 0, 0);
        }
        r.switches = r.switches.wrapping_add(1);
        // O5 P6: the leaving thread's open hosts kept
        r.open[cur.index()] = rp_hal_pxa27x::hosts::pack(rp_hal_pxa27x::hosts::open_now());
        (
            cur,
            r.slots[next.index()],
            r.slots[cur.index()],
            r.open[next.index()],
        )
    });
    if cur != next {
        // (R779 M1b-2) between threads of one process, the shell's or a
        // program's, the address space and domains stay as they are: the
        // process that runs is the one last made active
        if slot != was {
            switch_to(u32::from(slot));
        }
        // O5 P6: the next one's set. None open on either side of one space
        // leaves the domains as they are: neither read nor worked out.
        if slot == was && open == 0 && rp_hal_pxa27x::hosts::open_now() == 0 {
            rp_hal_pxa27x::hosts::switch_none_open(host_who(next));
        } else {
            let next_open = rp_hal_pxa27x::hosts::unpack(open);
            let now = cpu::dacr();
            let (_, dacr) = rp_hal_pxa27x::hosts::switch(host_who(next), next_open, now);
            if dacr != now {
                cpu::set_dacr(dacr);
            }
        }
        rt::lap(6);
        thread::switch_masked(m, cur.index(), next.index());
        rt::lap(7);
        rt::lap_count();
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
    // (O5 P6: with the running thread's open hosts)
    cpu::set_dacr(rp_hal_pxa27x::hosts::dacr_for(dacr));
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
    const { assert!(rp_hal_user::program_stack_top(1) == STACKS_TOP - STACK_SPAN) };
    rp_hal_user::program_stack_top(k as u32)
}

/// A game thread's start: user mode at its entry.
extern "C" fn game_thread_start(entry: usize) -> ! {
    let (me, slot, k, arg) = RUN.with(|r| {
        let me = r.current;
        let k = r.threads.iter().position(|&t| t == Some(me)).unwrap_or(0);
        (
            me,
            r.slots[me.index()],
            k,
            if k == 0 { 0 } else { r.args[k] },
        )
    });
    let _ = me;
    switch_to(u32::from(slot));
    user::enter_user_at(entry as u32, stack_top(k), arg)
}

/// Whether the running thread is the game's.
fn is_game() -> bool {
    RUN.with(|r| r.slot != 0 && r.threads.contains(&Some(r.current)))
}

/// A word of the wakes page at the program's own address: the cache goes by
/// addresses, so the kernel reads and writes it where the program does. Only
/// while one of its threads runs, and only once `Run::leaves` isn't 0: the
/// program has read the page by then, so it is mapped and nothing faults.
const fn wakes_word(k: usize) -> u32 {
    (rp_hal_user::WAKES_VA + 4 * k) as u32
}

/// The wake the running thread left ([`rp_hal_user::thread_wake_left`]),
/// taken: whose event is to be set. IRQs masked.
#[inline]
fn wake_left(r: &Run) -> Option<Eid> {
    if r.leaves == 0 || u32::from(r.slots[r.current.index()]) != r.slot {
        return None;
    }
    let left = user::user_read(wakes_word(rp_hal_user::WAKES_LEFT));
    if left == 0 {
        return None;
    }
    user::user_write(wakes_word(rp_hal_user::WAKES_LEFT), 0);
    r.parks.get(left as usize - 1).copied().flatten()
}

/// The same on every other way into the kernel from an old program's thread,
/// its event set; whether there was one.
fn take_wake_left() -> bool {
    if !OLD_PROGRAMS || RUN.with(|r| r.leaves == 0) {
        return false;
    }
    let m = rt::Masked::now();
    let left = RUN.with_masked(&m, |r| wake_left(r));
    if let Some(e) = left {
        SCHED.with_masked(&m, |s| {
            let _ = s.set_event(e);
        });
    }
    m.done();
    left.is_some()
}

/// The thread at `place` may leave a wake for the one at `whom` from here
/// on: it woke it and then waited, with nothing between.
#[inline(never)]
#[optimize(size)]
fn may_leave(place: usize, whom: u8) {
    let threads = RUN.with(|r| (r.threads[place], r.threads[usize::from(whom)]));
    let (Some(me), Some(it)) = threads else {
        return;
    };
    // (one more urgent runs at once: that wake is a call's)
    let fair = SCHED.with(|s| {
        let fair = s.priority(it) >= s.priority(me);
        if fair {
            s.set_leaves(me, true);
        }
        fair
    });
    if fair {
        RUN.with(|r| r.leaves |= 1 << place);
        let at = wakes_word(rp_hal_user::WAKES_MAY + place);
        user::user_write(at, user::user_read(at) | 1 << whom);
    }
}

/// No thread in `places` (a bit each) may leave one any more, until it has
/// shown again that it waits next.
#[inline(never)]
#[optimize(size)]
fn no_more_leaving(places: u8) {
    let (which, threads) = RUN.with(|r| {
        let which = r.leaves & places;
        r.leaves &= !places;
        (which, r.threads)
    });
    for k in (0..PLACES).filter(|&k| which & 1 << k != 0) {
        user::user_write(wakes_word(rp_hal_user::WAKES_MAY + k), 0);
        if let Some(t) = threads[k] {
            SCHED.with(|s| s.set_leaves(t, false));
        }
    }
}

/// An old program's thread waits ([`THREAD_PARK`]) or wakes another
/// ([`THREAD_WAKE`]): the two calls every event, mutex and semaphore of its
/// is made of, ahead of everything else a system call may be. Whether it was
/// one; any it can't serve goes the long way, which says why.
///
/// Rule 0. Windows Mobile's own switch takes 5.3 us on this X51v and ours
/// took 13.9: 2,900 instructions, the same three tables locked 22 times over
/// and the address space made active again for a thread of the same program
/// (2026-12-31, counted in the emulator). Here interrupts are off once from
/// the call to the switch, each table is taken once, and the time comes from
/// the cycle counter (a read of the timer is 846 ns).
#[inline(never)]
fn program_turn(f: &mut Frame) -> bool {
    let (op, a) = (f.arg(0), f.arg(1));
    if f.number() != SYS_PROGRAM || !(op == THREAD_WAKE || op == THREAD_PARK) {
        return false;
    }
    // (masked still at the end: the way back to the program masks first)
    let m = &rt::Masked::from_open();
    rt::lap(0);
    // (a pair to be remembered: this thread woke that one and now waits)
    let mut pair = None;
    let mut left = None;
    let park = RUN.with_masked(m, |r| {
        if r.slot == 0 || r.fault_code == 0 {
            return None;
        }
        // (one of the program's own, whichever: its slot says so)
        if op == THREAD_WAKE && u32::from(r.slots[r.current.index()]) != r.slot {
            return None;
        }
        left = wake_left(r);
        if op == THREAD_PARK {
            let me = game_thread_place(r)?;
            r.alive = true;
            if let Some((t, whom)) = r.woke.take()
                && t == r.current
            {
                pair = Some((me, whom));
            }
            r.parks[me]
        } else {
            r.alive = true;
            r.woke = (a < PLACES as u32).then_some((r.current, a as u8));
            r.parks.get(a as usize).copied().flatten()
        }
    });
    if let Some((me, whom)) = pair {
        may_leave(me, whom);
    }
    let Some(e) = park.filter(|_| op == THREAD_WAKE || a > 0 && a <= 3_250_000) else {
        if let Some(l) = left {
            SCHED.with_masked(m, |s| {
                let _ = s.set_event(l);
            });
        }
        rt::irq_enable();
        return false;
    };
    let napping = op == THREAD_PARK && NAP.with_masked(m, |n| n.1 && n.0.is_some());
    if napping {
        if let Some(l) = left {
            SCHED.with_masked(m, |s| {
                let _ = s.set_event(l);
            });
        }
        // (the shell woken first: `ShellEvent::wait`)
        let woken = ShellEvent(e).wait(Some(rt::switch_ticks().wrapping_add(a)));
        f.set_result(u32::from(woken));
        return true;
    }
    rt::lap(1);
    let now = rt::switch_ticks_masked(m);
    rt::lap(2);
    // `Err`: nothing to switch for, and the answer.
    let mut there = false;
    let turn = SCHED.with_masked(m, |s| {
        let mut woke = left.is_some_and(|l| s.set_event(l).is_ok_and(|n| n > 0));
        if op == THREAD_PARK {
            match s.wait(e, Some(now.wrapping_add(a))) {
                Ok(None) => return Ok((s.schedule(now), s.next_deadline())),
                Ok(Some(_)) => there = true,
                Err(_) => return Err(0),
            }
        } else {
            woke |= s.set_event(e).is_ok_and(|n| n > 0);
        }
        if !woke {
            return Err(u32::from(there));
        }
        if s.keeps(now) {
            return Ok((None, s.next_deadline()));
        }
        Ok((s.schedule(now), s.next_deadline()))
    });
    rt::lap(if op == THREAD_PARK { 3 } else { 4 });
    let (next, deadline) = match turn {
        Ok(t) => t,
        Err(answer) => {
            f.set_result(answer);
            return true;
        }
    };
    if let Some(at) = deadline {
        rt::set_alarm_masked(m, at, now);
    }
    rt::lap(5);
    if let Some(next) = next {
        run_next_masked(m, next);
    }
    rt::lap(8);
    let signalled = there
        || op == THREAD_PARK
            && SCHED.with_masked(m, |s| {
                s.running()
                    .is_some_and(|t| s.wait_result(t) == rp_kernel_sched::WaitResult::Signalled)
            });
    f.set_result(u32::from(signalled));
    rt::lap(9);
    true
}

fn on_syscall(f: &mut Frame) {
    if OLD_PROGRAMS && program_turn(f) {
        return;
    }
    if super::app::on_syscall(f) {
        return;
    }
    if take_wake_left() {
        reschedule_masked();
    }
    RUN.with(|r| r.alive = true);
    match f.number() {
        SYS_EXIT if is_game() => end_game([f.arg(0), 0, 0, 0]),
        SYS_REPORT if is_game() => end_game([f.r[0], f.r[1], f.r[2], f.r[3]]),
        SYS_CACHE => f.set_result(game_cache(f.arg(0), f.arg(1), f.arg(2))),
        SYS_DMA => f.set_result(game_dma(f.arg(0), f.arg(1), f.arg(2))),
        SYS_SLEEP => f.set_result(sleep_call(f.arg(0), f.arg(1))),
        SYS_ICACHE => f.set_result(game_icache(f.arg(0), f.arg(1), f.arg(2))),
        SYS_THREAD => {
            f.set_result(game_thread(f.arg(0), f.arg(1)));
            reschedule();
        }
        SYS_CLOCK => f.set_result(game_clock(f.arg(0))),
        SYS_LARGE_CACHE => f.set_result(game_large_cache(f.arg(0))),
        SYS_PROFILE => f.set_result(game_profile(f.arg(0), f.arg(1), f.arg(2), f.arg(3))),
        SYS_LOG => f.set_result(game_log(f.arg(0), f.arg(1))),
        SYS_SAVED if is_game() => {
            RUN.with(|r| r.saved = f.arg(0) == 1);
            f.set_result(0);
        }
        SYS_PROGRAM if OLD_PROGRAMS && matches!(f.arg(0), VIEW_PUT | VIEW_TAKE) => {
            f.set_result(program_view(f.arg(0), f.arg(1), f.arg(2)));
        }
        SYS_PROGRAM if OLD_PROGRAMS && f.arg(0) == PICTURE_HELD => {
            RUN.with(|r| r.held = f.arg(1) as u8);
            f.set_result(0);
        }
        SYS_PROGRAM if OLD_PROGRAMS && f.arg(0) & 0xFF >= FILE_LIST => {
            f.set_result(program_files(f.arg(0), f.arg(1), f.arg(2), f.arg(3)));
        }
        SYS_PROGRAM if OLD_PROGRAMS && f.arg(0) >= THREAD_START => {
            f.set_result(program_thread(f.arg(0), f.arg(1), f.arg(2)));
        }
        SYS_PROGRAM if OLD_PROGRAMS && f.arg(0) >= PROGRAM_FAULTS => game_fault(f),
        SYS_PROGRAM => f.set_result(game_program(f.arg(0), f.arg(1), f.arg(2))),
        SYS_HANDED => f.set_result(game_handed(f.arg(0), f.arg(1), f.arg(2))),
        SYS_DMA_CHAIN => f.set_result(game_dma_chain(f.arg(0), f.arg(1), f.arg(2))),
        SYS_DMA_CTL => f.set_result(game_dma_ctl(f.arg(0), f.arg(1), f.arg(2), f.arg(3))),
        _ => f.set_result(ERR | 0xFF),
    }
}

/// Page faults in the game: demand paging first (its slot's pages, its
/// large region's megabytes left to pages); anything else ends it.
fn on_user_fault(f: &mut Frame, kind: rt::Fault, addr: u32, fsr: u32) {
    let _ = take_wake_left();
    super::app::end_app_call(f, kind, addr);
    let prefetch = matches!(kind, rt::Fault::PrefetchAbort);
    // (an instruction the processor doesn't know touched nothing: the fault
    // registers tell of an earlier abort)
    let undefined = kind == rt::Fault::Undefined;
    let resolved = !undefined
        && access_for(arm::classify(fsr), prefetch)
            .is_some_and(|access| with_vm(|vm, r| resolve(vm, r, addr, access)));
    if resolved {
        return;
    }
    if is_game() {
        let refused = !undefined
            && !prefetch
            && arm::classify(fsr) == rp_kernel_mm::arm::FaultKind::Permission;
        if OLD_PROGRAMS && hand_fault(f, addr, undefined, refused) {
            return;
        }
        end_outcome(Outcome::Fault { addr, pc: f.pc });
    }
    // A fault in the kernel's own code under a game thread: the crash path
    // (its log names the address).
    panic!("kernel fault at {addr:#010x} (pc {:#010x})", f.pc)
}

/// The kernel's touches of the game's memory in a call (a chain read).
fn on_abort(a: rt::Abort) -> bool {
    // O5 P6: a thread's first touch of a driver host in its unit of work:
    // the host opened for it (P6a: any thread, recorded)
    if a.data
        && arm::classify(a.fsr) == arm::FaultKind::Domain
        && rp_hal_pxa27x::hosts::fault(a.fsr, a.pc, a.addr)
    {
        return true;
    }
    // Inside the VM (a chain read under `with_vm`): not resolvable here,
    // so the touch fails and the call refuses.
    if VM_HELD.with(|h| *h) {
        return false;
    }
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
    // An old program's stacks lie one under another: the last page of each
    // is nobody's (ADR-0010 rule 9), so one that runs over faults instead
    // of writing into the next.
    if OLD_PROGRAMS
        && r.fault_code != 0
        && rp_hal_user::program_stack_guard(mva % layout::SLOT_SIZE)
    {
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

/// What the game reaches for its DMA and cache calls: its own memory, and
/// for DMA the device sides of its grants.
struct GameView<'v, 'a> {
    vm: &'v mut KernelVm<'a>,
    slot: u32,
    /// Its grants (bit `Device as u32`).
    granted: u16,
}

impl GameView<'_, '_> {
    /// The granted DMA-side window holding physical `pa`, and the bytes
    /// from it on.
    fn window(&self, pa: u32, write: bool) -> Option<(grants::Grant, u32)> {
        grants::ALL
            .iter()
            .filter(|d| self.granted & 1 << **d as u32 != 0)
            .map(|d| d.grant())
            .find(|g| g.dma_side && (g.write || !write) && pa >= g.phys && pa - g.phys < g.len)
            .map(|g| (g, g.len - (pa - g.phys)))
    }
}

fn user_may(a: rp_kernel_mm::arm::Attrs, write: bool) -> bool {
    let allowed = match a.ap {
        Ap::UserWrite => true,
        Ap::UserRead => !write,
        _ => false,
    };
    allowed && a.cache != Cache::Device
}

impl GameMemory for GameView<'_, '_> {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        let (pa, a) = self
            .vm
            .tables
            .translate(self.vm.mem, game_mva(va, self.slot)?)?;
        user_may(a, write).then_some(pa)
    }
    /// A device side by its physical address, as the hardware names it
    /// (`SYS_DMA_CHAIN`): inside a granted DMA-side window.
    fn device(&mut self, pa: u32) -> Option<(u32, u32)> {
        self.window(pa, false).map(|(_, room)| (pa, room))
    }
    /// The game's memory a megabyte at a time where it is sections (the
    /// bulk check's few questions); a side that moves through the 2700G's
    /// memory (a texture's copy in) by its physical address.
    fn span(&mut self, va: u32, write: bool) -> Option<(u32, u32)> {
        if let Some(mva) = game_mva(va, self.slot)
            && let Some((pa, a, run)) = self.vm.tables.translate_run(self.vm.mem, mva)
        {
            return user_may(a, write).then_some((pa, run));
        }
        self.window(va, write)
            .filter(|(g, _)| g.sections())
            .map(|(_, room)| (va, room))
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
    if !with_vm(|vm, _| {
        gdma::check_range(
            &mut GameView {
                vm,
                slot,
                granted: 0,
            },
            op,
            va,
            len,
        )
    }) {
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
    let (armed, granted) = RUN.with(|r| (r.armed & 1 << dma_map::SD != 0, r.granted));
    let started = CHANNELS.with(|c| -> Result<u32, u32> {
        let dma = c[dma_map::SD as usize].as_mut().ok_or(ERR_BUSY)?;
        if armed {
            if dma.registers()[0] & 1 << 3 == 0 {
                return Err(ERR_BUSY);
            }
            dma.abort();
        }
        CHAIN.with(|out| {
            let out = &mut out.0;
            let base = out.as_ptr() as usize as u32;
            let k = with_vm(|vm, _| {
                gdma::translate(&mut GameView { vm, slot, granted }, &descs[..n], out, base)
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
            RUN.with(|r| r.armed |= 1 << dma_map::SD);
            k
        }
        Err(e) => {
            if armed {
                RUN.with(|r| r.armed &= !(1 << dma_map::SD));
            }
            e
        }
    }
}

/// The game's `va..va + len` made present for the kernel to read: a page
/// not yet in resolved as its fault would be (never by a read: a granted
/// device page read can have an effect, a FIFO's pop), and each page then
/// the game's own readable memory, never a device window. The kernel's
/// reads after it (`rt::try_read`) find every page in.
fn present(va: u32, len: u32) -> bool {
    let Some(end) = va.checked_add(len) else {
        return false;
    };
    with_vm(|vm, r| {
        let mut page = va & !0xFFF;
        while page < end {
            let at = page.max(va);
            let Some(mva) = game_mva(at, r.slot) else {
                return false;
            };
            if vm.tables.translate(vm.mem, mva).is_none()
                && !resolve(vm, r, at, rp_kernel_mm::space::Access::Read)
            {
                return false;
            }
            let mine = vm
                .tables
                .translate(vm.mem, mva)
                .is_some_and(|(_, a)| user_may(a, false));
            if !mine {
                return false;
            }
            page += 4096;
        }
        true
    })
}

/// `SYS_HANDED`: the OS's record a word at a time (registers only: the
/// kernel never writes the game's memory for it).
fn game_handed(op: u32, k: u32, word: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    HANDED.with(|h| {
        let at = k as usize;
        match op {
            HANDED_WORDS => h.1 as u32,
            HANDED_READ if at < h.1 => h.0[at],
            HANDED_WRITE if at < h.1 => {
                h.0[at] = word;
                0
            }
            _ => ERR_BAD_CALL,
        }
    })
}

/// `SYS_LOG`: a line of the game's own memory onto the run log (RAM only:
/// the card log is the shell's, written after the game from the run log,
/// so the kernel never drives the card the game holds).
#[inline(never)]
fn game_log(va: u32, len: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    if len > LOG_MOST {
        return ERR_BAD_CALL;
    }
    if len == 0 {
        return 0;
    }
    // Its own memory, present, never a device window.
    if !present(va, len) {
        return ERR_NOT_YOURS;
    }
    let slot = RUN.with(|r| r.slot);
    let mut line = [0u8; LOG_MOST as usize];
    let mut k = 0;
    while k < len {
        let Some(mva) = game_mva(va + k, slot) else {
            return ERR_NOT_YOURS;
        };
        let Some(w) = rt::try_read((mva & !3) as usize) else {
            return ERR_NOT_YOURS;
        };
        let off = mva & 3;
        let n = (4 - off).min(len - k);
        for j in 0..n {
            line[(k + j) as usize] = (w >> (8 * (off + j))) as u8;
        }
        k += n;
    }
    devices::log_append(&line[..len as usize]);
    0
}

const _: () = assert!(PROGRAM_VA == layout::PROCESS_IMAGE_BASE);
const _: () = assert!(VIEWS >= layout::SHARED_BASE && VIEWS_END <= layout::SHARED_END);

/// A program's registers while its own code serves its fault: `r0`-`r12`,
/// `sp`, `lr`, `pc`, its CPSR, the address it touched, and whether it was
/// an instruction the processor doesn't know.
#[derive(Clone, Copy)]
struct Faulted {
    r: [u32; 16],
    cpsr: u32,
    addr: u32,
    undefined: bool,
    refused: bool,
}

/// The running game thread's place among its threads.
fn game_thread_place(r: &Run) -> Option<usize> {
    r.threads.iter().position(|&t| t == Some(r.current))
}

/// A user CPSR: the flags and the Thumb bit of `v`, user mode, interrupts on.
const fn user_cpsr(v: u32) -> u32 {
    v & 0xF800_0020 | 0x10
}

/// `SYS_PROGRAM`'s calls about threads (ADR-0043 rule 9), for a process that
/// asked for its faults: an old program's personality, no other game's.
#[inline(never)]
#[optimize(size)]
fn program_thread(op: u32, a: u32, b: u32) -> u32 {
    if !is_game() || RUN.with(|r| r.fault_code == 0) {
        return ERR_NOT_YOURS;
    }
    match op {
        THREAD_START => program_thread_start(a, b).unwrap_or(ERR_BAD_CALL),
        THREAD_END => {
            let me = RUN.with(|r| {
                let k = game_thread_place(r)?;
                if r.threads.iter().flatten().count() < 2 {
                    return None;
                }
                r.threads[k] = None;
                r.faulted[k] = None;
                r.slots[r.current.index()] = 0;
                Some(r.current)
            });
            let Some(me) = me else {
                return ERR_BAD_CALL;
            };
            iwmmxt::release(me.index());
            let _ = SCHED.with(|s| s.exit(me));
            reschedule();
            unreachable!("an ended thread never runs again")
        }
        THREAD_PARK if a > 0 && a <= 3_250_000 => {
            let park = RUN.with(|r| r.parks[game_thread_place(r)?]);
            match park {
                Some(e) => u32::from(ShellEvent(e).wait(Some(rt::ticks().wrapping_add(a)))),
                // (no thread but the first was ever started)
                None => {
                    nap(a);
                    0
                }
            }
        }
        THREAD_WAKE => {
            let park = RUN.with(|r| r.parks.get(a as usize).copied().flatten());
            let Some(e) = park else {
                return ERR_BAD_CALL;
            };
            if SCHED.with(|s| s.set_event(e)).is_ok_and(|woke| woke > 0) {
                reschedule();
            }
            0
        }
        THREAD_URGENCY if b < 8 => {
            let t = RUN.with(|r| r.threads.get(a as usize).copied().flatten());
            let Some(t) = t else {
                return ERR_BAD_CALL;
            };
            if SCHED
                .with(|s| s.set_priority(t, GAME_PRIORITY - 3 + b as u8))
                .is_err()
            {
                return ERR_BAD_CALL;
            }
            // (who is no more urgent than whom may have changed)
            no_more_leaving(!0);
            reschedule();
            0
        }
        _ => ERR_BAD_CALL,
    }
}

// The watcher outranks the most urgent of them.
const _: () = assert!(SHELL_PRIORITY < GAME_PRIORITY - 3);

/// A thread more for an old program: its place.
fn program_thread_start(entry: u32, arg: u32) -> Option<u32> {
    if !layout::game_entry(entry) {
        return None;
    }
    // The stacks of those that ended, theirs no longer (none of them runs
    // again), before a new thread can take one's number.
    RUN.with(|r| {
        for k in 0..PLACES {
            if r.threads[k].is_none()
                && let Some(t) = r.ran[k].take()
                && let Some(stack) = thread::reclaim(t.index())
                && let Some(room) = r.stacks.iter_mut().find(|s| s.is_none())
            {
                *room = Some(stack);
            }
        }
    });
    for e in 0..PLACES {
        if RUN.with(|r| r.parks[e].is_none()) {
            let made = SCHED.with(|s| s.create_event(false, false).ok())?;
            RUN.with(|r| r.parks[e] = Some(made));
        }
    }
    // (the first thread's place stays its own)
    let k = RUN.with(|r| (1..PLACES).find(|&k| r.threads[k].is_none()))?;
    let kept = RUN.with(|r| r.stacks.iter_mut().find_map(Option::take));
    let stack = match kept {
        Some(s) => s,
        None => borrow_stack()?,
    };
    let slot = RUN.with(|r| r.slot) as u8;
    let Some(t) = SCHED.with(|s| s.create(slot, GAME_PRIORITY).ok()) else {
        RUN.with(|r| {
            if let Some(room) = r.stacks.iter_mut().find(|s| s.is_none()) {
                *room = Some(stack);
            }
        });
        return None;
    };
    // (its place was another's, who may have left wakes or been left them)
    no_more_leaving(!0);
    RUN.with(|r| {
        r.woke = None;
        r.slots[t.index()] = slot;
        r.threads[k] = Some(t);
        r.ran[k] = Some(t);
        r.args[k] = arg;
        if let Some(e) = r.parks[k] {
            // (a wake meant for the one before it)
            let _ = SCHED.with(|s| s.reset_event(e));
        }
    });
    thread::prepare(t.index(), stack, game_thread_start, entry as usize);
    Some(k as u32)
}

/// A page of the program's own memory as a kernel stack.
fn borrow_stack() -> Option<&'static mut [u32]> {
    let page = FRAMES.with(|f| FrameAlloc::alloc(f, 0))?;
    let lent = KERNEL.with(|k| k.ram.as_mut().and_then(|ram| ram.lend_stack(page)));
    if lent.is_none() {
        FRAMES.with(|f| FrameAlloc::free(f, page));
    }
    lent
}

/// A fault the paging can't settle, given to the program's own code if it
/// asked for them (ADR-0043 rule 6) and this thread isn't serving one: `f`
/// then goes there. Whether it does.
fn hand_fault(f: &mut Frame, addr: u32, undefined: bool, refused: bool) -> bool {
    // (a fault in the kernel's own code is never the program's)
    if !f.from_user() {
        return false;
    }
    RUN.with(|r| {
        let Some(k) = game_thread_place(r) else {
            return false;
        };
        if r.fault_code == 0 || r.faulted[k].is_some() {
            return false;
        }
        // The address as the program knows it: the processor names a data
        // abort's with the slot in it.
        let addr = if layout::slot_of(addr) == Some(r.slot) {
            addr % layout::SLOT_SIZE
        } else {
            addr
        };
        let mut all = [0; 16];
        all[..13].copy_from_slice(&f.r);
        (all[13], all[14], all[15]) = (f.sp, f.lr, f.pc);
        r.faulted[k] = Some(Faulted {
            r: all,
            cpsr: f.cpsr,
            addr,
            undefined,
            refused,
        });
        f.r[..4].copy_from_slice(&[all[15], all[0], all[1], addr]);
        f.sp &= !7;
        f.lr = 0;
        f.pc = r.fault_code & !1;
        f.cpsr = user_cpsr((r.fault_code & 1) << 5);
        true
    })
}

/// `SYS_PROGRAM`'s calls about faults. All of it is registers: nothing is
/// written into the program's memory, and what comes back is only ever
/// user mode's.
#[inline(never)]
fn game_fault(f: &mut Frame) {
    if !is_game() {
        f.set_result(ERR_NOT_YOURS);
        return;
    }
    let (op, k, v) = (f.arg(0), f.arg(1), f.arg(2));
    if op == PROGRAM_FAULTS {
        RUN.with(|r| r.fault_code = k);
        f.set_result(0);
        return;
    }
    let end = RUN.with(|r| {
        let place = game_thread_place(r)?;
        let Some(held) = r.faulted[place].as_mut() else {
            f.set_result(ERR_BAD_CALL);
            return None;
        };
        match (op, held.r.get_mut(k as usize)) {
            (FAULT_READ, Some(word)) => f.set_result(*word),
            (FAULT_READ, None) if k == FAULT_UNDEFINED => {
                f.set_result(u32::from(held.undefined));
            }
            (FAULT_READ, None) if k == FAULT_REFUSED => {
                f.set_result(u32::from(held.refused));
            }
            (FAULT_WRITE, Some(word)) => {
                *word = v;
                f.set_result(0);
            }
            (FAULT_RESUME, _) => {
                f.r.copy_from_slice(&held.r[..13]);
                (f.sp, f.lr, f.pc) = (held.r[13], held.r[14], held.r[15]);
                f.cpsr = user_cpsr(held.cpsr);
                r.faulted[place] = None;
            }
            (FAULT_END, _) => {
                return Some(Outcome::Fault {
                    addr: held.addr,
                    pc: held.r[15],
                });
            }
            _ => f.set_result(ERR_BAD_CALL),
        }
        None
    });
    if let Some(outcome) = end {
        end_outcome(outcome);
    }
}

/// `SYS_PROGRAM` (ADR-0043 rule 3): the game's own pages where a Windows
/// Mobile program sits, then their rights. Its own slot only; a region
/// there already (its image, a device window) refuses the pages. Pages both
/// written and run are ADR-0009 rule 4's legacy opt-in, for these alone:
/// ours keep code unwritable.
#[inline(never)]
fn game_program(op: u32, va: u32, len: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    if len == 0 || !len.is_multiple_of(4096) || len > GRANT_VA as u32 - PROGRAM_VA {
        return ERR_BAD_CALL;
    }
    with_vm(|vm, r| {
        let base = layout::slot_base(r.slot);
        if op == PROGRAM_PAGES {
            // (again: right behind the last, for a library it brought)
            if len > GRANT_VA as u32 - PROGRAM_VA - r.program {
                return ERR_BAD_CALL;
            }
            let pages = Region {
                start: base + PROGRAM_VA + r.program,
                len,
                prot: Prot::RW,
                backing: Backing::Zero,
            };
            if r.space.map(&mut vm.region_pages(), pages).is_err() {
                return ERR_BAD_CALL;
            }
            r.program += len;
            return 0;
        }
        let prot = match op {
            PROGRAM_CODE => Prot::RX,
            PROGRAM_CONST => Prot::R,
            PROGRAM_BOTH => Prot::RWX,
            _ => return ERR_BAD_CALL,
        };
        let inside = va
            .checked_sub(PROGRAM_VA)
            .and_then(|at| at.checked_add(len))
            .is_some_and(|end| end <= r.program);
        if !inside || !va.is_multiple_of(4096) {
            return ERR_NOT_YOURS;
        }
        if op == PROGRAM_BOTH {
            r.space.allow_write_exec();
        }
        match vm.protect(&mut r.space, base + va, len, prot) {
            Ok(()) => 0,
            Err(_) => ERR_BAD_CALL,
        }
    })
}

/// `SYS_PROGRAM`'s calls about views (ADR-0043 rule 8): a piece of the
/// program's own large region seen at a place in the views' window too, or
/// no more. The memory stays the region's: no frame is taken or freed here,
/// only the tables'. The XScale's cache goes by address, so a piece's lines
/// are written back and dropped where it was before it is anywhere else.
#[inline(never)]
#[optimize(size)]
fn program_view(op: u32, at: u32, piece: u32) -> u32 {
    if !is_game() || RUN.with(|r| r.fault_code == 0) {
        return ERR_NOT_YOURS;
    }
    let (at, write) = (at & !1, at & 1 != 0);
    if !at.is_multiple_of(VIEW_STEP) || !(VIEWS..VIEWS_END).contains(&at) {
        return ERR_BAD_CALL;
    }
    with_vm(|vm, r| {
        let there = vm.tables.translate(vm.mem, at).is_some();
        if op == VIEW_TAKE {
            if there {
                let (mem, frames) = (&mut *vm.mem, &mut *vm.frames);
                vm.tables
                    .unmap(mem, frames, vm.mmu, at, VIEW_STEP, |_, _| {});
            }
            return 0;
        }
        let inside = piece
            .checked_sub(layout::LARGE_SECTIONS)
            .and_then(|from| from.checked_add(VIEW_STEP))
            .is_some_and(|end| end <= r.large_len);
        if !inside || !piece.is_multiple_of(VIEW_STEP) {
            return ERR_NOT_YOURS;
        }
        let ap = if write { Ap::UserWrite } else { Ap::UserRead };
        let Some((first, attrs)) = vm.tables.translate(vm.mem, piece) else {
            return ERR_NOT_YOURS;
        };
        if there {
            // (the same piece only: the program can't make one place two)
            if vm.tables.translate(vm.mem, at).map(|t| t.0) != Some(first) {
                return ERR_BAD_CALL;
            }
            vm.tables.protect(vm.mem, vm.mmu, at, VIEW_STEP, ap);
            return 0;
        }
        cpu::clean_invalidate_range(piece, VIEW_STEP);
        let (attrs, domain) = (arm::Attrs { ap, ..attrs }, r.large.domain());
        r.views = true;
        // One entry of the processor's for all 64 KiB where the memory is in
        // one run, which a section's always is; else a page each.
        let run = vm.tables.translate_run(vm.mem, piece);
        if first.is_multiple_of(VIEW_STEP) && run.is_some_and(|(_, _, n)| n >= VIEW_STEP) {
            let done = vm
                .tables
                .map_large(vm.mem, vm.frames, at, first, domain, attrs);
            return done.map_or(ERR_BAD_CALL, |()| 0);
        }
        for off in (0..VIEW_STEP).step_by(4096) {
            let done = vm
                .tables
                .translate(vm.mem, piece + off)
                .is_some_and(|(phys, _)| {
                    vm.tables
                        .map_small(vm.mem, vm.frames, at + off, phys, domain, attrs)
                        .is_ok()
                });
            if !done {
                vm.tables
                    .unmap(vm.mem, vm.frames, vm.mmu, at, VIEW_STEP, |_, _| {});
                return ERR_BAD_CALL;
            }
        }
        0
    })
}

/// `SYS_DMA_CHAIN`: a frame's chain in the controller's own form, read
/// from the game's memory once, checked and split in one pass into the
/// kernel's block (`gdma::translate_bulk`), then started, paced by the
/// request line the channel may take ([`chain_allowed`]).
#[inline(never)]
fn game_dma_chain(r0: u32, chain: u32, count: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let ch = r0 & 0xFF;
    let request = match (r0 >> 8) & 0xFF {
        0 => None,
        r => Some((r - 1) as u8),
    };
    if !chain_allowed(ch, request) {
        return ERR_NOT_YOURS;
    }
    let n = count as usize;
    let Some(bytes) = count.checked_mul(16) else {
        return ERR_BAD_CALL;
    };
    if n == 0 || n > gdma::BULK_MOST || !chain.is_multiple_of(4) {
        return ERR_BAD_CALL;
    }
    let (slot, granted, has_block, armed) =
        RUN.with(|r| (r.slot, r.granted, r.bulk.is_some(), r.armed));
    let (true, Some((at, room))) = (has_block, bulk_part(ch)) else {
        return ERR_NOT_YOURS;
    };
    // The chain's pages present first, each one the game's memory.
    if !present(chain, bytes) {
        return ERR_NOT_YOURS;
    }
    CHANNELS.with(|c| {
        let Some(dma) = c[ch as usize].as_mut() else {
            return ERR_BUSY;
        };
        if armed & 1 << ch != 0 {
            // `DCSR`'s stop: a chain still running is the game's to wait
            // for (or abort).
            if dma.registers()[0] & 1 << 3 == 0 {
                return ERR_BUSY;
            }
            dma.abort();
            RUN.with(|r| r.armed &= !(1 << ch));
        }
        with_vm(|vm, r| {
            let Some((_, block)) = r.bulk.as_mut() else {
                return ERR_NOT_YOURS;
            };
            // The channel's part of the block (its channel stopped above).
            let out_phys = block.phys() + 16 * at as u32;
            let (descs, _) = block.words().as_chunks_mut::<4>();
            let out = &mut descs[at..at + room];
            let mut m = GameView { vm, slot, granted };
            // Each word read at the game's own address (the same cache
            // lines it wrote: VIVT), the pages present; a page gone since
            // fails the read (`VM_HELD`), never re-enters the VM.
            let mut read = |k: usize| {
                let at = chain + 16 * k as u32;
                let word =
                    |j: u32| game_mva(at + 4 * j, slot).and_then(|v| rt::try_read(v as usize));
                Some(Desc {
                    src: word(1)?,
                    dst: word(2)?,
                    cmd: word(3)?,
                })
            };
            let k = match gdma::translate_bulk(&mut m, n, &mut read, out, out_phys) {
                Ok(k) => k,
                Err(gdma::DmaError::NotYours(_) | gdma::DmaError::NoGrant(_)) => {
                    return ERR_NOT_YOURS;
                }
                Err(_) => return ERR_BAD_CALL,
            };
            if dma.arm_chain_paced(out[..k].as_flattened(), request) {
                r.armed |= 1 << ch;
                k as u32
            } else {
                ERR_BUSY
            }
        })
    })
}

/// `SYS_DMA_CTL`: stop a channel, or run the audio's ring in the kernel's
/// chain (the bare engine's `DmaRing`, on the game's ring at its physical
/// address: one contiguous run of its own memory, checked here).
#[inline(never)]
fn game_dma_ctl(r0: u32, a: u32, b: u32, c3: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let (op, ch) = (r0 & 0xFF, (r0 >> 8) & 0xFF);
    if ch as usize >= CHANNELS_N {
        return ERR_NOT_YOURS;
    }
    let ring_op = op != DMA_ABORT;
    if ring_op && ch != dma_map::AUDIO {
        return ERR_NOT_YOURS;
    }
    let (slot, granted, ring) = RUN.with(|r| (r.slot, r.granted, r.ring));
    match op {
        DMA_ABORT => CHANNELS.with(|c| {
            let Some(d) = c[ch as usize].as_mut() else {
                return ERR_NOT_YOURS;
            };
            d.abort();
            RUN.with(|r| r.armed &= !(1 << ch));
            0
        }),
        DMA_RING_START => {
            let request = ((r0 >> 16) & 0xFF) as u8;
            let width = match r0 >> 24 {
                1 => Width::Byte,
                2 => Width::Half,
                4 => Width::Word,
                _ => return ERR_BAD_CALL,
            };
            if request != I2S_TX_REQUEST || ring.is_some() || b == 0 {
                return ERR_BAD_CALL;
            }
            // The ring: one physically contiguous run of the game's
            // memory (its sections), read by the device; the FIFO inside
            // a granted DMA-side window.
            let found = with_vm(|vm, _| {
                let mut m = GameView { vm, slot, granted };
                let fifo = m.device(c3).filter(|&(_, room)| room >= 4)?;
                let (pa, mut run) = m.span(a, false)?;
                while run < b {
                    let (next, more) = m.span(a.checked_add(run)?, false)?;
                    if next != pa.wrapping_add(run) {
                        return None;
                    }
                    run = run.saturating_add(more);
                }
                Some((pa, fifo.0))
            });
            let Some((pa, fifo)) = found else {
                return ERR_NOT_YOURS;
            };
            let port = Port {
                request,
                addr: fifo,
                width,
            };
            CHANNELS.with(|c| {
                let Some(d) = c[ch as usize].as_mut() else {
                    return ERR_NOT_YOURS;
                };
                if !d.start_ring_at(port, pa, b) {
                    return ERR_BUSY;
                }
                RUN.with(|r| r.ring = Some(pa));
                d.piece() as u32
            })
        }
        DMA_RING_END_AT | DMA_RING_STOP | DMA_RING_STOPPED => CHANNELS.with(|c| {
            let Some(d) = c[ch as usize].as_mut().filter(|_| ring.is_some()) else {
                return ERR_BAD_CALL;
            };
            match op {
                DMA_RING_END_AT => match d.end_at(a as usize) {
                    RingEnd::Running => 0,
                    RingEnd::Restarted => 1,
                    RingEnd::Raced => 2,
                    RingEnd::Stopped => 3,
                    RingEnd::Failed => 4,
                },
                DMA_RING_STOP => {
                    DmaRing::stop(d);
                    RUN.with(|r| r.ring = None);
                    0
                }
                _ => u32::from(d.stopped()),
            }
        }),
        DMA_RING_BASE => ring.unwrap_or(ERR_BAD_CALL),
        _ => ERR_BAD_CALL,
    }
}

#[inline(never)]
fn sleep_call(ticks: u32, until: u32) -> u32 {
    if ticks == 0 || ticks > 3_250_000 {
        return ERR_BAD_CALL;
    }
    if until == SLEEP_GPU_LINE
        && is_game()
        && let Some(e) = GPU_EVENT.with(|e| *e)
    {
        return u32::from(ShellEvent(e).wait(Some(rt::ticks().wrapping_add(ticks))));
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
                gdma::check_range(
                    &mut GameView {
                        vm,
                        slot,
                        granted: 0,
                    },
                    CacheOp::Clean,
                    va,
                    len,
                )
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
#[optimize(size)]
fn game_thread(entry: u32, arg: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    if !layout::game_entry(entry) {
        return ERR_BAD_CALL;
    }
    // (the first two places: an old program starts its own another way)
    let free = RUN.with(|r| {
        r.threads[..GAME_THREADS as usize]
            .iter()
            .position(Option::is_none)
    });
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
        r.args[i] = arg;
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
#[optimize(size)]
fn game_large_cache(on: u32) -> u32 {
    if !is_game() {
        return ERR_NOT_YOURS;
    }
    let cache = match on {
        0 => Cache::WriteBack,
        1 => Cache::WriteAllocate,
        _ => return ERR_BAD_CALL,
    };
    // The whole region, sections and pages, and the pages a fault maps
    // later (a megabyte RAM had no free 1 MiB block for is paged).
    with_vm(|vm, r| {
        vm.set_cache(&mut r.large, layout::LARGE_SECTIONS, r.large_len, cache)
            .map_or(ERR_BAD_CALL, |_| r.large_len >> 20)
    })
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
            let Some(pa) = (GameView {
                vm: &mut *vm,
                slot,
                granted: 0,
            })
            .phys(to, true) else {
                return false;
            };
            cpu::clean_invalidate_range(to, part.len() as u32);
            let off = (pa & 0xFFF) as usize;
            if (BASE..BASE + OS_RAM_PAGES as u32 * 4096).contains(&pa) {
                vm.mem.with_page(pa & !0xFFF, |p| {
                    p[off..off + part.len()].copy_from_slice(part);
                });
            } else {
                // The image area's tail (the large region's first
                // megabytes): outside the frames, written through its
                // handout's slice (RAM at its own address, so the lines go
                // to RAM and are dropped: VIVT).
                let written = TAIL.with(|t| {
                    let w = t.as_deref_mut()?;
                    let base = w.as_ptr() as usize as u32;
                    let bytes = rp_hal_mem::words_as_bytes_mut(w);
                    let at = pa.checked_sub(base)? as usize;
                    bytes.get_mut(at..at + part.len())?.copy_from_slice(part);
                    Some(())
                });
                if written.is_none() {
                    return false;
                }
                cpu::clean_invalidate_range(pa, part.len() as u32);
            }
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
    // (nothing it had open is kept for its slot's next thread)
    rp_hal_pxa27x::hosts::close();
    RUN.with(|r| r.slots[me.index()] = 0);
    reschedule();
    unreachable!("an ended game thread never runs again")
}

/// Ends every game thread but `keep`, gives their kernel stacks back, and
/// wakes the shell. From the shell's own thread (Power held) `keep` is
/// `None`.
fn end_threads(keep: Option<Tid>) {
    let threads = RUN.with(|r| {
        // (its wakes page is never read again)
        (r.leaves, r.woke) = (0, None);
        core::mem::replace(&mut r.threads, [None; PLACES])
    });
    for t in threads.into_iter().flatten().filter(|&t| Some(t) != keep) {
        iwmmxt::release(t.index());
        let _ = SCHED.with(|s| s.exit(t));
        // (`with` masks interrupts)
        RUN.with(|r| {
            r.slots[t.index()] = 0;
            r.open[t.index()] = 0;
            rp_hal_pxa27x::hosts::gone(host_who(t));
        });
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
    // Every channel the game had stopped (its ring, its chains); the lent
    // ones halted and dropped before the shell, their owner, thaws.
    let (armed, ring) = RUN.with(|r| (core::mem::take(&mut r.armed), r.ring.take()));
    CHANNELS.with(|c| {
        for ch in [dma_map::SD, dma_map::AUDIO, dma_map::UDC, dma_map::BTUART] {
            // (K9: the SD card's channel is the shell's too now, for its
            // card's reads by DMA: lent like the rest, dropped each thaw)
            let lent = true;
            let Some(d) = c[ch as usize].as_mut() else {
                continue;
            };
            if ch == dma_map::AUDIO && ring.is_some() {
                DmaRing::stop(d);
            }
            if armed & 1 << ch != 0 || lent {
                d.abort();
            }
            if lent {
                c[ch as usize] = None;
            }
        }
    });
    block_back();
    // The board's state the game left (its CPLD writes) is the OS's
    // again: the game's lines to RAM first (its address isn't the
    // kernel's: VIVT).
    if RUN.with(|r| r.granted & 1 << Device::Cpld as u32 != 0) {
        cpu::clean_invalidate_all();
        let left = RUN.with(|r| {
            r.board.as_deref().map(|page| {
                let mut t = [0u32; devices::CPLD_TABLE_WORDS];
                t.copy_from_slice(&page[..devices::CPLD_TABLE_WORDS]);
                t
            })
        });
        if let Some(left) = left {
            // Still frozen: the token lends the table.
            KERNEL.with(|k| {
                if let Some(t) = k.ram.as_mut().and_then(|ram| ram.cpld_table()) {
                    *t = left;
                }
            });
            cpu::clean_invalidate_range(devices::CPLD_TABLE as u32, 64);
        }
    }
    if RUN.with(|r| core::mem::replace(&mut r.icache, 0)) != 0 {
        cpu::unlock_icache();
    }
    if let Some((found, msc1)) = RUN.with(|r| r.clock.take()) {
        let _ = clocks::restore(found);
        let (rdf, rdn, rrr) = gclock::cs3_of(msc1);
        let _ = diag::set_cs3_vlio(rdf, rdn, rrr);
    }
    if let Some(found) = RUN.with(|r| r.cken.take()) {
        rt::set_clock_enables(found);
    }
    if let Some(apd) = RUN.with(|r| r.apd.take()) {
        let _ = clocks::sdram_auto_power_down(apd);
    }
    with_vm(|vm, r| {
        if core::mem::take(&mut r.views) {
            // (before the memory behind them goes)
            vm.tables.unmap(
                vm.mem,
                vm.frames,
                vm.mmu,
                VIEWS,
                VIEWS_END - VIEWS,
                |_, _| {},
            );
        }
        let (len, tail) = (r.large_len, core::mem::take(&mut r.tail));
        // The image's pages there too, if it ran there (nothing else is).
        let _ = vm.unmap(&mut r.large, layout::LARGE_BASE, layout::LARGE_IMAGE_SPAN);
        if tail > 0 {
            let _ = vm.unmap(&mut r.large, layout::LARGE_SECTIONS, tail);
        }
        let _ = vm.unmap(&mut r.large, layout::LARGE_SECTIONS + tail, len - tail);
        for d in grants::ALL {
            let g = d.grant();
            if g.sections() && r.granted & 1 << d as u32 != 0 {
                let _ = vm.unmap(&mut r.large, g.va(), g.len);
            }
        }
        r.granted = 0;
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

/// The chain block back to the token and its frames to the allocator.
fn block_back() {
    if let Some((first, block)) = RUN.with(|r| r.bulk.take()) {
        KERNEL.with(|k| {
            if let Some(ram) = k.ram.as_mut() {
                ram.block_back(block);
            }
        });
        FRAMES.with(|f| FrameAlloc::free(f, first));
    }
}

/// The kernel stacks the game's threads ran on, back for the next game
/// (every one of them has ended: none is switched to again); the fewest
/// words any of them never wrote.
fn stacks_back() -> usize {
    let ran = RUN.with(|r| core::mem::replace(&mut r.ran, [None; PLACES]));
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
    if !OLD_PROGRAMS {
        return least;
    }
    // The borrowed ones their pages again; the kernel's own two in front.
    let all = RUN.with(|r| core::mem::replace(&mut r.stacks, [const { None }; PLACES]));
    for stack in all.into_iter().flatten() {
        let back = KERNEL.with(|k| match k.ram.as_mut() {
            Some(ram) => ram.stack_back(stack),
            None => Err(stack),
        });
        match back {
            Ok(page) => {
                // (no line of it left to land on what has the page next)
                cpu::clean_invalidate_range(BASE + page as u32 * 4096, 4096);
                FRAMES.with(|f| FrameAlloc::free(f, page));
            }
            Err(own) => RUN.with(|r| {
                if let Some(s) = r.stacks.iter_mut().find(|s| s.is_none()) {
                    *s = Some(own);
                }
            }),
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

/// The shell's pages lent back to the kernel (os-slim R3: free frames,
/// not the shell's): the freeze and the thaw pass them over.
fn lent_pages(k: &super::Kernel) -> [core::ops::Range<usize>; rp_hal_x51v::devices::LOANS] {
    let loans = k.ram.as_ref().map(rp_hal_x51v::devices::OsRam::loans);
    let loans = loans.unwrap_or([(0, 0); rp_hal_x51v::devices::LOANS]);
    loans.map(|(s, e)| s..e)
}
