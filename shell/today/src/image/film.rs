//! Videos' player in the OS (R1111, ADR-0042 rules 10 to 13,
//! docs/design/videos-rule0.md): the film engine's program held behind the
//! wall, the 2700G's decoder and video plane, the frames lent by the
//! graphics service, and the two threads that share them. What the loop
//! does is `rp_player::reel`, what the film's thread does
//! `rp_player::film`; here is only the machine under them.
//!
//! Rule 0: Windows Mobile's player ran its decoder in the player's own
//! thread and copied each picture to the screen between two messages, so a
//! menu held the film up. Ours shows a picture by three registers the
//! display takes from a list by itself, posted by a thread above the
//! loop's: the page over it may take as long as it likes.

use super::held::{Copies, Held};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_mbx_display::{
    self as disp, PixelFormat, Plane,
    layers::{Blend, Layer, Scale, Slot, VideoFormat, VideoPlane, reg as vreg},
    reglist,
};
use rp_drv_mved::{
    self as mv, Frame420, M24CLK, MVED,
    twin::Twin,
    unit::{Port, Unit},
};
use rp_hal_api::RegisterBus as _;
use rp_hal_pxa27x::dmaqueue::Queue;
use rp_hal_pxa27x::{cpu, hosts::Host, pmu};
use rp_hal_x51v::devices::MbxCopies;
use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared, app_copy_in};
use rp_player::{
    film::{Film, Lay, Show, lay, lay_filling},
    filmfile::FilmFile,
    films::{Films, ROOM},
    filmwords::{self, BAR, Word},
    reel::{self, Reel, Sees},
    slide::{Slide, TAKES},
};
use rp_video::{
    call::{self, Desk, Engine, Op, Reply, WINDOW, Why, mail},
    draw::Turn,
    play::Counts,
};

/// The emulator's check: its 2700G has no decoder, so the driver's twin
/// draws in the shell's memory and each picture is copied over. Never in a
/// shipped image.
const TWIN: bool = option_env!("RP_TODAY_FILM_TWIN").is_some();

/// R1113's look at a real film's start (`RP_TODAY_FILM_WATCH`, unattended
/// runs): the display's signature of the first refreshes with the plane on.
/// A held picture's are all alike unless one was mixed.
const WATCH: bool = option_env!("RP_TODAY_FILM_WATCH").is_some();

/// The signature of the refresh the scan is in, read past its line 3.
fn signature(regs: &mut rp_hal_pxa27x::Mmio) -> u32 {
    let t = rt::ticks();
    let wait = |regs: &mut rp_hal_pxa27x::Mmio, on: fn(u32) -> bool| {
        while !on(disp::scan_line(regs)) && rt::ticks().wrapping_sub(t) < 3 * REFRESH {}
    };
    wait(regs, |l| l >= 600);
    wait(regs, |l| (4..600).contains(&l));
    regs.read32(disp::sig::DSIG)
}

/// Its program's room.
pub(super) const ENGINE_ROOM: usize = rp_kernel_os::ROOMS - 4;

/// The engine's program: its card file (`FLMPRA.PAK`), its room, the stack
/// its calls run on; let go after a minute of no film.
static ENGINE: Held = Held::new(
    "films",
    (*b"FLMPR", ENGINE_ROOM, 24 * 1024),
    60_000,
    (call::opening(), mail::LEN),
);

/// A frame's bytes ([`reel::SIZES`]): six are 1.1 MB for 320 x 240 and 4.8
/// for PAL; kit 20 took 3.2 for every film, and with a few apps open there
/// was room for none. (The twin's memory is the emulator's alone, and has no
/// room for the last.)
const STEPS: &[usize] = if TWIN {
    reel::SIZES.split_at(reel::SIZES.len() - 1).0
} else {
    &reel::SIZES
};
/// The largest.
const EACH: usize = STEPS[STEPS.len() - 1];
const _: () = assert!(STEPS[0] >= 512 * 240 * 3 / 2 && reel::SIZES[4] >= 768 * 480 * 3 / 2);
const _: () = assert!(TWIN || EACH >= 768 * 720 * 3 / 2);
/// Frames asked for; fewer where the memory is short.
const FRAMES: usize = 6;
/// The full screen's bar as a plane of its own: the panel, and at its left
/// what it slides out by, clear.
const SLIDE: usize = 96;
const BAR_STRIDE: usize = (480 + SLIDE) * 2;
const BAR_BYTES: usize = BAR_STRIDE * 640;
/// What a film has whatever the pool holds: the bar's plane, a small frame
/// and the register lists.
const BAR_AT: rp_vram_map::Region = rp_vram_map::FILM[0];
const FRAME_AT: rp_vram_map::Region = rp_vram_map::FILM[1];
const LISTS_AT: rp_vram_map::Region = rp_vram_map::FILM[2];
const _: () = assert!(BAR_AT.size as usize == BAR_BYTES && FRAME_AT.size as usize == STEPS[0]);
/// The bar moves by whole ones of this: the plane's address goes in 16 bytes.
const STEP: usize = 8;
/// OS timer ticks in a refresh of the panel.
const REFRESH: u32 = 54_000;
/// A line of it (us, a little less), and what is left of a refresh when the
/// thread waits for the bar's lines and begins no picture.
const LINE: u32 = 25;
const NEAR: u32 = 2_500;

/// Less urgent than the sound (80), more than the loop (90): a picture is
/// on time whatever the loop is at.
const PRIORITY: u8 = 86;
const _: () = assert!(rp_kernel_os::shell_priority_ok(PRIORITY));
/// Its stack (words): a call into the engine and its requests.
pub(super) const STACK_WORDS: usize = 2048;
/// The pool's words for the film's state and buffers.
pub(super) const WORDS: usize = (WINDOW
    + size_of::<Films>()
    + size_of::<FilmFile>()
    + size_of::<Side>()
    + size_of::<Kept>()
    + if TWIN {
        FRAMES * EACH + size_of::<Twin<&'static mut [u8]>>()
    } else {
        0
    })
    / 4
    + SENDS
    + 64;

// ---- The machine ----

/// The 2700G as the decoder's driver and the display's lists need it.
struct Chip {
    regs: rp_hal_pxa27x::Mmio,
    vram: MbxCopies,
    twin: Option<&'static mut Twin<&'static mut [u8]>>,
    sends: Option<Sends>,
}

/// Pieces of a picture on their way at once: a band of a film across the
/// screen's 320 is five or so, made in 0.1 ms and sent in 0.3, then nothing
/// for 1 ms.
const PIECES: usize = 5;
/// A piece's words: its bytes, and from the other end its list of rows.
const PIECE: usize = call::OUT / 4;
/// The pool's words for [`Sends`], and what it takes to begin on a line.
const SENDS: usize = PIECES * PIECE + 8;

/// Pictures on their way to 2700G memory by a DMA channel.
///
/// The processor's own stores wait on the 2700G a word at a time (71 cycles
/// each, 8 % of a film on the X51v, 2026-12-31), and longer bursts don't help:
/// the 2700G sets the pace. So the channel waits instead, and goes from one
/// piece to the next by itself while the next band is drawn (with one piece
/// ahead of it the processor waited all the same: 1.4 s of 20).
struct Sends {
    dma: rp_hal_pxa27x::dma::Dma,
    queue: Queue<PIECES>,
    pieces: [&'static mut [u32]; PIECES],
    /// Where each goes: at, from a row to the next, a row, in all. One read
    /// from the program's own memory has no rows (0): its first run's place,
    /// its address there, 0, its bytes.
    out: [(usize, usize, usize, usize); PIECES],
    /// When the last was sent.
    since: u32,
    /// The channel failed with a picture of the program's: no more of them.
    off: bool,
}

/// Runs of bytes cut where the memory they lie in ends, and to what one
/// descriptor of the channel takes.
struct Cut<'a> {
    runs: &'a mut dyn Iterator<Item = (usize, usize, usize)>,
    /// What is left of the one in hand: from, to, bytes.
    hand: (usize, usize, usize),
}

impl Cut<'_> {
    /// The most of one descriptor, whole cache lines.
    const MOST: usize = 8160;
    /// The next bytes that lie before `end`.
    fn next(&mut self, end: usize) -> Option<(usize, usize, usize)> {
        if self.hand.2 == 0 {
            self.hand = self.runs.next()?;
        }
        let (from, to, len) = self.hand;
        let n = len.min(Self::MOST).min(end.checked_sub(from)?);
        self.hand = (from + n, to + n, len - n);
        (n > 0).then_some((from, to, n))
    }
}

/// Pieces sent, those the processor stored itself, the ticks waited for one
/// still on its way; and, in the unattended test, words read back wrong of
/// how many.
static SENT: rt::Global<[u32; 5]> = rt::Global::new([0; 5]);
/// The longest a piece may take (it takes 0.06 ms).
const PIECE_LONG: u32 = 20 * TICKS_MS;
/// Pieces read back, in the unattended test alone.
const LOOKED_AT: u32 = if ALONE { 400 } else { 0 };

impl Sends {
    /// In the first [`SENDS`] of `words`; what is left of them.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn new(words: &'static mut [u32]) -> (Option<Self>, &'static mut [u32]) {
        let Some((own, rest)) = words.split_at_mut_checked(SENDS) else {
            return (None, &mut []);
        };
        let skip = own.as_ptr().align_offset(32).min(8);
        let mut own = own[skip..].chunks_exact_mut(PIECE);
        let pieces = core::array::from_fn(|_| own.next().unwrap_or_default());
        let sends = rt::take_dma(rp_hal_pxa27x::dma_map::FILM).map(|dma| Self {
            dma,
            queue: Queue::new(),
            pieces,
            out: [(0, 0, 0, 0); PIECES],
            since: 0,
            off: false,
        });
        (sends, rest)
    }

    /// The pieces that are there are let go. The channel stopped, whatever
    /// is still on its way is stored here instead.
    fn reap(&mut self, vram: &mut MbxCopies) {
        loop {
            let k = self.queue.oldest();
            match self.queue.over(&mut self.dma) {
                None => return,
                Some(true) => self.there(vram, k),
                Some(false) => return self.by_hand(vram),
            }
        }
    }

    /// Every piece still on its way, stored by the processor: the channel
    /// failed, or took too long.
    #[cold]
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn by_hand(&mut self, vram: &mut MbxCopies) {
        use rp_hal_api::DmaEngine as _;
        self.dma.abort();
        while let Some(k) = self.queue.drop_oldest() {
            let (at, step, wide, len) = self.out[k];
            SENT.with(|s| s[1] += 1);
            if wide == 0 {
                // (its bytes are the program's: this picture stays as it
                // is, and the next ones go another way)
                self.off = true;
                continue;
            }
            let bytes = &rp_hal_mem::words_as_bytes(self.pieces[k])[..len];
            by_hand(vram, at, step, wide, bytes);
        }
    }

    /// `memory`'s bytes sent as `cut` says, to `at` on.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn take(
        &mut self,
        vram: &mut MbxCopies,
        at: usize,
        memory: &[(u32, u32)],
        cut: &mut Cut<'_>,
        lent: u32,
    ) -> bool {
        self.wait(vram, Queue::is_empty);
        let mut start = 0;
        for &(phys, len) in memory {
            let end = start + len as usize;
            let mut next = cut.next(end);
            while let Some(first) = next {
                self.wait(vram, |q| q.free().is_some());
                let Some(k) = self.queue.free().filter(|_| !self.off) else {
                    return false;
                };
                let mut fine = true;
                let mut left = Some(first);
                let mut runs = core::iter::from_fn(|| {
                    let (from, to, n) = left.take().or_else(|| cut.next(end))?;
                    let to = vram.bus(at + to, n);
                    fine &= to.is_some();
                    Some(((from - start) as u32, to?, n as u32))
                });
                let piece =
                    rp_hal_pxa27x::dma::Dma::runs_piece(&mut *self.pieces[k], phys, &mut runs);
                self.out[k] = (at + first.1, lent as usize + first.0, 0, first.2);
                if !piece.is_some_and(|p| fine && self.queue.push(&mut self.dma, p)) {
                    return false;
                }
                self.since = rt::ticks();
                next = cut.next(end);
            }
            start = end;
        }
        true
    }

    /// Whether all are there.
    fn sent(&mut self, vram: &mut MbxCopies) -> bool {
        self.reap(vram);
        if !self.queue.is_empty() && rt::ticks().wrapping_sub(self.since) > PIECE_LONG {
            self.by_hand(vram);
        }
        self.queue.is_empty()
    }

    /// Piece `k` is there.
    fn there(&self, vram: &MbxCopies, k: usize) {
        let look = SENT.with(|s| {
            s[0] += 1;
            s[0] <= LOOKED_AT
        });
        let (at, step, wide, len) = self.out[k];
        if look && wide == 0 {
            // (a line of it: the program waits, and has not touched it)
            let (mut want, mut is) = ([0; 32], [0; 32]);
            let at = at + (len / 2 & !31);
            if app_copy_in((step + (len / 2 & !31)) as u32, &mut want) {
                vram.read(at, &mut is);
                let wrong = want.chunks(4).zip(is.chunks(4)).filter(|(a, b)| a != b);
                SENT.with(|s| (s[3], s[4]) = (s[3] + wrong.count() as u32, s[4] + 8));
            }
        } else if look {
            let bytes = &rp_hal_mem::words_as_bytes(self.pieces[k])[..len];
            for (k, row) in bytes.chunks(wide).enumerate() {
                for (n, want) in row.chunks(4).enumerate() {
                    let mut is = [0; 4];
                    vram.read(at + k * step + 4 * n, &mut is);
                    let wrong = u32::from(is[..want.len()] != *want);
                    SENT.with(|s| (s[3], s[4]) = (s[3] + wrong, s[4] + 1));
                }
            }
        }
    }

    /// Until `fine`: a place is free, or all are there.
    fn wait(&mut self, vram: &mut MbxCopies, fine: impl Fn(&Queue<PIECES>) -> bool) {
        self.reap(vram);
        if fine(&self.queue) {
            return;
        }
        let from = rt::ticks();
        let (mut t, mut left) = (from, self.queue.len());
        while !fine(&self.queue) {
            self.reap(vram);
            let now = rt::ticks();
            if self.queue.len() != left {
                (t, left) = (now, self.queue.len());
            } else if now.wrapping_sub(t) > PIECE_LONG {
                self.by_hand(vram);
            }
        }
        let waited = rt::ticks().wrapping_sub(from);
        SENT.with(|s| s[2] = s[2].wrapping_add(waited));
    }
}

/// `bytes`, rows of `wide`, stored by the processor.
fn by_hand(vram: &mut MbxCopies, at: usize, step: usize, wide: usize, bytes: &[u8]) {
    for (k, row) in bytes.chunks(wide).enumerate() {
        if let Some(words) = rp_hal_mem::bytes_as_words(row) {
            vram.write_all(at + k * step, words);
        }
    }
}

impl Port for Chip {
    const TICKS_PER_MS: u32 = TICKS_MS;
    fn read(&mut self, off: usize) -> u32 {
        if TWIN && let Some(t) = &mut self.twin {
            return t.read(off);
        }
        // Any other read hangs the bus (docs/hw/2700g.md).
        if mv::may_read(off) {
            self.regs.read32(MVED + off)
        } else {
            0
        }
    }
    fn write(&mut self, off: usize, v: u32) {
        if TWIN && let Some(t) = &mut self.twin {
            return t.write(off, v);
        }
        self.regs.write32(MVED + off, v);
    }
    fn window(&mut self, at: usize, v: u32) {
        if TWIN && let Some(t) = &mut self.twin {
            return t.window(at, v);
        }
        self.regs.write32(at, v);
    }
    fn ticks(&mut self) -> u32 {
        rt::ticks()
    }
    fn store(&mut self, at: usize, bytes: &[u8]) -> bool {
        if TWIN && let Some(t) = &mut self.twin {
            return t.store(at, bytes);
        }
        if let Some(words) = rp_hal_mem::bytes_as_words(bytes) {
            self.vram.write_all(at, words);
            return true;
        }
        for (k, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
            self.vram.write(at + 4 * k, u32::from_le_bytes(*w));
        }
        true
    }
    fn room(&mut self, len: usize) -> Option<&mut [u8]> {
        if TWIN {
            return None;
        }
        let s = self.sends.as_mut()?;
        s.wait(&mut self.vram, |q| q.free().is_some());
        let k = s.queue.free()?;
        rp_hal_mem::words_as_bytes_mut(s.pieces[k]).get_mut(..len)
    }
    fn rows(&mut self, at: usize, step: usize, wide: usize, len: usize) -> bool {
        let Some(s) = &mut self.sends else {
            return false;
        };
        let (Some(k), Some(rows)) = (s.queue.free(), len.checked_div(wide)) else {
            return false;
        };
        let Some(to) = rows
            .checked_sub(1)
            .and_then(|n| self.vram.bus(at, n * step + wide))
        else {
            return false;
        };
        let words = &mut *s.pieces[k];
        // (its list at the end, on 16 bytes; none where the two would meet)
        let list = words.len().saturating_sub(4 * rows);
        let sent = 4 * list >= len && {
            let (bytes, list) = words.split_at_mut(list);
            let bytes = &rp_hal_mem::words_as_bytes(bytes)[..len];
            let piece = rp_hal_pxa27x::dma::Dma::rows_piece(list, bytes, wide, to, step as u32);
            piece.is_some_and(|p| s.queue.push(&mut s.dma, p))
        };
        if sent {
            s.out[k] = (at, step, wide, len);
        } else {
            let bytes = &rp_hal_mem::words_as_bytes(words)[..len];
            by_hand(&mut self.vram, at, step, wide, bytes);
            SENT.with(|s| s[1] += 1);
        }
        true
    }
    fn settle(&mut self) {
        if let Some(s) = &mut self.sends {
            s.wait(&mut self.vram, Queue::is_empty);
        }
    }
    fn take(
        &mut self,
        at: usize,
        memory: &[(u32, u32)],
        runs: &mut dyn Iterator<Item = (usize, usize, usize)>,
        lent: u32,
    ) -> bool {
        let hand = (0, 0, 0);
        !TWIN
            && self
                .sends
                .as_mut()
                .is_some_and(|s| s.take(&mut self.vram, at, memory, &mut Cut { runs, hand }, lent))
    }
    fn sent(&mut self) -> bool {
        self.sends.as_mut().is_none_or(|s| s.sent(&mut self.vram))
    }
}

impl Sees for Chip {
    fn see(&self, at: usize, out: &mut [u8]) {
        if TWIN && let Some(t) = &self.twin {
            if let Some(from) = t.memory.get(at..at + out.len()) {
                out.copy_from_slice(from);
            }
            return;
        }
        self.vram.read(at, out);
    }
}

/// The engine behind the wall, called on whichever thread holds the film.
struct Behind;

/// A search for a place in a film without an index is given this long (us):
/// the film stands meanwhile, and goes on from where it was after.
const SEARCH: u32 = 1_000_000;

/// What the way to a picture asked for cost, from the seek (or the opening
/// before it) on: the log's second line of it. Times in OS timer ticks.
#[derive(Clone, Copy)]
struct Way {
    /// When it began (us, the wall's); an opening's is not begun afresh by
    /// the seek that follows it; whether it was told.
    since: i64,
    opened: bool,
    told: bool,
    /// The opening and the seek itself, and the key picture's time (us).
    find: u32,
    key: i64,
    /// The card: reads, bytes, time, the longest.
    reads: u32,
    bytes: u32,
    card: u32,
    longest: u32,
    /// The decoder's turns, their time, its pictures before and by now.
    turns: u32,
    drawing: u32,
    drawn: (u32, u32),
    /// A search without an index: when it began, whether it was cut short.
    search: Option<(u32, bool)>,
    /// The film's first search was told of.
    searched: bool,
}

const NO_WAY: Way = Way {
    since: 0,
    opened: false,
    told: true,
    find: 0,
    key: 0,
    reads: 0,
    bytes: 0,
    card: 0,
    longest: 0,
    turns: 0,
    drawing: 0,
    drawn: (0, 0),
    search: None,
    searched: false,
};

/// A search without an index told of each time (20 ms, in ticks).
const SEARCH_SLOW: u32 = 65_000;

static WAY: rt::Global<Way> = rt::Global::new(NO_WAY);

/// A read of the film's file, timed; a search's refused once it is too long.
fn timed_read(file: &mut call::Reading<'_>, at: u64, out: &mut [u8]) -> bool {
    let t = rt::ticks();
    if out.is_empty() {
        WAY.with(|w| w.search = Some((t, false)));
        return true;
    }
    let late = WAY.with(|w| match &mut w.search {
        Some((since, cut)) if t.wrapping_sub(*since) > SEARCH / 4 * 13 => {
            *cut = true;
            true
        }
        _ => false,
    });
    if late {
        return false;
    }
    let is = file(at, out);
    let took = rt::ticks().wrapping_sub(t);
    WAY.with(|w| {
        w.reads += 1;
        w.bytes = w.bytes.saturating_add(out.len() as u32);
        w.card = w.card.wrapping_add(took);
        w.longest = w.longest.max(took);
    });
    is
}

impl Engine<Chip> for Behind {
    fn call(&mut self, op: Op, desk: &mut Desk<'_, Chip>) -> Option<Reply> {
        let began = rt::ticks();
        let (opens, seeks) = (matches!(op, Op::Open { .. }), matches!(op, Op::Seek { .. }));
        if opens || seeks {
            let since = wall();
            WAY.with(|w| {
                if opens || !w.opened || w.told {
                    *w = Way {
                        since,
                        opened: opens,
                        told: false,
                        drawn: (w.drawn.1, w.drawn.1),
                        ..NO_WAY
                    };
                }
            });
        }
        let mut file = desk
            .file
            .take()
            .map(|f| move |at: u64, out: &mut [u8]| timed_read(f, at, out));
        let desk = &mut Desk {
            guard: &mut *desk.guard,
            unit: desk.unit.as_deref_mut(),
            file: file.as_mut().map(|f| f as &mut call::Reading<'_>),
            buffer: &mut *desk.buffer,
            vram: desk.vram,
        };
        let mut reply = None;
        ENGINE.call(|o| {
            let frames = desk.guard.frames;
            reply = call::through(&mut Copies(o.area), op, frames, || {
                rp_hal_pxa27x::iwmmxt::lent(|| {
                    rp_kernel_os::call_app(o.serve, o.sp, [o.record, 0, 0, 0], &mut |op, w| {
                        desk.answer(&mut Copies(o.area), op, w)
                    })
                })
            });
            reply.is_some()
        });
        // (a turn says itself which pictures are whole; what lies in the
        // program is never on its way once the film is another's or gone)
        if !matches!(reply, Some(Reply::Turned(_)))
            && let Some(u) = desk.unit.as_deref_mut()
        {
            u.port().settle();
        }
        let took = rt::ticks().wrapping_sub(began);
        let searched = WAY.with(|w| {
            if opens || seeks {
                w.find = w.find.wrapping_add(took);
            }
            match &reply {
                Some(Reply::Sought(Some(key))) => w.key = *key,
                Some(Reply::Turned(t)) => {
                    w.turns += 1;
                    w.drawing = w.drawing.wrapping_add(took);
                    w.drawn.1 = t.counts.drawn;
                }
                // (a film's own count begins at 0)
                Some(Reply::Opened(_)) => (w.drawn, w.searched) = ((0, 0), false),
                _ => {}
            }
            let (since, cut) = w.search.take()?;
            let took = rt::ticks().wrapping_sub(since);
            let found = matches!(&reply, Some(Reply::Sought(Some(_))));
            // The film's first, then those that were slow or found nothing:
            // a drag along the bar makes hundreds (they filled the run's
            // log, and its end was lost).
            let tell = !w.searched || cut || !found || took > SEARCH_SLOW;
            w.searched = true;
            tell.then_some((took, cut))
        });
        if let Some((took, cut)) = searched {
            let _ = rp_logln!(
                RunLog,
                "films: no index: a place looked for in the film itself in {} us, {}",
                took / 13 * 4,
                match &reply {
                    _ if cut => "given up",
                    Some(Reply::Sought(Some(_))) => "found",
                    _ => "not found",
                }
            );
        }
        reply
    }
    fn read(&mut self, at: usize, out: &mut [u8]) -> bool {
        ENGINE.call(|o| call::Reach::read(&mut Copies(o.area), at, out))
    }
}

/// How a film lies on the panel now.
#[derive(Clone, Copy, PartialEq)]
struct Laid {
    size: reel::Size,
    lay: Lay,
    turn: Turn,
    slot: Slot,
}

/// The video plane: a new picture is three registers the display writes
/// itself, from a list posted at any time (run blend-0011); anything else
/// is written between two refreshes.
struct Screen {
    on: Option<Laid>,
    lists: usize,
    list: usize,
    posted: Option<(u32, [(usize, u32); 3])>,
    /// The chip never took a list (the emulator): written straight.
    direct: bool,
    taken: u32,
    slowest: u32,
}

impl Laid {
    /// The plane's registers' source with its picture at `at`.
    fn plane(&self, at: usize) -> Option<(VideoPlane, Scale, Layer)> {
        let whole = |v: u16| u32::from(v).next_multiple_of(16);
        let (w, h) = (whole(self.size.0.0), whole(self.size.0.1));
        let f = match self.turn {
            Turn::Upright => Frame420::new(w, h),
            _ => Frame420::new(h, w),
        }?;
        let (stride, row) = (f.stride as usize, usize::from(self.lay.row));
        let u = at + f.chroma() + row / 2 * stride;
        let plane = VideoPlane {
            format: VideoFormat::Yuv420,
            width: self.lay.part.0,
            height: self.lay.part.1,
            offset: at + row * stride,
            stride,
            u_offset: u,
            v_offset: u + stride / 2,
        };
        let scale = plane.scale_to(self.lay.out.0, self.lay.out.1, self.lay.at.0, self.lay.at.1);
        let layer = Layer {
            slot: self.slot,
            blend: Blend::Opaque,
        };
        Some((plane, scale, layer))
    }
}

/// The bar's plane, its pixels from `at` on, `out` px of it out.
const fn bar_plane(at: u32, out: usize) -> (Plane, Layer) {
    (
        Plane {
            format: PixelFormat::Argb4444,
            width: 480,
            height: 640,
            offset: at as usize + out * 2,
            stride: BAR_STRIDE,
        },
        Layer {
            slot: Slot::Middle,
            blend: Blend::PixelAlpha,
        },
    )
}

/// Waits for the lines on which a plane may change and no refresh show it by
/// halves; a refresh or two at most.
fn between(regs: &mut rp_hal_pxa27x::Mmio) {
    let t = rt::ticks();
    while !disp::flip_start(disp::scan_line(regs)) && rt::ticks().wrapping_sub(t) < 2 * REFRESH {}
}

/// The chroma halves lie side by side, as the decoder leaves them: bit 31
/// of the first's address says so, clear.
const fn side_by_side(off: usize, v: u32) -> u32 {
    if off == vreg::VUBASE {
        v & !(1 << 31)
    } else {
        v
    }
}

impl Chip {
    /// The picture at `at` as the display knows it (the twin's copied over).
    fn on_panel(&mut self, at: usize, blocks: &[usize; reel::MOST], each: usize) -> usize {
        if TWIN && let Some(t) = &self.twin {
            let to = blocks[(at / each).min(reel::MOST - 1)];
            for (k, w) in t.memory[at..at + each].chunks_exact(4).enumerate() {
                self.vram
                    .write(to + 4 * k, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
            }
            return to;
        }
        at
    }
}

impl Screen {
    /// The plane as `laid` with the picture at `at`: its stream off and its
    /// registers written between two refreshes, on between the next two
    /// (the window's place is taken a refresh later than the rest). Two
    /// refreshes at most.
    fn put(&mut self, regs: &mut rp_hal_pxa27x::Mmio, laid: Laid, at: usize) {
        const ON: u32 = 1 << 31;
        let Some((plane, scale, layer)) = laid.plane(at) else {
            return;
        };
        self.stop_list(regs);
        between(regs);
        let gamma = regs.read32(disp::reg::GSCTRL) & 1 << 26 != 0;
        let was = regs.read32(vreg::VSCADR);
        regs.write32(vreg::VSCADR, was & !ON);
        let clock = regs.read32(vreg::VOVRCLK);
        regs.write32(vreg::VOVRCLK, clock | 1);
        if plane.scales(scale) {
            for (off, v) in plane.filter_words(scale) {
                regs.write32(off, v);
            }
        }
        for (off, v) in plane.registers_scaled(layer, gamma, scale) {
            let v = if off == vreg::VSCADR {
                v & !ON
            } else {
                side_by_side(off, v)
            };
            regs.write32(off, v);
        }
        if WATCH {
            let _ = disp::ack_events(regs, disp::event::UNDER_OVERRUN);
        }
        // Off these lines before they are waited for again.
        rt::delay_us(1_000);
        between(regs);
        let v = regs.read32(vreg::VSCADR) | ON;
        regs.write32(vreg::VSCADR, v);
        self.on = Some(laid);
        if WATCH {
            let first: [u32; 5] = core::array::from_fn(|_| signature(regs));
            let _ = rp_logln!(
                RunLog,
                "films: the plane on at {} x {} from {} x {}: the refreshes after it {first:08x?}, DINTRS {:#010x}",
                laid.lay.out.0,
                laid.lay.out.1,
                laid.lay.part.0,
                laid.lay.part.1,
                regs.read32(disp::reg::DINTRS)
            );
        }
    }

    fn hide(&mut self, regs: &mut rp_hal_pxa27x::Mmio) {
        if self.on.take().is_some() {
            self.stop_list(regs);
            between(regs);
            disp::video_hide(regs);
        }
    }

    fn stop_list(&mut self, regs: &mut rp_hal_pxa27x::Mmio) {
        if self.posted.take().is_some() && !self.direct {
            reglist::cancel(regs);
        }
    }

    /// The next picture, at `at`.
    fn show(&mut self, chip: &mut Chip, at: usize) {
        let Some((plane, scale, layer)) = self.on.and_then(|l| l.plane(at)) else {
            return;
        };
        let mut words = [(0, 0); 3];
        let of = |off| [vreg::VSCADR, vreg::VUBASE, vreg::VVBASE].contains(&off);
        let new = plane.registers_scaled(layer, false, scale);
        for (to, (off, v)) in words.iter_mut().zip(new.into_iter().filter(|w| of(w.0))) {
            *to = (off, side_by_side(off, v));
        }
        if self.direct {
            for (off, v) in words {
                chip.regs.write32(off, v);
            }
            return;
        }
        // Two lists by turns: the chip may still be at the last one.
        self.list ^= 1;
        let list = self.lists + self.list * 0x40;
        for (k, (off, v)) in words.into_iter().enumerate() {
            chip.vram.write(list + k * reglist::PAIR_BYTES, off as u32);
            chip.vram.write(list + k * reglist::PAIR_BYTES + 4, v);
        }
        cpu::drain_write_buffer();
        reglist::post(&mut chip.regs, list, words.len());
        self.posted = Some((rt::ticks(), words));
    }

    /// Whether the last picture is on the panel: only then may another be
    /// drawn, or the one before it might be drawn over while shown.
    fn ready(&mut self, regs: &mut rp_hal_pxa27x::Mmio) -> bool {
        let Some((since, words)) = self.posted else {
            return true;
        };
        let waited = rt::ticks().wrapping_sub(since);
        if reglist::pending(regs) || reglist::busy(regs) {
            if waited < 4 * REFRESH {
                return false;
            }
            reglist::cancel(regs);
            for (off, v) in words {
                regs.write32(off, v);
            }
            self.direct = true;
        } else {
            self.taken += 1;
            self.slowest = self.slowest.max(waited);
        }
        self.posted = None;
        true
    }
}

// ---- What the threads share ----

/// The film, its decoder and its plane: one at a time.
struct Shared {
    film: Film<Chip>,
    screen: Screen,
    blocks: [usize; reel::MOST],
    /// Bytes of each.
    each: usize,
    /// The film open is one being learned: none of it shown.
    aside: bool,
    /// What the thread met.
    lost: Option<Why>,
    /// The thread's turns since [`Side::cost`]'s time (ticks).
    spent: u32,
    /// Those of them in the loop's sleeps: what the film adds to the
    /// processor's work beside the loop's own time ([`whole_share`]).
    beside: u32,
    /// The full screen's bar: its plane while that is up, and its way; one
    /// ended, and how long it took (us), for the log.
    bar: Option<u32>,
    slide: Slide,
    slid: Option<(Slide, i64)>,
}

/// The film once there has been one, else the machine it will be made over.
struct Kept {
    live: Option<Shared>,
    chip: Option<(Chip, &'static mut [u8])>,
}

static SHARED: ShellShared<&'static mut Kept> = ShellShared::new();

/// `f` with the film, once there has been one.
fn live<R>(f: impl FnOnce(&mut Shared) -> R) -> Option<R> {
    SHARED.with(|s| s.live.as_mut().map(f)).flatten()
}
/// The film's turns a fault ended (R847), and the last one's kind and pc.
static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));

/// [`FAULTED`], for the run log.
pub(super) fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
    FAULTED.with(|f| *f)
}

/// Whether a film plays now (R1165's test).
pub(crate) fn playing() -> bool {
    live(|f| f.film.playing()).unwrap_or(false)
}
/// The film's thread: its wake, its resume after a park.
static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent)>> = rt::Global::new(None);
/// A park asked, the thread parked.
static PARK: rt::Global<(bool, bool)> = rt::Global::new((false, false));
/// The wall: the timer's last look and its ticks since the first.
static WALL: rt::Global<(u32, u64)> = rt::Global::new((0, 0));

/// The wall's time (us): the OS timer, which wraps every 22 minutes, looked
/// at by every pass of the loop.
fn wall() -> i64 {
    WALL.with(|w| {
        let t = rt::ticks();
        w.1 += u64::from(t.wrapping_sub(w.0));
        w.0 = t;
        (w.1 * 4 / 13) as i64
    })
}

/// The thread's next look with nothing to do (us).
const IDLE: u32 = 200_000;
/// No film is open: no look of its own, the loop wakes it with one ([`RESTS`]).
const REST: u32 = u32::MAX;
/// The thread waits with no timer. Its looks every 200 ms with no film cut
/// each of a still screen's 250 ms sleeps short (`emu-wakes`, 2026-12-28).
static RESTS: rt::Global<bool> = rt::Global::new(false);
/// It runs this long at a stretch, then leaves the loop a moment (ticks).
const STRETCH: u32 = 10 * TICKS_MS;

impl Shared {
    /// One turn of the film's thread: how long it may sleep (us).
    fn step(&mut self) -> u32 {
        if !self.film.is_open() {
            return REST;
        }
        let began = rt::ticks();
        let next = self.move_bar();
        if next.is_some_and(|us| us < NEAR) {
            // (its lines are near: a picture begun now would miss them)
            return next.unwrap_or(0).max(100);
        }
        let beside = super::power::resting();
        let us = if ALONE {
            split(|| self.turn())
        } else {
            self.turn()
        };
        let us = us.min(next.unwrap_or(u32::MAX));
        let ran = rt::ticks().wrapping_sub(began);
        self.spent = self.spent.wrapping_add(ran);
        if RACE {
            self.raced(ran);
        }
        if beside {
            self.beside = self.beside.wrapping_add(ran);
        }
        // (a count of its own, no lock to wait for: this film's own ends
        // with it, inside the closing that count is for)
        draw::worked(0, ran);
        us
    }

    /// The bar put where it belongs by now, on the lines it may move on:
    /// how soon they come again (us); None: it stands.
    fn move_bar(&mut self) -> Option<u32> {
        let at = self.bar.filter(|_| self.slide.moves())?;
        let regs = &mut self.film.port().regs;
        let line = disp::scan_line(regs);
        if !disp::flip_start(line) {
            // (some ten lines, a quarter of a millisecond: the last bit of
            // the wait is spent looking)
            let left = disp::FLIP_FROM.saturating_sub(line) * LINE;
            if left > 500 {
                return Some(left - 300);
            }
            between(regs);
        }
        let now = wall();
        if let Some(out) = self.slide.go(now, SLIDE, STEP) {
            let (plane, layer) = bar_plane(at, out);
            for (off, v) in plane.registers() {
                if off == disp::reg::GSCADR {
                    regs.write32(off, layer.scadr(v));
                }
            }
        }
        if !self.slide.moves() {
            self.slid = Some((self.slide, self.slide.took(now)));
            return None;
        }
        // (off these lines before they are looked for again)
        Some(REFRESH / 13 * 4 - 1_000)
    }

    /// A turn of a film that nothing paces: counted, the clock put on to the
    /// next picture's time, and the figure once the film is through.
    #[inline(never)]
    #[optimize(size)]
    fn raced(&mut self, ran: u32) {
        static SO_FAR: rt::Global<(u64, u32, bool)> = rt::Global::new((0, 0, false));
        let drawn = self.film.counts().0.drawn;
        let (us, longest, told) = SO_FAR.with(|r| {
            if !r.2 {
                r.0 += u64::from(ran);
                r.1 = r.1.max(ran);
            }
            let told = r.2;
            r.2 |= self.film.over();
            (r.0 * 4 / 13, r.1 / 13 * 4, told)
        });
        if self.film.over() && !told && drawn > 0 {
            let _ = rp_logln!(
                RunLog,
                "BENCH decode_whole_os {} pictures/s: {drawn} pictures, {} us each, the longest turn {longest} us; {} left out",
                u64::from(drawn) * 1_000_000 / us.max(1),
                us / u64::from(drawn),
                {
                    let c = self.film.counts().0;
                    c.passed + c.unseen + c.jumped + c.faults
                }
            );
            told_split();
        }
        if let Some(us) = self.film.ahead(wall()) {
            WALL.with(|w| w.1 += us as u64 * 13 / 4 + 4);
        }
    }

    fn turn(&mut self) -> u32 {
        if !RACE && !self.screen.ready(&mut self.film.port().regs) {
            return 2_000;
        }
        match self.film.turn(&mut Behind, wall()) {
            Ok(next) => {
                if TWIN && let Some(s) = next.show {
                    // (as the chip, which draws in the panel's own frames
                    // whether or not they are read as they lie)
                    let _ = self.film.port().on_panel(s.at, &self.blocks, self.each);
                }
                if let Some(s) = next.show
                    && !RACE
                    && !self.aside
                    && self.screen.on.is_some_and(|l| l.turn == s.turn)
                {
                    self.next(s);
                }
                if self.film.playing() || self.film.seeking() {
                    next.sleep
                } else {
                    next.sleep.max(20_000)
                }
            }
            Err(why) => {
                self.lost = Some(why);
                IDLE
            }
        }
    }

    fn next(&mut self, s: Show) {
        let at = self.film.port().on_panel(s.at, &self.blocks, self.each);
        self.screen.show(self.film.port(), at);
    }
}

extern "C" fn thread(_: usize) -> ! {
    let Some((wake, resume)) = EVENTS.with(|e| *e) else {
        crash(format_args!("the film's thread without its events"))
    };
    // the wall check's one touch outside this thread's grants (R847)
    let mut stray = super::WALL_TEST;
    loop {
        if PARK.with(|p| p.0) {
            PARK.with(|p| p.1 = true);
            let _ = resume.wait(None);
            PARK.with(|p| p.1 = false);
            continue;
        }
        let began = rt::ticks();
        let sleep = loop {
            let us = match SHARED.with_guarded(|s| {
                if core::mem::take(&mut stray) {
                    rp_hal_pxa27x::hosts::touch(0x4110_0004);
                }
                s.live.as_mut().map_or(REST, Shared::step)
            }) {
                Some(Some(us)) => us,
                // (a fault ends the film, not the OS)
                Some(None) => {
                    let at = rt::guarded_fault();
                    FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some(at)));
                    let _ = live(|s| s.lost = Some(Why::Unit));
                    IDLE
                }
                None => REST,
            };
            if us > 0 {
                break us;
            }
            if rt::ticks().wrapping_sub(began) > STRETCH {
                break 1_500;
            }
        };
        rp_hal_pxa27x::hosts::close();
        if sleep == REST {
            RESTS.with(|r| *r = true);
            let _ = wake.wait(None);
            RESTS.with(|r| *r = false);
            continue;
        }
        let _ = wake.wait(Some(rt::ticks().wrapping_add(sleep / 4 * 13)));
    }
}

/// The thread made, once the kernel's scheduler serves the shell.
pub(super) fn start(stack: &'static mut [u32]) -> Result<(), &'static str> {
    let (Some(m), Some(w), Some(r)) = (ShellMutex::new(), ShellEvent::new(), ShellEvent::new())
    else {
        return Err("no events for it");
    };
    SHARED.attach(m);
    EVENTS.with(|e| *e = Some((w, r)));
    rp_kernel_os::shell_spawn(
        PRIORITY,
        thread,
        0,
        stack,
        // the 2700G's registers, and the engine's program
        1 << Host::Input as u8 | 1 << Host::Program as u8,
    )
    .map(|_| ())
    .ok_or("no thread for it")
}

/// The thread parked (a game is next); whether it is.
pub(super) fn park() -> bool {
    let Some((wake, _)) = EVENTS.with(|e| *e) else {
        return true;
    };
    PARK.with(|p| p.0 = true);
    wake.set();
    PARK.with(|p| p.1)
}

/// The thread back from a park.
pub(super) fn resume() {
    if let Some((_, resume)) = EVENTS.with(|e| *e) {
        PARK.with(|p| p.0 = false);
        resume.set();
    }
}

fn wake() {
    if let Some((w, _)) = EVENTS.with(|e| *e) {
        w.set();
    }
}

// ---- The loop's part ----

/// What the loop alone has.
struct Side {
    /// Motion None: the full screen's bar is there at its first step.
    still: bool,
    /// The ring's Videos page was up at the last pass.
    on_card: bool,
    reel: Reel,
    films: &'static mut Films,
    file: &'static mut FilmFile,
    client: Option<rp_graphics::ClientId>,
    /// The frames lent, the bar's.
    blocks: [u32; FRAMES],
    n: usize,
    /// Bytes of each.
    each: usize,
    bar: Option<u32>,
    /// The block the film's last picture lies in till it is kept, its bytes.
    held: Option<(u32, u32)>,
    /// The full screen asked for and answered; since when it waits for
    /// the 2700G (the wall's time).
    wide: bool,
    waits: Option<i64>,
    /// `M24CLK` as it was before the decoder's clock went on.
    clock: Option<u32>,
    /// The full screen up: the display's registers before it.
    full: Option<disp::layers::Snapshot>,
    /// The film's sound had the player.
    sounds: Option<u32>,
    /// How long it was heard, last told.
    heard: (u32, i64),
    /// The film as last seen: playing, seeking; since when it seeks.
    was: (bool, bool),
    /// A drag on its bar: since when (ms), and the pictures shown in it.
    drag: Option<(u32, u32)>,
    asked: u32,
    /// Its steadiness was last told then.
    watched: u32,
    /// Refused for room, said once an opening.
    short: bool,
    /// How soon the loop is wanted back (ms).
    soon: u32,
    /// Something of the playing film changed last then (ms).
    changed: u32,
    /// The list's version the app last heard, and the ticks it was given
    /// to hear of the next.
    told: (u32, u32),
    /// What the film cost since it was opened, hidden or seen again: since
    /// when (ms), the loop's part (ticks) and its passes.
    cost: (u32, u32, u32),
    /// How many looks running found more to read.
    behind: u8,
    /// What its looks found: more to read and changing, behind, or calm;
    /// nothing more and calm, or changing.
    why: [u32; 5],
}

static SIDE: rt::Global<Option<&'static mut Side>> = rt::Global::new(None);

/// `f` with the loop's part (None: there is none, or it is in use).
fn side<R>(f: impl FnOnce(&mut Side) -> R) -> Option<R> {
    let s = SIDE.with(Option::take)?;
    let r = f(s);
    SIDE.with(|k| *k = Some(s));
    Some(r)
}

/// The film's state laid in `words` of the pool, over the 2700G's second
/// handle.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn put(words: &'static mut [u32]) -> bool {
    let Some((regs, vram)) = rp_hal_x51v::devices::film_mbx() else {
        return false;
    };
    let (sends, words) = Sends::new(words);
    let bytes = rp_hal_mem::words_as_bytes_mut(words);
    let Some((buffer, bytes)) = bytes.split_at_mut_checked(WINDOW) else {
        return false;
    };
    let Some((films, bytes)) = rp_hal_mem::uninit_in::<Films>(bytes) else {
        return false;
    };
    let Some((file, bytes)) = rp_hal_mem::uninit_in::<FilmFile>(bytes) else {
        return false;
    };
    let Some((at, bytes)) = rp_hal_mem::uninit_in::<Side>(bytes) else {
        return false;
    };
    let Some((slot, bytes)) = rp_hal_mem::uninit_in::<Kept>(bytes) else {
        return false;
    };
    let mut twin = None;
    if TWIN && let Some((at, bytes)) = rp_hal_mem::uninit_in(bytes) {
        bytes.fill(0);
        twin = Some(at.write(Twin::new(bytes)));
    }
    let side = at.write(Side {
        still: false,
        on_card: false,
        reel: Reel::new(STEPS),
        films: Films::make(films),
        file: FilmFile::make(file),
        client: None,
        blocks: [0; FRAMES],
        n: 0,
        each: 0,
        bar: None,
        held: None,
        wide: false,
        waits: None,
        clock: None,
        full: None,
        sounds: None,
        heard: (0, 0),
        was: (false, false),
        drag: None,
        asked: 0,
        watched: 0,
        short: false,
        soon: u32::MAX,
        changed: 0,
        told: (0, 0),
        cost: (0, 0, 0),
        behind: 0,
        why: [0; 5],
    });
    SIDE.with(|s| *s = Some(side));
    let slot = slot.write(Kept {
        live: None,
        chip: Some((
            Chip {
                regs,
                vram,
                twin,
                sends,
            },
            buffer,
        )),
    });
    SHARED.put(slot).is_ok()
}

type Gfx = rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>;
type Pages = [Option<(rp_graphics::Handle, u32)>; 3];

/// Today's pages lend their pictures (all but the one shown), as to an
/// app's lists: how many.
#[inline(never)]
#[optimize(size)]
fn lend(
    gfx: &mut Gfx,
    pc: Option<rp_graphics::ClientId>,
    pages: &mut Pages,
    ls: &mut Loop<'static>,
) -> u32 {
    let mut lent = 0;
    if let Some(pc) = pc {
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        for (i, p) in pages.iter_mut().enumerate() {
            if ls.shown_tab != Some(i as u8)
                && let Some((h, k)) = p.take()
            {
                if gfx.free_picture(pc, h).is_ok() {
                    ls.pages_lent |= 1 << i;
                    ls.pages_check = true;
                    lent += 1;
                } else {
                    *p = Some((h, k));
                }
            }
        }
        // A page part way made, in no list yet: it is made again when Today
        // is back (with it kept, a film got 5 frames for 6 and a ring's face
        // gave way in its place).
        if super::draw::part_made_lent(gfx, pc, ls) {
            lent += 1;
        }
    }
    lent
}

/// The emulator's check: the pool filled to the last 64 KB for the first
/// film, so that its frames come out of what gives way; then given back.
/// `lent`: no page of Today's holds a picture it could give (a list had its
/// room, or it isn't made yet). That room is free on the X51v, so it is left
/// free here: filled as well, a film had 5 frames by the moment it opened.
fn fill(gfx: &mut Gfx, c: rp_graphics::ClientId, on: bool, lent: bool) {
    const PIECE: u32 = 0x1_0000;
    const PAGE_BYTES: u32 = 480 * 640 * 2;
    static HELD: rt::Global<(bool, [u32; if TWIN { 128 } else { 0 }])> =
        rt::Global::new((false, [0; if TWIN { 128 } else { 0 }]));
    if !TWIN {
        return;
    }
    HELD.with(|(did, held)| {
        if on && !core::mem::replace(did, true) {
            let page = if lent {
                gfx.block(c, PAGE_BYTES).ok()
            } else {
                None
            };
            for h in held {
                *h = gfx.block(c, PIECE).unwrap_or(0);
            }
            if let Some(h) = page {
                gfx.block_back(c, h, PAGE_BYTES);
            }
            let (free, largest) = gfx.pool_room();
            let _ = rp_logln!(
                RunLog,
                "films: the check fills the pool: {free} bytes free, its largest block {largest}"
            );
        } else if !on {
            for h in held.iter_mut().filter(|h| **h != 0) {
                gfx.block_back(c, core::mem::take(h), PIECE);
            }
        }
    });
}

impl Side {
    /// The plane, the frames and the decoder's clock taken; false until all
    /// of it is there.
    #[inline(never)]
    #[optimize(size)]
    fn take(
        &mut self,
        shell: &Shell,
        gfx: &mut Gfx,
        pc: Option<rp_graphics::ClientId>,
        pages: &mut Pages,
        ls: &mut Loop<'static>,
    ) -> bool {
        let each = self.reel.each();
        if self.n > 0 && self.each >= each {
            return true;
        }
        if self.n > 0 {
            // The film that doesn't fit is shut: its frames for larger ones.
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            let _ = live(|f| {
                self.full_off(f);
                f.screen.hide(&mut f.film.port().regs);
            });
            self.give_back(gfx);
        }
        self.each = each;
        if !gfx.lend_plane(true) {
            return false;
        }
        if self.client.is_none() {
            self.client = gfx.client((FRAMES * EACH) as u32 + if TWIN { 128 << 16 } else { 0 });
        }
        let Some(c) = self.client else {
            return false;
        };
        let holds = !TWIN
            || ls.page_job.is_some()
            || (pages.iter().enumerate())
                .any(|(i, p)| p.is_some() && ls.shown_tab != Some(i as u8));
        fill(gfx, c, true, !holds);
        if self.n == 0 && each == STEPS[0] {
            (self.blocks[0], self.n) = (FRAME_AT.at, 1);
        }
        // What can be made again gives way, the least missed first: the
        // pages not shown, the open apps' pictures, and for a film that
        // couldn't play without them the ring's faces.
        let (mut lent, mut step) = ([0; 3], 0);
        loop {
            while self.n < FRAMES
                && let Ok(at) = gfx.block(c, each as u32)
            {
                self.blocks[self.n] = at;
                self.n += 1;
            }
            let enough = reel::FEWEST + usize::from(step < 2);
            if self.n >= enough || step == lent.len() {
                break;
            }
            let gave = match (step, &mut ls.ring3d) {
                (0, _) => lend(gfx, pc, pages, ls),
                (1, Some(r)) => r.card_lend(gfx, shell),
                (_, Some(r)) => match r.face_lend(gfx) {
                    0 => r.empty_lend(gfx),
                    n => n,
                },
                _ => 0,
            };
            lent[step] += gave;
            // (the pages go together, the others one at a time)
            if step == 0 || gave == 0 {
                step += 1;
            }
        }
        let (free, largest) = gfx.pool_room();
        if self.n < reel::FEWEST {
            self.give_back(gfx);
            if ls.ring3d.as_mut().is_some_and(|r| r.film_waits()) {
                self.soon = 1;
                return false;
            }
            if let Some(r) = ls.ring3d.as_mut() {
                r.apps.waited();
            }
            if self.reel.no_larger() {
                // (the smaller again on the next pass)
                let _ = rp_logln!(
                    RunLog,
                    "films: no room for frames of {each} bytes (the pool {free} bytes free, its largest block {largest})"
                );
                self.soon = 1;
                return false;
            }
            if !core::mem::replace(&mut self.short, true) {
                let _ = rp_logln!(
                    RunLog,
                    "films: no room for its frames (the pool {free} bytes free, its largest block {largest})"
                );
            }
            return false;
        }
        self.short = false;
        if let Some(r) = ls.ring3d.as_mut() {
            r.apps.waited();
        }
        gfx.two_d().post_flips(None);
        let mut blocks = [0; reel::MOST];
        for (to, b) in blocks.iter_mut().zip(self.blocks) {
            *to = b as usize;
        }
        let mut bases = blocks;
        if TWIN {
            for (k, b) in bases.iter_mut().enumerate() {
                *b = k * each;
            }
        }
        let regs = &mut gfx.two_d().parts().0.regs;
        let found = regs.read32(M24CLK);
        if !TWIN {
            regs.write32(M24CLK, mv::m24clk_on(found));
            rt::delay_us(1_000);
        }
        self.clock = Some(found);
        let lists = LISTS_AT.at as usize;
        let _ = SHARED.with(|s| {
            if let Some((chip, buffer)) = s.chip.take() {
                let vram = if TWIN {
                    FRAMES * EACH
                } else {
                    MBX_VRAM_SIZE as usize
                };
                s.live = Some(Shared {
                    film: Film::new(Unit::new(chip), &[], 0, vram, buffer),
                    screen: Screen {
                        on: None,
                        lists,
                        list: 0,
                        posted: None,
                        direct: false,
                        taken: 0,
                        slowest: 0,
                    },
                    blocks,
                    each,
                    aside: false,
                    lost: None,
                    spent: 0,
                    beside: 0,
                    bar: None,
                    slide: Slide::at(0),
                    slid: None,
                });
            }
            if let Some(f) = &mut s.live {
                (f.screen.lists, f.blocks, f.each) = (lists, blocks, each);
            }
        });
        self.reel.lent(&bases[..self.n], each);
        let _ = rp_logln!(
            RunLog,
            "films: {} frames of {each} bytes lent; given way: {} pages, {} open apps' pictures, {} ring faces; the pool {free} bytes free, its largest block {largest}; held: Today's pages {}, the ring and open apps {}, the radar {}",
            self.n,
            lent[0],
            lent[1],
            lent[2],
            pc.map_or(0, |c| gfx.used(c)),
            ls.ring3d.as_ref().map_or(0, |r| r.holds(gfx)),
            gfx.used(ls.rc)
        );
        true
    }

    /// Everything of the 2700G given back, the film shut by now.
    #[inline(never)]
    #[optimize(size)]
    fn give_back(&mut self, gfx: &mut Gfx) {
        self.let_held(gfx);
        self.hold();
        let held = self.held.map(|h| h.0);
        if let Some(c) = self.client {
            for &b in self.blocks[..self.n]
                .iter()
                .filter(|b| **b != FRAME_AT.at && held != Some(**b))
            {
                gfx.block_back(c, b, self.each as u32);
            }
            fill(gfx, c, false, false);
        }
        // (the 3D core may write over its bar from here on: made anew)
        (self.n, self.bar, self.wide) = (0, None, false);
        self.reel.lent(&[], 0);
        if let Some(v) = self.clock.take() {
            gfx.two_d().parts().0.regs.write32(M24CLK, v);
            gfx.two_d()
                .post_flips(Some(rp_vram_map::FLIP_LIST.at as usize));
        }
        let _ = gfx.lend_plane(false);
    }

    /// The block with the picture to be kept stays (decision 19), all the
    /// others go back. The film's own small frame is the 3D core's to write
    /// over from here on: a picture in it moves to a block that stays.
    #[inline(never)]
    #[optimize(size)]
    fn hold(&mut self) {
        let Some(at) = self.reel.kept_at() else {
            return;
        };
        let blocks = &self.blocks[..self.n];
        let block = if TWIN {
            // (the twin's memory is no 2700G's: nothing writes over it)
            None
        } else if at == FRAME_AT.at as usize {
            blocks.iter().copied().find(|&b| b != FRAME_AT.at)
        } else {
            blocks.iter().copied().find(|&b| b as usize == at)
        };
        self.held = block.map(|b| (b, self.each as u32));
        match block {
            Some(b) if b as usize != at => {
                let _ = live(|f| {
                    let vram = &mut f.film.port().vram;
                    let mut row = [0; 256];
                    for k in (0..self.each & !255).step_by(256) {
                        vram.read(at + k, &mut row);
                        for (n, w) in row.as_chunks::<4>().0.iter().enumerate() {
                            vram.write(b as usize + k + 4 * n, u32::from_le_bytes(*w));
                        }
                    }
                });
                self.reel.kept_moved(b as usize);
            }
            None if !TWIN => self.reel.unkeep(self.films),
            _ => {}
        }
    }

    /// The held block given back.
    fn let_held(&mut self, gfx: &mut Gfx) {
        if let (Some((at, bytes)), Some(c)) = (self.held.take(), self.client) {
            gfx.block_back(c, at, bytes);
        }
    }

    /// The next strip of the picture to be kept, while nothing moves.
    #[inline(never)]
    #[optimize(size)]
    fn keep_on(
        &mut self,
        ls: &mut Loop<'static>,
        gfx: &mut Gfx,
        card: &mut Option<(Card, u32)>,
        now: u32,
    ) {
        rp_hal_x51v::cardsink::settle_sd();
        let more = live(|f| {
            self.reel.keep_on(
                self.films,
                &*f.film.port(),
                card.as_mut().map(|(c, s)| (c, *s)),
                &mut ls.map_scratch[..ROOM],
            )
        });
        if more == Some(true) {
            self.soon = 1;
            return;
        }
        let _ = rp_logln!(
            RunLog,
            "films: the last picture kept large: {} at {now} ms",
            self.films.large.whole
        );
        self.let_held(gfx);
    }

    /// The full screen asked for: the bar's plane made clear (its place is
    /// the film's own, never asked for), and only then the film turned.
    #[inline(never)]
    #[optimize(size)]
    fn widen(&mut self, gfx: &Gfx) {
        if !self.reel.wants.full {
            self.wide = false;
            return;
        }
        if core::mem::replace(&mut self.wide, true) {
            return;
        }
        let made = self.bar.replace(BAR_AT.at).is_some();
        let (free, largest) = gfx.pool_room();
        let _ = rp_logln!(
            RunLog,
            "films: full screen asked for, its {BAR_BYTES} bytes the film's own; the pool {free} bytes free, its largest block {largest}"
        );
        let _ = live(|f| {
            if !made {
                let vram = &mut f.film.port().vram;
                for k in 0..BAR_BYTES / 4 {
                    vram.write(BAR_AT.at as usize + 4 * k, 0);
                }
            }
            self.reel.widen(true, &mut f.film);
        });
        wake();
    }

    /// The page put back under the film: at once, whatever the film is at.
    fn full_off(&mut self, s: &mut Shared) {
        if let Some(found) = self.full.take() {
            s.screen.stop_list(&mut s.film.port().regs);
            s.screen.on = None;
            s.bar = None;
            let regs = &mut s.film.port().regs;
            between(regs);
            disp::video_hide(regs);
            found.restore(regs);
        }
    }

    /// What belongs on the panel now, put there.
    fn display(&mut self, s: &mut Shared, shell: &Shell, gfx: &mut Gfx) {
        if self.reel.wants.full && !shell.whole() {
            // The shell has the screen back.
            self.reel.word(Word::Full(false), &mut s.film, wall());
        }
        if !self.reel.wants.full {
            self.waits = None;
            self.full_off(s);
        }
        let picture = self.reel.picture(&s.film);
        if self.reel.wants.full {
            if let Some((show, size)) = picture
                && show.turn == Turn::Left
            {
                if s.screen.on.is_some_and(|l| l.turn != Turn::Left) {
                    // (its frames are drawn on their side from here on)
                    s.screen.hide(&mut s.film.port().regs);
                }
                let lay = lay(size.0, size.1, Turn::Left, (0, 0, 480, 640));
                let busy = self.full.is_none() && (gfx.busy() || gfx.commit_pending());
                let since = *self.waits.get_or_insert_with(wall);
                let Some(lay) = lay.filter(|_| !busy) else {
                    let none = lay.is_none();
                    if none || wall() - since > 2_000_000 {
                        let _ = rp_logln!(
                            RunLog,
                            "films: full screen given up: {}",
                            if none {
                                "no layout for this film"
                            } else {
                                "the 2700G busy for 2 s"
                            }
                        );
                        self.reel
                            .narrow(reel::NOT_FULL[usize::from(!none)], &mut s.film, wall());
                    }
                    return;
                };
                let laid = Laid {
                    size,
                    lay,
                    turn: Turn::Left,
                    slot: Slot::Bottom,
                };
                if self.full.is_none()
                    && let Some((plane, layer)) = self.bar.map(|at| bar_plane(at, s.slide.out()))
                {
                    // The page's planes kept, the bar's in place of the
                    // page's, black behind; the film under it next.
                    s.screen.stop_list(&mut s.film.port().regs);
                    s.screen.on = None;
                    let regs = &mut s.film.port().regs;
                    between(regs);
                    disp::video_hide(regs);
                    self.full = Some(disp::layers::Snapshot::take(regs));
                    regs.write32(vreg::BGCOLOR, 0);
                    disp::graphics_set(regs, &plane, layer, false);
                    let _ = rp_logln!(
                        RunLog,
                        "films: full screen up, {} us after its first turned picture",
                        wall() - since
                    );
                }
                if self.full.is_some() && s.screen.on != Some(laid) {
                    let at = s.film.port().on_panel(show.at, &s.blocks, s.each);
                    s.screen.put(&mut s.film.port().regs, laid, at);
                }
            }
            return;
        }
        // (its film's own place on the page, what is free of it)
        let on = picture
            .filter(|(show, _)| show.turn == Turn::Upright && shell.film_clear() && !shell.whole())
            .and_then(|(show, size)| {
                // (on the ring's card, or on the app's page)
                let w = &self.reel.wants;
                let (page, room, under) =
                    shell
                        .film_at()
                        .map_or((PAGE, w.room.min(PAGE.3), w.foot.min(PAGE.3)), |y| {
                            let (x, w, h) = rp_app::system::FILM_CARD;
                            ((x, y, w, h), h, 0)
                        });
                let foot = page.1 + page.3;
                let lay = lay_filling(size.0, size.1, page)?.cut(foot - room..foot - under)?;
                Some((
                    show,
                    Laid {
                        size,
                        lay,
                        turn: Turn::Upright,
                        slot: Slot::Middle,
                    },
                ))
            });
        match on {
            Some((show, laid)) if s.screen.on != Some(laid) => {
                let at = s.film.port().on_panel(show.at, &s.blocks, s.each);
                s.screen.put(&mut s.film.port().regs, laid, at);
            }
            None => s.screen.hide(&mut s.film.port().regs),
            _ => {}
        }
    }

    /// The bar sent in or out: the film's thread takes it there.
    fn slide(&mut self, s: &mut Shared) {
        let to = if self.reel.wants.bar { SLIDE } else { 0 };
        if self.full.is_none() {
            (s.bar, s.slide) = (None, Slide::at(to));
            return;
        }
        s.bar = self.bar;
        if s.slide.to(to, wall() - if self.still { TAKES } else { 0 }) {
            wake();
        }
        if let Some((way, took)) = s.slid.take() {
            let _ = rp_logln!(
                RunLog,
                "films: the bar slid {} in {} ms, {} steps, {} us apart at most",
                if way.goal() > 0 { "in" } else { "out" },
                took / 1000,
                way.steps,
                way.gap
            );
        }
    }
}

/// The film's place on the page (`rp_app_videos::FILM`).
const PAGE: (u16, u16, u16, u16) = (0, 112, 480, filmwords::PAGE_ROWS);

/// The cards as the films know them: the install's, then the other.
fn cards<'a>(
    card: &'a mut Option<(Card, u32)>,
    cf: &'a mut Option<(Card, u32)>,
) -> reel::Cards<'a, Card> {
    [
        card.as_mut().map(|(c, s)| (c, *s)),
        cf.as_mut().map(|(c, s)| (c, *s)),
    ]
}

/// The loop's pass over the films: after the app's words, before the screen
/// is drawn. `calm`: nothing moves and the card is free.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn pass(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    gfx: &mut Gfx,
    pc: Option<rp_graphics::ClientId>,
    pages: &mut Pages,
    card: &mut Option<(Card, u32)>,
    calm: bool,
    now_ms: u64,
) {
    let _ = side(|s| {
        s.soon = u32::MAX;
        let now = now_ms as u32;
        // Its two places: the app, and the ring's card (finding 12), which
        // is one only with a film up, wanted or heard.
        let on_card = shell.film_card();
        let up = s.n > 0 || s.reel.hidden() || s.reel.wants.film().is_some();
        // From one straight into the other: heard on the way, as minimized,
        // so the window that opens has the plane and the memory.
        let moved = core::mem::replace(&mut s.on_card, on_card) != on_card && s.n > 0;
        let open = (shell.film_open() || on_card && up) && !moved;
        // (closed by its X or from the list of open apps: its film ends;
        // minimized, what plays is heard on)
        let ended = shell.take_stop_film() && !open;
        // (picked on the ring: before the app asks for the last one)
        if open
            && let Some(n) = shell
                .take_film_pick()
                .and_then(|row| s.films.row(row.into()))
        {
            s.reel.pick(n as u8);
        }
        if !open && (s.n > 0 || ended && s.reel.hidden()) {
            if ended || !s.hide(ls, gfx, card, now) {
                s.leave(ls, gfx, card, now);
            }
        } else if !open && !s.reel.hidden() {
            s.reel.wants.leave();
        }
        if calm && s.reel.kept_at().is_some() {
            s.keep_on(ls, gfx, card, now);
        }
        if s.told.0 != s.films.version {
            s.told.1 += u32::from(shell.film_news());
        }
        let needs = (open || s.reel.hidden()) && s.reel.needs(s.films);
        ENGINE.serve(shell, ls, card, needs, now);
        let mut ready = false;
        // Coming back, a film is heard on until its window has landed: seen
        // again it catches up first, over the loop, and the glide with its
        // picture fell to 12 fps (kit 20's log, lines 3145 to 3190).
        let glides = s.reel.hidden() && shell.opening_app();
        if open && needs && !glides && (calm || s.reel.wants.opens() || s.n > 0 || s.reel.hidden())
        {
            if ENGINE.ready() {
                ready = s.take(shell, gfx, pc, pages, ls);
                if ready && s.reel.hidden() {
                    s.unhide(ls, card, now);
                }
                if s.short && s.reel.wants.opens() {
                    s.reel.wants.refused(reel::NO_ROOM);
                }
            } else if ENGINE.failed() && s.reel.wants.opens() {
                s.reel.wants.refused("The film player isn't on the card");
            } else {
                s.soon = 1;
            }
        }
        if s.reel.hidden() {
            s.unseen(ls, gfx, card, now);
            if glides {
                // (the landing may be the last thing that moves)
                s.soon = s.soon.min(4);
            }
            return;
        }
        // (with no film the cards are walked once the start is over, or as
        // soon as the ring's Videos card is looked at)
        let looked_at = open || on_card;
        if !ready && !(calm && (looked_at || now_ms > 20_000)) {
            return;
        }
        if !s.reel.walked() {
            // Both cards, before they are walked.
            if !ls.card_tried {
                ls.card_tried = true;
                *card = take_card();
            }
            if ls.cf.is_none() {
                *ls.cf = take_cf_card();
            }
        }
        if ready || !s.reel.wants.full {
            s.widen(gfx);
        }
        if s.n == 0 {
            // No film yet: the finding alone.
            rp_hal_x51v::cardsink::settle_sd();
            let more = s.reel.find(s.films, &mut cards(card, ls.cf));
            // (to its end without a sleep between two folders: with one a
            // wake the two cards' 857 folders took minutes, and the card in
            // use held the voltage up all that time; the X51v, 2026-12-28)
            if more {
                s.soon = 1;
            }
            return;
        }
        rp_hal_x51v::cardsink::settle_sd();
        let began = rt::ticks();
        let most = if calm { 12 } else { 7 } * TICKS_MS;
        // In slices: between two the film's thread has its turn.
        loop {
            let slice = rt::ticks();
            let mut cut = false;
            let more = live(|f| {
                s.slice(f, shell, ls, gfx, card, (ready, calm, now), &mut || {
                    cut = rt::ticks().wrapping_sub(slice) >= SLICE;
                    !cut
                })
            });
            if more != Some(true) || !cut || rt::ticks().wrapping_sub(began) >= most {
                break;
            }
        }
        // Held up or over on the card: put away, its picture kept.
        if on_card && live(|f| s.reel.rests(&f.film)) == Some(true) {
            s.leave(ls, gfx, card, now);
        }
    });
}

/// The film an unattended test plays (`files::tap_film`).
pub(super) const ALONE: bool = option_env!("RP_TODAY_AUTO_FILM").is_some();

/// That film, one without a sound, with nothing pacing it and none of it
/// shown: how fast the pictures are drawn (docs/drivers/video.toml
/// "decode"). Dell's decoder was fed its pictures from memory by a program of
/// its own (`rp-wmdec`); ours is the player as it is, in the whole system,
/// with its clock put on to each picture's time.
const RACE: bool = option_env!("RP_TODAY_FILM_RACE").is_some();

/// The whole processor's share over 20 s of a film, begun 3 s into it, told
/// once: the length Dell's figure was taken over (`rp-wmdrivers`' video_cpu:
/// what an idle-priority counter lost). All the time the loop did not rest,
/// whatever it did, and the film's own thread in the loop's sleeps
/// (`beside`): each moment once. (Until 2026-12-31 the thread's whole time
/// was added, and the X51v's first run read 154 %.) `beside` is asked once,
/// as a turn begins, so it is a guess; what the processor did not sleep
/// ([`rt::slept`]: the loop, every thread, every interrupt) is the figure
/// to hold against Dell's, told first.
///
/// Rule 0: a counter of lowest priority, Dell's way, keeps the processor busy
/// and hot and can't see what it slows; ours reads counts the OS keeps anyway.
#[inline(never)]
#[optimize(size)]
fn whole_share((spent, beside): (u32, u32), c: Counts) {
    static FROM: rt::Global<Option<(u32, u32, (u32, u32), Counts, (u32, u32))>> =
        rt::Global::new(None);
    static BEGAN: rt::Global<Option<u32>> = rt::Global::new(None);
    static TOLD: rt::Global<bool> = rt::Global::new(false);
    let now = rt::ticks();
    let began = BEGAN.with(|b| *b.get_or_insert(now));
    if TOLD.with(|t| *t) {
        return looks::tell();
    }
    if now.wrapping_sub(began) < 3_000 * TICKS_MS {
        return;
    }
    let rested = super::power::rest_so_far();
    let slept = rt::slept();
    let (t, r, s, was, z) =
        FROM.with(|f| *f.get_or_insert((now, rested, (spent, beside), c, slept)));
    let all = now.wrapping_sub(t);
    if all == 0 {
        SLEEPS.with(|s| *s = Default::default());
        CUT_MS.with(|m| *m = 0);
        looks::begin();
    }
    if all < 20_000 * TICKS_MS {
        return;
    }
    looks::end();
    TOLD.with(|t| *t = true);
    let busy = all.saturating_sub(rested.wrapping_sub(r));
    let (thread, beside) = (spent.wrapping_sub(s.0), beside.wrapping_sub(s.1));
    let share = (u64::from(busy) + u64::from(beside)) * 1000 / u64::from(all);
    told_split();
    let (whole, cuts) = SLEEPS.with(|s| *s);
    let _ = rp_logln!(
        RunLog,
        "films: the loop's sleeps: {} the film's own to their end, {} others'; cut short by (its number, times) {:?}, {} ms slept in those",
        whole[0],
        whole[1],
        cuts,
        CUT_MS.with(|m| *m) / TICKS_MS
    );
    let (asleep, sleeps) = (slept.0.wrapping_sub(z.0), slept.1.wrapping_sub(z.1));
    let awake = u64::from(all.saturating_sub(asleep)) * 1000 / u64::from(all);
    let _ = rp_logln!(
        RunLog,
        "films: the processor not asleep {}.{} % of {} ms, {sleeps} sleeps",
        awake / 10,
        awake % 10,
        all / TICKS_MS
    );
    let _ = rp_logln!(
        RunLog,
        "films: the whole processor over {} ms of it: {}.{} %; the loop awake {} us, the film's thread {} us, {} of it beside that; {} pictures shown, {} left out or late",
        all / TICKS_MS,
        share / 10,
        share % 10,
        busy / 13 * 4,
        thread / 13 * 4,
        beside / 13 * 4,
        c.shown.wrapping_sub(was.shown),
        (c.passed + c.unseen + c.jumped).wrapping_sub(was.passed + was.unseen + was.jumped)
    );
}

/// The loop's sleeps while the share is taken, for an unattended test: how
/// many the film asked for and ran their time, all others that did, and what
/// ended the ones cut short, by its number ([`rt::woken_by`]; 199 none).
/// Found 2026-12-31: the film asks for a look each 40 ms and the X51v's loop
/// went round 78 times a second.
static SLEEPS: rt::Global<([u32; 2], [(u8, u32); 8])> = rt::Global::new(([0; 2], [(0, 0); 8]));

pub(super) fn woken(who: Who, cut: bool, slept: u32) {
    let by = if cut {
        rt::woken_by().unwrap_or(199) as u8
    } else {
        0
    };
    SLEEPS.with(|(whole, cuts)| {
        if !cut {
            whole[usize::from(who != Who::Film)] += 1;
        } else if let Some(c) = cuts.iter_mut().find(|c| c.1 == 0 || c.0 == by) {
            *c = (by, c.1 + 1);
        }
    });
    CUT_MS.with(|m| *m += if cut { slept } else { 0 });
}
/// The time slept in the ones cut short (ticks).
static CUT_MS: rt::Global<u32> = rt::Global::new(0);

/// Where the film's thread's cycles go, for an unattended test: the
/// processor's own counters round each of its turns, the two sets in turn.
static SPLIT: rt::Global<(pmu::Tally, usize)> = rt::Global::new((
    pmu::Tally {
        spans: [0; 2],
        cycles: [0; 2],
        events: [[0; 3]; 2],
    },
    0,
));

/// The third set's: cycles, and what [`CODE`] counts.
static MISSES: rt::Global<(u64, [u64; 3])> = rt::Global::new((0, [0; 3]));
/// Counted every third turn: why code is waited for.
const CODE: [pmu::Event; 3] = [
    pmu::Event::IcacheMiss,
    pmu::Event::ItlbMiss,
    pmu::Event::DcacheWriteback,
];

/// Where the processor is, looked at some 130 times a second while the share is
/// taken, for an unattended test: which code the time goes to, the loop's,
/// the threads' and the programs' alike, and its idle.
mod looks {
    use super::{ALONE, RunLog, rt};

    const HZ: u32 = 124;
    const WORDS: usize = if ALONE { 2 * 21 * HZ as usize } else { 0 };
    static ROOM: rt::Slot<[u32; WORDS]> = rt::Slot::new();
    /// The places sorted, and how far they are told.
    static LEFT: rt::Global<Option<(&'static mut [u32], usize)>> = rt::Global::new(None);

    pub(super) fn begin() {
        if !ALONE {
            return;
        }
        let Some(room) = ROOM.put_with(|| [0; WORDS]) else {
            return;
        };
        if rt::start_spare_sampling(rp_hal_mem::words_as_bytes_mut(room), HZ).is_err() {
            let _ = rp_logln!(RunLog, "LOOKS none: the spare timer is taken");
        }
    }

    pub(super) fn end() {
        if !ALONE {
            return;
        }
        let Some((buf, n, lost)) = rt::stop_kernel_sampling() else {
            return;
        };
        let Some(words) = rp_hal_mem::bytes_as_words_mut(buf) else {
            return;
        };
        let n = n as usize;
        for k in 0..n {
            words[k] = words[2 * k] & !15;
        }
        let words = &mut words[..n];
        words.sort_unstable();
        let _ = rp_logln!(RunLog, "LOOKS {n} in the 20 s, {lost} lost");
        LEFT.with(|l| *l = Some((words, 0)));
    }

    /// A line of them, a pass at a time: the log has room for no more.
    pub(super) fn tell() {
        LEFT.with(|l| {
            let Some((words, from)) = l else { return };
            // (a place and how often, both in hexadecimal; 0, 0: the end)
            let mut some = [(0u32, 0u32); 8];
            for to in &mut some {
                let Some(&at) = words.get(*from) else { break };
                let n = words[*from..].iter().take_while(|&&w| w == at).count();
                *from += n;
                *to = (at, n as u32);
            }
            let _ = rp_logln!(RunLog, "LOOKS AT {some:x?}");
            if some[7].1 == 0 {
                *l = None;
            }
        });
    }
}

/// Where the film's turns went: waiting or working, and the picture's pieces
/// on their way to the 2700G's memory.
#[inline(never)]
#[optimize(size)]
fn told_split() {
    SPLIT.with(|t| {
        let _ = rp_logln!(RunLog, "PROFILE the film's thread: {}", t.0.split());
    });
    let [sent, by_hand, waited, wrong, looked] = SENT.with(|s| *s);
    let _ = rp_logln!(
        RunLog,
        "films: {sent} pieces sent by DMA, {by_hand} more stored by the processor, {} us waited; {looked} words read back, {wrong} wrong",
        waited / 13 * 4
    );
    let (cycles, [code, table, back]) = MISSES.with(|m| *m);
    let each = |n: u64| n * 1_000_000 / cycles.max(1);
    let _ = rp_logln!(
        RunLog,
        "PROFILE the film's thread, in a million cycles: {} code lines fetched, {} looks through the page tables for code, {} data lines written back",
        each(code),
        each(table),
        each(back)
    );
}

/// `f`, counted.
fn split<R>(f: impl FnOnce() -> R) -> R {
    let set = SPLIT.with(|t| {
        t.1 = (t.1 + 1) % (pmu::SETS.len() + 1);
        t.1
    });
    if set == pmu::SETS.len() {
        let span = pmu::start(CODE);
        let r = f();
        let c = pmu::read(span);
        MISSES.with(|m| {
            m.0 += u64::from(c.cycles);
            for (sum, e) in m.1.iter_mut().zip(c.events) {
                *sum += u64::from(e);
            }
        });
        return r;
    }
    let span = pmu::start(pmu::SETS[set]);
    let r = f();
    let counts = pmu::read(span);
    SPLIT.with(|t| t.0.add(set, counts));
    r
}

/// The loop holds the film at most this long at a time (ticks).
const SLICE: u32 = 3 * TICKS_MS;

impl Side {
    /// One hold of the film by the loop. Whether there is more to do.
    #[inline(never)]
    #[optimize(size)]
    #[allow(clippy::too_many_arguments)]
    fn slice(
        &mut self,
        f: &mut Shared,
        shell: &mut Shell,
        ls: &mut Loop<'static>,
        gfx: &mut Gfx,
        card: &mut Option<(Card, u32)>,
        (ready, calm, now): (bool, bool, u32),
        time: &mut dyn FnMut() -> bool,
    ) -> bool {
        let began = rt::ticks();
        // (shut away meanwhile, locked: held up)
        if !shell.film_front() && f.film.playing() {
            f.film.play(false, wall());
        }
        let lost = f.lost.take();
        let mut p = reel::Parts {
            film: &mut f.film,
            engine: &mut Behind,
            films: &mut *self.films,
            file: &mut *self.file,
            cards: cards(card, ls.cf),
            room: &mut ls.map_scratch[..ROOM],
            wall: wall(),
            now,
        };
        if let Some(why) = lost {
            self.reel.lost(&mut p, why);
        }
        let more = self.reel.pass(&mut p, ready, calm, time);
        f.aside = self.reel.looking();
        self.display(f, shell, gfx);
        self.still = !shell.motion_allowed();
        self.slide(f);
        if ALONE && f.film.playing() && !f.film.seeking() {
            whole_share((f.spent, f.beside), f.film.counts().0);
        }
        self.cost.1 = self.cost.1.wrapping_add(rt::ticks().wrapping_sub(began));
        self.cost.2 += 1;
        let is = (f.film.playing(), f.film.seeking());
        let was = core::mem::replace(&mut self.was, is);
        // (a film opened by any way, paused too, finds the thread at rest)
        if was != is || is.1 || (f.film.is_open() && RESTS.with(|r| *r)) {
            wake();
        }
        // A drag on its bar: one line for all of it, then the wait for the
        // place it was let go at.
        let drag = f.film.dragged();
        if let Some(n) = drag {
            let since = self.drag.map_or(now, |d| d.0);
            self.drag = Some((since, n));
        } else if let Some((since, n)) = self.drag.take() {
            self.asked = now;
            let _ = rp_logln!(
                RunLog,
                "films: dragged along the bar for {} ms: {n} pictures shown",
                now.wrapping_sub(since)
            );
        }
        if is.1 && !was.1 {
            self.asked = now;
        } else if was.1
            && !is.1
            && drag.is_none()
            && !f.aside
            && let Some((((w, h), _), s)) = f.film.size().zip(f.film.shown())
        {
            let _ = rp_logln!(
                RunLog,
                "films: the picture at {} ms ({w} x {h}{}) {} ms after it was asked for",
                s.time / 1000,
                if s.turn == Turn::Left { ", turned" } else { "" },
                now.wrapping_sub(self.asked)
            );
            let w = WAY.with(|w| {
                w.told = true;
                *w
            });
            let us = |t: u32| t / 13 * 4;
            let _ = rp_logln!(
                RunLog,
                "films: the way there: {} ms since it began, {}{} us; the key picture {} ms before; card {} reads, {} bytes, {} us, one {} at most; {} pictures drawn in {} turns, {} us; the file {} KB",
                (wall() - w.since) / 1000,
                if w.opened { "opened and " } else { "" },
                format_args!("found in {}", us(w.find)),
                (s.time - w.key) / 1000,
                w.reads,
                w.bytes,
                us(w.card),
                us(w.longest),
                w.drawn.1.wrapping_sub(w.drawn.0),
                w.turns,
                us(w.drawing),
                self.file.size / 1024
            );
        }
        if !is.0 {
            self.watched = now;
        } else if now.wrapping_sub(self.watched) >= 10_000 {
            self.steady(f, now);
        }
        if was != is || is.1 || (self.waits.is_some() && self.full.is_none()) {
            self.changed = now;
        }
        // Its pictures and the bar are the thread's, its sound the ring's,
        // its file read seconds ahead, and its clock goes by the wall between
        // two looks at the sound. A look is a whole round of the loop, 2.9 ms
        // on the X51v (2026-12-31), so while it only plays there is one about
        // each picture, and a read hurries it no more: one a look is 400 KB
        // a second, three times the most the decoder keeps up with, and each
        // picture taken leaves room that the next look reads for. Sooner for
        // a second after something changed (a press, a jump, the full screen
        // coming up), and at once while its sound is short or three looks
        // running found more (sound and pictures far apart in the file take
        // more reads for the same film), until one finds none.
        let calm = is.0 && now.wrapping_sub(self.changed) >= 1_000;
        let (soon, why) = match (more, calm) {
            (true, false) => (1, 0),
            (true, true) if f.film.runs_short() || self.behind >= 3 => (1, 1),
            (true, true) => (40, 2),
            (false, true) => (40, 3),
            (false, false) if is.0 => (16, 4),
            (false, false) => (u32::MAX, 4),
        };
        self.behind = if more {
            self.behind.saturating_add(1)
        } else {
            0
        };
        self.soon = soon;
        self.why[why] = self.why[why].wrapping_add(1);
        if self.reel.plays(&f.film) {
            shell.watched();
        }
        more
    }
}

/// The reel's parts of what `$s` and `$f` hold, over the cards.
macro_rules! parts {
    ($s:expr, $f:expr, $ls:expr, $card:expr, $now:expr) => {
        reel::Parts {
            film: &mut $f.film,
            engine: &mut Behind,
            films: &mut *$s.films,
            file: &mut *$s.file,
            cards: cards($card, $ls.cf),
            room: &mut $ls.map_scratch[..ROOM],
            wall: wall(),
            now: $now,
        }
    };
}

impl Side {
    /// How steadily the film played since the last such line: every break in
    /// its sound, every picture up too long.
    #[inline(never)]
    #[optimize(size)]
    fn steady(&mut self, f: &mut Shared, now: u32) {
        let since = core::mem::replace(&mut self.watched, now);
        let s = f.film.steady();
        let _ = rp_logln!(
            RunLog,
            "films: in {} ms: breaks in its sound: {}; pictures up too long: {}",
            now.wrapping_sub(since),
            s.sound,
            s.pictures
        );
    }

    /// What the film took since the last such line, and from here on.
    #[optimize(size)]
    fn cost(&mut self, f: &mut Shared, what: &str, now: u32) {
        let (since, loop_, passes) = core::mem::replace(&mut self.cost, (now, 0, 0));
        let thread = core::mem::take(&mut f.spent);
        let _ = rp_logln!(
            RunLog,
            "films: {what} for {} ms: its thread {} us, the loop's part {} us in {passes} passes; looks with more to read {:?} (changing, behind, calm), with none (calm, changing)",
            now.wrapping_sub(since),
            thread / 13 * 4,
            loop_ / 13 * 4,
            core::mem::take(&mut self.why)
        );
        // The line films are held against each other (and Dell's player) by:
        // kind, size, rate, the CPU's share, what came late or not at all.
        let ms = u64::from(now.wrapping_sub(since)).max(1);
        let share = (u64::from(thread) + u64::from(loop_)) * 4 / 13 / ms;
        let [kind, sound] = f.film.kinds();
        fn name(k: &[u8; 4]) -> &str {
            core::str::from_utf8(k).unwrap_or("?").trim_end()
        }
        let ((w, h), _) = f.film.size().unwrap_or_default();
        let each = f.film.length().1.max(1);
        let c = f.film.counts().0;
        self.steady(f, now);
        let _ = rp_logln!(
            RunLog,
            "films: FILM {} {w} x {h} at {}.{:02} a second, sound {}: {what}, CPU {}.{} % of {ms} ms; since it opened {} drawn, {} shown, {} late, {} dropped, {} lost",
            name(&kind),
            1_000_000 / each,
            100_000_000 / each % 100,
            name(&sound),
            share / 10,
            share % 10,
            c.drawn,
            c.shown,
            c.unseen,
            c.passed + c.jumped,
            c.faults
        );
    }

    /// The app minimized: a film that plays is heard on, and everything of
    /// the 2700G it had is given back (Today's motion needs the plane and
    /// the flips, the apps' pictures the memory). False: none plays.
    #[inline(never)]
    #[optimize(size)]
    fn hide(
        &mut self,
        ls: &mut Loop<'static>,
        gfx: &mut Gfx,
        card: &mut Option<(Card, u32)>,
        now: u32,
    ) -> bool {
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        rp_hal_x51v::cardsink::settle_sd();
        let hid = live(|f| {
            if !self.reel.hide(&mut parts!(self, f, ls, card, now)) {
                return false;
            }
            self.full_off(f);
            f.screen.hide(&mut f.film.port().regs);
            self.cost(f, "seen", now);
            true
        }) == Some(true);
        if hid {
            self.give_back(gfx);
        }
        hid
    }

    /// The app back, the 2700G's part lent anew: the film seen again.
    #[optimize(size)]
    fn unhide(&mut self, ls: &mut Loop<'static>, card: &mut Option<(Card, u32)>, now: u32) {
        let _ = live(|f| {
            self.cost(f, "heard alone", now);
            self.reel.unhide(&mut parts!(self, f, ls, card, now));
        });
        // (the wait for its picture is told as a seek's)
        self.was = (false, false);
        wake();
    }

    /// The loop's pass over a film nobody sees; over, or held up by a song
    /// begun, it is shut.
    #[inline(never)]
    #[optimize(size)]
    fn unseen(
        &mut self,
        ls: &mut Loop<'static>,
        gfx: &mut Gfx,
        card: &mut Option<(Card, u32)>,
        now: u32,
    ) {
        rp_hal_x51v::cardsink::settle_sd();
        let began = rt::ticks();
        let had = self.sounds.is_some();
        let more = live(|f| {
            if f.lost.take().is_some() || !(f.film.playing() || f.film.over() || had) {
                return None;
            }
            let mut p = parts!(self, f, ls, card, now);
            self.reel
                .unseen_pass(&mut p, &mut || rt::ticks().wrapping_sub(began) < SLICE)
        })
        .flatten();
        self.cost.1 = self.cost.1.wrapping_add(rt::ticks().wrapping_sub(began));
        self.cost.2 += 1;
        match more {
            Some(more) => self.soon = if more { 1 } else { u32::MAX },
            None => self.leave(ls, gfx, card, now),
        }
    }

    /// The film shut, its place kept, and all it had given back.
    #[inline(never)]
    #[optimize(size)]
    fn leave(
        &mut self,
        ls: &mut Loop<'static>,
        gfx: &mut Gfx,
        card: &mut Option<(Card, u32)>,
        now: u32,
    ) {
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        rp_hal_x51v::cardsink::settle_sd();
        let _ = live(|f| {
            let ((c, refused), (taken, slowest, direct)) = (
                f.film.counts(),
                (f.screen.taken, f.screen.slowest, f.screen.direct),
            );
            let hidden = self.reel.hidden();
            self.cost(f, if hidden { "heard alone" } else { "seen" }, now);
            self.reel.leave(&mut parts!(self, f, ls, card, now));
            f.aside = false;
            self.full_off(f);
            f.screen.hide(&mut f.film.port().regs);
            let _ = rp_logln!(
                RunLog,
                "films: shut at {now} ms, its sound heard to {} ms: {c:?}, {refused} requests refused; {taken} pictures by the chip's list, {} us at most{}",
                self.heard.1 / 1000,
                slowest / 13 * 4,
                if direct {
                    ", then written straight"
                } else {
                    ""
                }
            );
        });
        self.give_back(gfx);
    }
}

/// How soon the loop is wanted back for the film (ms).
pub(super) fn soon() -> u32 {
    side(|s| s.soon).unwrap_or(u32::MAX)
}

/// The memory, the chip and the program all given back: before a game, and
/// on the way back to the loader.
pub(super) fn let_go(
    ls: &mut Loop<'static>,
    gfx: &mut Gfx,
    card: &mut Option<(Card, u32)>,
    now: u32,
) {
    let _ = side(|s| {
        if s.n > 0 || s.reel.hidden() {
            s.leave(ls, gfx, card, now);
        }
        s.reel.unkeep(s.films);
        s.let_held(gfx);
    });
    ENGINE.let_go("the 2700G is wanted whole");
}

/// The app's questions of its films, answered into `out`.
#[inline(never)]
#[optimize(size)]
pub(super) fn asked(
    card: &mut Option<(Card, u32)>,
    (what, words): (&[u8], &[u8]),
    out: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<usize, &'static str> {
    side(|s| match what {
        b"CARDFILM" => {
            let mut w = Word::read(words).ok_or("not a word of the player's")?;
            // (a film tapped in File Explorer: opened once the list has come
            // to it, and the one last seen not opened before it)
            if files::film_waits() && matches!(w, Word::Last | Word::State) {
                let whole = s.films.walks().is_none() && s.reel.walked();
                w = files::film(s.films, whole).map_or(Word::State, Word::Open);
            }
            let version = s.films.version;
            let was = core::mem::replace(&mut s.told, (version, 0));
            if was.1 > 0 {
                let _ = rp_logln!(
                    RunLog,
                    "films: the app at rest heard of the list's version {version} after {}, ticks {}",
                    was.0,
                    was.1
                );
            }
            let look = matches!(w, Word::State | Word::Card);
            let n = if let Some(n) = live(|f| {
                s.reel.word(w, &mut f.film, wall());
                s.reel.say(&f.film, version, out)
            }) {
                if !look {
                    wake();
                }
                n
            } else {
                // (no film yet: its wants alone)
                s.reel.first_word(w, version, out)
            };
            if w == Word::Card
                && s.reel.hidden()
                && let Some(p) = out.first_mut().filter(|p| **p == b'p')
            {
                *p = b'o';
            }
            Ok(n)
        }
        b"CARDFILMS" => {
            let from = core::str::from_utf8(words)
                .ok()
                .and_then(|w| w.parse().ok())
                .unwrap_or(0);
            let looking = s.films.walks().is_some() || s.films.forgetful() || !s.reel.walked();
            Ok(filmwords::list(s.films, from, looking, out))
        }
        b"CARDFILMPIC" => {
            // (`film strip`: of the one kept large)
            let mut w = core::str::from_utf8(words).unwrap_or("").split(' ');
            let n = w.next().and_then(|w| w.parse().ok()).ok_or("which film?")?;
            let (c, start) = card.as_mut().ok_or("no card")?;
            rp_hal_x51v::cardsink::settle_sd();
            if let Some(strip) = w.next().and_then(|w| w.parse().ok()) {
                let large = s.films.large;
                if large.key != s.films.key(n) {
                    return Err("not the film kept large");
                }
                return rp_player::largepic::read(c, *start, large, strip, out);
            }
            s.films.picture(c, *start, n, out)
        }
        b"CARDFILMBAR" => {
            let part = filmwords::bar_part(words).ok_or("no such rows")?;
            // (one byte: its plane isn't there yet, ask again)
            let Some(at) = s.bar else {
                *out.first_mut().ok_or("no room")? = b'-';
                return Ok(1);
            };
            bar_in(at as usize, part, out, body)?;
            Ok(0)
        }
        _ => {
            // (a film up, or being put away: its place is news soon)
            let busy = s.films.walks().is_some()
                || s.films.forgetful()
                || !s.reel.walked()
                || s.reel.kept_at().is_some()
                || s.n > 0 && !s.reel.hidden();
            Ok(filmwords::ring_list(s.films, busy, out))
        }
    })
    .unwrap_or(Err("no films in this image"))
}

/// Columns `a` to `b` of the bar into its plane, a panel row at a time; the
/// film held only while rows are written ([`filmwords::bar_pieces`]).
fn bar_in(
    at: usize,
    (a, b): (u16, u16),
    room: &mut [u8],
    body: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<(), &'static str> {
    const LEFT: usize = SLIDE + BAR.0 as usize;
    let (a, b) = (usize::from(a), usize::from(b));
    // Whole words: a pixel at either end read back.
    let (from, to) = ((LEFT + a) & !1, (LEFT + b).next_multiple_of(2));
    let (head, wide) = (2 * (LEFT + a - from), 2 * (b - a));
    let mut row = [0; 2 * (BAR.2 as usize + 2)];
    filmwords::bar_pieces(wide, room, body, &mut |first, part| {
        live(|f| {
            let vram = &mut f.film.port().vram;
            for (y, px) in part.chunks_exact(wide).enumerate() {
                let line = at + (usize::from(BAR.1) + first + y) * BAR_STRIDE + 2 * from;
                let row = &mut row[..2 * (to - from)];
                let last = row.len() - 4;
                vram.read(line, &mut row[..4]);
                vram.read(line + last, &mut row[last..]);
                row[head..head + wide].copy_from_slice(px);
                for (k, w) in row.as_chunks::<4>().0.iter().enumerate() {
                    vram.write(line + 4 * k, u32::from_le_bytes(*w));
                }
            }
        })
        .is_some()
    })
}

// ---- In a recording ----

/// What the recording under way was told of the film.
static TOLD: rt::Global<rp_capture::film::Told> = rt::Global::new(rp_capture::film::Told::NONE);

/// R1243: the film's changes into the recording
/// ([`rp_capture::event::FILM`]), by the loop, from what it and the film's
/// thread know already; nothing looked at while none is made.
#[inline(never)]
#[optimize(size)]
pub(super) fn event(
    recording: &mut Recording,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
) {
    // (a stream to LegacySync's page doesn't play the film's file)
    if !recording.to_card() {
        TOLD.with(|t| *t = rp_capture::film::Told::NONE);
        return;
    }
    let _ = side(|s| {
        let is = live(|f| {
            let (n, at, runs) = s.reel.glass(&f.film, wall())?;
            let (turn, room) = match s.full {
                Some(_) => (Turn::Left, (0, 0, 480, 640)),
                None => (Turn::Upright, PAGE),
            };
            let place = s
                .reel
                .picture(&f.film)
                .filter(|_| !s.reel.hidden())
                .and_then(|(_, size)| {
                    if s.on_card {
                        // (on the ring's card: where it lies, if it does)
                        return f.screen.on.map(|l| l.lay);
                    }
                    lay(size.0, size.1, turn, room)
                })
                .map_or([0; 4], |l| [l.at.0, l.at.1, l.out.0, l.out.1]);
            Some((n, at, runs, place, f.slide.goal() > 0))
        })
        .flatten();
        let film = is.and_then(|(n, at, runs, place, bar)| {
            let (on, path, size) = s.films.place(n)?;
            Some(rp_capture::film::Film {
                runs,
                full: s.full.is_some(),
                bar,
                cf: on == 1,
                at: place,
                ms: (at / 1000) as u32,
                size: size as u32,
                path,
            })
        });
        let Some(head) = TOLD.with(|t| t.news(now_ms, film.as_ref())) else {
            return;
        };
        let path = film.map_or(&[][..], |f| f.path);
        super::recorder::rec_with_dyn(recording, card, &mut |rec, sink| {
            rec.event_with(now_ms, rp_capture::event::FILM, &head, path, sink);
        });
    });
}

// ---- Its sound ----

/// The film's next sound for the player (`Os::film_read`), on whichever
/// thread decodes.
pub(super) fn sound_read(out: &mut [u8]) -> usize {
    live(|f| f.film.sound(&mut Behind, out))
        .flatten()
        .unwrap_or(0)
}

/// The film's sound and the Music player told of each other, before the
/// player's pass: the film's stream played while it plays, the player's
/// Pause the film's, and what was heard the film's clock.
#[inline(never)]
#[optimize(size)]
pub(super) fn sound_pass(now: u32) {
    let _ = side(|s| {
        if s.n == 0 && s.sounds.is_none() && !s.reel.hidden() {
            // (closed amid a seek, its sound was gone before it)
            player::FILM_OPEN.with(|o| *o = false);
            return;
        }
        // (one lock at a time: the sound's thread takes the film's inside
        // its own)
        let at = live(|f| {
            let own = !f.aside;
            let stream = f.film.stream().filter(|_| own && f.film.is_open());
            let open = own && f.film.has_sound();
            (stream, f.film.playing() && own, f.film.time(), open)
        });
        let (stream, playing, time, open) = at.unwrap_or((None, false, 0, false));
        player::FILM_OPEN.with(|o| *o = open);
        let had = s.sounds;
        let mut heard = None;
        let mut hold = None;
        let mut seek = false;
        sound::with(|p| {
            sound::bt(|bt| {
                let Some(m) = p.music.as_mut() else { return };
                let mut rest = false;
                match (m.film, stream) {
                    // Its sound stopped by the owner, or a song begun over
                    // it: the film held up with it.
                    (None, Some(n)) if had == Some(n) => {
                        s.sounds = None;
                        hold = playing.then_some(false);
                    }
                    (Some(a), Some(b)) if a == b => {
                        if core::mem::take(&mut m.film_key) {
                            hold = Some(!playing);
                        } else if m.paused == playing {
                            if playing && m.film_kept == Some(0) {
                                // (what it had left was played over)
                                m.film_kept = None;
                                seek = true;
                            }
                            m.paused = !playing;
                            rest = !playing;
                        }
                    }
                    // Another stream: this one ended first, its ring still.
                    (Some(_), _) => {
                        m.film_off();
                        s.sounds = None;
                        rest = true;
                    }
                    (None, Some(n)) if playing => {
                        m.film(n);
                        s.sounds = Some(n);
                    }
                    (None, _) => {
                        if stream.is_none() {
                            s.sounds = None;
                        }
                    }
                }
                let hs = m.pace.is_some();
                if let (Some(n), false) = (m.film, m.paused) {
                    let us = if hs {
                        bt.as_ref()
                            .map(|b| m.film_played(player::music_lead(b) as usize + m.fill))
                    } else {
                        p.dma
                            .as_mut()
                            .and_then(rp_hal_api::DmaRing::position)
                            .and_then(|pos| m.film_heard(pos, p.ring.len()))
                    };
                    heard = us.map(|us| (n, us));
                }
                if let (true, Some(b)) = (rest, bt) {
                    b.hs_idle = Some(now.wrapping_sub(player::HS_PAUSE_MS + 1));
                    b.svc.music_rest();
                }
            });
        });
        // Only what is new: a place told twice would hold the clock back.
        let heard = heard.filter(|h| h.0 != s.heard.0 || h.1 > s.heard.1);
        if let Some(h) = heard {
            s.heard = h;
        }
        if heard.is_some() || hold.is_some() || seek {
            let _ = live(|f| {
                if let Some(on) = hold {
                    f.film.play(on, wall());
                }
                if seek {
                    f.film.seek(time);
                }
                if let Some((n, us)) = heard {
                    f.film.heard(n, us, wall());
                }
            });
        }
    });
}
