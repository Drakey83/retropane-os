//! Each app's own memory, as the shell gives it (O5 P5,
//! docs/design/app-processes.md): opened with what the app's file asks,
//! kept while it is open or warm, and, when another needs the room, the
//! app left longest ago put away whole, compressed, with its pictures;
//! from there the card tier takes it (R788, R814). Opened again it comes
//! back where it was.
//!
//! Rule 0: Windows Mobile closed the app left longest ago when memory ran
//! short, its place lost; Linux pages 4 KB at a time, so the app coming
//! back faults on every page it touches, each a card read. Ours puts an
//! app away and brings it back in one go: sequential, once, before its
//! first frame, and never while anything else is free.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_kernel_os::{
    free_frames, room_at, room_close, room_frames, room_len, room_open, room_page, room_settle,
};
use rp_today::program::{Coming, PROGRAMS, Placed, Refused, Room};

const PAGE: usize = 4096;

/// Pages always left free (1 MiB): page tables, and what the kernel lends.
const LEFT_FREE: usize = 256;

/// Pages left free ([`LEFT_FREE`]). The paging test leaves all but 1.2 MB
/// of what was free at its first opening, so a few apps fill the memory.
pub(super) fn left_free() -> usize {
    static FEW: rt::Global<usize> = rt::Global::new(0);
    if !PAGING_TEST {
        return LEFT_FREE;
    }
    FEW.with(|f| {
        if *f == 0 {
            *f = free_frames().0.saturating_sub(300).max(1);
        }
        *f
    })
}

/// The most pages one program can ask for.
pub(super) fn largest() -> usize {
    room_frames(rp_kernel_os::ROOM)
}

/// When each program was last opened, for which goes first.
static OPENED: rt::Global<([u32; PROGRAMS.len()], u32)> = rt::Global::new(([0; PROGRAMS.len()], 0));

fn opened(n: usize) {
    OPENED.with(|(at, clock)| {
        *clock = clock.wrapping_add(1);
        if let Some(a) = at.get_mut(n) {
            *a = *clock;
        }
    });
}

/// Program `n`'s memory given back (what it was is gone).
fn shut(n: usize) {
    walled::forget(n);
    room_close(n);
}

/// The program a press is reading into its memory ([`Pressed`]): it isn't
/// the shell's yet, so nothing else knows whose the pages are.
static PRESSED: rt::Global<Option<usize>> = rt::Global::new(None);

/// Whether a press's read holds program `n`'s memory.
pub(super) fn pressed(n: usize) -> bool {
    PRESSED.with(|p| *p == Some(n))
}

/// What a press read ahead given back: it was only a guess (it slid off,
/// another program was pressed, a game starts, the card was out, or
/// something that is no guess wants the memory).
pub(super) fn press_gone() {
    if let Some(n) = PRESSED.with(Option::take) {
        shut(n);
    }
}

/// A press's memory (R1189): only what is free over what is always left
/// free, no kept program or picture moved for it, and mapped for the
/// shell alone. Its first piece asks in the storage worker's time.
pub(super) struct Pressed(pub(super) usize);

impl Room for Pressed {
    fn open(&mut self, bytes: usize) -> bool {
        // (the loop gives back what was there before a press is read)
        let free = room_len(self.0) == 0
            && free_frames().0 >= room_frames(bytes) + left_free()
            && room_open(self.0, bytes).is_ok();
        if free {
            PRESSED.with(|p| *p = Some(self.0));
        }
        free
    }
    fn page(&mut self, p: usize, fill: &mut dyn FnMut(&mut [u8; PAGE])) -> bool {
        // (given back meanwhile: nothing of it is anyone's to write)
        pressed(self.0) && room_page(self.0, p, |b| fill(b))
    }
}

/// An opening's: way made for it, as it always was.
struct Opened<'a> {
    shell: &'a mut Shell,
    n: usize,
    bounce: &'a mut [u8],
}

impl Room for Opened<'_> {
    fn open(&mut self, bytes: usize) -> bool {
        make_way(self.shell, self.n, bytes, self.bounce) && room_open(self.n, bytes).is_ok()
    }
    fn page(&mut self, p: usize, fill: &mut dyn FnMut(&mut [u8; PAGE])) -> bool {
        room_page(self.n, p, |b| fill(b))
    }
}

/// The memory of every program the shell holds no more given back (but
/// what a press is reading, [`press_gone`]).
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn sweep(shell: &Shell) {
    for n in 0..PROGRAMS.len() {
        if room_len(n) > 0 && !shell.holds_program(n as u8) && !pressed(n) {
            shut(n);
        }
    }
}

/// Memory for `bytes` more made, the programs left longest ago put away
/// for it, never `n`: `false` when there isn't enough.
#[cfg_attr(target_os = "none", optimize(size))]
fn make_way(shell: &mut Shell, n: usize, bytes: usize, bounce: &mut [u8]) -> bool {
    sweep(shell);
    // (a guess goes before anything kept does)
    if free_frames().0 < room_frames(bytes) + left_free() && !pressed(n) {
        press_gone();
    }
    while free_frames().0 < room_frames(bytes) + left_free() {
        let oldest = OPENED.with(|(at, _)| {
            (0..PROGRAMS.len())
                .filter(|&m| m != n && room_len(m) > 0 && shell.is_warm(m as u8))
                .min_by_key(|&m| at[m])
        });
        let Some(m) = oldest else {
            // (what is left free is spare: used before an app is refused)
            return free_frames().0 >= room_frames(bytes);
        };
        if !put_away(shell, m, n, bounce) {
            shell.drop_warm(m as u8);
            shut(m);
        }
    }
    true
}

/// Program `n`'s memory compressed into the pictures' store and its pages
/// given back (nothing of program `keep`'s moved to the card for it);
/// `false`: no room there, and it is where it was.
#[cfg_attr(target_os = "none", optimize(size))]
fn put_away(shell: &Shell, n: usize, keep: usize, bounce: &mut [u8]) -> bool {
    let Some(z) = shell.frozen() else {
        return false;
    };
    let bytes = room_len(n);
    if bytes == 0 {
        return false;
    }
    let t0 = rt::ticks();
    let before = z.bytes();
    walled::forget(n);
    room_settle(n);
    let owner = Shell::warm_owner_of(n as u8);
    let mut get = |at: usize, out: &mut [u8]| {
        for (k, part) in out.chunks_mut(PAGE).enumerate() {
            room_page(n, at / PAGE + k, |p| part.copy_from_slice(&p[..part.len()]));
        }
    };
    while !z.put_memory(owner, bytes, bounce, &mut get) {
        // what is on the card already makes the room
        if !z.release_one(Shell::warm_owner_of(keep as u8)) {
            return false;
        }
    }
    room_close(n);
    let _ = rp_logln!(
        RunLog,
        "room: {} put away in {} us, {bytes} bytes as {}; {} pages free",
        name(n),
        rt::ticks().wrapping_sub(t0) / 13 * 4,
        z.bytes().wrapping_sub(before),
        free_frames().0,
    );
    true
}

/// Program `n`'s memory where it was, brought back if it was put away;
/// `false`: it is lost, and the program opens fresh.
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn bring(shell: &mut Shell, n: usize, bounce: &mut [u8]) -> bool {
    opened(n);
    if room_len(n) > 0 {
        return true;
    }
    let owner = Shell::warm_owner_of(n as u8);
    let Some(z) = shell.frozen() else {
        return false;
    };
    let t0 = rt::ticks();
    let bytes = z.memory(owner);
    // (making way may let this one's go, if it is the oldest kept)
    let back = bytes > 0 && make_way(shell, n, bytes, bounce) && room_open(n, bytes).is_ok() && {
        let took = z.take_memory(owner, bounce, &mut |at, piece| {
            for (k, part) in piece.chunks(PAGE).enumerate() {
                room_page(n, at / PAGE + k, |p| {
                    p[..part.len()].copy_from_slice(part);
                });
            }
        });
        room_settle(n);
        took == Some(bytes)
    };
    if !back {
        z.drop_memory(owner);
        shut(n);
    }
    let _ = rp_logln!(
        RunLog,
        "room: {} {} in {} us ({bytes} bytes)",
        name(n),
        if back {
            "brought back"
        } else {
            "not brought back"
        },
        rt::ticks().wrapping_sub(t0) / 13 * 4,
    );
    back
}

/// Before a game: every program's memory out of its way, so it gets the
/// pages: the kept ones were let go with their pictures
/// (`Shell::drop_all_warm`), the one open and the desktop put away. Which
/// those are, for [`after_game`].
pub(super) fn before_game(shell: &Shell, bounce: &mut [u8]) -> u32 {
    press_gone();
    sweep(shell);
    (0..=walled::DESKTOP)
        .filter(|&n| room_len(n) > 0 && put_away(shell, n, n, bounce))
        .fold(0, |m, n| m | 1 << n)
}

/// What [`before_game`] put away brought back.
pub(super) fn after_game(shell: &mut Shell, away: u32, bounce: &mut [u8]) {
    for n in (0..=walled::DESKTOP).filter(|n| away & 1 << n != 0) {
        let _ = bring(shell, n, bounce);
    }
}

/// Program `n`, for the log.
pub(super) fn name(n: usize) -> &'static str {
    PROGRAMS.get(n).map_or("the desktop", |p| p.0)
}

/// The file `next` reads laid out in room `n` as it comes (R1057), not an
/// app's: mapped in `domain`, with `tail` bytes more after what the file
/// asks for, its memory made way for as an app's is (os-slim F5: the music decoders, called from the
/// shell's own threads, their opening record and stack in the tail).
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn place_in(
    shell: &mut Shell,
    n: usize,
    next: &mut dyn FnMut(&mut [u8]) -> Option<usize>,
    scratch: &mut [u8],
    (tail, domain): (usize, u32),
) -> Result<Placed, Refused> {
    room_close(n);
    let placed = rp_today::program::load_as_read(
        next,
        room_at(n) as u32,
        scratch,
        &mut |bytes, bounce| {
            make_way(shell, n, bytes + tail, bounce)
                && rp_kernel_os::room_open_in(n, bytes + tail, domain).is_ok()
        },
        &mut |page, fill| room_page(n, page, |p| fill(p)),
    );
    match &placed {
        Ok(_) => room_settle(n),
        Err(_) => room_close(n),
    }
    placed
}

/// How an opening went, for its line in the run log.
pub(super) struct Came {
    /// The program laid out, or why not (`None`: no file on the card).
    pub(super) placed: Option<Result<Placed, Refused>>,
    /// Its file's bytes, those of them a press had read, and the time the
    /// rest took (us).
    pub(super) bytes: usize,
    pub(super) ahead: usize,
    pub(super) read_us: u32,
}

impl Came {
    /// Nothing came.
    pub(super) const fn none() -> Self {
        Self {
            placed: None,
            bytes: 0,
            ahead: 0,
            read_us: 0,
        }
    }
}

/// Program `n`'s file from the card laid out in its own memory, as much as
/// it asks for: what a press read ahead gone on with, or whatever it had
/// before gone. `buf` takes the pieces, `scratch` the relocation table.
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn place(
    shell: &mut Shell,
    (n, file): (usize, rp_today::program::PackRead),
    coming: &mut Coming,
    card: &mut Option<(Card, u32)>,
    (buf, scratch): (&mut [u8], &mut [u8]),
) -> Came {
    let mut came = Came::none();
    let Some((c, start)) = card.as_mut() else {
        *coming = Coming::none();
        press_gone();
        return came;
    };
    if coming.program() == Some(n) && coming.laid() && pressed(n) {
        came.ahead = coming.file().read();
        // (the program's from here on)
        PRESSED.with(|p| *p = None);
    } else {
        press_gone();
        *coming = Coming::new(n, file);
        shell.drop_warm(n as u8);
        shut(n);
    }
    opened(n);
    let t0 = rt::ticks();
    rp_hal_x51v::cardsink::settle_sd();
    // (the way made before the first piece is laid is in the read's time,
    // as the file's own was)
    while coming.wants() {
        let mut room = Opened {
            shell: &mut *shell,
            n,
            bounce: &mut *scratch,
        };
        coming.step((&mut *c, *start), buf, room_at(n) as u32, &mut room);
    }
    came.read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
    came.bytes = coming.file().read();
    came.placed = coming.done(scratch, &mut |p, fill| room_page(n, p, |b| fill(b)));
    *coming = Coming::none();
    match &came.placed {
        // (its code was just written there)
        Some(Ok(_)) => room_settle(n),
        _ => shut(n),
    }
    came
}
