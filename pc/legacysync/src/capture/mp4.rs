//! An `.mp4` (H.264 video, AAC sound) made by Windows' own Media
//! Foundation (R557 (2)): the sink writer, its H.264 encoder (the GPU's
//! when the PC has one) and its AAC encoder, which every Windows since 7
//! carries. Nothing installed, nothing linked: the three DLLs are loaded
//! when a video is made, so a PC without Media Foundation (Windows' N
//! editions) is told so and can still make the `.avi`.
//!
//! Rule 0: the textbook tool is ffmpeg (a 100 MB program and its licence
//! beside ours); Motion-JPEG (our `.avi`) needs no encoder but is about
//! ten times the size. Ours hands the system's encoder the frames the
//! recording's own player made, every frame of the steady rate a sample:
//! a held screen is given again (the encoder makes it a skipped frame of
//! a few bytes), so the file is a constant 30 frames a second. One sample
//! of the held length was tried first (to 2026-12-17): a 446 s recording
//! was 1,394 samples, some 4 s long, with 24 keyframes, which Windows'
//! own players (Photos' Gallery, Media Player) showed as stills that jump
//! ("the videos ... are all broken", kit os-0041, R842).
//! The colour is converted here (BT.601, the default every player assumes
//! for a picture this size), so no converter of the system's is guessed.

#![allow(unsafe_code)]

use std::ffi::{c_char, c_void};

pub(crate) type Hresult = i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Guid(
    pub(crate) u32,
    pub(crate) u16,
    pub(crate) u16,
    pub(crate) [u8; 8],
);

pub(crate) const fn media(fourcc: u32) -> Guid {
    Guid(
        fourcc,
        0x0000,
        0x0010,
        [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    )
}

// The SDK's own values (mfapi.h, mfreadwrite.h of Windows Kits 10.0.26100).
pub(crate) const MF_MT_MAJOR_TYPE: Guid = Guid(
    0x48eb_a18e,
    0xf8c9,
    0x4687,
    [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f],
);
pub(crate) const MF_MT_SUBTYPE: Guid = Guid(
    0xf7e3_4c9a,
    0x42e8,
    0x4714,
    [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
);
/// The encoder's rate control (codecapi.h).
const CODECAPI_AVENC_COMMON_RATE_CONTROL_MODE: Guid = Guid(
    0x1c06_08e9,
    0x370c,
    0x4710,
    [0x8a, 0x58, 0xcb, 0x61, 0x81, 0xc4, 0x24, 0x23],
);
/// Its quality, 0-100, in the quality mode (codecapi.h).
const CODECAPI_AVENC_COMMON_QUALITY: Guid = Guid(
    0xfcbf_57a3,
    0x7ea5,
    0x4b0c,
    [0x96, 0x44, 0x69, 0xb4, 0x0c, 0x39, 0xc3, 0x91],
);
/// `eAVEncCommonRateControlMode_Quality`: bits where the picture changes.
const RATE_CONTROL_QUALITY: u32 = 3;
/// The quality asked: the menus' small text sharp (measured on the
/// owner's recordings, R842).
const QUALITY: u32 = 70;
pub(crate) const MF_MT_AVG_BITRATE: Guid = Guid(
    0x2033_2624,
    0xfb0d,
    0x4d9e,
    [0xbd, 0x0d, 0xcb, 0xf6, 0x78, 0x6c, 0x10, 0x2e],
);
pub(crate) const MF_MT_INTERLACE_MODE: Guid = Guid(
    0xe272_4bb8,
    0xe676,
    0x4806,
    [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xcd],
);
pub(crate) const MF_MT_FRAME_SIZE: Guid = Guid(
    0x1652_c33d,
    0xd6b2,
    0x4012,
    [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
);
pub(crate) const MF_MT_FRAME_RATE: Guid = Guid(
    0xc459_a2e8,
    0x3d2c,
    0x4e44,
    [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0],
);
pub(crate) const MF_MT_PIXEL_ASPECT_RATIO: Guid = Guid(
    0xc637_6a1e,
    0x8d0a,
    0x4027,
    [0xbe, 0x45, 0x6d, 0x9a, 0x0a, 0xd3, 0x9b, 0xb6],
);
pub(crate) const MF_MT_DEFAULT_STRIDE: Guid = Guid(
    0x644b_4e48,
    0x1e02,
    0x4516,
    [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6],
);
pub(crate) const MF_MT_MPEG2_PROFILE: Guid = Guid(
    0xad76_a80b,
    0x2d5c,
    0x4e0b,
    [0xb3, 0x75, 0x64, 0xe5, 0x20, 0x13, 0x70, 0x36],
);
pub(crate) const MF_MT_AUDIO_NUM_CHANNELS: Guid = Guid(
    0x37e4_8bf5,
    0x645e,
    0x4c5b,
    [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a],
);
pub(crate) const MF_MT_AUDIO_SAMPLES_PER_SECOND: Guid = Guid(
    0x5fae_eae7,
    0x0290,
    0x4c31,
    [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba],
);
pub(crate) const MF_MT_AUDIO_BITS_PER_SAMPLE: Guid = Guid(
    0xf2de_b57f,
    0x40fa,
    0x4764,
    [0xaa, 0x33, 0xed, 0x4f, 0x2d, 0x1f, 0xf6, 0x69],
);
pub(crate) const MF_MT_AUDIO_AVG_BYTES_PER_SECOND: Guid = Guid(
    0x1aab_75c8,
    0xcfef,
    0x451c,
    [0xab, 0x95, 0xac, 0x03, 0x4b, 0x8e, 0x17, 0x31],
);
pub(crate) const MF_MT_AUDIO_BLOCK_ALIGNMENT: Guid = Guid(
    0x322d_e230,
    0x9eeb,
    0x43bd,
    [0xab, 0x7a, 0xff, 0x41, 0x22, 0x51, 0x54, 0x1d],
);
pub(crate) const MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS: Guid = Guid(
    0xa634_a91c,
    0x822b,
    0x41b9,
    [0xa4, 0x94, 0x4d, 0xe4, 0x64, 0x36, 0x12, 0xb0],
);
pub(crate) const MF_SINK_WRITER_DISABLE_THROTTLING: Guid = Guid(
    0x08b8_45d8,
    0x2b74,
    0x4afe,
    [0x9d, 0x53, 0xbe, 0x16, 0xd2, 0xd5, 0xae, 0x4f],
);
pub(crate) const MF_MEDIA_TYPE_VIDEO: Guid = media(0x7364_6976);
pub(crate) const MF_MEDIA_TYPE_AUDIO: Guid = media(0x7364_7561);
pub(crate) const MF_VIDEO_FORMAT_H264: Guid = media(u32::from_le_bytes(*b"H264"));
pub(crate) const MF_VIDEO_FORMAT_NV12: Guid = media(u32::from_le_bytes(*b"NV12"));
pub(crate) const MF_AUDIO_FORMAT_PCM: Guid = media(0x0001);
pub(crate) const MF_AUDIO_FORMAT_AAC: Guid = media(0x1610);
/// `MF_VERSION` (MF_SDK_VERSION 2, MF_API_VERSION 0x70).
pub(crate) const MF_VERSION: u32 = 0x0002_0070;
const H264_HIGH: u32 = 100;
const PROGRESSIVE: u32 = 2;
/// The rates Windows' AAC encoder takes; others are resampled to 48 kHz.
const AAC_RATES: [u32; 2] = [44_100, 48_000];
/// 100 ns units a second (Media Foundation's clock).
pub(crate) const UNITS: u64 = 10_000_000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A COM object: its first word the table of its methods.
#[derive(Clone, Copy)]
pub(crate) struct Com(pub(crate) *mut c_void);

impl Com {
    pub(crate) fn get_u32(self, key: &Guid) -> Result<u32, String> {
        let mut v = 0;
        // SAFETY: IMFAttributes::GetUINT32 (7).
        ok("GetUINT32", unsafe {
            self.method::<unsafe extern "system" fn(*mut c_void, *const Guid, *mut u32) -> Hresult>(
                7,
            )(self.0, key, &mut v)
        })?;
        Ok(v)
    }

    pub(crate) fn get_u64(self, key: &Guid) -> Result<u64, String> {
        let mut v = 0;
        // SAFETY: IMFAttributes::GetUINT64 (8).
        ok("GetUINT64", unsafe {
            self.method::<unsafe extern "system" fn(*mut c_void, *const Guid, *mut u64) -> Hresult>(
                8,
            )(self.0, key, &mut v)
        })?;
        Ok(v)
    }

    /// Method `k` of the object's table, as the type `F`.
    ///
    /// # Safety
    /// `F` is that method's signature (the SDK's header order).
    pub(crate) unsafe fn method<F: Copy>(self, k: usize) -> F {
        // SAFETY: a live COM object's first word is its table, `k` within
        // it by the caller.
        unsafe {
            let table = *(self.0 as *const *const *const c_void);
            std::mem::transmute_copy::<*const c_void, F>(&*table.add(k))
        }
    }

    pub(crate) fn release(self) {
        if !self.0.is_null() {
            // SAFETY: IUnknown::Release, slot 2 of every table.
            unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
        }
    }

    pub(crate) fn set_guid(self, key: &Guid, v: &Guid) -> Result<(), String> {
        // SAFETY: IMFAttributes::SetGUID (24).
        ok("SetGUID", unsafe {
            self.method::<unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> Hresult>(24)(self.0, key, v)
        })
    }

    pub(crate) fn set_u32(self, key: &Guid, v: u32) -> Result<(), String> {
        // SAFETY: IMFAttributes::SetUINT32 (21).
        ok("SetUINT32", unsafe {
            self.method::<unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> Hresult>(21)(
                self.0, key, v,
            )
        })
    }

    pub(crate) fn set_u64(self, key: &Guid, v: u64) -> Result<(), String> {
        // SAFETY: IMFAttributes::SetUINT64 (22).
        ok("SetUINT64", unsafe {
            self.method::<unsafe extern "system" fn(*mut c_void, *const Guid, u64) -> Hresult>(22)(
                self.0, key, v,
            )
        })
    }
}

pub(crate) fn ok(what: &str, hr: Hresult) -> Result<(), String> {
    if hr < 0 {
        Err(format!(
            "Media Foundation: {what} failed (0x{:08X})",
            hr as u32
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The functions used, from the DLLs Windows carries.
pub(crate) struct Mf {
    pub(crate) startup: unsafe extern "system" fn(u32, u32) -> Hresult,
    pub(crate) shutdown: unsafe extern "system" fn() -> Hresult,
    pub(crate) media_type: unsafe extern "system" fn(*mut *mut c_void) -> Hresult,
    pub(crate) attributes: unsafe extern "system" fn(*mut *mut c_void, u32) -> Hresult,
    pub(crate) sample: unsafe extern "system" fn(*mut *mut c_void) -> Hresult,
    pub(crate) buffer: unsafe extern "system" fn(u32, *mut *mut c_void) -> Hresult,
    pub(crate) writer: unsafe extern "system" fn(
        *const u16,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> Hresult,
    /// `MFCreateSourceReaderFromURL` (`capture::crop`).
    pub(crate) reader:
        unsafe extern "system" fn(*const u16, *mut c_void, *mut *mut c_void) -> Hresult,
    pub(crate) co_init: unsafe extern "system" fn(*mut c_void, u32) -> Hresult,
    /// `CoCreateInstance` (the hub's AAC stream makes the encoder itself).
    pub(crate) co_create: unsafe extern "system" fn(
        *const Guid,
        *mut c_void,
        u32,
        *const Guid,
        *mut *mut c_void,
    ) -> Hresult,
}

pub(crate) fn load() -> Result<Mf, String> {
    let lib = |n: &str| {
        // SAFETY: a system DLL by name.
        let h = unsafe { LoadLibraryW(wide(n).as_ptr()) };
        if h.is_null() {
            Err(format!(
                "{n} isn't on this PC (Windows without Media Foundation, an N edition?): make the .avi instead"
            ))
        } else {
            Ok(h)
        }
    };
    let (plat, rw, ole) = (
        lib("mfplat.dll")?,
        lib("mfreadwrite.dll")?,
        lib("ole32.dll")?,
    );
    // A function by name, as the type `F` (each the SDK's signature for
    // that export, by its field below).
    fn f<F: Copy>(h: *mut c_void, n: &[u8]) -> Result<F, String> {
        // SAFETY: a NUL-ended name.
        let p = unsafe { GetProcAddress(h, n.as_ptr().cast()) };
        if p.is_null() {
            return Err(format!(
                "Media Foundation: no {}",
                String::from_utf8_lossy(&n[..n.len() - 1])
            ));
        }
        // SAFETY: `F` a function pointer the size of `p` (the caller's type).
        Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&p) })
    }
    Ok(Mf {
        startup: f(plat, b"MFStartup\0")?,
        shutdown: f(plat, b"MFShutdown\0")?,
        media_type: f(plat, b"MFCreateMediaType\0")?,
        attributes: f(plat, b"MFCreateAttributes\0")?,
        sample: f(plat, b"MFCreateSample\0")?,
        buffer: f(plat, b"MFCreateMemoryBuffer\0")?,
        writer: f(rw, b"MFCreateSinkWriterFromURL\0")?,
        reader: f(rw, b"MFCreateSourceReaderFromURL\0")?,
        co_init: f(ole, b"CoInitializeEx\0")?,
        co_create: f(ole, b"CoCreateInstance\0")?,
    })
}

/// RGB (8 bits a channel) to NV12, BT.601's limited range: the luma a
/// pixel, the chroma the mean of each 2 x 2.
fn nv12(rgb: &[u8], w: usize, h: usize, out: &mut [u8]) {
    let px = |x: usize, y: usize| {
        let p = &rgb[3 * (y * w + x)..3 * (y * w + x) + 3];
        (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]))
    };
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = px(x, y);
            out[y * w + x] = ((66 * r + 129 * g + 25 * b + 128) >> 8).wrapping_add(16) as u8;
        }
    }
    let uv = &mut out[w * h..];
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (mut r, mut g, mut b) = (0, 0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = px(x + dx, y + dy);
                r += p.0;
                g += p.1;
                b += p.2;
            }
            let (r, g, b) = (r / 4, g / 4, b / 4);
            let at = (y / 2) * w + x;
            uv[at] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            uv[at + 1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

/// Interleaved 16-bit sound from `from` Hz to `to` Hz: a windowed sinc,
/// 16 taps a side, its cut at the lower rate's half (no aliasing down, no
/// images up), Blackman's window.
fn resample(s: &[i16], ch: usize, from: u32, to: u32) -> Vec<i16> {
    const TAPS: i64 = 16;
    let frames = s.len() / ch;
    let out_n = (frames as u64 * u64::from(to) / u64::from(from)) as usize;
    let cut = f64::from(from.min(to)) / f64::from(from);
    let mut out = Vec::with_capacity(out_n * ch);
    for n in 0..out_n {
        let t = n as f64 * f64::from(from) / f64::from(to);
        let c = t.floor() as i64;
        for k in 0..ch {
            let (mut acc, mut sum) = (0.0f64, 0.0f64);
            for i in c - TAPS + 1..=c + TAPS {
                let x = t - i as f64;
                let a = std::f64::consts::PI * x * cut;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                let wpos = 0.5 + x / (2.0 * TAPS as f64);
                if !(0.0..=1.0).contains(&wpos) {
                    continue;
                }
                let tau = 2.0 * std::f64::consts::PI * wpos;
                let win = 0.42 - 0.5 * tau.cos() + 0.08 * (2.0 * tau).cos();
                let wgt = sinc * win;
                sum += wgt;
                if i >= 0 && (i as usize) < frames {
                    acc += wgt * f64::from(s[i as usize * ch + k]);
                }
            }
            let v = if sum.abs() > 1e-12 { acc / sum } else { 0.0 };
            out.push(v.round().clamp(-32768.0, 32767.0) as i16);
        }
    }
    out
}

/// A video being written: Media Foundation's sink writer into a file of
/// its own, read back whole by [`Mp4::finish`].
pub struct Mp4 {
    mf: Mf,
    path: std::path::PathBuf,
    writer: Com,
    started: bool,
    w: u32,
    h: u32,
    fps: u32,
    quality: u32,
    video: u32,
    /// The sound: the stream, the rate as given and as encoded, channels;
    /// its samples kept (resampled whole at the end when the rates differ).
    sound: Option<(u32, u32, u32, u16)>,
    pcm: Vec<i16>,
    /// The frame not yet written (its NV12 and first frame number): its
    /// length known only when the next one comes.
    held: Option<(Vec<u8>, u64)>,
    /// Frames given (the next frame's number).
    n: u64,
}

impl Mp4 {
    /// A `w` x `h` video at `fps`, H.264 at `bitrate` bits a second.
    ///
    /// # Errors
    /// Media Foundation isn't on this PC or refused the format.
    pub fn new(w: u32, h: u32, fps: u32, bitrate: u32) -> Result<Self, String> {
        Self::with_quality(w, h, fps, bitrate, QUALITY)
    }

    /// [`Mp4::new`] at a quality of its own (0 to 100) where the encoder
    /// goes by quality.
    ///
    /// # Errors
    /// As [`Mp4::new`].
    pub fn with_quality(
        w: u32,
        h: u32,
        fps: u32,
        bitrate: u32,
        quality: u32,
    ) -> Result<Self, String> {
        let mf = load()?;
        // SAFETY: the SDK's functions, their own arguments.
        unsafe {
            // (an apartment already set on this thread is kept)
            let _ = (mf.co_init)(std::ptr::null_mut(), 0);
            ok("MFStartup", (mf.startup)(MF_VERSION, 0))?;
        }
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "legacysync-{}-{}.mp4",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let mut me = Mp4 {
            mf,
            path,
            writer: Com(std::ptr::null_mut()),
            started: false,
            w,
            h,
            fps,
            quality,
            video: 0,
            sound: None,
            pcm: Vec::new(),
            held: None,
            n: 0,
        };
        me.open(bitrate, true)
            .or_else(|_| me.open(bitrate, false))?;
        Ok(me)
    }

    /// The writer and its video stream; `hardware`: the GPU's encoder
    /// allowed (some PCs' refuse system-memory frames: tried without).
    fn open(&mut self, bitrate: u32, hardware: bool) -> Result<(), String> {
        self.writer.release();
        self.writer = Com(std::ptr::null_mut());
        let mut attrs = std::ptr::null_mut();
        // SAFETY: the SDK's functions.
        unsafe { ok("MFCreateAttributes", (self.mf.attributes)(&mut attrs, 2))? };
        let attrs = Com(attrs);
        let r = (|| {
            attrs.set_u32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )?;
            attrs.set_u32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let _ = std::fs::remove_file(&self.path);
            let url = wide(&self.path.display().to_string());
            let mut w = std::ptr::null_mut();
            // SAFETY: as above.
            unsafe {
                ok(
                    "MFCreateSinkWriterFromURL",
                    (self.mf.writer)(url.as_ptr(), std::ptr::null_mut(), attrs.0, &mut w),
                )?;
            }
            self.writer = Com(w);
            let out = self.video_type(MF_VIDEO_FORMAT_H264, Some(bitrate))?;
            let r = self.add_stream(out);
            out.release();
            self.video = r?;
            let input = self.video_type(MF_VIDEO_FORMAT_NV12, None)?;
            // The encoder by quality, not a constant rate: every frame of
            // the steady rate is written (a held screen again), and at a
            // constant rate the held ones were padded to it (9.1 MB for a
            // 23 s recording where 2.3 MB had been); by quality they cost a
            // few bytes. An encoder that refuses it keeps its own rate.
            let mut enc = std::ptr::null_mut();
            // SAFETY: the SDK's function.
            unsafe { ok("MFCreateAttributes", (self.mf.attributes)(&mut enc, 2))? };
            let enc = Com(enc);
            let _ = enc.set_u32(
                &CODECAPI_AVENC_COMMON_RATE_CONTROL_MODE,
                RATE_CONTROL_QUALITY,
            );
            let _ = enc.set_u32(&CODECAPI_AVENC_COMMON_QUALITY, self.quality);
            let r = self.set_input_with(self.video, input, enc);
            enc.release();
            input.release();
            r
        })();
        attrs.release();
        r
    }

    fn new_type(&self) -> Result<Com, String> {
        let mut t = std::ptr::null_mut();
        // SAFETY: the SDK's function.
        unsafe { ok("MFCreateMediaType", (self.mf.media_type)(&mut t))? };
        Ok(Com(t))
    }

    fn video_type(&self, sub: Guid, bitrate: Option<u32>) -> Result<Com, String> {
        let t = self.new_type()?;
        let r = (|| {
            t.set_guid(&MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO)?;
            t.set_guid(&MF_MT_SUBTYPE, &sub)?;
            t.set_u32(&MF_MT_INTERLACE_MODE, PROGRESSIVE)?;
            t.set_u64(
                &MF_MT_FRAME_SIZE,
                (u64::from(self.w) << 32) | u64::from(self.h),
            )?;
            t.set_u64(&MF_MT_FRAME_RATE, (u64::from(self.fps) << 32) | 1)?;
            t.set_u64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
            match bitrate {
                Some(b) => {
                    t.set_u32(&MF_MT_AVG_BITRATE, b)?;
                    t.set_u32(&MF_MT_MPEG2_PROFILE, H264_HIGH)
                }
                None => t.set_u32(&MF_MT_DEFAULT_STRIDE, self.w),
            }
        })();
        if let Err(e) = r {
            t.release();
            return Err(e);
        }
        Ok(t)
    }

    fn add_stream(&self, t: Com) -> Result<u32, String> {
        let mut k = 0u32;
        // SAFETY: IMFSinkWriter::AddStream (3).
        ok("AddStream", unsafe {
            self.writer
                .method::<unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> Hresult>(
                    3,
                )(self.writer.0, t.0, &mut k)
        })?;
        Ok(k)
    }

    fn set_input(&self, k: u32, t: Com) -> Result<(), String> {
        self.set_input_with(k, t, Com(std::ptr::null_mut()))
    }

    /// [`Self::set_input`] with the encoder's parameters `enc` (none: null).
    fn set_input_with(&self, k: u32, t: Com, enc: Com) -> Result<(), String> {
        // SAFETY: IMFSinkWriter::SetInputMediaType (4).
        ok("SetInputMediaType", unsafe {
            self.writer.method::<unsafe extern "system" fn(
                *mut c_void,
                u32,
                *mut c_void,
                *mut c_void,
            ) -> Hresult>(4)(self.writer.0, k, t.0, enc.0)
        })
    }

    /// A sound track at `rate` Hz, `channels` 1 or 2 (before any frame).
    ///
    /// # Errors
    /// Media Foundation refused it.
    pub fn with_sound(&mut self, rate: u32, channels: u16) -> Result<(), String> {
        let enc = if AAC_RATES.contains(&rate) {
            rate
        } else {
            48_000
        };
        let audio = |sub: Guid, aac: bool| -> Result<Com, String> {
            let t = self.new_type()?;
            let r = (|| {
                t.set_guid(&MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_AUDIO)?;
                t.set_guid(&MF_MT_SUBTYPE, &sub)?;
                t.set_u32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, enc)?;
                t.set_u32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(channels))?;
                t.set_u32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                if aac {
                    // 192 kbit/s stereo (96 mono): the encoder's top rate
                    t.set_u32(
                        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                        if channels == 2 { 24_000 } else { 12_000 },
                    )
                } else {
                    t.set_u32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * u32::from(channels))?;
                    t.set_u32(
                        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                        enc * 2 * u32::from(channels),
                    )
                }
            })();
            if let Err(e) = r {
                t.release();
                return Err(e);
            }
            Ok(t)
        };
        let out = audio(MF_AUDIO_FORMAT_AAC, true)?;
        let k = self.add_stream(out);
        out.release();
        let k = k?;
        let input = audio(MF_AUDIO_FORMAT_PCM, false)?;
        let r = self.set_input(k, input);
        input.release();
        r?;
        self.sound = Some((k, rate, enc, channels));
        Ok(())
    }

    fn begin(&mut self) -> Result<(), String> {
        if !self.started {
            // SAFETY: IMFSinkWriter::BeginWriting (5).
            ok("BeginWriting", unsafe {
                self.writer
                    .method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(5)(
                    self.writer.0
                )
            })?;
            self.started = true;
        }
        Ok(())
    }

    /// One sample of `bytes` on stream `k` at `time` for `length` (100 ns).
    fn write(&self, k: u32, bytes: &[u8], time: u64, length: u64) -> Result<(), String> {
        let (mut s, mut b) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the SDK's functions and methods, each by its slot
        // (IMFMediaBuffer: Lock 3, Unlock 4, SetCurrentLength 6; IMFSample:
        // SetSampleTime 36, SetSampleDuration 38, AddBuffer 42;
        // IMFSinkWriter::WriteSample 6), the buffer `bytes.len()` long.
        unsafe {
            ok(
                "MFCreateMemoryBuffer",
                (self.mf.buffer)(bytes.len() as u32, &mut b),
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
                    )?;
                    ok(
                        "WriteSample",
                        self.writer.method::<unsafe extern "system" fn(
                            *mut c_void,
                            u32,
                            *mut c_void,
                        ) -> Hresult>(6)(self.writer.0, k, s.0),
                    )
                })();
                s.release();
                r
            })();
            b.release();
            r
        }
    }

    fn at(&self, n: u64) -> u64 {
        n * UNITS / u64::from(self.fps)
    }

    /// The frame held so far written once for each frame until `upto`.
    fn flush_held(&mut self, upto: u64) -> Result<(), String> {
        if let Some((px, from)) = self.held.take() {
            for n in from..upto {
                let (t0, t1) = (self.at(n), self.at(n + 1));
                self.write(self.video, &px, t0, t1 - t0)?;
            }
        }
        Ok(())
    }

    /// The next frame, `w * h * 3` bytes of RGB.
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn frame(&mut self, rgb: &[u8]) -> Result<(), String> {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut px = vec![0u8; w * h * 3 / 2];
        nv12(rgb, w, h, &mut px);
        self.frame_nv12(px)
    }

    /// The next frame as the encoder takes it: `w * h` bytes of light,
    /// then half as many of colour.
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn frame_nv12(&mut self, px: Vec<u8>) -> Result<(), String> {
        self.begin()?;
        self.flush_held(self.n)?;
        self.held = Some((px, self.n));
        self.n += 1;
        Ok(())
    }

    /// The frame before held one frame longer.
    pub fn repeat(&mut self) {
        self.n += 1;
    }

    /// Sound for the frame just given (interleaved, the track's rate).
    pub fn sound(&mut self, samples: &[i16]) {
        self.pcm.extend_from_slice(samples);
    }

    /// The `.mp4`'s bytes.
    ///
    /// # Errors
    /// The writer failed to finish, or its file can't be read.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        self.begin()?;
        self.flush_held(self.n)?;
        if let Some((k, rate, enc, ch)) = self.sound {
            let pcm = std::mem::take(&mut self.pcm);
            let pcm = if rate == enc {
                pcm
            } else {
                resample(&pcm, usize::from(ch), rate, enc)
            };
            // in pieces of a tenth of a second, each timed by its first sample
            let piece = (enc / 10) as usize * usize::from(ch);
            let mut at = 0usize;
            for c in pcm.chunks(piece.max(1)) {
                let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_le_bytes()).collect();
                let f0 = (at / usize::from(ch)) as u64;
                let f1 = ((at + c.len()) / usize::from(ch)) as u64;
                let (t0, t1) = (f0 * UNITS / u64::from(enc), f1 * UNITS / u64::from(enc));
                self.write(k, &bytes, t0, t1 - t0)?;
                at += c.len();
            }
        }
        // SAFETY: IMFSinkWriter::Finalize (11).
        ok("Finalize", unsafe {
            self.writer
                .method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(11)(
                self.writer.0
            )
        })?;
        self.writer.release();
        self.writer = Com(std::ptr::null_mut());
        let bytes =
            std::fs::read(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        Ok(bytes)
    }
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        self.writer.release();
        let _ = std::fs::remove_file(&self.path);
        // SAFETY: MFStartup's pair.
        unsafe { (self.mf.shutdown)() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box's four-letter name at the top level of an `.mp4`.
    fn boxes(b: &[u8]) -> Vec<[u8; 4]> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 8 <= b.len() {
            let n = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
            out.push([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]);
            if n < 8 {
                break;
            }
            at += n;
        }
        out
    }

    #[test]
    fn a_video_with_held_frames_and_sound_at_a_rate_aac_lacks_is_an_mp4() {
        let (w, h) = (480usize, 640usize);
        let mut v = match Mp4::new(w as u32, h as u32, 30, 4_000_000) {
            Ok(v) => v,
            // a PC without Media Foundation (Windows N) says so; not this test's to judge
            Err(e) if e.contains("isn't on this PC") => return,
            Err(e) => panic!("{e}"),
        };
        v.with_sound(22_050, 2).unwrap();
        let mut rgb = vec![0u8; w * h * 3];
        for n in 0..20u8 {
            if n % 5 == 0 {
                for (i, p) in rgb.iter_mut().enumerate() {
                    *p = (i as u8).wrapping_mul(n).wrapping_add(n);
                }
                v.frame(&rgb).unwrap();
            } else {
                v.repeat();
            }
            v.sound(&vec![1000i16; 2 * 735]);
        }
        let mp4 = v.finish().unwrap();
        let top = boxes(&mp4);
        assert_eq!(top.first(), Some(b"ftyp"), "{top:?}");
        assert!(top.contains(b"moov") && top.contains(b"mdat"), "{top:?}");
        // R842: every frame of the steady rate a sample (each track's
        // `stsz` count), the held ones given again
        let counts: Vec<u32> = mp4
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"stsz")
            .map(|(i, _)| u32::from_be_bytes([mp4[i + 12], mp4[i + 13], mp4[i + 14], mp4[i + 15]]))
            .collect();
        assert!(counts.contains(&20), "samples per track: {counts:?}");
    }

    #[test]
    fn nv12_of_white_black_and_red_is_bt601s_limited_range() {
        let mut rgb = vec![255u8; 2 * 2 * 3];
        let mut out = vec![0u8; 6];
        nv12(&rgb, 2, 2, &mut out);
        assert_eq!(out, [235, 235, 235, 235, 128, 128]);
        rgb.fill(0);
        nv12(&rgb, 2, 2, &mut out);
        assert_eq!(out, [16, 16, 16, 16, 128, 128]);
        for p in rgb.chunks_mut(3) {
            p.copy_from_slice(&[255, 0, 0]);
        }
        nv12(&rgb, 2, 2, &mut out);
        assert_eq!(out, [82, 82, 82, 82, 90, 240]);
    }

    #[test]
    fn resampling_keeps_a_level_and_a_tone_under_the_cut() {
        // a steady level stays (the taps' weights sum to one)
        let flat = vec![5000i16; 2 * 2205];
        let up = resample(&flat, 2, 22_050, 48_000);
        assert_eq!(up.len(), 2 * 4800);
        assert!(
            up[200..up.len() - 200]
                .iter()
                .all(|&v| (v - 5000).abs() <= 1)
        );
        // a 1 kHz tone's level kept within 2%
        let tone: Vec<i16> = (0..22_050)
            .map(|i| {
                (10_000.0 * (2.0 * std::f64::consts::PI * 1000.0 * f64::from(i) / 22_050.0).sin())
                    as i16
            })
            .collect();
        let up = resample(&tone, 1, 22_050, 48_000);
        let peak = up[1000..47_000]
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap();
        assert!((9_800..=10_200).contains(&peak), "{peak}");
    }
}
