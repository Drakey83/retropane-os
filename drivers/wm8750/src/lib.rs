//! Wolfson WM8750 stereo codec (public datasheet), playback side: found on
//! the I2C bus at either of its two addresses (the board's CSB pin picks
//! one; the X51v's isn't recorded, so both are tried), then set up as an
//! I2S slave taking 16-bit samples, DACs routed to both output pairs
//! (headphones: LOUT1/ROUT1; speaker: LOUT2/ROUT2).
//!
//! Registers are write-only: each write is two bytes, the 7-bit register
//! number and the 9-bit value. The driver keeps what it wrote.
//!
//! On the X51v the codec's I2C lines are gated by GPIO82: Windows Mobile's
//! driver drives it high for each transfer and low after (docs/hw/audio.md,
//! static read 2026-10-17); without it the codec never answers. [`Gated`]
//! does that around every write.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::{I2cBus, I2cError};

/// The two addresses the codec answers on (CSB low, high).
pub const ADDRESSES: [u8; 2] = [0x1A, 0x1B];

mod reg {
    pub const LINVOL: u8 = 0x00;
    pub const LOUT1: u8 = 0x02;
    pub const ROUT1: u8 = 0x03;
    pub const DAC_CTRL: u8 = 0x05;
    pub const IFACE: u8 = 0x07;
    pub const SRATE: u8 = 0x08;
    pub const BASS: u8 = 0x0C;
    pub const TREBLE: u8 = 0x0D;
    pub const RESET: u8 = 0x0F;
    pub const WIDE: u8 = 0x10;
    pub const ALC1: u8 = 0x11;
    pub const ALC2: u8 = 0x12;
    pub const NGATE: u8 = 0x14;
    pub const LADC: u8 = 0x15;
    pub const ADCIN: u8 = 0x1F;
    pub const LADCIN: u8 = 0x20;
    pub const PWR1: u8 = 0x19;
    pub const PWR2: u8 = 0x1A;
    pub const LMIX1: u8 = 0x22;
    pub const RMIX2: u8 = 0x25;
    pub const LOUT2: u8 = 0x28;
    pub const ROUT2: u8 = 0x29;
}

/// Output volume register: update both channels together, change at a
/// zero crossing (no clicks).
const VOL_UPDATE: u16 = 1 << 8;
const VOL_ZC: u16 = 1 << 7;
/// Output volume codes: 0x79 is 0 dB, 1 dB per step, below 0x30 is mute.
const VOL_0DB: u16 = 0x79;
const VOL_MIN: u16 = 0x30;

/// Register 25 (`PWR1`): VMID on its 5k divider (`VMIDSEL` = 11, fast
/// start) and VREF on.
const PWR1_FAST_START: u16 = 0x1C0;
/// Register 25: VMID on its 50k divider (`VMIDSEL` = 01, playback) and VREF
/// on.
const PWR1_PLAYBACK: u16 = 0x0C0;
/// Register 25: VMID on its 500k divider (`VMIDSEL` = 10, the datasheet's
/// low-power standby) and VREF on: the reference stays charged.
const PWR1_STANDBY: u16 = 0x140;
/// Register 26: the DACs and both output pairs.
const PWR2_PLAYBACK: u16 = 0x1F8;

/// How long VMID charges on its fast-start divider before the set-up
/// moves it to the playback divider. Copied from Dell's driver (it waits
/// 75 ms after register 25 = 0x1C2 before reading the jack; imitation
/// audit); S1 run 2 read the jack right 75 ms after.
// inherited: iv-A6 imitation-audit Audio, Dell wavedev.dll (75 ms VMID charge)
pub const VMID_CHARGE_US: u32 = 75_000;

/// Register 25's microphone bits: the left input amplifier (`AINL`), the
/// left ADC (`ADCL`) and the microphone's bias (`MICB`).
const PWR1_LISTEN: u16 = 1 << 5 | 1 << 3 | 1 << 1;

/// Which microphone the left input listens to. Dell's driver
/// (`wavedev.dll` A08, `FUN_02464ff8` and `FUN_024656d4`, read
/// 2026-12-17): `LINPUT1` the built-in, `LINPUT2` the headset's, taken
/// when the jack says plugged in and GPIO96 reads 0 (a plain headphone
/// plug leaves GPIO96 at 1: docs/hw/audio.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mic {
    /// The X51v's own, `LINPUT1`.
    Builtin,
    /// A headset's, on the jack's ring: `LINPUT2`.
    Headset,
}

impl Mic {
    /// Register 32 (`LADCIN`): `LINSEL` in bits 7-6, the microphone boost
    /// (`LMICBOOST`, 11 = +29 dB) in bits 5-4.
    // inherited: iv-A6 imitation-audit Audio, Dell wavedev.dll A08 FUN_024656d4 (both inputs at +29 dB;
    // the level control then sets the gain: measured against Windows
    // Mobile's recording on the kit, R830)
    const fn ladcin(self) -> u16 {
        match self {
            Self::Builtin => 0x030,
            Self::Headset => 0x070,
        }
    }
}

/// The level control (register 17, `ALC1`): on the left channel
/// (`ALCSEL` 10), most gain +30 dB (`MAXGAIN` 111), aiming at -12 dBFS
/// (`ALCL` 1011: -28.5 + 1.5 dB a step). Dell aims at -6 dBFS (0x17F);
/// ours keeps 6 dB more room, so a sudden loud word reaches the limit of
/// neither the converter nor the 4-bit coding that keeps it.
const ALC_LISTEN: u16 = 0b10 << 7 | 0b111 << 4 | 0b1011;
/// Register 18 (`ALC2`): gain changes at zero crossings (Dell's and the
/// datasheet's default hold time).
const ALC2_ZC: u16 = 1 << 7;
/// The noise gate (register 20, `NGATE`): on (`NGAT`), holding the gain
/// where it is (`NGG` 00) below -64.5 dBFS (`NGTH` 8): between words the
/// level control stops turning the room's hiss up. Dell leaves the gate
/// off (0x000), so its quiet moments rise to the full +30 dB.
const NGATE_HOLD: u16 = 8 << 3 | 1;
/// The left input's starting gain (register 0): 0 dB (`LINVOL` 0x17), the
/// update latched (`LIVU`); the level control moves it from there.
const LINVOL_0DB: u16 = 1 << 8 | 0x17;
/// The left input muted (`LINMUTE`, `LIVU`).
const LINVOL_MUTE: u16 = 1 << 8 | 1 << 7;
/// The left ADC's digital volume at 0 dB (0xC3), latched (`LDVU`).
const LADC_0DB: u16 = 1 << 8 | 0xC3;

/// DAC soft mute (`DAC_CTRL` bit 3).
const DAC_MUTE: u16 = 1 << 3;
/// The DAC's samples at half (-6 dB, `DAC_CTRL` bit 7): room for what the
/// chip's own filters raise.
const DAC_HALF: u16 = 1 << 7;
/// What [`DAC_HALF`] takes, in the output volume's 1 dB steps.
const HALF_DB: u16 = 6;

/// The chip's own bass, treble and 3D sound (registers 12, 13 and 16),
/// which cost the processor nothing. Heard on wired headphones only: the
/// speaker is left alone (Music tunes it to its own measured curve), and a
/// Bluetooth headset's are `rp_audio::phones`.
///
/// Rule 0. Dell's driver writes the three registers and leaves a full-scale
/// song no room for what they raise. Ours halves the samples first and
/// gives the 6 dB back in the analog volume, as far as that stays at or
/// under 0 dB: as loud at every volume but the top few steps, and never
/// louder than without it. What a setting raises past those 6 dB
/// ([`Sound::past_room`]) the sound's maker takes off its samples, and
/// [`Wm8750::set_taken`] gives back the same way: no note clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    /// Bass, 1.5 dB steps: -4 (-6 dB) to 6 (+9 dB), 0 off.
    pub bass: i8,
    /// The bass filter's corner at 200 Hz, not 130.
    pub bass_high: bool,
    /// Treble, the same steps.
    pub treble: i8,
    /// The treble filter's corner at 4 kHz, not 8.
    pub treble_low: bool,
    /// 3D sound, 0 (off) to 8, as Dell's setting.
    pub wide: u8,
}

impl Sound {
    /// What `output` gets of it.
    fn on(self, output: Output) -> Self {
        match output {
            Output::Headphones => self,
            Output::Speaker => Self::default(),
        }
    }

    /// Whether a sample can come out larger than it went in.
    fn raises(self) -> bool {
        self.bass > 0 || self.treble > 0 || self.wide > 0
    }

    /// How much more than the halving's 6 dB a full-scale note can come out
    /// over full scale, in whole dB: the stronger of the two tones and the
    /// 3D add up (every pair measured in `rp_audio`'s own filters, within
    /// 0.02 dB; the chip's are taken to be the same).
    #[must_use]
    pub fn past_room(self) -> u8 {
        // each 3D step's most, hundredths of a dB
        const WIDE: [u16; 9] = [0, 104, 198, 282, 358, 429, 494, 555, 611];
        let tone = self.bass.max(self.treble).clamp(0, 6) as u16 * 150;
        let most = tone + WIDE[usize::from(self.wide.min(8))];
        most.saturating_sub(100 * HALF_DB).div_ceil(100) as u8
    }

    /// The registers and their values. Bits 3-0 of the two tones: 15 off,
    /// else 1.5 dB a code, 7 for none (the datasheet's, not checked on the
    /// X51v: R637). Dell's 3D: the playback mode and the depth, 0 to 15.
    fn registers(self) -> [(u8, u16); 3] {
        let code = |step: i8| match step.clamp(-4, 6) {
            0 => 15,
            s => (7 - s) as u16,
        };
        let depth = (u16::from(self.wide.min(8)) * 15).div_ceil(8);
        [
            (reg::BASS, u16::from(self.bass_high) << 6 | code(self.bass)),
            (
                reg::TREBLE,
                u16::from(self.treble_low) << 6 | code(self.treble),
            ),
            (reg::WIDE, 1 << 7 | depth << 1 | u16::from(depth > 0)),
        ]
    }
}

/// The sample rate the codec expects, with its master clock at 256 fs (the
/// PXA's I2S system clock, `SADIV` picks both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleRate {
    /// 48 kHz from 12.288 MHz (`SR` = 00000: proven on the X51v, rp-tone).
    Khz48,
    /// 44.1 kHz from 11.2896 MHz (`SR` = 10000; the datasheet's table as the
    /// emulator's WM8750 model carries it; the session rate, ADR-0032 A1).
    Khz44_1,
}

impl SampleRate {
    /// Register 8 (`SRATE`): normal mode, `SR` in bits 5-1.
    fn srate(self) -> u16 {
        match self {
            Self::Khz48 => 0b00000 << 1,
            Self::Khz44_1 => 0b10000 << 1,
        }
    }
}

/// Where sound goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Headphones only (plugged in: the speaker is muted).
    Headphones,
    /// The speaker (and the headphone pair, harmlessly, with nothing in).
    Speaker,
}

/// A line that must be open for the codec to hear the bus.
pub trait Gate {
    /// Opens (`true`) or closes the gate.
    fn set(&mut self, open: bool);
}

/// An I2C bus behind a [`Gate`]: open for each write, closed after it,
/// whether the write succeeded or not (as Windows Mobile does: the lines
/// are shared with another device, so the gate is never left open).
pub struct Gated<I, G> {
    /// The bus.
    pub bus: I,
    /// The gate.
    pub gate: G,
}

impl<I: I2cBus, G: Gate> I2cBus for Gated<I, G> {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
        self.gate.set(true);
        let r = self.bus.write(addr, data);
        self.gate.set(false);
        r
    }
}

/// The codec, found and set up.
pub struct Wm8750<I> {
    i2c: I,
    addr: u8,
    level: u32,
    output: Output,
    rate: SampleRate,
    /// The microphone listened to (none: the inputs off).
    mic: Option<Mic>,
    /// The chip's tone and 3D as asked for.
    sound: Sound,
    /// The samples halved ([`DAC_HALF`]).
    halved: bool,
    /// What the samples come in short of ([`Self::set_taken`]), dB.
    taken: u8,
    /// Muted at the DACs ([`DAC_MUTE`]), whatever else is set meanwhile.
    muted: bool,
}

impl<I: I2cBus> Wm8750<I> {
    /// Finds the codec (whichever address answers) and sets it up for
    /// 48 kHz 16-bit I2S playback from a 12.288 MHz master clock (256 fs),
    /// outputs at `level` (0-100). The bus comes back if no codec answers.
    /// `wait_us` waits that many microseconds: the start-up charges VMID
    /// on its fast divider for [`VMID_CHARGE_US`], then moves it to the
    /// playback divider, so the codec comes back complete (no caller can
    /// leave it half started).
    pub fn init(i2c: I, level: u32, wait_us: &mut dyn FnMut(u32)) -> Result<Self, (I2cError, I)> {
        Self::init_at(i2c, level, SampleRate::Khz48, wait_us)
    }

    /// As [`Self::init`], at `rate` (the I2S side must run at the same rate).
    pub fn init_at(
        i2c: I,
        level: u32,
        rate: SampleRate,
        wait_us: &mut dyn FnMut(u32),
    ) -> Result<Self, (I2cError, I)> {
        let codec = Self::start_at(i2c, level, rate)?;
        // VMID charged on the fast divider, then the playback one.
        wait_us(VMID_CHARGE_US);
        codec.charged()
    }

    /// [`Self::init_at`]'s first half, for a caller with other work to do
    /// while VMID charges: set up, the fast divider charging. Complete only
    /// after [`Self::charged`], [`VMID_CHARGE_US`] later.
    pub fn start_at(mut i2c: I, level: u32, rate: SampleRate) -> Result<Self, (I2cError, I)> {
        // Found by its first set-up write, the reset (as Windows Mobile
        // starts; the X51v's controller can't do address-only transfers:
        // docs/hw/audio.md).
        let reset = word(reg::RESET, 0);
        let Some(addr) = ADDRESSES
            .into_iter()
            .find(|&a| i2c.write(a, &reset).is_ok())
        else {
            return Err((I2cError::NoDevice, i2c));
        };
        let mut codec = Self {
            i2c,
            addr,
            level: 0,
            output: Output::Speaker,
            rate,
            mic: None,
            sound: Sound::default(),
            halved: false,
            taken: 0,
            muted: false,
        };
        let setup = [
            // VMID on its 5k divider (fast start) and VREF: the reference
            // charges quickly, as Windows Mobile's driver starts it
            // (register 25 = 0x1C2, then 75 ms, then the jack: S1 run 1
            // showed the jack line low for seconds with the 50k divider).
            // `normal_vmid` moves to 50k once it has charged.
            (reg::PWR1, PWR1_FAST_START),
            // DACs, both output pairs.
            (reg::PWR2, PWR2_PLAYBACK),
            // I2S, 16-bit, slave (the PXA drives the clocks).
            (reg::IFACE, 0x002),
            // The rate, from a 256 fs master clock (normal mode).
            (reg::SRATE, rate.srate()),
            // DAC unmuted.
            (reg::DAC_CTRL, 0x000),
            // Left DAC to the left mixer, right DAC to the right.
            (reg::LMIX1, 0x150),
            (reg::RMIX2, 0x150),
        ];
        for (r, v) in setup {
            if let Err(e) = codec.set(r, v) {
                return Err((e, codec.i2c));
            }
        }
        if let Err(e) = codec.set_level(level) {
            return Err((e, codec.i2c));
        }
        Ok(codec)
    }

    /// VMID has charged ([`Self::start_at`], [`VMID_CHARGE_US`] ago): onto
    /// the playback divider.
    pub fn charged(mut self) -> Result<Self, (I2cError, I)> {
        match self.set(reg::PWR1, self.pwr1()) {
            Ok(()) => Ok(self),
            Err(e) => Err((e, self.i2c)),
        }
    }

    /// Register 25 once VMID has charged: the playback divider and VREF,
    /// and the microphone's bits while it listens.
    fn pwr1(&self) -> u16 {
        PWR1_PLAYBACK | if self.mic.is_some() { PWR1_LISTEN } else { 0 }
    }

    /// Listens to `mic` (none: stops): the input's path and boost, the
    /// level control and the noise gate, the left input and ADC powered
    /// with the microphone's bias; the samples come in on the I2S link's
    /// left channel at the codec's rate. Stopping mutes the input, turns
    /// the level control and gate off and powers the three down. Playback
    /// carries on throughout.
    pub fn listen(&mut self, mic: Option<Mic>) -> Result<(), I2cError> {
        match mic {
            Some(m) => {
                for (r, v) in [
                    (reg::ADCIN, 0),
                    (reg::LADCIN, m.ladcin()),
                    (reg::LINVOL, LINVOL_0DB),
                    (reg::LADC, LADC_0DB),
                    (reg::ALC2, ALC2_ZC),
                    (reg::NGATE, NGATE_HOLD),
                    (reg::ALC1, ALC_LISTEN),
                ] {
                    self.set(r, v)?;
                }
                self.mic = Some(m);
                self.set(reg::PWR1, self.pwr1())
            }
            None => {
                self.mic = None;
                for (r, v) in [
                    (reg::ALC1, 0),
                    (reg::NGATE, 0),
                    (reg::LINVOL, LINVOL_MUTE),
                    (reg::PWR1, self.pwr1()),
                ] {
                    self.set(r, v)?;
                }
                Ok(())
            }
        }
    }

    /// [`Self::listen`] with nothing moving the gain, at one of the chip's
    /// four boosts (0 none, 1 +13 dB, 2 +20, 3 +29): what a boost itself does
    /// to a sound and to the hiss, which the level control would hide
    /// (`rp-tone`'s test of `sound.mic-boost`).
    pub fn listen_flat(&mut self, mic: Mic, boost: u8) -> Result<(), I2cError> {
        self.listen(Some(mic))?;
        for (r, v) in [
            (reg::ALC1, 0),
            (reg::NGATE, 0),
            (reg::LINVOL, LINVOL_0DB),
            (
                reg::LADCIN,
                mic.ladcin() & !0x030 | u16::from(boost & 3) << 4,
            ),
        ] {
            self.set(r, v)?;
        }
        Ok(())
    }

    /// The microphone listened to.
    #[must_use]
    pub fn mic(&self) -> Option<Mic> {
        self.mic
    }

    /// The address the codec answered on.
    #[must_use]
    pub fn address(&self) -> u8 {
        self.addr
    }

    /// The output level (0-100).
    #[must_use]
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Sets the outputs to `level` (0-100): 0 mutes, 100 is 0 dB, in 1 dB
    /// steps between, which is even to the ear. The speaker pair stays
    /// muted while headphones are the output.
    pub fn set_level(&mut self, level: u32) -> Result<(), I2cError> {
        let level = level.min(100);
        let code = match volume_code(level) {
            0 => 0,
            c => {
                let half = if self.halved { HALF_DB } else { 0 };
                let taken = match self.output {
                    Output::Headphones => u16::from(self.taken),
                    Output::Speaker => 0,
                };
                (c + half + taken).min(VOL_0DB)
            }
        };
        let speaker = if self.output == Output::Headphones {
            0
        } else {
            code
        };
        for (left, right, c) in [
            (reg::LOUT1, reg::ROUT1, code),
            (reg::LOUT2, reg::ROUT2, speaker),
        ] {
            self.set(left, VOL_ZC | c)?;
            self.set(right, VOL_ZC | VOL_UPDATE | c)?;
        }
        self.level = level;
        Ok(())
    }

    /// The samples that come from now on are `db` quieter than they are
    /// meant to be heard ([`Sound::past_room`]): given back in the
    /// headphones' volume, never past 0 dB, where a full-scale note is all
    /// the amplifier can do.
    pub fn set_taken(&mut self, db: u8) -> Result<(), I2cError> {
        if self.taken == db {
            return Ok(());
        }
        self.taken = db;
        self.set_level(self.level)
    }

    /// Routes sound to `output` (headphones plugged in or not), at the
    /// current level.
    pub fn route(&mut self, output: Output) -> Result<(), I2cError> {
        self.output = output;
        // first, so the speaker never gets the headphones' boost
        if self.sound != Sound::default() {
            self.set_sound(self.sound)?;
        }
        self.set_level(self.level)
    }

    /// The DACs muted or not, the rest as it is.
    pub fn mute(&mut self, on: bool) -> Result<(), I2cError> {
        self.muted = on;
        self.dac()
    }

    /// Register 5 is one write for two things that change apart: the mute
    /// and the room for a boost. Always both, from what is kept.
    fn dac(&mut self) -> Result<(), I2cError> {
        let bit = |on: bool, b: u16| if on { b } else { 0 };
        self.set(
            reg::DAC_CTRL,
            bit(self.muted, DAC_MUTE) | bit(self.halved, DAC_HALF),
        )
    }

    /// The chip's bass, treble and 3D sound; they stay for the outputs
    /// routed to after. No step on the way is louder than both ends.
    pub fn set_sound(&mut self, s: Sound) -> Result<(), I2cError> {
        self.sound = s;
        let now = s.on(self.output);
        if now.raises() && !self.halved {
            self.halved = true;
            self.dac()?;
            self.set_level(self.level)?;
        }
        for (r, v) in now.registers() {
            self.set(r, v)?;
        }
        if !now.raises() && self.halved {
            self.halved = false;
            self.set_level(self.level)?;
            self.dac()?;
        }
        Ok(())
    }

    /// Where sound goes now.
    #[must_use]
    pub fn output(&self) -> Output {
        self.output
    }

    /// The sample rate it was set up for.
    #[must_use]
    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Powers the codec's insides down before its supply goes off: the DAC
    /// soft-muted, both output pairs to mute, then outputs and DACs off,
    /// then VMID and VREF off (the datasheet's order: outputs before the
    /// reference, so the outputs don't follow VMID down). Gives the bus
    /// back, with the first failed write's error if one failed (every step
    /// is still tried).
    pub fn power_down(mut self) -> (Result<(), I2cError>, I) {
        let mut first = Ok(());
        let mut step = |r: Result<(), I2cError>| {
            if first.is_ok() {
                first = r;
            }
        };
        // still halved if it was: the volume is up to make good for it
        step(self.mute(true));
        step(self.set_level(0));
        step(self.set(reg::PWR2, 0));
        step(self.set(reg::PWR1, 0));
        (first, self.i2c)
    }

    /// Quiet with its reference kept charged (R1151): muted, the outputs and
    /// DACs off, VMID held by the 500k divider. Dell cuts the codec's supply
    /// after each sound and pays 75 ms of charging at the next; from here
    /// [`Self::resume`] has nothing to charge. Its current is not measured
    /// on the X51v, so only `rp-tone`'s wake test uses it.
    pub fn standby(&mut self) -> Result<(), I2cError> {
        self.mute(true)?;
        self.set_level(0)?;
        self.set(reg::PWR2, 0)?;
        self.set(reg::PWR1, PWR1_STANDBY)
    }

    /// Back from [`Self::standby`], muted: the route and level are the
    /// caller's, once the amplifier is ready.
    pub fn resume(&mut self) -> Result<(), I2cError> {
        self.set(reg::PWR1, self.pwr1())?;
        self.set(reg::PWR2, PWR2_PLAYBACK)?;
        self.mute(false)
    }

    /// Gives the bus back.
    pub fn into_inner(self) -> I {
        self.i2c
    }

    /// The bus, between writes (for a board line kept in it, such as the
    /// gate's GPIO block).
    pub fn bus_mut(&mut self) -> &mut I {
        &mut self.i2c
    }

    fn set(&mut self, r: u8, v: u16) -> Result<(), I2cError> {
        self.i2c.write(self.addr, &word(r, v))
    }
}

/// A register write's two bytes: the 7-bit register and the 9-bit value's
/// top bit, then its low 8 bits.
fn word(r: u8, v: u16) -> [u8; 2] {
    [(r << 1) | (v >> 8) as u8 & 1, v as u8]
}

/// A level's attenuation in dB (0-100): the audio taper, amplitude `(level /
/// 100)^2`, so `40 log10(level / 100)` dB, rounded, at most the codec's 73 dB
/// (computed offline: `round(-40 * log10(l / 100))`). Iterate, don't imitate:
/// Windows Mobile's `waveOut` volume is linear in amplitude (most of its travel
/// loud), and this driver's first curve was linear in dB (level 60 was -29 dB:
/// Half-Life, 2026-11-16); the square taper is what modern mixers' faders follow:
/// 60 is -9 dB, 30 is -21 dB, each step about as loud as the last.
const TAPER_DB: [u8; 101] = [
    73, 73, 68, 61, 56, 52, 49, 46, 44, 42, 40, 38, 37, 35, 34, 33, 32, 31, 30, 29, 28, 27, 26, 26,
    25, 24, 23, 23, 22, 22, 21, 20, 20, 19, 19, 18, 18, 17, 17, 16, 16, 15, 15, 15, 14, 14, 13, 13,
    13, 12, 12, 12, 11, 11, 11, 10, 10, 10, 9, 9, 9, 9, 8, 8, 8, 7, 7, 7, 7, 6, 6, 6, 6, 5, 5, 5,
    5, 5, 4, 4, 4, 4, 3, 3, 3, 3, 3, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 0, 0, 0,
];

/// Each dB of [`TAPER_DB`] as a sample gain, of 32767 (`32767 * 10^(-dB/20)`,
/// made offline so the device does no logarithm).
const GAIN_Q15: [u16; 74] = [
    32767, 29204, 26028, 23197, 20675, 18426, 16422, 14636, 13045, 11626, 10362, 9235, 8231, 7336,
    6538, 5827, 5193, 4628, 4125, 3677, 3277, 2920, 2603, 2320, 2067, 1843, 1642, 1464, 1304, 1163,
    1036, 923, 823, 734, 654, 583, 519, 463, 413, 368, 328, 292, 260, 232, 207, 184, 164, 146, 130,
    116, 104, 92, 82, 73, 65, 58, 52, 46, 41, 37, 33, 29, 26, 23, 21, 18, 16, 15, 13, 12, 10, 9, 8,
    7,
];

/// The gain a sample takes for `level` (0-100) on the codec's own taper, of
/// 32767 (0 muted): a stream the codec doesn't carry (a Bluetooth
/// headset's) as loud at a level as the speaker is (R764).
#[must_use]
pub fn level_gain_q15(level: u32) -> u16 {
    if level == 0 {
        0
    } else {
        GAIN_Q15[usize::from(TAPER_DB[level.min(100) as usize]).min(73)]
    }
}

/// The output volume code for `level` (0-100, already clamped).
fn volume_code(level: u32) -> u16 {
    if level == 0 {
        0 // below VOL_MIN: muted
    } else {
        (VOL_0DB - u16::from(TAPER_DB[level.min(100) as usize])).max(VOL_MIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus with a codec at `addr` that records its register writes.
    struct Bus {
        addr: u8,
        regs: Vec<(u8, u16)>,
        checks: Vec<u8>,
    }

    impl I2cBus for Bus {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
            if addr != self.addr {
                return Err(I2cError::NoDevice);
            }
            match data {
                [] => self.checks.push(addr),
                [a, b] => self
                    .regs
                    .push((a >> 1, u16::from(a & 1) << 8 | u16::from(*b))),
                _ => panic!("WM8750 writes are two bytes"),
            }
            Ok(())
        }
    }

    fn bus(addr: u8) -> Bus {
        Bus {
            addr,
            regs: Vec::new(),
            checks: Vec::new(),
        }
    }

    /// The X51v's case (docs/hw/audio.md): the codec answers only while
    /// the gate is open, and the gate is closed after every write, a
    /// refused one included.
    #[test]
    fn a_gated_codec_is_found_and_the_gate_never_stays_open() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Behind {
            inner: Bus,
            open: Rc<Cell<bool>>,
        }
        impl I2cBus for Behind {
            fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
                if !self.open.get() {
                    return Err(I2cError::NoDevice);
                }
                self.inner.write(addr, data)
            }
        }
        struct Pin {
            open: Rc<Cell<bool>>,
            opens: u32,
        }
        impl Gate for Pin {
            fn set(&mut self, open: bool) {
                self.opens += u32::from(open);
                self.open.set(open);
            }
        }
        let open = Rc::new(Cell::new(false));
        // Ungated, the codec looks absent: the first device run's result.
        let mut ungated = Behind {
            inner: bus(0x1A),
            open: open.clone(),
        };
        assert_eq!(ungated.write(0x1A, &[]), Err(I2cError::NoDevice));
        let gated = Gated {
            bus: Behind {
                inner: bus(0x1A),
                open: open.clone(),
            },
            gate: Pin {
                open: open.clone(),
                opens: 0,
            },
        };
        let mut codec = Wm8750::init(gated, 60, &mut |_| {}).ok().unwrap();
        assert_eq!(codec.address(), 0x1A);
        assert!(!open.get(), "gate left open after set-up");
        assert!(codec.route(Output::Headphones).is_ok());
        assert!(!open.get(), "gate left open after a route change");
        let g = codec.into_inner();
        assert!(g.gate.opens as usize >= g.bus.inner.regs.len());
        // A write to nobody fails and still closes the gate.
        let mut g = g;
        assert_eq!(g.write(0x55, &[0, 0]), Err(I2cError::NoDevice));
        assert!(!open.get());
    }

    #[test]
    fn finds_the_codec_on_either_address_and_sets_up_playback() {
        for addr in ADDRESSES {
            let codec = Wm8750::init(bus(addr), 100, &mut |_| {}).ok().unwrap();
            assert_eq!(codec.address(), addr);
            let regs = codec.into_inner().regs;
            assert_eq!(regs[0], (reg::RESET, 0), "reset first");
            assert!(regs.contains(&(reg::IFACE, 0x002)));
            assert!(regs.contains(&(reg::PWR2, 0x1F8)));
            assert!(regs.contains(&(reg::LMIX1, 0x150)) && regs.contains(&(reg::RMIX2, 0x150)));
            // 100% is 0 dB on both pairs, the right channel latching both.
            assert!(regs.contains(&(reg::ROUT1, VOL_UPDATE | VOL_ZC | VOL_0DB)));
            assert!(regs.contains(&(reg::LOUT2, VOL_ZC | VOL_0DB)));
        }
    }

    #[test]
    fn standby_keeps_the_reference_and_resume_needs_no_set_up() {
        let mut codec = Wm8750::init(bus(0x1A), 60, &mut |_| {}).ok().unwrap();
        let from = codec.bus_mut().regs.len();
        codec.standby().unwrap();
        let down = codec.bus_mut().regs[from..].to_vec();
        // muted before the outputs go off, the reference last and never off
        assert_eq!(down[0], (reg::DAC_CTRL, DAC_MUTE));
        assert_eq!(
            down[down.len() - 2..],
            [(reg::PWR2, 0), (reg::PWR1, PWR1_STANDBY)]
        );
        let from = codec.bus_mut().regs.len();
        codec.resume().unwrap();
        assert_eq!(
            codec.bus_mut().regs[from..],
            [
                (reg::PWR1, PWR1_PLAYBACK),
                (reg::PWR2, PWR2_PLAYBACK),
                (reg::DAC_CTRL, 0)
            ]
        );
        assert_eq!(codec.level(), 0, "muted until the caller sets it");
    }

    #[test]
    fn no_codec_gives_the_bus_back() {
        let r = Wm8750::init(bus(0x50), 50, &mut |_| {});
        let Err((e, b)) = r else {
            panic!("found a codec that isn't there")
        };
        assert_eq!(e, I2cError::NoDevice);
        assert!(b.regs.is_empty(), "nothing written to the bus");
    }

    /// Every register as it stands after `regs`.
    fn stands(regs: &[(u8, u16)], r: u8) -> u16 {
        regs.iter().rev().find(|w| w.0 == r).map_or(0, |w| w.1)
    }

    #[test]
    fn the_chips_tone_and_3d_as_dells_table_and_only_when_asked() {
        let mut c = Wm8750::init(bus(0x1A), 60, &mut |_| {}).ok().unwrap();
        c.route(Output::Headphones).unwrap();
        for r in [reg::BASS, reg::TREBLE, reg::WIDE] {
            assert!(c.i2c.regs.iter().all(|w| w.0 != r), "left at the reset's");
        }
        let all = Sound {
            bass: 6,
            bass_high: true,
            treble: -4,
            treble_low: true,
            wide: 8,
        };
        c.set_sound(all).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::BASS), 0x41);
        assert_eq!(stands(&c.i2c.regs, reg::TREBLE), 0x4B);
        assert_eq!(stands(&c.i2c.regs, reg::WIDE), 0x9F);
        // the speaker: none of it
        c.route(Output::Speaker).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::BASS) & 15, 15);
        assert_eq!(stands(&c.i2c.regs, reg::TREBLE) & 15, 15);
        assert_eq!(stands(&c.i2c.regs, reg::WIDE), 0x080);
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), 0, "nothing raised");
        // and all of it again on headphones
        c.route(Output::Headphones).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::BASS), 0x41);
        c.set_sound(Sound::default()).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::BASS), 0x0F);
        assert_eq!(stands(&c.i2c.regs, reg::TREBLE), 0x0F);
        assert_eq!(stands(&c.i2c.regs, reg::WIDE), 0x080);
    }

    #[test]
    fn room_for_a_boost_is_never_louder_on_the_way() {
        let gain = |regs: &[(u8, u16)]| {
            let half = stands(regs, reg::DAC_CTRL) & DAC_HALF != 0;
            i32::from(stands(regs, reg::LOUT1) & 0x7F) - if half { 6 } else { 0 }
        };
        for level in [0, 1, 40, 90, 100] {
            let mut c = Wm8750::init(bus(0x1A), level, &mut |_| {}).ok().unwrap();
            c.route(Output::Headphones).unwrap();
            let was = gain(&c.i2c.regs);
            let from = c.i2c.regs.len();
            let up = Sound {
                bass: 3,
                ..Sound::default()
            };
            c.set_sound(up).unwrap();
            let with = gain(&c.i2c.regs);
            c.set_sound(Sound::default()).unwrap();
            for n in from..=c.i2c.regs.len() {
                assert!(gain(&c.i2c.regs[..n]) <= was, "level {level}");
            }
            assert_eq!(gain(&c.i2c.regs), was, "back as it was");
            assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), 0);
            if (1..=90).contains(&level) {
                let top = volume_code(level) + HALF_DB <= VOL_0DB;
                assert_eq!(with == was, top, "level {level}");
            }
        }
    }

    /// The amplifier's half of "no note clips": what is taken off comes
    /// back whole while there is room, and no volume passes 0 dB; the
    /// speaker never gets any of it.
    #[test]
    fn what_was_taken_is_given_back_as_far_as_0_db() {
        let mine = Sound {
            bass: 6,
            wide: 8,
            ..Sound::default()
        };
        let Ok(mut c) = Wm8750::init(bus(0x1A), 40, &mut |_| {}) else {
            panic!("no codec");
        };
        c.route(Output::Headphones).unwrap();
        c.set_sound(mine).unwrap();
        for db in 0..=mine.past_room() {
            c.set_taken(db).unwrap();
            for level in 0..=100 {
                c.set_level(level).unwrap();
                let out = stands(&c.i2c.regs, reg::LOUT1) & 0x7F;
                let want = match volume_code(level) {
                    0 => 0,
                    v => (v + HALF_DB + u16::from(db)).min(VOL_0DB),
                };
                assert_eq!(out, want, "level {level}, {db} dB");
            }
        }
        c.route(Output::Speaker).unwrap();
        c.set_level(50).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::LOUT2) & 0x7F, volume_code(50));
    }

    /// The room a headphone boost needs is in the mute's own register: a
    /// sleep and a wake keep it, or the first song after one would clip.
    #[test]
    fn a_wake_keeps_the_room_for_a_boost() {
        let mut c = Wm8750::init(bus(0x1A), 60, &mut |_| {}).ok().unwrap();
        c.route(Output::Headphones).unwrap();
        c.set_sound(Sound {
            bass: 6,
            ..Sound::default()
        })
        .unwrap();
        c.standby().unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), DAC_MUTE | DAC_HALF);
        c.resume().unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), DAC_HALF);
    }

    #[test]
    fn sound_changed_while_muted_stays_muted() {
        let mut c = Wm8750::init(bus(0x1A), 60, &mut |_| {}).ok().unwrap();
        c.route(Output::Headphones).unwrap();
        c.mute(true).unwrap();
        let from = c.i2c.regs.len();
        let up = Sound {
            bass: 6,
            ..Sound::default()
        };
        c.set_sound(up).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), DAC_MUTE | DAC_HALF);
        c.route(Output::Speaker).unwrap();
        c.route(Output::Headphones).unwrap();
        c.set_sound(Sound::default()).unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), DAC_MUTE);
        c.set_sound(up).unwrap();
        let dac = |w: &&(u8, u16)| w.0 == reg::DAC_CTRL;
        assert!(
            c.i2c.regs[from..]
                .iter()
                .filter(dac)
                .all(|w| w.1 & DAC_MUTE != 0),
            "never open on the way"
        );
        c.mute(false).unwrap();
        assert_eq!(
            stands(&c.i2c.regs, reg::DAC_CTRL),
            DAC_HALF,
            "its room kept"
        );
    }

    #[test]
    fn the_speaker_never_gets_the_headphones_boost() {
        let mut c = Wm8750::init(bus(0x1A), 60, &mut |_| {}).ok().unwrap();
        c.route(Output::Headphones).unwrap();
        c.set_sound(Sound {
            bass: 6,
            treble: 6,
            wide: 8,
            ..Sound::default()
        })
        .unwrap();
        let from = c.i2c.regs.len();
        c.route(Output::Speaker).unwrap();
        for n in from..=c.i2c.regs.len() {
            let r = &c.i2c.regs[..n];
            if stands(r, reg::LOUT2) & 0x7F > 0 {
                assert_eq!(stands(r, reg::BASS) & 15, 15);
                assert_eq!(stands(r, reg::TREBLE) & 15, 15);
                assert_eq!(stands(r, reg::WIDE), 0x080);
            }
        }
    }

    #[test]
    fn a_cut_takes_no_room() {
        let mut c = Wm8750::init(bus(0x1A), 100, &mut |_| {}).ok().unwrap();
        c.route(Output::Headphones).unwrap();
        c.set_sound(Sound {
            bass: -2,
            treble: -1,
            ..Sound::default()
        })
        .unwrap();
        assert_eq!(stands(&c.i2c.regs, reg::DAC_CTRL), 0);
        assert_eq!(stands(&c.i2c.regs, reg::BASS), 9);
    }

    #[test]
    fn headphones_mute_the_speaker_and_unplugging_brings_it_back() {
        let mut codec = Wm8750::init(bus(0x1A), 100, &mut |_| {}).ok().unwrap();
        codec.route(Output::Headphones).unwrap();
        let last =
            |regs: &[(u8, u16)], r: u8| regs.iter().rev().find(|w| w.0 == r).unwrap().1 & 0x7F;
        assert_eq!(last(&codec.i2c.regs, reg::LOUT2), 0);
        assert_eq!(last(&codec.i2c.regs, reg::ROUT2), 0);
        assert_eq!(last(&codec.i2c.regs, reg::LOUT1), VOL_0DB);
        codec.route(Output::Speaker).unwrap();
        assert_eq!(last(&codec.i2c.regs, reg::ROUT2), VOL_0DB);
        assert_eq!(codec.output(), Output::Speaker);
    }

    #[test]
    fn vmid_charges_fast_then_the_set_up_moves_it_to_playback() {
        use std::cell::Cell;
        let written = Cell::new(0usize);
        let mut waited_after = None;
        let mut b = bus(0x1A);
        // Count writes through a wrapper so the wait's position is known.
        struct Counting<'a>(Bus, &'a Cell<usize>);
        impl I2cBus for Counting<'_> {
            fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
                self.1.set(self.1.get() + 1);
                self.0.write(addr, data)
            }
        }
        b.regs.clear();
        let c = Wm8750::init(Counting(b, &written), 50, &mut |us| {
            assert_eq!(us, VMID_CHARGE_US);
            waited_after = Some(written.get());
        })
        .ok()
        .unwrap();
        let regs = c.into_inner().0.regs;
        // Right after the reset: the 5k fast-start divider.
        assert_eq!(regs[1], (reg::PWR1, PWR1_FAST_START));
        // The wait, then the playback divider as the last write.
        assert_eq!(waited_after, Some(regs.len() - 1));
        assert_eq!(regs.last(), Some(&(reg::PWR1, PWR1_PLAYBACK)));
    }

    #[test]
    fn the_rate_goes_to_register_8() {
        let regs = |rate| {
            Wm8750::init_at(bus(0x1A), 50, rate, &mut |_| {})
                .ok()
                .unwrap()
                .into_inner()
                .regs
        };
        assert!(regs(SampleRate::Khz48).contains(&(reg::SRATE, 0x000)));
        // SR = 10000: 44.1 kHz at 256 fs.
        assert!(regs(SampleRate::Khz44_1).contains(&(reg::SRATE, 0x020)));
        let c = Wm8750::init_at(bus(0x1A), 50, SampleRate::Khz44_1, &mut |_| {})
            .ok()
            .unwrap();
        assert_eq!(c.rate(), SampleRate::Khz44_1);
        assert_eq!(
            Wm8750::init(bus(0x1A), 50, &mut |_| {})
                .ok()
                .unwrap()
                .rate(),
            SampleRate::Khz48
        );
    }

    #[test]
    fn power_down_mutes_then_outputs_then_the_reference() {
        let c = Wm8750::init(bus(0x1A), 80, &mut |_| {}).ok().unwrap();
        let before = c.i2c.regs.len();
        let (r, b) = c.power_down();
        assert_eq!(r, Ok(()));
        let w = &b.regs[before..];
        assert_eq!(w[0], (reg::DAC_CTRL, DAC_MUTE));
        // Both pairs muted, the right channels latching.
        assert!(w[1..5].iter().all(|&(_, v)| v & 0x7F == 0));
        assert_eq!(w[5], (reg::PWR2, 0));
        assert_eq!(w[6], (reg::PWR1, 0));
        assert_eq!(w.len(), 7);
    }

    #[test]
    fn power_down_tries_every_step_and_reports_the_first_failure() {
        struct Flaky {
            inner: Bus,
            fail_at: usize,
            n: usize,
        }
        impl I2cBus for Flaky {
            fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
                self.n += 1;
                if self.n == self.fail_at {
                    return Err(I2cError::Nak);
                }
                self.inner.write(addr, data)
            }
        }
        let c = Wm8750::init(
            Flaky {
                inner: bus(0x1A),
                fail_at: usize::MAX,
                n: 0,
            },
            80,
            &mut |_| {},
        )
        .ok()
        .unwrap();
        let mut c = c;
        c.i2c.fail_at = c.i2c.n + 1; // the mute fails
        let (r, b) = c.power_down();
        assert_eq!(r, Err(I2cError::Nak));
        // The reference still went off after the failed first step.
        assert_eq!(b.inner.regs.last(), Some(&(reg::PWR1, 0)));
    }

    #[test]
    fn levels_are_db_steps_with_zero_muted() {
        assert_eq!(volume_code(0), 0);
        assert_eq!(volume_code(100), VOL_0DB);
        assert_eq!(volume_code(1), VOL_MIN);
        // The audio taper: 60 at -9 dB, 50 at -12, 30 at -21 (40 log10).
        assert_eq!(volume_code(60), VOL_0DB - 9);
        assert_eq!(volume_code(50), VOL_0DB - 12);
        assert_eq!(volume_code(30), VOL_0DB - 21);
        // emu-audio-s2 runs its image at 19 for the old curve's -29 dB
        // (xtask's S2_LEVEL): a taper change that moves it must move both.
        assert_eq!(volume_code(19), VOL_0DB - 29);
        let mut last = 0;
        for l in 1..=100 {
            let c = volume_code(l);
            assert!(c >= last && (VOL_MIN..=VOL_0DB).contains(&c));
            last = c;
        }
        let mut codec = Wm8750::init(bus(0x1A), 30, &mut |_| {}).ok().unwrap();
        codec.set_level(250).unwrap();
        assert_eq!(codec.level(), 100);
    }

    #[test]
    fn the_microphone_is_listened_to_and_let_go_with_playback_kept() {
        let mut c = Wm8750::init(bus(0x1A), 50, &mut |_| {}).ok().unwrap();
        c.bus_mut().regs.clear();
        c.listen(Some(Mic::Builtin)).unwrap();
        let r = &c.bus_mut().regs;
        assert!(r.contains(&(0x20, 0x030)), "LINPUT1, +29 dB");
        assert!(
            r.contains(&(0x11, 0x17B)),
            "the level control on the left, -12 dBFS"
        );
        assert!(
            r.contains(&(0x14, 0x041)),
            "the noise gate holding the gain"
        );
        // power last, the playback's bits kept
        assert_eq!(*r.last().unwrap(), (0x19, 0x0C0 | 0x02A));
        assert_eq!(c.mic(), Some(Mic::Builtin));
        // the headset's microphone: LINPUT2
        c.listen(Some(Mic::Headset)).unwrap();
        assert!(c.bus_mut().regs.contains(&(0x20, 0x070)));
        // flat, for a test: one boost, neither level control nor gate
        c.bus_mut().regs.clear();
        c.listen_flat(Mic::Headset, 2).unwrap();
        let r = &c.bus_mut().regs;
        assert_eq!(*r.last().unwrap(), (0x20, 0x060), "LINPUT2, +20 dB");
        assert_eq!(r.iter().rfind(|w| w.0 == 0x11), Some(&(0x11, 0)));
        assert_eq!(r.iter().rfind(|w| w.0 == 0x14), Some(&(0x14, 0)));
        // let go: the level control off, the input muted, the bits off
        c.bus_mut().regs.clear();
        c.listen(None).unwrap();
        let r = &c.bus_mut().regs;
        assert!(r.contains(&(0x11, 0)) && r.contains(&(0x00, 0x180)));
        assert_eq!(*r.last().unwrap(), (0x19, 0x0C0));
        // no output register touched: playback carries on
        assert!(
            !r.iter()
                .any(|&(a, _)| matches!(a, 0x02 | 0x03 | 0x28 | 0x29 | 0x1A))
        );
        assert_eq!(c.mic(), None);
    }
}
