//! The card log on the X51v (the plan is [`crate::cardlog`]): its state
//! and the stream in SDRAM, and the sector writes a program makes through
//! the SD controller and the CF socket the loader set up
//! ([`crate::cardwrite`]).
//!
//! Every program gets it with no code of its own: [`after_write`] runs in
//! [`crate::devices::log_write`]. The loader, which owns both cards, syncs
//! with its own drivers instead ([`sync_with`]).

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rp_hal_pxa27x::rt;

use crate::cardlog::{CF, Io, SD, SECTOR, State, due, gathers_on, sync};
use crate::cardwrite::{Sd, cf_poll, cf_send, sd_poll, sd_send};
use crate::devices::{self, LOADER_BASE, LOADER_SIZE};

/// The card log's state and its sector buffer: one page right after the
/// trace ring (boot/link.x), left by the loader for the program.
pub const CARDLOG_BASE: usize = 0xA851_1000;
/// Where the sector being written is built (a whole cache line apart from
/// the state, which has the page's first 0x200 bytes).
const SECTOR_AT: usize = CARDLOG_BASE + 0x200;
/// The stream past the run log: what a long run logs after the 64 KiB run
/// log is full still reaches the card. A ring (R563): it holds only what
/// the cards haven't taken yet (from the sector the next write starts
/// at), so a run fills its whole file (4 MiB, a few hours) instead of
/// stopping at the run log and this area together (256 KiB, 22 minutes of
/// the run os-0009, its end lost). What a long pause (the program holding
/// both cards) would push past the ring is dropped and counted, never
/// written over what the cards still need.
pub const CARDLOG_MORE: usize = 0xA852_0000;
/// Size of the ring: 128 KiB of [`CARDLOG_MORE`]'s 192 KiB reservation,
/// a power of two ([`crate::cardlog::ring_pieces`]); it holds only what
/// the cards haven't taken, seconds of logging at most between syncs.
pub const MORE_SIZE: usize = 128 * 1024;
const _: () = assert!(MORE_SIZE.is_power_of_two());
/// R615: the newest bytes the ring had no room for, kept in a ring of
/// their own in the reservation's spare 64 KiB (each overwriting the
/// oldest), so a run whose card log paused (the SD card taken by the
/// program and no CF card: every emulator render, and any X51v without
/// a CF card) keeps its start for the card and its end beside it, the
/// lines a crash or a hang needs, instead of losing the end. The loader
/// puts them after a note once the stream is on a card ([`spill_tail`]).
/// Rule 0: a ring log (Windows Mobile's, Linux's dmesg) keeps only the
/// newest and loses the start unsaid; a stalled reader loses the newest;
/// ours keeps both ends and says the gap in place.
pub const TAIL_AT: usize = CARDLOG_MORE + MORE_SIZE;
/// Size of the tail's ring (a power of two).
pub const TAIL_SIZE: usize = 32 * 1024;
const _: () = assert!(TAIL_SIZE.is_power_of_two() && MORE_SIZE + TAIL_SIZE <= 192 * 1024);

/// The state in SDRAM.
#[allow(clippy::mut_from_ref)]
fn state() -> &'static mut State {
    // SAFETY: CARDLOG_BASE's page is SDRAM reserved for the card log
    // (boot/link.x, docs/hw/memory-map.md), identity-mapped and word
    // aligned; single core, used from the main thread only (an interrupt
    // that logs finds `busy` set and leaves its text in the run log).
    unsafe { &mut *(CARDLOG_BASE as *mut State) }
}

#[allow(clippy::mut_from_ref)]
fn sector() -> &'static mut [u8; SECTOR] {
    // SAFETY: the page's second half, as in `state`; only `sync` uses it.
    unsafe { &mut *(SECTOR_AT as *mut [u8; SECTOR]) }
}

/// Whether the code running is the resident loader's (it owns the cards
/// and syncs with its own drivers; a program never does this).
fn in_loader() -> bool {
    let here = after_write as *const () as usize;
    (LOADER_BASE..LOADER_BASE + LOADER_SIZE).contains(&here)
}

/// The state, when a card log is on for this run.
#[must_use]
pub fn current() -> Option<&'static mut State> {
    let s = state();
    s.valid().then_some(s)
}

/// Starts a card log for the run about to start (the loader, after
/// reserving the files and before `devices::log_start`).
pub fn begin(s: State) {
    *state() = s;
    // SAFETY: as in `more_len`.
    unsafe {
        extra(0).write_volatile(0);
        extra(1).write_volatile(0);
        extra(2).write_volatile(0);
    }
}

/// No card log for the run about to start (the loader, when no file could
/// be reserved), or the previous one's ended.
pub fn end() {
    state().magic = 0;
}

/// The stream past the run log: bytes kept, bytes dropped. Apart from
/// [`State`], so that appending (a note, mid-sync) never touches what a
/// sync holds.
/// Past the sector buffer: the state grew past 0x100 with C82's record of
/// what the PC saw, and must never reach these words.
const EXTRA: usize = CARDLOG_BASE + 0x400;
const _: () = assert!(CARDLOG_BASE + core::mem::size_of::<State>() <= SECTOR_AT);
const _: () = assert!(SECTOR_AT + SECTOR <= EXTRA);

fn extra(i: usize) -> *mut u32 {
    (EXTRA + 4 * i) as *mut u32
}

fn more_len() -> usize {
    // SAFETY: a word of the card log's page (see `state`).
    unsafe { extra(0).read_volatile() as usize }
}

/// Bytes that fitted in neither the run log nor the stream past it.
#[must_use]
pub fn dropped() -> u32 {
    // SAFETY: as in `more_len`.
    unsafe { extra(1).read_volatile() }
}

/// Bytes that went into the tail's ring so far ([`TAIL_AT`]; the newest
/// [`TAIL_SIZE`] of them still there).
fn tail_len() -> usize {
    // SAFETY: as in `more_len`.
    unsafe { extra(2).read_volatile() as usize }
}

/// Stream bytes so far: the run log's text, then [`CARDLOG_MORE`]'s.
fn len() -> usize {
    devices::log_len() + more_len()
}

/// What didn't fit in the run log: kept in the ring past it for the
/// card ([`crate::cardlog::ring_room`]); what the ring has no room for is
/// counted as dropped.
pub(crate) fn more(data: &[u8]) {
    let Some(s) = current() else {
        return;
    };
    let at = more_len();
    let room =
        crate::cardlog::ring_room(devices::log_text().len(), s.synced as usize, at, MORE_SIZE);
    let n = data.len().min(room);
    for (off, from, k) in crate::cardlog::ring_pieces(at, n, MORE_SIZE) {
        // SAFETY: CARDLOG_MORE..+MORE_SIZE is SDRAM reserved for the card
        // log (boot/link.x); `off + k <= MORE_SIZE` and `from + k <= n <=
        // data.len()` (`ring_pieces`). Raw copies: no bounds checks and
        // their panics in every image (ADR-0005 rule 8).
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr().add(from),
                (CARDLOG_MORE + off) as *mut u8,
                k,
            );
        }
    }
    // What the ring had no room for: the newest of it into the tail's
    // ring (R615), only its last TAIL_SIZE bytes when it's longer.
    let rest = &data[n..];
    let skip = rest.len().saturating_sub(TAIL_SIZE);
    let t = tail_len() + skip;
    for (off, from, k) in crate::cardlog::ring_pieces(t, rest.len() - skip, TAIL_SIZE) {
        // SAFETY: TAIL_AT..+TAIL_SIZE is inside CARDLOG_MORE's 192 KiB
        // reservation (the assert above); `off + k <= TAIL_SIZE` and
        // `skip + from + k <= rest.len()` (`ring_pieces`, the length at
        // most TAIL_SIZE).
        unsafe {
            core::ptr::copy_nonoverlapping(
                rest.as_ptr().add(skip + from),
                (TAIL_AT + off) as *mut u8,
                k,
            );
        }
    }
    // SAFETY: the three words are the page's (see `state`).
    unsafe {
        extra(0).write_volatile((at + n) as u32);
        extra(1).write_volatile(dropped().saturating_add(rest.len() as u32));
        extra(2).write_volatile((t + rest.len() - skip) as u32);
    }
}

/// R615, the loader at a run's close, after the stream is on a card: the
/// tail's newest bytes (those past the dropped ones) put into the stream
/// after a note, so they reach the card and the PC; the bytes put (0
/// with nothing dropped, or no room yet: the ring holds what the cards
/// haven't taken, and the tail mustn't be written while it is read).
pub fn spill_tail() -> usize {
    let Some(s) = current() else { return 0 };
    let t = tail_len();
    if t == 0 || dropped() == 0 {
        return 0;
    }
    let kept = t.min(TAIL_SIZE);
    let room = crate::cardlog::ring_room(
        devices::log_text().len(),
        s.synced as usize,
        more_len(),
        MORE_SIZE,
    );
    if room < kept + NOTE.len() {
        return 0;
    }
    // SAFETY: as in `more_len`. Emptied first: nothing it holds is read
    // twice, and the room checked means nothing below lands in it.
    unsafe { extra(2).write_volatile(0) };
    devices::log_append(NOTE);
    let mut buf = [0u8; 256];
    let mut at = t - kept;
    while at < t {
        let k = (t - at).min(buf.len());
        for (off, to, n) in crate::cardlog::ring_pieces(at, k, TAIL_SIZE) {
            // SAFETY: inside the tail's ring (`off + n <= TAIL_SIZE`) and
            // the buffer (`to + n <= k <= 256`).
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (TAIL_AT + off) as *const u8,
                    buf.as_mut_ptr().add(to),
                    n,
                );
            }
        }
        devices::log_append(&buf[..k]);
        at += k;
    }
    kept
}

/// [`spill_tail`]'s note before the tail (its first line may start
/// mid-line: the ring keeps bytes, not lines).
const NOTE: &[u8] = b"\n[the log's newest bytes, kept past the dropped ones (from mid-line):]\n";

/// Stream bytes logged so far (the loader's checks).
#[must_use]
pub fn stream_len() -> usize {
    len()
}

/// Copies stream bytes `at..` into `out` (all below [`stream_len`]).
pub fn copy(at: usize, out: &mut [u8]) {
    let text = devices::log_text();
    let mut i = 0;
    if at < text.len() {
        let n = (text.len() - at).min(out.len());
        out[..n].copy_from_slice(&text[at..at + n]);
        i = n;
    }
    if i < out.len() {
        let from = at + i - text.len();
        for (off, to, k) in crate::cardlog::ring_pieces(from, out.len() - i, MORE_SIZE) {
            // SAFETY: stream bytes past the run log are in CARDLOG_MORE's
            // ring, still held there (callers copy only from the sector the
            // cards' next write starts at, below the stream's length);
            // `off + k <= MORE_SIZE`, `i + to + k <= out.len()`.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (CARDLOG_MORE + off) as *const u8,
                    out.as_mut_ptr().add(i + to),
                    k,
                );
            }
        }
    }
}

/// Whether lines wait in SDRAM for each other ([`gather`]).
static GATHERING: AtomicBool = AtomicBool::new(false);

/// The log's length at the line that last ended a gathering: that much goes to
/// the card whatever is asked since.
static OWED: AtomicU32 = AtomicU32::new(0);

/// Lines wait in SDRAM and go to the card together (`on`): each write of
/// the card raises the core's voltage for 2 s and more, and at rest the OS
/// says something every minute. Ends by itself at a line with `BAD` in it or
/// at [`crate::cardlog::GATHER`] waiting; then lines go as they come until it
/// is asked for again. [`flush`] writes at once all the same.
///
/// What waits is lost if the hardware watchdog resets the X51v (Windows
/// Mobile's start clears it), not in a crash that returns to the loader.
pub fn gather(on: bool) {
    GATHERING.store(on, Relaxed);
}

/// Whether the lines wait for a program that writes the log to its own card
/// ([`sync_owned`]) as well. The OS's worker didn't ask until 2026-12-30: every
/// line of a rest went to the card, and the voltage up with it.
#[must_use]
pub fn gathers() -> bool {
    current()
        .is_some_and(|s| crate::cardlog::all_wait(s, GATHERING.load(Relaxed), OWED.load(Relaxed)))
}

/// After [`crate::devices::log_write`] appended `text`: in a program, the
/// line goes to a card once it ends.
pub(crate) fn after_write(text: &[u8]) {
    if in_loader() {
        return;
    }
    let Some(s) = current() else { return };
    if GATHERING.load(Relaxed) {
        if gathers_on(s, text, len()) {
            return;
        }
        OWED.store(len() as u32, Relaxed);
        gather(false);
    }
    if due(s, text, len()) {
        // A program taking the SD controller waits for the card first;
        // what a busy card held back goes on at the next check-in.
        rt::on_mmc_take(sd_taken);
        rt::on_check_in(catch_up);
        sync(s, &mut Program::of(s), sector());
    }
}

/// At a check-in (`rt::check_in`, which programs call as they make
/// progress): lines a busy card held back go on now if it's free, so
/// they stay in RAM alone for at most a check-in's interval.
// One copy for every caller (ADR-0005 rule 8: size).
#[inline(never)]
pub fn catch_up() {
    if in_loader() || GATHERING.load(Relaxed) {
        return;
    }
    let Some(s) = current() else { return };
    if (s.synced as usize) < len() {
        sync(s, &mut Program::of(s), sector());
    }
}

/// The program takes `unit` for itself (its controller or socket): noted in
/// the state, so the loader has the PC re-read that card after the run
/// (reminder R22: a card the program never took keeps the PC's view).
pub fn taken(unit: usize) {
    if in_loader() {
        return;
    }
    if let Some(s) = current() {
        s.taken |= 1 << unit;
    }
}

/// From the program's start: taking the SD controller marks the SD card
/// taken ([`taken`]) and settles the card log first.
pub fn arm() {
    if !in_loader() {
        rt::on_mmc_take(sd_taken);
    }
}

/// The log so far summed into its own next line
/// ([`crate::cardlog::write_sums`]), as a run ends.
pub fn sums() {
    let _ = crate::cardlog::write_sums(devices::log_text(), &mut devices::RunLog);
    flush();
}

/// The SD controller's take hook: [`taken`], then [`settle`].
fn sd_taken() {
    taken(crate::cardlog::SD);
    settle_sd();
}

/// Waits for a sector the card log sent and the card is still
/// programming (quality audit C59): before a program drives a card
/// itself (`rt::take_mmc`, `devices::take_cf`) and before it returns to
/// the loader. The loader, whose own drivers wait after every write, has
/// nothing to do.
#[inline]
pub fn settle() {
    settle_units(1 << crate::cardlog::SD | 1 << crate::cardlog::CF);
}

/// [`settle`] for the units in the mask (bit per unit).
// One copy for every caller (ADR-0005 rule 8: size).
#[inline(never)]
fn settle_units(units: u32) {
    if in_loader() {
        return;
    }
    let Some(s) = current() else { return };
    if s.busy == 0 {
        crate::cardlog::settle_units(s, &mut Program::of(s), units);
    }
}

/// [`settle`] for the SD card alone: before a program reads or writes
/// the SD card. A sector the log sent to the CF card is another bus's and
/// is never waited for here (R562: that wait, on every pass of the
/// shell's loop, read the pen every 140 ms instead of every 7).
#[inline]
pub fn settle_sd() {
    settle_units(1 << crate::cardlog::SD);
}

/// [`settle`] for the CF card alone: before a program drives the socket.
#[inline]
pub fn settle_cf() {
    settle_units(1 << crate::cardlog::CF);
}

/// Everything logged so far onto the cards, programmed, before the
/// program goes on: a step that may hang the device (a clock past its
/// rating) calls it first, so the card log holds the line naming the step
/// (`rp-clocks` C2b run 1, 2026-10-30: a watchdog reset kept only the
/// first sector, the lines after it held back while the card programmed,
/// and the step that hung was lost). A few rounds at most: each writes
/// what was held back, then waits for the card.
// One copy for every caller (ADR-0005 rule 8: size).
#[inline(never)]
pub fn flush() {
    if in_loader() {
        return;
    }
    for _ in 0..4 {
        let Some(s) = current() else { return };
        if s.busy != 0 {
            return;
        }
        crate::cardlog::settle(s, &mut Program::of(s));
        if (s.synced as usize) >= len() {
            return;
        }
        sync(s, &mut Program::of(s), sector());
    }
    if let Some(s) = current() {
        crate::cardlog::settle(s, &mut Program::of(s));
    }
}

/// The card log held off the cards (`on`), or let go: Game Mode's kernel
/// holds it from the shell's freeze until the card is the shell's again,
/// because a game drives the card itself meanwhile (and the kernel writes
/// the swap file). A line logged while held stays in the run log and goes
/// out at the first write after (`busy` stops every sync, as it does for a
/// line an interrupt logs during one). Let go only if it was held here.
pub fn hold(on: bool) {
    if let Some(s) = current() {
        if on && s.busy == 0 {
            s.busy = HELD;
        } else if !on && s.busy == HELD {
            s.busy = 0;
        }
    }
}

/// [`hold`]'s mark in `State::busy` (a sync's own is 1).
const HELD: u32 = 2;

/// The SD card was started again (Game Mode's kernel, after a game that
/// held the card and may have given it another address): the card log
/// writes to it as it is now. Nothing when no card log is on.
pub fn sd_restarted(rca: u16, high_capacity: bool, wide: bool, blocks: u32) {
    if let Some(s) = current() {
        s.sd.rca = u32::from(rca);
        s.sd.flags = u32::from(high_capacity) | u32::from(wide) << 1;
        s.sd.blocks = blocks;
    }
}

/// The SD card was out of its slot and the same one is in again (the OS has
/// checked its file's place): the log goes on in it, what it refused while
/// it was out forgotten.
pub fn sd_back(rca: u16, high_capacity: bool, wide: bool, blocks: u32) {
    sd_restarted(rca, high_capacity, wide, blocks);
    if let Some(s) = current() {
        s.off &= !(0x101 << SD);
        s.noted &= !(0x100 << SD);
    }
}

/// The CompactFlash card has left its slot: nothing more of the log goes to
/// that unit this run. A card put in there answers at once, unlike an SD
/// card, and would take the log's sectors over its own files.
pub fn cf_gone() {
    if let Some(s) = current() {
        s.off |= 0x100 << CF;
        s.noted &= !(0x100 << CF);
    }
}

/// The loader's sync: `io`'s stream is the same, its cards its own.
pub fn sync_with(io: &mut dyn LoaderCards) {
    let Some(s) = current() else { return };
    sync(s, &mut Loader(io), sector());
}

/// Whether lines are logged that no card holds yet.
#[must_use]
pub fn behind() -> bool {
    current().is_some_and(|s| (s.synced as usize) < len())
}

/// Whether a quarter of the ring waits for a card: the log can't stand
/// aside for another reader any longer (it dropped 47 KB, today-0138).
#[must_use]
pub fn pressed() -> bool {
    waiting() > MORE_SIZE / 4
}

/// Bytes logged that no card holds yet.
#[must_use]
pub fn waiting() -> usize {
    current().map_or(0, |s| len().saturating_sub(s.synced as usize))
}

/// The sync of a program that owns the cards itself (the OS: its storage
/// worker in the loop's sleeps, R563): `units` (bit per unit) are its own
/// and written through `io`, at most `sectors` a call so the worker's
/// time stays bounded. A unit marked taken is usable again for this
/// writer (kit os-0032: the OS took both cards at its start, the log
/// "paused" for the loader to finish at the return, and the 128 KiB ring
/// dropped 563 KB of the session: Half-Life's end and the motion
/// verdict). Rule 0: Windows CE's CeLog and Android's logd keep one
/// writer that owns the storage; ours keeps the loader's file and lets
/// whoever owns the card write it, so no line waits for the run's end.
pub fn sync_owned(io: &mut dyn LoaderCards, units: u32, sectors: usize) {
    let Some(s) = current() else { return };
    if s.busy != 0 {
        return;
    }
    // taken (the low bits) cleared for this writer's units; a refused
    // write (0x100 << unit) stays given up on
    s.off &= !(units & 0x3);
    // the pause stays noted once: cleared, the shell's own next line
    // found the card taken and said it again (743 times in emu-happy's
    // run, 74 KB of a 256 KB file)
    let cap = (s.synced as usize / SECTOR + sectors) * SECTOR;
    sync(s, &mut Owned { io, units, cap }, sector());
}

struct Owned<'a> {
    io: &'a mut dyn LoaderCards,
    units: u32,
    cap: usize,
}

impl Io for Owned<'_> {
    fn logged(&self) -> usize {
        len().min(self.cap)
    }
    fn copy(&self, at: usize, out: &mut [u8]) {
        copy(at, out);
    }
    fn note(&mut self, text: &[u8]) {
        devices::log_append(text);
    }
    fn free(&mut self, unit: usize) -> bool {
        self.units & (1 << unit) != 0
    }
    fn write(&mut self, unit: usize, lba: u32, sector: &[u8; SECTOR]) -> bool {
        self.io.write(unit, lba, sector)
    }
    fn ticks(&self) -> u32 {
        rt::ticks()
    }
}

/// The loader, at its next start: drops the files that aren't the run's
/// any more ([`crate::cardlog::keep_after_reset`]); the units dropped.
pub fn keep_after_reset(read: &mut dyn FnMut(usize, u32, &mut [u8; SECTOR]) -> bool) -> u32 {
    let Some(s) = current() else { return 0 };
    crate::cardlog::keep_after_reset(s, &Stream, read)
}

/// The stream alone (no cards), for the checks above.
struct Stream;

impl Io for Stream {
    fn logged(&self) -> usize {
        len()
    }
    fn copy(&self, at: usize, out: &mut [u8]) {
        copy(at, out);
    }
    fn note(&mut self, _text: &[u8]) {}
    fn free(&mut self, _unit: usize) -> bool {
        false
    }
    fn write(&mut self, _unit: usize, _lba: u32, _sector: &[u8; SECTOR]) -> bool {
        false
    }
    fn ticks(&self) -> u32 {
        0
    }
}

/// The loader's cards, for [`sync_with`].
pub trait LoaderCards {
    /// Writes one sector to `unit` ([`SD`], [`CF`]); whether it took it.
    fn write(&mut self, unit: usize, lba: u32, sector: &[u8; SECTOR]) -> bool;
}

struct Loader<'a>(&'a mut dyn LoaderCards);

impl Io for Loader<'_> {
    fn logged(&self) -> usize {
        len()
    }
    fn copy(&self, at: usize, out: &mut [u8]) {
        copy(at, out);
    }
    fn note(&mut self, text: &[u8]) {
        devices::log_append(text);
    }
    fn free(&mut self, _unit: usize) -> bool {
        true
    }
    fn write(&mut self, unit: usize, lba: u32, sector: &[u8; SECTOR]) -> bool {
        self.0.write(unit, lba, sector)
    }
    fn ticks(&self) -> u32 {
        rt::ticks()
    }
}

/// A program's sector writes, through the controllers the loader set up:
/// the cards as the loader identified them.
struct Program {
    sd: Sd,
    cf_sectors: u32,
}

impl Program {
    /// The cards as `s` says the loader identified them.
    fn of(s: &State) -> Self {
        Self {
            sd: Sd {
                rca: s.sd.rca as u16,
                high_capacity: s.sd.flags & 1 != 0,
                wide: s.sd.flags & 2 != 0,
                blocks: s.sd.blocks,
            },
            cf_sectors: s.cf_sectors,
        }
    }
}

impl Io for Program {
    fn logged(&self) -> usize {
        len()
    }
    fn copy(&self, at: usize, out: &mut [u8]) {
        copy(at, out);
    }
    fn note(&mut self, text: &[u8]) {
        devices::log_append(text);
    }
    fn free(&mut self, unit: usize) -> bool {
        match unit {
            SD => rt::mmc_if_untaken().is_some(),
            _ => devices::cf_if_untaken().is_some(),
        }
    }
    fn write(&mut self, unit: usize, lba: u32, sector: &[u8; SECTOR]) -> bool {
        match unit {
            SD => {
                let Some(mut regs) = rt::mmc_if_untaken() else {
                    return false;
                };
                sd_send(&mut regs, self.sd, lba, sector)
            }
            CF => {
                let Some(mut common) = devices::cf_if_untaken() else {
                    return false;
                };
                cf_send(&mut common, self.cf_sectors, lba, sector)
            }
            _ => false,
        }
    }
    fn defers(&self) -> bool {
        true
    }
    fn poll(&mut self, unit: usize) -> Option<bool> {
        match unit {
            SD => rt::mmc_if_untaken().map_or(Some(false), |mut regs| sd_poll(&mut regs, self.sd)),
            CF => devices::cf_if_untaken().map_or(Some(false), |mut common| cf_poll(&mut common)),
            _ => Some(false),
        }
    }
    fn ticks(&self) -> u32 {
        rt::ticks()
    }
}
