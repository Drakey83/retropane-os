//! `lead <film>...`: how much of a film must be read ahead of its picture
//! for its sound to be there: the bytes a file puts between a picture and
//! the sound heard with it. What the ring's size is judged by.

use rp_video::{
    clip::{Clip, Source, Stream},
    parse::Decoder,
};

/// A file's first bytes, said to be as long as the whole.
struct Head(Vec<u8>, u64);

impl Source for Head {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let Some(b) = self.0.get(at as usize..at as usize + out.len()) else {
            return false;
        };
        out.copy_from_slice(b);
        true
    }
    fn len(&self) -> u64 {
        self.1
    }
}

fn main() {
    for (k, name) in std::env::args().skip(1).enumerate() {
        let data = std::fs::read(&name).expect("the film");
        let len = (data.len() as u64).max(1 << 28);
        let mut file = Head(data, len);
        let mut room = vec![0; rp_video::clip::ROOM];
        let Ok(mut clip) = Clip::open(&mut file, &mut room) else {
            println!("{k}: no film");
            continue;
        };
        let mut decoder = Decoder::new();
        let work = decoder
            .begin(clip.video, clip.size, clip.video_setup())
            .map(|()| decoder.work());
        // Both streams in the file's order: where each time's bytes end.
        let (mut pictures, mut sounds) = (vec![], vec![]);
        let mut read = 0u64;
        while let Some(p) = clip.next(&mut file) {
            read += u64::from(p.len);
            let to = if p.stream == Stream::Video {
                &mut pictures
            } else {
                &mut sounds
            };
            to.push((p.time, read));
        }
        // For each sound: the pictures' bytes before it in the file that are
        // of later times, so still held when it is wanted.
        let mut most = (0, 0);
        for &(t, end) in &sounds {
            let held = pictures.iter().filter(|p| p.0 > t && p.1 < end);
            let n = held.clone().count();
            let from = held.map(|p| p.1).min().unwrap_or(end);
            most = most.max((end - from, n));
        }
        let ends = (pictures.last(), sounds.last());
        println!(
            "{k}: {:?} {:?} {:?}, the decoder's own {work:?} bytes; {} pictures and {} sounds to {ends:?}; at most {} bytes ({} pictures) between a picture and its sound",
            clip.video,
            clip.size,
            clip.sound,
            pictures.len(),
            sounds.len(),
            most.0,
            most.1
        );
    }
}
