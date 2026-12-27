//! A Motion-JPEG `.avi` (RIFF AVI 1.0, one video stream, an `idx1`
//! index), with a PCM sound stream when it has sound (16-bit, its chunks
//! after each frame's): what Windows' own players open with nothing
//! installed. Under 1 GB a file (AVI 1.0's limit: about an hour of a busy
//! screen at 30 fps).

/// A video being written in memory.
pub struct Avi {
    w: u32,
    h: u32,
    fps: u32,
    /// The `movi` list's chunks.
    movi: Vec<u8>,
    /// Each frame's offset (from `movi`'s fourcc) and size.
    index: Vec<(u32, u32, bool)>,
    biggest: u32,
    /// The sound: its rate and channels, its sample frames written, which
    /// of `index`'s chunks are sound, its biggest chunk.
    sound: Option<(u32, u16)>,
    sound_frames: u64,
    kinds: Vec<bool>,
    sound_biggest: u32,
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend(id);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

fn list(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend(b"LIST");
    out.extend(((body.len() + 4) as u32).to_le_bytes());
    out.extend(kind);
    out.extend(body);
}

fn le(v: &mut Vec<u8>, words: &[u32]) {
    for w in words {
        v.extend(w.to_le_bytes());
    }
}

impl Avi {
    /// An empty video `w` x `h` at `fps`.
    #[must_use]
    pub fn new(w: u32, h: u32, fps: u32) -> Self {
        Self {
            w,
            h,
            fps,
            movi: Vec::new(),
            index: Vec::new(),
            biggest: 0,
            sound: None,
            sound_frames: 0,
            kinds: Vec::new(),
            sound_biggest: 0,
        }
    }

    /// The video has sound: 16-bit PCM at `rate`, `channels` 1 or 2.
    /// Called before the first frame.
    pub fn with_sound(&mut self, rate: u32, channels: u16) {
        self.sound = Some((rate, channels));
    }

    /// The sound that goes with the frame just written: interleaved
    /// samples (sample frames times channels). Nothing without
    /// [`Self::with_sound`].
    pub fn sound(&mut self, samples: &[i16]) {
        let Some((_, ch)) = self.sound else {
            return;
        };
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.index
            .push(((self.movi.len() + 4) as u32, bytes.len() as u32, true));
        self.kinds.push(true);
        self.sound_frames += (samples.len() / usize::from(ch.max(1))) as u64;
        self.sound_biggest = self.sound_biggest.max(bytes.len() as u32);
        chunk(&mut self.movi, b"01wb", &bytes);
    }

    /// The next frame, a JPEG.
    pub fn frame(&mut self, jpeg: &[u8]) {
        // Offsets count from the `movi` fourcc (4 bytes before the chunks).
        self.index
            .push(((self.movi.len() + 4) as u32, jpeg.len() as u32, true));
        self.kinds.push(false);
        self.biggest = self.biggest.max(jpeg.len() as u32);
        chunk(&mut self.movi, b"00dc", jpeg);
    }

    /// The next frame the same as the one before: an empty chunk, not a
    /// key frame (AVI's dropped frame, the last picture held: VirtualDub's,
    /// read so by DirectShow, Media Foundation, VLC and ffmpeg). A
    /// recording's OS screen stands for seconds at a time: each second of
    /// it 8 bytes a frame, not a JPEG each (os-0012's video, 663 MB with
    /// every frame a JPEG).
    pub fn repeat(&mut self) {
        self.index.push(((self.movi.len() + 4) as u32, 0, false));
        self.kinds.push(false);
        chunk(&mut self.movi, b"00dc", &[]);
    }

    /// The frames written.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.kinds.iter().filter(|k| !**k).count()
    }

    /// The file.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        let n = self.frames() as u32;
        let streams = if self.sound.is_some() { 2 } else { 1 };
        let us = 1_000_000 / self.fps.max(1);
        let mut avih = Vec::new();
        le(
            &mut avih,
            &[
                us,
                self.biggest * self.fps,
                0,
                0x10, // AVIF_HASINDEX
                n,
                0,
                streams,
                self.biggest,
                self.w,
                self.h,
                0,
                0,
                0,
                0,
            ],
        );
        let mut strh = Vec::new();
        strh.extend(b"vidsMJPG");
        le(
            &mut strh,
            &[0, 0, 0, 1, self.fps, 0, n, self.biggest, u32::MAX, 0],
        );
        for v in [0u16, 0, self.w as u16, self.h as u16] {
            strh.extend(v.to_le_bytes());
        }
        let mut strf = Vec::new();
        le(&mut strf, &[40, self.w, self.h]);
        strf.extend(1u16.to_le_bytes());
        strf.extend(24u16.to_le_bytes());
        strf.extend(b"MJPG");
        le(&mut strf, &[self.w * self.h * 3, 0, 0, 0, 0]);
        let mut strl = Vec::new();
        chunk(&mut strl, b"strh", &strh);
        chunk(&mut strl, b"strf", &strf);
        let mut hdrl = Vec::new();
        chunk(&mut hdrl, b"avih", &avih);
        list(&mut hdrl, b"strl", &strl);
        if let Some((rate, ch)) = self.sound {
            // PCM: a block is one sample frame; the stream's rate in them
            let block = 2 * u32::from(ch);
            let mut strh = Vec::new();
            strh.extend(b"auds");
            le(
                &mut strh,
                &[
                    0,
                    0,
                    0,
                    0,
                    block,
                    rate * block,
                    0,
                    self.sound_frames as u32,
                    self.sound_biggest,
                    u32::MAX,
                    block,
                ],
            );
            for v in [0u16; 4] {
                strh.extend(v.to_le_bytes());
            }
            // WAVEFORMATEX
            let mut strf = Vec::new();
            strf.extend(1u16.to_le_bytes());
            strf.extend(ch.to_le_bytes());
            le(&mut strf, &[rate, rate * block]);
            strf.extend((block as u16).to_le_bytes());
            strf.extend(16u16.to_le_bytes());
            strf.extend(0u16.to_le_bytes());
            let mut strl = Vec::new();
            chunk(&mut strl, b"strh", &strh);
            chunk(&mut strl, b"strf", &strf);
            list(&mut hdrl, b"strl", &strl);
        }
        let mut idx = Vec::new();
        for (&(at, size, key), &sound) in self.index.iter().zip(&self.kinds) {
            idx.extend(if sound { b"01wb" } else { b"00dc" });
            // AVIIF_KEYFRAME for a picture or a sound chunk, none for a
            // frame held.
            le(&mut idx, &[if key { 0x10 } else { 0 }, at, size]);
        }
        let mut body = b"AVI ".to_vec();
        list(&mut body, b"hdrl", &hdrl);
        list(&mut body, b"movi", &self.movi);
        chunk(&mut body, b"idx1", &idx);
        let mut out = b"RIFF".to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_index_points_at_each_frame() {
        let mut a = Avi::new(4, 2, 30);
        a.frame(b"abc");
        a.frame(b"wxyz");
        let f = a.finish();
        assert_eq!(&f[..4], b"RIFF");
        assert_eq!(&f[8..12], b"AVI ");
        let riff = u32::from_le_bytes(f[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff, f.len() - 8);
        let movi = f.windows(4).position(|w| w == b"movi").unwrap();
        let idx = f.windows(4).position(|w| w == b"idx1").unwrap();
        for k in 0..2 {
            let e = idx + 8 + k * 16;
            let at = u32::from_le_bytes(f[e + 8..e + 12].try_into().unwrap()) as usize;
            let size = u32::from_le_bytes(f[e + 12..e + 16].try_into().unwrap()) as usize;
            let c = movi + at;
            assert_eq!(&f[c..c + 4], b"00dc");
            let data = &f[c + 8..c + 8 + size];
            assert_eq!(data, if k == 0 { &b"abc"[..] } else { b"wxyz" });
        }
    }

    /// With sound: a second stream (`auds`, 16-bit PCM), its chunks
    /// `01wb` after their frames, each in the index; the frame count the
    /// pictures' alone.
    #[test]
    fn its_sound_is_a_second_stream_of_pcm_chunks_after_their_frames() {
        let mut a = Avi::new(4, 2, 30);
        a.with_sound(48_000, 2);
        a.frame(b"abc");
        a.sound(&[1, -1, 2, -2]);
        a.repeat();
        a.sound(&[3, -3]);
        assert_eq!(a.frames(), 2);
        let f = a.finish();
        let word = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let avih = f.windows(4).position(|w| w == b"avih").unwrap();
        assert_eq!(word(avih + 8 + 16), 2, "frames");
        assert_eq!(word(avih + 8 + 24), 2, "streams");
        let auds = f.windows(4).position(|w| w == b"auds").unwrap();
        assert_eq!(word(auds + 20), 4, "a block: a stereo sample frame");
        assert_eq!(word(auds + 24), 48_000 * 4, "bytes a second");
        assert_eq!(word(auds + 32), 3, "sample frames");
        let idx = f.windows(4).position(|w| w == b"idx1").unwrap();
        let movi = f.windows(4).position(|w| w == b"movi").unwrap();
        let e = idx + 8 + 16;
        assert_eq!(&f[e..e + 4], b"01wb");
        let c = movi + word(e + 8);
        assert_eq!(&f[c..c + 4], b"01wb");
        assert_eq!(&f[c + 8..c + 16], &[1, 0, 255, 255, 2, 0, 254, 255]);
    }

    /// A screen held is an empty chunk the index marks as no key frame
    /// (a player holds the picture before), counted as a frame: the video
    /// keeps its length.
    #[test]
    fn a_held_frame_is_an_empty_chunk_and_no_key_frame() {
        let mut a = Avi::new(4, 2, 30);
        a.frame(b"abc");
        a.repeat();
        a.repeat();
        a.frame(b"wxyz");
        assert_eq!(a.frames(), 4);
        let f = a.finish();
        let word = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let avih = f.windows(4).position(|w| w == b"avih").unwrap();
        assert_eq!(word(avih + 8 + 16), 4, "the header's frame count");
        let movi = f.windows(4).position(|w| w == b"movi").unwrap();
        let idx = f.windows(4).position(|w| w == b"idx1").unwrap();
        assert_eq!(word(idx + 4), 4 * 16);
        for (k, (key, size)) in [(0x10, 3), (0, 0), (0, 0), (0x10, 4)]
            .into_iter()
            .enumerate()
        {
            let e = idx + 8 + k * 16;
            assert_eq!(&f[e..e + 4], b"00dc", "entry {k}");
            assert_eq!((word(e + 4), word(e + 12)), (key, size), "entry {k}");
            let c = movi + word(e + 8);
            assert_eq!(
                (&f[c..c + 4], word(c + 4)),
                (&b"00dc"[..], size),
                "entry {k}"
            );
        }
    }
}
