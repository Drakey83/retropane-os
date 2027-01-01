//! `mmtimer`'s timers: a function of the program's called every so many
//! milliseconds, beside whatever it does. Games' clocks, and the sound and
//! event pumps of the libraries many are made with, hang on one.
//!
//! Rule 0. Windows Mobile keeps a thread for a timer and wakes it through
//! the kernel at each beat, whose period is a millisecond at best and drifts
//! by what the call took. Here one thread serves all of a program's timers,
//! made when the first is asked for: it sleeps to the next one due, and that
//! is counted from when the last was due, not from when it was served, so a
//! beat neither drifts nor piles up.

use core::ffi::c_int;

use rp_hal_user::{thread_park, thread_wake};

use crate::beats::{MANY, NONE, Timer, next};
use crate::calls::HZ;
use crate::threads::{Shared, close_handle, create_thread, event_modify, place, set_urgency};
use crate::ticks;

/// `TIMERR_NOCANDO`.
const CANNOT: u32 = 97;

struct Timers {
    all: [Timer; MANY],
    /// How many there have been.
    made: u32,
    /// The place of the thread that serves them.
    server: Option<u32>,
    begun: bool,
}

static TIMERS: Shared<Timers> = Shared::new(Timers {
    all: [NONE; MANY],
    made: 0,
    server: None,
    begun: false,
});

/// `timeSetEvent`: how long, how exact, what to call, a word for it, how.
///
/// # Safety
/// `run` is the program's function, as documented, until the timer's end.
#[optimize(size)]
pub unsafe extern "C" fn time_set_event(
    ms: u32,
    _exact: u32,
    run: usize,
    user: u32,
    how: u32,
) -> u32 {
    const AGAIN: u32 = 1;
    if ms == 0 || run == 0 {
        return 0;
    }
    let wait = u64::from(ms) * u64::from(HZ) / 1_000;
    let due = ticks() + wait;
    let made = TIMERS.with(|t| {
        let k = t.all.iter().position(|t| t.id == 0)?;
        t.made = t.made.wrapping_add(1);
        let id = (t.made & 0xFF_FFFF) << 4 | k as u32 | 0x1000_0000;
        t.all[k] = Timer {
            id,
            run,
            user,
            due,
            every: if how & AGAIN == 0 { 0 } else { wait },
            event: how >> 4 & 3,
        };
        let first = !core::mem::replace(&mut t.begun, true);
        Some((id, first, t.server))
    });
    let Some((id, first, server)) = made else {
        return 0;
    };
    if first {
        // SAFETY: our own function, which is given nothing.
        let h = unsafe {
            create_thread(
                0,
                0,
                serve as *const () as usize,
                0,
                0,
                core::ptr::null_mut(),
            )
        };
        if h == 0 {
            TIMERS.with(|t| {
                t.begun = false;
                t.all = [NONE; MANY];
            });
            return 0;
        }
        close_handle(h);
    } else if let Some(p) = server {
        thread_wake(p);
    }
    id
}

/// `timeKillEvent`.
pub extern "C" fn time_kill_event(id: u32) -> u32 {
    let gone = TIMERS.with(|t| {
        let one = t.all.iter_mut().find(|t| t.id == id && id != 0);
        one.map(|t| *t = NONE).is_some()
    });
    if gone { 0 } else { CANNOT }
}

extern "C" fn serve(_: u32) -> c_int {
    let me = place();
    // (a program's own threads are at 3 unless they ask for better)
    set_urgency(me, 1);
    TIMERS.with(|t| t.server = Some(me as u32));
    loop {
        match TIMERS.with(|t| next(&mut t.all, ticks())) {
            Ok(t) if t.event != 0 => {
                const SET: u32 = 3;
                const PULSE: u32 = 1;
                event_modify(t.run as u32, if t.event & 1 == 0 { PULSE } else { SET });
            }
            Ok(t) => {
                // SAFETY: the program's function, as it said when it asked.
                let f: extern "C" fn(u32, u32, u32, u32, u32) =
                    unsafe { core::mem::transmute(t.run) };
                f(t.id, 0, t.user, 0, 0);
            }
            Err(left) => {
                thread_park(left.clamp(1, u64::from(HZ)) as u32);
            }
        }
    }
}
