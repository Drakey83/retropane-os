//! The one place a finished video's encoder is picked (finding 40, and
//! ADR-0028's rule from finding 41: Windows' own calls stay behind one
//! small layer, so LegacySync can run elsewhere). What makes a recording's
//! video and what makes a trimmed copy both hand their frames to
//! [`Video`]: FFmpeg's encoder where the PC has that program, else
//! Windows' own ([`super::mp4`]).
//!
//! Rule 0: the textbook way is a rate (so many bits a second), which pads
//! a held menu and starves a moving one; Windows' encoder by quality was
//! ours until now. Ours asks for the picture's quality and lets the rate
//! fall where it may, with the settings chosen by measuring the X51v's own
//! recordings against their exact frames ([`Kind`]).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// What a video is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A recording's own video, from its exact frames.
    First,
    /// A copy of a finished video, encoded a second time: finer, so the
    /// second time shows nothing the first didn't.
    Copy,
    /// Every frame kept to the bit (`--quality 100`): what the others are
    /// measured against.
    Exact,
}

impl Kind {
    /// FFmpeg's words for the picture. Measured on 7 minutes of a real
    /// recording against its exact frames (SSIM, 1 the same; the mean and
    /// the worst hundredth of the frames):
    ///
    /// | | kbit/s | mean | worst |
    /// |---|---|---|---|
    /// | Windows' encoder, quality 70 | 327 | 0.968 | 0.954 |
    /// | crf 21 | 333 | 0.990 | 0.974 |
    /// | **crf 24** | **240** | **0.984** | **0.964** |
    /// | crf 26 | 197 | 0.980 | 0.955 |
    /// | crf 28 | 162 | 0.975 | 0.947 |
    /// | AV1 (SVT, preset 5), crf 38 | 223 | 0.992 | 0.964 |
    ///
    /// AV1 is the better one and isn't used for these: Windows' own player
    /// needs an extra from its store to show it.
    fn words(self) -> &'static [&'static str] {
        match self {
            Kind::First => &["-preset", "slower", "-crf", "24"],
            Kind::Copy => &["-preset", "slower", "-crf", "21"],
            Kind::Exact => &["-preset", "ultrafast", "-qp", "0"],
        }
    }
}

/// The sound's encoders and bits a second, best first. Windows' own is the
/// better one: over two recordings' sound its noise lay 3.8 to 5.1 dB lower
/// than FFmpeg's at each rate from 96 to 192 kbit/s, so at 96 it is as good
/// as FFmpeg's at 128 (mean over ten bands: -15.8 and -14.8 dB, -13.1 and
/// -13.0). It was 192 before, over a third of a video.
const SOUND: [(&str, &str); 2] = [("aac_mf", "96k"), ("aac", "128k")];

/// FFmpeg failed part of the way through a video: Windows' own from then
/// on, until LegacySync starts again.
static BROKEN: AtomicBool = AtomicBool::new(false);

pub(super) fn ffmpeg() -> Command {
    let mut c = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, BELOW_NORMAL_PRIORITY_CLASS
        c.creation_flags(0x0800_0000 | 0x4000);
    }
    c.args(["-v", "error", "-y", "-protocol_whitelist", "file,pipe"]);
    c
}

/// Whether this PC has an FFmpeg with the encoder wanted: asked once.
fn has_ffmpeg() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    !BROKEN.load(Ordering::Relaxed)
        && *HAS.get_or_init(|| {
            ffmpeg()
                .arg("-encoders")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(" libx264 "))
        })
}

/// Whether videos are made by FFmpeg now. True before a video that failed
/// and false after it: that one is worth making once more.
#[must_use]
pub fn by_ffmpeg() -> bool {
    has_ffmpeg()
}

/// FFmpeg failed: `e` said, and it isn't asked again.
fn broke(e: String) -> String {
    BROKEN.store(true, Ordering::Relaxed);
    e
}

/// A video being made.
pub enum Video {
    /// By the PC's FFmpeg.
    Ff(Ff),
    /// By Windows' own encoder.
    #[cfg(windows)]
    Windows(super::mp4::Mp4),
}

impl Video {
    /// A `w` x `h` video at `fps`.
    ///
    /// # Errors
    /// This PC has no encoder for it.
    pub fn new(w: u32, h: u32, fps: u32, kind: Kind) -> Result<Self, String> {
        if has_ffmpeg()
            && let Ok(f) = Ff::new(w, h, fps, kind)
        {
            return Ok(Video::Ff(f));
        }
        #[cfg(windows)]
        {
            let (rate, quality) = match kind {
                Kind::First => (4_000_000, 70),
                Kind::Copy => (8_000_000, 90),
                Kind::Exact => (40_000_000, 100),
            };
            super::mp4::Mp4::with_quality(w, h, fps, rate, quality).map(Video::Windows)
        }
        #[cfg(not(windows))]
        Err("an .mp4 needs FFmpeg on this computer: the .avi needs nothing".into())
    }

    /// A sound track at `rate` Hz, `channels` 1 or 2 (before any frame).
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn with_sound(&mut self, rate: u32, channels: u16) -> Result<(), String> {
        match self {
            Video::Ff(f) => {
                f.track = Some((rate, channels));
                Ok(())
            }
            #[cfg(windows)]
            Video::Windows(m) => m.with_sound(rate, channels),
        }
    }

    /// The next frame, `w * h * 3` bytes of RGB.
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn frame(&mut self, rgb: &[u8]) -> Result<(), String> {
        match self {
            Video::Ff(f) => {
                let (w, h) = f.size;
                f.last.resize(w * h * 3 / 2, 0);
                nv12(rgb, w, h, &mut f.last);
                f.give()
            }
            #[cfg(windows)]
            Video::Windows(m) => m.frame(rgb),
        }
    }

    /// The next frame as an encoder takes it: `w * h` bytes of light, then
    /// half as many of color.
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn frame_nv12(&mut self, px: Vec<u8>) -> Result<(), String> {
        match self {
            Video::Ff(f) => {
                f.last = px;
                f.give()
            }
            #[cfg(windows)]
            Video::Windows(m) => m.frame_nv12(px),
        }
    }

    /// The frame before held one frame longer.
    ///
    /// # Errors
    /// The encoder refused it.
    pub fn repeat(&mut self) -> Result<(), String> {
        match self {
            Video::Ff(f) => f.give(),
            #[cfg(windows)]
            Video::Windows(m) => {
                m.repeat();
                Ok(())
            }
        }
    }

    /// Sound for the frame just given (interleaved, the track's rate).
    pub fn sound(&mut self, samples: &[i16]) {
        match self {
            Video::Ff(f) => f.pcm.extend_from_slice(samples),
            #[cfg(windows)]
            Video::Windows(m) => m.sound(samples),
        }
    }

    /// The `.mp4`'s bytes.
    ///
    /// # Errors
    /// The encoder failed to finish, or its file can't be read.
    pub fn finish(self) -> Result<Vec<u8>, String> {
        match self {
            Video::Ff(f) => f.finish().map_err(broke),
            #[cfg(windows)]
            Video::Windows(m) => m.finish(),
        }
    }
}

/// The PC's FFmpeg at work: the picture goes down its pipe as it is drawn,
/// the sound is joined once it is whole.
pub struct Ff {
    child: Child,
    pipe: Option<ChildStdin>,
    /// Its files, `.mp4`, `.pcm` and the joined `.mp4`.
    files: [PathBuf; 3],
    size: (usize, usize),
    last: Vec<u8>,
    track: Option<(u32, u16)>,
    pcm: Vec<i16>,
}

impl Ff {
    fn new(w: u32, h: u32, fps: u32, kind: Kind) -> Result<Self, String> {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let file = |end: &str| {
            std::env::temp_dir().join(format!("legacysync-{}-ff{seq}{end}", std::process::id()))
        };
        let files = [file(".mp4"), file(".pcm"), file("-whole.mp4")];
        let mut c = ffmpeg();
        c.args(["-f", "rawvideo", "-pix_fmt", "nv12", "-s"])
            .arg(format!("{w}x{h}"))
            .args(["-r", &fps.to_string(), "-i", "pipe:0"])
            .args(["-an", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .args(kind.words())
            // (a place to jump to at least every 5 seconds: a player's
            // slider lands near where it was put)
            .args(["-g", &(fps * 5).to_string()])
            .args(["-movflags", "+faststart"])
            .arg(&files[0])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("FFmpeg: {e}"))?;
        Ok(Ff {
            pipe: child.stdin.take(),
            child,
            files,
            size: (w as usize, h as usize),
            last: Vec::new(),
            track: None,
            pcm: Vec::new(),
        })
    }

    fn give(&mut self) -> Result<(), String> {
        let p = self.pipe.as_mut().ok_or("FFmpeg's pipe is shut")?;
        p.write_all(&self.last)
            .map_err(|e| broke(format!("FFmpeg stopped taking the picture: {e}")))
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        drop(self.pipe.take());
        // (it says little: one read to its end, then its own end)
        let mut said = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut said);
        }
        let done = self.child.wait().map_err(|e| format!("FFmpeg: {e}"))?;
        if !done.success() {
            return Err(format!("FFmpeg couldn't make the picture: {}", said.trim()));
        }
        let mut out = &self.files[0];
        if let Some((rate, ch)) = self.track.filter(|_| !self.pcm.is_empty()) {
            let bytes: Vec<u8> = self.pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(&self.files[1], bytes)
                .map_err(|e| format!("{}: {e}", self.files[1].display()))?;
            let join = |(encoder, bits): (&str, &str)| {
                let mut c = ffmpeg();
                c.arg("-i").arg(&self.files[0]);
                c.args(["-f", "s16le", "-ar", &rate.to_string()]);
                c.args(["-ac", &ch.to_string(), "-i"]).arg(&self.files[1]);
                c.args(["-c:v", "copy", "-c:a", encoder, "-b:a", bits]);
                // (the two rates every AAC encoder and player takes)
                let to = if rate == 48_000 { "48000" } else { "44100" };
                c.args(["-ar", to, "-movflags", "+faststart"]);
                let o = c
                    .arg(&self.files[2])
                    .stdin(Stdio::null())
                    .output()
                    .map_err(|e| format!("FFmpeg: {e}"))?;
                if o.status.success() {
                    return Ok(());
                }
                let e = String::from_utf8_lossy(&o.stderr);
                Err(format!("FFmpeg couldn't join the sound: {}", e.trim()))
            };
            join(SOUND[0]).or_else(|_| join(SOUND[1]))?;
            out = &self.files[2];
        }
        std::fs::read(out).map_err(|e| format!("{}: {e}", out.display()))
    }
}

impl Drop for Ff {
    fn drop(&mut self) {
        drop(self.pipe.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// RGB (8 bits a channel) to NV12, BT.601's limited range: the luma a
/// pixel, the chroma the mean of each 2 x 2.
pub(super) fn nv12(rgb: &[u8], w: usize, h: usize, out: &mut [u8]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A few moving and held frames with sound, by either encoder: whole,
    /// as many frames as were given, and both tracks there.
    fn made(mut v: Video) -> Vec<u8> {
        v.with_sound(22_050, 2).unwrap();
        let mut rgb = vec![0u8; 160 * 128 * 3];
        for n in 0..20u8 {
            if n % 5 == 0 {
                for (i, p) in rgb.iter_mut().enumerate() {
                    *p = (i as u8).wrapping_mul(n).wrapping_add(n);
                }
                v.frame(&rgb).unwrap();
            } else {
                v.repeat().unwrap();
            }
            v.sound(&[1000i16; 2 * 735]);
        }
        v.finish().unwrap()
    }

    fn frames(mp4: &[u8]) -> Vec<u32> {
        mp4.windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"stsz")
            .map(|(i, _)| u32::from_be_bytes([mp4[i + 12], mp4[i + 13], mp4[i + 14], mp4[i + 15]]))
            .collect()
    }

    #[test]
    fn ffmpeg_and_windows_make_the_same_frames_and_leave_no_file() {
        if has_ffmpeg() {
            let f = Ff::new(160, 128, 30, Kind::First).unwrap();
            let files = f.files.clone();
            let n = frames(&made(Video::Ff(f)));
            assert!(n.len() == 2 && n.contains(&20), "samples a track: {n:?}");
            assert!(files.iter().all(|f| !f.exists()));
        }
        #[cfg(windows)]
        match super::super::mp4::Mp4::new(160, 128, 30, 4_000_000) {
            Ok(m) => {
                let n = frames(&made(Video::Windows(m)));
                assert!(n.len() == 2 && n.contains(&20), "samples a track: {n:?}");
            }
            Err(e) => assert!(e.contains("isn't on this PC"), "{e}"),
        }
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
}
