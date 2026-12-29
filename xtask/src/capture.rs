//! `cargo xtask capture-check` (R554, docs/design/screen-capture.md): the
//! screen recorder's recording measured and proved on the PC before it
//! goes on the X51v. The shell is driven through a tour of its screens
//! (Today, Weather's pages, Calendar, the shade and the look's change)
//! frame by frame as the image draws them; each frame is drawn by the 2D
//! engine's model and recorded by `rp_capture`; then the recording alone
//! is played into a fresh renderer, and every screen it makes must be the
//! screen drawn, pixel for pixel. It reports what the recording cost:
//! bytes a frame and a second, definitions apart.
//!
//! The recording is written to `target/capture/tour.rpcap` (LegacySync's
//! capture job reads it: `cargo run -p rp-legacysync --bin legacysync --
//! capture target/capture/tour.rpcap`).

use std::path::Path;

use rp_capture::player::{Item, Player};
use rp_capture::{Recorder, Sink, event};
use rp_draw::Frame;
use rp_legacysync::capture::{Replay, backdrop_bytes};
use rp_shell::{Input, Key};

/// The tour's frames come every this many ms (the image's 30 fps budget
/// at its slowest; animations step by the clock, so the tour's frames are
/// the ones the X51v would draw at that rate).
const FRAME_MS: u32 = 33;
/// The most frames one step's movement is given before it is settled.
const MOVE_FRAMES: u32 = 45;

/// A file being written: the recording in RAM (the X51v's ring).
struct File(Vec<u8>);

impl Sink for File {
    fn put(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
}

/// The tour: each step an input (or none, a pause), then its movement.
fn tour() -> Vec<Option<Input>> {
    let tap = |x, y| [Some(Input::PenDown { x, y }), Some(Input::PenUp { x, y })];
    let mut t = vec![None, None];
    // Today to Weather by the hero; its pages by the D-pad.
    t.extend(tap(240, 150));
    for _ in 0..3 {
        t.push(Some(Input::Key(Key::Right)));
    }
    t.push(Some(Input::Key(Key::Down)));
    t.push(Some(Input::Key(Key::Down)));
    t.push(Some(Input::Key(Key::Home)));
    // The Start menu, Calendar from it, its days by the D-pad.
    t.extend(tap(52, 18));
    let cal = rp_shell::Shell::menu_entry(rp_shell::Shell::menu_row("Calendar"));
    t.extend(tap(cal.x + 20, cal.y + 10));
    for k in [Key::Down, Key::Down, Key::Right, Key::Enter, Key::Home] {
        t.push(Some(Input::Key(k)));
    }
    // The shade by the D-pad (R555), the look changed and back.
    t.push(Some(Input::Key(Key::Down)));
    t.push(Some(Input::Key(Key::Right)));
    t.push(Some(Input::Key(Key::Enter)));
    t.push(Some(Input::Key(Key::Right)));
    t.push(None);
    t.push(Some(Input::Key(Key::Left)));
    t.push(Some(Input::Key(Key::Enter)));
    t.push(None);
    t
}

/// The most screens a recording may miss at its start: 0.4 s of the tour's
/// (it misses 8 now).
const LATE_MOST: usize = 12;

/// The tour recorded; its screens and the recording.
fn record(wall: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>, u32) {
    let mut screen = Replay::new(wall, crate::emu::preview_pics());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.set_dials(crate::emu::today_dials());
    shell.set_time(crate::emu::preview_clock(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    }));
    shell.use_backdrops(true);
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    let mut file = File(Vec::new());
    let mut space = rp_capture::Space::new();
    let mut rec =
        Recorder::new(space.room(), b"capture-check", 0, &mut file).expect("a whole room");
    // The wallpaper as the image loaded it: the recording stands alone.
    rec.event(0, event::WALLPAPER, wall, &mut file);
    let words = |p: rp_draw::pics::Pic, f: &mut dyn FnMut(&[u32])| {
        crate::emu::preview_pics().read(p, |w| f(w)).is_some()
    };
    let mut frame = Frame::new();
    let mut screens = Vec::new();
    let mut now = 0u32;
    let mut light = None;
    let mut window = None;
    let mut drawn = 0;
    for step in tour() {
        if let Some(e) = step
            && let rp_shell::Action::OpenProgram(n) = shell.input(e)
            && let Some(p) = crate::emu::model_program(
                n,
                shell.today_days(),
                shell.take_intent(),
                shell.system(),
            )
        {
            shell.open_program(p);
        }
        for k in 0..MOVE_FRAMES {
            now += FRAME_MS;
            let _ = shell.tick(now);
            crate::emu::preview_net(&mut shell);
            shell.frame(&mut frame);
            // What isn't in the frame, as events when it changes.
            if light != Some(shell.light()) {
                light = Some(shell.light());
                rec.event(
                    u64::from(now),
                    event::LOOK,
                    &[u8::from(shell.light())],
                    &mut file,
                );
                screen.look(shell.light(), shell.system().streaks);
            }
            if frame.floor_picture() && window != shell.backdrop_key() {
                window = shell.backdrop_key();
                rec.event(
                    u64::from(now),
                    event::BACKDROP,
                    &backdrop_bytes(window),
                    &mut file,
                );
                screen.backdrop(window);
            }
            rec.frame(
                u64::from(now),
                &frame,
                shell.rec_hidden(),
                &words,
                &mut file,
            );
            screens.push(screen.draw(&mut frame, u64::from(now)));
            drawn += 1;
            if !shell.animating() && k >= 2 {
                break;
            }
        }
    }
    if let Some(stop) = rec.stopped() {
        eprintln!("    capture: the recorder stopped: {stop:?}");
    }
    rec.end(u64::from(now), &mut file);
    (screens, file.0, drawn)
}

/// The recording played into a fresh renderer, as LegacySync plays it:
/// its screens.
fn play(file: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    rp_legacysync::capture::play(
        file,
        None,
        rp_legacysync::capture::new_pics(),
        &mut |_, s| {
            out.push(s);
        },
    )
    .map_err(|e| format!("capture: {e}"))?;
    Ok(out)
}

pub fn check(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let wall = crate::emu::today_wallpaper(&release)?;
    let (screens, file, drawn) = record(&wall);
    let dir = root.join("target").join("capture");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("tour.rpcap");
    std::fs::write(&path, &file).map_err(|e| format!("{}: {e}", path.display()))?;
    let stats = measure(&file)?;
    let played = play(&file)?;
    // The recording skips a frame drawn as the last: the screens it makes
    // are the drawn ones with each repeat left out.
    let mut want = Vec::new();
    for s in &screens {
        if want.last() != Some(s) {
            want.push(s.clone());
        }
    }
    let mut got = Vec::new();
    for s in played {
        if got.last() != Some(&s) {
            got.push(s);
        }
    }
    // The first frames go to what they show (its fonts and pictures, a share
    // a frame: R890, R1075), so a recording begins a moment late: its first
    // screen is one of the tour's first, and every one after it is there.
    let late = got
        .first()
        .and_then(|g| want.iter().take(LATE_MOST + 1).position(|w| w == g))
        .unwrap_or(0);
    let want = want.split_off(late);
    let mut bad = Vec::new();
    for (i, (a, b)) in got.iter().zip(&want).enumerate() {
        let off = a.chunks(3).zip(b.chunks(3)).filter(|(x, y)| x != y).count();
        if off > 0 {
            write_ppm(&dir.join(format!("replay-{i:03}.ppm")), a)?;
            write_ppm(&dir.join(format!("drawn-{i:03}.ppm")), b)?;
            bad.push(format!("screen {i} in {off} pixels"));
        }
    }
    if !bad.is_empty() {
        return Err(format!(
            "capture: replayed against drawn: {} ({}); {} screens replayed, {} drawn",
            bad.join(", "),
            dir.display(),
            got.len(),
            want.len()
        ));
    }
    if got.len() != want.len() {
        return Err(format!(
            "capture: the replay made {} different screens, the tour {}",
            got.len(),
            want.len()
        ));
    }
    eprintln!(
        "    capture OK: {drawn} frames drawn over {:.1} s, {} recorded ({} the same as the last, skipped); begun {late} screens late, then every one of {} replayed pixel-exact; {} bytes in all: frames {} ({:.0} B a recorded frame, {:.0} B a drawn one, {:.1} KB/s), definitions {} (fonts, panel art, pictures: once), events {}; written to {}",
        stats.secs,
        stats.frames,
        drawn - stats.frames,
        want.len(),
        file.len(),
        stats.frame_bytes,
        stats.frame_bytes as f64 / f64::from(stats.frames.max(1)),
        stats.frame_bytes as f64 / f64::from(drawn.max(1)),
        stats.frame_bytes as f64 / stats.secs.max(0.001) / 1000.0,
        stats.def_bytes,
        stats.event_bytes,
        path.display()
    );
    Ok(())
}

/// What a recording holds, by kind of record.
struct Stats {
    frames: u32,
    frame_bytes: usize,
    def_bytes: usize,
    event_bytes: usize,
    secs: f64,
}

fn measure(file: &[u8]) -> Result<Stats, String> {
    let mut s = Stats {
        frames: 0,
        frame_bytes: 0,
        def_bytes: 0,
        event_bytes: 0,
        secs: 0.0,
    };
    let mut at = 8;
    while at < file.len() {
        let mut r = rp_capture::wire::Reader::new(&file[at..]);
        let tag = r.u8().ok_or("capture: cut short")?;
        let len = r.var().ok_or("capture: cut short")? as usize;
        let whole = r.at() + len;
        match tag {
            rp_capture::tag::FRAME => {
                s.frames += 1;
                s.frame_bytes += whole;
            }
            rp_capture::tag::EVENT => s.event_bytes += whole,
            rp_capture::tag::HEADER | rp_capture::tag::END => {}
            _ => s.def_bytes += whole,
        }
        at += whole;
    }
    let mut p = Player::new(file).map_err(|e| format!("capture: {e:?}"))?;
    while let Some(i) = p.read().map_err(|e| format!("capture: {e:?}"))? {
        if let Item::End { t } = i {
            s.secs = t as f64 / 1000.0;
        }
    }
    Ok(s)
}

/// An RGB screen as a PPM.
fn write_ppm(path: &Path, rgb: &[u8]) -> Result<(), String> {
    let mut v = b"P6
480 640
255
"
    .to_vec();
    v.extend_from_slice(rgb);
    std::fs::write(path, v).map_err(|e| format!("{}: {e}", path.display()))
}
