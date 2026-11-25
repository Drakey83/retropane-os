//! R340's next measure: the 2700G's two stages frame by frame, for a
//! certain overlap rule.
//!
//! Iterate, don't imitate (rule 0). Run 354 (the fight, one kit): kit
//! 113's overlap is worth 4% of the fight (17,276 ms strict, 16,589 with
//! run 314's guess, 16,614 free) and ~20% of a play (runs 314 and 316),
//! but a render that ends under a running TA spoils the frame (event bit
//! 9, R340), and run 314's guess at the two times (the last frame's)
//! armed 871 such frames in a play. Dell's queue never overlaps; PowerVR's
//! own drivers overlap with a parameter memory sized for it and the
//! chip's progress known to them. Ours, without the chip's documents,
//! measures what a certain rule can be built from: each TA's words and
//! time, each render's start and end, and each event, as they happen in
//! the game, so the PC can fit bounds (a TA's time from its own words; a
//! render's least time) and say how many frames a rule built on them
//! would have let overlap, and whether any of them would have ended under
//! a TA. A ring of events in the runner's RAM, written to the card at
//! the end (`gfx-frames.bin`); nothing read from the chip that the driver
//! does not read already. Cost: a few stores an event.

/// An event's kind (its first word's low byte).
#[derive(Clone, Copy)]
pub enum Kind {
    /// A frame's chain armed: words fed, descriptors, 1 if a render runs.
    Arm = 1,
    /// The TA said done: its microseconds from the arm.
    TaDone = 2,
    /// A render started.
    RenderStart = 3,
    /// A render ended: its microseconds.
    RenderDone = 4,
    /// The core's event bit 9.
    Ev9 = 5,
    /// A frame's chain built at the frame call, its arm put off: words,
    /// 1 if a render runs (the moment a rule would arm it beside).
    Prepare = 6,
    /// `-rpspoil`: the last render's picture sampled (2,400 words, one
    /// a 16 x 8 cell) as a render starts: the hash, the microseconds.
    Hash = 7,
    /// A TA done's page cursors: at its arm, at its done.
    Cursor = 8,
    /// R340: the ring guard mended (a = the page, b = its link).
    Mend = 9,
    /// R340: a texture write held for the render (a = the microseconds).
    Held = 10,
    /// R423: a refresh the panel was sent other than the still picture in
    /// the screen's memory (a = the still's signature, b = the refresh's).
    Glitch = 11,
    /// R423: the display's underrun flag found set (a = `DINTRS`).
    Underrun = 12,
}

/// The file's header (`RPGFXF2\0`, then events kept, the ring's size);
/// after the ring, the seconds block (`RPSECS2\0`, seconds kept, 0, then
/// a record a second; R423's `2`: the last word's high half holds the
/// still watch's glitches and the display's underruns).
const MAGIC: &[u8; 8] = b"RPGFXF2\0";
const HEAD: usize = 16;
/// R340 after run 367a (the owner saw 10-11 fps where no log reached: the
/// run log full at 2:22, the ring only the last ~100 s): every second of
/// the whole run as one 16-byte record (renders started, their mean and
/// longest time, the TA's mean, the mean words a scene), ~17 minutes.
pub const SECS: usize = 1023;
/// Events kept (16 bytes each: kind and frame, the time in ticks, two
/// values): the last ~3,000 frames of a run.
pub const EVENTS: usize = 16_384 - SECS - 1;
/// The room the runner gives it (the same as before the seconds).
pub const ROOM: usize = HEAD + (EVENTS + 1 + SECS) * 16;
/// Ticks a second (the 3.25 MHz clock).
const SEC_TICKS: u32 = 3_250_000;
/// The card file.
pub const FILE: &str = "gfx-frames.bin";

pub struct FrameLog {
    mem: &'static mut [u8],
    n: u32,
    /// The ring stops at this count (a moment kept: the events before it
    /// and some after); `u32::MAX`: never.
    stop: u32,
    /// The second being summed: its first tick; renders started, render
    /// microseconds and the longest, TA microseconds and dones, words and
    /// arms; seconds kept.
    sec_t0: Option<u32>,
    sec_first: u32,
    sec: [u32; 10],
    secs: u32,
}

impl FrameLog {
    /// The log in `mem` (at least [`ROOM`] bytes).
    pub fn new(mem: &'static mut [u8]) -> Option<Self> {
        let mem = mem.get_mut(..ROOM)?;
        mem[..HEAD].fill(0);
        mem[..8].copy_from_slice(MAGIC);
        mem[12..16].copy_from_slice(&(EVENTS as u32).to_le_bytes());
        Some(Self {
            mem,
            n: 0,
            stop: u32::MAX,
            sec_t0: None,
            sec_first: 0,
            sec: [0; 10],
            secs: 0,
        })
    }

    /// One event at `ticks` (the 3.25 MHz clock).
    pub fn put(&mut self, k: Kind, frame: u32, ticks: u32, a: u32, b: u32) {
        self.second(k, ticks, a);
        if self.n >= self.stop {
            return;
        }
        let at = HEAD + (self.n as usize % EVENTS) * 16;
        let w = [(frame << 8) | k as u32, ticks, a, b];
        for (i, v) in w.iter().enumerate() {
            self.mem[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        self.n = self.n.wrapping_add(1);
    }

    /// The seconds block: `k` summed into its second; a second ended
    /// written as a record (renders | texture writes held and ring mends << 8 | the second since the first event << 16, the mean render us,
    /// the mean TA us | the longest render ms << 16, the mean words | R423's
    /// glitches << 16 | underruns << 24).
    fn second(&mut self, k: Kind, ticks: u32, a: u32) {
        if self.sec_t0.is_none() {
            self.sec_first = ticks;
        }
        let t0 = *self.sec_t0.get_or_insert(ticks);
        if ticks.wrapping_sub(t0) >= SEC_TICKS {
            let s = self.sec;
            if (self.secs as usize) < SECS {
                let per = |sum: u32, n: u32| sum.checked_div(n).unwrap_or(0);
                let w = [
                    (t0.wrapping_sub(self.sec_first) / SEC_TICKS) << 16
                        | s[7].min(0xFF) << 8
                        | s[0].min(0xFF),
                    per(s[1], s[0]),
                    per(s[3], s[4]).min(0xFFFF) | (s[2] / 1000).min(0xFFFF) << 16,
                    per(s[5], s[6]).min(0xFFFF) | s[8].min(0xFF) << 16 | s[9].min(0xFF) << 24,
                ];
                let at = HEAD + (EVENTS + 1 + self.secs as usize) * 16;
                for (i, v) in w.iter().enumerate() {
                    self.mem[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            self.secs = self.secs.saturating_add(1);
            // R423 after run 378a (the owner's video froze ~4 s where the
            // record shows TA dones and no render at play second 291, as
            // in run 375a): the first second with scenes taken and none
            // drawn keeps the ring around it, so the run says why
            if s[0] == 0 && s[4] > 0 {
                self.stop_after(EVENTS as u32 / 3);
            }
            self.sec = [0; 10];
            // a long stall: the next second starts at this event
            let next = t0.wrapping_add(SEC_TICKS);
            self.sec_t0 = Some(if ticks.wrapping_sub(next) >= SEC_TICKS {
                ticks
            } else {
                next
            });
        }
        match k {
            Kind::RenderStart => self.sec[0] += 1,
            Kind::RenderDone => {
                self.sec[1] = self.sec[1].wrapping_add(a);
                self.sec[2] = self.sec[2].max(a);
            }
            Kind::TaDone => {
                self.sec[3] = self.sec[3].wrapping_add(a);
                self.sec[4] += 1;
            }
            Kind::Arm => {
                self.sec[5] = self.sec[5].wrapping_add(a);
                self.sec[6] += 1;
            }
            Kind::Held | Kind::Mend => self.sec[7] += 1,
            Kind::Glitch => self.sec[8] += 1,
            Kind::Underrun => self.sec[9] += 1,
            _ => {}
        }
    }

    /// The ring kept from `after` more events on (the first call only):
    /// the moment just met stays in it with what led up to it.
    pub fn stop_after(&mut self, after: u32) {
        if self.stop == u32::MAX {
            self.stop = self.n.saturating_add(after);
        }
    }

    /// The file's bytes (the header's count set).
    pub fn bytes(&mut self) -> &[u8] {
        let n = self.n;
        self.mem[8..12].copy_from_slice(&n.to_le_bytes());
        let at = HEAD + EVENTS * 16;
        let kept = self.secs.min(SECS as u32);
        self.mem[at..at + 8].copy_from_slice(b"RPSECS2\0");
        self.mem[at + 8..at + 12].copy_from_slice(&kept.to_le_bytes());
        self.mem[at + 12..at + 16].fill(0);
        &self.mem[..at + 16 + 16 * kept as usize]
    }
}
