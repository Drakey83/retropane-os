use super::*;

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u8, module: *mut c_void, flags: u32) -> i32;
    fn waveOutSetVolume(out: *mut c_void, volume: u32) -> u32;
}
const SND_ASYNC: u32 = 0x1;
const SND_MEMORY: u32 = 0x4;

/// A WAV in memory: `secs` of `hz` at 44.1 kHz stereo, at `amp` (quiet).
fn wav(hz: f64, secs: f64, amp: f64) -> Vec<u8> {
    let n = (44_100.0 * secs) as u32;
    let data = n * 4;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 44_100, 44_100 * 4, 0x0010_0004] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        let v = (amp * (2.0 * std::f64::consts::PI * hz * f64::from(i) / 44_100.0).sin()) as i16;
        w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&v.to_le_bytes());
    }
    w
}

/// This test process plays a tone 40 dB below full scale (barely audible,
/// 1.5 s) and captures its own process tree: the tone comes back at its
/// pitch. Ignored by default: it needs the PC's audio service and plays a
/// sound; run it by name (`-- --ignored loopback`).
#[test]
#[ignore = "plays a quiet tone through the PC's audio"]
fn a_programs_own_tone_comes_back_at_its_pitch() {
    let mut cap = Loopback::start(std::process::id(), 44_100, 2).unwrap();
    let w = wav(1_000.0, 1.5, 100.0);
    // SAFETY: a whole WAV in memory, kept alive past the sound (stopped
    // below with a null sound before `w` drops).
    let started = unsafe { PlaySoundW(w.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC) };
    assert_ne!(started, 0);
    let mut got = Vec::new();
    let t = std::time::Instant::now();
    while t.elapsed().as_millis() < 1_800 {
        cap.read(&mut got, 50).unwrap();
    }
    // SAFETY: stops any sound of ours.
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
    let left: Vec<i16> = got.chunks(2).map(|f| f[0]).collect();
    let loud: Vec<i16> = left.iter().copied().skip_while(|s| s.abs() < 30).collect();
    assert!(
        loud.len() > 44_100,
        "{} frames of the tone ({} in all)",
        loud.len(),
        left.len()
    );
    let mid = &loud[4_410..44_100];
    let crossings = mid.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    let hz = crossings as f64 / 2.0 / (mid.len() as f64 / 44_100.0);
    assert!((hz - 1_000.0).abs() < 10.0, "{hz:.1} Hz");
}

/// R838 (kit os-0041: Spotify "plays the song twice", on the PC aloud and
/// on the X51v): whether Soloist could be kept quiet by its own volume. It
/// can't: the process capture is taken after the program's own volume
/// (measured 2026-12-17 on the owner's PC: a tone at 3,000 came back at a
/// peak of 1 with the volume at zero), so a muted Soloist is a silent
/// X51v. This test keeps that finding. Silent; run it by name.
#[test]
#[ignore = "uses the PC's audio service"]
fn the_capture_follows_the_programs_own_volume() {
    // SAFETY: the volume of this process's own sound (its session, Windows
    // Vista and later), no handle.
    assert_eq!(unsafe { waveOutSetVolume(std::ptr::null_mut(), 0) }, 0);
    let mut cap = Loopback::start(std::process::id(), 44_100, 2).unwrap();
    let w = wav(1_000.0, 1.5, 3_000.0);
    // SAFETY: as the test above.
    let started = unsafe { PlaySoundW(w.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC) };
    assert_ne!(started, 0);
    let mut got = Vec::new();
    let t = std::time::Instant::now();
    while t.elapsed().as_millis() < 1_800 {
        cap.read(&mut got, 50).unwrap();
    }
    // SAFETY: stops any sound of ours.
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
    let peak = got.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    println!("peak {peak} of 3000 played, {} frames", got.len() / 2);
    assert!(
        peak < 30,
        "the capture no longer follows the program's volume: peak {peak}"
    );
}

#[test]
fn a_quiet_program_gives_only_silence_and_no_error() {
    // a program that plays nothing (a child waiting; this test process may
    // be playing the other test's tone): the capture starts and a read only
    // waits
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "ping -n 3 127.0.0.1 >nul"])
        .spawn()
        .unwrap();
    let cap = Loopback::start(child.id(), 48_000, 2);
    let mut got = Vec::new();
    let r = cap.map(|mut c| c.read(&mut got, 30));
    let _ = child.kill();
    let _ = child.wait();
    let Ok(read) = r else {
        return; // no audio service (a build machine)
    };
    read.unwrap();
    // Silence is at most one step either way: Windows dithers its float
    // mix down to the 16-bit samples asked for (AUTOCONVERTPCM; R792's
    // runs: 212 of 960 samples at +-1, none larger), inaudible and gone
    // in the AAC encoder's quantization.
    let most = got.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(most <= 1, "a quiet program gave samples up to {most}");
}

/// Which program on this PC is making the sound (kit today-0172: Spotify
/// heard on the PC, nothing on the X51v): each process id in
/// `RP_PROBE_PIDS` (comma-separated) captured 3 s, its frames and peak
/// printed. Silent; run it by name (`-- --ignored probe --nocapture`).
#[test]
#[ignore = "uses the PC's audio service"]
fn probe_which_program_sounds() {
    let Ok(pids) = std::env::var("RP_PROBE_PIDS") else {
        return;
    };
    for pid in pids.split(',').filter_map(|p| p.trim().parse::<u32>().ok()) {
        let mut got = Vec::new();
        let r = Loopback::start(pid, 48_000, 2).map(|mut cap| {
            let t = std::time::Instant::now();
            while t.elapsed().as_millis() < 3_000 {
                let _ = cap.read(&mut got, 50);
            }
        });
        let peak = got.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        println!("pid {pid}: {r:?}, {} frames, peak {peak}", got.len() / 2);
    }
}

/// R939: a full-scale square wave reads 0 dBFS, a half one about -6; the
/// silence between is left out of the level.
#[test]
fn spotify_s_level_is_measured_without_its_silences() {
    use crate::stream::serve::Meter;
    let mut m = Meter::new();
    let quiet = vec![0i16; 100_000];
    assert!(m.add(&quiet).is_none());
    let half: Vec<i16> = (0..882_000)
        .map(|i| if i % 2 == 0 { 16384 } else { -16384 })
        .collect();
    let line = m.add(&half).expect("a measure");
    assert!(line.contains("level -6.0 dBFS RMS, peak -6.0"), "{line}");
}
