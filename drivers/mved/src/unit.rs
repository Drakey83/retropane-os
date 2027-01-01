//! The decoder as a driver: a frame begun, its words fed as the unit's
//! queues take them, its end waited for, and a unit that stops brought
//! back by its reset.
//!
//! **Dell's library** stages 31 words, polls the queue levels a hundred
//! times, then sleeps a millisecond, up to ten times, and gives the frame
//! up; it holds one queue's level at a time. **Here** one read of the
//! level register refreshes both queues' room (it holds both), which is
//! kept across calls (the unit only ever takes words out, so a kept
//! figure is never too high), and the end is a question
//! ([`Unit::finished`]), not a wait, so the next picture is parsed while
//! the unit works. A frame that stops costs its own picture only
//! ([`Unit::recover`]).
//!
//! Pure over [`Port`]: the image gives the registers, the tests the
//! software twin.

use crate::{Decode, FRAME_DONE, Fifo, JobError, RESET_SEQUENCE, WINDOWS, mc, reg};

/// What the unit needs of the machine.
pub trait Port {
    /// Ticks of [`Self::ticks`] in a millisecond.
    const TICKS_PER_MS: u32;
    /// Reads a decoder register (offset from [`crate::MVED`]). [`Unit`]
    /// asks only for [`crate::READABLE`] ones.
    fn read(&mut self, off: usize) -> u32;
    /// Writes a decoder register (offset from [`crate::MVED`]).
    fn write(&mut self, off: usize, v: u32);
    /// Writes one word of a command window; `at` is an offset in the
    /// 2700G's register window, inside [`crate::WINDOWS`].
    fn window(&mut self, at: usize, v: u32);
    /// A free-running count that wraps at 32 bits.
    fn ticks(&mut self) -> u32;
    /// Bytes put into 2700G memory at `at`, both a multiple of 4: a frame
    /// the CPU made. False where the machine has no way to it.
    fn store(&mut self, _at: usize, _bytes: &[u8]) -> bool {
        false
    }
    /// Room for `len` bytes on their way to 2700G memory, sent by
    /// [`Self::rows`]; `None` where the machine has none ([`Self::store`]).
    fn room(&mut self, _len: usize) -> Option<&mut [u8]> {
        None
    }
    /// The first `len` bytes of the last [`Self::room`], rows of `wide`, put
    /// at `at`, `step` from a row to the next. They may still be on their way
    /// when this returns, until [`Self::settle`]. False where they can't be.
    fn rows(&mut self, _at: usize, _step: usize, _wide: usize, _len: usize) -> bool {
        false
    }
    /// Waits until everything [`Self::rows`] sent is there.
    fn settle(&mut self) {}
    /// Bytes read where they lie, `memory`'s pieces (bus addresses) one
    /// after another, put at `at`: `runs` of them, each from where among
    /// those bytes, to where from `at` on, how many. What was sent before is
    /// there when this returns, these may still be on their way
    /// ([`Self::sent`]) and must be left alone till then. `lent`: how the
    /// machine names them to have them another way. False where it can't.
    fn take(
        &mut self,
        _at: usize,
        _memory: &[(u32, u32)],
        _runs: &mut dyn Iterator<Item = (usize, usize, usize)>,
        _lent: u32,
    ) -> bool {
        false
    }
    /// Whether everything is there.
    fn sent(&mut self) -> bool {
        true
    }
}

/// The unit's two word queues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queue {
    /// Commands ([`crate::mc`]'s set-up, vector, header, position words).
    Commands = 0,
    /// Coefficients, with the chip's transform on.
    Coefficients = 1,
    /// Residuals, with it off: the same window as the coefficients, a
    /// queue of its own.
    Residuals = 2,
}

/// Why a frame was given up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The frames were refused before a register was written.
    Job(JobError),
    /// A queue took no word for [`STUCK_MS`].
    Stuck(Queue),
    /// The frame's end never came in [`STUCK_MS`].
    NoEnd,
    /// Words sent, or an end asked, with no frame begun.
    NoFrame,
}

/// How long a queue may take no word, or a fed frame not finish, before
/// it counts as stopped: a whole 640 x 480 frame's own time, doubled.
pub const STUCK_MS: u32 = 50;

/// What a frame's feeding cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fed {
    /// Words written, commands and data.
    pub words: u32,
    /// Reads of the level register.
    pub looks: u32,
    /// Ticks spent waiting for room.
    pub waited: u32,
}

/// Where the unit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Reset, the session word not yet sent.
    Fresh,
    /// Between frames.
    Idle,
    /// A frame begun.
    Open,
    /// A frame's end word sent at this tick.
    Closing(u32),
}

/// The decoder, one owner at a time (whoever holds the [`Port`]).
#[derive(Debug)]
pub struct Unit<P> {
    port: P,
    state: State,
    index: [u16; 2],
    room: [u32; 3],
    fed: Fed,
}

impl<P: Port> Unit<P> {
    /// Takes the unit, clocked and idle, and resets it.
    pub fn new(port: P) -> Self {
        let mut unit = Self {
            port,
            state: State::Fresh,
            index: [0; 2],
            room: [0; 3],
            fed: Fed::default(),
        };
        unit.recover();
        unit
    }

    /// The reset, both queues' places back at their start; the next frame
    /// begins a session.
    pub fn recover(&mut self) {
        for (off, v) in RESET_SEQUENCE {
            self.port.write(off, v);
            let t0 = self.port.ticks();
            while self.port.ticks().wrapping_sub(t0) < P::TICKS_PER_MS / 100 {}
        }
        self.state = State::Fresh;
        self.index = [0; 2];
        self.room = [0; 3];
    }

    /// The machine back.
    pub fn release(self) -> P {
        self.port
    }

    /// The machine, for what else its owner does with it.
    pub fn port(&mut self) -> &mut P {
        &mut self.port
    }

    /// Whether a frame is begun or finishing.
    #[must_use]
    pub fn busy(&self) -> bool {
        matches!(self.state, State::Open | State::Closing(_))
    }

    /// Begins a frame: `job` checked, the registers set, the session word
    /// sent after a reset. `second` is the second reference's place in
    /// 2700G memory (a B picture's), `transform` whether the chip
    /// transforms.
    pub fn begin(
        &mut self,
        job: &Decode,
        second: Option<usize>,
        transform: bool,
        vram_len: usize,
    ) -> Result<(), Fault> {
        if self.busy() {
            // A frame left open is given up, not mixed into this one.
            self.recover();
        }
        let words = crate::decode_start(job, transform, vram_len).map_err(Fault::Job)?;
        let second = match second {
            Some(at) => {
                let two = Decode {
                    reference: at,
                    ..*job
                };
                crate::decode_start(&two, transform, vram_len).map_err(Fault::Job)?;
                at
            }
            None => job.reference,
        };
        for (off, v) in words {
            self.port.write(off, v);
        }
        self.port
            .write(crate::dreg::REFERENCE2, (second / 8) as u32);
        self.fed = Fed::default();
        let fresh = self.state == State::Fresh;
        self.state = State::Open;
        if fresh {
            self.send(Queue::Commands, &[mc::SESSION])?;
        }
        Ok(())
    }

    /// `words` into a queue, waiting for room as it needs. A macroblock's
    /// commands go before its data: the unit takes data only once it has
    /// reached the header that asks for it.
    pub fn send(&mut self, queue: Queue, words: &[u32]) -> Result<(), Fault> {
        if self.state != State::Open {
            return Err(Fault::NoFrame);
        }
        let (q, win) = (queue as usize, usize::from(queue != Queue::Commands));
        let mut left = words;
        while !left.is_empty() {
            if self.room[q] == 0 {
                self.look();
                if self.room[q] == 0 {
                    self.wait_room(queue)?;
                }
            }
            let n = left.len().min(self.room[q] as usize);
            let (now, rest) = left.split_at(n);
            for &w in now {
                let at = WINDOWS.start + 0x1000 * win + 4 * usize::from(self.index[win]);
                self.port.window(at, w);
                self.index[win] = (self.index[win] + 1) & 0x1FF;
            }
            self.room[q] -= n as u32;
            self.fed.words += n as u32;
            left = rest;
        }
        Ok(())
    }

    /// The room in every queue, by one read.
    fn look(&mut self) {
        let f = Fifo::from_reg(self.port.read(reg::FIFO));
        self.fed.looks += 1;
        self.room = [f.command_room(), f.coefficient_room(), f.residual_room()];
    }

    #[cold]
    fn wait_room(&mut self, queue: Queue) -> Result<(), Fault> {
        let t0 = self.port.ticks();
        loop {
            self.look();
            let waited = self.port.ticks().wrapping_sub(t0);
            if self.room[queue as usize] != 0 {
                self.fed.waited = self.fed.waited.wrapping_add(waited);
                return Ok(());
            }
            if waited > STUCK_MS * P::TICKS_PER_MS {
                return Err(Fault::Stuck(queue));
            }
        }
    }

    /// The frame's last word: everything of it has been sent.
    pub fn end(&mut self) -> Result<Fed, Fault> {
        self.send(Queue::Commands, &[mc::END_FRAME])?;
        self.state = State::Closing(self.port.ticks());
        Ok(self.fed)
    }

    /// Whether the frame ended by [`Self::end`] is whole in memory. True
    /// too when none is under way; an error once it has taken
    /// [`STUCK_MS`] ([`Self::recover`] is then due).
    pub fn finished(&mut self) -> Result<bool, Fault> {
        match self.state {
            State::Fresh | State::Idle => Ok(true),
            State::Open => Err(Fault::NoFrame),
            State::Closing(t0) => {
                if self.port.read(reg::STATUS) & FRAME_DONE != 0 {
                    self.port.write(reg::ACK, FRAME_DONE);
                    self.state = State::Idle;
                    return Ok(true);
                }
                if self.port.ticks().wrapping_sub(t0) > STUCK_MS * P::TICKS_PER_MS {
                    return Err(Fault::NoEnd);
                }
                Ok(false)
            }
        }
    }

    /// [`Self::finished`] waited for: the ticks it took.
    pub fn wait(&mut self) -> Result<u32, Fault> {
        let t0 = self.port.ticks();
        while !self.finished()? {}
        Ok(self.port.ticks().wrapping_sub(t0))
    }
}

#[cfg(test)]
#[path = "unit_tests.rs"]
mod tests;
