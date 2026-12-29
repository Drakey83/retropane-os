//! A smaller copy of a finished video (finding 40, R1270): one that fits
//! a size, or the best that is still smaller. The original stays as it is.
//!
//! Rule 0: the textbook way works a rate out of the size and hopes. Made
//! so from the X51v's own recordings, a "10 MB" copy came out at 10.2 and
//! no mail or chat would take it. Ours is held to the size: it is
//! measured once made, and made again at what was left over if it is too
//! large. And its first look at the video is no throwaway: it makes the
//! best copy. If that one fits, it is the answer, however long the video
//! is; if not, how much it must shrink says whether the size can look
//! good ([`FAR`]), where a fixed rate would refuse an hour of a still
//! screen and pass thirteen minutes of a moving one.

use super::video::ffmpeg;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};

/// What a smaller copy is made to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// At most this many bytes.
    Fit(u64),
    /// No loss anyone sees, as small as that goes.
    Best,
}

impl To {
    /// `best`, or a size in MB, as the page and the command say it.
    #[must_use]
    pub fn read(s: &str) -> Option<Self> {
        if s == "best" {
            return Some(Self::Best);
        }
        let mb = s.parse::<u64>().ok()?;
        (1..=100_000)
            .contains(&mb)
            .then_some(Self::Fit(mb * 1_000_000))
    }
}

/// Bits a second for the picture and the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rates {
    /// The picture's.
    pub picture: u32,
    /// The sound's (0: none).
    pub sound: u32,
}

/// The least of the best copy's picture a smaller one may be made of (of
/// 100): under it, it looks bad. Measured on 13 minutes of a real recording
/// against itself (SSIM, 1 the same; the mean and the worst hundredth; the
/// videos made today are 0.984 and 0.964 against their exact frames):
///
/// | | of the best copy's picture | mean | worst |
/// |---|---|---|---|
/// | 20 MB | 50 % | 0.990 | 0.963 |
/// | 15 MB | 38 % | 0.984 | 0.944 |
/// | 12 MB | 27 % | 0.972 | 0.916 |
/// | 10 MB | 13 % | 0.937 | 0.835 |
const FAR: u64 = 40;
/// Of a size, what the file's own tables and an encoder's drift may take.
const SPARE: u64 = 3;
/// The best copy's sound, bits a second.
const SOUND: u32 = 96_000;

/// The rates that fit `ms` of video in `bytes`, the sound at `sound` in
/// the best copy; `None` when nothing is left for the picture.
#[must_use]
pub fn plan(bytes: u64, ms: u64, sound: bool) -> Option<Rates> {
    let all = bytes.checked_mul(8 * 1000 * (100 - SPARE) / 100)? / ms.max(1);
    // the sound's share falls with the size, never under what speech and
    // music still bear
    let sound = match all {
        _ if !sound => 0,
        0..150_000 => 48_000,
        150_000..220_000 => 64_000,
        _ => SOUND,
    };
    let picture = all.checked_sub(u64::from(sound)).filter(|p| *p > 0)?;
    Some(Rates {
        picture: u32::try_from(picture).unwrap_or(u32::MAX),
        sound,
    })
}

/// How long the video at `src` is (ms), and whether it has sound.
///
/// # Errors
/// FFmpeg isn't there, or can't read it.
pub fn length(src: &Path) -> Result<(u64, bool), String> {
    let o = ffmpeg()
        .args(["-v", "info", "-hide_banner", "-i"])
        .arg(src)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFmpeg: {e}"))?;
    let said = String::from_utf8_lossy(&o.stderr);
    let ms = said
        .split_once("Duration: ")
        .and_then(|(_, r)| clock(r.split(',').next()?))
        .ok_or_else(|| format!("{}: not a video FFmpeg can read", src.display()))?;
    Ok((ms, said.contains("Audio: ")))
}

/// `00:13:17.44` as ms.
fn clock(s: &str) -> Option<u64> {
    let mut p = s.trim().split(':');
    let (h, m, s) = (p.next()?, p.next()?, p.next()?);
    let (s, part) = s.split_once('.').unwrap_or((s, "0"));
    let part = format!("{part:0<3}");
    let n = |t: &str| t.parse::<u64>().ok();
    Some(((n(h)? * 60 + n(m)?) * 60 + n(s)?) * 1000 + n(part.get(..3)?)?)
}

/// The files of one copy being made, gone when it ends.
struct Work(PathBuf);

impl Work {
    fn new(near: &Path) -> Result<Self, String> {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let d = near.join(format!(".legacysync-smaller-{}-{n}", std::process::id()));
        std::fs::create_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        Ok(Self(d))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `src` made smaller as `dst`, a file that isn't there yet; its size.
/// `said`: how far, 0 to 1000 (the first look is half of it; each one
/// after, half of what is left).
///
/// # Errors
/// `dst` is there, the length can't look good at the size, the copy
/// wouldn't be smaller, or FFmpeg failed. No part of a copy is left.
pub fn make(src: &Path, dst: &Path, to: To, said: &dyn Fn(u32)) -> Result<u64, String> {
    if dst.exists() {
        return Err(format!("{} is there already", dst.display()));
    }
    let was = size(src)?;
    let (ms, sound) = length(src)?;
    let ms = ms.max(1);
    let work = Work::new(dst.parent().ok_or("no folder to write to")?)?;
    let out = work.0.join("copy.mp4");
    let log = work.0.join("pass").display().to_string();
    let first = ["-crf", "21", "-pass", "1", "-fastfirstpass", "0"].map(String::from);
    let logged = ["-passlogfile".to_owned(), log.clone()];
    let part = |from: u32, all: u32| move |done: u64| said(from + share(done, ms, all));
    let how = [&first[..], &logged[..]].concat();
    pass(src, &out, &how, SOUND, &part(0, 500))?;
    let best = size(&out)?;
    let got = match to {
        To::Fit(most) if best > most => {
            const NO: &str = "Too long to look good at this size";
            let mut r = plan(most, ms, sound).ok_or(NO)?;
            let whole = best * 8 * 1000 / ms;
            let least = whole.saturating_sub(if sound { SOUND.into() } else { 0 }) * FAR / 100;
            let (mut tries, mut from) = (0, 500);
            loop {
                if u64::from(r.picture) < least || tries == 3 {
                    return Err(NO.into());
                }
                let rate = r.picture.to_string();
                let second = ["-b:v", &rate, "-pass", "2"].map(String::from);
                let (how, all) = ([&second[..], &logged[..]].concat(), (1000 - from) / 2);
                pass(src, &out, &how, r.sound, &part(from, all))?;
                from += all;
                let got = size(&out)?;
                if got <= most {
                    break got;
                }
                tries += 1;
                let over = (got - most) * 8 * 1000 / ms;
                let less = u64::from(r.picture).saturating_sub(over + over / 4 + 1000);
                r.picture = u32::try_from(less).unwrap_or(0);
            }
        }
        _ => best,
    };
    if got >= was {
        return Err("It is as small as it gets already".into());
    }
    // (a link, not a rename: a rename would write over a file that came
    // to be there meanwhile)
    std::fs::hard_link(&out, dst)
        .or_else(|_| {
            let mut to = std::fs::File::create_new(dst)?;
            std::io::copy(&mut std::fs::File::open(&out)?, &mut to).map(drop)
        })
        .map_err(|e| format!("{}: {e}", dst.display()))?;
    Ok(got)
}

fn size(p: &Path) -> Result<u64, String> {
    std::fs::metadata(p)
        .map(|m| m.len())
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// `done` of `ms` as a part of `all`.
fn share(done: u64, ms: u64, all: u32) -> u32 {
    let of = u128::from(done.min(ms)) * u128::from(all) / u128::from(ms.max(1));
    u32::try_from(of).unwrap_or(all)
}

/// How far FFmpeg says it is (`-progress`), as ms of the video.
fn far(line: &str) -> Option<u64> {
    let us: u64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    Some(us / 1000)
}

/// One pass over `src` into `out`; `said`: the ms of it done.
fn pass(
    src: &Path,
    out: &Path,
    how: &[String],
    sound: u32,
    said: &dyn Fn(u64),
) -> Result<(), String> {
    let run = |encoder: &str| {
        let mut c = ffmpeg();
        c.arg("-i").arg(src);
        c.args(["-map", "0:v:0", "-c:v", "libx264", "-preset", "slower"]);
        c.args(["-pix_fmt", "yuv420p"]).args(how);
        if sound > 0 {
            c.args(["-map", "0:a:0?", "-c:a", encoder, "-b:a"]);
            c.arg(sound.to_string());
        }
        c.args(["-movflags", "+faststart"]);
        c.args(["-progress", "pipe:1"]).arg(out);
        c.stdin(Stdio::null());
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut c = c.spawn().map_err(|e| format!("FFmpeg: {e}"))?;
        // (what it says of errors is few lines: it never waits for them to
        // be read while its progress is)
        let lines = c.stdout.take().map(std::io::BufReader::new);
        for l in lines
            .into_iter()
            .flat_map(BufRead::lines)
            .map_while(Result::ok)
        {
            if let Some(ms) = far(&l) {
                said(ms);
            }
        }
        let o = c.wait_with_output().map_err(|e| format!("FFmpeg: {e}"))?;
        if o.status.success() {
            // (its last word is a little short of the end)
            said(u64::MAX);
            return Ok(());
        }
        let e = String::from_utf8_lossy(&o.stderr);
        Err(format!("FFmpeg couldn't make the copy: {}", e.trim()))
    };
    run("aac_mf").or_else(|_| run("aac"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_shared_out_and_a_length_that_cannot_fit_is_refused_first() {
        let min = 60_000;
        let r = plan(20_000_000, 5 * min, true).unwrap();
        assert_eq!(r.sound, 96_000);
        let whole = u64::from(r.picture + r.sound) * 5 * 60 / 8;
        assert!((19_300_000..=19_400_000).contains(&whole), "{whole}");
        assert_eq!(plan(20_000_000, 5 * min, false).unwrap().sound, 0);
        // the sound gives way before the picture does
        assert_eq!(plan(10_000_000, 10 * min, true).unwrap().sound, 48_000);
        assert_eq!(plan(10_000_000, 60 * min, true), None, "not even the sound");
        assert_eq!(plan(0, 0, true), None);
        assert_eq!(plan(u64::MAX, 1, true), None);
    }

    #[test]
    fn a_length_is_read_as_ffmpeg_says_it() {
        assert_eq!(clock("00:13:17.44"), Some(797_440));
        assert_eq!(clock(" 01:00:00"), Some(3_600_000));
        assert_eq!(clock("N/A"), None);
        assert_eq!(far("out_time_us=2500000"), Some(2500));
        // (before its first frame)
        assert_eq!(far("out_time_us=N/A"), None);
        assert_eq!(far("out_time_us=-23220"), None);
        assert_eq!(To::read("best"), Some(To::Best));
        assert_eq!(To::read("20"), Some(To::Fit(20_000_000)));
        assert_eq!((To::read("0"), To::read("20 MB")), (None, None));
        assert_eq!((share(5, 10, 500), share(99, 10, 500)), (250, 500));
        assert_eq!(share(1, 0, 500), 0, "a length not known");
    }

    /// A made-up video that is hard to press: it fits, the original is
    /// untouched, nothing is written over and nothing is left behind.
    #[test]
    fn a_copy_fits_its_size_and_the_original_stays() {
        if !super::super::video::by_ffmpeg() {
            return;
        }
        let d = std::env::temp_dir().join(format!("legacysync-smaller-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (src, dst) = (d.join("a.mp4"), d.join("b.mp4"));
        let made = ffmpeg()
            .args(["-f", "lavfi", "-i", "testsrc2=s=240x320:r=30:d=8"])
            .args(["-f", "lavfi", "-i", "sine=d=8"])
            .args(["-vf", "noise=alls=40:allf=t", "-c:v", "libx264"])
            .args(["-preset", "ultrafast", "-crf", "18", "-c:a", "aac"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        let before = std::fs::read(&src).unwrap();
        let quiet = |_| ();
        let (ms, sound) = length(&src).unwrap();
        assert!((7_900..8_200).contains(&ms) && sound);
        let best = make(&src, &dst, To::Best, &quiet).unwrap();
        assert!(
            make(&src, &dst, To::Best, &quiet)
                .unwrap_err()
                .contains("already")
        );
        // plenty of room: the best copy, not one padded to the size
        let far = d.join("c.mp4");
        assert_eq!(make(&src, &far, To::Fit(best), &quiet), Ok(best));
        std::fs::remove_file(&far).unwrap();
        // a third off: made again, and held to the size
        let most = best * 2 / 3;
        let seen = std::cell::RefCell::new(Vec::new());
        let got = make(&src, &far, To::Fit(most), &|k| seen.borrow_mut().push(k)).unwrap();
        let seen = seen.into_inner();
        assert!(
            seen.is_sorted() && seen.iter().all(|k| *k <= 1000),
            "{seen:?}"
        );
        assert!(
            seen.contains(&500) && *seen.last().unwrap() >= 750,
            "{seen:?}"
        );
        assert_eq!(got, std::fs::metadata(&far).unwrap().len());
        assert!(got <= most && got > most * 8 / 10, "{got} of {most}");
        assert!(length(&far).unwrap().1, "its sound too");
        std::fs::remove_file(&far).unwrap();
        // a tenth of it would look bad: said, and nothing made
        assert!(make(&src, &far, To::Fit(best / 10), &quiet).is_err());
        assert!(!far.exists());
        assert_eq!(std::fs::read(&src).unwrap(), before);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "only the two");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// `RP_SMALLER=<video>,<folder>,<MB>...`: real copies, to be measured.
    #[test]
    #[ignore = "needs a real video"]
    fn real_copies() {
        let Ok(v) = std::env::var("RP_SMALLER") else {
            return;
        };
        let v: Vec<&str> = v.split(',').collect();
        for mb in &v[2..] {
            let to = mb.parse().map_or(To::Best, |n: u64| To::Fit(n * 1_000_000));
            let out = Path::new(v[1]).join(format!("made-{mb}.mp4"));
            println!("{mb}: {:?}", make(Path::new(v[0]), &out, to, &|_| ()));
        }
    }
}
