//! An old program's sound on the X51v: the codec, and RetroPane's own mixer
//! in the program's process (ADR-0032's, as Half-Life has it).
//!
//! Rule 0. Windows CE mixes in its sound driver's process, on a thread of
//! its own for each buffer. One thread of the program's mixes here, wakes
//! only as often as the sound asks for, and nothing crosses a process. The
//! codec is powered when a program first opens a sound, not before.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use rp_audio::mixer::{MAX_STREAMS, MIXER_BYTES, Mixer, StreamConfig, StreamId, min_ring_bytes};
use rp_audio::role::Role;
use rp_audio_x51v::{BoardCpld, Service, SharedGpio, found, put_back, service};
use rp_ce_load::sys::wave::Heard;
use rp_drv_cpld::Cpld;
use rp_drv_wm8750::Output;
use rp_hal_ce::Shared;
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{cpu, dma_map, rt};
use rp_hal_x51v::devices;

/// The codec's own level, as Half-Life has it: a program's loudness is its
/// to set. A build for runs nobody watches (`RP_KIT_QUIET`) plays at the
/// tests' level, 5% of full (the codec's taper: 22 is 4.8%).
const LEVEL: u32 = if option_env!("RP_KIT_QUIET").is_some() {
    22
} else {
    100
};
/// A stream holds this much past what the mixer reads ahead, ms.
const REFILL_MS: u32 = 40;
/// The headphone jack is looked at every so often, ms.
const JACK_MS: u32 = 250;
/// Asked again after this long while nothing plays, ms.
const QUIET_MS: u32 = 50;

/// The codec and what it hangs on.
struct Codec {
    audio: Service<'static>,
    board: Option<(u16, u16)>,
    looked: u32,
}

struct Sound {
    codec: Option<Codec>,
    /// (in the heap: moved from hand to hand it took 13 KB of the stack)
    mixer: Option<(Box<Mixer<'static>>, Dma)>,
    streams: [Option<StreamId>; MAX_STREAMS],
    /// Memory of streams that ended, for the next.
    spare: Vec<&'static mut [u8]>,
    /// How often each place was used, so an old number finds nothing.
    used: [u32; MAX_STREAMS],
}

static SOUND: Shared<Sound> = Shared::new(Sound {
    codec: None,
    mixer: None,
    streams: [None; MAX_STREAMS],
    spare: Vec::new(),
    used: [0; MAX_STREAMS],
});

/// A mixer in `mem`, on the stack once, here, and gone from it.
#[inline(never)]
fn mixer(mem: &'static mut [u8], speaker: bool) -> Box<Mixer<'static>> {
    Box::new(Mixer::new(mem, speaker))
}

/// The codec up and the mixer running, at the first sound.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn start(gpio: &'static SharedGpio) -> Option<(Codec, (Box<Mixer<'static>>, Dma))> {
    let cpld: Option<BoardCpld> = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0);
    let board = found(cpld.as_ref());
    let mut audio = service(gpio, cpld, rt::take_i2c()?, rt::take_i2s()?, LEVEL);
    let Ok(up) = audio.up() else {
        put_back(audio.board_mut().cpld.take(), board);
        return None;
    };
    let mut dma = rt::take_dma(dma_map::AUDIO)?;
    // (the mixer's sums by the media unit: the kernel gives a thread its
    // registers when it first uses them, `iwmmxt::enable_lazy`)
    rp_hal_simd::set_unit(true);
    // (two tries: the engine reads one stretch of memory that no megabyte's
    // edge cuts; a block that one cuts is followed by one that none does)
    let speaker = up.output == Output::Speaker;
    let line = cpu::LINE as usize;
    let mixer = [(); 2].into_iter().find_map(|()| {
        let mem = Box::leak(vec![0u8; MIXER_BYTES + line].into_boxed_slice());
        let skip = mem.as_ptr().align_offset(line);
        let mut m = mixer(mem.get_mut(skip..skip + MIXER_BYTES)?, speaker);
        m.start(&mut dma, rt::uptime_ms()).ok()?;
        Some(m)
    });
    let codec = Codec {
        audio,
        board,
        looked: rt::uptime_ms(),
    };
    Some((codec, (mixer?, dma)))
}

/// A stream; its number is its place and how often that was used.
pub fn open(rate: u32, channels: u32) -> Option<u32> {
    SOUND.with(|s| {
        if s.codec.is_none() {
            let (codec, mixer) = super::device::lines(start)?;
            s.codec = Some(codec);
            s.mixer = Some(mixer);
        }
        let (mixer, _) = s.mixer.as_mut()?;
        let at = s.streams.iter().position(Option::is_none)?;
        let mut how = StreamConfig::new(Role::Media, rate, channels as u8, rate * REFILL_MS / 1000);
        how.legacy = true;
        how.low_latency = true;
        let need = min_ring_bytes(&how).ok()?;
        let ring = match s.spare.iter().position(|r| r.len() >= need) {
            Some(k) => s.spare.swap_remove(k),
            None => Box::leak(vec![0u8; need].into_boxed_slice()),
        };
        let id = mixer.open(how, ring, rt::uptime_ms()).ok()?;
        s.streams[at] = Some(id);
        s.used[at] = s.used[at].wrapping_add(1) & 0xFFFF;
        Some(s.used[at] << 8 | at as u32)
    })
}

/// `f` with stream `v`, if it is still open.
fn with<R>(v: u32, f: impl FnOnce(&mut Mixer<'static>, &mut Dma, StreamId) -> R) -> Option<R> {
    SOUND.with(|s| {
        let at = (v & 0xFF) as usize;
        let id = (*s.streams.get(at)?).filter(|_| s.used[at] == v >> 8)?;
        let (mixer, dma) = s.mixer.as_mut()?;
        Some(f(mixer, dma, id))
    })
}

pub fn close(v: u32) {
    if let Some(ring) = with(v, |m, _, id| m.close(id)) {
        SOUND.with(|s| {
            s.streams[(v & 0xFF) as usize] = None;
            s.spare.extend(ring);
        });
    }
}

pub fn loud(v: u32, loud: u32) {
    with(v, |m, _, id| m.set_volume(id, loud));
}

pub fn hold(v: u32, still: bool) {
    with(v, |m, _, id| if still { m.pause(id) } else { m.resume(id) });
}

pub fn heard(v: u32) -> Heard {
    with(v, |m, _, id| m.status(id, rt::uptime_ms()))
        .flatten()
        .map_or_else(Heard::default, |s| Heard {
            room: u32::try_from(s.room).unwrap_or(u32::MAX),
            played: s.played,
        })
}

pub fn say(v: u32, samples: &[i16]) {
    // (never more than its room: the caller asked)
    with(v, |m, _, id| m.write(id, samples, rt::uptime_ms()));
}

/// The mixer woken; how many ms until it must be again.
pub fn mix() -> u32 {
    SOUND.with(|s| {
        let now = rt::uptime_ms();
        let Some((mixer, dma)) = &mut s.mixer else {
            return QUIET_MS;
        };
        if let Some(c) = &mut s.codec
            && now.wrapping_sub(c.looked) >= JACK_MS
        {
            c.looked = now;
            match super::device::lines(|_| c.audio.poll_jack()) {
                Some(Output::Speaker) => mixer.unplugged(),
                Some(_) => mixer.replugged(),
                None => {}
            }
        }
        mixer.tick(dma, now).next_ms.clamp(1, QUIET_MS)
    })
}

/// The program is over: silence, the codec down, the board as it was.
pub fn end() {
    SOUND.with(|s| {
        if let Some((mixer, dma)) = &mut s.mixer {
            mixer.stop(dma);
        }
        if let Some(mut c) = s.codec.take() {
            super::device::lines(|_| {
                let _ = c.audio.down();
                put_back(c.audio.board_mut().cpld.take(), c.board);
                Some(())
            });
        }
    });
}
