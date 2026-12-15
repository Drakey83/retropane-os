//! A live AAC stream from PCM by Windows' own AAC encoder (Media
//! Foundation's encoder transform, every Windows since 7): PCM in as it is
//! captured, ADTS frames out one by one as the encoder makes them, for the
//! hub to send (docs/design/legacysync-hub.md, step H3).
//!
//! Rule 0: casting tools send PCM (1.4 Mbit/s for CD stereo) or carry an
//! encoder of their own (ffmpeg, libopus: a library and its licence beside
//! ours). Ours drives the encoder already in Windows through the same
//! hand-written COM as the screen recorder's `.mp4` (`capture::mp4`),
//! nothing installed or linked, and asks for ADTS so each frame carries its
//! own header: the X51v's `lib/aac` takes it as it comes, and a lost packet
//! loses one frame, never the stream's setup. The encoder's rates are 96,
//! 128, 160 and 192 kbit/s, AAC-LC only (what Windows' encoder offers):
//! 192 docked or at home, 96-128 on a hotspot, picked from the link.

#![allow(unsafe_code)]

use crate::capture::mp4::{
    Com, Guid, Hresult, MF_AUDIO_FORMAT_AAC, MF_AUDIO_FORMAT_PCM, MF_MEDIA_TYPE_AUDIO,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_VERSION, Mf, UNITS, load, ok,
};
use std::ffi::c_void;

// The SDK's own values (mfapi.h, wmcodecdsp.h, mftransform.h).
const CLSID_AAC_ENCODER: Guid = Guid(
    0x93af_0c51,
    0x2275,
    0x45d2,
    [0xa3, 0x5b, 0xf2, 0xba, 0x21, 0xca, 0xed, 0x00],
);
const IID_IMF_TRANSFORM: Guid = Guid(
    0xbf94_c121,
    0x5b05,
    0x4e6f,
    [0x80, 0x00, 0xba, 0x59, 0x89, 0x61, 0x41, 0x4d],
);
const MF_MT_AAC_PAYLOAD_TYPE: Guid = Guid(
    0xbfba_be79,
    0x7434,
    0x4d1c,
    [0x94, 0xf0, 0x72, 0xa3, 0xb9, 0xe1, 0x71, 0x88],
);
const NOTIFY_BEGIN_STREAMING: u32 = 0x1000_0000;
const NOTIFY_START_OF_STREAM: u32 = 0x1000_0003;
const COMMAND_DRAIN: u32 = 1;
/// `MF_E_TRANSFORM_NEED_MORE_INPUT`.
const NEED_MORE_INPUT: Hresult = 0xC00D_6D72_u32 as i32;

/// The bit rates Windows' encoder takes (kbit/s).
pub const RATES_KBPS: [u32; 4] = [96, 128, 160, 192];

/// `MFT_OUTPUT_DATA_BUFFER`.
#[repr(C)]
struct OutputBuffer {
    stream: u32,
    sample: *mut c_void,
    status: u32,
    events: *mut c_void,
}

/// One live encoder.
pub struct AacStream {
    mf: Mf,
    mft: Com,
    rate: u32,
    channels: u16,
    /// Samples a channel given so far (the next input's time).
    fed: u64,
    /// The bytes an output buffer needs.
    out_size: u32,
    /// Output not yet split into frames.
    pending: Vec<u8>,
}

impl AacStream {
    /// An encoder for `channels` (1 or 2) at `rate` (44,100 or 48,000) and
    /// `kbps` (one of [`RATES_KBPS`]).
    ///
    /// # Errors
    /// Media Foundation is missing or refused the settings.
    pub fn new(rate: u32, channels: u16, kbps: u32) -> Result<Self, String> {
        if !RATES_KBPS.contains(&kbps)
            || ![44_100, 48_000].contains(&rate)
            || !(1..=2).contains(&channels)
        {
            return Err(format!(
                "AAC: {rate} Hz, {channels} channels, {kbps} kbit/s isn't offered"
            ));
        }
        let mf = load()?;
        let mut p = std::ptr::null_mut();
        // SAFETY: the SDK's functions by their signatures (Mf's fields).
        unsafe {
            // already initialised on this thread in another mode is fine
            let _ = (mf.co_init)(std::ptr::null_mut(), 0);
            ok("MFStartup", (mf.startup)(MF_VERSION, 0))?;
            ok(
                "CoCreateInstance(AAC encoder)",
                (mf.co_create)(
                    &CLSID_AAC_ENCODER,
                    std::ptr::null_mut(),
                    1,
                    &IID_IMF_TRANSFORM,
                    &mut p,
                ),
            )?;
        }
        let mut me = Self {
            mf,
            mft: Com(p),
            rate,
            channels,
            fed: 0,
            out_size: 0,
            pending: Vec::new(),
        };
        me.set_types(kbps)?;
        // SAFETY: IMFTransform::ProcessMessage (23), GetOutputStreamInfo (7).
        unsafe {
            let msg = me
                .mft
                .method::<unsafe extern "system" fn(*mut c_void, u32, usize) -> Hresult>(23);
            ok("ProcessMessage", msg(me.mft.0, NOTIFY_BEGIN_STREAMING, 0))?;
            ok("ProcessMessage", msg(me.mft.0, NOTIFY_START_OF_STREAM, 0))?;
            let mut info = [0u32; 3];
            ok(
                "GetOutputStreamInfo",
                me.mft
                    .method::<unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> Hresult>(7)(
                    me.mft.0,
                    0,
                    info.as_mut_ptr(),
                ),
            )?;
            me.out_size = info[1].max(8192);
        }
        Ok(me)
    }

    fn audio_type(&self, aac: Option<u32>) -> Result<Com, String> {
        let mut t = std::ptr::null_mut();
        // SAFETY: MFCreateMediaType.
        ok("MFCreateMediaType", unsafe { (self.mf.media_type)(&mut t) })?;
        let t = Com(t);
        let ch = u32::from(self.channels);
        let r = (|| {
            t.set_guid(&MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_AUDIO)?;
            t.set_u32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, self.rate)?;
            t.set_u32(&MF_MT_AUDIO_NUM_CHANNELS, ch)?;
            t.set_u32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            match aac {
                Some(kbps) => {
                    t.set_guid(&MF_MT_SUBTYPE, &MF_AUDIO_FORMAT_AAC)?;
                    t.set_u32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, kbps * 1000 / 8)?;
                    // 1: ADTS, each frame with its own header
                    t.set_u32(&MF_MT_AAC_PAYLOAD_TYPE, 1)
                }
                None => {
                    t.set_guid(&MF_MT_SUBTYPE, &MF_AUDIO_FORMAT_PCM)?;
                    t.set_u32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * ch)?;
                    t.set_u32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, self.rate * 2 * ch)
                }
            }
        })();
        if let Err(e) = r {
            t.release();
            return Err(e);
        }
        Ok(t)
    }

    fn set_types(&self, kbps: u32) -> Result<(), String> {
        let set = |slot: usize, t: Com, what: &str| -> Result<(), String> {
            // SAFETY: IMFTransform::SetInputType (15) / SetOutputType (16).
            let r = ok(what, unsafe {
                self.mft.method::<unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> Hresult>(slot)(
                    self.mft.0, 0, t.0, 0,
                )
            });
            t.release();
            r
        };
        // the encoder takes its input type first (its documentation's order)
        set(15, self.audio_type(None)?, "SetInputType")?;
        set(16, self.audio_type(Some(kbps))?, "SetOutputType")
    }

    /// One sample of `bytes` at `time` for `length` (100 ns units).
    fn sample(&self, bytes: &[u8], time: u64, length: u64) -> Result<Com, String> {
        let (mut s, mut b) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: as `capture::mp4`'s write: IMFMediaBuffer Lock 3, Unlock 4,
        // SetCurrentLength 6; IMFSample SetSampleTime 36, SetSampleDuration
        // 38, AddBuffer 42.
        unsafe {
            ok(
                "MFCreateMemoryBuffer",
                (self.mf.buffer)(bytes.len().max(1) as u32, &mut b),
            )?;
            let b = Com(b);
            let r = (|| {
                let mut p: *mut u8 = std::ptr::null_mut();
                ok(
                    "Lock",
                    b.method::<unsafe extern "system" fn(
                        *mut c_void,
                        *mut *mut u8,
                        *mut u32,
                        *mut u32,
                    ) -> Hresult>(3)(
                        b.0, &mut p, std::ptr::null_mut(), std::ptr::null_mut()
                    ),
                )?;
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                ok(
                    "Unlock",
                    b.method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(4)(b.0),
                )?;
                ok(
                    "SetCurrentLength",
                    b.method::<unsafe extern "system" fn(*mut c_void, u32) -> Hresult>(6)(
                        b.0,
                        bytes.len() as u32,
                    ),
                )?;
                ok("MFCreateSample", (self.mf.sample)(&mut s))?;
                let s = Com(s);
                let r = (|| {
                    ok(
                        "AddBuffer",
                        s.method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult>(
                            42,
                        )(s.0, b.0),
                    )?;
                    ok(
                        "SetSampleTime",
                        s.method::<unsafe extern "system" fn(*mut c_void, i64) -> Hresult>(36)(
                            s.0,
                            time as i64,
                        ),
                    )?;
                    ok(
                        "SetSampleDuration",
                        s.method::<unsafe extern "system" fn(*mut c_void, i64) -> Hresult>(38)(
                            s.0,
                            length as i64,
                        ),
                    )
                })();
                if r.is_err() {
                    s.release();
                }
                r.map(|()| s)
            })();
            b.release();
            r
        }
    }

    /// Everything the encoder has ready, into `pending`.
    fn drain(&mut self) -> Result<(), String> {
        loop {
            let s = self.sample(&[], 0, 0)?;
            // the empty buffer replaced by one the size the encoder asks
            // SAFETY: IMFSample::RemoveAllBuffers (44), AddBuffer (42).
            unsafe {
                s.method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(44)(s.0);
                let mut b = std::ptr::null_mut();
                ok(
                    "MFCreateMemoryBuffer",
                    (self.mf.buffer)(self.out_size, &mut b),
                )?;
                let b = Com(b);
                let r = s
                    .method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult>(42)(
                    s.0, b.0,
                );
                b.release();
                ok("AddBuffer", r)?;
            }
            let mut out = OutputBuffer {
                stream: 0,
                sample: s.0,
                status: 0,
                events: std::ptr::null_mut(),
            };
            let mut status = 0u32;
            // SAFETY: IMFTransform::ProcessOutput (25).
            let hr = unsafe {
                self.mft.method::<unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    u32,
                    *mut OutputBuffer,
                    *mut u32,
                ) -> Hresult>(25)(self.mft.0, 0, 1, &mut out, &mut status)
            };
            Com(out.events).release();
            if hr == NEED_MORE_INPUT {
                s.release();
                return Ok(());
            }
            let r = ok("ProcessOutput", hr).and_then(|()| self.read(s));
            s.release();
            r?;
        }
    }

    /// An output sample's bytes appended to `pending`.
    fn read(&mut self, s: Com) -> Result<(), String> {
        let mut b = std::ptr::null_mut();
        // SAFETY: IMFSample::ConvertToContiguousBuffer (41), then the
        // buffer's Lock (3) and Unlock (4).
        unsafe {
            ok(
                "ConvertToContiguousBuffer",
                s.method::<unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult>(41)(
                    s.0, &mut b,
                ),
            )?;
            let b = Com(b);
            let (mut p, mut n): (*mut u8, u32) = (std::ptr::null_mut(), 0);
            let r = ok(
                "Lock",
                b.method::<unsafe extern "system" fn(
                    *mut c_void,
                    *mut *mut u8,
                    *mut u32,
                    *mut u32,
                ) -> Hresult>(3)(b.0, &mut p, std::ptr::null_mut(), &mut n),
            );
            if r.is_ok() {
                self.pending
                    .extend_from_slice(std::slice::from_raw_parts(p, n as usize));
                b.method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(4)(b.0);
            }
            b.release();
            r
        }
    }

    /// Whole ADTS frames out of `pending`, into `frames`.
    fn split(&mut self, frames: &mut Vec<Vec<u8>>) {
        let mut at = 0;
        while let Some(h) = self.pending.get(at..at + 7) {
            if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
                // not a header: on to the next sync (the encoder's own
                // output never needs this)
                at += 1;
                continue;
            }
            let len =
                (usize::from(h[3] & 3) << 11) | (usize::from(h[4]) << 3) | usize::from(h[5] >> 5);
            if len < 7 || at + len > self.pending.len() {
                break;
            }
            frames.push(self.pending[at..at + len].to_vec());
            at += len;
        }
        self.pending.drain(..at);
    }

    /// `pcm` (interleaved, the stream's channels) encoded: the ADTS frames
    /// it completed, in order, appended to `frames`.
    ///
    /// # Errors
    /// Media Foundation refused the sample.
    pub fn push(&mut self, pcm: &[i16], frames: &mut Vec<Vec<u8>>) -> Result<(), String> {
        let n = (pcm.len() / usize::from(self.channels)) as u64;
        if n == 0 {
            return Ok(());
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let r = u64::from(self.rate);
        let s = self.sample(&bytes, self.fed * UNITS / r, n * UNITS / r)?;
        // SAFETY: IMFTransform::ProcessInput (24).
        let hr = unsafe {
            self.mft
                .method::<unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> Hresult>(
                    24,
                )(self.mft.0, 0, s.0, 0)
        };
        s.release();
        ok("ProcessInput", hr)?;
        self.fed += n;
        self.drain()?;
        self.split(frames);
        Ok(())
    }

    /// The rest of the stream (the encoder's held samples) as frames.
    ///
    /// # Errors
    /// Media Foundation refused the drain.
    pub fn finish(&mut self, frames: &mut Vec<Vec<u8>>) -> Result<(), String> {
        // SAFETY: IMFTransform::ProcessMessage (23).
        ok("ProcessMessage(drain)", unsafe {
            self.mft
                .method::<unsafe extern "system" fn(*mut c_void, u32, usize) -> Hresult>(23)(
                self.mft.0,
                COMMAND_DRAIN,
                0,
            )
        })?;
        self.drain()?;
        self.split(frames);
        Ok(())
    }
}

impl Drop for AacStream {
    fn drop(&mut self) {
        self.mft.release();
        // SAFETY: MFShutdown, paired with new's MFStartup.
        unsafe { (self.mf.shutdown)() };
    }
}

#[cfg(test)]
mod tests;
