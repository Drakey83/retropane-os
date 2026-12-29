//! The startup and shutdown screens (R860, the picks of 2026-12-25: B, the
//! globe that drops into Start, and A, the globe that sets), drawn by
//! `rp_today::globe` and put on the display by `rp_graphics::glide`.
//!
//! **Starting.** The floor goes up as soon as the memory is given out, under
//! the rest of the start's work, and a thread of its own fades the globe in
//! by the display's mixer: one register a refresh, so nothing the start does
//! waits for it. Today's first picture is drawn under the floor; as it is
//! ready the floor fades and the globe flies into the empty Start button,
//! 0.8 s, Today already answering: a touch or a button ends the flight.
//!
//! **Stopping.** What the user has is saved first ([`super::system`]); then
//! the same way backward, the globe's light sets, and the screen goes black,
//! 2.3 s in all, never longer whatever the sound does.
//!
//! Any part that can't be had (no thread, a busy engine) is left out and
//! said in the log; the start and the way out go on without it.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_draw::Rect;
use rp_graphics::glide;
use rp_hal_pxa27x::hosts::Host;
use rp_kernel_os::ShellEvent;
use rp_today::globe::{self, Globe, Made, place, smooth};

/// The thread's stack, words.
pub(super) const STACK_WORDS: usize = 512;
/// More urgent than the loop, less than the sound and the pen.
const PRIORITY: u8 = 88;
const _: () = assert!(rp_kernel_os::shell_priority_ok(PRIORITY));

/// The globe's fade as the OS starts, us.
const RISE_US: u32 = 400_000;
/// Its flight into Start, and the floor's fade over Today.
const INTO_US: u32 = 800_000;
const FLOOR_US: u32 = 500_000;
/// Its flight out of Start, and the whole way out.
const OUT_US: u32 = 620_000;
const LEAVE_US: u32 = 2_300_000;
/// The shutdown sound's end waited for past the picture's, at most.
const SOUND_US: u32 = 400_000;
/// The longest step in the flight's own time: a late one goes on from where
/// it was, never jumps.
const STEP_US: u32 = 34_000;

/// The globe's words, whole pages.
pub(super) const ROOM_WORDS: usize = globe::ROOM.next_multiple_of(1024);
const _: () = assert!(ROOM_WORDS * 4 >= crate::oslogo::BYTES);

/// The room the globe is made in (R1189): the shell's own pages, carved
/// beside the radar's and the kernel's to hand out, last of all, whenever
/// no globe shows. (It was the buffer every app's file was read into,
/// held from start to end for two pictures of a second each.)
pub(super) enum Room {
    /// The globe's now.
    Held(&'static mut [u32]),
    /// The kernel's until the way out.
    Lent(rp_kernel_os::PoolLoan),
    /// Between the two, or refused.
    Gone,
}

impl Room {
    /// Its words, taken back if they were lent; `None` (and said) with a
    /// page of it in an app's hands.
    fn words(&mut self) -> Option<&mut [u32]> {
        *self = match core::mem::replace(self, Self::Gone) {
            Self::Lent(l) => match rp_kernel_os::pool_reclaim(l) {
                Ok(w) => Self::Held(w),
                Err(l) => Self::Lent(l),
            },
            s => s,
        };
        match self {
            Self::Held(w) => Some(w),
            _ => {
                let _ = rp_logln!(RunLog, "globe: its room is in use");
                None
            }
        }
    }

    /// A station's logo being made borrows the room, and gives it back
    /// (R1050): no globe shows while the OS is in use, and the way out has
    /// it returned first ([`crate::oslogo::forget`]).
    pub(super) fn to_logo(&mut self) {
        if let Some(w) = crate::oslogo::room_back() {
            *self = Self::Held(w);
            self.lend();
        }
        if crate::oslogo::wants_room() {
            let _ = self.words();
            let w = match core::mem::replace(self, Self::Gone) {
                Self::Held(w) => Some(w),
                s => {
                    *self = s;
                    None
                }
            };
            crate::oslogo::give_room(w);
        }
    }

    /// The globe is over: its pages to the kernel.
    pub(super) fn lend(&mut self) {
        *self = match core::mem::replace(self, Self::Gone) {
            Self::Held(w) => match rp_kernel_os::pool_loan(w) {
                Ok(l) => Self::Lent(l),
                Err(why) => {
                    let _ = rp_logln!(RunLog, "globe: its room not lent ({why})");
                    Self::Gone
                }
            },
            s => s,
        };
    }
}

struct Rise {
    wake: Option<ShellEvent>,
    since: u32,
    /// The globe is whole and the video plane off.
    done: bool,
    /// What [`Globe::again`] knows the globe by; 0: no screen is up.
    sum: u32,
}
static RISE: rt::Global<Rise> = rt::Global::new(Rise {
    wake: None,
    since: 0,
    done: true,
    sum: 0,
});

fn us_since(t: u32) -> u32 {
    rt::ticks().wrapping_sub(t) / 13 * 4
}

fn rect(m: Made) -> Rect {
    Rect::new(m.at.0, m.at.1, m.size.0, m.size.1)
}

/// 255 less `q` of 65,536 of it.
fn gone(q: u32) -> u8 {
    255 - ((q * 255 + (1 << 15)) >> 16) as u8
}

/// The startup screen up: the floor now, the globe rising. Whether it is
/// (the engine then set up and screen 0 shown); else the caller shows its
/// screen as before.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn begin(
    r: &mut Mbx2dRenderer<Mmio, Vram>,
    room: &mut Room,
    stack: &'static mut [u32],
) -> bool {
    let t0 = rt::ticks();
    let Some(mut g) = room.words().and_then(Globe::make) else {
        let _ = rp_logln!(RunLog, "start screen: no globe");
        return false;
    };
    let made_us = us_since(t0);
    let [zero, one] = r.screens();
    let mut row = [0u16; W];
    for y in 0..H {
        g.floor_row(y, &mut row);
        r.screen_part(one, (0, y as u16), &row);
    }
    let up = glide::floor_up(r, rt::delay_us);
    let floor_us = us_since(t0);
    if !up {
        rp_drv_mbx_display::video_hide(&mut r.parts().0.regs);
        let _ = rp_logln!(RunLog, "start screen: the engine refused the floor");
        return true;
    }
    let mut part = [0u16; globe::SPRITE_W];
    for mirror in [false, true] {
        let m = if mirror {
            g.mirror(256)
        } else {
            g.sprite(place(0), 0)
        };
        for j in 0..usize::from(m.size.1) {
            g.lay(m, j, &mut part);
            r.screen_part(zero, (m.at.0, m.at.1 + j as u16), &part);
        }
    }
    let across = globe::NAME_COLUMNS;
    for y in globe::NAME_ROWS {
        g.floor_row(y, &mut row);
        g.name_row(y, &mut row);
        r.screen_part(
            zero,
            (across.start as u16, y as u16),
            &row[across.start..across.end],
        );
    }
    r.parts().1.sync();
    let sum = g.sum();
    let threads = rp_kernel_os::shell_threads_start().is_ok();
    let wake = ShellEvent::new().filter(|_| threads);
    let ready = wake.is_some();
    RISE.with(|s| {
        *s = Rise {
            wake,
            since: rt::ticks(),
            done: false,
            sum,
        }
    });
    let risen = ready
        && rp_kernel_os::shell_spawn(PRIORITY, rise, 0, stack, 1 << Host::Input as u8).is_some();
    if !risen {
        // (the globe at once, then)
        rp_drv_mbx_display::video_hide(&mut r.parts().0.regs);
        RISE.with(|s| s.done = true);
    }
    let _ = rp_logln!(
        RunLog,
        "start screen: the globe made in {made_us} us, the floor up at {floor_us} us, all of it {} us{}",
        us_since(t0),
        if risen {
            ""
        } else {
            "; no thread for the fade"
        }
    );
    true
}

/// The globe's fade as the OS starts: the bare floor over it goes, a step a
/// refresh, in the blanking.
extern "C" fn rise(_: usize) -> ! {
    let (wake, since) = RISE.with(|s| (s.wake, s.since));
    let nap = |us: u32| {
        if let Some(w) = wake {
            let _ = w.wait(Some(rt::ticks().wrapping_add(us / 4 * 13)));
        }
    };
    // (its own: a register window can't be handed between threads)
    if let Some(mut regs) = rp_hal_x51v::devices::splash_mbx() {
        loop {
            let line = rp_drv_mbx_display::scan_line(&mut regs);
            if !rp_drv_mbx_display::flip_start(line) {
                // (26 us a line)
                let us = rp_drv_mbx_display::FLIP_FROM.saturating_sub(line) * 26;
                if us > 400 {
                    nap(us - 200);
                }
                continue;
            }
            let a = gone(smooth(us_since(since) as i32, RISE_US));
            glide::video_alpha(&mut regs, a);
            if a == 0 {
                rp_drv_mbx_display::video_hide(&mut regs);
                break;
            }
            nap(1_000);
        }
    }
    RISE.with(|s| s.done = true);
    loop {
        if let Some(w) = wake
            && w.wait(None)
            && grouptest::ON
        {
            grouptest::answered();
        }
    }
}

/// What wakes the fade's thread once it is over, for the drivers' test: it
/// sleeps for good, so a switch to it and back needs no thread more.
pub(super) fn rested() -> Option<ShellEvent> {
    RISE.with(|s| s.wake.filter(|_| s.done))
}

/// Before Today's first picture is drawn: the floor to fade over it.
/// `false`: no startup screen is up, or it can't fade (Today then shows at
/// once).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn before_today(gfx: &mut rp_graphics::Graphics<'static, Mmio, Vram>) -> bool {
    if RISE.with(|s| s.sum) == 0 {
        return false;
    }
    let t0 = rt::ticks();
    while !RISE.with(|s| s.done) && us_since(t0) < RISE_US {
        rt::sleep_until(rt::ticks().wrapping_add(3_250), || false);
    }
    let faded = gfx.fade_begin();
    if let Err(e) = faded {
        let _ = rp_logln!(RunLog, "start screen: Today at once ({e:?})");
    }
    faded.is_ok()
}

/// How a flight went, for the log.
#[derive(Default)]
struct Flight {
    steps: u32,
    late: u32,
    worst: u32,
    last: u32,
    /// The step under way by its part, us: the globe's picture, its copy to
    /// the 2700G, the sound, the wait for the panel.
    part: [u32; 4],
    /// The same of the worst one, and the longest of each.
    of_worst: [u32; 4],
    most: [u32; 4],
}

impl Flight {
    fn step(&mut self) {
        let now = rt::ticks();
        if self.steps > 0 {
            let us = now.wrapping_sub(self.last) / 13 * 4;
            if us > self.worst {
                (self.worst, self.of_worst) = (us, self.part);
            }
            // (a refresh is 16.6 ms)
            self.late += u32::from(us > 25_000);
        }
        for (m, p) in self.most.iter_mut().zip(&mut self.part) {
            *m = (*m).max(core::mem::take(p));
        }
        self.steps += 1;
        self.last = now;
    }

    /// `f` counted under part `k`.
    fn at<R>(&mut self, k: usize, f: impl FnOnce() -> R) -> R {
        let t = rt::ticks();
        let r = f();
        self.part[k] += us_since(t);
        r
    }
}

/// The step waiting put on the glass, the sound looked at and the CPU asleep
/// meanwhile.
fn land(
    gfx: &mut rp_graphics::Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
    g: &mut glide::Glide,
    alphas: (Option<u8>, Option<u8>),
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    fl: &mut Flight,
) {
    fl.at(2, || {
        if let Some(a) = audio.as_mut() {
            let _ = player::ring_step(a, player::music_ms());
        }
    });
    let t0 = rt::ticks();
    while let Some(at) = gfx.glide_land(g, alphas, clock) {
        if us_since(t0) > 40_000 {
            break;
        }
        let us = at.wrapping_sub(clock.now_us()).min(17_000);
        rt::sleep_until(rt::ticks().wrapping_add(us / 4 * 13), || false);
    }
    fl.part[3] += us_since(t0);
    rt::check_in();
}

/// Today's first picture is on the screen, under the floor: the floor fades
/// and the globe flies into Start.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn into_start(
    gfx: &mut rp_graphics::Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
    room: &mut Room,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
) {
    let sum = RISE.with(|s| core::mem::take(&mut s.sum));
    let globe = room.words().and_then(|w| Globe::again(w, sum));
    let Some(mut globe) = globe else {
        let _ = rp_logln!(RunLog, "start screen: the globe's room was used; no flight");
        return;
    };
    let made = globe.sprite(place(0), 0);
    let Some(mut g) = gfx.glide_in(rect(made)) else {
        let _ = rp_logln!(RunLog, "start screen: no flight (the planes are busy)");
        return;
    };
    let (mut t, mut last, mut fl) = (0u32, rt::ticks(), Flight::default());
    let mut floor = true;
    let ended = loop {
        t += us_since(last).min(STEP_US);
        last = rt::ticks();
        let made = fl.at(0, || globe.sprite(place(smooth(t as i32, INTO_US)), 0));
        let _ = fl.at(1, || gfx.glide_step(&mut g, globe.words(), rect(made)));
        let a = gone(smooth(t as i32, FLOOR_US));
        land(
            gfx,
            clock,
            &mut g,
            (floor.then_some(a), None),
            audio,
            &mut fl,
        );
        fl.step();
        if floor && a == 0 {
            gfx.glide_one(&mut g);
            floor = false;
        }
        if t >= INTO_US {
            break true;
        }
        if pen::line_down() || pen::keys_now().1 > 0 {
            break false;
        }
    };
    gfx.glide_done();
    let _ = rp_logln!(
        RunLog,
        "start screen: the globe in Start after {} ms{}: {} steps, {} late, the worst {} us {:?}; the longest globe, copy, sound, wait {:?}",
        t / 1_000,
        if ended { "" } else { ", ended by a touch" },
        fl.steps,
        fl.late,
        fl.worst,
        fl.of_worst,
        fl.most
    );
}

/// The shutdown screen, all of it, once everything is saved: `bare` draws
/// Start without its globe into a frame.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn out(
    gfx: &mut rp_graphics::Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
    room: &mut Room,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    sound: bool,
    bare: &Frame,
) {
    let t0 = rt::ticks();
    let Some(mut globe) = room.words().and_then(Globe::make) else {
        return;
    };
    let from = rect(globe.sprite(place(1 << 16), 0));
    let g = gfx.glide_out(from, bare, clock, |y, row| globe.floor_row(y, row));
    let Some(mut g) = g else {
        let _ = rp_logln!(RunLog, "stop screen: not shown (the planes are busy)");
        return;
    };
    let ready_us = us_since(t0);
    if sound && let Some(a) = audio.as_mut() {
        let _ = player::own_sound(rp_player::tune::STOP, a, player::music_ms());
        // (its first parts are mixed four a look, 10 ms: before anything
        // moves, not in the first steps; one a step from then on)
        for _ in 0..3 {
            let _ = player::ring_step(a, player::music_ms());
        }
    }
    let part = |t: u32, from: u32, len: u32| smooth(t as i32 - from as i32, len);
    let (mut t, mut last, mut fl) = (0u32, rt::ticks(), Flight::default());
    let (mut today, mut dusk_was, mut show_was) = (true, 0, 0);
    let mut mirror_next = false;
    while t < LEAVE_US {
        t += us_since(last).min(STEP_US);
        last = rt::ticks();
        let q = smooth(t as i32, OUT_US);
        let dusk = part(t, 750_000, 900_000) >> 8;
        // (the mirror dims with the globe, to a fifth)
        let show = ((part(t, 400_000, 300_000) >> 8) * (320 - dusk)) / 320;
        // one picture a step once the globe rests: its light, then its
        // mirror's
        if today || (dusk != dusk_was && !mirror_next) {
            let made = fl.at(0, || globe.sprite(place((1 << 16) - q), dusk));
            let _ = fl.at(1, || gfx.glide_step(&mut g, globe.words(), rect(made)));
            dusk_was = dusk;
            mirror_next = true;
        }
        if show != show_was && mirror_next && (!today || fl.steps & 1 == 1) {
            let made = fl.at(0, || globe.mirror(show));
            fl.at(1, || gfx.glide_mirror(&mut g, globe.words(), rect(made)));
            show_was = show;
            mirror_next = false;
        } else if !today && dusk == dusk_was {
            mirror_next = show != show_was;
        }
        let video = today.then_some(gone(q));
        let screen = (t > 1_750_000).then(|| gone(part(t, 1_750_000, 550_000)));
        land(gfx, clock, &mut g, (video, screen), audio, &mut fl);
        fl.step();
        if today && t >= OUT_US {
            gfx.glide_one(&mut g);
            today = false;
        }
    }
    gfx.glide_done();
    gfx.glide_black();
    // the sound's last part, never waited for longer than this
    let t1 = rt::ticks();
    while us_since(t1) < SOUND_US
        && audio
            .as_mut()
            .is_some_and(|a| player::ring_step(a, player::music_ms()))
    {
        rt::sleep_until(rt::ticks().wrapping_add(16_250), || false);
        rt::check_in();
    }
    let _ = rp_logln!(
        RunLog,
        "stop screen: ready in {ready_us} us, {} steps, {} late, the worst {} us {:?}; the longest globe, copy, sound, wait {:?}; {} ms in all",
        fl.steps,
        fl.late,
        fl.worst,
        fl.of_worst,
        fl.most,
        us_since(t0) / 1_000
    );
}
