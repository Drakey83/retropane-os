//! The headset's voice link (SCO, P-S5): its set-up, its completion and
//! its packets, carried over HCI as 16-bit linear PCM at 8 kHz (the
//! radio codes CVSD on the air). No allocation and no I/O.
//!
//! Rule 0. Dell's path is analog: the BRF6150's PCM port to a voice codec
//! (the TLV320AIC1110 TI's script sets up over the radio's I2C), then the
//! WM8750, so a call never reaches software and nothing can clean it. Ours
//! carries voice as HCI packets (64 kbit/s, under 10% of the link at
//! 921,600 baud) into the audio service like any stream, where our own echo
//! cancelling, levels and mixing apply; and it asks for eSCO's
//! retransmitting packets first (Bluetooth 1.2's Setup Synchronous
//! Connection, which the BRF6150 speaks), falling back to plain SCO only
//! when the headset refuses, where Windows Mobile 5's stack asked for
//! plain SCO alone.

/// HCI commands.
pub mod op {
    /// HCI_Setup_Synchronous_Connection (Bluetooth 1.2).
    pub const SETUP: u16 = 0x0428;
    /// HCI_Add_SCO_Connection (Bluetooth 1.1, the fallback).
    pub const ADD_SCO: u16 = 0x0407;
    /// HCI_Accept_Synchronous_Connection_Request (Bluetooth 1.2: answers
    /// a SCO or an eSCO request alike).
    pub const ACCEPT: u16 = 0x0429;
    /// HCI_Write_Voice_Setting.
    pub const VOICE_SETTING: u16 = 0x0C26;
}

/// HCI events.
pub mod ev {
    /// Synchronous Connection Complete.
    pub const SYNC_COMPLETE: u8 = 0x2C;
}

/// The voice setting: 16-bit linear PCM, two's complement, CVSD on the
/// air (0x0060, the value TI's script writes).
pub const VOICE: u16 = 0x0060;
/// Samples a second.
pub const RATE: u32 = 8_000;
/// SCO packet types allowed (HV1-HV3), eSCO's (EV3-EV5): every one.
pub const PACKETS: u16 = 0x003F;

/// HCI_Setup_Synchronous_Connection's parameters for ACL link `acl`:
/// 8,000 bytes a second each way, any latency, the voice setting above,
/// retransmission as the link likes, every packet type.
#[must_use]
pub fn setup(acl: u16) -> [u8; 17] {
    let mut p = [0u8; 17];
    p[0..2].copy_from_slice(&acl.to_le_bytes());
    p[2..6].copy_from_slice(&RATE.to_le_bytes());
    p[6..10].copy_from_slice(&RATE.to_le_bytes());
    p[10..12].copy_from_slice(&0xFFFFu16.to_le_bytes());
    p[12..14].copy_from_slice(&VOICE.to_le_bytes());
    p[14] = 0xFF;
    p[15..17].copy_from_slice(&PACKETS.to_le_bytes());
    p
}

/// HCI_Accept_Synchronous_Connection_Request's parameters for a voice
/// link device `addr` asked for (a headset's button, HSP and HFP): the
/// same rate, voice setting and packet types as [`setup`].
#[must_use]
pub fn accept(addr: &crate::Addr) -> [u8; 21] {
    let mut p = [0u8; 21];
    p[0..6].copy_from_slice(addr);
    p[6..10].copy_from_slice(&RATE.to_le_bytes());
    p[10..14].copy_from_slice(&RATE.to_le_bytes());
    p[14..16].copy_from_slice(&0xFFFFu16.to_le_bytes());
    p[16..18].copy_from_slice(&VOICE.to_le_bytes());
    p[18] = 0xFF;
    p[19..21].copy_from_slice(&PACKETS.to_le_bytes());
    p
}

/// HCI_Add_SCO_Connection's parameters (the fallback): HV1-HV3.
#[must_use]
pub fn add_sco(acl: u16) -> [u8; 4] {
    let mut p = [0u8; 4];
    p[0..2].copy_from_slice(&acl.to_le_bytes());
    p[2..4].copy_from_slice(&0x00E0u16.to_le_bytes());
    p
}

/// A voice link made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Link {
    /// Its handle (its packets carry it).
    pub handle: u16,
    /// eSCO (retransmitting) rather than SCO.
    pub esco: bool,
    /// The air coding (2 = CVSD).
    pub air: u8,
}

/// Synchronous Connection Complete's parameters: the link, or the status
/// that refused it. `None` if malformed.
#[must_use]
pub fn complete(p: &[u8]) -> Option<Result<Link, u8>> {
    if p.len() < 17 {
        return None;
    }
    if p[0] != 0 {
        return Some(Err(p[0]));
    }
    Some(Ok(Link {
        handle: u16::from_le_bytes([p[1], p[2]]) & 0x0FFF,
        esco: p[9] == 2,
        air: p[16],
    }))
}

/// One voice packet (without H4's type byte) for `handle` holding as many
/// of `samples` as fit in `out` and in a packet's 255 bytes; the bytes
/// written and the samples taken.
#[must_use]
pub fn packet(handle: u16, samples: &[i16], out: &mut [u8]) -> (usize, usize) {
    if out.len() < 3 {
        return (0, 0);
    }
    let n = samples.len().min((out.len() - 3) / 2).min(127);
    out[0..2].copy_from_slice(&(handle & 0x0FFF).to_le_bytes());
    out[2] = (n * 2) as u8;
    for (i, s) in samples[..n].iter().enumerate() {
        out[3 + 2 * i..5 + 2 * i].copy_from_slice(&s.to_le_bytes());
    }
    (3 + 2 * n, n)
}

/// A voice packet read (without H4's type byte): its handle and its
/// samples' bytes (16-bit little-endian), or `None` if malformed.
#[must_use]
pub fn read(p: &[u8]) -> Option<(u16, &[u8])> {
    let len = usize::from(*p.get(2)?);
    let data = p.get(3..3 + len)?;
    if len % 2 != 0 {
        return None;
    }
    Some((u16::from_le_bytes([p[0], p[1]]) & 0x0FFF, data))
}

/// A voice stream's level as it comes: samples counted, the peak and the
/// sum of squares (for the RMS), and silence told from sound.
#[derive(Clone, Copy, Default, Debug)]
pub struct Level {
    /// Samples read.
    pub samples: u32,
    /// The largest magnitude.
    pub peak: u16,
    sum: u64,
}

impl Level {
    /// Nothing heard yet.
    pub const ZERO: Self = Self {
        samples: 0,
        peak: 0,
        sum: 0,
    };

    /// A packet's samples' bytes added.
    pub fn add(&mut self, bytes: &[u8]) {
        for &c in bytes.as_chunks::<2>().0 {
            let s = i16::from_le_bytes(c);
            let m = s.unsigned_abs();
            self.peak = self.peak.max(m);
            self.sum += u64::from(m) * u64::from(m);
            self.samples += 1;
        }
    }

    /// The root mean square (0 when nothing came).
    #[must_use]
    pub fn rms(&self) -> u16 {
        if self.samples == 0 {
            return 0;
        }
        let mean = self.sum / u64::from(self.samples);
        // integer square root (no FPU on the X51v)
        let mut x = mean;
        let mut y = x.div_ceil(2);
        if x == 0 {
            return 0;
        }
        while y < x {
            x = y;
            y = (x + mean / x) / 2;
        }
        x as u16
    }
}

/// A sine tone, one sample at a time (no FPU): a 32-step quarter-wave
/// table read by a phase accumulator, its level `amp` (out of 32,767).
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    phase: u32,
    step: u32,
    amp: i32,
}

/// A quarter sine wave, 33 points, out of 32,767 (computed offline).
const QUARTER: [i32; 33] = [
    0, 1608, 3212, 4808, 6393, 7962, 9512, 11039, 12539, 14010, 15446, 16846, 18204, 19519, 20787,
    22005, 23170, 24279, 25329, 26319, 27245, 28105, 28898, 29621, 30273, 30852, 31356, 31785,
    32137, 32412, 32609, 32728, 32767,
];

impl Tone {
    /// `hz` at [`RATE`], level `amp`.
    #[must_use]
    pub fn new(hz: u32, amp: i16) -> Self {
        Self {
            phase: 0,
            step: ((u64::from(hz) << 32) / u64::from(RATE)) as u32,
            amp: i32::from(amp),
        }
    }

    /// The next sample.
    pub fn sample(&mut self) -> i16 {
        let p = self.phase;
        self.phase = p.wrapping_add(self.step);
        // 128 steps a turn: the quarter and its index
        let i = (p >> 25) as usize;
        let q = i & 31;
        let v = match i >> 5 {
            0 => QUARTER[q],
            1 => QUARTER[32 - q],
            2 => -QUARTER[q],
            _ => -QUARTER[32 - q],
        };
        (v * self.amp / 32_767) as i16
    }
}
