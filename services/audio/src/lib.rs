//! The audio service (ADR-0032), step S1: the one owner of the WM8750
//! codec, the PXA's I2S link and the speaker amplifier.
//!
//! What S1 does (ADR-0032 R5, R6, conditions 5 and 6):
//!
//! - **Power-up** in one order: the codec's supply, the pins, the I2S link
//!   (the codec's master clock) before the first I2C write, the codec set
//!   up **muted** at the session rate (44.1 kHz, vote A1), then the jack read
//!   (it is valid only now), the speaker amplifier only for the speaker,
//!   then the route and the level. Anything failing on the way puts
//!   everything back down: nothing is left half on.
//! - **Power-down** in the reverse order, the I2C pins held low as Windows
//!   Mobile does for an unpowered chip.
//! - **The restart guard:** on the X51v a switch-on of I2S within ~645 ms
//!   of a switch-off is dropped (docs/hw/audio.md). A power-up that comes
//!   sooner waits the rest of [`RESTART_GUARD_MS`] and says how long.
//! - **The headphone jack by its edge latch:** while audio is up, a jack
//!   edge is debounced ([`JACK_DEBOUNCE_MS`]) and re-routes; **while audio is
//!   down an edge only marks the jack dirty** (no power-up just to look);
//!   the next power-up reads it.
//!
//! When audio powers down fully is the caller's policy (suspend); between
//! sounds the codec sleeps on its own (below). S1's measurement under
//! Windows Mobile (`rp-wmpower`, 2026-10-19): an idle powered codec costs
//! ~10-35 mA, and Windows Mobile itself powers the codec down ~2 s after
//! the last sound while keeping I2S on.
//!
//! - **The codec's sleep (S1b, ADR-0032 R5, the option A):** after
//!   [`SLEEP_AFTER_MS`] of quiet the codec sleeps and **I2S keeps running**
//!   ([`Audio::idle`], [`Audio::sleep`]); [`Audio::wake`], called on a touch
//!   or a key, brings only the codec back (no guard, no restart). Full
//!   power-down ([`Audio::down`]) is for suspend.
//!
//! The mixer (S2) is [`mixer`]: several streams by role ([`role`]), the
//! long DMA ring rewritten ahead, the signal chain ([`chain`]) and the
//! conversion to 44.1 kHz ([`resample`]). [`Audio::play`] still plays one
//! stream alone (S1's runs). Volumes per output and routing come in S3.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

pub mod chain;
pub mod chime;
pub mod cuts;
pub mod mixer;
pub mod phones;
pub mod radio;
pub mod resample;
pub mod role;
pub mod tone;
pub mod wide;

use rp_drv_pxa_i2s::{PxaI2s, Rate, StreamError, Streamed, stream};
pub use rp_drv_wm8750::{Mic, Output, Sound};
use rp_drv_wm8750::{SampleRate, Wm8750};
use rp_hal_api::{DmaRing, I2cBus, I2cError, RegisterBus};

/// The session rate on the I2S side (ADR-0032 A1: 44.1 kHz fixed).
pub const LINK_RATE: Rate = Rate::Khz44_1;
/// The same rate on the codec side.
pub const CODEC_RATE: SampleRate = SampleRate::Khz44_1;

/// How long after an I2S switch-off a switch-on is trusted: the measured
/// ~645 ms (docs/hw/audio.md, 2026-10-18) and a margin.
pub const RESTART_GUARD_MS: u32 = 700;
/// After the codec's supply comes on, before anything else. Copied from
/// Dell's driver (1 ms; imitation audit): `rp-tone` run 6 found the codec at
/// 1 ms and 300 ms alike. Measured again in S1.
// inherited: iv-A6 imitation-audit Audio, Dell wavedev.dll (1 ms after codec power)
pub const POWER_SETTLE_US: u32 = 1_000;
/// After the speaker amplifier comes on, VMID charged already. Dell's
/// driver waits 70 ms. The user listened on the X51v on 2026-12-26 at 5%
/// volume (`docs/reports/runs/2026-12-26-rp-tone-listen.md`): no pop with
/// 70, 20 or 5 ms after VMID, nor with 20 or 5 ms from standby; pops when
/// the amplifier came on together with VMID, which is never done here.
// inherited: iv-A6 imitation-audit Audio, Dell wavedev.dll (70 ms amplifier settle)
pub const AMP_SETTLE_US: u32 = 5_000;
/// The jack line (GPIO83) is valid only once the codec's VMID has charged;
/// the codec's set-up charges it on its fast divider and waits
/// ([`rp_drv_wm8750::VMID_CHARGE_US`], Dell's 75 ms) before it returns, so
/// the jack is read right after (S1 run 1 read it low with headphones in
/// for seconds on the slow divider; run 2 read it right).
pub use rp_drv_wm8750::VMID_CHARGE_US as JACK_SETTLE_US;
pub use rp_drv_wm8750::level_gain_q15;
/// After this long with no sound and no wake, the codec sleeps: its
/// supply off, I2S kept running (ADR-0032 R5, the option A, 2026-10-19).
/// A tunable, to be measured (battery against how often the codec
/// cycles).
pub const SLEEP_AFTER_MS: u32 = 5_000;

/// What the speaker has to do now, as its testing showed it ([`Audio::look`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// A ring plays, or a chime is on its way or sounding.
    pub sounds: bool,
    /// A song or a film plays, its ring running or not yet.
    pub wants: bool,
    /// A film with a sound is open: held up, sought or turned too, while
    /// its stream is gone.
    pub film: bool,
    /// The light is off.
    pub dark: bool,
}

/// When the codec may sleep: the rule alone, no hardware ([`Audio::look`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Quiet {
    /// The last sound's end or wake (ms).
    since: u32,
    /// A film open and the light off, at the last look.
    were: (bool, bool),
}

impl Quiet {
    /// Something sounds, or is about to, at `ms`: the quiet time from here.
    pub const fn over(&mut self, ms: u32) {
        self.since = ms;
    }

    /// Whether [`SLEEP_AFTER_MS`] went by without a sound.
    #[must_use]
    pub const fn long(&self, ms: u32) -> bool {
        ms.wrapping_sub(self.since) >= SLEEP_AFTER_MS
    }

    /// The look at `ms`: whether the codec is to sleep now. The quiet
    /// time starts over while something sounds; a film shut, or the light
    /// gone off, with nothing to sound, waits none of it out.
    pub const fn look(&mut self, now: Look, ms: u32) -> bool {
        let (film, dark) = core::mem::replace(&mut self.were, (now.film, now.dark));
        if now.sounds {
            self.over(ms);
            return false;
        }
        !now.wants && (film && !now.film || now.dark && !dark) || self.long(ms)
    }
}
/// A jack edge must hold this long before the route follows it.
pub const JACK_DEBOUNCE_MS: u32 = 50;

/// The board's audio lines, as one testing showed them.
pub trait Board {
    /// The codec's supply (X51v: CPLD `0x1C` bit 1, through the shared shadow).
    fn codec_power(&mut self, on: bool);
    /// The speaker amplifier (X51v: CPLD `0x14` bit 1).
    fn speaker_amp(&mut self, on: bool);
    /// The pins for a powered codec: I2C (SCL, SDA) to their functions, the
    /// codec's I2C gate closed, the I2S pins (bit clock, data, frame, system
    /// clock) to theirs.
    fn pins_up(&mut self);
    /// The pins for an unpowered codec: the I2C lines plain outputs held low
    /// (as Windows Mobile does), so nothing drives an unpowered chip.
    fn pins_down(&mut self);
    /// The headphone jack's level: plugged in (X51v: GPIO83 high). Valid
    /// only while the codec is powered and set up.
    fn jack_in(&mut self) -> bool;
    /// Whether the jack's edge latch caught an edge since the last call
    /// (X51v: GPIO83's `GEDR` bit, both edges armed); clears it.
    fn take_jack_edge(&mut self) -> bool;
    /// A millisecond clock (wrapping).
    fn now_ms(&mut self) -> u32;
    /// Whether the plug in the jack carries a microphone (X51v: GPIO96
    /// low with the codec powered: Dell's driver then records from the
    /// headset's input; a plain headphone plug leaves it high). Read only
    /// with headphones in.
    fn headset_mic(&mut self) -> bool {
        false
    }
    /// Waits `us` microseconds (keeping any watchdog fed).
    fn delay_us(&mut self, us: u32);
}

/// The I2S link at the session rate.
pub trait Link {
    /// Switches it on; `false` if the controller didn't take it.
    fn start(&mut self) -> bool;
    /// Switches it off.
    fn stop(&mut self);
    /// Recording on or off, the link running.
    fn record(&mut self, on: bool) {
        let _ = on;
    }
    /// Whether it ran out of sound to send since the last look (R1066).
    fn ran_dry(&mut self) -> bool {
        false
    }
    /// Whether taking it found it on and switched it off (R301: a crashed
    /// run's link, reset at take): that switch-off counts for the guard.
    fn found_on(&self) -> bool {
        false
    }
}

impl<B: RegisterBus> Link for PxaI2s<B> {
    fn start(&mut self) -> bool {
        PxaI2s::start(self, LINK_RATE)
    }

    fn stop(&mut self) {
        PxaI2s::stop(self);
    }

    fn record(&mut self, on: bool) {
        PxaI2s::record(self, on);
    }

    fn ran_dry(&mut self) -> bool {
        PxaI2s::ran_dry(self)
    }

    fn found_on(&self) -> bool {
        PxaI2s::found_on(self)
    }
}

/// Why audio didn't come up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// The I2S controller didn't take the switch-on even after the guard.
    LinkRefused,
    /// The codec didn't answer or refused a write.
    Codec(I2cError),
}

/// Why a sound didn't play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// Audio couldn't come up.
    Up(AudioError),
    /// The DMA stream failed.
    Stream(StreamError),
}

/// What a power-up did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Powered {
    /// Milliseconds waited for the restart guard (0 if none was due).
    pub waited_ms: u32,
    /// Where sound goes.
    pub output: Output,
    /// A jack edge came while audio was down (and was read now, not then).
    pub jack_was_dirty: bool,
    /// The codec's I2C address.
    pub address: u8,
    /// It woke from sleep: I2S was already running (no guard, no restart).
    pub from_sleep: bool,
}

/// The codec: its bus while down, the driver while up.
enum Codec<I> {
    Down(I),
    Up(Wm8750<I>),
    /// On its way up ([`Audio::up_step`]), nothing to do until `due`
    /// (`now_ms`): its VMID charging, or (`settling`) its amplifier coming
    /// on (the route it comes on for, and whether the jack had moved while
    /// audio was down).
    Coming {
        codec: Wm8750<I>,
        due: u32,
        settling: Option<(Output, bool)>,
        from_sleep: bool,
    },
    /// Only between the two, inside a call.
    Moving,
}

/// The audio service's S1 core.
pub struct Audio<B, I, L> {
    board: B,
    link: L,
    codec: Codec<I>,
    level: u32,
    /// When I2S was last switched off (`now_ms`), for the restart guard.
    stopped_at: Option<u32>,
    /// A jack edge came while down.
    jack_dirty: bool,
    /// A jack edge seen while up, waiting out the debounce: since when.
    jack_pending: Option<u32>,
    amp: bool,
    /// The amplifier switched on for a jack's re-route to the speaker, not
    /// yet settled: since when (`now_ms`); the route follows at a later
    /// [`Audio::poll_jack`] (R884: its settle, 70 ms then, had held the loop).
    amp_since: Option<u32>,
    /// I2S is running (up, or asleep: the codec off, the link on).
    link_on: bool,
    /// The quiet time (`now_ms`), for the idle sleep.
    quiet: Quiet,
    /// The microphone listened to (ADR-0032 S5): the codec never sleeps
    /// while it is.
    listening: Option<Mic>,
    /// The chip's bass, treble and 3D sound, given again at each power-up.
    sound: Sound,
    /// What the samples come in short of (dB), given again too.
    taken: u8,
}

impl<B: Board, I: I2cBus, L: Link> Audio<B, I, L> {
    /// Takes the board, the I2S link and the codec's I2C bus; audio is down
    /// (nothing switched). `level` is the output level, 0-100.
    pub fn new(mut board: B, link: L, bus: I, level: u32) -> Self {
        // R301: a link found on was switched off when it was taken, so the
        // first switch-on waits out the guard (a crash never silences the
        // next run; a clean start waits nothing)
        let stopped_at = link.found_on().then(|| board.now_ms());
        Self {
            board,
            link,
            codec: Codec::Down(bus),
            level: level.min(100),
            stopped_at,
            jack_dirty: false,
            jack_pending: None,
            amp: false,
            amp_since: None,
            link_on: false,
            quiet: Quiet::default(),
            listening: None,
            sound: Sound::default(),
            taken: 0,
        }
    }

    /// The chip's own bass, treble and 3D sound, heard on wired headphones
    /// ([`phones`] does a Bluetooth headset's), at once if up, and kept
    /// through its sleep.
    pub fn set_sound(&mut self, s: Sound) -> Result<(), I2cError> {
        let was = core::mem::replace(&mut self.sound, s);
        match &mut self.codec {
            Codec::Up(c) if was != s => c.set_sound(s),
            _ => Ok(()),
        }
    }

    /// What the samples from now on come in short of, for a boost past the
    /// chip's own room ([`Sound::past_room`], [`phones::take`]).
    pub fn set_taken(&mut self, db: u8) -> Result<(), I2cError> {
        self.taken = db;
        match &mut self.codec {
            Codec::Up(c) => c.set_taken(db),
            _ => Ok(()),
        }
    }

    /// The microphone listened to (none: not recording).
    #[must_use]
    pub fn listening(&self) -> Option<Mic> {
        self.listening
    }

    /// Listens (`on`) or stops (ADR-0032 S5): audio brought up if it isn't,
    /// the headset's microphone when the plug in the jack has one, else
    /// the X51v's own; recording on in the link. The samples come in on
    /// the receive FIFO's left channel at the session rate, playback
    /// carrying on. Stopping lets the codec's idle sleep come back.
    pub fn listen(&mut self, on: bool) -> Result<Option<Mic>, AudioError> {
        if !on {
            if let Codec::Up(c) = &mut self.codec {
                c.listen(None).map_err(AudioError::Codec)?;
            }
            self.link.record(false);
            self.listening = None;
            self.quiet.over(self.board.now_ms());
            return Ok(None);
        }
        let up = self.up()?;
        let mic = self.mic_for(up.output);
        if let Codec::Up(c) = &mut self.codec {
            c.listen(Some(mic)).map_err(AudioError::Codec)?;
        }
        self.link.record(true);
        self.listening = Some(mic);
        Ok(Some(mic))
    }

    /// The microphone for `output`: the headset's with headphones in and a
    /// microphone on the plug.
    fn mic_for(&mut self, output: Output) -> Mic {
        if output == Output::Headphones && self.board.headset_mic() {
            Mic::Headset
        } else {
            Mic::Builtin
        }
    }

    /// Whether the codec sleeps with I2S still running (ADR-0032 R5).
    #[must_use]
    pub fn is_asleep(&self) -> bool {
        matches!(self.codec, Codec::Down(_)) && self.link_on
    }

    /// Whether audio is up.
    #[must_use]
    pub fn is_up(&self) -> bool {
        matches!(self.codec, Codec::Up(_))
    }

    /// Whether the sound chip ran out of sound since the last look (R1066).
    pub fn ran_dry(&mut self) -> bool {
        self.link.ran_dry()
    }

    /// Where sound goes while up.
    #[must_use]
    pub fn output(&self) -> Option<Output> {
        match &self.codec {
            Codec::Up(c) => Some(c.output()),
            _ => None,
        }
    }

    /// Where sound will go: [`Self::output`], and on the way up as soon as
    /// the jack has been read (the amplifier still coming on), so a song's
    /// first sound is made for it meanwhile.
    #[must_use]
    pub fn heading(&self) -> Option<Output> {
        match &self.codec {
            Codec::Coming {
                settling: Some((to, _)),
                ..
            } => Some(*to),
            _ => self.output(),
        }
    }

    /// Whether a jack edge came while down and hasn't been read yet.
    #[must_use]
    pub fn jack_dirty(&self) -> bool {
        self.jack_dirty
    }

    /// The board (for its log or its own lines).
    pub fn board_mut(&mut self) -> &mut B {
        &mut self.board
    }

    /// The I2S link (for its status in a log).
    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// The output level, 0-100.
    #[must_use]
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Sets the output level (0-100), at once if up.
    pub fn set_level(&mut self, level: u32) -> Result<(), I2cError> {
        self.level = level.min(100);
        match &mut self.codec {
            Codec::Up(c) => c.set_level(self.level),
            _ => Ok(()),
        }
    }

    /// Brings audio up (nothing to do if it is, but the idle time restarts).
    /// From sleep only the codec comes up: I2S is already running, so no
    /// guard and no restart. See the crate's notes for the order; any
    /// failure puts everything back down. Also the early wake: call it on a
    /// touch or a key press, so a click that follows plays at once.
    ///
    /// It waits out each step ([`Self::up_step`], for a caller with a screen
    /// to keep moving).
    pub fn up(&mut self) -> Result<Powered, AudioError> {
        let waited_ms = match self.codec {
            Codec::Down(_) if !self.link_on => self.wait_out_guard(),
            _ => 0,
        };
        loop {
            if let Some(p) = self.up_step()? {
                return Ok(Powered { waited_ms, ..p });
            }
            if let Codec::Coming { due, .. } = self.codec {
                let left = due.wrapping_sub(self.board.now_ms());
                if left < 1 << 31 {
                    self.board.delay_us(left * 1_000);
                }
            }
        }
    }

    /// One step of [`Self::up`], never a wait past 2 ms: `None` while the
    /// restart guard, the codec's VMID or the amplifier still takes its time
    /// (call again in a pass or two; ~150 ms in all). R801: a song's start
    /// held the whole loop for them, and the record slid out of its sleeve at
    /// 23 fps with one step of 240 ms.
    pub fn up_step(&mut self) -> Result<Option<Powered>, AudioError> {
        let now = self.board.now_ms();
        self.quiet.over(now);
        match core::mem::replace(&mut self.codec, Codec::Moving) {
            Codec::Up(c) => {
                let p = Powered {
                    waited_ms: 0,
                    output: c.output(),
                    jack_was_dirty: false,
                    address: c.address(),
                    from_sleep: false,
                };
                self.codec = Codec::Up(c);
                Ok(Some(p))
            }
            Codec::Down(bus) => {
                if !self.link_on && self.guard_left() > 0 {
                    self.codec = Codec::Down(bus);
                    return Ok(None);
                }
                self.power_on(bus).map(|()| None)
            }
            Codec::Coming {
                codec,
                due,
                settling,
                from_sleep,
            } => {
                if now.wrapping_sub(due) >= 1 << 31 {
                    self.codec = Codec::Coming {
                        codec,
                        due,
                        settling,
                        from_sleep,
                    };
                    return Ok(None);
                }
                match settling {
                    None => self.read_jack(codec, from_sleep),
                    Some(to) => self.route_up(codec, to, from_sleep).map(Some),
                }
            }
            Codec::Moving => unreachable!("between two states only inside a call"),
        }
    }

    /// How long until [`Self::up_step`] has something to do again (ms), 0 if
    /// it has now; `None` when no step is owed (up, or the first not taken).
    /// The caller sleeps so long and no longer.
    ///
    /// Rule 0: Dell waits every step out with his thread held (161 ms to the
    /// first sound); our loop looked every 20 ms, so each of the two waits
    /// ended up to 20 ms late (92, 109 and 150 ms on the X51v, 2026-12-30).
    pub fn step_in(&mut self) -> Option<u32> {
        let Codec::Coming { due, .. } = self.codec else {
            return None;
        };
        let left = due.wrapping_sub(self.board.now_ms());
        Some(if left < 1 << 31 { left } else { 0 })
    }

    /// The first step: the supply, the pins, I2S, the codec's set-up, its
    /// VMID left charging.
    fn power_on(&mut self, bus: I) -> Result<(), AudioError> {
        let from_sleep = self.link_on;
        self.board.codec_power(true);
        self.board.delay_us(POWER_SETTLE_US);
        self.board.pins_up();
        if !from_sleep {
            if !self.link.start() {
                self.codec = Codec::Down(bus);
                self.back_down();
                return Err(AudioError::LinkRefused);
            }
            self.link_on = true;
            // no wait: the codec takes its first word with its clock just
            // started (Dell waits 1 ms; rp-tone on the X51v, 2026-12-26)
        }
        // Muted until the route is known: nothing reaches the wrong output.
        match Wm8750::start_at(bus, 0, CODEC_RATE) {
            Ok(codec) => {
                self.codec = Codec::Coming {
                    codec,
                    due: self.due_in(JACK_SETTLE_US),
                    settling: None,
                    from_sleep,
                };
                Ok(())
            }
            Err((e, bus)) => Err(self.codec_failed(e, bus)),
        }
    }

    /// VMID charged: the jack read, the amplifier on for the speaker.
    fn read_jack(
        &mut self,
        codec: Wm8750<I>,
        from_sleep: bool,
    ) -> Result<Option<Powered>, AudioError> {
        let codec = match codec.charged() {
            Ok(c) => c,
            Err((e, bus)) => return Err(self.codec_failed(e, bus)),
        };
        // The jack is valid now; the latch's edges until here are this read.
        let plugged = self.board.jack_in();
        let _ = self.board.take_jack_edge();
        self.jack_pending = None;
        let to = (output(plugged), core::mem::take(&mut self.jack_dirty));
        if to.0 == Output::Headphones {
            return self.route_up(codec, to, from_sleep).map(Some);
        }
        self.board.speaker_amp(true);
        self.amp = true;
        self.codec = Codec::Coming {
            codec,
            due: self.due_in(AMP_SETTLE_US),
            settling: Some(to),
            from_sleep,
        };
        Ok(None)
    }

    /// The last step: the route and the level, and audio is up.
    fn route_up(
        &mut self,
        mut codec: Wm8750<I>,
        (output, jack_was_dirty): (Output, bool),
        from_sleep: bool,
    ) -> Result<Powered, AudioError> {
        let set = codec
            .route(output)
            // while the level is still 0: a boost never ahead of its room
            .and_then(|()| match self.sound {
                s if s == Sound::default() => Ok(()),
                s => codec.set_sound(s),
            })
            .and_then(|()| codec.set_taken(self.taken))
            .and_then(|()| codec.set_level(self.level));
        let address = codec.address();
        self.codec = Codec::Up(codec);
        if let Err(e) = set {
            let _ = self.down();
            return Err(AudioError::Codec(e));
        }
        self.quiet.over(self.board.now_ms());
        // moved since it was read (the amplifier coming on): looked at again
        // as any edge while up
        if core::mem::take(&mut self.jack_dirty) {
            self.jack_pending = Some(self.board.now_ms());
        }
        Ok(Powered {
            waited_ms: 0,
            output,
            jack_was_dirty,
            address,
            from_sleep,
        })
    }

    /// The codec refused a write on its way up: everything back down.
    fn codec_failed(&mut self, e: I2cError, bus: I) -> AudioError {
        self.codec = Codec::Down(bus);
        self.back_down();
        AudioError::Codec(e)
    }

    /// `now_ms` once `us` has passed for certain (the clock's own
    /// millisecond, perhaps nearly over, on top).
    fn due_in(&mut self, us: u32) -> u32 {
        self.board.now_ms().wrapping_add(us.div_ceil(1_000) + 1)
    }

    /// The early wake (ADR-0032 R5): the same as [`Self::up`], named for
    /// the shell's touch and key handlers.
    pub fn wake(&mut self) -> Result<Powered, AudioError> {
        self.up()
    }

    /// Puts the codec to sleep (nothing to do unless up): the amplifier
    /// off, the codec's insides down, the I2C pins low, its supply off;
    /// **I2S keeps running**, so waking needs no restart and the 645 ms rule
    /// never applies.
    pub fn sleep(&mut self) -> Result<(), I2cError> {
        if !self.is_up() {
            return Ok(());
        }
        let Codec::Up(codec) = core::mem::replace(&mut self.codec, Codec::Moving) else {
            unreachable!("audio was up")
        };
        self.amp_off();
        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        self.board.pins_down();
        self.board.codec_power(false);
        // The jack line falls with the supply: our edge, not a jack change.
        let _ = self.board.take_jack_edge();
        r
    }

    /// Once a pass of its the loop: the codec put to sleep when
    /// [`Quiet::look`] says so. Returns whether it just went to sleep.
    pub fn look(&mut self, now: Look) -> bool {
        self.quiet.look(now, self.board.now_ms()) && self.rest()
    }

    /// The idle rule: after [`SLEEP_AFTER_MS`] with no sound and no wake,
    /// the codec sleeps. Returns whether it just went to sleep. Call it on
    /// a timer.
    pub fn idle(&mut self) -> bool {
        self.quiet.long(self.board.now_ms()) && self.rest()
    }

    /// Nothing more is to sound (its app closed, the light off): the codec
    /// sleeps now, no quiet time waited out. Returns whether it did: not
    /// while it listens, comes up or sleeps already.
    pub fn rest(&mut self) -> bool {
        if !self.is_up() || self.listening.is_some() {
            return false;
        }
        let _ = self.sleep();
        true
    }

    /// Takes audio down (nothing to do if it is): the amplifier off, the
    /// codec's insides down (muted first), I2S off (the guard starts), the
    /// pins held low, the supply off. Every step runs; the first codec
    /// write that failed is reported.
    pub fn down(&mut self) -> Result<(), I2cError> {
        if matches!(self.codec, Codec::Down(_)) {
            if self.link_on {
                // Asleep: the codec is already off; I2S goes off now.
                self.link.stop();
                self.link_on = false;
                self.stopped_at = Some(self.board.now_ms());
            }
            return Ok(());
        }
        // (Up, or on its way there: the same way down from either.)
        let (Codec::Up(codec) | Codec::Coming { codec, .. }) =
            core::mem::replace(&mut self.codec, Codec::Moving)
        else {
            unreachable!("audio was up")
        };
        self.amp_off();
        let (r, bus) = codec.power_down();
        self.codec = Codec::Down(bus);
        if self.listening.take().is_some() {
            self.link.record(false);
        }
        self.back_down();
        // The jack line falls with the codec's supply (it reads high only
        // while powered): that edge is ours, not a jack change. (Caught by
        // the emulator's model, 2026-10-18.)
        let _ = self.board.take_jack_edge();
        r
    }

    /// Looks at the jack's edge latch: while up, an edge that holds for
    /// [`JACK_DEBOUNCE_MS`] re-routes (the new output returned); while
    /// down, an edge only marks the jack dirty. Call it from the GPIO
    /// interrupt's event, or on a timer.
    pub fn poll_jack(&mut self) -> Option<Output> {
        let edge = self.board.take_jack_edge();
        if !self.is_up() {
            // (its supply just on, the jack not read yet: the line rising
            // with the supply is ours, and the read takes it)
            let ours = matches!(self.codec, Codec::Coming { settling: None, .. });
            self.jack_dirty |= edge && !ours;
            return None;
        }
        let now = self.board.now_ms();
        if edge {
            // A new edge restarts the debounce.
            self.jack_pending = Some(now);
        }
        let since = self.jack_pending?;
        if now.wrapping_sub(since) < JACK_DEBOUNCE_MS {
            return None;
        }
        self.jack_pending = None;
        let want = output(self.board.jack_in());
        let Codec::Up(c) = &self.codec else {
            return None;
        };
        if c.output() == want {
            self.amp_since = None;
            return None;
        }
        // To the speaker: the amplifier on now, the route once it settled,
        // the loop not held meanwhile (the jack's sound stays where it was,
        // as through the debounce)
        if want == Output::Speaker {
            if !self.amp {
                self.board.speaker_amp(true);
                self.amp = true;
                self.amp_since = Some(now);
            }
            if let Some(t) = self.amp_since {
                // the clock's own millisecond on top, as [`Self::due_in`]
                if now.wrapping_sub(t) <= AMP_SETTLE_US.div_ceil(1_000) {
                    self.jack_pending = Some(since);
                    return None;
                }
                self.amp_since = None;
            }
        }
        self.reroute(want).ok().map(|()| want)
    }

    /// Plays `frames` frames from `source` through `dma` by looping `ring`
    /// (as [`rp_drv_pxa_i2s::stream`]), bringing audio up first. Audio
    /// stays up after (the session rule).
    #[allow(clippy::too_many_arguments)]
    pub fn play(
        &mut self,
        dma: &mut dyn DmaRing,
        ring: &mut [u8],
        source: &mut dyn Iterator<Item = u32>,
        frames: u32,
        now: &mut dyn FnMut() -> u32,
        stall: u32,
        idle: &mut dyn FnMut(),
    ) -> Result<Streamed, PlayError> {
        self.up().map_err(PlayError::Up)?;
        let r = stream(dma, ring, source, frames, now, stall, idle).map_err(PlayError::Stream);
        self.quiet.over(self.board.now_ms());
        r
    }

    /// To headphones: the speaker pair muted first, then the amplifier off.
    /// To the speaker: the amplifier on and settled, then the route.
    fn reroute(&mut self, to: Output) -> Result<(), I2cError> {
        if to == Output::Speaker {
            self.amp_on();
        }
        // a headset plugged in or out while recording: its microphone
        // follows
        let mic = self.listening.map(|_| self.mic_for(to));
        let r = match &mut self.codec {
            Codec::Up(c) => c.route(to).and_then(|()| match mic {
                Some(m) if c.mic() != Some(m) => c.listen(Some(m)),
                _ => Ok(()),
            }),
            _ => Ok(()),
        };
        if mic.is_some() {
            self.listening = mic;
        }
        if to == Output::Headphones {
            self.amp_off();
        }
        r
    }

    fn amp_on(&mut self) {
        if !self.amp {
            self.board.speaker_amp(true);
            self.amp = true;
            self.board.delay_us(AMP_SETTLE_US);
        }
    }

    fn amp_off(&mut self) {
        if self.amp {
            self.board.speaker_amp(false);
            self.amp = false;
            self.amp_since = None;
        }
    }

    /// Everything but the codec's own registers and the amplifier, down: I2S
    /// (its switch-off time kept for the guard), the pins, the supply. The
    /// amplifier is on only while the codec is up, and [`Self::down`] takes
    /// it off first.
    fn back_down(&mut self) {
        debug_assert!(!self.amp, "the amplifier outlived the codec");
        self.link.stop();
        self.link_on = false;
        self.stopped_at = Some(self.board.now_ms());
        self.board.pins_down();
        self.board.codec_power(false);
    }

    /// Waits until the restart guard has passed; how long it waited (ms).
    fn wait_out_guard(&mut self) -> u32 {
        let left = self.guard_left();
        if left > 0 {
            self.board.delay_us(left * 1_000);
        }
        left
    }

    /// What is left of the restart guard (ms).
    fn guard_left(&mut self) -> u32 {
        let Some(at) = self.stopped_at else { return 0 };
        RESTART_GUARD_MS.saturating_sub(self.board.now_ms().wrapping_sub(at))
    }
}

fn output(plugged: bool) -> Output {
    if plugged {
        Output::Headphones
    } else {
        Output::Speaker
    }
}

#[cfg(test)]
mod tests;
