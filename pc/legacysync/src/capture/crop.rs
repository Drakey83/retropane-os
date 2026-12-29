//! R1077: a finished video trimmed and cropped into a copy of its own
//! (2026-12-24).
//!
//! Rule 0: the textbook way is a video editor, or decoding to pixels and
//! encoding again. Ours reads the video's own planes (NV12) with Windows'
//! source reader, takes the window out of them and hands them to the
//! encoder as they are: no colour is converted twice, nothing is installed,
//! and the sound is the video's own, so nothing the video had can be lost
//! (making it again from the recording could: R1080).

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

use super::mp4::*;
use super::video::{Kind, Video};

/// What is kept of a video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    /// From, ms.
    pub from: u64,
    /// To, ms.
    pub to: u64,
    /// The window in its picture: left, top, width, height (pixels). The
    /// size goes by [`GRID`], the corner by 2, as the encoder's blocks do.
    pub window: [u32; 4],
}

/// The window's size goes by this: H.264's block, so no copy carries a
/// hidden border (and can be cropped again).
pub const GRID: u32 = 16;

const FIRST_VIDEO: u32 = 0xFFFF_FFFC;
const FIRST_AUDIO: u32 = 0xFFFF_FFFD;
const ALL: u32 = 0xFFFF_FFFE;
const READ_FAILED: u32 = 1;
const READ_END: u32 = 2;
const FPS: u32 = 30;

/// A sample read: its time (100 ns), its bytes.
type Sample = (i64, Vec<u8>);

struct Reader {
    mf: Mf,
    r: Com,
}

impl Reader {
    fn open(path: &Path) -> Result<Self, String> {
        let mf = load()?;
        // SAFETY: the SDK's functions, their own arguments.
        unsafe {
            let _ = (mf.co_init)(null_mut(), 0);
            ok("MFStartup", (mf.startup)(MF_VERSION, 0))?;
        }
        let mut me = Self {
            mf,
            r: Com(null_mut()),
        };
        let url = wide(&path.display().to_string());
        let mut r = null_mut();
        // SAFETY: as above; `url` ended by 0.
        unsafe {
            ok(
                "the video couldn't be opened: MFCreateSourceReaderFromURL",
                (me.mf.reader)(url.as_ptr(), null_mut(), &mut r),
            )?;
        }
        me.r = Com(r);
        Ok(me)
    }

    /// `stream` alone read from here on, as `kind`/`sub`; the type it is
    /// read as (released by the caller). `None`: the video has none.
    fn only(&self, stream: u32, kind: &Guid, sub: &Guid) -> Result<Option<Com>, String> {
        let r = self.r;
        // SAFETY: IMFSourceReader: SetStreamSelection (4),
        // SetCurrentMediaType (7), GetCurrentMediaType (6).
        unsafe {
            let select = r.method::<unsafe extern "system" fn(*mut c_void, u32, i32) -> Hresult>(4);
            ok("SetStreamSelection", select(r.0, ALL, 0))?;
            if select(r.0, stream, 1) < 0 {
                return Ok(None);
            }
            let mut t = null_mut();
            ok("MFCreateMediaType", (self.mf.media_type)(&mut t))?;
            let t = Com(t);
            let set = t
                .set_guid(&MF_MT_MAJOR_TYPE, kind)
                .and_then(|()| t.set_guid(&MF_MT_SUBTYPE, sub))
                .and_then(|()| {
                    if stream == FIRST_AUDIO {
                        t.set_u32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    }
                    ok(
                        "SetCurrentMediaType",
                        r.method::<unsafe extern "system" fn(
                            *mut c_void,
                            u32,
                            *mut u32,
                            *mut c_void,
                        ) -> Hresult>(7)(r.0, stream, null_mut(), t.0),
                    )
                });
            t.release();
            set?;
        }
        self.current(stream).map(Some)
    }

    fn current(&self, stream: u32) -> Result<Com, String> {
        let mut t = null_mut();
        // SAFETY: IMFSourceReader::GetCurrentMediaType (6).
        ok("GetCurrentMediaType", unsafe {
            self.r
                .method::<unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hresult>(
                    6,
                )(self.r.0, stream, &mut t)
        })?;
        Ok(Com(t))
    }

    /// To the last keyframe at or before `at` (100 ns).
    fn seek(&self, at: u64) -> Result<(), String> {
        // PROPVARIANT: its type (VT_I8), three reserved words, the value
        #[repr(C)]
        struct Prop(u16, [u16; 3], i64, i64);
        let p = Prop(20, [0; 3], at as i64, 0);
        // SAFETY: IMFSourceReader::SetCurrentPosition (8); GUID_NULL: 100 ns.
        ok("SetCurrentPosition", unsafe {
            self.r
                .method::<unsafe extern "system" fn(*mut c_void, *const Guid, *const Prop) -> Hresult>(
                    8,
                )(self.r.0, &Guid(0, 0, 0, [0; 8]), &p)
        })
    }

    /// The next sample of `stream`; `None` at its end.
    fn next(&self, stream: u32) -> Result<Option<Sample>, String> {
        loop {
            let (mut flags, mut time, mut s) = (0u32, 0i64, null_mut());
            // SAFETY: IMFSourceReader::ReadSample (9), its outs ours.
            ok("ReadSample", unsafe {
                self.r.method::<unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    u32,
                    *mut u32,
                    *mut u32,
                    *mut i64,
                    *mut *mut c_void,
                ) -> Hresult>(9)(
                    self.r.0,
                    stream,
                    0,
                    null_mut(),
                    &mut flags,
                    &mut time,
                    &mut s,
                )
            })?;
            if !s.is_null() {
                let got = bytes(Com(s));
                Com(s).release();
                return Ok(Some((time, got?)));
            }
            if flags & READ_FAILED != 0 {
                return Err("the video couldn't be read to its end".into());
            }
            if flags & READ_END != 0 {
                return Ok(None);
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.r.release();
        // SAFETY: MFStartup's pair.
        unsafe { (self.mf.shutdown)() };
    }
}

/// A sample's bytes, copied out.
fn bytes(s: Com) -> Result<Vec<u8>, String> {
    let mut b = null_mut();
    // SAFETY: IMFSample:ConvertToContiguousBuffer (41); IMFMediaBuffer:
    // Lock (3), Unlock (4); `n` bytes at `p` while it is locked.
    unsafe {
        ok(
            "ConvertToContiguousBuffer",
            s.method::<unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult>(41)(
                s.0, &mut b,
            ),
        )?;
        let b = Com(b);
        let (mut p, mut n): (*mut u8, u32) = (null_mut(), 0);
        let hr = b.method::<unsafe extern "system" fn(
            *mut c_void,
            *mut *mut u8,
            *mut u32,
            *mut u32,
        ) -> Hresult>(3)(b.0, &mut p, null_mut(), &mut n);
        let out = ok("Lock", hr).map(|()| {
            let v = std::slice::from_raw_parts(p, n as usize).to_vec();
            b.method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(4)(b.0);
            v
        });
        b.release();
        out
    }
}

/// The part of an NV12 picture `stride` wide and `rows` high in `window`
/// (its corner even).
fn window_of(px: &[u8], stride: usize, rows: usize, window: [u32; 4]) -> Option<Vec<u8>> {
    let [x, y, w, h] = window.map(|v| v as usize);
    if x + w > stride || y + h > rows {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 3 / 2);
    for r in y..y + h {
        out.extend_from_slice(px.get(r * stride + x..r * stride + x + w)?);
    }
    let uv = px.get(stride * rows..)?;
    for r in y / 2..(y + h) / 2 {
        out.extend_from_slice(uv.get(r * stride + x..r * stride + x + w)?);
    }
    Some(out)
}

/// The sound from `from` to `to` (100 ns), interleaved, silence where the
/// video has none, its two ends eased over 10 ms so a cut never clicks.
fn sound(r: &Reader, from: u64, to: u64) -> Result<Option<(u32, u16, Vec<i16>)>, String> {
    let Some(t) = r.only(FIRST_AUDIO, &MF_MEDIA_TYPE_AUDIO, &MF_AUDIO_FORMAT_PCM)? else {
        return Ok(None);
    };
    let got = (
        t.get_u32(&MF_MT_AUDIO_SAMPLES_PER_SECOND),
        t.get_u32(&MF_MT_AUDIO_NUM_CHANNELS),
    );
    t.release();
    let (rate, ch) = (got.0?, got.1? as usize);
    if rate == 0 || !(1..=2).contains(&ch) {
        return Err(format!("the video's sound is {rate} Hz, {ch} channels"));
    }
    let place = |t: u64| (t * u64::from(rate) / UNITS) as usize;
    let mut out = vec![0i16; place(to - from) * ch];
    r.seek(from)?;
    while let Some((t, b)) = r.next(FIRST_AUDIO)? {
        if t >= to as i64 {
            break;
        }
        // (where this piece's first sample frame goes: before 0, cut off)
        let at = (t - from as i64) * i64::from(rate) / UNITS as i64 * ch as i64;
        for (k, v) in b.as_chunks::<2>().0.iter().enumerate() {
            if let Some(o) = usize::try_from(at + k as i64)
                .ok()
                .and_then(|i| out.get_mut(i))
            {
                *o = i16::from_le_bytes(*v);
            }
        }
    }
    let ease = (rate / 100) as usize;
    let n = out.len() / ch;
    for i in 0..ease.min(n / 2) {
        for c in 0..ch {
            for at in [i * ch + c, (n - 1 - i) * ch + c] {
                out[at] = (i32::from(out[at]) * i as i32 / ease as i32) as i16;
            }
        }
    }
    Ok(Some((rate, ch as u16, out)))
}

/// `video`'s own sound from `from` for `ms`, stereo, and its rate: what a
/// video made again takes where a song or a stream is gone.
///
/// # Errors
/// The video can't be read.
pub fn sound_of(video: &Path, from: u64, ms: u64) -> Result<Option<(u32, Vec<i16>)>, String> {
    let r = Reader::open(video)?;
    let at = |ms: u64| ms * UNITS / 1000;
    Ok(
        sound(&r, at(from), at(from + ms))?.map(|(rate, ch, s)| match ch {
            1 => (rate, s.into_iter().flat_map(|v| [v, v]).collect()),
            _ => (rate, s),
        }),
    )
}

/// `video`'s part `cut` as an `.mp4`'s bytes, `said` told how far (0 to
/// 1000).
///
/// # Errors
/// The video can't be read, or the cut leaves nothing of it.
pub fn copy(video: &Path, cut: Cut, said: &dyn Fn(u32)) -> Result<Vec<u8>, String> {
    let [x, y, w, h] = cut.window;
    if cut.to <= cut.from || w < GRID || h < GRID || w % GRID + h % GRID + x % 2 + y % 2 != 0 {
        return Err("nothing of the video is left to save".into());
    }
    let (from, to) = (cut.from * UNITS / 1000, cut.to * UNITS / 1000);
    let r = Reader::open(video)?;
    let pcm = sound(&r, from, to)?;
    let t = r
        .only(FIRST_VIDEO, &MF_MEDIA_TYPE_VIDEO, &MF_VIDEO_FORMAT_NV12)?
        .ok_or("the video has no picture")?;
    let size = t.get_u64(&MF_MT_FRAME_SIZE);
    t.release();
    r.seek(from)?;
    // the size read again after the first sample: the decoder may widen it
    // to its blocks once it has seen the picture
    let (mut stride, mut rows) = split(size?);
    let mut out = Video::new(w, h, FPS, Kind::Copy)?;
    if let Some((rate, ch, _)) = &pcm {
        out.with_sound(*rate, *ch)?;
    }
    let frames = ((to - from) * u64::from(FPS)).div_ceil(UNITS).max(1);
    // the frame shown as frame `n` begins; frames given so far
    let (mut shown, mut n): (Option<Vec<u8>>, u64) = (None, 0);
    let mut first = true;
    while n < frames {
        let next = r.next(FIRST_VIDEO)?;
        if first {
            let t = r.current(FIRST_VIDEO)?;
            let size = t.get_u64(&MF_MT_FRAME_SIZE);
            t.release();
            (stride, rows) = split(size?);
            first = false;
        }
        // the frame before it held up to its own time (the last one, to
        // the end)
        let until = match &next {
            Some((t, _)) => {
                let on = (*t - from as i64).max(0) as u64;
                ((on * u64::from(FPS) + UNITS / 2) / UNITS).min(frames)
            }
            None => frames,
        };
        if until > n
            && let Some(px) = shown.take()
        {
            out.frame_nv12(px)?;
            for _ in n + 1..until {
                out.repeat()?;
            }
            n = until;
            said((n * 1000 / frames) as u32);
        }
        let Some((_, px)) = next else { break };
        shown = Some(
            window_of(&px, stride, rows, cut.window)
                .ok_or("the part picked isn't inside the video's picture")?,
        );
    }
    if n == 0 {
        return Err("nothing of the video is left to save".into());
    }
    if let Some((_, _, pcm)) = &pcm {
        out.sound(pcm);
    }
    out.finish()
}

/// A film's pictures by Windows' own reader, for a PC without FFmpeg.
pub struct Film {
    r: Reader,
    /// The one on the glass, and the one after it.
    now: Option<Vec<u8>>,
    next: Option<Sample>,
    size: (usize, usize),
    /// Its own width and height: the reader's are whole blocks.
    part: (usize, usize),
}

impl Film {
    /// `path` opened at `from` ms.
    ///
    /// # Errors
    /// Windows can't read it.
    pub fn open(path: &Path, from: u64) -> Result<Self, String> {
        let r = Reader::open(path)?;
        let t = r
            .only(FIRST_VIDEO, &MF_MEDIA_TYPE_VIDEO, &MF_VIDEO_FORMAT_NV12)?
            .ok_or("the film has no picture")?;
        let size = t.get_u64(&MF_MT_FRAME_SIZE);
        t.release();
        let part = split(size?);
        r.seek(from * UNITS / 1000)?;
        let next = r.next(FIRST_VIDEO)?;
        let t = r.current(FIRST_VIDEO)?;
        let size = t.get_u64(&MF_MT_FRAME_SIZE);
        t.release();
        Ok(Self {
            r,
            now: None,
            next,
            size: split(size?),
            part,
        })
    }

    /// The picture on the glass at `at` ms (never an earlier one than was
    /// asked for before), `w` x `h` RGB; `None`: past its end.
    ///
    /// # Errors
    /// It can't be read on.
    pub fn at(&mut self, at: u64, w: usize, h: usize) -> Result<Option<Vec<u8>>, String> {
        let at = (at * UNITS / 1000) as i64;
        while self.now.is_none() || self.next.as_ref().is_some_and(|n| n.0 <= at) {
            let Some((_, px)) = self.next.take() else {
                return Ok(None);
            };
            self.now = Some(px);
            self.next = self.r.next(FIRST_VIDEO)?;
        }
        let Some(px) = &self.now else {
            return Ok(None);
        };
        let ((stride, rows), (pw, ph)) = (self.size, self.part);
        if px.len() < stride * rows * 3 / 2 || pw > stride || ph > rows {
            return Err("the film's picture isn't whole".into());
        }
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            let sy = (2 * y + 1) * ph / (2 * h);
            for x in 0..w {
                let sx = (2 * x + 1) * pw / (2 * w);
                let c = stride * rows + sy / 2 * stride + (sx & !1);
                let l = (i32::from(px[sy * stride + sx]) - 16) * 298;
                let (u, v) = (i32::from(px[c]) - 128, i32::from(px[c + 1]) - 128);
                for s in [l + 409 * v, l - 100 * u - 208 * v, l + 516 * u] {
                    out.push(((s + 128) >> 8).clamp(0, 255) as u8);
                }
            }
        }
        Ok(Some(out))
    }
}

fn split(size: u64) -> (usize, usize) {
    ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A video of 60 frames, frame n's upper half `n * 4` grey and its
    /// lower half white, a tone from its first second on; its part from
    /// 0.5 s to 1.5 s, the upper half alone, is 30 frames of the right
    /// greys at the right times, and its sound starts at the half second.
    #[test]
    fn a_copy_holds_the_frames_the_window_and_the_sound_asked_for() {
        let (w, h) = (96usize, 128usize);
        let mut v = match Mp4::new(w as u32, h as u32, 30, 4_000_000) {
            Ok(v) => v,
            Err(e) if e.contains("isn't on this PC") => return,
            Err(e) => panic!("{e}"),
        };
        v.with_sound(44_100, 2).unwrap();
        for n in 0..60usize {
            let mut rgb = vec![255u8; w * h * 3];
            rgb[..w * h / 2 * 3].fill((n * 4) as u8);
            v.frame(&rgb).unwrap();
            let loud = if n < 30 { 0 } else { 12_000 };
            let tone = |i: usize| {
                if (i / 100).is_multiple_of(2) {
                    loud
                } else {
                    -loud
                }
            };
            v.sound(&(0..2 * 1470).map(tone).collect::<Vec<i16>>());
        }
        let dir = std::env::temp_dir().join(format!("rp-crop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.mp4"), dir.join("b.mp4"));
        std::fs::write(&a, v.finish().unwrap()).unwrap();
        let cut = Cut {
            from: 500,
            to: 1500,
            window: [16, 0, 64, 64],
        };
        std::fs::write(&b, copy(&a, cut, &|_| ()).unwrap()).unwrap();

        let r = Reader::open(&b).unwrap();
        let (rate, ch, pcm) = sound(&r, 0, UNITS).unwrap().unwrap();
        assert_eq!((rate, ch, pcm.len()), (44_100, 2, 88_200));
        let level = |a: usize, b: usize| {
            pcm[a..b]
                .iter()
                .map(|v| u32::from(v.unsigned_abs()))
                .sum::<u32>()
                / (b - a) as u32
        };
        assert!(level(4_000, 40_000) < 200, "{}", level(4_000, 40_000));
        assert!(level(48_000, 84_000) > 8_000, "{}", level(48_000, 84_000));
        let t = r
            .only(FIRST_VIDEO, &MF_MEDIA_TYPE_VIDEO, &MF_VIDEO_FORMAT_NV12)
            .unwrap()
            .unwrap();
        assert_eq!(split(t.get_u64(&MF_MT_FRAME_SIZE).unwrap()), (64, 64));
        t.release();
        r.seek(0).unwrap();
        let mut n = 0i32;
        while let Some((_, px)) = r.next(FIRST_VIDEO).unwrap() {
            // the source's frame n + 15, in limited-range luma
            let want = 16 + (n + 15) * 4 * 219 / 255;
            for at in [0, 63 * 64 + 63] {
                let got = i32::from(px[at]);
                assert!((got - want).abs() <= 4, "frame {n}: {got}, not {want}");
            }
            n += 1;
        }
        assert_eq!(n, 30);
        // what isn't there is said, not made
        let out = Cut {
            window: [64, 0, 64, 64],
            ..cut
        };
        assert!(copy(&a, out, &|_| ()).is_err());
        assert!(copy(&a, Cut { to: 500, ..cut }, &|_| ()).is_err());
        drop(r);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
