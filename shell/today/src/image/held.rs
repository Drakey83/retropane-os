//! A program the shell holds only while something needs it (os-slim F5,
//! F6, docs/research/os-slim-2026-12-21.md): the music decoders while
//! music plays, TLS while a station is on `https://`. Read from the card
//! when first wanted, laid out in a room of its own mapped in the domain
//! no app holds (`Host::Program`), opened only for the length of a call on
//! the thread that makes it, let go after a minute unused, before a game,
//! or after a fault (and loaded again when next wanted, at most twice a
//! minute).
//!
//! Rule 0: Windows Mobile's codecs and its TLS (schannel) were DLLs mapped
//! into every process that used them, from ROM, for good; Android puts
//! media decoding in a sandboxed process and loads it at boot. Ours is the
//! one place that loads, opens, calls and lets go of any such program, so
//! each new one is a few lines (its stem, room, stack and opening), and
//! every crossing is the kernel's copies with the program's own rights,
//! its answers words the shell checks.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_pxa27x::hosts::{self, Host};
use rp_kernel_os::{Right, app_copy_in, app_copy_out, app_may, room_at, room_close};

/// After a load failed, the next try waits this long (ms): a card without
/// the program is read once a while, not every pass.
const RETRY_MS: u32 = 30_000;

/// The opening record's page, before the stack (the pages after the
/// program's own).
const OPENING: usize = 4096;

/// Where a program is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Now {
    /// Not loaded.
    Gone,
    /// Asked for: the loop loads it next.
    Wanted,
    /// Open: calls cross.
    Open,
    /// A call is crossing (on one thread: another gets "not there").
    Calling,
    /// A call faulted or the load failed: let go, and asked for again
    /// after [`RETRY_MS`].
    Broken,
}

/// An open program: its answering entry, its call area's address, its
/// opening record's (an argument a call may want), the top of its stack,
/// and its memory's parts as opened to it.
#[derive(Clone, Copy)]
pub(crate) struct Opened {
    pub(crate) serve: u32,
    pub(crate) area: u32,
    pub(crate) record: u32,
    pub(crate) sp: u32,
    code: (usize, usize),
    data: (usize, usize),
}

const NONE: Opened = Opened {
    serve: 0,
    area: 0,
    record: 0,
    sp: 0,
    code: (0, 0),
    data: (0, 0),
};

/// What a station needs, still to be asked for ([`station_soon`]): TLS,
/// then the decoders.
static SOON: rt::Global<u8> = rt::Global::new(0);

/// Radio's stations are being looked at: one is likely tapped next. Its
/// two programs load before that, while nothing moves (R1120: loaded on
/// the tap they held the dial's needle still, 102 and 61 ms on the X51v).
pub(super) fn station_soon() {
    SOON.with(|s| *s = 2);
}

/// The loop's part for [`station_soon`], on a pass with nothing moving and
/// the card free: one program asked for, the other on a later pass.
pub(super) fn station_ahead() {
    match SOON.with(|s| {
        let k = *s;
        *s = k.saturating_sub(1);
        k
    }) {
        2 => _ = TLS.ready(),
        1 => _ = decode::ready(),
        _ => {}
    }
}

struct State {
    now: Now,
    open: Opened,
    /// Since when it was unused (ms), while open.
    idle: Option<u32>,
    /// When the last load or call failed (ms).
    failed: Option<u32>,
}

/// One program the shell holds.
pub(crate) struct Held {
    /// Its name in the run log.
    name: &'static str,
    /// Its card file's stem (`DCMUSA.PAK`,... as `cargo xtask load` and
    /// `os-build` put it).
    stem: [u8; 5],
    room: usize,
    /// The stack its calls run on (bytes), after the opening page.
    stack: usize,
    /// Unused this long and it goes (ms).
    idle_ms: u32,
    /// The opening record as this build writes it: the program writes its
    /// area's address in the third word, the first two are the shapes it
    /// must have been built with.
    opening: [u32; 4],
    /// Its call area's length.
    area: usize,
    state: rt::Global<State>,
}

impl Held {
    pub(crate) const fn new(
        name: &'static str,
        (stem, room, stack): ([u8; 5], usize, usize),
        idle_ms: u32,
        (opening, area): ([u32; 4], usize),
    ) -> Self {
        Self {
            name,
            stem,
            room,
            stack,
            idle_ms,
            opening,
            area,
            state: rt::Global::new(State {
                now: Now::Gone,
                open: NONE,
                idle: None,
                failed: None,
            }),
        }
    }

    const fn tail(&self) -> usize {
        OPENING + self.stack
    }

    /// `f` called with the program open on this thread (its domain open
    /// for the call's length, `shut` after); `false` when it is not open
    /// (or busy on another thread), or `f` says it failed (a fault, an
    /// answer that isn't one): then it is let go on the loop's next pass.
    pub(crate) fn call(&self, f: impl FnOnce(&Opened) -> bool) -> bool {
        let Some(o) = self.state.with(|s| {
            (s.now == Now::Open).then(|| {
                s.now = Now::Calling;
                s.open
            })
        }) else {
            return false;
        };
        let ok = hosts::open_for(Host::Program) && f(&o);
        hosts::shut(Host::Program);
        self.state
            .with(|s| s.now = if ok { Now::Open } else { Now::Broken });
        if !ok {
            let _ = rp_logln!(
                RunLog,
                "{}: a call faulted or its answer wasn't one; the program is let go and loaded again when next wanted",
                self.name
            );
        }
        ok
    }

    /// Whether it can be called now; not, it is asked for (the loop's next
    /// [`Self::serve`] loads it).
    pub(crate) fn ready(&self) -> bool {
        self.state.with(|s| match s.now {
            Now::Open | Now::Calling => true,
            Now::Gone => {
                s.now = Now::Wanted;
                false
            }
            Now::Wanted | Now::Broken => false,
        })
    }

    /// Whether its last load or call failed (until it opens again).
    pub(crate) fn failed(&self) -> bool {
        self.state.with(|s| s.failed.is_some())
    }

    /// The loop's part, each pass: loaded when asked for, let go when
    /// broken or after its idle time unused (`busy`: in use now).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn serve(
        &self,
        shell: &mut Shell,
        ls: &mut Loop<'static>,
        card: &mut Option<(Card, u32)>,
        busy: bool,
        now: u32,
    ) {
        let (state, idle, failed) = self.state.with(|s| (s.now, s.idle, s.failed));
        match state {
            Now::Wanted if failed.is_none_or(|t| now.wrapping_sub(t) >= RETRY_MS) => {
                self.load(shell, ls, card, now);
            }
            Now::Broken => {
                self.let_go("broken");
                self.state.with(|s| s.failed = Some(now));
            }
            Now::Open if busy => self.state.with(|s| s.idle = None),
            Now::Open => match idle {
                None => self.state.with(|s| s.idle = Some(now)),
                Some(t) if now.wrapping_sub(t) >= self.idle_ms => self.let_go("unused for a while"),
                Some(_) => {}
            },
            _ => {}
        }
    }

    /// The program read from the card, laid out in its room and opened.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn load(
        &self,
        shell: &mut Shell,
        ls: &mut Loop<'static>,
        card: &mut Option<(Card, u32)>,
        now: u32,
    ) {
        let t0 = rt::ticks();
        let fail = |why: &str| {
            self.state
                .with(|s| (s.now, s.failed) = (Now::Wanted, Some(now)));
            let _ = rp_logln!(RunLog, "{}: not loaded: {why}", self.name);
        };
        let Some((c, start)) = card.as_mut() else {
            return fail("no card");
        };
        // (read into its own pages, R1057: what a press read ahead stays)
        rp_hal_x51v::cardsink::settle_sd();
        let mut file = rp_today::program::PackRead::new(self.stem);
        let mut read_us = 0;
        let placed = rooms::place_in(
            shell,
            self.room,
            &mut |out| {
                let t = rt::ticks();
                let n = file.next(c, *start, out);
                read_us += rt::ticks().wrapping_sub(t) / 13 * 4;
                n
            },
            ls.prog_scratch,
            (self.tail(), Host::Program.domain()),
        );
        let len = match file.end() {
            Some(rp_today::program::PackEnd::Missing) => {
                return fail("its file isn't on the card");
            }
            _ => file.read(),
        };
        let Ok(rp_today::program::Placed {
            entry,
            own,
            len: size,
        }) = placed
        else {
            return fail("not a program, or no memory for it");
        };
        let at = room_at(self.room);
        let tail = at + size;
        let top = tail + self.tail();
        let code = (at, at + own);
        let data = (at + own, top);
        // (whether it took the media unit into use, if it was offered)
        let mut unit = "";
        let opened = app_may(code.0..code.1, Some(Right::Read)).is_ok()
            && app_may(data.0..data.1, Some(Right::Write)).is_ok()
            && hosts::open_for(Host::Program)
            && {
                // the opening record on the page after the program's own,
                // written and read back as words
                let mut b = [0u8; 16];
                for (q, v) in b.chunks_exact_mut(4).zip(self.opening) {
                    q.copy_from_slice(&v.to_ne_bytes());
                }
                let ok = app_copy_out(&b, tail as u32)
                    && rp_hal_pxa27x::iwmmxt::lent(|| {
                        rp_kernel_os::call_app(
                            entry,
                            top as u32,
                            [tail as u32, 0, 0, 0],
                            &mut |_, _| u32::MAX,
                        )
                    })
                    && app_copy_in(tail as u32, &mut b);
                let w: [u32; 4] = core::array::from_fn(|k| {
                    u32::from_ne_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]])
                });
                // its area: whole in its own memory, past its code, aligned,
                // and built with the shapes this shell was
                let area = w[2] as usize;
                if self.opening[3] != 0 {
                    unit = if w[3] != 0 {
                        ", the media unit in use"
                    } else {
                        ", the media unit NOT right: done without"
                    };
                }
                ok && w[..2] == self.opening[..2]
                    && area >= data.0
                    && area.checked_add(self.area).is_some_and(|end| end <= tail)
                    && area.is_multiple_of(4)
                    && self.state.with(|s| {
                        s.open = Opened {
                            serve: entry + rp_hal_user::app::SERVE,
                            area: area as u32,
                            record: tail as u32,
                            sp: top as u32,
                            code,
                            data,
                        };
                        (s.now, s.idle, s.failed) = (Now::Open, None, None);
                        true
                    })
            };
        hosts::shut(Host::Program);
        if !opened {
            self.state.with(|s| {
                s.open = Opened {
                    code,
                    data,
                    ..s.open
                }
            });
            self.let_go("its opening refused or faulted");
            self.state.with(|s| s.failed = Some(now));
            return;
        }
        let _ = rp_logln!(
            RunLog,
            "{}: loaded in {} us ({len} bytes read in {read_us} us), {} KB of memory{unit}",
            self.name,
            rt::ticks().wrapping_sub(t0) / 13 * 4,
            (size + self.tail()) / 1024,
        );
    }

    /// The program's memory given back, unless a call is crossing (then on
    /// the next pass): before a game, after a fault, or unused a while.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn let_go(&self, why: &str) {
        let Some(o) = self.state.with(|s| {
            (s.now != Now::Calling && s.open.data.1 > 0).then(|| {
                let o = s.open;
                (s.now, s.idle, s.open.data) = (Now::Gone, None, (0, 0));
                o
            })
        }) else {
            return;
        };
        let _ = app_may(o.code.0..o.code.1, None);
        let _ = app_may(o.data.0..o.data.1, None);
        room_close(self.room);
        if self.room == super::film::ENGINE_ROOM {
            beside_gone();
        }
        let _ = rp_logln!(RunLog, "{}: let go ({why})", self.name);
    }
}

/// The room of what the film's program is lent beside its own.
const BESIDE: usize = rp_kernel_os::ROOMS - 5;

/// It given back.
#[cfg_attr(target_os = "none", optimize(size))]
fn beside_gone() {
    let len = rp_kernel_os::room_len(BESIDE);
    if len > 0 {
        let at = room_at(BESIDE);
        let _ = app_may(at..at + len, None);
        room_close(BESIDE);
    }
}

/// A program's call area as the shell reaches it: the kernel's copies with
/// the program's own rights (its memory's, opened to it).
pub(crate) struct Copies(pub(crate) u32);

impl Copies {
    fn write(&self, at: usize, b: &[u8]) -> bool {
        app_copy_out(b, self.0.wrapping_add(at as u32))
    }
    fn read(&self, at: usize, b: &mut [u8]) -> bool {
        app_copy_in(self.0.wrapping_add(at as u32), b)
    }
}

impl rp_decode_call::Reach for Copies {
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        Self::write(self, at, b)
    }
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool {
        Self::read(self, at, b)
    }
}

impl rp_video::call::Reach for Copies {
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        Self::write(self, at, b)
    }
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool {
        Self::read(self, at, b)
    }
    fn near(&mut self, at: usize, len: usize) -> usize {
        // (its own room's alone: the one its call area lies in)
        let there = rp_kernel_os::room_near(self.0 as usize, at, len);
        if len > 0 {
            let _ = rp_logln!(RunLog, "films: {len} B near the processor, {there} pages");
        }
        there
    }
    fn lent(&mut self, at: u32, len: usize, pieces: &mut [(u32, u32)]) -> usize {
        // (what it was lent, nothing else)
        let own = room_at(BESIDE)..room_at(BESIDE) + rp_kernel_os::room_len(BESIDE);
        if own.contains(&(at as usize)) {
            rp_kernel_os::room_pieces(at as usize, len, pieces)
        } else {
            0
        }
    }
    fn space(&mut self, bytes: usize) -> u32 {
        beside_gone();
        if bytes == 0 {
            return 0;
        }
        let pages = rp_kernel_os::room_frames(bytes);
        let whole = bytes.next_multiple_of(4096);
        let there = rp_kernel_os::free_frames().0 >= pages + rooms::left_free()
            && rp_kernel_os::room_open_in(BESIDE, whole, Host::Program.domain()).is_ok();
        let at = room_at(BESIDE);
        if there && app_may(at..at + whole, Some(Right::Write)).is_ok() {
            return at as u32;
        }
        if there {
            room_close(BESIDE);
        }
        let _ = rp_logln!(
            RunLog,
            "films: no {whole} B to spare for whole pictures: sent in pieces"
        );
        0
    }
    fn own(&mut self, at: u32, b: &mut [u8]) -> bool {
        app_copy_in(at, b)
    }
}

impl rp_tls_relay::call::Reach for Copies {
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        Self::write(self, at, b)
    }
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool {
        Self::read(self, at, b)
    }
}

/// TLS's program (os-slim F6): its card file (`TLSPRA.PAK`,...), the
/// room before the decoders', and the stack its passes run on (the
/// worker's most was 15,688 B on the X51v with rustls in the shell,
/// 2026-12-16; 24 KB); let go after a minute with no connection asked
/// for.
pub(crate) static TLS: Held = Held::new(
    "tls",
    (*b"TLSPR", rp_kernel_os::ROOMS - 3, 24 * 1024),
    60_000,
    (rp_tls_relay::call::opening(), rp_tls_relay::call::mail::LEN),
);
